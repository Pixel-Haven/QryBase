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

## Repository Layout

| Path | Description |
| :--- | :--- |
| `core/` | 20-crate clean-room Rust workspace (`qb-core`, `qb-sql`, `qb-keys` Suite `qb1` E2EE, `qb-records`, `qb-storage`, `qb-foreign-import`, `qb-export`, `qb-compare`, `qb-session`, `qb-cloud-api`, `qb-account`, `qb-sync`, `qb-ai`, `qb-mcp`, `qb-plugin-abi`, `qb-cli`, `qb-ffi`, plus SQLite, PostgreSQL & Redis drivers) and canonical `core/openapi/v2.openapi.json` |
| `cloud/` | Go + PostgreSQL 18 `qrybase-cloud` modular monolith (`PROFILE=saas|selfhosted`), multi-stage distroless `Dockerfile`, Docker Compose stack (`cloud/deploy/`), and Kubernetes Helm chart (`cloud/deploy/helm/qrybase-cloud/`) |
| `apple/` | Swift 6 native macOS (`QryBaseMac`) + universal iOS/iPadOS (`QryBaseMobile`) apps statically linked to `libqb_ffi.a`, plus standalone `QryBase.app` bundler |
| `linux/` | Native Rust + GTK 4 + libadwaita workbench & Flathub Flatpak manifest (`dev.qrybase.QryBase.yml`) |
| `windows/` | Native C# + WinUI 3 (Native AOT) workbench with `[LibraryImport("qb_ffi")]` interop |
| `web/` | Pure-neutral `qrybase.dev` landing site, live `account.qrybase.dev` portal (`portal.html`), and interactive `share.qrybase.dev` public snapshot viewer (`share.html`) |
| `brand/` | Concept B vector master icons, platform icon generator (`scripts/build-icons.sh`), and visual mockups |

---

## Quickstart

### 1. Run all verification checks (OpenAPI, Rust core, Go cloud)
```bash
task default
```

### 2. Build & Launch Native macOS App (`apple/dist/QryBase.app`)
```bash
./apple/Scripts/bundle-macos-app.sh
open apple/dist/QryBase.app
```

### 3. Run the `qrybase` CLI & local MCP server
```bash
cargo run --release -p qb-cli -- --help
cargo run --release -p qb-cli -- mcp ./local.db
```

### 4. Self-Host `qrybase-cloud` (Docker Compose + PostgreSQL 18)
```bash
cd cloud/deploy
cp .env.example .env
# Set SIGNING_ED25519_SEED_B64 and POSTGRES_PASSWORD in .env
docker compose up -d --build --wait
docker compose exec qrybase-cloud /qrybase-cloud bootstrap
```

---

## Code Signing & Release Verification

Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

- **Code Signing Policy:** See [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md) for signed artifact scope, team roles (MFA-enforced), build provenance, and privacy guarantees.
- **Linux OpenPGP Key:** `Pixel Haven Pvt Ltd (Release Signing Key) <releases@pixelhaven.mv>` — fingerprint `1EC1 B293 C9F2 216F 8F2B A7B9 C750 5A6C 1D3F 7ED1` (`https://qrybase.dev/gpg.asc`).

```bash
curl -fsSL https://qrybase.dev/gpg.asc | gpg --import
gpg --verify SHA256SUMS.txt.asc SHA256SUMS.txt
```

---

## License

Apache License 2.0 — see [LICENSE](LICENSE) and [NOTICE](NOTICE).
