package passkey

import (
	"context"
	"crypto"
	"crypto/ecdh"
	"crypto/ecdsa"
	"crypto/ed25519"
	"crypto/elliptic"
	"crypto/rsa"
	"crypto/sha256"
	"crypto/subtle"
	"crypto/x509"
	"encoding/base64"
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"math/big"
	"net/url"
	"slices"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	qbcrypto "github.com/pixelhaven/qrybase/cloud/internal/crypto"
)

// COSE algorithm identifiers supported for WebAuthn passkeys.
const (
	COSEAlgES256 = -7
	COSEAlgEdDSA = -8
	COSEAlgRS256 = -257
)

// Authenticator data flags per WebAuthn Level 2 §6.1.
const (
	flagUP byte = 0x01 // User Present
	flagUV byte = 0x04 // User Verified
	flagAT byte = 0x40 // Attested Credential Data included
)

// Sentinel errors returned by WebAuthn passkey operations.
var (
	ErrInvalidChallenge  = errors.New("passkey challenge is invalid, expired, or already used")
	ErrInvalidResponse   = errors.New("passkey response failed cryptographic verification")
	ErrCredentialExists  = errors.New("this passkey is already registered")
	ErrNotFound          = errors.New("passkey not found")
	ErrSignCountRollback = errors.New("passkey signature counter rollback detected")
)

// Config configures the WebAuthn Relying Party identity and allowed browser origins.
type Config struct {
	RPID           string
	RPName         string
	AllowedOrigins []string
}

// PasskeySummary is the public metadata returned to the Account Portal Security view.
type PasskeySummary struct {
	ID           uuid.UUID  `json:"id"`
	CredentialID string     `json:"credential_id"`
	Name         string     `json:"name"`
	Algorithm    int        `json:"algorithm"`
	Transports   []string   `json:"transports"`
	LastUsedAt   *time.Time `json:"last_used_at,omitempty"`
	CreatedAt    time.Time  `json:"created_at"`
}

// OAuthContext binds an unauthenticated passkey login challenge to the active OAuth 2.0 PKCE request.
type OAuthContext struct {
	ClientID      string `json:"client_id"`
	RedirectURI   string `json:"redirect_uri"`
	Scope         string `json:"scope"`
	State         string `json:"state"`
	CodeChallenge string `json:"code_challenge"`
}

// BeginRegistrationResponse contains the challenge token and WebAuthn creation options.
type BeginRegistrationResponse struct {
	ChallengeID string         `json:"challenge_id"`
	PublicKey   map[string]any `json:"publicKey"`
}

// FinishRegistrationRequest is posted by the browser after navigator.credentials.create().
type FinishRegistrationRequest struct {
	ChallengeID string `json:"challenge_id"`
	Name        string `json:"name"`
	ID          string `json:"id"`
	RawID       string `json:"rawId"`
	Response    struct {
		ClientDataJSON    string   `json:"clientDataJSON"`
		AttestationObject string   `json:"attestationObject"`
		Transports        []string `json:"transports"`
	} `json:"response"`
}

// BeginAuthenticationResponse contains the challenge token and WebAuthn request options.
type BeginAuthenticationResponse struct {
	ChallengeID string         `json:"challenge_id"`
	PublicKey   map[string]any `json:"publicKey"`
}

// FinishAuthenticationRequest is posted by the browser after navigator.credentials.get().
type FinishAuthenticationRequest struct {
	ChallengeID string `json:"challenge_id"`
	ID          string `json:"id"`
	RawID       string `json:"rawId"`
	Response    struct {
		ClientDataJSON    string `json:"clientDataJSON"`
		AuthenticatorData string `json:"authenticatorData"`
		Signature         string `json:"signature"`
		UserHandle        string `json:"userHandle"`
	} `json:"response"`
}

// AssertionResult describes a verified passkey sign-in assertion.
type AssertionResult struct {
	AccountID    uuid.UUID
	PasskeyID    uuid.UUID
	UserVerified bool
	OAuth        OAuthContext
}

// Service manages WebAuthn passkey registration, verification, and credential lifecycle.
type Service struct {
	pool           *pgxpool.Pool
	rpID           string
	rpName         string
	allowedOrigins []string
}

// New constructs a WebAuthn passkey Service.
func New(pool *pgxpool.Pool, cfg Config) *Service {
	rpID := strings.ToLower(strings.TrimSpace(cfg.RPID))
	if rpID == "" {
		rpID = "localhost"
	}
	rpName := strings.TrimSpace(cfg.RPName)
	if rpName == "" {
		rpName = "QryBase"
	}
	origins := make([]string, 0, len(cfg.AllowedOrigins))
	for _, o := range cfg.AllowedOrigins {
		if norm := normalizeOrigin(o); norm != "" && !slices.Contains(origins, norm) {
			origins = append(origins, norm)
		}
	}
	return &Service{
		pool:           pool,
		rpID:           rpID,
		rpName:         rpName,
		allowedOrigins: origins,
	}
}

// RPID returns the active Relying Party ID.
func (s *Service) RPID() string { return s.rpID }

// List returns all registered passkeys for accountID.
func (s *Service) List(ctx context.Context, accountID uuid.UUID) ([]PasskeySummary, error) {
	if s == nil || s.pool == nil {
		return []PasskeySummary{}, nil
	}
	rows, err := s.pool.Query(ctx, `
		SELECT id, credential_id, name, algorithm, transports, last_used_at, created_at
		FROM account_passkeys
		WHERE account_id = $1
		ORDER BY created_at DESC
	`, accountID)
	if err != nil {
		if strings.Contains(err.Error(), "account_passkeys") && strings.Contains(err.Error(), "does not exist") {
			return []PasskeySummary{}, nil
		}
		return nil, err
	}
	defer rows.Close()
	out := make([]PasskeySummary, 0)
	for rows.Next() {
		var (
			item   PasskeySummary
			credID []byte
		)
		if err := rows.Scan(&item.ID, &credID, &item.Name, &item.Algorithm, &item.Transports, &item.LastUsedAt, &item.CreatedAt); err != nil {
			return nil, err
		}
		item.CredentialID = base64.RawURLEncoding.EncodeToString(credID)
		if item.Transports == nil {
			item.Transports = []string{}
		}
		out = append(out, item)
	}
	return out, rows.Err()
}

// Delete removes a registered passkey owned by accountID.
func (s *Service) Delete(ctx context.Context, accountID, passkeyID uuid.UUID) error {
	tag, err := s.pool.Exec(ctx, `
		DELETE FROM account_passkeys WHERE id = $1 AND account_id = $2
	`, passkeyID, accountID)
	if err != nil {
		return err
	}
	if tag.RowsAffected() == 0 {
		return ErrNotFound
	}
	return nil
}

// BeginRegistration creates a single-use WebAuthn registration challenge for an authenticated account.
func (s *Service) BeginRegistration(ctx context.Context, accountID uuid.UUID, email, displayName string) (BeginRegistrationResponse, error) {
	challengeToken, err := qbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		return BeginRegistrationResponse{}, err
	}
	challengeB64, err := qbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		return BeginRegistrationResponse{}, err
	}
	_, _ = s.pool.Exec(ctx, `DELETE FROM webauthn_challenges WHERE expires_at < NOW() - INTERVAL '1 hour'`)
	if _, err := s.pool.Exec(ctx, `
		INSERT INTO webauthn_challenges (challenge_hash, challenge_b64, purpose, account_id, expires_at)
		VALUES ($1, $2, 'register', $3, $4)
	`, qbcrypto.SHA256Hex([]byte(challengeToken)), challengeB64, accountID, time.Now().UTC().Add(5*time.Minute)); err != nil {
		return BeginRegistrationResponse{}, fmt.Errorf("store webauthn challenge: %w", err)
	}

	existing, _ := s.List(ctx, accountID)
	exclude := make([]map[string]any, 0, len(existing))
	for _, pk := range existing {
		entry := map[string]any{
			"type": "public-key",
			"id":   pk.CredentialID,
		}
		if len(pk.Transports) > 0 {
			entry["transports"] = pk.Transports
		}
		exclude = append(exclude, entry)
	}
	name := strings.TrimSpace(displayName)
	if name == "" {
		name = email
	}
	return BeginRegistrationResponse{
		ChallengeID: challengeToken,
		PublicKey: map[string]any{
			"challenge": challengeB64,
			"rp": map[string]any{
				"id":   s.rpID,
				"name": s.rpName,
			},
			"user": map[string]any{
				"id":          base64.RawURLEncoding.EncodeToString(accountID[:]),
				"name":        email,
				"displayName": name,
			},
			"pubKeyCredParams": []map[string]any{
				{"type": "public-key", "alg": COSEAlgES256},
				{"type": "public-key", "alg": COSEAlgEdDSA},
				{"type": "public-key", "alg": COSEAlgRS256},
			},
			"timeout": 60000,
			"authenticatorSelection": map[string]any{
				"residentKey":        "preferred",
				"requireResidentKey": false,
				"userVerification":   "preferred",
			},
			"attestation":        "none",
			"excludeCredentials": exclude,
		},
	}, nil
}

// FinishRegistration verifies a WebAuthn attestation response and stores the passkey public key.
func (s *Service) FinishRegistration(ctx context.Context, accountID uuid.UUID, req FinishRegistrationRequest) (PasskeySummary, error) {
	if strings.TrimSpace(req.ChallengeID) == "" {
		return PasskeySummary{}, ErrInvalidChallenge
	}
	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return PasskeySummary{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var (
		chalID       uuid.UUID
		challengeB64 string
		chalAccID    *uuid.UUID
		expiresAt    time.Time
		consumedAt   *time.Time
	)
	err = tx.QueryRow(ctx, `
		SELECT id, challenge_b64, account_id, expires_at, consumed_at
		FROM webauthn_challenges
		WHERE challenge_hash = $1 AND purpose = 'register'
		FOR UPDATE
	`, qbcrypto.SHA256Hex([]byte(req.ChallengeID))).Scan(&chalID, &challengeB64, &chalAccID, &expiresAt, &consumedAt)
	if errors.Is(err, pgx.ErrNoRows) || (err == nil && (consumedAt != nil || time.Now().UTC().After(expiresAt) || chalAccID == nil || *chalAccID != accountID)) {
		return PasskeySummary{}, ErrInvalidChallenge
	}
	if err != nil {
		return PasskeySummary{}, err
	}
	if _, err := tx.Exec(ctx, `UPDATE webauthn_challenges SET consumed_at = NOW() WHERE id = $1`, chalID); err != nil {
		return PasskeySummary{}, err
	}

	parsed, err := VerifyRegistrationResponse(
		s.rpID, s.allowedOrigins, challengeB64,
		req.Response.ClientDataJSON, req.Response.AttestationObject,
	)
	if err != nil {
		return PasskeySummary{}, err
	}

	name := strings.TrimSpace(req.Name)
	if name == "" {
		name = "Passkey"
	}
	if len(name) > 80 {
		name = name[:80]
	}
	transports := sanitizeTransports(req.Response.Transports)

	var out PasskeySummary
	err = tx.QueryRow(ctx, `
		INSERT INTO account_passkeys (account_id, credential_id, public_key_spki, algorithm, sign_count, name, transports)
		VALUES ($1, $2, $3, $4, $5, $6, $7)
		RETURNING id, name, algorithm, transports, created_at
	`, accountID, parsed.CredentialID, parsed.PublicKeySPKI, parsed.Algorithm, parsed.SignCount, name, transports).Scan(
		&out.ID, &out.Name, &out.Algorithm, &out.Transports, &out.CreatedAt,
	)
	if err != nil {
		if strings.Contains(err.Error(), "duplicate key") || strings.Contains(err.Error(), "23505") {
			return PasskeySummary{}, ErrCredentialExists
		}
		return PasskeySummary{}, fmt.Errorf("store passkey: %w", err)
	}
	out.CredentialID = base64.RawURLEncoding.EncodeToString(parsed.CredentialID)

	if err := tx.Commit(ctx); err != nil {
		return PasskeySummary{}, err
	}
	return out, nil
}

// BeginAuthentication starts a WebAuthn passkey assertion bound to an OAuth PKCE flow.
func (s *Service) BeginAuthentication(ctx context.Context, oauthCtx OAuthContext, optionalAccountID *uuid.UUID) (BeginAuthenticationResponse, error) {
	challengeToken, err := qbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		return BeginAuthenticationResponse{}, err
	}
	challengeB64, err := qbcrypto.RandomTokenBase64URL(32)
	if err != nil {
		return BeginAuthenticationResponse{}, err
	}
	oauthJSON, err := json.Marshal(oauthCtx)
	if err != nil {
		return BeginAuthenticationResponse{}, err
	}

	_, _ = s.pool.Exec(ctx, `DELETE FROM webauthn_challenges WHERE expires_at < NOW() - INTERVAL '1 hour'`)
	if _, err := s.pool.Exec(ctx, `
		INSERT INTO webauthn_challenges (challenge_hash, challenge_b64, purpose, account_id, oauth_params, expires_at)
		VALUES ($1, $2, 'authenticate', $3, $4, $5)
	`, qbcrypto.SHA256Hex([]byte(challengeToken)), challengeB64, optionalAccountID, oauthJSON, time.Now().UTC().Add(5*time.Minute)); err != nil {
		return BeginAuthenticationResponse{}, fmt.Errorf("store webauthn auth challenge: %w", err)
	}

	allow := make([]map[string]any, 0)
	if optionalAccountID != nil {
		list, _ := s.List(ctx, *optionalAccountID)
		for _, pk := range list {
			entry := map[string]any{
				"type": "public-key",
				"id":   pk.CredentialID,
			}
			if len(pk.Transports) > 0 {
				entry["transports"] = pk.Transports
			}
			allow = append(allow, entry)
		}
	}

	opts := map[string]any{
		"challenge":        challengeB64,
		"rpId":             s.rpID,
		"timeout":          60000,
		"userVerification": "preferred",
	}
	if len(allow) > 0 {
		opts["allowCredentials"] = allow
	}
	return BeginAuthenticationResponse{
		ChallengeID: challengeToken,
		PublicKey:   opts,
	}, nil
}

// FinishAuthentication verifies a WebAuthn assertion and resolves the owning account and OAuth context.
func (s *Service) FinishAuthentication(ctx context.Context, req FinishAuthenticationRequest) (AssertionResult, error) {
	if strings.TrimSpace(req.ChallengeID) == "" {
		return AssertionResult{}, ErrInvalidChallenge
	}
	credIDBytes, err := decodeBase64Flexible(firstNonEmpty(req.RawID, req.ID))
	if err != nil || len(credIDBytes) == 0 {
		return AssertionResult{}, ErrInvalidResponse
	}

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return AssertionResult{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var (
		chalID       uuid.UUID
		challengeB64 string
		oauthRaw     []byte
		expiresAt    time.Time
		consumedAt   *time.Time
	)
	err = tx.QueryRow(ctx, `
		SELECT id, challenge_b64, oauth_params, expires_at, consumed_at
		FROM webauthn_challenges
		WHERE challenge_hash = $1 AND purpose = 'authenticate'
		FOR UPDATE
	`, qbcrypto.SHA256Hex([]byte(req.ChallengeID))).Scan(&chalID, &challengeB64, &oauthRaw, &expiresAt, &consumedAt)
	if errors.Is(err, pgx.ErrNoRows) || (err == nil && (consumedAt != nil || time.Now().UTC().After(expiresAt))) {
		return AssertionResult{}, ErrInvalidChallenge
	}
	if err != nil {
		return AssertionResult{}, err
	}
	if _, err := tx.Exec(ctx, `UPDATE webauthn_challenges SET consumed_at = NOW() WHERE id = $1`, chalID); err != nil {
		return AssertionResult{}, err
	}

	var oauthCtx OAuthContext
	if err := json.Unmarshal(oauthRaw, &oauthCtx); err != nil {
		return AssertionResult{}, ErrInvalidChallenge
	}

	var (
		passkeyID     uuid.UUID
		accountID     uuid.UUID
		publicKeySPKI []byte
		algorithm     int
		storedCount   int64
	)
	err = tx.QueryRow(ctx, `
		SELECT id, account_id, public_key_spki, algorithm, sign_count
		FROM account_passkeys
		WHERE credential_id = $1
		FOR UPDATE
	`, credIDBytes).Scan(&passkeyID, &accountID, &publicKeySPKI, &algorithm, &storedCount)
	if errors.Is(err, pgx.ErrNoRows) {
		return AssertionResult{}, ErrNotFound
	}
	if err != nil {
		return AssertionResult{}, err
	}

	newCount, userVerified, err := VerifyAssertionResponse(
		s.rpID, s.allowedOrigins, challengeB64,
		publicKeySPKI, algorithm,
		req.Response.ClientDataJSON, req.Response.AuthenticatorData, req.Response.Signature,
	)
	if err != nil {
		return AssertionResult{}, err
	}
	if storedCount > 0 && newCount > 0 && int64(newCount) <= storedCount {
		return AssertionResult{}, ErrSignCountRollback
	}
	nextCount := storedCount
	if int64(newCount) > nextCount {
		nextCount = int64(newCount)
	}
	if _, err := tx.Exec(ctx, `
		UPDATE account_passkeys SET sign_count = $2, last_used_at = NOW() WHERE id = $1
	`, passkeyID, nextCount); err != nil {
		return AssertionResult{}, err
	}
	if err := tx.Commit(ctx); err != nil {
		return AssertionResult{}, err
	}

	return AssertionResult{
		AccountID:    accountID,
		PasskeyID:    passkeyID,
		UserVerified: userVerified,
		OAuth:        oauthCtx,
	}, nil
}

// ParsedAttestation holds the extracted credential identity and normalized SPKI public key.
type ParsedAttestation struct {
	CredentialID  []byte
	PublicKeySPKI []byte
	Algorithm     int
	SignCount     uint32
	UserVerified  bool
}

// VerifyRegistrationResponse validates clientDataJSON + CBOR attestationObject and extracts the credential public key.
func VerifyRegistrationResponse(rpID string, allowedOrigins []string, expectedChallenge, clientDataB64, attestationObjB64 string) (ParsedAttestation, error) {
	if _, err := verifyClientData("webauthn.create", expectedChallenge, allowedOrigins, clientDataB64); err != nil {
		return ParsedAttestation{}, err
	}
	attBytes, err := decodeBase64Flexible(attestationObjB64)
	if err != nil || len(attBytes) == 0 {
		return ParsedAttestation{}, fmt.Errorf("%w: invalid attestationObject", ErrInvalidResponse)
	}
	decoded, _, err := decodeCBOR(attBytes)
	if err != nil {
		return ParsedAttestation{}, fmt.Errorf("%w: malformed attestation CBOR", ErrInvalidResponse)
	}
	attMap, ok := decoded.(map[any]any)
	if !ok {
		return ParsedAttestation{}, fmt.Errorf("%w: attestationObject must be CBOR map", ErrInvalidResponse)
	}
	authData, ok := attMap["authData"].([]byte)
	if !ok || len(authData) < 55 {
		return ParsedAttestation{}, fmt.Errorf("%w: missing or truncated authData", ErrInvalidResponse)
	}

	expectedRPHash := sha256.Sum256([]byte(strings.ToLower(strings.TrimSpace(rpID))))
	if subtle.ConstantTimeCompare(authData[:32], expectedRPHash[:]) != 1 {
		return ParsedAttestation{}, fmt.Errorf("%w: rpIdHash mismatch", ErrInvalidResponse)
	}
	flags := authData[32]
	if flags&flagUP == 0 {
		return ParsedAttestation{}, fmt.Errorf("%w: user presence flag not set", ErrInvalidResponse)
	}
	if flags&flagAT == 0 {
		return ParsedAttestation{}, fmt.Errorf("%w: attested credential data flag not set", ErrInvalidResponse)
	}
	signCount := binary.BigEndian.Uint32(authData[33:37])
	credIDLen := int(binary.BigEndian.Uint16(authData[53:55]))
	if credIDLen == 0 || credIDLen > 1024 || 55+credIDLen >= len(authData) {
		return ParsedAttestation{}, fmt.Errorf("%w: invalid credentialId length", ErrInvalidResponse)
	}
	credID := make([]byte, credIDLen)
	copy(credID, authData[55:55+credIDLen])

	coseVal, _, err := decodeCBOR(authData[55+credIDLen:])
	if err != nil {
		return ParsedAttestation{}, fmt.Errorf("%w: invalid COSE public key CBOR", ErrInvalidResponse)
	}
	coseMap, ok := coseVal.(map[any]any)
	if !ok {
		return ParsedAttestation{}, fmt.Errorf("%w: COSE key must be CBOR map", ErrInvalidResponse)
	}
	spki, alg, err := parseCOSEPublicKey(coseMap)
	if err != nil {
		return ParsedAttestation{}, fmt.Errorf("%w: %v", ErrInvalidResponse, err)
	}

	return ParsedAttestation{
		CredentialID:  credID,
		PublicKeySPKI: spki,
		Algorithm:     alg,
		SignCount:     signCount,
		UserVerified:  flags&flagUV != 0,
	}, nil
}

// VerifyAssertionResponse verifies clientDataJSON, authenticatorData, and the WebAuthn signature.
func VerifyAssertionResponse(
	rpID string,
	allowedOrigins []string,
	expectedChallenge string,
	publicKeySPKI []byte,
	algorithm int,
	clientDataB64, authDataB64, signatureB64 string,
) (uint32, bool, error) {
	clientDataBytes, err := verifyClientData("webauthn.get", expectedChallenge, allowedOrigins, clientDataB64)
	if err != nil {
		return 0, false, err
	}
	authData, err := decodeBase64Flexible(authDataB64)
	if err != nil || len(authData) < 37 {
		return 0, false, fmt.Errorf("%w: invalid authenticatorData", ErrInvalidResponse)
	}
	sig, err := decodeBase64Flexible(signatureB64)
	if err != nil || len(sig) == 0 {
		return 0, false, fmt.Errorf("%w: invalid signature", ErrInvalidResponse)
	}

	expectedRPHash := sha256.Sum256([]byte(strings.ToLower(strings.TrimSpace(rpID))))
	if subtle.ConstantTimeCompare(authData[:32], expectedRPHash[:]) != 1 {
		return 0, false, fmt.Errorf("%w: rpIdHash mismatch", ErrInvalidResponse)
	}
	flags := authData[32]
	if flags&flagUP == 0 {
		return 0, false, fmt.Errorf("%w: user presence flag not set", ErrInvalidResponse)
	}
	signCount := binary.BigEndian.Uint32(authData[33:37])

	clientDataHash := sha256.Sum256(clientDataBytes)
	signedPayload := make([]byte, len(authData)+len(clientDataHash))
	copy(signedPayload, authData)
	copy(signedPayload[len(authData):], clientDataHash[:])

	pubAny, err := x509.ParsePKIXPublicKey(publicKeySPKI)
	if err != nil {
		return 0, false, fmt.Errorf("%w: parse stored public key", ErrInvalidResponse)
	}

	switch algorithm {
	case COSEAlgES256:
		ecPub, ok := pubAny.(*ecdsa.PublicKey)
		if !ok {
			return 0, false, ErrInvalidResponse
		}
		digest := sha256.Sum256(signedPayload)
		if !ecdsa.VerifyASN1(ecPub, digest[:], sig) {
			return 0, false, fmt.Errorf("%w: ES256 signature verification failed", ErrInvalidResponse)
		}
	case COSEAlgEdDSA:
		edPub, ok := pubAny.(ed25519.PublicKey)
		if !ok {
			return 0, false, ErrInvalidResponse
		}
		if !ed25519.Verify(edPub, signedPayload, sig) {
			return 0, false, fmt.Errorf("%w: EdDSA signature verification failed", ErrInvalidResponse)
		}
	case COSEAlgRS256:
		rsaPub, ok := pubAny.(*rsa.PublicKey)
		if !ok {
			return 0, false, ErrInvalidResponse
		}
		digest := sha256.Sum256(signedPayload)
		if err := rsa.VerifyPKCS1v15(rsaPub, crypto.SHA256, digest[:], sig); err != nil {
			return 0, false, fmt.Errorf("%w: RS256 signature verification failed", ErrInvalidResponse)
		}
	default:
		return 0, false, fmt.Errorf("%w: unsupported algorithm %d", ErrInvalidResponse, algorithm)
	}

	return signCount, flags&flagUV != 0, nil
}

func verifyClientData(expectedType, expectedChallenge string, allowedOrigins []string, clientDataB64 string) ([]byte, error) {
	raw, err := decodeBase64Flexible(clientDataB64)
	if err != nil || len(raw) == 0 {
		return nil, fmt.Errorf("%w: invalid clientDataJSON", ErrInvalidResponse)
	}
	var cd struct {
		Type        string `json:"type"`
		Challenge   string `json:"challenge"`
		Origin      string `json:"origin"`
		CrossOrigin bool   `json:"crossOrigin"`
	}
	if err := json.Unmarshal(raw, &cd); err != nil {
		return nil, fmt.Errorf("%w: malformed clientDataJSON", ErrInvalidResponse)
	}
	if cd.Type != expectedType {
		return nil, fmt.Errorf("%w: unexpected clientData type %q", ErrInvalidResponse, cd.Type)
	}
	if subtle.ConstantTimeCompare([]byte(cd.Challenge), []byte(expectedChallenge)) != 1 {
		return nil, fmt.Errorf("%w: challenge mismatch", ErrInvalidResponse)
	}
	normOrigin := normalizeOrigin(cd.Origin)
	if normOrigin == "" || !slices.Contains(allowedOrigins, normOrigin) {
		return nil, fmt.Errorf("%w: disallowed origin %q", ErrInvalidResponse, cd.Origin)
	}
	return raw, nil
}

func parseCOSEPublicKey(m map[any]any) ([]byte, int, error) {
	kty, ok := asInt64(m[int64(1)])
	if !ok {
		return nil, 0, errors.New("missing COSE kty")
	}
	alg, ok := asInt64(m[int64(3)])
	if !ok {
		return nil, 0, errors.New("missing COSE alg")
	}

	switch {
	case kty == 2 && alg == COSEAlgES256:
		crv, ok := asInt64(m[int64(-1)])
		if !ok || crv != 1 {
			return nil, 0, errors.New("unsupported EC2 curve")
		}
		xBytes, ok1 := m[int64(-2)].([]byte)
		yBytes, ok2 := m[int64(-3)].([]byte)
		if !ok1 || !ok2 || len(xBytes) != 32 || len(yBytes) != 32 {
			return nil, 0, errors.New("invalid P-256 coordinate length")
		}
		uncompressed := make([]byte, 65)
		uncompressed[0] = 0x04
		copy(uncompressed[1:33], xBytes)
		copy(uncompressed[33:65], yBytes)
		if _, err := ecdh.P256().NewPublicKey(uncompressed); err != nil {
			return nil, 0, errors.New("P-256 public key not on curve")
		}
		pub := &ecdsa.PublicKey{
			Curve: elliptic.P256(),
			X:     new(big.Int).SetBytes(xBytes),
			Y:     new(big.Int).SetBytes(yBytes),
		}
		spki, err := x509.MarshalPKIXPublicKey(pub)
		return spki, COSEAlgES256, err

	case kty == 1 && alg == COSEAlgEdDSA:
		crv, ok := asInt64(m[int64(-1)])
		if !ok || crv != 6 {
			return nil, 0, errors.New("unsupported OKP curve")
		}
		xBytes, ok := m[int64(-2)].([]byte)
		if !ok || len(xBytes) != ed25519.PublicKeySize {
			return nil, 0, errors.New("invalid Ed25519 public key length")
		}
		spki, err := x509.MarshalPKIXPublicKey(ed25519.PublicKey(xBytes))
		return spki, COSEAlgEdDSA, err

	case kty == 3 && alg == COSEAlgRS256:
		nBytes, ok1 := m[int64(-1)].([]byte)
		eBytes, ok2 := m[int64(-2)].([]byte)
		if !ok1 || !ok2 || len(nBytes) < 256 || len(eBytes) == 0 || len(eBytes) > 8 {
			return nil, 0, errors.New("invalid RSA public key parameters")
		}
		eVal := new(big.Int).SetBytes(eBytes)
		if !eVal.IsInt64() || eVal.Int64() < 3 || eVal.Int64()%2 == 0 {
			return nil, 0, errors.New("invalid RSA public exponent")
		}
		pub := &rsa.PublicKey{
			N: new(big.Int).SetBytes(nBytes),
			E: int(eVal.Int64()),
		}
		spki, err := x509.MarshalPKIXPublicKey(pub)
		return spki, COSEAlgRS256, err

	default:
		return nil, 0, fmt.Errorf("unsupported COSE key type=%d alg=%d", kty, alg)
	}
}

func asInt64(v any) (int64, bool) {
	switch t := v.(type) {
	case int64:
		return t, true
	case int:
		return int64(t), true
	default:
		return 0, false
	}
}

func decodeBase64Flexible(s string) ([]byte, error) {
	trimmed := strings.TrimSpace(s)
	if trimmed == "" {
		return nil, errors.New("empty base64")
	}
	if b, err := base64.RawURLEncoding.DecodeString(trimmed); err == nil {
		return b, nil
	}
	if b, err := base64.URLEncoding.DecodeString(trimmed); err == nil {
		return b, nil
	}
	if b, err := base64.RawStdEncoding.DecodeString(trimmed); err == nil {
		return b, nil
	}
	return base64.StdEncoding.DecodeString(trimmed)
}

func normalizeOrigin(raw string) string {
	trimmed := strings.TrimRight(strings.TrimSpace(raw), "/")
	if trimmed == "" {
		return ""
	}
	u, err := url.Parse(trimmed)
	if err != nil || u.Scheme == "" || u.Host == "" {
		return ""
	}
	return strings.ToLower(u.Scheme) + "://" + strings.ToLower(u.Host)
}

func sanitizeTransports(in []string) []string {
	allowed := map[string]struct{}{
		"usb": {}, "nfc": {}, "ble": {}, "smart-card": {}, "hybrid": {}, "internal": {},
	}
	var out []string
	for _, t := range in {
		low := strings.ToLower(strings.TrimSpace(t))
		if _, ok := allowed[low]; ok && !slices.Contains(out, low) {
			out = append(out, low)
		}
	}
	if out == nil {
		return []string{}
	}
	return out
}

func firstNonEmpty(a, b string) string {
	if strings.TrimSpace(a) != "" {
		return a
	}
	return b
}
