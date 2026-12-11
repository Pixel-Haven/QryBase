-- 0003_bootstrap_single_claim.up.sql
-- Enforce that at most one unredeemed server-owner bootstrap claim can be active at any time.

-- Prune any older duplicate unredeemed bootstrap claims before adding the unique partial index.
DELETE FROM bootstrap_claims
WHERE redeemed_at IS NULL
  AND id NOT IN (
      SELECT id
      FROM bootstrap_claims
      WHERE redeemed_at IS NULL
      ORDER BY created_at DESC, id DESC
      LIMIT 1
  );

CREATE UNIQUE INDEX IF NOT EXISTS idx_bootstrap_claims_single_unredeemed
    ON bootstrap_claims ((TRUE))
    WHERE redeemed_at IS NULL;
