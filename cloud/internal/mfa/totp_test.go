package mfa

import (
	"bytes"
	"strings"
	"testing"
	"time"

	"github.com/google/uuid"
)

func TestRFC6238KnownVectorAndReplayProtection(t *testing.T) {
	// RFC 6238 Appendix B test secret for SHA-1: "12345678901234567890"
	secret := []byte("12345678901234567890")

	// Time = 59s -> step 1 -> 8-digit 94287082 -> 6-digit 287082
	t59 := time.Unix(59, 0).UTC()
	if got := GenerateTOTPCode(secret, t59); got != "287082" {
		t.Fatalf("expected RFC 6238 6-digit code 287082 at t=59, got %s", got)
	}

	// Time = 1111111109 -> 8-digit 07081804 -> 6-digit 081804
	t1 := time.Unix(1111111109, 0).UTC()
	if got := GenerateTOTPCode(secret, t1); got != "081804" {
		t.Fatalf("expected RFC 6238 6-digit code 081804 at t=1111111109, got %s", got)
	}

	// Verify with ±1 step tolerance and replay rejection.
	step, ok := VerifyTOTPCode(secret, "081 804", t1.Add(30*time.Second), 0)
	if !ok || step != 1111111109/30 {
		t.Fatalf("expected code to verify within +1 step skew, got ok=%v step=%d", ok, step)
	}
	if _, ok := VerifyTOTPCode(secret, "081804", t1, step); ok {
		t.Fatal("expected replay at same step to be rejected")
	}
}

func TestSecretEncryptionRoundTripAndAADBinding(t *testing.T) {
	seed := bytes.Repeat([]byte{0x42}, 32)
	svc, err := New(nil, "QryBase", seed)
	if err != nil {
		t.Fatalf("New: %v", err)
	}

	raw, b32, err := GenerateSecret()
	if err != nil {
		t.Fatalf("GenerateSecret: %v", err)
	}
	uri := BuildOTPAuthURI("QryBase", "alice@example.com", b32)
	if !strings.HasPrefix(uri, "otpauth://totp/QryBase:alice@example.com?") || !strings.Contains(uri, "secret="+b32) {
		t.Fatalf("unexpected otpauth URI: %s", uri)
	}

	accA := uuid.New()
	accB := uuid.New()
	ct, err := svc.encryptSecret(accA, raw)
	if err != nil {
		t.Fatalf("encryptSecret: %v", err)
	}
	pt, err := svc.decryptSecret(accA, ct)
	if err != nil || !bytes.Equal(pt, raw) {
		t.Fatalf("decryptSecret roundtrip failed: err=%v", err)
	}
	if _, err := svc.decryptSecret(accB, ct); err == nil {
		t.Fatal("expected decryption under a different account AAD to fail")
	}
}

func TestGenerateRecoveryCodes(t *testing.T) {
	codes, err := GenerateRecoveryCodes(10)
	if err != nil {
		t.Fatalf("GenerateRecoveryCodes: %v", err)
	}
	if len(codes) != 10 {
		t.Fatalf("expected 10 recovery codes, got %d", len(codes))
	}
	seen := make(map[string]struct{})
	for _, c := range codes {
		if len(c) != 9 || c[4] != '-' {
			t.Fatalf("unexpected recovery code format: %q", c)
		}
		if _, dup := seen[c]; dup {
			t.Fatalf("duplicate recovery code: %q", c)
		}
		seen[c] = struct{}{}
	}
}
