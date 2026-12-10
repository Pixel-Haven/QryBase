package config_test

import (
	"testing"

	"github.com/pixelhaven/qrybase/cloud/internal/config"
)

func TestConfigValidation(t *testing.T) {
	t.Parallel()

	base := map[string]string{
		"PROFILE":                  "selfhosted",
		"DATABASE_URL":             "postgres://qrybase:pass@127.0.0.1:5432/qrybase",
		"PUBLIC_API_ORIGIN":        "https://qrybase.acme.internal",
		"SIGNING_ED25519_SEED_B64": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
		"CLIENT_IP_MODE":           "none",
	}
	lookup := func(m map[string]string) func(string) (string, bool) {
		return func(k string) (string, bool) {
			v, ok := m[k]
			return v, ok
		}
	}

	cfg, err := config.Load(lookup(base))
	if err != nil {
		t.Fatalf("expected valid selfhosted config: %v", err)
	}
	if cfg.BillingEnabled() {
		t.Fatal("billing MUST be disabled in selfhosted profile")
	}
	if cfg.MaxDevicesPerAccount() != nil {
		t.Fatal("selfhosted profile MUST allow unlimited devices")
	}

	// XFF without trusted CIDRs must fail fast.
	badXFF := map[string]string{}
	for k, v := range base {
		badXFF[k] = v
	}
	badXFF["CLIENT_IP_MODE"] = "xff"
	if _, err := config.Load(lookup(badXFF)); err == nil {
		t.Fatal("expected fail-fast error when CLIENT_IP_MODE=xff lacks TRUSTED_PROXY_CIDRS")
	}

	// Valid SaaS profile enables billing and 3-device cap.
	saasMap := map[string]string{}
	for k, v := range base {
		saasMap[k] = v
	}
	saasMap["PROFILE"] = "saas"
	saasCfg, err := config.Load(lookup(saasMap))
	if err != nil {
		t.Fatalf("expected valid saas config: %v", err)
	}
	if !saasCfg.BillingEnabled() {
		t.Fatal("expected billing enabled in saas profile")
	}
	if saasCfg.MaxDevicesPerAccount() == nil || *saasCfg.MaxDevicesPerAccount() != 3 {
		t.Fatal("expected 3-device cap in saas profile")
	}

	// Origins containing userinfo, query strings, or fragments must fail fast.
	for _, badOrigin := range []string{
		"https://user:pass@qrybase.acme.internal",
		"https://qrybase.acme.internal?foo=bar",
		"https://qrybase.acme.internal#frag",
	} {
		badMap := map[string]string{}
		for k, v := range base {
			badMap[k] = v
		}
		badMap["PUBLIC_API_ORIGIN"] = badOrigin
		if _, err := config.Load(lookup(badMap)); err == nil {
			t.Fatalf("expected fail-fast error for invalid PUBLIC_API_ORIGIN %q", badOrigin)
		}
	}
}
