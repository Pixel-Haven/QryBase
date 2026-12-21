# Changelog

All notable changes to **QryBase** are documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/).

## [v0.2.2](https://github.com/Pixel-Haven/QryBase/compare/v0.2.1...v0.2.2) — 2026-12-21

### Added

- **sync:** add Organizations, nested org teams, invitation acceptance, and multi-scope E2EE sync across cloud, core, portal, macOS, Linux, and Windows ([`2273008`](https://github.com/Pixel-Haven/QryBase/commit/227300820cb7bdf467e8c6d25895ef48ed4c4a66))
- **web:** make competitor benchmarks honest across all 4 clients and macOS/Linux/Windows ([`127c6d7`](https://github.com/Pixel-Haven/QryBase/commit/127c6d76a5ac06926b08f1e70d98a656c743f721))
- **ui,web:** unify workbench chrome and tabs across macOS, Linux, and Windows; fix hero pill alignment and add real client comparisons ([`256edd5`](https://github.com/Pixel-Haven/QryBase/commit/256edd5f43d134a9c04e892ab3ad8927f21c95a7))
- **web:** build original QryBase interactive design across homepage and subpages ([`6edba40`](https://github.com/Pixel-Haven/QryBase/commit/6edba40086ea38504640d8abccecbe631bbe23dd))
- **web:** redesign qrybase.dev with interactive 3D voxel stage, multi-dialect workbench, and Pixel Haven visual polish ([`798fd4e`](https://github.com/Pixel-Haven/QryBase/commit/798fd4ead3c7613a3d561fa88ceb808aa400eb23))

### Maintenance & CI

- **cloud:** use tagged switch on sync scope_type for staticcheck QF1003 ([`9314bf8`](https://github.com/Pixel-Haven/QryBase/commit/9314bf8450945bef5b9abe248d1b578da5c3ee09))

**Full Changelog:** https://github.com/Pixel-Haven/QryBase/compare/v0.2.1...v0.2.2

## [v0.2.1](https://github.com/Pixel-Haven/QryBase/compare/v0.2.0...v0.2.1) — 2026-12-15

### Added

- **kafka,import:** add Import Config menu next to Test Connection and Redpanda, Lenses.io, and client.properties importers ([`d872025`](https://github.com/Pixel-Haven/QryBase/commit/d872025060a7d34ca55517c069ce7b8e81e61be2))

**Full Changelog:** https://github.com/Pixel-Haven/QryBase/compare/v0.2.0...v0.2.1

## [v0.2.0](https://github.com/Pixel-Haven/QryBase/compare/v0.1.0...v0.2.0) — 2026-12-15

### Added

- **kafka:** add native Apache Kafka engine (pure-Rust wire protocol, TLS/SASL, FFI, Apple/Windows/CLI, web) ([`3a1b4bd`](https://github.com/Pixel-Haven/QryBase/commit/3a1b4bd77a2040c6764d73c1f13e3ee409559d5d))
- **web,windows:** ship native Windows WinUI 3 GUI download on qrybase.dev ([`2957608`](https://github.com/Pixel-Haven/QryBase/commit/2957608384640f5206195fcac6af95b5121d7feb))
- **release,ci,windows:** automate Windows WinUI 3 releases, semver tags, changelogs, and CI path filters ([`43e1259`](https://github.com/Pixel-Haven/QryBase/commit/43e12592bc36f6c2a2db4be3d0895a12df6a1f9a))
- **apps,web:** add visible checking-for-updates indicators and update website workbench preview with vivid SQL highlighting ([`967d99a`](https://github.com/Pixel-Haven/QryBase/commit/967d99a45d4a554ae1d6d80e61eb3918c8d5e555))
- **web:** icon-first navbar (GitHub, theme, AI Agents, Donate) and syntax-highlighted SQL + AI workbench preview ([`8e82bf0`](https://github.com/Pixel-Haven/QryBase/commit/8e82bf0ef3d5e40564f75617b17b985dca99864c))
- **web:** serve GitHub Release download fallback in Cloudflare Pages _worker.js ([`1eb8a03`](https://github.com/Pixel-Haven/QryBase/commit/1eb8a0370099a647f3a17eaf2caa6508e6ec4452))

### Fixed

- **windows,release:** keep EnableMsixTooling enabled for unpackaged WinUI 3 dotnet publish ([`35e1630`](https://github.com/Pixel-Haven/QryBase/commit/35e16303a3089fd8d7b5e0c438971f2cd7208c9f))
- **ci:** pin workspace path dependency versions in Cargo.toml for cargo-deny ([`2d75704`](https://github.com/Pixel-Haven/QryBase/commit/2d7570467b65ead965bb4a258553c7132e273326))
- **ci,security:** upgrade rusqlite 0.44 (CVE-2026-119375), tune deny.toml, and resolve golangci-lint v2.11.4 checks ([`5cc2dd1`](https://github.com/Pixel-Haven/QryBase/commit/5cc2dd1f473b3d4b6446048221693df8d8779101))
- **ci:** sync C FFI header, apply rustfmt/gofmt, and resolve all golangci-lint findings ([`7cebd08`](https://github.com/Pixel-Haven/QryBase/commit/7cebd08839b1101cf1b969ee3fbad23d4033faed))
- **web:** redirect /downloads binaries to GitHub Releases before Pages SPA fallback ([`2379f69`](https://github.com/Pixel-Haven/QryBase/commit/2379f692ad1549ab79e7d080f0ea3952802f9a4b))

**Full Changelog:** https://github.com/Pixel-Haven/QryBase/compare/v0.1.0...v0.2.0

## [v0.1.0](https://github.com/Pixel-Haven/QryBase/releases/tag/v0.1.0) — 2026-12-15

### Added

- **billing,web:** add public one-time Swipe Donate page and prominent Donate buttons ([`40655f6`](https://github.com/Pixel-Haven/QryBase/commit/40655f6bc8c004b287203dd9319fb4f33bcc462a))
- **billing:** integrate Swipe Merchants API as default payment processor with Standard Webhooks & Portal checkout ([`81781da`](https://github.com/Pixel-Haven/QryBase/commit/81781da9b46b0b2a41313fe6a0a6e193cbc647f5))
- **ai:** inline SQL AI composer (⌘⇧K), selection context editing, EXPLAIN verification, and free daily Cloudflare AI (build 7) ([`19196be`](https://github.com/Pixel-Haven/QryBase/commit/19196be8e39a85f9f6eae4e3ef90860ea2261eb6))
- **macos:** sign releases with Developer ID Application, Team-OU requirement, and session Keychain cache (build 6) ([`a1a3825`](https://github.com/Pixel-Haven/QryBase/commit/a1a382557f30f8d20c5a66d4af6fe42a0d80e75e))
- **web:** add Plan & Subscription UI in portal and deep-link pricing CTAs ([`4fe988d`](https://github.com/Pixel-Haven/QryBase/commit/4fe988db24009bed5e9523f23c3ec0a5118af594))
- **scripts,web:** add Before/After connection scripts with Force-Quit watchdog, full Pricing page, and updated Docs ([`551240e`](https://github.com/Pixel-Haven/QryBase/commit/551240eb629672eb8d748f2bf2098c622fa22e82))
- **ai,prod:** add Cloudflare Workers AI provider, Argon2id prod login, and account/docs/share subdomains ([`7ad6559`](https://github.com/Pixel-Haven/QryBase/commit/7ad65595613cec070f20831f6a038191c95af69c))
- **ai,ota:** add multi-provider AI assistant and signed server-dispatched OTA updates ([`01e2bec`](https://github.com/Pixel-Haven/QryBase/commit/01e2bec83d87df646c690febfaa667ee0c41a96a))
- **web:** radically simplify human website, gate portal behind clean sign-in, and add dedicated For AI Agents hub + llms.txt ([`318c19f`](https://github.com/Pixel-Haven/QryBase/commit/318c19fcd6e4b5987996b8be8cf2f55588c5b2af))
- **web:** use full-height slide-in side nav drawers across mobile navigation, docs, and portal ([`77dd8d1`](https://github.com/Pixel-Haven/QryBase/commit/77dd8d1a41d120e66457973cf717b4761faac708))
- **web:** optimize mobile navigation, collapsible docs TOC, portal pills, and responsive layouts ([`53d7d16`](https://github.com/Pixel-Haven/QryBase/commit/53d7d164852e5ee6a05e4f86c9b5fe99886300b0))
- **macos,core:** smart Cmd+W tab close, multi-dialect syntax editor, async DB I/O & tab caching ([`29093f9`](https://github.com/Pixel-Haven/QryBase/commit/29093f9c0b6847ee19887cd13c5fd8ed5e06cbb9))
- **apple,mysql:** add MySQL/MariaDB driver, 23-engine picker, New Database, lazy DB load, and unified macOS chrome ([`44c66c6`](https://github.com/Pixel-Haven/QryBase/commit/44c66c632d7e4286b1fb12734e3d848d6c553cd6))
- **apple,postgres:** fix AWS RDS TLS Require/Prefer parity and redesign macOS connection settings UI ([`aa1db71`](https://github.com/Pixel-Haven/QryBase/commit/aa1db717b55ef6dafa30f9b5c101ef2e82d29d52))
- **release:** add multi-platform release builder, web downloads UI, and PixelHaven deploy stack ([`17803c3`](https://github.com/Pixel-Haven/QryBase/commit/17803c350486a79525e621b514a7b3f234daafa6))
- **web,cloud,core,apple:** second-pass sweep fixes, qrybase.dev website, docs, and live Account Portal ([`69492c0`](https://github.com/Pixel-Haven/QryBase/commit/69492c09d08805ee2cd2a076722097a91f7dd8a9))
- **m5,m6:** add Tier-2 plugin ABI, share viewer, Helm chart, CORS, and native CI ([`53d8e76`](https://github.com/Pixel-Haven/QryBase/commit/53d8e76b8da30fbc9531974af276221470faddcb))
- **linux,windows:** add native GTK 4/libadwaita and WinUI 3 Native AOT shells ([`99ecee4`](https://github.com/Pixel-Haven/QryBase/commit/99ecee46d71baac2d437dd879ccb95cef7abf202))
- **apple:** build native macOS 5-zone TablePlus app and iOS/iPadOS shell over Rust libqb_ffi ([`2bb6de6`](https://github.com/Pixel-Haven/QryBase/commit/2bb6de6e689d90405671f7eca84bf4404d0ceb16))
- **core:** complete qrybase-core Rust engine, Suite qb1 Sync, AI/MCP/CLI, and C FFI ABI ([`118b47c`](https://github.com/Pixel-Haven/QryBase/commit/118b47c08c928452fc6e934023010820bc40076e))
- **core:** implement qb-storage, qb-foreign-import, qb-export, qb-compare, qb-session, and Tier-1 drivers ([`52c7ce0`](https://github.com/Pixel-Haven/QryBase/commit/52c7ce063c898eda2d8ea1995c6122d178a3f48c))
- **core:** implement qb-core, qb-sql, Suite qb1 qb-keys, and qb-records ([`3ff95e2`](https://github.com/Pixel-Haven/QryBase/commit/3ff95e2251d3e98d8b78f5998aed1e031526357b))
- **cloud:** implement qrybase-cloud Go + PostgreSQL 18 modular monolith and Docker Compose ([`9755533`](https://github.com/Pixel-Haven/QryBase/commit/9755533b199d25a387156b36db6e9d0e8ca3e7ff))
- **core,cloud:** scaffold Rust Cargo workspace and qrybase-cloud Go module ([`c82c282`](https://github.com/Pixel-Haven/QryBase/commit/c82c282d8270fe039e25b1e231452a7eea9846b1))
- **openapi:** author canonical /v2 OpenAPI contract and validator ([`e6fc69f`](https://github.com/Pixel-Haven/QryBase/commit/e6fc69f5077ff8b578ac6812cca4e1eb80fc3880))
- **brand:** add Concept B master vector icons and asset generator ([`baaa8a0`](https://github.com/Pixel-Haven/QryBase/commit/baaa8a025064d81dec7926eb87da3356f3ab0161))

### Fixed

- **billing:** support both base64 and raw-tail Swipe webhook keys and short_code matching ([`18aa78d`](https://github.com/Pixel-Haven/QryBase/commit/18aa78d979d878f26ff44d538a1750af52ae350d))
- **billing:** reconcile Swipe webhooks against pending payment IDs when reference is populated post-payment ([`9cb8453`](https://github.com/Pixel-Haven/QryBase/commit/9cb8453e5c984e2f464dc8a980beffedee7a3731))
- **macos,web:** add close/quit confirmation dialog, crisp tab selection, and fix Cloudflare Pages subdomain routing ([`4fc251d`](https://github.com/Pixel-Haven/QryBase/commit/4fc251d36bfa305512251dcdc9c95c92dd83365f))
- **apple:** handle macOS Dock reopen after window close and clean quit with open sheets ([`e150c4f`](https://github.com/Pixel-Haven/QryBase/commit/e150c4fb94221172ad89fa788fd349be9315654f))
- resolve 390 defects across 26-round full-stack security, dialect, and platform hardening pass ([`32aee46`](https://github.com/Pixel-Haven/QryBase/commit/32aee46097ebfc40631681b5ece45210c449ae5f))
- **audit:** exhaustive 100%-inventory security, reliability, and UX hardening pass ([`43eefb8`](https://github.com/Pixel-Haven/QryBase/commit/43eefb85e5743c6913d0226d1b61986d7ff550ee))
- **all:** pass 10 release-readiness, apple ui/session polish, portal origin/pkce & go error mapping ([`c24b42c`](https://github.com/Pixel-Haven/QryBase/commit/c24b42cb3233fd203a26a897dd22efc68dda918c))
- **all:** pass 9 Safe Mode bypass hardening, PG/Redis driver fixes, and cloud race fixes ([`83e446a`](https://github.com/Pixel-Haven/QryBase/commit/83e446a9f8ad68afa9473d93dcdd91c467e449cd))
- **all:** pass 8 hardening across core, cloud, helm, apple, windows, and web ([`7a690fc`](https://github.com/Pixel-Haven/QryBase/commit/7a690fc3d37c2ce5e81e383d71d28f5592dd3b71))
- **all:** pass 7 hardening across core, cloud, apple, linux, web, and CI ([`cb2ed6a`](https://github.com/Pixel-Haven/QryBase/commit/cb2ed6a62d309da53fdecb5bf684e601ceb5eeaa))
- **all:** pass 6 hardening across core, cloud, apple, and portal ([`5a47599`](https://github.com/Pixel-Haven/QryBase/commit/5a4759946dd6fff435bba4740a9b456949362ca4))
- **all:** pass 5 security, parser, driver, cloud, and native shell hardening ([`e8954dc`](https://github.com/Pixel-Haven/QryBase/commit/e8954dcf2e79bc1bb1efaf4cc7121cc0ac22b9bc))
- **all:** pass 4 hardening across core, cloud, apple, helm, and web ([`f203541`](https://github.com/Pixel-Haven/QryBase/commit/f203541013c539fc53d962031294579d076ca2d3))
- **all:** deep pass 3 across PG18 types, Redis, SQL Safe Mode, RBAC, Apple, Linux, Windows, and Portal ([`8263069`](https://github.com/Pixel-Haven/QryBase/commit/8263069a7e827f5ccba5b5b5bb371ee758337070))
- **sweep:** resolve core Safe Mode, ledger undo, MCP/CLI, FFI, Apple, Linux, Windows, and Web issues ([`2b948d4`](https://github.com/Pixel-Haven/QryBase/commit/2b948d43b1e682cf2a072c77653df726d3ac72fe))

### Maintenance & CI

- **web,meta:** link public Pixel-Haven/QryBase GitHub repository across site and manifests ([`a851013`](https://github.com/Pixel-Haven/QryBase/commit/a851013bb83e2ec96ff853d048baa0c3ba64ad78))
- **apps:** verify native macOS, iOS, Linux GTK 4, Windows interop, and CLI/MCP apps and fix issues ([`b022bf4`](https://github.com/Pixel-Haven/QryBase/commit/b022bf4cf4458e9667b01b9e18fc1978d0975ab6))
- add OpenAPI, Rust, and Go/Postgres 18 workflows and complete M0 ([`0823cea`](https://github.com/Pixel-Haven/QryBase/commit/0823cea7cf115026d38e7ffb13228ea656253149))
- **repo:** initialize QryBase monorepo, Apache-2.0 license, and specs ([`9a34025`](https://github.com/Pixel-Haven/QryBase/commit/9a340254478327327c534a5fc0fa9b06279a585f))
