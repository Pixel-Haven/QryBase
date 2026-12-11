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
	"runtime"
	"strings"
	"sync"
	"time"
	"unicode/utf8"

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
	MaxSnapshotBytes    = 8 * 1024 * 1024 // 8 MiB
	MaxSQLTextBytes     = 1024 * 1024     // 1 MiB
	MaxColumns          = 100
	TokenLength         = 43
	MaxPasswordLen      = 128
	MaxReportDetailsLen = 1000
	pwFailWindow        = 10 * time.Minute
	pwFailMaxPerIP      = 8
	pwFailMaxPerToken   = 30
)

// Sentinel errors returned by hosted share operations.
var (
	ErrDisabled            = errors.New("hosted share links are disabled on this server")
	ErrNotFound            = errors.New("share link not found")
	ErrForbidden           = errors.New("not authorized to access this share")
	ErrLimitReached        = errors.New("active share link quota reached")
	ErrPayloadTooLarge     = errors.New("share snapshot exceeds 8 MiB or column/row limit")
	ErrInvalidInput        = errors.New("invalid share request")
	ErrExpiredOrRevoked    = errors.New("share link has expired or been revoked")
	ErrPasswordRequired    = errors.New("share link requires X-Share-Password header")
	ErrPasswordInvalid     = errors.New("invalid share password")
	ErrPasswordRateLimited = errors.New("too many failed password attempts; retry later")
)

type pwFailBucket struct {
	count int
	reset time.Time
}

// Service manages hosted share snapshots.
type Service struct {
	pool     *pgxpool.Pool
	cfg      config.Config
	audit    *audit.Logger
	argonSem chan struct{}

	pwMu        sync.Mutex
	tokFailures map[string]*pwFailBucket
	ipFailures  map[string]*pwFailBucket
	pwLastSweep time.Time

	reportMu        sync.Mutex
	reportSeen      map[string]time.Time
	reportLastSweep time.Time
}

// New constructs a shares Service.
func New(pool *pgxpool.Pool, cfg config.Config, auditLog *audit.Logger) *Service {
	workers := runtime.NumCPU()
	if workers < 2 {
		workers = 2
	}
	return &Service{
		pool:        pool,
		cfg:         cfg,
		audit:       auditLog,
		argonSem:    make(chan struct{}, workers),
		tokFailures: make(map[string]*pwFailBucket),
		ipFailures:  make(map[string]*pwFailBucket),
		reportSeen:  make(map[string]time.Time),
	}
}

func (s *Service) acquireArgon(ctx context.Context) error {
	select {
	case s.argonSem <- struct{}{}:
		return nil
	case <-ctx.Done():
		return ctx.Err()
	}
}

func (s *Service) releaseArgon() {
	<-s.argonSem
}

func ipRateKey(ip *netip.Addr) string {
	if ip == nil || !ip.IsValid() {
		return ""
	}
	a := ip.WithZone("").Unmap()
	if a.Is6() {
		return netip.PrefixFrom(a, 64).Masked().String()
	}
	return a.String()
}

// reservePasswordAttempt atomically checks and reserves a rate-limit slot BEFORE running Argon2id,
// preventing concurrent brute-force bursts from bypassing pwFailMaxPerIP / pwFailMaxPerToken.
// Per-token lockouts are isolated from per-IP entries and NEVER randomly evicted (fail-closed at cap).
func (s *Service) reservePasswordAttempt(tokenHash string, ip *netip.Addr, now time.Time) bool {
	const hardCap = 20_000
	s.pwMu.Lock()
	defer s.pwMu.Unlock()

	if (len(s.tokFailures) >= 10_000 || len(s.ipFailures) >= 10_000) && now.Sub(s.pwLastSweep) >= 30*time.Second ||
		len(s.tokFailures) >= hardCap || len(s.ipFailures) >= hardCap {
		s.pwLastSweep = now
		for k, b := range s.tokFailures {
			if now.After(b.reset) {
				delete(s.tokFailures, k)
			}
		}
		for k, b := range s.ipFailures {
			if now.After(b.reset) {
				delete(s.ipFailures, k)
			}
		}
	}

	tokBucket, tokExists := s.tokFailures[tokenHash]
	if tokExists && !now.After(tokBucket.reset) && tokBucket.count >= pwFailMaxPerToken {
		return false
	}
	// Fail closed rather than evicting active per-token brute-force lockouts.
	if (!tokExists || now.After(tokBucket.reset)) && len(s.tokFailures) >= hardCap {
		return false
	}

	ipKey := ""
	if normIP := ipRateKey(ip); normIP != "" {
		ipKey = tokenHash + ":" + normIP
		if b, ok := s.ipFailures[ipKey]; ok && !now.After(b.reset) && b.count >= pwFailMaxPerIP {
			return false
		}
		if _, exists := s.ipFailures[ipKey]; !exists && len(s.ipFailures) >= hardCap {
			// Deterministically evict only unlocked per-IP buckets with earliest reset; fail closed if all locked.
			var evictKey string
			var earliest time.Time
			for k, b := range s.ipFailures {
				if b.count >= pwFailMaxPerIP {
					continue
				}
				if evictKey == "" || b.reset.Before(earliest) {
					evictKey = k
					earliest = b.reset
				}
			}
			if evictKey == "" {
				return false
			}
			delete(s.ipFailures, evictKey)
		}
	}

	if !tokExists || now.After(tokBucket.reset) {
		s.tokFailures[tokenHash] = &pwFailBucket{count: 1, reset: now.Add(pwFailWindow)}
	} else {
		tokBucket.count++
	}
	if ipKey != "" {
		if b, ok := s.ipFailures[ipKey]; !ok || now.After(b.reset) {
			s.ipFailures[ipKey] = &pwFailBucket{count: 1, reset: now.Add(pwFailWindow)}
		} else {
			b.count++
		}
	}
	return true
}

func (s *Service) releasePasswordAttempt(tokenHash string, ip *netip.Addr, now time.Time) {
	s.pwMu.Lock()
	defer s.pwMu.Unlock()
	if b, ok := s.tokFailures[tokenHash]; ok && !now.After(b.reset) && b.count > 0 {
		b.count--
		if b.count == 0 {
			delete(s.tokFailures, tokenHash)
		}
	}
	if normIP := ipRateKey(ip); normIP != "" {
		ipKey := tokenHash + ":" + normIP
		if b, ok := s.ipFailures[ipKey]; ok && !now.After(b.reset) && b.count > 0 {
			b.count--
			if b.count == 0 {
				delete(s.ipFailures, ipKey)
			}
		}
	}
}

func (s *Service) allowReport(shareID uuid.UUID, ip *netip.Addr, now time.Time) bool {
	const hardCap = 20_000
	s.reportMu.Lock()
	defer s.reportMu.Unlock()
	if (len(s.reportSeen) >= 10_000 && now.Sub(s.reportLastSweep) >= 30*time.Second) || len(s.reportSeen) >= hardCap {
		s.reportLastSweep = now
		for k, exp := range s.reportSeen {
			if now.After(exp) {
				delete(s.reportSeen, k)
			}
		}
	}
	actor := ipRateKey(ip)
	if actor == "" {
		actor = "anon"
	}
	key := shareID.String() + ":" + actor
	if exp, ok := s.reportSeen[key]; ok && !now.After(exp) {
		return false
	}
	// Fail closed if the active 1-hour deduplication table is completely saturated (never randomly evict).
	if len(s.reportSeen) >= hardCap {
		return false
	}
	s.reportSeen[key] = now.Add(time.Hour)
	return true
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
	var maxLinksPtr *int
	if s.cfg.ShareMaxLinks > 0 {
		maxLinks := s.cfg.ShareMaxLinks
		maxLinksPtr = &maxLinks
	}
	return api.ShareLimitsResponse{
		Enabled:          s.cfg.SharesEnabled,
		ActiveLinks:      active,
		MaxLinks:         maxLinksPtr,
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
	if title == "" || utf8.RuneCountInString(title) > 200 {
		return api.ShareCreatedResponse{}, fmt.Errorf("%w: title must be 1..200 chars", ErrInvalidInput)
	}
	if len(req.SqlText) > MaxSQLTextBytes {
		return api.ShareCreatedResponse{}, fmt.Errorf("%w: sql_text exceeds 1 MiB limit", ErrPayloadTooLarge)
	}
	if req.Snapshot.Columns == nil {
		req.Snapshot.Columns = []api.ShareColumn{}
	}
	if req.Snapshot.Rows == nil {
		req.Snapshot.Rows = [][]any{}
	}
	if req.Snapshot.RowCount != nil && *req.Snapshot.RowCount < 0 {
		return api.ShareCreatedResponse{}, fmt.Errorf("%w: snapshot row_count must be >= 0", ErrInvalidInput)
	}
	if len(req.Snapshot.Columns) > MaxColumns {
		return api.ShareCreatedResponse{}, fmt.Errorf("%w: snapshot exceeds %d columns", ErrPayloadTooLarge, MaxColumns)
	}
	if len(req.Snapshot.Rows) > s.cfg.ShareMaxRows {
		return api.ShareCreatedResponse{}, fmt.Errorf("%w: snapshot exceeds %d rows", ErrPayloadTooLarge, s.cfg.ShareMaxRows)
	}
	for _, row := range req.Snapshot.Rows {
		if row == nil {
			return api.ShareCreatedResponse{}, fmt.Errorf("%w: snapshot rows must be arrays, not null", ErrInvalidInput)
		}
		if len(row) > MaxColumns {
			return api.ShareCreatedResponse{}, fmt.Errorf("%w: snapshot row exceeds %d columns", ErrPayloadTooLarge, MaxColumns)
		}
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

	// Fast pre-check before spending Argon2id CPU/RAM when caller is already at quota.
	if s.cfg.ShareMaxLinks > 0 {
		var preActive int
		if err := s.pool.QueryRow(ctx, `
			SELECT COUNT(*)
			FROM shares
			WHERE owner_account_id = $1 AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at > NOW())
		`, accountID).Scan(&preActive); err != nil {
			return api.ShareCreatedResponse{}, err
		}
		if preActive >= s.cfg.ShareMaxLinks {
			return api.ShareCreatedResponse{}, ErrLimitReached
		}
	}

	rawToken, err := qbcrypto.RandomBase62(TokenLength)
	if err != nil {
		return api.ShareCreatedResponse{}, err
	}
	tokenHash := qbcrypto.SHA256Hex([]byte(rawToken))

	var pwHash *string
	if req.Password != nil {
		if len(*req.Password) < 4 || len(*req.Password) > MaxPasswordLen {
			return api.ShareCreatedResponse{}, fmt.Errorf("%w: password must be 4..%d characters", ErrInvalidInput, MaxPasswordLen)
		}
		if err := s.acquireArgon(ctx); err != nil {
			return api.ShareCreatedResponse{}, err
		}
		h, hashErr := qbcrypto.HashPassword(*req.Password)
		s.releaseArgon()
		if hashErr != nil {
			return api.ShareCreatedResponse{}, hashErr
		}
		pwHash = &h
	}

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return api.ShareCreatedResponse{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	// Serialize share creation per account with FOR NO KEY UPDATE (compatible with FK FOR KEY SHARE locks).
	if _, err := tx.Exec(ctx, `SELECT id FROM accounts WHERE id = $1 FOR NO KEY UPDATE`, accountID); err != nil {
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
	if req.TeamId != nil {
		var memberExists int
		err := tx.QueryRow(ctx, `
			SELECT 1 FROM team_members
			WHERE team_id = $1 AND account_id = $2
			FOR SHARE
		`, *req.TeamId, accountID).Scan(&memberExists)
		if errors.Is(err, pgx.ErrNoRows) {
			return api.ShareCreatedResponse{}, ErrForbidden
		}
		if err != nil {
			return api.ShareCreatedResponse{}, err
		}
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

// Get returns full share metadata and snapshot for the owner (uniform 404 for non-owners).
func (s *Service) Get(ctx context.Context, accountID, shareID uuid.UUID) (api.ShareDetail, error) {
	var (
		detail    api.ShareDetail
		snapBytes []byte
	)
	err := s.pool.QueryRow(ctx, `
		SELECT id, team_id, title, sql_text, snapshot_json,
		       password_hash IS NOT NULL, allow_download, expires_at, revoked_at, created_at
		FROM shares
		WHERE id = $1 AND owner_account_id = $2
	`, shareID, accountID).Scan(
		&detail.ShareId, &detail.TeamId, &detail.Title, &detail.SqlText, &snapBytes,
		&detail.PasswordProtected, &detail.AllowDownload, &detail.ExpiresAt, &detail.RevokedAt, &detail.CreatedAt,
	)
	if errors.Is(err, pgx.ErrNoRows) {
		return api.ShareDetail{}, ErrNotFound
	}
	if err != nil {
		return api.ShareDetail{}, err
	}
	if err := json.Unmarshal(snapBytes, &detail.Snapshot); err != nil {
		return api.ShareDetail{}, err
	}
	detail.CreatedAt = detail.CreatedAt.UTC()
	return detail, nil
}

// Update modifies mutable share properties for the owner.
func (s *Service) Update(ctx context.Context, accountID, shareID uuid.UUID, req api.UpdateShareRequest, ip *netip.Addr) (api.ShareDetail, error) {
	if !s.cfg.SharesEnabled {
		return api.ShareDetail{}, ErrDisabled
	}
	now := time.Now().UTC()

	// Validate all request inputs BEFORE any DB read or Argon2id hashing.
	var cleanTitle *string
	if req.Title != nil {
		t := strings.TrimSpace(*req.Title)
		if t == "" || utf8.RuneCountInString(t) > 200 {
			return api.ShareDetail{}, fmt.Errorf("%w: title must be 1..200 chars", ErrInvalidInput)
		}
		cleanTitle = &t
	}
	if req.ExpiresAt != nil {
		exp := req.ExpiresAt.UTC()
		if !exp.After(now) || exp.After(now.Add(8760*time.Hour)) {
			return api.ShareDetail{}, fmt.Errorf("%w: expires_at must be in the future and within 365 days", ErrInvalidInput)
		}
		req.ExpiresAt = &exp
	}
	if req.ClearPassword != nil && *req.ClearPassword && req.Password != nil {
		return api.ShareDetail{}, fmt.Errorf("%w: cannot specify both clear_password and password", ErrInvalidInput)
	}
	if req.Password != nil && (len(*req.Password) < 4 || len(*req.Password) > MaxPasswordLen) {
		return api.ShareDetail{}, fmt.Errorf("%w: password must be 4..%d characters", ErrInvalidInput, MaxPasswordLen)
	}

	// Lightweight metadata check (avoids detoasting/unmarshaling 8 MiB snapshot_json on invalid/revoked shares).
	var existingExp, existingRev *time.Time
	err := s.pool.QueryRow(ctx, `
		SELECT expires_at, revoked_at
		FROM shares
		WHERE id = $1 AND owner_account_id = $2
	`, shareID, accountID).Scan(&existingExp, &existingRev)
	if errors.Is(err, pgx.ErrNoRows) {
		return api.ShareDetail{}, ErrNotFound
	}
	if err != nil {
		return api.ShareDetail{}, err
	}
	if existingRev != nil || (existingExp != nil && now.After(*existingExp)) {
		return api.ShareDetail{}, ErrExpiredOrRevoked
	}

	setPassword := false
	var pwHash *string
	if req.ClearPassword != nil && *req.ClearPassword {
		setPassword = true
		pwHash = nil
	} else if req.Password != nil {
		if err := s.acquireArgon(ctx); err != nil {
			return api.ShareDetail{}, err
		}
		h, hashErr := qbcrypto.HashPassword(*req.Password)
		s.releaseArgon()
		if hashErr != nil {
			return api.ShareDetail{}, hashErr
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
		WHERE id = $1 AND owner_account_id = $2
		  AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at > NOW())
	`, shareID, accountID, cleanTitle, req.AllowDownload, req.ExpiresAt, setPassword, pwHash)
	if err != nil {
		return api.ShareDetail{}, err
	}
	if tag.RowsAffected() == 0 {
		return api.ShareDetail{}, ErrExpiredOrRevoked
	}
	updated, err := s.Get(ctx, accountID, shareID)
	if err != nil {
		return api.ShareDetail{}, err
	}
	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &accountID,
		Action:         "share.updated",
		TargetType:     "share",
		TargetID:       shareID.String(),
		Metadata: map[string]any{
			"password_changed":   setPassword,
			"password_protected": updated.PasswordProtected,
			"allow_download":     updated.AllowDownload,
		},
		IP: ip,
	})
	return updated, nil
}

// Revoke immediately revokes a share link owned by accountID (uniform 404 for non-owners).
func (s *Service) Revoke(ctx context.Context, accountID, shareID uuid.UUID, ip *netip.Addr) error {
	tag, err := s.pool.Exec(ctx, `
		UPDATE shares
		SET revoked_at = COALESCE(revoked_at, NOW())
		WHERE id = $1 AND owner_account_id = $2
	`, shareID, accountID)
	if err != nil {
		return err
	}
	if tag.RowsAffected() == 0 {
		return ErrNotFound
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

// GetPublic retrieves a public share snapshot by 43-char base62 token, verifying expiry,
// Argon2id concurrency cap, password brute-force throttling, and optional password.
func (s *Service) GetPublic(ctx context.Context, rawToken string, suppliedPassword *string, ip *netip.Addr) (api.PublicShareResponse, error) {
	if !s.cfg.SharesEnabled {
		return api.PublicShareResponse{}, ErrDisabled
	}
	if len(rawToken) != TokenLength {
		return api.PublicShareResponse{}, ErrNotFound
	}
	tokenHash := qbcrypto.SHA256Hex([]byte(rawToken))

	// Fetch lightweight metadata FIRST so unauthenticated/wrong-password probes never read 8 MiB snapshots.
	var (
		shareID       uuid.UUID
		title         string
		pwHash        *string
		allowDownload bool
		expiresAt     *time.Time
		revokedAt     *time.Time
		createdAt     time.Time
	)
	err := s.pool.QueryRow(ctx, `
		SELECT id, title, password_hash, allow_download, expires_at, revoked_at, created_at
		FROM shares
		WHERE token_hash = $1
	`, tokenHash).Scan(&shareID, &title, &pwHash, &allowDownload, &expiresAt, &revokedAt, &createdAt)
	if errors.Is(err, pgx.ErrNoRows) {
		return api.PublicShareResponse{}, ErrNotFound
	}
	if err != nil {
		return api.PublicShareResponse{}, err
	}
	now := time.Now().UTC()
	if revokedAt != nil || (expiresAt != nil && now.After(*expiresAt)) {
		return api.PublicShareResponse{}, ErrExpiredOrRevoked
	}
	if pwHash != nil {
		if suppliedPassword == nil || *suppliedPassword == "" {
			return api.PublicShareResponse{}, ErrPasswordRequired
		}
		if !s.reservePasswordAttempt(tokenHash, ip, now) {
			return api.PublicShareResponse{}, ErrPasswordRateLimited
		}
		if len(*suppliedPassword) > MaxPasswordLen {
			return api.PublicShareResponse{}, ErrPasswordInvalid
		}
		if err := s.acquireArgon(ctx); err != nil {
			s.releasePasswordAttempt(tokenHash, ip, now)
			return api.PublicShareResponse{}, err
		}
		ok := qbcrypto.VerifyPassword(*suppliedPassword, *pwHash)
		s.releaseArgon()
		if !ok {
			return api.PublicShareResponse{}, ErrPasswordInvalid
		}
		s.releasePasswordAttempt(tokenHash, ip, now)
	}

	var (
		sqlText   string
		snapBytes []byte
	)
	if err := s.pool.QueryRow(ctx, `
		SELECT sql_text, snapshot_json
		FROM shares
		WHERE id = $1 AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at > NOW())
	`, shareID).Scan(&sqlText, &snapBytes); err != nil {
		if errors.Is(err, pgx.ErrNoRows) {
			return api.PublicShareResponse{}, ErrExpiredOrRevoked
		}
		return api.PublicShareResponse{}, err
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

// Report records an abuse or leaked-secret report against an active public share token.
func (s *Service) Report(ctx context.Context, rawToken string, req api.ReportShareRequest, ip *netip.Addr) error {
	if !s.cfg.SharesEnabled {
		return ErrDisabled
	}
	switch req.Reason {
	case api.Abuse, api.LeakedSecret, api.Pii, api.Other:
	default:
		return fmt.Errorf("%w: unsupported report reason", ErrInvalidInput)
	}
	if req.Details != nil && utf8.RuneCountInString(*req.Details) > MaxReportDetailsLen {
		return fmt.Errorf("%w: report details must be <= %d characters", ErrInvalidInput, MaxReportDetailsLen)
	}
	if len(rawToken) != TokenLength {
		return ErrNotFound
	}
	tokenHash := qbcrypto.SHA256Hex([]byte(rawToken))

	var shareID uuid.UUID
	var expiresAt, revokedAt *time.Time
	err := s.pool.QueryRow(ctx, `
		SELECT id, expires_at, revoked_at FROM shares WHERE token_hash = $1
	`, tokenHash).Scan(&shareID, &expiresAt, &revokedAt)
	if errors.Is(err, pgx.ErrNoRows) {
		return ErrNotFound
	}
	if err != nil {
		return err
	}
	if revokedAt != nil || (expiresAt != nil && time.Now().UTC().After(*expiresAt)) {
		return ErrExpiredOrRevoked
	}
	if !s.allowReport(shareID, ip, time.Now().UTC()) {
		return nil
	}

	var ipStr *string
	if ip != nil && ip.IsValid() {
		v := ip.WithZone("").Unmap().String()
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
