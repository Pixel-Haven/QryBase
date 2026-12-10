// Package billing defines the SaaS billing seam.
//
// Per CLOUD_AND_SYNC_SPEC.md, billing is strictly disabled and unmounted when
// PROFILE=selfhosted so self-hosted deployments make zero calls to *.qrybase.dev
// or external payment processors.
package billing

import "github.com/pixelhaven/qrybase/cloud/internal/api"

// Provider resolves commercial plan entitlements in PROFILE=saas.
type Provider interface {
	Enabled() bool
	PricingCatalog() api.PricingCatalog
	ResolveEntitlements(offlineRequested bool) (features []api.FeatureCode, maxOffline bool)
}

// DisabledProvider is used when PROFILE=selfhosted.
type DisabledProvider struct{}

// Enabled always returns false for self-hosted deployments.
func (DisabledProvider) Enabled() bool { return false }

// ResolveEntitlements unlocks all 12 canonical features and allows 366-day air-gapped offline leases in PROFILE=selfhosted.
func (DisabledProvider) ResolveEntitlements(offlineRequested bool) ([]api.FeatureCode, bool) {
	return AllFeatureCodes(), offlineRequested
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
// Fails CLOSED to the Free tier until an external billing subscription record grants a paid plan.
type SaasCatalogProvider struct{}

// Enabled returns true for PROFILE=saas.
func (SaasCatalogProvider) Enabled() bool { return true }

// ResolveEntitlements fails closed to the Free tier (empty paid feature set, 14-day online lease cap)
// until a verified paid subscription is attached to the account.
func (SaasCatalogProvider) ResolveEntitlements(_ bool) ([]api.FeatureCode, bool) {
	return []api.FeatureCode{}, false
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
				Id:   "pro",
				Name: "QryBase Pro",
				Features: []api.FeatureCode{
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
				},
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
