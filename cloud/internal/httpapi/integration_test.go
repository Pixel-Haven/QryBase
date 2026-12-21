package httpapi_test

import (
	"bytes"
	"context"
	"crypto/ed25519"
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"strings"
	"testing"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5/pgxpool"
	openapi_types "github.com/oapi-codegen/runtime/types"

	"github.com/pixelhaven/qrybase/cloud/internal/api"
	"github.com/pixelhaven/qrybase/cloud/internal/config"
	qbcrypto "github.com/pixelhaven/qrybase/cloud/internal/crypto"
	"github.com/pixelhaven/qrybase/cloud/internal/entitlements"
	"github.com/pixelhaven/qrybase/cloud/internal/httpapi"
	"github.com/pixelhaven/qrybase/cloud/migrations"
)

type testEnv struct {
	t      *testing.T
	pool   *pgxpool.Pool
	server *httpapi.Server
	ts     *httptest.Server
	cfg    config.Config
}

type httpResult struct {
	Status  int
	Headers http.Header
	Body    []byte
}

func setupPostgresEnv(t *testing.T, profile config.Profile, rateLimit int) *testEnv {
	t.Helper()
	dbURL := strings.TrimSpace(os.Getenv("TEST_DATABASE_URL"))
	if dbURL == "" {
		t.Skip("TEST_DATABASE_URL not set; skipping live PostgreSQL 18 integration test")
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
		TRUNCATE accounts, account_identities, bootstrap_claims, oauth_auth_codes, oauth_upstream_states,
		         oauth_refresh_families, oauth_refresh_tokens,
		         devices, organizations, organization_members, organization_invitations,
		         teams, team_members, team_invitations, sync_scopes, sync_records,
		         sync_stopped_devices, sync_stopped_org_devices, idempotency_keys, dpop_replay_nonces, shares, share_reports, audit_events
		RESTART IDENTITY CASCADE
	`); err != nil {
		t.Fatalf("clean test tables: %v", err)
	}

	_, priv, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatalf("generate signing key: %v", err)
	}

	cfg := config.Config{
		Profile:            profile,
		ListenAddr:         ":0",
		DatabaseURL:        dbURL,
		PublicAPIOrigin:    "https://placeholder.local",
		PublicShareOrigin:  "https://share.placeholder.local",
		SigningPrivateKey:  priv,
		ClientIPMode:       config.ClientIPModeNone,
		PasswordSync:       true,
		HistorySync:        true,
		SharesEnabled:      true,
		ShareMaxLinks:      50,
		ShareMaxRows:       1000,
		RateLimitPerMinute: rateLimit,
		AccessTokenTTL:     15 * time.Minute,
		RefreshTokenTTL:    24 * time.Hour,
		StepUpWindow:       5 * time.Minute,
		AllowDevAuth:       true,
	}

	logger := slog.New(slog.NewJSONHandler(io.Discard, nil))
	var ts *httptest.Server
	var srv *httpapi.Server

	ts = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		srv.Handler().ServeHTTP(w, r)
	}))
	t.Cleanup(ts.Close)

	cfg.PublicAPIOrigin = ts.URL
	cfg.PublicShareOrigin = ts.URL
	srv, err = httpapi.NewServer(cfg, pool, logger)
	if err != nil {
		t.Fatalf("new server: %v", err)
	}

	return &testEnv{t: t, pool: pool, server: srv, ts: ts, cfg: cfg}
}

func (e *testEnv) postForm(path string, form url.Values) httpResult {
	e.t.Helper()
	req, err := http.NewRequestWithContext(context.Background(), http.MethodPost, e.ts.URL+path, strings.NewReader(form.Encode()))
	if err != nil {
		e.t.Fatalf("new form request: %v", err)
	}
	req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		e.t.Fatalf("POST %s: %v", path, err)
	}
	defer func() { _ = resp.Body.Close() }()
	raw, _ := io.ReadAll(resp.Body)
	return httpResult{Status: resp.StatusCode, Headers: resp.Header.Clone(), Body: raw}
}

func (e *testEnv) signInPKCE(email string) (api.OAuthTokenResponse, string) {
	e.t.Helper()
	verifier := "qrybase-pkce-verifier-0123456789abcdefghijklmnopqrstuvwxyz"
	challenge := qbcrypto.SHA256Base64URL([]byte(verifier))
	redirectURI := "http://127.0.0.1:49152/callback"

	client := &http.Client{
		CheckRedirect: func(*http.Request, []*http.Request) error {
			return http.ErrUseLastResponse
		},
	}

	q := url.Values{
		"response_type":         {"code"},
		"client_id":             {"qrybase-macos"},
		"redirect_uri":          {redirectURI},
		"scope":                 {"openid email offline_access app"},
		"state":                 {"state-token-12345"},
		"code_challenge":        {challenge},
		"code_challenge_method": {"S256"},
		"login_hint":            {email},
	}
	req, err := http.NewRequestWithContext(context.Background(), http.MethodGet, e.ts.URL+"/oauth/authorize?"+q.Encode(), nil)
	if err != nil {
		e.t.Fatalf("new authorize request: %v", err)
	}
	resp, err := client.Do(req)
	if err != nil {
		e.t.Fatalf("GET /oauth/authorize: %v", err)
	}
	defer func() { _ = resp.Body.Close() }()
	if resp.StatusCode != http.StatusFound {
		body, _ := io.ReadAll(resp.Body)
		e.t.Fatalf("expected 302 from /oauth/authorize, got %d: %s", resp.StatusCode, string(body))
	}

	loc, err := url.Parse(resp.Header.Get("Location"))
	if err != nil {
		e.t.Fatalf("parse Location header: %v", err)
	}
	if loc.Query().Get("iss") != e.ts.URL {
		e.t.Fatalf("RFC 9207 iss mismatch: got %q, want %q", loc.Query().Get("iss"), e.ts.URL)
	}
	if loc.Query().Get("state") != "state-token-12345" {
		e.t.Fatalf("state mismatch")
	}
	code := loc.Query().Get("code")
	if code == "" {
		e.t.Fatal("missing authorization code")
	}

	tokRes := e.postForm("/oauth/token", url.Values{
		"grant_type":    {"authorization_code"},
		"client_id":     {"qrybase-macos"},
		"code":          {code},
		"redirect_uri":  {redirectURI},
		"code_verifier": {verifier},
	})
	if tokRes.Status != http.StatusOK {
		e.t.Fatalf("expected 200 from /oauth/token, got %d: %s", tokRes.Status, string(tokRes.Body))
	}
	var out api.OAuthTokenResponse
	if err := json.Unmarshal(tokRes.Body, &out); err != nil {
		e.t.Fatalf("decode token response: %v", err)
	}
	return out, code
}

func (e *testEnv) doJSON(method, path, bearer string, headers map[string]string, body any) httpResult {
	e.t.Helper()
	var reader io.Reader
	if body != nil {
		b, err := json.Marshal(body)
		if err != nil {
			e.t.Fatalf("marshal body: %v", err)
		}
		reader = bytes.NewReader(b)
	}
	req, err := http.NewRequestWithContext(context.Background(), method, e.ts.URL+path, reader)
	if err != nil {
		e.t.Fatalf("new request: %v", err)
	}
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	if bearer != "" {
		req.Header.Set("Authorization", "Bearer "+bearer)
	}
	for k, v := range headers {
		req.Header.Set(k, v)
	}
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		e.t.Fatalf("%s %s: %v", method, path, err)
	}
	defer func() { _ = resp.Body.Close() }()
	raw, _ := io.ReadAll(resp.Body)
	return httpResult{Status: resp.StatusCode, Headers: resp.Header.Clone(), Body: raw}
}

func TestEndToEndSelfHostedFlow(t *testing.T) {
	env := setupPostgresEnv(t, config.ProfileSelfhosted, 500)

	// 1. Health, Readiness & RFC 9728 / RFC 9207 Discovery
	res := env.doJSON(http.MethodGet, "/healthz", "", nil, nil)
	if res.Status != http.StatusOK || !strings.Contains(string(res.Body), `"selfhosted"`) {
		t.Fatalf("unexpected /healthz: %d %s", res.Status, string(res.Body))
	}
	res = env.doJSON(http.MethodGet, "/readyz", "", nil, nil)
	if res.Status != http.StatusOK {
		t.Fatalf("expected 200 /readyz, got %d", res.Status)
	}
	res = env.doJSON(http.MethodGet, "/.well-known/openid-configuration", "", nil, nil)
	if res.Status != http.StatusOK || !strings.Contains(string(res.Body), `"authorization_response_iss_parameter_supported":true`) {
		t.Fatalf("unexpected openid-configuration: %d %s", res.Status, string(res.Body))
	}
	res = env.doJSON(http.MethodGet, "/.well-known/oauth-protected-resource", "", nil, nil)
	if res.Status != http.StatusOK {
		t.Fatalf("expected 200 oauth-protected-resource, got %d", res.Status)
	}

	// 2. Self-hosted Owner Bootstrap Claim (one-time)
	claimCode, _, err := env.server.Identity().CreateBootstrapClaim(context.Background(), 10*time.Minute)
	if err != nil {
		t.Fatalf("create bootstrap claim: %v", err)
	}
	res = env.doJSON(http.MethodPost, "/bootstrap/redeem", "", nil, map[string]any{
		"code":         claimCode,
		"email":        "maya@pixelhaven.dev",
		"display_name": "Maya Lin",
	})
	if res.Status != http.StatusOK || !strings.Contains(string(res.Body), `"is_server_admin":true`) {
		t.Fatalf("bootstrap redeem failed: %d %s", res.Status, string(res.Body))
	}
	res = env.doJSON(http.MethodPost, "/bootstrap/redeem", "", nil, map[string]any{
		"code":  claimCode,
		"email": "attacker@evil.test",
	})
	if res.Status != http.StatusUnauthorized {
		t.Fatalf("expected 401 on double bootstrap redeem, got %d", res.Status)
	}

	// 3. OAuth2 PKCE + Rotating Refresh Token + Replay Family Revocation
	tok, _ := env.signInPKCE("maya@pixelhaven.dev")
	if tok.RefreshToken == nil {
		t.Fatal("expected refresh token for offline_access")
	}
	firstRefresh := *tok.RefreshToken

	rotRes := env.postForm("/oauth/token", url.Values{
		"grant_type":    {"refresh_token"},
		"client_id":     {"qrybase-macos"},
		"refresh_token": {firstRefresh},
	})
	if rotRes.Status != http.StatusOK {
		t.Fatalf("refresh rotation failed: %d %s", rotRes.Status, string(rotRes.Body))
	}
	var rotated api.OAuthTokenResponse
	_ = json.Unmarshal(rotRes.Body, &rotated)

	// Replaying firstRefresh must revoke the entire family!
	replayRes := env.postForm("/oauth/token", url.Values{
		"grant_type":    {"refresh_token"},
		"client_id":     {"qrybase-macos"},
		"refresh_token": {firstRefresh},
	})
	if replayRes.Status != http.StatusUnauthorized {
		t.Fatalf("expected 401 on refresh token replay, got %d", replayRes.Status)
	}

	// Rotated sibling token in the same family must now also fail!
	siblingRes := env.postForm("/oauth/token", url.Values{
		"grant_type":    {"refresh_token"},
		"client_id":     {"qrybase-macos"},
		"refresh_token": {*rotated.RefreshToken},
	})
	if siblingRes.Status != http.StatusUnauthorized {
		t.Fatalf("expected 401 on sibling refresh token after family revocation, got %d", siblingRes.Status)
	}

	// Fresh login for API tests + RFC 7009 revoke check on separate session.
	revokeTok, _ := env.signInPKCE("maya@pixelhaven.dev")
	revRes := env.postForm("/oauth/revoke", url.Values{"token": {*revokeTok.RefreshToken}})
	if revRes.Status != http.StatusOK {
		t.Fatalf("expected 200 on /oauth/revoke, got %d", revRes.Status)
	}
	postRevRes := env.postForm("/oauth/token", url.Values{
		"grant_type":    {"refresh_token"},
		"client_id":     {"qrybase-macos"},
		"refresh_token": {*revokeTok.RefreshToken},
	})
	if postRevRes.Status != http.StatusUnauthorized {
		t.Fatalf("expected 401 after /oauth/revoke, got %d", postRevRes.Status)
	}

	tok, _ = env.signInPKCE("maya@pixelhaven.dev")
	bearer := tok.AccessToken

	// 4. GET /v2/me & Devices + Ed25519 Entitlement Verification against JWKS
	res = env.doJSON(http.MethodGet, "/v2/me", bearer, nil, nil)
	if res.Status != http.StatusOK {
		t.Fatalf("GET /v2/me failed: %d %s", res.Status, string(res.Body))
	}
	var me api.AccountProfile
	_ = json.Unmarshal(res.Body, &me)
	if me.Capabilities.BillingEnabled || me.Capabilities.MaxDevicesPerAccount != nil {
		t.Fatalf("selfhosted capabilities mismatch: %+v", me.Capabilities)
	}

	dskPub, dskPriv, _ := ed25519.GenerateKey(rand.Reader)
	dskB64 := base64.RawURLEncoding.EncodeToString(dskPub)
	keyDevID := uuid.New()
	installID := uuid.New()

	// Invalid platform or blank name must return 400 Bad Request, never 500.
	badDevRes := env.doJSON(http.MethodPost, "/v2/devices", bearer, nil, api.RegisterDeviceRequest{
		MachineIdHash: "hmac-machine-invalid",
		InstallId:     uuid.New(),
		Platform:      api.Platform("atari"),
		Name:          "Bad Device",
		AppVersion:    "1.0.0",
		OsVersion:     "TOS",
	})
	if badDevRes.Status != http.StatusBadRequest {
		t.Fatalf("expected 400 for invalid device platform, got %d %s", badDevRes.Status, string(badDevRes.Body))
	}

	res = env.doJSON(http.MethodPost, "/v2/devices", bearer, nil, api.RegisterDeviceRequest{
		MachineIdHash: "hmac-machine-macbook-pro-16-abcdef",
		InstallId:     installID,
		Platform:      api.Macos,
		Name:          "Maya MacBook Pro",
		AppVersion:    "1.0.0",
		OsVersion:     "macOS 15.3",
		KeyDeviceId:   &keyDevID,
		DskPublicKey:  &dskB64,
	})
	if res.Status != http.StatusCreated {
		t.Fatalf("register device failed: %d %s", res.Status, string(res.Body))
	}
	var dev api.Device
	_ = json.Unmarshal(res.Body, &dev)

	res = env.doJSON(http.MethodGet, "/v2/entitlement-keys", "", nil, nil)
	if res.Status != http.StatusOK {
		t.Fatalf("GET /v2/entitlement-keys failed: %d", res.Status)
	}
	var jwks api.JwkSet
	_ = json.Unmarshal(res.Body, &jwks)
	if len(jwks.Keys) != 1 {
		t.Fatalf("expected 1 JWKS key, got %d", len(jwks.Keys))
	}
	pubBytes, _ := base64.RawURLEncoding.DecodeString(jwks.Keys[0].X)
	serverPub := ed25519.PublicKey(pubBytes)

	offline := true
	res = env.doJSON(http.MethodPost, "/v2/devices/"+dev.DeviceId.String()+"/entitlement", bearer, nil, api.IssueEntitlementRequest{
		OfflineRequested: &offline,
	})
	if res.Status != http.StatusOK {
		t.Fatalf("issue entitlement failed: %d %s", res.Status, string(res.Body))
	}
	var entResp api.EntitlementResponse
	_ = json.Unmarshal(res.Body, &entResp)
	if len(entResp.Features) != 12 {
		t.Fatalf("expected all 12 features in selfhosted entitlement, got %d", len(entResp.Features))
	}
	var entClaims entitlements.Claims
	hdr, err := qbcrypto.VerifyEdDSA(entResp.Token, serverPub, entitlements.EntitlementJWTType, &entClaims)
	if err != nil {
		t.Fatalf("verify entitlement JWS failed: %v", err)
	}
	if hdr.Kid != jwks.Keys[0].Kid || entClaims.Mid != dev.MachineIdHash || entClaims.Aud != "qrybase-app" {
		t.Fatalf("entitlement claim verification mismatch: hdr=%+v claims=%+v", hdr, entClaims)
	}

	// 5. E2EE Sync: ETag/304, DPoP, Merge Patch, OCC Conflict, Idempotency, secret_key guard, Snapshot/Delta/422
	res = env.doJSON(http.MethodGet, "/v2/sync/scopes", bearer, nil, nil)
	if res.Status != http.StatusOK {
		t.Fatalf("GET /v2/sync/scopes failed: %d %s", res.Status, string(res.Body))
	}
	etag := res.Headers.Get("ETag")
	if etag == "" {
		t.Fatal("expected ETag header from /v2/sync/scopes")
	}
	res304 := env.doJSON(http.MethodGet, "/v2/sync/scopes", bearer, map[string]string{"If-None-Match": etag}, nil)
	if res304.Status != http.StatusNotModified {
		t.Fatalf("expected 304 Not Modified on matching ETag, got %d", res304.Status)
	}

	pushPath := "/v2/sync/scopes/personal/changes"
	makeDPoP := func(method, path string) string {
		proof, pErr := qbcrypto.SignDPoP(dskPriv, method, env.ts.URL+path, bearer, uuid.NewString(), time.Now().UTC())
		if pErr != nil {
			t.Fatalf("sign DPoP: %v", pErr)
		}
		return proof
	}

	connPatch := map[string]any{"name": "Prod Billing", "host": "10.0.4.12", "env": "production"}
	secretBadPatch := map[string]any{"name": "Oops", "password": "plaintext-leak"}
	envCipherPatch := map[string]any{"suite": "qb1", "ciphertext": "base64-sealed-blob"}
	pushReq := api.SyncPushRequest{
		Epoch: 1,
		Changes: []api.SyncChangeInput{
			{Kind: "connection", RecordId: "conn-1", Op: api.Patch, BaseVersion: 0, Patch: &connPatch},
			{Kind: "connection", RecordId: "conn-bad", Op: api.Patch, BaseVersion: 0, Patch: &secretBadPatch},
			{Kind: "secret_envelope", RecordId: "env-1", Op: api.Patch, BaseVersion: 0, Patch: &envCipherPatch},
		},
	}

	res = env.doJSON(http.MethodPost, pushPath, bearer, map[string]string{
		"Idempotency-Key": "idem-push-0001",
		"DPoP":            "not-a-valid-dpop-proof",
	}, pushReq)
	if res.Status != http.StatusUnauthorized {
		t.Fatalf("expected 401 on invalid DPoP proof, got %d", res.Status)
	}

	res = env.doJSON(http.MethodPost, pushPath, bearer, map[string]string{
		"Idempotency-Key": "idem-push-0001",
		"DPoP":            makeDPoP(http.MethodPost, pushPath),
	}, pushReq)
	if res.Status != http.StatusOK {
		t.Fatalf("sync push failed: %d %s", res.Status, string(res.Body))
	}
	var pushResp api.SyncPushResponse
	_ = json.Unmarshal(res.Body, &pushResp)
	if pushResp.Horizon != 2 || len(pushResp.Results) != 3 {
		t.Fatalf("unexpected sync push response: %+v", pushResp)
	}
	if pushResp.Results[0].Status != api.Applied ||
		pushResp.Results[1].Status != api.Rejected || *pushResp.Results[1].RejectReason != api.SecretKey ||
		pushResp.Results[2].Status != api.Applied {
		t.Fatalf("unexpected per-item sync results: %+v", pushResp.Results)
	}

	// Idempotent replay with same key & payload returns cached horizon=2.
	res = env.doJSON(http.MethodPost, pushPath, bearer, map[string]string{
		"Idempotency-Key": "idem-push-0001",
		"DPoP":            makeDPoP(http.MethodPost, pushPath),
	}, pushReq)
	if res.Status != http.StatusOK {
		t.Fatalf("idempotent replay failed: %d %s", res.Status, string(res.Body))
	}
	var replayPush api.SyncPushResponse
	_ = json.Unmarshal(res.Body, &replayPush)
	if replayPush.Horizon != 2 {
		t.Fatalf("expected idempotent replay horizon=2, got %d", replayPush.Horizon)
	}

	// OCC conflict when base_version is stale.
	stalePatch := map[string]any{"name": "Stale Edit"}
	res = env.doJSON(http.MethodPost, pushPath, bearer, map[string]string{
		"Idempotency-Key": "idem-push-0002",
		"DPoP":            makeDPoP(http.MethodPost, pushPath),
	}, api.SyncPushRequest{
		Epoch: 1,
		Changes: []api.SyncChangeInput{
			{Kind: "connection", RecordId: "conn-1", Op: api.Patch, BaseVersion: 0, Patch: &stalePatch},
		},
	})
	if res.Status != http.StatusOK {
		t.Fatalf("OCC conflict push failed: %d %s", res.Status, string(res.Body))
	}
	var conflictResp api.SyncPushResponse
	_ = json.Unmarshal(res.Body, &conflictResp)
	if conflictResp.Results[0].Status != api.Conflict || conflictResp.Results[0].ServerRecord == nil || conflictResp.Results[0].ServerRecord.Version != 1 {
		t.Fatalf("expected OCC conflict with server_record v1, got %+v", conflictResp.Results[0])
	}

	// Snapshot paging (limit=1 across 2 records) -> delta cursor -> delete -> tombstone in delta.
	res = env.doJSON(http.MethodGet, pushPath+"?limit=1", bearer, nil, nil)
	var page1 api.SyncPullResponse
	_ = json.Unmarshal(res.Body, &page1)
	if res.Status != http.StatusOK || len(page1.Changes) != 1 || !page1.HasMore {
		t.Fatalf("expected 1 record + has_more=true, got %d %+v", res.Status, page1)
	}

	res = env.doJSON(http.MethodGet, pushPath+"?limit=1&cursor="+url.QueryEscape(page1.NextCursor), bearer, nil, nil)
	var page2 api.SyncPullResponse
	_ = json.Unmarshal(res.Body, &page2)
	if len(page2.Changes) != 1 || page2.HasMore {
		t.Fatalf("expected final snapshot page, got %+v", page2)
	}

	res = env.doJSON(http.MethodPost, pushPath, bearer, map[string]string{
		"Idempotency-Key": "idem-push-0003",
		"DPoP":            makeDPoP(http.MethodPost, pushPath),
	}, api.SyncPushRequest{
		Epoch: 1,
		Changes: []api.SyncChangeInput{
			{Kind: "connection", RecordId: "conn-1", Op: api.Delete, BaseVersion: 1},
		},
	})
	if res.Status != http.StatusOK {
		t.Fatalf("delete push failed: %d", res.Status)
	}

	res = env.doJSON(http.MethodGet, pushPath+"?cursor="+url.QueryEscape(page2.NextCursor), bearer, nil, nil)
	var delta api.SyncPullResponse
	_ = json.Unmarshal(res.Body, &delta)
	if len(delta.Changes) != 1 || !delta.Changes[0].Deleted || delta.Changes[0].RecordId != "conn-1" {
		t.Fatalf("expected tombstone for conn-1 in delta, got %+v", delta)
	}

	// Corrupted/expired cursor must return 422 cursor_expired.
	res = env.doJSON(http.MethodGet, pushPath+"?cursor=invalid-cursor", bearer, nil, nil)
	if res.Status != http.StatusUnprocessableEntity || !strings.Contains(string(res.Body), `"cursor_expired"`) {
		t.Fatalf("expected 422 cursor_expired, got %d %s", res.Status, string(res.Body))
	}

	// 6. Teams RBAC, Team Library scope & Viewer write-blocking
	res = env.doJSON(http.MethodPost, "/v2/teams", bearer, nil, api.CreateTeamRequest{
		Name: "PixelHaven Engineering",
		Slug: "pixelhaven-eng",
	})
	if res.Status != http.StatusCreated {
		t.Fatalf("create team failed: %d %s", res.Status, string(res.Body))
	}
	var team api.Team
	_ = json.Unmarshal(res.Body, &team)

	res = env.doJSON(http.MethodPost, "/v2/teams/"+team.TeamId.String()+"/invitations", bearer, nil, api.CreateTeamInvitationRequest{
		Email: openapi_types.Email("liam@pixelhaven.dev"),
		Role:  api.Viewer,
	})
	if res.Status != http.StatusCreated {
		t.Fatalf("create invitation failed: %d %s", res.Status, string(res.Body))
	}
	var inv api.TeamInvitation
	_ = json.Unmarshal(res.Body, &inv)
	res = env.doJSON(http.MethodPost, "/v2/teams/"+team.TeamId.String()+"/invitations/"+inv.InvitationId.String()+"/resend", bearer, nil, nil)
	if res.Status != http.StatusOK {
		t.Fatalf("resend invitation failed: %d", res.Status)
	}

	viewerTok, _ := env.signInPKCE("liam@pixelhaven.dev")
	viewerProfileRes := env.doJSON(http.MethodGet, "/v2/me", viewerTok.AccessToken, nil, nil)
	if viewerProfileRes.Status != http.StatusOK {
		t.Fatalf("viewer /v2/me failed: %d", viewerProfileRes.Status)
	}
	var viewerMe api.AccountProfile
	_ = json.Unmarshal(viewerProfileRes.Body, &viewerMe)
	member, err := env.server.Teams().AddMember(context.Background(), team.TeamId, viewerMe.AccountId, api.Viewer, true)
	if err != nil {
		t.Fatalf("add viewer member: %v", err)
	}

	vPub, vPriv, _ := ed25519.GenerateKey(rand.Reader)
	vPubB64 := base64.RawURLEncoding.EncodeToString(vPub)
	res = env.doJSON(http.MethodPost, "/v2/devices", viewerTok.AccessToken, nil, api.RegisterDeviceRequest{
		MachineIdHash: "hmac-machine-liam-linux-1234567890",
		InstallId:     uuid.New(),
		Platform:      api.Linux,
		Name:          "Liam Linux",
		AppVersion:    "1.0.0",
		OsVersion:     "Fedora 42",
		DskPublicKey:  &vPubB64,
	})
	if res.Status != http.StatusCreated {
		t.Fatalf("register viewer device failed: %d", res.Status)
	}

	teamPushPath := "/v2/sync/scopes/team:" + team.TeamId.String() + "/changes"
	vDPoP, _ := qbcrypto.SignDPoP(vPriv, http.MethodPost, env.ts.URL+teamPushPath, viewerTok.AccessToken, uuid.NewString(), time.Now().UTC())
	res = env.doJSON(http.MethodPost, teamPushPath, viewerTok.AccessToken, map[string]string{
		"Idempotency-Key": "idem-viewer-0001",
		"DPoP":            vDPoP,
	}, api.SyncPushRequest{
		Epoch:   1,
		Changes: []api.SyncChangeInput{{Kind: "connection", RecordId: "team-conn-1", Op: api.Patch, BaseVersion: 0, Patch: &connPatch}},
	})
	if res.Status != http.StatusForbidden {
		t.Fatalf("expected 403 for viewer pushing to team scope, got %d", res.Status)
	}

	editorRole := api.Editor
	res = env.doJSON(http.MethodPatch, "/v2/teams/"+team.TeamId.String()+"/members/"+member.MemberId.String(), bearer, nil, api.UpdateTeamMemberRequest{
		Role: &editorRole,
	})
	if res.Status != http.StatusOK {
		t.Fatalf("expected 200 promoting member with fresh auth, got %d", res.Status)
	}

	// Promote liam to Admin and verify RBAC privilege escalation guards:
	// Admin MUST NOT invite an owner or demote an owner!
	adminRole := api.Admin
	res = env.doJSON(http.MethodPatch, "/v2/teams/"+team.TeamId.String()+"/members/"+member.MemberId.String(), bearer, nil, api.UpdateTeamMemberRequest{
		Role: &adminRole,
	})
	if res.Status != http.StatusOK {
		t.Fatalf("expected 200 promoting member to admin, got %d", res.Status)
	}
	res = env.doJSON(http.MethodPost, "/v2/teams/"+team.TeamId.String()+"/invitations", viewerTok.AccessToken, nil, api.CreateTeamInvitationRequest{
		Email: openapi_types.Email("escalate@pixelhaven.dev"),
		Role:  api.Owner,
	})
	if res.Status != http.StatusForbidden {
		t.Fatalf("expected 403 when admin tries to invite owner, got %d %s", res.Status, string(res.Body))
	}
	res = env.doJSON(http.MethodPost, "/v2/teams/"+team.TeamId.String()+"/invitations", viewerTok.AccessToken, nil, api.CreateTeamInvitationRequest{
		Email: openapi_types.Email("badrole@pixelhaven.dev"),
		Role:  api.TeamRole("superadmin"),
	})
	if res.Status != http.StatusBadRequest {
		t.Fatalf("expected 400 for invalid role, got %d %s", res.Status, string(res.Body))
	}

	stoppedPath := "/v2/sync/scopes/" + team.TeamId.String() + "/stopped"
	// PUT stopped without DPoP MUST fail with 401 Unauthorized.
	unauthStopped := env.doJSON(http.MethodPut, stoppedPath, bearer, nil, api.SetScopeStoppedRequest{
		Reason:      "teammate_key_changed",
		KeyDeviceId: &keyDevID,
	})
	if unauthStopped.Status != http.StatusUnauthorized {
		t.Fatalf("expected 401 on PUT stopped without DPoP, got %d", unauthStopped.Status)
	}
	res = env.doJSON(http.MethodPut, stoppedPath, bearer, map[string]string{
		"DPoP": makeDPoP(http.MethodPut, stoppedPath),
	}, api.SetScopeStoppedRequest{
		Reason:      "teammate_key_changed",
		KeyDeviceId: &keyDevID,
	})
	if res.Status != http.StatusOK {
		t.Fatalf("PUT stopped failed: %d %s", res.Status, string(res.Body))
	}
	// Stopped device MUST be blocked from pushing to that team scope until cleared!
	stoppedPushRes := env.doJSON(http.MethodPost, teamPushPath, bearer, map[string]string{
		"Idempotency-Key": "idem-stopped-0001",
		"DPoP":            makeDPoP(http.MethodPost, teamPushPath),
	}, api.SyncPushRequest{
		Epoch:   1,
		Changes: []api.SyncChangeInput{{Kind: "connection", RecordId: "team-conn-stopped", Op: api.Patch, BaseVersion: 0, Patch: &connPatch}},
	})
	if stoppedPushRes.Status != http.StatusForbidden {
		t.Fatalf("expected 403 for stopped device pushing to team scope, got %d %s", stoppedPushRes.Status, string(stoppedPushRes.Body))
	}
	res = env.doJSON(http.MethodDelete, stoppedPath, bearer, map[string]string{
		"DPoP": makeDPoP(http.MethodDelete, stoppedPath),
	}, nil)
	if res.Status != http.StatusNoContent {
		t.Fatalf("DELETE stopped failed: %d %s", res.Status, string(res.Body))
	}

	// Non-member accessing team MUST get 404 (no cross-tenant UUID oracle).
	outsiderTok, _ := env.signInPKCE("outsider@pixelhaven.dev")
	outsiderRes := env.doJSON(http.MethodGet, "/v2/teams/"+team.TeamId.String(), outsiderTok.AccessToken, nil, nil)
	if outsiderRes.Status != http.StatusNotFound {
		t.Fatalf("expected 404 for non-member team lookup, got %d", outsiderRes.Status)
	}

	// Unknown JSON fields must be rejected with 400 Bad Request.
	unknownFieldRes := env.doJSON(http.MethodPost, "/v2/teams", bearer, nil, map[string]any{
		"name": "Extra", "slug": "extra-team", "evil_unknown": true,
	})
	if unknownFieldRes.Status != http.StatusBadRequest {
		t.Fatalf("expected 400 on unknown JSON field, got %d", unknownFieldRes.Status)
	}

	// 7. Hosted Share Links (password, public fetch, report, revoke -> 410 Gone)
	pw := "share-secret-42"
	allowDL := true
	expHrs := 24
	res = env.doJSON(http.MethodPost, "/v2/shares", bearer, nil, api.CreateShareRequest{
		Title:          "Monthly Revenue Breakdown",
		SqlText:        "SELECT email, revenue FROM billing_summary;",
		Password:       &pw,
		AllowDownload:  &allowDL,
		ExpiresInHours: &expHrs,
		Snapshot: api.ShareSnapshot{
			Columns:   []api.ShareColumn{{Name: "email", TypeName: "text"}, {Name: "revenue", TypeName: "bigint"}},
			Rows:      [][]any{{"maya@pixelhaven.dev", 184200}},
			Truncated: false,
		},
	})
	if res.Status != http.StatusCreated {
		t.Fatalf("create share failed: %d %s", res.Status, string(res.Body))
	}
	var createdShare api.ShareCreatedResponse
	_ = json.Unmarshal(res.Body, &createdShare)
	if len(createdShare.Token) != 43 || !strings.HasPrefix(createdShare.DeepLink, "qrybase://share?token=") {
		t.Fatalf("unexpected share creation payload: %+v", createdShare)
	}

	res = env.doJSON(http.MethodGet, "/v2/shared/"+createdShare.Token, "", nil, nil)
	if res.Status != http.StatusUnauthorized {
		t.Fatalf("expected 401 when X-Share-Password missing, got %d", res.Status)
	}
	res = env.doJSON(http.MethodGet, "/v2/shared/"+createdShare.Token, "", map[string]string{"X-Share-Password": "wrong"}, nil)
	if res.Status != http.StatusForbidden {
		t.Fatalf("expected 403 on wrong share password, got %d", res.Status)
	}
	res = env.doJSON(http.MethodGet, "/v2/shared/"+createdShare.Token, "", map[string]string{"X-Share-Password": pw}, nil)
	if res.Status != http.StatusOK || !strings.Contains(string(res.Body), "Monthly Revenue Breakdown") {
		t.Fatalf("expected 200 public share snapshot, got %d %s", res.Status, string(res.Body))
	}

	res = env.doJSON(http.MethodPost, "/v2/shared/"+createdShare.Token+"/report", "", nil, api.ReportShareRequest{
		Reason: api.LeakedSecret,
	})
	if res.Status != http.StatusAccepted {
		t.Fatalf("expected 202 report share, got %d", res.Status)
	}
	res = env.doJSON(http.MethodDelete, "/v2/shares/"+createdShare.Share.ShareId.String(), bearer, nil, nil)
	if res.Status != http.StatusNoContent {
		t.Fatalf("expected 204 revoke share, got %d", res.Status)
	}
	res = env.doJSON(http.MethodGet, "/v2/shared/"+createdShare.Token, "", map[string]string{"X-Share-Password": pw}, nil)
	if res.Status != http.StatusGone {
		t.Fatalf("expected 410 Gone after share revoke, got %d", res.Status)
	}

	// 8. Sign-out key device revocation (DPoP-bound)
	res = env.doJSON(http.MethodDelete, "/v2/sync/key-device", bearer, map[string]string{
		"DPoP": makeDPoP(http.MethodDelete, "/v2/sync/key-device"),
	}, nil)
	if res.Status != http.StatusNoContent {
		t.Fatalf("DELETE /v2/sync/key-device failed: %d", res.Status)
	}
}

func TestSaasDeviceCapAndRateLimiting(t *testing.T) {
	env := setupPostgresEnv(t, config.ProfileSaas, 100)
	tok, _ := env.signInPKCE("pro@pixelhaven.dev")

	var firstSaasDev api.Device
	for i := range 4 {
		res := env.doJSON(http.MethodPost, "/v2/devices", tok.AccessToken, nil, api.RegisterDeviceRequest{
			MachineIdHash: "hmac-machine-saas-cap-000000000000" + string(rune('a'+i)),
			InstallId:     uuid.New(),
			Platform:      api.Macos,
			Name:          "Device",
			AppVersion:    "1.0.0",
			OsVersion:     "macOS 15",
		})
		if i == 0 && res.Status == http.StatusCreated {
			_ = json.Unmarshal(res.Body, &firstSaasDev)
		}
		if i < 3 && res.Status != http.StatusCreated {
			t.Fatalf("expected device %d to register, got %d", i+1, res.Status)
		}
		if i == 3 && res.Status != http.StatusForbidden {
			t.Fatalf("expected 403 device_limit_reached on 4th device in saas mode, got %d", res.Status)
		}
	}

	// SaaS unpaid account entitlement MUST fail closed to 0 paid features and <= 14-day lease.
	offline := true
	saasEntRes := env.doJSON(http.MethodPost, "/v2/devices/"+firstSaasDev.DeviceId.String()+"/entitlement", tok.AccessToken, nil, api.IssueEntitlementRequest{
		OfflineRequested: &offline,
	})
	if saasEntRes.Status != http.StatusOK {
		t.Fatalf("saas entitlement issue failed: %d %s", saasEntRes.Status, string(saasEntRes.Body))
	}
	var saasEnt api.EntitlementResponse
	_ = json.Unmarshal(saasEntRes.Body, &saasEnt)
	if len(saasEnt.Features) != 0 {
		t.Fatalf("expected unpaid saas account to fail closed with 0 features, got %d", len(saasEnt.Features))
	}
	if saasEnt.ExpiresAt.Sub(saasEnt.IssuedAt) > entitlements.MaxOnlineLease+time.Minute {
		t.Fatalf("expected unpaid saas account lease capped at 14 days, got %v", saasEnt.ExpiresAt.Sub(saasEnt.IssuedAt))
	}

	// Bootstrap endpoint must NOT be mounted in PROFILE=saas.
	bsRes := env.doJSON(http.MethodPost, "/bootstrap/redeem", "", nil, map[string]string{
		"code": "anything", "email": "pro@pixelhaven.dev",
	})
	if bsRes.Status != http.StatusNotFound {
		t.Fatalf("expected 404 for /bootstrap/redeem in saas profile, got %d", bsRes.Status)
	}

	// Locking an account must immediately reject active access tokens with 401.
	if _, err := env.pool.Exec(context.Background(), `UPDATE accounts SET locked_at = NOW() WHERE email = 'pro@pixelhaven.dev'`); err != nil {
		t.Fatalf("lock account: %v", err)
	}
	lockedRes := env.doJSON(http.MethodGet, "/v2/me", tok.AccessToken, nil, nil)
	if lockedRes.Status != http.StatusUnauthorized {
		t.Fatalf("expected 401 for locked account token, got %d %s", lockedRes.Status, string(lockedRes.Body))
	}

	tight := setupPostgresEnv(t, config.ProfileSelfhosted, 2)
	for i := range 3 {
		res := tight.doJSON(http.MethodGet, "/v2/pricing", "", nil, nil)
		if i < 2 && res.Status != http.StatusOK {
			t.Fatalf("expected 200 for request %d, got %d", i+1, res.Status)
		}
		if i == 2 {
			if res.Status != http.StatusTooManyRequests {
				t.Fatalf("expected 429 on 3rd request, got %d", res.Status)
			}
			if res.Headers.Get("Retry-After") == "" {
				t.Fatal("expected Retry-After header on 429 response")
			}
		}
	}
}
