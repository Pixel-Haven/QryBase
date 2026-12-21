package config_test

import (
	"testing"

	"github.com/pixelhaven/qrybase/cloud/internal/config"
)

func TestConfigValidation(t *testing.T) {
	t.Parallel()

	base := map[string]string{ //nolint:gosec // synthetic unit test configuration fixture
		"PROFILE":                  "selfhosted",
		"DATABASE_URL":             "postgres://qrybase:pass@127.0.0.1:5432/qrybase",
		"PUBLIC_API_ORIGIN":        "https://qrybase.acme.internal",
		"SIGNING_ED25519_SEED_B64": "AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyA",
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
	if cfg.PublicAccountOrigin != "https://qrybase.acme.internal" {
		t.Fatalf("expected PUBLIC_ACCOUNT_ORIGIN to default to PUBLIC_API_ORIGIN, got %q", cfg.PublicAccountOrigin)
	}

	// All-zero placeholder Ed25519 seed MUST be rejected fail-fast!
	zeroSeed := map[string]string{}
	for k, v := range base {
		zeroSeed[k] = v
	}
	zeroSeed["SIGNING_ED25519_SEED_B64"] = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
	if _, err := config.Load(lookup(zeroSeed)); err == nil {
		t.Fatal("expected fail-fast error for all-zero SIGNING_ED25519_SEED_B64")
	}

	// ALLOW_DEV_AUTH=true on non-loopback or PROFILE=saas MUST be rejected!
	devRemote := map[string]string{}
	for k, v := range base {
		devRemote[k] = v
	}
	devRemote["ALLOW_DEV_AUTH"] = "true"
	if _, err := config.Load(lookup(devRemote)); err == nil {
		t.Fatal("expected fail-fast error for ALLOW_DEV_AUTH=true on non-loopback origin")
	}

	// Invalid boolean/integer policy env vars MUST fail fast instead of failing open!
	badBool := map[string]string{}
	for k, v := range base {
		badBool[k] = v
	}
	badBool["POLICY_PASSWORD_SYNC"] = "fals"
	if _, err := config.Load(lookup(badBool)); err == nil {
		t.Fatal("expected fail-fast error for invalid boolean POLICY_PASSWORD_SYNC")
	}

	// Plain HTTP on non-loopback origin MUST fail fast.
	plainHTTP := map[string]string{}
	for k, v := range base {
		plainHTTP[k] = v
	}
	plainHTTP["PUBLIC_API_ORIGIN"] = "http://qrybase.acme.internal"
	if _, err := config.Load(lookup(plainHTTP)); err == nil {
		t.Fatal("expected fail-fast error for non-loopback http:// PUBLIC_API_ORIGIN")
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

	// AUTH_EMAIL_LOGIN_MODE=magic_link or both MUST fail fast if outbound email is not configured.
	for _, mode := range []string{"magic_link", "both"} {
		m := map[string]string{}
		for k, v := range base {
			m[k] = v
		}
		m["AUTH_EMAIL_LOGIN_MODE"] = mode
		if _, err := config.Load(lookup(m)); err == nil {
			t.Fatalf("expected fail-fast error when AUTH_EMAIL_LOGIN_MODE=%q without mail config", mode)
		}
		m["MAIL_DRIVER"] = "smtp"
		m["MAIL_FROM_ADDRESS"] = "auth@acme.internal"
		m["SMTP_HOST"] = "smtp.acme.internal"
		loadedCfg, err := config.Load(lookup(m))
		if err != nil {
			t.Fatalf("expected AUTH_EMAIL_LOGIN_MODE=%q to succeed once SMTP is configured: %v", mode, err)
		}
		if loadedCfg.AuthEmailLoginMode != mode || !loadedCfg.MailConfigured() {
			t.Fatalf("unexpected mail login config: mode=%q mail=%v", loadedCfg.AuthEmailLoginMode, loadedCfg.MailConfigured())
		}
	}

	// Google OAuth must be disabled by default and fail fast if only one of ID/Secret is set.
	if cfg.GoogleOAuthEnabled() {
		t.Fatal("expected Google OAuth disabled by default")
	}
	partialGoogle := map[string]string{}
	for k, v := range base {
		partialGoogle[k] = v
	}
	partialGoogle["GOOGLE_OAUTH_CLIENT_ID"] = "only-id.apps.googleusercontent.com"
	if _, err := config.Load(lookup(partialGoogle)); err == nil {
		t.Fatal("expected fail-fast error when GOOGLE_OAUTH_CLIENT_SECRET is missing")
	}
	fullGoogle := map[string]string{}
	for k, v := range partialGoogle {
		fullGoogle[k] = v
	}
	fullGoogle["GOOGLE_OAUTH_CLIENT_SECRET"] = "secret-value"
	gCfg, err := config.Load(lookup(fullGoogle))
	if err != nil {
		t.Fatalf("expected valid Google OAuth config: %v", err)
	}
	if !gCfg.GoogleOAuthEnabled() {
		t.Fatal("expected GoogleOAuthEnabled() == true when both ID and secret are set")
	}
}
