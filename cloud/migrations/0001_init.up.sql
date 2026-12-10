-- QryBase Cloud (qrybase-cloud) — Initial PostgreSQL 18 Schema
-- Requires PostgreSQL 18+ (native uuidv7() support).

CREATE TABLE IF NOT EXISTS schema_migrations (
  version     TEXT PRIMARY KEY,
  applied_at  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- =============================================================================
-- Accounts & Upstream OIDC Identities
-- =============================================================================
CREATE TABLE accounts (
  id                UUID PRIMARY KEY DEFAULT uuidv7(),
  email             TEXT NOT NULL UNIQUE,
  display_name      TEXT NOT NULL,
  is_server_admin   BOOLEAN NOT NULL DEFAULT FALSE,
  email_verified_at TIMESTAMPTZ,
  locked_at         TIMESTAMPTZ,
  created_at        TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  updated_at        TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE account_identities (
  id                    UUID PRIMARY KEY DEFAULT uuidv7(),
  account_id            UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  provider              TEXT NOT NULL,
  issuer                TEXT NOT NULL,
  subject               TEXT NOT NULL,
  encrypted_idp_refresh BYTEA,
  last_revalidated_at   TIMESTAMPTZ,
  created_at            TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  UNIQUE (issuer, subject)
);

CREATE INDEX idx_account_identities_account_id ON account_identities (account_id);

-- One-time self-hosted owner bootstrap claim codes (`qrybase-cloud bootstrap`)
CREATE TABLE bootstrap_claims (
  id           UUID PRIMARY KEY DEFAULT uuidv7(),
  code_hash    TEXT NOT NULL UNIQUE,
  expires_at   TIMESTAMPTZ NOT NULL,
  redeemed_at  TIMESTAMPTZ,
  redeemed_by  UUID REFERENCES accounts(id) ON DELETE SET NULL,
  created_at   TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- =============================================================================
-- OAuth 2.0 PKCE Authorization Codes & Single-Use Rotating Refresh Tokens
-- =============================================================================
CREATE TABLE oauth_auth_codes (
  code_hash             TEXT PRIMARY KEY,
  account_id            UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  client_id             TEXT NOT NULL,
  redirect_uri          TEXT NOT NULL,
  scope                 TEXT NOT NULL,
  code_challenge        TEXT NOT NULL,
  code_challenge_method TEXT NOT NULL,
  auth_time             TIMESTAMPTZ NOT NULL,
  expires_at            TIMESTAMPTZ NOT NULL,
  consumed_at           TIMESTAMPTZ,
  created_at            TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_oauth_auth_codes_expires_at ON oauth_auth_codes (expires_at);

CREATE TABLE oauth_refresh_tokens (
  id          UUID PRIMARY KEY DEFAULT uuidv7(),
  family_id   UUID NOT NULL,
  token_hash  TEXT NOT NULL UNIQUE,
  account_id  UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  client_id   TEXT NOT NULL,
  scope       TEXT NOT NULL,
  auth_time   TIMESTAMPTZ NOT NULL,
  expires_at  TIMESTAMPTZ NOT NULL,
  used_at     TIMESTAMPTZ,
  revoked_at  TIMESTAMPTZ,
  created_at  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_oauth_refresh_tokens_family ON oauth_refresh_tokens (family_id);
CREATE INDEX idx_oauth_refresh_tokens_account ON oauth_refresh_tokens (account_id);

-- =============================================================================
-- Devices & Suite qb1 Key Device Registry
-- =============================================================================
CREATE TABLE devices (
  id              UUID PRIMARY KEY DEFAULT uuidv7(),
  account_id      UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  machine_id_hash TEXT NOT NULL,
  install_id      UUID NOT NULL,
  platform        TEXT NOT NULL,
  name            TEXT NOT NULL,
  app_version     TEXT NOT NULL,
  os_version      TEXT NOT NULL,
  key_device_id   UUID,
  dsk_public_key  TEXT,
  dek_public_key  TEXT,
  revoked_at      TIMESTAMPTZ,
  created_at      TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  last_seen_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  UNIQUE (account_id, install_id)
);

CREATE INDEX idx_devices_account_active ON devices (account_id) WHERE revoked_at IS NULL;
CREATE UNIQUE INDEX idx_devices_key_device_id ON devices (key_device_id) WHERE key_device_id IS NOT NULL AND revoked_at IS NULL;

-- =============================================================================
-- Teams, RBAC Members, Seats & Invitations
-- =============================================================================
CREATE TABLE teams (
  id                    UUID PRIMARY KEY DEFAULT uuidv7(),
  name                  TEXT NOT NULL,
  slug                  TEXT NOT NULL UNIQUE,
  seat_limit            INTEGER,
  password_sync_enabled BOOLEAN NOT NULL DEFAULT TRUE,
  created_at            TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE team_members (
  id         UUID PRIMARY KEY DEFAULT uuidv7(),
  team_id    UUID NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
  account_id UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  role       TEXT NOT NULL CHECK (role IN ('owner', 'admin', 'editor', 'viewer')),
  has_seat   BOOLEAN NOT NULL DEFAULT TRUE,
  invited_by UUID REFERENCES accounts(id) ON DELETE SET NULL,
  joined_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  UNIQUE (team_id, account_id)
);

CREATE INDEX idx_team_members_account ON team_members (account_id);

CREATE TABLE team_invitations (
  id          UUID PRIMARY KEY DEFAULT uuidv7(),
  team_id     UUID NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
  email       TEXT NOT NULL,
  role        TEXT NOT NULL CHECK (role IN ('owner', 'admin', 'editor', 'viewer')),
  token_hash  TEXT NOT NULL UNIQUE,
  invited_by  UUID REFERENCES accounts(id) ON DELETE SET NULL,
  expires_at  TIMESTAMPTZ NOT NULL,
  accepted_at TIMESTAMPTZ,
  created_at  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_team_invitations_team_pending ON team_invitations (team_id) WHERE accepted_at IS NULL;

-- =============================================================================
-- Zero-Knowledge E2EE Sync Scopes, Records, Stop States & Idempotency
-- =============================================================================
CREATE TABLE sync_scopes (
  id             UUID PRIMARY KEY DEFAULT uuidv7(),
  scope_type     TEXT NOT NULL CHECK (scope_type IN ('personal', 'history', 'team')),
  owner_id       UUID NOT NULL,
  epoch          BIGINT NOT NULL DEFAULT 1,
  epoch_revision BIGINT NOT NULL DEFAULT 1,
  head_revision  BIGINT NOT NULL DEFAULT 0,
  updated_at     TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  UNIQUE (scope_type, owner_id)
);

CREATE TABLE sync_records (
  scope_id       UUID NOT NULL REFERENCES sync_scopes(id) ON DELETE CASCADE,
  kind           TEXT NOT NULL,
  record_id      TEXT NOT NULL,
  version        BIGINT NOT NULL,
  revision       BIGINT NOT NULL,
  fields         JSONB NOT NULL DEFAULT '{}'::jsonb,
  deleted_at     TIMESTAMPTZ,
  expires_at     TIMESTAMPTZ,
  updated_by     UUID REFERENCES accounts(id) ON DELETE SET NULL,
  updated_device UUID REFERENCES devices(id) ON DELETE SET NULL,
  updated_at     TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  PRIMARY KEY (scope_id, kind, record_id)
);

CREATE INDEX idx_sync_records_scope_revision ON sync_records (scope_id, revision);
CREATE INDEX idx_sync_records_expires_at ON sync_records (expires_at) WHERE expires_at IS NOT NULL;

CREATE TABLE sync_stopped_devices (
  team_id       UUID NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
  account_id    UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  device_id     UUID NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
  key_device_id UUID,
  reason        TEXT NOT NULL,
  updated_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  PRIMARY KEY (team_id, device_id)
);

CREATE TABLE idempotency_keys (
  account_id     UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  scope_id       UUID NOT NULL REFERENCES sync_scopes(id) ON DELETE CASCADE,
  key            TEXT NOT NULL,
  request_sha256 TEXT NOT NULL,
  status_code    INTEGER NOT NULL,
  response_body  JSONB NOT NULL,
  expires_at     TIMESTAMPTZ NOT NULL,
  created_at     TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  PRIMARY KEY (account_id, scope_id, key)
);

CREATE INDEX idx_idempotency_keys_expires_at ON idempotency_keys (expires_at);

CREATE TABLE dpop_replay_nonces (
  jti        TEXT PRIMARY KEY,
  expires_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX idx_dpop_replay_nonces_expires_at ON dpop_replay_nonces (expires_at);

-- =============================================================================
-- Hosted Share Links & Reports
-- =============================================================================
CREATE TABLE shares (
  id               UUID PRIMARY KEY DEFAULT uuidv7(),
  token_hash       TEXT NOT NULL UNIQUE,
  owner_account_id UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  team_id          UUID REFERENCES teams(id) ON DELETE SET NULL,
  title            TEXT NOT NULL,
  sql_text         TEXT NOT NULL,
  snapshot_json    JSONB NOT NULL,
  password_hash    TEXT,
  allow_download   BOOLEAN NOT NULL DEFAULT TRUE,
  expires_at       TIMESTAMPTZ,
  revoked_at       TIMESTAMPTZ,
  created_at       TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_shares_owner_active ON shares (owner_account_id) WHERE revoked_at IS NULL;

CREATE TABLE share_reports (
  id          UUID PRIMARY KEY DEFAULT uuidv7(),
  share_id    UUID NOT NULL REFERENCES shares(id) ON DELETE CASCADE,
  reason      TEXT NOT NULL,
  details     TEXT,
  reporter_ip INET,
  created_at  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- =============================================================================
-- Security & Compliance Audit Log
-- =============================================================================
CREATE TABLE audit_events (
  id               UUID PRIMARY KEY DEFAULT uuidv7(),
  actor_account_id UUID REFERENCES accounts(id) ON DELETE SET NULL,
  actor_device_id  UUID REFERENCES devices(id) ON DELETE SET NULL,
  action           TEXT NOT NULL,
  target_type      TEXT NOT NULL,
  target_id        TEXT NOT NULL,
  metadata         JSONB NOT NULL DEFAULT '{}'::jsonb,
  ip_addr          INET,
  created_at       TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_audit_events_actor ON audit_events (actor_account_id, created_at DESC);
CREATE INDEX idx_audit_events_created_at ON audit_events (created_at DESC);
