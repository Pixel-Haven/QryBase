// Package oauth implements OAuth 2.0 Authorization Code + PKCE (S256),
// RFC 9207 iss authorization responses, RFC 9728 discovery metadata,
// single-use rotating refresh tokens with reuse detection, and RFC 7009 revocation.
package oauth

import (
	"context"
	"encoding/base64"
	"errors"
	"fmt"
	"net/netip"
	"net/url"
	"slices"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/pixelhaven/qrybase/cloud/internal/api"
	"github.com/pixelhaven/qrybase/cloud/internal/audit"
	"github.com/pixelhaven/qrybase/cloud/internal/auth"
	"github.com/pixelhaven/qrybase/cloud/internal/config"
	qbcrypto "github.com/pixelhaven/qrybase/cloud/internal/crypto"
)

// Sentinel errors returned by OAuth2 PKCE operations.
var (
	ErrInvalidClient      = errors.New("unknown or unauthorized OAuth client_id")
	ErrInvalidRedirectURI = errors.New("redirect_uri is not permitted for this client")
	ErrInvalidRequest     = errors.New("invalid OAuth request parameters")
	ErrInvalidGrant       = errors.New("authorization code or refresh token is invalid, expired, or revoked")
	ErrRefreshReuse       = errors.New("refresh token reuse detected; token family revoked")
)

// PublicClients lists the native and web portal QryBase public PKCE OAuth2 client IDs.
var PublicClients = []string{
	"qrybase-macos",
	"qrybase-ios",
	"qrybase-linux",
	"qrybase-windows",
	"qrybase-desktop",
	"qrybase-cli",
	"qrybase-portal",
}

// Service manages OAuth 2.0 discovery, authorization codes, and rotating refresh tokens.
type Service struct {
	pool   *pgxpool.Pool
	cfg    config.Config
	tokens *auth.TokenService
	audit  *audit.Logger
}

// New constructs an oauth Service.
func New(pool *pgxpool.Pool, cfg config.Config, tokens *auth.TokenService, auditLog *audit.Logger) *Service {
	return &Service{
		pool:   pool,
		cfg:    cfg,
		tokens: tokens,
		audit:  auditLog,
	}
}

// ProtectedResourceMetadata returns RFC 9728 protected resource metadata.
func (s *Service) ProtectedResourceMetadata() api.OAuthProtectedResourceMetadata {
	return api.OAuthProtectedResourceMetadata{
		Resource:               s.cfg.PublicAPIOrigin,
		AuthorizationServers:   []string{s.cfg.PublicAPIOrigin},
		ScopesSupported:        []string{"openid", "email", "offline_access", "app"},
		BearerMethodsSupported: []string{"header"},
	}
}

// OpenIDConfiguration returns OAuth/OIDC discovery metadata advertising RFC 9207 iss support.
func (s *Service) OpenIDConfiguration() api.OpenIdConfiguration {
	origin := s.cfg.PublicAPIOrigin
	return api.OpenIdConfiguration{
		Issuer:                        origin,
		AuthorizationEndpoint:         origin + "/oauth/authorize",
		TokenEndpoint:                 origin + "/oauth/token",
		RevocationEndpoint:            origin + "/oauth/revoke",
		JwksUri:                       origin + "/v2/entitlement-keys",
		ResponseTypesSupported:        []string{"code"},
		GrantTypesSupported:           []string{"authorization_code", "refresh_token"},
		CodeChallengeMethodsSupported: []string{"S256"},
		ScopesSupported:               []string{"openid", "email", "offline_access", "app"},
		AuthorizationResponseIssParameterSupported: true,
	}
}

var allowedScopes = map[string]bool{
	"openid":         true,
	"email":          true,
	"offline_access": true,
	"app":            true,
}

func canonicalizeScope(raw string) (string, error) {
	if raw == "" || len(raw) > 256 {
		return "", fmt.Errorf("%w: scope must be 1..256 ASCII space-delimited characters", ErrInvalidRequest)
	}
	seen := make(map[string]bool, len(allowedScopes))
	canonical := make([]string, 0, len(allowedScopes))
	for _, tok := range strings.Split(raw, " ") {
		if tok == "" {
			continue
		}
		if !allowedScopes[tok] {
			return "", fmt.Errorf("%w: unsupported OAuth scope %q", ErrInvalidRequest, tok)
		}
		if !seen[tok] {
			seen[tok] = true
			canonical = append(canonical, tok)
		}
	}
	if len(canonical) == 0 {
		return "", fmt.Errorf("%w: scope is required", ErrInvalidRequest)
	}
	return strings.Join(canonical, " "), nil
}

// ValidateAuthorizeParams verifies client_id, redirect_uri, PKCE S256 challenge, and state.
func (s *Service) ValidateAuthorizeParams(clientID, redirectURI, scope, state, codeChallenge, method string) error {
	if !slices.Contains(PublicClients, clientID) {
		return ErrInvalidClient
	}
	if !isAllowedRedirectURI(clientID, redirectURI, s.cfg.PublicAccountOrigin, s.cfg.AllowDevAuth) {
		return ErrInvalidRedirectURI
	}
	if _, err := canonicalizeScope(scope); err != nil {
		return err
	}
	if len(state) < 8 {
		return fmt.Errorf("%w: state (>=8 chars) is required", ErrInvalidRequest)
	}
	if method != "S256" || len(codeChallenge) != 43 {
		return fmt.Errorf("%w: PKCE S256 code_challenge is required", ErrInvalidRequest)
	}
	decodedChallenge, err := base64.RawURLEncoding.Strict().DecodeString(codeChallenge)
	if err != nil || len(decodedChallenge) != 32 {
		return fmt.Errorf("%w: PKCE S256 code_challenge must be a 43-char base64url SHA-256 digest", ErrInvalidRequest)
	}
	return nil
}

// IssueAuthorizationCode stores a single-use PKCE authorization code and returns the RFC 9207 callback URL.
func (s *Service) IssueAuthorizationCode(
	ctx context.Context,
	accountID uuid.UUID,
	clientID, redirectURI, scope, state, codeChallenge string,
	authTime time.Time,
) (string, string, error) {
	if err := s.ValidateAuthorizeParams(clientID, redirectURI, scope, state, codeChallenge, "S256"); err != nil {
		return "", "", err
	}
	canonicalScope, err := canonicalizeScope(scope)
	if err != nil {
		return "", "", err
	}
	var lockedAt *time.Time
	err = s.pool.QueryRow(ctx, `SELECT locked_at FROM accounts WHERE id = $1`, accountID).Scan(&lockedAt)
	if errors.Is(err, pgx.ErrNoRows) || lockedAt != nil {
		return "", "", ErrInvalidGrant
	}
	if err != nil {
		return "", "", fmt.Errorf("verify account before code issuance: %w", err)
	}
	rawCode, err := qbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		return "", "", err
	}
	codeHash := qbcrypto.SHA256Hex([]byte(rawCode))
	expiresAt := time.Now().UTC().Add(5 * time.Minute)

	_, err = s.pool.Exec(ctx, `
		INSERT INTO oauth_auth_codes (
			code_hash, account_id, client_id, redirect_uri, scope,
			code_challenge, code_challenge_method, auth_time, expires_at
		) VALUES ($1, $2, $3, $4, $5, $6, 'S256', $7, $8)
	`, codeHash, accountID, clientID, redirectURI, canonicalScope, codeChallenge, authTime.UTC(), expiresAt)
	if err != nil {
		return "", "", fmt.Errorf("store authorization code: %w", err)
	}

	u, err := url.Parse(redirectURI)
	if err != nil {
		return "", "", ErrInvalidRedirectURI
	}
	q := u.Query()
	q.Set("code", rawCode)
	q.Set("state", state)
	q.Set("iss", s.cfg.PublicAPIOrigin) // RFC 9207 mix-up protection
	u.RawQuery = q.Encode()

	return rawCode, u.String(), nil
}

// ExchangeCode validates a PKCE authorization code and mints access + rotating refresh tokens.
// Implements RFC 6749 §4.1.2 code replay family revocation and single-attempt code invalidation.
func (s *Service) ExchangeCode(
	ctx context.Context,
	clientID, rawCode, redirectURI, codeVerifier string,
	ip *netip.Addr,
) (api.OAuthTokenResponse, error) {
	if !slices.Contains(PublicClients, clientID) {
		return api.OAuthTokenResponse{}, ErrInvalidClient
	}
	if rawCode == "" || redirectURI == "" || codeVerifier == "" {
		return api.OAuthTokenResponse{}, ErrInvalidRequest
	}

	codeHash := qbcrypto.SHA256Hex([]byte(rawCode))
	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return api.OAuthTokenResponse{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var (
		accountID     uuid.UUID
		storedClient  string
		storedURI     string
		scope         string
		codeChallenge string
		authTime      time.Time
		expiresAt     time.Time
		consumedAt    *time.Time
		codeFamilyID  *uuid.UUID
	)
	err = tx.QueryRow(ctx, `
		SELECT account_id, client_id, redirect_uri, scope, code_challenge, auth_time, expires_at, consumed_at, family_id
		FROM oauth_auth_codes
		WHERE code_hash = $1
		FOR UPDATE
	`, codeHash).Scan(
		&accountID, &storedClient, &storedURI, &scope, &codeChallenge, &authTime, &expiresAt, &consumedAt, &codeFamilyID,
	)
	if errors.Is(err, pgx.ErrNoRows) {
		return api.OAuthTokenResponse{}, ErrInvalidGrant
	}
	if err != nil {
		return api.OAuthTokenResponse{}, err
	}

	now := time.Now().UTC()
	// RFC 6749 §4.1.2: replay of an already-consumed authorization code revokes its token family!
	if consumedAt != nil {
		if codeFamilyID != nil {
			if _, err := tx.Exec(ctx, `SELECT id FROM oauth_refresh_families WHERE id = $1 FOR UPDATE`, *codeFamilyID); err != nil {
				return api.OAuthTokenResponse{}, fmt.Errorf("lock replayed auth-code family: %w", err)
			}
			if _, err := tx.Exec(ctx, `UPDATE oauth_refresh_families SET revoked_at = COALESCE(revoked_at, NOW()) WHERE id = $1`, *codeFamilyID); err != nil {
				return api.OAuthTokenResponse{}, fmt.Errorf("revoke replayed auth-code family: %w", err)
			}
			if _, err := tx.Exec(ctx, `UPDATE oauth_refresh_tokens SET revoked_at = COALESCE(revoked_at, NOW()) WHERE family_id = $1`, *codeFamilyID); err != nil {
				return api.OAuthTokenResponse{}, fmt.Errorf("revoke replayed auth-code family tokens: %w", err)
			}
			if err := tx.Commit(ctx); err != nil {
				return api.OAuthTokenResponse{}, fmt.Errorf("commit replayed auth-code family revocation: %w", err)
			}
			_ = s.audit.Record(ctx, audit.Event{
				ActorAccountID: &accountID,
				Action:         "oauth.auth_code_replay_revoked",
				TargetType:     "oauth_family",
				TargetID:       codeFamilyID.String(),
				IP:             ip,
			})
		}
		return api.OAuthTokenResponse{}, ErrInvalidGrant
	}

	if now.After(expiresAt) {
		return api.OAuthTokenResponse{}, ErrInvalidGrant
	}

	// Single-attempt consumption: invalidate the code even on PKCE/client/URI mismatch to stop guessing.
	if storedClient != clientID || storedURI != redirectURI || !qbcrypto.VerifyPKCES256(codeVerifier, codeChallenge) {
		if _, err := tx.Exec(ctx, `UPDATE oauth_auth_codes SET consumed_at = NOW() WHERE code_hash = $1`, codeHash); err != nil {
			return api.OAuthTokenResponse{}, fmt.Errorf("invalidate failed auth code: %w", err)
		}
		if err := tx.Commit(ctx); err != nil {
			return api.OAuthTokenResponse{}, fmt.Errorf("commit failed auth code invalidation: %w", err)
		}
		return api.OAuthTokenResponse{}, ErrInvalidGrant
	}

	var email string
	var isAdmin bool
	var lockedAt *time.Time
	if err := tx.QueryRow(ctx, `SELECT email, is_server_admin, locked_at FROM accounts WHERE id = $1`, accountID).Scan(&email, &isAdmin, &lockedAt); err != nil {
		return api.OAuthTokenResponse{}, ErrInvalidGrant
	}
	if lockedAt != nil {
		return api.OAuthTokenResponse{}, ErrInvalidGrant
	}

	accessTok, expiresIn, err := s.tokens.IssueAccessToken(accountID, email, scope, clientID, isAdmin, authTime, now)
	if err != nil {
		return api.OAuthTokenResponse{}, err
	}

	var refreshPtr *string
	var issuedFamilyID *uuid.UUID
	if slices.Contains(strings.Fields(scope), "offline_access") {
		rawRefresh, err := qbcrypto.RandomTokenBase64URL(48)
		if err != nil {
			return api.OAuthTokenResponse{}, err
		}
		familyID := uuid.New()
		issuedFamilyID = &familyID
		refreshHash := qbcrypto.SHA256Hex([]byte(rawRefresh))
		if _, err := tx.Exec(ctx, `
			INSERT INTO oauth_refresh_families (id, account_id, client_id)
			VALUES ($1, $2, $3)
		`, familyID, accountID, clientID); err != nil {
			return api.OAuthTokenResponse{}, err
		}
		if _, err := tx.Exec(ctx, `
			INSERT INTO oauth_refresh_tokens (family_id, token_hash, account_id, client_id, scope, auth_time, expires_at)
			VALUES ($1, $2, $3, $4, $5, $6, $7)
		`, familyID, refreshHash, accountID, clientID, scope, authTime, now.Add(s.cfg.RefreshTokenTTL)); err != nil {
			return api.OAuthTokenResponse{}, err
		}
		refreshPtr = &rawRefresh
	}

	if _, err := tx.Exec(ctx, `
		UPDATE oauth_auth_codes
		SET consumed_at = NOW(), family_id = $2
		WHERE code_hash = $1
	`, codeHash, issuedFamilyID); err != nil {
		return api.OAuthTokenResponse{}, err
	}

	if err := tx.Commit(ctx); err != nil {
		return api.OAuthTokenResponse{}, err
	}

	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &accountID,
		Action:         "oauth.token_issued",
		TargetType:     "oauth_client",
		TargetID:       clientID,
		Metadata:       map[string]any{"grant_type": "authorization_code"},
		IP:             ip,
	})

	return api.OAuthTokenResponse{
		AccessToken:  accessTok,
		TokenType:    api.Bearer,
		ExpiresIn:    expiresIn,
		RefreshToken: refreshPtr,
		Scope:        scope,
	}, nil
}

// RotateRefreshToken performs single-use refresh token rotation and revokes the entire family on replay.
// Serializes on the parent oauth_refresh_families row to prevent concurrent rotation/revocation phantom races.
func (s *Service) RotateRefreshToken(
	ctx context.Context,
	clientID, rawRefreshToken string,
	ip *netip.Addr,
) (api.OAuthTokenResponse, error) {
	if !slices.Contains(PublicClients, clientID) {
		return api.OAuthTokenResponse{}, ErrInvalidClient
	}
	if rawRefreshToken == "" {
		return api.OAuthTokenResponse{}, ErrInvalidRequest
	}

	tokHash := qbcrypto.SHA256Hex([]byte(rawRefreshToken))
	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return api.OAuthTokenResponse{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	// Look up family_id first and lock the parent family row BEFORE locking token rows so
	// RotateRefreshToken and Revoke always acquire locks in identical (family -> token) order.
	var familyID uuid.UUID
	err = tx.QueryRow(ctx, `SELECT family_id FROM oauth_refresh_tokens WHERE token_hash = $1`, tokHash).Scan(&familyID)
	if errors.Is(err, pgx.ErrNoRows) {
		return api.OAuthTokenResponse{}, ErrInvalidGrant
	}
	if err != nil {
		return api.OAuthTokenResponse{}, err
	}

	var familyRevokedAt *time.Time
	if err := tx.QueryRow(ctx, `
		SELECT revoked_at FROM oauth_refresh_families WHERE id = $1 FOR UPDATE
	`, familyID).Scan(&familyRevokedAt); err != nil {
		if errors.Is(err, pgx.ErrNoRows) {
			return api.OAuthTokenResponse{}, ErrInvalidGrant
		}
		return api.OAuthTokenResponse{}, err
	}

	var (
		tokenID      uuid.UUID
		accountID    uuid.UUID
		storedClient string
		scope        string
		authTime     time.Time
		expiresAt    time.Time
		usedAt       *time.Time
		revokedAt    *time.Time
	)
	err = tx.QueryRow(ctx, `
		SELECT id, account_id, client_id, scope, auth_time, expires_at, used_at, revoked_at
		FROM oauth_refresh_tokens
		WHERE token_hash = $1
		FOR UPDATE
	`, tokHash).Scan(
		&tokenID, &accountID, &storedClient, &scope, &authTime, &expiresAt, &usedAt, &revokedAt,
	)
	if errors.Is(err, pgx.ErrNoRows) {
		return api.OAuthTokenResponse{}, ErrInvalidGrant
	}
	if err != nil {
		return api.OAuthTokenResponse{}, err
	}

	now := time.Now().UTC()
	// Reuse of an already-rotated refresh token compromises the entire family.
	if usedAt != nil {
		if _, err := tx.Exec(ctx, `
			UPDATE oauth_refresh_families
			SET revoked_at = COALESCE(revoked_at, NOW())
			WHERE id = $1
		`, familyID); err != nil {
			return api.OAuthTokenResponse{}, err
		}
		if _, err := tx.Exec(ctx, `
			UPDATE oauth_refresh_tokens
			SET revoked_at = COALESCE(revoked_at, NOW())
			WHERE family_id = $1
		`, familyID); err != nil {
			return api.OAuthTokenResponse{}, err
		}
		if err := tx.Commit(ctx); err != nil {
			return api.OAuthTokenResponse{}, err
		}
		_ = s.audit.Record(ctx, audit.Event{
			ActorAccountID: &accountID,
			Action:         "oauth.refresh_reuse_revoked",
			TargetType:     "oauth_family",
			TargetID:       familyID.String(),
			IP:             ip,
		})
		return api.OAuthTokenResponse{}, ErrRefreshReuse
	}

	if familyRevokedAt != nil || revokedAt != nil || now.After(expiresAt) || storedClient != clientID {
		return api.OAuthTokenResponse{}, ErrInvalidGrant
	}

	var email string
	var isAdmin bool
	var lockedAt *time.Time
	if err := tx.QueryRow(ctx, `SELECT email, is_server_admin, locked_at FROM accounts WHERE id = $1`, accountID).Scan(&email, &isAdmin, &lockedAt); err != nil {
		return api.OAuthTokenResponse{}, ErrInvalidGrant
	}
	if lockedAt != nil {
		return api.OAuthTokenResponse{}, ErrInvalidGrant
	}

	if _, err := tx.Exec(ctx, `UPDATE oauth_refresh_tokens SET used_at = NOW() WHERE id = $1`, tokenID); err != nil {
		return api.OAuthTokenResponse{}, err
	}

	nextRefresh, err := qbcrypto.RandomTokenBase64URL(48)
	if err != nil {
		return api.OAuthTokenResponse{}, err
	}
	nextHash := qbcrypto.SHA256Hex([]byte(nextRefresh))
	if _, err := tx.Exec(ctx, `
		INSERT INTO oauth_refresh_tokens (family_id, token_hash, account_id, client_id, scope, auth_time, expires_at)
		VALUES ($1, $2, $3, $4, $5, $6, $7)
	`, familyID, nextHash, accountID, clientID, scope, authTime, now.Add(s.cfg.RefreshTokenTTL)); err != nil {
		return api.OAuthTokenResponse{}, err
	}

	accessTok, expiresIn, err := s.tokens.IssueAccessToken(accountID, email, scope, clientID, isAdmin, authTime, now)
	if err != nil {
		return api.OAuthTokenResponse{}, err
	}

	if err := tx.Commit(ctx); err != nil {
		return api.OAuthTokenResponse{}, err
	}

	return api.OAuthTokenResponse{
		AccessToken:  accessTok,
		TokenType:    api.Bearer,
		ExpiresIn:    expiresIn,
		RefreshToken: &nextRefresh,
		Scope:        scope,
	}, nil
}

// Revoke revokes a refresh token and its entire family per RFC 7009 (idempotent).
func (s *Service) Revoke(ctx context.Context, rawToken string, ip *netip.Addr) error {
	if strings.TrimSpace(rawToken) == "" {
		return ErrInvalidRequest
	}
	tokHash := qbcrypto.SHA256Hex([]byte(rawToken))

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var familyID, accountID uuid.UUID
	err = tx.QueryRow(ctx, `
		SELECT family_id, account_id
		FROM oauth_refresh_tokens
		WHERE token_hash = $1
	`, tokHash).Scan(&familyID, &accountID)
	if errors.Is(err, pgx.ErrNoRows) {
		return nil // RFC 7009: revoking unknown token succeeds silently.
	}
	if err != nil {
		return err
	}

	if _, err := tx.Exec(ctx, `
		UPDATE oauth_refresh_families
		SET revoked_at = COALESCE(revoked_at, NOW())
		WHERE id = $1
	`, familyID); err != nil {
		return err
	}
	if _, err := tx.Exec(ctx, `
		UPDATE oauth_refresh_tokens
		SET revoked_at = COALESCE(revoked_at, NOW())
		WHERE family_id = $1
	`, familyID); err != nil {
		return err
	}
	if err := tx.Commit(ctx); err != nil {
		return err
	}

	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &accountID,
		Action:         "oauth.family_revoked",
		TargetType:     "oauth_family",
		TargetID:       familyID.String(),
		IP:             ip,
	})
	return nil
}

func isAllowedPortalPath(p string) bool {
	switch p {
	case "", "/", "/portal", "/portal.html", "/oauth/callback", "/callback":
		return true
	default:
		return false
	}
}

func isAllowedRedirectURI(clientID, raw, accountOrigin string, allowDevAuth bool) bool {
	// RFC 6749 §3.1.2 forbids fragments (including trailing '#') and whitespace/control characters;
	// reject invalid UTF-8 and overlong URIs before PostgreSQL persistence.
	if raw == "" || len(raw) > 2048 || !utf8.ValidString(raw) || strings.ContainsAny(raw, "#\r\n\t \\") {
		return false
	}
	u, err := url.Parse(raw)
	if err != nil {
		return false
	}
	if u.Fragment != "" || u.User != nil {
		return false
	}
	switch clientID {
	case "qrybase-portal":
		if accountOrigin != "" {
			if ao, err := url.Parse(accountOrigin); err == nil &&
				strings.EqualFold(u.Scheme, ao.Scheme) &&
				strings.EqualFold(u.Host, ao.Host) &&
				isAllowedPortalPath(u.Path) {
				return true
			}
		}
		if allowDevAuth && strings.EqualFold(u.Scheme, "http") {
			host := strings.ToLower(u.Hostname())
			return (host == "127.0.0.1" || host == "::1" || host == "localhost") && isAllowedPortalPath(u.Path)
		}
		return false
	case "qrybase-macos", "qrybase-ios", "qrybase-linux", "qrybase-windows", "qrybase-desktop":
		if u.Scheme == "dev.qrybase" {
			return u.Host == "" && u.Opaque == "" && (u.Path == "/oauth/callback" || u.Path == "/callback")
		}
		if u.Scheme == "qrybase" {
			return (u.Host == "oauth" && u.Path == "/callback") || (u.Host == "" && u.Path == "/oauth/callback")
		}
		if strings.EqualFold(u.Scheme, "http") {
			host := strings.ToLower(u.Hostname())
			return host == "127.0.0.1" || host == "::1" || host == "localhost"
		}
		return false
	case "qrybase-cli":
		if strings.EqualFold(u.Scheme, "http") {
			host := strings.ToLower(u.Hostname())
			return host == "127.0.0.1" || host == "::1" || host == "localhost"
		}
		return false
	default:
		return false
	}
}
