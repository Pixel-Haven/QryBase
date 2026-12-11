-- QryBase Cloud (qrybase-cloud) — Hardening Migration 0002
-- Adds parent OAuth refresh token family locking table, auth-code family tracking,
-- unique active DSK/DEK public key guards, sync_scopes cascade triggers, missing
-- foreign-key/query indexes, and domain CHECK constraints.

-- =============================================================================
-- OAuth Refresh Token Families (serializes concurrent rotation/revocation)
-- =============================================================================
CREATE TABLE oauth_refresh_families (
  id         UUID PRIMARY KEY,
  account_id UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  client_id  TEXT NOT NULL,
  revoked_at TIMESTAMPTZ,
  created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

INSERT INTO oauth_refresh_families (id, account_id, client_id, revoked_at, created_at)
SELECT
  family_id,
  (ARRAY_AGG(account_id ORDER BY created_at ASC))[1],
  (ARRAY_AGG(client_id ORDER BY created_at ASC))[1],
  MAX(revoked_at),
  MIN(created_at)
FROM oauth_refresh_tokens
GROUP BY family_id
ON CONFLICT (id) DO NOTHING;

UPDATE oauth_refresh_tokens t
SET revoked_at = f.revoked_at
FROM oauth_refresh_families f
WHERE t.family_id = f.id
  AND f.revoked_at IS NOT NULL
  AND t.revoked_at IS NULL;

ALTER TABLE oauth_refresh_tokens
  ADD CONSTRAINT fk_oauth_refresh_tokens_family
  FOREIGN KEY (family_id) REFERENCES oauth_refresh_families(id) ON DELETE CASCADE;

ALTER TABLE oauth_auth_codes
  ADD COLUMN IF NOT EXISTS family_id UUID REFERENCES oauth_refresh_families(id) ON DELETE SET NULL;

-- =============================================================================
-- Unique Active Device Public Keys (prevents cross-account / cross-device collision)
-- =============================================================================
CREATE UNIQUE INDEX idx_devices_dsk_public_key_active
  ON devices (dsk_public_key)
  WHERE dsk_public_key IS NOT NULL AND revoked_at IS NULL;

CREATE UNIQUE INDEX idx_devices_dek_public_key_active
  ON devices (dek_public_key)
  WHERE dek_public_key IS NOT NULL AND revoked_at IS NULL;

-- =============================================================================
-- Missing Secondary Indexes for Hot Queries & Cascading Deletes
-- =============================================================================
CREATE INDEX idx_oauth_auth_codes_account ON oauth_auth_codes (account_id);
CREATE INDEX idx_oauth_refresh_tokens_expires_at ON oauth_refresh_tokens (expires_at);
CREATE INDEX idx_oauth_refresh_families_account ON oauth_refresh_families (account_id);
CREATE INDEX idx_sync_stopped_devices_device ON sync_stopped_devices (device_id);
CREATE INDEX idx_sync_stopped_devices_team_account ON sync_stopped_devices (team_id, account_id);
CREATE INDEX idx_shares_owner_created ON shares (owner_account_id, created_at DESC);
CREATE INDEX idx_share_reports_share_id ON share_reports (share_id);

-- =============================================================================
-- Polymorphic sync_scopes Garbage Collection Triggers
-- =============================================================================
CREATE OR REPLACE FUNCTION cleanup_account_sync_scopes() RETURNS TRIGGER AS $$
BEGIN
  DELETE FROM sync_scopes
  WHERE scope_type IN ('personal', 'history') AND owner_id = OLD.id;
  RETURN OLD;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER trg_accounts_cleanup_sync_scopes
  AFTER DELETE ON accounts
  FOR EACH ROW
  EXECUTE FUNCTION cleanup_account_sync_scopes();

CREATE OR REPLACE FUNCTION cleanup_team_sync_scopes() RETURNS TRIGGER AS $$
BEGIN
  DELETE FROM sync_scopes
  WHERE scope_type = 'team' AND owner_id = OLD.id;
  RETURN OLD;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER trg_teams_cleanup_sync_scopes
  AFTER DELETE ON teams
  FOR EACH ROW
  EXECUTE FUNCTION cleanup_team_sync_scopes();

-- =============================================================================
-- Domain Integrity CHECK Constraints
-- =============================================================================
ALTER TABLE accounts
  ADD CONSTRAINT chk_accounts_email_normalized CHECK (email = lower(btrim(email)) AND position('@' in email) > 1);

ALTER TABLE devices
  ADD CONSTRAINT chk_devices_platform CHECK (platform IN ('macos', 'ios', 'ipados', 'linux', 'windows'));

ALTER TABLE oauth_auth_codes
  ADD CONSTRAINT chk_oauth_auth_codes_s256 CHECK (code_challenge_method = 'S256');

ALTER TABLE teams
  ADD CONSTRAINT chk_teams_seat_limit_positive CHECK (seat_limit IS NULL OR seat_limit >= 1);
