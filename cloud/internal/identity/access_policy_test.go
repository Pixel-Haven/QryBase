package identity

import (
	"context"
	"errors"
	"slices"
	"testing"

	"github.com/pixelhaven/qrybase/cloud/internal/config"
)

func TestSuperadminAndDomainRestrictions_SaasVsSelfhosted(t *testing.T) {
	ctx := context.Background()

	// 1. Hosted SaaS defaults: pixelhaven.mv is superadmin domain
	saasCfg, err := config.Load(func(k string) (string, bool) {
		m := map[string]string{
			"PROFILE":                  "saas",
			"DATABASE_URL":             "postgres://u:p@localhost:5432/db",
			"SIGNING_ED25519_SEED_B64": "AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyA",
			"PUBLIC_API_ORIGIN":        "https://api.qrybase.dev",
			"PUBLIC_ACCOUNT_ORIGIN":    "https://account.qrybase.dev",
			"PUBLIC_SHARE_ORIGIN":      "https://share.qrybase.dev",
		}
		v, ok := m[k]
		return v, ok
	})
	if err != nil {
		t.Fatalf("load saas config: %v", err)
	}
	if !slices.Contains(saasCfg.SuperadminDomains, "pixelhaven.mv") {
		t.Fatalf("expected pixelhaven.mv in saas SuperadminDomains, got %v", saasCfg.SuperadminDomains)
	}
	saasSvc := &Service{cfg: saasCfg}
	if !saasSvc.IsSuperadmin(ctx, Account{Email: "hello@pixelhaven.mv"}) {
		t.Fatalf("expected hello@pixelhaven.mv to be superadmin on PROFILE=saas")
	}
	if saasSvc.IsSuperadmin(ctx, Account{Email: "user@example.com"}) {
		t.Fatalf("expected user@example.com NOT to be superadmin on PROFILE=saas")
	}

	// 2. Self-hosted defaults: pixelhaven.mv is NOT superadmin; custom admin + allowed domains enforced
	selfCfg, err := config.Load(func(k string) (string, bool) {
		m := map[string]string{
			"PROFILE":                  "selfhosted",
			"DATABASE_URL":             "postgres://u:p@localhost:5432/db",
			"SIGNING_ED25519_SEED_B64": "AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyA",
			"PUBLIC_API_ORIGIN":        "https://qrybase.acme.internal",
			"PUBLIC_ACCOUNT_ORIGIN":    "https://qrybase.acme.internal",
			"PUBLIC_SHARE_ORIGIN":      "https://qrybase.acme.internal",
			"SUPERADMIN_EMAILS":        "ops@other-admin.io",
			"ALLOWED_SIGNUP_DOMAINS":   "acme.internal, @Subsidiary.IO",
		}
		v, ok := m[k]
		return v, ok
	})
	if err != nil {
		t.Fatalf("load selfhosted config: %v", err)
	}
	if slices.Contains(selfCfg.SuperadminDomains, "pixelhaven.mv") {
		t.Fatalf("pixelhaven.mv MUST NOT be superadmin domain on PROFILE=selfhosted")
	}
	selfSvc := &Service{cfg: selfCfg}
	if selfSvc.IsSuperadmin(ctx, Account{Email: "hello@pixelhaven.mv"}) {
		t.Fatalf("hello@pixelhaven.mv MUST NOT be superadmin on PROFILE=selfhosted")
	}
	if !selfSvc.IsSuperadmin(ctx, Account{Email: "ops@other-admin.io"}) {
		t.Fatalf("expected configured SUPERADMIN_EMAILS ops@other-admin.io to be superadmin")
	}
	if !selfSvc.IsSuperadmin(ctx, Account{Email: "bootstrap@any.dev", IsServerAdmin: true}) {
		t.Fatalf("expected IsServerAdmin account to be superadmin on selfhosted")
	}

	// Allowed domain checks
	if err := selfSvc.CheckEmailDomainAllowed(ctx, "alice@acme.internal"); err != nil {
		t.Fatalf("expected allowed domain acme.internal to pass, got %v", err)
	}
	if err := selfSvc.CheckEmailDomainAllowed(ctx, "bob@subsidiary.io"); err != nil {
		t.Fatalf("expected allowed domain subsidiary.io to pass, got %v", err)
	}
	if err := selfSvc.CheckEmailDomainAllowed(ctx, "ops@other-admin.io"); err != nil {
		t.Fatalf("expected superadmin email to bypass domain restriction to prevent lockout, got %v", err)
	}
	if err := selfSvc.CheckEmailDomainAllowed(ctx, "intruder@gmail.com"); !errors.Is(err, ErrDomainNotAllowed) {
		t.Fatalf("expected ErrDomainNotAllowed for intruder@gmail.com, got %v", err)
	}
}
