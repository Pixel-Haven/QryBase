// Package googleauth implements server-side Google OIDC Authorization Code + PKCE (S256)
// token exchange and RS256 ID token cryptographic verification against Google's JWKS.
package googleauth

import (
	"context"
	"crypto"
	"crypto/rsa"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"math/big"
	"net/http"
	"net/url"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/pixelhaven/qrybase/cloud/internal/config"
)

// CanonicalIssuer is the canonical OIDC issuer stored in account_identities for Google Sign-In.
const CanonicalIssuer = "https://accounts.google.com"

const (
	defaultAuthURL  = "https://accounts.google.com/o/oauth2/v2/auth"
	defaultTokenURL = "https://oauth2.googleapis.com/token" //nolint:gosec // public Google OAuth2 token endpoint URL, not a credential
	defaultJWKSURL  = "https://www.googleapis.com/oauth2/v3/certs"
)

// Sentinel errors returned during Google OIDC verification.
var (
	ErrTokenExchange  = errors.New("google token exchange failed")
	ErrInvalidIDToken = errors.New("invalid google id_token")
	ErrUnverifiedMail = errors.New("google account email is not verified")
)

// Claims contains verified identity claims extracted from a Google OIDC ID token.
type Claims struct {
	Sub           string
	Email         string
	Name          string
	EmailVerified bool
}

// Client handles Google OAuth 2.0 / OIDC authorization URLs, code exchange, and JWKS verification.
type Client struct {
	clientID     string
	clientSecret string
	authURL      string
	tokenURL     string
	jwksURL      string
	redirectURI  string
	httpClient   *http.Client

	mu         sync.RWMutex
	keys       map[string]*rsa.PublicKey
	keysExpiry time.Time
	lastFetch  time.Time
}

// New constructs a Google OIDC client from configuration, returning nil when Google Sign-In is disabled.
func New(cfg config.Config) *Client {
	if !cfg.GoogleOAuthEnabled() {
		return nil
	}
	authURL := strings.TrimSpace(cfg.GoogleOAuthAuthURL)
	if authURL == "" {
		authURL = defaultAuthURL
	}
	tokenURL := strings.TrimSpace(cfg.GoogleOAuthTokenURL)
	if tokenURL == "" {
		tokenURL = defaultTokenURL
	}
	jwksURL := strings.TrimSpace(cfg.GoogleOAuthJWKSURL)
	if jwksURL == "" {
		jwksURL = defaultJWKSURL
	}
	return &Client{
		clientID:     cfg.GoogleOAuthClientID,
		clientSecret: cfg.GoogleOAuthClientSecret,
		authURL:      authURL,
		tokenURL:     tokenURL,
		jwksURL:      jwksURL,
		redirectURI:  strings.TrimRight(cfg.PublicAPIOrigin, "/") + "/oauth/google/callback",
		httpClient: &http.Client{
			Timeout: 10 * time.Second,
			CheckRedirect: func(_ *http.Request, _ []*http.Request) error {
				return http.ErrUseLastResponse
			},
		},
	}
}

// RedirectURI returns the configured callback URL registered with Google Cloud Console.
func (c *Client) RedirectURI() string {
	return c.redirectURI
}

// AuthURL builds a Google OIDC authorization URL with PKCE (S256), CSRF state, and OIDC nonce.
func (c *Client) AuthURL(state, nonce, codeChallenge, loginHint string) (string, error) {
	u, err := url.Parse(c.authURL)
	if err != nil {
		return "", fmt.Errorf("parse google auth url: %w", err)
	}
	q := u.Query()
	q.Set("client_id", c.clientID)
	q.Set("redirect_uri", c.redirectURI)
	q.Set("response_type", "code")
	q.Set("scope", "openid email profile")
	q.Set("state", state)
	q.Set("nonce", nonce)
	q.Set("code_challenge", codeChallenge)
	q.Set("code_challenge_method", "S256")
	q.Set("prompt", "select_account")
	if hint := strings.TrimSpace(loginHint); hint != "" && len(hint) <= 254 && strings.Contains(hint, "@") {
		q.Set("login_hint", hint)
	}
	u.RawQuery = q.Encode()
	return u.String(), nil
}

type tokenResponse struct {
	IDToken string `json:"id_token"`
	Error   string `json:"error"`
}

// ExchangeAndVerify exchanges a Google authorization code with PKCE verifier and verifies the RS256 ID token.
func (c *Client) ExchangeAndVerify(ctx context.Context, code, codeVerifier, expectedNonce string, now time.Time) (Claims, error) {
	if strings.TrimSpace(code) == "" || strings.TrimSpace(codeVerifier) == "" || strings.TrimSpace(expectedNonce) == "" {
		return Claims{}, fmt.Errorf("%w: missing code, verifier, or nonce", ErrTokenExchange)
	}

	form := url.Values{}
	form.Set("grant_type", "authorization_code")
	form.Set("code", code)
	form.Set("client_id", c.clientID)
	form.Set("client_secret", c.clientSecret)
	form.Set("redirect_uri", c.redirectURI)
	form.Set("code_verifier", codeVerifier)

	req, err := http.NewRequestWithContext(ctx, http.MethodPost, c.tokenURL, strings.NewReader(form.Encode()))
	if err != nil {
		return Claims{}, fmt.Errorf("%w: build request: %w", ErrTokenExchange, err)
	}
	req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	req.Header.Set("Accept", "application/json")

	resp, err := c.httpClient.Do(req)
	if err != nil {
		return Claims{}, fmt.Errorf("%w: request failed: %w", ErrTokenExchange, err)
	}
	defer func() { _ = resp.Body.Close() }()

	body, err := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if err != nil {
		return Claims{}, fmt.Errorf("%w: read response: %w", ErrTokenExchange, err)
	}
	if resp.StatusCode != http.StatusOK {
		return Claims{}, fmt.Errorf("%w: status %d", ErrTokenExchange, resp.StatusCode)
	}

	var tok tokenResponse
	if err := json.Unmarshal(body, &tok); err != nil {
		return Claims{}, fmt.Errorf("%w: decode response: %w", ErrTokenExchange, err)
	}
	if strings.TrimSpace(tok.IDToken) == "" {
		return Claims{}, fmt.Errorf("%w: missing id_token", ErrTokenExchange)
	}

	return c.VerifyIDToken(ctx, tok.IDToken, expectedNonce, now)
}

type jwtHeader struct {
	Alg string `json:"alg"`
	Kid string `json:"kid"`
}

type stringOrSlice []string

func (s *stringOrSlice) UnmarshalJSON(data []byte) error {
	var single string
	if err := json.Unmarshal(data, &single); err == nil {
		*s = []string{single}
		return nil
	}
	var multi []string
	if err := json.Unmarshal(data, &multi); err != nil {
		return err
	}
	*s = multi
	return nil
}

type idTokenClaims struct {
	Iss           string        `json:"iss"`
	Sub           string        `json:"sub"`
	Aud           stringOrSlice `json:"aud"`
	Azp           string        `json:"azp"`
	Exp           int64         `json:"exp"`
	Iat           int64         `json:"iat"`
	Nbf           int64         `json:"nbf"`
	Nonce         string        `json:"nonce"`
	Email         string        `json:"email"`
	EmailVerified bool          `json:"email_verified"`
	Name          string        `json:"name"`
}

// VerifyIDToken validates a Google RS256 OIDC ID token signature and required OIDC Core claims.
func (c *Client) VerifyIDToken(ctx context.Context, rawToken, expectedNonce string, now time.Time) (Claims, error) {
	parts := strings.Split(rawToken, ".")
	if len(parts) != 3 {
		return Claims{}, fmt.Errorf("%w: malformed JWT", ErrInvalidIDToken)
	}

	hdrBytes, err := base64.RawURLEncoding.DecodeString(parts[0])
	if err != nil {
		return Claims{}, fmt.Errorf("%w: invalid JWT header encoding", ErrInvalidIDToken)
	}
	var hdr jwtHeader
	if err := json.Unmarshal(hdrBytes, &hdr); err != nil {
		return Claims{}, fmt.Errorf("%w: invalid JWT header JSON", ErrInvalidIDToken)
	}
	if hdr.Alg != "RS256" || strings.TrimSpace(hdr.Kid) == "" {
		return Claims{}, fmt.Errorf("%w: unsupported algorithm or missing kid", ErrInvalidIDToken)
	}

	sigBytes, err := base64.RawURLEncoding.DecodeString(parts[2])
	if err != nil {
		return Claims{}, fmt.Errorf("%w: invalid JWT signature encoding", ErrInvalidIDToken)
	}

	pubKey, err := c.publicKeyForKID(ctx, hdr.Kid, now)
	if err != nil {
		return Claims{}, fmt.Errorf("%w: resolve signing key: %w", ErrInvalidIDToken, err)
	}

	signingInput := parts[0] + "." + parts[1]
	digest := sha256.Sum256([]byte(signingInput))
	if err := rsa.VerifyPKCS1v15(pubKey, crypto.SHA256, digest[:], sigBytes); err != nil {
		return Claims{}, fmt.Errorf("%w: RS256 signature verification failed", ErrInvalidIDToken)
	}

	payloadBytes, err := base64.RawURLEncoding.DecodeString(parts[1])
	if err != nil {
		return Claims{}, fmt.Errorf("%w: invalid JWT payload encoding", ErrInvalidIDToken)
	}
	var parsed idTokenClaims
	if err := json.Unmarshal(payloadBytes, &parsed); err != nil {
		return Claims{}, fmt.Errorf("%w: invalid JWT payload JSON", ErrInvalidIDToken)
	}

	if parsed.Iss != CanonicalIssuer && parsed.Iss != "accounts.google.com" {
		return Claims{}, fmt.Errorf("%w: unexpected issuer", ErrInvalidIDToken)
	}
	if !slices.Contains(parsed.Aud, c.clientID) {
		return Claims{}, fmt.Errorf("%w: audience mismatch", ErrInvalidIDToken)
	}
	if (len(parsed.Aud) > 1 || parsed.Azp != "") && parsed.Azp != c.clientID {
		return Claims{}, fmt.Errorf("%w: authorized party mismatch", ErrInvalidIDToken)
	}
	if parsed.Exp <= 0 || now.After(time.Unix(parsed.Exp, 0).Add(30*time.Second)) {
		return Claims{}, fmt.Errorf("%w: token expired", ErrInvalidIDToken)
	}
	if parsed.Iat <= 0 || time.Unix(parsed.Iat, 0).After(now.Add(60*time.Second)) {
		return Claims{}, fmt.Errorf("%w: invalid issued-at time", ErrInvalidIDToken)
	}
	if parsed.Nbf > 0 && time.Unix(parsed.Nbf, 0).After(now.Add(30*time.Second)) {
		return Claims{}, fmt.Errorf("%w: token not yet valid", ErrInvalidIDToken)
	}
	if parsed.Nonce == "" || subtle.ConstantTimeCompare([]byte(parsed.Nonce), []byte(expectedNonce)) != 1 {
		return Claims{}, fmt.Errorf("%w: nonce mismatch", ErrInvalidIDToken)
	}
	if strings.TrimSpace(parsed.Sub) == "" || strings.TrimSpace(parsed.Email) == "" {
		return Claims{}, fmt.Errorf("%w: missing subject or email", ErrInvalidIDToken)
	}
	if !parsed.EmailVerified {
		return Claims{}, ErrUnverifiedMail
	}

	return Claims{
		Sub:           strings.TrimSpace(parsed.Sub),
		Email:         strings.TrimSpace(parsed.Email),
		Name:          strings.TrimSpace(parsed.Name),
		EmailVerified: true,
	}, nil
}

type jwksDocument struct {
	Keys []jwkKey `json:"keys"`
}

type jwkKey struct {
	Kty string `json:"kty"`
	Use string `json:"use"`
	Alg string `json:"alg"`
	Kid string `json:"kid"`
	N   string `json:"n"`
	E   string `json:"e"`
}

func (c *Client) publicKeyForKID(ctx context.Context, kid string, now time.Time) (*rsa.PublicKey, error) {
	c.mu.RLock()
	if c.keys != nil && now.Before(c.keysExpiry) {
		if key, ok := c.keys[kid]; ok {
			c.mu.RUnlock()
			return key, nil
		}
	}
	canForceRefresh := c.keys == nil || !now.Before(c.keysExpiry) || now.Sub(c.lastFetch) >= 30*time.Second
	c.mu.RUnlock()

	if !canForceRefresh {
		return nil, fmt.Errorf("unknown Google signing key %q", kid)
	}

	if err := c.refreshJWKS(ctx, now); err != nil {
		return nil, err
	}

	c.mu.RLock()
	defer c.mu.RUnlock()
	if key, ok := c.keys[kid]; ok {
		return key, nil
	}
	return nil, fmt.Errorf("unknown Google signing key %q", kid)
}

func (c *Client) refreshJWKS(ctx context.Context, now time.Time) error {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, c.jwksURL, nil)
	if err != nil {
		return fmt.Errorf("build jwks request: %w", err)
	}
	req.Header.Set("Accept", "application/json")

	resp, err := c.httpClient.Do(req)
	if err != nil {
		return fmt.Errorf("fetch google jwks: %w", err)
	}
	defer func() { _ = resp.Body.Close() }()

	if resp.StatusCode != http.StatusOK {
		return fmt.Errorf("google jwks status %d", resp.StatusCode)
	}
	body, err := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if err != nil {
		return fmt.Errorf("read google jwks: %w", err)
	}

	var doc jwksDocument
	if err := json.Unmarshal(body, &doc); err != nil {
		return fmt.Errorf("decode google jwks: %w", err)
	}

	parsed := make(map[string]*rsa.PublicKey, len(doc.Keys))
	for _, k := range doc.Keys {
		if k.Kty != "RSA" || k.Kid == "" {
			continue
		}
		if k.Use != "" && k.Use != "sig" {
			continue
		}
		if k.Alg != "" && k.Alg != "RS256" {
			continue
		}
		pub, err := parseRSAJWK(k.N, k.E)
		if err != nil {
			continue
		}
		parsed[k.Kid] = pub
	}
	if len(parsed) == 0 {
		return errors.New("google jwks contained no valid RSA signing keys")
	}

	ttl := parseCacheMaxAge(resp.Header.Get("Cache-Control"))
	c.mu.Lock()
	c.keys = parsed
	c.lastFetch = now
	c.keysExpiry = now.Add(ttl)
	c.mu.Unlock()
	return nil
}

func parseRSAJWK(nB64, eB64 string) (*rsa.PublicKey, error) {
	nBytes, err := base64.RawURLEncoding.DecodeString(nB64)
	if err != nil || len(nBytes) == 0 {
		return nil, errors.New("invalid RSA modulus")
	}
	eBytes, err := base64.RawURLEncoding.DecodeString(eB64)
	if err != nil || len(eBytes) == 0 || len(eBytes) > 4 {
		return nil, errors.New("invalid RSA exponent")
	}
	n := new(big.Int).SetBytes(nBytes)
	if n.BitLen() < 2048 {
		return nil, errors.New("RSA modulus too small")
	}
	var e int
	for _, b := range eBytes {
		e = (e << 8) | int(b)
	}
	if e < 3 || e%2 == 0 {
		return nil, errors.New("invalid RSA exponent value")
	}
	return &rsa.PublicKey{N: n, E: e}, nil
}

func parseCacheMaxAge(header string) time.Duration {
	const (
		defaultTTL = time.Hour
		minTTL     = 5 * time.Minute
		maxTTL     = 24 * time.Hour
	)
	for _, part := range strings.Split(header, ",") {
		part = strings.TrimSpace(strings.ToLower(part))
		if strings.HasPrefix(part, "max-age=") {
			secs, err := strconv.Atoi(strings.TrimPrefix(part, "max-age="))
			if err == nil && secs > 0 {
				d := time.Duration(secs) * time.Second
				if d < minTTL {
					return minTTL
				}
				if d > maxTTL {
					return maxTTL
				}
				return d
			}
		}
	}
	return defaultTTL
}
