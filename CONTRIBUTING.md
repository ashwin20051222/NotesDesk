# Contributing to NotesDesk

NotesDesk is a community fork of [Thought Desk](https://github.com/kusule1351-hue/thought-desk) (`AGPL-3.0-or-later`). Bug reports, fixes, performance improvements, translations, and documentation updates are welcome at [ashwin20051222/NotesDesk](https://github.com/ashwin20051222/NotesDesk).

## Before you start

- **Small fixes:** open a pull request directly.
- **Bigger changes** (new features, new dependencies, schema changes): open an issue first to discuss the approach.
- **Security problems:** please report vulnerabilities privately — see [`SECURITY.md`](SECURITY.md).

## Setting up

See **Build from Source** in [`README.md`](README.md). In short:

```bash
npm ci
npm run app        # desktop app with hot reload
npm run dev        # browser UI preview with mock backend
```

## Before opening a pull request

Run the checks and secret scanner:

```bash
npm run check                  # TypeScript + Svelte check
npm run i18n                   # locale completeness & key check
npm run e2e                    # Playwright UI tests
cd src-tauri && cargo test     # Rust unit & storage tests
gitleaks detect --source . --redact
```

The repository includes `.gitleaks.toml` and `.github/workflows/secret-scan.yml` to catch accidental commits of API keys, cookies, local databases, or personal file paths. Never include real API keys, session cookies, or `thoughtdesk.db` files in test fixtures or PRs — use clearly fake placeholders (`sk-test-0000`).

## Pull requests

- Keep PRs small and focused.
- Explain what changed and how you verified it (attach screenshots for UI changes).
- Database schema changes must include an incremental migration and tests that preserve existing user data.

## License and upstream attribution

Contributions to NotesDesk are licensed under [GNU AGPL v3.0 or later](LICENSE). No Contributor License Agreement (CLA) is required for contributions to this fork; contributions follow the inbound = outbound terms of `AGPL-3.0-or-later`. Upstream code remains Copyright (C) Kusule and upstream attribution in `LICENSE` / `NOTICE.md` must be preserved.
