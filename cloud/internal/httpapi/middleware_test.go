package httpapi

import (
	"bytes"
	"context"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/pixelhaven/qrybase/cloud/internal/config"
)

func TestShareAndPortalCORSMiddleware(t *testing.T) {
	cfg := config.Config{
		PublicAPIOrigin:     "https://api.qrybase.dev",
		PublicShareOrigin:   "https://share.qrybase.dev",
		PublicAccountOrigin: "https://account.qrybase.dev",
		ClientIPMode:        config.ClientIPModeNone,
	}
	logger := slog.New(slog.NewJSONHandler(io.Discard, nil))
	limiter := NewRateLimiter(100, time.Minute)
	handler := Middleware(logger, cfg, limiter, http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		w.WriteHeader(http.StatusOK)
	}))

	// 1. Allowed preflight from PUBLIC_SHARE_ORIGIN on /v2/shared/*
	req := httptest.NewRequestWithContext(context.Background(), http.MethodOptions, "/v2/shared/abc123", nil)
	req.Header.Set("Origin", "https://share.qrybase.dev")
	rec := httptest.NewRecorder()
	handler.ServeHTTP(rec, req)
	if rec.Code != http.StatusNoContent {
		t.Fatalf("expected 204 for allowed share preflight, got %d", rec.Code)
	}
	if got := rec.Header().Get("Access-Control-Allow-Origin"); got != "https://share.qrybase.dev" {
		t.Fatalf("unexpected ACAO header: %q", got)
	}

	// 2. Disallowed preflight from unknown origin
	req = httptest.NewRequestWithContext(context.Background(), http.MethodOptions, "/v2/shared/abc123", nil)
	req.Header.Set("Origin", "https://evil.example")
	rec = httptest.NewRecorder()
	handler.ServeHTTP(rec, req)
	if rec.Code != http.StatusForbidden {
		t.Fatalf("expected 403 for disallowed share preflight, got %d", rec.Code)
	}
	if got := rec.Header().Get("Access-Control-Allow-Origin"); got != "" {
		t.Fatalf("expected empty ACAO for disallowed origin, got %q", got)
	}

	// 3. Share origin must NOT get CORS on authenticated /v2/sync routes
	req = httptest.NewRequestWithContext(context.Background(), http.MethodGet, "/v2/sync/scopes", nil)
	req.Header.Set("Origin", "https://share.qrybase.dev")
	rec = httptest.NewRecorder()
	handler.ServeHTTP(rec, req)
	if got := rec.Header().Get("Access-Control-Allow-Origin"); got != "" {
		t.Fatalf("expected no CORS on /v2/sync for share origin, got %q", got)
	}

	// 4. Configured PUBLIC_ACCOUNT_ORIGIN gets strict CORS on portal /v2/* and /oauth/token routes
	req = httptest.NewRequestWithContext(context.Background(), http.MethodOptions, "/v2/me", nil)
	req.Header.Set("Origin", "https://account.qrybase.dev")
	rec = httptest.NewRecorder()
	handler.ServeHTTP(rec, req)
	if rec.Code != http.StatusNoContent {
		t.Fatalf("expected 204 for portal preflight, got %d", rec.Code)
	}
	if got := rec.Header().Get("Access-Control-Allow-Origin"); got != "https://account.qrybase.dev" {
		t.Fatalf("unexpected portal ACAO header: %q", got)
	}
}

func TestRateLimiterUsesSuppliedClock(t *testing.T) {
	rl := NewRateLimiter(2, time.Minute)
	base := time.Date(2030, 1, 1, 0, 0, 0, 0, time.UTC)

	if ok, _ := rl.Allow("10.0.0.1", base); !ok {
		t.Fatal("expected first request allowed")
	}
	if ok, _ := rl.Allow("10.0.0.1", base.Add(10*time.Second)); !ok {
		t.Fatal("expected second request allowed")
	}
	ok, retry := rl.Allow("10.0.0.1", base.Add(15*time.Second))
	if ok {
		t.Fatal("expected third request rate-limited")
	}
	if retry != 45 {
		t.Fatalf("expected retryAfter=45s computed from supplied clock, got %d", retry)
	}
}

func TestSecurityHeadersAndCORSOnRateLimit(t *testing.T) {
	cfg := config.Config{
		PublicAPIOrigin:     "https://api.qrybase.dev",
		PublicShareOrigin:   "https://share.qrybase.dev",
		PublicAccountOrigin: "https://account.qrybase.dev",
		ClientIPMode:        config.ClientIPModeNone,
	}
	logger := slog.New(slog.NewJSONHandler(io.Discard, nil))
	limiter := NewRateLimiter(1, time.Minute)
	handler := Middleware(logger, cfg, limiter, http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		w.WriteHeader(http.StatusOK)
	}))

	for i := range 2 {
		req := httptest.NewRequestWithContext(context.Background(), http.MethodGet, "/v2/me", nil)
		req.RemoteAddr = "203.0.113.10:12345"
		req.Header.Set("Origin", "https://account.qrybase.dev")
		rec := httptest.NewRecorder()
		handler.ServeHTTP(rec, req)
		if rec.Header().Get("X-Content-Type-Options") != "nosniff" || rec.Header().Get("X-Frame-Options") != "DENY" {
			t.Fatalf("missing baseline security headers: %v", rec.Header())
		}
		if i == 1 {
			if rec.Code != http.StatusTooManyRequests {
				t.Fatalf("expected 429 on second request, got %d", rec.Code)
			}
			if got := rec.Header().Get("Access-Control-Allow-Origin"); got != "https://account.qrybase.dev" {
				t.Fatalf("expected CORS ACAO on 429 response, got %q", got)
			}
		}
	}
}

func TestAccessLogsRedactPublicShareToken(t *testing.T) {
	cfg := config.Config{
		PublicAPIOrigin:     "https://api.qrybase.dev",
		PublicShareOrigin:   "https://share.qrybase.dev",
		PublicAccountOrigin: "https://account.qrybase.dev",
		ClientIPMode:        config.ClientIPModeNone,
	}
	var logBuf bytes.Buffer
	logger := slog.New(slog.NewJSONHandler(&logBuf, nil))
	limiter := NewRateLimiter(100, time.Minute)
	handler := Middleware(logger, cfg, limiter, http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		w.WriteHeader(http.StatusOK)
	}))

	sharePathSegment := "A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8S9t0U1v"
	for _, p := range []string{
		"/v2/shared/" + sharePathSegment,
		"/v2/shared/" + sharePathSegment + "/report",
		"/v2/shared//" + sharePathSegment,
		"//v2/shared/" + sharePathSegment,
		"/v2//shared/" + sharePathSegment,
		"/v2/./shared/" + sharePathSegment,
		"/v2/shared/x/../" + sharePathSegment,
		"/v2/shared//" + sharePathSegment + "/report",
		"/v2/shared/" + sharePathSegment + "/..",
	} {
		req := httptest.NewRequestWithContext(context.Background(), http.MethodGet, p, nil)
		rec := httptest.NewRecorder()
		handler.ServeHTTP(rec, req)
	}
	out := logBuf.String()
	if strings.Contains(out, sharePathSegment) {
		t.Fatalf("raw share capability token leaked in HTTP access log: %s", out)
	}
	if !strings.Contains(out, "/v2/shared/[REDACTED]") || !strings.Contains(out, "/v2/shared/[REDACTED]/report") {
		t.Fatalf("expected redacted share path in access log, got: %s", out)
	}
}
