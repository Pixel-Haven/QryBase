# QryBase — Phased Engineering Roadmap

- **Codename:** Project Page0
- **Publisher:** PixelHaven (`qrybase.dev`)
- **Strategy:** Build clean-room foundations bottom-up (`cloud/` + `core/`), establish macOS as the flagship TablePlus-parity visual reference, then roll out Linux, Windows, and iOS/iPadOS on the exact same Rust core.

---

## Milestone 0: Project Foundation & Tooling (`M0`)

**Goal:** Repository skeleton, CI guardrails, shared OpenAPI contract, and master vector assets.

- [x] Initialize Git repo, choose open-source license (`LICENSE`), and commit `AGENTS.md`, `README.md`, and `docs/`.
- [x] Finalize icon master (**Concept B** selected) and export vector SVG + `.icns` + `.ico` + Xcode `AppIcon.appiconset`.
- [x] Author canonical `core/openapi/v2.openapi.json` shared by `cloud/` (Go server codegen/contracts) and `core/crates/qb-cloud-api` (Rust client codegen).
- [x] Configure root Cargo workspace (`Cargo.toml`, `rust-toolchain.toml`, `clippy.toml`, `deny.toml`) and Go module (`cloud/go.mod`) with GitHub Actions CI checks.

**Exit Criteria:** Empty Rust workspace & Go module build cleanly in CI; `v2.openapi.json` validates with zero lint errors.

---

## Milestone 1: `qrybase-cloud` — Go + PostgreSQL 18 Modular Monolith (`M1`)

**Goal:** Turnkey, self-hostable backend that also powers PixelHaven's hosted QryBase Cloud (`PROFILE=saas|selfhosted`).

- [x] PostgreSQL 18 forward-only SQL migrations (`uuidv7()` PKs, `sync_scopes`, `sync_records`, `idempotency_keys`, `accounts`, `devices`, `teams`, `shares`, `audit_events`).
- [x] `internal/identity` + `internal/oauth`: OAuth2 Authorization Code + PKCE (`S256`), RFC 9207 `iss`, RFC 9728 discovery, upstream OIDC provider integration for `PROFILE=selfhosted`, and `qrybase-cloud bootstrap` owner claim CLI.
- [x] `internal/devices` + `internal/entitlements`: Device registration, Ed25519 JWKS (`/v2/entitlement-keys`), and signed `qrybase-entitlement+jwt` issuance for all 12 feature codes.
- [x] `internal/sync` + `internal/teams`: `/v2/sync/scopes`, paged snapshot & delta `/changes`, `base_version` OCC + RFC 7396 merge patch, `Idempotency-Key` (24h), DPoP verification, server-side secret-key rejection, SAS device approval state machine, Team RBAC & Team Library scopes.
- [x] `internal/shares`: `/v2/shares/*` and `/v2/shared/{token}` (8 MiB snapshots, password hashing, expiry/revocation).
- [x] Multi-arch distroless OCI image + `cloud/deploy/docker-compose.yml` (`postgres:18-alpine` + `qrybase-cloud` + `/healthz`/`/readyz`).

**Exit Criteria:** `docker compose up` boots a full self-hosted `qrybase-cloud` locally; `go test -race ./...` passes integration tests against Postgres 18 covering OAuth, Entitlements, Sync OCC/Idempotency, Teams, and Shares.

---

## Milestone 2: `qrybase-core` — Clean-Room Rust Core & Tier-1 Drivers (`M2`)

**Goal:** Complete UI-free engine powering every OS shell.

- [x] `qb-core`, `qb-net` / transport specs (`rustls`/`aws-lc-rs`), and clean-room driver trait boundaries.
- [x] Tier-1 Drivers: **PostgreSQL** (live PG 18 tested), **SQLite** (bundled WAL-safe), and **Redis/Valkey** (RESP2 Key-Value model) compiled into `qrybase-core`.
- [x] `qb-sql`: Per-dialect lexer (UTF-16 spans + dollar-quotes), script/batch splitter, Safe Mode 3-level gate, schema-aware fuzzy autocomplete, and `Beautify` SQL formatter.
- [x] `qb-session` & `qb-storage`: Columnar typed `ResultSet` with `ByteLimitSink`, Primary-Key staged change ledger (Undo/Redo + SQL Preview), SQLite WAL FTS5 history & saved queries, Data Rewind & Query Insights telemetry, and **TablePlus `Connections.plist` importer** (`qb-foreign-import`).
- [x] `qb-keys` (Suite `qb1` E2EE + RFC 9180 HPKE KAT vectors), `qb-records`, `qb-cloud-api`, `qb-account`, `qb-sync` (end-to-end verified live against `M1` `qrybase-cloud` + Postgres 18!).
- [x] `qb-export`, `qb-compare`, `qb-ai`, `qb-mcp`, `qb-cli`, and `qb-ffi` C Grid & SQL Highlighting ABI (`libqb_ffi.a` / `.dylib` + `qrybase_ffi.h`).

**Exit Criteria:** Rust core passes containerized live-DB driver conformance tests, Suite `qb1` KAT crypto tests, and full live sync round-trip tests against `qrybase-cloud`; `XCFramework` and Windows `.dll` build cleanly.

---

## Milestone 3: macOS Flagship App — 1:1 TablePlus Parity (`M3`)

**Goal:** Ship the daily-driver macOS reference app (`apple/QryBase`) matching `docs/DESIGN_SYSTEM.md` pixel-for-pixel.

- [ ] Pure-neutral charcoal Dark & Light themes (`#191919`–`#232323` / `#FFFFFF`–`#F5F5F5`) + dynamic environment chrome (`PRODUCTION`, `STAGING`, `LOCAL`).
- [ ] Compact 2-column Welcome / Connection Manager with `Account` / `Self-Host` server switcher, `Import from TablePlus`, and Backup/Restore entry points.
- [ ] Full 5-zone TablePlus workspace: far-left vertical DB rail, `Items | Queries | History` sidebar with inline expandable table columns, wide top environment banner, virtualized `NSTableView`/Metal data grid with staged amber/crimson/emerald diffs + Filter Bar + bottom `[ Data ] Structure  Index  + Row` bar, SQL Editor with `[ No limit ] [ Beautify ⌘I ] [ Run Current ⌘↩ ]` bar, `Open database (⌘K)`, `Open Anything (⌘P)`, and right `Details | Assistant` inspector (`Space`).
- [ ] TablePlus default keymap preset + Touch ID Safe Mode + Keychain integration + Sparkle update feed (`updates.qrybase.dev`).

**Exit Criteria:** Cold start `< 350 ms`, idle RSS `< 85 MB`, smooth 120 FPS scroll on 100k rows, full E2EE sync between two Macs via local `qrybase-cloud`, and seamless 1-click import from TablePlus.

---

## Milestone 4: Multi-Platform Native Shells — Linux, Windows & iOS/iPadOS (`M4`)

**Goal:** Bring every remaining native OS to daily-use parity over the exact same `qrybase-core`.

- [ ] **Linux (`linux/`):** Native Rust + GTK 4 + libadwaita 5-zone workspace, `oo7` Secret Service, Flatpak + `.deb`/`.rpm` packaging.
- [ ] **Windows (`windows/`):** Native C# + WinUI 3 (Native AOT) + Direct2D grid/editor over `qrybase_ffi.dll`, Credential Manager, Windows Hello Safe Mode, signed MSIX + Winget.
- [ ] **iOS & iPadOS (`apple/QryBaseMobile`):** SwiftUI universal app over `XCFramework`, iPad 5-zone split-view, iPhone touch grid/card/row sheets + SQL keyboard bar, Face ID Safe Mode, iCloud & QryBase Sync.

**Exit Criteria:** One QryBase account (Hosted or Self-Hosted) syncs encrypted connections, credentials, and history cleanly across macOS, Linux, Windows, and iPhone/iPad simultaneously.

---

## Milestone 5: Pro Workbench Suite, AI Assistant & MCP (`M5`)

**Goal:** Deliver all 12 entitlement-gated features cleanly inside `qrybase-core` so every platform gets them together.

- [ ] `compare_sync`: Schema & data diff engine + reviewable SQL sync script generator.
- [ ] `data_rewind`: Transactional row-mutation history & 1-click point-in-time restore.
- [ ] `query_insights` & `result_charts`: Local query regression dashboard, visual `EXPLAIN` plan trees, and native bar/line/area/scatter charts.
- [ ] `encrypted_export`, `env_var_references` (`op://`, Vault, AWS SM), `linked_folders`, and `team_catalog`.
- [ ] `qb-ai` (right-panel `Assistant` tab: BYOK Anthropic/OpenAI/Gemini/Ollama + consent policies) & `qb-mcp` + `qrybase` CLI.
- [ ] `shared_links` + `web/` public snapshot viewer (`share.qrybase.dev/s/<token>` + `qrybase://share?token=...`).

---

## Milestone 6: Tier-2 Driver Plugin ABI & Public Launch (`M6`)

**Goal:** Expand to 30+ engines and launch `qrybase.dev` + PixelHaven Managed QryBase Cloud.

- [ ] Out-of-process Driver Plugin ABI + Ed25519-signed registry (`updates.qrybase.dev/plugins/v3.json`) for Oracle, Snowflake, BigQuery, DynamoDB, Elasticsearch, Kafka, Neo4j, Qdrant, Cloudflare D1, etc.
- [ ] `web/` marketing site (`qrybase.dev`), user & self-hosting docs (`docs.qrybase.dev`), and SaaS billing integration (`PROFILE=saas`).
- [ ] External cryptographic & security audit of Suite `qb1` E2EE and `qrybase-cloud` self-hosted container provenance (SBOM + cosign).
