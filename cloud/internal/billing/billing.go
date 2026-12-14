// Package billing implements QryBase Cloud commercial billing and subscription
// entitlements, using Swipe Merchants API (https://api.swipe.mv) as the default
// payment processor in PROFILE=saas.
//
// Per CLOUD_AND_SYNC_SPEC.md, billing is strictly disabled and unmounted when
// PROFILE=selfhosted so self-hosted deployments make zero calls to *.qrybase.dev
// or external payment processors.
package billing

import (
	"context"
	"errors"
	"math"

	"github.com/google/uuid"

	"github.com/pixelhaven/qrybase/cloud/internal/api"
)

var (
	// ErrBillingDisabled is returned when billing routes are invoked in PROFILE=selfhosted.
	ErrBillingDisabled = errors.New("commercial billing is disabled in self-hosted mode")
	// ErrGatewayNotConfigured indicates Swipe Merchant API credentials are not yet set.
	ErrGatewayNotConfigured = errors.New("Swipe payment gateway credentials are not configured on this server yet")
	// ErrWebhookNotConfigured indicates SWIPE_WEBHOOK_SECRET is not configured.
	ErrWebhookNotConfigured = errors.New("Swipe webhook signing secret is not configured")
	// ErrInvalidWebhookSignature indicates Standard Webhooks HMAC-SHA256 verification failed.
	ErrInvalidWebhookSignature = errors.New("invalid Swipe webhook signature")
	// ErrWebhookTimestampExpired indicates webhook timestamp exceeded +/-5m replay window.
	ErrWebhookTimestampExpired = errors.New("Swipe webhook timestamp outside allowed window")
	// ErrInvalidCheckoutInput indicates invalid plan, interval, currency, method, or VPA.
	ErrInvalidCheckoutInput = errors.New("invalid checkout parameters")
	// ErrPaymentNotFound indicates the requested payment does not exist for this account.
	ErrPaymentNotFound = errors.New("payment not found")
	// ErrAmountMismatch indicates webhook payment amount or currency did not match the order.
	ErrAmountMismatch = errors.New("payment amount or currency mismatch")
)

// Provider resolves commercial plan entitlements in PROFILE=saas.
type Provider interface {
	Enabled() bool
	PricingCatalog() api.PricingCatalog
	ResolveEntitlements(offlineRequested bool) (features []api.FeatureCode, maxOffline bool)
	ResolveAccountEntitlements(ctx context.Context, accountID uuid.UUID, offlineRequested bool) (features []api.FeatureCode, maxOffline bool, err error)
}

// DisabledProvider is used when PROFILE=selfhosted.
type DisabledProvider struct{}

// Enabled always returns false for self-hosted deployments.
func (DisabledProvider) Enabled() bool { return false }

// ResolveEntitlements unlocks all 12 canonical features and allows 366-day air-gapped offline leases in PROFILE=selfhosted.
func (DisabledProvider) ResolveEntitlements(offlineRequested bool) ([]api.FeatureCode, bool) {
	return AllFeatureCodes(), offlineRequested
}

// ResolveAccountEntitlements unlocks all 12 canonical features in PROFILE=selfhosted with zero DB queries.
func (DisabledProvider) ResolveAccountEntitlements(_ context.Context, _ uuid.UUID, offlineRequested bool) ([]api.FeatureCode, bool, error) {
	return AllFeatureCodes(), offlineRequested, nil
}

// PricingCatalog reports the self-hosted unlocked capability set.
func (DisabledProvider) PricingCatalog() api.PricingCatalog {
	return api.PricingCatalog{
		Profile: api.Selfhosted,
		Plans: []api.PricingPlan{
			{
				Id:         "selfhosted",
				Name:       "Self-Hosted (All Features Unlocked)",
				Features:   AllFeatureCodes(),
				MaxDevices: nil,
			},
		},
	}
}

// SaasCatalogProvider provides the default PixelHaven Managed Cloud plan matrix.
// Fails CLOSED to the Free tier until a verified paid subscription record grants a paid plan.
type SaasCatalogProvider struct{}

// Enabled returns true for PROFILE=saas.
func (SaasCatalogProvider) Enabled() bool { return true }

// ResolveEntitlements fails closed to the Free tier (empty paid feature set, 14-day online lease cap)
// until a verified paid subscription is attached to the account.
func (SaasCatalogProvider) ResolveEntitlements(_ bool) ([]api.FeatureCode, bool) {
	return []api.FeatureCode{}, false
}

// ResolveAccountEntitlements fails closed when no database-backed billing Service is attached.
func (SaasCatalogProvider) ResolveAccountEntitlements(_ context.Context, _ uuid.UUID, _ bool) ([]api.FeatureCode, bool, error) {
	return []api.FeatureCode{}, false, nil
}

// PricingCatalog returns Free, Pro, and Team plan capabilities for QryBase Cloud.
func (SaasCatalogProvider) PricingCatalog() api.PricingCatalog {
	proDevices := 3
	teamDevices := 3
	return api.PricingCatalog{
		Profile: api.Saas,
		Plans: []api.PricingPlan{
			{
				Id:         "free",
				Name:       "Local / Free",
				Features:   []api.FeatureCode{},
				MaxDevices: nil,
			},
			{
				Id:         "pro",
				Name:       "QryBase Pro",
				Features:   ProFeatureCodes(),
				MaxDevices: &proDevices,
			},
			{
				Id:         "team",
				Name:       "QryBase Team",
				Features:   AllFeatureCodes(),
				MaxDevices: &teamDevices,
			},
		},
	}
}

// FeaturesForPlan returns the canonical feature codes unlocked by a plan ID.
func FeaturesForPlan(planID string) []api.FeatureCode {
	switch planID {
	case "team":
		return AllFeatureCodes()
	case "pro":
		return ProFeatureCodes()
	default:
		return []api.FeatureCode{}
	}
}

// ProFeatureCodes returns the 10 canonical entitlement feature codes for QryBase Pro.
func ProFeatureCodes() []api.FeatureCode {
	return []api.FeatureCode{
		api.CompareSync,
		api.DataRewind,
		api.QueryInsights,
		api.ResultCharts,
		api.EncryptedExport,
		api.EnvVarReferences,
		api.LinkedFolders,
		api.IcloudSync,
		api.ServiceSync,
		api.SharedLinks,
	}
}

// AllFeatureCodes returns all 12 canonical entitlement feature codes.
func AllFeatureCodes() []api.FeatureCode {
	return []api.FeatureCode{
		api.CompareSync,
		api.DataRewind,
		api.QueryInsights,
		api.ResultCharts,
		api.EncryptedExport,
		api.EnvVarReferences,
		api.LinkedFolders,
		api.TeamCatalog,
		api.IcloudSync,
		api.ServiceSync,
		api.TeamLibrary,
		api.SharedLinks,
	}
}

// AuthoritativePlanAmount calculates the exact server-side checkout total in USD or MVR.
// Never trusts client-supplied amounts.
func AuthoritativePlanAmount(planID, interval string, seats int, currency SwipeCurrency, mvrPerUSD float64) (float64, error) {
	if seats < 1 || seats > 1000 {
		return 0, ErrInvalidCheckoutInput
	}
	var usd float64
	switch planID {
	case "pro":
		if seats != 1 {
			seats = 1
		}
		switch interval {
		case "monthly":
			usd = 9.00
		case "annual":
			usd = 84.00 // $7/mo billed annually
		default:
			return 0, ErrInvalidCheckoutInput
		}
	case "team":
		switch interval {
		case "monthly":
			usd = 19.00 * float64(seats)
		case "annual":
			usd = 180.00 * float64(seats) // $15/seat/mo billed annually
		default:
			return 0, ErrInvalidCheckoutInput
		}
	default:
		return 0, ErrInvalidCheckoutInput
	}

	switch currency {
	case SwipeCurrencyUSD:
		return math.Round(usd*100) / 100, nil
	case SwipeCurrencyMVR:
		if mvrPerUSD <= 0 {
			mvrPerUSD = DefaultSwipeMVRPerUSD
		}
		return math.Round(usd*mvrPerUSD*100) / 100, nil
	default:
		return 0, ErrInvalidCheckoutInput
	}
}
