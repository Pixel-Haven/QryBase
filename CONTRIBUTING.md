# Contributing to QryBase

Thank you for your interest in **QryBase** by **PixelHaven** (`https://qrybase.dev`).

## Clean-Room IP Policy

QryBase is an **Apache-2.0, 100% clean-room** implementation. Every contributor agrees that:

1. All code, SQL, schemas, tests, documentation, and visual assets submitted are original works authored cleanly against the specifications in `docs/`.
2. No source files, code snippets, proprietary assets, reverse-engineered code, or comments from TablePlus, TablePro, or any other proprietary or incompatible-license database client may be copied or ported into this repository.

## Engineering Guardrails

Read [AGENTS.md](AGENTS.md) and the relevant specification under `docs/` before contributing:

- **Core-First:** All non-UI logic (drivers, SQL tooling, Safe Mode, Suite `qb1` E2EE, Sync, Pro workbench features) lives in `core/` (Rust).
- **UI Palette:** Pure neutral `R = G = B` charcoal dark mode (`#191919`–`#232323`) and pure neutral light mode (`#FFFFFF`–`#F5F5F5`); zero blue-grey/slate tints.
- **Security:** Never log credentials, tokens, recovery keys, or private keys. Never commit `.env` files or key material.

## Quality Checks

Run all repository checks before opening a pull request:

```sh
task lint
task test
task openapi:validate
```

## Commits

Use [Conventional Commits](https://www.conventionalcommits.org/):

- `feat(cloud): add OAuth2 PKCE authorization handler`
- `fix(core): prevent panic on malformed DSN`
- `docs(openapi): define /v2/sync/scopes cursor error`
