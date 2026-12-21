package httpapi

import (
	"context"
	"crypto/subtle"
	"errors"
	"net/http"
	"net/url"
	"strings"
	"time"

	"github.com/jackc/pgx/v5"

	qbcrypto "github.com/pixelhaven/qrybase/cloud/internal/crypto"
	"github.com/pixelhaven/qrybase/cloud/internal/googleauth"
	"github.com/pixelhaven/qrybase/cloud/internal/identity"
)

const googleTxCookieName = "qb_google_tx"

type authProvidersResponse struct {
	Password       bool   `json:"password"`
	MagicLink      bool   `json:"magic_link"`
	Passkey        bool   `json:"passkey"`
	MFASupported   bool   `json:"mfa_supported"`
	Google         bool   `json:"google"`
	EmailOTP       bool   `json:"email_otp"`
	MailEnabled    bool   `json:"mail_enabled"`
	EmailLoginMode string `json:"email_login_mode"`
}

func (s *Server) handleGetAuthProviders(w http.ResponseWriter, r *http.Request) {
	w.Header().Set("Cache-Control", "no-store")
	mailOn, pwOn, magicOn, loginMode := s.effectiveEmailLoginCapabilities(r)
	WriteJSON(w, http.StatusOK, authProvidersResponse{
		Password:       pwOn,
		MagicLink:      magicOn,
		Passkey:        true,
		MFASupported:   true,
		Google:         s.googleAuth != nil,
		EmailOTP:       mailOn,
		MailEnabled:    mailOn,
		EmailLoginMode: loginMode,
	})
}

func (s *Server) handleGoogleOAuthStart(w http.ResponseWriter, r *http.Request) {
	q := r.URL.Query()
	s.startGoogleOAuth(
		w, r,
		strings.TrimSpace(q.Get("client_id")),
		strings.TrimSpace(q.Get("redirect_uri")),
		strings.TrimSpace(q.Get("scope")),
		strings.TrimSpace(q.Get("state")),
		strings.TrimSpace(q.Get("code_challenge")),
		strings.TrimSpace(q.Get("code_challenge_method")),
		strings.TrimSpace(q.Get("login_hint")),
	)
}

func (s *Server) startGoogleOAuth(
	w http.ResponseWriter,
	r *http.Request,
	clientID, redirectURI, scope, clientState, codeChallenge, method, loginHint string,
) {
	if s.googleAuth == nil {
		WriteProblem(w, http.StatusNotFound, "provider_not_configured", "Not Found", "Google Sign-In is not enabled on this server")
		return
	}
	if err := s.oauth.ValidateAuthorizeParams(clientID, redirectURI, scope, clientState, codeChallenge, method); err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
		return
	}

	googleState, err := qbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to initialize Google sign-in state")
		return
	}
	googleNonce, err := qbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to initialize Google sign-in nonce")
		return
	}
	googleVerifier, err := qbcrypto.RandomTokenBase64URL(48)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to initialize Google PKCE verifier")
		return
	}
	browserBinding, err := qbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to initialize Google browser binding")
		return
	}

	stateHash := qbcrypto.SHA256Hex([]byte(googleState))
	bindingHash := qbcrypto.SHA256Hex([]byte(browserBinding))
	googleChallenge := qbcrypto.SHA256Base64URL([]byte(googleVerifier))
	expiresAt := time.Now().UTC().Add(10 * time.Minute)

	// Opportunistically prune expired rows so the transaction table stays tiny.
	_, _ = s.pool.Exec(r.Context(), `DELETE FROM oauth_upstream_states WHERE expires_at < NOW() - INTERVAL '1 hour'`)

	if _, err := s.pool.Exec(r.Context(), `
		INSERT INTO oauth_upstream_states (
			state_hash, provider, browser_binding_hash,
			client_id, redirect_uri, scope, client_state, code_challenge,
			pkce_verifier, oidc_nonce, expires_at
		) VALUES ($1, 'google', $2, $3, $4, $5, $6, $7, $8, $9, $10)
	`, stateHash, bindingHash, clientID, redirectURI, scope, clientState, codeChallenge, googleVerifier, googleNonce, expiresAt); err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to persist Google sign-in transaction")
		return
	}

	authURL, err := s.googleAuth.AuthURL(googleState, googleNonce, googleChallenge, loginHint)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to build Google sign-in URL")
		return
	}

	http.SetCookie(w, &http.Cookie{
		Name:     googleTxCookieName,
		Value:    browserBinding,
		Path:     "/oauth/google/callback",
		HttpOnly: true,
		Secure:   strings.HasPrefix(s.cfg.PublicAPIOrigin, "https://"),
		SameSite: http.SameSiteLaxMode,
		MaxAge:   600,
	})
	w.Header().Set("Cache-Control", "no-store")
	http.Redirect(w, r, authURL, http.StatusFound)
}

type upstreamOAuthTx struct {
	ClientID      string
	RedirectURI   string
	Scope         string
	ClientState   string
	CodeChallenge string
	PKCEVerifier  string
	OIDCNonce     string
}

func (s *Server) consumeGoogleTx(ctx context.Context, stateHash, bindingHash string, now time.Time) (upstreamOAuthTx, bool, error) {
	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return upstreamOAuthTx{}, false, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var (
		row        upstreamOAuthTx
		storedBind string
		expiresAt  time.Time
		consumedAt *time.Time
	)
	err = tx.QueryRow(ctx, `
		SELECT browser_binding_hash, client_id, redirect_uri, scope, client_state,
		       code_challenge, pkce_verifier, oidc_nonce, expires_at, consumed_at
		FROM oauth_upstream_states
		WHERE state_hash = $1 AND provider = 'google'
		FOR UPDATE
	`, stateHash).Scan(
		&storedBind, &row.ClientID, &row.RedirectURI, &row.Scope, &row.ClientState,
		&row.CodeChallenge, &row.PKCEVerifier, &row.OIDCNonce, &expiresAt, &consumedAt,
	)
	if errors.Is(err, pgx.ErrNoRows) {
		return upstreamOAuthTx{}, false, nil
	}
	if err != nil {
		return upstreamOAuthTx{}, false, err
	}
	if consumedAt != nil || now.After(expiresAt) {
		return upstreamOAuthTx{}, false, nil
	}
	// Verify browser binding before consuming so a third party without the victim's cookie
	// cannot invalidate an in-flight sign-in transaction.
	if subtle.ConstantTimeCompare([]byte(storedBind), []byte(bindingHash)) != 1 {
		return upstreamOAuthTx{}, false, nil
	}
	if _, err := tx.Exec(ctx, `UPDATE oauth_upstream_states SET consumed_at = NOW() WHERE state_hash = $1`, stateHash); err != nil {
		return upstreamOAuthTx{}, false, err
	}
	if err := tx.Commit(ctx); err != nil {
		return upstreamOAuthTx{}, false, err
	}
	return row, true, nil
}

func (s *Server) redirectClientOAuthError(w http.ResponseWriter, r *http.Request, redirectURI, clientState, code, description string) {
	u, err := url.Parse(redirectURI)
	if err != nil {
		WriteProblem(w, http.StatusBadRequest, code, "OAuth Error", description)
		return
	}
	q := u.Query()
	q.Set("error", code)
	if description != "" {
		q.Set("error_description", description)
	}
	q.Set("state", clientState)
	q.Set("iss", s.cfg.PublicAPIOrigin)
	u.RawQuery = q.Encode()
	http.Redirect(w, r, u.String(), http.StatusFound)
}

func (s *Server) handleGoogleOAuthCallback(w http.ResponseWriter, r *http.Request) {
	// Always clear the single-use browser binding cookie on callback.
	http.SetCookie(w, &http.Cookie{
		Name:     googleTxCookieName,
		Value:    "",
		Path:     "/oauth/google/callback",
		HttpOnly: true,
		Secure:   strings.HasPrefix(s.cfg.PublicAPIOrigin, "https://"),
		SameSite: http.SameSiteLaxMode,
		MaxAge:   -1,
	})
	w.Header().Set("Cache-Control", "no-store")

	if s.googleAuth == nil {
		WriteProblem(w, http.StatusNotFound, "provider_not_configured", "Not Found", "Google Sign-In is not enabled on this server")
		return
	}

	q := r.URL.Query()
	googleState := strings.TrimSpace(q.Get("state"))
	googleCode := strings.TrimSpace(q.Get("code"))
	googleErr := strings.TrimSpace(q.Get("error"))

	txCookie, err := r.Cookie(googleTxCookieName)
	if err != nil || strings.TrimSpace(txCookie.Value) == "" || googleState == "" {
		WriteProblem(w, http.StatusBadRequest, "invalid_oauth_state", "Bad Request", "Missing or expired Google sign-in session. Please try signing in again.")
		return
	}

	stateHash := qbcrypto.SHA256Hex([]byte(googleState))
	bindingHash := qbcrypto.SHA256Hex([]byte(txCookie.Value))
	now := time.Now().UTC()

	txRow, ok, err := s.consumeGoogleTx(r.Context(), stateHash, bindingHash, now)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to verify Google sign-in session")
		return
	}
	if !ok {
		WriteProblem(w, http.StatusBadRequest, "invalid_oauth_state", "Bad Request", "Invalid, expired, or already-used Google sign-in session. Please try again.")
		return
	}

	if googleErr != "" {
		desc := "Google sign-in was cancelled."
		if googleErr != "access_denied" {
			desc = "Google sign-in failed. Please try again."
		}
		s.redirectClientOAuthError(w, r, txRow.RedirectURI, txRow.ClientState, "access_denied", desc)
		return
	}
	if googleCode == "" {
		s.redirectClientOAuthError(w, r, txRow.RedirectURI, txRow.ClientState, "invalid_request", "Google did not return an authorization code.")
		return
	}

	claims, err := s.googleAuth.ExchangeAndVerify(r.Context(), googleCode, txRow.PKCEVerifier, txRow.OIDCNonce, now)
	if err != nil {
		s.logger.Warn("google_oauth_verification_failed", "reason", err.Error())
		if errors.Is(err, googleauth.ErrUnverifiedMail) {
			s.redirectClientOAuthError(w, r, txRow.RedirectURI, txRow.ClientState, "access_denied", "Your Google email address must be verified before signing in.")
			return
		}
		s.redirectClientOAuthError(w, r, txRow.RedirectURI, txRow.ClientState, "server_error", "Could not verify your Google sign-in. Please try again.")
		return
	}

	ip := ExtractClientIP(r, s.cfg)
	acc, err := s.identity.UpsertFromIdentity(
		r.Context(),
		claims.Email,
		claims.Name,
		"google",
		googleauth.CanonicalIssuer,
		claims.Sub,
		nil,
		claims.EmailVerified,
		ip,
	)
	if err != nil {
		switch {
		case errors.Is(err, identity.ErrDomainNotAllowed):
			s.redirectClientOAuthError(w, r, txRow.RedirectURI, txRow.ClientState, "access_denied", err.Error())
		case errors.Is(err, identity.ErrAccountLocked):
			s.redirectClientOAuthError(w, r, txRow.RedirectURI, txRow.ClientState, "access_denied", "This account has been locked.")
		case errors.Is(err, identity.ErrEmailUnverified):
			s.redirectClientOAuthError(w, r, txRow.RedirectURI, txRow.ClientState, "access_denied", "Email verification is required before linking this account.")
		default:
			s.logger.Error("google_oauth_account_upsert_failed", "error", err.Error())
			s.redirectClientOAuthError(w, r, txRow.RedirectURI, txRow.ClientState, "server_error", "Could not complete account sign-in.")
		}
		return
	}

	s.completeOAuthLoginOrMFA(w, r, acc, oauthFlowParams{
		ClientID:      txRow.ClientID,
		RedirectURI:   txRow.RedirectURI,
		Scope:         txRow.Scope,
		State:         txRow.ClientState,
		CodeChallenge: txRow.CodeChallenge,
	}, false)
}
