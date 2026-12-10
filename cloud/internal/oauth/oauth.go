// Package oauth implements OAuth 2.0 Authorization Code + PKCE (S256),
// RFC 9207 iss authorization responses, RFC 9728 discovery metadata,
// single-use rotating refresh tokens with reuse detection, and RFC 7009 revocation.
package oauth

import (
	"context"
	"errors"
	"fmt"
	"net/netip"
	"net/url"
	"slices"
	"strings"
	"time"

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

// ValidateAuthorizeParams verifies client_id, redirect_uri, PKCE S256 challenge, and state.
func (s *Service) ValidateAuthorizeParams(clientID, redirectURI, scope, state, codeChallenge, method string) error {
	if !slices.Contains(PublicClients, clientID) {
		return ErrInvalidClient
	}
	if !isAllowedRedirectURI(clientID, redirectURI, s.cfg.PublicAccountOrigin, s.cfg.AllowDevAuth) {
		return ErrInvalidRedirectURI
	}
	scopeTokens := strings.Fields(scope)
	if len(scopeTokens) == 0 || len(state) < 8 {
		return fmt.Errorf("%w: scope and state (>=8 chars) are required", ErrInvalidRequest)
	}
	for _, tok := range scopeTokens {
		if !allowedScopes[tok] {
			return fmt.Errorf("%w: unsupported OAuth scope %q", ErrInvalidRequest, tok)
		}
	}
	if method != "S256" || len(codeChallenge) < 43 || len(codeChallenge) > 128 {
		return fmt.Errorf("%w: PKCE S256 code_challenge is required", ErrInvalidRequest)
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
	`, codeHash, accountID, clientID, redirectURI, scope, codeChallenge, authTime.UTC(), expiresAt)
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
	)
	err = tx.QueryRow(ctx, `
		SELECT account_id, client_id, redirect_uri, scope, code_challenge, auth_time, expires_at, consumed_at
		FROM oauth_auth_codes
		WHERE code_hash = $1
		FOR UPDATE
	`, codeHash).Scan(
		&accountID, &storedClient, &storedURI, &scope, &codeChallenge, &authTime, &expiresAt, &consumedAt,
	)
	if errors.Is(err, pgx.ErrNoRows) {
		return api.OAuthTokenResponse{}, ErrInvalidGrant
	}
	if err != nil {
		return api.OAuthTokenResponse{}, err
	}

	now := time.Now().UTC()
	if consumedAt != nil || now.After(expiresAt) || storedClient != clientID || storedURI != redirectURI {
		return api.OAuthTokenResponse{}, ErrInvalidGrant
	}
	if !qbcrypto.VerifyPKCES256(codeVerifier, codeChallenge) {
		return api.OAuthTokenResponse{}, ErrInvalidGrant
	}

	if _, err := tx.Exec(ctx, `UPDATE oauth_auth_codes SET consumed_at = NOW() WHERE code_hash = $1`, codeHash); err != nil {
		return api.OAuthTokenResponse{}, err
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
	if slices.Contains(strings.Fields(scope), "offline_access") {
		rawRefresh, err := qbcrypto.RandomTokenBase64URL(48)
		if err != nil {
			return api.OAuthTokenResponse{}, err
		}
		familyID := uuid.New()
		refreshHash := qbcrypto.SHA256Hex([]byte(rawRefresh))
		if _, err := tx.Exec(ctx, `
			INSERT INTO oauth_refresh_tokens (family_id, token_hash, account_id, client_id, scope, auth_time, expires_at)
			VALUES ($1, $2, $3, $4, $5, $6, $7)
		`, familyID, refreshHash, accountID, clientID, scope, authTime, now.Add(s.cfg.RefreshTokenTTL)); err != nil {
			return api.OAuthTokenResponse{}, err
		}
		refreshPtr = &rawRefresh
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

	var (
		tokenID      uuid.UUID
		familyID     uuid.UUID
		accountID    uuid.UUID
		storedClient string
		scope        string
		authTime     time.Time
		expiresAt    time.Time
		usedAt       *time.Time
		revokedAt    *time.Time
	)
	err = tx.QueryRow(ctx, `
		SELECT id, family_id, account_id, client_id, scope, auth_time, expires_at, used_at, revoked_at
		FROM oauth_refresh_tokens
		WHERE token_hash = $1
		FOR UPDATE
	`, tokHash).Scan(
		&tokenID, &familyID, &accountID, &storedClient, &scope, &authTime, &expiresAt, &usedAt, &revokedAt,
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

	if revokedAt != nil || now.After(expiresAt) || storedClient != clientID {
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
	var familyID, accountID uuid.UUID
	err := s.pool.QueryRow(ctx, `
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

	if _, err := s.pool.Exec(ctx, `
		UPDATE oauth_refresh_tokens
		SET revoked_at = COALESCE(revoked_at, NOW())
		WHERE family_id = $1
	`, familyID); err != nil {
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

func isAllowedRedirectURI(clientID, raw, accountOrigin string, allowDevAuth bool) bool {
	u, err := url.Parse(raw)
	if err != nil {
		return false
	}
	// RFC 6749 §3.1.2 forbids fragments in redirect_uri; also reject embedded userinfo.
	if u.Fragment != "" || u.User != nil {
		return false
	}
	switch {
	case (clientID == "qrybase-macos" || clientID == "qrybase-ios" ||
		clientID == "qrybase-linux" || clientID == "qrybase-windows") &&
		(u.Scheme == "dev.qrybase" || u.Scheme == "qrybase"):
		return true
	case clientID == "qrybase-portal" && accountOrigin != "":
		if ao, err := url.Parse(accountOrigin); err == nil &&
			u.Scheme == ao.Scheme && strings.EqualFold(u.Host, ao.Host) {
			return true
		}
		if allowDevAuth && u.Scheme == "http" {
			host := u.Hostname()
			return host == "127.0.0.1" || host == "::1" || host == "localhost"
		}
		return false
	case u.Scheme == "http":
		host := u.Hostname()
		return host == "127.0.0.1" || host == "::1" || host == "localhost"
	default:
		return false
	}
}
