package httpapi

import (
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"testing"
	"time"

	"github.com/pixelhaven/qrybase/cloud/internal/config"
)

func TestShareCORSMiddleware(t *testing.T) {
	cfg := config.Config{
		PublicAPIOrigin:   "https://api.qrybase.dev",
		PublicShareOrigin: "https://share.qrybase.dev",
		ClientIPMode:      config.ClientIPModeNone,
	}
	logger := slog.New(slog.NewJSONHandler(io.Discard, nil))
	limiter := NewRateLimiter(100, time.Minute)
	handler := Middleware(logger, cfg, limiter, http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		w.WriteHeader(http.StatusOK)
	}))

	// 1. Allowed preflight from PUBLIC_SHARE_ORIGIN
	req := httptest.NewRequest(http.MethodOptions, "/v2/shared/abc123", nil)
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
	req = httptest.NewRequest(http.MethodOptions, "/v2/shared/abc123", nil)
	req.Header.Set("Origin", "https://evil.example")
	rec = httptest.NewRecorder()
	handler.ServeHTTP(rec, req)
	if rec.Code != http.StatusForbidden {
		t.Fatalf("expected 403 for disallowed share preflight, got %d", rec.Code)
	}
	if got := rec.Header().Get("Access-Control-Allow-Origin"); got != "" {
		t.Fatalf("expected empty ACAO for disallowed origin, got %q", got)
	}

	// 3. Authenticated sync routes must NEVER emit CORS headers
	req = httptest.NewRequest(http.MethodGet, "/v2/sync/scopes", nil)
	req.Header.Set("Origin", "https://share.qrybase.dev")
	rec = httptest.NewRecorder()
	handler.ServeHTTP(rec, req)
	if got := rec.Header().Get("Access-Control-Allow-Origin"); got != "" {
		t.Fatalf("expected no CORS on /v2/sync routes, got %q", got)
	}
}
