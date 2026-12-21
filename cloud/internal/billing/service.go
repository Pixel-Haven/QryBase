package billing

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"math"
	"net/netip"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/pixelhaven/qrybase/cloud/internal/api"
	"github.com/pixelhaven/qrybase/cloud/internal/audit"
)

// CheckoutRequest is accepted by POST /v2/billing/checkout.
type CheckoutRequest struct {
	PlanID          string `json:"plan_id"`
	BillingInterval string `json:"billing_interval"`
	Seats           int    `json:"seats,omitempty"`
	Currency        string `json:"currency,omitempty"`
	PaymentType     string `json:"payment_type,omitempty"`
	RecipientVPA    string `json:"recipient_vpa,omitempty"`
}

// SubscriptionRecord is returned inside GET /v2/billing/subscription and payment status checks.
type SubscriptionRecord struct {
	PlanID             string            `json:"plan_id"`
	BillingInterval    string            `json:"billing_interval,omitempty"`
	Seats              int               `json:"seats"`
	Status             string            `json:"status"`
	Provider           string            `json:"provider"`
	CurrentPeriodStart *time.Time        `json:"current_period_start,omitempty"`
	CurrentPeriodEnd   *time.Time        `json:"current_period_end,omitempty"`
	Features           []api.FeatureCode `json:"features"`
}

// PaymentRecord represents one QryBase checkout order processed via Swipe.
type PaymentRecord struct {
	ID              uuid.UUID  `json:"id"`
	Provider        string     `json:"provider"`
	PlanID          string     `json:"plan_id"`
	BillingInterval string     `json:"billing_interval"`
	Seats           int        `json:"seats"`
	PaymentType     string     `json:"payment_type"`
	Currency        string     `json:"currency"`
	Amount          float64    `json:"amount"`
	Status          string     `json:"status"`
	SwipePaymentID  string     `json:"swipe_payment_id,omitempty"`
	Reference       string     `json:"reference,omitempty"`
	ShortCode       string     `json:"short_code,omitempty"`
	PaymentURL      string     `json:"payment_url,omitempty"`
	QRData          string     `json:"qr_data,omitempty"`
	RecipientVPA    string     `json:"recipient_vpa,omitempty"`
	SenderVPA       string     `json:"sender_vpa,omitempty"`
	CreatedAt       time.Time  `json:"created_at"`
	CompletedAt     *time.Time `json:"completed_at,omitempty"`
}

// SubscriptionOverviewResponse is returned by GET /v2/billing/subscription.
type SubscriptionOverviewResponse struct {
	Provider            string             `json:"provider"`
	CheckoutReady       bool               `json:"checkout_ready"`
	WebhookReady        bool               `json:"webhook_ready"`
	Environment         string             `json:"environment"`
	SupportedCurrencies []string           `json:"supported_currencies"`
	SupportedMethods    []string           `json:"supported_methods"`
	MVRPerUSD           float64            `json:"mvr_per_usd"`
	Subscription        SubscriptionRecord `json:"subscription"`
	ActiveAdjustment    *PlanAdjustment    `json:"active_adjustment,omitempty"`
	Payments            []PaymentRecord    `json:"payments"`
	Invoices            []InvoiceRecord    `json:"invoices"`
}

// CheckoutResponse is returned by POST /v2/billing/checkout and GET /v2/billing/payments/{id}.
type CheckoutResponse struct {
	Payment      PaymentRecord      `json:"payment"`
	Subscription SubscriptionRecord `json:"subscription"`
}

// Service implements PostgreSQL 18 backed SaaS subscriptions and Swipe payment acceptance.
type Service struct {
	pool        *pgxpool.Pool
	swipe       *SwipeClient
	adjustments *AdjustmentStore
	audit       *audit.Logger
	nowFunc     func() time.Time
}

var _ Provider = (*Service)(nil)

// NewService creates a SaaS billing service backed by PostgreSQL 18 and Swipe Merchants API.
func NewService(pool *pgxpool.Pool, swipeCfg SwipeConfig, auditLog *audit.Logger) *Service {
	swipe := NewSwipeClient(swipeCfg)
	return &Service{
		pool:        pool,
		swipe:       swipe,
		adjustments: NewAdjustmentStore(pool, swipe.Config().MVRPerUSD, auditLog),
		audit:       auditLog,
		nowFunc:     func() time.Time { return time.Now().UTC() },
	}
}

// Adjustments returns the underlying plan adjustment & itemized invoice store.
func (s *Service) Adjustments() *AdjustmentStore { return s.adjustments }

// Enabled always returns true for the SaaS billing Service.
func (s *Service) Enabled() bool { return true }

// PricingCatalog returns the canonical QryBase Cloud plan matrix.
func (s *Service) PricingCatalog() api.PricingCatalog {
	return SaasCatalogProvider{}.PricingCatalog()
}

// ResolveEntitlements fails closed when called without an account ID.
func (s *Service) ResolveEntitlements(_ bool) ([]api.FeatureCode, bool) {
	return []api.FeatureCode{}, false
}

// ResolveAccountEntitlements queries PostgreSQL 18 for an active, unexpired subscription
// or an active superadmin plan adjustment (account or organization).
// Always fails closed to the Free tier if neither grants a paid plan.
func (s *Service) ResolveAccountEntitlements(ctx context.Context, accountID uuid.UUID, _ bool) ([]api.FeatureCode, bool, error) {
	if s.pool == nil || accountID == uuid.Nil {
		return []api.FeatureCode{}, false, nil
	}
	bestPlan := "free"
	var planID string
	err := s.pool.QueryRow(ctx, `
		SELECT plan_id
		FROM account_subscriptions
		WHERE account_id = $1
		  AND status = 'active'
		  AND current_period_end > NOW()
	`, accountID).Scan(&planID)
	if err == nil {
		bestPlan = planID
	} else if !errors.Is(err, pgx.ErrNoRows) {
		return []api.FeatureCode{}, false, err
	}
	if adj, adjErr := s.adjustments.ResolveEffectiveAdjustment(ctx, accountID); adjErr == nil && adj != nil {
		if planRank(adj.PlanID) > planRank(bestPlan) {
			bestPlan = adj.PlanID
		}
	}
	return FeaturesForPlan(bestPlan), false, nil
}

// GetSubscriptionOverview returns the account's current subscription status, active adjustment, payments, and itemized bills.
func (s *Service) GetSubscriptionOverview(ctx context.Context, accountID uuid.UUID) (SubscriptionOverviewResponse, error) {
	sub, err := s.loadSubscription(ctx, accountID)
	if err != nil {
		return SubscriptionOverviewResponse{}, err
	}
	adj, _ := s.adjustments.ResolveEffectiveAdjustment(ctx, accountID)
	if adj != nil && (sub.Status != "active" || planRank(adj.PlanID) >= planRank(sub.PlanID)) {
		sub = SubscriptionRecord{
			PlanID:             adj.PlanID,
			BillingInterval:    adj.BillingInterval,
			Seats:              adj.Seats,
			Status:             "active",
			Provider:           "adjustment",
			CurrentPeriodStart: &adj.EffectiveFrom,
			CurrentPeriodEnd:   adj.ExpiresAt,
			Features:           FeaturesForPlan(adj.PlanID),
		}
	}
	payments, err := s.listPayments(ctx, accountID, 20)
	if err != nil {
		return SubscriptionOverviewResponse{}, err
	}
	invoices, err := s.adjustments.ListInvoicesForAccount(ctx, accountID, 50)
	if err != nil {
		invoices = []InvoiceRecord{}
	}
	cfg := s.swipe.Config()
	env := "production"
	if strings.Contains(strings.ToLower(cfg.APIBaseURL), "swipeapp.dev") || strings.Contains(strings.ToLower(cfg.APIBaseURL), "127.0.0.1") {
		env = "sandbox"
	}
	return SubscriptionOverviewResponse{
		Provider:            "swipe",
		CheckoutReady:       cfg.Enabled(),
		WebhookReady:        cfg.WebhookEnabled(),
		Environment:         env,
		SupportedCurrencies: []string{string(SwipeCurrencyUSD), string(SwipeCurrencyMVR)},
		SupportedMethods:    []string{string(SwipeTypeLink), string(SwipeTypeQR), string(SwipeTypeContact)},
		MVRPerUSD:           cfg.MVRPerUSD,
		Subscription:        sub,
		ActiveAdjustment:    adj,
		Payments:            payments,
		Invoices:            invoices,
	}, nil
}

// CreateCheckout creates a Swipe payment request (LINK, QR, or CONTACT) for QryBase Pro or Team.
func (s *Service) CreateCheckout(ctx context.Context, accountID uuid.UUID, accountEmail string, req CheckoutRequest, ip *netip.Addr) (CheckoutResponse, error) {
	if !s.swipe.Config().Enabled() {
		return CheckoutResponse{}, ErrGatewayNotConfigured
	}
	planID := strings.ToLower(strings.TrimSpace(req.PlanID))
	interval := strings.ToLower(strings.TrimSpace(req.BillingInterval))
	if interval == "" {
		interval = "annual"
	}
	seats := req.Seats
	if seats <= 0 {
		seats = 1
	}
	if planID == "pro" {
		seats = 1
	}
	currency := SwipeCurrency(strings.ToUpper(strings.TrimSpace(req.Currency)))
	if currency == "" {
		currency = SwipeCurrencyUSD
	}
	payType := SwipePaymentType(strings.ToUpper(strings.TrimSpace(req.PaymentType)))
	if payType == "" {
		payType = SwipeTypeLink
	}
	if payType != SwipeTypeLink && payType != SwipeTypeQR && payType != SwipeTypeContact {
		return CheckoutResponse{}, fmt.Errorf("%w: payment_type must be LINK, QR, or CONTACT", ErrInvalidCheckoutInput)
	}
	recipientVPA := strings.TrimSpace(req.RecipientVPA)
	if payType == SwipeTypeContact {
		if recipientVPA == "" || !strings.Contains(recipientVPA, "@") {
			return CheckoutResponse{}, fmt.Errorf("%w: recipient_vpa (e.g. username@swipe) is required for CONTACT payments", ErrInvalidCheckoutInput)
		}
	} else {
		recipientVPA = ""
	}

	amount, err := AuthoritativePlanAmount(planID, interval, seats, currency, s.swipe.Config().MVRPerUSD)
	if err != nil {
		return CheckoutResponse{}, err
	}
	// Apply active account/org plan adjustment discount if applicable to this plan.
	if adj, adjErr := s.adjustments.ResolveEffectiveAdjustment(ctx, accountID); adjErr == nil && adj != nil && adj.PlanID == planID {
		_, _, netCents, _ := ComputeAdjustmentAmounts(
			planID, interval, seats, string(currency), s.swipe.Config().MVRPerUSD,
			adj.DiscountType, adj.DiscountPercent, adj.FixedPriceCents,
		)
		if netCents == 0 {
			inv, billErr := s.adjustments.GenerateBillForAdjustment(ctx, adj.ID, &accountID, ip)
			if billErr != nil {
				return CheckoutResponse{}, billErr
			}
			now := s.nowFunc().UTC()
			sub := SubscriptionRecord{
				PlanID:             adj.PlanID,
				BillingInterval:    interval,
				Seats:              seats,
				Status:             "active",
				Provider:           "adjustment",
				CurrentPeriodStart: &inv.PeriodStart,
				CurrentPeriodEnd:   &inv.PeriodEnd,
				Features:           FeaturesForPlan(adj.PlanID),
			}
			return CheckoutResponse{
				Payment: PaymentRecord{
					ID:              inv.ID,
					Provider:        "adjustment",
					PlanID:          planID,
					BillingInterval: interval,
					Seats:           seats,
					PaymentType:     "COMP",
					Currency:        string(currency),
					Amount:          0,
					Status:          "COMPLETED",
					Reference:       inv.InvoiceNumber,
					CreatedAt:       now,
					CompletedAt:     &now,
				},
				Subscription: sub,
			}, nil
		}
		amount = math.Round(float64(netCents)) / 100.0
	}

	// Reuse an identical PENDING checkout created in the last 5 minutes to protect against duplicate clicks
	// (Swipe Merchants API does not expose an Idempotency-Key header).
	if existing, ok, err := s.findRecentPendingPayment(ctx, accountID, planID, interval, seats, string(payType), string(currency), recipientVPA); err == nil && ok {
		sub, subErr := s.loadSubscription(ctx, accountID)
		if subErr != nil {
			return CheckoutResponse{}, subErr
		}
		return CheckoutResponse{Payment: existing, Subscription: sub}, nil
	}

	planLabel := "QryBase Pro"
	if planID == "team" {
		planLabel = fmt.Sprintf("QryBase Team (%d seats)", seats)
	}
	intervalLabel := "Annual"
	if interval == "monthly" {
		intervalLabel = "Monthly"
	}
	desc := fmt.Sprintf("%s (%s) — %s", planLabel, intervalLabel, accountEmail)
	if len(desc) > 140 {
		desc = desc[:140]
	}

	swipeRes, err := s.swipe.CreatePayment(ctx, SwipeCreatePaymentRequest{
		Amount:       amount,
		Currency:     currency,
		Type:         payType,
		Description:  desc,
		RecipientVPA: recipientVPA,
	})
	if err != nil {
		return CheckoutResponse{}, err
	}

	orderID := uuid.New()
	now := s.nowFunc().UTC()
	status := normalizeSwipeStatus(swipeRes.Status)
	_, err = s.pool.Exec(ctx, `
		INSERT INTO billing_payments (
			id, account_id, provider, plan_id, billing_interval, seats,
			payment_type, currency, amount, status,
			swipe_payment_id, swipe_reference, swipe_short_code, swipe_payment_url, swipe_qr_data,
			recipient_vpa, created_at, updated_at
		) VALUES (
			$1, $2, 'swipe', $3, $4, $5,
			$6, $7, $8, $9,
			NULLIF($10, ''), NULLIF($11, ''), NULLIF($12, ''), NULLIF($13, ''), NULLIF($14, ''),
			NULLIF($15, ''), $16, $16
		)
	`,
		orderID, accountID, planID, interval, seats,
		string(payType), string(currency), amount, status,
		swipeRes.ID, swipeRes.Reference, swipeRes.ShortCode, swipeRes.PaymentURL, swipeRes.QRData,
		recipientVPA, now,
	)
	if err != nil {
		return CheckoutResponse{}, fmt.Errorf("persist swipe checkout order: %w", err)
	}

	if s.audit != nil {
		_ = s.audit.Record(ctx, audit.Event{
			ActorAccountID: &accountID,
			Action:         "billing.checkout.created",
			TargetType:     "billing_payment",
			TargetID:       orderID.String(),
			Metadata: map[string]any{
				"provider":         "swipe",
				"plan_id":          planID,
				"billing_interval": interval,
				"seats":            seats,
				"currency":         currency,
				"amount":           amount,
				"payment_type":     payType,
				"swipe_payment_id": swipeRes.ID,
				"swipe_reference":  swipeRes.Reference,
			},
			IP: ip,
		})
	}

	payRec := PaymentRecord{
		ID:              orderID,
		Provider:        "swipe",
		PlanID:          planID,
		BillingInterval: interval,
		Seats:           seats,
		PaymentType:     string(payType),
		Currency:        string(currency),
		Amount:          amount,
		Status:          status,
		SwipePaymentID:  swipeRes.ID,
		Reference:       swipeRes.Reference,
		ShortCode:       swipeRes.ShortCode,
		PaymentURL:      swipeRes.PaymentURL,
		QRData:          swipeRes.QRData,
		RecipientVPA:    recipientVPA,
		CreatedAt:       now,
	}

	// If Swipe ever returns COMPLETED synchronously, activate immediately.
	if status == "COMPLETED" {
		if _, err := s.completePaymentByID(ctx, orderID, "", "", nil, nil, nil, ip); err != nil {
			return CheckoutResponse{}, err
		}
		if refreshed, err := s.loadPaymentForAccount(ctx, accountID, orderID); err == nil {
			payRec = refreshed
		}
	}

	sub, err := s.loadSubscription(ctx, accountID)
	if err != nil {
		return CheckoutResponse{}, err
	}
	return CheckoutResponse{Payment: payRec, Subscription: sub}, nil
}

// ReconcilePaymentStatus checks the live status of a payment on Swipe (if still PENDING)
// and activates the account's subscription immediately when COMPLETED.
func (s *Service) ReconcilePaymentStatus(ctx context.Context, accountID, paymentID uuid.UUID, ip *netip.Addr) (CheckoutResponse, error) {
	payRec, err := s.loadPaymentForAccount(ctx, accountID, paymentID)
	if err != nil {
		return CheckoutResponse{}, err
	}

	if payRec.Status == "PENDING" && s.swipe.Config().Enabled() && payRec.SwipePaymentID != "" {
		live, liveErr := s.swipe.GetPaymentStatus(ctx, payRec.SwipePaymentID)
		if liveErr == nil {
			liveStatus := normalizeSwipeStatus(live.Status)
			switch {
			case liveStatus == "COMPLETED":
				if err := validatePaymentAmount(payRec.Currency, payRec.Amount, live.Currency, live.Amount); err != nil {
					return CheckoutResponse{}, err
				}
				if _, err := s.completePaymentByID(ctx, payRec.ID, "", "", nil, nil, nil, ip); err != nil {
					return CheckoutResponse{}, err
				}
				if updated, err := s.loadPaymentForAccount(ctx, accountID, paymentID); err == nil {
					payRec = updated
				}
			case liveStatus == "EXPIRED" || liveStatus == "CANCELLED":
				_, _ = s.pool.Exec(ctx, `
					UPDATE billing_payments
					SET status = $2, updated_at = NOW()
					WHERE id = $1 AND status = 'PENDING'
				`, payRec.ID, liveStatus)
				payRec.Status = liveStatus
			case live.Reference != "" && payRec.Reference == "":
				_, _ = s.pool.Exec(ctx, `
					UPDATE billing_payments
					SET swipe_reference = $2, updated_at = NOW()
					WHERE id = $1 AND swipe_reference IS NULL
				`, payRec.ID, live.Reference)
				payRec.Reference = live.Reference
			}
		}
	}

	sub, err := s.loadSubscription(ctx, accountID)
	if err != nil {
		return CheckoutResponse{}, err
	}
	return CheckoutResponse{Payment: payRec, Subscription: sub}, nil
}

// HandleSwipeWebhook verifies the Standard Webhooks signature, deduplicates webhook-id,
// reconciles the payment, and activates the customer's subscription atomically.
func (s *Service) HandleSwipeWebhook(
	ctx context.Context,
	webhookID, webhookTimestamp, signatureHeader, eventHeader string,
	rawBody []byte,
	ip *netip.Addr,
) (bool, error) {
	if err := VerifyStandardWebhookSignature(
		s.swipe.Config().WebhookSecret,
		webhookID,
		webhookTimestamp,
		signatureHeader,
		rawBody,
		s.nowFunc(),
	); err != nil {
		return false, err
	}

	var evt SwipeWebhookEvent
	if err := json.Unmarshal(rawBody, &evt); err != nil {
		return false, fmt.Errorf("%w: invalid webhook JSON", ErrInvalidCheckoutInput)
	}
	eventType := strings.TrimSpace(evt.EventType)
	if eventType == "" {
		eventType = strings.TrimSpace(eventHeader)
	}
	if eventType == "" {
		eventType = "transaction.state_changed"
	}

	tx, err := s.pool.Begin(ctx)
	if err != nil {
		return false, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	// Idempotent deduplication by Standard Webhooks webhook-id.
	tag, err := tx.Exec(ctx, `
		INSERT INTO billing_webhook_events (webhook_id, provider, event_type, transaction_code)
		VALUES ($1, 'swipe', $2, NULLIF($3, ''))
		ON CONFLICT (webhook_id) DO NOTHING
	`, webhookID, eventType, evt.Data.TransactionCode)
	if err != nil {
		return false, err
	}
	if tag.RowsAffected() == 0 {
		// Duplicate delivery — acknowledge cleanly without double-processing.
		return false, nil
	}

	// Only process credit transactions (ignore merchant payout debits if delivered to same webhook URL).
	if evt.Data.EntryType != "" && !strings.EqualFold(evt.Data.EntryType, "CREDIT") {
		if err := tx.Commit(ctx); err != nil {
			return false, err
		}
		return false, nil
	}

	// Correlate by swipe_reference (transaction_code) or swipe_payment_id (transaction_id).
	var (
		orderID         uuid.UUID
		accountID       uuid.UUID
		planID          string
		billingInterval string
		seats           int
		currency        string
		expectedAmount  float64
		currentStatus   string
	)
	err = tx.QueryRow(ctx, `
		SELECT id, account_id, plan_id, billing_interval, seats, currency, amount::float8, status
		FROM billing_payments
		WHERE (swipe_reference IS NOT NULL AND swipe_reference = $1)
		   OR (swipe_short_code IS NOT NULL AND swipe_short_code = $1)
		   OR (swipe_payment_id IS NOT NULL AND swipe_payment_id = $2)
		FOR UPDATE
	`, evt.Data.TransactionCode, evt.Data.TransactionID).Scan(
		&orderID, &accountID, &planID, &billingInterval, &seats, &currency, &expectedAmount, &currentStatus,
	)
	if errors.Is(err, pgx.ErrNoRows) {
		// Not a direct subscription match — check one-time donations next.
		matched, completed, donationID, donErr := s.handleDonationWebhookTx(ctx, tx, webhookID, evt)
		if donErr != nil {
			return false, donErr
		}
		if err := tx.Commit(ctx); err != nil {
			return false, err
		}
		if matched {
			if completed && s.audit != nil {
				_ = s.audit.Record(ctx, audit.Event{
					Action:     "billing.donation.completed",
					TargetType: "billing_donation",
					TargetID:   donationID.String(),
					Metadata: map[string]any{
						"provider":         "swipe",
						"via":              "webhook",
						"webhook_id":       webhookID,
						"transaction_code": evt.Data.TransactionCode,
						"amount":           evt.Data.Amount,
						"currency":         evt.Data.Currency,
					},
					IP: ip,
				})
			}
			return completed, nil
		}

		// Swipe leaves `reference` empty on POST /api/v1/payments until payment completes, so
		// when a COMPLETED webhook arrives for an unmatched transaction_code, reconcile recent
		// PENDING orders/donations of matching currency & amount directly against GET /api/v1/payments/{id}.
		if normalizeSwipeStatus(evt.Data.Status) == "COMPLETED" && s.swipe.Config().Enabled() {
			return s.reconcilePendingOrdersFromWebhook(ctx, webhookID, evt, ip)
		}
		return false, nil
	}
	if err != nil {
		return false, err
	}

	newStatus := normalizeSwipeStatus(evt.Data.Status)
	if newStatus == "COMPLETED" {
		if err := validatePaymentAmount(currency, expectedAmount, evt.Data.Currency, evt.Data.Amount); err != nil {
			return false, err
		}
		activated, err := s.applyCompletionTx(
			ctx, tx, orderID, accountID, planID, billingInterval, seats, currentStatus,
			evt.Data.TransactionID, evt.Data.SenderVPA,
			&evt.Data.NetAmount, &evt.Data.FeeAmount, &evt.Data.GrossAmount,
		)
		if err != nil {
			return false, err
		}
		if err := tx.Commit(ctx); err != nil {
			return false, err
		}
		if activated {
			now := s.nowFunc().UTC()
			dur := 31 * 24 * time.Hour
			if billingInterval == "annual" {
				dur = 366 * 24 * time.Hour
			}
			_ = s.adjustments.CreatePaymentInvoice(ctx, accountID, orderID, planID, billingInterval, seats, currency, expectedAmount, "LINK", now, now.Add(dur))
		}
		if activated && s.audit != nil {
			_ = s.audit.Record(ctx, audit.Event{
				ActorAccountID: &accountID,
				Action:         "billing.subscription.activated",
				TargetType:     "billing_payment",
				TargetID:       orderID.String(),
				Metadata: map[string]any{
					"provider":         "swipe",
					"via":              "webhook",
					"webhook_id":       webhookID,
					"transaction_code": evt.Data.TransactionCode,
					"plan_id":          planID,
					"billing_interval": billingInterval,
					"seats":            seats,
					"amount":           evt.Data.Amount,
					"currency":         evt.Data.Currency,
				},
				IP: ip,
			})
		}
		return activated, nil
	}

	if (newStatus == "EXPIRED" || newStatus == "CANCELLED") && currentStatus == "PENDING" {
		_, err = tx.Exec(ctx, `
			UPDATE billing_payments
			SET status = $2, swipe_transaction_id = COALESCE(NULLIF($3, ''), swipe_transaction_id), updated_at = NOW()
			WHERE id = $1
		`, orderID, newStatus, evt.Data.TransactionID)
		if err != nil {
			return false, err
		}
	}

	if err := tx.Commit(ctx); err != nil {
		return false, err
	}
	return false, nil
}

func (s *Service) reconcilePendingOrdersFromWebhook(
	ctx context.Context,
	webhookID string,
	evt SwipeWebhookEvent,
	ip *netip.Addr,
) (bool, error) {
	// 1. Check recent PENDING subscription checkouts matching currency & amount.
	rows, err := s.pool.Query(ctx, `
		SELECT id, swipe_payment_id
		FROM billing_payments
		WHERE status = 'PENDING'
		  AND swipe_payment_id IS NOT NULL
		  AND UPPER(currency) = UPPER($1)
		  AND ABS(amount::float8 - $2) <= 0.015
		  AND created_at > NOW() - INTERVAL '48 hours'
		ORDER BY created_at DESC
		LIMIT 10
	`, evt.Data.Currency, evt.Data.Amount)
	if err == nil {
		type candidate struct {
			id      uuid.UUID
			swipeID string
		}
		var pending []candidate
		for rows.Next() {
			var c candidate
			if rows.Scan(&c.id, &c.swipeID) == nil {
				pending = append(pending, c)
			}
		}
		rows.Close()
		for _, c := range pending {
			live, liveErr := s.swipe.GetPaymentStatus(ctx, c.swipeID)
			if liveErr != nil || normalizeSwipeStatus(live.Status) != "COMPLETED" {
				continue
			}
			if live.Reference != "" && evt.Data.TransactionCode != "" && !strings.EqualFold(live.Reference, evt.Data.TransactionCode) {
				continue
			}
			_, _ = s.pool.Exec(ctx, `
				UPDATE billing_payments
				SET swipe_reference = COALESCE(NULLIF($2, ''), swipe_reference), updated_at = NOW()
				WHERE id = $1
			`, c.id, evt.Data.TransactionCode)
			return s.completePaymentByID(
				ctx, c.id, evt.Data.TransactionID, evt.Data.SenderVPA,
				&evt.Data.NetAmount, &evt.Data.FeeAmount, &evt.Data.GrossAmount, ip,
			)
		}
	}

	// 2. Check recent PENDING one-time donations matching currency & amount.
	dRows, err := s.pool.Query(ctx, `
		SELECT id, swipe_payment_id
		FROM billing_donations
		WHERE status = 'PENDING'
		  AND swipe_payment_id IS NOT NULL
		  AND UPPER(currency) = UPPER($1)
		  AND ABS(amount::float8 - $2) <= 0.015
		  AND created_at > NOW() - INTERVAL '48 hours'
		ORDER BY created_at DESC
		LIMIT 10
	`, evt.Data.Currency, evt.Data.Amount)
	if err == nil {
		type candidate struct {
			id      uuid.UUID
			swipeID string
		}
		var pending []candidate
		for dRows.Next() {
			var c candidate
			if dRows.Scan(&c.id, &c.swipeID) == nil {
				pending = append(pending, c)
			}
		}
		dRows.Close()
		for _, c := range pending {
			live, liveErr := s.swipe.GetPaymentStatus(ctx, c.swipeID)
			if liveErr != nil || normalizeSwipeStatus(live.Status) != "COMPLETED" {
				continue
			}
			if live.Reference != "" && evt.Data.TransactionCode != "" && !strings.EqualFold(live.Reference, evt.Data.TransactionCode) {
				continue
			}
			now := s.nowFunc().UTC()
			tag, upErr := s.pool.Exec(ctx, `
				UPDATE billing_donations
				SET status = 'COMPLETED',
				    completed_at = $2,
				    updated_at = $2,
				    swipe_reference = COALESCE(NULLIF($3, ''), swipe_reference),
				    swipe_transaction_id = COALESCE(NULLIF($4, ''), swipe_transaction_id),
				    sender_vpa = COALESCE(NULLIF($5, ''), sender_vpa),
				    net_amount = $6,
				    fee_amount = $7,
				    gross_amount = $8
				WHERE id = $1 AND status <> 'COMPLETED'
			`, c.id, now, evt.Data.TransactionCode, evt.Data.TransactionID, evt.Data.SenderVPA,
				evt.Data.NetAmount, evt.Data.FeeAmount, evt.Data.GrossAmount)
			if upErr == nil && tag.RowsAffected() > 0 {
				if s.audit != nil {
					_ = s.audit.Record(ctx, audit.Event{
						Action:     "billing.donation.completed",
						TargetType: "billing_donation",
						TargetID:   c.id.String(),
						Metadata: map[string]any{
							"provider":         "swipe",
							"via":              "webhook_reconcile",
							"webhook_id":       webhookID,
							"transaction_code": evt.Data.TransactionCode,
							"amount":           evt.Data.Amount,
							"currency":         evt.Data.Currency,
						},
						IP: ip,
					})
				}
				return true, nil
			}
		}
	}
	return false, nil
}

func (s *Service) completePaymentByID(
	ctx context.Context,
	orderID uuid.UUID,
	swipeTxID, senderVPA string,
	netAmt, feeAmt, grossAmt *float64,
	ip *netip.Addr,
) (bool, error) {
	tx, err := s.pool.Begin(ctx)
	if err != nil {
		return false, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var (
		accountID       uuid.UUID
		planID          string
		billingInterval string
		seats           int
		currentStatus   string
	)
	err = tx.QueryRow(ctx, `
		SELECT account_id, plan_id, billing_interval, seats, status
		FROM billing_payments
		WHERE id = $1
		FOR UPDATE
	`, orderID).Scan(&accountID, &planID, &billingInterval, &seats, &currentStatus)
	if err != nil {
		return false, err
	}

	activated, err := s.applyCompletionTx(ctx, tx, orderID, accountID, planID, billingInterval, seats, currentStatus, swipeTxID, senderVPA, netAmt, feeAmt, grossAmt)
	if err != nil {
		return false, err
	}
	if err := tx.Commit(ctx); err != nil {
		return false, err
	}
	if activated {
		if pay, pErr := s.loadPaymentForAccount(ctx, accountID, orderID); pErr == nil {
			now := s.nowFunc().UTC()
			dur := 31 * 24 * time.Hour
			if billingInterval == "annual" {
				dur = 366 * 24 * time.Hour
			}
			_ = s.adjustments.CreatePaymentInvoice(ctx, accountID, orderID, planID, billingInterval, seats, pay.Currency, pay.Amount, pay.PaymentType, now, now.Add(dur))
		}
	}
	if activated && s.audit != nil {
		_ = s.audit.Record(ctx, audit.Event{
			ActorAccountID: &accountID,
			Action:         "billing.subscription.activated",
			TargetType:     "billing_payment",
			TargetID:       orderID.String(),
			Metadata: map[string]any{
				"provider":         "swipe",
				"via":              "status_reconcile",
				"plan_id":          planID,
				"billing_interval": billingInterval,
				"seats":            seats,
			},
			IP: ip,
		})
	}
	return activated, nil
}

func (s *Service) applyCompletionTx(
	ctx context.Context,
	tx pgx.Tx,
	orderID, accountID uuid.UUID,
	planID, billingInterval string,
	seats int,
	currentStatus string,
	swipeTxID, senderVPA string,
	netAmt, feeAmt, grossAmt *float64,
) (bool, error) {
	if currentStatus == "COMPLETED" {
		return false, nil
	}
	now := s.nowFunc().UTC()
	_, err := tx.Exec(ctx, `
		UPDATE billing_payments
		SET status = 'COMPLETED',
		    completed_at = $2,
		    updated_at = $2,
		    swipe_transaction_id = COALESCE(NULLIF($3, ''), swipe_transaction_id),
		    sender_vpa = COALESCE(NULLIF($4, ''), sender_vpa),
		    net_amount = COALESCE($5, net_amount),
		    fee_amount = COALESCE($6, fee_amount),
		    gross_amount = COALESCE($7, gross_amount)
		WHERE id = $1
	`, orderID, now, swipeTxID, senderVPA, netAmt, feeAmt, grossAmt)
	if err != nil {
		return false, err
	}

	duration := 31 * 24 * time.Hour
	if billingInterval == "annual" {
		duration = 366 * 24 * time.Hour
	}

	// Stack renewal cleanly onto remaining active period if same plan; otherwise start immediately.
	periodStart := now
	var existingPlan string
	var existingEnd time.Time
	err = tx.QueryRow(ctx, `
		SELECT plan_id, current_period_end
		FROM account_subscriptions
		WHERE account_id = $1 AND status = 'active'
		FOR UPDATE
	`, accountID).Scan(&existingPlan, &existingEnd)
	if err == nil && existingPlan == planID && existingEnd.After(now) {
		periodStart = existingEnd
	} else if err != nil && !errors.Is(err, pgx.ErrNoRows) {
		return false, err
	}
	periodEnd := periodStart.Add(duration)

	_, err = tx.Exec(ctx, `
		INSERT INTO account_subscriptions (
			account_id, plan_id, billing_interval, seats, status, provider,
			current_period_start, current_period_end, last_payment_id, created_at, updated_at
		) VALUES ($1, $2, $3, $4, 'active', 'swipe', $5, $6, $7, $8, $8)
		ON CONFLICT (account_id) DO UPDATE SET
			plan_id = EXCLUDED.plan_id,
			billing_interval = EXCLUDED.billing_interval,
			seats = EXCLUDED.seats,
			status = 'active',
			provider = 'swipe',
			current_period_start = EXCLUDED.current_period_start,
			current_period_end = EXCLUDED.current_period_end,
			last_payment_id = EXCLUDED.last_payment_id,
			updated_at = EXCLUDED.updated_at
	`, accountID, planID, billingInterval, seats, now, periodEnd, orderID, now)
	if err != nil {
		return false, err
	}
	return true, nil
}

func (s *Service) loadSubscription(ctx context.Context, accountID uuid.UUID) (SubscriptionRecord, error) {
	var (
		planID, interval, status, provider string
		seats                              int
		periodStart, periodEnd             time.Time
	)
	err := s.pool.QueryRow(ctx, `
		SELECT plan_id, billing_interval, seats, status, provider, current_period_start, current_period_end
		FROM account_subscriptions
		WHERE account_id = $1
	`, accountID).Scan(&planID, &interval, &seats, &status, &provider, &periodStart, &periodEnd)
	if errors.Is(err, pgx.ErrNoRows) {
		return SubscriptionRecord{
			PlanID:   "free",
			Seats:    1,
			Status:   "active",
			Provider: "swipe",
			Features: []api.FeatureCode{},
		}, nil
	}
	if err != nil {
		return SubscriptionRecord{}, err
	}
	now := s.nowFunc().UTC()
	effectiveStatus := status
	features := FeaturesForPlan(planID)
	if status == "active" && !periodEnd.After(now) {
		effectiveStatus = "expired"
		features = []api.FeatureCode{}
	} else if status != "active" {
		features = []api.FeatureCode{}
	}
	return SubscriptionRecord{
		PlanID:             planID,
		BillingInterval:    interval,
		Seats:              seats,
		Status:             effectiveStatus,
		Provider:           provider,
		CurrentPeriodStart: &periodStart,
		CurrentPeriodEnd:   &periodEnd,
		Features:           features,
	}, nil
}

func (s *Service) listPayments(ctx context.Context, accountID uuid.UUID, limit int) ([]PaymentRecord, error) {
	rows, err := s.pool.Query(ctx, `
		SELECT id, provider, plan_id, billing_interval, seats, payment_type, currency, amount::float8, status,
		       COALESCE(swipe_payment_id, ''), COALESCE(swipe_reference, ''), COALESCE(swipe_short_code, ''),
		       COALESCE(swipe_payment_url, ''), COALESCE(swipe_qr_data, ''), COALESCE(recipient_vpa, ''),
		       COALESCE(sender_vpa, ''), created_at, completed_at
		FROM billing_payments
		WHERE account_id = $1
		ORDER BY created_at DESC
		LIMIT $2
	`, accountID, limit)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	out := []PaymentRecord{}
	for rows.Next() {
		var p PaymentRecord
		if err := rows.Scan(
			&p.ID, &p.Provider, &p.PlanID, &p.BillingInterval, &p.Seats, &p.PaymentType, &p.Currency, &p.Amount, &p.Status,
			&p.SwipePaymentID, &p.Reference, &p.ShortCode, &p.PaymentURL, &p.QRData, &p.RecipientVPA,
			&p.SenderVPA, &p.CreatedAt, &p.CompletedAt,
		); err != nil {
			return nil, err
		}
		out = append(out, p)
	}
	return out, rows.Err()
}

func (s *Service) loadPaymentForAccount(ctx context.Context, accountID, paymentID uuid.UUID) (PaymentRecord, error) {
	var p PaymentRecord
	err := s.pool.QueryRow(ctx, `
		SELECT id, provider, plan_id, billing_interval, seats, payment_type, currency, amount::float8, status,
		       COALESCE(swipe_payment_id, ''), COALESCE(swipe_reference, ''), COALESCE(swipe_short_code, ''),
		       COALESCE(swipe_payment_url, ''), COALESCE(swipe_qr_data, ''), COALESCE(recipient_vpa, ''),
		       COALESCE(sender_vpa, ''), created_at, completed_at
		FROM billing_payments
		WHERE id = $1 AND account_id = $2
	`, paymentID, accountID).Scan(
		&p.ID, &p.Provider, &p.PlanID, &p.BillingInterval, &p.Seats, &p.PaymentType, &p.Currency, &p.Amount, &p.Status,
		&p.SwipePaymentID, &p.Reference, &p.ShortCode, &p.PaymentURL, &p.QRData, &p.RecipientVPA,
		&p.SenderVPA, &p.CreatedAt, &p.CompletedAt,
	)
	if errors.Is(err, pgx.ErrNoRows) {
		return PaymentRecord{}, ErrPaymentNotFound
	}
	return p, err
}

func (s *Service) findRecentPendingPayment(
	ctx context.Context,
	accountID uuid.UUID,
	planID, interval string,
	seats int,
	payType, currency, recipientVPA string,
) (PaymentRecord, bool, error) {
	var p PaymentRecord
	err := s.pool.QueryRow(ctx, `
		SELECT id, provider, plan_id, billing_interval, seats, payment_type, currency, amount::float8, status,
		       COALESCE(swipe_payment_id, ''), COALESCE(swipe_reference, ''), COALESCE(swipe_short_code, ''),
		       COALESCE(swipe_payment_url, ''), COALESCE(swipe_qr_data, ''), COALESCE(recipient_vpa, ''),
		       COALESCE(sender_vpa, ''), created_at, completed_at
		FROM billing_payments
		WHERE account_id = $1
		  AND plan_id = $2
		  AND billing_interval = $3
		  AND seats = $4
		  AND payment_type = $5
		  AND currency = $6
		  AND COALESCE(recipient_vpa, '') = $7
		  AND status = 'PENDING'
		  AND created_at > NOW() - INTERVAL '5 minutes'
		ORDER BY created_at DESC
		LIMIT 1
	`, accountID, planID, interval, seats, payType, currency, recipientVPA).Scan(
		&p.ID, &p.Provider, &p.PlanID, &p.BillingInterval, &p.Seats, &p.PaymentType, &p.Currency, &p.Amount, &p.Status,
		&p.SwipePaymentID, &p.Reference, &p.ShortCode, &p.PaymentURL, &p.QRData, &p.RecipientVPA,
		&p.SenderVPA, &p.CreatedAt, &p.CompletedAt,
	)
	if errors.Is(err, pgx.ErrNoRows) {
		return PaymentRecord{}, false, nil
	}
	if err != nil {
		return PaymentRecord{}, false, err
	}
	return p, true, nil
}

func normalizeSwipeStatus(raw string) string {
	switch strings.ToUpper(strings.TrimSpace(raw)) {
	case "COMPLETED", "PAID", "SUCCEEDED":
		return "COMPLETED"
	case "EXPIRED":
		return "EXPIRED"
	case "CANCELLED", "CANCELED", "FAILED":
		return "CANCELLED"
	default:
		return "PENDING"
	}
}

func validatePaymentAmount(expectedCurrency string, expectedAmount float64, actualCurrency string, actualAmount float64) error {
	if !strings.EqualFold(strings.TrimSpace(expectedCurrency), strings.TrimSpace(actualCurrency)) {
		return fmt.Errorf("%w: expected %s got %s", ErrAmountMismatch, expectedCurrency, actualCurrency)
	}
	if math.Abs(actualAmount-expectedAmount) > 0.015 {
		return fmt.Errorf("%w: expected %.2f got %.2f", ErrAmountMismatch, expectedAmount, actualAmount)
	}
	return nil
}
