-- Swipe Merchants API default payment acceptance & SaaS subscription ledger.
-- Strictly unused/unmounted in PROFILE=selfhosted.

CREATE TABLE IF NOT EXISTS account_subscriptions (
    account_id           UUID PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    plan_id              TEXT NOT NULL CHECK (plan_id IN ('free', 'pro', 'team')),
    billing_interval     TEXT NOT NULL CHECK (billing_interval IN ('monthly', 'annual')),
    seats                INT NOT NULL DEFAULT 1 CHECK (seats >= 1),
    status               TEXT NOT NULL CHECK (status IN ('active', 'expired', 'cancelled')),
    provider             TEXT NOT NULL DEFAULT 'swipe',
    current_period_start TIMESTAMPTZ NOT NULL,
    current_period_end   TIMESTAMPTZ NOT NULL,
    last_payment_id      UUID,
    created_at           TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at           TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS billing_payments (
    id                   UUID PRIMARY KEY,
    account_id           UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    provider             TEXT NOT NULL DEFAULT 'swipe',
    plan_id              TEXT NOT NULL CHECK (plan_id IN ('pro', 'team')),
    billing_interval     TEXT NOT NULL CHECK (billing_interval IN ('monthly', 'annual')),
    seats                INT NOT NULL DEFAULT 1 CHECK (seats >= 1),
    payment_type         TEXT NOT NULL CHECK (payment_type IN ('LINK', 'QR', 'CONTACT')),
    currency             TEXT NOT NULL CHECK (currency IN ('USD', 'MVR')),
    amount               NUMERIC(12, 2) NOT NULL CHECK (amount > 0),
    status               TEXT NOT NULL CHECK (status IN ('PENDING', 'COMPLETED', 'EXPIRED', 'CANCELLED')),
    swipe_payment_id     TEXT UNIQUE,
    swipe_reference      TEXT,
    swipe_short_code     TEXT,
    swipe_payment_url    TEXT,
    swipe_qr_data        TEXT,
    swipe_transaction_id TEXT,
    recipient_vpa        TEXT,
    sender_vpa           TEXT,
    net_amount           NUMERIC(12, 2),
    fee_amount           NUMERIC(12, 2),
    gross_amount         NUMERIC(12, 2),
    created_at           TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    completed_at         TIMESTAMPTZ,
    updated_at           TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_billing_payments_account_created
    ON billing_payments (account_id, created_at DESC);

CREATE INDEX IF NOT EXISTS idx_billing_payments_swipe_reference
    ON billing_payments (swipe_reference)
    WHERE swipe_reference IS NOT NULL;

CREATE TABLE IF NOT EXISTS billing_webhook_events (
    webhook_id       TEXT PRIMARY KEY,
    provider         TEXT NOT NULL DEFAULT 'swipe',
    event_type       TEXT NOT NULL,
    transaction_code TEXT,
    received_at      TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
