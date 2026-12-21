-- QryBase Cloud — Superadmin Access Policy, Allowed Domains, Adjusted Plans & Itemized Bills
-- Forward-only PostgreSQL 18 migration.

CREATE TABLE IF NOT EXISTS server_access_settings (
    id                 INTEGER PRIMARY KEY CHECK (id = 1),
    superadmin_emails  TEXT[] NOT NULL DEFAULT '{}',
    superadmin_domains TEXT[] NOT NULL DEFAULT '{}',
    allowed_domains    TEXT[] NOT NULL DEFAULT '{}',
    updated_by         UUID REFERENCES accounts(id) ON DELETE SET NULL,
    updated_at         TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

INSERT INTO server_access_settings (id) VALUES (1) ON CONFLICT (id) DO NOTHING;

CREATE TABLE IF NOT EXISTS billing_plan_adjustments (
    id                UUID PRIMARY KEY DEFAULT uuidv7(),
    target_type       TEXT NOT NULL CHECK (target_type IN ('account', 'org')),
    target_account_id UUID REFERENCES accounts(id) ON DELETE CASCADE,
    target_email      TEXT,
    target_org_id     UUID REFERENCES organizations(id) ON DELETE CASCADE,
    plan_id           TEXT NOT NULL CHECK (plan_id IN ('free', 'pro', 'team')),
    billing_interval  TEXT NOT NULL DEFAULT 'annual' CHECK (billing_interval IN ('monthly', 'annual')),
    seats             INTEGER NOT NULL DEFAULT 1 CHECK (seats >= 1 AND seats <= 10000),
    discount_type     TEXT NOT NULL CHECK (discount_type IN ('comp', 'percent', 'fixed')),
    discount_percent  NUMERIC(5, 2) NOT NULL DEFAULT 0 CHECK (discount_percent >= 0 AND discount_percent <= 100),
    fixed_price_cents BIGINT CHECK (fixed_price_cents IS NULL OR fixed_price_cents >= 0),
    currency          TEXT NOT NULL DEFAULT 'USD' CHECK (currency IN ('USD', 'MVR')),
    reason            TEXT NOT NULL DEFAULT '',
    active            BOOLEAN NOT NULL DEFAULT TRUE,
    effective_from    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    expires_at        TIMESTAMPTZ,
    created_by        UUID REFERENCES accounts(id) ON DELETE SET NULL,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at        TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (
        (target_type = 'account' AND (target_account_id IS NOT NULL OR (target_email IS NOT NULL AND length(trim(target_email)) > 0)))
        OR
        (target_type = 'org' AND target_org_id IS NOT NULL)
    )
);

CREATE INDEX IF NOT EXISTS idx_billing_plan_adjustments_email_active
    ON billing_plan_adjustments (LOWER(target_email))
    WHERE active = TRUE AND target_email IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_billing_plan_adjustments_account_active
    ON billing_plan_adjustments (target_account_id)
    WHERE active = TRUE AND target_account_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_billing_plan_adjustments_org_active
    ON billing_plan_adjustments (target_org_id)
    WHERE active = TRUE AND target_org_id IS NOT NULL;

CREATE SEQUENCE IF NOT EXISTS billing_invoice_number_seq START WITH 1 INCREMENT BY 1;

CREATE TABLE IF NOT EXISTS billing_invoices (
    id               UUID PRIMARY KEY DEFAULT uuidv7(),
    invoice_number   TEXT NOT NULL UNIQUE,
    target_type      TEXT NOT NULL CHECK (target_type IN ('account', 'org')),
    account_id       UUID REFERENCES accounts(id) ON DELETE SET NULL,
    org_id           UUID REFERENCES organizations(id) ON DELETE SET NULL,
    billed_to_email  TEXT NOT NULL DEFAULT '',
    billed_to_name   TEXT NOT NULL DEFAULT '',
    plan_id          TEXT NOT NULL,
    plan_name        TEXT NOT NULL,
    billing_interval TEXT NOT NULL CHECK (billing_interval IN ('monthly', 'annual')),
    seats            INTEGER NOT NULL DEFAULT 1 CHECK (seats >= 1),
    currency         TEXT NOT NULL DEFAULT 'USD' CHECK (currency IN ('USD', 'MVR')),
    subtotal_cents   BIGINT NOT NULL DEFAULT 0 CHECK (subtotal_cents >= 0),
    discount_cents   BIGINT NOT NULL DEFAULT 0 CHECK (discount_cents >= 0),
    total_cents      BIGINT NOT NULL DEFAULT 0 CHECK (total_cents >= 0),
    discount_type    TEXT NOT NULL DEFAULT 'none' CHECK (discount_type IN ('none', 'comp', 'percent', 'fixed')),
    discount_percent NUMERIC(5, 2) NOT NULL DEFAULT 0,
    discount_label   TEXT NOT NULL DEFAULT '',
    adjustment_id    UUID REFERENCES billing_plan_adjustments(id) ON DELETE SET NULL,
    payment_id       UUID REFERENCES billing_payments(id) ON DELETE SET NULL,
    payment_method   TEXT NOT NULL DEFAULT 'ADJUSTMENT_COMP',
    status           TEXT NOT NULL DEFAULT 'paid' CHECK (status IN ('paid', 'open', 'void')),
    period_start     TIMESTAMPTZ NOT NULL,
    period_end       TIMESTAMPTZ NOT NULL,
    issued_at        TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    paid_at          TIMESTAMPTZ,
    notes            TEXT NOT NULL DEFAULT ''
);

CREATE INDEX IF NOT EXISTS idx_billing_invoices_account_issued
    ON billing_invoices (account_id, issued_at DESC)
    WHERE account_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_billing_invoices_email_issued
    ON billing_invoices (LOWER(billed_to_email), issued_at DESC);

CREATE INDEX IF NOT EXISTS idx_billing_invoices_org_issued
    ON billing_invoices (org_id, issued_at DESC)
    WHERE org_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_billing_invoices_issued
    ON billing_invoices (issued_at DESC);
