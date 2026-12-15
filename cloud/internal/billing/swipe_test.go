package billing

import (
	"context"
	"crypto/hmac"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strconv"
	"sync/atomic"
	"testing"
	"time"
)

func TestAuthoritativePlanAmount(t *testing.T) {
	amt, err := AuthoritativePlanAmount("pro", "monthly", 1, SwipeCurrencyUSD, 15.42)
	if err != nil || amt != 9.00 {
		t.Fatalf("expected 9.00 USD, got %v err=%v", amt, err)
	}
	amt, err = AuthoritativePlanAmount("pro", "annual", 1, SwipeCurrencyUSD, 15.42)
	if err != nil || amt != 84.00 {
		t.Fatalf("expected 84.00 USD, got %v err=%v", amt, err)
	}
	amt, err = AuthoritativePlanAmount("team", "annual", 4, SwipeCurrencyUSD, 15.42)
	if err != nil || amt != 720.00 {
		t.Fatalf("expected 720.00 USD for 4 annual team seats, got %v err=%v", amt, err)
	}
	amt, err = AuthoritativePlanAmount("pro", "monthly", 1, SwipeCurrencyMVR, 15.42)
	if err != nil || amt != 138.78 {
		t.Fatalf("expected 138.78 MVR, got %v err=%v", amt, err)
	}
	if _, err := AuthoritativePlanAmount("enterprise", "monthly", 1, SwipeCurrencyUSD, 15.42); !errors.Is(err, ErrInvalidCheckoutInput) {
		t.Fatalf("expected ErrInvalidCheckoutInput for unknown plan, got %v", err)
	}
}

func TestSwipeOAuthClientCreateAndPollPayment(t *testing.T) {
	var tokenCalls atomic.Int32
	var forceUnauthOnce atomic.Bool

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch {
		case r.Method == http.MethodPost && r.URL.Path == "/oauth2/token":
			r.Body = http.MaxBytesReader(w, r.Body, 64*1024)
			if err := r.ParseForm(); err != nil { //nolint:gosec // bounded by MaxBytesReader above in unit test server
				w.WriteHeader(http.StatusBadRequest)
				return
			}
			if r.FormValue("grant_type") != "client_credentials" || //nolint:gosec // bounded test request
				r.FormValue("client_id") != "cid_swipe_test" ||
				r.FormValue("client_secret") != "csec_swipe_test" { //nolint:gosec // bounded test request
				w.WriteHeader(http.StatusUnauthorized)
				return
			}
			n := tokenCalls.Add(1)
			w.Header().Set("Content-Type", "application/json")
			_ = json.NewEncoder(w).Encode(map[string]any{
				"access_token": fmt.Sprintf("tok_%d", n),
				"token_type":   "Bearer",
				"expires_in":   3600,
			})
		case r.Method == http.MethodPost && r.URL.Path == "/api/v1/payments":
			if r.Header.Get("Authorization") != "Bearer tok_1" {
				w.WriteHeader(http.StatusUnauthorized)
				return
			}
			var body SwipeCreatePaymentRequest
			if err := json.NewDecoder(r.Body).Decode(&body); err != nil {
				w.WriteHeader(http.StatusBadRequest)
				return
			}
			if body.Currency != SwipeCurrencyMVR || body.Type != SwipeTypeLink || body.Amount != 138.78 {
				t.Errorf("unexpected payment request: %+v", body)
				w.WriteHeader(http.StatusBadRequest)
				return
			}
			w.Header().Set("Content-Type", "application/json")
			w.WriteHeader(http.StatusCreated)
			_ = json.NewEncoder(w).Encode(SwipePaymentResponse{
				ID:         "019d4dad-2c1a-737a-8125-d5726c143688",
				Amount:     138.78,
				Currency:   "MVR",
				Status:     "PENDING",
				Reference:  "ST261188JK8E",
				ShortCode:  "QB8899",
				PaymentURL: "https://pay.swipe.mv/p/QB8899",
			})
		case r.Method == http.MethodGet && r.URL.Path == "/api/v1/payments/019d4dad-2c1a-737a-8125-d5726c143688":
			if forceUnauthOnce.Swap(false) {
				w.WriteHeader(http.StatusUnauthorized)
				return
			}
			w.Header().Set("Content-Type", "application/json")
			_ = json.NewEncoder(w).Encode(SwipePaymentResponse{
				ID:        "019d4dad-2c1a-737a-8125-d5726c143688",
				Amount:    138.78,
				Currency:  "MVR",
				Status:    "COMPLETED",
				Reference: "ST261188JK8E",
			})
		default:
			w.WriteHeader(http.StatusNotFound)
		}
	}))
	defer srv.Close()

	client := NewSwipeClient(SwipeConfig{ //nolint:gosec // synthetic unit test credentials
		APIBaseURL:   srv.URL,
		TokenURL:     srv.URL + "/oauth2/token",
		ClientID:     "cid_swipe_test",
		ClientSecret: "csec_swipe_test",
	})

	created, err := client.CreatePayment(context.Background(), SwipeCreatePaymentRequest{
		Amount:      138.78,
		Currency:    SwipeCurrencyMVR,
		Type:        SwipeTypeLink,
		Description: "QryBase Pro Monthly",
	})
	if err != nil {
		t.Fatalf("CreatePayment failed: %v", err)
	}
	if created.Reference != "ST261188JK8E" || created.PaymentURL != "https://pay.swipe.mv/p/QB8899" {
		t.Fatalf("unexpected CreatePayment response: %+v", created)
	}
	if tokenCalls.Load() != 1 {
		t.Fatalf("expected 1 oauth token call, got %d", tokenCalls.Load())
	}

	// Simulate expired/revoked token -> automatic 1-time token refresh retry succeeds.
	forceUnauthOnce.Store(true)
	polled, err := client.GetPaymentStatus(context.Background(), created.ID)
	if err != nil {
		t.Fatalf("GetPaymentStatus after 401 refresh failed: %v", err)
	}
	if polled.Status != "COMPLETED" {
		t.Fatalf("expected COMPLETED status, got %q", polled.Status)
	}
	if tokenCalls.Load() != 2 {
		t.Fatalf("expected 2 oauth token calls after 401 retry, got %d", tokenCalls.Load())
	}
}

func TestVerifyStandardWebhookSignature(t *testing.T) {
	rawKey := []byte("0123456789abcdef0123456789abcdef")
	secret := "whsec_" + base64.StdEncoding.EncodeToString(rawKey)
	webhookID := "9759e09e-51ac-4b09-8ebe-9c2703de82e0"
	now := time.Date(2026, 12, 14, 12, 0, 0, 0, time.UTC)
	ts := strconv.FormatInt(now.Unix(), 10)
	body := []byte(`{"eventType":"transaction.state_changed","data":{"transaction_id":"9759e09e-51ac-4b09-8ebe-9c2703de82e0","transaction_code":"ST261188JK8E","status":"COMPLETED","amount":138.78,"currency":"MVR"}}`)

	mac := hmac.New(sha256.New, rawKey)
	_, _ = mac.Write([]byte(webhookID + "." + ts + "." + string(body)))
	validSig := "v1," + base64.StdEncoding.EncodeToString(mac.Sum(nil))

	// Valid single signature
	if err := VerifyStandardWebhookSignature(secret, webhookID, ts, validSig, body, now); err != nil {
		t.Fatalf("expected valid webhook signature, got %v", err)
	}

	// Valid multi-signature header during secret rotation
	rotatedHeader := "v1,AAAAAAAAAAAAAAAAAAAAAAAAAAA= " + validSig
	if err := VerifyStandardWebhookSignature(secret, webhookID, ts, rotatedHeader, body, now); err != nil {
		t.Fatalf("expected valid rotated webhook signature, got %v", err)
	}

	// Tampered body must fail
	if err := VerifyStandardWebhookSignature(secret, webhookID, ts, validSig, append(body, ' '), now); !errors.Is(err, ErrInvalidWebhookSignature) {
		t.Fatalf("expected ErrInvalidWebhookSignature on tampered body, got %v", err)
	}

	// Stale timestamp (>5m old) must fail replay check
	staleTime := now.Add(10 * time.Minute)
	if err := VerifyStandardWebhookSignature(secret, webhookID, ts, validSig, body, staleTime); !errors.Is(err, ErrWebhookTimestampExpired) {
		t.Fatalf("expected ErrWebhookTimestampExpired, got %v", err)
	}

	// BML swipe-merchants-dev CLI raw-tail format (`whsec_<32hex>` signed with raw UTF-8 stripped bytes)
	bmlTail := "67c19f024d8b3e1a90c4f82e7b1135ad"
	bmlSecret := "whsec_" + bmlTail
	bmlMac := hmac.New(sha256.New, []byte(bmlTail))
	_, _ = bmlMac.Write([]byte(webhookID + "." + ts + "." + string(body)))
	bmlSig := "v1," + base64.StdEncoding.EncodeToString(bmlMac.Sum(nil))
	if err := VerifyStandardWebhookSignature(bmlSecret, webhookID, ts, bmlSig, body, now); err != nil {
		t.Fatalf("expected valid BML raw-tail whsec_ signature, got %v", err)
	}

	// Swipe Merchant Portal raw base64 secret without `whsec_` prefix (both decoded & raw UTF-8 accepted)
	portalSecret := base64.StdEncoding.EncodeToString(rawKey)
	if err := VerifyStandardWebhookSignature(portalSecret, webhookID, ts, validSig, body, now); err != nil {
		t.Fatalf("expected valid portal base64 secret signature, got %v", err)
	}
	portalRawMac := hmac.New(sha256.New, []byte(portalSecret))
	_, _ = portalRawMac.Write([]byte(webhookID + "." + ts + "." + string(body)))
	portalRawSig := "v1," + base64.StdEncoding.EncodeToString(portalRawMac.Sum(nil))
	if err := VerifyStandardWebhookSignature(portalSecret, webhookID, ts, portalRawSig, body, now); err != nil {
		t.Fatalf("expected valid portal raw UTF-8 secret signature, got %v", err)
	}
}

func TestValidateDonationInput(t *testing.T) {
	amt, curr, pt, vpa, name, msg, err := ValidateDonationInput(DonationRequest{
		Amount:        150.5,
		Currency:      "mvr",
		PaymentType:   "link",
		SupporterName: "  Aisha  ",
		Message:       "Love QryBase!",
	})
	if err != nil || amt != 150.5 || curr != SwipeCurrencyMVR || pt != SwipeTypeLink || vpa != "" || name != "Aisha" || msg != "Love QryBase!" {
		t.Fatalf("unexpected valid donation output: amt=%v curr=%v pt=%v err=%v", amt, curr, pt, err)
	}
	if _, _, _, _, _, _, err := ValidateDonationInput(DonationRequest{Amount: 5, Currency: "MVR"}); !errors.Is(err, ErrInvalidCheckoutInput) {
		t.Fatalf("expected MVR < 10 rejected, got %v", err)
	}
	if _, _, _, _, _, _, err := ValidateDonationInput(DonationRequest{Amount: 10, Currency: "USD", PaymentType: "CONTACT", RecipientVPA: "invalid"}); !errors.Is(err, ErrInvalidCheckoutInput) {
		t.Fatalf("expected CONTACT without valid VPA rejected, got %v", err)
	}
}
