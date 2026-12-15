# Release Security & Privacy Audit

- **Date:** 2026-12-15
- **Repository:** NotesDesk (`0.9.0` fork of `https://github.com/kusule1351-hue/thought-desk`)
- **Audit Target:**
  1. Working tree (`git ls-files` plus staged/pending showcase & release docs: `README.md`, `NOTICE.md`, `CHANGELOG.md`, `docs/screens.md`, `docs/screenshots/*.png`, `scripts/seed-demo.py`)
  2. Full git history (`git log --all` — upstream history + NotesDesk fork commits through `57ff674` and `01a165d` Browser/Search Tabs + PiP)
  3. Built Linux release artifacts (audited in Phase 6)

## Tools Used

- `gitleaks` v8.30.1 (`gitleaks detect --source . --redact` and `gitleaks detect --no-git --source . --redact`) with `.gitleaks.toml`
- Custom Python static scanner across all tracked files, git diff history (`git log --all -p`), commit author/committer headers, and sensitive filenames
- `strings` / binary string scan and clean empty-`THOUGHTDESK_DATA_DIR` smoke check on built release binaries/bundles (Phase 6)

## Patterns Scanned

- Provider/platform key formats: `sk-`, `sk-ant-`, `AIza`, `nvapi-`, `ghp_`, `github_pat_`, `xox*`, `Bearer `, `Authorization`, `-----BEGIN * PRIVATE KEY`, `untrusted comment: minisign`, JWT (`eyJ...`), `sk_live_`, `sk_test_`, `SERVICE_ROLE`, `CLERK_SECRET`
- Sensitive local artifacts: `.env*`, `*.db`, `*.sqlite*`, `cookies.sqlite`, `ai-web/`, `*.har`, `trace.zip`, `*.pem`, `*.key`, `*.p12`, REA evidence bundles
- Personal identifiers: home directory path, personal email addresses, machine-specific paths

## Findings & Classification

| Category | Location | Classification | Action Taken |
| :--- | :--- | :--- | :--- |
| Real secrets / personal API keys / cookies / databases | None found | Clean | No real keys, cookies, user databases, or private signing keys exist anywhere in the working tree or git history. |
| Personal author email & local path in unpublished fork commits | Original unpublished local feature commits prior to fork publish | Stripped before fork baseline commit | Squashed local unpublished feature commits cleanly onto upstream `2d61d69`, sanitized `docs/ai-panel.md` line 10, set local git author to GitHub noreply (`167498158+ashwin20051222@users.noreply.github.com`), expired reflogs, and pruned unreachable objects. |
| Synthetic unit/E2E test keys | `src-tauri/src/ai/providers.rs` (`extract_api_error_redacts_secrets_and_reads_detail`), `tests/e2e/ai-panel.spec.ts`, `tests/e2e/model-effort-picker.spec.ts`, `supabase/SETUP.md` (`sk_test_…` doc placeholders) | Synthetic / non-secret test fixtures | Verified fake strings only; allowlisted in `.gitleaks.toml`. |
| Upstream public-by-design keys & endpoints | `src/lib/cloud/clerk.ts`, `src/lib/cloud/supabase.ts`, `src/lib/cowork.svelte.ts`, `src-tauri/tauri.conf.json`, `server/wrangler.jsonc` | Public client identifiers pointing at upstream infrastructure (historical in git commits `ef019d1e`, `8cdc7429`) | Removed all upstream production URLs/keys, updater endpoints, and CSP cloud origins from the working tree in Phase 3; replaced `server/wrangler.jsonc` values with placeholders; allowlisted upstream history commits in `.gitleaks.toml`. |

## Exclusions & Hardening

- `.gitignore` hardened to exclude `node_modules/`, `dist/`, `target/`, `src-tauri/target/`, `src-tauri/gen/`, `.env*`, `*.pem`, `*.key`, `*.p12`, `*.sqlite*`, `*.db*`, `cookies*`, `ai-web/`, `*.har`, `trace.zip`, `.antigravity/`, `.claude/`, `.gemini/`, `.opencode/`, `*rea-evidence*`, `thought-desk-rea-*`, and `/screenshots-raw/`.
- Added `.github/workflows/secret-scan.yml` to run `gitleaks` on every push and pull request without custom secrets.

## Verification Status

- **Working tree scan:** PASS (0 real secrets, 0 personal paths/emails)
- **Full git history scan:** PASS (0 real secrets, 0 personal paths/emails across all reachable commits)
- **Showcase & Browser/PiP delta (`57ff674`, `01a165d` + `README.md`, `NOTICE.md`, `CHANGELOG.md`, `docs/screens.md`, `docs/screenshots/`, `scripts/seed-demo.py`):** All 41 PNGs in `docs/screenshots/` (`hero.png` + `01`–`42`) stripped of EXIF/chunk metadata (`magick mogrify -strip`) and verified `< 1 MB`; `scripts/seed-demo.py` uses synthetic demo courses/notes/images only; prepared for pre-push Secrets & Privacy Audit Gate.
- **Release artifact scan (Phase 6):** Updated after Phase 6 build & audit.

