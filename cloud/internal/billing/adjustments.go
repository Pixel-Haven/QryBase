package billing

import (
	"context"
	"errors"
	"fmt"
	"math"
	"net/netip"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/pixelhaven/qrybase/cloud/internal/audit"
)

// PlanAdjustment represents a superadmin-configured pricing / plan override for an account or organization.
type PlanAdjustment struct {
	ID              uuid.UUID  `json:"id"`
	TargetType      string     `json:"target_type"` // "account" | "org"
	TargetAccountID *uuid.UUID `json:"target_account_id,omitempty"`
	TargetEmail     string     `json:"target_email,omitempty"`
	TargetOrgID     *uuid.UUID `json:"target_org_id,omitempty"`
	TargetName      string     `json:"target_name,omitempty"`
	PlanID          string     `json:"plan_id"`
	BillingInterval string     `json:"billing_interval"`
	Seats           int        `json:"seats"`
	DiscountType    string     `json:"discount_type"` // "comp" | "percent" | "fixed"
	DiscountPercent float64    `json:"discount_percent"`
	FixedPriceCents *int64     `json:"fixed_price_cents,omitempty"`
	Currency        string     `json:"currency"`
	SubtotalCents   int64      `json:"subtotal_cents"`
	DiscountCents   int64      `json:"discount_cents"`
	FinalTotalCents int64      `json:"final_total_cents"`
	Reason          string     `json:"reason"`
	Active          bool       `json:"active"`
	EffectiveFrom   time.Time  `json:"effective_from"`
	ExpiresAt       *time.Time `json:"expires_at,omitempty"`
	CreatedAt       time.Time  `json:"created_at"`
}

// CreatePlanAdjustmentRequest is accepted by POST /v2/admin/plan-adjustments.
type CreatePlanAdjustmentRequest struct {
	TargetType      string     `json:"target_type"` // "account" | "org"
	TargetEmail     string     `json:"target_email,omitempty"`
	TargetAccountID *uuid.UUID `json:"target_account_id,omitempty"`
	TargetOrgID     *uuid.UUID `json:"target_org_id,omitempty"`
	PlanID          string     `json:"plan_id"`
	BillingInterval string     `json:"billing_interval"`
	Seats           int        `json:"seats"`
	DiscountType    string     `json:"discount_type"` // "comp" | "percent" | "fixed"
	DiscountPercent float64    `json:"discount_percent"`
	FixedPriceCents *int64     `json:"fixed_price_cents,omitempty"`
	Currency        string     `json:"currency,omitempty"`
	Reason          string     `json:"reason"`
	ExpiresAt       *time.Time `json:"expires_at,omitempty"`
	GenerateBill    *bool      `json:"generate_bill,omitempty"`
}

// InvoiceRecord represents an itemized bill generated for a paid or adjusted (including $0.00 comp) billing period.
type InvoiceRecord struct {
	ID              uuid.UUID  `json:"id"`
	InvoiceNumber   string     `json:"invoice_number"`
	TargetType      string     `json:"target_type"`
	AccountID       *uuid.UUID `json:"account_id,omitempty"`
	OrgID           *uuid.UUID `json:"org_id,omitempty"`
	BilledToEmail   string     `json:"billed_to_email"`
	BilledToName    string     `json:"billed_to_name"`
	PlanID          string     `json:"plan_id"`
	PlanName        string     `json:"plan_name"`
	BillingInterval string     `json:"billing_interval"`
	Seats           int        `json:"seats"`
	Currency        string     `json:"currency"`
	SubtotalCents   int64      `json:"subtotal_cents"`
	DiscountCents   int64      `json:"discount_cents"`
	TotalCents      int64      `json:"total_cents"`
	DiscountType    string     `json:"discount_type"`
	DiscountPercent float64    `json:"discount_percent"`
	DiscountLabel   string     `json:"discount_label"`
	AdjustmentID    *uuid.UUID `json:"adjustment_id,omitempty"`
	PaymentID       *uuid.UUID `json:"payment_id,omitempty"`
	PaymentMethod   string     `json:"payment_method"`
	Status          string     `json:"status"`
	PeriodStart     time.Time  `json:"period_start"`
	PeriodEnd       time.Time  `json:"period_end"`
	IssuedAt        time.Time  `json:"issued_at"`
	PaidAt          *time.Time `json:"paid_at,omitempty"`
	Notes           string     `json:"notes,omitempty"`
}

// AdjustmentStore manages custom plan adjustments and itemized billing invoices locally in PostgreSQL 18.
type AdjustmentStore struct {
	pool      *pgxpool.Pool
	mvrPerUSD float64
	audit     *audit.Logger
	nowFunc   func() time.Time
}

// NewAdjustmentStore creates a PostgreSQL-backed AdjustmentStore.
func NewAdjustmentStore(pool *pgxpool.Pool, mvrPerUSD float64, auditLog *audit.Logger) *AdjustmentStore {
	if mvrPerUSD <= 0 {
		mvrPerUSD = DefaultSwipeMVRPerUSD
	}
	return &AdjustmentStore{
		pool:      pool,
		mvrPerUSD: mvrPerUSD,
		audit:     auditLog,
		nowFunc:   func() time.Time { return time.Now().UTC() },
	}
}

func planDisplayName(planID string) string {
	switch planID {
	case "team":
		return "QryBase Team"
	case "pro":
		return "QryBase Pro"
	default:
		return "Local / Free"
	}
}

func planRank(planID string) int {
	switch planID {
	case "team":
		return 3
	case "pro":
		return 2
	default:
		return 1
	}
}

// ComputeAdjustmentAmounts returns (subtotalCents, discountCents, finalTotalCents, effectivePercent).
func ComputeAdjustmentAmounts(
	planID, interval string,
	seats int,
	currency string,
	mvrPerUSD float64,
	discountType string,
	discountPercent float64,
	fixedPriceCents *int64,
) (int64, int64, int64, float64) {
	if seats < 1 {
		seats = 1
	}
	if planID == "free" {
		return 0, 0, 0, 0
	}
	cur := SwipeCurrency(strings.ToUpper(strings.TrimSpace(currency)))
	if cur != SwipeCurrencyMVR {
		cur = SwipeCurrencyUSD
	}
	listAmt, err := AuthoritativePlanAmount(planID, interval, seats, cur, mvrPerUSD)
	if err != nil {
		return 0, 0, 0, 0
	}
	subtotal := int64(math.Round(listAmt * 100))
	switch discountType {
	case "comp":
		return subtotal, subtotal, 0, 100
	case "fixed":
		final := int64(0)
		if fixedPriceCents != nil && *fixedPriceCents >= 0 {
			final = *fixedPriceCents
		}
		if final > subtotal {
			return final, 0, final, 0
		}
		disc := subtotal - final
		pct := 0.0
		if subtotal > 0 {
			pct = math.Round((float64(disc)/float64(subtotal))*10000) / 100
		}
		return subtotal, disc, final, pct
	case "percent":
		pct := math.Max(0, math.Min(100, discountPercent))
		disc := int64(math.Round(float64(subtotal) * (pct / 100.0)))
		if disc > subtotal {
			disc = subtotal
		}
		return subtotal, disc, subtotal - disc, pct
	default:
		return subtotal, 0, subtotal, 0
	}
}

func formatDiscountLabel(discountType string, pct float64, reason string) string {
	r := strings.TrimSpace(reason)
	switch discountType {
	case "comp":
		if r != "" {
			return fmt.Sprintf("%s (100%% Comp)", r)
		}
		return "100% Complimentary Plan Adjustment"
	case "percent":
		if r != "" {
			return fmt.Sprintf("%s (%.0f%% off)", r, pct)
		}
		return fmt.Sprintf("Adjusted Plan Discount (%.0f%% off)", pct)
	case "fixed":
		if r != "" {
			return fmt.Sprintf("%s (Custom Negotiated Rate)", r)
		}
		return "Custom Negotiated Rate"
	default:
		return r
	}
}

func (s *AdjustmentStore) enrichAdjustment(adj *PlanAdjustment) {
	sub, disc, total, effPct := ComputeAdjustmentAmounts(
		adj.PlanID, adj.BillingInterval, adj.Seats, adj.Currency, s.mvrPerUSD,
		adj.DiscountType, adj.DiscountPercent, adj.FixedPriceCents,
	)
	adj.SubtotalCents = sub
	adj.DiscountCents = disc
	adj.FinalTotalCents = total
	if adj.DiscountType == "comp" {
		adj.DiscountPercent = 100
	} else if adj.DiscountType == "fixed" {
		adj.DiscountPercent = effPct
	}
}

// SeedCreatorAdjustments idempotently provisions 100% comp Team plans + itemized $0.00 bills for the
// founding Pixel Haven creators on PixelHaven-hosted QryBase Cloud (PROFILE=saas ONLY).
func (s *AdjustmentStore) SeedCreatorAdjustments(ctx context.Context) error {
	if s == nil || s.pool == nil {
		return nil
	}
	creators := []struct {
		email  string
		name   string
		reason string
	}{
		{email: "hello@pixelhaven.mv", name: "Pixel Haven (Creator)", reason: "Founding Creator — Pixel Haven"},
		{email: "masigning@gmail.com", name: "Pixel Haven Co-Creator", reason: "Founding Creator — Pixel Haven"},
	}

	for _, c := range creators {
		var existingID uuid.UUID
		err := s.pool.QueryRow(ctx, `
			SELECT id
			FROM billing_plan_adjustments
			WHERE target_type = 'account' AND LOWER(target_email) = LOWER($1) AND active = TRUE
			LIMIT 1
		`, c.email).Scan(&existingID)
		if errors.Is(err, pgx.ErrNoRows) {
			var accID *uuid.UUID
			var foundID uuid.UUID
			if aErr := s.pool.QueryRow(ctx, `SELECT id FROM accounts WHERE LOWER(email) = LOWER($1)`, c.email).Scan(&foundID); aErr == nil {
				accID = &foundID
			}
			genBill := true
			_, _, createErr := s.CreateAdjustment(ctx, nil, CreatePlanAdjustmentRequest{
				TargetType:      "account",
				TargetEmail:     c.email,
				TargetAccountID: accID,
				PlanID:          "team",
				BillingInterval: "annual",
				Seats:           10,
				DiscountType:    "comp",
				DiscountPercent: 100,
				Currency:        "USD",
				Reason:          c.reason,
				GenerateBill:    &genBill,
			}, nil)
			if createErr != nil {
				return fmt.Errorf("seed creator adjustment %s: %w", c.email, createErr)
			}
		} else if err == nil {
			// Ensure at least one itemized bill exists for the seeded creator adjustment.
			var hasBill bool
			if bErr := s.pool.QueryRow(ctx, `SELECT EXISTS(SELECT 1 FROM billing_invoices WHERE adjustment_id = $1)`, existingID).Scan(&hasBill); bErr == nil && !hasBill {
				_, _ = s.GenerateBillForAdjustment(ctx, existingID, nil, nil)
			}
		}
	}
	return nil
}

// ResolveEffectiveAdjustment finds the highest-tier active adjustment for accountID (direct account, email match, or org membership).
func (s *AdjustmentStore) ResolveEffectiveAdjustment(ctx context.Context, accountID uuid.UUID) (*PlanAdjustment, error) {
	if s == nil || s.pool == nil || accountID == uuid.Nil {
		return nil, nil
	}
	var email string
	if err := s.pool.QueryRow(ctx, `SELECT email FROM accounts WHERE id = $1`, accountID).Scan(&email); err != nil {
		if errors.Is(err, pgx.ErrNoRows) {
			return nil, nil
		}
		return nil, err
	}

	// Opportunistically backfill target_account_id & invoice account_id when a pre-assigned email signs in.
	_, _ = s.pool.Exec(ctx, `
		UPDATE billing_plan_adjustments
		SET target_account_id = $1, updated_at = NOW()
		WHERE target_type = 'account' AND target_account_id IS NULL AND LOWER(target_email) = LOWER($2)
	`, accountID, email)
	_, _ = s.pool.Exec(ctx, `
		UPDATE billing_invoices
		SET account_id = $1
		WHERE target_type = 'account' AND account_id IS NULL AND LOWER(billed_to_email) = LOWER($2)
	`, accountID, email)

	rows, err := s.pool.Query(ctx, `
		SELECT a.id, a.target_type, a.target_account_id, COALESCE(a.target_email, ''), a.target_org_id,
		       COALESCE(o.name, acc.display_name, a.target_email, ''),
		       a.plan_id, a.billing_interval, a.seats, a.discount_type, a.discount_percent::float8,
		       a.fixed_price_cents, a.currency, a.reason, a.active, a.effective_from, a.expires_at, a.created_at
		FROM billing_plan_adjustments a
		LEFT JOIN organizations o ON o.id = a.target_org_id
		LEFT JOIN accounts acc ON acc.id = a.target_account_id
		WHERE a.active = TRUE
		  AND (a.expires_at IS NULL OR a.expires_at > NOW())
		  AND (
		      (a.target_type = 'account' AND (a.target_account_id = $1 OR LOWER(a.target_email) = LOWER($2)))
		      OR
		      (a.target_type = 'org' AND a.target_org_id IN (SELECT organization_id FROM organization_members WHERE account_id = $1))
		  )
		ORDER BY a.created_at DESC
	`, accountID, email)
	if err != nil {
		if strings.Contains(err.Error(), "billing_plan_adjustments") && strings.Contains(err.Error(), "does not exist") {
			return nil, nil
		}
		return nil, err
	}
	defer rows.Close()

	var best *PlanAdjustment
	for rows.Next() {
		var adj PlanAdjustment
		if err := rows.Scan(
			&adj.ID, &adj.TargetType, &adj.TargetAccountID, &adj.TargetEmail, &adj.TargetOrgID,
			&adj.TargetName, &adj.PlanID, &adj.BillingInterval, &adj.Seats, &adj.DiscountType,
			&adj.DiscountPercent, &adj.FixedPriceCents, &adj.Currency, &adj.Reason,
			&adj.Active, &adj.EffectiveFrom, &adj.ExpiresAt, &adj.CreatedAt,
		); err != nil {
			return nil, err
		}
		s.enrichAdjustment(&adj)
		if best == nil || planRank(adj.PlanID) > planRank(best.PlanID) ||
			(planRank(adj.PlanID) == planRank(best.PlanID) && adj.FinalTotalCents < best.FinalTotalCents) {
			cp := adj
			best = &cp
		}
	}
	return best, rows.Err()
}

// CreateAdjustment creates a new account or org plan adjustment and optionally generates an itemized bill immediately.
func (s *AdjustmentStore) CreateAdjustment(
	ctx context.Context,
	actorID *uuid.UUID,
	req CreatePlanAdjustmentRequest,
	ip *netip.Addr,
) (PlanAdjustment, *InvoiceRecord, error) {
	targetType := strings.ToLower(strings.TrimSpace(req.TargetType))
	if targetType != "account" && targetType != "org" {
		return PlanAdjustment{}, nil, fmt.Errorf("%w: target_type must be 'account' or 'org'", ErrInvalidCheckoutInput)
	}
	planID := strings.ToLower(strings.TrimSpace(req.PlanID))
	if planID != "free" && planID != "pro" && planID != "team" {
		return PlanAdjustment{}, nil, fmt.Errorf("%w: plan_id must be free, pro, or team", ErrInvalidCheckoutInput)
	}
	interval := strings.ToLower(strings.TrimSpace(req.BillingInterval))
	if interval == "" {
		interval = "annual"
	}
	if interval != "monthly" && interval != "annual" {
		return PlanAdjustment{}, nil, fmt.Errorf("%w: billing_interval must be monthly or annual", ErrInvalidCheckoutInput)
	}
	seats := req.Seats
	if seats <= 0 {
		seats = 1
	}
	if planID == "pro" {
		seats = 1
	}
	discType := strings.ToLower(strings.TrimSpace(req.DiscountType))
	if discType == "" {
		discType = "comp"
	}
	if discType != "comp" && discType != "percent" && discType != "fixed" {
		return PlanAdjustment{}, nil, fmt.Errorf("%w: discount_type must be comp, percent, or fixed", ErrInvalidCheckoutInput)
	}
	discPct := req.DiscountPercent
	if discType == "comp" {
		discPct = 100
	} else if discType == "percent" && (discPct < 0 || discPct > 100) {
		return PlanAdjustment{}, nil, fmt.Errorf("%w: discount_percent must be between 0 and 100", ErrInvalidCheckoutInput)
	}
	if discType == "fixed" && (req.FixedPriceCents == nil || *req.FixedPriceCents < 0) {
		return PlanAdjustment{}, nil, fmt.Errorf("%w: fixed_price_cents >= 0 is required for fixed discount_type", ErrInvalidCheckoutInput)
	}
	currency := strings.ToUpper(strings.TrimSpace(req.Currency))
	if currency == "" {
		currency = "USD"
	}
	if currency != "USD" && currency != "MVR" {
		return PlanAdjustment{}, nil, fmt.Errorf("%w: currency must be USD or MVR", ErrInvalidCheckoutInput)
	}

	var (
		targetAccID *uuid.UUID = req.TargetAccountID
		targetEmail string     = strings.ToLower(strings.TrimSpace(req.TargetEmail))
		targetOrgID *uuid.UUID = req.TargetOrgID
		targetName  string
	)
	if targetType == "account" {
		targetOrgID = nil
		if targetAccID != nil && *targetAccID != uuid.Nil {
			var em, dn string
			if err := s.pool.QueryRow(ctx, `SELECT email, display_name FROM accounts WHERE id = $1`, *targetAccID).Scan(&em, &dn); err != nil {
				return PlanAdjustment{}, nil, fmt.Errorf("%w: target account not found", ErrInvalidCheckoutInput)
			}
			targetEmail = strings.ToLower(em)
			targetName = dn
		} else {
			if targetEmail == "" || !strings.Contains(targetEmail, "@") {
				return PlanAdjustment{}, nil, fmt.Errorf("%w: valid target_email is required for account adjustments", ErrInvalidCheckoutInput)
			}
			var foundID uuid.UUID
			var dn string
			if err := s.pool.QueryRow(ctx, `SELECT id, display_name FROM accounts WHERE LOWER(email) = LOWER($1)`, targetEmail).Scan(&foundID, &dn); err == nil {
				targetAccID = &foundID
				targetName = dn
			} else {
				targetName = targetEmail
			}
		}
		// Deactivate any previous active adjustment for the same account/email so only the latest applies.
		_, _ = s.pool.Exec(ctx, `
			UPDATE billing_plan_adjustments
			SET active = FALSE, updated_at = NOW()
			WHERE target_type = 'account' AND active = TRUE
			  AND ((target_account_id IS NOT NULL AND target_account_id = $1) OR LOWER(target_email) = LOWER($2))
		`, targetAccID, targetEmail)
	} else {
		targetAccID = nil
		targetEmail = ""
		if targetOrgID == nil || *targetOrgID == uuid.Nil {
			return PlanAdjustment{}, nil, fmt.Errorf("%w: target_org_id is required for org adjustments", ErrInvalidCheckoutInput)
		}
		if err := s.pool.QueryRow(ctx, `SELECT name FROM organizations WHERE id = $1`, *targetOrgID).Scan(&targetName); err != nil {
			return PlanAdjustment{}, nil, fmt.Errorf("%w: target organization not found", ErrInvalidCheckoutInput)
		}
		_, _ = s.pool.Exec(ctx, `
			UPDATE billing_plan_adjustments
			SET active = FALSE, updated_at = NOW()
			WHERE target_type = 'org' AND active = TRUE AND target_org_id = $1
		`, *targetOrgID)
	}

	reason := strings.TrimSpace(req.Reason)
	if len(reason) > 240 {
		reason = reason[:240]
	}

	var adj PlanAdjustment
	err := s.pool.QueryRow(ctx, `
		INSERT INTO billing_plan_adjustments (
			target_type, target_account_id, target_email, target_org_id,
			plan_id, billing_interval, seats, discount_type, discount_percent, fixed_price_cents,
			currency, reason, active, expires_at, created_by
		) VALUES (
			$1, $2, NULLIF($3, ''), $4,
			$5, $6, $7, $8, $9, $10,
			$11, $12, TRUE, $13, $14
		)
		RETURNING id, target_type, target_account_id, COALESCE(target_email, ''), target_org_id,
		          plan_id, billing_interval, seats, discount_type, discount_percent::float8,
		          fixed_price_cents, currency, reason, active, effective_from, expires_at, created_at
	`, targetType, targetAccID, targetEmail, targetOrgID,
		planID, interval, seats, discType, discPct, req.FixedPriceCents,
		currency, reason, req.ExpiresAt, actorID,
	).Scan(
		&adj.ID, &adj.TargetType, &adj.TargetAccountID, &adj.TargetEmail, &adj.TargetOrgID,
		&adj.PlanID, &adj.BillingInterval, &adj.Seats, &adj.DiscountType, &adj.DiscountPercent,
		&adj.FixedPriceCents, &adj.Currency, &adj.Reason, &adj.Active, &adj.EffectiveFrom,
		&adj.ExpiresAt, &adj.CreatedAt,
	)
	if err != nil {
		return PlanAdjustment{}, nil, fmt.Errorf("create plan adjustment: %w", err)
	}
	adj.TargetName = targetName
	s.enrichAdjustment(&adj)

	if s.audit != nil {
		_ = s.audit.Record(ctx, audit.Event{
			ActorAccountID: actorID,
			Action:         "admin.plan_adjustment.created",
			TargetType:     "billing_plan_adjustment",
			TargetID:       adj.ID.String(),
			Metadata: map[string]any{
				"target_type":      adj.TargetType,
				"target_email":     adj.TargetEmail,
				"plan_id":          adj.PlanID,
				"discount_type":    adj.DiscountType,
				"discount_percent": adj.DiscountPercent,
				"reason":           adj.Reason,
			},
			IP: ip,
		})
	}

	shouldBill := true
	if req.GenerateBill != nil {
		shouldBill = *req.GenerateBill
	}
	var inv *InvoiceRecord
	if shouldBill {
		generated, billErr := s.GenerateBillForAdjustment(ctx, adj.ID, actorID, ip)
		if billErr == nil {
			inv = &generated
		}
	}
	return adj, inv, nil
}

// ListAdjustments lists all plan adjustments (active first).
func (s *AdjustmentStore) ListAdjustments(ctx context.Context) ([]PlanAdjustment, error) {
	rows, err := s.pool.Query(ctx, `
		SELECT a.id, a.target_type, a.target_account_id, COALESCE(a.target_email, ''), a.target_org_id,
		       COALESCE(o.name, acc.display_name, a.target_email, ''),
		       a.plan_id, a.billing_interval, a.seats, a.discount_type, a.discount_percent::float8,
		       a.fixed_price_cents, a.currency, a.reason, a.active, a.effective_from, a.expires_at, a.created_at
		FROM billing_plan_adjustments a
		LEFT JOIN organizations o ON o.id = a.target_org_id
		LEFT JOIN accounts acc ON acc.id = a.target_account_id
		ORDER BY a.active DESC, a.created_at DESC
		LIMIT 200
	`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := make([]PlanAdjustment, 0)
	for rows.Next() {
		var adj PlanAdjustment
		if err := rows.Scan(
			&adj.ID, &adj.TargetType, &adj.TargetAccountID, &adj.TargetEmail, &adj.TargetOrgID,
			&adj.TargetName, &adj.PlanID, &adj.BillingInterval, &adj.Seats, &adj.DiscountType,
			&adj.DiscountPercent, &adj.FixedPriceCents, &adj.Currency, &adj.Reason,
			&adj.Active, &adj.EffectiveFrom, &adj.ExpiresAt, &adj.CreatedAt,
		); err != nil {
			return nil, err
		}
		s.enrichAdjustment(&adj)
		out = append(out, adj)
	}
	return out, rows.Err()
}

// RevokeAdjustment deactivates a plan adjustment.
func (s *AdjustmentStore) RevokeAdjustment(ctx context.Context, adjustmentID uuid.UUID, actorID uuid.UUID, ip *netip.Addr) error {
	tag, err := s.pool.Exec(ctx, `
		UPDATE billing_plan_adjustments
		SET active = FALSE, updated_at = NOW()
		WHERE id = $1
	`, adjustmentID)
	if err != nil {
		return err
	}
	if tag.RowsAffected() == 0 {
		return ErrPaymentNotFound
	}
	if s.audit != nil {
		_ = s.audit.Record(ctx, audit.Event{
			ActorAccountID: &actorID,
			Action:         "admin.plan_adjustment.revoked",
			TargetType:     "billing_plan_adjustment",
			TargetID:       adjustmentID.String(),
			IP:             ip,
		})
	}
	return nil
}

// GenerateBillForAdjustment creates a new itemized billing_invoices row showing subtotal, discount details, and final net total.
func (s *AdjustmentStore) GenerateBillForAdjustment(
	ctx context.Context,
	adjustmentID uuid.UUID,
	actorID *uuid.UUID,
	ip *netip.Addr,
) (InvoiceRecord, error) {
	var adj PlanAdjustment
	err := s.pool.QueryRow(ctx, `
		SELECT a.id, a.target_type, a.target_account_id, COALESCE(a.target_email, ''), a.target_org_id,
		       COALESCE(o.name, acc.display_name, a.target_email, ''),
		       a.plan_id, a.billing_interval, a.seats, a.discount_type, a.discount_percent::float8,
		       a.fixed_price_cents, a.currency, a.reason, a.active, a.effective_from, a.expires_at, a.created_at
		FROM billing_plan_adjustments a
		LEFT JOIN organizations o ON o.id = a.target_org_id
		LEFT JOIN accounts acc ON acc.id = a.target_account_id
		WHERE a.id = $1
	`, adjustmentID).Scan(
		&adj.ID, &adj.TargetType, &adj.TargetAccountID, &adj.TargetEmail, &adj.TargetOrgID,
		&adj.TargetName, &adj.PlanID, &adj.BillingInterval, &adj.Seats, &adj.DiscountType,
		&adj.DiscountPercent, &adj.FixedPriceCents, &adj.Currency, &adj.Reason,
		&adj.Active, &adj.EffectiveFrom, &adj.ExpiresAt, &adj.CreatedAt,
	)
	if errors.Is(err, pgx.ErrNoRows) {
		return InvoiceRecord{}, ErrPaymentNotFound
	}
	if err != nil {
		return InvoiceRecord{}, err
	}
	s.enrichAdjustment(&adj)

	billedEmail := adj.TargetEmail
	billedName := adj.TargetName
	if adj.TargetType == "org" && adj.TargetOrgID != nil {
		var ownerEmail string
		if oErr := s.pool.QueryRow(ctx, `
			SELECT acc.email
			FROM organization_members om
			JOIN accounts acc ON acc.id = om.account_id
			WHERE om.organization_id = $1 AND om.role = 'owner'
			ORDER BY om.joined_at ASC
			LIMIT 1
		`, *adj.TargetOrgID).Scan(&ownerEmail); oErr == nil {
			billedEmail = ownerEmail
		}
	}

	now := s.nowFunc().UTC()
	periodEnd := now.Add(31 * 24 * time.Hour)
	if adj.BillingInterval == "annual" {
		periodEnd = now.Add(366 * 24 * time.Hour)
	}
	status := "open"
	paymentMethod := "ADJUSTED_INVOICE"
	var paidAt *time.Time
	if adj.FinalTotalCents == 0 {
		status = "paid"
		paymentMethod = "ADJUSTMENT_COMP"
		paidAt = &now
	}

	var seqNum int64
	if err := s.pool.QueryRow(ctx, `SELECT nextval('billing_invoice_number_seq')`).Scan(&seqNum); err != nil {
		return InvoiceRecord{}, err
	}
	invNum := fmt.Sprintf("QB-%04d-%06d", now.Year(), seqNum)
	discLabel := formatDiscountLabel(adj.DiscountType, adj.DiscountPercent, adj.Reason)
	notes := fmt.Sprintf("Plan adjustment bill for %s (%s). %s.", planDisplayName(adj.PlanID), adj.BillingInterval, discLabel)

	var inv InvoiceRecord
	err = s.pool.QueryRow(ctx, `
		INSERT INTO billing_invoices (
			invoice_number, target_type, account_id, org_id, billed_to_email, billed_to_name,
			plan_id, plan_name, billing_interval, seats, currency,
			subtotal_cents, discount_cents, total_cents, discount_type, discount_percent, discount_label,
			adjustment_id, payment_method, status, period_start, period_end, issued_at, paid_at, notes
		) VALUES (
			$1, $2, $3, $4, $5, $6,
			$7, $8, $9, $10, $11,
			$12, $13, $14, $15, $16, $17,
			$18, $19, $20, $21, $22, $21, $23, $24
		)
		RETURNING id, invoice_number, target_type, account_id, org_id, billed_to_email, billed_to_name,
		          plan_id, plan_name, billing_interval, seats, currency,
		          subtotal_cents, discount_cents, total_cents, discount_type, discount_percent::float8, discount_label,
		          adjustment_id, payment_id, payment_method, status, period_start, period_end, issued_at, paid_at, notes
	`, invNum, adj.TargetType, adj.TargetAccountID, adj.TargetOrgID, billedEmail, billedName,
		adj.PlanID, planDisplayName(adj.PlanID), adj.BillingInterval, adj.Seats, adj.Currency,
		adj.SubtotalCents, adj.DiscountCents, adj.FinalTotalCents, adj.DiscountType, adj.DiscountPercent, discLabel,
		adj.ID, paymentMethod, status, now, periodEnd, paidAt, notes,
	).Scan(
		&inv.ID, &inv.InvoiceNumber, &inv.TargetType, &inv.AccountID, &inv.OrgID, &inv.BilledToEmail, &inv.BilledToName,
		&inv.PlanID, &inv.PlanName, &inv.BillingInterval, &inv.Seats, &inv.Currency,
		&inv.SubtotalCents, &inv.DiscountCents, &inv.TotalCents, &inv.DiscountType, &inv.DiscountPercent, &inv.DiscountLabel,
		&inv.AdjustmentID, &inv.PaymentID, &inv.PaymentMethod, &inv.Status, &inv.PeriodStart, &inv.PeriodEnd, &inv.IssuedAt, &inv.PaidAt, &inv.Notes,
	)
	if err != nil {
		return InvoiceRecord{}, fmt.Errorf("insert adjustment invoice: %w", err)
	}
	if s.audit != nil {
		_ = s.audit.Record(ctx, audit.Event{
			ActorAccountID: actorID,
			Action:         "billing.invoice.generated",
			TargetType:     "billing_invoice",
			TargetID:       inv.ID.String(),
			Metadata: map[string]any{
				"invoice_number": inv.InvoiceNumber,
				"subtotal_cents": inv.SubtotalCents,
				"discount_cents": inv.DiscountCents,
				"total_cents":    inv.TotalCents,
				"discount_label": inv.DiscountLabel,
			},
			IP: ip,
		})
	}
	return inv, nil
}

// CreatePaymentInvoice issues an itemized invoice when a Swipe payment completes.
func (s *AdjustmentStore) CreatePaymentInvoice(
	ctx context.Context,
	accountID uuid.UUID,
	paymentID uuid.UUID,
	planID, interval string,
	seats int,
	currency string,
	paidAmount float64,
	payMethod string,
	periodStart, periodEnd time.Time,
) error {
	if s == nil || s.pool == nil {
		return nil
	}
	var exists bool
	if err := s.pool.QueryRow(ctx, `SELECT EXISTS(SELECT 1 FROM billing_invoices WHERE payment_id = $1)`, paymentID).Scan(&exists); err == nil && exists {
		return nil
	}
	var email, name string
	_ = s.pool.QueryRow(ctx, `SELECT email, display_name FROM accounts WHERE id = $1`, accountID).Scan(&email, &name)

	listAmt, _ := AuthoritativePlanAmount(planID, interval, seats, SwipeCurrency(currency), s.mvrPerUSD)
	subtotal := int64(math.Round(listAmt * 100))
	total := int64(math.Round(paidAmount * 100))
	disc := int64(0)
	discType := "none"
	discPct := 0.0
	discLabel := ""
	var adjID *uuid.UUID
	if adj, _ := s.ResolveEffectiveAdjustment(ctx, accountID); adj != nil && subtotal > total {
		disc = subtotal - total
		discType = adj.DiscountType
		discPct = adj.DiscountPercent
		discLabel = formatDiscountLabel(adj.DiscountType, adj.DiscountPercent, adj.Reason)
		adjID = &adj.ID
	} else if subtotal < total {
		subtotal = total
	}

	now := s.nowFunc().UTC()
	var seqNum int64
	if err := s.pool.QueryRow(ctx, `SELECT nextval('billing_invoice_number_seq')`).Scan(&seqNum); err != nil {
		return err
	}
	invNum := fmt.Sprintf("QB-%04d-%06d", now.Year(), seqNum)
	_, err := s.pool.Exec(ctx, `
		INSERT INTO billing_invoices (
			invoice_number, target_type, account_id, billed_to_email, billed_to_name,
			plan_id, plan_name, billing_interval, seats, currency,
			subtotal_cents, discount_cents, total_cents, discount_type, discount_percent, discount_label,
			adjustment_id, payment_id, payment_method, status, period_start, period_end, issued_at, paid_at
		) VALUES (
			$1, 'account', $2, $3, $4,
			$5, $6, $7, $8, $9,
			$10, $11, $12, $13, $14, $15,
			$16, $17, $18, 'paid', $19, $20, $21, $21
		)
	`, invNum, accountID, email, name,
		planID, planDisplayName(planID), interval, seats, currency,
		subtotal, disc, total, discType, discPct, discLabel,
		adjID, paymentID, "SWIPE_"+strings.ToUpper(payMethod), periodStart, periodEnd, now)
	return err
}

// ListInvoicesForAccount returns itemized bills for the account, its email, and any organizations it belongs to.
func (s *AdjustmentStore) ListInvoicesForAccount(ctx context.Context, accountID uuid.UUID, limit int) ([]InvoiceRecord, error) {
	if s == nil || s.pool == nil || accountID == uuid.Nil {
		return []InvoiceRecord{}, nil
	}
	if limit <= 0 || limit > 200 {
		limit = 50
	}
	var email string
	_ = s.pool.QueryRow(ctx, `SELECT email FROM accounts WHERE id = $1`, accountID).Scan(&email)

	rows, err := s.pool.Query(ctx, `
		SELECT id, invoice_number, target_type, account_id, org_id, billed_to_email, billed_to_name,
		       plan_id, plan_name, billing_interval, seats, currency,
		       subtotal_cents, discount_cents, total_cents, discount_type, discount_percent::float8, discount_label,
		       adjustment_id, payment_id, payment_method, status, period_start, period_end, issued_at, paid_at, notes
		FROM billing_invoices
		WHERE account_id = $1
		   OR (target_type = 'account' AND LOWER(billed_to_email) = LOWER($2))
		   OR (target_type = 'org' AND org_id IN (SELECT organization_id FROM organization_members WHERE account_id = $1))
		ORDER BY issued_at DESC
		LIMIT $3
	`, accountID, email, limit)
	if err != nil {
		if strings.Contains(err.Error(), "billing_invoices") && strings.Contains(err.Error(), "does not exist") {
			return []InvoiceRecord{}, nil
		}
		return nil, err
	}
	defer rows.Close()
	return scanInvoices(rows)
}

// ListAllInvoices returns all generated bills across all accounts and organizations (superadmin only).
func (s *AdjustmentStore) ListAllInvoices(ctx context.Context, limit int) ([]InvoiceRecord, error) {
	if limit <= 0 || limit > 500 {
		limit = 200
	}
	rows, err := s.pool.Query(ctx, `
		SELECT id, invoice_number, target_type, account_id, org_id, billed_to_email, billed_to_name,
		       plan_id, plan_name, billing_interval, seats, currency,
		       subtotal_cents, discount_cents, total_cents, discount_type, discount_percent::float8, discount_label,
		       adjustment_id, payment_id, payment_method, status, period_start, period_end, issued_at, paid_at, notes
		FROM billing_invoices
		ORDER BY issued_at DESC
		LIMIT $1
	`, limit)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	return scanInvoices(rows)
}

// VoidInvoice marks an invoice as void.
func (s *AdjustmentStore) VoidInvoice(ctx context.Context, invoiceID uuid.UUID, actorID uuid.UUID, ip *netip.Addr) error {
	tag, err := s.pool.Exec(ctx, `UPDATE billing_invoices SET status = 'void' WHERE id = $1`, invoiceID)
	if err != nil {
		return err
	}
	if tag.RowsAffected() == 0 {
		return ErrPaymentNotFound
	}
	if s.audit != nil {
		_ = s.audit.Record(ctx, audit.Event{
			ActorAccountID: &actorID,
			Action:         "admin.invoice.voided",
			TargetType:     "billing_invoice",
			TargetID:       invoiceID.String(),
			IP:             ip,
		})
	}
	return nil
}

func scanInvoices(rows pgx.Rows) ([]InvoiceRecord, error) {
	out := make([]InvoiceRecord, 0)
	for rows.Next() {
		var inv InvoiceRecord
		if err := rows.Scan(
			&inv.ID, &inv.InvoiceNumber, &inv.TargetType, &inv.AccountID, &inv.OrgID, &inv.BilledToEmail, &inv.BilledToName,
			&inv.PlanID, &inv.PlanName, &inv.BillingInterval, &inv.Seats, &inv.Currency,
			&inv.SubtotalCents, &inv.DiscountCents, &inv.TotalCents, &inv.DiscountType, &inv.DiscountPercent, &inv.DiscountLabel,
			&inv.AdjustmentID, &inv.PaymentID, &inv.PaymentMethod, &inv.Status, &inv.PeriodStart, &inv.PeriodEnd, &inv.IssuedAt, &inv.PaidAt, &inv.Notes,
		); err != nil {
			return nil, err
		}
		out = append(out, inv)
	}
	return out, rows.Err()
}
