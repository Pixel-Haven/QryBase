// Package audit records append-only security and compliance audit events.
package audit

import (
	"bytes"
	"context"
	"encoding/json"
	"log/slog"
	"net/netip"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5/pgxpool"
)

// Event describes a single immutable audit log entry.
type Event struct {
	ActorAccountID *uuid.UUID
	ActorDeviceID  *uuid.UUID
	Action         string
	TargetType     string
	TargetID       string
	Metadata       map[string]any
	IP             *netip.Addr
}

// Logger writes audit events into PostgreSQL.
type Logger struct {
	pool   *pgxpool.Pool
	logger *slog.Logger
}

// New constructs an audit Logger backed by pgxpool.
func New(pool *pgxpool.Pool, log ...*slog.Logger) *Logger {
	var l *slog.Logger
	if len(log) > 0 && log[0] != nil {
		l = log[0]
	} else {
		l = slog.Default()
	}
	return &Logger{pool: pool, logger: l}
}

var redactedKeys = []string{
	"password",
	"passwd",
	"passphrase",
	"secret",
	"token",
	"privatekey",
	"sshkey",
	"signingkey",
	"apikey",
	"accesskey",
	"recoverykey",
	"authorization",
	"bearer",
	"credential",
}

func normalizeAuditKey(key string) string {
	var b strings.Builder
	b.Grow(len(key))
	for _, r := range key {
		if r >= 0xFF01 && r <= 0xFF5E {
			r -= 0xFEE0
		}
		if r >= 'A' && r <= 'Z' {
			r += 'a' - 'A'
		}
		if (r >= 'a' && r <= 'z') || (r >= '0' && r <= '9') {
			b.WriteRune(r)
		}
	}
	return b.String()
}

func sanitizeMetadata(val any) any {
	switch v := val.(type) {
	case map[string]any:
		out := make(map[string]any, len(v))
		for k, child := range v {
			exact := strings.ToLower(strings.TrimSpace(k))
			// Allow benign boolean indicators while redacting any non-boolean or secret/token values.
			_, isBool := child.(bool)
			isAllowedBool := isBool && (exact == "password_protected" || exact == "password_changed" || exact == "password_sync" || exact == "password_sync_enabled")
			redact := false
			if !isAllowedBool {
				norm := normalizeAuditKey(k)
				for _, sub := range redactedKeys {
					if strings.Contains(norm, sub) {
						redact = true
						break
					}
				}
			}
			if redact {
				out[k] = "[REDACTED]"
			} else {
				out[k] = sanitizeMetadata(child)
			}
		}
		return out
	case []any:
		out := make([]any, len(v))
		for i, item := range v {
			out[i] = sanitizeMetadata(item)
		}
		return out
	default:
		return val
	}
}

// Record persists an audit event without logging secrets or credentials,
// surviving caller request cancellation via a bounded detached context.
func (l *Logger) Record(ctx context.Context, ev Event) error {
	meta := ev.Metadata
	if meta == nil {
		meta = map[string]any{}
	}
	// Normalize arbitrary nested Go maps, slices, and structs through JSON before redaction
	// so typed values (e.g. map[string]string, structs) can never bypass sanitizeMetadata.
	rawJSON, err := json.Marshal(meta)
	if err != nil {
		l.logger.Error("audit_marshal_failed", "action", ev.Action, "error", err.Error())
		return err
	}
	dec := json.NewDecoder(bytes.NewReader(rawJSON))
	dec.UseNumber()
	var normalized any
	if err := dec.Decode(&normalized); err != nil {
		l.logger.Error("audit_normalize_failed", "action", ev.Action, "error", err.Error())
		return err
	}
	safeMeta := sanitizeMetadata(normalized)
	metaJSON, err := json.Marshal(safeMeta)
	if err != nil {
		l.logger.Error("audit_marshal_failed", "action", ev.Action, "error", err.Error())
		return err
	}
	var ipStr *string
	if ev.IP != nil && ev.IP.IsValid() {
		// Strip IPv6 zone identifiers (e.g. %en0) so PostgreSQL `::inet` cast never fails.
		clean := ev.IP.WithZone("").Unmap().String()
		ipStr = &clean
	}

	writeCtx, cancel := context.WithTimeout(context.WithoutCancel(ctx), 5*time.Second)
	defer cancel()

	_, err = l.pool.Exec(writeCtx, `
		INSERT INTO audit_events (actor_account_id, actor_device_id, action, target_type, target_id, metadata, ip_addr)
		VALUES ($1, $2, $3, $4, $5, $6::jsonb, $7::inet)
	`, ev.ActorAccountID, ev.ActorDeviceID, ev.Action, ev.TargetType, ev.TargetID, metaJSON, ipStr)
	if err != nil {
		l.logger.Error("audit_insert_failed", "action", ev.Action, "target_type", ev.TargetType, "error", err.Error())
	}
	return err
}
