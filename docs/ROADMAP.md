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

- [x] `qb-core` (domain traits, types, keymaps, Safe Mode rules & TLS/transport specs over `rustls`/`aws-lc-rs`).
- [x] Tier-1 Drivers: **PostgreSQL** (live PG 18 tested), **SQLite** (bundled WAL-safe), and **Redis/Valkey** (RESP2 Key-Value model) compiled into `qrybase-core`.
- [x] `qb-sql`: Per-dialect lexer (UTF-16 spans + dollar-quotes), script/batch splitter, Safe Mode 3-level gate, schema-aware fuzzy autocomplete, and `Beautify` SQL formatter.
- [x] `qb-session` & `qb-storage`: Columnar typed `ResultSet` with `ByteLimitSink`, Primary-Key staged change ledger (Undo/Redo + SQL Preview), SQLite WAL FTS5 history & saved queries, Data Rewind & Query Insights telemetry, and **TablePlus `Connections.plist` importer** (`qb-foreign-import`).
- [x] `qb-keys` (Suite `qb1` E2EE + RFC 9180 HPKE KAT vectors), `qb-records`, `qb-cloud-api`, `qb-account`, `qb-sync` (end-to-end verified live against `M1` `qrybase-cloud` + Postgres 18!).
- [x] `qb-export`, `qb-compare`, `qb-ai`, `qb-mcp`, `qb-cli`, and `qb-ffi` C Grid & SQL Highlighting ABI (`libqb_ffi.a` / `.dylib` + `qrybase_ffi.h`).

**Exit Criteria:** Rust core passes containerized live-DB driver conformance tests, Suite `qb1` KAT crypto tests, and full live sync round-trip tests against `qrybase-cloud`; `XCFramework` and Windows `.dll` build cleanly.

---

## Milestone 3: macOS Flagship App — 1:1 TablePlus Parity (`M3`)

**Goal:** Ship the daily-driver macOS reference app (`apple/Sources/QryBaseMac`) matching `docs/DESIGN_SYSTEM.md` pixel-for-pixel.

- [x] Pure-neutral charcoal Dark & Light themes (`#191919`–`#232323` / `#FFFFFF`–`#F5F5F5`) + dynamic environment chrome (`PRODUCTION`, `STAGING`, `LOCAL`) (`apple/Sources/QryBaseKit/Theme.swift`).
- [x] Compact 2-column Welcome / Connection Manager with `Account` / `Self-Host` server switcher, `Import from TablePlus`, and Create Connection workflows (`apple/Sources/QryBaseMac/WelcomeView.swift`, `Modals.swift`).
- [x] Full 5-zone TablePlus workspace: far-left vertical DB rail, `Items | Queries | History` sidebar with inline expandable table columns, wide top environment banner, data grid with staged amber/crimson/emerald diffs + Filter Bar + bottom `[ Data ] Structure  Index  + Row` bar, SQL Editor with `[ No limit ] [ Beautify ⌘I ] [ Run Current ⌘↩ ]` bar, `Open database (⌘K)`, `Open Anything (⌘P)`, SQL Preview / Safe Mode Commit (`⌘S`), and right `Details | Assistant` inspector (`Space`).
- [x] Standalone statically linked `QryBase.app` bundle (`apple/Scripts/bundle-macos-app.sh`, Concept B `QryBase.icns`, Swift 6 + `libqb_ffi.a` FFI verified by `swift test`).
- [ ] Apple notarization, Touch ID Keychain enclave hookup, and Sparkle update feed (`updates.qrybase.dev`) for GA release signing.

---

## Milestone 4: Multi-Platform Native Shells — Linux, Windows & iOS/iPadOS (`M4`)

**Goal:** Bring every remaining native OS to daily-use parity over the exact same `qrybase-core`.

- [x] **Linux (`linux/`):** Native Rust + GTK 4 + libadwaita 5-zone workspace, pure-neutral `theme.css`, `.desktop` metadata, Flathub Flatpak manifest (`dev.qrybase.QryBase.yml`), and Ubuntu 24.04 CI workflow (`.github/workflows/ci-linux.yml`).
- [x] **Windows (`windows/`):** Native C# + WinUI 3 (Native AOT) shell over `[LibraryImport("qb_ffi")]`, pure-neutral `QryBasePalette.xaml`, 5-zone `MainWindow.xaml`, and Windows 2025 CI workflow (`.github/workflows/ci-windows.yml`).
- [x] **iOS & iPadOS (`apple/Sources/QryBaseMobile`):** SwiftUI universal app target over shared `QryBaseKit` + `libqb_ffi.a`.
- [ ] Native CI release signing & store packaging (Flathub, signed MSIX/Winget, App Store / TestFlight).

---

## Milestone 5: Pro Workbench Suite, AI Assistant & MCP (`M5`)

**Goal:** Deliver all 12 entitlement-gated features cleanly inside `qrybase-core` so every platform gets them together.

- [x] `compare_sync`: Schema & data diff engine + reviewable SQL sync script generator (`core/crates/qb-compare`).
- [x] `data_rewind`: Transactional row-mutation history & point-in-time restore (`core/crates/qb-storage`).
- [x] `query_insights` & `qb-export`: Local P50/P95 query regression telemetry + CSV/TSV/JSON/JSONL/SQL/Markdown/HTML exporters (`core/crates/qb-storage`, `core/crates/qb-export`).
- [x] `qb-ai` (BYOK Anthropic/OpenAI/Gemini/Ollama + explicit privacy consent policies) & `qb-mcp` (local JSON-RPC 2.0 MCP server with Safe Mode write gate) + `qrybase` CLI (`core/crates/qb-cli`).
- [x] `shared_links` + `web/` public snapshot viewer (`web/share.html`, `web/share.js`, strict `/v2/shared/*` CORS in `qrybase-cloud`, `qrybase://share?token=...` deep link).

---

## Milestone 6: Tier-2 Driver Plugin ABI, Kubernetes Deployment & Launch Readiness (`M6`)

**Goal:** Expand to 30+ engines and ready `qrybase.dev` + PixelHaven Managed & Self-Hosted QryBase Cloud.

- [x] Out-of-process Driver Plugin ABI (`PluginProtocol v1`) + offline Ed25519 manifest & SHA-256 binary verification (`core/crates/qb-plugin-abi`).
- [x] `web/` marketing site & self-hosting quickstart (`web/index.html`, `web/styles.css`) + Kubernetes Helm Chart (`cloud/deploy/helm/qrybase-cloud` with air-gapped `NetworkPolicy` and pre-upgrade migration hook).
- [ ] External third-party cryptographic & security audit of Suite `qb1` E2EE and signed container provenance (SBOM + cosign) prior to public SaaS launch.
