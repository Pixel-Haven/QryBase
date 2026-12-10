// Package identity manages accounts, upstream OIDC identities, and self-hosted bootstrap claims.
package identity

import (
	"context"
	"errors"
	"fmt"
	"net/netip"
	"slices"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"
	openapi_types "github.com/oapi-codegen/runtime/types"

	"github.com/pixelhaven/qrybase/cloud/internal/api"
	"github.com/pixelhaven/qrybase/cloud/internal/audit"
	"github.com/pixelhaven/qrybase/cloud/internal/config"
	qbcrypto "github.com/pixelhaven/qrybase/cloud/internal/crypto"
)

// Sentinel errors returned by identity operations.
var (
	ErrNotFound      = errors.New("account not found")
	ErrInvalidClaim  = errors.New("bootstrap claim code is invalid, expired, or already redeemed")
	ErrAccountLocked = errors.New("account is locked")
	ErrInvalidInput  = errors.New("invalid identity input")
)

// Account represents a QryBase Cloud account record.
type Account struct {
	ID              uuid.UUID
	Email           string
	DisplayName     string
	IsServerAdmin   bool
	EmailVerifiedAt *time.Time
	LockedAt        *time.Time
	CreatedAt       time.Time
}

// Service manages account lifecycle and bootstrap admin claims.
type Service struct {
	pool  *pgxpool.Pool
	cfg   config.Config
	audit *audit.Logger
}

// New constructs an identity Service.
func New(pool *pgxpool.Pool, cfg config.Config, auditLog *audit.Logger) *Service {
	return &Service{pool: pool, cfg: cfg, audit: auditLog}
}

// UpsertFromIdentity creates or updates an account and ensures personal + history sync scopes exist.
func (s *Service) UpsertFromIdentity(
	ctx context.Context,
	email, displayName, provider, issuer, subject string,
	groups []string,
	emailVerified bool,
	ip *netip.Addr,
) (Account, error) {
	email = strings.ToLower(strings.TrimSpace(email))
	displayName = strings.TrimSpace(displayName)
	if email == "" || !strings.Contains(email, "@") {
		return Account{}, fmt.Errorf("%w: valid email is required", ErrInvalidInput)
	}
	if displayName == "" {
		displayName = strings.SplitN(email, "@", 2)[0]
	}

	isAdmin := false
	for _, g := range groups {
		if slices.Contains(s.cfg.OIDCAdminGroupIDs, g) {
			isAdmin = true
			break
		}
	}

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return Account{}, fmt.Errorf("begin account upsert: %w", err)
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var acc Account
	var verifiedAt *time.Time
	if emailVerified {
		now := time.Now().UTC()
		verifiedAt = &now
	}

	err = tx.QueryRow(ctx, `
		INSERT INTO accounts (email, display_name, is_server_admin, email_verified_at)
		VALUES ($1, $2, $3, $4)
		ON CONFLICT (email) DO UPDATE
		SET display_name      = EXCLUDED.display_name,
		    is_server_admin   = accounts.is_server_admin OR EXCLUDED.is_server_admin,
		    email_verified_at = COALESCE(accounts.email_verified_at, EXCLUDED.email_verified_at),
		    updated_at        = NOW()
		RETURNING id, email, display_name, is_server_admin, email_verified_at, locked_at, created_at
	`, email, displayName, isAdmin, verifiedAt).Scan(
		&acc.ID, &acc.Email, &acc.DisplayName, &acc.IsServerAdmin,
		&acc.EmailVerifiedAt, &acc.LockedAt, &acc.CreatedAt,
	)
	if err != nil {
		return Account{}, fmt.Errorf("upsert account: %w", err)
	}
	if acc.LockedAt != nil {
		return Account{}, ErrAccountLocked
	}

	if issuer != "" && subject != "" {
		_, err = tx.Exec(ctx, `
			INSERT INTO account_identities (account_id, provider, issuer, subject, last_revalidated_at)
			VALUES ($1, $2, $3, $4, NOW())
			ON CONFLICT (issuer, subject) DO UPDATE
			SET last_revalidated_at = NOW()
		`, acc.ID, provider, issuer, subject)
		if err != nil {
			return Account{}, fmt.Errorf("upsert account identity: %w", err)
		}
	}

	if err := ensurePersonalScopesTx(ctx, tx, acc.ID); err != nil {
		return Account{}, err
	}

	if err := tx.Commit(ctx); err != nil {
		return Account{}, fmt.Errorf("commit account upsert: %w", err)
	}

	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &acc.ID,
		Action:         "account.sign_in",
		TargetType:     "account",
		TargetID:       acc.ID.String(),
		Metadata:       map[string]any{"provider": provider, "is_admin": acc.IsServerAdmin},
		IP:             ip,
	})

	return acc, nil
}

// GetByID fetches an account by UUID.
func (s *Service) GetByID(ctx context.Context, id uuid.UUID) (Account, error) {
	var acc Account
	err := s.pool.QueryRow(ctx, `
		SELECT id, email, display_name, is_server_admin, email_verified_at, locked_at, created_at
		FROM accounts
		WHERE id = $1
	`, id).Scan(
		&acc.ID, &acc.Email, &acc.DisplayName, &acc.IsServerAdmin,
		&acc.EmailVerifiedAt, &acc.LockedAt, &acc.CreatedAt,
	)
	if errors.Is(err, pgx.ErrNoRows) {
		return Account{}, ErrNotFound
	}
	if err != nil {
		return Account{}, fmt.Errorf("query account: %w", err)
	}
	return acc, nil
}

// GetProfile constructs the GET /v2/me payload for accountID.
func (s *Service) GetProfile(ctx context.Context, accountID uuid.UUID) (api.AccountProfile, error) {
	acc, err := s.GetByID(ctx, accountID)
	if err != nil {
		return api.AccountProfile{}, err
	}

	rows, err := s.pool.Query(ctx, `
		SELECT t.id, t.name, t.slug, tm.role
		FROM team_members tm
		JOIN teams t ON t.id = tm.team_id
		WHERE tm.account_id = $1
		ORDER BY t.created_at ASC
	`, accountID)
	if err != nil {
		return api.AccountProfile{}, fmt.Errorf("list caller teams: %w", err)
	}
	defer rows.Close()

	teams := make([]api.TeamSummary, 0)
	for rows.Next() {
		var tid uuid.UUID
		var name, slug, role string
		if err := rows.Scan(&tid, &name, &slug, &role); err != nil {
			return api.AccountProfile{}, fmt.Errorf("scan caller team: %w", err)
		}
		teams = append(teams, api.TeamSummary{
			TeamId: tid,
			Name:   name,
			Slug:   slug,
			Role:   api.TeamRole(role),
		})
	}
	if err := rows.Err(); err != nil {
		return api.AccountProfile{}, err
	}

	profile := api.DeploymentProfile(s.cfg.Profile)
	return api.AccountProfile{
		AccountId:     acc.ID,
		Email:         openapi_types.Email(acc.Email),
		DisplayName:   acc.DisplayName,
		EmailVerified: acc.EmailVerifiedAt != nil,
		Capabilities: api.ServerCapabilities{
			Profile:              profile,
			BillingEnabled:       s.cfg.BillingEnabled(),
			SharesEnabled:        s.cfg.SharesEnabled,
			PasswordSync:         s.cfg.PasswordSync,
			HistorySync:          s.cfg.HistorySync,
			MaxDevicesPerAccount: s.cfg.MaxDevicesPerAccount(),
		},
		Teams:     teams,
		CreatedAt: acc.CreatedAt.UTC(),
	}, nil
}

// CreateBootstrapClaim generates a one-time self-hosted owner claim code (CLI: `qrybase-cloud bootstrap`).
func (s *Service) CreateBootstrapClaim(ctx context.Context, ttl time.Duration) (string, time.Time, error) {
	if ttl <= 0 {
		ttl = 30 * time.Minute
	}
	rawCode, err := qbcrypto.RandomBase62(32)
	if err != nil {
		return "", time.Time{}, err
	}
	codeHash := qbcrypto.SHA256Hex([]byte(rawCode))
	expiresAt := time.Now().UTC().Add(ttl)

	var claimID uuid.UUID
	err = s.pool.QueryRow(ctx, `
		INSERT INTO bootstrap_claims (code_hash, expires_at)
		VALUES ($1, $2)
		RETURNING id
	`, codeHash, expiresAt).Scan(&claimID)
	if err != nil {
		return "", time.Time{}, fmt.Errorf("store bootstrap claim: %w", err)
	}

	_ = s.audit.Record(ctx, audit.Event{
		Action:     "bootstrap.claim_created",
		TargetType: "bootstrap_claim",
		TargetID:   claimID.String(),
		Metadata:   map[string]any{"expires_at": expiresAt.Format(time.RFC3339)},
	})

	return rawCode, expiresAt, nil
}

// RedeemBootstrapClaim atomically consumes a claim code and grants server-admin ownership to email.
func (s *Service) RedeemBootstrapClaim(ctx context.Context, rawCode, email, displayName string, ip *netip.Addr) (Account, error) {
	codeHash := qbcrypto.SHA256Hex([]byte(strings.TrimSpace(rawCode)))
	email = strings.ToLower(strings.TrimSpace(email))
	if email == "" || !strings.Contains(email, "@") {
		return Account{}, fmt.Errorf("%w: valid email is required", ErrInvalidInput)
	}
	if strings.TrimSpace(displayName) == "" {
		displayName = strings.SplitN(email, "@", 2)[0]
	}

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return Account{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var claimID uuid.UUID
	err = tx.QueryRow(ctx, `
		SELECT id
		FROM bootstrap_claims
		WHERE code_hash = $1 AND redeemed_at IS NULL AND expires_at > NOW()
		FOR UPDATE
	`, codeHash).Scan(&claimID)
	if errors.Is(err, pgx.ErrNoRows) {
		return Account{}, ErrInvalidClaim
	}
	if err != nil {
		return Account{}, fmt.Errorf("lookup bootstrap claim: %w", err)
	}

	var acc Account
	err = tx.QueryRow(ctx, `
		INSERT INTO accounts (email, display_name, is_server_admin, email_verified_at)
		VALUES ($1, $2, TRUE, NOW())
		ON CONFLICT (email) DO UPDATE
		SET is_server_admin   = TRUE,
		    display_name      = EXCLUDED.display_name,
		    email_verified_at = COALESCE(accounts.email_verified_at, NOW()),
		    updated_at        = NOW()
		RETURNING id, email, display_name, is_server_admin, email_verified_at, locked_at, created_at
	`, email, displayName).Scan(
		&acc.ID, &acc.Email, &acc.DisplayName, &acc.IsServerAdmin,
		&acc.EmailVerifiedAt, &acc.LockedAt, &acc.CreatedAt,
	)
	if err != nil {
		return Account{}, fmt.Errorf("promote bootstrap owner: %w", err)
	}
	if acc.LockedAt != nil {
		return Account{}, ErrAccountLocked
	}

	if _, err := tx.Exec(ctx, `
		UPDATE bootstrap_claims
		SET redeemed_at = NOW(), redeemed_by = $2
		WHERE id = $1
	`, claimID, acc.ID); err != nil {
		return Account{}, fmt.Errorf("mark bootstrap claim redeemed: %w", err)
	}

	if err := ensurePersonalScopesTx(ctx, tx, acc.ID); err != nil {
		return Account{}, err
	}
	if err := tx.Commit(ctx); err != nil {
		return Account{}, err
	}

	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &acc.ID,
		Action:         "bootstrap.claim_redeemed",
		TargetType:     "bootstrap_claim",
		TargetID:       claimID.String(),
		IP:             ip,
	})

	return acc, nil
}

func ensurePersonalScopesTx(ctx context.Context, tx pgx.Tx, accountID uuid.UUID) error {
	for _, scopeType := range []string{"personal", "history"} {
		if _, err := tx.Exec(ctx, `
			INSERT INTO sync_scopes (scope_type, owner_id, epoch, epoch_revision, head_revision)
			VALUES ($1, $2, 1, 1, 0)
			ON CONFLICT (scope_type, owner_id) DO NOTHING
		`, scopeType, accountID); err != nil {
			return fmt.Errorf("ensure %s sync scope: %w", scopeType, err)
		}
	}
	return nil
}
