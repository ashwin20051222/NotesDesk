# Changelog

## [0.9.0] - 2026-12-15 (NotesDesk fork: AI side panel, browser tabs & PiP)

First public **NotesDesk** release based on upstream Thought Desk `v0.8.1`. See [`NOTICE.md`](NOTICE.md) for full attribution and fork details.

### Added
- **AI Side Panel drawer** (`Ctrl+Shift+A` / `Mod+Shift+KeyA`, Title Bar button, `Ctrl+K` command, and empty-page `Ask AI` chip): lazy-loaded, resizable with double-click reset, push or overlay layout, right or left side placement, persisted across restarts, coexists with Split View.
- **Native API Chat Mode** (`src-tauri/src/ai/providers.rs`, `history.rs`, `capabilities.rs`):
  - Streaming SSE chat for **Anthropic**, **OpenAI**, **Google Gemini**, and **OpenAI-compatible** custom endpoints (**NVIDIA NIM**, **Ollama**, **LM Studio**, **OpenRouter**, etc.).
  - In-panel **Model Picker** (`Ctrl+Shift+M`) with favorites, recents, dynamic model refresh, and manual ID fallback.
  - Per-chat **Reasoning Effort** selector (`Auto` / `Low` / `Medium` / `High` / `Max`, `Ctrl+Shift+R`) persisted in SQLite (`SCHEMA_V13`).
  - **Live Note Editing** (`Edit note` mode) with **Review** diff preview (highlighted insertions/deletions) and **Live** streaming edits plus single-step Undo.
  - Note-scoped context controls (course hints, character-capped note context, selection-only mode) and study prompt chips.
  - Local SQLite chat history (`ai_chats`, `ai_messages`, `ai_message_images`), excluded from exports and search.
- **Approval-gated Add-to-note pipeline** (`src/lib/ai/insert.ts`, `AddToNotePopover.svelte`, `src-tauri/src/ai/images.rs`):
  - Preview popover with rendered Markdown/KaTeX, destination selector (**At cursor**, **End of note**, **Replace selection**), image toggles, and SSRF-safe Rust image import (`tdfile://`).
- **Embedded Web Mode** (`ChatGPT`, `Claude`, `Gemini` tabs):
  - Isolated per-provider child webviews on Linux WebKitGTK 4.1 (`Overlay` + `Fixed`) / Windows / macOS with zero IPC capabilities, persistent login cookies per provider, sub-frame OAuth/CAPTCHA navigation handling, domain diagnostics/allow-listing, and inline Add-to-note buttons inside replies, code blocks, images, and selections.
- **Browser / Search Tabs (`+ 🌐`) & Movable/Resizable PiP** (`src/lib/ai/browserTabs.ts`, `WebPane.svelte`, `PipMockWindow.svelte`, `src-tauri/src/ai/web.rs`, `web_policy.rs`, `web_inline.rs`):
  - Pinned `+ 🌐` button beside `Gemini` opens closable `tab-<id>` browser tabs while keeping `API`, `ChatGPT`, `Claude`, and `Gemini` fixed and unclosable; supports URL auto-normalization (`https://` / loopback `http://`), DuckDuckGo search queries, Back/Forward/Reload navigation, and quick-launch start cards (including YouTube).
  - Enabled WebKitGTK 4.1 media settings (`mediasource`, `media`, `media_capabilities`, `fullscreen`, `media_playback_allows_inline`, `media_playback_requires_user_gesture(false)`) for smooth YouTube playback inside an isolated `ai-web/browser` profile with zero Tauri IPC.
  - Website Add-to-note parity via the generic `browser` adapter (`src/lib/ai/web_selectors.json`, `web_inject.js`, `web_inline.rs`): floating selection pill, hover `Add image` (`>= 32px`), `Add selection`, `Add page`, `Add image`, and `Paste clipboard` through `AddToNotePopover` and `ai_save_image_bytes`.
  - System-wide movable and resizable always-on-top Picture-in-Picture (`ai_web_set_pip`, `ai_web_get_pip_state`): live GTK3 reparenting between `gtk::Fixed` and a floating `gtk::Window` (`HeaderBar` with Always-on-Top toggle and Return-to-panel button; `delete-event` docks back without interrupting playback), native Windows (`WebView2`) / macOS (`WKWebView`) `Webview::reparent` floating `Window` with resize bounds sync, and interactive `PipMockWindow.svelte` for browser dev/E2E verification.
- **Cross-Platform Web Parity & Release Packaging**:
  - Wired `on_page_load`, `on_document_title_changed`, `td-ai-web-nav` (`canGoBack`/`canGoForward`), real `go_back`/`go_forward`, Windows `WebView2` `ExecuteScript` DOM extraction (`eval_js`), and `ClearBrowsingDataAll` on non-Linux targets (`src-tauri/src/ai/web.rs`).
  - Enabled multi-platform Tauri bundles (`nsis`, `deb`, `appimage`, `dmg` in `src-tauri/tauri.conf.json`), added `packaging/arch/PKGBUILD` and `packaging/linux/notesdesk.desktop`, and updated `.github/workflows/release.yml` to publish a public release with Windows setup & portable `.exe`, `.deb`, `.AppImage`, Arch `.pkg.tar.zst`, macOS `.dmg`, and `SHA256SUMS`.
- **Repo Hygiene & Security**:
  - Demo data seed script (`scripts/seed-demo.py`), screenshot inventory (`docs/screens.md`, `docs/screenshots/`), release security audit (`docs/release-audit.md`), `.gitleaks.toml`, and GitHub Actions secret scan workflow.

### Changed (Fork Hygiene)
- Rebranded application name and icon to **NotesDesk** while keeping data directory & SQLite compatibility (`app.thoughtdesk.desktop` / `THOUGHTDESK_DATA_DIR`).
- Disabled upstream GitHub auto-updater (`tauri-plugin-updater` removed).
- Defaulted cloud accounts/collaboration (Clerk, Supabase, Cloudflare relay) to **local-only / disabled** unless explicitly configured at build time; removed upstream cloud origins from default CSP and replaced `server/wrangler.jsonc` values with placeholders.
- Fixed Linux window/launcher icon rendering via `window.set_icon(app.default_window_icon())`.
- Added security & clippy hardening (error secret redaction in `providers.rs`).


