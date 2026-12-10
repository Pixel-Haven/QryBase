# QryBase — Product Requirements Document (PRD)

- **Product:** QryBase (`https://qrybase.dev`)
- **Publisher:** PixelHaven (Open-Source Product)
- **Working Codename:** Project Page0
- **Document Status:** Approved for Milestone 0 Kickoff
- **Architecture Mode:** 100% Clean-Room (Rust Core + Native OS Shells + Go/PostgreSQL 18 Backend)

---

## 1. Executive Summary & Problem Statement

Modern developers working across multiple database engines face an unsatisfactory trilemma:
1. **Single-engine native clients** (Postico, Sequel Ace) are fast and native, but lock users into one engine and macOS only.
2. **Proprietary multi-engine native clients** (TablePlus) nail speed and ergonomics, but are closed-source, lack open self-hostable E2EE team sync, and charge per-device commercial licenses without open infrastructure.
3. **Cross-platform non-native clients** (DBeaver on JVM; Beekeeper Studio, DbGate on Electron) cover many OSes, but suffer sluggish cold starts, high RAM footprints, and non-native UI feel.

**QryBase by PixelHaven** solves this by delivering a **clean-room, open-source, multi-engine native database client** for **macOS, iOS, iPadOS, Linux, and Windows** with:
- **Instant TablePlus Muscle-Memory Parity:** Identical 5-zone spatial grammar, pure-neutral dark/light ergonomics, staged non-auto-committing edits, Safe Mode guardrails, and TablePlus default keybindings + 1-click connection import.
- **Full Pro & Team Feature Parity:** Schema/Data Compare & Sync, Data Rewind, Query Insights, Native Result Charts, Encrypted Export, Linked Folders, Env-Var References, Team Catalog, Team Library, Hosted Share Links, AI Assistant (BYOK/Ollama), and Local MCP Server.
- **Open-Source Self-Hostable Backend + Paid Managed Cloud Default:** Every QryBase binary defaults out-of-the-box to PixelHaven's managed **QryBase Cloud** (`api.qrybase.dev` / `account.qrybase.dev`), while any user or enterprise can self-host the open-source **`qrybase-cloud`** Go + PostgreSQL 18 container on their own servers with zero lock-in.

---

## 2. Target Personas & Migration Goals

| Persona | Primary Pain Point | QryBase Value Proposition |
| :--- | :--- | :--- |
| **TablePlus Power User (Switcher)** | Loves TablePlus UI/speed, wants open source, Linux/Windows parity, E2EE sync, and modern AI/MCP tooling without relearning shortcuts. | 1:1 5-zone UI parity, TablePlus default keymap, 1-click `Connections.plist` import, native speed on every OS. |
| **Solo Indie / Full-Stack Dev** | Juggles Postgres, Redis, SQLite, DuckDB, and ClickHouse across MacBook + iPhone + Linux workstation. | Fast native client with all core engines free forever; seamless Pro E2EE sync via QryBase Cloud (or self-hosted). |
| **Engineering Team / Startup** | Needs shared prod/staging connections, password rotation, Safe Mode enforcement, and shareable query snapshots without leaking credentials in Slack. | Zero-knowledge Team Library, destination-bound E2EE secret envelopes, masked Share Links (`share.qrybase.dev`), seat & RBAC controls. |
| **Security-Conscious / Air-Gapped Enterprise** | Cannot send database metadata, query history, or credentials to a third-party SaaS. | Single-container open-source `qrybase-cloud` running inside their VPC with their own OIDC/SAML IdP (Keycloak/Okta/Entra ID), MDM policies, and audit logs. |

---

## 3. Open-Source & Commercial Hosting Model

QryBase follows an **Open-Source Client + Self-Hostable Server + Managed Cloud** model:

| Mode | Server Endpoint | Capabilities & Economics |
| :--- | :--- | :--- |
| **Local / Offline Mode** | None required | All core database browsing, SQL editing, Safe Mode, SSH/TLS, Import/Export, AI (BYOK/Ollama), and MCP Server work completely free, offline, and with zero required login. |
| **QryBase Cloud (Default — Paid Managed by PixelHaven)** | `https://api.qrybase.dev` & `https://account.qrybase.dev` | Preconfigured out of the box. Paid **Pro** and **Team** subscriptions fund PixelHaven development and unlock managed zero-knowledge E2EE Sync, Team Library, Hosted Share Links (`share.qrybase.dev`), Managed Plugin Registry (`updates.qrybase.dev`), and priority support. |
| **Self-Hosted `qrybase-cloud` (Open Source)** | User's custom HTTPS origin (e.g. `https://qrybase.acme.internal`) | Single multi-arch Go + PostgreSQL 18 container (`PROFILE=selfhosted`). One-click switch in QryBase's Welcome / Sign-In UI. Connects to the user's own OIDC/SAML IdP. Signs its own Ed25519 entitlements so self-hosters unlock full Pro/Team/E2EE Sync/Share capabilities on their own infrastructure with zero calls to `*.qrybase.dev`. |

> **Design Principle:** Switching between **QryBase Cloud** and a **Self-Hosted Server** requires zero binary recompilation—only changing the target server origin in Account Settings or via MDM managed policy (`policy.json` / macOS managed preferences / Windows Registry).

---

## 4. Platform Strategy

Every platform ships a **100% native UI** backed by the single clean-room **`qrybase-core`** Rust workspace:

| Platform | Minimum OS | Native UI Stack | Core Bridge | Distribution Channels |
| :--- | :--- | :--- | :--- | :--- |
| **macOS** | macOS 14+ (Apple Silicon & Intel) | Swift 6 / AppKit (`NSTableView`/Metal Grid) + SwiftUI | UniFFI + C Grid ABI (`XCFramework`) | Direct DMG (Sparkle), Homebrew Cask (`qrybase`), GitHub Releases |
| **iOS & iPadOS** | iOS / iPadOS 18+ | Swift 6 / SwiftUI + Widgets + Live Activities | UniFFI + C Grid ABI (`XCFramework`) | Apple App Store |
| **Linux** | Modern GNOME / Freedesktop (x64 & arm64) | Rust / GTK 4 + libadwaita | Direct Cargo crate linking | Flatpak (Flathub), `.deb` / APT, `.rpm` / COPR, AppImage |
| **Windows** | Windows 10 1903+ / Windows 11 (x64 & arm64) | C# / WinUI 3 (Native AOT) + Direct2D Grid/Editor | UniFFI + C Grid ABI (`qrybase_ffi.dll`) | Signed MSIX (App Installer), Winget, Microsoft Store |

---

## 5. Complete Functional Requirements

### 5.1 Core Database Workbench (Free / Offline / All Platforms)

1. **Connection Management & Security:**
   - Grouped connections, tags, favorites, projects, environment labels (`LOCAL`, `STAGING`, `PRODUCTION`) with dynamic workspace color-coding.
   - Direct TCP (Happy Eyeballs RFC 8305), Unix sockets, TLS (`Disable`, `Prefer`, `Require`, `Verify-CA`, `Verify-Full`, custom CA & mTLS client certs), SSH tunneling (in-process `russh` + system OpenSSH, jump hosts, agent forwarding, TOTP/2FA).
   - Native OS secret storage only (macOS/iOS Keychain, Linux Secret Service / oo7, Windows Credential Manager).
   - Cloud IAM auth (AWS RDS IAM, GCP Cloud SQL IAM, Azure Entra ID).
   - One-click **Import from TablePlus** (`Connections.plist`), Sequel Ace, DBeaver, DataGrip, and connection URLs (`postgres://`, `mysql://`, etc.).
2. **5-Zone TablePlus Workspace & Data Browsing:**
   - Far-left vertical open-database rail; `Items | Queries | History` sidebar with inline expandable table columns + types; center tabbed canvas; right `Details | Assistant` inspector (`Space`).
   - Virtualized grid capable of smooth scrolling over 100k+ loaded rows (zero-copy Rust typed column lanes + disk spill for huge results).
   - Modular horizontal **Filter Bar** (`Column` · `Operator` · `Value` · `AND/OR` + raw `WHERE` mode), multi-column sorting, foreign-key inline jump arrows (`→`), pagination (`< 1 of N >`), column visibility picker.
3. **Staged Editing & Safe Mode Guardrails:**
   - **Never auto-commit:** Inline cell edits (amber), deleted rows (crimson), and newly inserted rows (emerald) stay staged locally until explicit `Commit (⌘S)` or `Discard (⇧⌘⌫)` with full **SQL Preview (`👁`)**.
   - **Safe Mode (3 Levels):** `Off`, `Alert` (confirm writes / missing `WHERE`), `Guarded` (require confirmation + optional Touch ID / Windows Hello / OS biometric auth before any mutating or DDL statement runs).
   - Full undo/redo stack keyed by primary key so staged edits survive sort, filter, and page changes.
4. **Table Structure Designer:**
   - Dedicated `Structure`, `Index`, and `Foreign Keys` views + generated `DDL` preview with the exact same staged-commit workflow.
5. **SQL & NoSQL Query Editor:**
   - Dialect-aware lexer, syntax highlighting, schema-aware fuzzy autocomplete, SQL formatter (`Beautify ⌘I`), multi-cursor editing, Vim keybinding mode, `Run Current (⌘↩)` vs `Run All (⇧⌘↩)`, transaction controls (`BEGIN`/`COMMIT`/`ROLLBACK`), query cancellation (`⌘.`), and persistent FTS5 Query History + Saved Queries in folders.
   - Non-SQL data models: native Key-Value browser/editor (Redis/Valkey/etcd) and Document collection grid + shell runner (MongoDB/DynamoDB).
6. **Data Transfer, Backup & Visualization:**
   - Streaming Export: CSV, TSV, JSON, JSONL, SQL `INSERT`, Markdown, HTML, XLSX, Parquet.
   - Streaming Import: CSV, JSON, XLSX, SQL dump files; Native Backup & Restore flows accessible directly from the Welcome window.
   - Interactive ER Diagram generator (SVG/PNG export).
7. **Built-in AI Assistant & Local MCP Server:**
   - Lives directly in the right-hand `Details | Assistant` panel (zero clutter).
   - BYOK providers (Anthropic, OpenAI, Google Gemini, xAI, Ollama, OpenAI-compatible local servers) with per-connection AI privacy policy (`Always`, `Ask`, `Never`) and schema/result consent boundaries.
   - Local authenticated **Model Context Protocol (MCP)** server + `qrybase` CLI so Claude Code, Cursor, Codex, and terminal workflows can inspect/query active sessions with explicit write-approval prompts.

### 5.2 Complete Paid / Entitlement-Gated Feature Suite (All 12 Feature Codes)

All 12 feature codes are evaluated cleanly by the client from a verified Ed25519 entitlement JWT (`qrybase-entitlement+jwt`). On **QryBase Cloud**, these map to **Pro** and **Team** tiers; on **Self-Hosted `qrybase-cloud`**, the operator's server issues entitlements for their users.

| Feature Code | Execution Location | Requirement Summary |
| :--- | :--- | :--- |
| `compare_sync` | **Client (`qrybase-core`)** | Side-by-side schema and row-level data diff between any two connections with reviewable SQL migration script generation. |
| `data_rewind` | **Client (`qrybase-core`)** | Local transactional mutation ledger recording before/after values of committed edits with point-in-time row restore. |
| `query_insights` | **Client (`qrybase-core`)** | Execution telemetry store (local SQLite): most-run queries, slowest queries, P50/P95 trends, latency regressions, visual `EXPLAIN` plan trees. |
| `result_charts` | **Client (Native UI)** | Instant native bar, line, area, pie, and scatter charts over any loaded result set with PNG/SVG export. |
| `encrypted_export` | **Client (`qrybase-core`)** | Argon2id + AES-256-GCM encrypted `.qrybase` connection & credential archive export/import. |
| `env_var_references` | **Client (`qrybase-core`)** | `${VAR}` and typed external secret manager references (`op://`, Vault KV/DB, AWS Secrets Manager) with per-destination user consent. |
| `linked_folders` | **Client (`qrybase-core`)** | Live filesystem watcher mounting local/Git directories of `.sql` scripts and connection definitions directly into the sidebar. |
| `team_catalog` | **Client (`qrybase-core`)** | Git/shared-drive connection publishing (explicitly stripped of passwords & startup commands) for read-only team onboarding. |
| `icloud_sync` | **Apple CloudKit** | Optional Apple-only sync across Mac, iPhone, and iPad using PixelHaven's CloudKit schema (alternative to QryBase Sync). |
| `service_sync` | **Client + `qrybase-cloud`** | Cross-platform zero-knowledge E2EE Sync (Suite `qb1`) for connections, folders, tags, profiles, settings, secret envelopes, and query history across all 5 OSes. |
| `team_library` | **Client + `qrybase-cloud`** | Shared E2EE Team Connections, Folders, and Saved Queries with field-level conflict resolution (`Keep Mine` / `Keep Theirs`), team key rotation, roles, seats, and invitations. |
| `shared_links` | **Client + `qrybase-cloud` + Web** | Share SQL + lossless result snapshots (up to 8 MiB, 100 columns) with client-side PII/secret scanning & column masking (`Keep`/`Mask`/`Remove`), optional password, expiry, browser viewer (`share.qrybase.dev/s/<token>`), and `qrybase://share?token=<token>` deep link. |

---

## 6. Database Engine Support Matrix

### Tier 1 — Built-In Rust Drivers (Compiled into `qrybase-core` across ALL 5 platforms)
1. **PostgreSQL** (+ CockroachDB, Supabase, Neon, AlloyDB, Amazon Aurora PG)
2. **MySQL & MariaDB** (+ PlanetScale, TiDB, OceanBase, Amazon Aurora MySQL)
3. **SQLite** (bundled latest, WAL-safe, LibSQL/Turso HTTP)
4. **DuckDB** (bundled with JSON & Parquet extensions)
5. **Microsoft SQL Server** (TDS 8.0, TLS, Kerberos/NTLM/Entra ID)
6. **ClickHouse** (native HTTP/TLS streaming)
7. **Redis & Valkey** (cluster, sentinel, numbered DBs, key-value UI)
8. **MongoDB** (BSON 3, SRV DNS seed lists, document grid + shell)
9. **Cassandra & ScyllaDB** (CQL paging, TLS)

### Tier 2 — Signed Driver Plugin ABI (`updates.qrybase.dev/plugins/v3.json`)
Loadable out-of-process or ABI-stable dynamic driver plugins verified with PixelHaven's Ed25519 plugin signing key:
- Oracle, Snowflake, Google BigQuery, Google Cloud Spanner, Amazon Redshift, AWS DynamoDB, Databricks, Trino, Elasticsearch / OpenSearch, Apache Kafka, Neo4j, Qdrant, Weaviate, Typesense, SurrealDB, InfluxDB, Cloudflare D1 / R2 SQL, Firebase, etcd, Memcached, SAP HANA, Teradata.

---

## 7. Non-Functional Requirements & Quality Bars

- **Cold Start:** `< 350 ms` on Apple Silicon macOS & Linux; `< 500 ms` on Windows Native AOT.
- **Idle Memory Footprint:** `< 85 MB` RSS with 1 active PostgreSQL session (compared to 400–900 MB for Electron/JVM clients).
- **Large Result Stability:** Opening a 10M-row table must fetch Page 1 in `< 100 ms` using row-count estimates before optional exact `COUNT(*)`; loading a 100k-row query result must stay under configurable byte limits via typed column chunks and memory-mapped spill files.
- **Offline Resilience:** Local edits, saved queries, query history, cached entitlements (up to 14 days online / 366 days offline), and pending sync outboxes work cleanly offline and reconcile deterministically on reconnect.
- **Privacy & Trust:** Zero forced login, zero forced AI, zero telemetry on self-hosted/local usage, zero plaintext secret exposure to any sync server.

---

## 8. Milestone 0 Decisions

1. **Open-Source License (Locked at M0):** **Apache-2.0** across the entire QryBase monorepo (`LICENSE` + `NOTICE`).
2. **App Icon Master (Locked at M0):** **Concept B (Isometric Stacked `Q` & Query Beam)** from `brand/mockups/icon-concept-b-isometric-q.jpg`, with a simplified flat monochrome derivative for `16px`/tray/menu-bar surfaces (`brand/icons/`).
3. **Billing Provider for Hosted QryBase Cloud (`PROFILE=saas` — deferred to M6):** Stripe, Paddle, or Polar for managed Pro/Team seat checkout (`internal/billing` remains behind a clean interface and unmounted in `PROFILE=selfhosted`).
