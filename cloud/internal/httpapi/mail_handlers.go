package httpapi

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"strings"
	"time"

	"github.com/pixelhaven/qrybase/cloud/internal/identity"
)

func (s *Server) handleResendEmailVerification(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	if !s.mailer.Enabled() {
		WriteProblem(w, http.StatusServiceUnavailable, "mail_disabled", "Service Unavailable", "outbound email is not configured on this server")
		return
	}
	acc, err := s.identity.GetByID(r.Context(), p.AccountID)
	if err != nil {
		WriteProblem(w, http.StatusUnauthorized, "unauthorized", "Unauthorized", "account unavailable")
		return
	}
	if acc.EmailVerifiedAt != nil {
		WriteJSON(w, http.StatusOK, map[string]any{"verified": true, "sent": false})
		return
	}

	code, waitSec, err := s.identity.CreateEmailOTP(r.Context(), &acc.ID, acc.Email, identity.OTPPurposeVerifyEmail, 15*time.Minute, 60*time.Second)
	if err != nil {
		if errors.Is(err, identity.ErrOTPCooldown) {
			w.Header().Set("Retry-After", fmt.Sprintf("%d", waitSec))
			WriteProblem(w, http.StatusTooManyRequests, "otp_cooldown", "Too Many Requests", fmt.Sprintf("Please wait %d seconds before requesting another code.", waitSec))
			return
		}
		WriteProblem(w, http.StatusInternalServerError, "internal_error", "Internal Server Error", "failed to generate verification code")
		return
	}

	if err := s.mailer.SendVerificationOTP(r.Context(), acc.Email, acc.DisplayName, code, 15*time.Minute); err != nil {
		s.logger.Warn("send_verification_otp_failed", "error", err.Error())
		WriteProblem(w, http.StatusBadGateway, "mail_delivery_failed", "Bad Gateway", "could not deliver verification email right now")
		return
	}
	WriteJSON(w, http.StatusOK, map[string]any{"verified": false, "sent": true, "retry_after": 60})
}

func (s *Server) handleVerifyEmailOTP(w http.ResponseWriter, r *http.Request) {
	p, ok := s.requireAuth(w, r)
	if !ok {
		return
	}
	var req struct {
		Code string `json:"code"`
	}
	if _, ok := decodeJSONBody(w, r, 4*1024, &req); !ok {
		return
	}
	acc, err := s.identity.GetByID(r.Context(), p.AccountID)
	if err != nil {
		WriteProblem(w, http.StatusUnauthorized, "unauthorized", "Unauthorized", "account unavailable")
		return
	}
	if acc.EmailVerifiedAt != nil {
		WriteJSON(w, http.StatusOK, map[string]any{"verified": true})
		return
	}

	if _, err := s.identity.VerifyEmailOTP(r.Context(), acc.Email, identity.OTPPurposeVerifyEmail, req.Code, ExtractClientIP(r, s.cfg)); err != nil {
		WriteProblem(w, http.StatusBadRequest, "invalid_otp", "Bad Request", "Invalid or expired verification code.")
		return
	}
	WriteJSON(w, http.StatusOK, map[string]any{"verified": true})
}

func (s *Server) dispatchInvitationEmailAsync(toEmail, targetName, inviterName, role string) {
	if !s.mailer.Enabled() || strings.TrimSpace(toEmail) == "" {
		return
	}
	portalURL := strings.TrimRight(s.cfg.PublicAccountOrigin, "/") + "/portal"
	if s.cfg.Profile == "saas" {
		portalURL = "https://account.qrybase.dev/"
	}
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
		defer cancel()
		if err := s.mailer.SendInvitation(ctx, toEmail, targetName, inviterName, role, portalURL); err != nil {
			s.logger.Warn("send_invitation_email_failed", "target", targetName, "error", err.Error())
		}
	}()
}
