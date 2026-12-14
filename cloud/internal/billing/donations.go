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

	"github.com/pixelhaven/qrybase/cloud/internal/audit"
)

// DonationRequest is accepted by POST /v2/billing/donate (no login required).
type DonationRequest struct {
	Amount        float64 `json:"amount"`
	Currency      string  `json:"currency,omitempty"`
	PaymentType   string  `json:"payment_type,omitempty"`
	RecipientVPA  string  `json:"recipient_vpa,omitempty"`
	SupporterName string  `json:"supporter_name,omitempty"`
	Message       string  `json:"message,omitempty"`
}

// DonationRecord represents a one-time donation processed via Swipe Merchants API.
type DonationRecord struct {
	ID             uuid.UUID  `json:"id"`
	Provider       string     `json:"provider"`
	SupporterName  string     `json:"supporter_name,omitempty"`
	Message        string     `json:"message,omitempty"`
	PaymentType    string     `json:"payment_type"`
	Currency       string     `json:"currency"`
	Amount         float64    `json:"amount"`
	Status         string     `json:"status"`
	SwipePaymentID string     `json:"swipe_payment_id,omitempty"`
	Reference      string     `json:"reference,omitempty"`
	ShortCode      string     `json:"short_code,omitempty"`
	PaymentURL     string     `json:"payment_url,omitempty"`
	QRData         string     `json:"qr_data,omitempty"`
	RecipientVPA   string     `json:"recipient_vpa,omitempty"`
	CreatedAt      time.Time  `json:"created_at"`
	CompletedAt    *time.Time `json:"completed_at,omitempty"`
}

// ValidateDonationInput checks currency, bounds, payment method, and optional VPA.
func ValidateDonationInput(req DonationRequest) (amount float64, currency SwipeCurrency, payType SwipePaymentType, recipientVPA, name, msg string, err error) {
	currency = SwipeCurrency(strings.ToUpper(strings.TrimSpace(req.Currency)))
	if currency == "" {
		currency = SwipeCurrencyMVR
	}
	if currency != SwipeCurrencyMVR && currency != SwipeCurrencyUSD {
		return 0, "", "", "", "", "", fmt.Errorf("%w: currency must be MVR or USD", ErrInvalidCheckoutInput)
	}

	if math.IsNaN(req.Amount) || math.IsInf(req.Amount, 0) {
		return 0, "", "", "", "", "", fmt.Errorf("%w: invalid donation amount", ErrInvalidCheckoutInput)
	}
	amount = math.Round(req.Amount*100) / 100
	if currency == SwipeCurrencyMVR {
		if amount < 10.00 || amount > 150000.00 {
			return 0, "", "", "", "", "", fmt.Errorf("%w: MVR donation amount must be between MVR 10 and MVR 150,000", ErrInvalidCheckoutInput)
		}
	} else {
		if amount < 1.00 || amount > 10000.00 {
			return 0, "", "", "", "", "", fmt.Errorf("%w: USD donation amount must be between $1 and $10,000", ErrInvalidCheckoutInput)
		}
	}

	payType = SwipePaymentType(strings.ToUpper(strings.TrimSpace(req.PaymentType)))
	if payType == "" {
		payType = SwipeTypeLink
	}
	if payType != SwipeTypeLink && payType != SwipeTypeQR && payType != SwipeTypeContact {
		return 0, "", "", "", "", "", fmt.Errorf("%w: payment_type must be LINK, QR, or CONTACT", ErrInvalidCheckoutInput)
	}

	recipientVPA = strings.TrimSpace(req.RecipientVPA)
	if payType == SwipeTypeContact {
		if recipientVPA == "" || !strings.Contains(recipientVPA, "@") {
			return 0, "", "", "", "", "", fmt.Errorf("%w: recipient_vpa (e.g. username@swipe) is required for CONTACT donations", ErrInvalidCheckoutInput)
		}
	} else {
		recipientVPA = ""
	}

	name = strings.TrimSpace(req.SupporterName)
	if len(name) > 64 {
		name = name[:64]
	}
	msg = strings.TrimSpace(req.Message)
	if len(msg) > 140 {
		msg = msg[:140]
	}
	return amount, currency, payType, recipientVPA, name, msg, nil
}

// CreateDonation creates a public one-time donation payment request via Swipe Merchants API.
func (s *Service) CreateDonation(ctx context.Context, req DonationRequest, ip *netip.Addr) (DonationRecord, error) {
	if !s.swipe.Config().Enabled() {
		return DonationRecord{}, ErrGatewayNotConfigured
	}
	amount, currency, payType, recipientVPA, name, msg, err := ValidateDonationInput(req)
	if err != nil {
		return DonationRecord{}, err
	}

	desc := "QryBase Open-Source Donation"
	if name != "" {
		desc = fmt.Sprintf("QryBase Donation — %s", name)
	}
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
		return DonationRecord{}, err
	}

	donationID := uuid.New()
	now := s.nowFunc().UTC()
	status := normalizeSwipeStatus(swipeRes.Status)
	var completedAt *time.Time
	if status == "COMPLETED" {
		t := now
		completedAt = &t
	}

	_, err = s.pool.Exec(ctx, `
		INSERT INTO billing_donations (
			id, provider, supporter_name, message, payment_type, currency, amount, status,
			swipe_payment_id, swipe_reference, swipe_short_code, swipe_payment_url, swipe_qr_data,
			recipient_vpa, created_at, completed_at, updated_at
		) VALUES (
			$1, 'swipe', NULLIF($2, ''), NULLIF($3, ''), $4, $5, $6, $7,
			NULLIF($8, ''), NULLIF($9, ''), NULLIF($10, ''), NULLIF($11, ''), NULLIF($12, ''),
			NULLIF($13, ''), $14, $15, $14
		)
	`,
		donationID, name, msg, string(payType), string(currency), amount, status,
		swipeRes.ID, swipeRes.Reference, swipeRes.ShortCode, swipeRes.PaymentURL, swipeRes.QRData,
		recipientVPA, now, completedAt,
	)
	if err != nil {
		return DonationRecord{}, fmt.Errorf("persist swipe donation: %w", err)
	}

	if s.audit != nil {
		_ = s.audit.Record(ctx, audit.Event{
			Action:     "billing.donation.created",
			TargetType: "billing_donation",
			TargetID:   donationID.String(),
			Metadata: map[string]any{
				"provider":         "swipe",
				"currency":         currency,
				"amount":           amount,
				"payment_type":     payType,
				"swipe_payment_id": swipeRes.ID,
				"swipe_reference":  swipeRes.Reference,
			},
			IP: ip,
		})
	}

	return DonationRecord{
		ID:             donationID,
		Provider:       "swipe",
		SupporterName:  name,
		Message:        msg,
		PaymentType:    string(payType),
		Currency:       string(currency),
		Amount:         amount,
		Status:         status,
		SwipePaymentID: swipeRes.ID,
		Reference:      swipeRes.Reference,
		ShortCode:      swipeRes.ShortCode,
		PaymentURL:     swipeRes.PaymentURL,
		QRData:         swipeRes.QRData,
		RecipientVPA:   recipientVPA,
		CreatedAt:      now,
		CompletedAt:    completedAt,
	}, nil
}

// ReconcileDonationStatus checks live Swipe status for a pending one-time donation.
func (s *Service) ReconcileDonationStatus(ctx context.Context, donationID uuid.UUID, ip *netip.Addr) (DonationRecord, error) {
	rec, err := s.loadDonation(ctx, donationID)
	if err != nil {
		return DonationRecord{}, err
	}

	if rec.Status == "PENDING" && s.swipe.Config().Enabled() && rec.SwipePaymentID != "" {
		live, liveErr := s.swipe.GetPaymentStatus(ctx, rec.SwipePaymentID)
		if liveErr == nil {
			liveStatus := normalizeSwipeStatus(live.Status)
			if liveStatus == "COMPLETED" {
				if err := validatePaymentAmount(rec.Currency, rec.Amount, live.Currency, live.Amount); err != nil {
					return DonationRecord{}, err
				}
				now := s.nowFunc().UTC()
				tag, err := s.pool.Exec(ctx, `
					UPDATE billing_donations
					SET status = 'COMPLETED', completed_at = $2, updated_at = $2
					WHERE id = $1 AND status <> 'COMPLETED'
				`, rec.ID, now)
				if err == nil && tag.RowsAffected() > 0 && s.audit != nil {
					_ = s.audit.Record(ctx, audit.Event{
						Action:     "billing.donation.completed",
						TargetType: "billing_donation",
						TargetID:   rec.ID.String(),
						Metadata: map[string]any{
							"provider": "swipe",
							"via":      "status_reconcile",
							"amount":   rec.Amount,
							"currency": rec.Currency,
						},
						IP: ip,
					})
				}
				if updated, err := s.loadDonation(ctx, donationID); err == nil {
					rec = updated
				}
			} else if liveStatus == "EXPIRED" || liveStatus == "CANCELLED" {
				_, _ = s.pool.Exec(ctx, `
					UPDATE billing_donations
					SET status = $2, updated_at = NOW()
					WHERE id = $1 AND status = 'PENDING'
				`, rec.ID, liveStatus)
				rec.Status = liveStatus
			}
		}
	}
	return rec, nil
}

func (s *Service) loadDonation(ctx context.Context, donationID uuid.UUID) (DonationRecord, error) {
	var d DonationRecord
	err := s.pool.QueryRow(ctx, `
		SELECT id, provider, COALESCE(supporter_name, ''), COALESCE(message, ''),
		       payment_type, currency, amount::float8, status,
		       COALESCE(swipe_payment_id, ''), COALESCE(swipe_reference, ''), COALESCE(swipe_short_code, ''),
		       COALESCE(swipe_payment_url, ''), COALESCE(swipe_qr_data, ''), COALESCE(recipient_vpa, ''),
		       created_at, completed_at
		FROM billing_donations
		WHERE id = $1
	`, donationID).Scan(
		&d.ID, &d.Provider, &d.SupporterName, &d.Message,
		&d.PaymentType, &d.Currency, &d.Amount, &d.Status,
		&d.SwipePaymentID, &d.Reference, &d.ShortCode,
		&d.PaymentURL, &d.QRData, &d.RecipientVPA,
		&d.CreatedAt, &d.CompletedAt,
	)
	if errors.Is(err, pgx.ErrNoRows) {
		return DonationRecord{}, ErrPaymentNotFound
	}
	return d, err
}

func (s *Service) handleDonationWebhookTx(
	ctx context.Context,
	tx pgx.Tx,
	webhookID string,
	evt SwipeWebhookEvent,
) (matched bool, completed bool, donationID uuid.UUID, err error) {
	var (
		currency       string
		expectedAmount float64
		currentStatus  string
	)
	err = tx.QueryRow(ctx, `
		SELECT id, currency, amount::float8, status
		FROM billing_donations
		WHERE (swipe_reference IS NOT NULL AND swipe_reference = $1)
		   OR (swipe_short_code IS NOT NULL AND swipe_short_code = $1)
		   OR (swipe_payment_id IS NOT NULL AND swipe_payment_id = $2)
		FOR UPDATE
	`, evt.Data.TransactionCode, evt.Data.TransactionID).Scan(
		&donationID, &currency, &expectedAmount, &currentStatus,
	)
	if errors.Is(err, pgx.ErrNoRows) {
		return false, false, uuid.Nil, nil
	}
	if err != nil {
		return false, false, uuid.Nil, err
	}

	newStatus := normalizeSwipeStatus(evt.Data.Status)
	if newStatus == "COMPLETED" {
		if err := validatePaymentAmount(currency, expectedAmount, evt.Data.Currency, evt.Data.Amount); err != nil {
			return true, false, donationID, err
		}
		if currentStatus == "COMPLETED" {
			return true, false, donationID, nil
		}
		now := s.nowFunc().UTC()
		_, err = tx.Exec(ctx, `
			UPDATE billing_donations
			SET status = 'COMPLETED',
			    completed_at = $2,
			    updated_at = $2,
			    swipe_transaction_id = COALESCE(NULLIF($3, ''), swipe_transaction_id),
			    sender_vpa = COALESCE(NULLIF($4, ''), sender_vpa),
			    net_amount = $5,
			    fee_amount = $6,
			    gross_amount = $7
			WHERE id = $1
		`, donationID, now, evt.Data.TransactionID, evt.Data.SenderVPA, evt.Data.NetAmount, evt.Data.FeeAmount, evt.Data.GrossAmount)
		return true, err == nil, donationID, err
	}

	if (newStatus == "EXPIRED" || newStatus == "CANCELLED") && currentStatus == "PENDING" {
		_, err = tx.Exec(ctx, `
			UPDATE billing_donations
			SET status = $2, swipe_transaction_id = COALESCE(NULLIF($3, ''), swipe_transaction_id), updated_at = NOW()
			WHERE id = $1
		`, donationID, newStatus, evt.Data.TransactionID)
		return true, false, donationID, err
	}
	return true, false, donationID, nil
}
