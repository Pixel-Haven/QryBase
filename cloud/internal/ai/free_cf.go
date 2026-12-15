// Package ai implements an optional, rate-limited daily free Cloudflare Workers AI
// completion relay for QryBase clients that have not configured a personal API key yet.
//
// Zero prompts, schemas, or responses are persisted or logged. When CF_AI_ACCOUNT_ID or
// CF_AI_API_TOKEN is empty (such as default air-gapped self-hosted deployments), the
// service stays strictly disabled and makes zero outbound network calls.
package ai

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"strings"
	"sync"
	"time"

	"github.com/pixelhaven/qrybase/cloud/internal/config"
)

// Default Cloudflare Workers AI model and bounded payload sizes for the free daily relay.
const (
	DefaultCloudflareModel = "@cf/qwen/qwen2.5-coder-32b-instruct"
	maxSystemPromptBytes   = 12 * 1024
	maxUserPromptBytes     = 52 * 1024
	maxUpstreamRespBytes   = 512 * 1024
)

var (
	// ErrDisabled indicates free Cloudflare Workers AI is not configured on this server.
	ErrDisabled = errors.New("free Cloudflare Workers AI is not enabled on this server")
	// ErrQuotaExceeded indicates the caller or server daily free quota is exhausted.
	ErrQuotaExceeded = errors.New("daily free Cloudflare AI quota reached")
	// ErrInvalidRequest indicates malformed or oversized prompt input.
	ErrInvalidRequest = errors.New("invalid AI completion request")
)

// CompleteRequest is the JSON payload accepted by POST /v2/ai/free-complete.
type CompleteRequest struct {
	Model        string `json:"model,omitempty"`
	Dialect      string `json:"dialect,omitempty"`
	SystemPrompt string `json:"system_prompt"`
	UserPrompt   string `json:"user_prompt"`
}

// CompleteResponse is the JSON payload returned by POST /v2/ai/free-complete.
type CompleteResponse struct {
	Model          string `json:"model"`
	Text           string `json:"text"`
	InputTokens    *int64 `json:"input_tokens,omitempty"`
	OutputTokens   *int64 `json:"output_tokens,omitempty"`
	DailyUsed      int    `json:"daily_used"`
	DailyLimit     int    `json:"daily_limit"`
	DailyRemaining int    `json:"daily_remaining"`
	ResetsAtUTC    string `json:"resets_at_utc"`
}

// StatusResponse reports availability and remaining free quota for the caller.
type StatusResponse struct {
	Enabled        bool   `json:"enabled"`
	Model          string `json:"model"`
	DailyUsed      int    `json:"daily_used"`
	DailyLimit     int    `json:"daily_limit"`
	DailyRemaining int    `json:"daily_remaining"`
	ResetsAtUTC    string `json:"resets_at_utc"`
}

// Service manages daily UTC quotas and forwards requests to Cloudflare Workers AI.
type Service struct {
	accountID    string
	apiToken     string
	defaultModel string
	userLimit    int
	globalLimit  int
	baseURL      string
	httpClient   *http.Client
	nowFunc      func() time.Time

	mu          sync.Mutex
	currentDay  string
	globalCount int
	perCaller   map[string]int
}

// New constructs a free Cloudflare Workers AI service from validated runtime config.
func New(cfg config.Config) *Service {
	model := strings.TrimSpace(cfg.CFAIModel)
	if model == "" {
		model = DefaultCloudflareModel
	}
	userLimit := cfg.CFAIDailyUserLimit
	if userLimit <= 0 {
		userLimit = 25
	}
	globalLimit := cfg.CFAIDailyGlobalLimit
	if globalLimit <= 0 {
		globalLimit = 400
	}
	return &Service{
		accountID:    strings.TrimSpace(cfg.CFAIAccountID),
		apiToken:     strings.TrimSpace(cfg.CFAIAPIToken),
		defaultModel: model,
		userLimit:    userLimit,
		globalLimit:  globalLimit,
		baseURL:      "https://api.cloudflare.com/client/v4",
		httpClient:   &http.Client{Timeout: 55 * time.Second},
		nowFunc:      func() time.Time { return time.Now().UTC() },
		perCaller:    make(map[string]int),
	}
}

// Enabled reports whether server-hosted Cloudflare Workers AI credentials are configured.
func (s *Service) Enabled() bool {
	return s != nil && s.accountID != "" && s.apiToken != ""
}

func (s *Service) resetDayLocked(now time.Time) string {
	day := now.UTC().Format("2006-01-02")
	if s.currentDay != day {
		s.currentDay = day
		s.globalCount = 0
		s.perCaller = make(map[string]int)
	}
	return day
}

func nextMidnightUTC(now time.Time) string {
	u := now.UTC()
	next := time.Date(u.Year(), u.Month(), u.Day()+1, 0, 0, 0, 0, time.UTC)
	return next.Format(time.RFC3339)
}

// Status returns whether free daily Cloudflare AI is enabled and how many calls remain today.
func (s *Service) Status(callerKey string) StatusResponse {
	now := s.nowFunc().UTC()
	resets := nextMidnightUTC(now)
	if !s.Enabled() {
		return StatusResponse{
			Enabled:        false,
			Model:          s.defaultModel,
			DailyUsed:      0,
			DailyLimit:     s.userLimit,
			DailyRemaining: 0,
			ResetsAtUTC:    resets,
		}
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	s.resetDayLocked(now)
	used := s.perCaller[callerKey]
	rem := s.userLimit - used
	if rem < 0 {
		rem = 0
	}
	globalRem := s.globalLimit - s.globalCount
	if globalRem < rem {
		rem = globalRem
	}
	if rem < 0 {
		rem = 0
	}
	return StatusResponse{
		Enabled:        true,
		Model:          s.defaultModel,
		DailyUsed:      used,
		DailyLimit:     s.userLimit,
		DailyRemaining: rem,
		ResetsAtUTC:    resets,
	}
}

func resolveAllowedModel(requested, fallback string) string {
	m := strings.TrimSpace(requested)
	if m == "" {
		return fallback
	}
	// Allow only vetted Cloudflare Workers AI @cf/ instruct/coder models so callers cannot
	// route arbitrary expensive or non-chat models through the free tier.
	allowed := map[string]bool{
		"@cf/qwen/qwen2.5-coder-32b-instruct":          true,
		"@cf/meta/llama-4-scout-17b-16e-instruct":      true,
		"@cf/meta/llama-3.3-70b-instruct-fp8-fast":     true,
		"@cf/deepseek-ai/deepseek-r1-distill-qwen-32b": true,
	}
	if allowed[m] {
		return m
	}
	return fallback
}

// Complete executes a rate-limited free Cloudflare Workers AI chat completion.
func (s *Service) Complete(ctx context.Context, callerKey string, req CompleteRequest) (CompleteResponse, error) {
	if !s.Enabled() {
		return CompleteResponse{}, ErrDisabled
	}

	sysPrompt := strings.TrimSpace(req.SystemPrompt)
	userPrompt := strings.TrimSpace(req.UserPrompt)
	if userPrompt == "" {
		return CompleteResponse{}, fmt.Errorf("%w: user_prompt is required", ErrInvalidRequest)
	}
	if len(sysPrompt) > maxSystemPromptBytes {
		return CompleteResponse{}, fmt.Errorf("%w: system_prompt exceeds %d bytes", ErrInvalidRequest, maxSystemPromptBytes)
	}
	if len(userPrompt) > maxUserPromptBytes {
		return CompleteResponse{}, fmt.Errorf("%w: user_prompt exceeds %d bytes", ErrInvalidRequest, maxUserPromptBytes)
	}
	if sysPrompt == "" {
		sysPrompt = "You are QryBase AI. Return a clean, simplified, verified SQL query inside a ```sql code block followed by a 1-2 sentence explanation."
	}

	now := s.nowFunc().UTC()
	resets := nextMidnightUTC(now)

	// Atomically reserve a daily quota slot; refund on upstream failure.
	s.mu.Lock()
	s.resetDayLocked(now)
	if s.perCaller[callerKey] >= s.userLimit {
		used := s.perCaller[callerKey]
		s.mu.Unlock()
		return CompleteResponse{}, fmt.Errorf(
			"%w (%d/%d used today, resets %s) — add your own Cloudflare, OpenAI, Gemini, Claude, or Ollama key in AI Settings for unlimited use",
			ErrQuotaExceeded, used, s.userLimit, resets,
		)
	}
	if s.globalCount >= s.globalLimit {
		s.mu.Unlock()
		return CompleteResponse{}, fmt.Errorf(
			"%w (shared daily pool reached, resets %s) — add your own free Cloudflare Workers AI token or provider key in AI Settings",
			ErrQuotaExceeded, resets,
		)
	}
	s.perCaller[callerKey]++
	s.globalCount++
	usedAfter := s.perCaller[callerKey]
	remAfter := s.userLimit - usedAfter
	if gRem := s.globalLimit - s.globalCount; gRem < remAfter {
		remAfter = gRem
	}
	if remAfter < 0 {
		remAfter = 0
	}
	s.mu.Unlock()

	refund := func() {
		s.mu.Lock()
		defer s.mu.Unlock()
		if s.perCaller[callerKey] > 0 {
			s.perCaller[callerKey]--
		}
		if s.globalCount > 0 {
			s.globalCount--
		}
	}

	model := resolveAllowedModel(req.Model, s.defaultModel)
	endpoint := fmt.Sprintf("%s/accounts/%s/ai/v1/chat/completions", strings.TrimRight(s.baseURL, "/"), s.accountID)

	payload, err := json.Marshal(map[string]any{
		"model":      model,
		"max_tokens": 1024,
		"messages": []map[string]string{
			{"role": "system", "content": sysPrompt},
			{"role": "user", "content": userPrompt},
		},
	})
	if err != nil {
		refund()
		return CompleteResponse{}, fmt.Errorf("encode upstream request: %w", err)
	}

	httpReq, err := http.NewRequestWithContext(ctx, http.MethodPost, endpoint, bytes.NewReader(payload))
	if err != nil {
		refund()
		return CompleteResponse{}, fmt.Errorf("build upstream request: %w", err)
	}
	httpReq.Header.Set("Authorization", "Bearer "+s.apiToken)
	httpReq.Header.Set("Content-Type", "application/json")
	httpReq.Header.Set("User-Agent", "qrybase-cloud/0.1")

	resp, err := s.httpClient.Do(httpReq)
	if err != nil {
		refund()
		return CompleteResponse{}, fmt.Errorf("cloudflare workers ai unreachable: %w", err)
	}
	defer func() { _ = resp.Body.Close() }()

	rawBody, err := io.ReadAll(io.LimitReader(resp.Body, maxUpstreamRespBytes))
	if err != nil {
		refund()
		return CompleteResponse{}, fmt.Errorf("read Cloudflare AI response: %w", err)
	}
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		refund()
		return CompleteResponse{}, fmt.Errorf("cloudflare workers ai returned HTTP %d", resp.StatusCode)
	}

	var parsed struct {
		Model   string `json:"model"`
		Choices []struct {
			Message struct {
				Content string `json:"content"`
			} `json:"message"`
		} `json:"choices"`
		Usage *struct {
			PromptTokens     int64 `json:"prompt_tokens"`
			CompletionTokens int64 `json:"completion_tokens"`
		} `json:"usage"`
	}
	if err := json.Unmarshal(rawBody, &parsed); err != nil {
		refund()
		return CompleteResponse{}, fmt.Errorf("parse Cloudflare AI JSON: %w", err)
	}
	text := ""
	if len(parsed.Choices) > 0 {
		text = strings.TrimSpace(parsed.Choices[0].Message.Content)
	}
	if text == "" {
		refund()
		return CompleteResponse{}, errors.New("cloudflare workers ai returned an empty response")
	}

	resolvedModel := strings.TrimSpace(parsed.Model)
	if resolvedModel == "" {
		resolvedModel = model
	}

	out := CompleteResponse{
		Model:          resolvedModel,
		Text:           text,
		DailyUsed:      usedAfter,
		DailyLimit:     s.userLimit,
		DailyRemaining: remAfter,
		ResetsAtUTC:    resets,
	}
	if parsed.Usage != nil {
		inTok := parsed.Usage.PromptTokens
		outTok := parsed.Usage.CompletionTokens
		out.InputTokens = &inTok
		out.OutputTokens = &outTok
	}
	return out, nil
}
