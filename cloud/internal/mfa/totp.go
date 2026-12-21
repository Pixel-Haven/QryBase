// Package mfa implements RFC 6238 TOTP authenticator app MFA and single-use recovery codes
// with AES-256-GCM at-rest secret encryption derived via HKDF-SHA256.
package mfa

import (
	"context"
	"crypto/aes"
	"crypto/cipher"
	"crypto/hkdf"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha1" //nolint:gosec // RFC 6238 TOTP standard mandates HMAC-SHA1 for universal authenticator compatibility
	"crypto/sha256"
	"crypto/subtle"
	"encoding/base32"
	"encoding/binary"
	"errors"
	"fmt"
	"math/big"
	"net/url"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	qbcrypto "github.com/pixelhaven/qrybase/cloud/internal/crypto"
)

const (
	totpPeriodSeconds = 30
	totpDigits        = 6
	totpSecretBytes   = 20
	recoveryCodeCount = 10
	recoveryAlphabet  = "23456789ABCDEFGHJKLMNPQRSTUVWXYZ"
)

// Sentinel errors returned by MFA operations.
var (
	ErrInvalidCode   = errors.New("invalid or expired authentication code")
	ErrNotEnrolled   = errors.New("TOTP MFA is not enabled on this account")
	ErrPendingAbsent = errors.New("no pending TOTP setup found; start setup again")
)

// Status describes an account's current MFA posture.
type Status struct {
	Enabled                bool       `json:"enabled"`
	EnabledAt              *time.Time `json:"enabled_at,omitempty"`
	RecoveryCodesRemaining int        `json:"recovery_codes_remaining"`
}

// SetupChallenge is returned when starting TOTP enrollment before confirmation.
type SetupChallenge struct {
	Secret     string `json:"secret"`
	OTPAuthURI string `json:"otpauth_uri"`
	Issuer     string `json:"issuer"`
	Account    string `json:"account"`
}

// Service manages encrypted TOTP secrets and single-use recovery codes.
type Service struct {
	pool   *pgxpool.Pool
	issuer string
	encKey []byte
}

// New constructs an MFA Service deriving its AES-256-GCM key via HKDF-SHA256 from masterSeed.
func New(pool *pgxpool.Pool, issuer string, masterSeed []byte) (*Service, error) {
	if strings.TrimSpace(issuer) == "" {
		issuer = "QryBase"
	}
	if len(masterSeed) < 16 {
		return nil, errors.New("master seed must be at least 16 bytes")
	}
	key, err := hkdf.Key(sha256.New, masterSeed, []byte("qrybase-mfa-totp-salt-v1"), "qrybase-totp-secret-aes256gcm", 32)
	if err != nil {
		return nil, fmt.Errorf("derive mfa encryption key: %w", err)
	}
	return &Service{
		pool:   pool,
		issuer: issuer,
		encKey: key,
	}, nil
}

// GenerateSecret generates a 160-bit cryptographically random TOTP secret.
func GenerateSecret() ([]byte, string, error) {
	raw := make([]byte, totpSecretBytes)
	if _, err := rand.Read(raw); err != nil {
		return nil, "", fmt.Errorf("generate totp secret: %w", err)
	}
	b32 := base32.StdEncoding.WithPadding(base32.NoPadding).EncodeToString(raw)
	return raw, b32, nil
}

// BuildOTPAuthURI constructs a standard otpauth://totp/ URI for authenticator apps and QR codes.
func BuildOTPAuthURI(issuer, accountEmail, secretBase32 string) string {
	label := url.PathEscape(issuer) + ":" + url.PathEscape(accountEmail)
	q := url.Values{}
	q.Set("secret", secretBase32)
	q.Set("issuer", issuer)
	q.Set("algorithm", "SHA1")
	q.Set("digits", "6")
	q.Set("period", "30")
	return "otpauth://totp/" + label + "?" + q.Encode()
}

// GenerateTOTPCode computes the 6-digit RFC 6238 TOTP code for secret at time t.
func GenerateTOTPCode(secret []byte, t time.Time) string {
	step := uint64(t.UTC().Unix() / totpPeriodSeconds) // #nosec G115 -- Unix timestamp is positive
	return hotpCode(secret, step)
}

func hotpCode(secret []byte, counter uint64) string {
	var buf [8]byte
	binary.BigEndian.PutUint64(buf[:], counter)
	mac := hmac.New(sha1.New, secret) //nolint:gosec // RFC 4226 / RFC 6238 HMAC-SHA1
	_, _ = mac.Write(buf[:])
	sum := mac.Sum(nil)
	offset := sum[len(sum)-1] & 0x0f
	truncated := (uint32(sum[offset]&0x7f) << 24) |
		(uint32(sum[offset+1]) << 16) |
		(uint32(sum[offset+2]) << 8) |
		uint32(sum[offset+3])
	code := truncated % 1_000_000
	return fmt.Sprintf("%06d", code)
}

// VerifyTOTPCode verifies a 6-digit TOTP code across [-1, 0, +1] time steps and rejects replays <= lastUsedStep.
func VerifyTOTPCode(secret []byte, rawCode string, now time.Time, lastUsedStep int64) (int64, bool) {
	code := normalizeDigits(rawCode)
	if len(code) != totpDigits {
		return 0, false
	}
	curStep := now.UTC().Unix() / totpPeriodSeconds
	for delta := int64(-1); delta <= 1; delta++ {
		step := curStep + delta
		if step <= 0 || step <= lastUsedStep {
			continue
		}
		expected := hotpCode(secret, uint64(step)) // #nosec G115 -- checked > 0 above
		if subtle.ConstantTimeCompare([]byte(expected), []byte(code)) == 1 {
			return step, true
		}
	}
	return 0, false
}

// GenerateRecoveryCodes generates count human-friendly single-use recovery codes (XXXX-XXXX).
func GenerateRecoveryCodes(count int) ([]string, error) {
	if count <= 0 {
		count = recoveryCodeCount
	}
	maxIdx := big.NewInt(int64(len(recoveryAlphabet)))
	out := make([]string, 0, count)
	for range count {
		var chars [8]byte
		for i := range 8 {
			n, err := rand.Int(rand.Reader, maxIdx)
			if err != nil {
				return nil, fmt.Errorf("generate recovery code: %w", err)
			}
			chars[i] = recoveryAlphabet[n.Int64()]
		}
		out = append(out, string(chars[:4])+"-"+string(chars[4:]))
	}
	return out, nil
}

func (s *Service) encryptSecret(accountID uuid.UUID, plaintext []byte) ([]byte, error) {
	block, err := aes.NewCipher(s.encKey)
	if err != nil {
		return nil, err
	}
	gcm, err := cipher.NewGCM(block)
	if err != nil {
		return nil, err
	}
	nonce := make([]byte, gcm.NonceSize())
	if _, err := rand.Read(nonce); err != nil {
		return nil, err
	}
	return gcm.Seal(nonce, nonce, plaintext, []byte("totp:"+accountID.String())), nil
}

func (s *Service) decryptSecret(accountID uuid.UUID, ciphertext []byte) ([]byte, error) {
	block, err := aes.NewCipher(s.encKey)
	if err != nil {
		return nil, err
	}
	gcm, err := cipher.NewGCM(block)
	if err != nil {
		return nil, err
	}
	ns := gcm.NonceSize()
	if len(ciphertext) <= ns {
		return nil, errors.New("corrupted encrypted TOTP secret")
	}
	return gcm.Open(nil, ciphertext[:ns], ciphertext[ns:], []byte("totp:"+accountID.String()))
}

// GetStatus returns whether TOTP MFA is enabled and how many unused recovery codes remain.
func (s *Service) GetStatus(ctx context.Context, accountID uuid.UUID) (Status, error) {
	if s == nil || s.pool == nil {
		return Status{}, nil
	}
	var enabledAt *time.Time
	err := s.pool.QueryRow(ctx, `
		SELECT enabled_at FROM account_mfa_totp WHERE account_id = $1
	`, accountID).Scan(&enabledAt)
	if errors.Is(err, pgx.ErrNoRows) {
		return Status{Enabled: false}, nil
	}
	if err != nil {
		if strings.Contains(err.Error(), "account_mfa_totp") && strings.Contains(err.Error(), "does not exist") {
			return Status{Enabled: false}, nil
		}
		return Status{}, err
	}
	if enabledAt == nil {
		return Status{Enabled: false}, nil
	}
	var remaining int
	_ = s.pool.QueryRow(ctx, `
		SELECT COUNT(*) FROM account_mfa_recovery_codes
		WHERE account_id = $1 AND used_at IS NULL
	`, accountID).Scan(&remaining)
	return Status{
		Enabled:                true,
		EnabledAt:              enabledAt,
		RecoveryCodesRemaining: remaining,
	}, nil
}

// IsEnabled returns true when TOTP MFA is confirmed and active for accountID.
func (s *Service) IsEnabled(ctx context.Context, accountID uuid.UUID) (bool, error) {
	st, err := s.GetStatus(ctx, accountID)
	if err != nil {
		return false, err
	}
	return st.Enabled, nil
}

// BeginSetup generates and stores a pending (unconfirmed) encrypted TOTP secret for accountID.
func (s *Service) BeginSetup(ctx context.Context, accountID uuid.UUID, accountEmail string) (SetupChallenge, error) {
	rawSecret, secretB32, err := GenerateSecret()
	if err != nil {
		return SetupChallenge{}, err
	}
	defer qbcrypto.ZeroBytes(rawSecret)

	encrypted, err := s.encryptSecret(accountID, rawSecret)
	if err != nil {
		return SetupChallenge{}, fmt.Errorf("encrypt totp secret: %w", err)
	}

	_, err = s.pool.Exec(ctx, `
		INSERT INTO account_mfa_totp (account_id, secret_encrypted, enabled_at, last_used_step, updated_at)
		VALUES ($1, $2, NULL, 0, NOW())
		ON CONFLICT (account_id) DO UPDATE SET
			secret_encrypted = EXCLUDED.secret_encrypted,
			enabled_at       = NULL,
			last_used_step   = 0,
			updated_at       = NOW()
	`, accountID, encrypted)
	if err != nil {
		return SetupChallenge{}, fmt.Errorf("store pending totp secret: %w", err)
	}

	return SetupChallenge{
		Secret:     secretB32,
		OTPAuthURI: BuildOTPAuthURI(s.issuer, accountEmail, secretB32),
		Issuer:     s.issuer,
		Account:    accountEmail,
	}, nil
}

// ConfirmSetup verifies the first 6-digit TOTP code, enables MFA, and returns 10 fresh single-use recovery codes.
func (s *Service) ConfirmSetup(ctx context.Context, accountID uuid.UUID, code string) ([]string, error) {
	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return nil, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var (
		encSecret    []byte
		lastUsedStep int64
	)
	err = tx.QueryRow(ctx, `
		SELECT secret_encrypted, last_used_step
		FROM account_mfa_totp
		WHERE account_id = $1
		FOR UPDATE
	`, accountID).Scan(&encSecret, &lastUsedStep)
	if errors.Is(err, pgx.ErrNoRows) {
		return nil, ErrPendingAbsent
	}
	if err != nil {
		return nil, err
	}

	secret, err := s.decryptSecret(accountID, encSecret)
	if err != nil {
		return nil, err
	}
	defer qbcrypto.ZeroBytes(secret)

	step, ok := VerifyTOTPCode(secret, code, time.Now().UTC(), lastUsedStep)
	if !ok {
		return nil, ErrInvalidCode
	}

	if _, err := tx.Exec(ctx, `
		UPDATE account_mfa_totp
		SET enabled_at = NOW(), last_used_step = $2, updated_at = NOW()
		WHERE account_id = $1
	`, accountID, step); err != nil {
		return nil, err
	}

	codes, err := replaceRecoveryCodesTx(ctx, tx, accountID)
	if err != nil {
		return nil, err
	}
	if err := tx.Commit(ctx); err != nil {
		return nil, err
	}
	return codes, nil
}

// VerifyAccountCode validates either a 6-digit TOTP code OR a single-use recovery code for accountID.
func (s *Service) VerifyAccountCode(ctx context.Context, accountID uuid.UUID, rawCode string) (string, error) {
	trimmed := strings.TrimSpace(rawCode)
	if trimmed == "" {
		return "", ErrInvalidCode
	}

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return "", err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var (
		encSecret    []byte
		enabledAt    *time.Time
		lastUsedStep int64
	)
	err = tx.QueryRow(ctx, `
		SELECT secret_encrypted, enabled_at, last_used_step
		FROM account_mfa_totp
		WHERE account_id = $1
		FOR UPDATE
	`, accountID).Scan(&encSecret, &enabledAt, &lastUsedStep)
	if errors.Is(err, pgx.ErrNoRows) || (err == nil && enabledAt == nil) {
		return "", ErrNotEnrolled
	}
	if err != nil {
		return "", err
	}

	// 1. Try 6-digit TOTP code first.
	digits := normalizeDigits(trimmed)
	if len(digits) == totpDigits && isPureDigitsOrSpaces(trimmed) {
		secret, err := s.decryptSecret(accountID, encSecret)
		if err != nil {
			return "", err
		}
		defer qbcrypto.ZeroBytes(secret)

		if step, ok := VerifyTOTPCode(secret, digits, time.Now().UTC(), lastUsedStep); ok {
			if _, err := tx.Exec(ctx, `
				UPDATE account_mfa_totp SET last_used_step = $2, updated_at = NOW() WHERE account_id = $1
			`, accountID, step); err != nil {
				return "", err
			}
			if err := tx.Commit(ctx); err != nil {
				return "", err
			}
			return "totp", nil
		}
	}

	// 2. Fall back to single-use recovery code (XXXX-XXXX).
	normRec := normalizeRecoveryCode(trimmed)
	if len(normRec) == 8 {
		recHash := hashRecoveryCode(accountID, normRec)
		var recID uuid.UUID
		err = tx.QueryRow(ctx, `
			SELECT id FROM account_mfa_recovery_codes
			WHERE account_id = $1 AND code_hash = $2 AND used_at IS NULL
			LIMIT 1
			FOR UPDATE
		`, accountID, recHash).Scan(&recID)
		if err == nil {
			if _, err := tx.Exec(ctx, `
				UPDATE account_mfa_recovery_codes SET used_at = NOW() WHERE id = $1
			`, recID); err != nil {
				return "", err
			}
			if err := tx.Commit(ctx); err != nil {
				return "", err
			}
			return "recovery_code", nil
		}
		if !errors.Is(err, pgx.ErrNoRows) {
			return "", err
		}
	}

	return "", ErrInvalidCode
}

// RegenerateRecoveryCodes verifies an active TOTP code and issues 10 fresh single-use recovery codes.
func (s *Service) RegenerateRecoveryCodes(ctx context.Context, accountID uuid.UUID, code string) ([]string, error) {
	if _, err := s.VerifyAccountCode(ctx, accountID, code); err != nil {
		return nil, err
	}
	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return nil, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	codes, err := replaceRecoveryCodesTx(ctx, tx, accountID)
	if err != nil {
		return nil, err
	}
	if err := tx.Commit(ctx); err != nil {
		return nil, err
	}
	return codes, nil
}

// Disable verifies a valid TOTP or recovery code and disables TOTP MFA for accountID.
func (s *Service) Disable(ctx context.Context, accountID uuid.UUID, code string) error {
	if _, err := s.VerifyAccountCode(ctx, accountID, code); err != nil {
		return err
	}
	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return err
	}
	defer func() { _ = tx.Rollback(ctx) }()
	if _, err := tx.Exec(ctx, `DELETE FROM account_mfa_recovery_codes WHERE account_id = $1`, accountID); err != nil {
		return err
	}
	if _, err := tx.Exec(ctx, `DELETE FROM account_mfa_totp WHERE account_id = $1`, accountID); err != nil {
		return err
	}
	return tx.Commit(ctx)
}

func replaceRecoveryCodesTx(ctx context.Context, tx pgx.Tx, accountID uuid.UUID) ([]string, error) {
	if _, err := tx.Exec(ctx, `DELETE FROM account_mfa_recovery_codes WHERE account_id = $1`, accountID); err != nil {
		return nil, err
	}
	codes, err := GenerateRecoveryCodes(recoveryCodeCount)
	if err != nil {
		return nil, err
	}
	for _, c := range codes {
		h := hashRecoveryCode(accountID, normalizeRecoveryCode(c))
		if _, err := tx.Exec(ctx, `
			INSERT INTO account_mfa_recovery_codes (account_id, code_hash)
			VALUES ($1, $2)
		`, accountID, h); err != nil {
			return nil, err
		}
	}
	return codes, nil
}

func normalizeDigits(s string) string {
	var b strings.Builder
	for _, r := range s {
		if r >= '0' && r <= '9' {
			b.WriteRune(r)
		}
	}
	return b.String()
}

func isPureDigitsOrSpaces(s string) bool {
	for _, r := range s {
		if (r >= '0' && r <= '9') || r == ' ' || r == '-' {
			continue
		}
		return false
	}
	return true
}

func normalizeRecoveryCode(s string) string {
	var b strings.Builder
	for _, r := range strings.ToUpper(strings.TrimSpace(s)) {
		if (r >= 'A' && r <= 'Z') || (r >= '0' && r <= '9') {
			b.WriteRune(r)
		}
	}
	return b.String()
}

func hashRecoveryCode(accountID uuid.UUID, normalizedCode string) string {
	return qbcrypto.SHA256Hex([]byte("mfa-recovery|" + accountID.String() + "|" + normalizedCode))
}
