package httpapi

import (
	"crypto/subtle"
	"errors"
	"fmt"
	"html/template"
	"net/http"
	"net/url"
	"strings"
	"time"

	qbcrypto "github.com/pixelhaven/qrybase/cloud/internal/crypto"
	"github.com/pixelhaven/qrybase/cloud/internal/identity"
)

const oauthCSRFCookieName = "qb_oauth_csrf"

type oauthLoginPageData struct {
	Mode                string // "signin", "signup", "verify", "magic", "magic_sent", "otp", "otp_verify", "forgot", "reset"
	ClientID            string
	RedirectURI         string
	Scope               string
	State               string
	CodeChallenge       string
	CodeChallengeMethod string
	CSRFToken           string
	ScriptNonce         string
	Email               string
	DisplayName         string
	Error               string
	Notice              string
	ServerOrigin        string
	GoogleEnabled       bool
	GoogleStartURL      string
	MailEnabled         bool
	PasswordEnabled     bool
	MagicLinkEnabled    bool
	EmailLoginMode      string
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
    width: 100%; max-width: 424px; background: #222222; border: 1px solid #333333;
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
  .tabs { display: grid; grid-template-columns: repeat(auto-fit, minmax(0, 1fr)); gap: 4px; background: #191919; border: 1px solid #333333; border-radius: 8px; padding: 3px; margin-bottom: 18px; }
  .tab {
    text-align: center; text-decoration: none; font-size: 12px; font-weight: 500; padding: 7px 6px;
    border-radius: 6px; color: #9a9a9a; white-space: nowrap;
  }
  .tab.active { background: #2d2d2d; color: #f5f5f5; }
  h1 { margin: 0 0 6px; font-size: 20px; font-weight: 700; color: #f5f5f5; letter-spacing: -0.02em; }
  .sub { margin: 0 0 18px; font-size: 13px; color: #9a9a9a; line-height: 1.45; }
  .err {
    margin: 0 0 16px; padding: 10px 12px; border-radius: 8px; font-size: 12.5px; line-height: 1.4;
    background: rgba(229,72,77,0.12); border: 1px solid rgba(229,72,77,0.4); color: #f87171;
  }
  .notice {
    margin: 0 0 16px; padding: 10px 12px; border-radius: 8px; font-size: 12.5px; line-height: 1.4;
    background: rgba(34,197,94,0.12); border: 1px solid rgba(34,197,94,0.35); color: #86efac;
  }
  .hidden { display: none; }
  label { display: block; font-size: 12px; font-weight: 500; color: #b5b5b5; margin-bottom: 6px; }
  .label-row { display: flex; justify-content: space-between; align-items: center; margin-bottom: 6px; }
  .label-row label { margin-bottom: 0; }
  .link-muted { font-size: 12px; color: #9a9a9a; text-decoration: none; }
  .link-muted:hover { color: #e5e5e5; text-decoration: underline; }
  input[type=email], input[type=password], input[type=text] {
    width: 100%; height: 38px; padding: 0 12px; margin-bottom: 14px; border-radius: 8px;
    border: 1px solid #383838; background: #191919; color: #f5f5f5; font-size: 13.5px; outline: none;
  }
  input.otp-input {
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 20px; font-weight: 700;
    letter-spacing: 0.35em; text-align: center; height: 46px;
  }
  input:focus { border-color: #22c55e; }
  .btn {
    width: 100%; height: 40px; border: 0; border-radius: 8px; background: #22c55e; color: #052e16;
    font-size: 14px; font-weight: 600; cursor: pointer; margin-top: 4px;
  }
  .btn:hover { background: #16a34a; }
  .btn-secondary {
    width: 100%; height: 36px; border-radius: 8px; border: 1px solid #383838; background: #191919;
    color: #d4d4d4; font-size: 12.5px; font-weight: 600; cursor: pointer; margin-top: 8px;
  }
  .btn-secondary:hover { background: #2a2a2a; color: #f5f5f5; }
  .provider-stack { display: flex; flex-direction: column; gap: 8px; }
  .btn-provider {
    display: flex; align-items: center; justify-content: center; gap: 10px;
    width: 100%; height: 40px; border-radius: 8px; border: 1px solid #383838;
    background: #191919; color: #f5f5f5; font-size: 13.5px; font-weight: 600;
    text-decoration: none; cursor: pointer; transition: background 0.15s ease, border-color 0.15s ease;
  }
  .btn-provider:hover { background: #292929; border-color: #4a4a4a; }
  .btn-provider:disabled { opacity: 0.6; cursor: wait; }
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
      {{if .PasswordEnabled}}
      <a class="tab {{if eq .Mode "signin"}}active{{end}}" href="?mode=signin&amp;response_type=code&amp;client_id={{.ClientID}}&amp;redirect_uri={{.RedirectURI}}&amp;scope={{.Scope}}&amp;state={{.State}}&amp;code_challenge={{.CodeChallenge}}&amp;code_challenge_method={{.CodeChallengeMethod}}&amp;login_hint={{.Email}}">Password</a>
      {{end}}
      {{if .MagicLinkEnabled}}
      <a class="tab {{if or (eq .Mode "magic") (eq .Mode "magic_sent")}}active{{end}}" href="?mode=magic&amp;response_type=code&amp;client_id={{.ClientID}}&amp;redirect_uri={{.RedirectURI}}&amp;scope={{.Scope}}&amp;state={{.State}}&amp;code_challenge={{.CodeChallenge}}&amp;code_challenge_method={{.CodeChallengeMethod}}&amp;login_hint={{.Email}}">Magic Link</a>
      {{end}}
      {{if .MailEnabled}}
      <a class="tab {{if or (eq .Mode "otp") (eq .Mode "otp_verify")}}active{{end}}" href="?mode=otp&amp;response_type=code&amp;client_id={{.ClientID}}&amp;redirect_uri={{.RedirectURI}}&amp;scope={{.Scope}}&amp;state={{.State}}&amp;code_challenge={{.CodeChallenge}}&amp;code_challenge_method={{.CodeChallengeMethod}}&amp;login_hint={{.Email}}">Email Code</a>
      {{end}}
      {{if .PasswordEnabled}}
      <a class="tab {{if or (eq .Mode "signup") (eq .Mode "verify")}}active{{end}}" href="?mode=signup&amp;response_type=code&amp;client_id={{.ClientID}}&amp;redirect_uri={{.RedirectURI}}&amp;scope={{.Scope}}&amp;state={{.State}}&amp;code_challenge={{.CodeChallenge}}&amp;code_challenge_method={{.CodeChallengeMethod}}&amp;login_hint={{.Email}}">Create</a>
      {{end}}
    </div>

    {{if eq .Mode "signup"}}
      <h1>Create your account</h1>
      <p class="sub">Sync connections, manage devices, and share queries across macOS, Linux, and Windows.</p>
    {{else if eq .Mode "verify"}}
      <h1>Verify your email</h1>
      <p class="sub">Enter the 6-digit verification code sent to <code>{{.Email}}</code>.</p>
    {{else if eq .Mode "magic"}}
      <h1>Sign in with Magic Link</h1>
      <p class="sub">Enter your email and we'll send a one-click sign-in link. No password required.</p>
    {{else if eq .Mode "magic_sent"}}
      <h1>Check your inbox</h1>
      <p class="sub">If your email is permitted on this server, we sent a single-use magic link to <code>{{.Email}}</code>.</p>
    {{else if eq .Mode "otp"}}
      <h1>Sign in with email code</h1>
      <p class="sub">We'll email a one-time 6-digit sign-in code to your verified QryBase account.</p>
    {{else if eq .Mode "otp_verify"}}
      <h1>Enter your sign-in code</h1>
      <p class="sub">Check <code>{{.Email}}</code> for your 6-digit one-time code.</p>
    {{else if eq .Mode "forgot"}}
      <h1>Reset your password</h1>
      <p class="sub">Enter your account email and we'll send a 6-digit password reset code.</p>
    {{else if eq .Mode "reset"}}
      <h1>Choose a new password</h1>
      <p class="sub">Enter the 6-digit code sent to <code>{{.Email}}</code> and your new password.</p>
    {{else}}
      <h1>Sign in to QryBase</h1>
      <p class="sub">Continue to <code>{{.ClientID}}</code> via OAuth 2.0 PKCE.</p>
    {{end}}

    {{if .Notice}}<div class="notice">{{.Notice}}</div>{{end}}
    {{if .Error}}<div class="err">{{.Error}}</div>{{end}}
    <div id="passkey-err" class="err hidden"></div>

    {{if or (eq .Mode "signin") (eq .Mode "signup") (eq .Mode "magic")}}
    <div class="provider-stack">
      {{if .GoogleEnabled}}
      <a class="btn-provider" href="{{.GoogleStartURL}}">
        <svg width="17" height="17" viewBox="0 0 24 24" aria-hidden="true">
          <path fill="#4285F4" d="M23.49 12.27c0-.79-.07-1.54-.2-2.27H12v4.3h6.44a5.5 5.5 0 0 1-2.39 3.61v3h3.87c2.26-2.08 3.57-5.15 3.57-8.64z"/>
          <path fill="#34A853" d="M12 24c3.24 0 5.95-1.07 7.93-2.91l-3.87-3c-1.07.72-2.44 1.14-4.06 1.14-3.12 0-5.77-2.11-6.72-4.95H1.28v3.1A12 12 0 0 0 12 24z"/>
          <path fill="#FBBC05" d="M5.28 14.28A7.22 7.22 0 0 1 4.9 12c0-.79.14-1.56.38-2.28V6.62H1.28A12 12 0 0 0 0 12c0 1.94.46 3.77 1.28 5.38l4-3.1z"/>
          <path fill="#EA4335" d="M12 4.77c1.76 0 3.34.61 4.58 1.8l3.44-3.44C17.95 1.19 15.24 0 12 0A12 12 0 0 0 1.28 6.62l4 3.1C6.23 6.88 8.88 4.77 12 4.77z"/>
        </svg>
        <span>Continue with Google</span>
      </a>
      {{end}}
      <button type="button" id="btn-passkey-signin" class="btn-provider">
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="#22c55e" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <circle cx="7.5" cy="15.5" r="4.5"/><path d="m21 2-9.6 9.6"/><path d="m15.5 7.5 3 3L22 7l-3-3"/>
        </svg>
        <span>Sign in with Passkey</span>
      </button>
    </div>
    <div class="divider"><span>or continue with email</span></div>
    {{end}}

    {{if ne .Mode "magic_sent"}}
    <form method="POST" action="/oauth/authorize" autocomplete="on">
      <input type="hidden" name="mode" value="{{.Mode}}">
      <input type="hidden" name="client_id" value="{{.ClientID}}">
      <input type="hidden" name="redirect_uri" value="{{.RedirectURI}}">
      <input type="hidden" name="scope" value="{{.Scope}}">
      <input type="hidden" name="state" value="{{.State}}">
      <input type="hidden" name="code_challenge" value="{{.CodeChallenge}}">
      <input type="hidden" name="code_challenge_method" value="{{.CodeChallengeMethod}}">
      <input type="hidden" name="csrf_token" value="{{.CSRFToken}}">

      {{if or (eq .Mode "verify") (eq .Mode "otp_verify")}}
        <input type="hidden" name="email" value="{{.Email}}">
        <label for="otp_code">6-digit code</label>
        <input id="otp_code" name="otp_code" class="otp-input" type="text" inputmode="numeric" pattern="[0-9]{6}" maxlength="6" placeholder="000000" required autofocus autocomplete="one-time-code">
        <button class="btn" type="submit">{{if eq .Mode "verify"}}Verify &amp; Continue{{else}}Sign In with Code{{end}}</button>
      {{else if eq .Mode "magic"}}
        <label for="email">Email</label>
        <input id="email" name="email" type="email" required value="{{.Email}}" placeholder="you@company.com" autocomplete="email" autofocus>
        <button class="btn" type="submit">Send Magic Sign-In Link</button>
      {{else if eq .Mode "otp"}}
        <label for="email">Email</label>
        <input id="email" name="email" type="email" required value="{{.Email}}" placeholder="you@company.com" autocomplete="email" autofocus>
        <button class="btn" type="submit">Send Sign-In Code</button>
      {{else if eq .Mode "forgot"}}
        <label for="email">Account Email</label>
        <input id="email" name="email" type="email" required value="{{.Email}}" placeholder="you@company.com" autocomplete="email" autofocus>
        <button class="btn" type="submit">Send Reset Code</button>
      {{else if eq .Mode "reset"}}
        <input type="hidden" name="email" value="{{.Email}}">
        <label for="otp_code">6-digit reset code</label>
        <input id="otp_code" name="otp_code" class="otp-input" type="text" inputmode="numeric" pattern="[0-9]{6}" maxlength="6" placeholder="000000" required autofocus autocomplete="one-time-code">
        <label for="password">New Password (min 10 characters)</label>
        <input id="password" name="password" type="password" required minlength="10" maxlength="128" placeholder="••••••••••" autocomplete="new-password">
        <button class="btn" type="submit">Reset Password &amp; Sign In</button>
      {{else}}
        {{if eq .Mode "signup"}}
        <label for="display_name">Name (optional)</label>
        <input id="display_name" name="display_name" type="text" value="{{.DisplayName}}" placeholder="Your name" maxlength="120" autocomplete="name">
        {{end}}

        <label for="email">Email</label>
        <input id="email" name="email" type="email" required value="{{.Email}}" placeholder="you@company.com" autocomplete="email" autofocus>

        <div class="label-row">
          <label for="password">Password {{if eq .Mode "signup"}}(min 10 characters){{end}}</label>
          {{if and .MailEnabled (eq .Mode "signin")}}
            <a class="link-muted" href="?mode=forgot&amp;response_type=code&amp;client_id={{.ClientID}}&amp;redirect_uri={{.RedirectURI}}&amp;scope={{.Scope}}&amp;state={{.State}}&amp;code_challenge={{.CodeChallenge}}&amp;code_challenge_method={{.CodeChallengeMethod}}&amp;login_hint={{.Email}}">Forgot password?</a>
          {{end}}
        </div>
        <input id="password" name="password" type="password" required minlength="10" maxlength="128" placeholder="••••••••••" autocomplete="{{if eq .Mode "signup"}}new-password{{else}}current-password{{end}}">

        <button class="btn" type="submit">{{if eq .Mode "signup"}}Create Account &amp; Continue{{else}}Sign In{{end}}</button>
      {{end}}
    </form>
    {{end}}

    {{if or (eq .Mode "verify") (eq .Mode "otp_verify") (eq .Mode "magic_sent")}}
    <form method="POST" action="/oauth/authorize">
      <input type="hidden" name="mode" value="{{if eq .Mode "magic_sent"}}magic{{else}}{{.Mode}}{{end}}">
      <input type="hidden" name="action" value="resend">
      <input type="hidden" name="email" value="{{.Email}}">
      <input type="hidden" name="client_id" value="{{.ClientID}}">
      <input type="hidden" name="redirect_uri" value="{{.RedirectURI}}">
      <input type="hidden" name="scope" value="{{.Scope}}">
      <input type="hidden" name="state" value="{{.State}}">
      <input type="hidden" name="code_challenge" value="{{.CodeChallenge}}">
      <input type="hidden" name="code_challenge_method" value="{{.CodeChallengeMethod}}">
      <input type="hidden" name="csrf_token" value="{{.CSRFToken}}">
      <button class="btn-secondary" type="submit">{{if eq .Mode "magic_sent"}}Send Another Magic Link{{else}}Resend Code{{end}}</button>
    </form>
    {{end}}

    <div class="foot">
      Protected by Argon2id, WebAuthn Passkeys, TOTP MFA &amp; OAuth 2.0 PKCE<br>
      Server: <code>{{.ServerOrigin}}</code>
    </div>
  </div>
  <script nonce="{{.ScriptNonce}}">
  (function() {
    const btn = document.getElementById('btn-passkey-signin');
    if (!btn) return;
    const errBox = document.getElementById('passkey-err');
    const showErr = (msg) => {
      if (!errBox) return;
      errBox.textContent = msg;
      errBox.classList.remove('hidden');
    };
    const b64uToBuf = (b64u) => {
      const pad = '='.repeat((4 - (b64u.length % 4)) % 4);
      const bin = atob((b64u + pad).replace(/-/g, '+').replace(/_/g, '/'));
      const arr = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) arr[i] = bin.charCodeAt(i);
      return arr.buffer;
    };
    const bufToB64u = (buf) => {
      const bytes = new Uint8Array(buf);
      let bin = '';
      for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
      return btoa(bin).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
    };
    btn.addEventListener('click', async () => {
      if (!window.PublicKeyCredential || !navigator.credentials) {
        showErr('Passkeys are not supported by this browser.');
        return;
      }
      errBox.classList.add('hidden');
      btn.disabled = true;
      try {
        const emailEl = document.getElementById('email');
        const beginRes = await fetch('/oauth/passkey/begin', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({
            client_id: {{.ClientID}},
            redirect_uri: {{.RedirectURI}},
            scope: {{.Scope}},
            state: {{.State}},
            code_challenge: {{.CodeChallenge}},
            code_challenge_method: {{.CodeChallengeMethod}},
            email: emailEl ? emailEl.value.trim() : ''
          })
        });
        const beginData = await beginRes.json();
        if (!beginRes.ok) throw new Error(beginData.detail || 'Could not start passkey sign-in.');
        const pk = beginData.publicKey;
        pk.challenge = b64uToBuf(pk.challenge);
        if (Array.isArray(pk.allowCredentials)) {
          pk.allowCredentials = pk.allowCredentials.map((c) => ({ ...c, id: b64uToBuf(c.id) }));
        }
        const cred = await navigator.credentials.get({ publicKey: pk });
        if (!cred) throw new Error('Passkey sign-in was cancelled.');
        const finRes = await fetch('/oauth/passkey/finish', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({
            challenge_id: beginData.challenge_id,
            id: cred.id,
            rawId: bufToB64u(cred.rawId),
            response: {
              clientDataJSON: bufToB64u(cred.response.clientDataJSON),
              authenticatorData: bufToB64u(cred.response.authenticatorData),
              signature: bufToB64u(cred.response.signature),
              userHandle: cred.response.userHandle ? bufToB64u(cred.response.userHandle) : ''
            }
          })
        });
        const finData = await finRes.json();
        if (!finRes.ok) throw new Error(finData.detail || 'Passkey sign-in failed.');
        window.location.assign(finData.redirect_url);
      } catch (e) {
        if (e && e.name === 'NotAllowedError') {
          showErr('Passkey prompt was cancelled or timed out.');
        } else {
          showErr((e && e.message) ? e.message : 'Passkey sign-in failed.');
        }
      } finally {
        btn.disabled = false;
      }
    });
  })();
  </script>
</body>
</html>`))

func (s *Server) effectiveEmailLoginCapabilities(r *http.Request) (mailEnabled, passwordEnabled, magicEnabled bool, mode string) {
	mailEnabled = s.mailer != nil && s.mailer.Enabled()
	mode = "password"
	if s.identity != nil {
		if settings, err := s.identity.GetAccessSettings(r.Context()); err == nil && settings.EffectiveEmailLoginMode != "" {
			mode = settings.EffectiveEmailLoginMode
		}
	}
	if !mailEnabled && mode != "password" {
		mode = "password"
	}
	passwordEnabled = mode == "password" || mode == "both"
	magicEnabled = mailEnabled && (mode == "magic_link" || mode == "both")
	return mailEnabled, passwordEnabled, magicEnabled, mode
}

func (s *Server) renderOAuthLoginPage(w http.ResponseWriter, r *http.Request, data oauthLoginPageData, statusCode int) {
	mailEnabled, passwordEnabled, magicEnabled, loginMode := s.effectiveEmailLoginCapabilities(r)
	data.MailEnabled = mailEnabled
	data.PasswordEnabled = passwordEnabled
	data.MagicLinkEnabled = magicEnabled
	data.EmailLoginMode = loginMode

	switch data.Mode {
	case "signin", "signup", "verify", "magic", "magic_sent", "otp", "otp_verify", "forgot", "reset":
	default:
		if !passwordEnabled && magicEnabled {
			data.Mode = "magic"
		} else {
			data.Mode = "signin"
		}
	}
	if !passwordEnabled && magicEnabled && (data.Mode == "signin" || data.Mode == "signup" || data.Mode == "forgot" || data.Mode == "reset") {
		data.Mode = "magic"
	}
	if !magicEnabled && (data.Mode == "magic" || data.Mode == "magic_sent") {
		data.Mode = "signin"
	}

	csrf := data.CSRFToken
	if csrf == "" {
		if tok, err := qbcrypto.RandomTokenBase64URL(32); err == nil {
			csrf = tok
		}
	}
	nonce, _ := qbcrypto.RandomTokenBase64URL(18)
	data.CSRFToken = csrf
	data.ScriptNonce = nonce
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
	w.Header().Set("Content-Security-Policy", fmt.Sprintf("default-src 'none'; style-src 'unsafe-inline'; script-src 'nonce-%s'; connect-src 'self'; form-action 'self'; frame-ancestors 'none'", nonce))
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
	action := strings.TrimSpace(r.PostForm.Get("action"))
	clientID := strings.TrimSpace(r.PostForm.Get("client_id"))
	redirectURI := strings.TrimSpace(r.PostForm.Get("redirect_uri"))
	scope := strings.TrimSpace(r.PostForm.Get("scope"))
	state := strings.TrimSpace(r.PostForm.Get("state"))
	codeChallenge := strings.TrimSpace(r.PostForm.Get("code_challenge"))
	method := strings.TrimSpace(r.PostForm.Get("code_challenge_method"))
	email := strings.TrimSpace(r.PostForm.Get("email"))
	displayName := strings.TrimSpace(r.PostForm.Get("display_name"))
	password := r.PostForm.Get("password")
	otpCode := strings.TrimSpace(r.PostForm.Get("otp_code"))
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
	mailEnabled, passwordEnabled, magicEnabled, _ := s.effectiveEmailLoginCapabilities(r)
	flow := oauthFlowParams{
		ClientID:      clientID,
		RedirectURI:   redirectURI,
		Scope:         scope,
		State:         state,
		CodeChallenge: codeChallenge,
	}
	var acc identity.Account

	switch mode {
	case "magic":
		if !magicEnabled {
			pageData.Mode = "signin"
			pageData.Error = "Magic link login is not enabled or outbound email is not configured on this server."
			s.renderOAuthLoginPage(w, r, pageData, http.StatusBadRequest)
			return
		}
		waitSec, mErr := s.createAndSendMagicLink(r.Context(), email, flow)
		if mErr != nil {
			switch {
			case errors.Is(mErr, identity.ErrDomainNotAllowed):
				pageData.Error = mErr.Error()
				s.renderOAuthLoginPage(w, r, pageData, http.StatusForbidden)
			case errors.Is(mErr, identity.ErrAccountLocked):
				pageData.Error = "This account has been locked. Contact your server administrator."
				s.renderOAuthLoginPage(w, r, pageData, http.StatusForbidden)
			case errors.Is(mErr, identity.ErrOTPCooldown):
				pageData.Mode = "magic_sent"
				pageData.Notice = fmt.Sprintf("A magic link was just sent. Please wait %d seconds before requesting another.", waitSec)
				s.renderOAuthLoginPage(w, r, pageData, http.StatusOK)
			default:
				s.logger.Warn("send_magic_link_failed", "error", mErr.Error())
				pageData.Error = "Could not deliver the magic link right now. Please try again shortly."
				s.renderOAuthLoginPage(w, r, pageData, http.StatusBadGateway)
			}
			return
		}
		pageData.Mode = "magic_sent"
		pageData.Notice = "Magic sign-in link sent from " + s.mailer.FromAddress() + ". Open it within 15 minutes."
		s.renderOAuthLoginPage(w, r, pageData, http.StatusOK)
		return

	case "verify":
		if action == "resend" {
			s.handleResendFlowOTP(w, r, pageData, identity.OTPPurposeVerifyEmail)
			return
		}
		acc, err = s.identity.VerifyEmailOTP(r.Context(), email, identity.OTPPurposeVerifyEmail, otpCode, ip)
		if err != nil {
			pageData.Error = "Invalid or expired verification code. Please check your inbox and try again."
			s.renderOAuthLoginPage(w, r, pageData, http.StatusUnauthorized)
			return
		}

	case "otp":
		if !mailEnabled {
			pageData.Mode = "signin"
			pageData.Error = "Email OTP sign-in is not configured on this server."
			s.renderOAuthLoginPage(w, r, pageData, http.StatusBadRequest)
			return
		}
		targetAcc, lookupErr := s.identity.GetByEmail(r.Context(), email)
		if lookupErr == nil && targetAcc.LockedAt == nil && s.identity.CheckEmailDomainAllowed(r.Context(), targetAcc.Email) == nil {
			code, waitSec, otpErr := s.identity.CreateEmailOTP(r.Context(), &targetAcc.ID, targetAcc.Email, identity.OTPPurposeLogin, 10*time.Minute, 60*time.Second)
			if errors.Is(otpErr, identity.ErrOTPCooldown) {
				pageData.Mode = "otp_verify"
				pageData.Notice = fmt.Sprintf("A sign-in code was recently sent. Please wait %d seconds before requesting another.", waitSec)
				s.renderOAuthLoginPage(w, r, pageData, http.StatusOK)
				return
			}
			if otpErr == nil {
				if sendErr := s.mailer.SendLoginOTP(r.Context(), targetAcc.Email, targetAcc.DisplayName, code, 10*time.Minute); sendErr != nil {
					s.logger.Warn("send_login_otp_failed", "error", sendErr.Error())
				}
			}
		}
		pageData.Mode = "otp_verify"
		pageData.Notice = "If an account exists for that email, a 6-digit sign-in code has been sent."
		s.renderOAuthLoginPage(w, r, pageData, http.StatusOK)
		return

	case "otp_verify":
		if action == "resend" {
			s.handleResendFlowOTP(w, r, pageData, identity.OTPPurposeLogin)
			return
		}
		acc, err = s.identity.VerifyEmailOTP(r.Context(), email, identity.OTPPurposeLogin, otpCode, ip)
		if err != nil {
			pageData.Error = "Invalid or expired sign-in code."
			s.renderOAuthLoginPage(w, r, pageData, http.StatusUnauthorized)
			return
		}

	case "forgot":
		if !mailEnabled || !passwordEnabled {
			pageData.Mode = "magic"
			pageData.Error = "Password reset is not available on this server."
			s.renderOAuthLoginPage(w, r, pageData, http.StatusBadRequest)
			return
		}
		targetAcc, lookupErr := s.identity.GetByEmail(r.Context(), email)
		if lookupErr == nil && targetAcc.LockedAt == nil {
			code, _, otpErr := s.identity.CreateEmailOTP(r.Context(), &targetAcc.ID, targetAcc.Email, identity.OTPPurposePasswordReset, 15*time.Minute, 60*time.Second)
			if otpErr == nil {
				if sendErr := s.mailer.SendPasswordResetOTP(r.Context(), targetAcc.Email, targetAcc.DisplayName, code, 15*time.Minute); sendErr != nil {
					s.logger.Warn("send_password_reset_otp_failed", "error", sendErr.Error())
				}
			}
		}
		pageData.Mode = "reset"
		pageData.Notice = "If an account exists for that email, a 6-digit password reset code has been sent."
		s.renderOAuthLoginPage(w, r, pageData, http.StatusOK)
		return

	case "reset":
		if !passwordEnabled {
			pageData.Mode = "magic"
			pageData.Error = "Password login is disabled on this server."
			s.renderOAuthLoginPage(w, r, pageData, http.StatusForbidden)
			return
		}
		acc, err = s.identity.ResetPasswordWithOTP(r.Context(), email, otpCode, password, ip)
		if err != nil {
			if errors.Is(err, identity.ErrInvalidInput) {
				pageData.Error = err.Error()
			} else {
				pageData.Error = "Invalid or expired reset code."
			}
			s.renderOAuthLoginPage(w, r, pageData, http.StatusBadRequest)
			return
		}

	case "signup":
		if !passwordEnabled {
			pageData.Mode = "magic"
			pageData.Error = "Password sign-up is disabled on this server. Sign in with Magic Link instead."
			s.renderOAuthLoginPage(w, r, pageData, http.StatusForbidden)
			return
		}
		if mailEnabled {
			acc, err = s.identity.RegisterWithPasswordUnverified(r.Context(), email, displayName, password, ip)
		} else {
			acc, err = s.identity.RegisterWithPassword(r.Context(), email, displayName, password, ip)
		}
		if err != nil {
			switch {
			case errors.Is(err, identity.ErrDomainNotAllowed):
				pageData.Error = err.Error()
			case errors.Is(err, identity.ErrAccountExists):
				pageData.Error = "An account with this email already exists. Switch to Password sign-in."
			case errors.Is(err, identity.ErrInvalidInput):
				pageData.Error = err.Error()
			default:
				pageData.Error = "Could not create account right now. Please try again."
			}
			s.renderOAuthLoginPage(w, r, pageData, http.StatusBadRequest)
			return
		}
		if mailEnabled {
			code, _, otpErr := s.identity.CreateEmailOTP(r.Context(), &acc.ID, acc.Email, identity.OTPPurposeVerifyEmail, 15*time.Minute, 60*time.Second)
			if otpErr != nil {
				pageData.Error = "Account created, but could not generate verification code. Try signing in to resend."
				s.renderOAuthLoginPage(w, r, pageData, http.StatusInternalServerError)
				return
			}
			if sendErr := s.mailer.SendVerificationOTP(r.Context(), acc.Email, acc.DisplayName, code, 15*time.Minute); sendErr != nil {
				s.logger.Warn("send_signup_verification_failed", "error", sendErr.Error())
				pageData.Mode = "verify"
				pageData.Email = acc.Email
				pageData.Error = "We couldn't deliver the verification email right now. Click Resend Code to try again."
				s.renderOAuthLoginPage(w, r, pageData, http.StatusBadGateway)
				return
			}
			pageData.Mode = "verify"
			pageData.Email = acc.Email
			pageData.Notice = "Verification code sent from " + s.mailer.FromAddress() + "."
			s.renderOAuthLoginPage(w, r, pageData, http.StatusOK)
			return
		}

	default:
		if !passwordEnabled {
			pageData.Mode = "magic"
			pageData.Error = "Password sign-in is disabled on this server. Sign in with Magic Link or Passkey."
			s.renderOAuthLoginPage(w, r, pageData, http.StatusForbidden)
			return
		}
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
		if mailEnabled && acc.EmailVerifiedAt == nil {
			code, waitSec, otpErr := s.identity.CreateEmailOTP(r.Context(), &acc.ID, acc.Email, identity.OTPPurposeVerifyEmail, 15*time.Minute, 60*time.Second)
			pageData.Mode = "verify"
			pageData.Email = acc.Email
			if errors.Is(otpErr, identity.ErrOTPCooldown) {
				pageData.Notice = fmt.Sprintf("Please verify your email with the code recently sent (or wait %ds to resend).", waitSec)
			} else if otpErr == nil {
				if sendErr := s.mailer.SendVerificationOTP(r.Context(), acc.Email, acc.DisplayName, code, 15*time.Minute); sendErr != nil {
					s.logger.Warn("send_signin_verification_failed", "error", sendErr.Error())
					pageData.Error = "Could not deliver verification email right now. Click Resend Code."
				} else {
					pageData.Notice = "We sent a fresh 6-digit verification code to your email."
				}
			}
			s.renderOAuthLoginPage(w, r, pageData, http.StatusOK)
			return
		}
	}

	s.completeOAuthLoginOrMFA(w, r, acc, flow, false)
}

func (s *Server) handleResendFlowOTP(w http.ResponseWriter, r *http.Request, pageData oauthLoginPageData, purpose string) {
	if s.mailer == nil || !s.mailer.Enabled() {
		pageData.Error = "Outbound email is not configured on this server."
		s.renderOAuthLoginPage(w, r, pageData, http.StatusServiceUnavailable)
		return
	}
	targetAcc, err := s.identity.GetByEmail(r.Context(), pageData.Email)
	if err != nil || targetAcc.LockedAt != nil {
		pageData.Notice = "If that account exists, a fresh code has been sent."
		s.renderOAuthLoginPage(w, r, pageData, http.StatusOK)
		return
	}
	ttl := 15 * time.Minute
	if purpose == identity.OTPPurposeLogin {
		ttl = 10 * time.Minute
	}
	code, waitSec, otpErr := s.identity.CreateEmailOTP(r.Context(), &targetAcc.ID, targetAcc.Email, purpose, ttl, 60*time.Second)
	if errors.Is(otpErr, identity.ErrOTPCooldown) {
		pageData.Error = fmt.Sprintf("Please wait %d seconds before requesting another code.", waitSec)
		s.renderOAuthLoginPage(w, r, pageData, http.StatusTooManyRequests)
		return
	}
	if otpErr != nil {
		pageData.Error = "Could not generate a new code right now. Please try again."
		s.renderOAuthLoginPage(w, r, pageData, http.StatusInternalServerError)
		return
	}
	var sendErr error
	if purpose == identity.OTPPurposeLogin {
		sendErr = s.mailer.SendLoginOTP(r.Context(), targetAcc.Email, targetAcc.DisplayName, code, ttl)
	} else {
		sendErr = s.mailer.SendVerificationOTP(r.Context(), targetAcc.Email, targetAcc.DisplayName, code, ttl)
	}
	if sendErr != nil {
		s.logger.Warn("resend_flow_otp_failed", "purpose", purpose, "error", sendErr.Error())
		pageData.Error = "Could not deliver email right now. Please try again shortly."
		s.renderOAuthLoginPage(w, r, pageData, http.StatusBadGateway)
		return
	}
	pageData.Notice = "A fresh 6-digit code has been sent to " + targetAcc.Email + "."
	s.renderOAuthLoginPage(w, r, pageData, http.StatusOK)
}
