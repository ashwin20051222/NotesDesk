# Changelog

## [Unreleased] (`feature/ai-panel`, based on `v0.8.1`)

### Added
- **AI Side Panel drawer** (`Ctrl+Shift+A` / `Mod+Shift+KeyA`, Title Bar button, `Ctrl+K` command, and empty-page `Ask AI` chip): lazy-loaded on open, resizable with double-click reset, push or narrow-window overlay layout, right or left side placement, persists across restarts, and coexists cleanly with Split View.
- **Native API Chat Mode** (`src-tauri/src/ai/providers.rs`, `history.rs`):
  - Streaming SSE responses for Anthropic (Claude), OpenAI, Google Gemini, and OpenAI-compatible custom endpoints (Ollama, LM Studio, OpenRouter, etc.).
  - Dynamic model fetching with manual ID fallback and **Test connection** action in **Settings → AI Assistant**.
  - Optional image attachments for vision models and optional image generation for OpenAI and Gemini.
  - Note-scoped context controls (course hint from linked courses, include note with configurable char limit, selected text only) and quick study prompt chips (**Explain simply**, **Summarize this note**, **Make exam questions**, **Turn into flashcards**).
  - Local-only SQLite chat persistence (`SCHEMA_V12`: `ai_chats`, `ai_messages`, `ai_message_images`), cascade-deleted on permanent page delete and excluded from `sync_outbox`, `pages_fts`, and workspace exports.
- **Approval-gated Add-to-note pipeline** (`src/lib/ai/insert.ts`, `AddToNotePopover.svelte`, `src-tauri/src/ai/images.rs`, `src/lib/editor/active.svelte.ts`):
  - Preview popover with rendered Markdown/KaTeX, destination choice (**At cursor**, **End of note**, **Replace selection**), image checkboxes, and optional **Skip preview** preference.
  - Reuses the editor's math/paste pipeline (`src/lib/math/paste.ts`) plus GFM tables, links, strike, highlight, and `front :: back` flashcards in one single-undo TipTap transaction.
  - Imports approved remote, generated, attached, and clipboard images in Rust via `library.rs` (`tdfile://`, SSRF guard on all redirect hops, 25 MB limit, raster magic-byte verification) rather than hot-linking remote URLs.
- **Embedded Web Mode** (`src-tauri/src/ai/web.rs`, `src/lib/ai/WebPane.svelte`, `webProviders.ts`):
  - Native isolated child webviews for ChatGPT, Claude, and Gemini using a GTK3 `Overlay` + pass-through `Fixed` container layer on Linux WebKitGTK 4.1 (Wayland & X11) and `add_child` + `set_bounds` on Windows/macOS.
  - Per-provider `data_directory`, zero IPC capabilities, HTTPS navigation/popup allow-lists, automatic hiding behind modals/menus/popovers/resizing, and native clipboard/selection bridge buttons (**Add selection**, **Add last reply**, **Add image**, **Paste clipboard**, **Reload**, **Open in browser**, **Clear session data**).
- **Playwright E2E coverage**: added `tests/e2e/ai-panel.spec.ts` covering entry points, drawer resizing, Split View coexistence, API streaming, single-undo insertion, themes, and Settings toggles.

