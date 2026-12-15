# Attribution & Modification Notice

**NotesDesk** is a derivative fork of **Thought Desk**, created by Kusule and originally published at:

- Upstream repository: https://github.com/kusule1351-hue/thought-desk
- Upstream license: GNU Affero General Public License v3.0 or later (`AGPL-3.0-or-later`)
- Original copyright: Copyright (C) 2026 Kusule

In accordance with `AGPL-3.0-or-later` and upstream's trademark notice in `CONTRIBUTING.md` ("The licence covers the code, not the Thought Desk name or logo: forks and redistributed versions need their own name and logo"):

1. **License:** This fork remains licensed under **`AGPL-3.0-or-later`**. The full license text is in [`LICENSE`](LICENSE), and all existing upstream copyright and license headers are preserved.
2. **Name & Brand:** This fork is distributed under the name **NotesDesk** with a new application icon (`src-tauri/icons/*`, `src/lib/assets/notesdesk-mark.png`). The internal Tauri bundle identifier (`app.thoughtdesk.desktop`), SQLite filename (`thoughtdesk.db`), custom asset protocol (`tdfile://`), and `THOUGHTDESK_DATA_DIR` environment variable are preserved so local workspaces remain compatible.
3. **Removed Upstream-Only Branded Assets:** Upstream's `site/` (`thoughtdesk.org` marketing website and branding), `.github/readme/` screenshots, `.github/signpath/` Windows signing metadata, and unused `src/lib/logo-art.ts` were removed in this fork. `server/` (live collaboration relay) and `supabase/` (database schema and migrations) are retained as corresponding source with sanitized placeholder configuration (`server/wrangler.jsonc`).

## Summary of Modifications in NotesDesk (`0.9.0`, 2026-12-01)

- **Built-in AI Side Panel (`src/lib/ai/`, `src-tauri/src/ai/`):**
  - Native **API Chat Mode** with streaming SSE support for **Anthropic**, **OpenAI**, **Google Gemini**, and **OpenAI-compatible** endpoints (e.g., NVIDIA NIM, Ollama, LM Studio, OpenRouter).
  - In-panel **Model Picker** (favorites, recents, model search, connection status) and per-chat **Reasoning Effort** control (`Auto` / `Low` / `Medium` / `High` / `Max`), persisted in SQLite (`SCHEMA_V13`).
  - **Live & Review Note Editing** (`EditNote`) with inline diff highlights (insertions/deletions) and single-undo revert support.
  - **Approval-gated Add-to-note** preview popover (`At cursor`, `End of note`, `Replace selection`) plus SSRF-safe Rust image import (`tdfile://`).
  - **Embedded Web Mode & Browser/Search Tabs** (`ChatGPT`, `Claude`, `Gemini`, plus `+` custom browser/search tabs) using isolated child webviews with zero IPC capabilities, sub-frame OAuth/CAPTCHA navigation policy fixes, domain diagnostics/allow-listing, YouTube/HTML5 media support, inline & generic web Add-to-note extraction, and a movable/resizable always-on-top GTK3 Picture-in-Picture window.
  - API keys stored exclusively in the OS keyring (`secrets.rs`, with `0o600` file fallback on Linux without Secret Service).
- **Fork Hygiene & Local-Only Defaults:**
  - Disabled upstream GitHub auto-updater (`tauri-plugin-updater` removed; Settings About footer shows version & Welcome shortcut only).
  - Defaulted cloud accounts/collaboration (Clerk / Supabase / Cloudflare relay) to **local-only / disabled** unless explicitly configured at build time (`VITE_CLERK_KEY`, `VITE_SUPABASE_URL`, `VITE_SUPABASE_KEY`, `VITE_COWORK_URL`).
  - Stripped upstream cloud endpoints from Tauri default CSP (`src-tauri/tauri.conf.json`) and sanitized `server/wrangler.jsonc`.
  - Fixed Linux desktop/panel window icon loading from `default_window_icon()`.
  - Added automated secret-scanning CI (`.gitleaks.toml`, `.github/workflows/secret-scan.yml`) and demo workspace seeding (`scripts/seed-demo.py`).

