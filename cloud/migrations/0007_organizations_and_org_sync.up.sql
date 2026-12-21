-- QryBase Cloud — Organizations, Org-Scoped Teams & Org E2EE Sync Scopes
-- Forward-only PostgreSQL 18 migration.

CREATE TABLE IF NOT EXISTS organizations (
  id                    UUID PRIMARY KEY DEFAULT uuidv7(),
  name                  TEXT NOT NULL,
  slug                  TEXT NOT NULL UNIQUE,
  seat_limit            INTEGER,
  password_sync_enabled BOOLEAN NOT NULL DEFAULT TRUE,
  created_by            UUID REFERENCES accounts(id) ON DELETE SET NULL,
  created_at            TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS organization_members (
  id              UUID PRIMARY KEY DEFAULT uuidv7(),
  organization_id UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
  account_id      UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  role            TEXT NOT NULL CHECK (role IN ('owner', 'admin', 'editor', 'viewer')),
  invited_by      UUID REFERENCES accounts(id) ON DELETE SET NULL,
  joined_at       TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  UNIQUE (organization_id, account_id)
);

CREATE INDEX IF NOT EXISTS idx_organization_members_account ON organization_members (account_id);

CREATE TABLE IF NOT EXISTS organization_invitations (
  id              UUID PRIMARY KEY DEFAULT uuidv7(),
  organization_id UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
  email           TEXT NOT NULL,
  role            TEXT NOT NULL CHECK (role IN ('owner', 'admin', 'editor', 'viewer')),
  token_hash      TEXT NOT NULL UNIQUE,
  invited_by      UUID REFERENCES accounts(id) ON DELETE SET NULL,
  expires_at      TIMESTAMPTZ NOT NULL,
  accepted_at     TIMESTAMPTZ,
  created_at      TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_organization_invitations_org_pending
  ON organization_invitations (organization_id)
  WHERE accepted_at IS NULL;

CREATE INDEX IF NOT EXISTS idx_organization_invitations_email_pending
  ON organization_invitations (LOWER(email))
  WHERE accepted_at IS NULL;

CREATE INDEX IF NOT EXISTS idx_team_invitations_email_pending
  ON team_invitations (LOWER(email))
  WHERE accepted_at IS NULL;

-- Optional parent organization link for teams.
ALTER TABLE teams
  ADD COLUMN IF NOT EXISTS organization_id UUID REFERENCES organizations(id) ON DELETE SET NULL;

CREATE INDEX IF NOT EXISTS idx_teams_organization_id ON teams (organization_id)
  WHERE organization_id IS NOT NULL;

-- Expand sync_scopes.scope_type to include organization-wide E2EE vaults ('org').
ALTER TABLE sync_scopes DROP CONSTRAINT IF EXISTS sync_scopes_scope_type_check;
ALTER TABLE sync_scopes
  ADD CONSTRAINT sync_scopes_scope_type_check
  CHECK (scope_type IN ('personal', 'history', 'team', 'org'));

-- Verification stop states for organization sync scopes (mirrors sync_stopped_devices).
CREATE TABLE IF NOT EXISTS sync_stopped_org_devices (
  organization_id UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
  account_id      UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  device_id       UUID NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
  key_device_id   UUID,
  reason          TEXT NOT NULL,
  updated_at      TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  PRIMARY KEY (organization_id, device_id)
);
