// Package audit records append-only security and compliance audit events.
package audit

import (
	"context"
	"encoding/json"
	"net/netip"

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
	pool *pgxpool.Pool
}

// New constructs an audit Logger backed by pgxpool.
func New(pool *pgxpool.Pool) *Logger {
	return &Logger{pool: pool}
}

// Record persists an audit event without logging secrets or credentials.
func (l *Logger) Record(ctx context.Context, ev Event) error {
	meta := ev.Metadata
	if meta == nil {
		meta = map[string]any{}
	}
	metaJSON, err := json.Marshal(meta)
	if err != nil {
		return err
	}
	var ipStr *string
	if ev.IP != nil && ev.IP.IsValid() {
		s := ev.IP.String()
		ipStr = &s
	}

	_, err = l.pool.Exec(ctx, `
		INSERT INTO audit_events (actor_account_id, actor_device_id, action, target_type, target_id, metadata, ip_addr)
		VALUES ($1, $2, $3, $4, $5, $6::jsonb, $7::inet)
	`, ev.ActorAccountID, ev.ActorDeviceID, ev.Action, ev.TargetType, ev.TargetID, metaJSON, ipStr)
	return err
}
