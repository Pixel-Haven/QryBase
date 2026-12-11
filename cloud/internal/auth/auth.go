// Package auth handles Ed25519 access tokens, caller principals, and DPoP binding.
package auth

import (
	"context"
	"crypto/ed25519"
	"encoding/base64"
	"errors"
	"fmt"
	"net/http"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	qbcrypto "github.com/pixelhaven/qrybase/cloud/internal/crypto"
)

// AccessTokenTyp is the JWS typ header for issued Bearer access tokens.
const AccessTokenTyp = "at+jwt"

// Sentinel errors returned by device DPoP verification.
var (
	ErrDPoPInvalid = errors.New("invalid DPoP proof")
	ErrDPoPReplay  = errors.New("DPoP proof replay detected")
)

// AccessClaims are the signed JWT claims carried in OAuth2 Bearer access tokens.
type AccessClaims struct {
	Iss      string `json:"iss"`
	Aud      string `json:"aud"`
	Sub      string `json:"sub"`
	Email    string `json:"email"`
	Scope    string `json:"scope"`
	ClientID string `json:"client_id"`
	IsAdmin  bool   `json:"is_admin,omitempty"`
	AuthTime int64  `json:"auth_time"`
	Iat      int64  `json:"iat"`
	Exp      int64  `json:"exp"`
}

// Principal represents the authenticated caller extracted from a Bearer access token.
type Principal struct {
	AccountID   uuid.UUID
	Email       string
	Scope       string
	ClientID    string
	IsAdmin     bool
	AuthTime    time.Time
	RawToken    string
	DeviceID    *uuid.UUID
	KeyDeviceID *uuid.UUID
}

// HasScope reports whether the principal's granted OAuth scope includes target.
func (p Principal) HasScope(target string) bool {
	for _, s := range strings.Fields(p.Scope) {
		if s == target {
			return true
		}
	}
	return false
}

type principalCtxKey struct{}

// WithPrincipal attaches an authenticated Principal to ctx.
func WithPrincipal(ctx context.Context, p Principal) context.Context {
	return context.WithValue(ctx, principalCtxKey{}, p)
}

// FromContext retrieves the authenticated Principal from ctx.
func FromContext(ctx context.Context) (Principal, bool) {
	p, ok := ctx.Value(principalCtxKey{}).(Principal)
	return p, ok
}

// TokenService issues and verifies Ed25519 access tokens and DPoP proofs.
type TokenService struct {
	issuer string
	priv   ed25519.PrivateKey
	pub    ed25519.PublicKey
	ttl    time.Duration
	pool   *pgxpool.Pool
}

// NewTokenService builds a TokenService bound to the API origin and Ed25519 signing key.
func NewTokenService(issuer string, priv ed25519.PrivateKey, ttl time.Duration, pool *pgxpool.Pool) (*TokenService, error) {
	if len(priv) != ed25519.PrivateKeySize {
		return nil, errors.New("invalid Ed25519 signing key length")
	}
	pub, ok := priv.Public().(ed25519.PublicKey)
	if !ok || len(pub) != ed25519.PublicKeySize {
		return nil, errors.New("invalid Ed25519 signing key")
	}
	return &TokenService{
		issuer: issuer,
		priv:   priv,
		pub:    pub,
		ttl:    ttl,
		pool:   pool,
	}, nil
}

// IssueAccessToken signs a short-lived Ed25519 Bearer access token.
func (s *TokenService) IssueAccessToken(accountID uuid.UUID, email, scope, clientID string, isAdmin bool, authTime, now time.Time) (string, int, error) {
	claims := AccessClaims{
		Iss:      s.issuer,
		Aud:      "qrybase-app",
		Sub:      accountID.String(),
		Email:    email,
		Scope:    scope,
		ClientID: clientID,
		IsAdmin:  isAdmin,
		AuthTime: authTime.Unix(),
		Iat:      now.Unix(),
		Exp:      now.Add(s.ttl).Unix(),
	}
	tok, _, err := qbcrypto.SignEdDSA(s.priv, AccessTokenTyp, claims)
	if err != nil {
		return "", 0, err
	}
	return tok, int(s.ttl.Seconds()), nil
}

// VerifyBearer extracts and validates the Authorization Bearer token from r.
func (s *TokenService) VerifyBearer(r *http.Request, now time.Time) (Principal, error) {
	authz := strings.TrimSpace(r.Header.Get("Authorization"))
	if authz == "" {
		return Principal{}, errors.New("missing Authorization header")
	}
	parts := strings.SplitN(authz, " ", 2)
	if len(parts) != 2 || (!strings.EqualFold(parts[0], "Bearer") && !strings.EqualFold(parts[0], "DPoP")) {
		return Principal{}, errors.New("authorization header must use Bearer or DPoP scheme")
	}
	raw := strings.TrimSpace(parts[1])
	var claims AccessClaims
	if _, err := qbcrypto.VerifyEdDSA(raw, s.pub, AccessTokenTyp, &claims); err != nil {
		return Principal{}, err
	}
	if claims.Iss != s.issuer {
		return Principal{}, errors.New("token issuer mismatch")
	}
	if claims.Aud != "qrybase-app" {
		return Principal{}, errors.New("token audience mismatch")
	}
	if claims.Exp <= claims.Iat || claims.Iat > now.Unix()+300 {
		return Principal{}, errors.New("access token validity window invalid")
	}
	if now.Unix() >= claims.Exp {
		return Principal{}, errors.New("access token expired")
	}
	accountID, err := uuid.Parse(claims.Sub)
	if err != nil {
		return Principal{}, fmt.Errorf("invalid token sub: %w", err)
	}
	return Principal{
		AccountID: accountID,
		Email:     claims.Email,
		Scope:     claims.Scope,
		ClientID:  claims.ClientID,
		IsAdmin:   claims.IsAdmin,
		AuthTime:  time.Unix(claims.AuthTime, 0).UTC(),
		RawToken:  raw,
	}, nil
}

// VerifyDeviceDPoP verifies a DPoP header against a registered active device's DSK and prevents per-device jti replay.
func (s *TokenService) VerifyDeviceDPoP(ctx context.Context, r *http.Request, p Principal, now time.Time) (uuid.UUID, *uuid.UUID, error) {
	proof := strings.TrimSpace(r.Header.Get("DPoP"))
	if proof == "" {
		return uuid.Nil, nil, fmt.Errorf("%w: missing DPoP header", ErrDPoPInvalid)
	}
	expectedHTU := s.issuer + r.URL.EscapedPath()
	pub, claims, err := qbcrypto.VerifyDPoP(proof, r.Method, expectedHTU, p.RawToken, now)
	if err != nil {
		return uuid.Nil, nil, fmt.Errorf("%w: %w", ErrDPoPInvalid, err)
	}

	// Verify active device ownership BEFORE persisting replay nonce so bogus keys cannot bloat dpop_replay_nonces.
	dskB64 := base64.RawURLEncoding.EncodeToString(pub)
	var deviceID uuid.UUID
	var keyDeviceID *uuid.UUID
	err = s.pool.QueryRow(ctx, `
		SELECT id, key_device_id
		FROM devices
		WHERE account_id = $1 AND dsk_public_key = $2 AND revoked_at IS NULL
	`, p.AccountID, dskB64).Scan(&deviceID, &keyDeviceID)
	if errors.Is(err, pgx.ErrNoRows) {
		return uuid.Nil, nil, fmt.Errorf("%w: DPoP signing key does not match any active device for account", ErrDPoPInvalid)
	}
	if err != nil {
		return uuid.Nil, nil, fmt.Errorf("lookup DPoP device: %w", err)
	}

	// Scope replay key by (device_id, jti) hashed with SHA-256 so one device cannot DoS another's jti.
	nonceKey := qbcrypto.SHA256Hex([]byte(deviceID.String() + ":" + claims.Jti))

	// Enforce single-use replay protection using PostgreSQL NOW() consistently across INSERT and WHERE.
	tag, err := s.pool.Exec(ctx, `
		INSERT INTO dpop_replay_nonces (jti, expires_at)
		VALUES ($1, NOW() + INTERVAL '5 minutes')
		ON CONFLICT (jti) DO UPDATE
		SET expires_at = EXCLUDED.expires_at
		WHERE dpop_replay_nonces.expires_at <= NOW()
	`, nonceKey)
	if err != nil {
		return uuid.Nil, nil, fmt.Errorf("record DPoP nonce: %w", err)
	}
	if tag.RowsAffected() == 0 {
		return uuid.Nil, nil, ErrDPoPReplay
	}
	// Bounded best-effort pruning of expired nonces using SKIP LOCKED + outer expiry guard
	// so concurrent pruning can never delete a freshly refreshed active nonce under READ COMMITTED.
	_, _ = s.pool.Exec(ctx, `
		WITH expired AS (
			SELECT jti
			FROM dpop_replay_nonces
			WHERE expires_at <= NOW()
			LIMIT 256
			FOR UPDATE SKIP LOCKED
		)
		DELETE FROM dpop_replay_nonces d
		USING expired e
		WHERE d.jti = e.jti
		  AND d.expires_at <= NOW()
	`)

	return deviceID, keyDeviceID, nil
}
