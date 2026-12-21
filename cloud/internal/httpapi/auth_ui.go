package httpapi

import (
	"crypto/subtle"
	"errors"
	"html/template"
	"net/http"
	"net/url"
	"strings"
	"time"

	qbcrypto "github.com/pixelhaven/qrybase/cloud/internal/crypto"
	"github.com/pixelhaven/qrybase/cloud/internal/identity"
	"github.com/pixelhaven/qrybase/cloud/internal/oauth"
)

const oauthCSRFCookieName = "qb_oauth_csrf"

type oauthLoginPageData struct {
	Mode                string
	ClientID            string
	RedirectURI         string
	Scope               string
	State               string
	CodeChallenge       string
	CodeChallengeMethod string
	CSRFToken           string
	Email               string
	DisplayName         string
	Error               string
	ServerOrigin        string
	GoogleEnabled       bool
	GoogleStartURL      string
}

var oauthLoginTmpl = template.Must(template.New("oauth_login").Parse(`<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="referrer" content="no-referrer">
<title>Sign In — QryBase</title>
<style>
  :root { color-scheme: dark; }
  * { box-sizing: border-box; }
  body {
    margin: 0; min-height: 100vh; display: flex; align-items: center; justify-content: center; padding: 20px;
    background: #191919; color: #e5e5e5; font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", "Inter", system-ui, sans-serif;
  }
  .card {
    width: 100%; max-width: 400px; background: #222222; border: 1px solid #333333;
    border-radius: 12px; padding: 28px; box-shadow: 0 20px 44px rgba(0,0,0,0.45);
  }
  .brand { display: flex; align-items: center; justify-content: space-between; gap: 10px; margin-bottom: 18px; }
  .brand-left { display: flex; align-items: center; gap: 10px; }
  .brand-name { font-size: 17px; font-weight: 700; color: #f5f5f5; letter-spacing: -0.02em; }
  .ph-pill {
    display: inline-flex; align-items: center; gap: 5px; padding: 3px 8px 3px 6px;
    border-radius: 999px; border: 1px solid #333333; background: #191919;
    color: #9a9a9a; font-size: 11px; text-decoration: none;
  }
  .ph-pill strong { color: #e5e5e5; font-weight: 600; }
  .ph-pill:hover { border-color: #4a4a4a; color: #f5f5f5; }
  .tabs { display: grid; grid-template-columns: 1fr 1fr; gap: 4px; background: #191919; border: 1px solid #333333; border-radius: 8px; padding: 3px; margin-bottom: 18px; }
  .tab {
    text-align: center; text-decoration: none; font-size: 13px; font-weight: 500; padding: 7px 10px;
    border-radius: 6px; color: #9a9a9a;
  }
  .tab.active { background: #2d2d2d; color: #f5f5f5; }
  h1 { margin: 0 0 6px; font-size: 20px; font-weight: 700; color: #f5f5f5; letter-spacing: -0.02em; }
  .sub { margin: 0 0 18px; font-size: 13px; color: #9a9a9a; line-height: 1.45; }
  .err {
    margin: 0 0 16px; padding: 10px 12px; border-radius: 8px; font-size: 12.5px; line-height: 1.4;
    background: rgba(229,72,77,0.12); border: 1px solid rgba(229,72,77,0.4); color: #f87171;
  }
  label { display: block; font-size: 12px; font-weight: 500; color: #b5b5b5; margin-bottom: 6px; }
  input[type=email], input[type=password], input[type=text] {
    width: 100%; height: 38px; padding: 0 12px; margin-bottom: 14px; border-radius: 8px;
    border: 1px solid #383838; background: #191919; color: #f5f5f5; font-size: 13.5px; outline: none;
  }
  input:focus { border-color: #22c55e; }
  .btn {
    width: 100%; height: 40px; border: 0; border-radius: 8px; background: #22c55e; color: #052e16;
    font-size: 14px; font-weight: 600; cursor: pointer; margin-top: 4px;
  }
  .btn:hover { background: #16a34a; }
  .btn-google {
    display: flex; align-items: center; justify-content: center; gap: 10px;
    width: 100%; height: 40px; border-radius: 8px; border: 1px solid #383838;
    background: #191919; color: #f5f5f5; font-size: 13.5px; font-weight: 600;
    text-decoration: none; cursor: pointer; transition: background 0.15s ease, border-color 0.15s ease;
  }
  .btn-google:hover { background: #292929; border-color: #4a4a4a; }
  .divider {
    display: flex; align-items: center; gap: 10px; margin: 16px 0;
    color: #7a7a7a; font-size: 11.5px;
  }
  .divider::before, .divider::after { content: ""; flex: 1; height: 1px; background: #333333; }
  .foot { margin-top: 16px; font-size: 11.5px; color: #7a7a7a; text-align: center; line-height: 1.5; }
  code { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 11px; color: #a3a3a3; }
</style>
</head>
<body>
  <div class="card">
    <div class="brand">
      <div class="brand-left">
        <svg width="24" height="24" viewBox="0 0 64 64" fill="none" aria-hidden="true">
          <path d="M32 8L54 20.5L32 33L10 20.5Z" stroke="#f5f5f5" stroke-width="4.5" stroke-linejoin="round"/>
          <path d="M10 31.5L32 44L44.5 36.8" stroke="#f5f5f5" stroke-width="4.5" stroke-linecap="round"/>
          <path d="M10 42.5L32 55L40.5 50.2" stroke="#f5f5f5" stroke-width="4.5" stroke-linecap="round"/>
          <path d="M38 39L55 51" stroke="#22C55E" stroke-width="5.2" stroke-linecap="round"/>
        </svg>
        <span class="brand-name">QryBase</span>
      </div>
      <a class="ph-pill" href="https://pixelhaven.mv/" target="_blank" rel="noopener noreferrer">
        <svg width="14" height="14" viewBox="26 26 148 148" fill="none" aria-hidden="true">
          <path fill="#FF3366" d="M86.7 46.8h26.65v26.65H86.7z"/><path fill="#FF6663" d="M86.7 46.8v26.65H60.05z"/>
          <path fill="#FF9968" d="M60.05 73.45h26.65v26.65H60.05z"/><path fill="#FFCB30" d="M33.4 100.1h26.65v26.65H33.4z"/>
          <path fill="#32CCFE" d="M140 73.45h26.65v26.65H140z"/><path fill="#2DD7CE" d="M113.35 100.1H140v26.65h-26.65z"/>
          <path fill="#21AA52" d="M86.7 126.75h26.65v26.65H86.7z"/><path fill="#1FB79F" d="M113.35 126.75H140l-26.65 26.65z"/>
        </svg>
        <span>by <strong>Pixel Haven</strong></span>
      </a>
    </div>

    <div class="tabs">
      <a class="tab {{if eq .Mode "signin"}}active{{end}}" href="?mode=signin&amp;response_type=code&amp;client_id={{.ClientID}}&amp;redirect_uri={{.RedirectURI}}&amp;scope={{.Scope}}&amp;state={{.State}}&amp;code_challenge={{.CodeChallenge}}&amp;code_challenge_method={{.CodeChallengeMethod}}&amp;login_hint={{.Email}}">Sign In</a>
      <a class="tab {{if eq .Mode "signup"}}active{{end}}" href="?mode=signup&amp;response_type=code&amp;client_id={{.ClientID}}&amp;redirect_uri={{.RedirectURI}}&amp;scope={{.Scope}}&amp;state={{.State}}&amp;code_challenge={{.CodeChallenge}}&amp;code_challenge_method={{.CodeChallengeMethod}}&amp;login_hint={{.Email}}">Create Account</a>
    </div>

    {{if eq .Mode "signup"}}
      <h1>Create your account</h1>
      <p class="sub">Sync connections, manage devices, and share queries across macOS, Linux, and Windows.</p>
    {{else}}
      <h1>Sign in to QryBase</h1>
      <p class="sub">Continue to <code>{{.ClientID}}</code> via OAuth 2.0 PKCE.</p>
    {{end}}

    {{if .Error}}<div class="err">{{.Error}}</div>{{end}}

    {{if .GoogleEnabled}}
    <a class="btn-google" href="{{.GoogleStartURL}}">
      <svg width="17" height="17" viewBox="0 0 24 24" aria-hidden="true">
        <path fill="#4285F4" d="M23.49 12.27c0-.79-.07-1.54-.2-2.27H12v4.3h6.44a5.5 5.5 0 0 1-2.39 3.61v3h3.87c2.26-2.08 3.57-5.15 3.57-8.64z"/>
        <path fill="#34A853" d="M12 24c3.24 0 5.95-1.07 7.93-2.91l-3.87-3c-1.07.72-2.44 1.14-4.06 1.14-3.12 0-5.77-2.11-6.72-4.95H1.28v3.1A12 12 0 0 0 12 24z"/>
        <path fill="#FBBC05" d="M5.28 14.28A7.22 7.22 0 0 1 4.9 12c0-.79.14-1.56.38-2.28V6.62H1.28A12 12 0 0 0 0 12c0 1.94.46 3.77 1.28 5.38l4-3.1z"/>
        <path fill="#EA4335" d="M12 4.77c1.76 0 3.34.61 4.58 1.8l3.44-3.44C17.95 1.19 15.24 0 12 0A12 12 0 0 0 1.28 6.62l4 3.1C6.23 6.88 8.88 4.77 12 4.77z"/>
      </svg>
      <span>Continue with Google</span>
    </a>
    <div class="divider"><span>or continue with email</span></div>
    {{end}}

    <form method="POST" action="/oauth/authorize" autocomplete="on">
      <input type="hidden" name="mode" value="{{.Mode}}">
      <input type="hidden" name="client_id" value="{{.ClientID}}">
      <input type="hidden" name="redirect_uri" value="{{.RedirectURI}}">
      <input type="hidden" name="scope" value="{{.Scope}}">
      <input type="hidden" name="state" value="{{.State}}">
      <input type="hidden" name="code_challenge" value="{{.CodeChallenge}}">
      <input type="hidden" name="code_challenge_method" value="{{.CodeChallengeMethod}}">
      <input type="hidden" name="csrf_token" value="{{.CSRFToken}}">

      {{if eq .Mode "signup"}}
      <label for="display_name">Name (optional)</label>
      <input id="display_name" name="display_name" type="text" value="{{.DisplayName}}" placeholder="Your name" maxlength="120" autocomplete="name">
      {{end}}

      <label for="email">Email</label>
      <input id="email" name="email" type="email" required value="{{.Email}}" placeholder="you@company.com" autocomplete="email" autofocus>

      <label for="password">Password {{if eq .Mode "signup"}}(min 10 characters){{end}}</label>
      <input id="password" name="password" type="password" required minlength="10" maxlength="128" placeholder="••••••••••" autocomplete="{{if eq .Mode "signup"}}new-password{{else}}current-password{{end}}">

      <button class="btn" type="submit">{{if eq .Mode "signup"}}Create Account &amp; Continue{{else}}Sign In{{end}}</button>
    </form>

    <div class="foot">
      Protected by Argon2id &amp; OAuth 2.0 PKCE (S256)<br>
      Server: <code>{{.ServerOrigin}}</code>
    </div>
  </div>
</body>
</html>`))

func (s *Server) renderOAuthLoginPage(w http.ResponseWriter, _ *http.Request, data oauthLoginPageData, statusCode int) {
	if data.Mode != "signup" {
		data.Mode = "signin"
	}
	csrf := data.CSRFToken
	if csrf == "" {
		if tok, err := qbcrypto.RandomTokenBase64URL(32); err == nil {
			csrf = tok
		}
	}
	data.CSRFToken = csrf
	data.ServerOrigin = s.cfg.PublicAPIOrigin
	if s.googleAuth != nil {
		data.GoogleEnabled = true
		q := url.Values{}
		q.Set("client_id", data.ClientID)
		q.Set("redirect_uri", data.RedirectURI)
		q.Set("scope", data.Scope)
		q.Set("state", data.State)
		q.Set("code_challenge", data.CodeChallenge)
		q.Set("code_challenge_method", data.CodeChallengeMethod)
		if strings.TrimSpace(data.Email) != "" {
			q.Set("login_hint", strings.TrimSpace(data.Email))
		}
		data.GoogleStartURL = "/oauth/google/start?" + q.Encode()
	}

	http.SetCookie(w, &http.Cookie{
		Name:     oauthCSRFCookieName,
		Value:    csrf,
		Path:     "/oauth/authorize",
		HttpOnly: true,
		Secure:   strings.HasPrefix(s.cfg.PublicAPIOrigin, "https://"),
		SameSite: http.SameSiteLaxMode,
		MaxAge:   900,
	})
	w.Header().Set("Content-Type", "text/html; charset=utf-8")
	w.Header().Set("Cache-Control", "no-store")
	w.Header().Set("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'")
	w.WriteHeader(statusCode)
	_ = oauthLoginTmpl.Execute(w, data)
}

func (s *Server) handleOAuthAuthorizeSubmit(w http.ResponseWriter, r *http.Request) {
	r.Body = http.MaxBytesReader(w, r.Body, 16*1024)
	if err := r.ParseForm(); err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "malformed form submission")
		return
	}
	mode := strings.TrimSpace(r.PostForm.Get("mode"))
	if mode != "signup" {
		mode = "signin"
	}
	clientID := strings.TrimSpace(r.PostForm.Get("client_id"))
	redirectURI := strings.TrimSpace(r.PostForm.Get("redirect_uri"))
	scope := strings.TrimSpace(r.PostForm.Get("scope"))
	state := strings.TrimSpace(r.PostForm.Get("state"))
	codeChallenge := strings.TrimSpace(r.PostForm.Get("code_challenge"))
	method := strings.TrimSpace(r.PostForm.Get("code_challenge_method"))
	email := strings.TrimSpace(r.PostForm.Get("email"))
	displayName := strings.TrimSpace(r.PostForm.Get("display_name"))
	password := r.PostForm.Get("password")
	csrfForm := strings.TrimSpace(r.PostForm.Get("csrf_token"))

	if err := s.oauth.ValidateAuthorizeParams(clientID, redirectURI, scope, state, codeChallenge, method); err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
		return
	}

	pageData := oauthLoginPageData{
		Mode:                mode,
		ClientID:            clientID,
		RedirectURI:         redirectURI,
		Scope:               scope,
		State:               state,
		CodeChallenge:       codeChallenge,
		CodeChallengeMethod: method,
		Email:               email,
		DisplayName:         displayName,
	}

	csrfCookie, err := r.Cookie(oauthCSRFCookieName)
	if err != nil || csrfForm == "" || subtle.ConstantTimeCompare([]byte(csrfCookie.Value), []byte(csrfForm)) != 1 {
		pageData.Error = "Your sign-in session expired. Please try again."
		s.renderOAuthLoginPage(w, r, pageData, http.StatusForbidden)
		return
	}

	ip := ExtractClientIP(r, s.cfg)
	var acc identity.Account
	if mode == "signup" {
		acc, err = s.identity.RegisterWithPassword(r.Context(), email, displayName, password, ip)
		if err != nil {
			switch {
			case errors.Is(err, identity.ErrDomainNotAllowed):
				pageData.Error = err.Error()
			case errors.Is(err, identity.ErrAccountExists):
				pageData.Error = "An account with this email already exists. Switch to Sign In."
			case errors.Is(err, identity.ErrInvalidInput):
				pageData.Error = err.Error()
			default:
				pageData.Error = "Could not create account right now. Please try again."
			}
			s.renderOAuthLoginPage(w, r, pageData, http.StatusBadRequest)
			return
		}
	} else {
		acc, err = s.identity.AuthenticateWithPassword(r.Context(), email, password, ip)
		if err != nil {
			switch {
			case errors.Is(err, identity.ErrDomainNotAllowed):
				pageData.Error = err.Error()
			case errors.Is(err, identity.ErrAccountLocked):
				pageData.Error = "This account has been locked. Contact your server administrator."
			default:
				pageData.Error = "Invalid email or password."
			}
			s.renderOAuthLoginPage(w, r, pageData, http.StatusUnauthorized)
			return
		}
	}

	_, redirectURL, err := s.oauth.IssueAuthorizationCode(
		r.Context(), acc.ID, clientID, redirectURI, scope, state, codeChallenge, time.Now().UTC(),
	)
	if err != nil {
		if errors.Is(err, oauth.ErrInvalidRedirectURI) || errors.Is(err, oauth.ErrInvalidRequest) {
			WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
			return
		}
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to issue authorization code")
		return
	}

	// Clear CSRF cookie after successful login.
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
