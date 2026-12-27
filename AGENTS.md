# QryBase — Workspace Engineering Guide (`AGENTS.md`)

**QryBase** (working codename: **Project Page0**) is an open-source, clean-room native database client and self-hostable cloud platform built by **PixelHaven** (`https://qrybase.dev`).

Read the relevant specification documents in `docs/` before creating or modifying any module:

- Product scope, tiers, hosting model, and acceptance criteria: `docs/PRD.md`
- Monorepo layout, Rust core crate boundaries, and FFI contracts: `docs/ARCHITECTURE.md`
- Go + PostgreSQL 18 backend (`qrybase-cloud`), `/v2` API, and Suite `qb1` E2EE crypto: `docs/CLOUD_AND_SYNC_SPEC.md`
- Brand kit, pure-neutral color contract, and 1:1 TablePlus UI/UX parity spec: `docs/DESIGN_SYSTEM.md`
- Phased delivery milestones and definition of done: `docs/ROADMAP.md`

---

## Non-Negotiable Engineering Rules

1. **Strict Clean-Room Rule (IP Hygiene):**
   - **NEVER** copy, paste, or port source files, code blocks, assets, or comments from TablePro, TablePlus, or any other AGPL/proprietary database client.
   - All Rust, Go, Swift, C#, TypeScript, SQL, and UI code in this repository MUST be authored cleanly from scratch against the specifications in `docs/`.
2. **Core-First Unification (`core/`):**
   - 100% of business logic—database drivers, transports (TCP/TLS/SSH), SQL lexing/formatting/completion, Safe Mode gating, staged row/DDL diffing, Compare & Sync, Data Rewind, Query Insights, AI/MCP clients, Suite `qb1` E2EE cryptography, and Sync engine—lives in `core/` (Rust).
   - Platform shells (`apple/`, `linux/`, `windows/`) are thin, strictly native UI layers communicating via Cargo (`linux/`) or UniFFI + zero-copy C Grid ABI (`apple/`, `windows/`). No Electron, no WebView grids, no duplicated driver logic.
3. **Pure Neutral Charcoal UI Contract (ZERO Blue-Grey):**
   - Dark mode surfaces MUST use pure `R=G=B` neutral charcoal grays (`#191919`, `#1D1D1D`, `#1E1E1E`, `#222222`, `#232323`, `#333333`). Never introduce Tailwind slate/navy/blue-grey tints.
   - Light mode surfaces MUST use pure neutral white/gray (`#FFFFFF`, `#F5F5F5`, `#F9F9F9`, `#DCDCDC`).
   - Workspace chrome accents are dynamically driven by the active connection's environment color (`PRODUCTION` crimson `#7A0909`/`#E5484D`, `STAGING` amber `#78350F`/`#D97706`, `LOCAL` emerald `#134E2A`/`#22C55E`).
4. **1:1 TablePlus Spatial & Muscle-Memory Parity:**
   - Preserve the exact 5-zone desktop workspace layout (top single-row toolbar with full-width environment banner, far-left vertical DB rail, `Items | Queries | History` sidebar with inline expandable table columns, dense zebra grid + bottom `[ Data ] Structure  Index  + Row` footer, right `Details | Assistant` inspector) and TablePlus default keybindings (`⌘P`, `⌘E`, `⌘S`, `⌘↩`, `⌘I`, `⌘K`, `⌘0`, `Space`).
5. **Dual-Mode Hosting Integrity:**
   - Native apps MUST default out-of-the-box to PixelHaven's hosted QryBase Cloud (`https://api.qrybase.dev` / `https://account.qrybase.dev`).
   - Users MUST be able to switch to any self-hosted `qrybase-cloud` instance at runtime via the Welcome/Sign-In UI without rebuilding binaries.
   - Self-hosted deploys (`PROFILE=selfhosted`) MUST work completely air-gapped with zero runtime calls to `*.qrybase.dev` and zero telemetry.
6. **Security & Zero-Knowledge Guarantees:**
   - Database passwords, SSH keys, and query history leave a device ONLY inside Suite `qb1` E2EE envelopes (`AES-256-GCM` + HPKE `X25519` + Ed25519 signatures).
   - Never log credentials, tokens, recovery keys, or private key material. Use `secrecy`/`zeroize` in Rust and zeroized buffers in Go.
   - Edits in the data grid and structure designer NEVER auto-commit; every mutation stages locally until explicit commit (`⌘S` / `Ctrl+S`) and Safe Mode evaluation.
7. **Strict Cross-Platform 1:1 UI/UX & Feature Parity (ZERO Half-Assing):**
   - **EVERY platform — macOS, Windows, Linux, and all future platforms including mobile (iOS, iPadOS, Android) — MUST achieve full 1:1 parity in both UI/UX and functionality.**
   - **NEVER** half-ass, stub, placeholder, defer, or ship a stripped-down version of any feature on Windows, Linux, or mobile while implementing the full version only on macOS (or vice versa).
   - Every new screen, modal, database driver view, query tab, data grid action, structure editor, Safe Mode guard, AI assistant, Command Palette, Org/Team Sync workflow, Settings panel, theme mode, keyboard shortcut, and native installer MUST be implemented to the same complete standard across ALL platforms in the same effort—never as a static text placeholder or "coming soon" stub.
   - Every desktop platform MUST ship real native installers (macOS `.dmg` + `.zip`, Windows setup `.exe` + portable `.zip`, Linux `.deb`, `.rpm`, `.AppImage`, and `.tar.gz`), with the primary GUI binary cleanly named and smoke-tested in CI so it always launches its full native UI (never confused with the headless CLI binary).

---

## Planned Monorepo Layout

```text
QryBase/
├── AGENTS.md                 # Workspace engineering rules (this file)
├── README.md                 # Public overview & quickstart
├── brand/mockups/            # Approved visual identity & 1:1 TablePlus UI mockups
├── docs/                     # PRD, Architecture, Cloud/E2EE Spec, Design System, Roadmap
├── core/                     # Shared clean-room Rust workspace (qrybase-core + UniFFI/C ABI)
├── cloud/                    # Go + PostgreSQL 18 modular monolith (qrybase-cloud)
├── apple/                    # Native macOS (AppKit/SwiftUI) & iOS/iPadOS (SwiftUI) clients
├── linux/                    # Native Linux client (Rust + GTK 4 + libadwaita)
├── windows/                  # Native Windows client (C# + WinUI 3 + Direct2D)
└── web/                      # qrybase.dev marketing site, docs & share.qrybase.dev viewer
```

---

## Quality & Testing Standards

- **Rust (`core/`):** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (deny `unwrap()`, `expect()`, `panic!()` in production crate paths; use typed error codes).
- **Go (`cloud/`):** `gofmt`, `golangci-lint`, `go test -race ./...`, forward-only PostgreSQL 18 SQL migrations tested against containerized Postgres 18.
- **Crypto & Protocol:** Known-answer test (KAT) vectors for Suite `qb1` HPKE/Ed25519/envelope/SAS flows and OpenAPI `/v2` contract conformance tests shared between `cloud/` and `core/`.
- **Commits:** Conventional Commits (`feat(cloud): ...`, `fix(core): ...`, `docs(prd): ...`). Never commit secrets, `.env` files, or private signing keys.
