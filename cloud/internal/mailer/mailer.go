// Package mailer sends transactional verification, OTP, password-reset, and invitation
// emails over HTTPS via the Gmail API (compatible with Google Workspace aliases on cloud
// hosts that block outbound SMTP) or standard SMTP for self-hosted deployments.
package mailer

import (
	"bytes"
	"context"
	"crypto/tls"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"html"
	"io"
	"mime"
	"net"
	"net/http"
	"net/mail"
	"net/smtp"
	"net/url"
	"strings"
	"sync"
	"time"
)

// Default Gmail OAuth2 token and messages.send endpoints.
const (
	DefaultGmailTokenURL = "https://oauth2.googleapis.com/token"
	DefaultGmailSendURL  = "https://gmail.googleapis.com/gmail/v1/users/me/messages/send"
)

// Config configures the transactional mailer.
type Config struct {
	Driver      string // "gmail-api", "smtp", or "disabled"
	FromAddress string
	FromName    string
	BrandName   string
	PortalURL   string

	// Gmail API over HTTPS (Google Workspace / PixelHaven mail).
	GmailClientID     string
	GmailClientSecret string
	GmailRefreshToken string
	GmailTokenURL     string
	GmailSendURL      string

	// Standard SMTP relay (optional for self-hosted deployments).
	SMTPHost     string
	SMTPPort     int
	SMTPUsername string
	SMTPPassword string
	SMTPTLS      bool

	HTTPClient *http.Client
}

// Message represents an outbound transactional email.
type Message struct {
	To       string
	Subject  string
	TextBody string
	HTMLBody string
	ReplyTo  string
}

// Service delivers transactional emails using the configured driver.
type Service struct {
	cfg        Config
	httpClient *http.Client

	mu          sync.Mutex
	cachedToken string
	tokenExpiry time.Time
}

// New constructs a transactional mailer Service.
func New(cfg Config) *Service {
	if strings.TrimSpace(cfg.GmailTokenURL) == "" {
		cfg.GmailTokenURL = DefaultGmailTokenURL
	}
	if strings.TrimSpace(cfg.GmailSendURL) == "" {
		cfg.GmailSendURL = DefaultGmailSendURL
	}
	if strings.TrimSpace(cfg.BrandName) == "" {
		cfg.BrandName = "QryBase"
	}
	if strings.TrimSpace(cfg.FromName) == "" {
		cfg.FromName = cfg.BrandName
	}
	if cfg.SMTPPort <= 0 {
		cfg.SMTPPort = 587
	}
	client := cfg.HTTPClient
	if client == nil {
		client = &http.Client{Timeout: 20 * time.Second}
	}
	return &Service{
		cfg:        cfg,
		httpClient: client,
	}
}

// Enabled reports whether a real outbound mail transport is configured.
func (s *Service) Enabled() bool {
	if s == nil {
		return false
	}
	switch strings.ToLower(strings.TrimSpace(s.cfg.Driver)) {
	case "gmail-api":
		return s.cfg.FromAddress != "" &&
			s.cfg.GmailClientID != "" &&
			s.cfg.GmailClientSecret != "" &&
			s.cfg.GmailRefreshToken != ""
	case "smtp":
		return s.cfg.FromAddress != "" && s.cfg.SMTPHost != ""
	default:
		return false
	}
}

// FromAddress returns the configured sender email address.
func (s *Service) FromAddress() string {
	if s == nil {
		return ""
	}
	return s.cfg.FromAddress
}

// Driver returns the active mail driver name.
func (s *Service) Driver() string {
	if s == nil || !s.Enabled() {
		return "disabled"
	}
	return strings.ToLower(strings.TrimSpace(s.cfg.Driver))
}

// Send delivers msg over the configured transport. Never logs credentials or secrets.
func (s *Service) Send(ctx context.Context, msg Message) error {
	if !s.Enabled() {
		return errors.New("outbound mail transport is disabled")
	}
	toAddr, err := sanitizeAddress(msg.To)
	if err != nil {
		return fmt.Errorf("invalid recipient address: %w", err)
	}
	fromAddr, err := sanitizeAddress(s.cfg.FromAddress)
	if err != nil {
		return fmt.Errorf("invalid sender address: %w", err)
	}
	if err := rejectCRLF(msg.Subject); err != nil {
		return fmt.Errorf("invalid email subject: %w", err)
	}
	if err := rejectCRLF(s.cfg.FromName); err != nil {
		return fmt.Errorf("invalid sender name: %w", err)
	}
	replyTo := ""
	if strings.TrimSpace(msg.ReplyTo) != "" {
		replyTo, err = sanitizeAddress(msg.ReplyTo)
		if err != nil {
			return fmt.Errorf("invalid reply-to address: %w", err)
		}
	}

	rawMIME := buildMultipartMIME(fromAddr, s.cfg.FromName, toAddr, replyTo, msg.Subject, msg.TextBody, msg.HTMLBody)

	switch strings.ToLower(strings.TrimSpace(s.cfg.Driver)) {
	case "gmail-api":
		return s.sendViaGmailAPI(ctx, rawMIME)
	case "smtp":
		return s.sendViaSMTP(ctx, fromAddr, toAddr, rawMIME)
	default:
		return errors.New("unsupported mail driver")
	}
}

func (s *Service) sendViaGmailAPI(ctx context.Context, rawMIME []byte) error {
	encoded := base64.RawURLEncoding.EncodeToString(rawMIME)
	payload, err := json.Marshal(map[string]string{"raw": encoded})
	if err != nil {
		return err
	}

	token, err := s.gmailAccessToken(ctx, false)
	if err != nil {
		return err
	}

	status, reason, err := s.postGmailMessage(ctx, token, payload)
	if err != nil {
		return err
	}
	if status == http.StatusUnauthorized {
		// Access token expired or revoked early: force-refresh once.
		token, err = s.gmailAccessToken(ctx, true)
		if err != nil {
			return err
		}
		status, reason, err = s.postGmailMessage(ctx, token, payload)
		if err != nil {
			return err
		}
	}
	if status < 200 || status >= 300 {
		return fmt.Errorf("gmail api send failed: HTTP %d %s", status, reason)
	}
	return nil
}

func (s *Service) postGmailMessage(ctx context.Context, accessToken string, payload []byte) (int, string, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, s.cfg.GmailSendURL, bytes.NewReader(payload))
	if err != nil {
		return 0, "", err
	}
	req.Header.Set("Authorization", "Bearer "+accessToken)
	req.Header.Set("Content-Type", "application/json")

	resp, err := s.httpClient.Do(req) //nolint:gosec // configured Gmail API endpoint validated in config
	if err != nil {
		return 0, "", fmt.Errorf("gmail api unreachable: %w", err)
	}
	defer func() { _ = resp.Body.Close() }()
	body, _ := io.ReadAll(io.LimitReader(resp.Body, 8192))
	if resp.StatusCode >= 200 && resp.StatusCode < 300 {
		return resp.StatusCode, "", nil
	}
	return resp.StatusCode, sanitizeGoogleErrorCode(body), nil
}

func (s *Service) gmailAccessToken(ctx context.Context, forceRefresh bool) (string, error) {
	s.mu.Lock()
	if !forceRefresh && s.cachedToken != "" && time.Now().Before(s.tokenExpiry) {
		tok := s.cachedToken
		s.mu.Unlock()
		return tok, nil
	}
	s.mu.Unlock()

	form := url.Values{}
	form.Set("client_id", s.cfg.GmailClientID)
	form.Set("client_secret", s.cfg.GmailClientSecret)
	form.Set("refresh_token", s.cfg.GmailRefreshToken)
	form.Set("grant_type", "refresh_token")

	req, err := http.NewRequestWithContext(ctx, http.MethodPost, s.cfg.GmailTokenURL, strings.NewReader(form.Encode()))
	if err != nil {
		return "", err
	}
	req.Header.Set("Content-Type", "application/x-www-form-urlencoded")

	resp, err := s.httpClient.Do(req) //nolint:gosec // configured Google OAuth2 token URL validated in config
	if err != nil {
		return "", fmt.Errorf("gmail token endpoint unreachable: %w", err)
	}
	defer func() { _ = resp.Body.Close() }()
	body, _ := io.ReadAll(io.LimitReader(resp.Body, 8192))
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return "", fmt.Errorf("gmail token refresh failed: HTTP %d %s", resp.StatusCode, sanitizeGoogleErrorCode(body))
	}

	var parsed struct {
		AccessToken string `json:"access_token"`
		ExpiresIn   int    `json:"expires_in"`
	}
	if err := json.Unmarshal(body, &parsed); err != nil || strings.TrimSpace(parsed.AccessToken) == "" {
		return "", errors.New("gmail token response missing access_token")
	}

	ttlSec := parsed.ExpiresIn - 120
	if ttlSec < 60 {
		ttlSec = 60
	}

	s.mu.Lock()
	s.cachedToken = parsed.AccessToken
	s.tokenExpiry = time.Now().Add(time.Duration(ttlSec) * time.Second)
	s.mu.Unlock()

	return parsed.AccessToken, nil
}

func (s *Service) sendViaSMTP(ctx context.Context, fromAddr, toAddr string, rawMIME []byte) error {
	addr := net.JoinHostPort(s.cfg.SMTPHost, fmt.Sprintf("%d", s.cfg.SMTPPort))
	dialer := &net.Dialer{Timeout: 15 * time.Second}

	var conn net.Conn
	var err error
	if s.cfg.SMTPTLS && s.cfg.SMTPPort == 465 {
		tlsDialer := &tls.Dialer{
			NetDialer: dialer,
			Config:    &tls.Config{ServerName: s.cfg.SMTPHost, MinVersion: tls.VersionTLS12},
		}
		conn, err = tlsDialer.DialContext(ctx, "tcp", addr)
	} else {
		conn, err = dialer.DialContext(ctx, "tcp", addr)
	}
	if err != nil {
		return fmt.Errorf("smtp connect failed: %w", err)
	}
	c, err := smtp.NewClient(conn, s.cfg.SMTPHost)
	if err != nil {
		_ = conn.Close()
		return fmt.Errorf("smtp handshake failed: %w", err)
	}
	defer func() { _ = c.Close() }()

	if s.cfg.SMTPTLS && s.cfg.SMTPPort != 465 {
		if ok, _ := c.Extension("STARTTLS"); ok {
			if err := c.StartTLS(&tls.Config{ServerName: s.cfg.SMTPHost, MinVersion: tls.VersionTLS12}); err != nil {
				return fmt.Errorf("smtp starttls failed: %w", err)
			}
		}
	}
	if s.cfg.SMTPUsername != "" {
		auth := smtp.PlainAuth("", s.cfg.SMTPUsername, s.cfg.SMTPPassword, s.cfg.SMTPHost)
		if err := c.Auth(auth); err != nil {
			return fmt.Errorf("smtp auth failed: %w", err)
		}
	}
	if err := c.Mail(fromAddr); err != nil {
		return fmt.Errorf("smtp MAIL FROM failed: %w", err)
	}
	if err := c.Rcpt(toAddr); err != nil {
		return fmt.Errorf("smtp RCPT TO failed: %w", err)
	}
	wc, err := c.Data()
	if err != nil {
		return fmt.Errorf("smtp DATA failed: %w", err)
	}
	if _, err := wc.Write(rawMIME); err != nil {
		_ = wc.Close()
		return fmt.Errorf("smtp write failed: %w", err)
	}
	if err := wc.Close(); err != nil {
		return fmt.Errorf("smtp finalize failed: %w", err)
	}
	return c.Quit()
}

// SendVerificationOTP sends a 6-digit email verification code.
func (s *Service) SendVerificationOTP(ctx context.Context, toEmail, displayName, code string, ttl time.Duration) error {
	mins := int(ttl.Minutes())
	if mins < 1 {
		mins = 15
	}
	name := strings.TrimSpace(displayName)
	if name == "" {
		name = "there"
	}
	subject := fmt.Sprintf("Verify your %s email — %s", s.cfg.BrandName, code)
	text := fmt.Sprintf(
		"Hi %s,\n\nYour %s verification code is:\n\n  %s\n\nThis code expires in %d minutes. If you did not create a %s account, you can safely ignore this email.\n\n— %s by Pixel Haven\n%s\n",
		name, s.cfg.BrandName, code, mins, s.cfg.BrandName, s.cfg.BrandName, s.cfg.PortalURL,
	)
	htmlBody := renderBrandedEmail(
		s.cfg.BrandName,
		"Verify your email address",
		fmt.Sprintf("Hi %s, enter the 6-digit code below to verify your email address and finish setting up your %s account.", name, s.cfg.BrandName),
		code,
		fmt.Sprintf("Expires in %d minutes. Never share this code with anyone.", mins),
		"", "", s.cfg.PortalURL,
	)
	return s.Send(ctx, Message{To: toEmail, Subject: subject, TextBody: text, HTMLBody: htmlBody})
}

// SendLoginOTP sends a 6-digit one-time sign-in code.
func (s *Service) SendLoginOTP(ctx context.Context, toEmail, displayName, code string, ttl time.Duration) error {
	mins := int(ttl.Minutes())
	if mins < 1 {
		mins = 10
	}
	name := strings.TrimSpace(displayName)
	if name == "" {
		name = "there"
	}
	subject := fmt.Sprintf("Your %s sign-in code — %s", s.cfg.BrandName, code)
	text := fmt.Sprintf(
		"Hi %s,\n\nUse this one-time code to sign in to %s:\n\n  %s\n\nThis code expires in %d minutes. If you did not request a sign-in code, you can ignore this email.\n\n— %s by Pixel Haven\n%s\n",
		name, s.cfg.BrandName, code, mins, s.cfg.BrandName, s.cfg.PortalURL,
	)
	htmlBody := renderBrandedEmail(
		s.cfg.BrandName,
		"Your one-time sign-in code",
		fmt.Sprintf("Hi %s, enter the 6-digit code below to sign in to your %s account.", name, s.cfg.BrandName),
		code,
		fmt.Sprintf("Expires in %d minutes. If you didn't request this, you can safely ignore this message.", mins),
		"", "", s.cfg.PortalURL,
	)
	return s.Send(ctx, Message{To: toEmail, Subject: subject, TextBody: text, HTMLBody: htmlBody})
}

// SendPasswordResetOTP sends a 6-digit password reset verification code.
func (s *Service) SendPasswordResetOTP(ctx context.Context, toEmail, displayName, code string, ttl time.Duration) error {
	mins := int(ttl.Minutes())
	if mins < 1 {
		mins = 15
	}
	name := strings.TrimSpace(displayName)
	if name == "" {
		name = "there"
	}
	subject := fmt.Sprintf("Reset your %s password — %s", s.cfg.BrandName, code)
	text := fmt.Sprintf(
		"Hi %s,\n\nUse this verification code to reset your %s password:\n\n  %s\n\nThis code expires in %d minutes. If you did not request a password reset, you can safely ignore this email.\n\n— %s by Pixel Haven\n%s\n",
		name, s.cfg.BrandName, code, mins, s.cfg.BrandName, s.cfg.PortalURL,
	)
	htmlBody := renderBrandedEmail(
		s.cfg.BrandName,
		"Reset your password",
		fmt.Sprintf("Hi %s, enter the 6-digit verification code below to choose a new %s password.", name, s.cfg.BrandName),
		code,
		fmt.Sprintf("Expires in %d minutes. Your existing password remains unchanged until you complete the reset.", mins),
		"", "", s.cfg.PortalURL,
	)
	return s.Send(ctx, Message{To: toEmail, Subject: subject, TextBody: text, HTMLBody: htmlBody})
}

// SendMagicLink sends a single-use passwordless sign-in link email.
func (s *Service) SendMagicLink(ctx context.Context, toEmail, displayName, magicURL string, ttl time.Duration) error {
	mins := int(ttl.Minutes())
	if mins < 1 {
		mins = 15
	}
	name := strings.TrimSpace(displayName)
	if name == "" {
		name = "there"
	}
	subject := fmt.Sprintf("Sign in to %s", s.cfg.BrandName)
	text := fmt.Sprintf(
		"Hi %s,\n\nUse this single-use sign-in link to access your %s account:\n\n%s\n\nThis link expires in %d minutes and can only be used once. If you did not request this sign-in link, you can safely ignore this email.\n\n— %s by Pixel Haven\n%s\n",
		name, s.cfg.BrandName, magicURL, mins, s.cfg.BrandName, s.cfg.PortalURL,
	)
	htmlBody := renderBrandedEmail(
		s.cfg.BrandName,
		fmt.Sprintf("Sign in to %s", s.cfg.BrandName),
		fmt.Sprintf("Hi %s, click the button below to finish signing in to your %s account without a password.", name, s.cfg.BrandName),
		"",
		fmt.Sprintf("This single-use link expires in %d minutes. If you did not request it, you can safely ignore this email.", mins),
		fmt.Sprintf("Sign in to %s", s.cfg.BrandName),
		magicURL,
		s.cfg.PortalURL,
	)
	return s.Send(ctx, Message{To: toEmail, Subject: subject, TextBody: text, HTMLBody: htmlBody})
}

// SendInvitation sends an organization or team invitation email.
func (s *Service) SendInvitation(ctx context.Context, toEmail, targetName, inviterName, role, acceptURL string) error {
	inviter := strings.TrimSpace(inviterName)
	if inviter == "" {
		inviter = "A teammate"
	}
	if strings.TrimSpace(acceptURL) == "" {
		acceptURL = s.cfg.PortalURL
	}
	subject := fmt.Sprintf("You're invited to join %s on %s", targetName, s.cfg.BrandName)
	text := fmt.Sprintf(
		"Hi,\n\n%s invited you to join %s on %s as %s.\n\nSign in to accept your invitation:\n%s\n\n— %s by Pixel Haven\n",
		inviter, targetName, s.cfg.BrandName, role, acceptURL, s.cfg.BrandName,
	)
	htmlBody := renderBrandedEmail(
		s.cfg.BrandName,
		fmt.Sprintf("Join %s on %s", targetName, s.cfg.BrandName),
		fmt.Sprintf("%s invited you to collaborate in %s with the %s role.", inviter, targetName, role),
		"",
		"Sign in with this email address to accept or decline the invitation in your workspace portal.",
		"Open Account Portal",
		acceptURL,
		s.cfg.PortalURL,
	)
	return s.Send(ctx, Message{To: toEmail, Subject: subject, TextBody: text, HTMLBody: htmlBody})
}

func renderBrandedEmail(brand, title, intro, otpCode, note, ctaLabel, ctaURL, portalURL string) string {
	var b strings.Builder
	b.WriteString(`<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"></head>`)
	b.WriteString(`<body style="margin:0;padding:24px;background:#191919;color:#e5e5e5;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Inter,Helvetica,Arial,sans-serif;">`)
	b.WriteString(`<table role="presentation" width="100%" cellspacing="0" cellpadding="0" style="max-width:520px;margin:0 auto;background:#222222;border:1px solid #333333;border-radius:12px;">`)
	b.WriteString(`<tr><td style="padding:28px 28px 18px 28px;">`)
	b.WriteString(`<div style="font-size:15px;font-weight:700;color:#f5f5f5;letter-spacing:-0.01em;margin-bottom:16px;">`)
	b.WriteString(html.EscapeString(brand))
	b.WriteString(` <span style="font-weight:500;color:#8e8e8e;font-size:12px;">by Pixel Haven</span></div>`)
	b.WriteString(`<h1 style="margin:0 0 10px 0;font-size:20px;line-height:1.3;color:#f5f5f5;">` + html.EscapeString(title) + `</h1>`)
	b.WriteString(`<p style="margin:0 0 18px 0;font-size:14px;line-height:1.55;color:#b5b5b5;">` + html.EscapeString(intro) + `</p>`)
	if otpCode != "" {
		b.WriteString(`<div style="margin:18px 0;padding:16px 20px;background:#191919;border:1px solid #383838;border-radius:10px;text-align:center;">`)
		b.WriteString(`<span style="font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;font-size:30px;font-weight:700;letter-spacing:0.24em;color:#22c55e;">` + html.EscapeString(otpCode) + `</span></div>`)
	}
	if ctaLabel != "" && ctaURL != "" {
		b.WriteString(`<div style="margin:20px 0;"><a href="` + html.EscapeString(ctaURL) + `" style="display:inline-block;padding:11px 20px;background:#22c55e;color:#052e16;font-size:14px;font-weight:700;text-decoration:none;border-radius:8px;">` + html.EscapeString(ctaLabel) + `</a></div>`)
	}
	if note != "" {
		b.WriteString(`<p style="margin:14px 0 0 0;font-size:12.5px;line-height:1.5;color:#8e8e8e;">` + html.EscapeString(note) + `</p>`)
	}
	b.WriteString(`</td></tr>`)
	b.WriteString(`<tr><td style="padding:14px 28px 20px 28px;border-top:1px solid #333333;font-size:11.5px;color:#7a7a7a;">`)
	b.WriteString(html.EscapeString(brand) + ` &middot; Built by Pixel Haven`)
	if portalURL != "" {
		b.WriteString(` &middot; <a href="` + html.EscapeString(portalURL) + `" style="color:#a3a3a3;text-decoration:none;">Account Portal</a>`)
	}
	b.WriteString(`</td></tr></table></body></html>`)
	return b.String()
}

func buildMultipartMIME(fromAddr, fromName, toAddr, replyTo, subject, textBody, htmlBody string) []byte {
	const boundary = "qb-alt-boundary-9f3a7c12e4"
	var buf bytes.Buffer
	fromHeader := (&mail.Address{Name: fromName, Address: fromAddr}).String()
	buf.WriteString("From: " + fromHeader + "\r\n")
	buf.WriteString("To: " + toAddr + "\r\n")
	if replyTo != "" {
		buf.WriteString("Reply-To: " + replyTo + "\r\n")
	}
	buf.WriteString("Subject: " + mime.QEncoding.Encode("utf-8", subject) + "\r\n")
	buf.WriteString("Date: " + time.Now().UTC().Format(time.RFC1123Z) + "\r\n")
	buf.WriteString("MIME-Version: 1.0\r\n")
	if strings.TrimSpace(htmlBody) == "" {
		buf.WriteString("Content-Type: text/plain; charset=UTF-8\r\n")
		buf.WriteString("Content-Transfer-Encoding: base64\r\n\r\n")
		buf.WriteString(wrapBase64(textBody))
		return buf.Bytes()
	}
	buf.WriteString("Content-Type: multipart/alternative; boundary=\"" + boundary + "\"\r\n\r\n")
	buf.WriteString("--" + boundary + "\r\n")
	buf.WriteString("Content-Type: text/plain; charset=UTF-8\r\n")
	buf.WriteString("Content-Transfer-Encoding: base64\r\n\r\n")
	buf.WriteString(wrapBase64(textBody))
	buf.WriteString("\r\n--" + boundary + "\r\n")
	buf.WriteString("Content-Type: text/html; charset=UTF-8\r\n")
	buf.WriteString("Content-Transfer-Encoding: base64\r\n\r\n")
	buf.WriteString(wrapBase64(htmlBody))
	buf.WriteString("\r\n--" + boundary + "--\r\n")
	return buf.Bytes()
}

func wrapBase64(s string) string {
	enc := base64.StdEncoding.EncodeToString([]byte(s))
	var out strings.Builder
	for i := 0; i < len(enc); i += 76 {
		end := i + 76
		if end > len(enc) {
			end = len(enc)
		}
		out.WriteString(enc[i:end])
		out.WriteString("\r\n")
	}
	return out.String()
}

func sanitizeAddress(raw string) (string, error) {
	if err := rejectCRLF(raw); err != nil {
		return "", err
	}
	parsed, err := mail.ParseAddress(strings.TrimSpace(raw))
	if err != nil || parsed.Address == "" {
		return "", errors.New("malformed email address")
	}
	return strings.ToLower(strings.TrimSpace(parsed.Address)), nil
}

func rejectCRLF(s string) error {
	if strings.ContainsAny(s, "\r\n\x00") {
		return errors.New("contains forbidden control characters")
	}
	return nil
}

func sanitizeGoogleErrorCode(body []byte) string {
	var parsed map[string]any
	if err := json.Unmarshal(body, &parsed); err != nil {
		return ""
	}
	var raw string
	switch v := parsed["error"].(type) {
	case string:
		raw = v
	case map[string]any:
		if st, ok := v["status"].(string); ok {
			raw = st
		}
	}
	var clean strings.Builder
	for _, r := range raw {
		if (r >= 'A' && r <= 'Z') || (r >= 'a' && r <= 'z') || (r >= '0' && r <= '9') || r == '_' || r == '-' || r == '.' {
			clean.WriteRune(r)
		}
	}
	return clean.String()
}
