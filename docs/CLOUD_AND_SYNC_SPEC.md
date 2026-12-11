# QryBase — Cloud Backend (`qrybase-cloud`) & Suite `qb1` E2EE Specification

- **Service Name:** `qrybase-cloud` (`cloud/` directory)
- **Tech Stack:** Go 1.26+ · PostgreSQL 18 (native `uuidv7()`, JSONB, advisory/row locks) · Single Multi-Arch OCI Image
- **Hosted Default (PixelHaven Paid Cloud):** `https://api.qrybase.dev/v2` · `https://account.qrybase.dev` · `https://share.qrybase.dev` · `https://updates.qrybase.dev`
- **Self-Hosted Open-Source Mode:** `PROFILE=selfhosted` — zero calls to `*.qrybase.dev`, fully air-gappable, customer's own OIDC/SAML IdP.

---

## 1. Deployment Profiles: One Binary, Two Profiles

`qrybase-cloud` compiles into a **single Go binary** and ships as one open-source distroless OCI image (`ghcr.io/pixelhaven/qrybase-cloud`). Startup behavior is governed strictly by `PROFILE=saas|selfhosted` with fail-fast config validation:

| Module | `PROFILE=saas` (PixelHaven Hosted Cloud) | `PROFILE=selfhosted` (User / Enterprise Self-Hosted) |
| :--- | :--- | :--- |
| `internal/identity` | Email/Passkey + GitHub/Google/Apple OAuth | **OIDC Authorization Code + PKCE** (Keycloak, Authentik, Zitadel, Okta, Entra ID; SAML via IdP broker) |
| `internal/oauth` | Public OAuth2 PKCE clients (`qrybase-{macos,ios,linux,windows}`) + RFC 9207 `iss` + RFC 9728 metadata | Identical OAuth2 PKCE server issuing access/refresh tokens scoped to the self-hosted origin |
| `internal/devices` | Device registry (3-device cap on Pro/Team plans) | Device registry (unlimited devices per seat; full device approval & revocation) |
| `internal/entitlements` | Signs Ed25519 `qrybase-entitlement+jwt` tokens using KMS/env signing keys per paid plan | Signs Ed25519 `qrybase-entitlement+jwt` tokens using the operator's own Ed25519 JWKS (unlocking all 12 feature codes!) |
| `internal/sync` | Personal, History & Team E2EE Sync (`/v2/sync/*`) | Identical E2EE Sync + install-wide policy toggles (`passwordSync`, `historySync`) |
| `internal/teams` | Teams, Roles (`owner`, `admin`, `editor`, `viewer`), Seats, Invitations, Team Library | Identical Teams + optional OIDC group-ID-to-admin mapping + `qrybase-cloud bootstrap` owner claim code |
| `internal/shares` | Hosted Share Links (`share.qrybase.dev`) with plan row/link limits | Hosted Share Links on the operator's own domain (configurable limits or toggleable off) |
| `internal/audit` | Security & billing audit log | Full compliance audit log (sign-ins, policy edits, role changes, step-up auth, device revocations) |
| `internal/billing` | Stripe/Paddle/Polar checkout, subscriptions, webhooks | **Disabled** (not mounted in `selfhosted` profile) |

### Self-Hosted Operational Requirements
- **Client IP Extraction:** Mandatory explicit config (`none` | `xff` with trusted CIDRs | `header` with trusted CIDRs) so rate-limiting works behind reverse proxies/load balancers.
- **Database Migrations:** Forward-only SQL migrations (`qrybase-cloud migrate up`) targeting PostgreSQL 18 (`uuidv7()`).
- **Observability:** Structured JSON logs to stdout, `GET /healthz`, `GET /readyz`, plus built-in `qrybase-cloud healthcheck` CLI subcommand for shell-less containers.
- **No Egress Required:** Self-hosted servers never phone home to `qrybase.dev` at runtime.

---

## 2. Canonical `/v2` HTTP API Surface (`core/openapi/v2.openapi.json`)

All responses use `application/json`; all errors follow **RFC 9457 Problem Details** (`type`, `title`, `status`, `detail`, `code`); rate-limited `429` responses include `Retry-After`.

### 2.1 Discovery & OAuth2 (`account.<domain>`)
- `GET /.well-known/oauth-protected-resource` (RFC 9728) & `GET /.well-known/openid-configuration` (advertises `authorization_response_iss_parameter_supported: true` per RFC 9207)
- `GET /oauth/authorize` (PKCE `S256`, scopes `openid email offline_access app`, returns `iss` param to prevent mix-up attacks)
- `POST /oauth/token` (authorization code exchange + single-use rotating refresh tokens)
- `POST /oauth/revoke` (RFC 7009 token family revocation)

### 2.2 Account, Devices & Entitlements (`/v2`)
- `GET /v2/me` — Signed-in profile, verified email status, server capabilities, and active teams
- `GET /v2/devices` · `POST /v2/devices` · `PATCH /v2/devices/{device_id}` · `DELETE /v2/devices/{device_id}` — Register/rename/revoke devices (`machine_id`, `platform`, `app_version`, `os_version`)
- `POST /v2/devices/{device_id}/entitlement` — Issues short-lived **Ed25519 JWS (`typ: "qrybase-entitlement+jwt"`)** bound to `iss` (API origin), `aud: "qrybase-app"`, `mid` (machine ID), `exp - iat <= 14 days` (or `<= 366 days` offline), and `features: string[]`
- `GET /v2/entitlement-keys` — Server's Ed25519 JWKS (RFC 7517, `kid` = RFC 7638 thumbprint)
- `GET /v2/pricing` — Plan-to-feature catalog (`saas` profile only; `selfhosted` returns self-hosted capability set)

### 2.3 E2EE Sync Engine (`/v2/sync`)
- `GET /v2/sync/scopes` — Lists caller's readable scopes (`personal`, `history`, `team:<id>`), role, `epoch`, `horizon` (highest revision), payload limits, poll interval (default `60s`), idempotency retention (`24h`), and policies (`passwordSync`, `historySync`). Returns `ETag` + `304 Not Modified` when idle.
- `GET /v2/sync/scopes/{scope}/changes?cursor=&limit=` — Without cursor: paged consistent snapshot up to high-water mark; with opaque cursor: monotonic revision delta including tombstones. Expired/wrong-epoch cursor returns `422 cursor_expired` to trigger snapshot + epoch refill.
- `POST /v2/sync/scopes/{scope}/changes` — Requires **`Idempotency-Key`** header + **DPoP proof** (Ed25519 device signing key `DSK`). Accepts up to **500 changes**, max **256 KiB/record**, max **4 MiB/body**. Each item `{kind, record_id, op: "patch"|"delete", base_version, patch}` applies RFC 7396 merge patch only when `base_version` equals stored version, answering per-item `applied | conflict | rejected` (`secret_key`, `too_large`, `bad_kind`, `policy`, `create_only`).
- `PUT /v2/sync/scopes/{team_id}/stopped` · `DELETE /v2/sync/scopes/{team_id}/stopped` — Report/clear device key-verification stop state.
- `DELETE /v2/sync/key-device` — Revoke current key device on explicit Sign Out.

### 2.4 Teams & Team Library (`/v2/teams`)
- `GET/POST /v2/teams` · `GET /v2/teams/{team_id}` · `GET /v2/teams/{team_id}/seats`
- `GET/PATCH/DELETE /v2/teams/{team_id}/members/{member_id}` (role/seat management; role changes & removals require portal step-up `max_age=0`)
- `GET/POST /v2/teams/{team_id}/invitations` · `DELETE /v2/teams/{team_id}/invitations/{invitation_id}` · `POST /v2/teams/{team_id}/invitations/{invitation_id}/resend`
- Team records sync directly through `/v2/sync/scopes/team:{team_id}/changes` (connections, folders, saved queries, team `secret_envelope`).

### 2.5 Hosted Share Links (`/v2/shares` & `/v2/shared`)
- `GET /v2/share-limits` — Active link count, max links, max rows, max snapshot size (`8 MiB`), max columns (`100`)
- `GET/POST /v2/shares` · `GET/PATCH/DELETE /v2/shares/{share_id}` — Create, extend, toggle password/downloads, or revoke snapshots
- `GET /v2/shared/{token}` (public, optional `X-Share-Password` header) · `POST /v2/shared/{token}/report`
- Public web viewer at `https://share.<domain>/s/<43-char-base62-token>` with one-click deep link `qrybase://share?token=<token>` (opens SQL safely in a new tab—never auto-executes).

### 2.6 Static Registry & Updates CDN (`updates.<domain>`)
- `GET /plugins/v3.json` + `/plugins/v3.json.sig` — Ed25519-signed Tier-2 driver plugin catalog
- `GET /ai/models-v1.json` — Static AI model capability catalog (generated on cron from MIT `models.dev` v2 data, fetched keyless with `If-None-Match`)
- `GET /appcast.xml` — Sparkle macOS auto-update feed (signed with PixelHaven's `SUPublicEDKey`) + Windows MSIX App Installer manifest

---

## 3. Suite `qb1` Zero-Knowledge E2EE Cryptography (`core/crates/qb-keys`)

QryBase's E2EE model follows the battle-tested 1Password / Bitwarden vault model + Matrix SAS device verification—zero custom primitives, 100% standard constructions over `aws-lc-rs`:

| Purpose | Standard Construction |
| :--- | :--- |
| **Asymmetric Key Wraps** | HPKE Base Mode single-shot (RFC 9180): `DHKEM(X25519, HKDF-SHA256)` + `HKDF-SHA256` + `AES-256-GCM` |
| **Record / Envelope Encryption** | `AES-256-GCM` (96-bit random nonce, 128-bit tag, ISO/IEC 7816-4 bucket padding: `64..4096` B) |
| **Key Derivation** | `HKDF-SHA256` (RFC 5869) with strict domain-separated `info` prefixes (`LP("qrybase/v1/<label>") \|\| LP("qb1") \|\| LP(origin)`) |
| **Signatures & DPoP** | Pure `Ed25519` (RFC 8032) |
| **Hashes & Commitments** | `SHA-256` (FIPS 180-4) |

### 3.1 Key Hierarchy
1. **Recovery Key (`R`):** 256 random bits + 24-bit checksum formatted as 56 Crockford Base32 chars (14 groups of 4). Never leaves user custody; shown once at genesis with 2-group verification challenge.
2. **Identity Key (`IK`, Ed25519):** Derived ephemerally from `R` via HKDF (`qrybase/v1/identity`)—never stored on any device. Certifies each Account Key version (`av`).
3. **Account Keys (`ASK` Ed25519, `AEK` X25519, version `av`):** Stored in every approved device's local OS vault AND sealed inside the Recovery Blob under `R`. Rotates on device removal or recovery.
4. **Device Keys (`DSK` Ed25519 for DPoP & wrap signatures, `DEK` X25519):** Generated per device (`key_device_id` UUIDv4), stored `ThisDeviceOnly` in Keychain / Credential Manager / Secret Service. Never synced.
5. **Scope Keys (`PK` Personal, `HK` History, `TK` Team — 256-bit symmetric, monotonically versioned):** Wrapped via signed HPKE to each authorized member's `AEK`. Every key rotation writes a 36-byte backward-chaining **Key Ring** encrypting `K_(v-1)` under `K_v` so newly approved devices/members can still decrypt historical envelopes without linear key bloat.

### 3.2 Critical Security Invariants
- **Destination-Bound Secret Envelopes:** Every `secret_envelope` encrypts `{"v": 1, "secret": "...", "dest": {engine, host, port, user, database, tls, ssh_route}}` with immutable AAD `(origin, scope, parent_kind, record_id, secret_kind, kv)`. If a hostile server rewrites a connection's `host` to exfiltrate a password, the client detects the `dest` mismatch and blocks secret release.
- **Approval-Required Field Classes:** Every synced record field is classified as `Inert`, `ApprovalRequired` (host/port/TLS/SSH destination, weaker Safe Mode, looser AI policy, startup SQL), or `DeviceOnly` (never pushed). Unclassified fields fail CI tests.
- **SAS Device Approval (Commit-then-Reveal):** New device `N` posts a SHA-256 commitment `key.request` (10-minute TTL); approved device `A` posts `nonce`; `N` posts `reveal`; both display 5 EFF wordlist words (~64 bits) and confirm out-of-band before `A` signs `N`'s device certificate and wraps `(ASK, AEK)` + pinned trust state to `N`'s `DEK`.
- **Teammate Verification:** Pin-on-first-use (TOFU) with key-change alerts, 6-word EFF fingerprint phrases (~77 bits), and scannable `QBF1:` QR codes.
- **Server-Side Defense-in-Depth:** `qrybase-cloud` rejects any plaintext sync field whose key name looks like a credential (`password`, `secret`, `passphrase`, `private_key`, `token`) outside `secret_envelope`.

---

## 4. Core PostgreSQL 18 Schema Blueprint (`cloud/migrations/`)

```sql
-- Core tables (all PKs use native PostgreSQL 18 uuidv7())
accounts           (id, email, display_name, email_verified_at, locked_at, created_at)
account_identities (id, account_id, provider, issuer, subject, encrypted_idp_refresh, last_revalidated_at)
devices            (id, account_id, machine_id_hash, install_id, platform, name, app_version, os_version, key_device_id, revoked_at, last_seen_at)
teams              (id, name, slug, seat_limit, password_sync_enabled, created_at)
team_members       (team_id, account_id, role, has_seat, invited_by, joined_at)
team_invitations   (id, team_id, email, role, token_hash, expires_at, accepted_at)
sync_scopes        (id, scope_type, owner_id, epoch, epoch_revision, head_revision, updated_at)
sync_records       (scope_id, kind, record_id, version, revision, fields JSONB, deleted_at, updated_by, updated_device, updated_at)
                   -- PK (scope_id, kind, record_id), INDEX (scope_id, revision)
idempotency_keys   (account_id, scope_id, key, request_sha256, status_code, response_body JSONB, expires_at)
shares             (id, token_hash, owner_account_id, team_id, title, sql_text, snapshot_json JSONB, password_hash, allow_download, expires_at, revoked_at)
audit_events       (id, actor_account_id, actor_device_id, action, target_type, target_id, metadata JSONB, ip_addr, created_at)
```

---

## 5. Self-Hosted Reference Deployment (`cloud/deploy/`)

Ship two turnkey open-source deployment templates inside `cloud/deploy/`:
1. **Docker Compose (`docker-compose.yml`):** `postgres:18-alpine` + `qrybase-cloud` (`migrate up` init + `serve`) + optional Caddy reverse proxy with automatic TLS—up and running in under 2 minutes.
2. **Kubernetes / Helm Chart (`cloud/deploy/helm/`):** Stateless Deployment, migration Job hook, ExternalSecret/env key injection, HPA, and NetworkPolicy supporting air-gapped clusters.
