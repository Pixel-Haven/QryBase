-- QryBase Cloud — Transactional Email Verification, Login OTP & Password Reset Codes
-- Forward-only PostgreSQL 18 migration.

CREATE TABLE IF NOT EXISTS email_otps (
    id          UUID PRIMARY KEY DEFAULT uuidv7(),
    account_id  UUID REFERENCES accounts(id) ON DELETE CASCADE,
    email       TEXT NOT NULL,
    purpose     TEXT NOT NULL CHECK (purpose IN ('verify_email', 'login_otp', 'password_reset')),
    code_hash   TEXT NOT NULL,
    attempts    INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    expires_at  TIMESTAMPTZ NOT NULL,
    consumed_at TIMESTAMPTZ,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_email_otps_email_purpose_created
    ON email_otps (LOWER(email), purpose, created_at DESC);

CREATE INDEX IF NOT EXISTS idx_email_otps_expires_at
    ON email_otps (expires_at);
