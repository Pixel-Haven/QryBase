-- QryBase Cloud — Mail Login Modes (Password / Magic Link), TOTP MFA + Recovery Codes, and WebAuthn Passkeys
-- Forward-only PostgreSQL 18 migration.

ALTER TABLE server_access_settings
    ADD COLUMN IF NOT EXISTS email_login_mode TEXT NOT NULL DEFAULT ''
    CHECK (email_login_mode IN ('', 'password', 'magic_link', 'both'));

CREATE TABLE IF NOT EXISTS email_magic_links (
    id             UUID PRIMARY KEY DEFAULT uuidv7(),
    token_hash     TEXT NOT NULL UNIQUE,
    account_id     UUID REFERENCES accounts(id) ON DELETE CASCADE,
    email          TEXT NOT NULL,
    client_id      TEXT NOT NULL,
    redirect_uri   TEXT NOT NULL,
    scope          TEXT NOT NULL,
    state          TEXT NOT NULL,
    code_challenge TEXT NOT NULL,
    expires_at     TIMESTAMPTZ NOT NULL,
    consumed_at    TIMESTAMPTZ,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_email_magic_links_email_created
    ON email_magic_links (LOWER(email), created_at DESC);

CREATE INDEX IF NOT EXISTS idx_email_magic_links_expires
    ON email_magic_links (expires_at);

CREATE TABLE IF NOT EXISTS account_mfa_totp (
    account_id       UUID PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    secret_encrypted BYTEA NOT NULL,
    enabled_at       TIMESTAMPTZ,
    last_used_step   BIGINT NOT NULL DEFAULT 0,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at       TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS account_mfa_recovery_codes (
    id         UUID PRIMARY KEY DEFAULT uuidv7(),
    account_id UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    code_hash  TEXT NOT NULL,
    used_at    TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_account_mfa_recovery_codes_account
    ON account_mfa_recovery_codes (account_id)
    WHERE used_at IS NULL;

CREATE TABLE IF NOT EXISTS oauth_mfa_challenges (
    id             UUID PRIMARY KEY DEFAULT uuidv7(),
    challenge_hash TEXT NOT NULL UNIQUE,
    binding_hash   TEXT NOT NULL,
    account_id     UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    email          TEXT NOT NULL,
    client_id      TEXT NOT NULL,
    redirect_uri   TEXT NOT NULL,
    scope          TEXT NOT NULL,
    state          TEXT NOT NULL,
    code_challenge TEXT NOT NULL,
    attempts       INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    expires_at     TIMESTAMPTZ NOT NULL,
    consumed_at    TIMESTAMPTZ,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_oauth_mfa_challenges_expires
    ON oauth_mfa_challenges (expires_at);

CREATE TABLE IF NOT EXISTS account_passkeys (
    id              UUID PRIMARY KEY DEFAULT uuidv7(),
    account_id      UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    credential_id   BYTEA NOT NULL UNIQUE,
    public_key_spki BYTEA NOT NULL,
    algorithm       INTEGER NOT NULL,
    sign_count      BIGINT NOT NULL DEFAULT 0,
    name            TEXT NOT NULL DEFAULT 'Passkey',
    transports      TEXT[] NOT NULL DEFAULT '{}',
    last_used_at    TIMESTAMPTZ,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_account_passkeys_account
    ON account_passkeys (account_id, created_at DESC);

CREATE TABLE IF NOT EXISTS webauthn_challenges (
    id             UUID PRIMARY KEY DEFAULT uuidv7(),
    challenge_hash TEXT NOT NULL UNIQUE,
    challenge_b64  TEXT NOT NULL,
    purpose        TEXT NOT NULL CHECK (purpose IN ('register', 'authenticate')),
    account_id     UUID REFERENCES accounts(id) ON DELETE CASCADE,
    oauth_params   JSONB,
    expires_at     TIMESTAMPTZ NOT NULL,
    consumed_at    TIMESTAMPTZ,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_webauthn_challenges_expires
    ON webauthn_challenges (expires_at);
