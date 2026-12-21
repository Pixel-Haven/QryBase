// Package sync implements QryBase's zero-knowledge E2EE Sync API (/v2/sync/*):
// scope discovery with ETag/304, consistent snapshot & delta cursor pulls,
// transactional OCC + RFC 7396 merge patch pushes, 24h Idempotency-Key replay,
// server-side plaintext secret-key rejection, SAS key.request TTLs, and stop states.
package sync

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"net/netip"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/pixelhaven/qrybase/cloud/internal/api"
	"github.com/pixelhaven/qrybase/cloud/internal/audit"
	"github.com/pixelhaven/qrybase/cloud/internal/config"
	qbcrypto "github.com/pixelhaven/qrybase/cloud/internal/crypto"
)

// E2EE sync engine payload, polling, and TTL limits.
const (
	MaxChangesPerPush           = 500
	MaxRecordBytes              = 262_144   // 256 KiB
	MaxBodyBytes                = 4_194_304 // 4 MiB
	PollIntervalSeconds         = 60
	IdempotencyRetentionSeconds = 86_400 // 24 hours
	KeyRequestTTL               = 10 * time.Minute
)

// Sentinel errors returned by sync engine operations.
var (
	ErrNotFound            = errors.New("sync scope not found")
	ErrForbidden           = errors.New("not authorized for this sync scope")
	ErrCursorExpired       = errors.New("sync cursor is expired or belongs to an older epoch")
	ErrEpochMismatch       = errors.New("sync push epoch does not match server scope epoch")
	ErrIdempotencyConflict = errors.New("Idempotency-Key reused with different request payload")
	ErrInvalidRequest      = errors.New("invalid sync request")
	ErrDeviceRevoked       = errors.New("device has been revoked")
)

var allowedKinds = map[string]bool{
	"connection":      true,
	"folder":          true,
	"tag":             true,
	"profile":         true,
	"setting":         true,
	"saved_query":     true,
	"query_history":   true,
	"secret_envelope": true,
	"key.account":     true,
	"key.device":      true,
	"key.scope":       true,
	"key.ring":        true,
	"key.request":     true,
	"key.nonce":       true,
	"key.reveal":      true,
	"key.grant":       true,
}

var createOnlyKinds = map[string]bool{
	"query_history": true,
	"key.ring":      true,
	"key.request":   true,
	"key.nonce":     true,
	"key.reveal":    true,
}

type opaqueCursor struct {
	Mode      string `json:"m"` // "snap" or "delta"
	Scope     string `json:"s"`
	Epoch     int64  `json:"e"`
	HWM       int64  `json:"h,omitempty"`
	AfterKind string `json:"k,omitempty"`
	AfterID   string `json:"i,omitempty"`
	Rev       int64  `json:"r,omitempty"`
}

// Service serves all /v2/sync/* operations.
type Service struct {
	pool  *pgxpool.Pool
	cfg   config.Config
	audit *audit.Logger
}

// New constructs a sync Service.
func New(pool *pgxpool.Pool, cfg config.Config, auditLog *audit.Logger) *Service {
	return &Service{pool: pool, cfg: cfg, audit: auditLog}
}

// ListScopes lists all readable scopes for accountID and computes a deterministic ETag.
func (s *Service) ListScopes(ctx context.Context, accountID uuid.UUID, deviceID *uuid.UUID) (api.SyncScopesResponse, string, error) {
	// Ensure personal and history scopes exist.
	for _, st := range []string{"personal", "history"} {
		if _, err := s.pool.Exec(ctx, `
			INSERT INTO sync_scopes (scope_type, owner_id, epoch, epoch_revision, head_revision)
			VALUES ($1, $2, 1, 1, 0)
			ON CONFLICT (scope_type, owner_id) DO NOTHING
		`, st, accountID); err != nil {
			return api.SyncScopesResponse{}, "", err
		}
	}

	scopes := make([]api.SyncScopeDescriptor, 0, 4)

	rows, err := s.pool.Query(ctx, `
		SELECT scope_type, epoch, head_revision
		FROM sync_scopes
		WHERE owner_id = $1 AND scope_type IN ('personal', 'history')
		ORDER BY scope_type ASC
	`, accountID)
	if err != nil {
		return api.SyncScopesResponse{}, "", err
	}
	defer rows.Close()

	for rows.Next() {
		var st string
		var epoch, head int64
		if err := rows.Scan(&st, &epoch, &head); err != nil {
			return api.SyncScopesResponse{}, "", err
		}
		scopes = append(scopes, api.SyncScopeDescriptor{
			Scope:     st,
			ScopeType: api.SyncScopeType(st),
			Role:      api.Owner,
			Epoch:     epoch,
			Horizon:   head,
			Stopped:   false,
		})
	}
	if err := rows.Err(); err != nil {
		return api.SyncScopesResponse{}, "", err
	}

	teamRows, err := s.pool.Query(ctx, `
		SELECT t.id, tm.role, sc.epoch, sc.head_revision,
		       EXISTS(
		           SELECT 1
		           FROM sync_stopped_devices sd
		           JOIN devices d
		             ON d.id = sd.device_id
		            AND d.revoked_at IS NULL
		            AND d.dsk_public_key IS NOT NULL
		           WHERE sd.team_id = t.id AND sd.account_id = $1
		             AND ($2::uuid IS NULL OR sd.device_id = $2)
		       ) AS stopped
		FROM team_members tm
		JOIN teams t ON t.id = tm.team_id
		JOIN sync_scopes sc ON sc.scope_type = 'team' AND sc.owner_id = t.id
		WHERE tm.account_id = $1
		ORDER BY t.created_at ASC
	`, accountID, deviceID)
	if err != nil {
		return api.SyncScopesResponse{}, "", err
	}
	defer teamRows.Close()

	for teamRows.Next() {
		var teamID uuid.UUID
		var role string
		var epoch, head int64
		var stopped bool
		if err := teamRows.Scan(&teamID, &role, &epoch, &head, &stopped); err != nil {
			return api.SyncScopesResponse{}, "", err
		}
		tid := teamID
		scopes = append(scopes, api.SyncScopeDescriptor{
			Scope:     "team:" + teamID.String(),
			ScopeType: api.SyncScopeTypeTeam,
			TeamId:    &tid,
			Role:      api.TeamRole(role),
			Epoch:     epoch,
			Horizon:   head,
			Stopped:   stopped,
		})
	}
	if err := teamRows.Err(); err != nil {
		return api.SyncScopesResponse{}, "", err
	}

	orgRows, err := s.pool.Query(ctx, `
		SELECT o.id, om.role, sc.epoch, sc.head_revision,
		       EXISTS(
		           SELECT 1
		           FROM sync_stopped_org_devices sd
		           JOIN devices d
		             ON d.id = sd.device_id
		            AND d.revoked_at IS NULL
		            AND d.dsk_public_key IS NOT NULL
		           WHERE sd.organization_id = o.id AND sd.account_id = $1
		             AND ($2::uuid IS NULL OR sd.device_id = $2)
		       ) AS stopped
		FROM organization_members om
		JOIN organizations o ON o.id = om.organization_id
		JOIN sync_scopes sc ON sc.scope_type = 'org' AND sc.owner_id = o.id
		WHERE om.account_id = $1
		ORDER BY o.created_at ASC
	`, accountID, deviceID)
	if err != nil {
		return api.SyncScopesResponse{}, "", err
	}
	defer orgRows.Close()

	for orgRows.Next() {
		var orgID uuid.UUID
		var role string
		var epoch, head int64
		var stopped bool
		if err := orgRows.Scan(&orgID, &role, &epoch, &head, &stopped); err != nil {
			return api.SyncScopesResponse{}, "", err
		}
		oid := orgID
		scopes = append(scopes, api.SyncScopeDescriptor{
			Scope:     "org:" + orgID.String(),
			ScopeType: api.SyncScopeType("org"),
			TeamId:    &oid,
			Role:      api.TeamRole(role),
			Epoch:     epoch,
			Horizon:   head,
			Stopped:   stopped,
		})
	}
	if err := orgRows.Err(); err != nil {
		return api.SyncScopesResponse{}, "", err
	}

	resp := api.SyncScopesResponse{
		Scopes: scopes,
		Limits: api.SyncLimits{
			MaxChangesPerPush: MaxChangesPerPush,
			MaxRecordBytes:    MaxRecordBytes,
			MaxBodyBytes:      MaxBodyBytes,
		},
		PollIntervalSeconds:         PollIntervalSeconds,
		IdempotencyRetentionSeconds: IdempotencyRetentionSeconds,
		Policies: api.SyncPolicies{
			PasswordSync: s.cfg.PasswordSync,
			HistorySync:  s.cfg.HistorySync,
		},
	}

	encoded, err := json.Marshal(resp)
	if err != nil {
		return api.SyncScopesResponse{}, "", err
	}
	etag := fmt.Sprintf(`"%s"`, qbcrypto.SHA256Hex(encoded)[:32])
	return resp, etag, nil
}

type resolvedScope struct {
	ID                  uuid.UUID
	CanonicalName       string
	ScopeType           string
	Role                api.TeamRole
	Epoch               int64
	EpochRevision       int64
	HeadRevision        int64
	PasswordSyncEnabled bool
}

func (s *Service) resolveScope(ctx context.Context, accountID uuid.UUID, scopeParam string) (resolvedScope, error) {
	switch {
	case scopeParam == "personal" || scopeParam == "history":
		var rs resolvedScope
		err := s.pool.QueryRow(ctx, `
			SELECT id, scope_type, epoch, epoch_revision, head_revision
			FROM sync_scopes
			WHERE scope_type = $1 AND owner_id = $2
		`, scopeParam, accountID).Scan(&rs.ID, &rs.ScopeType, &rs.Epoch, &rs.EpochRevision, &rs.HeadRevision)
		if errors.Is(err, pgx.ErrNoRows) {
			if _, insErr := s.pool.Exec(ctx, `
				INSERT INTO sync_scopes (scope_type, owner_id, epoch, epoch_revision, head_revision)
				VALUES ($1, $2, 1, 1, 0)
				ON CONFLICT (scope_type, owner_id) DO NOTHING
			`, scopeParam, accountID); insErr != nil {
				return resolvedScope{}, insErr
			}
			err = s.pool.QueryRow(ctx, `
				SELECT id, scope_type, epoch, epoch_revision, head_revision
				FROM sync_scopes
				WHERE scope_type = $1 AND owner_id = $2
			`, scopeParam, accountID).Scan(&rs.ID, &rs.ScopeType, &rs.Epoch, &rs.EpochRevision, &rs.HeadRevision)
		}
		if err != nil {
			return resolvedScope{}, err
		}
		rs.CanonicalName = scopeParam
		rs.Role = api.Owner
		rs.PasswordSyncEnabled = s.cfg.PasswordSync
		return rs, nil

	case strings.HasPrefix(scopeParam, "team:"):
		rawID := strings.TrimPrefix(scopeParam, "team:")
		teamID, err := uuid.Parse(rawID)
		if err != nil {
			return resolvedScope{}, ErrNotFound
		}
		var rs resolvedScope
		var role string
		var teamPasswordSync bool
		err = s.pool.QueryRow(ctx, `
			SELECT sc.id, sc.scope_type, sc.epoch, sc.epoch_revision, sc.head_revision, tm.role, t.password_sync_enabled
			FROM teams t
			JOIN sync_scopes sc ON sc.scope_type = 'team' AND sc.owner_id = t.id
			JOIN team_members tm ON tm.team_id = t.id AND tm.account_id = $2
			WHERE t.id = $1
		`, teamID, accountID).Scan(&rs.ID, &rs.ScopeType, &rs.Epoch, &rs.EpochRevision, &rs.HeadRevision, &role, &teamPasswordSync)
		if errors.Is(err, pgx.ErrNoRows) {
			return resolvedScope{}, ErrNotFound
		}
		if err != nil {
			return resolvedScope{}, err
		}
		rs.CanonicalName = "team:" + teamID.String()
		rs.Role = api.TeamRole(role)
		rs.PasswordSyncEnabled = s.cfg.PasswordSync && teamPasswordSync
		return rs, nil

	case strings.HasPrefix(scopeParam, "org:"):
		rawID := strings.TrimPrefix(scopeParam, "org:")
		orgID, err := uuid.Parse(rawID)
		if err != nil {
			return resolvedScope{}, ErrNotFound
		}
		var rs resolvedScope
		var role string
		var orgPasswordSync bool
		err = s.pool.QueryRow(ctx, `
			SELECT sc.id, sc.scope_type, sc.epoch, sc.epoch_revision, sc.head_revision, om.role, o.password_sync_enabled
			FROM organizations o
			JOIN sync_scopes sc ON sc.scope_type = 'org' AND sc.owner_id = o.id
			JOIN organization_members om ON om.organization_id = o.id AND om.account_id = $2
			WHERE o.id = $1
		`, orgID, accountID).Scan(&rs.ID, &rs.ScopeType, &rs.Epoch, &rs.EpochRevision, &rs.HeadRevision, &role, &orgPasswordSync)
		if errors.Is(err, pgx.ErrNoRows) {
			return resolvedScope{}, ErrNotFound
		}
		if err != nil {
			return resolvedScope{}, err
		}
		rs.CanonicalName = "org:" + orgID.String()
		rs.Role = api.TeamRole(role)
		rs.PasswordSyncEnabled = s.cfg.PasswordSync && orgPasswordSync
		return rs, nil

	default:
		return resolvedScope{}, ErrNotFound
	}
}

// PullChanges returns a consistent snapshot page (when cursor is empty) or monotonic delta page.
func (s *Service) PullChanges(ctx context.Context, accountID uuid.UUID, scopeParam, cursorRaw string, limit int) (api.SyncPullResponse, error) {
	if limit <= 0 {
		limit = 200
	}
	if limit > MaxChangesPerPush {
		limit = MaxChangesPerPush
	}

	sc, err := s.resolveScope(ctx, accountID, scopeParam)
	if err != nil {
		return api.SyncPullResponse{}, err
	}

	if cursorRaw == "" {
		return s.pullSnapshotPage(ctx, sc, sc.HeadRevision, "", "", limit)
	}

	cur, err := decodeCursor(cursorRaw)
	if err != nil || cur.Scope != sc.CanonicalName || cur.Epoch != sc.Epoch {
		return api.SyncPullResponse{}, ErrCursorExpired
	}

	switch cur.Mode {
	case "snap":
		if cur.HWM < 0 || cur.HWM < sc.EpochRevision-1 || cur.HWM > sc.HeadRevision {
			return api.SyncPullResponse{}, ErrCursorExpired
		}
		return s.pullSnapshotPage(ctx, sc, cur.HWM, cur.AfterKind, cur.AfterID, limit)
	case "delta":
		if cur.Rev < sc.EpochRevision-1 || cur.Rev > sc.HeadRevision {
			return api.SyncPullResponse{}, ErrCursorExpired
		}
		return s.pullDeltaPage(ctx, sc, cur.Rev, limit)
	default:
		return api.SyncPullResponse{}, ErrCursorExpired
	}
}

func (s *Service) pullSnapshotPage(ctx context.Context, sc resolvedScope, hwm int64, afterKind, afterID string, limit int) (api.SyncPullResponse, error) {
	rows, err := s.pool.Query(ctx, `
		SELECT kind, record_id, version, revision, fields, deleted_at, updated_by, updated_device, updated_at
		FROM sync_records
		WHERE scope_id = $1
		  AND revision <= $2
		  AND deleted_at IS NULL
		  AND (expires_at IS NULL OR expires_at > NOW())
		  AND ($3 = '' OR (kind, record_id) > ($3, $4))
		ORDER BY kind ASC, record_id ASC
		LIMIT $5
	`, sc.ID, hwm, afterKind, afterID, limit+1)
	if err != nil {
		return api.SyncPullResponse{}, err
	}
	defer rows.Close()

	records, hasMore, err := scanSyncRecords(rows, limit)
	if err != nil {
		return api.SyncPullResponse{}, err
	}

	var nextCur opaqueCursor
	if hasMore {
		last := records[len(records)-1]
		nextCur = opaqueCursor{
			Mode:      "snap",
			Scope:     sc.CanonicalName,
			Epoch:     sc.Epoch,
			HWM:       hwm,
			AfterKind: last.Kind,
			AfterID:   last.RecordId,
		}
	} else {
		nextCur = opaqueCursor{
			Mode:  "delta",
			Scope: sc.CanonicalName,
			Epoch: sc.Epoch,
			Rev:   hwm,
		}
	}

	return api.SyncPullResponse{
		Scope:             sc.CanonicalName,
		Epoch:             sc.Epoch,
		HighWaterRevision: hwm,
		NextCursor:        encodeCursor(nextCur),
		HasMore:           hasMore,
		Changes:           records,
	}, nil
}

func (s *Service) pullDeltaPage(ctx context.Context, sc resolvedScope, afterRev int64, limit int) (api.SyncPullResponse, error) {
	rows, err := s.pool.Query(ctx, `
		SELECT kind, record_id, version, revision, fields, deleted_at, updated_by, updated_device, updated_at
		FROM sync_records
		WHERE scope_id = $1
		  AND revision > $2
		  AND (expires_at IS NULL OR expires_at > NOW())
		ORDER BY revision ASC
		LIMIT $3
	`, sc.ID, afterRev, limit+1)
	if err != nil {
		return api.SyncPullResponse{}, err
	}
	defer rows.Close()

	records, hasMore, err := scanSyncRecords(rows, limit)
	if err != nil {
		return api.SyncPullResponse{}, err
	}

	nextRev := afterRev
	if len(records) > 0 {
		nextRev = records[len(records)-1].Revision
	} else if sc.HeadRevision > nextRev {
		nextRev = sc.HeadRevision
	}
	hwm := sc.HeadRevision
	if nextRev > hwm {
		hwm = nextRev
	}

	nextCur := opaqueCursor{
		Mode:  "delta",
		Scope: sc.CanonicalName,
		Epoch: sc.Epoch,
		Rev:   nextRev,
	}

	return api.SyncPullResponse{
		Scope:             sc.CanonicalName,
		Epoch:             sc.Epoch,
		HighWaterRevision: hwm,
		NextCursor:        encodeCursor(nextCur),
		HasMore:           hasMore,
		Changes:           records,
	}, nil
}

// PushChanges applies a batch of OCC merge-patch or tombstone-delete mutations atomically.
func (s *Service) PushChanges(
	ctx context.Context,
	accountID, deviceID uuid.UUID,
	scopeParam, idempotencyKey string,
	rawBody []byte,
	req api.SyncPushRequest,
	ip *netip.Addr,
) (api.SyncPushResponse, error) {
	if len(idempotencyKey) < 8 || len(idempotencyKey) > 128 {
		return api.SyncPushResponse{}, fmt.Errorf("%w: Idempotency-Key header must be 8..128 characters", ErrInvalidRequest)
	}
	for i := 0; i < len(idempotencyKey); i++ {
		if idempotencyKey[i] < 0x21 || idempotencyKey[i] > 0x7E {
			return api.SyncPushResponse{}, fmt.Errorf("%w: Idempotency-Key header must contain only printable ASCII characters", ErrInvalidRequest)
		}
	}
	if len(req.Changes) == 0 || len(req.Changes) > MaxChangesPerPush {
		return api.SyncPushResponse{}, fmt.Errorf("%w: changes batch must contain 1..%d items", ErrInvalidRequest, MaxChangesPerPush)
	}
	seenKeys := make(map[string]struct{}, len(req.Changes))
	for _, item := range req.Changes {
		if item.BaseVersion < 0 {
			return api.SyncPushResponse{}, fmt.Errorf("%w: base_version must be >= 0", ErrInvalidRequest)
		}
		k := item.Kind + "\x00" + item.RecordId
		if _, dup := seenKeys[k]; dup {
			return api.SyncPushResponse{}, fmt.Errorf("%w: duplicate (kind, record_id) %q/%q in single push batch", ErrInvalidRequest, item.Kind, item.RecordId)
		}
		seenKeys[k] = struct{}{}
	}

	sc, err := s.resolveScope(ctx, accountID, scopeParam)
	if err != nil {
		return api.SyncPushResponse{}, err
	}
	if sc.Role == api.Viewer {
		return api.SyncPushResponse{}, ErrForbidden
	}

	reqHash := qbcrypto.SHA256Hex(rawBody)

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return api.SyncPushResponse{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	// Lock the scope row so revisions are strictly monotonic and OCC is linearizable.
	if err := tx.QueryRow(ctx, `
		SELECT epoch, epoch_revision, head_revision
		FROM sync_scopes
		WHERE id = $1
		FOR UPDATE
	`, sc.ID).Scan(&sc.Epoch, &sc.EpochRevision, &sc.HeadRevision); err != nil {
		return api.SyncPushResponse{}, err
	}

	// Lock in strict global acyclic order:
	// `sync_scopes (FOR UPDATE)` -> `team_members/organization_members (FOR SHARE)` -> `devices (FOR SHARE)` -> `sync_stopped_*`.
	var teamID uuid.UUID
	var orgID uuid.UUID
	if sc.ScopeType == "team" {
		var parseErr error
		teamID, parseErr = uuid.Parse(strings.TrimPrefix(sc.CanonicalName, "team:"))
		if parseErr != nil {
			return api.SyncPushResponse{}, ErrNotFound
		}
		// Re-verify membership, role, and team password_sync policy with FOR SHARE OF tm
		// inside the locked transaction to eliminate READ COMMITTED TOCTOU races with
		// concurrent member removal or demotion.
		var curRole string
		var teamPasswordSync bool
		err := tx.QueryRow(ctx, `
			SELECT tm.role, t.password_sync_enabled
			FROM team_members tm
			JOIN teams t ON t.id = tm.team_id
			WHERE tm.team_id = $1 AND tm.account_id = $2
			FOR SHARE OF tm
		`, teamID, accountID).Scan(&curRole, &teamPasswordSync)
		if errors.Is(err, pgx.ErrNoRows) {
			return api.SyncPushResponse{}, ErrNotFound
		}
		if err != nil {
			return api.SyncPushResponse{}, err
		}
		sc.Role = api.TeamRole(curRole)
		sc.PasswordSyncEnabled = s.cfg.PasswordSync && teamPasswordSync
		if sc.Role == api.Viewer {
			return api.SyncPushResponse{}, ErrForbidden
		}
	} else if sc.ScopeType == "org" {
		var parseErr error
		orgID, parseErr = uuid.Parse(strings.TrimPrefix(sc.CanonicalName, "org:"))
		if parseErr != nil {
			return api.SyncPushResponse{}, ErrNotFound
		}
		var curRole string
		var orgPasswordSync bool
		err := tx.QueryRow(ctx, `
			SELECT om.role, o.password_sync_enabled
			FROM organization_members om
			JOIN organizations o ON o.id = om.organization_id
			WHERE om.organization_id = $1 AND om.account_id = $2
			FOR SHARE OF om
		`, orgID, accountID).Scan(&curRole, &orgPasswordSync)
		if errors.Is(err, pgx.ErrNoRows) {
			return api.SyncPushResponse{}, ErrNotFound
		}
		if err != nil {
			return api.SyncPushResponse{}, err
		}
		sc.Role = api.TeamRole(curRole)
		sc.PasswordSyncEnabled = s.cfg.PasswordSync && orgPasswordSync
		if sc.Role == api.Viewer {
			return api.SyncPushResponse{}, ErrForbidden
		}
	}

	// Re-verify the DPoP-authenticated device is still active (unrevoked with an active DSK)
	// inside the transaction so concurrent device revocation or stopped+revoked races cannot commit writes.
	var devActive int
	if err := tx.QueryRow(ctx, `
		SELECT 1 FROM devices
		WHERE id = $1 AND account_id = $2 AND revoked_at IS NULL AND dsk_public_key IS NOT NULL
		FOR SHARE
	`, deviceID, accountID).Scan(&devActive); err != nil {
		if errors.Is(err, pgx.ErrNoRows) {
			return api.SyncPushResponse{}, ErrDeviceRevoked
		}
		return api.SyncPushResponse{}, err
	}

	if sc.ScopeType == "team" {
		var isStopped bool
		if err := tx.QueryRow(ctx, `
			SELECT EXISTS(
				SELECT 1 FROM sync_stopped_devices
				WHERE team_id = $1 AND account_id = $2 AND device_id = $3
			)
		`, teamID, accountID, deviceID).Scan(&isStopped); err != nil {
			return api.SyncPushResponse{}, err
		}
		if isStopped {
			return api.SyncPushResponse{}, ErrForbidden
		}
	} else if sc.ScopeType == "org" {
		var isStopped bool
		if err := tx.QueryRow(ctx, `
			SELECT EXISTS(
				SELECT 1 FROM sync_stopped_org_devices
				WHERE organization_id = $1 AND account_id = $2 AND device_id = $3
			)
		`, orgID, accountID, deviceID).Scan(&isStopped); err != nil {
			return api.SyncPushResponse{}, err
		}
		if isStopped {
			return api.SyncPushResponse{}, ErrForbidden
		}
	}

	// Check 24h idempotency cache first.
	var cachedHash string
	var cachedBody []byte
	err = tx.QueryRow(ctx, `
		SELECT request_sha256, response_body
		FROM idempotency_keys
		WHERE account_id = $1 AND scope_id = $2 AND key = $3 AND expires_at > NOW()
	`, accountID, sc.ID, idempotencyKey).Scan(&cachedHash, &cachedBody)
	if err == nil {
		if cachedHash != reqHash {
			return api.SyncPushResponse{}, ErrIdempotencyConflict
		}
		var replay api.SyncPushResponse
		if err := json.Unmarshal(cachedBody, &replay); err != nil {
			return api.SyncPushResponse{}, err
		}
		return replay, nil
	}
	if !errors.Is(err, pgx.ErrNoRows) {
		return api.SyncPushResponse{}, err
	}

	if req.Epoch != sc.Epoch {
		return api.SyncPushResponse{}, ErrEpochMismatch
	}

	results := make([]api.SyncChangeResult, 0, len(req.Changes))
	headRev := sc.HeadRevision
	conflictPayloadBytes := 0

	for _, item := range req.Changes {
		res, nextHead, err := s.applySingleChangeTx(ctx, tx, sc, accountID, deviceID, headRev, item, &conflictPayloadBytes)
		if err != nil {
			return api.SyncPushResponse{}, err
		}
		headRev = nextHead
		results = append(results, res)
	}

	if headRev != sc.HeadRevision {
		if _, err := tx.Exec(ctx, `
			UPDATE sync_scopes SET head_revision = $2, updated_at = NOW() WHERE id = $1
		`, sc.ID, headRev); err != nil {
			return api.SyncPushResponse{}, err
		}
	}

	resp := api.SyncPushResponse{
		Scope:   sc.CanonicalName,
		Epoch:   sc.Epoch,
		Horizon: headRev,
		Results: results,
	}

	respBytes, err := json.Marshal(resp)
	if err != nil {
		return api.SyncPushResponse{}, err
	}
	if _, err := tx.Exec(ctx, `
		INSERT INTO idempotency_keys (account_id, scope_id, key, request_sha256, status_code, response_body, expires_at)
		VALUES ($1, $2, $3, $4, 200, $5::jsonb, NOW() + ($6 * INTERVAL '1 second'))
		ON CONFLICT (account_id, scope_id, key) DO UPDATE
		SET request_sha256 = EXCLUDED.request_sha256,
		    status_code    = EXCLUDED.status_code,
		    response_body  = EXCLUDED.response_body,
		    expires_at     = EXCLUDED.expires_at
	`, accountID, sc.ID, idempotencyKey, reqHash, respBytes, IdempotencyRetentionSeconds); err != nil {
		return api.SyncPushResponse{}, err
	}

	if err := tx.Commit(ctx); err != nil {
		return api.SyncPushResponse{}, err
	}
	// Bounded best-effort pruning of expired idempotency entries with SKIP LOCKED + outer expiry guard
	// so concurrent pruning can never delete a freshly refreshed active key under READ COMMITTED.
	_, _ = s.pool.Exec(ctx, `
		WITH expired AS (
			SELECT account_id, scope_id, key
			FROM idempotency_keys
			WHERE expires_at <= NOW()
			LIMIT 128
			FOR UPDATE SKIP LOCKED
		)
		DELETE FROM idempotency_keys k
		USING expired e
		WHERE k.account_id = e.account_id
		  AND k.scope_id = e.scope_id
		  AND k.key = e.key
		  AND k.expires_at <= NOW()
	`)

	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &accountID,
		ActorDeviceID:  &deviceID,
		Action:         "sync.push",
		TargetType:     "sync_scope",
		TargetID:       sc.CanonicalName,
		Metadata:       map[string]any{"changes": len(req.Changes), "horizon": headRev},
		IP:             ip,
	})

	return resp, nil
}

func (s *Service) applySingleChangeTx(
	ctx context.Context,
	tx pgx.Tx,
	sc resolvedScope,
	accountID, deviceID uuid.UUID,
	headRev int64,
	item api.SyncChangeInput,
	conflictPayloadBytes *int,
) (api.SyncChangeResult, int64, error) {
	reject := func(reason api.SyncRejectReason, detail string) (api.SyncChangeResult, int64, error) {
		r := reason
		d := detail
		return api.SyncChangeResult{
			Kind:         item.Kind,
			RecordId:     item.RecordId,
			Status:       api.Rejected,
			RejectReason: &r,
			Detail:       &d,
		}, headRev, nil
	}

	if !allowedKinds[item.Kind] {
		return reject(api.BadKind, fmt.Sprintf("unsupported record kind %q", item.Kind))
	}
	if !isKindAllowedForScope(sc.ScopeType, item.Kind) {
		return reject(api.BadKind, fmt.Sprintf("record kind %q is not allowed in %s scope", item.Kind, sc.ScopeType))
	}
	if (sc.ScopeType == "team" || sc.ScopeType == "org") && isTeamAdminKeyKind(item.Kind) && sc.Role != api.Owner && sc.Role != api.Admin {
		return reject(api.Policy, fmt.Sprintf("only %s owner or admin may modify %q records", sc.ScopeType, item.Kind))
	}
	if strings.TrimSpace(item.RecordId) == "" || len(item.RecordId) > 128 {
		return reject(api.BadKind, "record_id must be 1..128 characters")
	}

	// Install & team sync policies.
	if (sc.ScopeType == "history" || item.Kind == "query_history") && !s.cfg.HistorySync {
		return reject(api.Policy, "history sync is disabled by server policy")
	}
	if item.Kind == "secret_envelope" && !sc.PasswordSyncEnabled {
		return reject(api.Policy, "password/secret sync is disabled by policy")
	}

	if item.Op != api.Patch && item.Op != api.Delete {
		return reject(api.BadKind, fmt.Sprintf("unsupported op %q", item.Op))
	}

	// Defense-in-depth: block plaintext credential keys in any patch payload (including
	// secret_envelope, whose sealed Suite qb1 payload only carries suite/kv/nonce/ciphertext).
	if item.Patch != nil {
		if badKey, found := ContainsSecretKey(*item.Patch); found {
			return reject(api.SecretKey, fmt.Sprintf("plaintext secret-like field %q is forbidden in sync patches", badKey))
		}
	}

	// Fetch existing record if present.
	var (
		exists     bool
		curVersion int64
		curRev     int64
		curFields  []byte
		curDeleted *time.Time
		curBy      *uuid.UUID
		curDev     *uuid.UUID
		curUpdated time.Time
	)
	err := tx.QueryRow(ctx, `
		SELECT version, revision, fields, deleted_at, updated_by, updated_device, updated_at
		FROM sync_records
		WHERE scope_id = $1 AND kind = $2 AND record_id = $3
	`, sc.ID, item.Kind, item.RecordId).Scan(
		&curVersion, &curRev, &curFields, &curDeleted, &curBy, &curDev, &curUpdated,
	)
	switch {
	case err == nil:
		exists = true
	case errors.Is(err, pgx.ErrNoRows):
		exists = false
	default:
		return api.SyncChangeResult{}, headRev, err
	}

	// Create-only records cannot be updated or deleted once created.
	if createOnlyKinds[item.Kind] && (item.Op == api.Delete || exists || item.BaseVersion != 0) {
		return reject(api.CreateOnly, fmt.Sprintf("record kind %q is create-only", item.Kind))
	}

	// Reject phantom tombstones for nonexistent records.
	if item.Op == api.Delete && !exists {
		return reject(api.BadKind, "cannot delete nonexistent sync record")
	}

	// Optimistic concurrency check.
	expectedVersion := int64(0)
	if exists {
		expectedVersion = curVersion
	}
	if item.BaseVersion != expectedVersion {
		var serverRec *api.SyncRecord
		if exists && *conflictPayloadBytes+len(curFields)+512 <= MaxBodyBytes {
			*conflictPayloadBytes += len(curFields) + 512
			var fieldsMap map[string]any
			_ = json.Unmarshal(curFields, &fieldsMap)
			if fieldsMap == nil {
				fieldsMap = map[string]any{}
			}
			rec := api.SyncRecord{
				Kind:          item.Kind,
				RecordId:      item.RecordId,
				Version:       curVersion,
				Revision:      curRev,
				Fields:        fieldsMap,
				Deleted:       curDeleted != nil,
				DeletedAt:     curDeleted,
				UpdatedBy:     curBy,
				UpdatedDevice: curDev,
				UpdatedAt:     curUpdated.UTC(),
			}
			serverRec = &rec
		}
		return api.SyncChangeResult{
			Kind:         item.Kind,
			RecordId:     item.RecordId,
			Status:       api.Conflict,
			Version:      &expectedVersion,
			ServerRecord: serverRec,
		}, headRev, nil
	}

	var nextFields map[string]any
	var deletedAt *time.Time
	now := time.Now().UTC()

	switch item.Op {
	case api.Patch:
		baseMap := map[string]any{}
		if exists && curDeleted == nil {
			_ = json.Unmarshal(curFields, &baseMap)
		}
		patchMap := map[string]any{}
		if item.Patch != nil {
			patchMap = *item.Patch
		}
		nextFields = ApplyMergePatch(baseMap, patchMap)
	case api.Delete:
		nextFields = map[string]any{}
		deletedAt = &now
	default:
		return reject(api.BadKind, fmt.Sprintf("unsupported op %q", item.Op))
	}

	encodedFields, err := json.Marshal(nextFields)
	if err != nil {
		return api.SyncChangeResult{}, headRev, err
	}
	if len(encodedFields) > MaxRecordBytes {
		return reject(api.TooLarge, fmt.Sprintf("record exceeds %d byte limit", MaxRecordBytes))
	}

	var expiresAt *time.Time
	if item.Kind == "key.request" && deletedAt == nil {
		exp := now.Add(KeyRequestTTL)
		expiresAt = &exp
	}

	nextVersion := expectedVersion + 1
	nextRev := headRev + 1

	if _, err := tx.Exec(ctx, `
		INSERT INTO sync_records (
			scope_id, kind, record_id, version, revision, fields,
			deleted_at, expires_at, updated_by, updated_device, updated_at
		) VALUES ($1, $2, $3, $4, $5, $6::jsonb, $7, $8, $9, $10, $11)
		ON CONFLICT (scope_id, kind, record_id) DO UPDATE
		SET version        = EXCLUDED.version,
		    revision       = EXCLUDED.revision,
		    fields         = EXCLUDED.fields,
		    deleted_at     = EXCLUDED.deleted_at,
		    expires_at     = EXCLUDED.expires_at,
		    updated_by     = EXCLUDED.updated_by,
		    updated_device = EXCLUDED.updated_device,
		    updated_at     = EXCLUDED.updated_at
	`, sc.ID, item.Kind, item.RecordId, nextVersion, nextRev, encodedFields,
		deletedAt, expiresAt, accountID, deviceID, now); err != nil {
		return api.SyncChangeResult{}, headRev, err
	}

	return api.SyncChangeResult{
		Kind:     item.Kind,
		RecordId: item.RecordId,
		Status:   api.Applied,
		Version:  &nextVersion,
		Revision: &nextRev,
	}, nextRev, nil
}

// SetTeamStopped marks a team scope as verification-stopped for the DPoP-authenticated device.
func (s *Service) SetTeamStopped(ctx context.Context, accountID, deviceID, teamID uuid.UUID, keyDeviceID *uuid.UUID, req api.SetScopeStoppedRequest) (api.ScopeStoppedState, error) {
	if req.KeyDeviceId != nil && (keyDeviceID == nil || *req.KeyDeviceId != *keyDeviceID) {
		return api.ScopeStoppedState{}, fmt.Errorf("%w: key_device_id does not match authenticated DPoP device", ErrInvalidRequest)
	}

	reason := strings.TrimSpace(req.Reason)
	if reason == "" {
		return api.ScopeStoppedState{}, fmt.Errorf("%w: reason is required", ErrInvalidRequest)
	}
	if utf8.RuneCountInString(reason) > 256 {
		return api.ScopeStoppedState{}, fmt.Errorf("%w: reason must be <= 256 characters", ErrInvalidRequest)
	}

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return api.ScopeStoppedState{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	// Lock in strict acyclic order (`teams` -> `team_members` -> `devices` -> `sync_stopped_devices`)
	// to serialize cleanly against concurrent member removal or device revocation.
	var teamExists int
	if err := tx.QueryRow(ctx, `SELECT 1 FROM teams WHERE id = $1 FOR SHARE`, teamID).Scan(&teamExists); err != nil {
		if errors.Is(err, pgx.ErrNoRows) {
			return api.ScopeStoppedState{}, ErrNotFound
		}
		return api.ScopeStoppedState{}, err
	}
	var memberExists int
	if err := tx.QueryRow(ctx, `
		SELECT 1 FROM team_members WHERE team_id = $1 AND account_id = $2 FOR SHARE
	`, teamID, accountID).Scan(&memberExists); err != nil {
		if errors.Is(err, pgx.ErrNoRows) {
			return api.ScopeStoppedState{}, ErrNotFound
		}
		return api.ScopeStoppedState{}, err
	}
	var devExists int
	if err := tx.QueryRow(ctx, `
		SELECT 1 FROM devices
		WHERE id = $1 AND account_id = $2 AND revoked_at IS NULL AND dsk_public_key IS NOT NULL
		FOR SHARE
	`, deviceID, accountID).Scan(&devExists); err != nil {
		if errors.Is(err, pgx.ErrNoRows) {
			return api.ScopeStoppedState{}, ErrDeviceRevoked
		}
		return api.ScopeStoppedState{}, err
	}

	var updatedAt time.Time
	err = tx.QueryRow(ctx, `
		INSERT INTO sync_stopped_devices (team_id, account_id, device_id, key_device_id, reason, updated_at)
		VALUES ($1, $2, $3, $4, $5, NOW())
		ON CONFLICT (team_id, device_id) DO UPDATE
		SET reason = EXCLUDED.reason, key_device_id = EXCLUDED.key_device_id, updated_at = NOW()
		RETURNING updated_at
	`, teamID, accountID, deviceID, keyDeviceID, reason).Scan(&updatedAt)
	if err != nil {
		return api.ScopeStoppedState{}, err
	}
	if err := tx.Commit(ctx); err != nil {
		return api.ScopeStoppedState{}, err
	}
	return api.ScopeStoppedState{
		TeamId:    teamID,
		DeviceId:  deviceID,
		Stopped:   true,
		Reason:    reason,
		UpdatedAt: updatedAt.UTC(),
	}, nil
}

// ClearTeamStopped clears the verification-stopped state for the DPoP-authenticated device on teamID.
func (s *Service) ClearTeamStopped(ctx context.Context, accountID, deviceID, teamID uuid.UUID) error {
	if _, err := s.resolveScope(ctx, accountID, "team:"+teamID.String()); err != nil {
		return err
	}
	_, err := s.pool.Exec(ctx, `
		DELETE FROM sync_stopped_devices WHERE team_id = $1 AND account_id = $2 AND device_id = $3
	`, teamID, accountID, deviceID)
	return err
}

func isKindAllowedForScope(scopeType, kind string) bool {
	switch scopeType {
	case "history":
		return kind == "query_history" || kind == "key.scope" || kind == "key.ring"
	case "team", "org":
		return kind != "query_history" && kind != "key.account" && kind != "key.device" && kind != "profile" && kind != "setting"
	case "personal":
		return kind != "query_history"
	default:
		return false
	}
}

func isTeamAdminKeyKind(kind string) bool {
	return kind == "key.scope" || kind == "key.ring" || kind == "key.grant"
}

func scanSyncRecords(rows pgx.Rows, limit int) ([]api.SyncRecord, bool, error) {
	out := make([]api.SyncRecord, 0, limit)
	hasMore := false
	for rows.Next() {
		var (
			rec       api.SyncRecord
			rawFields []byte
		)
		if err := rows.Scan(
			&rec.Kind, &rec.RecordId, &rec.Version, &rec.Revision,
			&rawFields, &rec.DeletedAt, &rec.UpdatedBy, &rec.UpdatedDevice, &rec.UpdatedAt,
		); err != nil {
			return nil, false, err
		}
		if len(out) == limit {
			hasMore = true
			break
		}
		var fieldsMap map[string]any
		if err := json.Unmarshal(rawFields, &fieldsMap); err != nil || fieldsMap == nil {
			fieldsMap = map[string]any{}
		}
		rec.Fields = fieldsMap
		rec.Deleted = rec.DeletedAt != nil
		rec.UpdatedAt = rec.UpdatedAt.UTC()
		out = append(out, rec)
	}
	return out, hasMore, rows.Err()
}

func encodeCursor(c opaqueCursor) string {
	b, _ := json.Marshal(c)
	return base64.RawURLEncoding.EncodeToString(b)
}

func decodeCursor(raw string) (opaqueCursor, error) {
	b, err := base64.RawURLEncoding.DecodeString(raw)
	if err != nil {
		return opaqueCursor{}, err
	}
	var c opaqueCursor
	if err := json.Unmarshal(b, &c); err != nil {
		return opaqueCursor{}, err
	}
	if strings.ContainsRune(c.AfterKind, 0) || strings.ContainsRune(c.AfterID, 0) {
		return opaqueCursor{}, errors.New("invalid NUL byte in sync cursor")
	}
	return c, nil
}
