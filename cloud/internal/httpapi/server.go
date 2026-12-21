// Package httpapi wires all qrybase-cloud modules onto the generated OpenAPI /v2 server.
package httpapi

import (
	"bytes"
	"encoding/json"
	"errors"
	"io"
	"log/slog"
	"mime"
	"net/http"
	"strconv"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/pixelhaven/qrybase/cloud/internal/ai"
	"github.com/pixelhaven/qrybase/cloud/internal/api"
	"github.com/pixelhaven/qrybase/cloud/internal/audit"
	"github.com/pixelhaven/qrybase/cloud/internal/auth"
	"github.com/pixelhaven/qrybase/cloud/internal/billing"
	"github.com/pixelhaven/qrybase/cloud/internal/config"
	"github.com/pixelhaven/qrybase/cloud/internal/devices"
	"github.com/pixelhaven/qrybase/cloud/internal/entitlements"
	"github.com/pixelhaven/qrybase/cloud/internal/googleauth"
	"github.com/pixelhaven/qrybase/cloud/internal/identity"
	"github.com/pixelhaven/qrybase/cloud/internal/mailer"
	"github.com/pixelhaven/qrybase/cloud/internal/mfa"
	"github.com/pixelhaven/qrybase/cloud/internal/oauth"
	"github.com/pixelhaven/qrybase/cloud/internal/orgs"
	"github.com/pixelhaven/qrybase/cloud/internal/passkey"
	"github.com/pixelhaven/qrybase/cloud/internal/shares"
	qbsync "github.com/pixelhaven/qrybase/cloud/internal/sync"
	"github.com/pixelhaven/qrybase/cloud/internal/teams"
	"github.com/pixelhaven/qrybase/cloud/internal/updates"
	"github.com/pixelhaven/qrybase/cloud/internal/version"
)

// Server implements api.ServerInterface across all qrybase-cloud modules.
type Server struct {
	cfg          config.Config
	pool         *pgxpool.Pool
	logger       *slog.Logger
	tokens       *auth.TokenService
	audit        *audit.Logger
	billing      billing.Provider
	billingSvc   *billing.Service
	adjustments  *billing.AdjustmentStore
	identity     *identity.Service
	oauth        *oauth.Service
	devices      *devices.Service
	entitlements *entitlements.Service
	orgs         *orgs.Service
	teams        *teams.Service
	sync         *qbsync.Service
	shares       *shares.Service
	updates      *updates.Service
	freeAI       *ai.Service
	googleAuth   *googleauth.Client
	mailer       *mailer.Service
	mfa          *mfa.Service
	passkeys     *passkey.Service
	limiter      *RateLimiter
}

var _ api.ServerInterface = (*Server)(nil)

// NewServer wires all qrybase-cloud domain services together according to cfg.Profile.
func NewServer(cfg config.Config, pool *pgxpool.Pool, logger *slog.Logger) (*Server, error) {
	if logger == nil {
		logger = slog.Default()
	}
	auditLog := audit.New(pool, logger)
	tokenSvc, err := auth.NewTokenService(cfg.PublicAPIOrigin, cfg.SigningPrivateKey, cfg.AccessTokenTTL, pool)
	if err != nil {
		return nil, err
	}

	var billingProv billing.Provider = billing.DisabledProvider{}
	var billingSvc *billing.Service
	var adjStore *billing.AdjustmentStore
	if cfg.BillingEnabled() {
		billingSvc = billing.NewService(pool, billing.SwipeConfig{
			APIBaseURL:       cfg.SwipeAPIBaseURL,
			TokenURL:         cfg.SwipeTokenURL,
			ClientID:         cfg.SwipeClientID,
			ClientSecret:     cfg.SwipeClientSecret,
			WebhookSecret:    cfg.SwipeWebhookSecret,
			MVRPerUSD:        cfg.SwipeMVRPerUSD,
			AmountMinorUnits: cfg.SwipeAmountMinorUnits,
		}, auditLog)
		billingProv = billingSvc
		adjStore = billingSvc.Adjustments()
	} else {
		adjStore = billing.NewAdjustmentStore(pool, cfg.SwipeMVRPerUSD, auditLog)
	}

	idSvc := identity.New(pool, cfg, auditLog)
	oauthSvc := oauth.New(pool, cfg, tokenSvc, auditLog)
	devSvc := devices.New(pool, cfg, auditLog)
	entSvc, err := entitlements.New(cfg, devSvc, billingProv, auditLog)
	if err != nil {
		return nil, err
	}
	orgSvc := orgs.New(pool, cfg, auditLog)
	teamSvc := teams.New(pool, cfg, auditLog)
	syncSvc := qbsync.New(pool, cfg, auditLog)
	shareSvc := shares.New(pool, cfg, auditLog)
	updateSvc := updates.New(cfg)
	freeAISvc := ai.New(cfg)
	googleSvc := googleauth.New(cfg)
	portalURL := strings.TrimRight(cfg.PublicAccountOrigin, "/") + "/portal"
	if cfg.Profile == config.ProfileSaas {
		portalURL = "https://account.qrybase.dev/"
	}
	mailSvc := mailer.New(mailer.Config{
		Driver:            cfg.MailDriver,
		FromAddress:       cfg.MailFromAddress,
		FromName:          cfg.MailFromName,
		BrandName:         "QryBase",
		PortalURL:         portalURL,
		GmailClientID:     cfg.GmailAPIClientID,
		GmailClientSecret: cfg.GmailAPIClientSecret,
		GmailRefreshToken: cfg.GmailAPIRefreshToken,
		GmailTokenURL:     cfg.GmailAPITokenURL,
		GmailSendURL:      cfg.GmailAPISendURL,
		SMTPHost:          cfg.SMTPHost,
		SMTPPort:          cfg.SMTPPort,
		SMTPUsername:      cfg.SMTPUsername,
		SMTPPassword:      cfg.SMTPPassword,
		SMTPTLS:           cfg.SMTPTLS,
	})
	mfaSvc, err := mfa.New(pool, "QryBase", cfg.SigningPrivateKey.Seed())
	if err != nil {
		return nil, err
	}
	passkeySvc := passkey.New(pool, passkey.Config{
		RPID:           cfg.WebAuthnRPID,
		RPName:         cfg.WebAuthnRPName,
		AllowedOrigins: cfg.WebAuthnAllowedOrigins(),
	})

	return &Server{
		cfg:          cfg,
		pool:         pool,
		logger:       logger,
		tokens:       tokenSvc,
		audit:        auditLog,
		billing:      billingProv,
		billingSvc:   billingSvc,
		adjustments:  adjStore,
		identity:     idSvc,
		oauth:        oauthSvc,
		devices:      devSvc,
		entitlements: entSvc,
		orgs:         orgSvc,
		teams:        teamSvc,
		sync:         syncSvc,
		shares:       shareSvc,
		updates:      updateSvc,
		freeAI:       freeAISvc,
		googleAuth:   googleSvc,
		mailer:       mailSvc,
		mfa:          mfaSvc,
		passkeys:     passkeySvc,
		limiter:      NewRateLimiter(cfg.RateLimitPerMinute, time.Minute),
	}, nil
}

// Identity exposes the identity service for CLI bootstrap & test harnesses.
func (s *Server) Identity() *identity.Service { return s.identity }

// OAuth exposes the OAuth service for integration tests.
func (s *Server) OAuth() *oauth.Service { return s.oauth }

// Teams exposes the Teams service for integration tests.
func (s *Server) Teams() *teams.Service { return s.teams }

// Adjustments exposes the plan adjustment & invoice store for startup creator seeding and tests.
func (s *Server) Adjustments() *billing.AdjustmentStore { return s.adjustments }

// Handler returns the fully wired HTTP handler with OpenAPI routing and security middleware.
func (s *Server) Handler() http.Handler {
	mux := http.NewServeMux()
	apiHandler := api.HandlerWithOptions(s, api.StdHTTPServerOptions{
		BaseRouter: mux,
		ErrorHandlerFunc: func(w http.ResponseWriter, _ *http.Request, err error) {
			var reqHdrErr *api.RequiredHeaderError
			var fmtParamErr *api.InvalidParamFormatError
			var tooManyErr *api.TooManyValuesForParamError
			if (errors.As(err, &reqHdrErr) && strings.EqualFold(reqHdrErr.ParamName, "DPoP")) ||
				(errors.As(err, &fmtParamErr) && strings.EqualFold(fmtParamErr.ParamName, "DPoP")) ||
				(errors.As(err, &tooManyErr) && strings.EqualFold(tooManyErr.ParamName, "DPoP")) {
				WriteProblem(w, http.StatusUnauthorized, "invalid_dpop_proof", "Unauthorized", err.Error())
				return
			}
			WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
		},
	})

	// Mount self-hosted owner bootstrap redemption endpoint only in selfhosted profile.
	if s.cfg.Profile == config.ProfileSelfhosted {
		mux.HandleFunc("POST /bootstrap/redeem", s.handleBootstrapRedeem)
	}

	// Mount Swipe commercial payment, one-time donation & subscription endpoints ONLY in PROFILE=saas.
	// Strictly unmounted in PROFILE=selfhosted to preserve air-gapped guarantees.
	if s.cfg.BillingEnabled() && s.billingSvc != nil {
		mux.HandleFunc("GET /v2/billing/subscription", s.handleGetBillingSubscription)
		mux.HandleFunc("POST /v2/billing/checkout", s.handlePostBillingCheckout)
		mux.HandleFunc("GET /v2/billing/payments/{paymentId}", s.handleGetBillingPaymentStatus)
		mux.HandleFunc("POST /v2/billing/donate", s.handlePostBillingDonate)
		mux.HandleFunc("GET /v2/billing/donations/{donationId}", s.handleGetBillingDonationStatus)
		mux.HandleFunc("POST /v2/webhooks/swipe", s.handlePostSwipeWebhook)
	}

	// Superadmin governance: access policy (superadmins + optional domain restrictions),
	// custom account/org plan adjustments, and itemized bill generation (works locally on SaaS & selfhosted).
	mux.HandleFunc("GET /v2/billing/invoices", s.handleGetBillingInvoices)
	mux.HandleFunc("GET /v2/admin/access", s.handleGetAdminAccess)
	mux.HandleFunc("PUT /v2/admin/access", s.handlePutAdminAccess)
	mux.HandleFunc("GET /v2/admin/accounts", s.handleGetAdminAccounts)
	mux.HandleFunc("GET /v2/admin/orgs", s.handleGetAdminOrgs)
	mux.HandleFunc("GET /v2/admin/plan-adjustments", s.handleListAdminPlanAdjustments)
	mux.HandleFunc("POST /v2/admin/plan-adjustments", s.handleCreateAdminPlanAdjustment)
	mux.HandleFunc("DELETE /v2/admin/plan-adjustments/{adjustmentId}", s.handleRevokeAdminPlanAdjustment)
	mux.HandleFunc("POST /v2/admin/plan-adjustments/{adjustmentId}/generate-bill", s.handleGenerateBillForAdjustment)
	mux.HandleFunc("GET /v2/admin/invoices", s.handleListAdminInvoices)
	mux.HandleFunc("POST /v2/admin/invoices/{invoiceId}/void", s.handleVoidAdminInvoice)

	// Signed OTA software update manifest feed dispatched directly from this QryBase server.
	mux.HandleFunc("GET /v2/updates/latest", s.handleGetLatestUpdate)
	// Rate-limited daily free Cloudflare Workers AI completion relay (disabled unless configured).
	mux.HandleFunc("GET /v2/ai/free-status", s.handleGetFreeAIStatus)
	mux.HandleFunc("POST /v2/ai/free-complete", s.handlePostFreeAIComplete)
	// Interactive Argon2id OAuth 2.0 PKCE login / account creation, Magic Link, Passkeys, TOTP MFA, Email OTP & Google OIDC sign-in.
	mux.HandleFunc("POST /oauth/authorize", s.handleOAuthAuthorizeSubmit)
	mux.HandleFunc("GET /oauth/magic/verify", s.handleOAuthMagicVerifyGet)
	mux.HandleFunc("POST /oauth/magic/verify", s.handleOAuthMagicVerifyPost)
	mux.HandleFunc("GET /oauth/mfa", s.handleOAuthMFAGet)
	mux.HandleFunc("POST /oauth/mfa", s.handleOAuthMFAPost)
	mux.HandleFunc("POST /oauth/passkey/begin", s.handleOAuthPasskeyBegin)
	mux.HandleFunc("POST /oauth/passkey/finish", s.handleOAuthPasskeyFinish)
	mux.HandleFunc("GET /v2/auth/providers", s.handleGetAuthProviders)
	mux.HandleFunc("POST /v2/auth/email-verification/resend", s.handleResendEmailVerification)
	mux.HandleFunc("POST /v2/auth/email-verification/verify", s.handleVerifyEmailOTP)
	mux.HandleFunc("GET /oauth/google/start", s.handleGoogleOAuthStart)
	mux.HandleFunc("GET /oauth/google/callback", s.handleGoogleOAuthCallback)

	// Account Security: TOTP MFA + Recovery Codes + WebAuthn Passkeys.
	mux.HandleFunc("GET /v2/account/security", s.handleGetAccountSecurity)
	mux.HandleFunc("POST /v2/account/mfa/totp/setup", s.handleMFATOTPSetup)
	mux.HandleFunc("POST /v2/account/mfa/totp/confirm", s.handleMFATOTPConfirm)
	mux.HandleFunc("POST /v2/account/mfa/totp/disable", s.handleMFATOTPDisable)
	mux.HandleFunc("POST /v2/account/mfa/recovery-codes/regenerate", s.handleMFARegenerateRecoveryCodes)
	mux.HandleFunc("POST /v2/account/passkeys/begin", s.handlePasskeyRegisterBegin)
	mux.HandleFunc("POST /v2/account/passkeys/finish", s.handlePasskeyRegisterFinish)
	mux.HandleFunc("DELETE /v2/account/passkeys/{passkeyId}", s.handlePasskeyDelete)

	// Organizations, nested org teams & unified incoming org/team invitation workflows.
	mux.HandleFunc("GET /v2/orgs", s.handleListOrganizations)
	mux.HandleFunc("POST /v2/orgs", s.handleCreateOrganization)
	mux.HandleFunc("GET /v2/orgs/{orgId}", s.handleGetOrganization)
	mux.HandleFunc("POST /v2/orgs/{orgId}/teams", s.handleCreateOrgTeam)
	mux.HandleFunc("POST /v2/orgs/{orgId}/invitations", s.handleCreateOrgInvitation)
	mux.HandleFunc("DELETE /v2/orgs/{orgId}/invitations/{invitationId}", s.handleRevokeOrgInvitation)
	mux.HandleFunc("PATCH /v2/orgs/{orgId}/members/{memberId}", s.handleUpdateOrgMember)
	mux.HandleFunc("DELETE /v2/orgs/{orgId}/members/{memberId}", s.handleRemoveOrgMember)
	mux.HandleFunc("GET /v2/invitations", s.handleListIncomingInvitations)
	mux.HandleFunc("POST /v2/invitations/{kind}/{invitationId}/accept", s.handleAcceptIncomingInvitation)
	mux.HandleFunc("POST /v2/invitations/{kind}/{invitationId}/decline", s.handleDeclineIncomingInvitation)

	// Emit RFC 9457 Problem Details JSON for unmatched routes instead of Go's plain-text 404.
	mux.HandleFunc("/", func(w http.ResponseWriter, _ *http.Request) {
		WriteProblem(w, http.StatusNotFound, "not_found", "Not Found", "endpoint not found")
	})

	return Middleware(s.logger, s.cfg, s.limiter, apiHandler)
}

func (s *Server) requireAuth(w http.ResponseWriter, r *http.Request) (auth.Principal, bool) {
	p, err := s.tokens.VerifyBearer(r, time.Now().UTC())
	if err != nil {
		w.Header().Set("WWW-Authenticate", `Bearer realm="qrybase", error="invalid_token"`)
		WriteProblem(w, http.StatusUnauthorized, "unauthorized", "Unauthorized", err.Error())
		return auth.Principal{}, false
	}
	if !p.HasScope("app") {
		w.Header().Set("WWW-Authenticate", `Bearer realm="qrybase", error="insufficient_scope", scope="app"`)
		WriteProblem(w, http.StatusForbidden, "insufficient_scope", "Forbidden", "access token lacks required 'app' scope")
		return auth.Principal{}, false
	}
	var lockedAt *time.Time
	err = s.pool.QueryRow(r.Context(), `SELECT locked_at FROM accounts WHERE id = $1`, p.AccountID).Scan(&lockedAt)
	if errors.Is(err, pgx.ErrNoRows) || (err == nil && lockedAt != nil) {
		w.Header().Set("WWW-Authenticate", `Bearer realm="qrybase", error="invalid_token"`)
		WriteProblem(w, http.StatusUnauthorized, "account_locked", "Unauthorized", "account is locked or no longer exists")
		return auth.Principal{}, false
	}
	if err != nil {
		WriteProblem(w, http.StatusServiceUnavailable, "database_unavailable", "Service Unavailable", "temporary authentication lookup error")
		return auth.Principal{}, false
	}
	return p, true
}

func decodeJSONBody(w http.ResponseWriter, r *http.Request, maxBytes int64, dst any) ([]byte, bool) {
	return decodeJSONBodyOpts(w, r, maxBytes, false, dst)
}

func decodeOptionalJSONBody(w http.ResponseWriter, r *http.Request, maxBytes int64, dst any) ([]byte, bool) {
	return decodeJSONBodyOpts(w, r, maxBytes, true, dst)
}

func containsJSONNul(raw []byte) bool {
	if bytes.ContainsRune(raw, 0) {
		return true
	}
	dec := json.NewDecoder(bytes.NewReader(raw))
	for {
		tok, err := dec.Token()
		if errors.Is(err, io.EOF) {
			return false
		}
		if err != nil {
			return false
		}
		if s, ok := tok.(string); ok && strings.ContainsRune(s, 0) {
			return true
		}
	}
}

func (s *Server) verifyDPoP(w http.ResponseWriter, r *http.Request, p auth.Principal) (uuid.UUID, *uuid.UUID, bool) {
	deviceID, keyDeviceID, err := s.tokens.VerifyDeviceDPoP(r.Context(), r, p, time.Now().UTC())
	if err != nil {
		if errors.Is(err, auth.ErrDPoPInvalid) || errors.Is(err, auth.ErrDPoPReplay) {
			WriteProblem(w, http.StatusUnauthorized, "invalid_dpop_proof", "Unauthorized", err.Error())
		} else {
			WriteProblem(w, http.StatusServiceUnavailable, "database_unavailable", "Service Unavailable", "temporary DPoP verification error")
		}
		return uuid.Nil, nil, false
	}
	return deviceID, keyDeviceID, true
}

func decodeJSONBodyOpts(w http.ResponseWriter, r *http.Request, maxBytes int64, allowEmpty bool, dst any) ([]byte, bool) {
	limited := io.LimitReader(r.Body, maxBytes+1)
	raw, err := io.ReadAll(limited)
	if err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_body", "Bad Request", "failed to read request body")
		return nil, false
	}
	if int64(len(raw)) > maxBytes {
		WriteProblem(w, http.StatusRequestEntityTooLarge, "payload_too_large", "Payload Too Large", "request body exceeds maximum allowed size")
		return nil, false
	}
	trimmed := bytes.TrimSpace(raw)
	if len(trimmed) == 0 {
		if allowEmpty {
			return raw, true
		}
		WriteProblem(w, http.StatusBadRequest, "invalid_json", "Bad Request", "JSON request body is required")
		return nil, false
	}
	ct := strings.TrimSpace(r.Header.Get("Content-Type"))
	mediaType, _, ctErr := mime.ParseMediaType(ct)
	if ct == "" || ctErr != nil || mediaType != "application/json" {
		WriteProblem(w, http.StatusUnsupportedMediaType, "unsupported_media_type", "Unsupported Media Type", "Content-Type must be application/json")
		return nil, false
	}
	if bytes.Equal(trimmed, []byte("null")) || containsJSONNul(raw) {
		WriteProblem(w, http.StatusBadRequest, "invalid_json", "Bad Request", "invalid JSON request payload")
		return nil, false
	}
	dec := json.NewDecoder(bytes.NewReader(raw))
	dec.DisallowUnknownFields()
	if err := dec.Decode(dst); err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_json", "Bad Request", "malformed JSON request payload")
		return nil, false
	}
	var trailing any
	if err := dec.Decode(&trailing); !errors.Is(err, io.EOF) {
		WriteProblem(w, http.StatusBadRequest, "invalid_json", "Bad Request", "unexpected trailing data after JSON payload")
		return nil, false
	}
	return raw, true
}

// =============================================================================
// Health & Discovery
// =============================================================================

func (s *Server) GetHealthz(w http.ResponseWriter, _ *http.Request) {
	WriteJSON(w, http.StatusOK, api.HealthResponse{
		Status:  api.HealthResponseStatus("ok"),
		Profile: api.DeploymentProfile(s.cfg.Profile),
		Version: version.Version,
	})
}

func (s *Server) GetReadyz(w http.ResponseWriter, r *http.Request) {
	if err := s.pool.Ping(r.Context()); err != nil {
		WriteProblem(w, http.StatusServiceUnavailable, "database_unavailable", "Service Unavailable", "PostgreSQL readiness check failed")
		return
	}
	WriteJSON(w, http.StatusOK, api.ReadinessResponse{
		Status:   api.ReadinessResponseStatus("ready"),
		Database: api.ReadinessResponseDatabase("ok"),
	})
}

func (s *Server) GetOAuthProtectedResource(w http.ResponseWriter, _ *http.Request) {
	WriteJSON(w, http.StatusOK, s.oauth.ProtectedResourceMetadata())
}

func (s *Server) GetOpenIdConfiguration(w http.ResponseWriter, _ *http.Request) {
	WriteJSON(w, http.StatusOK, s.oauth.OpenIDConfiguration())
}

// =============================================================================
// OAuth 2.0 PKCE + Bootstrap
// =============================================================================

func (s *Server) OauthAuthorize(w http.ResponseWriter, r *http.Request, params api.OauthAuthorizeParams) {
	if params.ResponseType != api.Code {
		WriteProblem(w, http.StatusBadRequest, "unsupported_response_type", "Bad Request", "response_type must be 'code'")
		return
	}
	if params.MaxAge != nil && *params.MaxAge < 0 {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "max_age must be >= 0")
		return
	}
	if err := s.oauth.ValidateAuthorizeParams(
		params.ClientId,
		params.RedirectUri,
		params.Scope,
		params.State,
		params.CodeChallenge,
		string(params.CodeChallengeMethod),
	); err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
		return
	}

	// Local dev / automated test fast-path when ALLOW_DEV_AUTH=true and login_hint email is passed.
	if s.cfg.AllowDevAuth {
		loginHint := strings.TrimSpace(r.URL.Query().Get("login_hint"))
		if loginHint != "" {
			ip := ExtractClientIP(r, s.cfg)
			acc, err := s.identity.UpsertFromIdentity(
				r.Context(), loginHint, "", "dev", s.cfg.PublicAPIOrigin, "dev:"+loginHint, nil, true, ip,
			)
			if err != nil {
				switch {
				case errors.Is(err, identity.ErrDomainNotAllowed):
					WriteProblem(w, http.StatusForbidden, "domain_not_allowed", "Forbidden", err.Error())
				case errors.Is(err, identity.ErrAccountLocked):
					WriteProblem(w, http.StatusForbidden, "account_locked", "Forbidden", err.Error())
				case errors.Is(err, identity.ErrEmailUnverified):
					WriteProblem(w, http.StatusForbidden, "email_unverified", "Forbidden", err.Error())
				case errors.Is(err, identity.ErrInvalidInput):
					WriteProblem(w, http.StatusBadRequest, "invalid_identity", "Bad Request", err.Error())
				default:
					WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to resolve account identity")
				}
				return
			}
			_, redirectURL, err := s.oauth.IssueAuthorizationCode(
				r.Context(), acc.ID, params.ClientId, params.RedirectUri, params.Scope, params.State, params.CodeChallenge, time.Now().UTC(),
			)
			if err != nil {
				if errors.Is(err, oauth.ErrInvalidRedirectURI) || errors.Is(err, oauth.ErrInvalidRequest) {
					WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
					return
				}
				WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to issue authorization code")
				return
			}
			http.Redirect(w, r, redirectURL, http.StatusFound)
			return
		}
	}

	// Upstream OIDC broker redirect for PROFILE=selfhosted when OIDC_ISSUER_URL is configured.
	if s.cfg.Profile == config.ProfileSelfhosted && s.cfg.OIDCIssuerURL != "" {
		w.Header().Set("Location", strings.TrimRight(s.cfg.OIDCIssuerURL, "/")+"/protocol/openid-connect/auth")
		WriteProblem(w, http.StatusNotImplemented, "oidc_broker_pending_callback", "OIDC Redirect", "Configure upstream OIDC redirect callback to complete interactive login.")
		return
	}

	// Direct Google OIDC shortcut (?provider=google) for 1-click sign-in from web portal & native apps.
	if strings.EqualFold(strings.TrimSpace(r.URL.Query().Get("provider")), "google") && s.googleAuth != nil {
		s.startGoogleOAuth(
			w, r,
			params.ClientId,
			params.RedirectUri,
			params.Scope,
			params.State,
			params.CodeChallenge,
			string(params.CodeChallengeMethod),
			strings.TrimSpace(r.URL.Query().Get("login_hint")),
		)
		return
	}

	mode := strings.TrimSpace(r.URL.Query().Get("mode"))
	switch mode {
	case "signin", "signup", "magic", "otp", "forgot":
	default:
		mode = ""
	}
	s.renderOAuthLoginPage(w, r, oauthLoginPageData{
		Mode:                mode,
		ClientID:            params.ClientId,
		RedirectURI:         params.RedirectUri,
		Scope:               params.Scope,
		State:               params.State,
		CodeChallenge:       params.CodeChallenge,
		CodeChallengeMethod: string(params.CodeChallengeMethod),
		Email:               strings.TrimSpace(r.URL.Query().Get("login_hint")),
	}, http.StatusOK)
}

func (s *Server) OauthToken(w http.ResponseWriter, r *http.Request) {
	r.Body = http.MaxBytesReader(w, r.Body, 16*1024)
	if err := r.ParseForm(); err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "malformed form body")
		return
	}
	grantType := r.PostForm.Get("grant_type")
	clientID := r.PostForm.Get("client_id")
	ip := ExtractClientIP(r, s.cfg)

	var (
		resp api.OAuthTokenResponse
		err  error
	)
	switch grantType {
	case "authorization_code":
		resp, err = s.oauth.ExchangeCode(
			r.Context(), clientID, r.PostForm.Get("code"), r.PostForm.Get("redirect_uri"), r.PostForm.Get("code_verifier"), ip,
		)
	case "refresh_token":
		resp, err = s.oauth.RotateRefreshToken(r.Context(), clientID, r.PostForm.Get("refresh_token"), ip)
	default:
		WriteProblem(w, http.StatusBadRequest, "unsupported_grant_type", "Unsupported Grant Type", "grant_type must be authorization_code or refresh_token")
		return
	}

	if err != nil {
		switch {
		case errors.Is(err, oauth.ErrInvalidClient), errors.Is(err, oauth.ErrInvalidRequest), errors.Is(err, oauth.ErrInvalidRedirectURI):
			WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
		case errors.Is(err, oauth.ErrRefreshReuse):
			WriteProblem(w, http.StatusUnauthorized, "refresh_token_reused", "Unauthorized", err.Error())
		case errors.Is(err, oauth.ErrInvalidGrant):
			WriteProblem(w, http.StatusUnauthorized, "invalid_grant", "Unauthorized", err.Error())
		default:
			WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "oauth token exchange failed")
		}
		return
	}

	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, resp)
}

func (s *Server) OauthRevoke(w http.ResponseWriter, r *http.Request) {
	r.Body = http.MaxBytesReader(w, r.Body, 16*1024)
	if err := r.ParseForm(); err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "malformed form body")
		return
	}
	tok := r.PostForm.Get("token")
	if err := s.oauth.Revoke(r.Context(), tok, ExtractClientIP(r, s.cfg)); err != nil {
		if errors.Is(err, oauth.ErrInvalidRequest) {
			WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
			return
		}
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to revoke token")
		return
	}
	w.WriteHeader(http.StatusOK)
}

func (s *Server) handleBootstrapRedeem(w http.ResponseWriter, r *http.Request) {
	var body struct {
		Code        string `json:"code"`
		Email       string `json:"email"`
		DisplayName string `json:"display_name"`
	}
	if _, ok := decodeJSONBody(w, r, 16*1024, &body); !ok {
		return
	}
	acc, err := s.identity.RedeemBootstrapClaim(r.Context(), body.Code, body.Email, body.DisplayName, ExtractClientIP(r, s.cfg))
	if err != nil {
		switch {
		case errors.Is(err, identity.ErrInvalidClaim):
			WriteProblem(w, http.StatusUnauthorized, "invalid_bootstrap_claim", "Unauthorized", err.Error())
		case errors.Is(err, identity.ErrBootstrapDenied):
			WriteProblem(w, http.StatusForbidden, "bootstrap_denied", "Forbidden", err.Error())
		case errors.Is(err, identity.ErrAccountLocked):
			WriteProblem(w, http.StatusForbidden, "account_locked", "Forbidden", err.Error())
		case errors.Is(err, identity.ErrEmailUnverified):
			WriteProblem(w, http.StatusForbidden, "email_unverified", "Forbidden", err.Error())
		case errors.Is(err, identity.ErrInvalidInput):
			WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
		default:
			WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to redeem bootstrap claim")
		}
		return
	}
	WriteJSON(w, http.StatusOK, map[string]any{
		"account_id":      acc.ID,
		"email":           acc.Email,
		"is_server_admin": acc.IsServerAdmin,
	})
}

// =============================================================================
// Account, Pricing, Devices & Entitlements
// =============================================================================

func (s *Server) GetMe(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	profile, err := s.identity.GetProfile(r.Context(), p.AccountID)
	if err != nil {
		if errors.Is(err, identity.ErrNotFound) {
			WriteProblem(w, http.StatusNotFound, "account_not_found", "Not Found", err.Error())
			return
		}
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to fetch account profile")
		return
	}
	acc, accErr := s.identity.GetByID(r.Context(), p.AccountID)
	isSuperadmin := accErr == nil && s.identity.IsSuperadmin(r.Context(), acc)
	WriteJSON(w, http.StatusOK, accountProfileWithAdmin{
		AccountProfile: profile,
		IsSuperadmin:   isSuperadmin,
	})
}

func (s *Server) GetPricing(w http.ResponseWriter, _ *http.Request) {
	WriteJSON(w, http.StatusOK, s.billing.PricingCatalog())
}

func (s *Server) ListDevices(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	list, err := s.devices.List(r.Context(), p.AccountID)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to list devices")
		return
	}
	WriteJSON(w, http.StatusOK, api.DeviceListResponse{Devices: list})
}

func (s *Server) RegisterDevice(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	var req api.RegisterDeviceRequest
	if _, ok := decodeJSONBody(w, r, 64*1024, &req); !ok {
		return
	}
	dev, err := s.devices.Register(r.Context(), p.AccountID, req, ExtractClientIP(r, s.cfg))
	if err != nil {
		switch {
		case errors.Is(err, devices.ErrDeviceLimitReached):
			WriteProblem(w, http.StatusForbidden, "device_limit_reached", "Forbidden", err.Error())
		case errors.Is(err, devices.ErrConflict):
			WriteProblem(w, http.StatusConflict, "device_conflict", "Conflict", err.Error())
		case errors.Is(err, devices.ErrInvalidKey):
			WriteProblem(w, http.StatusBadRequest, "invalid_key", "Bad Request", err.Error())
		case errors.Is(err, devices.ErrInvalidInput):
			WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
		default:
			WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to register device")
		}
		return
	}
	WriteJSON(w, http.StatusCreated, dev)
}

func (s *Server) UpdateDevice(w http.ResponseWriter, r *http.Request, deviceId api.DeviceIdParam) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	var req api.UpdateDeviceRequest
	if _, ok := decodeJSONBody(w, r, 64*1024, &req); !ok {
		return
	}
	dev, err := s.devices.Update(r.Context(), p.AccountID, deviceId, req, ExtractClientIP(r, s.cfg))
	if err != nil {
		switch {
		case errors.Is(err, devices.ErrNotFound):
			WriteProblem(w, http.StatusNotFound, "device_not_found", "Not Found", err.Error())
		case errors.Is(err, devices.ErrConflict):
			WriteProblem(w, http.StatusConflict, "device_conflict", "Conflict", err.Error())
		case errors.Is(err, devices.ErrInvalidKey):
			WriteProblem(w, http.StatusBadRequest, "invalid_key", "Bad Request", err.Error())
		case errors.Is(err, devices.ErrInvalidInput):
			WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
		default:
			WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to update device")
		}
		return
	}
	WriteJSON(w, http.StatusOK, dev)
}

func (s *Server) RevokeDevice(w http.ResponseWriter, r *http.Request, deviceId api.DeviceIdParam) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	if err := s.devices.Revoke(r.Context(), p.AccountID, deviceId, ExtractClientIP(r, s.cfg)); err != nil {
		if errors.Is(err, devices.ErrNotFound) {
			WriteProblem(w, http.StatusNotFound, "device_not_found", "Not Found", err.Error())
			return
		}
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to revoke device")
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

func (s *Server) IssueDeviceEntitlement(w http.ResponseWriter, r *http.Request, deviceId api.DeviceIdParam) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	var req api.IssueEntitlementRequest
	if _, ok := decodeOptionalJSONBody(w, r, 16*1024, &req); !ok {
		return
	}
	offline := req.OfflineRequested != nil && *req.OfflineRequested
	resp, err := s.entitlements.IssueForDevice(r.Context(), p.AccountID, deviceId, offline, ExtractClientIP(r, s.cfg))
	if err != nil {
		if errors.Is(err, devices.ErrNotFound) {
			WriteProblem(w, http.StatusNotFound, "device_not_found", "Not Found", err.Error())
			return
		}
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to issue entitlement")
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, resp)
}

func (s *Server) GetEntitlementKeys(w http.ResponseWriter, _ *http.Request) {
	w.Header().Set("Cache-Control", "public, max-age=300")
	WriteJSON(w, http.StatusOK, s.entitlements.JWKS())
}

func (s *Server) handleGetLatestUpdate(w http.ResponseWriter, r *http.Request) {
	q := r.URL.Query()
	platform := strings.TrimSpace(q.Get("platform"))
	if platform == "" {
		platform = "macos"
	}
	arch := strings.TrimSpace(q.Get("arch"))
	if arch == "" {
		arch = "arm64"
	}
	channel := strings.TrimSpace(q.Get("channel"))
	currentVersion := strings.TrimSpace(q.Get("current"))
	currentBuild := 0
	if rawBuild := strings.TrimSpace(q.Get("build")); rawBuild != "" {
		if parsed, err := strconv.Atoi(rawBuild); err == nil && parsed > 0 {
			currentBuild = parsed
		}
	}

	resp, err := s.updates.Latest(r.Context(), platform, arch, channel, currentVersion, currentBuild)
	if err != nil {
		s.logger.Warn("failed to resolve OTA update manifest", "error", err)
		WriteProblem(w, http.StatusBadGateway, "update_feed_unavailable", "Bad Gateway", "release manifest feed is temporarily unavailable")
		return
	}
	w.Header().Set("Cache-Control", "public, max-age=60")
	WriteJSON(w, http.StatusOK, resp)
}

// =============================================================================
// Zero-Knowledge E2EE Sync (/v2/sync/*)
// =============================================================================

func (s *Server) ListSyncScopes(w http.ResponseWriter, r *http.Request, params api.ListSyncScopesParams) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	var devID *uuid.UUID
	if params.DPoP != nil {
		id, _, dOk := s.verifyDPoP(w, r, p)
		if !dOk {
			return
		}
		devID = &id
	}
	resp, etag, err := s.sync.ListScopes(r.Context(), p.AccountID, devID)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to list sync scopes")
		return
	}
	w.Header().Set("Cache-Control", "private, no-cache")
	w.Header().Set("ETag", etag)
	if params.IfNoneMatch != nil && strings.TrimSpace(*params.IfNoneMatch) == etag {
		w.WriteHeader(http.StatusNotModified)
		return
	}
	WriteJSON(w, http.StatusOK, resp)
}

func (s *Server) PullSyncChanges(w http.ResponseWriter, r *http.Request, scope api.SyncScopeParam, params api.PullSyncChangesParams) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	cursor := ""
	if params.Cursor != nil {
		cursor = *params.Cursor
	}
	limit := 200
	if params.Limit != nil {
		limit = *params.Limit
	}
	resp, err := s.sync.PullChanges(r.Context(), p.AccountID, scope, cursor, limit)
	if err != nil {
		switch {
		case errors.Is(err, qbsync.ErrCursorExpired):
			WriteProblem(w, http.StatusUnprocessableEntity, "cursor_expired", "Cursor Expired", err.Error())
		case errors.Is(err, qbsync.ErrForbidden):
			WriteProblem(w, http.StatusForbidden, "forbidden", "Forbidden", err.Error())
		case errors.Is(err, qbsync.ErrNotFound):
			WriteProblem(w, http.StatusNotFound, "scope_not_found", "Not Found", err.Error())
		default:
			WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to pull sync changes")
		}
		return
	}
	WriteJSON(w, http.StatusOK, resp)
}

func (s *Server) PushSyncChanges(w http.ResponseWriter, r *http.Request, scope api.SyncScopeParam, params api.PushSyncChangesParams) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	deviceID, _, dOk := s.verifyDPoP(w, r, p)
	if !dOk {
		return
	}

	var req api.SyncPushRequest
	rawBody, ok := decodeJSONBody(w, r, qbsync.MaxBodyBytes, &req)
	if !ok {
		return
	}

	resp, err := s.sync.PushChanges(r.Context(), p.AccountID, deviceID, scope, params.IdempotencyKey, rawBody, req, ExtractClientIP(r, s.cfg))
	if err != nil {
		switch {
		case errors.Is(err, qbsync.ErrInvalidRequest):
			WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
		case errors.Is(err, qbsync.ErrDeviceRevoked):
			WriteProblem(w, http.StatusUnauthorized, "invalid_dpop_proof", "Unauthorized", err.Error())
		case errors.Is(err, qbsync.ErrForbidden):
			WriteProblem(w, http.StatusForbidden, "forbidden", "Forbidden", err.Error())
		case errors.Is(err, qbsync.ErrNotFound):
			WriteProblem(w, http.StatusNotFound, "scope_not_found", "Not Found", err.Error())
		case errors.Is(err, qbsync.ErrIdempotencyConflict):
			WriteProblem(w, http.StatusConflict, "idempotency_key_conflict", "Conflict", err.Error())
		case errors.Is(err, qbsync.ErrEpochMismatch):
			WriteProblem(w, http.StatusUnprocessableEntity, "epoch_mismatch", "Unprocessable Entity", err.Error())
		default:
			WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to push sync changes")
		}
		return
	}
	WriteJSON(w, http.StatusOK, resp)
}

func (s *Server) SetTeamScopeStopped(w http.ResponseWriter, r *http.Request, teamId api.TeamIdParam, _ api.SetTeamScopeStoppedParams) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	deviceID, keyDeviceID, dOk := s.verifyDPoP(w, r, p)
	if !dOk {
		return
	}
	var req api.SetScopeStoppedRequest
	if _, ok := decodeJSONBody(w, r, 16*1024, &req); !ok {
		return
	}
	state, err := s.sync.SetTeamStopped(r.Context(), p.AccountID, deviceID, teamId, keyDeviceID, req)
	if err != nil {
		switch {
		case errors.Is(err, qbsync.ErrInvalidRequest):
			WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
		case errors.Is(err, qbsync.ErrDeviceRevoked):
			WriteProblem(w, http.StatusUnauthorized, "invalid_dpop_proof", "Unauthorized", err.Error())
		case errors.Is(err, qbsync.ErrForbidden):
			WriteProblem(w, http.StatusForbidden, "forbidden", "Forbidden", err.Error())
		case errors.Is(err, qbsync.ErrNotFound):
			WriteProblem(w, http.StatusNotFound, "not_found", "Not Found", err.Error())
		default:
			WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to set team stopped state")
		}
		return
	}
	WriteJSON(w, http.StatusOK, state)
}

func (s *Server) ClearTeamScopeStopped(w http.ResponseWriter, r *http.Request, teamId api.TeamIdParam, _ api.ClearTeamScopeStoppedParams) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	deviceID, _, dOk := s.verifyDPoP(w, r, p)
	if !dOk {
		return
	}
	if err := s.sync.ClearTeamStopped(r.Context(), p.AccountID, deviceID, teamId); err != nil {
		switch {
		case errors.Is(err, qbsync.ErrForbidden):
			WriteProblem(w, http.StatusForbidden, "forbidden", "Forbidden", err.Error())
		case errors.Is(err, qbsync.ErrNotFound):
			WriteProblem(w, http.StatusNotFound, "not_found", "Not Found", err.Error())
		default:
			WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to clear team stopped state")
		}
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

func (s *Server) RevokeCurrentKeyDevice(w http.ResponseWriter, r *http.Request, _ api.RevokeCurrentKeyDeviceParams) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	deviceID, _, dOk := s.verifyDPoP(w, r, p)
	if !dOk {
		return
	}
	if err := s.devices.RevokeCurrentKeyDevice(r.Context(), p.AccountID, deviceID, ExtractClientIP(r, s.cfg)); err != nil {
		if errors.Is(err, devices.ErrNotFound) {
			WriteProblem(w, http.StatusUnauthorized, "invalid_dpop_proof", "Unauthorized", "device has been revoked")
			return
		}
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to revoke key device")
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

// =============================================================================
// Teams & RBAC (/v2/teams/*)
// =============================================================================

func (s *Server) ListTeams(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	list, err := s.teams.List(r.Context(), p.AccountID)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to list teams")
		return
	}
	WriteJSON(w, http.StatusOK, api.TeamListResponse{Teams: list})
}

func (s *Server) CreateTeam(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	var req api.CreateTeamRequest
	if _, ok := decodeJSONBody(w, r, 32*1024, &req); !ok {
		return
	}
	team, err := s.teams.Create(r.Context(), p.AccountID, req, ExtractClientIP(r, s.cfg))
	if err != nil {
		switch {
		case errors.Is(err, teams.ErrInvalidInput):
			WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
		case errors.Is(err, teams.ErrSlugConflict):
			WriteProblem(w, http.StatusConflict, "team_slug_exists", "Conflict", err.Error())
		default:
			WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to create team")
		}
		return
	}
	WriteJSON(w, http.StatusCreated, team)
}

func (s *Server) GetTeam(w http.ResponseWriter, r *http.Request, teamId api.TeamIdParam) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	detail, err := s.teams.GetDetail(r.Context(), p.AccountID, teamId)
	if err != nil {
		writeTeamError(w, err)
		return
	}
	WriteJSON(w, http.StatusOK, detail)
}

func (s *Server) GetTeamSeats(w http.ResponseWriter, r *http.Request, teamId api.TeamIdParam) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	seats, err := s.teams.GetSeats(r.Context(), p.AccountID, teamId)
	if err != nil {
		writeTeamError(w, err)
		return
	}
	WriteJSON(w, http.StatusOK, seats)
}

func (s *Server) GetTeamMember(w http.ResponseWriter, r *http.Request, teamId api.TeamIdParam, memberId api.MemberIdParam) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	m, err := s.teams.GetMember(r.Context(), p.AccountID, teamId, memberId)
	if err != nil {
		writeTeamError(w, err)
		return
	}
	WriteJSON(w, http.StatusOK, m)
}

func (s *Server) UpdateTeamMember(w http.ResponseWriter, r *http.Request, teamId api.TeamIdParam, memberId api.MemberIdParam) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	var req api.UpdateTeamMemberRequest
	if _, ok := decodeJSONBody(w, r, 16*1024, &req); !ok {
		return
	}
	m, err := s.teams.UpdateMember(r.Context(), p, teamId, memberId, req, ExtractClientIP(r, s.cfg))
	if err != nil {
		writeTeamError(w, err)
		return
	}
	WriteJSON(w, http.StatusOK, m)
}

func (s *Server) RemoveTeamMember(w http.ResponseWriter, r *http.Request, teamId api.TeamIdParam, memberId api.MemberIdParam) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	if err := s.teams.RemoveMember(r.Context(), p, teamId, memberId, ExtractClientIP(r, s.cfg)); err != nil {
		writeTeamError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

func (s *Server) ListTeamInvitations(w http.ResponseWriter, r *http.Request, teamId api.TeamIdParam) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	invs, err := s.teams.ListInvitations(r.Context(), p.AccountID, teamId)
	if err != nil {
		writeTeamError(w, err)
		return
	}
	WriteJSON(w, http.StatusOK, api.TeamInvitationListResponse{Invitations: invs})
}

func (s *Server) CreateTeamInvitation(w http.ResponseWriter, r *http.Request, teamId api.TeamIdParam) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	var req api.CreateTeamInvitationRequest
	if _, ok := decodeJSONBody(w, r, 16*1024, &req); !ok {
		return
	}
	inv, err := s.teams.CreateInvitation(r.Context(), p.AccountID, teamId, req, ExtractClientIP(r, s.cfg))
	if err != nil {
		writeTeamError(w, err)
		return
	}
	teamName := "a QryBase team"
	if det, dErr := s.teams.GetDetail(r.Context(), p.AccountID, teamId); dErr == nil && det.Team.Name != "" {
		teamName = det.Team.Name
	}
	inviterName := ""
	if caller, cErr := s.identity.GetByID(r.Context(), p.AccountID); cErr == nil {
		inviterName = caller.DisplayName
	}
	s.dispatchInvitationEmailAsync(string(inv.Email), teamName, inviterName, string(inv.Role))
	WriteJSON(w, http.StatusCreated, inv)
}

func (s *Server) RevokeTeamInvitation(w http.ResponseWriter, r *http.Request, teamId api.TeamIdParam, invitationId api.InvitationIdParam) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	if err := s.teams.RevokeInvitation(r.Context(), p.AccountID, teamId, invitationId, ExtractClientIP(r, s.cfg)); err != nil {
		writeTeamError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

func (s *Server) ResendTeamInvitation(w http.ResponseWriter, r *http.Request, teamId api.TeamIdParam, invitationId api.InvitationIdParam) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	inv, err := s.teams.ResendInvitation(r.Context(), p.AccountID, teamId, invitationId, ExtractClientIP(r, s.cfg))
	if err != nil {
		writeTeamError(w, err)
		return
	}
	teamName := "a QryBase team"
	if det, dErr := s.teams.GetDetail(r.Context(), p.AccountID, teamId); dErr == nil && det.Team.Name != "" {
		teamName = det.Team.Name
	}
	inviterName := ""
	if caller, cErr := s.identity.GetByID(r.Context(), p.AccountID); cErr == nil {
		inviterName = caller.DisplayName
	}
	s.dispatchInvitationEmailAsync(string(inv.Email), teamName, inviterName, string(inv.Role))
	WriteJSON(w, http.StatusOK, inv)
}

func writeTeamError(w http.ResponseWriter, err error) {
	switch {
	case errors.Is(err, teams.ErrStepUpRequired):
		WriteProblem(w, http.StatusForbidden, "step_up_required", "Step-Up Required", err.Error())
	case errors.Is(err, teams.ErrForbidden):
		WriteProblem(w, http.StatusForbidden, "forbidden", "Forbidden", err.Error())
	case errors.Is(err, teams.ErrNotFound):
		WriteProblem(w, http.StatusNotFound, "not_found", "Not Found", err.Error())
	case errors.Is(err, teams.ErrConflict):
		WriteProblem(w, http.StatusConflict, "team_conflict", "Conflict", err.Error())
	case errors.Is(err, teams.ErrLastOwner):
		WriteProblem(w, http.StatusConflict, "last_owner", "Conflict", err.Error())
	case errors.Is(err, teams.ErrSeatLimitReached):
		WriteProblem(w, http.StatusConflict, "seat_limit_reached", "Conflict", err.Error())
	case errors.Is(err, teams.ErrInvalidInput):
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
	default:
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "team operation failed")
	}
}

// =============================================================================
// Hosted Share Links (/v2/shares/* & /v2/shared/{token})
// =============================================================================

func (s *Server) GetShareLimits(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	lim, err := s.shares.Limits(r.Context(), p.AccountID)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to fetch share limits")
		return
	}
	WriteJSON(w, http.StatusOK, lim)
}

func (s *Server) ListShares(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	list, err := s.shares.List(r.Context(), p.AccountID)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to list shares")
		return
	}
	WriteJSON(w, http.StatusOK, api.ShareListResponse{Shares: list})
}

func (s *Server) CreateShare(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	if !s.cfg.SharesEnabled {
		writeShareError(w, shares.ErrDisabled)
		return
	}
	var req api.CreateShareRequest
	// Allow full 8 MiB snapshot + 1 MiB sql_text + 256 KiB JSON envelope headroom.
	if _, ok := decodeJSONBody(w, r, shares.MaxSnapshotBytes+shares.MaxSQLTextBytes+256*1024, &req); !ok {
		return
	}
	resp, err := s.shares.Create(r.Context(), p.AccountID, req, ExtractClientIP(r, s.cfg))
	if err != nil {
		writeShareError(w, err)
		return
	}
	WriteJSON(w, http.StatusCreated, resp)
}

func (s *Server) GetShare(w http.ResponseWriter, r *http.Request, shareId api.ShareIdParam) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	detail, err := s.shares.Get(r.Context(), p.AccountID, shareId)
	if err != nil {
		writeShareError(w, err)
		return
	}
	WriteJSON(w, http.StatusOK, detail)
}

func (s *Server) UpdateShare(w http.ResponseWriter, r *http.Request, shareId api.ShareIdParam) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	if !s.cfg.SharesEnabled {
		writeShareError(w, shares.ErrDisabled)
		return
	}
	var req api.UpdateShareRequest
	if _, ok := decodeJSONBody(w, r, 32*1024, &req); !ok {
		return
	}
	detail, err := s.shares.Update(r.Context(), p.AccountID, shareId, req, ExtractClientIP(r, s.cfg))
	if err != nil {
		writeShareError(w, err)
		return
	}
	WriteJSON(w, http.StatusOK, detail)
}

func (s *Server) RevokeShare(w http.ResponseWriter, r *http.Request, shareId api.ShareIdParam) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	if err := s.shares.Revoke(r.Context(), p.AccountID, shareId, ExtractClientIP(r, s.cfg)); err != nil {
		writeShareError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

func (s *Server) GetPublicSharedSnapshot(w http.ResponseWriter, r *http.Request, token api.ShareTokenParam, params api.GetPublicSharedSnapshotParams) {
	resp, err := s.shares.GetPublic(r.Context(), token, params.XSharePassword, ExtractClientIP(r, s.cfg))
	if err != nil {
		writeShareError(w, err)
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, resp)
}

func (s *Server) ReportPublicShare(w http.ResponseWriter, r *http.Request, token api.ShareTokenParam) {
	if !s.cfg.SharesEnabled {
		writeShareError(w, shares.ErrDisabled)
		return
	}
	var req api.ReportShareRequest
	if _, ok := decodeJSONBody(w, r, 16*1024, &req); !ok {
		return
	}
	if err := s.shares.Report(r.Context(), token, req, ExtractClientIP(r, s.cfg)); err != nil {
		writeShareError(w, err)
		return
	}
	WriteJSON(w, http.StatusAccepted, api.ShareReportAck{Status: api.ShareReportAckStatus("accepted")})
}

func writeShareError(w http.ResponseWriter, err error) {
	switch {
	case errors.Is(err, shares.ErrDisabled):
		WriteProblem(w, http.StatusForbidden, "shares_disabled", "Forbidden", err.Error())
	case errors.Is(err, shares.ErrForbidden):
		WriteProblem(w, http.StatusForbidden, "forbidden", "Forbidden", err.Error())
	case errors.Is(err, shares.ErrLimitReached):
		WriteProblem(w, http.StatusForbidden, "share_limit_reached", "Forbidden", err.Error())
	case errors.Is(err, shares.ErrPayloadTooLarge):
		WriteProblem(w, http.StatusRequestEntityTooLarge, "snapshot_too_large", "Payload Too Large", err.Error())
	case errors.Is(err, shares.ErrInvalidInput):
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
	case errors.Is(err, shares.ErrNotFound):
		WriteProblem(w, http.StatusNotFound, "share_not_found", "Not Found", err.Error())
	case errors.Is(err, shares.ErrExpiredOrRevoked):
		WriteProblem(w, http.StatusGone, "share_expired", "Gone", err.Error())
	case errors.Is(err, shares.ErrPasswordRequired):
		WriteProblem(w, http.StatusUnauthorized, "share_password_required", "Unauthorized", err.Error())
	case errors.Is(err, shares.ErrPasswordInvalid):
		WriteProblem(w, http.StatusForbidden, "share_password_invalid", "Forbidden", err.Error())
	case errors.Is(err, shares.ErrPasswordRateLimited):
		w.Header().Set("Retry-After", "600")
		WriteProblem(w, http.StatusTooManyRequests, "share_password_rate_limited", "Too Many Requests", err.Error())
	default:
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "share operation failed")
	}
}

func (s *Server) freeAICallerKey(r *http.Request) string {
	// Prefer authenticated account ID when signed in; otherwise fall back to trusted client IP.
	if p, err := s.tokens.VerifyBearer(r, time.Now().UTC()); err == nil && p.AccountID != uuid.Nil {
		return "acct:" + p.AccountID.String()
	}
	if ip := ExtractClientIP(r, s.cfg); ip != nil {
		return "ip:" + ip.String()
	}
	return "ip:unknown"
}

func (s *Server) handleGetFreeAIStatus(w http.ResponseWriter, r *http.Request) {
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, s.freeAI.Status(s.freeAICallerKey(r)))
}

func (s *Server) handlePostFreeAIComplete(w http.ResponseWriter, r *http.Request) {
	var req ai.CompleteRequest
	if _, ok := decodeJSONBody(w, r, 72*1024, &req); !ok {
		return
	}
	res, err := s.freeAI.Complete(r.Context(), s.freeAICallerKey(r), req)
	if err != nil {
		switch {
		case errors.Is(err, ai.ErrDisabled):
			WriteProblem(w, http.StatusServiceUnavailable, "free_ai_disabled", "Service Unavailable", err.Error())
		case errors.Is(err, ai.ErrQuotaExceeded):
			WriteProblem(w, http.StatusTooManyRequests, "free_ai_quota_exceeded", "Too Many Requests", err.Error())
		case errors.Is(err, ai.ErrInvalidRequest):
			WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
		default:
			WriteProblem(w, http.StatusBadGateway, "ai_upstream_failed", "Bad Gateway", err.Error())
		}
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, res)
}

func (s *Server) handleGetBillingSubscription(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	if s.billingSvc == nil {
		WriteProblem(w, http.StatusForbidden, "billing_disabled", "Forbidden", billing.ErrBillingDisabled.Error())
		return
	}
	ov, err := s.billingSvc.GetSubscriptionOverview(r.Context(), p.AccountID)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to load subscription details")
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, ov)
}

func (s *Server) handlePostBillingCheckout(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	if s.billingSvc == nil {
		WriteProblem(w, http.StatusForbidden, "billing_disabled", "Forbidden", billing.ErrBillingDisabled.Error())
		return
	}
	var req billing.CheckoutRequest
	if _, ok := decodeJSONBody(w, r, 16*1024, &req); !ok {
		return
	}
	email := ""
	if prof, err := s.identity.GetProfile(r.Context(), p.AccountID); err == nil {
		email = string(prof.Email)
	}
	res, err := s.billingSvc.CreateCheckout(r.Context(), p.AccountID, email, req, ExtractClientIP(r, s.cfg))
	if err != nil {
		writeBillingError(w, err)
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusCreated, res)
}

func (s *Server) handleGetBillingPaymentStatus(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	if s.billingSvc == nil {
		WriteProblem(w, http.StatusForbidden, "billing_disabled", "Forbidden", billing.ErrBillingDisabled.Error())
		return
	}
	paymentID, err := uuid.Parse(strings.TrimSpace(r.PathValue("paymentId")))
	if err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "invalid paymentId UUID")
		return
	}
	res, err := s.billingSvc.ReconcilePaymentStatus(r.Context(), p.AccountID, paymentID, ExtractClientIP(r, s.cfg))
	if err != nil {
		writeBillingError(w, err)
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, res)
}

func (s *Server) handlePostBillingDonate(w http.ResponseWriter, r *http.Request) {
	if s.billingSvc == nil {
		WriteProblem(w, http.StatusForbidden, "billing_disabled", "Forbidden", billing.ErrBillingDisabled.Error())
		return
	}
	var req billing.DonationRequest
	if _, ok := decodeJSONBody(w, r, 16*1024, &req); !ok {
		return
	}
	res, err := s.billingSvc.CreateDonation(r.Context(), req, ExtractClientIP(r, s.cfg))
	if err != nil {
		writeBillingError(w, err)
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusCreated, res)
}

func (s *Server) handleGetBillingDonationStatus(w http.ResponseWriter, r *http.Request) {
	if s.billingSvc == nil {
		WriteProblem(w, http.StatusForbidden, "billing_disabled", "Forbidden", billing.ErrBillingDisabled.Error())
		return
	}
	donationID, err := uuid.Parse(strings.TrimSpace(r.PathValue("donationId")))
	if err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "invalid donationId UUID")
		return
	}
	res, err := s.billingSvc.ReconcileDonationStatus(r.Context(), donationID, ExtractClientIP(r, s.cfg))
	if err != nil {
		writeBillingError(w, err)
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, res)
}

func (s *Server) handlePostSwipeWebhook(w http.ResponseWriter, r *http.Request) {
	if s.billingSvc == nil {
		WriteProblem(w, http.StatusNotFound, "not_found", "Not Found", "endpoint not found")
		return
	}
	rawBody, err := io.ReadAll(io.LimitReader(r.Body, 256*1024+1))
	if err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "failed to read webhook payload")
		return
	}
	if len(rawBody) > 256*1024 {
		WriteProblem(w, http.StatusRequestEntityTooLarge, "payload_too_large", "Payload Too Large", "webhook body too large")
		return
	}

	webhookID := r.Header.Get("webhook-id")
	webhookTimestamp := r.Header.Get("webhook-timestamp")
	webhookSignature := r.Header.Get("webhook-signature")
	eventHeader := r.Header.Get("X-Webhook-Event-Type")

	activated, err := s.billingSvc.HandleSwipeWebhook(
		r.Context(),
		webhookID,
		webhookTimestamp,
		webhookSignature,
		eventHeader,
		rawBody,
		ExtractClientIP(r, s.cfg),
	)
	if err != nil {
		switch {
		case errors.Is(err, billing.ErrWebhookNotConfigured):
			WriteProblem(w, http.StatusServiceUnavailable, "webhook_not_configured", "Service Unavailable", err.Error())
		case errors.Is(err, billing.ErrInvalidWebhookSignature), errors.Is(err, billing.ErrWebhookTimestampExpired):
			WriteProblem(w, http.StatusUnauthorized, "invalid_webhook_signature", "Unauthorized", err.Error())
		case errors.Is(err, billing.ErrAmountMismatch), errors.Is(err, billing.ErrInvalidCheckoutInput):
			WriteProblem(w, http.StatusBadRequest, "invalid_webhook_payload", "Bad Request", err.Error())
		default:
			WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to process Swipe webhook")
		}
		return
	}
	WriteJSON(w, http.StatusOK, map[string]any{
		"status":    "ok",
		"activated": activated,
	})
}

func writeBillingError(w http.ResponseWriter, err error) {
	switch {
	case errors.Is(err, billing.ErrBillingDisabled):
		WriteProblem(w, http.StatusForbidden, "billing_disabled", "Forbidden", err.Error())
	case errors.Is(err, billing.ErrGatewayNotConfigured):
		WriteProblem(w, http.StatusServiceUnavailable, "payment_gateway_not_configured", "Service Unavailable", err.Error())
	case errors.Is(err, billing.ErrInvalidCheckoutInput), errors.Is(err, billing.ErrAmountMismatch):
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
	case errors.Is(err, billing.ErrPaymentNotFound):
		WriteProblem(w, http.StatusNotFound, "payment_not_found", "Not Found", err.Error())
	default:
		WriteProblem(w, http.StatusBadGateway, "payment_gateway_error", "Bad Gateway", err.Error())
	}
}
