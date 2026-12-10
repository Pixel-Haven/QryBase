// Package shares implements hosted SQL and result snapshot share links
// (/v2/share-limits, /v2/shares/*, and public /v2/shared/{token}).
package shares

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/netip"
	"net/url"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/pixelhaven/qrybase/cloud/internal/api"
	"github.com/pixelhaven/qrybase/cloud/internal/audit"
	"github.com/pixelhaven/qrybase/cloud/internal/config"
	qbcrypto "github.com/pixelhaven/qrybase/cloud/internal/crypto"
)

// Hosted share snapshot protocol bounds.
const (
	MaxSnapshotBytes = 8 * 1024 * 1024 // 8 MiB
	MaxColumns       = 100
	TokenLength      = 43
)

// Sentinel errors returned by hosted share operations.
var (
	ErrDisabled         = errors.New("hosted share links are disabled on this server")
	ErrNotFound         = errors.New("share link not found")
	ErrForbidden        = errors.New("not authorized to access this share")
	ErrLimitReached     = errors.New("active share link quota reached")
	ErrPayloadTooLarge  = errors.New("share snapshot exceeds 8 MiB or column/row limit")
	ErrInvalidInput     = errors.New("invalid share request")
	ErrExpiredOrRevoked = errors.New("share link has expired or been revoked")
	ErrPasswordRequired = errors.New("share link requires X-Share-Password header")
	ErrPasswordInvalid  = errors.New("invalid share password")
)

// Service manages hosted share snapshots.
type Service struct {
	pool  *pgxpool.Pool
	cfg   config.Config
	audit *audit.Logger
}

// New constructs a shares Service.
func New(pool *pgxpool.Pool, cfg config.Config, auditLog *audit.Logger) *Service {
	return &Service{pool: pool, cfg: cfg, audit: auditLog}
}

// Limits reports the caller's active link count and server snapshot constraints.
func (s *Service) Limits(ctx context.Context, accountID uuid.UUID) (api.ShareLimitsResponse, error) {
	var active int
	if err := s.pool.QueryRow(ctx, `
		SELECT COUNT(*)
		FROM shares
		WHERE owner_account_id = $1 AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at > NOW())
	`, accountID).Scan(&active); err != nil {
		return api.ShareLimitsResponse{}, err
	}
	maxLinks := s.cfg.ShareMaxLinks
	return api.ShareLimitsResponse{
		Enabled:          s.cfg.SharesEnabled,
		ActiveLinks:      active,
		MaxLinks:         &maxLinks,
		MaxRows:          s.cfg.ShareMaxRows,
		MaxSnapshotBytes: MaxSnapshotBytes,
		MaxColumns:       MaxColumns,
	}, nil
}

// List returns share summaries owned by accountID.
func (s *Service) List(ctx context.Context, accountID uuid.UUID) ([]api.ShareSummary, error) {
	rows, err := s.pool.Query(ctx, `
		SELECT id, team_id, title, password_hash IS NOT NULL, allow_download, expires_at, revoked_at, created_at
		FROM shares
		WHERE owner_account_id = $1
		ORDER BY created_at DESC
	`, accountID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	out := make([]api.ShareSummary, 0)
	for rows.Next() {
		var sm api.ShareSummary
		if err := rows.Scan(
			&sm.ShareId, &sm.TeamId, &sm.Title, &sm.PasswordProtected,
			&sm.AllowDownload, &sm.ExpiresAt, &sm.RevokedAt, &sm.CreatedAt,
		); err != nil {
			return nil, err
		}
		sm.CreatedAt = sm.CreatedAt.UTC()
		out = append(out, sm)
	}
	return out, rows.Err()
}

// Create validates and persists a hosted SQL/result snapshot, returning the raw 43-char base62 token once.
func (s *Service) Create(ctx context.Context, accountID uuid.UUID, req api.CreateShareRequest, ip *netip.Addr) (api.ShareCreatedResponse, error) {
	if !s.cfg.SharesEnabled {
		return api.ShareCreatedResponse{}, ErrDisabled
	}
	title := strings.TrimSpace(req.Title)
	if title == "" || len(title) > 200 {
		return api.ShareCreatedResponse{}, fmt.Errorf("%w: title must be 1..200 chars", ErrInvalidInput)
	}
	if len(req.Snapshot.Columns) > MaxColumns {
		return api.ShareCreatedResponse{}, fmt.Errorf("%w: snapshot exceeds %d columns", ErrPayloadTooLarge, MaxColumns)
	}
	if len(req.Snapshot.Rows) > s.cfg.ShareMaxRows {
		return api.ShareCreatedResponse{}, fmt.Errorf("%w: snapshot exceeds %d rows", ErrPayloadTooLarge, s.cfg.ShareMaxRows)
	}

	snapBytes, err := json.Marshal(req.Snapshot)
	if err != nil {
		return api.ShareCreatedResponse{}, err
	}
	if len(snapBytes) > MaxSnapshotBytes {
		return api.ShareCreatedResponse{}, ErrPayloadTooLarge
	}

	if req.TeamId != nil {
		var isMember bool
		if err := s.pool.QueryRow(ctx, `
			SELECT EXISTS(SELECT 1 FROM team_members WHERE team_id = $1 AND account_id = $2)
		`, *req.TeamId, accountID).Scan(&isMember); err != nil {
			return api.ShareCreatedResponse{}, err
		}
		if !isMember {
			return api.ShareCreatedResponse{}, ErrForbidden
		}
	}

	rawToken, err := qbcrypto.RandomBase62(TokenLength)
	if err != nil {
		return api.ShareCreatedResponse{}, err
	}
	tokenHash := qbcrypto.SHA256Hex([]byte(rawToken))

	var pwHash *string
	if req.Password != nil && *req.Password != "" {
		if len(*req.Password) < 4 || len(*req.Password) > 256 {
			return api.ShareCreatedResponse{}, fmt.Errorf("%w: password must be 4..256 characters", ErrInvalidInput)
		}
		h, err := qbcrypto.HashPassword(*req.Password)
		if err != nil {
			return api.ShareCreatedResponse{}, err
		}
		pwHash = &h
	}

	allowDownload := true
	if req.AllowDownload != nil {
		allowDownload = *req.AllowDownload
	}

	var expiresAt *time.Time
	if req.ExpiresInHours != nil {
		if *req.ExpiresInHours < 1 || *req.ExpiresInHours > 8760 {
			return api.ShareCreatedResponse{}, fmt.Errorf("%w: expires_in_hours must be between 1 and 8760", ErrInvalidInput)
		}
		exp := time.Now().UTC().Add(time.Duration(*req.ExpiresInHours) * time.Hour)
		expiresAt = &exp
	}

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return api.ShareCreatedResponse{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	// Serialize share creation per account so concurrent requests cannot bypass ShareMaxLinks.
	if _, err := tx.Exec(ctx, `SELECT id FROM accounts WHERE id = $1 FOR UPDATE`, accountID); err != nil {
		return api.ShareCreatedResponse{}, err
	}
	var active int
	if err := tx.QueryRow(ctx, `
		SELECT COUNT(*)
		FROM shares
		WHERE owner_account_id = $1 AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at > NOW())
	`, accountID).Scan(&active); err != nil {
		return api.ShareCreatedResponse{}, err
	}
	if s.cfg.ShareMaxLinks > 0 && active >= s.cfg.ShareMaxLinks {
		return api.ShareCreatedResponse{}, ErrLimitReached
	}

	var summary api.ShareSummary
	err = tx.QueryRow(ctx, `
		INSERT INTO shares (
			token_hash, owner_account_id, team_id, title, sql_text, snapshot_json,
			password_hash, allow_download, expires_at
		) VALUES ($1, $2, $3, $4, $5, $6::jsonb, $7, $8, $9)
		RETURNING id, team_id, title, password_hash IS NOT NULL, allow_download, expires_at, revoked_at, created_at
	`, tokenHash, accountID, req.TeamId, title, req.SqlText, snapBytes, pwHash, allowDownload, expiresAt).Scan(
		&summary.ShareId, &summary.TeamId, &summary.Title, &summary.PasswordProtected,
		&summary.AllowDownload, &summary.ExpiresAt, &summary.RevokedAt, &summary.CreatedAt,
	)
	if err != nil {
		return api.ShareCreatedResponse{}, err
	}
	if err := tx.Commit(ctx); err != nil {
		return api.ShareCreatedResponse{}, err
	}
	summary.CreatedAt = summary.CreatedAt.UTC()

	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &accountID,
		Action:         "share.created",
		TargetType:     "share",
		TargetID:       summary.ShareId.String(),
		Metadata:       map[string]any{"password_protected": summary.PasswordProtected, "allow_download": summary.AllowDownload},
		IP:             ip,
	})

	deepLink := fmt.Sprintf("qrybase://share?token=%s", rawToken)
	if s.cfg.PublicAPIOrigin != "" && s.cfg.PublicAPIOrigin != "https://api.qrybase.dev" {
		deepLink += "&origin=" + url.QueryEscape(s.cfg.PublicAPIOrigin)
	}

	return api.ShareCreatedResponse{
		Share:    summary,
		Token:    rawToken,
		ShareUrl: fmt.Sprintf("%s/s/%s", s.cfg.PublicShareOrigin, rawToken),
		DeepLink: deepLink,
	}, nil
}

// Get returns full share metadata and snapshot for the owner.
func (s *Service) Get(ctx context.Context, accountID, shareID uuid.UUID) (api.ShareDetail, error) {
	var (
		detail    api.ShareDetail
		ownerID   uuid.UUID
		snapBytes []byte
	)
	err := s.pool.QueryRow(ctx, `
		SELECT id, owner_account_id, team_id, title, sql_text, snapshot_json,
		       password_hash IS NOT NULL, allow_download, expires_at, revoked_at, created_at
		FROM shares
		WHERE id = $1
	`, shareID).Scan(
		&detail.ShareId, &ownerID, &detail.TeamId, &detail.Title, &detail.SqlText, &snapBytes,
		&detail.PasswordProtected, &detail.AllowDownload, &detail.ExpiresAt, &detail.RevokedAt, &detail.CreatedAt,
	)
	if errors.Is(err, pgx.ErrNoRows) {
		return api.ShareDetail{}, ErrNotFound
	}
	if err != nil {
		return api.ShareDetail{}, err
	}
	if ownerID != accountID {
		return api.ShareDetail{}, ErrForbidden
	}
	if err := json.Unmarshal(snapBytes, &detail.Snapshot); err != nil {
		return api.ShareDetail{}, err
	}
	detail.CreatedAt = detail.CreatedAt.UTC()
	return detail, nil
}

// Update modifies mutable share properties for the owner.
func (s *Service) Update(ctx context.Context, accountID, shareID uuid.UUID, req api.UpdateShareRequest) (api.ShareDetail, error) {
	existing, err := s.Get(ctx, accountID, shareID)
	if err != nil {
		return api.ShareDetail{}, err
	}
	if existing.RevokedAt != nil {
		return api.ShareDetail{}, ErrExpiredOrRevoked
	}

	var cleanTitle *string
	if req.Title != nil {
		t := strings.TrimSpace(*req.Title)
		if t == "" || len(t) > 200 {
			return api.ShareDetail{}, fmt.Errorf("%w: title must be 1..200 chars", ErrInvalidInput)
		}
		cleanTitle = &t
	}

	setPassword := false
	var pwHash *string
	if req.ClearPassword != nil && *req.ClearPassword {
		setPassword = true
		pwHash = nil
	} else if req.Password != nil && *req.Password != "" {
		if len(*req.Password) < 4 || len(*req.Password) > 256 {
			return api.ShareDetail{}, fmt.Errorf("%w: password must be 4..256 characters", ErrInvalidInput)
		}
		h, err := qbcrypto.HashPassword(*req.Password)
		if err != nil {
			return api.ShareDetail{}, err
		}
		setPassword = true
		pwHash = &h
	}

	tag, err := s.pool.Exec(ctx, `
		UPDATE shares
		SET title          = COALESCE($3, title),
		    allow_download = COALESCE($4, allow_download),
		    expires_at     = COALESCE($5, expires_at),
		    password_hash  = CASE WHEN $6 THEN $7 ELSE password_hash END
		WHERE id = $1 AND owner_account_id = $2 AND revoked_at IS NULL
	`, shareID, accountID, cleanTitle, req.AllowDownload, req.ExpiresAt, setPassword, pwHash)
	if err != nil {
		return api.ShareDetail{}, err
	}
	if tag.RowsAffected() == 0 {
		return api.ShareDetail{}, ErrExpiredOrRevoked
	}
	return s.Get(ctx, accountID, shareID)
}

// Revoke immediately revokes a share link owned by accountID.
func (s *Service) Revoke(ctx context.Context, accountID, shareID uuid.UUID, ip *netip.Addr) error {
	var ownerID uuid.UUID
	err := s.pool.QueryRow(ctx, `SELECT owner_account_id FROM shares WHERE id = $1`, shareID).Scan(&ownerID)
	if errors.Is(err, pgx.ErrNoRows) {
		return ErrNotFound
	}
	if err != nil {
		return err
	}
	if ownerID != accountID {
		return ErrForbidden
	}

	if _, err := s.pool.Exec(ctx, `
		UPDATE shares SET revoked_at = COALESCE(revoked_at, NOW()) WHERE id = $1
	`, shareID); err != nil {
		return err
	}

	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &accountID,
		Action:         "share.revoked",
		TargetType:     "share",
		TargetID:       shareID.String(),
		IP:             ip,
	})
	return nil
}

// GetPublic retrieves a public share snapshot by 43-char base62 token, verifying expiry and optional password.
func (s *Service) GetPublic(ctx context.Context, rawToken string, suppliedPassword *string) (api.PublicShareResponse, error) {
	if !s.cfg.SharesEnabled {
		return api.PublicShareResponse{}, ErrDisabled
	}
	if len(rawToken) != TokenLength {
		return api.PublicShareResponse{}, ErrNotFound
	}
	tokenHash := qbcrypto.SHA256Hex([]byte(rawToken))

	var (
		title         string
		sqlText       string
		snapBytes     []byte
		pwHash        *string
		allowDownload bool
		expiresAt     *time.Time
		revokedAt     *time.Time
		createdAt     time.Time
	)
	err := s.pool.QueryRow(ctx, `
		SELECT title, sql_text, snapshot_json, password_hash, allow_download, expires_at, revoked_at, created_at
		FROM shares
		WHERE token_hash = $1
	`, tokenHash).Scan(&title, &sqlText, &snapBytes, &pwHash, &allowDownload, &expiresAt, &revokedAt, &createdAt)
	if errors.Is(err, pgx.ErrNoRows) {
		return api.PublicShareResponse{}, ErrNotFound
	}
	if err != nil {
		return api.PublicShareResponse{}, err
	}
	if revokedAt != nil || (expiresAt != nil && time.Now().UTC().After(*expiresAt)) {
		return api.PublicShareResponse{}, ErrExpiredOrRevoked
	}
	if pwHash != nil {
		if suppliedPassword == nil || *suppliedPassword == "" {
			return api.PublicShareResponse{}, ErrPasswordRequired
		}
		if len(*suppliedPassword) > 256 || !qbcrypto.VerifyPassword(*suppliedPassword, *pwHash) {
			return api.PublicShareResponse{}, ErrPasswordInvalid
		}
	}

	var snap api.ShareSnapshot
	if err := json.Unmarshal(snapBytes, &snap); err != nil {
		return api.PublicShareResponse{}, err
	}

	return api.PublicShareResponse{
		Title:         title,
		SqlText:       sqlText,
		Snapshot:      snap,
		AllowDownload: allowDownload,
		ExpiresAt:     expiresAt,
		CreatedAt:     createdAt.UTC(),
	}, nil
}

// Report records an abuse or leaked-secret report against a public share token.
func (s *Service) Report(ctx context.Context, rawToken string, req api.ReportShareRequest, ip *netip.Addr) error {
	switch req.Reason {
	case api.Abuse, api.LeakedSecret, api.Pii, api.Other:
	default:
		return fmt.Errorf("%w: unsupported report reason", ErrInvalidInput)
	}
	if req.Details != nil && len(*req.Details) > 2000 {
		return fmt.Errorf("%w: report details must be <= 2000 characters", ErrInvalidInput)
	}
	if len(rawToken) != TokenLength {
		return ErrNotFound
	}
	tokenHash := qbcrypto.SHA256Hex([]byte(rawToken))

	var shareID uuid.UUID
	err := s.pool.QueryRow(ctx, `SELECT id FROM shares WHERE token_hash = $1`, tokenHash).Scan(&shareID)
	if errors.Is(err, pgx.ErrNoRows) {
		return ErrNotFound
	}
	if err != nil {
		return err
	}

	var ipStr *string
	if ip != nil && ip.IsValid() {
		v := ip.String()
		ipStr = &v
	}
	if _, err := s.pool.Exec(ctx, `
		INSERT INTO share_reports (share_id, reason, details, reporter_ip)
		VALUES ($1, $2, $3, $4::inet)
	`, shareID, string(req.Reason), req.Details, ipStr); err != nil {
		return err
	}

	_ = s.audit.Record(ctx, audit.Event{
		Action:     "share.reported",
		TargetType: "share",
		TargetID:   shareID.String(),
		Metadata:   map[string]any{"reason": req.Reason},
		IP:         ip,
	})
	return nil
}
