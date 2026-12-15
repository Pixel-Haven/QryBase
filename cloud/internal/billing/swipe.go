package billing

import (
	"bytes"
	"context"
	"crypto/hmac"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"math"
	"net/http"
	"net/url"
	"strconv"
	"strings"
	"sync"
	"time"
)

// Default Swipe Merchants API endpoints, exchange rate, and webhook verification limits.
const (
	DefaultSwipeAPIBaseURL  = "https://api.swipe.mv"
	DefaultSwipeTokenURL    = "https://api.swipe.mv/oauth2/token" //nolint:gosec // public OAuth2 token endpoint URL, not a credential
	DefaultSwipeMVRPerUSD   = 15.42
	webhookTimestampSkewSec = 300 // 5-minute replay tolerance per Standard Webhooks spec
	maxSwipeBodyBytes       = 256 * 1024
)

// SwipePaymentType matches CreatePaymentRequest.type in Swipe OpenAPI 3.0.3.
type SwipePaymentType string

// Supported Swipe payment types.
const (
	SwipeTypeLink    SwipePaymentType = "LINK"
	SwipeTypeQR      SwipePaymentType = "QR"
	SwipeTypeContact SwipePaymentType = "CONTACT"
)

// SwipeCurrency matches CreatePaymentRequest.currency in Swipe OpenAPI 3.0.3.
type SwipeCurrency string

// Supported Swipe billing currencies.
const (
	SwipeCurrencyUSD SwipeCurrency = "USD"
	SwipeCurrencyMVR SwipeCurrency = "MVR"
)

// SwipeConfig holds validated runtime configuration for the Swipe Merchants API.
type SwipeConfig struct {
	APIBaseURL       string
	TokenURL         string
	ClientID         string
	ClientSecret     string
	WebhookSecret    string
	MVRPerUSD        float64
	AmountMinorUnits bool
}

// Enabled reports whether Swipe OAuth2 merchant credentials are configured.
func (c SwipeConfig) Enabled() bool {
	return strings.TrimSpace(c.ClientID) != "" && strings.TrimSpace(c.ClientSecret) != ""
}

// WebhookEnabled reports whether a Swipe Standard Webhooks HMAC secret is configured.
func (c SwipeConfig) WebhookEnabled() bool {
	return strings.TrimSpace(c.WebhookSecret) != ""
}

// SwipeCreatePaymentRequest matches POST /api/v1/payments in Swipe OpenAPI 3.0.3.
type SwipeCreatePaymentRequest struct {
	Amount       float64          `json:"amount"`
	Currency     SwipeCurrency    `json:"currency"`
	Type         SwipePaymentType `json:"type"`
	Description  string           `json:"description,omitempty"`
	RecipientVPA string           `json:"recipient_vpa,omitempty"`
}

// SwipePaymentResponse matches PaymentResponse in Swipe OpenAPI 3.0.3.
type SwipePaymentResponse struct {
	ID         string  `json:"id"`
	Amount     float64 `json:"amount"`
	Currency   string  `json:"currency"`
	Status     string  `json:"status"`
	Reference  string  `json:"reference,omitempty"`
	ShortCode  string  `json:"short_code,omitempty"`
	QRData     string  `json:"qr_data,omitempty"`
	PaymentURL string  `json:"payment_url,omitempty"`
	CreatedAt  string  `json:"created_at,omitempty"`
}

// SwipeTransactionItem matches TransactionItem in Swipe OpenAPI 3.0.3.
type SwipeTransactionItem struct {
	ID             string   `json:"id"`
	Reference      string   `json:"reference,omitempty"`
	Amount         float64  `json:"amount"`
	Currency       string   `json:"currency"`
	Type           string   `json:"type,omitempty"`
	Status         string   `json:"status"`
	Description    string   `json:"description,omitempty"`
	GrossAmount    *float64 `json:"gross_amount,omitempty"`
	NetAmount      *float64 `json:"net_amount,omitempty"`
	FeeAmount      *float64 `json:"fee_amount,omitempty"`
	OriginalAmount *float64 `json:"original_amount,omitempty"`
	CreatedAt      string   `json:"created_at,omitempty"`
}

// SwipeWhoAmIResponse matches GET /api/v1/whoami.
type SwipeWhoAmIResponse struct {
	ClientID   string   `json:"client_id"`
	MerchantID string   `json:"merchant_id"`
	Scopes     []string `json:"scopes,omitempty"`
}

// SwipeWebhookEvent matches WebhookEvent in Swipe OpenAPI 3.0.3.
type SwipeWebhookEvent struct {
	EventType string           `json:"eventType"`
	Data      SwipeWebhookData `json:"data"`
}

// SwipeWebhookData matches WebhookData in Swipe OpenAPI 3.0.3.
type SwipeWebhookData struct {
	ClientID        string  `json:"client_id,omitempty"`
	TransactionID   string  `json:"transaction_id"`
	TransactionCode string  `json:"transaction_code"`
	WalletID        string  `json:"wallet_id"`
	Type            string  `json:"type,omitempty"`
	Status          string  `json:"status"`
	Amount          float64 `json:"amount"`
	NetAmount       float64 `json:"net_amount"`
	FeeAmount       float64 `json:"fee_amount"`
	GrossAmount     float64 `json:"gross_amount"`
	Currency        string  `json:"currency"`
	EntryType       string  `json:"entry_type,omitempty"`
	SenderVPA       string  `json:"sender_vpa,omitempty"`
	RecipientVPA    string  `json:"recipient_vpa,omitempty"`
	PostDate        string  `json:"post_date,omitempty"`
	CreatedAt       string  `json:"created_at,omitempty"`
	UpdatedAt       string  `json:"updated_at,omitempty"`
}

// SwipeProblemDetails matches RFC 9457 error responses returned by Swipe API.
type SwipeProblemDetails struct {
	Type   string `json:"type"`
	Detail string `json:"detail"`
	Errors []struct {
		Name   string `json:"name"`
		Reason string `json:"reason"`
	} `json:"errors,omitempty"`
}

// SwipeClient is a thread-safe OAuth2 client for the Swipe Merchants API.
type SwipeClient struct {
	cfg        SwipeConfig
	httpClient *http.Client
	nowFunc    func() time.Time

	tokenMu     sync.Mutex
	accessToken string
	tokenExpiry time.Time
}

// NewSwipeClient builds a Swipe Merchants API client from validated config.
func NewSwipeClient(cfg SwipeConfig) *SwipeClient {
	if strings.TrimSpace(cfg.APIBaseURL) == "" {
		cfg.APIBaseURL = DefaultSwipeAPIBaseURL
	}
	if strings.TrimSpace(cfg.TokenURL) == "" {
		cfg.TokenURL = DefaultSwipeTokenURL
	}
	if cfg.MVRPerUSD <= 0 {
		cfg.MVRPerUSD = DefaultSwipeMVRPerUSD
	}
	cfg.APIBaseURL = strings.TrimRight(strings.TrimSpace(cfg.APIBaseURL), "/")
	cfg.TokenURL = strings.TrimSpace(cfg.TokenURL)
	return &SwipeClient{
		cfg:        cfg,
		httpClient: &http.Client{Timeout: 25 * time.Second},
		nowFunc:    func() time.Time { return time.Now().UTC() },
	}
}

// Config returns a non-secret view of client settings (base URL, conversion rate, enabled flags).
func (c *SwipeClient) Config() SwipeConfig { return c.cfg }

func (c *SwipeClient) getAccessToken(ctx context.Context, forceRefresh bool) (string, error) {
	if !c.cfg.Enabled() {
		return "", ErrGatewayNotConfigured
	}
	now := c.nowFunc()
	c.tokenMu.Lock()
	if !forceRefresh && c.accessToken != "" && now.Add(60*time.Second).Before(c.tokenExpiry) {
		tok := c.accessToken
		c.tokenMu.Unlock()
		return tok, nil
	}
	c.tokenMu.Unlock()

	form := url.Values{}
	form.Set("grant_type", "client_credentials")
	form.Set("client_id", c.cfg.ClientID)
	form.Set("client_secret", c.cfg.ClientSecret)
	form.Set("scope", "payments:link payments:qr payments:contact transactions:status transactions:history")

	req, err := http.NewRequestWithContext(ctx, http.MethodPost, c.cfg.TokenURL, strings.NewReader(form.Encode()))
	if err != nil {
		return "", fmt.Errorf("build swipe oauth request: %w", err)
	}
	req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	req.Header.Set("Accept", "application/json")
	req.Header.Set("User-Agent", "qrybase-cloud/0.1")

	resp, err := c.httpClient.Do(req)
	if err != nil {
		return "", fmt.Errorf("swipe oauth token request failed: %w", err)
	}
	defer func() { _ = resp.Body.Close() }()

	body, err := io.ReadAll(io.LimitReader(resp.Body, maxSwipeBodyBytes))
	if err != nil {
		return "", fmt.Errorf("read swipe oauth response: %w", err)
	}
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return "", fmt.Errorf("swipe oauth failed (HTTP %d): %s", resp.StatusCode, parseSwipeError(body))
	}

	var tokResp struct {
		AccessToken string `json:"access_token"`
		TokenType   string `json:"token_type"`
		ExpiresIn   int64  `json:"expires_in"`
	}
	if err := json.Unmarshal(body, &tokResp); err != nil {
		return "", fmt.Errorf("decode swipe oauth token: %w", err)
	}
	tokResp.AccessToken = strings.TrimSpace(tokResp.AccessToken)
	if tokResp.AccessToken == "" {
		return "", errors.New("swipe oauth returned empty access_token")
	}
	ttl := time.Duration(tokResp.ExpiresIn) * time.Second
	if ttl <= 0 {
		ttl = 5 * time.Minute
	}

	c.tokenMu.Lock()
	c.accessToken = tokResp.AccessToken
	c.tokenExpiry = now.Add(ttl)
	c.tokenMu.Unlock()
	return tokResp.AccessToken, nil
}

func (c *SwipeClient) doAuthJSON(ctx context.Context, method, path string, reqBody any, out any) error {
	for attempt := 0; attempt < 2; attempt++ {
		tok, err := c.getAccessToken(ctx, attempt == 1)
		if err != nil {
			return err
		}
		var reader io.Reader
		if reqBody != nil {
			raw, err := json.Marshal(reqBody)
			if err != nil {
				return fmt.Errorf("marshal swipe request: %w", err)
			}
			reader = bytes.NewReader(raw)
		}
		req, err := http.NewRequestWithContext(ctx, method, c.cfg.APIBaseURL+path, reader)
		if err != nil {
			return fmt.Errorf("build swipe request: %w", err)
		}
		req.Header.Set("Authorization", "Bearer "+tok)
		req.Header.Set("Accept", "application/json")
		req.Header.Set("User-Agent", "qrybase-cloud/0.1")
		if reqBody != nil {
			req.Header.Set("Content-Type", "application/json")
		}

		resp, err := c.httpClient.Do(req)
		if err != nil {
			return fmt.Errorf("swipe api request failed: %w", err)
		}
		rawResp, readErr := io.ReadAll(io.LimitReader(resp.Body, maxSwipeBodyBytes))
		_ = resp.Body.Close()
		if readErr != nil {
			return fmt.Errorf("read swipe api response: %w", readErr)
		}
		if resp.StatusCode == http.StatusUnauthorized && attempt == 0 {
			// Token may have been revoked or rotated — retry once with a fresh token.
			continue
		}
		if resp.StatusCode < 200 || resp.StatusCode >= 300 {
			return fmt.Errorf("swipe api %s %s failed (HTTP %d): %s", method, path, resp.StatusCode, parseSwipeError(rawResp))
		}
		if out != nil {
			if err := json.Unmarshal(rawResp, out); err != nil {
				return fmt.Errorf("decode swipe api response: %w", err)
			}
		}
		return nil
	}
	return errors.New("swipe api authentication failed after retry")
}

// CreatePayment calls POST /api/v1/payments.
func (c *SwipeClient) CreatePayment(ctx context.Context, req SwipeCreatePaymentRequest) (SwipePaymentResponse, error) {
	wireReq := req
	if c.cfg.AmountMinorUnits {
		wireReq.Amount = math.Round(req.Amount * 100)
	} else {
		wireReq.Amount = math.Round(req.Amount*100) / 100
	}
	var res SwipePaymentResponse
	if err := c.doAuthJSON(ctx, http.MethodPost, "/api/v1/payments", wireReq, &res); err != nil {
		return SwipePaymentResponse{}, err
	}
	if c.cfg.AmountMinorUnits && res.Amount > 0 {
		res.Amount = math.Round(res.Amount) / 100
	}
	return res, nil
}

// GetPaymentStatus calls GET /api/v1/payments/{paymentId}.
func (c *SwipeClient) GetPaymentStatus(ctx context.Context, paymentID string) (SwipePaymentResponse, error) {
	var res SwipePaymentResponse
	if err := c.doAuthJSON(ctx, http.MethodGet, "/api/v1/payments/"+url.PathEscape(paymentID), nil, &res); err != nil {
		return SwipePaymentResponse{}, err
	}
	if c.cfg.AmountMinorUnits && res.Amount > 0 {
		res.Amount = math.Round(res.Amount) / 100
	}
	return res, nil
}

// GetTransactionStatus calls GET /api/v1/transactions/{reference}.
func (c *SwipeClient) GetTransactionStatus(ctx context.Context, reference string) (SwipeTransactionItem, error) {
	var res SwipeTransactionItem
	if err := c.doAuthJSON(ctx, http.MethodGet, "/api/v1/transactions/"+url.PathEscape(reference), nil, &res); err != nil {
		return SwipeTransactionItem{}, err
	}
	return res, nil
}

// WhoAmI calls GET /api/v1/whoami to verify merchant credentials and granted scopes.
func (c *SwipeClient) WhoAmI(ctx context.Context) (SwipeWhoAmIResponse, error) {
	var res SwipeWhoAmIResponse
	if err := c.doAuthJSON(ctx, http.MethodGet, "/api/v1/whoami", nil, &res); err != nil {
		return SwipeWhoAmIResponse{}, err
	}
	return res, nil
}

func parseSwipeError(raw []byte) string {
	var p SwipeProblemDetails
	if err := json.Unmarshal(raw, &p); err == nil && (p.Detail != "" || p.Type != "") {
		if len(p.Errors) > 0 {
			return fmt.Sprintf("%s: %s (%s: %s)", p.Type, p.Detail, p.Errors[0].Name, p.Errors[0].Reason)
		}
		if p.Detail != "" {
			return fmt.Sprintf("%s: %s", p.Type, p.Detail)
		}
		return p.Type
	}
	s := strings.TrimSpace(string(raw))
	if len(s) > 200 {
		s = s[:200]
	}
	if s == "" {
		return "empty error response"
	}
	return s
}

// VerifyStandardWebhookSignature verifies Swipe's Standard Webhooks HMAC-SHA256 signature:
//
//	signed_content = "<webhook-id>.<webhook-timestamp>.<raw_body>"
//	signature      = "v1," + base64(HMAC-SHA256(key, signed_content))
//
// Supports multiple space-delimited signatures in `webhook-signature` (for secret rotation),
// strips the Standard Webhooks `whsec_` prefix before base64 decoding, and enforces a +/- 5m
// replay timestamp window.
func VerifyStandardWebhookSignature(secret, webhookID, webhookTimestamp, signatureHeader string, rawBody []byte, now time.Time) error {
	secret = strings.TrimSpace(secret)
	if secret == "" {
		return ErrWebhookNotConfigured
	}
	webhookID = strings.TrimSpace(webhookID)
	webhookTimestamp = strings.TrimSpace(webhookTimestamp)
	signatureHeader = strings.TrimSpace(signatureHeader)
	if webhookID == "" || webhookTimestamp == "" || signatureHeader == "" {
		return ErrInvalidWebhookSignature
	}

	tsSec, err := strconv.ParseInt(webhookTimestamp, 10, 64)
	if err != nil {
		return ErrInvalidWebhookSignature
	}
	diff := now.UTC().Unix() - tsSec
	if diff < -webhookTimestampSkewSec || diff > webhookTimestampSkewSec {
		return ErrWebhookTimestampExpired
	}

	candidateKeys := deriveWebhookCandidateKeys(secret)
	if len(candidateKeys) == 0 {
		return ErrInvalidWebhookSignature
	}

	signed := make([]byte, 0, len(webhookID)+1+len(webhookTimestamp)+1+len(rawBody))
	signed = append(signed, webhookID...)
	signed = append(signed, '.')
	signed = append(signed, webhookTimestamp...)
	signed = append(signed, '.')
	signed = append(signed, rawBody...)

	var expectedSigs [][]byte
	for _, keyBytes := range candidateKeys {
		mac := hmac.New(sha256.New, keyBytes)
		_, _ = mac.Write(signed)
		expectedSigs = append(expectedSigs, mac.Sum(nil))
	}

	for _, part := range strings.Fields(signatureHeader) {
		version, b64Sig, ok := strings.Cut(part, ",")
		if !ok || version != "v1" || b64Sig == "" {
			continue
		}
		candidate, decErr := base64.StdEncoding.DecodeString(b64Sig)
		if decErr != nil {
			continue
		}
		for _, expected := range expectedSigs {
			if hmac.Equal(candidate, expected) {
				return nil
			}
		}
	}
	return ErrInvalidWebhookSignature
}

// deriveWebhookCandidateKeys returns the candidate HMAC key byte representations for a Swipe
// webhook secret: both Standard Webhooks base64-decoded bytes (after stripping optional `whsec_`)
// and raw UTF-8 bytes after stripping `whsec_` (used by BML's swipe-merchants-dev CLI).
func deriveWebhookCandidateKeys(secret string) [][]byte {
	trimmed := strings.TrimPrefix(secret, "whsec_")
	if trimmed == "" {
		return nil
	}
	var keys [][]byte
	if b, err := base64.StdEncoding.DecodeString(trimmed); err == nil && len(b) > 0 {
		keys = append(keys, b)
	}
	raw := []byte(trimmed)
	if len(keys) == 0 || !bytes.Equal(keys[0], raw) {
		keys = append(keys, raw)
	}
	return keys
}
