package mailer

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

func TestGmailAPISendAnd401Retry(t *testing.T) {
	var tokenCalls atomic.Int32
	var sendCalls atomic.Int32
	var capturedMIME string

	tokenSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		n := tokenCalls.Add(1)
		_ = r.ParseForm()
		if r.PostForm.Get("grant_type") != "refresh_token" {
			t.Errorf("unexpected grant_type: %s", r.PostForm.Get("grant_type"))
		}
		tok := "tok-first"
		if n > 1 {
			tok = "tok-refreshed"
		}
		w.Header().Set("Content-Type", "application/json")
		_ = json.NewEncoder(w).Encode(map[string]any{
			"access_token": tok,
			"expires_in":   3600,
		})
	}))
	defer tokenSrv.Close()

	sendSrv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		n := sendCalls.Add(1)
		if n == 1 {
			// Simulate revoked/expired token on first attempt.
			w.WriteHeader(http.StatusUnauthorized)
			_, _ = w.Write([]byte(`{"error":{"status":"UNAUTHENTICATED"}}`))
			return
		}
		if r.Header.Get("Authorization") != "Bearer tok-refreshed" {
			t.Errorf("expected refreshed token, got %q", r.Header.Get("Authorization"))
		}
		var req map[string]string
		if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
			t.Fatalf("decode send body: %v", err)
		}
		raw, err := base64.RawURLEncoding.DecodeString(req["raw"])
		if err != nil {
			t.Fatalf("decode raw mime: %v", err)
		}
		capturedMIME = string(raw)
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write([]byte(`{"id":"gmail-msg-123"}`))
	}))
	defer sendSrv.Close()

	svc := New(Config{
		Driver:            "gmail-api",
		FromAddress:       "hello@qrybase.dev",
		FromName:          "QryBase",
		BrandName:         "QryBase",
		PortalURL:         "https://account.qrybase.dev",
		GmailClientID:     "cid",
		GmailClientSecret: "csec",
		GmailRefreshToken: "rtok",
		GmailTokenURL:     tokenSrv.URL,
		GmailSendURL:      sendSrv.URL,
	})
	if !svc.Enabled() {
		t.Fatal("expected mailer to be enabled")
	}

	if err := svc.SendVerificationOTP(context.Background(), "alice@example.com", "Alice", "482910", 15*time.Minute); err != nil {
		t.Fatalf("SendVerificationOTP failed: %v", err)
	}
	if tokenCalls.Load() != 2 {
		t.Fatalf("expected 2 token refreshes (initial + 401 retry), got %d", tokenCalls.Load())
	}
	if sendCalls.Load() != 2 {
		t.Fatalf("expected 2 send calls, got %d", sendCalls.Load())
	}
	if !strings.Contains(capturedMIME, `From: "QryBase" <hello@qrybase.dev>`) {
		t.Fatalf("expected From header with alias, got:\n%s", capturedMIME)
	}
	if !strings.Contains(capturedMIME, "To: alice@example.com") {
		t.Fatalf("expected To header, got:\n%s", capturedMIME)
	}
}

func TestMailerRejectsHeaderInjectionAndAirGappedDisabled(t *testing.T) {
	disabled := New(Config{Driver: "disabled"})
	if disabled.Enabled() {
		t.Fatal("expected disabled mailer")
	}

	svc := New(Config{
		Driver:            "gmail-api",
		FromAddress:       "hello@qrybase.dev",
		GmailClientID:     "cid",
		GmailClientSecret: "csec",
		GmailRefreshToken: "rtok",
	})
	err := svc.Send(context.Background(), Message{
		To:      "victim@example.com",
		Subject: "Hello\r\nBcc: attacker@evil.test",
	})
	if err == nil {
		t.Fatal("expected CRLF injection to be rejected")
	}
}
