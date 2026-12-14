-- 0004_password_credentials.up.sql
-- Argon2id password credentials for interactive QryBase Cloud / self-hosted OAuth 2.0 PKCE login.

CREATE TABLE IF NOT EXISTS account_passwords (
  account_id    UUID PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
  password_hash TEXT NOT NULL,
  updated_at    TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
