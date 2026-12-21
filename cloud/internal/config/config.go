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

	// OTA Update feed settings (defaults to https://qrybase.dev/downloads/manifest.json in SaaS mode;
	// strictly empty/air-gapped by default in selfhosted mode unless operator sets them).
	UpdateManifestURL  string
	UpdateManifestFile string

	// Optional Cloudflare Workers AI free daily quota relay (strictly disabled when unset).
	CFAIAccountID        string
	CFAIAPIToken         string
	CFAIModel            string
	CFAIDailyUserLimit   int
	CFAIDailyGlobalLimit int

	// Optional Google Sign-In (OIDC Authorization Code + PKCE + RS256 JWKS verification).
	// Strictly disabled when GOOGLE_OAUTH_CLIENT_ID is empty (preserves air-gapped selfhosted mode).
	GoogleOAuthClientID     string
	GoogleOAuthClientSecret string
	GoogleOAuthAuthURL      string
	GoogleOAuthTokenURL     string
	GoogleOAuthJWKSURL      string

	// Swipe Merchants API (https://api.swipe.mv) default payment acceptance in PROFILE=saas.
	// Strictly disabled and unmounted when PROFILE=selfhosted.
	SwipeAPIBaseURL       string
	SwipeTokenURL         string
	SwipeClientID         string
	SwipeClientSecret     string
	SwipeWebhookSecret    string
	SwipeMVRPerUSD        float64
	SwipeAmountMinorUnits bool

	// Superadmin governance & optional email domain restrictions.
	// In PROFILE=saas, pixelhaven.mv is a default superadmin domain.
	// In PROFILE=selfhosted, operators configure their own superadmins and optional allowed domains.
	SuperadminEmails     []string
	SuperadminDomains    []string
	AllowedSignupDomains []string

	// Transactional outbound email (Gmail API HTTPS or SMTP). Strictly disabled when unconfigured
	// so air-gapped PROFILE=selfhosted deployments make zero outbound calls.
	MailDriver           string
	MailFromAddress      string
	MailFromName         string
	GmailAPIClientID     string
	GmailAPIClientSecret string
	GmailAPIRefreshToken string
	GmailAPITokenURL     string
	GmailAPISendURL      string
	SMTPHost             string
	SMTPPort             int
	SMTPUsername         string
	SMTPPassword         string
	SMTPTLS              bool

	// Email login authentication mode ("password", "magic_link", or "both").
	// Enabling "magic_link" or "both" strictly requires outbound email to be configured first.
	AuthEmailLoginMode string

	// WebAuthn / FIDO2 passkey Relying Party settings.
	WebAuthnRPID   string
	WebAuthnRPName string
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

	apiOrigin, err := normalizeAndValidateOrigin(get("PUBLIC_API_ORIGIN", ""), profile == ProfileSaas)
	if err != nil {
		return Config{}, fmt.Errorf("invalid PUBLIC_API_ORIGIN: %w", err)
	}

	shareOrigin, err := normalizeAndValidateOrigin(get("PUBLIC_SHARE_ORIGIN", apiOrigin), profile == ProfileSaas)
	if err != nil {
		return Config{}, fmt.Errorf("invalid PUBLIC_SHARE_ORIGIN: %w", err)
	}

	// Default PUBLIC_ACCOUNT_ORIGIN to apiOrigin (never shareOrigin, which hosts untrusted public shares).
	accountOrigin, err := normalizeAndValidateOrigin(get("PUBLIC_ACCOUNT_ORIGIN", apiOrigin), profile == ProfileSaas)
	if err != nil {
		return Config{}, fmt.Errorf("invalid PUBLIC_ACCOUNT_ORIGIN: %w", err)
	}

	signingKey, err := parseSigningKey(get("SIGNING_ED25519_SEED_B64", ""))
	if err != nil {
		return Config{}, err
	}
	loaded := false
	defer func() {
		if !loaded {
			for i := range signingKey {
				signingKey[i] = 0
			}
		}
	}()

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

	passwordSync, err := parseBoolStrict("POLICY_PASSWORD_SYNC", get("POLICY_PASSWORD_SYNC", "true"))
	if err != nil {
		return Config{}, err
	}
	historySync, err := parseBoolStrict("POLICY_HISTORY_SYNC", get("POLICY_HISTORY_SYNC", "true"))
	if err != nil {
		return Config{}, err
	}
	sharesEnabled, err := parseBoolStrict("POLICY_SHARES_ENABLED", get("POLICY_SHARES_ENABLED", "true"))
	if err != nil {
		return Config{}, err
	}
	shareMaxLinks, err := parseIntStrict("SHARE_MAX_LINKS", get("SHARE_MAX_LINKS", "250"), 0, 1_000_000)
	if err != nil {
		return Config{}, err
	}
	shareMaxRows, err := parseIntStrict("SHARE_MAX_ROWS", get("SHARE_MAX_ROWS", "50000"), 1, 1_000_000)
	if err != nil {
		return Config{}, err
	}
	rateLimit, err := parseIntStrict("RATE_LIMIT_PER_MINUTE", get("RATE_LIMIT_PER_MINUTE", "300"), 1, 1_000_000)
	if err != nil {
		return Config{}, err
	}
	allowDevAuth, err := parseBoolStrict("ALLOW_DEV_AUTH", get("ALLOW_DEV_AUTH", "false"))
	if err != nil {
		return Config{}, err
	}
	if allowDevAuth {
		if profile == ProfileSaas {
			return Config{}, errors.New("ALLOW_DEV_AUTH=true is forbidden when PROFILE=saas")
		}
		if !isLoopbackOrigin(apiOrigin) {
			return Config{}, errors.New("ALLOW_DEV_AUTH=true is only permitted on loopback PUBLIC_API_ORIGIN (127.0.0.1, ::1, or localhost)")
		}
	}

	oidcIssuer := get("OIDC_ISSUER_URL", "")
	if oidcIssuer != "" {
		if err := validateOIDCIssuer(oidcIssuer); err != nil {
			return Config{}, fmt.Errorf("invalid OIDC_ISSUER_URL: %w", err)
		}
	}

	var adminGroups []string
	if rawGroups := get("OIDC_ADMIN_GROUP_IDS", ""); rawGroups != "" {
		for _, g := range strings.Split(rawGroups, ",") {
			if t := strings.TrimSpace(g); t != "" {
				adminGroups = append(adminGroups, t)
			}
		}
	}

	defaultManifestURL := ""
	if profile == ProfileSaas {
		defaultManifestURL = strings.TrimRight(accountOrigin, "/") + "/downloads/manifest.json"
	}
	updateManifestURL := get("UPDATE_MANIFEST_URL", defaultManifestURL)
	if updateManifestURL != "" {
		if _, err := normalizeAndValidateOrigin(updateManifestURL, profile == ProfileSaas); err != nil {
			// Accept full manifest URLs with paths as long as their scheme/host are valid.
			u, uErr := url.Parse(updateManifestURL)
			if uErr != nil || u.Host == "" || (u.Scheme != "https" && (u.Scheme != "http" || !isLoopbackHost(u.Hostname()))) {
				return Config{}, fmt.Errorf("invalid UPDATE_MANIFEST_URL %q", updateManifestURL)
			}
		}
	}
	updateManifestFile := get("UPDATE_MANIFEST_FILE", "")

	cfAIDailyUserLimit, err := parseIntStrict("CF_AI_DAILY_USER_LIMIT", get("CF_AI_DAILY_USER_LIMIT", "25"), 1, 10_000)
	if err != nil {
		return Config{}, err
	}
	cfAIDailyGlobalLimit, err := parseIntStrict("CF_AI_DAILY_GLOBAL_LIMIT", get("CF_AI_DAILY_GLOBAL_LIMIT", "400"), 1, 100_000)
	if err != nil {
		return Config{}, err
	}

	swipeMVRPerUSD := 15.42
	if rawRate := get("SWIPE_MVR_PER_USD", ""); rawRate != "" {
		parsedRate, rErr := strconv.ParseFloat(rawRate, 64)
		if rErr != nil || parsedRate <= 0 || parsedRate > 1000 {
			return Config{}, fmt.Errorf("invalid SWIPE_MVR_PER_USD %q", rawRate)
		}
		swipeMVRPerUSD = parsedRate
	}
	swipeAmountMinorUnits, err := parseBoolStrict("SWIPE_AMOUNT_MINOR_UNITS", get("SWIPE_AMOUNT_MINOR_UNITS", "false"))
	if err != nil {
		return Config{}, err
	}
	googleClientID := get("GOOGLE_OAUTH_CLIENT_ID", "")
	googleClientSecret := get("GOOGLE_OAUTH_CLIENT_SECRET", "")
	if (googleClientID == "") != (googleClientSecret == "") {
		return Config{}, errors.New("GOOGLE_OAUTH_CLIENT_ID and GOOGLE_OAUTH_CLIENT_SECRET must both be set when enabling Google Sign-In")
	}
	googleAuthURL := get("GOOGLE_OAUTH_AUTH_URL", "https://accounts.google.com/o/oauth2/v2/auth")
	googleTokenURL := get("GOOGLE_OAUTH_TOKEN_URL", "https://oauth2.googleapis.com/token")
	googleJWKSURL := get("GOOGLE_OAUTH_JWKS_URL", "https://www.googleapis.com/oauth2/v3/certs")
	if googleClientID != "" {
		for envName, rawURL := range map[string]string{
			"GOOGLE_OAUTH_AUTH_URL":  googleAuthURL,
			"GOOGLE_OAUTH_TOKEN_URL": googleTokenURL,
			"GOOGLE_OAUTH_JWKS_URL":  googleJWKSURL,
		} {
			u, uErr := url.Parse(rawURL)
			if uErr != nil || u.Host == "" || (u.Scheme != "https" && (u.Scheme != "http" || !isLoopbackHost(u.Hostname()))) {
				return Config{}, fmt.Errorf("invalid %s %q", envName, rawURL)
			}
		}
	}

	swipeAPIBase := get("SWIPE_API_BASE_URL", "https://api.swipe.mv")
	swipeTokenURL := get("SWIPE_TOKEN_URL", "https://api.swipe.mv/oauth2/token")
	if profile == ProfileSaas {
		if u, uErr := url.Parse(swipeAPIBase); uErr != nil || u.Host == "" || (u.Scheme != "https" && (u.Scheme != "http" || !isLoopbackHost(u.Hostname()))) {
			return Config{}, fmt.Errorf("invalid SWIPE_API_BASE_URL %q", swipeAPIBase)
		}
		if u, uErr := url.Parse(swipeTokenURL); uErr != nil || u.Host == "" || (u.Scheme != "https" && (u.Scheme != "http" || !isLoopbackHost(u.Hostname()))) {
			return Config{}, fmt.Errorf("invalid SWIPE_TOKEN_URL %q", swipeTokenURL)
		}
	}

	superadminEmails := parseNormalizedList(get("SUPERADMIN_EMAILS", ""), false)
	superadminDomains := parseNormalizedList(get("SUPERADMIN_DOMAINS", ""), true)
	if profile == ProfileSaas {
		hasPH := false
		for _, d := range superadminDomains {
			if d == "pixelhaven.mv" {
				hasPH = true
				break
			}
		}
		if !hasPH {
			superadminDomains = append([]string{"pixelhaven.mv"}, superadminDomains...)
		}
	}
	allowedSignupDomains := parseNormalizedList(get("ALLOWED_SIGNUP_DOMAINS", ""), true)

	gmailClientID := get("GMAIL_API_CLIENT_ID", "")
	gmailClientSecret := get("GMAIL_API_CLIENT_SECRET", "")
	gmailRefreshToken := get("GMAIL_API_REFRESH_TOKEN", "")
	gmailTokenURL := get("GMAIL_API_TOKEN_URL", "https://oauth2.googleapis.com/token")
	gmailSendURL := get("GMAIL_API_SEND_URL", "https://gmail.googleapis.com/gmail/v1/users/me/messages/send")
	smtpHost := get("SMTP_HOST", "")
	smtpPort, err := parseIntStrict("SMTP_PORT", get("SMTP_PORT", "587"), 1, 65535)
	if err != nil {
		return Config{}, err
	}
	smtpTLS, err := parseBoolStrict("SMTP_TLS", get("SMTP_TLS", "true"))
	if err != nil {
		return Config{}, err
	}
	mailDriver := strings.ToLower(get("MAIL_DRIVER", ""))
	if mailDriver == "" {
		switch {
		case gmailClientID != "" && gmailClientSecret != "" && gmailRefreshToken != "":
			mailDriver = "gmail-api"
		case smtpHost != "":
			mailDriver = "smtp"
		default:
			mailDriver = "disabled"
		}
	}
	if mailDriver != "disabled" && mailDriver != "gmail-api" && mailDriver != "smtp" {
		return Config{}, fmt.Errorf("invalid MAIL_DRIVER %q: must be disabled, gmail-api, or smtp", mailDriver)
	}
	if mailDriver == "gmail-api" {
		for envName, rawURL := range map[string]string{
			"GMAIL_API_TOKEN_URL": gmailTokenURL,
			"GMAIL_API_SEND_URL":  gmailSendURL,
		} {
			u, uErr := url.Parse(rawURL)
			if uErr != nil || u.Host == "" || (u.Scheme != "https" && (u.Scheme != "http" || !isLoopbackHost(u.Hostname()))) {
				return Config{}, fmt.Errorf("invalid %s %q", envName, rawURL)
			}
		}
	}
	defaultMailFrom := ""
	if profile == ProfileSaas {
		defaultMailFrom = "hello@qrybase.dev"
	}
	mailFromAddress := get("MAIL_FROM_ADDRESS", defaultMailFrom)
	mailFromName := get("MAIL_FROM_NAME", "QryBase")

	authEmailLoginMode := strings.ToLower(get("AUTH_EMAIL_LOGIN_MODE", "password"))
	switch authEmailLoginMode {
	case "password", "magic_link", "both":
	default:
		return Config{}, fmt.Errorf("invalid AUTH_EMAIL_LOGIN_MODE %q: must be password, magic_link, or both", authEmailLoginMode)
	}
	mailReady := (mailDriver == "gmail-api" && mailFromAddress != "" && gmailClientID != "" && gmailClientSecret != "" && gmailRefreshToken != "") ||
		(mailDriver == "smtp" && mailFromAddress != "" && smtpHost != "")
	if authEmailLoginMode != "password" && !mailReady {
		return Config{}, fmt.Errorf("AUTH_EMAIL_LOGIN_MODE=%q requires outbound email to be configured first (set MAIL_DRIVER=smtp or gmail-api and MAIL_FROM_ADDRESS)", authEmailLoginMode)
	}

	defaultRPID := "localhost"
	if profile == ProfileSaas {
		defaultRPID = "qrybase.dev"
	} else if u, uErr := url.Parse(apiOrigin); uErr == nil && u.Hostname() != "" {
		defaultRPID = strings.ToLower(u.Hostname())
	}
	webAuthnRPID := strings.ToLower(get("WEBAUTHN_RP_ID", defaultRPID))
	webAuthnRPName := get("WEBAUTHN_RP_NAME", "QryBase")

	cfg := Config{
		Profile:                 profile,
		ListenAddr:              get("LISTEN_ADDR", ":8080"),
		DatabaseURL:             dbURL,
		PublicAPIOrigin:         apiOrigin,
		PublicShareOrigin:       shareOrigin,
		PublicAccountOrigin:     accountOrigin,
		SigningPrivateKey:       signingKey,
		ClientIPMode:            ipMode,
		ClientIPHeader:          clientIPHeader,
		TrustedProxyCIDRs:       trustedCIDRs,
		PasswordSync:            passwordSync,
		HistorySync:             historySync,
		SharesEnabled:           sharesEnabled,
		ShareMaxLinks:           shareMaxLinks,
		ShareMaxRows:            shareMaxRows,
		RateLimitPerMinute:      rateLimit,
		AccessTokenTTL:          15 * time.Minute,
		RefreshTokenTTL:         30 * 24 * time.Hour,
		StepUpWindow:            5 * time.Minute,
		OIDCIssuerURL:           oidcIssuer,
		OIDCClientID:            get("OIDC_CLIENT_ID", ""),
		OIDCClientSecret:        get("OIDC_CLIENT_SECRET", ""),
		OIDCAdminGroupIDs:       adminGroups,
		AllowDevAuth:            allowDevAuth,
		UpdateManifestURL:       updateManifestURL,
		UpdateManifestFile:      updateManifestFile,
		CFAIAccountID:           get("CF_AI_ACCOUNT_ID", ""),
		CFAIAPIToken:            get("CF_AI_API_TOKEN", ""),
		CFAIModel:               get("CF_AI_MODEL", "@cf/qwen/qwen2.5-coder-32b-instruct"),
		CFAIDailyUserLimit:      cfAIDailyUserLimit,
		CFAIDailyGlobalLimit:    cfAIDailyGlobalLimit,
		GoogleOAuthClientID:     googleClientID,
		GoogleOAuthClientSecret: googleClientSecret,
		GoogleOAuthAuthURL:      googleAuthURL,
		GoogleOAuthTokenURL:     googleTokenURL,
		GoogleOAuthJWKSURL:      googleJWKSURL,
		SwipeAPIBaseURL:         swipeAPIBase,
		SwipeTokenURL:           swipeTokenURL,
		SwipeClientID:           get("SWIPE_CLIENT_ID", ""),
		SwipeClientSecret:       get("SWIPE_CLIENT_SECRET", ""),
		SwipeWebhookSecret:      get("SWIPE_WEBHOOK_SECRET", ""),
		SwipeMVRPerUSD:          swipeMVRPerUSD,
		SwipeAmountMinorUnits:   swipeAmountMinorUnits,
		SuperadminEmails:        superadminEmails,
		SuperadminDomains:       superadminDomains,
		AllowedSignupDomains:    allowedSignupDomains,
		MailDriver:              mailDriver,
		MailFromAddress:         mailFromAddress,
		MailFromName:            mailFromName,
		GmailAPIClientID:        gmailClientID,
		GmailAPIClientSecret:    gmailClientSecret,
		GmailAPIRefreshToken:    gmailRefreshToken,
		GmailAPITokenURL:        gmailTokenURL,
		GmailAPISendURL:         gmailSendURL,
		SMTPHost:                smtpHost,
		SMTPPort:                smtpPort,
		SMTPUsername:            get("SMTP_USERNAME", ""),
		SMTPPassword:            get("SMTP_PASSWORD", ""),
		SMTPTLS:                 smtpTLS,
		AuthEmailLoginMode:      authEmailLoginMode,
		WebAuthnRPID:            webAuthnRPID,
		WebAuthnRPName:          webAuthnRPName,
	}

	loaded = true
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

// GoogleOAuthEnabled returns true when Google Sign-In client credentials are configured.
func (c Config) GoogleOAuthEnabled() bool {
	return c.GoogleOAuthClientID != "" && c.GoogleOAuthClientSecret != ""
}

// MailConfigured returns true when an outbound email driver and sender address are configured.
func (c Config) MailConfigured() bool {
	switch strings.ToLower(strings.TrimSpace(c.MailDriver)) {
	case "gmail-api":
		return c.MailFromAddress != "" && c.GmailAPIClientID != "" && c.GmailAPIClientSecret != "" && c.GmailAPIRefreshToken != ""
	case "smtp":
		return c.MailFromAddress != "" && c.SMTPHost != ""
	default:
		return false
	}
}

// WebAuthnAllowedOrigins returns the canonical browser origins permitted for passkey registration and sign-in.
func (c Config) WebAuthnAllowedOrigins() []string {
	seen := make(map[string]struct{})
	var out []string
	add := func(raw string) {
		norm := strings.TrimRight(strings.ToLower(strings.TrimSpace(raw)), "/")
		if norm == "" {
			return
		}
		if _, ok := seen[norm]; ok {
			return
		}
		seen[norm] = struct{}{}
		out = append(out, norm)
	}
	add(c.PublicAPIOrigin)
	add(c.PublicAccountOrigin)
	if c.Profile == ProfileSaas {
		add("https://qrybase.dev")
		add("https://www.qrybase.dev")
		add("https://account.qrybase.dev")
		add("https://api.qrybase.dev")
	}
	return out
}

func isLoopbackHost(host string) bool {
	low := strings.ToLower(strings.TrimSpace(host))
	if low == "localhost" {
		return true
	}
	addr, err := netip.ParseAddr(low)
	return err == nil && addr.IsLoopback()
}

func isLoopbackOrigin(origin string) bool {
	u, err := url.Parse(origin)
	return err == nil && isLoopbackHost(u.Hostname())
}

func normalizeAndValidateOrigin(raw string, requireHTTPS bool) (string, error) {
	trimmed := strings.TrimSpace(raw)
	if trimmed == "" {
		return "", errors.New("origin is required")
	}
	if strings.ContainsAny(trimmed, "\r\n\t #\\") {
		return "", errors.New("origin contains forbidden whitespace, backslash, or fragment")
	}
	u, err := url.Parse(trimmed)
	if err != nil {
		return "", err
	}
	scheme := strings.ToLower(u.Scheme)
	if scheme != "https" && scheme != "http" {
		return "", fmt.Errorf("scheme must be https or http, got %q", u.Scheme)
	}
	if u.Host == "" || u.Hostname() == "" {
		return "", errors.New("host is required")
	}
	if scheme == "http" && (requireHTTPS || !isLoopbackHost(u.Hostname())) {
		return "", errors.New("https scheme is required for non-loopback origins")
	}
	if u.User != nil {
		return "", errors.New("origin must not contain userinfo")
	}
	if u.Path != "" && u.Path != "/" {
		return "", errors.New("origin must not contain a path")
	}
	if u.RawQuery != "" || u.ForceQuery || u.Fragment != "" {
		return "", errors.New("origin must not contain query or fragment")
	}
	host := strings.ToLower(u.Hostname())
	port := u.Port()
	if port != "" {
		pNum, err := strconv.Atoi(port)
		if err != nil || pNum < 1 || pNum > 65535 {
			return "", fmt.Errorf("invalid port %q", port)
		}
		if (scheme == "https" && pNum == 443) || (scheme == "http" && pNum == 80) {
			port = ""
		} else {
			port = strconv.Itoa(pNum)
		}
	}
	if strings.Contains(host, ":") {
		host = "[" + host + "]"
	}
	if port != "" {
		return scheme + "://" + host + ":" + port, nil
	}
	return scheme + "://" + host, nil
}

func validateOIDCIssuer(raw string) error {
	if strings.ContainsAny(raw, "\r\n\t #\\") {
		return errors.New("issuer URL contains forbidden whitespace, backslash, or fragment")
	}
	u, err := url.Parse(raw)
	if err != nil {
		return err
	}
	scheme := strings.ToLower(u.Scheme)
	if scheme != "https" && (scheme != "http" || !isLoopbackHost(u.Hostname())) {
		return errors.New("issuer URL must use https")
	}
	if u.Host == "" || u.Hostname() == "" || u.User != nil || u.RawQuery != "" || u.ForceQuery || u.Fragment != "" {
		return errors.New("issuer URL must include a host and must not include userinfo, query, or fragment")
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
	allSame := true
	for i := 1; i < len(seed); i++ {
		if seed[i] != seed[0] {
			allSame = false
			break
		}
	}
	if allSame {
		return nil, errors.New("SIGNING_ED25519_SEED_B64 must be a high-entropy random 32-byte seed (all-zero/uniform placeholder seeds are forbidden)")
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

func parseBoolStrict(name, raw string) (bool, error) {
	b, err := strconv.ParseBool(strings.TrimSpace(raw))
	if err != nil {
		return false, fmt.Errorf("invalid boolean %s=%q: %w", name, raw, err)
	}
	return b, nil
}

func parseIntStrict(name, raw string, minVal, maxVal int) (int, error) {
	n, err := strconv.Atoi(strings.TrimSpace(raw))
	if err != nil || n < minVal || n > maxVal {
		return 0, fmt.Errorf("invalid integer %s=%q: must be between %d and %d", name, raw, minVal, maxVal)
	}
	return n, nil
}

func parseNormalizedList(raw string, stripAt bool) []string {
	if strings.TrimSpace(raw) == "" {
		return nil
	}
	seen := make(map[string]struct{})
	var out []string
	for _, part := range strings.Split(raw, ",") {
		v := strings.ToLower(strings.TrimSpace(part))
		if stripAt {
			v = strings.TrimPrefix(v, "@")
		}
		if v == "" {
			continue
		}
		if _, ok := seen[v]; ok {
			continue
		}
		seen[v] = struct{}{}
		out = append(out, v)
	}
	return out
}
