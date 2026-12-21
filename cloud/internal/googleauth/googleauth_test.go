package googleauth_test

import (
	"context"
	"crypto"
	"crypto/rand"
	"crypto/rsa"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"errors"
	"math/big"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/pixelhaven/qrybase/cloud/internal/config"
	"github.com/pixelhaven/qrybase/cloud/internal/googleauth"
)

func signRS256JWT(t *testing.T, priv *rsa.PrivateKey, alg, kid string, payload map[string]any) string {
	t.Helper()
	hdrJSON, err := json.Marshal(map[string]any{"alg": alg, "typ": "JWT", "kid": kid})
	if err != nil {
		t.Fatalf("marshal header: %v", err)
	}
	payJSON, err := json.Marshal(payload)
	if err != nil {
		t.Fatalf("marshal payload: %v", err)
	}
	hB64 := base64.RawURLEncoding.EncodeToString(hdrJSON)
	pB64 := base64.RawURLEncoding.EncodeToString(payJSON)
	input := hB64 + "." + pB64
	digest := sha256.Sum256([]byte(input))
	sig, err := rsa.SignPKCS1v15(rand.Reader, priv, crypto.SHA256, digest[:])
	if err != nil {
		t.Fatalf("sign RS256: %v", err)
	}
	return input + "." + base64.RawURLEncoding.EncodeToString(sig)
}

func rsaPublicJWK(kid string, pub *rsa.PublicKey) map[string]any {
	eBytes := big.NewInt(int64(pub.E)).Bytes()
	return map[string]any{
		"kty": "RSA",
		"use": "sig",
		"alg": "RS256",
		"kid": kid,
		"n":   base64.RawURLEncoding.EncodeToString(pub.N.Bytes()),
		"e":   base64.RawURLEncoding.EncodeToString(eBytes),
	}
}

func TestGoogleOIDCExchangeVerifyAndKeyRotation(t *testing.T) {
	priv1, err := rsa.GenerateKey(rand.Reader, 2048)
	if err != nil {
		t.Fatalf("generate rsa key 1: %v", err)
	}
	priv2, err := rsa.GenerateKey(rand.Reader, 2048)
	if err != nil {
		t.Fatalf("generate rsa key 2: %v", err)
	}
	wrongPriv, err := rsa.GenerateKey(rand.Reader, 2048)
	if err != nil {
		t.Fatalf("generate wrong rsa key: %v", err)
	}

	const (
		clientID     = "test-client-id.apps.googleusercontent.com"
		clientSecret = "test-google-secret"
	)

	var (
		mu       sync.Mutex
		jwksKeys = []map[string]any{rsaPublicJWK("kid-1", &priv1.PublicKey)}
		nextTok  string
	)

	mockGoogle := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/certs":
			mu.Lock()
			keysCopy := append([]map[string]any(nil), jwksKeys...)
			mu.Unlock()
			w.Header().Set("Content-Type", "application/json")
			w.Header().Set("Cache-Control", "public, max-age=3600")
			_ = json.NewEncoder(w).Encode(map[string]any{"keys": keysCopy})
		case "/token":
			r.Body = http.MaxBytesReader(w, r.Body, 16*1024)
			if err := r.ParseForm(); err != nil {
				http.Error(w, "bad form", http.StatusBadRequest)
				return
			}
			if r.PostForm.Get("client_id") != clientID ||
				r.PostForm.Get("client_secret") != clientSecret ||
				r.PostForm.Get("grant_type") != "authorization_code" ||
				r.PostForm.Get("code") != "auth-code-123" ||
				r.PostForm.Get("code_verifier") != "pkce-verifier-xyz" {
				http.Error(w, "invalid_grant", http.StatusBadRequest)
				return
			}
			mu.Lock()
			tok := nextTok
			mu.Unlock()
			w.Header().Set("Content-Type", "application/json")
			_ = json.NewEncoder(w).Encode(map[string]any{"id_token": tok})
		default:
			http.NotFound(w, r)
		}
	}))
	t.Cleanup(mockGoogle.Close)

	cfg := config.Config{
		PublicAPIOrigin:         "https://api.qrybase.dev",
		GoogleOAuthClientID:     clientID,
		GoogleOAuthClientSecret: clientSecret,
		GoogleOAuthAuthURL:      mockGoogle.URL + "/auth",
		GoogleOAuthTokenURL:     mockGoogle.URL + "/token",
		GoogleOAuthJWKSURL:      mockGoogle.URL + "/certs",
	}
	client := googleauth.New(cfg)
	if client == nil {
		t.Fatal("expected non-nil googleauth client")
	}

	// Verify AuthURL parameters
	authURLStr, err := client.AuthURL("st-1", "nonce-1", "challenge-1", "alice@pixelhaven.mv")
	if err != nil {
		t.Fatalf("AuthURL failed: %v", err)
	}
	parsedAuth, err := url.Parse(authURLStr)
	if err != nil {
		t.Fatalf("parse AuthURL: %v", err)
	}
	q := parsedAuth.Query()
	if q.Get("client_id") != clientID ||
		q.Get("redirect_uri") != "https://api.qrybase.dev/oauth/google/callback" ||
		q.Get("code_challenge_method") != "S256" ||
		q.Get("nonce") != "nonce-1" ||
		q.Get("login_hint") != "alice@pixelhaven.mv" ||
		!strings.Contains(q.Get("scope"), "openid") {
		t.Fatalf("unexpected AuthURL query: %v", q)
	}

	now := time.Unix(1_800_000_000, 0).UTC()

	// Happy path
	mu.Lock()
	nextTok = signRS256JWT(t, priv1, "RS256", "kid-1", map[string]any{
		"iss":            "https://accounts.google.com",
		"sub":            "google-sub-1001",
		"aud":            clientID,
		"azp":            clientID,
		"iat":            now.Unix(),
		"exp":            now.Add(time.Hour).Unix(),
		"nonce":          "nonce-1",
		"email":          "Alice@PixelHaven.mv",
		"email_verified": true,
		"name":           "Alice Dev",
	})
	mu.Unlock()

	claims, err := client.ExchangeAndVerify(context.Background(), "auth-code-123", "pkce-verifier-xyz", "nonce-1", now)
	if err != nil {
		t.Fatalf("ExchangeAndVerify failed: %v", err)
	}
	if claims.Sub != "google-sub-1001" || claims.Email != "Alice@PixelHaven.mv" || claims.Name != "Alice Dev" || !claims.EmailVerified {
		t.Fatalf("unexpected claims: %+v", claims)
	}

	// Key rotation after 31s with kid-2 should refresh JWKS and succeed
	mu.Lock()
	jwksKeys = []map[string]any{rsaPublicJWK("kid-2", &priv2.PublicKey)}
	mu.Unlock()
	rotatedTok := signRS256JWT(t, priv2, "RS256", "kid-2", map[string]any{
		"iss":            "accounts.google.com",
		"sub":            "google-sub-2002",
		"aud":            []string{clientID, "extra-aud"},
		"azp":            clientID,
		"iat":            now.Add(35 * time.Second).Unix(),
		"exp":            now.Add(time.Hour).Unix(),
		"nonce":          "nonce-rot",
		"email":          "bob@pixelhaven.mv",
		"email_verified": true,
		"name":           "Bob",
	})
	claims2, err := client.VerifyIDToken(context.Background(), rotatedTok, "nonce-rot", now.Add(35*time.Second))
	if err != nil {
		t.Fatalf("rotated kid verify failed: %v", err)
	}
	if claims2.Sub != "google-sub-2002" {
		t.Fatalf("unexpected rotated sub: %q", claims2.Sub)
	}

	// Negative security checks
	badCases := []struct {
		name    string
		tok     string
		wantErr error
	}{
		{
			name: "forged signature",
			tok: signRS256JWT(t, wrongPriv, "RS256", "kid-2", map[string]any{
				"iss": "https://accounts.google.com", "sub": "s", "aud": clientID,
				"iat": now.Unix(), "exp": now.Add(time.Hour).Unix(), "nonce": "n", "email": "a@b.com", "email_verified": true,
			}),
			wantErr: googleauth.ErrInvalidIDToken,
		},
		{
			name: "alg none rejected",
			tok: signRS256JWT(t, priv2, "none", "kid-2", map[string]any{
				"iss": "https://accounts.google.com", "sub": "s", "aud": clientID,
				"iat": now.Unix(), "exp": now.Add(time.Hour).Unix(), "nonce": "n", "email": "a@b.com", "email_verified": true,
			}),
			wantErr: googleauth.ErrInvalidIDToken,
		},
		{
			name: "wrong issuer",
			tok: signRS256JWT(t, priv2, "RS256", "kid-2", map[string]any{
				"iss": "https://evil.example", "sub": "s", "aud": clientID,
				"iat": now.Unix(), "exp": now.Add(time.Hour).Unix(), "nonce": "n", "email": "a@b.com", "email_verified": true,
			}),
			wantErr: googleauth.ErrInvalidIDToken,
		},
		{
			name: "wrong audience",
			tok: signRS256JWT(t, priv2, "RS256", "kid-2", map[string]any{
				"iss": "https://accounts.google.com", "sub": "s", "aud": "other-client",
				"iat": now.Unix(), "exp": now.Add(time.Hour).Unix(), "nonce": "n", "email": "a@b.com", "email_verified": true,
			}),
			wantErr: googleauth.ErrInvalidIDToken,
		},
		{
			name: "expired token",
			tok: signRS256JWT(t, priv2, "RS256", "kid-2", map[string]any{
				"iss": "https://accounts.google.com", "sub": "s", "aud": clientID,
				"iat": now.Add(-2 * time.Hour).Unix(), "exp": now.Add(-time.Minute).Unix(), "nonce": "n", "email": "a@b.com", "email_verified": true,
			}),
			wantErr: googleauth.ErrInvalidIDToken,
		},
		{
			name: "nonce mismatch",
			tok: signRS256JWT(t, priv2, "RS256", "kid-2", map[string]any{
				"iss": "https://accounts.google.com", "sub": "s", "aud": clientID,
				"iat": now.Unix(), "exp": now.Add(time.Hour).Unix(), "nonce": "wrong-nonce", "email": "a@b.com", "email_verified": true,
			}),
			wantErr: googleauth.ErrInvalidIDToken,
		},
		{
			name: "unverified email rejected",
			tok: signRS256JWT(t, priv2, "RS256", "kid-2", map[string]any{
				"iss": "https://accounts.google.com", "sub": "s", "aud": clientID,
				"iat": now.Unix(), "exp": now.Add(time.Hour).Unix(), "nonce": "n", "email": "a@b.com", "email_verified": false,
			}),
			wantErr: googleauth.ErrUnverifiedMail,
		},
	}

	for _, tc := range badCases {
		t.Run(tc.name, func(t *testing.T) {
			_, err := client.VerifyIDToken(context.Background(), tc.tok, "n", now.Add(35*time.Second))
			if !errors.Is(err, tc.wantErr) {
				t.Fatalf("expected error %v, got %v", tc.wantErr, err)
			}
		})
	}
}
