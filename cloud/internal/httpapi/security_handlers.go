package httpapi

import (
	"context"
	"crypto/subtle"
	"errors"
	"fmt"
	"html/template"
	"net/http"
	"net/url"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/pixelhaven/qrybase/cloud/internal/audit"
	qbcrypto "github.com/pixelhaven/qrybase/cloud/internal/crypto"
	"github.com/pixelhaven/qrybase/cloud/internal/identity"
	"github.com/pixelhaven/qrybase/cloud/internal/mfa"
	"github.com/pixelhaven/qrybase/cloud/internal/oauth"
	"github.com/pixelhaven/qrybase/cloud/internal/passkey"
)

const (
	oauthMFACookieName = "qb_oauth_mfa"
	maxMFAAttempts     = 5
)

type oauthFlowParams struct {
	ClientID      string
	RedirectURI   string
	Scope         string
	State         string
	CodeChallenge string
}

// =============================================================================
// Account Security Management API (TOTP MFA + Recovery Codes + WebAuthn Passkeys)
// =============================================================================

func (s *Server) handleGetAccountSecurity(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	mfaStatus, err := s.mfa.GetStatus(r.Context(), p.AccountID)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to load MFA status")
		return
	}
	passkeys, err := s.passkeys.List(r.Context(), p.AccountID)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to list passkeys")
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, map[string]any{
		"mfa":      mfaStatus,
		"passkeys": passkeys,
		"rp_id":    s.passkeys.RPID(),
	})
}

func (s *Server) handleMFATOTPSetup(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	acc, err := s.identity.GetByID(r.Context(), p.AccountID)
	if err != nil {
		WriteProblem(w, http.StatusUnauthorized, "unauthorized", "Unauthorized", "account unavailable")
		return
	}
	challenge, err := s.mfa.BeginSetup(r.Context(), acc.ID, acc.Email)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to initialize TOTP setup")
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, challenge)
}

func (s *Server) handleMFATOTPConfirm(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	var req struct {
		Code string `json:"code"`
	}
	if _, ok := decodeJSONBody(w, r, 8*1024, &req); !ok {
		return
	}
	codes, err := s.mfa.ConfirmSetup(r.Context(), p.AccountID, req.Code)
	if err != nil {
		switch {
		case errors.Is(err, mfa.ErrPendingAbsent):
			WriteProblem(w, http.StatusBadRequest, "mfa_setup_missing", "Bad Request", err.Error())
		case errors.Is(err, mfa.ErrInvalidCode):
			WriteProblem(w, http.StatusBadRequest, "invalid_mfa_code", "Bad Request", "invalid 6-digit authenticator code")
		default:
			WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to confirm TOTP setup")
		}
		return
	}
	_ = s.audit.Record(r.Context(), audit.Event{
		ActorAccountID: &p.AccountID,
		Action:         "account.mfa.totp_enabled",
		TargetType:     "account",
		TargetID:       p.AccountID.String(),
		IP:             ExtractClientIP(r, s.cfg),
	})
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, map[string]any{
		"enabled":        true,
		"recovery_codes": codes,
	})
}

func (s *Server) handleMFATOTPDisable(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	var req struct {
		Code string `json:"code"`
	}
	if _, ok := decodeJSONBody(w, r, 8*1024, &req); !ok {
		return
	}
	if err := s.mfa.Disable(r.Context(), p.AccountID, req.Code); err != nil {
		switch {
		case errors.Is(err, mfa.ErrNotEnrolled):
			WriteProblem(w, http.StatusBadRequest, "mfa_not_enabled", "Bad Request", err.Error())
		case errors.Is(err, mfa.ErrInvalidCode):
			WriteProblem(w, http.StatusBadRequest, "invalid_mfa_code", "Bad Request", "invalid authenticator or recovery code")
		default:
			WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to disable MFA")
		}
		return
	}
	_ = s.audit.Record(r.Context(), audit.Event{
		ActorAccountID: &p.AccountID,
		Action:         "account.mfa.totp_disabled",
		TargetType:     "account",
		TargetID:       p.AccountID.String(),
		IP:             ExtractClientIP(r, s.cfg),
	})
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, map[string]any{"enabled": false})
}

func (s *Server) handleMFARegenerateRecoveryCodes(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	var req struct {
		Code string `json:"code"`
	}
	if _, ok := decodeJSONBody(w, r, 8*1024, &req); !ok {
		return
	}
	codes, err := s.mfa.RegenerateRecoveryCodes(r.Context(), p.AccountID, req.Code)
	if err != nil {
		switch {
		case errors.Is(err, mfa.ErrNotEnrolled):
			WriteProblem(w, http.StatusBadRequest, "mfa_not_enabled", "Bad Request", err.Error())
		case errors.Is(err, mfa.ErrInvalidCode):
			WriteProblem(w, http.StatusBadRequest, "invalid_mfa_code", "Bad Request", "invalid authenticator code")
		default:
			WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to regenerate recovery codes")
		}
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, map[string]any{"recovery_codes": codes})
}

func (s *Server) handlePasskeyRegisterBegin(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	acc, err := s.identity.GetByID(r.Context(), p.AccountID)
	if err != nil {
		WriteProblem(w, http.StatusUnauthorized, "unauthorized", "Unauthorized", "account unavailable")
		return
	}
	resp, err := s.passkeys.BeginRegistration(r.Context(), acc.ID, acc.Email, acc.DisplayName)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to begin passkey registration")
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, resp)
}

func (s *Server) handlePasskeyRegisterFinish(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	var req passkey.FinishRegistrationRequest
	if _, ok := decodeJSONBody(w, r, 64*1024, &req); !ok {
		return
	}
	pk, err := s.passkeys.FinishRegistration(r.Context(), p.AccountID, req)
	if err != nil {
		switch {
		case errors.Is(err, passkey.ErrInvalidChallenge):
			WriteProblem(w, http.StatusBadRequest, "invalid_challenge", "Bad Request", err.Error())
		case errors.Is(err, passkey.ErrCredentialExists):
			WriteProblem(w, http.StatusConflict, "passkey_exists", "Conflict", err.Error())
		case errors.Is(err, passkey.ErrInvalidResponse):
			WriteProblem(w, http.StatusBadRequest, "invalid_passkey_response", "Bad Request", err.Error())
		default:
			WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to register passkey")
		}
		return
	}
	_ = s.audit.Record(r.Context(), audit.Event{
		ActorAccountID: &p.AccountID,
		Action:         "account.passkey.registered",
		TargetType:     "passkey",
		TargetID:       pk.ID.String(),
		Metadata:       map[string]any{"name": pk.Name, "algorithm": pk.Algorithm},
		IP:             ExtractClientIP(r, s.cfg),
	})
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusCreated, pk)
}

func (s *Server) handlePasskeyDelete(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	passkeyID, err := uuid.Parse(strings.TrimSpace(r.PathValue("passkeyId")))
	if err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "invalid passkeyId UUID")
		return
	}
	if err := s.passkeys.Delete(r.Context(), p.AccountID, passkeyID); err != nil {
		if errors.Is(err, passkey.ErrNotFound) {
			WriteProblem(w, http.StatusNotFound, "passkey_not_found", "Not Found", err.Error())
			return
		}
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to delete passkey")
		return
	}
	_ = s.audit.Record(r.Context(), audit.Event{
		ActorAccountID: &p.AccountID,
		Action:         "account.passkey.deleted",
		TargetType:     "passkey",
		TargetID:       passkeyID.String(),
		IP:             ExtractClientIP(r, s.cfg),
	})
	w.WriteHeader(http.StatusNoContent)
}

// =============================================================================
// OAuth Passkey Sign-In (/oauth/passkey/begin & /oauth/passkey/finish)
// =============================================================================

func (s *Server) handleOAuthPasskeyBegin(w http.ResponseWriter, r *http.Request) {
	var req struct {
		ClientID            string `json:"client_id"`
		RedirectURI         string `json:"redirect_uri"`
		Scope               string `json:"scope"`
		State               string `json:"state"`
		CodeChallenge       string `json:"code_challenge"`
		CodeChallengeMethod string `json:"code_challenge_method"`
		Email               string `json:"email"`
	}
	if _, ok := decodeJSONBody(w, r, 16*1024, &req); !ok {
		return
	}
	if err := s.oauth.ValidateAuthorizeParams(req.ClientID, req.RedirectURI, req.Scope, req.State, req.CodeChallenge, req.CodeChallengeMethod); err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
		return
	}
	var accID *uuid.UUID
	if strings.TrimSpace(req.Email) != "" {
		if acc, err := s.identity.GetByEmail(r.Context(), req.Email); err == nil && acc.LockedAt == nil {
			accID = &acc.ID
		}
	}
	resp, err := s.passkeys.BeginAuthentication(r.Context(), passkey.OAuthContext{
		ClientID:      req.ClientID,
		RedirectURI:   req.RedirectURI,
		Scope:         req.Scope,
		State:         req.State,
		CodeChallenge: req.CodeChallenge,
	}, accID)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to start passkey authentication")
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, resp)
}

func (s *Server) handleOAuthPasskeyFinish(w http.ResponseWriter, r *http.Request) {
	var req passkey.FinishAuthenticationRequest
	if _, ok := decodeJSONBody(w, r, 64*1024, &req); !ok {
		return
	}
	res, err := s.passkeys.FinishAuthentication(r.Context(), req)
	if err != nil {
		switch {
		case errors.Is(err, passkey.ErrInvalidChallenge):
			WriteProblem(w, http.StatusBadRequest, "invalid_challenge", "Bad Request", err.Error())
		case errors.Is(err, passkey.ErrNotFound):
			WriteProblem(w, http.StatusUnauthorized, "passkey_not_recognized", "Unauthorized", "no registered passkey matched this credential")
		case errors.Is(err, passkey.ErrSignCountRollback):
			WriteProblem(w, http.StatusUnauthorized, "passkey_cloned", "Unauthorized", err.Error())
		default:
			WriteProblem(w, http.StatusUnauthorized, "invalid_passkey_assertion", "Unauthorized", "passkey verification failed")
		}
		return
	}
	acc, err := s.identity.GetByID(r.Context(), res.AccountID)
	if err != nil || acc.LockedAt != nil {
		WriteProblem(w, http.StatusForbidden, "account_locked", "Forbidden", "account is unavailable or locked")
		return
	}
	if err := s.identity.CheckEmailDomainAllowed(r.Context(), acc.Email); err != nil {
		WriteProblem(w, http.StatusForbidden, "domain_not_allowed", "Forbidden", err.Error())
		return
	}

	flow := oauthFlowParams{
		ClientID:      res.OAuth.ClientID,
		RedirectURI:   res.OAuth.RedirectURI,
		Scope:         res.OAuth.Scope,
		State:         res.OAuth.State,
		CodeChallenge: res.OAuth.CodeChallenge,
	}

	// If passkey didn't perform User Verification (e.g. legacy U2F token) and TOTP MFA is enabled, step up to MFA.
	if !res.UserVerified {
		if mfaEnabled, _ := s.mfa.IsEnabled(r.Context(), acc.ID); mfaEnabled {
			mfaURL, err := s.startOAuthMFAChallenge(w, r, acc, flow)
			if err != nil {
				WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to initialize MFA step-up")
				return
			}
			WriteJSON(w, http.StatusOK, map[string]any{"redirect_url": mfaURL, "mfa_required": true})
			return
		}
	}

	_, redirectURL, err := s.oauth.IssueAuthorizationCode(
		r.Context(), acc.ID, flow.ClientID, flow.RedirectURI, flow.Scope, flow.State, flow.CodeChallenge, time.Now().UTC(),
	)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to issue authorization code")
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, map[string]any{"redirect_url": redirectURL})
}

// =============================================================================
// Magic Link Sign-In (/oauth/magic/verify)
// =============================================================================

func (s *Server) createAndSendMagicLink(ctx context.Context, email string, flow oauthFlowParams) (int, error) {
	if s.mailer == nil || !s.mailer.Enabled() {
		return 0, identity.ErrEmailConfigRequired
	}
	normEmail := strings.ToLower(strings.TrimSpace(email))
	if err := s.identity.CheckEmailDomainAllowed(ctx, normEmail); err != nil {
		return 0, err
	}

	_, _ = s.pool.Exec(ctx, `DELETE FROM email_magic_links WHERE expires_at < NOW() - INTERVAL '24 hours'`)

	var lastCreated time.Time
	err := s.pool.QueryRow(ctx, `
		SELECT created_at FROM email_magic_links
		WHERE LOWER(email) = $1
		ORDER BY created_at DESC LIMIT 1
	`, normEmail).Scan(&lastCreated)
	if err == nil {
		if elapsed := time.Since(lastCreated); elapsed < 45*time.Second {
			return int((45*time.Second - elapsed).Seconds()) + 1, identity.ErrOTPCooldown
		}
	}

	var accID *uuid.UUID
	displayName := ""
	if existing, lErr := s.identity.GetByEmail(ctx, normEmail); lErr == nil {
		if existing.LockedAt != nil {
			return 0, identity.ErrAccountLocked
		}
		accID = &existing.ID
		displayName = existing.DisplayName
	}

	rawToken, err := qbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		return 0, err
	}
	tokenHash := qbcrypto.SHA256Hex([]byte(rawToken))
	const ttl = 15 * time.Minute

	if _, err := s.pool.Exec(ctx, `
		INSERT INTO email_magic_links (
			token_hash, account_id, email, client_id, redirect_uri, scope, state, code_challenge, expires_at
		) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
	`, tokenHash, accID, normEmail, flow.ClientID, flow.RedirectURI, flow.Scope, flow.State, flow.CodeChallenge, time.Now().UTC().Add(ttl)); err != nil {
		return 0, fmt.Errorf("store magic link: %w", err)
	}

	magicURL := strings.TrimRight(s.cfg.PublicAPIOrigin, "/") + "/oauth/magic/verify?token=" + url.QueryEscape(rawToken)
	if err := s.mailer.SendMagicLink(ctx, normEmail, displayName, magicURL, ttl); err != nil {
		return 0, err
	}
	return 0, nil
}

var magicConfirmTmpl = template.Must(template.New("magic_confirm").Parse(`<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="referrer" content="no-referrer">
<title>Confirm Sign-In — QryBase</title>
<style>
  :root { color-scheme: dark; } * { box-sizing: border-box; }
  body { margin: 0; min-height: 100vh; display: flex; align-items: center; justify-content: center; padding: 20px; background: #191919; color: #e5e5e5; font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", "Inter", system-ui, sans-serif; }
  .card { width: 100%; max-width: 416px; background: #222222; border: 1px solid #333333; border-radius: 12px; padding: 28px; box-shadow: 0 20px 44px rgba(0,0,0,0.45); }
  h1 { margin: 0 0 8px; font-size: 20px; font-weight: 700; color: #f5f5f5; }
  .sub { margin: 0 0 18px; font-size: 13px; color: #9a9a9a; line-height: 1.5; }
  .err { margin: 0 0 16px; padding: 10px 12px; border-radius: 8px; font-size: 12.5px; background: rgba(229,72,77,0.12); border: 1px solid rgba(229,72,77,0.4); color: #f87171; }
  .btn { width: 100%; height: 40px; border: 0; border-radius: 8px; background: #22c55e; color: #052e16; font-size: 14px; font-weight: 600; cursor: pointer; }
  .btn:hover { background: #16a34a; }
  code { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 12px; color: #e5e5e5; }
</style>
</head>
<body>
  <div class="card">
    <h1>{{if .Error}}Sign-in link unavailable{{else}}Complete your sign-in{{end}}</h1>
    {{if .Error}}
      <div class="err">{{.Error}}</div>
      <p class="sub">Return to QryBase and request a fresh magic link.</p>
    {{else}}
      <p class="sub">Sign in as <code>{{.Email}}</code> and continue to <code>{{.ClientID}}</code>.</p>
      <form method="POST" action="/oauth/magic/verify">
        <input type="hidden" name="token" value="{{.Token}}">
        <button class="btn" type="submit">Continue Sign-In</button>
      </form>
    {{end}}
  </div>
</body>
</html>`))

func (s *Server) handleOAuthMagicVerifyGet(w http.ResponseWriter, r *http.Request) {
	token := strings.TrimSpace(r.URL.Query().Get("token"))
	w.Header().Set("Content-Type", "text/html; charset=utf-8")
	w.Header().Set("Cache-Control", "no-store")
	w.Header().Set("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'")

	if token == "" {
		w.WriteHeader(http.StatusBadRequest)
		_ = magicConfirmTmpl.Execute(w, map[string]string{"Error": "Missing magic sign-in token."})
		return
	}
	var (
		email      string
		clientID   string
		expiresAt  time.Time
		consumedAt *time.Time
	)
	err := s.pool.QueryRow(r.Context(), `
		SELECT email, client_id, expires_at, consumed_at
		FROM email_magic_links
		WHERE token_hash = $1
	`, qbcrypto.SHA256Hex([]byte(token))).Scan(&email, &clientID, &expiresAt, &consumedAt)
	if err != nil || consumedAt != nil || time.Now().UTC().After(expiresAt) {
		w.WriteHeader(http.StatusBadRequest)
		_ = magicConfirmTmpl.Execute(w, map[string]string{"Error": "This magic link has expired or has already been used."})
		return
	}
	w.WriteHeader(http.StatusOK)
	_ = magicConfirmTmpl.Execute(w, map[string]string{
		"Token":    token,
		"Email":    email,
		"ClientID": clientID,
	})
}

func (s *Server) handleOAuthMagicVerifyPost(w http.ResponseWriter, r *http.Request) {
	r.Body = http.MaxBytesReader(w, r.Body, 8*1024)
	if err := r.ParseForm(); err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "malformed form body")
		return
	}
	token := strings.TrimSpace(r.PostForm.Get("token"))
	if token == "" {
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		w.WriteHeader(http.StatusBadRequest)
		_ = magicConfirmTmpl.Execute(w, map[string]string{"Error": "Missing magic sign-in token."})
		return
	}

	tx, err := s.pool.BeginTx(r.Context(), pgx.TxOptions{})
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "database unavailable")
		return
	}
	defer func() { _ = tx.Rollback(r.Context()) }()

	var (
		linkID     uuid.UUID
		email      string
		flow       oauthFlowParams
		expiresAt  time.Time
		consumedAt *time.Time
	)
	err = tx.QueryRow(r.Context(), `
		SELECT id, email, client_id, redirect_uri, scope, state, code_challenge, expires_at, consumed_at
		FROM email_magic_links
		WHERE token_hash = $1
		FOR UPDATE
	`, qbcrypto.SHA256Hex([]byte(token))).Scan(
		&linkID, &email, &flow.ClientID, &flow.RedirectURI, &flow.Scope, &flow.State, &flow.CodeChallenge, &expiresAt, &consumedAt,
	)
	if err != nil || consumedAt != nil || time.Now().UTC().After(expiresAt) {
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		w.WriteHeader(http.StatusBadRequest)
		_ = magicConfirmTmpl.Execute(w, map[string]string{"Error": "This magic link has expired or has already been used."})
		return
	}
	if _, err := tx.Exec(r.Context(), `UPDATE email_magic_links SET consumed_at = NOW() WHERE id = $1`, linkID); err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to consume magic link")
		return
	}
	if err := tx.Commit(r.Context()); err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to complete magic link")
		return
	}

	acc, err := s.identity.FindOrCreatePasswordlessAccount(r.Context(), email, ExtractClientIP(r, s.cfg))
	if err != nil {
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		w.WriteHeader(http.StatusForbidden)
		_ = magicConfirmTmpl.Execute(w, map[string]string{"Error": err.Error()})
		return
	}

	s.completeOAuthLoginOrMFA(w, r, acc, flow, false)
}

// =============================================================================
// Unified OAuth MFA Challenge Step-Up (/oauth/mfa)
// =============================================================================

func (s *Server) startOAuthMFAChallenge(w http.ResponseWriter, r *http.Request, acc identity.Account, flow oauthFlowParams) (string, error) {
	rawToken, err := qbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		return "", err
	}
	rawBinding, err := qbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		return "", err
	}
	_, _ = s.pool.Exec(r.Context(), `DELETE FROM oauth_mfa_challenges WHERE expires_at < NOW() - INTERVAL '1 hour'`)
	if _, err := s.pool.Exec(r.Context(), `
		INSERT INTO oauth_mfa_challenges (
			challenge_hash, binding_hash, account_id, email,
			client_id, redirect_uri, scope, state, code_challenge, expires_at
		) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
	`, qbcrypto.SHA256Hex([]byte(rawToken)), qbcrypto.SHA256Hex([]byte(rawBinding)),
		acc.ID, acc.Email, flow.ClientID, flow.RedirectURI, flow.Scope, flow.State, flow.CodeChallenge,
		time.Now().UTC().Add(5*time.Minute),
	); err != nil {
		return "", err
	}

	http.SetCookie(w, &http.Cookie{
		Name:     oauthMFACookieName,
		Value:    rawBinding,
		Path:     "/oauth",
		HttpOnly: true,
		Secure:   strings.HasPrefix(s.cfg.PublicAPIOrigin, "https://"),
		SameSite: http.SameSiteLaxMode,
		MaxAge:   300,
	})
	return "/oauth/mfa?token=" + url.QueryEscape(rawToken), nil
}

func (s *Server) completeOAuthLoginOrMFA(w http.ResponseWriter, r *http.Request, acc identity.Account, flow oauthFlowParams, skipMFA bool) {
	if !skipMFA && s.mfa != nil {
		if enabled, err := s.mfa.IsEnabled(r.Context(), acc.ID); err == nil && enabled {
			mfaURL, err := s.startOAuthMFAChallenge(w, r, acc, flow)
			if err != nil {
				WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to initialize MFA verification")
				return
			}
			http.Redirect(w, r, mfaURL, http.StatusFound)
			return
		}
	}

	_, redirectURL, err := s.oauth.IssueAuthorizationCode(
		r.Context(), acc.ID, flow.ClientID, flow.RedirectURI, flow.Scope, flow.State, flow.CodeChallenge, time.Now().UTC(),
	)
	if err != nil {
		if errors.Is(err, oauth.ErrInvalidRedirectURI) || errors.Is(err, oauth.ErrInvalidRequest) {
			WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
			return
		}
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to issue authorization code")
		return
	}

	http.SetCookie(w, &http.Cookie{
		Name:     oauthCSRFCookieName,
		Value:    "",
		Path:     "/oauth/authorize",
		HttpOnly: true,
		Secure:   strings.HasPrefix(s.cfg.PublicAPIOrigin, "https://"),
		SameSite: http.SameSiteLaxMode,
		MaxAge:   -1,
	})
	http.Redirect(w, r, redirectURL, http.StatusFound)
}

var mfaVerifyTmpl = template.Must(template.New("mfa_verify").Parse(`<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="referrer" content="no-referrer">
<title>Two-Factor Verification — QryBase</title>
<style>
  :root { color-scheme: dark; } * { box-sizing: border-box; }
  body { margin: 0; min-height: 100vh; display: flex; align-items: center; justify-content: center; padding: 20px; background: #191919; color: #e5e5e5; font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", "Inter", system-ui, sans-serif; }
  .card { width: 100%; max-width: 416px; background: #222222; border: 1px solid #333333; border-radius: 12px; padding: 28px; box-shadow: 0 20px 44px rgba(0,0,0,0.45); }
  h1 { margin: 0 0 6px; font-size: 20px; font-weight: 700; color: #f5f5f5; }
  .sub { margin: 0 0 18px; font-size: 13px; color: #9a9a9a; line-height: 1.5; }
  .err { margin: 0 0 16px; padding: 10px 12px; border-radius: 8px; font-size: 12.5px; background: rgba(229,72,77,0.12); border: 1px solid rgba(229,72,77,0.4); color: #f87171; }
  label { display: block; font-size: 12px; font-weight: 500; color: #b5b5b5; margin-bottom: 6px; }
  input[type=text] { width: 100%; height: 44px; padding: 0 12px; margin-bottom: 14px; border-radius: 8px; border: 1px solid #383838; background: #191919; color: #f5f5f5; font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 18px; letter-spacing: 0.16em; text-align: center; outline: none; }
  input:focus { border-color: #22c55e; }
  .btn { width: 100%; height: 40px; border: 0; border-radius: 8px; background: #22c55e; color: #052e16; font-size: 14px; font-weight: 600; cursor: pointer; }
  .btn:hover { background: #16a34a; }
  code { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 11.5px; color: #d4d4d4; }
</style>
</head>
<body>
  <div class="card">
    <h1>Two-Factor Authentication</h1>
    {{if .Fatal}}
      <div class="err">{{.Error}}</div>
      <p class="sub">Please close this tab and start signing in again.</p>
    {{else}}
      <p class="sub">Enter the 6-digit code from your authenticator app or a recovery code (<code>XXXX-XXXX</code>) for <code>{{.Email}}</code>.</p>
      {{if .Error}}<div class="err">{{.Error}}</div>{{end}}
      <form method="POST" action="/oauth/mfa">
        <input type="hidden" name="token" value="{{.Token}}">
        <label for="mfa_code">Authenticator or Recovery Code</label>
        <input id="mfa_code" name="code" type="text" maxlength="16" placeholder="000000" required autofocus autocomplete="one-time-code">
        <button class="btn" type="submit">Verify &amp; Continue</button>
      </form>
    {{end}}
  </div>
</body>
</html>`))

func (s *Server) renderMFAPage(w http.ResponseWriter, status int, token, email, errMsg string, fatal bool) {
	w.Header().Set("Content-Type", "text/html; charset=utf-8")
	w.Header().Set("Cache-Control", "no-store")
	w.Header().Set("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'")
	w.WriteHeader(status)
	_ = mfaVerifyTmpl.Execute(w, map[string]any{
		"Token": token,
		"Email": email,
		"Error": errMsg,
		"Fatal": fatal,
	})
}

func (s *Server) handleOAuthMFAGet(w http.ResponseWriter, r *http.Request) {
	token := strings.TrimSpace(r.URL.Query().Get("token"))
	bindCookie, err := r.Cookie(oauthMFACookieName)
	if token == "" || err != nil || strings.TrimSpace(bindCookie.Value) == "" {
		s.renderMFAPage(w, http.StatusBadRequest, "", "", "Your two-factor verification session expired.", true)
		return
	}
	var (
		email      string
		storedBind string
		expiresAt  time.Time
		consumedAt *time.Time
		attempts   int
	)
	qErr := s.pool.QueryRow(r.Context(), `
		SELECT email, binding_hash, expires_at, consumed_at, attempts
		FROM oauth_mfa_challenges
		WHERE challenge_hash = $1
	`, qbcrypto.SHA256Hex([]byte(token))).Scan(&email, &storedBind, &expiresAt, &consumedAt, &attempts)
	if qErr != nil || consumedAt != nil || time.Now().UTC().After(expiresAt) || attempts >= maxMFAAttempts ||
		subtle.ConstantTimeCompare([]byte(storedBind), []byte(qbcrypto.SHA256Hex([]byte(bindCookie.Value)))) != 1 {
		s.renderMFAPage(w, http.StatusBadRequest, "", "", "Your two-factor verification session expired or is invalid.", true)
		return
	}
	s.renderMFAPage(w, http.StatusOK, token, email, "", false)
}

func (s *Server) handleOAuthMFAPost(w http.ResponseWriter, r *http.Request) {
	r.Body = http.MaxBytesReader(w, r.Body, 8*1024)
	if err := r.ParseForm(); err != nil {
		s.renderMFAPage(w, http.StatusBadRequest, "", "", "Malformed verification submission.", true)
		return
	}
	token := strings.TrimSpace(r.PostForm.Get("token"))
	code := strings.TrimSpace(r.PostForm.Get("code"))
	bindCookie, err := r.Cookie(oauthMFACookieName)
	if token == "" || err != nil || strings.TrimSpace(bindCookie.Value) == "" {
		s.renderMFAPage(w, http.StatusBadRequest, "", "", "Your two-factor verification session expired.", true)
		return
	}

	tx, err := s.pool.BeginTx(r.Context(), pgx.TxOptions{})
	if err != nil {
		s.renderMFAPage(w, http.StatusInternalServerError, token, "", "Temporary verification error. Please try again.", false)
		return
	}
	defer func() { _ = tx.Rollback(r.Context()) }()

	var (
		chalID     uuid.UUID
		accountID  uuid.UUID
		email      string
		storedBind string
		flow       oauthFlowParams
		attempts   int
		expiresAt  time.Time
		consumedAt *time.Time
	)
	qErr := tx.QueryRow(r.Context(), `
		SELECT id, account_id, email, binding_hash, client_id, redirect_uri, scope, state, code_challenge, attempts, expires_at, consumed_at
		FROM oauth_mfa_challenges
		WHERE challenge_hash = $1
		FOR UPDATE
	`, qbcrypto.SHA256Hex([]byte(token))).Scan(
		&chalID, &accountID, &email, &storedBind,
		&flow.ClientID, &flow.RedirectURI, &flow.Scope, &flow.State, &flow.CodeChallenge,
		&attempts, &expiresAt, &consumedAt,
	)
	if qErr != nil || consumedAt != nil || time.Now().UTC().After(expiresAt) || attempts >= maxMFAAttempts ||
		subtle.ConstantTimeCompare([]byte(storedBind), []byte(qbcrypto.SHA256Hex([]byte(bindCookie.Value)))) != 1 {
		s.renderMFAPage(w, http.StatusBadRequest, "", "", "Your two-factor verification session expired or exceeded max attempts.", true)
		return
	}

	if _, verifyErr := s.mfa.VerifyAccountCode(r.Context(), accountID, code); verifyErr != nil {
		nextAttempts := attempts + 1
		if nextAttempts >= maxMFAAttempts {
			_, _ = tx.Exec(r.Context(), `UPDATE oauth_mfa_challenges SET attempts = $2, consumed_at = NOW() WHERE id = $1`, chalID, nextAttempts)
			_ = tx.Commit(r.Context())
			s.renderMFAPage(w, http.StatusUnauthorized, "", email, "Too many invalid codes. Please sign in again.", true)
			return
		}
		_, _ = tx.Exec(r.Context(), `UPDATE oauth_mfa_challenges SET attempts = $2 WHERE id = $1`, chalID, nextAttempts)
		_ = tx.Commit(r.Context())
		s.renderMFAPage(w, http.StatusUnauthorized, token, email, "Invalid authenticator or recovery code. Please try again.", false)
		return
	}

	if _, err := tx.Exec(r.Context(), `UPDATE oauth_mfa_challenges SET consumed_at = NOW() WHERE id = $1`, chalID); err != nil {
		s.renderMFAPage(w, http.StatusInternalServerError, token, email, "Failed to finalize verification.", false)
		return
	}
	if err := tx.Commit(r.Context()); err != nil {
		s.renderMFAPage(w, http.StatusInternalServerError, token, email, "Failed to finalize verification.", false)
		return
	}

	http.SetCookie(w, &http.Cookie{
		Name:     oauthMFACookieName,
		Value:    "",
		Path:     "/oauth",
		HttpOnly: true,
		Secure:   strings.HasPrefix(s.cfg.PublicAPIOrigin, "https://"),
		SameSite: http.SameSiteLaxMode,
		MaxAge:   -1,
	})

	_, redirectURL, err := s.oauth.IssueAuthorizationCode(
		r.Context(), accountID, flow.ClientID, flow.RedirectURI, flow.Scope, flow.State, flow.CodeChallenge, time.Now().UTC(),
	)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to issue authorization code")
		return
	}
	http.Redirect(w, r, redirectURL, http.StatusFound)
}
