package httpapi

import (
	"errors"
	"net/http"
	"strings"

	"github.com/google/uuid"

	"github.com/pixelhaven/qrybase/cloud/internal/api"
	"github.com/pixelhaven/qrybase/cloud/internal/auth"
	"github.com/pixelhaven/qrybase/cloud/internal/billing"
	"github.com/pixelhaven/qrybase/cloud/internal/identity"
)

type accountProfileWithAdmin struct {
	api.AccountProfile
	IsSuperadmin bool `json:"is_superadmin"`
}

func (s *Server) requireSuperadmin(w http.ResponseWriter, r *http.Request) (auth.Principal, identity.Account, bool) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return auth.Principal{}, identity.Account{}, false
	}
	acc, err := s.identity.GetByID(r.Context(), p.AccountID)
	if err != nil {
		WriteProblem(w, http.StatusUnauthorized, "unauthorized", "Unauthorized", "account unavailable")
		return auth.Principal{}, identity.Account{}, false
	}
	if !s.identity.IsSuperadmin(r.Context(), acc) {
		WriteProblem(w, http.StatusForbidden, "superadmin_required", "Forbidden", "superadmin privileges required")
		return auth.Principal{}, identity.Account{}, false
	}
	return p, acc, true
}

func (s *Server) handleGetAdminAccess(w http.ResponseWriter, r *http.Request) {
	if _, _, ok := s.requireSuperadmin(w, r); !ok {
		return
	}
	settings, err := s.identity.GetAccessSettings(r.Context())
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to load access settings")
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, settings)
}

func (s *Server) handlePutAdminAccess(w http.ResponseWriter, r *http.Request) {
	p, _, ok := s.requireSuperadmin(w, r)
	if !ok {
		return
	}
	var req struct {
		SuperadminEmails  []string `json:"superadmin_emails"`
		SuperadminDomains []string `json:"superadmin_domains"`
		AllowedDomains    []string `json:"allowed_domains"`
		EmailLoginMode    *string  `json:"email_login_mode"`
	}
	if _, ok := decodeJSONBody(w, r, 32*1024, &req); !ok {
		return
	}
	updated, err := s.identity.UpdateAccessSettings(
		r.Context(), p.AccountID, req.SuperadminEmails, req.SuperadminDomains, req.AllowedDomains, req.EmailLoginMode, ExtractClientIP(r, s.cfg),
	)
	if err != nil {
		if errors.Is(err, identity.ErrEmailConfigRequired) {
			WriteProblem(w, http.StatusBadRequest, "email_config_required", "Outbound Email Required", err.Error())
			return
		}
		if errors.Is(err, identity.ErrInvalidInput) {
			WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", err.Error())
			return
		}
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to save access settings")
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, updated)
}

func (s *Server) handleGetAdminAccounts(w http.ResponseWriter, r *http.Request) {
	if _, _, ok := s.requireSuperadmin(w, r); !ok {
		return
	}
	accounts, err := s.identity.ListAccounts(r.Context(), 200)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to list accounts")
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, map[string]any{"accounts": accounts})
}

func (s *Server) handleGetAdminOrgs(w http.ResponseWriter, r *http.Request) {
	if _, _, ok := s.requireSuperadmin(w, r); !ok {
		return
	}
	rows, err := s.pool.Query(r.Context(), `
		SELECT o.id, o.name, o.slug,
		       (SELECT COUNT(*) FROM organization_members om WHERE om.organization_id = o.id) AS member_count,
		       o.created_at
		FROM organizations o
		ORDER BY o.created_at DESC
		LIMIT 200
	`)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to list organizations")
		return
	}
	defer rows.Close()
	type orgItem struct {
		OrganizationID uuid.UUID `json:"organization_id"`
		Name           string    `json:"name"`
		Slug           string    `json:"slug"`
		MemberCount    int       `json:"member_count"`
		CreatedAt      any       `json:"created_at"`
	}
	out := make([]orgItem, 0)
	for rows.Next() {
		var it orgItem
		if err := rows.Scan(&it.OrganizationID, &it.Name, &it.Slug, &it.MemberCount, &it.CreatedAt); err != nil {
			WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to scan organizations")
			return
		}
		out = append(out, it)
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, map[string]any{"organizations": out})
}

func (s *Server) handleListAdminPlanAdjustments(w http.ResponseWriter, r *http.Request) {
	if _, _, ok := s.requireSuperadmin(w, r); !ok {
		return
	}
	list, err := s.adjustments.ListAdjustments(r.Context())
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to list plan adjustments")
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, map[string]any{"adjustments": list})
}

func (s *Server) handleCreateAdminPlanAdjustment(w http.ResponseWriter, r *http.Request) {
	p, _, ok := s.requireSuperadmin(w, r)
	if !ok {
		return
	}
	var req billing.CreatePlanAdjustmentRequest
	if _, ok := decodeJSONBody(w, r, 32*1024, &req); !ok {
		return
	}
	adj, inv, err := s.adjustments.CreateAdjustment(r.Context(), &p.AccountID, req, ExtractClientIP(r, s.cfg))
	if err != nil {
		writeBillingError(w, err)
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusCreated, map[string]any{
		"adjustment": adj,
		"invoice":    inv,
	})
}

func (s *Server) handleRevokeAdminPlanAdjustment(w http.ResponseWriter, r *http.Request) {
	p, _, ok := s.requireSuperadmin(w, r)
	if !ok {
		return
	}
	adjID, err := uuid.Parse(strings.TrimSpace(r.PathValue("adjustmentId")))
	if err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "invalid adjustmentId UUID")
		return
	}
	if err := s.adjustments.RevokeAdjustment(r.Context(), adjID, p.AccountID, ExtractClientIP(r, s.cfg)); err != nil {
		writeBillingError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

func (s *Server) handleGenerateBillForAdjustment(w http.ResponseWriter, r *http.Request) {
	p, _, ok := s.requireSuperadmin(w, r)
	if !ok {
		return
	}
	adjID, err := uuid.Parse(strings.TrimSpace(r.PathValue("adjustmentId")))
	if err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "invalid adjustmentId UUID")
		return
	}
	inv, err := s.adjustments.GenerateBillForAdjustment(r.Context(), adjID, &p.AccountID, ExtractClientIP(r, s.cfg))
	if err != nil {
		writeBillingError(w, err)
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusCreated, map[string]any{"invoice": inv})
}

func (s *Server) handleListAdminInvoices(w http.ResponseWriter, r *http.Request) {
	if _, _, ok := s.requireSuperadmin(w, r); !ok {
		return
	}
	invoices, err := s.adjustments.ListAllInvoices(r.Context(), 200)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to list invoices")
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, map[string]any{"invoices": invoices})
}

func (s *Server) handleVoidAdminInvoice(w http.ResponseWriter, r *http.Request) {
	p, _, ok := s.requireSuperadmin(w, r)
	if !ok {
		return
	}
	invID, err := uuid.Parse(strings.TrimSpace(r.PathValue("invoiceId")))
	if err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_request", "Bad Request", "invalid invoiceId UUID")
		return
	}
	if err := s.adjustments.VoidInvoice(r.Context(), invID, p.AccountID, ExtractClientIP(r, s.cfg)); err != nil {
		writeBillingError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

func (s *Server) handleGetBillingInvoices(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	invoices, err := s.adjustments.ListInvoicesForAccount(r.Context(), p.AccountID, 100)
	if err != nil {
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to list invoices")
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	WriteJSON(w, http.StatusOK, map[string]any{"invoices": invoices})
}
