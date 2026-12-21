package httpapi

import (
	"errors"
	"net/http"

	"github.com/google/uuid"

	"github.com/pixelhaven/qrybase/cloud/internal/orgs"
	"github.com/pixelhaven/qrybase/cloud/internal/teams"
)

// =============================================================================
// Organizations, Org Teams & Unified Incoming Invitations (/v2/orgs/*, /v2/invitations/*)
// =============================================================================

func (s *Server) handleListOrganizations(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	list, err := s.orgs.List(r.Context(), p.AccountID)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to list organizations")
		return
	}
	WriteJSON(w, http.StatusOK, map[string]any{"organizations": list})
}

func (s *Server) handleCreateOrganization(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	var req orgs.CreateOrganizationRequest
	if _, ok := decodeJSONBody(w, r, 32*1024, &req); !ok {
		return
	}
	org, err := s.orgs.Create(r.Context(), p.AccountID, req, ExtractClientIP(r, s.cfg))
	if err != nil {
		writeOrgError(w, err)
		return
	}
	WriteJSON(w, http.StatusCreated, org)
}

func (s *Server) handleGetOrganization(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	orgID, err := uuid.Parse(r.PathValue("orgId"))
	if err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "invalid organization id")
		return
	}
	detail, err := s.orgs.GetDetail(r.Context(), p.AccountID, orgID)
	if err != nil {
		writeOrgError(w, err)
		return
	}
	WriteJSON(w, http.StatusOK, detail)
}

func (s *Server) handleCreateOrgTeam(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	orgID, err := uuid.Parse(r.PathValue("orgId"))
	if err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "invalid organization id")
		return
	}
	var req orgs.CreateOrgTeamRequest
	if _, ok := decodeJSONBody(w, r, 32*1024, &req); !ok {
		return
	}
	team, err := s.orgs.CreateOrgTeam(r.Context(), p.AccountID, orgID, req, ExtractClientIP(r, s.cfg))
	if err != nil {
		writeOrgError(w, err)
		return
	}
	WriteJSON(w, http.StatusCreated, team)
}

func (s *Server) handleCreateOrgInvitation(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	orgID, err := uuid.Parse(r.PathValue("orgId"))
	if err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "invalid organization id")
		return
	}
	var req orgs.InviteOrgMemberRequest
	if _, ok := decodeJSONBody(w, r, 16*1024, &req); !ok {
		return
	}
	inv, err := s.orgs.CreateInvitation(r.Context(), p.AccountID, orgID, req, ExtractClientIP(r, s.cfg))
	if err != nil {
		writeOrgError(w, err)
		return
	}
	orgName := "a QryBase organization"
	if det, dErr := s.orgs.GetDetail(r.Context(), p.AccountID, orgID); dErr == nil && det.Organization.Name != "" {
		orgName = det.Organization.Name
	}
	inviterName := ""
	if caller, cErr := s.identity.GetByID(r.Context(), p.AccountID); cErr == nil {
		inviterName = caller.DisplayName
	}
	s.dispatchInvitationEmailAsync(inv.Email, orgName, inviterName, inv.Role)
	WriteJSON(w, http.StatusCreated, inv)
}

func (s *Server) handleRevokeOrgInvitation(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	orgID, err := uuid.Parse(r.PathValue("orgId"))
	if err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "invalid organization id")
		return
	}
	invID, err := uuid.Parse(r.PathValue("invitationId"))
	if err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "invalid invitation id")
		return
	}
	if err := s.orgs.RevokeInvitation(r.Context(), p.AccountID, orgID, invID, ExtractClientIP(r, s.cfg)); err != nil {
		writeOrgError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

func (s *Server) handleUpdateOrgMember(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	orgID, err := uuid.Parse(r.PathValue("orgId"))
	if err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "invalid organization id")
		return
	}
	memberID, err := uuid.Parse(r.PathValue("memberId"))
	if err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "invalid member id")
		return
	}
	var req orgs.UpdateOrgMemberRequest
	if _, ok := decodeJSONBody(w, r, 16*1024, &req); !ok {
		return
	}
	m, err := s.orgs.UpdateMember(r.Context(), p, orgID, memberID, req, ExtractClientIP(r, s.cfg))
	if err != nil {
		writeOrgError(w, err)
		return
	}
	WriteJSON(w, http.StatusOK, m)
}

func (s *Server) handleRemoveOrgMember(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	orgID, err := uuid.Parse(r.PathValue("orgId"))
	if err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "invalid organization id")
		return
	}
	memberID, err := uuid.Parse(r.PathValue("memberId"))
	if err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "invalid member id")
		return
	}
	if err := s.orgs.RemoveMember(r.Context(), p, orgID, memberID, ExtractClientIP(r, s.cfg)); err != nil {
		writeOrgError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

func (s *Server) handleListIncomingInvitations(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	list, err := s.orgs.ListIncomingInvitations(r.Context(), p.AccountID)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to list incoming invitations")
		return
	}
	WriteJSON(w, http.StatusOK, map[string]any{"invitations": list})
}

func (s *Server) handleAcceptIncomingInvitation(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	kind := r.PathValue("kind")
	invID, err := uuid.Parse(r.PathValue("invitationId"))
	if err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "invalid invitation id")
		return
	}
	ip := ExtractClientIP(r, s.cfg)
	switch kind {
	case "org":
		org, err := s.orgs.AcceptOrgInvitation(r.Context(), p.AccountID, invID, ip)
		if err != nil {
			writeOrgError(w, err)
			return
		}
		WriteJSON(w, http.StatusOK, map[string]any{"kind": "org", "organization": org})
	case "team":
		team, err := s.teams.AcceptInvitation(r.Context(), p.AccountID, invID, ip)
		if err != nil {
			writeTeamError(w, err)
			return
		}
		WriteJSON(w, http.StatusOK, map[string]any{"kind": "team", "team": team})
	default:
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "invitation kind must be 'org' or 'team'")
	}
}

func (s *Server) handleDeclineIncomingInvitation(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	kind := r.PathValue("kind")
	invID, err := uuid.Parse(r.PathValue("invitationId"))
	if err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "invalid invitation id")
		return
	}
	ip := ExtractClientIP(r, s.cfg)
	switch kind {
	case "org":
		if err := s.orgs.DeclineOrgInvitation(r.Context(), p.AccountID, invID, ip); err != nil {
			writeOrgError(w, err)
			return
		}
		w.WriteHeader(http.StatusNoContent)
	case "team":
		if err := s.teams.DeclineInvitation(r.Context(), p.AccountID, invID, ip); err != nil {
			writeTeamError(w, err)
			return
		}
		w.WriteHeader(http.StatusNoContent)
	default:
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "invitation kind must be 'org' or 'team'")
	}
}

func writeOrgError(w http.ResponseWriter, err error) {
	switch {
	case errors.Is(err, orgs.ErrForbidden), errors.Is(err, teams.ErrForbidden):
		WriteProblem(w, http.StatusForbidden, "forbidden", "Forbidden", err.Error())
	case errors.Is(err, orgs.ErrNotFound), errors.Is(err, teams.ErrNotFound):
		WriteProblem(w, http.StatusNotFound, "not_found", "Not Found", err.Error())
	case errors.Is(err, orgs.ErrSlugConflict):
		WriteProblem(w, http.StatusConflict, "slug_exists", "Conflict", err.Error())
	case errors.Is(err, orgs.ErrConflict):
		WriteProblem(w, http.StatusConflict, "org_conflict", "Conflict", err.Error())
	case errors.Is(err, orgs.ErrLastOwner):
		WriteProblem(w, http.StatusConflict, "last_owner", "Conflict", err.Error())
	case errors.Is(err, orgs.ErrSeatLimitReached):
		WriteProblem(w, http.StatusConflict, "seat_limit_reached", "Conflict", err.Error())
	case errors.Is(err, orgs.ErrInvalidInput):
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
	default:
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "organization operation failed")
	}
}
