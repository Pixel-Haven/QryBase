package httpapi

import (
	"encoding/json"
	"fmt"
	"log/slog"
	"net"
	"net/http"
	"net/netip"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/pixelhaven/qrybase/cloud/internal/api"
	"github.com/pixelhaven/qrybase/cloud/internal/config"
)

// WriteJSON encodes payload as application/json with status code.
func WriteJSON(w http.ResponseWriter, status int, payload any) {
	w.Header().Set("Content-Type", "application/json; charset=utf-8")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(payload)
}

// WriteProblem emits an RFC 9457 Problem Details error response.
func WriteProblem(w http.ResponseWriter, status int, code, title, detail string) {
	w.Header().Set("Content-Type", "application/problem+json; charset=utf-8")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(api.ProblemDetails{
		Type:   fmt.Sprintf("https://qrybase.dev/errors/%s", code),
		Title:  title,
		Status: status,
		Detail: detail,
		Code:   code,
	})
}

// ExtractClientIP extracts the caller IP honoring explicit CLIENT_IP_MODE + TRUSTED_PROXY_CIDRS.
func ExtractClientIP(r *http.Request, cfg config.Config) *netip.Addr {
	remoteIP, ok := parseHostIP(r.RemoteAddr)
	if !ok {
		return nil
	}
	if cfg.ClientIPMode == config.ClientIPModeNone || !isTrustedProxy(remoteIP, cfg.TrustedProxyCIDRs) {
		return &remoteIP
	}

	switch cfg.ClientIPMode {
	case config.ClientIPModeHeader:
		raw := strings.TrimSpace(r.Header.Get(cfg.ClientIPHeader))
		if addr, err := netip.ParseAddr(raw); err == nil {
			a := addr.Unmap()
			return &a
		}
	case config.ClientIPModeXFF:
		xff := r.Header.Get("X-Forwarded-For")
		parts := strings.Split(xff, ",")
		// Walk right-to-left skipping trusted proxies to prevent client-spoofed left-most IPs.
		for i := len(parts) - 1; i >= 0; i-- {
			raw := strings.TrimSpace(parts[i])
			addr, err := netip.ParseAddr(raw)
			if err != nil {
				continue
			}
			a := addr.Unmap()
			if !isTrustedProxy(a, cfg.TrustedProxyCIDRs) {
				return &a
			}
		}
	}

	return &remoteIP
}

func parseHostIP(remoteAddr string) (netip.Addr, bool) {
	host, _, err := net.SplitHostPort(remoteAddr)
	if err != nil {
		host = remoteAddr
	}
	addr, err := netip.ParseAddr(strings.TrimSpace(host))
	if err != nil {
		return netip.Addr{}, false
	}
	return addr.Unmap(), true
}

func isTrustedProxy(ip netip.Addr, cidrs []netip.Prefix) bool {
	for _, p := range cidrs {
		if p.Contains(ip) {
			return true
		}
	}
	return false
}

// RateLimiter implements a lightweight per-IP fixed-window rate limiter returning Retry-After on 429.
type RateLimiter struct {
	mu      sync.Mutex
	limit   int
	window  time.Duration
	buckets map[string]*rateBucket
}

type rateBucket struct {
	count int
	reset time.Time
}

// NewRateLimiter constructs a RateLimiter allowing limit requests per window per client IP.
func NewRateLimiter(limit int, window time.Duration) *RateLimiter {
	return &RateLimiter{
		limit:   limit,
		window:  window,
		buckets: make(map[string]*rateBucket),
	}
}

// Allow returns whether key is permitted and, if denied, seconds until reset.
func (rl *RateLimiter) Allow(key string, now time.Time) (bool, int) {
	if rl.limit <= 0 {
		return true, 0
	}
	rl.mu.Lock()
	defer rl.mu.Unlock()

	if len(rl.buckets) > 10_000 {
		for k, b := range rl.buckets {
			if now.After(b.reset) {
				delete(rl.buckets, k)
			}
		}
	}

	b, ok := rl.buckets[key]
	if !ok || now.After(b.reset) {
		// Cap map growth under distributed IP floods to protect server memory.
		if !ok && len(rl.buckets) >= 50_000 {
			retryAfter := int(rl.window.Seconds())
			if retryAfter < 1 {
				retryAfter = 1
			}
			return false, retryAfter
		}
		rl.buckets[key] = &rateBucket{count: 1, reset: now.Add(rl.window)}
		return true, 0
	}
	if b.count >= rl.limit {
		retryAfter := int(b.reset.Sub(now).Seconds())
		if retryAfter < 1 {
			retryAfter = 1
		}
		return false, retryAfter
	}
	b.count++
	return true, 0
}

type statusRecorder struct {
	http.ResponseWriter
	status int
}

func (sr *statusRecorder) WriteHeader(code int) {
	sr.status = code
	sr.ResponseWriter.WriteHeader(code)
}

// applyCORS enforces strict origin-matched CORS headers:
//   - /v2/shared/* allows PUBLIC_SHARE_ORIGIN, PUBLIC_ACCOUNT_ORIGIN, and PUBLIC_API_ORIGIN
//   - Account Portal API/OAuth routes allow ONLY PUBLIC_ACCOUNT_ORIGIN (never wildcard *)
//
// Returns true if an OPTIONS preflight request was handled directly.
func applyCORS(w http.ResponseWriter, r *http.Request, cfg config.Config) bool {
	origin := strings.TrimRight(strings.TrimSpace(r.Header.Get("Origin")), "/")
	if origin == "" && r.Method != http.MethodOptions {
		return false
	}

	isShareRoute := strings.HasPrefix(r.URL.Path, "/v2/shared/")
	isPortalRoute := strings.HasPrefix(r.URL.Path, "/v2/") ||
		strings.HasPrefix(r.URL.Path, "/oauth/") ||
		strings.HasPrefix(r.URL.Path, "/.well-known/") ||
		r.URL.Path == "/bootstrap/redeem" ||
		r.URL.Path == "/healthz" ||
		r.URL.Path == "/readyz"

	if !isShareRoute && !isPortalRoute {
		return false
	}

	shareOrigin := strings.TrimRight(cfg.PublicShareOrigin, "/")
	accountOrigin := strings.TrimRight(cfg.PublicAccountOrigin, "/")
	apiOrigin := strings.TrimRight(cfg.PublicAPIOrigin, "/")

	var allowed bool
	if isShareRoute {
		allowed = origin != "" && (origin == shareOrigin ||
			origin == accountOrigin ||
			origin == apiOrigin)
	} else {
		allowed = origin != "" && ((accountOrigin != "" && origin == accountOrigin) || (apiOrigin != "" && origin == apiOrigin))
	}

	w.Header().Add("Vary", "Origin")
	if allowed {
		w.Header().Set("Access-Control-Allow-Origin", origin)
		if isShareRoute {
			w.Header().Set("Access-Control-Allow-Methods", "GET, POST, OPTIONS")
			w.Header().Set("Access-Control-Allow-Headers", "Content-Type, X-Share-Password")
		} else {
			w.Header().Set("Access-Control-Allow-Methods", "GET, POST, PATCH, PUT, DELETE, OPTIONS")
			w.Header().Set("Access-Control-Allow-Headers", "Authorization, Content-Type, Idempotency-Key, If-None-Match, DPoP, X-Share-Password")
			w.Header().Set("Access-Control-Expose-Headers", "ETag, Retry-After")
		}
		w.Header().Set("Access-Control-Max-Age", "600")
	}
	if r.Method == http.MethodOptions {
		if allowed {
			w.WriteHeader(http.StatusNoContent)
		} else {
			w.WriteHeader(http.StatusForbidden)
		}
		return true
	}
	return false
}

// Middleware wraps an http.Handler with structured JSON access logging, baseline security headers,
// strict CORS, and rate limiting.
// Never logs Authorization, DPoP, X-Share-Password, cookies, or query strings containing codes/tokens.
func Middleware(logger *slog.Logger, cfg config.Config, limiter *RateLimiter, next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		start := time.Now()
		ip := ExtractClientIP(r, cfg)
		ipKey := "unknown"
		if ip != nil {
			ipKey = ip.String()
		}

		w.Header().Set("X-Content-Type-Options", "nosniff")
		w.Header().Set("X-Frame-Options", "DENY")
		w.Header().Set("Referrer-Policy", "no-referrer")

		rec := &statusRecorder{ResponseWriter: w, status: http.StatusOK}
		if applyCORS(rec, r, cfg) {
			logger.Info("http_request",
				"method", r.Method,
				"path", r.URL.Path,
				"status", rec.status,
				"duration_ms", time.Since(start).Milliseconds(),
				"client_ip", ipKey,
			)
			return
		}

		// Never rate-limit liveness/readiness probes or CORS preflight OPTIONS.
		if r.URL.Path != "/healthz" && r.URL.Path != "/readyz" && r.Method != http.MethodOptions {
			if allowed, retryAfter := limiter.Allow(ipKey, start); !allowed {
				rec.Header().Set("Retry-After", strconv.Itoa(retryAfter))
				WriteProblem(rec, http.StatusTooManyRequests, "rate_limited", "Too Many Requests", "Rate limit exceeded; retry after the Retry-After interval.")
				logger.Info("http_request",
					"method", r.Method,
					"path", r.URL.Path,
					"status", rec.status,
					"duration_ms", time.Since(start).Milliseconds(),
					"client_ip", ipKey,
				)
				return
			}
		}

		next.ServeHTTP(rec, r)

		logger.Info("http_request",
			"method", r.Method,
			"path", r.URL.Path,
			"status", rec.status,
			"duration_ms", time.Since(start).Milliseconds(),
			"client_ip", ipKey,
		)
	})
}
