// Package teams implements team workspaces, RBAC roles, seats, invitations, and step-up checks.
package teams

import (
	"context"
	"errors"
	"fmt"
	"net/netip"
	"regexp"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgconn"
	"github.com/jackc/pgx/v5/pgxpool"
	openapi_types "github.com/oapi-codegen/runtime/types"

	"github.com/pixelhaven/qrybase/cloud/internal/api"
	"github.com/pixelhaven/qrybase/cloud/internal/audit"
	"github.com/pixelhaven/qrybase/cloud/internal/auth"
	"github.com/pixelhaven/qrybase/cloud/internal/config"
	qbcrypto "github.com/pixelhaven/qrybase/cloud/internal/crypto"
)

// Sentinel errors returned by team and RBAC operations.
var (
	ErrNotFound         = errors.New("team or resource not found")
	ErrForbidden        = errors.New("insufficient team role")
	ErrStepUpRequired   = errors.New("fresh step-up authentication (max_age=0) is required")
	ErrSlugConflict     = errors.New("team slug already exists")
	ErrLastOwner        = errors.New("cannot remove or demote the last team owner")
	ErrSeatLimitReached = errors.New("team seat limit reached")
	ErrInvalidInput     = errors.New("invalid team input")
)

var slugRegex = regexp.MustCompile(`^[a-z0-9][a-z0-9-]{1,62}[a-z0-9]$`)

// Service manages teams, seats, RBAC members, and invitations.
type Service struct {
	pool  *pgxpool.Pool
	cfg   config.Config
	audit *audit.Logger
}

// New constructs a teams Service.
func New(pool *pgxpool.Pool, cfg config.Config, auditLog *audit.Logger) *Service {
	return &Service{pool: pool, cfg: cfg, audit: auditLog}
}

// List returns all teams the caller belongs to.
func (s *Service) List(ctx context.Context, accountID uuid.UUID) ([]api.Team, error) {
	rows, err := s.pool.Query(ctx, `
		SELECT t.id, t.name, t.slug, t.seat_limit, t.password_sync_enabled, t.created_at
		FROM team_members tm
		JOIN teams t ON t.id = tm.team_id
		WHERE tm.account_id = $1
		ORDER BY t.created_at ASC
	`, accountID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	out := make([]api.Team, 0)
	for rows.Next() {
		var t api.Team
		if err := rows.Scan(&t.TeamId, &t.Name, &t.Slug, &t.SeatLimit, &t.PasswordSyncEnabled, &t.CreatedAt); err != nil {
			return nil, err
		}
		t.CreatedAt = t.CreatedAt.UTC()
		out = append(out, t)
	}
	return out, rows.Err()
}

// Create creates a new team, assigns creator as owner with a seat, and initializes its sync scope.
func (s *Service) Create(ctx context.Context, accountID uuid.UUID, req api.CreateTeamRequest, ip *netip.Addr) (api.Team, error) {
	name := strings.TrimSpace(req.Name)
	slug := strings.ToLower(strings.TrimSpace(req.Slug))
	if name == "" || len(name) > 120 || !slugRegex.MatchString(slug) {
		return api.Team{}, fmt.Errorf("%w: valid team name (1..120 chars) and slug are required", ErrInvalidInput)
	}

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return api.Team{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var team api.Team
	err = tx.QueryRow(ctx, `
		INSERT INTO teams (name, slug, seat_limit, password_sync_enabled)
		VALUES ($1, $2, NULL, $3)
		RETURNING id, name, slug, seat_limit, password_sync_enabled, created_at
	`, name, slug, s.cfg.PasswordSync).Scan(
		&team.TeamId, &team.Name, &team.Slug, &team.SeatLimit, &team.PasswordSyncEnabled, &team.CreatedAt,
	)
	if err != nil {
		var pgErr *pgconn.PgError
		if errors.As(err, &pgErr) && pgErr.Code == "23505" {
			return api.Team{}, ErrSlugConflict
		}
		return api.Team{}, fmt.Errorf("create team: %w", err)
	}
	team.CreatedAt = team.CreatedAt.UTC()

	if _, err := tx.Exec(ctx, `
		INSERT INTO team_members (team_id, account_id, role, has_seat)
		VALUES ($1, $2, 'owner', TRUE)
	`, team.TeamId, accountID); err != nil {
		return api.Team{}, fmt.Errorf("add team owner: %w", err)
	}

	if _, err := tx.Exec(ctx, `
		INSERT INTO sync_scopes (scope_type, owner_id, epoch, epoch_revision, head_revision)
		VALUES ('team', $1, 1, 1, 0)
	`, team.TeamId); err != nil {
		return api.Team{}, fmt.Errorf("create team sync scope: %w", err)
	}

	if err := tx.Commit(ctx); err != nil {
		return api.Team{}, err
	}

	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &accountID,
		Action:         "team.created",
		TargetType:     "team",
		TargetID:       team.TeamId.String(),
		Metadata:       map[string]any{"slug": team.Slug},
		IP:             ip,
	})
	return team, nil
}

// GetDetail returns the team, seats summary, and member list for team members.
func (s *Service) GetDetail(ctx context.Context, callerID, teamID uuid.UUID) (api.TeamDetail, error) {
	if _, err := s.requireRole(ctx, callerID, teamID); err != nil {
		return api.TeamDetail{}, err
	}
	var team api.Team
	err := s.pool.QueryRow(ctx, `
		SELECT id, name, slug, seat_limit, password_sync_enabled, created_at
		FROM teams WHERE id = $1
	`, teamID).Scan(&team.TeamId, &team.Name, &team.Slug, &team.SeatLimit, &team.PasswordSyncEnabled, &team.CreatedAt)
	if errors.Is(err, pgx.ErrNoRows) {
		return api.TeamDetail{}, ErrNotFound
	}
	if err != nil {
		return api.TeamDetail{}, err
	}
	team.CreatedAt = team.CreatedAt.UTC()

	seats, err := s.GetSeats(ctx, callerID, teamID)
	if err != nil {
		return api.TeamDetail{}, err
	}

	rows, err := s.pool.Query(ctx, `
		SELECT tm.id, tm.team_id, tm.account_id, a.email, a.display_name, tm.role, tm.has_seat, tm.invited_by, tm.joined_at
		FROM team_members tm
		JOIN accounts a ON a.id = tm.account_id
		WHERE tm.team_id = $1
		ORDER BY tm.joined_at ASC
	`, teamID)
	if err != nil {
		return api.TeamDetail{}, err
	}
	defer rows.Close()

	members := make([]api.TeamMember, 0)
	for rows.Next() {
		m, err := scanMember(rows)
		if err != nil {
			return api.TeamDetail{}, err
		}
		members = append(members, m)
	}
	if err := rows.Err(); err != nil {
		return api.TeamDetail{}, err
	}

	return api.TeamDetail{
		Team:    team,
		Seats:   seats,
		Members: members,
	}, nil
}

// GetSeats returns seat usage and limits for a team.
func (s *Service) GetSeats(ctx context.Context, callerID, teamID uuid.UUID) (api.TeamSeatsResponse, error) {
	if _, err := s.requireRole(ctx, callerID, teamID); err != nil {
		return api.TeamSeatsResponse{}, err
	}
	var seatLimit *int
	var used int
	err := s.pool.QueryRow(ctx, `
		SELECT t.seat_limit,
		       (SELECT COUNT(*) FROM team_members tm WHERE tm.team_id = t.id AND tm.has_seat = TRUE)
		FROM teams t
		WHERE t.id = $1
	`, teamID).Scan(&seatLimit, &used)
	if errors.Is(err, pgx.ErrNoRows) {
		return api.TeamSeatsResponse{}, ErrNotFound
	}
	if err != nil {
		return api.TeamSeatsResponse{}, err
	}

	resp := api.TeamSeatsResponse{
		TeamId:    teamID,
		SeatLimit: seatLimit,
		SeatsUsed: used,
		Unlimited: seatLimit == nil,
	}
	if seatLimit != nil {
		avail := *seatLimit - used
		if avail < 0 {
			avail = 0
		}
		resp.SeatsAvailable = &avail
	}
	return resp, nil
}

// GetMember returns a single member record inside teamID.
func (s *Service) GetMember(ctx context.Context, callerID, teamID, memberID uuid.UUID) (api.TeamMember, error) {
	if _, err := s.requireRole(ctx, callerID, teamID); err != nil {
		return api.TeamMember{}, err
	}
	row := s.pool.QueryRow(ctx, `
		SELECT tm.id, tm.team_id, tm.account_id, a.email, a.display_name, tm.role, tm.has_seat, tm.invited_by, tm.joined_at
		FROM team_members tm
		JOIN accounts a ON a.id = tm.account_id
		WHERE tm.team_id = $1 AND tm.id = $2
	`, teamID, memberID)
	m, err := scanMember(row)
	if errors.Is(err, pgx.ErrNoRows) {
		return api.TeamMember{}, ErrNotFound
	}
	return m, err
}

func isValidTeamRole(r api.TeamRole) bool {
	return r == api.Owner || r == api.Admin || r == api.Editor || r == api.Viewer
}

// UpdateMember updates a member's role or seat allocation (requires owner/admin + fresh step-up auth).
func (s *Service) UpdateMember(
	ctx context.Context,
	caller auth.Principal,
	teamID, memberID uuid.UUID,
	req api.UpdateTeamMemberRequest,
	ip *netip.Addr,
) (api.TeamMember, error) {
	callerRole, err := s.requireRole(ctx, caller.AccountID, teamID)
	if err != nil {
		return api.TeamMember{}, err
	}
	if callerRole != api.Owner && callerRole != api.Admin {
		return api.TeamMember{}, ErrForbidden
	}
	if time.Since(caller.AuthTime) > s.cfg.StepUpWindow {
		return api.TeamMember{}, ErrStepUpRequired
	}
	if req.Role != nil {
		if !isValidTeamRole(*req.Role) {
			return api.TeamMember{}, fmt.Errorf("%w: invalid team role", ErrInvalidInput)
		}
		if *req.Role == api.Owner && callerRole != api.Owner {
			return api.TeamMember{}, ErrForbidden
		}
	}

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return api.TeamMember{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var currentRole string
	var currentSeat bool
	var seatLimit *int
	err = tx.QueryRow(ctx, `
		SELECT tm.role, tm.has_seat, t.seat_limit
		FROM team_members tm
		JOIN teams t ON t.id = tm.team_id
		WHERE tm.team_id = $1 AND tm.id = $2
		FOR UPDATE
	`, teamID, memberID).Scan(&currentRole, &currentSeat, &seatLimit)
	if errors.Is(err, pgx.ErrNoRows) {
		return api.TeamMember{}, ErrNotFound
	}
	if err != nil {
		return api.TeamMember{}, err
	}

	// Only an owner may modify or demote another owner.
	if currentRole == string(api.Owner) && callerRole != api.Owner {
		return api.TeamMember{}, ErrForbidden
	}

	// Prevent demoting the last owner.
	if currentRole == string(api.Owner) && req.Role != nil && *req.Role != api.Owner {
		var owners int
		if err := tx.QueryRow(ctx, `SELECT COUNT(*) FROM team_members WHERE team_id = $1 AND role = 'owner'`, teamID).Scan(&owners); err != nil {
			return api.TeamMember{}, err
		}
		if owners <= 1 {
			return api.TeamMember{}, ErrLastOwner
		}
	}

	// Enforce seat limit when enabling a seat.
	if req.HasSeat != nil && *req.HasSeat && !currentSeat && seatLimit != nil {
		var used int
		if err := tx.QueryRow(ctx, `SELECT COUNT(*) FROM team_members WHERE team_id = $1 AND has_seat = TRUE`, teamID).Scan(&used); err != nil {
			return api.TeamMember{}, err
		}
		if used >= *seatLimit {
			return api.TeamMember{}, ErrSeatLimitReached
		}
	}

	var roleStr *string
	if req.Role != nil {
		rs := string(*req.Role)
		roleStr = &rs
	}
	row := tx.QueryRow(ctx, `
		UPDATE team_members tm
		SET role     = COALESCE($3, tm.role),
		    has_seat = COALESCE($4, tm.has_seat)
		FROM accounts a
		WHERE tm.id = $1 AND tm.team_id = $2 AND a.id = tm.account_id
		RETURNING tm.id, tm.team_id, tm.account_id, a.email, a.display_name, tm.role, tm.has_seat, tm.invited_by, tm.joined_at
	`, memberID, teamID, roleStr, req.HasSeat)
	updated, err := scanMember(row)
	if err != nil {
		return api.TeamMember{}, err
	}

	if err := tx.Commit(ctx); err != nil {
		return api.TeamMember{}, err
	}

	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &caller.AccountID,
		Action:         "team.member_updated",
		TargetType:     "team_member",
		TargetID:       memberID.String(),
		Metadata:       map[string]any{"team_id": teamID.String(), "role": updated.Role, "has_seat": updated.HasSeat},
		IP:             ip,
	})
	return updated, nil
}

// RemoveMember removes a member from a team (requires owner/admin + fresh step-up auth).
func (s *Service) RemoveMember(ctx context.Context, caller auth.Principal, teamID, memberID uuid.UUID, ip *netip.Addr) error {
	callerRole, err := s.requireRole(ctx, caller.AccountID, teamID)
	if err != nil {
		return err
	}
	if callerRole != api.Owner && callerRole != api.Admin {
		return ErrForbidden
	}
	if time.Since(caller.AuthTime) > s.cfg.StepUpWindow {
		return ErrStepUpRequired
	}

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	// Lock the parent team row first to serialize concurrent owner removals and prevent
	// two owners from simultaneously removing each other.
	var lockedTeamID uuid.UUID
	if err := tx.QueryRow(ctx, `SELECT id FROM teams WHERE id = $1 FOR UPDATE`, teamID).Scan(&lockedTeamID); err != nil {
		if errors.Is(err, pgx.ErrNoRows) {
			return ErrNotFound
		}
		return err
	}

	var targetRole string
	var targetAccountID uuid.UUID
	err = tx.QueryRow(ctx, `
		SELECT role, account_id FROM team_members WHERE team_id = $1 AND id = $2 FOR UPDATE
	`, teamID, memberID).Scan(&targetRole, &targetAccountID)
	if errors.Is(err, pgx.ErrNoRows) {
		return ErrNotFound
	}
	if err != nil {
		return err
	}
	if targetRole == string(api.Owner) {
		if callerRole != api.Owner {
			return ErrForbidden
		}
		var owners int
		if err := tx.QueryRow(ctx, `SELECT COUNT(*) FROM team_members WHERE team_id = $1 AND role = 'owner'`, teamID).Scan(&owners); err != nil {
			return err
		}
		if owners <= 1 {
			return ErrLastOwner
		}
	}

	if _, err := tx.Exec(ctx, `DELETE FROM team_members WHERE team_id = $1 AND id = $2`, teamID, memberID); err != nil {
		return err
	}
	if _, err := tx.Exec(ctx, `DELETE FROM sync_stopped_devices WHERE team_id = $1 AND account_id = $2`, teamID, targetAccountID); err != nil {
		return err
	}
	if err := tx.Commit(ctx); err != nil {
		return err
	}

	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &caller.AccountID,
		Action:         "team.member_removed",
		TargetType:     "team_member",
		TargetID:       memberID.String(),
		Metadata:       map[string]any{"team_id": teamID.String()},
		IP:             ip,
	})
	return nil
}

// ListInvitations returns pending invitations for teamID (owner/admin only).
func (s *Service) ListInvitations(ctx context.Context, callerID, teamID uuid.UUID) ([]api.TeamInvitation, error) {
	role, err := s.requireRole(ctx, callerID, teamID)
	if err != nil {
		return nil, err
	}
	if role != api.Owner && role != api.Admin {
		return nil, ErrForbidden
	}

	rows, err := s.pool.Query(ctx, `
		SELECT id, team_id, email, role, expires_at, accepted_at, created_at
		FROM team_invitations
		WHERE team_id = $1 AND accepted_at IS NULL
		ORDER BY created_at DESC
	`, teamID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	out := make([]api.TeamInvitation, 0)
	for rows.Next() {
		inv, err := scanInvitation(rows)
		if err != nil {
			return nil, err
		}
		out = append(out, inv)
	}
	return out, rows.Err()
}

// CreateInvitation creates a pending 7-day invitation (owner/admin only).
func (s *Service) CreateInvitation(
	ctx context.Context,
	callerID, teamID uuid.UUID,
	req api.CreateTeamInvitationRequest,
	ip *netip.Addr,
) (api.TeamInvitation, error) {
	role, err := s.requireRole(ctx, callerID, teamID)
	if err != nil {
		return api.TeamInvitation{}, err
	}
	if role != api.Owner && role != api.Admin {
		return api.TeamInvitation{}, ErrForbidden
	}
	if !isValidTeamRole(req.Role) {
		return api.TeamInvitation{}, fmt.Errorf("%w: invalid team role", ErrInvalidInput)
	}
	if req.Role == api.Owner && role != api.Owner {
		return api.TeamInvitation{}, ErrForbidden
	}
	email := strings.ToLower(strings.TrimSpace(string(req.Email)))
	if email == "" || !strings.Contains(email, "@") {
		return api.TeamInvitation{}, fmt.Errorf("%w: valid email is required", ErrInvalidInput)
	}

	rawToken, err := qbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		return api.TeamInvitation{}, err
	}
	tokenHash := qbcrypto.SHA256Hex([]byte(rawToken))
	expiresAt := time.Now().UTC().Add(7 * 24 * time.Hour)

	row := s.pool.QueryRow(ctx, `
		INSERT INTO team_invitations (team_id, email, role, token_hash, invited_by, expires_at)
		VALUES ($1, $2, $3, $4, $5, $6)
		RETURNING id, team_id, email, role, expires_at, accepted_at, created_at
	`, teamID, email, string(req.Role), tokenHash, callerID, expiresAt)

	inv, err := scanInvitation(row)
	if err != nil {
		return api.TeamInvitation{}, err
	}

	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &callerID,
		Action:         "team.invitation_created",
		TargetType:     "team_invitation",
		TargetID:       inv.InvitationId.String(),
		Metadata:       map[string]any{"team_id": teamID.String(), "role": inv.Role},
		IP:             ip,
	})
	return inv, nil
}

// RevokeInvitation deletes a pending invitation (owner/admin only).
func (s *Service) RevokeInvitation(ctx context.Context, callerID, teamID, invitationID uuid.UUID, ip *netip.Addr) error {
	role, err := s.requireRole(ctx, callerID, teamID)
	if err != nil {
		return err
	}
	if role != api.Owner && role != api.Admin {
		return ErrForbidden
	}
	var invRole string
	if err := s.pool.QueryRow(ctx, `
		SELECT role FROM team_invitations WHERE team_id = $1 AND id = $2 AND accepted_at IS NULL
	`, teamID, invitationID).Scan(&invRole); err != nil {
		if errors.Is(err, pgx.ErrNoRows) {
			return ErrNotFound
		}
		return err
	}
	if invRole == string(api.Owner) && role != api.Owner {
		return ErrForbidden
	}
	tag, err := s.pool.Exec(ctx, `
		DELETE FROM team_invitations WHERE team_id = $1 AND id = $2 AND accepted_at IS NULL
	`, teamID, invitationID)
	if err != nil {
		return err
	}
	if tag.RowsAffected() == 0 {
		return ErrNotFound
	}
	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &callerID,
		Action:         "team.invitation_revoked",
		TargetType:     "team_invitation",
		TargetID:       invitationID.String(),
		Metadata:       map[string]any{"team_id": teamID.String()},
		IP:             ip,
	})
	return nil
}

// ResendInvitation refreshes the expiry and token hash on a pending invitation.
func (s *Service) ResendInvitation(ctx context.Context, callerID, teamID, invitationID uuid.UUID) (api.TeamInvitation, error) {
	role, err := s.requireRole(ctx, callerID, teamID)
	if err != nil {
		return api.TeamInvitation{}, err
	}
	if role != api.Owner && role != api.Admin {
		return api.TeamInvitation{}, ErrForbidden
	}
	var invRole string
	if err := s.pool.QueryRow(ctx, `
		SELECT role FROM team_invitations WHERE team_id = $1 AND id = $2 AND accepted_at IS NULL
	`, teamID, invitationID).Scan(&invRole); err != nil {
		if errors.Is(err, pgx.ErrNoRows) {
			return api.TeamInvitation{}, ErrNotFound
		}
		return api.TeamInvitation{}, err
	}
	if invRole == string(api.Owner) && role != api.Owner {
		return api.TeamInvitation{}, ErrForbidden
	}
	rawToken, err := qbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		return api.TeamInvitation{}, err
	}
	tokenHash := qbcrypto.SHA256Hex([]byte(rawToken))
	expiresAt := time.Now().UTC().Add(7 * 24 * time.Hour)

	row := s.pool.QueryRow(ctx, `
		UPDATE team_invitations
		SET token_hash = $3, expires_at = $4
		WHERE team_id = $1 AND id = $2 AND accepted_at IS NULL
		RETURNING id, team_id, email, role, expires_at, accepted_at, created_at
	`, teamID, invitationID, tokenHash, expiresAt)
	inv, err := scanInvitation(row)
	if errors.Is(err, pgx.ErrNoRows) {
		return api.TeamInvitation{}, ErrNotFound
	}
	return inv, err
}

// AddMember adds an account directly to a team (used by invitation acceptance and tests).
func (s *Service) AddMember(ctx context.Context, teamID, accountID uuid.UUID, role api.TeamRole, hasSeat bool) (api.TeamMember, error) {
	row := s.pool.QueryRow(ctx, `
		INSERT INTO team_members (team_id, account_id, role, has_seat)
		VALUES ($1, $2, $3, $4)
		RETURNING id, team_id, account_id,
		          (SELECT email FROM accounts WHERE id = $2),
		          (SELECT display_name FROM accounts WHERE id = $2),
		          role, has_seat, invited_by, joined_at
	`, teamID, accountID, string(role), hasSeat)
	return scanMember(row)
}

func (s *Service) requireRole(ctx context.Context, accountID, teamID uuid.UUID) (api.TeamRole, error) {
	var role string
	err := s.pool.QueryRow(ctx, `
		SELECT role FROM team_members WHERE team_id = $1 AND account_id = $2
	`, teamID, accountID).Scan(&role)
	if errors.Is(err, pgx.ErrNoRows) {
		// Check whether team exists at all to return 404 vs 403 cleanly.
		var exists bool
		if qErr := s.pool.QueryRow(ctx, `SELECT EXISTS(SELECT 1 FROM teams WHERE id = $1)`, teamID).Scan(&exists); qErr == nil && !exists {
			return "", ErrNotFound
		}
		return "", ErrForbidden
	}
	if err != nil {
		return "", err
	}
	return api.TeamRole(role), nil
}

type scanner interface {
	Scan(dest ...any) error
}

func scanMember(r scanner) (api.TeamMember, error) {
	var (
		m     api.TeamMember
		email string
		role  string
	)
	if err := r.Scan(&m.MemberId, &m.TeamId, &m.AccountId, &email, &m.DisplayName, &role, &m.HasSeat, &m.InvitedBy, &m.JoinedAt); err != nil {
		return api.TeamMember{}, err
	}
	m.Email = openapi_types.Email(email)
	m.Role = api.TeamRole(role)
	m.JoinedAt = m.JoinedAt.UTC()
	return m, nil
}

func scanInvitation(r scanner) (api.TeamInvitation, error) {
	var (
		inv   api.TeamInvitation
		email string
		role  string
	)
	if err := r.Scan(&inv.InvitationId, &inv.TeamId, &email, &role, &inv.ExpiresAt, &inv.AcceptedAt, &inv.CreatedAt); err != nil {
		return api.TeamInvitation{}, err
	}
	inv.Email = openapi_types.Email(email)
	inv.Role = api.TeamRole(role)
	inv.ExpiresAt = inv.ExpiresAt.UTC()
	inv.CreatedAt = inv.CreatedAt.UTC()
	return inv, nil
}
