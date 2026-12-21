// Package identity manages accounts, upstream OIDC identities, and self-hosted bootstrap claims.
package identity

import (
	"context"
	"errors"
	"fmt"
	"net/mail"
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
	ErrNotFound           = errors.New("account not found")
	ErrInvalidClaim       = errors.New("bootstrap claim code is invalid, expired, or already redeemed")
	ErrAccountLocked      = errors.New("account is locked")
	ErrInvalidInput       = errors.New("invalid identity input")
	ErrEmailUnverified    = errors.New("verified email is required before linking an existing account")
	ErrBootstrapDenied    = errors.New("bootstrap claims are only supported when PROFILE=selfhosted")
	ErrAccountExists      = errors.New("an account with that email already exists")
	ErrInvalidCredentials = errors.New("invalid email or password")
)

func normalizeAndValidateEmail(raw string) (string, error) {
	trimmed := strings.ToLower(strings.TrimSpace(raw))
	if trimmed == "" || len(trimmed) > 254 {
		return "", fmt.Errorf("%w: valid email is required", ErrInvalidInput)
	}
	parsed, err := mail.ParseAddress(trimmed)
	if err != nil || parsed.Name != "" || !strings.EqualFold(parsed.Address, trimmed) {
		return "", fmt.Errorf("%w: valid email is required", ErrInvalidInput)
	}
	at := strings.LastIndexByte(trimmed, '@')
	if at <= 0 || at >= len(trimmed)-1 || !strings.Contains(trimmed[at+1:], ".") {
		return "", fmt.Errorf("%w: valid email domain is required", ErrInvalidInput)
	}
	return trimmed, nil
}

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

// dummyArgon2Hash is verified when an account does not exist to equalize Argon2id timing.
const dummyArgon2Hash = "$argon2id$v=19$m=32768,t=2,p=2$AAAAAAAAAAAAAAAAAAAAAA$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"

// RegisterWithPassword creates a new account protected by an Argon2id password hash and provisions its sync scopes.
func (s *Service) RegisterWithPassword(
	ctx context.Context,
	email, displayName, password string,
	ip *netip.Addr,
) (Account, error) {
	normEmail, err := normalizeAndValidateEmail(email)
	if err != nil {
		return Account{}, err
	}
	if err := s.CheckEmailDomainAllowed(ctx, normEmail); err != nil {
		return Account{}, err
	}
	if len(password) < 10 || len(password) > 128 {
		return Account{}, fmt.Errorf("%w: password must be between 10 and 128 characters", ErrInvalidInput)
	}
	cleanName := strings.TrimSpace(displayName)
	if strings.ContainsRune(cleanName, 0) || len(cleanName) > 120 {
		return Account{}, fmt.Errorf("%w: display name must be <= 120 characters", ErrInvalidInput)
	}
	if cleanName == "" {
		cleanName = strings.SplitN(normEmail, "@", 2)[0]
	}

	pwHash, err := qbcrypto.HashPassword(password)
	if err != nil {
		return Account{}, fmt.Errorf("hash password: %w", err)
	}

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return Account{}, fmt.Errorf("begin account registration: %w", err)
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var existingID uuid.UUID
	err = tx.QueryRow(ctx, `SELECT id FROM accounts WHERE email = $1 FOR UPDATE`, normEmail).Scan(&existingID)
	if err == nil {
		return Account{}, ErrAccountExists
	}
	if !errors.Is(err, pgx.ErrNoRows) {
		return Account{}, fmt.Errorf("check existing account: %w", err)
	}

	now := time.Now().UTC()
	var acc Account
	err = tx.QueryRow(ctx, `
		INSERT INTO accounts (email, display_name, is_server_admin, email_verified_at)
		VALUES ($1, $2, FALSE, $3)
		RETURNING id, email, display_name, is_server_admin, email_verified_at, locked_at, created_at
	`, normEmail, cleanName, now).Scan(
		&acc.ID, &acc.Email, &acc.DisplayName, &acc.IsServerAdmin, &acc.EmailVerifiedAt, &acc.LockedAt, &acc.CreatedAt,
	)
	if err != nil {
		return Account{}, fmt.Errorf("insert account: %w", err)
	}

	if _, err := tx.Exec(ctx, `
		INSERT INTO account_passwords (account_id, password_hash)
		VALUES ($1, $2)
	`, acc.ID, pwHash); err != nil {
		return Account{}, fmt.Errorf("store password credential: %w", err)
	}

	if _, err := tx.Exec(ctx, `
		INSERT INTO sync_scopes (scope_type, owner_id)
		VALUES ('personal', $1), ('history', $1)
		ON CONFLICT (scope_type, owner_id) DO NOTHING
	`, acc.ID); err != nil {
		return Account{}, fmt.Errorf("provision personal sync scopes: %w", err)
	}

	if err := tx.Commit(ctx); err != nil {
		return Account{}, fmt.Errorf("commit account registration: %w", err)
	}

	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &acc.ID,
		Action:         "account.register",
		TargetType:     "account",
		TargetID:       acc.ID.String(),
		Metadata:       map[string]any{"provider": "password"},
		IP:             ip,
	})
	return acc, nil
}

// AuthenticateWithPassword validates an account's Argon2id password hash with constant-time work.
func (s *Service) AuthenticateWithPassword(
	ctx context.Context,
	email, password string,
	ip *netip.Addr,
) (Account, error) {
	normEmail, err := normalizeAndValidateEmail(email)
	if err != nil || password == "" || len(password) > 128 {
		_ = qbcrypto.VerifyPassword(password, dummyArgon2Hash)
		return Account{}, ErrInvalidCredentials
	}

	var (
		acc    Account
		pwHash string
	)
	err = s.pool.QueryRow(ctx, `
		SELECT a.id, a.email, a.display_name, a.is_server_admin, a.email_verified_at, a.locked_at, a.created_at, p.password_hash
		FROM accounts a
		JOIN account_passwords p ON p.account_id = a.id
		WHERE a.email = $1
	`, normEmail).Scan(
		&acc.ID, &acc.Email, &acc.DisplayName, &acc.IsServerAdmin, &acc.EmailVerifiedAt, &acc.LockedAt, &acc.CreatedAt, &pwHash,
	)
	if errors.Is(err, pgx.ErrNoRows) {
		_ = qbcrypto.VerifyPassword(password, dummyArgon2Hash)
		return Account{}, ErrInvalidCredentials
	}
	if err != nil {
		return Account{}, fmt.Errorf("lookup password credential: %w", err)
	}
	if !qbcrypto.VerifyPassword(password, pwHash) {
		return Account{}, ErrInvalidCredentials
	}
	if acc.LockedAt != nil {
		return Account{}, ErrAccountLocked
	}
	if err := s.CheckEmailDomainAllowed(ctx, acc.Email); err != nil {
		return Account{}, err
	}

	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &acc.ID,
		Action:         "account.sign_in",
		TargetType:     "account",
		TargetID:       acc.ID.String(),
		Metadata:       map[string]any{"provider": "password"},
		IP:             ip,
	})
	return acc, nil
}

// New constructs an identity Service.
func New(pool *pgxpool.Pool, cfg config.Config, auditLog *audit.Logger) *Service {
	return &Service{pool: pool, cfg: cfg, audit: auditLog}
}

// UpsertFromIdentity creates or updates an account and ensures personal + history sync scopes exist.
// Resolves existing (issuer, subject) bindings first and refuses to link an existing email unless
// emailVerified is true (prevents unverified OIDC account takeover).
func (s *Service) UpsertFromIdentity(
	ctx context.Context,
	email, displayName, provider, issuer, subject string,
	groups []string,
	emailVerified bool,
	ip *netip.Addr,
) (Account, error) {
	email, err := normalizeAndValidateEmail(email)
	if err != nil {
		return Account{}, err
	}
	if err := s.CheckEmailDomainAllowed(ctx, email); err != nil {
		return Account{}, err
	}
	explicitDisplayName := strings.TrimSpace(displayName)
	if strings.ContainsRune(explicitDisplayName, 0) || len(explicitDisplayName) > 120 {
		return Account{}, fmt.Errorf("%w: display_name must be <= 120 characters without NUL bytes", ErrInvalidInput)
	}
	fallbackDisplayName := explicitDisplayName
	if fallbackDisplayName == "" {
		fallbackDisplayName = strings.SplitN(email, "@", 2)[0]
	}

	adminGroupsConfigured := len(s.cfg.OIDCAdminGroupIDs) > 0 && groups != nil
	isAdminFromGroups := false
	for _, g := range groups {
		if slices.Contains(s.cfg.OIDCAdminGroupIDs, g) {
			isAdminFromGroups = true
			break
		}
	}

	var acc Account
	for attempt := 0; attempt < 2; attempt++ {
		var retry bool
		acc, retry, err = s.upsertFromIdentityTx(
			ctx, email, explicitDisplayName, fallbackDisplayName,
			provider, issuer, subject, adminGroupsConfigured, isAdminFromGroups, emailVerified,
		)
		if err != nil {
			return Account{}, err
		}
		if !retry {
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
	}
	return acc, fmt.Errorf("concurrent account identity conflict for %s", email)
}

func (s *Service) upsertFromIdentityTx(
	ctx context.Context,
	email, explicitDisplayName, fallbackDisplayName, provider, issuer, subject string,
	adminGroupsConfigured, isAdminFromGroups, emailVerified bool,
) (Account, bool, error) {
	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return Account{}, false, fmt.Errorf("begin account upsert: %w", err)
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var acc Account
	var verifiedAt *time.Time
	if emailVerified {
		now := time.Now().UTC()
		verifiedAt = &now
	}

	var boundAccountID uuid.UUID
	foundByIdentity := false
	if issuer != "" && subject != "" {
		// Omit FOR UPDATE here so all code paths lock `accounts` BEFORE `account_identities`
		// (prevents 40P01 lock-order inversion deadlocks; account_id is immutable on conflict).
		err = tx.QueryRow(ctx, `
			SELECT account_id
			FROM account_identities
			WHERE issuer = $1 AND subject = $2
		`, issuer, subject).Scan(&boundAccountID)
		if err == nil {
			foundByIdentity = true
		} else if !errors.Is(err, pgx.ErrNoRows) {
			return Account{}, false, fmt.Errorf("lookup account identity: %w", err)
		}
	}

	if foundByIdentity {
		err = tx.QueryRow(ctx, `
			UPDATE accounts
			SET display_name      = CASE WHEN $2 <> '' THEN $2 ELSE display_name END,
			    is_server_admin   = CASE WHEN $3 THEN $4 ELSE is_server_admin END,
			    email_verified_at = CASE WHEN email = $6 THEN COALESCE(email_verified_at, $5) ELSE email_verified_at END,
			    updated_at        = NOW()
			WHERE id = $1
			RETURNING id, email, display_name, is_server_admin, email_verified_at, locked_at, created_at
		`, boundAccountID, explicitDisplayName, adminGroupsConfigured, isAdminFromGroups, verifiedAt, email).Scan(
			&acc.ID, &acc.Email, &acc.DisplayName, &acc.IsServerAdmin,
			&acc.EmailVerifiedAt, &acc.LockedAt, &acc.CreatedAt,
		)
		if err != nil {
			return Account{}, false, fmt.Errorf("update bound account: %w", err)
		}
	} else {
		var existingID uuid.UUID
		var existingVerifiedAt *time.Time
		err = tx.QueryRow(ctx, `SELECT id, email_verified_at FROM accounts WHERE email = $1 FOR NO KEY UPDATE`, email).Scan(&existingID, &existingVerifiedAt)
		if errors.Is(err, pgx.ErrNoRows) {
			err = tx.QueryRow(ctx, `
				INSERT INTO accounts (email, display_name, is_server_admin, email_verified_at)
				VALUES ($1, $2, $3, $4)
				ON CONFLICT (email) DO NOTHING
				RETURNING id, email, display_name, is_server_admin, email_verified_at, locked_at, created_at
			`, email, fallbackDisplayName, isAdminFromGroups, verifiedAt).Scan(
				&acc.ID, &acc.Email, &acc.DisplayName, &acc.IsServerAdmin,
				&acc.EmailVerifiedAt, &acc.LockedAt, &acc.CreatedAt,
			)
			if errors.Is(err, pgx.ErrNoRows) {
				// Another concurrent transaction just inserted this email; retry cleanly so
				// same-(issuer,subject) concurrent first logins resolve via foundByIdentity=true.
				return Account{}, true, nil
			} else if err != nil {
				return Account{}, false, fmt.Errorf("insert account: %w", err)
			}
		} else if err != nil {
			return Account{}, false, fmt.Errorf("lookup account by email: %w", err)
		}

		if acc.ID == uuid.Nil {
			// Prevent pre-account takeover: require BOTH incoming and existing account emails to be verified.
			if issuer != "" && subject != "" && (!emailVerified || existingVerifiedAt == nil) {
				return Account{}, false, ErrEmailUnverified
			}
			err = tx.QueryRow(ctx, `
				UPDATE accounts
				SET display_name      = CASE WHEN $2 <> '' THEN $2 ELSE display_name END,
				    is_server_admin   = CASE WHEN $3 THEN $4 ELSE is_server_admin END,
				    email_verified_at = COALESCE(email_verified_at, $5),
				    updated_at        = NOW()
				WHERE id = $1
				RETURNING id, email, display_name, is_server_admin, email_verified_at, locked_at, created_at
			`, existingID, explicitDisplayName, adminGroupsConfigured, isAdminFromGroups, verifiedAt).Scan(
				&acc.ID, &acc.Email, &acc.DisplayName, &acc.IsServerAdmin,
				&acc.EmailVerifiedAt, &acc.LockedAt, &acc.CreatedAt,
			)
			if err != nil {
				return Account{}, false, fmt.Errorf("update existing account: %w", err)
			}
		}
	}

	if acc.LockedAt != nil {
		return Account{}, false, ErrAccountLocked
	}

	if issuer != "" && subject != "" {
		var linkedAccountID uuid.UUID
		err = tx.QueryRow(ctx, `
			INSERT INTO account_identities (account_id, provider, issuer, subject, last_revalidated_at)
			VALUES ($1, $2, $3, $4, NOW())
			ON CONFLICT (issuer, subject) DO UPDATE
			SET last_revalidated_at = NOW()
			RETURNING account_id
		`, acc.ID, provider, issuer, subject).Scan(&linkedAccountID)
		if err != nil {
			return Account{}, false, fmt.Errorf("upsert account identity: %w", err)
		}
		if linkedAccountID != acc.ID {
			return Account{}, true, nil
		}
	}

	if err := ensurePersonalScopesTx(ctx, tx, acc.ID); err != nil {
		return Account{}, false, err
	}

	if err := tx.Commit(ctx); err != nil {
		return Account{}, false, fmt.Errorf("commit account upsert: %w", err)
	}
	return acc, false, nil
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
	if s.cfg.Profile != config.ProfileSelfhosted {
		return "", time.Time{}, ErrBootstrapDenied
	}
	if ttl <= 0 {
		ttl = 30 * time.Minute
	}
	rawCode, err := qbcrypto.RandomBase62(32)
	if err != nil {
		return "", time.Time{}, err
	}
	codeHash := qbcrypto.SHA256Hex([]byte(rawCode))
	ttlMs := ttl.Milliseconds()
	if ttlMs <= 0 {
		ttlMs = 1
	}

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return "", time.Time{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	// Serialize concurrent bootstrap claim creation with a transaction-scoped advisory lock
	// so two concurrent `bootstrap` invocations can never leave multiple active claims.
	const bootstrapClaimLockID int64 = 0x5142_434C_4F55_4402
	if _, err := tx.Exec(ctx, `SELECT pg_advisory_xact_lock($1)`, bootstrapClaimLockID); err != nil {
		return "", time.Time{}, fmt.Errorf("lock bootstrap claims: %w", err)
	}

	// Supersede any previous unredeemed bootstrap claims so only the latest code is active.
	if _, err := tx.Exec(ctx, `DELETE FROM bootstrap_claims WHERE redeemed_at IS NULL`); err != nil {
		return "", time.Time{}, fmt.Errorf("invalidate old bootstrap claims: %w", err)
	}

	var claimID uuid.UUID
	var expiresAt time.Time
	err = tx.QueryRow(ctx, `
		INSERT INTO bootstrap_claims (code_hash, expires_at)
		VALUES ($1, NOW() + ($2 * INTERVAL '1 millisecond'))
		RETURNING id, expires_at
	`, codeHash, ttlMs).Scan(&claimID, &expiresAt)
	if err != nil {
		return "", time.Time{}, fmt.Errorf("store bootstrap claim: %w", err)
	}
	if err := tx.Commit(ctx); err != nil {
		return "", time.Time{}, err
	}
	expiresAt = expiresAt.UTC()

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
	if s.cfg.Profile != config.ProfileSelfhosted {
		return Account{}, ErrBootstrapDenied
	}
	trimmedCode := strings.TrimSpace(rawCode)
	if trimmedCode == "" {
		return Account{}, ErrInvalidClaim
	}
	codeHash := qbcrypto.SHA256Hex([]byte(trimmedCode))
	email, err := normalizeAndValidateEmail(email)
	if err != nil {
		return Account{}, err
	}
	explicitDisplayName := strings.TrimSpace(displayName)
	if strings.ContainsRune(explicitDisplayName, 0) || len(explicitDisplayName) > 120 {
		return Account{}, fmt.Errorf("%w: display_name must be <= 120 characters without NUL bytes", ErrInvalidInput)
	}
	fallbackDisplayName := explicitDisplayName
	if fallbackDisplayName == "" {
		fallbackDisplayName = strings.SplitN(email, "@", 2)[0]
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
	promoted := false
	for attempt := 0; attempt < 2 && !promoted; attempt++ {
		var existingAccID uuid.UUID
		var existingVerifiedAt, existingLockedAt *time.Time
		err = tx.QueryRow(ctx, `
			SELECT id, email_verified_at, locked_at
			FROM accounts
			WHERE email = $1
			FOR NO KEY UPDATE
		`, email).Scan(&existingAccID, &existingVerifiedAt, &existingLockedAt)
		switch {
		case err == nil:
			if existingLockedAt != nil {
				return Account{}, ErrAccountLocked
			}
			if existingVerifiedAt == nil {
				var hasIdentity bool
				if err := tx.QueryRow(ctx, `SELECT EXISTS(SELECT 1 FROM account_identities WHERE account_id = $1)`, existingAccID).Scan(&hasIdentity); err != nil {
					return Account{}, fmt.Errorf("check pre-existing account identities: %w", err)
				}
				if hasIdentity {
					return Account{}, ErrEmailUnverified
				}
			}
			err = tx.QueryRow(ctx, `
				UPDATE accounts
				SET is_server_admin   = TRUE,
				    display_name      = CASE WHEN $2 <> '' THEN $2 ELSE display_name END,
				    email_verified_at = COALESCE(email_verified_at, NOW()),
				    updated_at        = NOW()
				WHERE id = $1
				RETURNING id, email, display_name, is_server_admin, email_verified_at, locked_at, created_at
			`, existingAccID, explicitDisplayName).Scan(
				&acc.ID, &acc.Email, &acc.DisplayName, &acc.IsServerAdmin,
				&acc.EmailVerifiedAt, &acc.LockedAt, &acc.CreatedAt,
			)
			if err != nil {
				return Account{}, fmt.Errorf("promote bootstrap owner: %w", err)
			}
			promoted = true
		case errors.Is(err, pgx.ErrNoRows):
			err = tx.QueryRow(ctx, `
				INSERT INTO accounts (email, display_name, is_server_admin, email_verified_at)
				VALUES ($1, $2, TRUE, NOW())
				ON CONFLICT (email) DO NOTHING
				RETURNING id, email, display_name, is_server_admin, email_verified_at, locked_at, created_at
			`, email, fallbackDisplayName).Scan(
				&acc.ID, &acc.Email, &acc.DisplayName, &acc.IsServerAdmin,
				&acc.EmailVerifiedAt, &acc.LockedAt, &acc.CreatedAt,
			)
			if errors.Is(err, pgx.ErrNoRows) {
				// Concurrent insert raced with our SELECT; loop to lock and validate the inserted row.
				continue
			}
			if err != nil {
				return Account{}, fmt.Errorf("promote bootstrap owner: %w", err)
			}
			promoted = true
		default:
			return Account{}, fmt.Errorf("lookup existing bootstrap account: %w", err)
		}
	}
	if !promoted {
		return Account{}, fmt.Errorf("promote bootstrap owner: concurrent account conflict")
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
			SELECT $1::text, $2::uuid, 1, 1, 0
			WHERE NOT EXISTS (
				SELECT 1 FROM sync_scopes WHERE scope_type = $1::text AND owner_id = $2::uuid
			)
			ON CONFLICT (scope_type, owner_id) DO NOTHING
		`, scopeType, accountID); err != nil {
			return fmt.Errorf("ensure %s sync scope: %w", scopeType, err)
		}
	}
	return nil
}
