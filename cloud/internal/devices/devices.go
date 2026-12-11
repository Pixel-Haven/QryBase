// Package devices manages registered client devices and Suite qb1 key-device bindings.
package devices

import (
	"context"
	"crypto/ed25519"
	"encoding/base64"
	"errors"
	"fmt"
	"net/netip"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgconn"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/pixelhaven/qrybase/cloud/internal/api"
	"github.com/pixelhaven/qrybase/cloud/internal/audit"
	"github.com/pixelhaven/qrybase/cloud/internal/config"
)

// Sentinel errors returned by device operations.
var (
	ErrNotFound           = errors.New("device not found")
	ErrDeviceLimitReached = errors.New("account device limit reached")
	ErrInvalidKey         = errors.New("invalid base64url 32-byte public key")
	ErrInvalidInput       = errors.New("invalid device fields")
	ErrConflict           = errors.New("device key or key_device_id is already registered to another active device")
)

func isValidPlatform(p api.Platform) bool {
	switch p {
	case api.Macos, api.Ios, api.Ipados, api.Linux, api.Windows:
		return true
	default:
		return false
	}
}

func mapDevicePGError(err error) error {
	var pgErr *pgconn.PgError
	if errors.As(err, &pgErr) && pgErr.Code == "23505" {
		return ErrConflict
	}
	return err
}

// Service manages device registration, updates, and revocation.
type Service struct {
	pool  *pgxpool.Pool
	cfg   config.Config
	audit *audit.Logger
}

// New constructs a devices Service.
func New(pool *pgxpool.Pool, cfg config.Config, auditLog *audit.Logger) *Service {
	return &Service{pool: pool, cfg: cfg, audit: auditLog}
}

// List returns all active devices for accountID.
func (s *Service) List(ctx context.Context, accountID uuid.UUID) ([]api.Device, error) {
	rows, err := s.pool.Query(ctx, `
		SELECT id, machine_id_hash, install_id, platform, name, app_version, os_version,
		       key_device_id, dsk_public_key, dek_public_key, revoked_at, created_at, last_seen_at
		FROM devices
		WHERE account_id = $1 AND revoked_at IS NULL
		ORDER BY created_at ASC
	`, accountID)
	if err != nil {
		return nil, fmt.Errorf("list devices: %w", err)
	}
	defer rows.Close()

	out := make([]api.Device, 0)
	for rows.Next() {
		d, err := scanDevice(rows)
		if err != nil {
			return nil, err
		}
		out = append(out, d)
	}
	return out, rows.Err()
}

// Register creates or reactivates a device for accountID, enforcing plan device limits in saas mode.
func (s *Service) Register(ctx context.Context, accountID uuid.UUID, req api.RegisterDeviceRequest, ip *netip.Addr) (api.Device, error) {
	if !isValidPlatform(req.Platform) {
		return api.Device{}, fmt.Errorf("%w: unsupported platform %q", ErrInvalidInput, req.Platform)
	}
	if req.InstallId == uuid.Nil {
		return api.Device{}, fmt.Errorf("%w: install_id must be a non-nil UUID", ErrInvalidInput)
	}
	if req.KeyDeviceId != nil && *req.KeyDeviceId == uuid.Nil {
		return api.Device{}, fmt.Errorf("%w: key_device_id must be a non-nil UUID", ErrInvalidInput)
	}
	name := strings.TrimSpace(req.Name)
	if len(name) == 0 || len(name) > 120 || strings.ContainsRune(name, 0) {
		return api.Device{}, fmt.Errorf("%w: name must be 1..120 characters without NUL bytes", ErrInvalidInput)
	}
	machineIDHash := strings.TrimSpace(req.MachineIdHash)
	if len(machineIDHash) < 16 || len(machineIDHash) > 128 || strings.ContainsRune(machineIDHash, 0) {
		return api.Device{}, fmt.Errorf("%w: machine_id_hash must be 16..128 characters without NUL bytes", ErrInvalidInput)
	}
	appVersion := strings.TrimSpace(req.AppVersion)
	if len(appVersion) == 0 || len(appVersion) > 64 || strings.ContainsRune(appVersion, 0) {
		return api.Device{}, fmt.Errorf("%w: app_version must be 1..64 characters without NUL bytes", ErrInvalidInput)
	}
	osVersion := strings.TrimSpace(req.OsVersion)
	if len(osVersion) == 0 || len(osVersion) > 64 || strings.ContainsRune(osVersion, 0) {
		return api.Device{}, fmt.Errorf("%w: os_version must be 1..64 characters without NUL bytes", ErrInvalidInput)
	}
	if err := validateOptionalKey32(req.DskPublicKey); err != nil {
		return api.Device{}, err
	}
	if err := validateOptionalKey32(req.DekPublicKey); err != nil {
		return api.Device{}, err
	}

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return api.Device{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	// Serialize device registration per account with FOR NO KEY UPDATE (compatible with FK FOR KEY SHARE locks).
	if _, err := tx.Exec(ctx, `SELECT id FROM accounts WHERE id = $1 FOR NO KEY UPDATE`, accountID); err != nil {
		return api.Device{}, err
	}

	var existingID uuid.UUID
	var existingMachineIDHash string
	var existingPlatform string
	var existingRevoked *time.Time
	err = tx.QueryRow(ctx, `
		SELECT id, machine_id_hash, platform, revoked_at
		FROM devices
		WHERE account_id = $1 AND install_id = $2
	`, accountID, req.InstallId).Scan(&existingID, &existingMachineIDHash, &existingPlatform, &existingRevoked)

	isNewActive := errors.Is(err, pgx.ErrNoRows) || existingRevoked != nil
	if err != nil && !errors.Is(err, pgx.ErrNoRows) {
		return api.Device{}, err
	}
	if !isNewActive && (existingMachineIDHash != machineIDHash || existingPlatform != string(req.Platform)) {
		return api.Device{}, fmt.Errorf("%w: install_id is already bound to an active device on another machine or platform", ErrConflict)
	}

	if isNewActive {
		if maxDev := s.cfg.MaxDevicesPerAccount(); maxDev != nil {
			var activeCount int
			if err := tx.QueryRow(ctx, `
				SELECT COUNT(*) FROM devices WHERE account_id = $1 AND revoked_at IS NULL
			`, accountID).Scan(&activeCount); err != nil {
				return api.Device{}, err
			}
			if activeCount >= *maxDev {
				return api.Device{}, ErrDeviceLimitReached
			}
		}
	}

	row := tx.QueryRow(ctx, `
		INSERT INTO devices (
			account_id, machine_id_hash, install_id, platform, name, app_version, os_version,
			key_device_id, dsk_public_key, dek_public_key, revoked_at, last_seen_at
		) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, NULL, NOW())
		ON CONFLICT (account_id, install_id) DO UPDATE
		SET machine_id_hash = EXCLUDED.machine_id_hash,
		    platform        = EXCLUDED.platform,
		    name            = EXCLUDED.name,
		    app_version     = EXCLUDED.app_version,
		    os_version      = EXCLUDED.os_version,
		    key_device_id   = COALESCE(EXCLUDED.key_device_id, devices.key_device_id),
		    dsk_public_key  = COALESCE(EXCLUDED.dsk_public_key, devices.dsk_public_key),
		    dek_public_key  = COALESCE(EXCLUDED.dek_public_key, devices.dek_public_key),
		    revoked_at      = NULL,
		    last_seen_at    = NOW()
		RETURNING id, machine_id_hash, install_id, platform, name, app_version, os_version,
		          key_device_id, dsk_public_key, dek_public_key, revoked_at, created_at, last_seen_at
	`, accountID, machineIDHash, req.InstallId, string(req.Platform),
		name, appVersion, osVersion,
		req.KeyDeviceId, req.DskPublicKey, req.DekPublicKey)

	dev, err := scanDevice(row)
	if err != nil {
		return api.Device{}, fmt.Errorf("upsert device: %w", mapDevicePGError(err))
	}
	if err := tx.Commit(ctx); err != nil {
		return api.Device{}, err
	}

	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &accountID,
		ActorDeviceID:  &dev.DeviceId,
		Action:         "device.registered",
		TargetType:     "device",
		TargetID:       dev.DeviceId.String(),
		Metadata:       map[string]any{"platform": dev.Platform},
		IP:             ip,
	})
	return dev, nil
}

// Update updates mutable metadata or Suite qb1 device public keys.
func (s *Service) Update(ctx context.Context, accountID, deviceID uuid.UUID, req api.UpdateDeviceRequest, ip *netip.Addr) (api.Device, error) {
	if req.KeyDeviceId != nil && *req.KeyDeviceId == uuid.Nil {
		return api.Device{}, fmt.Errorf("%w: key_device_id must be a non-nil UUID", ErrInvalidInput)
	}
	var trimmedName *string
	if req.Name != nil {
		n := strings.TrimSpace(*req.Name)
		if len(n) == 0 || len(n) > 120 || strings.ContainsRune(n, 0) {
			return api.Device{}, fmt.Errorf("%w: name must be 1..120 characters without NUL bytes", ErrInvalidInput)
		}
		trimmedName = &n
	}
	var trimmedAppVer *string
	if req.AppVersion != nil {
		v := strings.TrimSpace(*req.AppVersion)
		if len(v) == 0 || len(v) > 64 || strings.ContainsRune(v, 0) {
			return api.Device{}, fmt.Errorf("%w: app_version must be 1..64 characters without NUL bytes", ErrInvalidInput)
		}
		trimmedAppVer = &v
	}
	var trimmedOSVer *string
	if req.OsVersion != nil {
		v := strings.TrimSpace(*req.OsVersion)
		if len(v) == 0 || len(v) > 64 || strings.ContainsRune(v, 0) {
			return api.Device{}, fmt.Errorf("%w: os_version must be 1..64 characters without NUL bytes", ErrInvalidInput)
		}
		trimmedOSVer = &v
	}
	if err := validateOptionalKey32(req.DskPublicKey); err != nil {
		return api.Device{}, err
	}
	if err := validateOptionalKey32(req.DekPublicKey); err != nil {
		return api.Device{}, err
	}

	row := s.pool.QueryRow(ctx, `
		UPDATE devices
		SET name           = COALESCE($3, name),
		    app_version    = COALESCE($4, app_version),
		    os_version     = COALESCE($5, os_version),
		    key_device_id  = COALESCE($6, key_device_id),
		    dsk_public_key = COALESCE($7, dsk_public_key),
		    dek_public_key = COALESCE($8, dek_public_key),
		    last_seen_at   = NOW()
		WHERE id = $1 AND account_id = $2 AND revoked_at IS NULL
		RETURNING id, machine_id_hash, install_id, platform, name, app_version, os_version,
		          key_device_id, dsk_public_key, dek_public_key, revoked_at, created_at, last_seen_at
	`, deviceID, accountID, trimmedName, trimmedAppVer, trimmedOSVer,
		req.KeyDeviceId, req.DskPublicKey, req.DekPublicKey)

	dev, err := scanDevice(row)
	if errors.Is(err, pgx.ErrNoRows) {
		return api.Device{}, ErrNotFound
	}
	if err != nil {
		return api.Device{}, fmt.Errorf("update device: %w", mapDevicePGError(err))
	}
	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &accountID,
		Action:         "device.updated",
		TargetType:     "device",
		TargetID:       deviceID.String(),
		Metadata: map[string]any{
			"keys_updated": req.DskPublicKey != nil || req.DekPublicKey != nil || req.KeyDeviceId != nil,
		},
		IP: ip,
	})
	return dev, nil
}

// Revoke revokes an active device belonging to accountID and cleans up any stop-state records.
func (s *Service) Revoke(ctx context.Context, accountID, deviceID uuid.UUID, ip *netip.Addr) error {
	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	tag, err := tx.Exec(ctx, `
		UPDATE devices
		SET revoked_at = NOW(), key_device_id = NULL, dsk_public_key = NULL, dek_public_key = NULL
		WHERE id = $1 AND account_id = $2 AND revoked_at IS NULL
	`, deviceID, accountID)
	if err != nil {
		return err
	}
	if tag.RowsAffected() == 0 {
		return ErrNotFound
	}
	if _, err := tx.Exec(ctx, `DELETE FROM sync_stopped_devices WHERE device_id = $1`, deviceID); err != nil {
		return err
	}
	if err := tx.Commit(ctx); err != nil {
		return err
	}
	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &accountID,
		Action:         "device.revoked",
		TargetType:     "device",
		TargetID:       deviceID.String(),
		IP:             ip,
	})
	return nil
}

// RevokeCurrentKeyDevice removes E2EE key-device keys on explicit Sign Out (`DELETE /v2/sync/key-device`).
func (s *Service) RevokeCurrentKeyDevice(ctx context.Context, accountID, deviceID uuid.UUID, ip *netip.Addr) error {
	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	tag, err := tx.Exec(ctx, `
		UPDATE devices
		SET key_device_id = NULL, dsk_public_key = NULL, dek_public_key = NULL, last_seen_at = NOW()
		WHERE id = $1 AND account_id = $2 AND revoked_at IS NULL
	`, deviceID, accountID)
	if err != nil {
		return err
	}
	if tag.RowsAffected() == 0 {
		return ErrNotFound
	}
	if _, err := tx.Exec(ctx, `DELETE FROM sync_stopped_devices WHERE device_id = $1`, deviceID); err != nil {
		return err
	}
	if err := tx.Commit(ctx); err != nil {
		return err
	}
	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &accountID,
		ActorDeviceID:  &deviceID,
		Action:         "sync.key_device_revoked",
		TargetType:     "device",
		TargetID:       deviceID.String(),
		IP:             ip,
	})
	return nil
}

// GetActive fetches an active device owned by accountID.
func (s *Service) GetActive(ctx context.Context, accountID, deviceID uuid.UUID) (api.Device, error) {
	row := s.pool.QueryRow(ctx, `
		SELECT id, machine_id_hash, install_id, platform, name, app_version, os_version,
		       key_device_id, dsk_public_key, dek_public_key, revoked_at, created_at, last_seen_at
		FROM devices
		WHERE id = $1 AND account_id = $2 AND revoked_at IS NULL
	`, deviceID, accountID)
	dev, err := scanDevice(row)
	if errors.Is(err, pgx.ErrNoRows) {
		return api.Device{}, ErrNotFound
	}
	return dev, err
}

func validateOptionalKey32(k *string) error {
	if k == nil {
		return nil
	}
	if len(*k) != 43 {
		return ErrInvalidKey
	}
	raw, err := base64.RawURLEncoding.Strict().DecodeString(*k)
	if err != nil || len(raw) != ed25519.PublicKeySize {
		return ErrInvalidKey
	}
	allZero := true
	for _, b := range raw {
		if b != 0 {
			allZero = false
			break
		}
	}
	if allZero {
		return ErrInvalidKey
	}
	return nil
}

type rowScanner interface {
	Scan(dest ...any) error
}

func scanDevice(r rowScanner) (api.Device, error) {
	var (
		dev      api.Device
		platform string
	)
	err := r.Scan(
		&dev.DeviceId, &dev.MachineIdHash, &dev.InstallId, &platform,
		&dev.Name, &dev.AppVersion, &dev.OsVersion,
		&dev.KeyDeviceId, &dev.DskPublicKey, &dev.DekPublicKey,
		&dev.RevokedAt, &dev.CreatedAt, &dev.LastSeenAt,
	)
	if err != nil {
		return api.Device{}, err
	}
	dev.Platform = api.Platform(platform)
	dev.CreatedAt = dev.CreatedAt.UTC()
	dev.LastSeenAt = dev.LastSeenAt.UTC()
	return dev, nil
}
