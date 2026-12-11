package sync_test

import (
	"testing"

	qbsync "github.com/pixelhaven/qrybase/cloud/internal/sync"
)

func TestMergePatchAndSecretKeyGuard(t *testing.T) {
	t.Parallel()

	target := map[string]any{
		"name": "Prod PG",
		"host": "10.0.4.12",
		"tls":  map[string]any{"mode": "verify-full", "ca": "old"},
	}
	patch := map[string]any{
		"name": "Prod Billing PG",
		"tls":  map[string]any{"ca": nil, "sni": "billing.internal"},
	}
	merged := qbsync.ApplyMergePatch(target, patch)
	if merged["name"] != "Prod Billing PG" {
		t.Fatalf("expected updated name, got %v", merged["name"])
	}
	tlsObj, ok := merged["tls"].(map[string]any)
	if !ok {
		t.Fatalf("expected nested tls object")
	}
	if _, exists := tlsObj["ca"]; exists {
		t.Fatal("expected null merge patch field to delete key")
	}
	if tlsObj["sni"] != "billing.internal" || tlsObj["mode"] != "verify-full" {
		t.Fatalf("unexpected merged tls: %+v", tlsObj)
	}

	if bad, found := qbsync.ContainsSecretKey(map[string]any{"ssh": map[string]any{"private_key": "-----BEGIN"}}); !found || bad != "private_key" {
		t.Fatalf("expected private_key to trigger secret_key guard")
	}
	if bad, found := qbsync.ContainsSecretKey(map[string]any{"secret_envelope_id": "env-123", "secret_kind": "db_password", "has_password": true}); found {
		t.Fatalf("unexpected rejection of safe reference field %q", bad)
	}
	// Non-canonical punctuation / fullwidth variants must be rejected just like Rust qb-records.
	for _, tricky := range []string{"secret-envelope-id", "ｈａｓ_ｐａｓｓｗｏｒｄ", "db_pａｓｓｗｏｒｄ"} {
		if _, found := qbsync.ContainsSecretKey(map[string]any{tricky: "x"}); !found {
			t.Fatalf("expected obfuscated secret key %q to be rejected", tricky)
		}
	}
}
