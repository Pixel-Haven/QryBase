// Package config loads and validates fail-fast runtime settings for qrybase-cloud.
package config

import (
	"crypto/ed25519"
	"encoding/base64"
	"errors"
	"fmt"
	"net/netip"
	"net/url"
	"os"
	"strconv"
	"strings"
	"time"
)

// Profile controls whether qrybase-cloud runs as PixelHaven Managed Cloud or self-hosted.
type Profile string

// Deployment profile values.
const (
	ProfileSaas       Profile = "saas"
	ProfileSelfhosted Profile = "selfhosted"
)

// ClientIPMode controls how client IP addresses are extracted behind proxies.
type ClientIPMode string

// Client IP extraction mode values.
const (
	ClientIPModeNone   ClientIPMode = "none"
	ClientIPModeXFF    ClientIPMode = "xff"
	ClientIPModeHeader ClientIPMode = "header"
)

// Config holds validated runtime configuration for qrybase-cloud.
type Config struct {
	Profile             Profile
	ListenAddr          string
	DatabaseURL         string
	PublicAPIOrigin     string
	PublicShareOrigin   string
	PublicAccountOrigin string
	SigningPrivateKey   ed25519.PrivateKey
	ClientIPMode        ClientIPMode
	ClientIPHeader      string
	TrustedProxyCIDRs   []netip.Prefix
	PasswordSync        bool
	HistorySync         bool
	SharesEnabled       bool
	ShareMaxLinks       int
	ShareMaxRows        int
	RateLimitPerMinute  int
	AccessTokenTTL      time.Duration
	RefreshTokenTTL     time.Duration
	StepUpWindow        time.Duration

	// Self-hosted upstream OIDC IdP settings (optional when using bootstrap/dev mode)
	OIDCIssuerURL     string
	OIDCClientID      string
	OIDCClientSecret  string
	OIDCAdminGroupIDs []string
	AllowDevAuth      bool
}

// LoadFromEnv parses and validates runtime configuration from environment variables.
func LoadFromEnv() (Config, error) {
	return Load(os.LookupEnv)
}

// Load parses and validates configuration using the provided lookup function.
func Load(lookup func(string) (string, bool)) (Config, error) {
	get := func(key, fallback string) string {
		if v, ok := lookup(key); ok && strings.TrimSpace(v) != "" {
			return strings.TrimSpace(v)
		}
		return fallback
	}

	profileRaw := get("PROFILE", string(ProfileSelfhosted))
	profile := Profile(strings.ToLower(profileRaw))
	if profile != ProfileSaas && profile != ProfileSelfhosted {
		return Config{}, fmt.Errorf("invalid PROFILE %q: must be %q or %q", profileRaw, ProfileSaas, ProfileSelfhosted)
	}

	dbURL := get("DATABASE_URL", "")
	if dbURL == "" {
		return Config{}, errors.New("DATABASE_URL is required")
	}

	apiOrigin := strings.TrimRight(get("PUBLIC_API_ORIGIN", ""), "/")
	if apiOrigin == "" {
		return Config{}, errors.New("PUBLIC_API_ORIGIN is required")
	}
	if err := validateOrigin(apiOrigin); err != nil {
		return Config{}, fmt.Errorf("invalid PUBLIC_API_ORIGIN: %w", err)
	}

	shareOrigin := strings.TrimRight(get("PUBLIC_SHARE_ORIGIN", apiOrigin), "/")
	if err := validateOrigin(shareOrigin); err != nil {
		return Config{}, fmt.Errorf("invalid PUBLIC_SHARE_ORIGIN: %w", err)
	}

	accountOrigin := strings.TrimRight(get("PUBLIC_ACCOUNT_ORIGIN", shareOrigin), "/")
	if err := validateOrigin(accountOrigin); err != nil {
		return Config{}, fmt.Errorf("invalid PUBLIC_ACCOUNT_ORIGIN: %w", err)
	}

	signingKey, err := parseSigningKey(get("SIGNING_ED25519_SEED_B64", ""))
	if err != nil {
		return Config{}, err
	}

	ipMode := ClientIPMode(strings.ToLower(get("CLIENT_IP_MODE", string(ClientIPModeNone))))
	var trustedCIDRs []netip.Prefix
	clientIPHeader := get("CLIENT_IP_HEADER", "")
	switch ipMode {
	case ClientIPModeNone:
		// Direct remote address only.
	case ClientIPModeXFF:
		trustedCIDRs, err = parseCIDRs(get("TRUSTED_PROXY_CIDRS", ""))
		if err != nil || len(trustedCIDRs) == 0 {
			return Config{}, errors.New("TRUSTED_PROXY_CIDRS must list at least one valid CIDR when CLIENT_IP_MODE=xff")
		}
	case ClientIPModeHeader:
		if clientIPHeader == "" {
			return Config{}, errors.New("CLIENT_IP_HEADER is required when CLIENT_IP_MODE=header")
		}
		trustedCIDRs, err = parseCIDRs(get("TRUSTED_PROXY_CIDRS", ""))
		if err != nil || len(trustedCIDRs) == 0 {
			return Config{}, errors.New("TRUSTED_PROXY_CIDRS must list at least one valid CIDR when CLIENT_IP_MODE=header")
		}
	default:
		return Config{}, fmt.Errorf("invalid CLIENT_IP_MODE %q: must be none, xff, or header", ipMode)
	}

	passwordSync := parseBool(get("POLICY_PASSWORD_SYNC", "true"), true)
	historySync := parseBool(get("POLICY_HISTORY_SYNC", "true"), true)
	sharesEnabled := parseBool(get("POLICY_SHARES_ENABLED", "true"), true)
	shareMaxLinks := parseInt(get("SHARE_MAX_LINKS", "250"), 250)
	shareMaxRows := parseInt(get("SHARE_MAX_ROWS", "50000"), 50000)
	rateLimit := parseInt(get("RATE_LIMIT_PER_MINUTE", "300"), 300)
	allowDevAuth := parseBool(get("ALLOW_DEV_AUTH", "false"), false)

	var adminGroups []string
	if rawGroups := get("OIDC_ADMIN_GROUP_IDS", ""); rawGroups != "" {
		for _, g := range strings.Split(rawGroups, ",") {
			if t := strings.TrimSpace(g); t != "" {
				adminGroups = append(adminGroups, t)
			}
		}
	}

	cfg := Config{
		Profile:             profile,
		ListenAddr:          get("LISTEN_ADDR", ":8080"),
		DatabaseURL:         dbURL,
		PublicAPIOrigin:     apiOrigin,
		PublicShareOrigin:   shareOrigin,
		PublicAccountOrigin: accountOrigin,
		SigningPrivateKey:   signingKey,
		ClientIPMode:        ipMode,
		ClientIPHeader:      clientIPHeader,
		TrustedProxyCIDRs:   trustedCIDRs,
		PasswordSync:        passwordSync,
		HistorySync:         historySync,
		SharesEnabled:       sharesEnabled,
		ShareMaxLinks:       shareMaxLinks,
		ShareMaxRows:        shareMaxRows,
		RateLimitPerMinute:  rateLimit,
		AccessTokenTTL:      15 * time.Minute,
		RefreshTokenTTL:     30 * 24 * time.Hour,
		StepUpWindow:        5 * time.Minute,
		OIDCIssuerURL:       get("OIDC_ISSUER_URL", ""),
		OIDCClientID:        get("OIDC_CLIENT_ID", ""),
		OIDCClientSecret:    get("OIDC_CLIENT_SECRET", ""),
		OIDCAdminGroupIDs:   adminGroups,
		AllowDevAuth:        allowDevAuth,
	}

	return cfg, nil
}

// MaxDevicesPerAccount returns nil (unlimited) in selfhosted profile and 3 in saas profile.
func (c Config) MaxDevicesPerAccount() *int {
	if c.Profile == ProfileSelfhosted {
		return nil
	}
	v := 3
	return &v
}

// BillingEnabled is strictly false in selfhosted deployments.
func (c Config) BillingEnabled() bool {
	return c.Profile == ProfileSaas
}

func validateOrigin(raw string) error {
	u, err := url.Parse(raw)
	if err != nil {
		return err
	}
	if u.Scheme != "https" && u.Scheme != "http" {
		return fmt.Errorf("scheme must be https or http, got %q", u.Scheme)
	}
	if u.Host == "" {
		return errors.New("host is required")
	}
	if u.User != nil {
		return errors.New("origin must not contain userinfo")
	}
	if u.Path != "" && u.Path != "/" {
		return errors.New("origin must not contain a path")
	}
	if u.RawQuery != "" || u.Fragment != "" {
		return errors.New("origin must not contain query or fragment")
	}
	return nil
}

func parseSigningKey(seedB64 string) (ed25519.PrivateKey, error) {
	if seedB64 == "" {
		return nil, errors.New("SIGNING_ED25519_SEED_B64 is required (base64url/standard 32-byte Ed25519 seed)")
	}
	seed, err := base64.RawURLEncoding.DecodeString(seedB64)
	if err != nil {
		seed, err = base64.StdEncoding.DecodeString(seedB64)
		if err != nil {
			return nil, fmt.Errorf("decode SIGNING_ED25519_SEED_B64: %w", err)
		}
	}
	defer func() {
		for i := range seed {
			seed[i] = 0
		}
	}()
	if len(seed) != ed25519.SeedSize {
		return nil, fmt.Errorf("SIGNING_ED25519_SEED_B64 must decode to %d bytes, got %d", ed25519.SeedSize, len(seed))
	}
	return ed25519.NewKeyFromSeed(seed), nil
}

func parseCIDRs(raw string) ([]netip.Prefix, error) {
	if strings.TrimSpace(raw) == "" {
		return nil, nil
	}
	parts := strings.Split(raw, ",")
	out := make([]netip.Prefix, 0, len(parts))
	for _, p := range parts {
		p = strings.TrimSpace(p)
		if p == "" {
			continue
		}
		prefix, err := netip.ParsePrefix(p)
		if err != nil {
			return nil, fmt.Errorf("invalid CIDR %q: %w", p, err)
		}
		out = append(out, prefix)
	}
	return out, nil
}

func parseBool(raw string, fallback bool) bool {
	b, err := strconv.ParseBool(raw)
	if err != nil {
		return fallback
	}
	return b
}

func parseInt(raw string, fallback int) int {
	n, err := strconv.Atoi(raw)
	if err != nil || n <= 0 {
		return fallback
	}
	return n
}
