package identity

import (
	"context"
	"crypto/rand"
	"crypto/subtle"
	"errors"
	"fmt"
	"math/big"
	"net/netip"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/pixelhaven/qrybase/cloud/internal/audit"
	qbcrypto "github.com/pixelhaven/qrybase/cloud/internal/crypto"
)

// Email OTP purposes stored in `email_otps`.
const (
	OTPPurposeVerifyEmail   = "verify_email"
	OTPPurposeLogin         = "login_otp"
	OTPPurposePasswordReset = "password_reset"

	maxOTPAttempts = 5
)

// Sentinel errors for email OTP verification and throttling.
var (
	ErrOTPInvalid  = errors.New("verification code is invalid, expired, or has too many failed attempts")
	ErrOTPCooldown = errors.New("please wait before requesting another verification code")
)

// RegisterWithPasswordUnverified creates an account with email_verified_at=NULL so the caller
// must confirm ownership via a 6-digit email verification OTP before finishing sign-in.
func (s *Service) RegisterWithPasswordUnverified(
	ctx context.Context,
	email, displayName, password string,
	ip *netip.Addr,
) (Account, error) {
	return s.registerWithPasswordInternal(ctx, email, displayName, password, false, ip)
}

func (s *Service) registerWithPasswordInternal(
	ctx context.Context,
	email, displayName, password string,
	markVerified bool,
	ip *netip.Addr,
) (Account, error) {
	normEmail, err := normalizeAndValidateEmail(email)
	if err != nil {
		return Account{}, err
	}
	if err := s.CheckEmailDomainAllowed(ctx, normEmail); err != nil {
		return Account{}, err
	}
	if len(password) < 10 || len(password) > 128 {
		return Account{}, fmt.Errorf("%w: password must be between 10 and 128 characters", ErrInvalidInput)
	}
	cleanName := strings.TrimSpace(displayName)
	if strings.ContainsRune(cleanName, 0) || len(cleanName) > 120 {
		return Account{}, fmt.Errorf("%w: display name must be <= 120 characters", ErrInvalidInput)
	}
	if cleanName == "" {
		cleanName = strings.SplitN(normEmail, "@", 2)[0]
	}

	pwHash, err := qbcrypto.HashPassword(password)
	if err != nil {
		return Account{}, fmt.Errorf("hash password: %w", err)
	}

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return Account{}, fmt.Errorf("begin account registration: %w", err)
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var existingID uuid.UUID
	err = tx.QueryRow(ctx, `SELECT id FROM accounts WHERE email = $1 FOR UPDATE`, normEmail).Scan(&existingID)
	if err == nil {
		return Account{}, ErrAccountExists
	}
	if !errors.Is(err, pgx.ErrNoRows) {
		return Account{}, fmt.Errorf("check existing account: %w", err)
	}

	var verifiedAt *time.Time
	if markVerified {
		now := time.Now().UTC()
		verifiedAt = &now
	}

	var acc Account
	err = tx.QueryRow(ctx, `
		INSERT INTO accounts (email, display_name, is_server_admin, email_verified_at)
		VALUES ($1, $2, FALSE, $3)
		RETURNING id, email, display_name, is_server_admin, email_verified_at, locked_at, created_at
	`, normEmail, cleanName, verifiedAt).Scan(
		&acc.ID, &acc.Email, &acc.DisplayName, &acc.IsServerAdmin, &acc.EmailVerifiedAt, &acc.LockedAt, &acc.CreatedAt,
	)
	if err != nil {
		return Account{}, fmt.Errorf("insert account: %w", err)
	}

	if _, err := tx.Exec(ctx, `
		INSERT INTO account_passwords (account_id, password_hash)
		VALUES ($1, $2)
	`, acc.ID, pwHash); err != nil {
		return Account{}, fmt.Errorf("store password credential: %w", err)
	}

	if _, err := tx.Exec(ctx, `
		INSERT INTO sync_scopes (scope_type, owner_id)
		VALUES ('personal', $1), ('history', $1)
		ON CONFLICT (scope_type, owner_id) DO NOTHING
	`, acc.ID); err != nil {
		return Account{}, fmt.Errorf("provision personal sync scopes: %w", err)
	}

	if err := tx.Commit(ctx); err != nil {
		return Account{}, fmt.Errorf("commit account registration: %w", err)
	}

	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &acc.ID,
		Action:         "account.register",
		TargetType:     "account",
		TargetID:       acc.ID.String(),
		Metadata:       map[string]any{"provider": "password", "email_verified": markVerified},
		IP:             ip,
	})
	return acc, nil
}

// GetByEmail fetches an account by normalized email address.
func (s *Service) GetByEmail(ctx context.Context, email string) (Account, error) {
	normEmail, err := normalizeAndValidateEmail(email)
	if err != nil {
		return Account{}, err
	}
	var acc Account
	err = s.pool.QueryRow(ctx, `
		SELECT id, email, display_name, is_server_admin, email_verified_at, locked_at, created_at
		FROM accounts
		WHERE email = $1
	`, normEmail).Scan(
		&acc.ID, &acc.Email, &acc.DisplayName, &acc.IsServerAdmin,
		&acc.EmailVerifiedAt, &acc.LockedAt, &acc.CreatedAt,
	)
	if errors.Is(err, pgx.ErrNoRows) {
		return Account{}, ErrNotFound
	}
	if err != nil {
		return Account{}, fmt.Errorf("query account by email: %w", err)
	}
	return acc, nil
}

// CreateEmailOTP generates a crypto-random 6-digit OTP code, stores its salted SHA-256 hash,
// and enforces a per-email resend cooldown. Returns (code, retryAfterSeconds, error).
func (s *Service) CreateEmailOTP(
	ctx context.Context,
	accountID *uuid.UUID,
	email, purpose string,
	ttl, cooldown time.Duration,
) (string, int, error) {
	normEmail, err := normalizeAndValidateEmail(email)
	if err != nil {
		return "", 0, err
	}
	switch purpose {
	case OTPPurposeVerifyEmail, OTPPurposeLogin, OTPPurposePasswordReset:
	default:
		return "", 0, fmt.Errorf("%w: invalid OTP purpose", ErrInvalidInput)
	}
	if ttl <= 0 {
		ttl = 15 * time.Minute
	}
	if cooldown <= 0 {
		cooldown = 60 * time.Second
	}

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return "", 0, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	// Opportunistically clean up old expired OTPs.
	_, _ = tx.Exec(ctx, `DELETE FROM email_otps WHERE expires_at < NOW() - INTERVAL '24 hours'`)

	var lastCreated time.Time
	err = tx.QueryRow(ctx, `
		SELECT created_at
		FROM email_otps
		WHERE LOWER(email) = $1 AND purpose = $2
		ORDER BY created_at DESC
		LIMIT 1
	`, normEmail, purpose).Scan(&lastCreated)
	if err == nil {
		elapsed := time.Since(lastCreated)
		if elapsed < cooldown {
			wait := int((cooldown - elapsed).Seconds()) + 1
			return "", wait, ErrOTPCooldown
		}
	} else if !errors.Is(err, pgx.ErrNoRows) {
		return "", 0, err
	}

	// Invalidate any prior active codes for the same (email, purpose).
	_, _ = tx.Exec(ctx, `
		UPDATE email_otps
		SET consumed_at = NOW()
		WHERE LOWER(email) = $1 AND purpose = $2 AND consumed_at IS NULL
	`, normEmail, purpose)

	code, err := randomSixDigitCode()
	if err != nil {
		return "", 0, err
	}
	codeHash := hashOTPCode(purpose, normEmail, code)
	expiresAt := time.Now().UTC().Add(ttl)

	if _, err := tx.Exec(ctx, `
		INSERT INTO email_otps (account_id, email, purpose, code_hash, expires_at)
		VALUES ($1, $2, $3, $4, $5)
	`, accountID, normEmail, purpose, codeHash, expiresAt); err != nil {
		return "", 0, fmt.Errorf("store email otp: %w", err)
	}
	if err := tx.Commit(ctx); err != nil {
		return "", 0, err
	}
	return code, 0, nil
}

// VerifyEmailOTP atomically validates a 6-digit OTP code. For OTPPurposeVerifyEmail and
// OTPPurposeLogin, it also marks the matching account's email_verified_at timestamp.
func (s *Service) VerifyEmailOTP(
	ctx context.Context,
	email, purpose, rawCode string,
	ip *netip.Addr,
) (Account, error) {
	normEmail, err := normalizeAndValidateEmail(email)
	if err != nil {
		return Account{}, ErrOTPInvalid
	}
	code := strings.ReplaceAll(strings.TrimSpace(rawCode), " ", "")
	if len(code) != 6 {
		return Account{}, ErrOTPInvalid
	}

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return Account{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var (
		otpID     uuid.UUID
		storedHsh string
		attempts  int
		expiresAt time.Time
	)
	err = tx.QueryRow(ctx, `
		SELECT id, code_hash, attempts, expires_at
		FROM email_otps
		WHERE LOWER(email) = $1 AND purpose = $2 AND consumed_at IS NULL
		ORDER BY created_at DESC
		LIMIT 1
		FOR UPDATE
	`, normEmail, purpose).Scan(&otpID, &storedHsh, &attempts, &expiresAt)
	if errors.Is(err, pgx.ErrNoRows) {
		return Account{}, ErrOTPInvalid
	}
	if err != nil {
		return Account{}, err
	}
	if time.Now().UTC().After(expiresAt) || attempts >= maxOTPAttempts {
		_, _ = tx.Exec(ctx, `UPDATE email_otps SET consumed_at = NOW() WHERE id = $1`, otpID)
		_ = tx.Commit(ctx)
		return Account{}, ErrOTPInvalid
	}

	candHash := hashOTPCode(purpose, normEmail, code)
	if subtle.ConstantTimeCompare([]byte(storedHsh), []byte(candHash)) != 1 {
		nextAttempts := attempts + 1
		if nextAttempts >= maxOTPAttempts {
			_, _ = tx.Exec(ctx, `UPDATE email_otps SET attempts = $2, consumed_at = NOW() WHERE id = $1`, otpID, nextAttempts)
		} else {
			_, _ = tx.Exec(ctx, `UPDATE email_otps SET attempts = $2 WHERE id = $1`, otpID, nextAttempts)
		}
		_ = tx.Commit(ctx)
		return Account{}, ErrOTPInvalid
	}

	if _, err := tx.Exec(ctx, `UPDATE email_otps SET consumed_at = NOW() WHERE id = $1`, otpID); err != nil {
		return Account{}, err
	}

	var acc Account
	err = tx.QueryRow(ctx, `
		UPDATE accounts
		SET email_verified_at = COALESCE(email_verified_at, NOW()), updated_at = NOW()
		WHERE email = $1
		RETURNING id, email, display_name, is_server_admin, email_verified_at, locked_at, created_at
	`, normEmail).Scan(
		&acc.ID, &acc.Email, &acc.DisplayName, &acc.IsServerAdmin,
		&acc.EmailVerifiedAt, &acc.LockedAt, &acc.CreatedAt,
	)
	if errors.Is(err, pgx.ErrNoRows) {
		return Account{}, ErrNotFound
	}
	if err != nil {
		return Account{}, err
	}
	if acc.LockedAt != nil {
		return Account{}, ErrAccountLocked
	}
	if err := s.CheckEmailDomainAllowed(ctx, acc.Email); err != nil {
		return Account{}, err
	}

	if err := tx.Commit(ctx); err != nil {
		return Account{}, err
	}

	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &acc.ID,
		Action:         "account.otp_verified",
		TargetType:     "account",
		TargetID:       acc.ID.String(),
		Metadata:       map[string]any{"purpose": purpose},
		IP:             ip,
	})
	return acc, nil
}

// ResetPasswordWithOTP verifies a password_reset OTP and replaces the Argon2id password hash.
func (s *Service) ResetPasswordWithOTP(
	ctx context.Context,
	email, code, newPassword string,
	ip *netip.Addr,
) (Account, error) {
	if len(newPassword) < 10 || len(newPassword) > 128 {
		return Account{}, fmt.Errorf("%w: password must be between 10 and 128 characters", ErrInvalidInput)
	}
	acc, err := s.VerifyEmailOTP(ctx, email, OTPPurposePasswordReset, code, ip)
	if err != nil {
		return Account{}, err
	}
	pwHash, err := qbcrypto.HashPassword(newPassword)
	if err != nil {
		return Account{}, fmt.Errorf("hash password: %w", err)
	}
	if _, err := s.pool.Exec(ctx, `
		INSERT INTO account_passwords (account_id, password_hash, updated_at)
		VALUES ($1, $2, NOW())
		ON CONFLICT (account_id) DO UPDATE SET password_hash = EXCLUDED.password_hash, updated_at = NOW()
	`, acc.ID, pwHash); err != nil {
		return Account{}, fmt.Errorf("update password hash: %w", err)
	}
	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &acc.ID,
		Action:         "account.password_reset",
		TargetType:     "account",
		TargetID:       acc.ID.String(),
		IP:             ip,
	})
	return acc, nil
}

// FindOrCreatePasswordlessAccount resolves an existing account by email or provisions a new verified
// passwordless account (used when completing magic-link sign-in).
func (s *Service) FindOrCreatePasswordlessAccount(
	ctx context.Context,
	email string,
	ip *netip.Addr,
) (Account, error) {
	normEmail, err := normalizeAndValidateEmail(email)
	if err != nil {
		return Account{}, err
	}
	if err := s.CheckEmailDomainAllowed(ctx, normEmail); err != nil {
		return Account{}, err
	}

	tx, err := s.pool.BeginTx(ctx, pgx.TxOptions{})
	if err != nil {
		return Account{}, err
	}
	defer func() { _ = tx.Rollback(ctx) }()

	var acc Account
	err = tx.QueryRow(ctx, `
		UPDATE accounts
		SET email_verified_at = COALESCE(email_verified_at, NOW()), updated_at = NOW()
		WHERE email = $1
		RETURNING id, email, display_name, is_server_admin, email_verified_at, locked_at, created_at
	`, normEmail).Scan(
		&acc.ID, &acc.Email, &acc.DisplayName, &acc.IsServerAdmin,
		&acc.EmailVerifiedAt, &acc.LockedAt, &acc.CreatedAt,
	)
	if errors.Is(err, pgx.ErrNoRows) {
		displayName := strings.SplitN(normEmail, "@", 2)[0]
		now := time.Now().UTC()
		err = tx.QueryRow(ctx, `
			INSERT INTO accounts (email, display_name, is_server_admin, email_verified_at)
			VALUES ($1, $2, FALSE, $3)
			RETURNING id, email, display_name, is_server_admin, email_verified_at, locked_at, created_at
		`, normEmail, displayName, now).Scan(
			&acc.ID, &acc.Email, &acc.DisplayName, &acc.IsServerAdmin,
			&acc.EmailVerifiedAt, &acc.LockedAt, &acc.CreatedAt,
		)
		if err != nil {
			return Account{}, fmt.Errorf("insert passwordless account: %w", err)
		}
		if _, err := tx.Exec(ctx, `
			INSERT INTO sync_scopes (scope_type, owner_id)
			VALUES ('personal', $1), ('history', $1)
			ON CONFLICT (scope_type, owner_id) DO NOTHING
		`, acc.ID); err != nil {
			return Account{}, fmt.Errorf("provision personal sync scopes: %w", err)
		}
	} else if err != nil {
		return Account{}, err
	}

	if acc.LockedAt != nil {
		return Account{}, ErrAccountLocked
	}
	if err := tx.Commit(ctx); err != nil {
		return Account{}, err
	}
	_ = s.audit.Record(ctx, audit.Event{
		ActorAccountID: &acc.ID,
		Action:         "account.magic_link_login",
		TargetType:     "account",
		TargetID:       acc.ID.String(),
		IP:             ip,
	})
	return acc, nil
}

func randomSixDigitCode() (string, error) {
	n, err := rand.Int(rand.Reader, big.NewInt(1_000_000))
	if err != nil {
		return "", err
	}
	return fmt.Sprintf("%06d", n.Int64()), nil
}

func hashOTPCode(purpose, normEmail, code string) string {
	return qbcrypto.SHA256Hex([]byte(purpose + "|" + normEmail + "|" + code))
}
