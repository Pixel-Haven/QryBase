package ai

import (
	"context"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"testing"
	"time"

	"github.com/pixelhaven/qrybase/cloud/internal/config"
)

func TestDisabledWhenUnconfigured(t *testing.T) {
	svc := New(config.Config{Profile: config.ProfileSelfhosted})
	if svc.Enabled() {
		t.Fatal("expected disabled when CF_AI_ACCOUNT_ID/TOKEN unset")
	}
	st := svc.Status("127.0.0.1")
	if st.Enabled || st.DailyRemaining != 0 {
		t.Fatalf("unexpected disabled status: %+v", st)
	}
	_, err := svc.Complete(context.Background(), "127.0.0.1", CompleteRequest{
		UserPrompt: "list users",
	})
	if !errors.Is(err, ErrDisabled) {
		t.Fatalf("expected ErrDisabled, got %v", err)
	}
}

func TestCompleteQuotaResetAndRefundOnUpstreamFailure(t *testing.T) {
	failNext := false
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer test-cf-token" {
			w.WriteHeader(http.StatusUnauthorized)
			return
		}
		if failNext {
			w.WriteHeader(http.StatusBadGateway)
			return
		}
		w.Header().Set("Content-Type", "application/json")
		_ = json.NewEncoder(w).Encode(map[string]any{
			"model": DefaultCloudflareModel,
			"choices": []map[string]any{
				{"message": map[string]string{"content": "```sql\nSELECT 1;\n```\nPing."}},
			},
			"usage": map[string]int64{"prompt_tokens": 15, "completion_tokens": 7},
		})
	}))
	defer srv.Close()

	now := time.Date(2026, 12, 14, 12, 0, 0, 0, time.UTC)
	svc := New(config.Config{
		Profile:              config.ProfileSaas,
		CFAIAccountID:        "acct123",
		CFAIAPIToken:         "test-cf-token",
		CFAIDailyUserLimit:   2,
		CFAIDailyGlobalLimit: 10,
	})
	svc.baseURL = srv.URL
	svc.nowFunc = func() time.Time { return now }

	// 1st call succeeds (1/2 used, 1 remaining)
	res1, err := svc.Complete(context.Background(), "198.51.100.1", CompleteRequest{
		UserPrompt: "select 1",
	})
	if err != nil {
		t.Fatalf("first complete failed: %v", err)
	}
	if res1.DailyUsed != 1 || res1.DailyRemaining != 1 || res1.DailyLimit != 2 {
		t.Fatalf("unexpected quota counts after 1st call: %+v", res1)
	}

	// Upstream failure refunds quota slot
	failNext = true
	if _, err := svc.Complete(context.Background(), "198.51.100.1", CompleteRequest{
		UserPrompt: "fail me",
	}); err == nil {
		t.Fatal("expected error on upstream 502")
	}
	failNext = false
	if st := svc.Status("198.51.100.1"); st.DailyUsed != 1 || st.DailyRemaining != 1 {
		t.Fatalf("expected quota refunded after 502, got %+v", st)
	}

	// 2nd call hits limit (2/2)
	res2, err := svc.Complete(context.Background(), "198.51.100.1", CompleteRequest{
		UserPrompt: "select 2",
	})
	if err != nil || res2.DailyRemaining != 0 {
		t.Fatalf("second complete failed: %+v err=%v", res2, err)
	}

	// 3rd call same day is blocked
	if _, err := svc.Complete(context.Background(), "198.51.100.1", CompleteRequest{
		UserPrompt: "select 3",
	}); !errors.Is(err, ErrQuotaExceeded) {
		t.Fatalf("expected ErrQuotaExceeded on 3rd call, got %v", err)
	}

	// Next UTC day resets quota cleanly
	now = now.Add(24 * time.Hour)
	resNextDay, err := svc.Complete(context.Background(), "198.51.100.1", CompleteRequest{
		UserPrompt: "next day",
	})
	if err != nil || resNextDay.DailyUsed != 1 || resNextDay.DailyRemaining != 1 {
		t.Fatalf("expected quota reset on next UTC day: %+v err=%v", resNextDay, err)
	}
}
