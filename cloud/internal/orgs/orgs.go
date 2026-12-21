// Package orgs implements Organization workspaces, nested org teams, RBAC roles,
// org/team incoming invitation acceptance, and org-wide zero-knowledge sync scopes.
package orgs

import (
	"context"
	"errors"
	"fmt"
	"net/mail"
	"net/netip"
	"regexp"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgconn"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/pixelhaven/qrybase/cloud/internal/api"
	"github.com/pixelhaven/qrybase/cloud/internal/audit"
	"github.com/pixelhaven/qrybase/cloud/internal/auth"
	"github.com/pixelhaven/qrybase/cloud/internal/config"
	qbcrypto "github.com/pixelhaven/qrybase/cloud/internal/crypto"
)

// Sentinel errors returned by organization operations.
var (
	ErrNotFound         = errors.New("organization or resource not found")
	ErrForbidden        = errors.New("insufficient organization role")
	ErrSlugConflict     = errors.New("organization or team slug already exists")
	ErrConflict         = errors.New("member or active invitation already exists")
	ErrLastOwner        = errors.New("cannot remove or demote the last organization owner")
	ErrSeatLimitReached = errors.New("seat limit reached")
	ErrInvalidInput     = errors.New("invalid organization input")
)

var slugRegex = regexp.MustCompile(`^[a-z0-9][a-z0-9-]{1,62}[a-z0-9]$`)

// Organization represents a top-level workspace that owns an org-wide E2EE sync scope and nested teams.
type Organization struct {
	OrganizationID      uuid.UUID `json:"organization_id"`
	Name                string    `json:"name"`
	Slug                string    `json:"slug"`
	Role                string    `json:"role"`
	SyncScope           string    `json:"sync_scope"`
	SeatLimit           *int      `json:"seat_limit"`
	PasswordSyncEnabled bool      `json:"password_sync_enabled"`
	MemberCount         int       `json:"member_count"`
	TeamCount           int       `json:"team_count"`
	CreatedAt           time.Time `json:"created_at"`
}

// OrganizationMember represents an account's membership inside an organization.
type OrganizationMember struct {
	MemberID       uuid.UUID  `json:"member_id"`
	OrganizationID uuid.UUID  `json:"organization_id"`
	AccountID      uuid.UUID  `json:"account_id"`
	Email          string     `json:"email"`
	DisplayName    string     `json:"display_name"`
	Role           string     `json:"role"`
	InvitedBy      *uuid.UUID `json:"invited_by"`
	JoinedAt       time.Time  `json:"joined_at"`
}

// OrganizationInvitation represents a pending invitation to join an organization.
type OrganizationInvitation struct {
	InvitationID   uuid.UUID  `json:"invitation_id"`
	OrganizationID uuid.UUID  `json:"organization_id"`
	Email          string     `json:"email"`
	Role           string     `json:"role"`
	ExpiresAt      time.Time  `json:"expires_at"`
	AcceptedAt     *time.Time `json:"accepted_at"`
	CreatedAt      time.Time  `json:"created_at"`
}

// OrgTeamSummary represents a team belonging to an organization.
type OrgTeamSummary struct {
	TeamID              uuid.UUID  `json:"team_id"`
	OrganizationID      *uuid.UUID `json:"organization_id"`
	Name                string     `json:"name"`
	Slug                string     `json:"slug"`
	SyncScope           string     `json:"sync_scope"`
	MemberCount         int        `json:"member_count"`
	PasswordSyncEnabled bool       `json:"password_sync_enabled"`
	IsMember            bool       `json:"is_member"`
	Role                *string    `json:"role,omitempty"`
	CreatedAt           time.Time  `json:"created_at"`
}

// OrganizationDetail bundles org metadata, members, nested teams, and pending invitations.
type OrganizationDetail struct {
	Organization Organization             `json:"organization"`
	Members      []OrganizationMember     `json:"members"`
	Teams        []OrgTeamSummary         `json:"teams"`
	Invitations  []OrganizationInvitation `json:"invitations"`
}

// IncomingInvitation unifies pending org & team invitations addressed to the caller's email.
type IncomingInvitation struct {
	Kind         string    `json:"kind"` // "org" or "team"
	InvitationID uuid.UUID `json:"invitation_id"`
	TargetID     uuid.UUID `json:"target_id"`
	TargetName   string    `json:"target_name"`
	TargetSlug   string    `json:"target_slug"`
	Email        string    `json:"email"`
	Role         string    `json:"role"`
	InvitedBy    *string   `json:"invited_by_email,omitempty"`
	ExpiresAt    time.Time `json:"expires_at"`
	CreatedAt    time.Time `json:"created_at"`
}

// CreateOrganizationRequest creates a new organization.
type CreateOrganizationRequest struct {
	Name                string `json:"name"`
	Slug                string `json:"slug"`
	PasswordSyncEnabled *bool  `json:"password_sync_enabled,omitempty"`
}

// CreateOrgTeamRequest creates a team inside an organization.
type CreateOrgTeamRequest struct {
	Name string `json:"name"`
	Slug string `json:"slug"`
}

// InviteOrgMemberRequest invites a user by email to an organization.
type InviteOrgMemberRequest struct {
	Email string `json:"email"`
	Role  string `json:"role"`
}

// UpdateOrgMemberRequest updates an organization member's role.
type UpdateOrgMemberRequest struct {
	Role string `json:"role"`
}

// Service manages organizations, org members, org teams, and incoming invitations.
type Service struct {
	pool  *pgxpool.Pool
	cfg   config.Config
	audit *audit.Logger
}

// New constructs an organizations Service.
func New(pool *pgxpool.Pool, cfg config.Config, auditLog *audit.Logger) *Service {
	return &Service{pool: pool, cfg: cfg, audit: auditLog}
}

func isValidRole(role string) bool {
	return role == "owner" || role == "admin" || role == "editor" || role == "viewer"
}

func validateEmail(raw string) (string, error) {
	trimmed := strings.ToLower(strings.TrimSpace(raw))
	if trimmed == "" || len(trimmed) > 254 {
		return "", fmt.Errorf("%w: valid email is required", ErrInvalidInput)
	}
	parsed, err := mail.ParseAddress(trimmed)
	if err != nil || parsed.Name != "" || !strings.EqualFold(parsed.Address, trimmed) {
		return "", fmt.Errorf("%w: valid email is required", ErrInvalidInput)
	}
	at := strings.LastIndexByte(trimmed, '@')
	if at <= 0 || at >= len(trimmed)-1 || !strings.Contains(trimmed[at+1:], ".") {
		return "", fmt.Errorf("%w: valid email domain is required", ErrInvalidInput)
	}
	return trimmed, nil
}

// List returns all organizations the caller belongs to.
func (s *Service) List(ctx context.Context, accountID uuid.UUID) ([]Organization, error) {
	rows, err := s.pool.Query(ctx, `
		SELECT o.id, o.name, o.slug, om.role, o.seat_limit, o.password_sync_enabled,
		       (SELECT COUNT(*) FROM organization_members m WHERE m.organization_id = o.id) AS member_count,
		       (SELECT COUNT(*) FROM teams t WHERE t.organization_id = o.id) AS team_count,
		       o.created_at
		FROM organization_members om
		JOIN organizations o ON o.id = om.organization_id
		WHERE om.account_id = $1
		ORDER BY o.created_at ASC
	`, accountID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	out := make([]Organization, 0)
	for rows.Next() {
		var org Organization
		if err := rows.Scan(
			&org.OrganizationID, &org.Name, &org.Slug, &org.Role,
			&org.SeatLimit, &org.PasswordSyncEnabled,
			&org.MemberCount, &org.TeamCount, &org.CreatedAt,
		); err != nil {
			return nil, err
		}
		org.SyncScope = "org:" + org.OrganizationID.String()
		org.CreatedAt = org.CreatedAt.UTC()
		out = append(out, org)
	}
	return out, rows.Err()
}

// Create creates a new organization, assigns creator as owner, and initializes its `org:<uuid>` E2EE sync scope.
func (s *Service) Create(ctx context.Context, accountID uuid.UUID, req CreateOrganizationRequest, ip *netip.Addr) (Organization, error) {
	name := strings.TrimSpace(req.Name)
	slug := strings.ToLower(strings.TrimSpace(req.Slug))
	if name == "" || len(name) > 120 || !slugRegex.MatchString(slug) {
		return Organization{}, fmt.Errorf("%w: valid organization name (1..120 chars) and slug (lowercase a-z, 0-9, hyphens) are required", ErrInvalidInput)
	}
	pwSync := s.cfg.PasswordSync
	if req.PasswordSyncEnabled != nil {
		pwSync = *req.PasswordSyncEnabled && s.cfg.PasswordSync
	}

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return Organization{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var org Organization
	err = tx.QueryRow(ctx, `
		INSERT INTO organizations (name, slug, seat_limit, password_sync_enabled, created_by)
		VALUES ($1, $2, NULL, $3, $4)
		RETURNING id, name, slug, seat_limit, password_sync_enabled, created_at
	`, name, slug, pwSync, accountID).Scan(
		&org.OrganizationID, &org.Name, &org.Slug, &org.SeatLimit, &org.PasswordSyncEnabled, &org.CreatedAt,
	)
	if err != nil {
		var pgErr *pgconn.PgError
		if errors.As(err, &pgErr) && pgErr.Code == "23505" {
			return Organization{}, ErrSlugConflict
		}
		return Organization{}, fmt.Errorf("create organization: %w", err)
	}
	org.Role = "owner"
	org.SyncScope = "org:" + org.OrganizationID.String()
	org.MemberCount = 1
	org.TeamCount = 0
	org.CreatedAt = org.CreatedAt.UTC()

	if _, err := tx.Exec(ctx, `
		INSERT INTO organization_members (organization_id, account_id, role)
		VALUES ($1, $2, 'owner')
	`, org.OrganizationID, accountID); err != nil {
		return Organization{}, fmt.Errorf("add organization owner: %w", err)
	}

	if _, err := tx.Exec(ctx, `
		INSERT INTO sync_scopes (scope_type, owner_id, epoch, epoch_revision, head_revision)
		VALUES ('org', $1, 1, 1, 0)
	`, org.OrganizationID); err != nil {
		return Organization{}, fmt.Errorf("create org sync scope: %w", err)
	}

	if err := tx.Commit(ctx); err != nil {
		return Organization{}, err
	}

	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &accountID,
		Action:         "org.created",
		TargetType:     "organization",
		TargetID:       org.OrganizationID.String(),
		Metadata:       map[string]any{"slug": org.Slug},
		IP:             ip,
	})
	return org, nil
}

// GetDetail returns organization metadata, members, nested teams, and (for owners/admins) pending invitations.
func (s *Service) GetDetail(ctx context.Context, callerID, orgID uuid.UUID) (OrganizationDetail, error) {
	role, err := s.requireRole(ctx, callerID, orgID)
	if err != nil {
		return OrganizationDetail{}, err
	}

	var org Organization
	err = s.pool.QueryRow(ctx, `
		SELECT o.id, o.name, o.slug, o.seat_limit, o.password_sync_enabled,
		       (SELECT COUNT(*) FROM organization_members m WHERE m.organization_id = o.id),
		       (SELECT COUNT(*) FROM teams t WHERE t.organization_id = o.id),
		       o.created_at
		FROM organizations o
		WHERE o.id = $1
	`, orgID).Scan(
		&org.OrganizationID, &org.Name, &org.Slug, &org.SeatLimit, &org.PasswordSyncEnabled,
		&org.MemberCount, &org.TeamCount, &org.CreatedAt,
	)
	if errors.Is(err, pgx.ErrNoRows) {
		return OrganizationDetail{}, ErrNotFound
	}
	if err != nil {
		return OrganizationDetail{}, err
	}
	org.Role = role
	org.SyncScope = "org:" + org.OrganizationID.String()
	org.CreatedAt = org.CreatedAt.UTC()

	// Members
	mRows, err := s.pool.Query(ctx, `
		SELECT om.id, om.organization_id, om.account_id, a.email, a.display_name, om.role, om.invited_by, om.joined_at
		FROM organization_members om
		JOIN accounts a ON a.id = om.account_id
		WHERE om.organization_id = $1
		ORDER BY om.joined_at ASC
	`, orgID)
	if err != nil {
		return OrganizationDetail{}, err
	}
	defer mRows.Close()

	members := make([]OrganizationMember, 0)
	for mRows.Next() {
		var m OrganizationMember
		if err := mRows.Scan(&m.MemberID, &m.OrganizationID, &m.AccountID, &m.Email, &m.DisplayName, &m.Role, &m.InvitedBy, &m.JoinedAt); err != nil {
			return OrganizationDetail{}, err
		}
		m.JoinedAt = m.JoinedAt.UTC()
		members = append(members, m)
	}
	if err := mRows.Err(); err != nil {
		return OrganizationDetail{}, err
	}

	// Teams nested inside this organization
	tRows, err := s.pool.Query(ctx, `
		SELECT t.id, t.organization_id, t.name, t.slug, t.password_sync_enabled,
		       (SELECT COUNT(*) FROM team_members tm2 WHERE tm2.team_id = t.id) AS member_count,
		       tm.role,
		       t.created_at
		FROM teams t
		LEFT JOIN team_members tm ON tm.team_id = t.id AND tm.account_id = $2
		WHERE t.organization_id = $1
		ORDER BY t.created_at ASC
	`, orgID, callerID)
	if err != nil {
		return OrganizationDetail{}, err
	}
	defer tRows.Close()

	orgTeams := make([]OrgTeamSummary, 0)
	for tRows.Next() {
		var ts OrgTeamSummary
		if err := tRows.Scan(
			&ts.TeamID, &ts.OrganizationID, &ts.Name, &ts.Slug,
			&ts.PasswordSyncEnabled, &ts.MemberCount, &ts.Role, &ts.CreatedAt,
		); err != nil {
			return OrganizationDetail{}, err
		}
		ts.SyncScope = "team:" + ts.TeamID.String()
		ts.IsMember = ts.Role != nil
		ts.CreatedAt = ts.CreatedAt.UTC()
		orgTeams = append(orgTeams, ts)
	}
	if err := tRows.Err(); err != nil {
		return OrganizationDetail{}, err
	}

	// Pending invitations (owners and admins only)
	invitations := make([]OrganizationInvitation, 0)
	if role == "owner" || role == "admin" {
		iRows, err := s.pool.Query(ctx, `
			SELECT id, organization_id, email, role, expires_at, accepted_at, created_at
			FROM organization_invitations
			WHERE organization_id = $1 AND accepted_at IS NULL AND expires_at > NOW()
			ORDER BY created_at DESC
		`, orgID)
		if err != nil {
			return OrganizationDetail{}, err
		}
		defer iRows.Close()

		for iRows.Next() {
			var inv OrganizationInvitation
			if err := iRows.Scan(&inv.InvitationID, &inv.OrganizationID, &inv.Email, &inv.Role, &inv.ExpiresAt, &inv.AcceptedAt, &inv.CreatedAt); err != nil {
				return OrganizationDetail{}, err
			}
			inv.ExpiresAt = inv.ExpiresAt.UTC()
			inv.CreatedAt = inv.CreatedAt.UTC()
			invitations = append(invitations, inv)
		}
		if err := iRows.Err(); err != nil {
			return OrganizationDetail{}, err
		}
	}

	return OrganizationDetail{
		Organization: org,
		Members:      members,
		Teams:        orgTeams,
		Invitations:  invitations,
	}, nil
}

// CreateOrgTeam creates a team inside orgID (requires org owner/admin) and initializes its `team:<uuid>` sync scope.
func (s *Service) CreateOrgTeam(ctx context.Context, callerID, orgID uuid.UUID, req CreateOrgTeamRequest, ip *netip.Addr) (api.Team, error) {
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

	var orgPasswordSync bool
	if err := tx.QueryRow(ctx, `SELECT password_sync_enabled FROM organizations WHERE id = $1 FOR SHARE`, orgID).Scan(&orgPasswordSync); err != nil {
		if errors.Is(err, pgx.ErrNoRows) {
			return api.Team{}, ErrNotFound
		}
		return api.Team{}, err
	}

	role, err := requireRoleTx(ctx, tx, callerID, orgID)
	if err != nil {
		return api.Team{}, err
	}
	if role != "owner" && role != "admin" {
		return api.Team{}, ErrForbidden
	}

	var team api.Team
	err = tx.QueryRow(ctx, `
		INSERT INTO teams (name, slug, seat_limit, password_sync_enabled, organization_id)
		VALUES ($1, $2, NULL, $3, $4)
		RETURNING id, name, slug, seat_limit, password_sync_enabled, created_at
	`, name, slug, s.cfg.PasswordSync && orgPasswordSync, orgID).Scan(
		&team.TeamId, &team.Name, &team.Slug, &team.SeatLimit, &team.PasswordSyncEnabled, &team.CreatedAt,
	)
	if err != nil {
		var pgErr *pgconn.PgError
		if errors.As(err, &pgErr) && pgErr.Code == "23505" {
			return api.Team{}, ErrSlugConflict
		}
		return api.Team{}, fmt.Errorf("create org team: %w", err)
	}
	team.CreatedAt = team.CreatedAt.UTC()

	if _, err := tx.Exec(ctx, `
		INSERT INTO team_members (team_id, account_id, role, has_seat)
		VALUES ($1, $2, 'owner', TRUE)
	`, team.TeamId, callerID); err != nil {
		return api.Team{}, fmt.Errorf("add org team owner: %w", err)
	}

	if _, err := tx.Exec(ctx, `
		INSERT INTO sync_scopes (scope_type, owner_id, epoch, epoch_revision, head_revision)
		VALUES ('team', $1, 1, 1, 0)
	`, team.TeamId); err != nil {
		return api.Team{}, fmt.Errorf("create org team sync scope: %w", err)
	}

	if err := tx.Commit(ctx); err != nil {
		return api.Team{}, err
	}

	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &callerID,
		Action:         "org.team_created",
		TargetType:     "team",
		TargetID:       team.TeamId.String(),
		Metadata:       map[string]any{"organization_id": orgID.String(), "slug": team.Slug},
		IP:             ip,
	})
	return team, nil
}

// CreateInvitation creates a pending 7-day invitation to join an organization (owner/admin only).
func (s *Service) CreateInvitation(ctx context.Context, callerID, orgID uuid.UUID, req InviteOrgMemberRequest, ip *netip.Addr) (OrganizationInvitation, error) {
	roleStr := strings.ToLower(strings.TrimSpace(req.Role))
	if !isValidRole(roleStr) {
		return OrganizationInvitation{}, fmt.Errorf("%w: role must be owner, admin, editor, or viewer", ErrInvalidInput)
	}
	email, err := validateEmail(req.Email)
	if err != nil {
		return OrganizationInvitation{}, err
	}

	rawToken, err := qbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		return OrganizationInvitation{}, err
	}
	tokenHash := qbcrypto.SHA256Hex([]byte(rawToken))
	expiresAt := time.Now().UTC().Add(7 * 24 * time.Hour)

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return OrganizationInvitation{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var seatLimit *int
	if err := tx.QueryRow(ctx, `SELECT seat_limit FROM organizations WHERE id = $1 FOR NO KEY UPDATE`, orgID).Scan(&seatLimit); err != nil {
		if errors.Is(err, pgx.ErrNoRows) {
			return OrganizationInvitation{}, ErrNotFound
		}
		return OrganizationInvitation{}, err
	}

	callerRole, err := requireRoleTx(ctx, tx, callerID, orgID)
	if err != nil {
		return OrganizationInvitation{}, err
	}
	if callerRole != "owner" && callerRole != "admin" {
		return OrganizationInvitation{}, ErrForbidden
	}
	if roleStr == "owner" && callerRole != "owner" {
		return OrganizationInvitation{}, ErrForbidden
	}

	var alreadyMember bool
	if err := tx.QueryRow(ctx, `
		SELECT EXISTS(
			SELECT 1 FROM organization_members om
			JOIN accounts a ON a.id = om.account_id
			WHERE om.organization_id = $1 AND LOWER(a.email) = $2
		)
	`, orgID, email).Scan(&alreadyMember); err != nil {
		return OrganizationInvitation{}, err
	}
	if alreadyMember {
		return OrganizationInvitation{}, ErrConflict
	}

	var alreadyInvited bool
	if err := tx.QueryRow(ctx, `
		SELECT EXISTS(
			SELECT 1 FROM organization_invitations
			WHERE organization_id = $1 AND LOWER(email) = $2 AND accepted_at IS NULL AND expires_at > NOW()
		)
	`, orgID, email).Scan(&alreadyInvited); err != nil {
		return OrganizationInvitation{}, err
	}
	if alreadyInvited {
		return OrganizationInvitation{}, ErrConflict
	}

	if seatLimit != nil {
		var used, pending int
		if err := tx.QueryRow(ctx, `
			SELECT
				(SELECT COUNT(*) FROM organization_members WHERE organization_id = $1),
				(SELECT COUNT(*) FROM organization_invitations WHERE organization_id = $1 AND accepted_at IS NULL AND expires_at > NOW())
		`, orgID).Scan(&used, &pending); err != nil {
			return OrganizationInvitation{}, err
		}
		if used+pending >= *seatLimit {
			return OrganizationInvitation{}, ErrSeatLimitReached
		}
	}

	var inv OrganizationInvitation
	err = tx.QueryRow(ctx, `
		INSERT INTO organization_invitations (organization_id, email, role, token_hash, invited_by, expires_at)
		VALUES ($1, $2, $3, $4, $5, $6)
		RETURNING id, organization_id, email, role, expires_at, accepted_at, created_at
	`, orgID, email, roleStr, tokenHash, callerID, expiresAt).Scan(
		&inv.InvitationID, &inv.OrganizationID, &inv.Email, &inv.Role, &inv.ExpiresAt, &inv.AcceptedAt, &inv.CreatedAt,
	)
	if err != nil {
		return OrganizationInvitation{}, err
	}
	inv.ExpiresAt = inv.ExpiresAt.UTC()
	inv.CreatedAt = inv.CreatedAt.UTC()

	if err := tx.Commit(ctx); err != nil {
		return OrganizationInvitation{}, err
	}

	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &callerID,
		Action:         "org.invitation_created",
		TargetType:     "organization_invitation",
		TargetID:       inv.InvitationID.String(),
		Metadata:       map[string]any{"organization_id": orgID.String(), "role": inv.Role},
		IP:             ip,
	})
	return inv, nil
}

// RevokeInvitation deletes a pending organization invitation (owner/admin only).
func (s *Service) RevokeInvitation(ctx context.Context, callerID, orgID, invitationID uuid.UUID, ip *netip.Addr) error {
	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var locked uuid.UUID
	if err := tx.QueryRow(ctx, `SELECT id FROM organizations WHERE id = $1 FOR NO KEY UPDATE`, orgID).Scan(&locked); err != nil {
		if errors.Is(err, pgx.ErrNoRows) {
			return ErrNotFound
		}
		return err
	}

	callerRole, err := requireRoleTx(ctx, tx, callerID, orgID)
	if err != nil {
		return err
	}
	if callerRole != "owner" && callerRole != "admin" {
		return ErrForbidden
	}

	var invRole string
	if err := tx.QueryRow(ctx, `
		SELECT role FROM organization_invitations WHERE organization_id = $1 AND id = $2 AND accepted_at IS NULL FOR UPDATE
	`, orgID, invitationID).Scan(&invRole); err != nil {
		if errors.Is(err, pgx.ErrNoRows) {
			return ErrNotFound
		}
		return err
	}
	if invRole == "owner" && callerRole != "owner" {
		return ErrForbidden
	}

	tag, err := tx.Exec(ctx, `
		DELETE FROM organization_invitations WHERE organization_id = $1 AND id = $2 AND accepted_at IS NULL
	`, orgID, invitationID)
	if err != nil {
		return err
	}
	if tag.RowsAffected() == 0 {
		return ErrNotFound
	}
	if err := tx.Commit(ctx); err != nil {
		return err
	}
	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &callerID,
		Action:         "org.invitation_revoked",
		TargetType:     "organization_invitation",
		TargetID:       invitationID.String(),
		Metadata:       map[string]any{"organization_id": orgID.String()},
		IP:             ip,
	})
	return nil
}

// UpdateMember updates an organization member's role (owner/admin only, protecting last owner).
func (s *Service) UpdateMember(ctx context.Context, caller auth.Principal, orgID, memberID uuid.UUID, req UpdateOrgMemberRequest, ip *netip.Addr) (OrganizationMember, error) {
	roleStr := strings.ToLower(strings.TrimSpace(req.Role))
	if !isValidRole(roleStr) {
		return OrganizationMember{}, fmt.Errorf("%w: invalid organization role", ErrInvalidInput)
	}

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return OrganizationMember{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var locked uuid.UUID
	if err := tx.QueryRow(ctx, `SELECT id FROM organizations WHERE id = $1 FOR NO KEY UPDATE`, orgID).Scan(&locked); err != nil {
		if errors.Is(err, pgx.ErrNoRows) {
			return OrganizationMember{}, ErrNotFound
		}
		return OrganizationMember{}, err
	}

	callerRole, err := requireRoleTx(ctx, tx, caller.AccountID, orgID)
	if err != nil {
		return OrganizationMember{}, err
	}
	if callerRole != "owner" && callerRole != "admin" {
		return OrganizationMember{}, ErrForbidden
	}
	if roleStr == "owner" && callerRole != "owner" {
		return OrganizationMember{}, ErrForbidden
	}

	var curRole string
	if err := tx.QueryRow(ctx, `
		SELECT role FROM organization_members WHERE organization_id = $1 AND id = $2 FOR UPDATE
	`, orgID, memberID).Scan(&curRole); err != nil {
		if errors.Is(err, pgx.ErrNoRows) {
			return OrganizationMember{}, ErrNotFound
		}
		return OrganizationMember{}, err
	}
	if curRole == "owner" && callerRole != "owner" {
		return OrganizationMember{}, ErrForbidden
	}
	if curRole == "owner" && roleStr != "owner" {
		var owners int
		if err := tx.QueryRow(ctx, `SELECT COUNT(*) FROM organization_members WHERE organization_id = $1 AND role = 'owner'`, orgID).Scan(&owners); err != nil {
			return OrganizationMember{}, err
		}
		if owners <= 1 {
			return OrganizationMember{}, ErrLastOwner
		}
	}

	var updated OrganizationMember
	err = tx.QueryRow(ctx, `
		UPDATE organization_members om
		SET role = $3
		FROM accounts a
		WHERE om.id = $1 AND om.organization_id = $2 AND a.id = om.account_id
		RETURNING om.id, om.organization_id, om.account_id, a.email, a.display_name, om.role, om.invited_by, om.joined_at
	`, memberID, orgID, roleStr).Scan(
		&updated.MemberID, &updated.OrganizationID, &updated.AccountID, &updated.Email,
		&updated.DisplayName, &updated.Role, &updated.InvitedBy, &updated.JoinedAt,
	)
	if err != nil {
		return OrganizationMember{}, err
	}
	updated.JoinedAt = updated.JoinedAt.UTC()

	if err := tx.Commit(ctx); err != nil {
		return OrganizationMember{}, err
	}
	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &caller.AccountID,
		Action:         "org.member_updated",
		TargetType:     "organization_member",
		TargetID:       memberID.String(),
		Metadata:       map[string]any{"organization_id": orgID.String(), "role": updated.Role},
		IP:             ip,
	})
	return updated, nil
}

// RemoveMember removes a member from an organization (owner/admin only, protecting last owner).
func (s *Service) RemoveMember(ctx context.Context, caller auth.Principal, orgID, memberID uuid.UUID, ip *netip.Addr) error {
	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var locked uuid.UUID
	if err := tx.QueryRow(ctx, `SELECT id FROM organizations WHERE id = $1 FOR NO KEY UPDATE`, orgID).Scan(&locked); err != nil {
		if errors.Is(err, pgx.ErrNoRows) {
			return ErrNotFound
		}
		return err
	}

	callerRole, err := requireRoleTx(ctx, tx, caller.AccountID, orgID)
	if err != nil {
		return err
	}
	if callerRole != "owner" && callerRole != "admin" {
		return ErrForbidden
	}

	var targetRole string
	var targetAccountID uuid.UUID
	if err := tx.QueryRow(ctx, `
		SELECT role, account_id FROM organization_members WHERE organization_id = $1 AND id = $2 FOR UPDATE
	`, orgID, memberID).Scan(&targetRole, &targetAccountID); err != nil {
		if errors.Is(err, pgx.ErrNoRows) {
			return ErrNotFound
		}
		return err
	}
	if targetRole == "owner" {
		if callerRole != "owner" {
			return ErrForbidden
		}
		var owners int
		if err := tx.QueryRow(ctx, `SELECT COUNT(*) FROM organization_members WHERE organization_id = $1 AND role = 'owner'`, orgID).Scan(&owners); err != nil {
			return err
		}
		if owners <= 1 {
			return ErrLastOwner
		}
	}

	if _, err := tx.Exec(ctx, `DELETE FROM organization_members WHERE organization_id = $1 AND id = $2`, orgID, memberID); err != nil {
		return err
	}
	if _, err := tx.Exec(ctx, `DELETE FROM sync_stopped_org_devices WHERE organization_id = $1 AND account_id = $2`, orgID, targetAccountID); err != nil {
		return err
	}
	if err := tx.Commit(ctx); err != nil {
		return err
	}
	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &caller.AccountID,
		Action:         "org.member_removed",
		TargetType:     "organization_member",
		TargetID:       memberID.String(),
		Metadata:       map[string]any{"organization_id": orgID.String()},
		IP:             ip,
	})
	return nil
}

// ListIncomingInvitations returns all pending, non-expired organization and team invitations
// addressed to the signed-in account's email address.
func (s *Service) ListIncomingInvitations(ctx context.Context, accountID uuid.UUID) ([]IncomingInvitation, error) {
	var email string
	if err := s.pool.QueryRow(ctx, `SELECT LOWER(email) FROM accounts WHERE id = $1`, accountID).Scan(&email); err != nil {
		return nil, err
	}

	rows, err := s.pool.Query(ctx, `
		SELECT 'org' AS kind, oi.id, oi.organization_id, o.name, o.slug, oi.email, oi.role, inv.email, oi.expires_at, oi.created_at
		FROM organization_invitations oi
		JOIN organizations o ON o.id = oi.organization_id
		LEFT JOIN accounts inv ON inv.id = oi.invited_by
		WHERE LOWER(oi.email) = $1
		  AND oi.accepted_at IS NULL
		  AND oi.expires_at > NOW()
		UNION ALL
		SELECT 'team' AS kind, ti.id, ti.team_id, t.name, t.slug, ti.email, ti.role, inv.email, ti.expires_at, ti.created_at
		FROM team_invitations ti
		JOIN teams t ON t.id = ti.team_id
		LEFT JOIN accounts inv ON inv.id = ti.invited_by
		WHERE LOWER(ti.email) = $1
		  AND ti.accepted_at IS NULL
		  AND ti.expires_at > NOW()
		ORDER BY created_at DESC
	`, email)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	out := make([]IncomingInvitation, 0)
	for rows.Next() {
		var item IncomingInvitation
		if err := rows.Scan(
			&item.Kind, &item.InvitationID, &item.TargetID, &item.TargetName, &item.TargetSlug,
			&item.Email, &item.Role, &item.InvitedBy, &item.ExpiresAt, &item.CreatedAt,
		); err != nil {
			return nil, err
		}
		item.ExpiresAt = item.ExpiresAt.UTC()
		item.CreatedAt = item.CreatedAt.UTC()
		out = append(out, item)
	}
	return out, rows.Err()
}

// AcceptOrgInvitation accepts a pending organization invitation belonging to accountID's email.
func (s *Service) AcceptOrgInvitation(ctx context.Context, accountID, invitationID uuid.UUID, ip *netip.Addr) (Organization, error) {
	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return Organization{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var accountEmail string
	if err := tx.QueryRow(ctx, `SELECT LOWER(email) FROM accounts WHERE id = $1`, accountID).Scan(&accountEmail); err != nil {
		return Organization{}, err
	}

	var orgID uuid.UUID
	var invEmail, role string
	var invitedBy *uuid.UUID
	err = tx.QueryRow(ctx, `
		SELECT organization_id, LOWER(email), role, invited_by
		FROM organization_invitations
		WHERE id = $1 AND accepted_at IS NULL AND expires_at > NOW()
		FOR UPDATE
	`, invitationID).Scan(&orgID, &invEmail, &role, &invitedBy)
	if errors.Is(err, pgx.ErrNoRows) {
		return Organization{}, ErrNotFound
	}
	if err != nil {
		return Organization{}, err
	}
	if invEmail != accountEmail {
		return Organization{}, ErrForbidden
	}

	var seatLimit *int
	if err := tx.QueryRow(ctx, `SELECT seat_limit FROM organizations WHERE id = $1 FOR NO KEY UPDATE`, orgID).Scan(&seatLimit); err != nil {
		if errors.Is(err, pgx.ErrNoRows) {
			return Organization{}, ErrNotFound
		}
		return Organization{}, err
	}
	if seatLimit != nil {
		var used int
		if err := tx.QueryRow(ctx, `SELECT COUNT(*) FROM organization_members WHERE organization_id = $1`, orgID).Scan(&used); err != nil {
			return Organization{}, err
		}
		if used >= *seatLimit {
			return Organization{}, ErrSeatLimitReached
		}
	}

	if _, err := tx.Exec(ctx, `
		INSERT INTO organization_members (organization_id, account_id, role, invited_by)
		VALUES ($1, $2, $3, $4)
		ON CONFLICT (organization_id, account_id) DO NOTHING
	`, orgID, accountID, role, invitedBy); err != nil {
		return Organization{}, err
	}

	if _, err := tx.Exec(ctx, `UPDATE organization_invitations SET accepted_at = NOW() WHERE id = $1`, invitationID); err != nil {
		return Organization{}, err
	}

	var org Organization
	if err := tx.QueryRow(ctx, `
		SELECT o.id, o.name, o.slug, om.role, o.seat_limit, o.password_sync_enabled,
		       (SELECT COUNT(*) FROM organization_members m WHERE m.organization_id = o.id),
		       (SELECT COUNT(*) FROM teams t WHERE t.organization_id = o.id),
		       o.created_at
		FROM organizations o
		JOIN organization_members om ON om.organization_id = o.id AND om.account_id = $2
		WHERE o.id = $1
	`, orgID, accountID).Scan(
		&org.OrganizationID, &org.Name, &org.Slug, &org.Role,
		&org.SeatLimit, &org.PasswordSyncEnabled,
		&org.MemberCount, &org.TeamCount, &org.CreatedAt,
	); err != nil {
		return Organization{}, err
	}
	org.SyncScope = "org:" + org.OrganizationID.String()
	org.CreatedAt = org.CreatedAt.UTC()

	if err := tx.Commit(ctx); err != nil {
		return Organization{}, err
	}

	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &accountID,
		Action:         "org.invitation_accepted",
		TargetType:     "organization",
		TargetID:       orgID.String(),
		Metadata:       map[string]any{"invitation_id": invitationID.String(), "role": role},
		IP:             ip,
	})
	return org, nil
}

// DeclineOrgInvitation declines and deletes a pending organization invitation addressed to accountID's email.
func (s *Service) DeclineOrgInvitation(ctx context.Context, accountID, invitationID uuid.UUID, ip *netip.Addr) error {
	var accountEmail string
	if err := s.pool.QueryRow(ctx, `SELECT LOWER(email) FROM accounts WHERE id = $1`, accountID).Scan(&accountEmail); err != nil {
		return err
	}
	tag, err := s.pool.Exec(ctx, `
		DELETE FROM organization_invitations
		WHERE id = $1 AND LOWER(email) = $2 AND accepted_at IS NULL
	`, invitationID, accountEmail)
	if err != nil {
		return err
	}
	if tag.RowsAffected() == 0 {
		return ErrNotFound
	}
	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &accountID,
		Action:         "org.invitation_declined",
		TargetType:     "organization_invitation",
		TargetID:       invitationID.String(),
		IP:             ip,
	})
	return nil
}

func (s *Service) requireRole(ctx context.Context, accountID, orgID uuid.UUID) (string, error) {
	var role string
	err := s.pool.QueryRow(ctx, `
		SELECT role FROM organization_members WHERE organization_id = $1 AND account_id = $2
	`, orgID, accountID).Scan(&role)
	if errors.Is(err, pgx.ErrNoRows) {
		return "", ErrNotFound
	}
	return role, err
}

func requireRoleTx(ctx context.Context, tx pgx.Tx, accountID, orgID uuid.UUID) (string, error) {
	var role string
	err := tx.QueryRow(ctx, `
		SELECT role FROM organization_members WHERE organization_id = $1 AND account_id = $2
	`, orgID, accountID).Scan(&role)
	if errors.Is(err, pgx.ErrNoRows) {
		return "", ErrNotFound
	}
	return role, err
}
