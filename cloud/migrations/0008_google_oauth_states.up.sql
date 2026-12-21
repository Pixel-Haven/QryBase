-- QryBase Cloud — Single-use upstream OAuth/OIDC authorization transactions (Google Sign-In)

CREATE TABLE oauth_upstream_states (
  state_hash           TEXT PRIMARY KEY,
  provider             TEXT NOT NULL,
  browser_binding_hash TEXT NOT NULL,
  client_id            TEXT NOT NULL,
  redirect_uri         TEXT NOT NULL,
  scope                TEXT NOT NULL,
  client_state         TEXT NOT NULL,
  code_challenge       TEXT NOT NULL,
  pkce_verifier        TEXT NOT NULL,
  oidc_nonce           TEXT NOT NULL,
  expires_at           TIMESTAMPTZ NOT NULL,
  consumed_at          TIMESTAMPTZ,
  created_at           TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_oauth_upstream_states_expires_at ON oauth_upstream_states (expires_at);
