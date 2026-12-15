package httpapi

import (
	"encoding/json"
	"fmt"
	"hash/fnv"
	"log/slog"
	"net"
	"net/http"
	"net/netip"
	"path"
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
// Joins all X-Forwarded-For headers and fails closed on unparseable proxy hops.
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
		vals := r.Header.Values(cfg.ClientIPHeader)
		if len(vals) > 0 {
			// Use the last header set by the trusted edge proxy closest to qrybase-cloud.
			raw := strings.TrimSpace(vals[len(vals)-1])
			if addr, err := netip.ParseAddr(raw); err == nil {
				a := addr.WithZone("").Unmap()
				return &a
			}
		}
	case config.ClientIPModeXFF:
		vals := r.Header.Values("X-Forwarded-For")
		if len(vals) == 0 {
			return &remoteIP
		}
		joined := strings.Join(vals, ",")
		parts := strings.Split(joined, ",")
		// Walk right-to-left skipping trusted proxies; fail closed (`break`) on any malformed hop
		// so a spoofed/corrupted entry never lets us keep walking into untrusted left-most headers.
		for i := len(parts) - 1; i >= 0; i-- {
			raw := strings.TrimSpace(parts[i])
			addr, err := netip.ParseAddr(raw)
			if err != nil {
				break
			}
			a := addr.WithZone("").Unmap()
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
	return addr.WithZone("").Unmap(), true
}

func isTrustedProxy(ip netip.Addr, cidrs []netip.Prefix) bool {
	for _, p := range cidrs {
		if p.Contains(ip) {
			return true
		}
	}
	return false
}

// rateLimitKey aggregates IPv6 clients to /64 so a single host cannot evade limits across a /64 subnet.
func rateLimitKey(ip *netip.Addr) string {
	if ip == nil || !ip.IsValid() {
		return "unknown"
	}
	clean := ip.WithZone("").Unmap()
	if clean.Is6() {
		if pfx, err := clean.Prefix(64); err == nil {
			return pfx.Masked().String()
		}
	}
	return clean.String()
}

const (
	rateLimitShards    = 64
	maxBucketsPerShard = 1024
)

type rateShard struct {
	mu      sync.Mutex
	buckets map[string]*rateBucket
}

// RateLimiter implements a sharded bounded-memory per-IP fixed-window rate limiter returning Retry-After on 429.
type RateLimiter struct {
	limit  int
	window time.Duration
	shards [rateLimitShards]rateShard
}

type rateBucket struct {
	count int
	reset time.Time
}

// NewRateLimiter constructs a sharded RateLimiter allowing limit requests per window per client IP.
func NewRateLimiter(limit int, window time.Duration) *RateLimiter {
	rl := &RateLimiter{
		limit:  limit,
		window: window,
	}
	for i := range rl.shards {
		rl.shards[i].buckets = make(map[string]*rateBucket)
	}
	return rl
}

func (rl *RateLimiter) shardFor(key string) *rateShard {
	h := fnv.New32a()
	_, _ = h.Write([]byte(key))
	return &rl.shards[h.Sum32()%rateLimitShards]
}

// Allow returns whether key is permitted and, if denied, seconds until reset.
func (rl *RateLimiter) Allow(key string, now time.Time) (bool, int) {
	if rl.limit <= 0 {
		return true, 0
	}
	sh := rl.shardFor(key)
	sh.mu.Lock()
	defer sh.mu.Unlock()

	b, ok := sh.buckets[key]
	if !ok || now.After(b.reset) {
		if !ok && len(sh.buckets) >= maxBucketsPerShard {
			// Evict expired buckets first; if still full, evict the bucket closest to expiry
			// so a distributed IP flood can never cause a global lockout for legitimate callers.
			for k, v := range sh.buckets {
				if now.After(v.reset) {
					delete(sh.buckets, k)
				}
			}
			if len(sh.buckets) >= maxBucketsPerShard {
				var oldestKey string
				var oldestReset time.Time
				first := true
				for k, v := range sh.buckets {
					if first || v.reset.Before(oldestReset) {
						oldestKey = k
						oldestReset = v.reset
						first = false
					}
				}
				if !first {
					delete(sh.buckets, oldestKey)
				}
			}
		}
		sh.buckets[key] = &rateBucket{count: 1, reset: now.Add(rl.window)}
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
//   - Account Portal API/OAuth routes allow ONLY PUBLIC_ACCOUNT_ORIGIN and PUBLIC_API_ORIGIN (never wildcard *)
//
// Always sets Vary: Origin on CORS-eligible routes (even when Origin is absent) to prevent CDN cache poisoning.
// Returns true if an OPTIONS preflight request was handled directly.
func applyCORS(w http.ResponseWriter, r *http.Request, cfg config.Config) bool {
	cleanPath := path.Clean("/" + r.URL.Path)
	isShareRoute := strings.HasPrefix(cleanPath, "/v2/shared/")
	isPortalRoute := strings.HasPrefix(cleanPath, "/v2/") ||
		strings.HasPrefix(cleanPath, "/oauth/") ||
		strings.HasPrefix(cleanPath, "/.well-known/") ||
		cleanPath == "/bootstrap/redeem" ||
		cleanPath == "/healthz" ||
		cleanPath == "/readyz"

	isDonateRoute := cleanPath == "/v2/billing/donate" || strings.HasPrefix(cleanPath, "/v2/billing/donations/")

	if !isShareRoute && !isPortalRoute && !isDonateRoute {
		return false
	}

	w.Header().Add("Vary", "Origin")

	origin := strings.TrimRight(strings.TrimSpace(r.Header.Get("Origin")), "/")
	if origin == "" && r.Method != http.MethodOptions {
		return false
	}

	shareOrigin := strings.TrimRight(cfg.PublicShareOrigin, "/")
	accountOrigin := strings.TrimRight(cfg.PublicAccountOrigin, "/")
	apiOrigin := strings.TrimRight(cfg.PublicAPIOrigin, "/")

	var allowed bool
	switch {
	case isDonateRoute:
		// Allow public one-time donation calls from the marketing site (qrybase.dev / www.qrybase.dev),
		// account portal, or Cloudflare Pages preview deployments.
		allowed = origin != "" && (origin == "https://qrybase.dev" ||
			origin == "https://www.qrybase.dev" ||
			origin == "https://qrybase.pages.dev" ||
			origin == accountOrigin ||
			origin == apiOrigin ||
			strings.HasSuffix(origin, ".qrybase.pages.dev"))
	case isShareRoute:
		allowed = origin != "" && (origin == shareOrigin ||
			origin == accountOrigin ||
			origin == apiOrigin)
	default:
		allowed = origin != "" && ((accountOrigin != "" && origin == accountOrigin) || (apiOrigin != "" && origin == apiOrigin))
	}

	if allowed {
		w.Header().Set("Access-Control-Allow-Origin", origin)
		if isShareRoute || isDonateRoute {
			w.Header().Set("Access-Control-Allow-Methods", "GET, POST, OPTIONS")
			w.Header().Set("Access-Control-Allow-Headers", "Content-Type, X-Share-Password")
			w.Header().Set("Access-Control-Expose-Headers", "Retry-After")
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

// sanitizeLogPath canonicalizes and redacts raw 43-char capability share tokens in
// `/v2/shared/<token>[/...]` (including non-canonical paths like `/v2/shared//<tok>`,
// `//v2/shared/<tok>`, `/v2/./shared/<tok>`, or traversal segments) so bearer share links
// never appear in HTTP access logs.
func sanitizeLogPath(p string) string {
	const prefix = "/v2/shared/"
	clean := path.Clean("/" + p)
	if !strings.HasPrefix(clean, prefix) {
		return clean
	}
	rest := clean[len(prefix):]
	if rest == "" {
		return clean
	}
	if slash := strings.IndexByte(rest, '/'); slash >= 0 {
		return prefix + "[REDACTED]" + rest[slash:]
	}
	return prefix + "[REDACTED]"
}

// Middleware wraps an http.Handler with structured JSON access logging, baseline security headers,
// strict CORS, and rate limiting.
// Never logs Authorization, DPoP, X-Share-Password, raw share tokens, cookies, or query strings.
func Middleware(logger *slog.Logger, cfg config.Config, limiter *RateLimiter, next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		start := time.Now()
		logPath := sanitizeLogPath(r.URL.Path)
		ip := ExtractClientIP(r, cfg)
		ipKey := "unknown"
		if ip != nil {
			ipKey = ip.String()
		}
		rlKey := rateLimitKey(ip)

		w.Header().Set("X-Content-Type-Options", "nosniff")
		w.Header().Set("X-Frame-Options", "DENY")
		w.Header().Set("Referrer-Policy", "no-referrer")
		w.Header().Set("Cache-Control", "no-store")
		w.Header().Set("Content-Security-Policy", "default-src 'none'; frame-ancestors 'none'")

		rec := &statusRecorder{ResponseWriter: w, status: http.StatusOK}
		if applyCORS(rec, r, cfg) {
			logger.Info("http_request",
				"method", r.Method,
				"path", logPath,
				"status", rec.status,
				"duration_ms", time.Since(start).Milliseconds(),
				"client_ip", ipKey,
			)
			return
		}

		// Never rate-limit liveness/readiness probes or CORS preflight OPTIONS.
		if r.URL.Path != "/healthz" && r.URL.Path != "/readyz" && r.Method != http.MethodOptions {
			if allowed, retryAfter := limiter.Allow(rlKey, start); !allowed {
				rec.Header().Set("Retry-After", strconv.Itoa(retryAfter))
				WriteProblem(rec, http.StatusTooManyRequests, "rate_limited", "Too Many Requests", "Rate limit exceeded; retry after the Retry-After interval.")
				logger.Info("http_request",
					"method", r.Method,
					"path", logPath,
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
			"path", logPath,
			"status", rec.status,
			"duration_ms", time.Since(start).Milliseconds(),
			"client_ip", ipKey,
		)
	})
}
