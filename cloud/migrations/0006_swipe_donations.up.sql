-- Public one-time donations accepted via Swipe Merchants API (PROFILE=saas only).

CREATE TABLE IF NOT EXISTS billing_donations (
    id                   UUID PRIMARY KEY,
    provider             TEXT NOT NULL DEFAULT 'swipe',
    supporter_name       TEXT,
    message              TEXT,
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

CREATE INDEX IF NOT EXISTS idx_billing_donations_swipe_reference
    ON billing_donations (swipe_reference)
    WHERE swipe_reference IS NOT NULL;
