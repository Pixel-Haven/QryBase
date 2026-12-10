# QryBase

> **Query at native speed. Own the base.**  
> An open-source, native multi-engine database client & self-hostable sync platform by **PixelHaven** ([qrybase.dev](https://qrybase.dev)).

---

## Overview

**QryBase** (codename **Project Page0**) is a clean-room, multi-platform native database workbench built for **macOS, iOS, iPadOS, Linux, and Windows**. It combines:

- **Zero-Friction TablePlus Ergonomics:** Exact 5-zone workspace layout, pure neutral charcoal surfaces (no blue-grey tint), staged non-auto-committing row & schema diffs, dynamic environment-colored chrome, inline expandable schema trees, and TablePlus keybindings out of the box.
- **Shared Native Rust Core (`core/`):** One high-performance, UI-free Rust engine powering native AppKit/SwiftUI (Apple), GTK 4/libadwaita (Linux), and WinUI 3/Direct2D (Windows) shells—zero Electron, zero JVM.
- **Open-Source Self-Hostable Server + Managed Cloud Default (`cloud/`):** Ships preconfigured for PixelHaven's managed **QryBase Cloud** (`api.qrybase.dev` / `account.qrybase.dev`), while letting any developer or organization self-host the exact same Go + PostgreSQL 18 `qrybase-cloud` container with their own OIDC/SAML IdP and air-gapped infrastructure.
- **Zero-Knowledge E2EE Sync (Suite `qb1`):** End-to-end encrypted connections, credentials, query history, and shared Team Libraries using HPKE (`X25519` + `AES-256-GCM`), Ed25519 device/account certificates, recovery keys, and SAS device verification.

---

## Documentation Index

| Document | Purpose |
| :--- | :--- |
| [AGENTS.md](AGENTS.md) | Engineering guardrails, clean-room rules, and quality gates |
| [docs/PRD.md](docs/PRD.md) | Product vision, open-source + cloud model, full feature & engine matrix |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Clean-room Rust core, crate boundaries, UniFFI/C-ABI, platform shells |
| [docs/CLOUD_AND_SYNC_SPEC.md](docs/CLOUD_AND_SYNC_SPEC.md) | `qrybase-cloud` (Go + Postgres 18), `/v2` OpenAPI spec, Suite `qb1` E2EE |
| [docs/DESIGN_SYSTEM.md](docs/DESIGN_SYSTEM.md) | Brand kit, pure-neutral color tokens, 1:1 TablePlus UI/UX contract |
| [docs/ROADMAP.md](docs/ROADMAP.md) | Phased engineering milestones (M0 → M6) & definitions of done |

Visual brand and UI mockups live in [`brand/mockups/`](brand/mockups/).

---

## Status

**Phase:** Pre-implementation specification complete (`M0` ready).  
See [docs/ROADMAP.md](docs/ROADMAP.md) to begin **Milestone 1 (`qrybase-cloud`)** or **Milestone 2 (`qrybase-core`)**.
