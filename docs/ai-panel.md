# AI Side Panel — Architecture, File Map & Implementation Plan

> Feature branch: `feature/ai-panel` (base `v0.8.1`, `AGPL-3.0-or-later`)
> Target platform: Arch Linux (`WebKitGTK 4.1`, `gtk3`, `libsoup3`) while preserving Windows/macOS compilation via `#[cfg(target_os = ...)]`.

---

## 1. Phase 0 Analysis & REA Provenance

Analysis combined static module inspection (`lib/math/paste.ts`, `lib/editor/images.ts`, `dev-mock.ts`) with direct verification of every referenced source file in the repository.

---

## 2. Exact Codebase File & Function Map

### 2.1 Editor, Paste Pipeline, Math & Markdown

| Responsibility | File | Key Symbols & Behaviour |
|---|---|---|
| Paste interception | `src/lib/editor/math-paste.ts` | `MathPaste` TipTap extension (`addProseMirrorPlugins`, `handlePaste`). Skips non-editable views or cursors inside code blocks/marks. If `text/html` contains `class="?katex` or `<math[\s>]`, returns `false` so TipTap's HTML parser handles KaTeX/MathML via `InlineMath`/`MathBlock`. Otherwise checks `hasMath(text)` and converts via `textToBlocks(text)` before `editor.chain().focus().insertContent(content).run()`. |
| Plain-text / Markdown + LaTeX parser | `src/lib/math/paste.ts` | `hasMath(text)`, `inlineContent(text, marks)`, `textToBlocks(text)`. Converts `\(…\)` and `$…$` (Pandoc dollar rule) to `inlineMath`; `` `code` ``, `**bold**`, `__bold__`, `*italic*`, `_italic_`, escaped `\$`; fenced ```` ```lang ```` to `codeBlock`; `\[…\]`, `$$…$$`, `\begin{equation\|align\|gather\|multline}` to `mathBlock`; `#`–`######` headings (clamped 1–3); `---`/`***`/`___` to `horizontalRule`; `- [ ]`/`- [x]` to `taskList`; `-`/`*`/`+`/`•` to `bulletList`; `1.`/`1)` to `orderedList`; `>` to `blockquote`; remaining lines to `paragraph`. **Gap noted:** `textToBlocks`/`inlineContent` do not parse GFM pipe tables, `[text](url)` links, `~~strike~~`, `==highlight==`, image syntax `![alt](url)`, or `front :: back` flashcards — `src/lib/ai/insert.ts` will compose `textToBlocks`/`inlineContent` alongside converters for those nodes. |
| Math nodes | `src/lib/editor/math.ts` | `InlineMath`, `MathBlock`, `texOf(el)` (extracts `<annotation encoding="application/x-tex">`, `data-latex`, `alttext` from pasted KaTeX/MathML DOM), `editMathAt`, `renderMath`. |
| KaTeX loader & renderer | `src/lib/math/katex.ts` | Lazy `loadKatex()` (dynamically imports `katex`, CSS, and `katex/contrib/mhchem`), `renderMath(el, latex, display)`, `mathError`, `mathHTML`, `mathML`. |
| Editor JSON -> Markdown | `src/lib/markdown.ts` | `toMarkdown(doc, title, titleOf, links)`, `JNode`, `blocks`, `inline` (serializes `table`, `flashcard` as `front :: back`, `mathBlock`, `inlineMath`, `image`, `callout`, `details`, `fileBlock`, `pageLink`, `mention`). Useful when serializing note context for "Include this note as context". |
| Flashcard & File blocks | `src/lib/editor/flashcard.ts`, `src/lib/editor/file-block.ts` | `Flashcard` (`flashcardFront flashcardBack`, `newCardId()`), `FileBlock` (`id` attribute). |
| TipTap host & autosave | `src/lib/editor/Editor.svelte`, `src/lib/editor/extensions.ts` | `buildExtensions` registers `TableKit.configure({ table: { resizable: true, cellMinWidth: 80 } })`, `MathPaste`, `ImageDrop`, `InlineMath`, `MathBlock`, `Flashcard`, `FileBlock`, `Callout`, etc. `Editor.svelte` exposes `focusStart()`, `focusEnd()`, `start(content)`, `insertDatabase(id)`, handles `parseContent`/`normalize` (`normalizeFileUrl`), debounced `save()` (`SAVE_DELAY = 350`, `store.update(page.id, { content, text }, { immediate: true })`), and `td:flush` / `td:append-todo`. |

### 2.2 Image Storage, Library & `tdfile://` Protocol

| Responsibility | File | Key Symbols & Behaviour |
|---|---|---|
| Library import & DB records | `src-tauri/src/library.rs` | `FileMeta`, `clean_name`, `extension`, `mime_for`, `Db::import_file(&self, bytes: &[u8], name: &str, mime: &str) -> Result<FileMeta>` (generates `{uuid_simple}.{ext}`, writes to `self.files_dir`, inserts into `files` table), `Db::list_files`, `Db::file_path`, `Db::file_usage`. |
| Custom URI serving & GC | `src-tauri/src/files.rs` | `protocol(app, db, req)` handles `tdfile` scheme (`tdfile://localhost/<stored>` on Linux/macOS, `http://tdfile.localhost/<stored>` on Windows/Android) with 4 MiB byte-range streaming and `X-Content-Type-Options: nosniff`; `collect_garbage` deletes unreferenced files >24h old after checking `db.content_mentions`. |
| Image node & URL helpers | `src/lib/api.ts`, `src/lib/editor/images.ts` | `fileUrl(stored)`, `storedName(url)`, `normalizeFileUrl(url)` in `api.ts`; `fileNode(f)` (`{ type: 'image', attrs: { src: fileUrl(f.stored), alt } }` or `fileBlock`), `insertFiles`, `insertUploads`, `ImageDrop`, `MAX_IMAGE_MB = 25` in `images.ts`. |
| Derived indexing | `src-tauri/src/db.rs` | `index_content` extracts UUIDs + `tdfile.localhost/` & `tdfile://localhost/` targets into `page_links` and runs `crate::organize::derive(content)` into `page_derived` (`todos`, `cards`, `card_ids`), plus `pages_fts` updated in `Db::update_page`. Any TipTap transaction saved through `Editor.svelte`'s `onUpdate`/`save()` automatically updates all indexes and file usage. |

### 2.3 Layout, Title Bar, Split View, Starters, Command Palette & Settings

| Area | File | Key Symbols & Integration Point |
|---|---|---|
| Main shell & Split View | `src/App.svelte`, `src/lib/components/SplitPane.svelte`, `src/lib/split.svelte.ts` | `.app` contains `.sidebar-slot` and `main.main` (`TitleBar` + `.panes` -> `.scroller` + optional `.divider` (`startResize`, `ondblclick`) + `.side` (`SplitPane`)). `SplitPane` uses `split` (`open`, `pageId`, `ratio`, `MIN_RATIO = 0.25`, `MAX_RATIO = 0.75`). **Decision:** place a `.workspace` flex container inside `main.main` wrapping `.panes` (`flex: 1; min-width: 0`) alongside `<AiPanel>`, so `.panes` width and Split View `ratio` drag calculation remain untouched. When `.workspace` is narrow (`< 820px` or insufficient editor space `< 420px`), `AiPanel` switches to slide-over overlay mode. |
| Title bar | `src/lib/components/TitleBar.svelte`, `src/lib/components/Icon.svelte` | `.app-tools` holds the split-view button (`<Icon name="split" size={15} />`). `Icon.svelte` already defines `sparkle` (line 107). New sparkle AI button sits directly beside the split-view button. |
| Empty-page starters | `src/lib/components/PageView.svelte`, `src/lib/editor/starters.ts` | `.starters` renders `STARTERS` chips and `Database`; add an `"Ask AI"` starter chip there (hidden when AI is disabled in Settings). Note: database rows open through `PageView` + `RowProperties` + `<Editor>`, so supporting `PageView` automatically supports row pages too. |
| Command palette | `src/lib/components/SearchPalette.svelte` | `GOTO` array of `command(...)` entries; add `"Toggle AI panel"`. |
| Settings & UI primitives | `src/lib/components/SettingsModal.svelte`, `src/lib/ui.svelte.ts`, `src/lib/prefs.svelte.ts`, `src/lib/ui/{Segmented,Switch}.svelte` | `SettingsModal` uses section nav (`you`..`about`) and `.group-title`/`.group`/`.group-row`/`.field` layout rules from `src/app.css`. `ui.settingsSection` accepts `'keyboard' \| 'ai' \| null`. `ui.anyModalOpen` plus transient popovers (`menu`, `iconPicker`, `filePicker`, `tagPicker`) + divider dragging form our overlay-open signal for hiding child webviews. `prefs.svelte.ts` persists JSON in `localStorage` (`thoughtdesk.prefs.v1`). |
| Keyboard shortcuts | `src/lib/shortcuts.svelte.ts`, `src/lib/components/ShortcutsEditor.svelte`, `src/lib/components/ShortcutsHelp.svelte` | `ShortcutId`, `SHORTCUTS`, `RESERVED`, `DEFAULT_COMBOS`, `ACTIONS` in `src/App.svelte`. `Mod+Shift+KeyA` is free (`Mod+KeyA` is Select all, `Mod+Shift+KeyA` is unused and unreserved). |
| Internationalization | `src/lib/i18n/{index.ts,en.ts}`, `src/locales/{en,es}/`, `.github/scripts/i18n-check.mjs` | All UI copy strings must be registered in `src/locales/en/*.json` (and `src/lib/i18n/en.ts`), with `@key` translator notes for single words/placeholders, checked by `npm run i18n`. |

### 2.4 Rust Backend, Migrations, Secrets, Capabilities & Dev Mock

| Area | File | Key Symbols & Notes |
|---|---|---|
| Crate & Entry | `src-tauri/Cargo.toml`, `src-tauri/src/main.rs` | **Note:** There is no `lib.rs`; `main.rs` holds `mod` declarations, `Secrets` init, `.on_window_event(memory::on_window_event)`, `tdfile` URI handler, and `tauri::generate_handler![...]`. `Cargo.lock` already resolves `reqwest 0.13.5` (with `rustls`, `hyper-rustls`, `tokio-rustls`, `futures-util`) via `tauri-plugin-updater`, keeping dependency additions lightweight. |
| Commands & Secrets | `src-tauri/src/commands.rs`, `src-tauri/src/secrets.rs` | `Secrets::{get,set,remove}` stores secrets in OS keyring (`app.thoughtdesk.desktop`) or `0o600` `{dir}/{name}.bin` fallback when Secret Service is unavailable on Linux (DPAPI on Windows). Note `secrets::valid(name)` allows `[A-Za-z0-9._-]` up to 64 chars (no leading `.`), so keys like `ai.anthropic`, `ai.openai`, `ai.gemini`, `ai.custom` fit cleanly. |
| Database migrations | `src-tauri/src/db.rs`, `src-tauri/src/cowork.rs` | Latest schema is `cowork::SCHEMA_V11` (`PRAGMA user_version = 11`). `PRAGMA foreign_keys = ON` is enabled in `db.rs:477`. `Db::delete_page` and `Db::empty_trash` permanently delete from `pages`. AI tables (`ai_chats`, `ai_messages`, `ai_message_images`) will use `SCHEMA_V12` (`user_version = 12`) with `ON DELETE CASCADE` on `pages(id)` plus explicit subtree cleanup in `delete_page`/`empty_trash`. Excluded from `pages_fts`, `sync.rs`, and workspace exports. |
| Security & Capabilities | `src-tauri/tauri.conf.json`, `src-tauri/capabilities/default.json` | Strict `csp` & `devCsp` (`default-src 'self'; script-src 'self'; img-src 'self' data: blob: https: http://tdfile.localhost tdfile:`). Main window `minWidth: 720`, `minHeight: 480`, `decorations: false`. Keep CSP unchanged (Rust performs all HTTP calls and image fetches); grant no capabilities/IPC to any child webview. |
| Dev Mock | `src/dev-mock.ts` | `mockIPC` switch + `__TAURI_INTERNALS__.invoke` interceptor (for raw uploads and streaming Channel tests in browser `npm run dev`). |

---

## 3. Key Architectural Decisions

1. **Module Layout**:
   - Rust: `src-tauri/src/ai/` (`mod.rs`, `providers.rs`, `history.rs`, `web.rs`, `images.rs`) registered in `src-tauri/src/main.rs` and exposed via Tauri commands in `src-tauri/src/commands.rs` (or `commands::*` delegation).
   - Frontend: `src/lib/ai/` (`ai.svelte.ts`, `AiPanel.svelte`, `ChatView.svelte`, `Message.svelte`, `AddToNotePopover.svelte`, `WebPane.svelte`, `insert.ts`, `webProviders.ts`, `strings.ts` / i18n keys) lazy-loaded via dynamic `import()` when the AI panel opens so closed state incurs near-zero memory and JS evaluation cost.
2. **Active Editor Resolution (Including Split View)**:
   - Both `App.svelte` (main pane) and `SplitPane.svelte` (side pane) can mount an `<Editor>` simultaneously.
   - Add a lightweight active-editor registry in `src/lib/editor/active.svelte.ts` (`registerEditor`, `markEditorFocused`, `getActiveEditor`) updated on TipTap `onFocus` / mount / destroy, exposing `insertAtCursor`, `insertAtEnd`, `replaceSelection`, `getSelectionText`, and target `pageId`/`title`. If focus is currently inside the AI panel, `getActiveEditor()` resolves to the most recently focused editor (preferring the live main/split editor matching the active pane).
3. **Course Attribution for Context Hint**:
   - Determine the current page's course from `planner.courses` by matching `page.id === course.pageId` or checking whether `course.pageId` is in `store.ancestors(page.id)`.
4. **Paste & Insertion Pipeline Extension**:
   - Reuse `textToBlocks` and `inlineContent` (`src/lib/math/paste.ts`) plus `fileNode` / `library.add` (`src/lib/editor/images.ts` + Rust `ai_fetch_image` / `ai_save_image_bytes`) in `src/lib/ai/insert.ts`.
   - Extend block/inline conversion in `insert.ts` to handle GFM tables (`table`/`tableRow`/`tableHeader`/`tableCell`), Markdown links `[text](url)`, `~~strike~~`, `==highlight==`, standalone image tokens `![alt](src)` (substituted after local library import), and `front :: back` flashcards (`flashcard`). Apply insertions in a single ProseMirror/TipTap transaction (`state.tr`) so one `Ctrl+Z` undoes the entire insertion.
5. **Security, Key Storage & Privacy**:
   - API keys stored exclusively via `secrets.rs` (`ai.anthropic`, `ai.openai`, `ai.gemini`, `ai.custom`). Commands accept/set keys in Rust and return only `{ configured: boolean, last4: string | null, storageBackend: 'keyring' | 'file' | 'dpapi' }` (never full secrets, never logged).
   - Remote AI endpoints are contacted exclusively from Rust (`reqwest` with `rustls` + streaming + `futures-util`, timeout, cancellation token per request ID, SSRF/private-IP & redirect validation for `ai_fetch_image`, max image byte cap matching `MAX_IMAGE_MB = 25`).
   - Web mode child webview (to be validated in Phase 1 spike on Linux WebKitGTK 4.1): `tauri` `unstable` `WebviewBuilder` + `window.add_child(...)` per-provider `data_directory`, zero Tauri IPC/capabilities, strict domain allow-list navigation handler, and a unified `overlayOpen` signal that hides the native child webview whenever any modal, palette, menu, picker, popover, or divider drag is active.

---

## 4. Phase 1 Web-View Spike Results (Linux WebKitGTK 4.1)

**Chosen Strategy (`linux-overlay-fixed-child-webview`):** Primary `WebviewBuilder` + `Window::add_child(...)` paired with an in-process GTK3 `Overlay` + pass-through `Fixed` container layer initialized in `setup()` before window mapping (`src-tauri/src/ai/web.rs`).

Why raw `window.add_child` alone is insufficient in `tauri 2.12.3` / `wry 0.57.0` on Linux:
1. `tauri-runtime-wry` routes `WebviewKind::WindowChild` to `builder.build_gtk(&window.default_vbox())`, where `default_vbox()` is a vertical `GtkBox`. Packing a child webview into `GtkBox` stacks it vertically underneath the main webview and makes `webview.set_bounds(...)` a no-op (because `wry` only updates bounds when `is_in_fixed_parent` is true).
2. In `setup()` (before `main` is mapped), `ai::web::init_linux_host` wraps the `main` `WebKitWebView` inside a `gtk::Overlay` and attaches a pass-through, `no_show_all` `gtk::Fixed` layer above it. Each newly attached child webview is moved out of `default_vbox()` into its own sized `gtk::Box` slot inside `gtk::Fixed` at exact logical `(x, y, width, height)` coordinates.
3. Once a child webview is attached to `"main"`, `Window::is_webview_window()` becomes `false` in Tauri 2, so `app.get_webview_window("main")` returns `None`. All host lookups in `ai/web.rs` and `main.rs` (`single_instance`, `global_shortcut`) were switched to `app.get_window("main")`.

**Verified empirically on Arch Linux (`wayland` and `GDK_BACKEND=x11`):**
- Child creation at `(760, 52, 420, 680)` reported `container_ok: true, child_allocation: Some((760, 52, 420, 680))`.
- Dynamic resize updated allocation cleanly to `(700, 48, 520, 700)`.
- `hide` / `show` toggled GTK visibility cleanly (`set_no_show_all(true)` keeps hidden slots hidden) without disturbing main UI events when hidden (`set_overlay_pass_through(&fixed, true)`).
- `webview.with_webview(...)` + `webkit2gtk::WebView::evaluate_javascript` returned serialized JS strings cleanly.
- Per-provider `data_directory` (`<app_local_data_dir>/ai-web/{chatgpt,claude,gemini}`) persisted state across `close` + recreate (`persisted: "yes_chatgpt"`) while isolating sibling providers (`isolated: null`).

Fallbacks A (transient borderless child window) and B (separate side window) were therefore not needed on Linux WebKitGTK 4.1.

### Known Risks & Mitigation Notes

- **Google Login in Embedded WebKitGTK**: Google OAuth flows sometimes block embedded WebKit views; UI help copy must clearly inform users and point to provider email/magic-link login or external browser note.
- **Tauri `WebviewWindow` extractors while Web mode is open**: Any existing command taking `webview: tauri::WebviewWindow` or `get_webview_window("main")` returns `None` while a child webview is attached (`is_webview_window() == false`). `ai/web.rs`, `single_instance`, and `global_shortcut` use `app.get_window("main")`, and `App.svelte`'s background-color helper already handles errors defensively.
- **No Unbounded Memory Growth**: Closing the panel must destroy the child webview (unless "Keep web sessions alive" is explicitly toggled on) and release Svelte panel state.

---

## 5. System & License Compatibility Notes

- Existing system packages on Arch Linux: `webkit2gtk-4.1`, `libsoup3`, `gtk3` (no new OS system libraries added; `gtk = "0.18"`, `webkit2gtk = "2.0.2"`, `javascriptcore-rs = "1.1"`, `url = "2.5"`, `base64 = "0.23"`, `futures-util = "0.3"`, `tokio = "1"` were already present in `src-tauri/Cargo.lock`).
- Added Rust dependencies (all MIT/Apache-2.0 dual-licensed, compatible with `AGPL-3.0-or-later`; zero new npm dependencies added):
  - `tauri` `features = ["unstable"]` (child webview support via `WebviewBuilder` / `add_child`)
  - `reqwest` `0.13` (`default-features = false`, `rustls-no-provider`, `json`, `stream`) + `rustls` `0.23` (`ring` provider, matching `tauri-plugin-updater` in `Cargo.lock`)
  - `futures-util` `0.3` and `base64` `0.23`
  - `tokio` `1` (`sync`, `time`, `rt`, `macros` features)
  - Native GTK3 clipboard bridge on Linux (`gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD)`) with Web Clipboard API fallback off-Linux — avoiding extra clipboard plugin dependencies.

---

## 6. Phased Implementation Plan

1. **Phase 0 (current commit)**: REA analysis + full source mapping + `docs/ai-panel.md` on `feature/ai-panel`.
2. **Phase 1 (Web-view spike)**: Enable `tauri` `unstable`, prototype `ai_web_open/set_bounds/hide/show/close/eval` on Linux WebKitGTK 4.1 (`tauri dev`), test bounds/overlays/per-provider `data_directory`/session persistence, pick primary vs fallback, document outcome in `docs/ai-panel.md`, commit.
3. **Phase 2 (Panel shell & Settings)**: Lazy-loaded `AiPanel.svelte` (right/left side, drag-resize + double-click reset, narrow overlay mode, coexistence with `SplitPane`), TitleBar sparkle button, `Ctrl+Shift+A` shortcut, `Ctrl+K` command, "Ask AI" empty-page chip, `Settings -> AI` controls + `prefs` persistence, i18n keys, `dev-mock.ts` baseline, commit.
4. **Phase 3 (API chat)**: SQLite `SCHEMA_V12`, `secrets.rs` provider keys + backend detection, Rust streaming SSE providers (Anthropic, OpenAI, Gemini, OpenAI-compatible) + model list + connection test + image generation/vision, `ChatView.svelte` + `Message.svelte` (KaTeX/code/tables), context toggles, stop/regenerate, unit tests, commit.
5. **Phase 4 (Add to note)**: `src/lib/editor/active.svelte.ts` (`getActiveEditor`), `src/lib/ai/insert.ts` (paste/markdown/table/flashcard/single-transaction undo), `AddToNotePopover.svelte` (preview, At cursor / End / Replace selection, image checkboxes, Skip preview), Rust `ai_fetch_image` (SSRF/size/MIME guard) & `ai_save_image_bytes` -> `library.rs` (`tdfile://`), `Added` marker, indexing verification, commit.
6. **Phase 5 (Web mode integration)**: `WebPane.svelte`, `webProviders.ts`, bounds sync (`ResizeObserver`), overlay-open hide hook, `with_webview` selection + clipboard-manager bridge (`Add selection`, `Add last reply`, `Add image from clipboard`, `Paste clipboard as note content`), navigation allow-list & external link opener, Clear data / Sign out, commit.
7. **Phase 6 (Polish, docs, release & verification)**: All 6 colour palettes + Custom theme + light/dark CSS parity, narrow window & keyboard navigation polish, empty/loading/error states, `README.md` AI panel section, finished `docs/ai-panel.md`, `CHANGELOG.md` entry, `npm run check`, `npm run i18n`, `cargo test`, `cargo clippy`, Linux release build + memory comparison, final commit.

---

## 7. Delivered Implementation Summary

### Rust Backend (`src-tauri/src/ai/`)
- `src-tauri/src/ai/mod.rs`: Provider validation, masked last-4 key summaries, and keyring/`0600` file backend status (`ai_secret_status`, `ai_secret_set`, `ai_secret_clear`).
- `src-tauri/src/ai/web.rs`: Linux GTK3 `Overlay` + pass-through `Fixed` child-webview host (`linux-overlay-fixed-child-webview`) and non-Linux `add_child` path; per-provider isolated `data_directory` (`<app_local_data_dir>/ai-web/{chatgpt,claude,gemini}`), zero IPC capabilities, HTTPS navigation/auth-popup allow-list, external browser link delegation, bounds/visibility control, `reload_active`, `eval_active` (`webkit2gtk`), and GTK clipboard snapshot (`text`, `text/html` UTF-8/UTF-16LE, PNG pixbuf).
- `src-tauri/src/ai/history.rs`: SQLite `SCHEMA_V12` (`ai_chats`, `ai_messages`, `ai_message_images`) with `ON DELETE CASCADE` on `pages(id)`, excluded from `sync_outbox`, `pages_fts`, and workspace exports.
- `src-tauri/src/ai/providers.rs`: Shared `AiChatState` (`reqwest` over `rustls-ring`, per-request `watch::Sender` cancellation), incremental `SseParser`, streaming chat (`ai_chat_send`, `ai_chat_stop`), model listing (`ai_list_models`), connection tests (`ai_test_connection`), vision attachments, and image generation for OpenAI & Gemini (`ai_generate_image`).
- `src-tauri/src/ai/images.rs`: `ai_fetch_image` (redirect-by-redirect DNS resolution & private/loopback/link-local IPv4/IPv6 SSRF blocking across up to 5 hops, 25 MB streaming limit, raster magic-byte verification) and `ai_save_image_bytes`, importing directly through `Db::import_file` (`library.rs` / `tdfile://`).

### Frontend (`src/lib/ai/`, `src/lib/editor/`, `src/lib/components/`)
- `src/lib/ai/ai.svelte.ts`, `types.ts`, `AiPanel.svelte`: Lazy-loaded drawer (`import('./lib/ai/AiPanel.svelte')` -> separate Vite chunk), resize handle + double-click reset (`320 px` min, `60%` max), overlay mode when docked editor space drops below `420 px` (or `720 px` with Split View active), unified `overlayActive` trigger hiding child webviews behind modals/pickers/menus/dragging, and full `Settings -> AI Assistant` (`SettingsAiSection.svelte`).
- `src/lib/ai/ChatView.svelte`, `Message.svelte`, `RichContent.svelte`, `markdownRender.ts`: Zero-`{@html}` AST Markdown + KaTeX (`renderMath`) + copyable code blocks + GFM tables + flashcard previews, note/selection context telemetry, quick study prompts, paste/drop image attachments.
- `src/lib/ai/insert.ts`, `AddToNotePopover.svelte`, `src/lib/editor/active.svelte.ts`: Single-transaction TipTap insertion (`At cursor`, `End of note`, `Replace selection`) reusing `textToBlocks`/`inlineContent` (`src/lib/math/paste.ts`), `fileNode` (`src/lib/editor/images.ts`), and ProseMirror `DOMParser` (for pasted KaTeX/MathML HTML), followed by immediate `td:flush` indexing and `library.refreshUsage()`.
- `src/lib/ai/WebPane.svelte`, `webProviders.ts`: Native Web mode toolbar (`Add selection`, `Add last reply`, `Add image`, `Paste clipboard`, `Reload`, `Open in browser`, `Clear session data`), zoom-aware `ResizeObserver` bounds synchronization, and per-provider inactive webview teardown unless **Keep web sessions alive** is enabled.
- Entry points: `TitleBar.svelte`, `PageView.svelte`, `SearchPalette.svelte`, `shortcuts.svelte.ts` (`Mod+Shift+KeyA`), `App.svelte`, plus `tests/e2e/ai-panel.spec.ts` & `src/dev-mock.ts`.

### Lazy-Load & Linux Memory Notes
- **Closed panel footprint (Vite chunking + runtime)**: `AiPanel.svelte` is imported dynamically in `App.svelte` only when `aiState.isShowing` is true, emitting a separate Vite chunk (`AiPanel-*.js` ~62.8 kB / 19.5 kB gzip + `AiPanel-*.css` ~17.0 kB) not loaded or evaluated while closed.
- **Compiled Linux Release Binary (`src-tauri/target/release/thought-desk`)**: `12 MiB`. With AI Panel closed on first startup (`THOUGHTDESK_DATA_DIR`), the process tree runs only 1 `WebKitWebProcess` (`286.6 MiB` RSS) + `WebKitNetworkProcess` (`68.2 MiB` RSS) + host `thought-desk` (`185.8 MiB` RSS) with zero child webviews spawned (`ai-web/` empty). On closing Web mode (`aiKeepWebSessions = false`), active child webviews are explicitly closed and detached from GTK `Fixed` slots.

## In-Panel Model Picker, Reasoning Effort & Per-Chat Memory (`feature/model-effort-picker`)

- **Shared capability spec**: `src/lib/ai/model_capabilities.json` (read at compile time by `src-tauri/src/ai/capabilities.rs` and imported by `src/lib/ai/modelCapabilities.ts`) defines non-chat model filters, image-only filters, per-family reasoning protocols (`anthropic_adaptive`, `anthropic_budget`, `openai_reasoning`, `openai_chat_effort`, `gemini_level`, `gemini_budget`), supported effort levels (`low`, `medium`, `high`, `max`), vision support, context window sizes, and fallback model lists without hard-coding models in Rust/Svelte components.
- **Database Schema V13 (`db.rs`, `src-tauri/src/ai/history.rs`)**:
  - Added `provider`, `model`, `effort`, and `show_reasoning` columns on `ai_chats` and `effort` + `reasoning` columns on `ai_messages`.
  - Reasoning/thinking text is stored locally in `ai_messages.reasoning`, rendered in a collapsible `ThinkingBlock.svelte`, and never enters `message.content`, `pages_fts`, `sync_outbox`, or `Add to note`.
- **Shortcuts & Conflict Resolution (`src/lib/shortcuts.svelte.ts`)**:
  - `aiModelPicker`: `Mod+Shift+KeyM` (opens/focuses the model picker popover inside API chat).
  - `aiCycleEffort`: `Mod+Shift+KeyR` (avoided `Mod+Shift+KeyE`, which is reserved for `inlineMath`).
- **Verification on `feature/model-effort-picker`**: Verified using unit/HTTP mock tests and Playwright `dev-mock.ts` fixtures (no provider API keys were supplied in shell environment during that phase).

---

## 8. Web Sign-In & Diagnostics Fix (`fix/web-signin`)

### 8.1 Confirmed Root Causes (Linux WebKitGTK 4.1 `2.54.2`, `wry 0.57.0`)
1. **Global navigation allowlist + unconditional `xdg-open` (`src-tauri/src/ai/web.rs`, `wry-0.57.0/src/webkitgtk/mod.rs:554-582`)**:
   `wry`'s `navigation_handler` passes only the raw URL string, discarding sub-frame status, `is_redirect()`, and `is_user_gesture()`. Meanwhile `web.rs` applied top-level domain rules to all requests—rejecting `newassets.hcaptcha.com`, `challenges.cloudflare.com`, `accounts.google.com/gsi/*` iframes, and `accounts.google.co.in/accounts/SetSID` redirects—and called `opener().open_url(...)` unconditionally on rejections, triggering HTTP 400 tabs and duplicate `"hCaptcha"` tabs.
2. **WebKitGTK `frame_name()` nuance verified empirically**:
   Testing `webkit_navigation_action_get_frame_name()` and `webkit_navigation_policy_decision_get_frame_name()` on WebKitGTK `2.54.2` showed both return `NULL` for `<iframe src="...">` (even named iframes) and `NULL` for top-level `location.href = ...`. To enforce sub-frame allowance accurately without injecting page-visible JS hooks into Cloudflare/Google pages, `wire_webview_signals` combines `NavigationAction` (`is_user_gesture()`, `is_redirect()`, `view.uri()` provisional match) with `PolicyDecisionType::Response` (`ResponsePolicyDecision::is_main_frame_main_resource()`), blocking scripted top-level unknown destinations *before commit* while allowing `https:`/`about:`/`blob:`/`data:` sub-frames seamlessly.
3. **Standalone popup creation (`wry-0.57.0/src/webkitgtk/mod.rs:510-546`)**:
   `NewWindowResponse::Allow` spawned a generic window lacking a read-only URL bar, `window.close()` teardown coordination, and unified policy/zero-IPC enforcement. Direct WebKitGTK `connect_create` using `webkit2gtk::WebView::with_related_view` preserves `window.opener`, `postMessage`, shared `WebContext`/`WebsiteDataManager` cookies, `connect_close` (`window.close()`), `connect_uri_notify` title/URL bar updates, and zero IPC (`remove_all_scripts()` + `unregister_script_message_handler("ipc")`).
4. **Cookie persistence & ITP (`wry-0.57.0/src/webkitgtk/web_context.rs:35-46`)**:
   `wry` defaulted per-provider `WebsiteDataManager` cookie storage to plain text (`cookies`) with default `CookieAcceptPolicy` and enabled ITP. Before calling `wv.load_uri(...)`, `configure_and_load_child` disables ITP (`set_itp_enabled(false)`), enables persistent credential storage, configures `CookiePersistentStorage::Sqlite` at `<app_local_data_dir>/ai-web/<provider>/cookies.sqlite`, and sets `CookieAcceptPolicy::Always`.
5. **Blank ChatGPT & missing feedback (`WebPane.svelte`)**:
   Previously `.slot-loading` cleared immediately once `aiWebOpen()` resolved (before `LoadEvent::Committed`). Probing `https://chatgpt.com` inside the exact `GtkOverlay -> GtkFixed -> GtkBox` child WebKitGTK 4.1 hierarchy rendered normally (`440x700` visible snapshot, 336 distinct pixel colors, ~411 KB DOM) after ~6–7 s cold network/TLS startup using WebKitGTK's default Linux Safari UA once sub-frames and third-party cookies worked—no compositor/DMA-BUF workarounds or UA spoofing were required.

### 8.2 Architecture Decisions
- **User Agent**: Keep WebKitGTK's default UA; no spoofing or browser impersonation. If Google blocks an embedded sign-in for a specific account with `"This browser or app may not be secure"`, surface the inline hint (`Use email sign-in for Claude/ChatGPT, or sign in once in Gemini`).
- **Policy & Deduplication (`src-tauri/src/ai/web_policy.rs`)**: Pure, unit-tested `decide_navigation_policy`, `decide_popup_policy`, `normalize_valid_domain`, `redact_url_for_log` (strips userinfo, query strings, fragments), `ExternalOpenDedup` (2-second TTL per URL), and `DiagnosticsLog` (100-entry ring buffer).
- **Allowlist Table** (mirrored in `src/lib/ai/webProviders.ts`):
  - **ChatGPT/OpenAI**: `chatgpt.com`, `openai.com`, `oaistatic.com`, `oaiusercontent.com`, `auth.openai.com`
  - **Claude/Anthropic**: `claude.ai`, `claude.com`, `anthropic.com`
  - **Gemini/Google**: `gemini.google.com`, `google.com`, `gstatic.com`, `googleusercontent.com`, `googleapis.com`, `youtube.com`, `recaptcha.net`
  - **Shared SSO & Helpers**: `accounts.google.<public_cc_tld>` and `consent.google.<public_cc_tld>` (explicit ccTLD/SLD public suffix table matching `.co.in`, `.co.uk`, `.com.au`, etc., rejecting look-alikes like `accounts.google.com.evil.io`), `myaccount.google.com`, `accounts.youtube.com`, `appleid.apple.com`, `idmsa.apple.com`, `apple.com`, `cdn-apple.com`, `login.microsoftonline.com`, `login.live.com`, `microsoft.com`, `live.com`, `microsoftonline.com`, `msauth.net`, `msftauth.net`
  - **Shared Anti-Bot / Captcha**: `hcaptcha.com`, `challenges.cloudflare.com`, `cloudflare.com`, `arkoselabs.com`, `funcaptcha.com`, `turnstile.com`
  - **User-editable**: `Settings -> AI Assistant -> Web Mode Providers -> Extra allowed domains` + one-click **Allow this domain** in **Web diagnostics**.

### 8.3 Manual Sign-In Test Script & Machine Verification Status
Run on the release build (`npm run bundle -- --no-bundle && ./src-tauri/target/release/thought-desk` with clean or normal data dir):

| Provider | Method | Steps | Observed Status on This Machine |
|---|---|---|---|
| **Claude** | Email + code/magic link | Open AI Panel -> `Claude` -> enter email & code -> quit app completely (`Ctrl+Q`) -> relaunch -> reopen `Claude`. | **Needs human credentials to finish auth**; `claude.ai`, Cloudflare Turnstile iframes (`challenges.cloudflare.com`, `about:blank`, `about:srcdoc`) load inside panel cleanly; `cookies.sqlite` cross-restart persistence + `Clear session data` wipe verified empirically via local HTTP session server. |
| **Claude** | Continue with Google (popup) | Click **Continue with Google** -> verify popup GTK window opens with read-only `https://accounts.google.com/...` URL bar -> sign in -> confirm `accounts.google.<tld>/accounts/SetSID` stays in popup -> popup closes cleanly -> opener updates. | **Needs human Google credentials / CAPTCHA interaction**; related popup `window.open` -> `window.opener.postMessage` -> `window.close()` & zero external `"hCaptcha"` / `"SetSID"` browser tabs verified in WebKitGTK 4.1 (`2.54.2`). |
| **Claude** | Continue with Apple | Click **Continue with Apple** -> confirm `appleid.apple.com` / `idmsa.apple.com` popup opens in-panel cleanly. | **Needs Apple credentials**; Apple SSO domains & popup routing verified in unit tests (`web_policy.rs`). |
| **ChatGPT** | Email / password | Switch to `ChatGPT` -> confirm loading spinner clears cleanly to live ChatGPT page (not blank) -> sign in -> restart app. | **Passive page render verified (non-blank)** in WebKitGTK `440x700` child overlay (`411 KB` DOM, 336 pixel colors); authenticated sign-in requires user credentials. |
| **ChatGPT** | Continue with Google / Apple / Microsoft | Click third-party sign-in -> verify SSO popup uses related view & completes without external tab flood. | **Policy + popup plumbing verified**; authenticated flow requires human credentials. |
| **Gemini** | Google account (same-site) | Switch to `Gemini` -> click **Sign in** -> verify navigation stays in-panel (`gemini.google.com` / `accounts.google.*`) and persists after restart. | **Passive load verified** (`21.3 KB` DOM, `/signin` in-panel routing, zero unsolicited browser opens); live sign-in requires human Google credentials. |
| **Diagnostics & Clear Data** | Blocked links & Clear session data | Click an unknown link (e.g. privacy/docs link) -> opens external browser once (`Opened in browser: <host>` toast); open Settings -> `Web diagnostics` -> test `Allow this domain`, `Copy report`, `Clear`, and `Clear session data`. | **Verified** via Rust unit tests (`80 passed`), Playwright E2E (`ai-panel.spec.ts`), and WebKitGTK SQLite clear test. |

---

## 9. Web Inline "Add to Note" (`feature/web-inline-add`)

### 9.1 Security & Isolated-World Architecture
- **Named isolated JS/CSS world (`thoughtdesk-addbtn`, Linux WebKitGTK 4.1)**:
  `src-tauri/src/ai/web.rs` injects `web_inject.js` via `WebKitUserScript::for_world` (`UserScriptInjectionTime::End`) and `web_inject.css` via `WebKitUserStyleSheet::for_world` (`UserStyleLevel::Author`), restricted by `allow_list` URL patterns to the selected provider's primary chat hosts (`https://chatgpt.com/*`, `https://chat.openai.com/*`, `https://claude.ai/*`, `https://gemini.google.com/*`). Page scripts never execute in `"thoughtdesk-addbtn"` and `window.webkit.messageHandlers.tdAdd` is unreachable from page world (`registered_handler_in_world`). Notice that `WebKitUserScript` URL patterns follow `<scheme>://<host>/<path>` without port numbers.
- **No `innerHTML`, `eval`, or unsolicited DOM scraping**:
  Injected buttons are built strictly with `document.createElement` / `document.createElementNS` / `textContent`. The script never reads sidebar conversation history, user prompts, settings, cookies, or auth forms; it reads only the single target message, `<pre>` / `<code-block>` element, image, or active selection inside a finished assistant turn when clicked.
- **Rust host validation & limits (`src-tauri/src/ai/web_inline.rs`)**:
  - Every `tdAdd` message must carry a matching random per-webview 128-bit `nonce` (`constant_time_eq`), originate from an allowed top-level host, match allowed message types (`ping`, `add_text`, `add_code`, `add_image`, `add_selection`), and stay within a sliding-window rate limit (`5` messages/sec per webview).
  - Payload caps: `2 MB` text, `25 MB` raster image, `20` images per click, `64 MB` raw JSON frame, raster magic-byte sniffing rejecting SVGs/scripts (`ai/images.rs`).
- **Four-step image extraction pipeline (`web_inject.js` + `ai/web.rs` + `ai/images.rs`)**:
  1. Isolated-world `fetch(src)` / same-origin canvas conversion for already-authenticated or `blob:`/`data:` images.
  2. SSRF-guarded Rust `fetch_image_bytes_in_memory` for public `https://` image URLs (blocking private/loopback/link-local IPs).
  3. Cropped visible WebKitGTK `snapshot(SnapshotRegion::Visible)` -> `cairo::ImageSurface` HiDPI crop -> `gdk::pixbuf_get_from_surface` PNG buffer for cross-origin/protected canvas/image renders.
  4. Non-fatal error toast (`Couldn't read this image. Right-click -> Copy image, then press Add image in the header.`) with `Show diagnostics` link and `inline_image_failed` diagnostic log entry.
- **Non-Linux targets (`cfg(not(target_os = "linux"))`)**:
  Compile cleanly with safe command no-op stubs while keeping the 4 header fallback buttons (`Add selection`, `Add last reply`, `Add image`, `Paste clipboard`) active.

### 9.2 Provider Selector Strategy & Live Configuration
- **Centralized defaults**: `DEFAULT_ADAPTERS` in `src-tauri/src/ai/web_inject.js` and `WEB_PROVIDER_ADAPTER_DEFAULTS` in `src/lib/ai/webProviders.ts`.
  - **ChatGPT**: container `main` / `[role="presentation"]`; assistant messages `[data-message-author-role="assistant"]`, `article[data-turn="assistant"]`; excludes `user`, `.result-streaming`, stop-streaming button, and sponsored/upsell cards.
  - **Claude**: container `main` / `[data-testid="conversation-view"]`; assistant messages `[data-testid="assistant-message"]`, `div.font-claude-response`, `div.font-claude-message`, `[data-is-streaming="false"]`; excludes `[data-testid="user-message"]`, `[data-is-streaming="true"]`, stop-generating button, and typography headings (`P`/`H1`–`H6` without reply content or actions, verified on live `claude.ai/login`).
  - **Gemini**: container `infinite-scroller` / `chat-window-content` / `main`; assistant messages `model-response`, `.response-container`, `message-content`; excludes `user-query`, streaming spinners (`mat-progress-spinner`, `[aria-busy="true"]`), and `hallucination-disclaimer` / noise controls.
- **DOM -> Markdown / Math / Code Conversion**:
  - Preserves KaTeX/MathJax TeX via `annotation[encoding="application/x-tex"]`, `data-math`/`data-tex`/`data-latex`, and `script[type*="math/tex"]` -> `$...$` / `$$...$$`.
  - Strips `"Copy code"`, `"Wrap"`, and line-number gutters from `<pre>` / `<code-block>` while preserving language tags (`language-*` classes or header labels).
  - Ignores images `< 32 px`, avatars/emojis/icons/SVGs, and streaming/user/sponsored elements.
- **UI & Settings integration**:
  - Approval flow routes every inline click (`td-ai-web-inline-insert`) through `AddToNotePopover` (showing `"From ChatGPT"` / `"From Claude"` / `"From Gemini"` badge and image checkboxes, or immediate insert if `aiSkipPreview` is enabled) and flips the clicked inline button via `ai_web_mark_button_added` -> `__tdMarkAdded` in `"thoughtdesk-addbtn"`.
  - **Settings -> AI Assistant -> Web Mode Providers**: Master toggle (`enabled`, default `true`), per-provider switches (`ChatGPT`, `Claude`, `Gemini`), per-feature toggles (`Per-reply`, `Per-code-block`, `Per-image hover`, `Floating selection pill`), Button style (`Icon only` / `Icon + Add to note`), live **Selector health check** (`ai_web_ping_selectors` -> `__tdRunPing`), **Copy report**, and **Reset selectors to defaults**. Live setting changes call `ai_web_set_inline_config` -> `__tdApplyConfig` immediately without page reload.

### 9.3 Verification Summary (`feature/web-inline-add`)
- **Automated unit & UI tests (`tests/e2e/web-inline-add.spec.ts` + Rust unit tests)**:
  - ChatGPT, Claude, and Gemini DOM fixtures verify button placement, user/streaming/ad/heading exclusions, `< 32 px` icon/avatar skipping, KaTeX/code/table/image extraction, selection pill inside assistant turns, live toggle cleanup, `markButtonAdded`, and `ping` health counts.
  - E2E app flow verifies `"From ChatGPT"` approval popover, image import, code language preservation, single-`Ctrl+Z` undo, and Settings inline controls/health check/reset.
  - Rust unit tests (`src-tauri/src/ai/web_inline.rs`) verify nonce validation, host allow-listing, message type whitelist, 5 msg/sec rate limiting, size/image limits, and payload sanitization.
- **Machine WebKitGTK 4.1 (`2.54.2`) verification**:
  - Verified under strict CSP (`script-src 'none'; style-src 'none'`): isolated world executes and renders controls cleanly (`1` message, `1` code, `1` image button), `window.webkit.messageHandlers.tdAdd` stays `false` in page JS, disallowed hosts receive `0` injected elements, click -> `tdAdd` -> `__tdMarkAdded` -> `__tdRunPing` roundtrips cleanly, and `WebView::snapshot` -> `gdk_pixbuf` crops valid PNG bytes (`1069` bytes).
  - Passive live WebKitGTK probes on `https://chatgpt.com/`, `https://claude.ai/login`, and `https://gemini.google.com/app` loaded with `pageSeesHandler === false`, matched root containers (`main` / `infinite-scroller`), and reported `0` false positives (`ok: true`, `messages: 0`). Authenticated interactive multi-turn chat inside live provider accounts still requires human sign-in credentials.

---

## 10. Fixes, Live Note Editing & NotesDesk Rebrand (`feature/ai-fixes-live-edit`)

### 10.1 Part A — Root Causes & Fix for API Key / NVIDIA Custom Provider Visibility
- **Root causes found**:
  1. `ChatView.svelte` (pre-merge header vs body split) filtered header provider tabs using `enabledProviders`, showing `"Custom"`, while `needsKey`, `.setup-banner`, and `sendPrompt` checked `prefs.aiApiProvider` (defaulted to `'openai'`), displaying *"Add an API key for OpenAI"* when only `custom` (`nvidia/...`) was enabled and saved.
  2. `prefs.svelte.ts` defaulted `aiDefaultChatProvider` to `'anthropic'` regardless of which provider actually had a saved key in GNOME Keyring (`service=app.thoughtdesk.desktop, username=ai.custom`).
  3. `ChatView.svelte` only refreshed `secretStatus` on mount and Settings modal close, missing live updates from toggling providers, editing Base URL / model, clicking Save/Clear/Test connection, or changing defaults in Settings -> AI.
- **Fixes implemented**:
  - `src/lib/ai/providerSelect.ts`: single pure selection module (`isProviderConfigured`, `pickSmartDefaultProvider`, `needsProviderKey`) choosing the saved+enabled provider automatically when the default lacks a key.
  - `src/lib/ai/ai.svelte.ts`: shared reactive `secretStatus` + `configRev` counter notified immediately whenever Settings -> AI or ModelPicker saves/clears keys, toggles providers, changes Base URL, or sets defaults.
  - `src-tauri/src/ai/providers.rs`: hardened OpenAI-compatible SSE parsing (`reasoning_content`/`reasoning` string & array forms, null deltas, `[DONE]`) so reasoning tokens from NVIDIA (`nvidia/nemotron-3.5-lightning-30b-a3b`) stream into `AiStreamEvent::Thinking`, plus secret redaction (`Bearer`, `nvapi-`, `sk-`, `AIza`, `key=`/`token=`) in `redact_error_text`.

### 10.2 Part B — Root Causes & Fix for Web Mode "Add last reply", "Add image" & Clipped Toasts
- **Root causes found**:
  1. `WebPane.svelte` previously called `extractLastReplyScript()` via main-world `eval_js` (`webProviders.ts`), missing isolated-world `domToMarkdown` math/code/table extraction and failing to filter ChatGPT ads, `"Sources"` pills, suggestion chips, and Gemini disclaimers.
  2. `addClipboardImage()` only checked `gtk::Clipboard::wait_for_image()`, ignoring images inside the last finished AI reply as well as explicit clipboard MIME targets (`image/png`, `image/jpeg`, `image/webp`, `image/gif`).
  3. `Toasts.svelte` clipped long error messages with `height: 40px` and `.msg { white-space: nowrap; text-overflow: ellipsis }`.
- **Fixes implemented**:
  - Single shared selector registry in `src/lib/ai/web_selectors.json`, embedded in Rust `web_inline.rs` (`boot_json.defaultAdapters`) and imported in `webProviders.ts`.
  - Isolated-world extraction (`__tdExtractLastReply`, `__tdExtractSelection`, `__tdCollectLastReplyImages`, `__tdFillComposer`) + debounced `reply_status` updates, 10s correlated waiters in `web.rs`, 3-tier image resolution (isolated-world fetch -> SSRF-safe Rust download -> visible rectangle snapshot crop), and hardened GTK clipboard target probing (`read_clipboard`).
  - `src/lib/ai/webErrors.ts` structured error mapping + multi-line wrapping in `Toasts.svelte` + multi-image thumbnail grid (`Select all` / `Clear`) in `AddToNotePopover.svelte`.

### 10.3 Part C — Live Note Editing (`td-edit` Protocol & Safety)
- **Protocol (`src/lib/ai/noteEdit.ts`)**:
  - `snapshotNote(editor, pageId, title)` numbers top-level TipTap blocks `b0..bN` with ProseMirror positions and Markdown text wrapped inside untrusted `<note_snapshot page_id="...">` framing.
  - Supports streaming ```` ```td-edit ```` JSONL lines AND single-JSON `{ summary, ops: [...] }` (including Web clipboard paste & inline `"Apply edit"` code-block buttons).
  - Ops: `replace`, `insert_after`, `insert_before`, `delete`, `append`, `replace_range`, `set_heading` with optional `expect` stale-edit verification.
  - Hard limits: max `50` ops and `200 KB` payload per run, `<script>` / `javascript:` / inline event-handler rejection, overlap rejection, and reuse of `markdownToTipTapNodes` (`src/lib/ai/markdownNodes.ts` -> TipTap math, tables, code blocks, lists).
- **Review vs Live & Undo (`src/lib/editor/ai-edit-preview.ts`, `src/lib/ai/liveEditSession.ts`, `src/lib/ai/EditCard.svelte`)**:
  - **Review mode (default, and mandatory for Web tabs)**: renders ProseMirror `.ai-edit-del` / `.ai-edit-replace` highlights and `.ai-edit-insert-widget` previews before applying selected ops in one atomic `Ctrl+Z`-undoable transaction.
  - **Live mode (opt-in, API mode only)**: tracks block anchors across transactions (`tr.mapping`), applies streaming ops with `.ai-edit-applied` highlight flashes, aborts cleanly on Stop/page switch, and retains the exact pre-run snapshot for 1-click **Undo all**.
  - **Web tabs**: offer `Copy note` (copies `<note_snapshot>` + `td-edit` instructions), opt-in `Fill chat box` (populates composer without ever submitting), `Paste edit`, and inline `Apply edit` buttons on `td-edit` blocks — always opening Review `EditCard` first.

### 10.4 Part D — NotesDesk Rebrand & Preserved Identity
- Updated visible product name, window titles, sidebar brand, logo mark (`src/lib/assets/notesdesk-mark.png`, Tauri `src-tauri/icons/*`), locales, and `.desktop` launcher to **NotesDesk**.
- Preserved `identifier: "app.thoughtdesk.desktop"`, `thoughtdesk.db`, `tdfile://`, `THOUGHTDESK_DATA_DIR`, `localStorage` keys (`thoughtdesk.*`), and GNOME Keyring service IDs so existing notes and saved API keys remain intact without migration or data loss.

### 10.5 Known Limitations & Test Scope Summary
- **Real external API / binary checks**: NVIDIA streaming verified live against saved keyring `ai.custom` (`nvidia/nemotron-3.5-lightning-30b-a3b`, reasoning + content SSE deltas); Rust unit suite & `clippy` verified directly; desktop binary compiled in release mode.
- **Fixture / mock checks**: DOM extraction/ad/Math/composer checks (`tests/unit/webExtract.test.mjs`) run against static ChatGPT/Claude/Gemini DOM fixtures in Node; E2E UI flows (`tests/e2e/*.spec.ts`) run against `src/dev-mock.ts` in headless Chromium; authenticated third-party Web sessions still require manual sign-in.

---

## 11. Browser/Search Tabs & Floating Picture-in-Picture (`feature/ai-browser-pip`)

### 11.1 Tab Box & URL/Search Normalization
- **Mandatory tabs preserved**: The four fixed `<Segmented>` radios (`API`, `ChatGPT`, `Claude`, `Gemini`) remain anchored and unclosable at the top of `src/lib/ai/AiPanel.svelte`, alongside `New chat` in API mode.
- **Closable browser/search tabs (`tab-<id>`)**: Clicking `+` (`data-testid="ai-browser-add-tab"`) creates a persisted custom tab (`aiBrowserTabs` in `src/lib/prefs.svelte.ts`, up to 12 open tabs) inside the horizontally scrollable `.head-switcher` strip. Closing a custom tab calls `api.aiWebClose(id)` and restores focus to an adjacent custom tab or `API`.
- **Input normalization & quick-launch start page (`src/lib/ai/browserTabs.ts`, `src/lib/ai/WebPane.svelte`)**:
  - `normalizeBrowserInput` upgrades non-loopback `http://` and schemeless `domain.tld` inputs to `https://...`, keeps loopback `http://localhost` / `http://127.0.0.1` / `http://[::1]` intact, routes free-form queries to DuckDuckGo (`https://duckduckgo.com/?q=...`), and rejects dangerous schemes (`javascript:`, `file:`, `tdfile:`, `data:`, `blob:`, `about:`, `vbscript:`).
  - Blank browser tabs display a Study Browser start page with quick-launch cards (YouTube, DuckDuckGo, Wikipedia, MDN). Navigating updates history/URL bar/tab title via `ai_web_navigate`, `ai_web_go_back`, `ai_web_go_forward`, and `td-ai-web-nav`.

### 11.2 WebKitGTK Media, Website "Add to Note" & Security Policy
- **Dynamic tab keys & policy (`src-tauri/src/ai/web_policy.rs`)**: `WebTabKey` (`Provider(WebProvider)` | `Browser(String)` validated as `^tab-[a-z0-9_-]{1,24}$`) preserves fixed provider allow-lists while isolating browser tabs under `<app_local_data_dir>/ai-web/browser`, allowing `https://` + loopback `http://`, and blocking `file:`, `tdfile:`, `javascript:`, and remote `http://` with zero Tauri IPC exposed.
- **YouTube & media playback (`src-tauri/src/ai/web.rs`)**: `apply_webview_settings` enables `mediasource`, `media`, `media_capabilities`, `fullscreen`, `media_playback_allows_inline`, and `media_playback_requires_user_gesture(false)` alongside WebAudio and WebGL.
- **Generic website extraction (`src/lib/ai/web_selectors.json`, `src-tauri/src/ai/web_inline.rs`, `src-tauri/src/ai/web_inject.js`)**: Adds the `"browser"` selector adapter (`adapterKey` passed via `boot_json`) supporting `Add selection`, `Add page`, `Add image`, `Paste clipboard`, floating selection pill, and hover `Add image` (`>= 32px`) with `<article>`/`<main>`/YouTube fallback, retaining the 256-bit per-webview nonce, constant-time compare, 5 msg/sec rate limit, and 2 MB / 25 MB payload limits.

### 11.3 Movable & Resizable Picture-in-Picture (PiP)
- **IPC & events (`src-tauri/src/commands.rs`, `src/lib/api.ts`)**: `ai_web_set_pip`, `ai_web_get_pip_state`, and `td-ai-web-pip-state` coordinate single-active-PiP state across Rust and Svelte (`aiState.pipState`).
- **Linux GTK3 live reparenting (`src-tauri/src/ai/web.rs`)**:
  - Toggling PiP reparents the live `webkit2gtk::WebView` (holding an owned `gtk::Widget` ref) from its `gtk::Fixed` overlay slot into a floating, resizable, always-on-top `gtk::Window` (`480x290`, min `280x180`) with a slim `gtk::HeaderBar` (synced title, Always-on-Top toggle, Return-to-panel button) so YouTube playback continues uninterrupted.
  - Closing via `x` (`delete-event`) returns `glib::Propagation::Stop` and docks the WebView back into the panel asynchronously; switching tabs or closing the AI panel preserves the floating PiP window. Non-Linux builds compile cleanly via `#[cfg(not(target_os = "linux"))]` stubs.
- **Browser dev-mock (`src/lib/ai/PipMockWindow.svelte`, `src/dev-mock.ts`)**: Provides an interactive pointer-draggable, corner-resizable PiP window with S/M/L size presets, Always-on-Top toggle, Return-to-panel button, and YouTube preview.

### 11.4 Verification Summary (`feature/ai-browser-pip`)
- **Type check, i18n & unit tests**:
  - `npm run check`: 0 errors, 0 warnings.
  - `npm run i18n`: `Messages OK.` (`3114` English messages across 18 areas).
  - `node --test tests/unit/*.mjs`: `20/20` passed (including `tests/unit/browser-tabs.test.mjs`).
- **Rust tests, Clippy & release build**:
  - `cd src-tauri && cargo test`: `101 passed; 0 failed; 4 ignored` (including `WebTabKey`, browser navigation/popup policy, and browser inline extraction validation tests).
  - `cd src-tauri && cargo clippy -- -D warnings -A clippy::nonminimal_bool`: 0 warnings/errors (the single `nonminimal_bool` notice is pre-existing in untouched `src/cards.rs:166`).
  - `npx tauri build --no-bundle`: succeeded, producing `src-tauri/target/release/thought-desk`.
- **Playwright E2E & interactive `playwright-cli` (`?mockWeb=1`)**:
  - `npx playwright test tests/e2e/ai-browser-pip.spec.ts tests/e2e/ai-panel.spec.ts tests/e2e/ai-live-edit.spec.ts tests/e2e/model-effort-picker.spec.ts tests/e2e/web-inline-add.spec.ts`: `8/8` passed.
  - `playwright-cli` live verification confirmed the 4 mandatory tabs, `+` browser tab URL load (`https://en.wikipedia.org/wiki/POSIX`), `Add page` / `Add selection` / `Add image` via `AddToNotePopover` into the open note, YouTube URL (`dQw4w9WgXcQ`) open, PiP drag move (`(876, 526) -> (556, 306)`), PiP resize (`460x290 -> 580x380`), and clean **Return to panel**. Note: real GTK3/WebKitGTK live reparenting runs in desktop Linux builds; Chromium E2E exercises `src/dev-mock.ts` + `PipMockWindow.svelte`.


