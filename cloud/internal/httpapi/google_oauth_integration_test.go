package httpapi_test

import (
	"context"
	"crypto"
	"crypto/ed25519"
	"crypto/rand"
	"crypto/rsa"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"io"
	"log/slog"
	"math/big"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/pixelhaven/qrybase/cloud/internal/config"
	qbcrypto "github.com/pixelhaven/qrybase/cloud/internal/crypto"
	"github.com/pixelhaven/qrybase/cloud/internal/httpapi"
	"github.com/pixelhaven/qrybase/cloud/migrations"
)

func signTestGoogleIDToken(t *testing.T, priv *rsa.PrivateKey, kid string, payload map[string]any) string {
	t.Helper()
	hdrJSON, _ := json.Marshal(map[string]any{"alg": "RS256", "typ": "JWT", "kid": kid})
	payJSON, _ := json.Marshal(payload)
	in := base64.RawURLEncoding.EncodeToString(hdrJSON) + "." + base64.RawURLEncoding.EncodeToString(payJSON)
	d := sha256.Sum256([]byte(in))
	sig, err := rsa.SignPKCS1v15(rand.Reader, priv, crypto.SHA256, d[:])
	if err != nil {
		t.Fatalf("sign rs256: %v", err)
	}
	return in + "." + base64.RawURLEncoding.EncodeToString(sig)
}

func doTestHTTP(
	t *testing.T,
	client *http.Client,
	method, rawURL string,
	form url.Values,
	bearer string,
	cookies ...*http.Cookie,
) *http.Response {
	t.Helper()
	var body io.Reader
	if form != nil {
		body = strings.NewReader(form.Encode())
	}
	req, err := http.NewRequestWithContext(t.Context(), method, rawURL, body)
	if err != nil {
		t.Fatalf("build request %s %s: %v", method, rawURL, err)
	}
	if form != nil {
		req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	}
	if bearer != "" {
		req.Header.Set("Authorization", "Bearer "+bearer)
	}
	for _, c := range cookies {
		if c != nil {
			req.AddCookie(c)
		}
	}
	resp, err := client.Do(req)
	if err != nil {
		t.Fatalf("execute %s %s: %v", method, rawURL, err)
	}
	return resp
}

func TestGoogleSignInEndToEndPKCECSRFAndLinking(t *testing.T) {
	dbURL := os.Getenv("TEST_DATABASE_URL")
	if dbURL == "" {
		t.Skip("TEST_DATABASE_URL not set; skipping live PostgreSQL 18 Google OAuth integration test")
	}

	ctx := context.Background()
	pool, err := pgxpool.New(ctx, dbURL)
	if err != nil {
		t.Fatalf("connect test postgres: %v", err)
	}
	t.Cleanup(pool.Close)

	if _, err := migrations.Up(ctx, pool); err != nil {
		t.Fatalf("apply PG18 migrations: %v", err)
	}
	if _, err := pool.Exec(ctx, `
		TRUNCATE accounts, account_identities, account_passwords, bootstrap_claims, oauth_auth_codes,
		         oauth_upstream_states, oauth_refresh_families, oauth_refresh_tokens,
		         devices, organizations, organization_members, organization_invitations,
		         teams, team_members, team_invitations, sync_scopes, sync_records,
		         sync_stopped_devices, sync_stopped_org_devices, idempotency_keys, dpop_replay_nonces, shares, share_reports, audit_events
		RESTART IDENTITY CASCADE
	`); err != nil {
		t.Fatalf("clean test tables: %v", err)
	}

	googleKey, err := rsa.GenerateKey(rand.Reader, 2048)
	if err != nil {
		t.Fatalf("generate mock google key: %v", err)
	}
	const (
		googleClientID     = "qrybase-test-google.apps.googleusercontent.com"
		googleClientSecret = "qrybase-test-google-secret" //nolint:gosec // synthetic test fixture
	)

	var (
		mu            sync.Mutex
		expectedChal  string
		expectedNonce string
		issueEmail    = "google.user@pixelhaven.mv"
		issueName     = "Google User"
		issueSub      = "google-sub-9991"
	)

	mockGoogle := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/certs":
			eBytes := big.NewInt(int64(googleKey.E)).Bytes()
			w.Header().Set("Content-Type", "application/json")
			_ = json.NewEncoder(w).Encode(map[string]any{
				"keys": []map[string]any{{
					"kty": "RSA", "use": "sig", "alg": "RS256", "kid": "g-kid-1",
					"n": base64.RawURLEncoding.EncodeToString(googleKey.N.Bytes()),
					"e": base64.RawURLEncoding.EncodeToString(eBytes),
				}},
			})
		case "/token":
			r.Body = http.MaxBytesReader(w, r.Body, 16*1024)
			_ = r.ParseForm()
			mu.Lock()
			chal := expectedChal
			nonce := expectedNonce
			email := issueEmail
			name := issueName
			sub := issueSub
			mu.Unlock()
			if r.PostForm.Get("client_id") != googleClientID ||
				r.PostForm.Get("client_secret") != googleClientSecret ||
				!qbcrypto.VerifyPKCES256(r.PostForm.Get("code_verifier"), chal) {
				http.Error(w, "invalid_grant", http.StatusBadRequest)
				return
			}
			now := time.Now().UTC()
			idTok := signTestGoogleIDToken(t, googleKey, "g-kid-1", map[string]any{
				"iss":            "https://accounts.google.com",
				"sub":            sub,
				"aud":            googleClientID,
				"azp":            googleClientID,
				"iat":            now.Unix(),
				"exp":            now.Add(10 * time.Minute).Unix(),
				"nonce":          nonce,
				"email":          email,
				"email_verified": true,
				"name":           name,
			})
			w.Header().Set("Content-Type", "application/json")
			_ = json.NewEncoder(w).Encode(map[string]any{"id_token": idTok})
		default:
			http.NotFound(w, r)
		}
	}))
	t.Cleanup(mockGoogle.Close)

	_, signingPriv, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatalf("generate ed25519 key: %v", err)
	}

	var (
		ts  *httptest.Server
		srv *httpapi.Server
	)
	ts = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		srv.Handler().ServeHTTP(w, r)
	}))
	t.Cleanup(ts.Close)

	cfg := config.Config{
		Profile:                 config.ProfileSaas,
		ListenAddr:              ":0",
		DatabaseURL:             dbURL,
		PublicAPIOrigin:         ts.URL,
		PublicShareOrigin:       ts.URL,
		PublicAccountOrigin:     ts.URL,
		SigningPrivateKey:       signingPriv,
		ClientIPMode:            config.ClientIPModeNone,
		PasswordSync:            true,
		HistorySync:             true,
		SharesEnabled:           true,
		ShareMaxLinks:           50,
		ShareMaxRows:            1000,
		RateLimitPerMinute:      300,
		AccessTokenTTL:          15 * time.Minute,
		RefreshTokenTTL:         24 * time.Hour,
		StepUpWindow:            5 * time.Minute,
		GoogleOAuthClientID:     googleClientID,
		GoogleOAuthClientSecret: googleClientSecret,
		GoogleOAuthAuthURL:      mockGoogle.URL + "/auth",
		GoogleOAuthTokenURL:     mockGoogle.URL + "/token",
		GoogleOAuthJWKSURL:      mockGoogle.URL + "/certs",
	}
	srv, err = httpapi.NewServer(cfg, pool, slog.New(slog.NewJSONHandler(io.Discard, nil)))
	if err != nil {
		t.Fatalf("new server: %v", err)
	}

	noRedirect := &http.Client{
		CheckRedirect: func(*http.Request, []*http.Request) error {
			return http.ErrUseLastResponse
		},
	}

	// 1. /v2/auth/providers advertises google=true
	resp := doTestHTTP(t, noRedirect, http.MethodGet, ts.URL+"/v2/auth/providers", nil, "")
	var prov struct {
		Password bool `json:"password"`
		Google   bool `json:"google"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&prov); err != nil {
		t.Fatalf("decode providers: %v", err)
	}
	_ = resp.Body.Close()
	if !prov.Password || !prov.Google {
		t.Fatalf("expected password=true, google=true; got %+v", prov)
	}

	// 2. /oauth/authorize HTML includes "Continue with Google" link
	clientVerifier := "client-pkce-verifier-012345678901234567890123456789"
	clientChallenge := qbcrypto.SHA256Base64URL([]byte(clientVerifier))
	portalRedirect := ts.URL + "/portal"
	authQS := url.Values{
		"response_type":         {"code"},
		"client_id":             {"qrybase-portal"},
		"redirect_uri":          {portalRedirect},
		"scope":                 {"openid email offline_access app"},
		"state":                 {"client-state-1234"},
		"code_challenge":        {clientChallenge},
		"code_challenge_method": {"S256"},
	}
	resp = doTestHTTP(t, noRedirect, http.MethodGet, ts.URL+"/oauth/authorize?"+authQS.Encode(), nil, "")
	htmlBytes, _ := io.ReadAll(resp.Body)
	_ = resp.Body.Close()
	if resp.StatusCode != http.StatusOK || !strings.Contains(string(htmlBytes), "/oauth/google/start?") {
		t.Fatalf("expected Google sign-in button in /oauth/authorize HTML (status=%d)", resp.StatusCode)
	}

	// 3. Direct shortcut (?provider=google) redirects to mock Google & sets HttpOnly qb_google_tx cookie
	authQS.Set("provider", "google")
	resp = doTestHTTP(t, noRedirect, http.MethodGet, ts.URL+"/oauth/authorize?"+authQS.Encode(), nil, "")
	_ = resp.Body.Close()
	if resp.StatusCode != http.StatusFound {
		t.Fatalf("expected 302 redirect to Google, got %d", resp.StatusCode)
	}
	loc, err := url.Parse(resp.Header.Get("Location"))
	if err != nil || !strings.HasPrefix(loc.String(), mockGoogle.URL+"/auth") {
		t.Fatalf("unexpected Google redirect location: %q", resp.Header.Get("Location"))
	}
	googleState := loc.Query().Get("state")
	mu.Lock()
	expectedChal = loc.Query().Get("code_challenge")
	expectedNonce = loc.Query().Get("nonce")
	mu.Unlock()

	var txCookie *http.Cookie
	for _, c := range resp.Cookies() {
		if c.Name == "qb_google_tx" {
			txCookie = c
		}
	}
	if txCookie == nil || !txCookie.HttpOnly {
		t.Fatalf("expected HttpOnly qb_google_tx cookie, got %v", resp.Cookies())
	}

	// 4. Login CSRF defense: callback WITHOUT cookie fails with 400 and does NOT burn victim's state
	cbURL := ts.URL + "/oauth/google/callback?state=" + url.QueryEscape(googleState) + "&code=google-code-ok"
	csrfResp := doTestHTTP(t, noRedirect, http.MethodGet, cbURL, nil, "")
	_ = csrfResp.Body.Close()
	if csrfResp.StatusCode != http.StatusBadRequest {
		t.Fatalf("expected 400 on missing browser binding cookie, got %d", csrfResp.StatusCode)
	}

	// 5. Legitimate callback WITH cookie succeeds and redirects to portal with RFC 9207 iss + QryBase PKCE code
	cbResp := doTestHTTP(t, noRedirect, http.MethodGet, cbURL, nil, "", txCookie)
	_ = cbResp.Body.Close()
	if cbResp.StatusCode != http.StatusFound {
		t.Fatalf("expected 302 back to portal, got %d", cbResp.StatusCode)
	}
	portalCB, err := url.Parse(cbResp.Header.Get("Location"))
	if err != nil {
		t.Fatalf("parse portal callback: %v", err)
	}
	qbCode := portalCB.Query().Get("code")
	if qbCode == "" || portalCB.Query().Get("state") != "client-state-1234" || portalCB.Query().Get("iss") != ts.URL {
		t.Fatalf("unexpected portal callback URL: %s", portalCB.String())
	}

	// 6. Replay defense: replaying the same Google callback fails with 400
	replayResp := doTestHTTP(t, noRedirect, http.MethodGet, cbURL, nil, "", txCookie)
	_ = replayResp.Body.Close()
	if replayResp.StatusCode != http.StatusBadRequest {
		t.Fatalf("expected 400 on replayed Google callback, got %d", replayResp.StatusCode)
	}

	// 7. Exchange QryBase PKCE code for bearer token and hit authenticated /v2/orgs
	tokForm := url.Values{
		"grant_type":    {"authorization_code"},
		"client_id":     {"qrybase-portal"},
		"code":          {qbCode},
		"redirect_uri":  {portalRedirect},
		"code_verifier": {clientVerifier},
	}
	tokResp := doTestHTTP(t, noRedirect, http.MethodPost, ts.URL+"/oauth/token", tokForm, "")
	var tokOut struct {
		AccessToken string `json:"access_token"`
	}
	if err := json.NewDecoder(tokResp.Body).Decode(&tokOut); err != nil {
		t.Fatalf("decode token: %v", err)
	}
	_ = tokResp.Body.Close()
	if tokResp.StatusCode != http.StatusOK || tokOut.AccessToken == "" {
		t.Fatalf("expected 200 with access_token, got %d", tokResp.StatusCode)
	}

	orgsResp := doTestHTTP(t, noRedirect, http.MethodGet, ts.URL+"/v2/orgs", nil, tokOut.AccessToken)
	_ = orgsResp.Body.Close()
	if orgsResp.StatusCode != http.StatusOK {
		t.Fatalf("expected 200 on /v2/orgs with Google-minted token, got %d", orgsResp.StatusCode)
	}

	// 8. Account linking: pre-existing password account with same verified email links cleanly to same account_id
	existingAcc, err := srv.Identity().RegisterWithPassword(ctx, "linked@pixelhaven.mv", "Linked User", "SuperSecurePassword123!", nil)
	if err != nil {
		t.Fatalf("register password account: %v", err)
	}
	mu.Lock()
	issueEmail = "linked@pixelhaven.mv"
	issueName = "Linked User"
	issueSub = "google-sub-linked-1"
	mu.Unlock()

	resp2 := doTestHTTP(t, noRedirect, http.MethodGet, ts.URL+"/oauth/authorize?"+authQS.Encode(), nil, "")
	_ = resp2.Body.Close()
	loc2, _ := url.Parse(resp2.Header.Get("Location"))
	mu.Lock()
	expectedChal = loc2.Query().Get("code_challenge")
	expectedNonce = loc2.Query().Get("nonce")
	mu.Unlock()
	var txCookie2 *http.Cookie
	for _, c := range resp2.Cookies() {
		if c.Name == "qb_google_tx" {
			txCookie2 = c
		}
	}
	cbResp2 := doTestHTTP(t, noRedirect, http.MethodGet, ts.URL+"/oauth/google/callback?state="+url.QueryEscape(loc2.Query().Get("state"))+"&code=g2", nil, "", txCookie2)
	_ = cbResp2.Body.Close()
	if cbResp2.StatusCode != http.StatusFound {
		t.Fatalf("expected 302 on linked callback, got %d", cbResp2.StatusCode)
	}

	var linkedAccountID string
	if err := pool.QueryRow(ctx, `SELECT account_id::text FROM account_identities WHERE issuer = 'https://accounts.google.com' AND subject = 'google-sub-linked-1'`).Scan(&linkedAccountID); err != nil {
		t.Fatalf("lookup linked identity: %v", err)
	}
	if linkedAccountID != existingAcc.ID.String() {
		t.Fatalf("expected Google identity linked to existing account %s, got %s", existingAcc.ID, linkedAccountID)
	}

	// 9. User cancellation at Google (?error=access_denied) redirects cleanly with RFC 9207 error
	resp3 := doTestHTTP(t, noRedirect, http.MethodGet, ts.URL+"/oauth/authorize?"+authQS.Encode(), nil, "")
	_ = resp3.Body.Close()
	loc3, _ := url.Parse(resp3.Header.Get("Location"))
	var txCookie3 *http.Cookie
	for _, c := range resp3.Cookies() {
		if c.Name == "qb_google_tx" {
			txCookie3 = c
		}
	}
	cancelResp := doTestHTTP(t, noRedirect, http.MethodGet, ts.URL+"/oauth/google/callback?state="+url.QueryEscape(loc3.Query().Get("state"))+"&error=access_denied", nil, "", txCookie3)
	_ = cancelResp.Body.Close()
	cancelLoc, _ := url.Parse(cancelResp.Header.Get("Location"))
	if cancelResp.StatusCode != http.StatusFound || cancelLoc.Query().Get("error") != "access_denied" || cancelLoc.Query().Get("state") != "client-state-1234" {
		t.Fatalf("unexpected cancel redirect (%d): %s", cancelResp.StatusCode, cancelLoc.String())
	}
}
