# QryBase — Clean-Room System Architecture

- **Product:** QryBase by PixelHaven (`https://qrybase.dev`)
- **Codename:** Project Page0
- **Core Stack:** Rust (`core/`) · Go + PostgreSQL 18 (`cloud/`) · Swift/AppKit/SwiftUI (`apple/`) · Rust/GTK 4/libadwaita (`linux/`) · C#/WinUI 3/Direct2D (`windows/`) · HTML/CSS/JS (`web/`)

---

## 1. Architectural Philosophy: Core-First, Native Shells

QryBase avoids two industry traps:
- **No Electron / WebView wrappers:** Every OS uses its native UI toolkit, text stack, scrollbar physics, Keychain/Credential Manager, and accessibility tree.
- **No duplicated multi-language business logic:** Unlike legacy tools that maintained separate Swift and Rust driver stacks, **100% of QryBase's non-UI engineering lives once inside `core/` (`qrybase-core`)**. All 5 OS targets consume the exact same drivers, SQL grammar engine, Safe Mode policy engine, staged-edit diff engine, Compare & Sync engine, Data Rewind ledger, E2EE Suite `qb1` crypto, and Sync state machine from Day 1.

```mermaid
flowchart TB
    subgraph Shells["Thin Native UI Shells (Zero Database / Sync / Crypto Logic)"]
        MAC["macOS\nSwift 6 · AppKit + SwiftUI"]
        IOS["iOS & iPadOS\nSwift 6 · SwiftUI + Live Activities"]
        LIN["Linux\nRust · GTK 4 + libadwaita"]
        WIN["Windows\nC# · WinUI 3 (Native AOT) + Direct2D"]
    end

    subgraph Bridge["FFI & Performance Seam"]
        UNIFFI["UniFFI Async API\n(Sessions, Account, Sync, AI, MCP, Pro Tools)"]
        CABI["Zero-Copy C Grid & Editor ABI\n(qb-ffi: Virtual Viewport Fetch + Typed FFI Sessions)"]
    end

    subgraph Core["core/ — Clean-Room Rust Workspace (qrybase-core)"]
        DOMAIN["qb-core\n(Domain Models, Driver/Transport Specs, Error Codes, Keymaps)"]
        DRV["drivers/* + Plugin ABI\n(PG, SQLite, Redis + Ed25519 Tier-2 Plugin ABI)"]
        SQL["qb-sql & qb-session\n(Dialect Lexer, Script Splitter, Formatter, Completion, Safe Mode, Staged Diff)"]
        PRO["qb-compare · qb-export · qb-foreign-import"]
        STORE["qb-storage & qb-records\n(Connections, SQLite WAL History/Data Rewind/Insights, Canonical Record Merge)"]
        SYNC["qb-keys (Suite qb1) · qb-cloud-api · qb-account · qb-sync"]
        EXT["qb-ai · qb-mcp · qb-cli"]
    end

    subgraph Cloud["cloud/ — qrybase-cloud (Go + PostgreSQL 18 Modular Monolith)"]
        API["api.qrybase.dev/v2 & account.qrybase.dev\n(or any Self-Hosted HTTPS Origin)"]
    end

    MAC & IOS & WIN --> UNIFFI & CABI
    LIN --> DOMAIN & SQL & PRO & SYNC & EXT
    UNIFFI & CABI --> DOMAIN & SQL & PRO & SYNC & EXT
    SQL --> DRV & DOMAIN
    DRV --> DOMAIN
    SYNC -->|"HTTPS /v2 + Bearer + DPoP"| API
```

---

## 2. Monorepo Directory Topology

```text
QryBase/
├── AGENTS.md
├── README.md
├── Cargo.toml                    # Root Rust workspace (core/crates/*; linux/ has its own GTK4 workspace)
├── brand/
│   ├── icons/                    # Concept B SVG masters & generated platform icons (.icns/.ico/AppIcon)
│   └── mockups/                  # Approved visual identity & 1:1 TablePlus UI mockups
├── docs/                         # Specifications (PRD, Architecture, Cloud/Sync, Design, Roadmap)
├── core/
│   ├── openapi/v2.openapi.json   # Canonical /v2 API contract shared with cloud/
│   └── crates/
│       ├── qb-core/              # Zero workspace deps: domain models, TransportSpec, keymaps, Safe Mode rules
│       ├── qb-sql/               # Per-dialect lexer, statement/batch splitter, formatter, completion
│       ├── qb-storage/           # Atomic safe writes (0600+fsync+rename), SQLite WAL history, Data Rewind & Query Insights
│       ├── qb-session/           # Primary-Key staged diff ledger, SQL Preview, Filter Bar builder, ByteLimitSink
│       ├── qb-export/            # Streaming CSV/TSV/JSON/JSONL/SQL INSERT/Markdown/HTML exporters
│       ├── qb-compare/           # Schema & data diff engine + SQL migration planner
│       ├── qb-foreign-import/    # TablePlus (Connections.plist), Sequel Ace, DBeaver, DataGrip importers
│       ├── qb-records/           # Canonical synced record IDs, wire schemas, field approval classes, 3-way merge
│       ├── qb-keys/              # Zero-I/O Suite qb1 E2EE (HPKE X25519, Ed25519, DPoP, SAS, QR)
│       ├── qb-cloud-api/         # Generated /v2 HTTP client + RFC 9457 Problem Details + 429 Retry-After
│       ├── qb-account/           # OAuth2 PKCE, device registration, Ed25519 entitlement/license gate, shares
│       ├── qb-sync/              # Unified sync engine (QryBase Sync) & Team Library host
│       ├── qb-ai/                # BYOK provider protocols (Anthropic, OpenAI, Gemini, Ollama) + model catalog
│       ├── qb-mcp/               # Local authenticated MCP server + write-approval host callback
│       ├── qb-plugin-abi/        # Ed25519-signed Tier-2 driver plugin catalog & RPC framing
│       ├── qb-cli/               # `qrybase` CLI talking to local MCP server or direct headless runs
│       ├── qb-ffi/               # Static/dynamic C ABI (`include/qrybase_ffi.h`, `src/lib.rs`) for Apple & Windows
│       └── drivers/
│           ├── postgres/         # PostgreSQL, CockroachDB, Neon, Supabase, Aurora PG (TLS/SCRAM-SHA-256)
│           ├── sqlite/           # Bundled SQLite + WAL
│           └── redis/            # Redis & Valkey (RESP2/RESP3 + TLS Key-Value model)
├── cloud/                        # Go + PostgreSQL 18 modular monolith (see CLOUD_AND_SYNC_SPEC.md)
├── apple/                        # SwiftPM package (`Package.swift`): QryBaseKit, QryBaseMac, QryBaseMobile
├── linux/                        # GTK 4 + libadwaita Rust app (`linux/crates/app`)
├── windows/                      # C# WinUI 3 Native AOT solution (`QryBase.slnx`, `QryBase.App`)
└── web/                          # qrybase.dev landing/docs, account portal & share.qrybase.dev viewer
```

---

## 3. Strict Rust Crate Dependency Rules

Enforced in CI via `cargo-deny` and workspace review:
1. **`qb-core` depends on NO other workspace crate.** Pure domain models, driver/transport specs (`TransportSpec`, `DriverCapabilities`, `QueryRequest`), `DataModel` (`Sql` | `KeyValue` | `Document`), `SafeModeLevel`, `ErrorCode`, and `KeymapPreset`.
2. **Drivers never depend on each other or on `qb-session`.** Every network driver receives a `TransportSpec` (`DirectTcp` | `UnixSocket` | `SshForward` | `InProcessSsh`) so SSH jump hosts and TLS verification work uniformly across all engines.
3. **`qb-keys` does ZERO I/O.** No `tokio`, no network, no filesystem, no SQLite—pure deterministic cryptography over `aws-lc-rs` so every primitive is fuzz-tested and KAT-verified.
4. **No GUI toolkit in `core/`.** Screen states, counts, pending-change badges, and error codes cross the boundary as typed enums/structs; each native shell renders localized UI chrome.
5. **Single TLS Crypto Provider (`aws-lc-rs`).** Every driver, HTTP client, SSH transport, and crypto primitive routes through `rustls` + `aws-lc-rs` + `rustls-native-certs` (eliminating OpenSSL/ring bloat and respecting corporate root CAs).

---

## 4. High-Performance Data Pipeline & FFI Seam

To achieve TablePlus-grade 120 FPS scrolling over massive tables across Swift, GTK, and WinUI 3:

### 4.1 Typed Column Lanes & Bounded Result Sets
- Drivers stream batches into a `ColumnarResultSet` as **columnar typed lanes** (Int64, Float64, Decimal, UTF-8 String, Bool, Timestamp, JSON, Binary, Null bitmap) rather than heap-allocating boxed enums per cell.
- `ByteLimitSink` enforces a strict in-memory byte ceiling and truncates cleanly (`truncated = true`) when exceeded so the app never OOMs on an accidental `SELECT * FROM huge_table` (with optional disk-backed spilling planned for future large-table streaming).
- In-memory column sorting runs off the UI thread and honors cancellation tokens.

### 4.2 Zero-Copy C Grid & Syntax ABI (`qb-ffi/src/lib.rs`)
- **Why C ABI alongside UniFFI:** Passing 50,000 grid cells through serialized UniFFI structs causes GC/ARC churn. Instead, `qb-ffi` exposes a compact flat C ABI (`qb_cursor_fetch_viewport_json`) that fetches only the **visible viewport window** (e.g., rows `120..165`) on demand from the active cursor.
- Similarly, `qb_sql_highlight_tokens_json` and `qb_sql_split_statements_json` accept UTF-8 editor buffers and return flat token/statement spans for native AppKit `NSTextStorage`, Direct2D `IDWriteTextLayout`, and `GtkSourceView`.

### 4.3 Staged Diff & Primary-Key Change Tracker (`qb-session`)
- Every table grid maintains an in-memory **Pending Change Ledger** keyed by Primary Key (or rowid/CTID fallback) so staged edits survive client/server sorting, filtering, and page navigation.
- Tracks 4 explicit cell/row states consumed directly by the UI: `Clean`, `Modified(old, new)`, `Deleted`, `Inserted`.
- Generates a deterministic, dialect-escaped **SQL Preview** (`👁`) before executing inside a single atomic transaction on `Commit (⌘S)`, recording committed deltas into `qb-storage`'s local Data Rewind journal for one-click Data Rewind.

---

## 5. Platform Seams (Host Injection Traits)

Every OS-specific capability enters `qrybase-core` through explicit host traits:

| Seam | macOS / iOS (`apple/`) | Linux (`linux/`) | Windows (`windows/`) |
| :--- | :--- | :--- | :--- |
| **Secret Vault** | Apple Keychain (`ThisDeviceOnly` for device keys) | Secret Service / Keyring via `oo7` | Windows Credential Manager (`QryBase/*`, multi-part chunking > 2560 B) |
| **OAuth Browser & Redirect** | `ASWebAuthenticationSession`, custom scheme `dev.qrybase:/oauth/callback` | `gtk::UriLauncher`, RFC 8252 loopback `127.0.0.1:0` | Shell URI launch, RFC 8252 loopback `127.0.0.1:0` |
| **Machine ID Derivation** | Platform UUID → HMAC-SHA256 (`dev.qrybase.app`) | `/etc/machine-id` → HMAC-SHA256 (`dev.qrybase.QryBase`) | `HKLM\...\MachineGuid` → HMAC-SHA256 (`dev.qrybase.windows`) |
| **SSH Tunneling** | System OpenSSH + in-process `russh` (iOS always `russh`) | System OpenSSH + `SSH_AUTH_SOCK` | In-process `russh` + OpenSSH pipe / Pageant |
| **Managed Policy (MDM)** | Managed `NSUserDefaults` / MobileConfig profile | `/etc/qrybase/policy.json` | Windows Registry `HKLM\Software\Policies\PixelHaven\QryBase` |
| **Biometric Safe Mode** | Touch ID / Face ID (`LocalAuthentication`) | Polkit / OS prompt | Windows Hello (`UserConsentVerifier`) |

---

## 6. Driver Plugin ABI (Tier-2 Engines)

- **Tier-1 drivers** (9 core engines) compile statically into `qrybase-core` for instant zero-config availability on all 5 platforms.
- **Tier-2 drivers** (Oracle, Snowflake, BigQuery, Kafka, DynamoDB, Elasticsearch, etc.) run as isolated **Plugin Processes** speaking length-prefixed binary RPC over a private Unix socket / named pipe (`PluginProtocol v1`).
- Plugins are distributed via `https://updates.qrybase.dev/plugins/v3.json` (or an organization's self-hosted mirror), verified offline using PixelHaven's Ed25519 manifest signature (`QryBasePluginRegistryPublicEDKey`) plus per-binary SHA-256 checksums before execution.
- Process isolation ensures heavy or proprietary C libraries (e.g., Oracle Instant Client, SAP HANA) can never crash the main QryBase UI process.
