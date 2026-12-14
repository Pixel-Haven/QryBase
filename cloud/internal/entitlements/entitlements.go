// Package entitlements issues Ed25519-signed qrybase-entitlement+jwt tokens
// and publishes the server's RFC 7517 Ed25519 JWKS.
package entitlements

import (
	"context"
	"crypto/ed25519"
	"errors"
	"fmt"
	"net/netip"
	"time"

	"github.com/google/uuid"

	"github.com/pixelhaven/qrybase/cloud/internal/api"
	"github.com/pixelhaven/qrybase/cloud/internal/audit"
	"github.com/pixelhaven/qrybase/cloud/internal/billing"
	"github.com/pixelhaven/qrybase/cloud/internal/config"
	qbcrypto "github.com/pixelhaven/qrybase/cloud/internal/crypto"
	"github.com/pixelhaven/qrybase/cloud/internal/devices"
)

const (
	// EntitlementJWTType is the exact JWS typ header verified by QryBase native clients.
	EntitlementJWTType = "qrybase-entitlement+jwt"

	// MaxOnlineLease caps online entitlement JWT validity at 14 days.
	MaxOnlineLease = 14 * 24 * time.Hour

	// MaxOfflineLease caps offline entitlement JWT validity at 366 days.
	MaxOfflineLease = 366 * 24 * time.Hour
)

// Claims is the signed payload inside a qrybase-entitlement+jwt token.
type Claims struct {
	Iss      string            `json:"iss"`
	Aud      string            `json:"aud"`
	Sub      string            `json:"sub"`
	Did      string            `json:"did"`
	Mid      string            `json:"mid"`
	Profile  string            `json:"profile"`
	Iat      int64             `json:"iat"`
	Exp      int64             `json:"exp"`
	Features []api.FeatureCode `json:"features"`
}

// Service signs entitlements and serves the Ed25519 JWKS.
type Service struct {
	cfg     config.Config
	devices *devices.Service
	billing billing.Provider
	audit   *audit.Logger
	pub     ed25519.PublicKey
}

// New constructs an entitlements Service.
func New(cfg config.Config, devSvc *devices.Service, billingProv billing.Provider, auditLog *audit.Logger) (*Service, error) {
	if len(cfg.SigningPrivateKey) != ed25519.PrivateKeySize {
		return nil, errors.New("invalid Ed25519 signing private key length")
	}
	pub, ok := cfg.SigningPrivateKey.Public().(ed25519.PublicKey)
	if !ok || len(pub) != ed25519.PublicKeySize {
		return nil, errors.New("invalid Ed25519 signing private key")
	}
	if billingProv == nil {
		if cfg.BillingEnabled() {
			billingProv = billing.SaasCatalogProvider{}
		} else {
			billingProv = billing.DisabledProvider{}
		}
	}
	return &Service{
		cfg:     cfg,
		devices: devSvc,
		billing: billingProv,
		audit:   auditLog,
		pub:     pub,
	}, nil
}

// JWKS returns the server's RFC 7517 Ed25519 public JWKS with RFC 7638 thumbprint kid.
func (s *Service) JWKS() api.JwkSet {
	jwk := qbcrypto.PublicJWK(s.pub)
	return api.JwkSet{
		Keys: []api.Ed25519Jwk{
			{
				Kty: api.OKP,
				Crv: api.Ed25519,
				Use: api.Sig,
				Alg: api.EdDSA,
				Kid: jwk.Kid,
				X:   jwk.X,
			},
		},
	}
}

// IssueForDevice mints a signed qrybase-entitlement+jwt bound to the caller's device machine ID.
func (s *Service) IssueForDevice(
	ctx context.Context,
	accountID, deviceID uuid.UUID,
	offlineRequested bool,
	ip *netip.Addr,
) (api.EntitlementResponse, error) {
	dev, err := s.devices.GetActive(ctx, accountID, deviceID)
	if err != nil {
		return api.EntitlementResponse{}, err
	}

	features, allowOffline, err := s.billing.ResolveAccountEntitlements(ctx, accountID, offlineRequested)
	if err != nil {
		return api.EntitlementResponse{}, fmt.Errorf("resolve account entitlements: %w", err)
	}
	now := time.Now().UTC()
	lease := MaxOnlineLease
	if allowOffline {
		lease = MaxOfflineLease
	}
	exp := now.Add(lease)

	claims := Claims{
		Iss:      s.cfg.PublicAPIOrigin,
		Aud:      "qrybase-app",
		Sub:      accountID.String(),
		Did:      dev.DeviceId.String(),
		Mid:      dev.MachineIdHash,
		Profile:  string(s.cfg.Profile),
		Iat:      now.Unix(),
		Exp:      exp.Unix(),
		Features: features,
	}

	token, kid, err := qbcrypto.SignEdDSA(s.cfg.SigningPrivateKey, EntitlementJWTType, claims)
	if err != nil {
		return api.EntitlementResponse{}, fmt.Errorf("sign entitlement jwt: %w", err)
	}

	if s.audit != nil {
		_ = s.audit.Record(ctx, audit.Event{
			ActorAccountID: &accountID,
			ActorDeviceID:  &deviceID,
			Action:         "entitlement.issued",
			TargetType:     "device",
			TargetID:       deviceID.String(),
			Metadata: map[string]any{
				"profile":       s.cfg.Profile,
				"offline":       allowOffline,
				"feature_count": len(features),
			},
			IP: ip,
		})
	}

	return api.EntitlementResponse{
		Token:     token,
		Kid:       kid,
		IssuedAt:  now,
		ExpiresAt: exp,
		Features:  features,
	}, nil
}
