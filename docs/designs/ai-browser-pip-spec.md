# AI Panel Browser Tabs & Floating Picture-in-Picture (PiP)

*   **Author:** ashwin20051222
*   **Status:** Proposed
*   **Date:** 2026-12-14

--------------------------------------------------------------------------------

## Overview

This specification adds **closable multi-purpose browser/search tabs (`tab-<id>`)** and a **movable, resizable system-wide Picture-in-Picture (PiP) window** to NotesDesk's AI side panel (`AiPanel.svelte`), while preserving the four mandatory fixed tabs (`API`, `ChatGPT`, `Claude`, `Gemini`) and all existing AI/Web features untouched.

Users can click `+` in the AI panel header to open a browser/search tab, paste any website URL (auto-normalized to `https://`) or type a search query (DuckDuckGo), play YouTube and media-rich study pages smoothly inside WebKitGTK 4.1, extract selections/pages/images into their open note through `AddToNotePopover`, and pop any active browser or web tab out into a floating always-on-top PiP window while continuing to edit notes.

## The Problem

NotesDesk currently restricts the AI side panel (`src/lib/ai/AiPanel.svelte`) to four fixed modes: `api`, `chatgpt`, `claude`, and `gemini`. Students studying alongside lecture videos (such as YouTube), documentation, or web searches must leave the app or juggle OS windows. Additionally:

1. `WebProvider` in `src-tauri/src/ai/web_policy.rs` is a closed 3-variant enum (`Chatgpt | Claude | Gemini`), preventing dynamic browser tabs.
2. `apply_webview_settings` in `src-tauri/src/ai/web.rs` enables WebGL and WebAudio, but does not configure MediaSource Extensions (`mediasource`), `media`, `media_capabilities`, `fullscreen`, inline media playback, or `media_playback_requires_user_gesture(false)` needed for smooth YouTube playback in WebKitGTK.
3. Inline/header "Add to note" extraction (`web_selectors.json`, `web_inline.rs`, `web_inject.js`) only matches the three AI chat providers' DOM selectors and hosts.
4. Child webviews on Linux are pinned inside a `gtk::Fixed` overlay over the AI panel slot (`AiPanel.svelte`), with no floating PiP window mode.

## Goals

*   **Preserve mandatory tabs and existing features**: Keep `API`, `ChatGPT`, `Claude`, and `Gemini` fixed, unclosable, and functionally identical across `AiPanel.svelte`, `ChatView.svelte`, `WebPane.svelte`, `SettingsAiSection.svelte`, and existing E2E/unit tests.
*   **Add closable browser/search tabs**: Add a `+` button and horizontally scrollable browser tab strip in the AI panel header supporting dynamic `tab-<id>` tabs (`^tab-[a-z0-9_-]{1,24}$`).
*   **Fast URL/search and YouTube playback**: Support URL normalization (`domain.tld` or pasted URL -> `https://...`, search terms -> DuckDuckGo), Back/Forward/Reload/Open external controls, quick-launch start cards (including YouTube), and WebKitGTK media settings for smooth YouTube playback.
*   **Website "Add to note" parity**: Enable `Add selection`, `Add page`, `Add image`, `Paste clipboard`, floating selection pill, and hover `Add image` (`>= 32px`) on custom browser tabs, routed through `AddToNotePopover` and `ai_save_image_bytes` with zero Tauri IPC exposed to remote origins.
*   **Movable and resizable system-wide PiP**: Live-reparent the active `webkit2gtk::WebView` on Linux GTK3 between the panel's `gtk::Fixed` overlay and a floating, always-on-top, draggable, resizable `gtk::Window` (preserving playback across dock/undock and panel tab switches), with clean `#[cfg(not(target_os = "linux"))]` compilation and an interactive `PipMockWindow.svelte` for browser/Playwright verification.

## Non-Goals

*   Replacing or removing the `Segmented` control for the four fixed tabs (`API`, `ChatGPT`, `Claude`, `Gemini`).
*   Modifying `Settings → AI` default mode options (`api | chatgpt | claude | gemini`) or adding per-tab domain allow-lists for `tab-*` tabs.
*   Exposing Tauri IPC (`__TAURI_INTERNALS__`) or `tdfile://` access to any child webview.
*   Implementing native OS PiP reparenting on Windows (`WebView2`) or macOS (`WKWebView`) in this iteration (non-Linux targets must compile cleanly with `#[cfg]` fallback returning a clear unsupported/no-op state or child-window fallback).
*   Allowing unencrypted remote `http://` navigation (only `https://` plus `http://localhost` / `http://127.0.0.1` / `http://[::1]` are allowed).

## Critical User Journeys (CUJs)

### CUJ 1: Mandatory Tabs Remain Undisturbed
*   **Given**: The user opens NotesDesk and opens the AI side panel (`Ctrl+Shift+A` or title bar button).
*   **When**: The user switches between `API`, `ChatGPT`, `Claude`, and `Gemini`, sends an API prompt, opens the model/effort picker, or uses Web provider sign-in and inline Add-to-note.
*   **Then**: All four mandatory tabs remain fixed, unclosable, and accessible via `[role="radio"]` inside `.head-switcher`; no existing shortcut, chat history, Edit-note, or Web provider behavior changes.

### CUJ 2: Open Browser/Search Tab and Navigate or Search
*   **Given**: The AI panel is open.
*   **When**: The user clicks `+` next to the tab strip, creating a closable `tab-<id>` tab, and either clicks a quick-launch card (YouTube, DuckDuckGo, Wikipedia, MDN), pastes a URL (`en.wikipedia.org/wiki/POSIX` or `https://www.youtube.com/watch?v=...`), or enters a search query (`rust traits`).
*   **Then**: The input normalizes URLs to `https://...` (or `http://localhost` for local servers) and search queries to `https://duckduckgo.com/?q=...`; the embedded WebKitGTK view loads the page, emits `td-ai-web-nav` (`url`, `title`, `canGoBack`, `canGoForward`), updates the tab chip title, and enables Back/Forward/Reload controls.

### CUJ 3: Website "Add to Note" Parity
*   **Given**: A custom browser tab has loaded an HTTPS webpage or YouTube page while a note is open.
*   **When**: The user highlights text and clicks the floating `Add selection` pill or header `Add selection`, hovers an image `>= 32px` and clicks `Add image`, or clicks `Add page` / `Add image` / `Paste clipboard` in the toolbar.
*   **Then**: Content is extracted via the isolated world `thoughtdesk-addbtn` using the `browser` adapter in `web_selectors.json` (with `main`/`article`/YouTube metadata fallback), images are resolved in Rust, and `AddToNotePopover` opens to insert Markdown and offline-imported `tdfile://` images into the open note with single-step `Ctrl+Z` undo.

### CUJ 4: Movable & Resizable Picture-in-Picture (PiP)
*   **Given**: A YouTube video or webpage is loaded in a browser tab (or supported web tab).
*   **When**: The user clicks the **PiP** button in the browser toolbar.
*   **Then**: On Linux GTK3, the live `webkit2gtk::WebView` is reparented without reload into a floating `gtk::Window` (`set_keep_above(true)`, `set_resizable(true)`, slim `gtk::HeaderBar` with drag-to-move, Always-on-Top toggle, and Return-to-panel button). The panel displays a docked-out placeholder (`"Floating in Picture-in-Picture"` + `"Return to panel"`). Switching to `API` or another tab—or closing the AI panel—keeps the PiP window alive. Closing the PiP window via `x` (`delete-event`) or clicking **Return to panel** reparents the WebView cleanly back into the panel without destroying playback state. In Vite `?mockWeb=1`, `PipMockWindow.svelte` provides interactive pointer dragging and corner resizing.

## Technical Plan (Architecture)

```text
+------------------------------------------------------------------------------+
| AiPanel.svelte                                                               |
|  .panel-head                                                                 |
|   +-- .head-switcher (horizontal scroll)                                     |
|   |    +-- <Segmented> [ API | ChatGPT | Claude | Gemini ] (fixed)           |
|   |    +-- BrowserTabChip* [ title | x ]  +  [ + ] New browser tab           |
|   +-- .head-actions [ New chat (API) | Settings | Close ]                    |
+------------------------------------------------------------------------------+
| WebPane.svelte (when active tab is WebProviderId | BrowserTabId)             |
|  +-- BrowserBar (when kind === 'browser'): Back, Forward, Reload, URL/Search,|
|  |   PiP toggle, Open external                                               |
|  +-- Add-to-note Toolbar: Add selection, Add page/reply, Add image, Paste,   |
|  |   (plus Copy note / Fill chat box / Paste edit on AI providers)           |
|  +-- .web-slot                                                               |
|       |-- Start page quick-launch cards (when browser tab url === '')        |
|       |-- Docked-out PiP placeholder (when this tab is in PiP)               |
|       |-- Dev-mock page / YouTube preview (when !isDesktop() && mockWeb)     |
|       +-- Native WebKitGTK WebView overlay (at measured logical WebBounds)   |
+------------------------------------------------------------------------------+
             | Tauri IPC + Events                           ^
             v                                              |
+------------------------------------------------------------------------------+
| Rust Backend (src-tauri/src/ai/web.rs, web_policy.rs, web_inline.rs)         |
|  WebTabKey::Provider(WebProvider) | WebTabKey::Browser(String)               |
|  - Isolated WebsiteDataManager: ai-web/{chatgpt,claude,gemini,browser}       |
|  - webkit2gtk::WebView settings: mediasource, webaudio, webgl, fullscreen,   |
|    media, media_capabilities, media_playback_allows_inline,                  |
|    media_playback_requires_user_gesture(false)                               |
|  - Isolated world "thoughtdesk-addbtn" + "browser" adapter                   |
|  - GTK3 PiP reparenting: gtk::Fixed <-> floating gtk::Window                 |
+------------------------------------------------------------------------------+
```

### 1. Tab Key & Persistence Model

1. **Rust `WebTabKey`** (`src-tauri/src/ai/web_policy.rs`):
   *   `WebTabKey::Provider(WebProvider)` parses `"chatgpt" | "claude" | "gemini"`.
   *   `WebTabKey::Browser(String)` parses strings matching `^tab-[a-z0-9_-]{1,24}$` (ASCII lowercase alphanumeric, `-`, `_`, total length 5..=28).
   *   `WebTabKey::id(&self) -> &str` returns the canonical string (`"chatgpt"`, `"tab-m1abc"`, etc.).
   *   `WebTabKey::data_dir_name(&self) -> &str` returns `provider.id()` for fixed providers and `"browser"` for all `Browser(_)` tabs (preserving existing provider profiles and isolating general browsing cookies under `<app_local_data_dir>/ai-web/browser`).
   *   `WebTabKey::adapter_key(&self) -> &str` returns `"chatgpt" | "claude" | "gemini" | "browser"`.

2. **TypeScript Types & Prefs** (`src/lib/ai/types.ts`, `src/lib/prefs.svelte.ts`, `src/lib/ai/ai.svelte.ts`, `src/lib/api.ts`, `src/lib/ai/webProviders.ts`):
   *   `export type BrowserTabId = \`tab-${string}\`;`
   *   `export type WebTabKey = WebProviderId | BrowserTabId;`
   *   `export type DefaultAiMode = 'api' | WebProviderId;`
   *   `export type AiMode = DefaultAiMode | BrowserTabId;`
   *   `export interface BrowserTabRecord { id: BrowserTabId; title: string; url: string; createdAt: number; }`
   *   Widen event/insert payload types in `types.ts`: `WebStateEvent.provider`, `WebOpenedExternalEvent.provider`, `InlineInsertEvent.provider`, and `PendingInsertRequest.sourceProvider` from `WebProviderId` to `WebTabKey`.
   *   Widen `aiState.loadedWebProviders` (`Set<WebTabKey>`) and add `aiState.pipState` (`WebPipState`) in `ai.svelte.ts`.
   *   Widen `provider` parameters on `api.aiWeb*` methods in `api.ts` from `WebProviderId` to `WebTabKey`.
   *   Widen `WEB_PROVIDER_ADAPTER_DEFAULTS` in `webProviders.ts` to `Record<WebProviderId | 'browser', ProviderSelectorAdapter>`.
   *   Add `aiBrowserTabs: BrowserTabRecord[]` (default `[]`, max 12 tabs) to `Stored` and `Prefs`. Validate each entry on `read()` (`isBrowserTabId`, string `title`, sanitized `url` or `""`); if `stored.aiMode` is a `BrowserTabId` that no longer exists in `stored.aiBrowserTabs`, fall back to `stored.aiDefaultMode`. Keep `prefs.aiDefaultMode` typed as `AiMode` (validated on `read()` against `['api', 'chatgpt', 'claude', 'gemini']`) so `SettingsAiSection.svelte` (`modeOptions: { value: AiMode; label: string }[]`) compiles with zero edits.

### 2. URL Normalization, Navigation Policy & Media Settings

1. **Frontend Input Normalization** (`src/lib/ai/browserTabs.ts`):
   *   `isBrowserTabId(value: string): value is BrowserTabId` checks `/^tab-[a-z0-9_-]{1,24}$/`.
   *   `createBrowserTabId(): BrowserTabId` generates a compliant unique ID (`tab-<base36>`).
   *   `normalizeBrowserInput(raw: string): { ok: true; url: string; kind: 'url' | 'search' } | { ok: false; error: 'empty' | 'blocked_scheme' }`:
       *   Rejects `javascript:`, `file:`, `tdfile:`, `data:`, `blob:`, `about:`, `vbscript:` (`blocked_scheme`).
       *   Accepts `https://...` with valid host.
       *   Accepts `http://localhost...`, `http://127.0.0.1...`, `http://[::1]...`; upgrades non-localhost `http://...` to `https://...`.
       *   For schemeless input with no spaces matching a hostname/IP (`localhost[:port]`, `127.0.0.1[:port]`, or `domain.tld[/...]` with `tld` >= 2 alpha chars), prepends `http://` for loopback or `https://` otherwise.
       *   Otherwise builds `https://duckduckgo.com/?q=${encodeURIComponent(trimmed)}` (`kind: 'search'`).
   *   `parseYouTubeVideoId(rawUrl: string): string | null` extracts the 11-char video ID from `youtube.com/watch?v=...`, `youtu.be/...`, `youtube.com/shorts/...`, `youtube.com/embed/...`, `youtube.com/live/...`.
   *   `formatBrowserTabTitle(url: string, pageTitle?: string | null): string` returns a concise display label (`pageTitle`, hostname without `www.`, or fallback `"New tab"`).

2. **Rust Policy & Media** (`src-tauri/src/ai/web_policy.rs`, `src-tauri/src/ai/web.rs`):
   *   `is_loopback_host(host: &str) -> bool`: matches `"localhost"`, `"127.0.0.1"`, `"[::1]"`, and `"::1"` (note `url::Url::host_str()` returns bracketed `"[::1]"` for IPv6 loopback).
   *   `validate_browser_url(raw: Option<&str>) -> Result<Url, String>` & `is_browser_allowed_url(url: &Url) -> bool`: allow `https://` with non-empty host, or `http://` when `is_loopback_host(host)` is true; reject all other schemes (`file`, `tdfile`, `javascript`, `data`, `blob`, remote `http`).
   *   `decide_navigation_policy(tab: &WebTabKey, ...)`:
       *   For `WebTabKey::Provider(p)`: preserves exact existing allow-list, SSO, extra domains, redirect chain, and external-open behavior.
       *   For `WebTabKey::Browser(_)`:
           *   Subframes: allow `https`, loopback `http`, `about:blank`, `about:srcdoc`, `blob`, `data`; block `file`, `tdfile`, `javascript`, remote `http`.
           *   Main frame: allow `about:blank` when `is_popup`; allow `is_browser_allowed_url`; block `file`, `tdfile`, `javascript`, `data`, `blob`, remote `http` (`disallowed_scheme`).
   *   In `web.rs` `wire_webview_signals` (`PolicyDecisionType::NavigationAction`): for `WebTabKey::Browser(_)`, permit `is_browser_allowed_url(&parsed)` (both `https` and loopback `http`) to navigate in-tab (`decision.use_()`), instead of forcing non-provider hosts to `OpenExternal`.
   *   `decide_popup_policy(tab: &WebTabKey, ...)`:
       *   For `WebTabKey::Provider(p)`: unchanged.
       *   For `WebTabKey::Browser(_)`: allow `about:blank` or `None` if `is_user_gesture`; allow `is_browser_allowed_url` if `is_known_sso_host` or `is_user_gesture` (`AllowRelated`); block unsolicited popups and disallowed schemes.
   *   `apply_webview_settings(wv: &webkit2gtk::WebView)` in `web.rs`:
       *   Keep existing security settings (`set_allow_universal_access_from_file_urls(false)`, `set_allow_file_access_from_file_urls(false)`).
       *   Add media settings verified in `webkit2gtk` 2.0.2:
           *   `settings.set_enable_mediasource(true)`
           *   `settings.set_enable_media(true)`
           *   `settings.set_enable_media_capabilities(true)`
           *   `settings.set_enable_fullscreen(true)`
           *   `settings.set_media_playback_allows_inline(true)`
           *   `settings.set_media_playback_requires_user_gesture(false)`
           *   (alongside existing `set_enable_webgl(true)`, `set_enable_webaudio(true)`).

### 3. IPC Commands & Event Contract

All existing `ai_web_*` commands accept `provider: String` parsed via `WebTabKey::parse(&provider)`.

#### New Tauri Commands (`src-tauri/src/commands.rs`, `src-tauri/src/main.rs`, `src/lib/api.ts`)

| Command | Rust Signature | TS Wrapper (`api.ts`) | Behavior |
| :--- | :--- | :--- | :--- |
| `ai_web_navigate` | `(provider: String, url: String) -> Result<()>` | `aiWebNavigate(provider: WebTabKey, url: string): Promise<void>` | Validates URL against tab policy; navigates existing WebView in-place (`wv.load_uri` on Linux, `wv.navigate` on non-Linux). |
| `ai_web_go_back` | `(provider: String) -> Result<bool>` | `aiWebGoBack(provider: WebTabKey): Promise<boolean>` | Calls `wv.go_back()` if `wv.can_go_back()`; returns whether navigation occurred. |
| `ai_web_go_forward` | `(provider: String) -> Result<bool>` | `aiWebGoForward(provider: WebTabKey): Promise<boolean>` | Calls `wv.go_forward()` if `wv.can_go_forward()`; returns whether navigation occurred. |
| `ai_web_set_pip` | `(provider: String, enabled: bool) -> Result<WebPipState>` | `aiWebSetPip(provider: WebTabKey, enabled: boolean): Promise<WebPipState>` | Docks out (`enabled = true`) or returns (`enabled = false`) the tab's WebView; emits `td-ai-web-pip-state`. |
| `ai_web_get_pip_state` | `() -> Result<WebPipState>` | `aiWebGetPipState(): Promise<WebPipState>` | Returns current `WebPipState`. |

#### Events Emitted to `main`

*   `td-ai-web-nav`:
    ```typescript
    export interface WebNavEvent {
      provider: WebTabKey;
      url: string;
      title: string;
      canGoBack: boolean;
      canGoForward: boolean;
    }
    ```
    Emitted on Linux from `connect_load_changed` (`Committed` / `Finished`), `connect_uri_notify`, and `connect_title_notify` (excluding popups), and from `dev-mock.ts` / `WebPane` on navigation.
*   `td-ai-web-pip-state`:
    ```typescript
    export interface WebPipState {
      active: boolean;
      provider: WebTabKey | null;
      url: string | null;
      title: string | null;
      alwaysOnTop: boolean;
    }
    ```

### 4. Linux GTK3 PiP Reparenting & Lifecycle Invariants

1. **Single Active PiP Window**:
   *   `WebManagerState` tracks `pip_tab: Option<WebTabKey>` and `pip_always_on_top: bool`.
   *   `LinuxHost` tracks `pip: Option<LinuxPipWindow>` (`window: gtk::Window`, `container: gtk::Box`, `pin_btn: gtk::ToggleButton`, `tab_key: WebTabKey`, `label: String`).
   *   Enabling PiP on tab B while tab A is already in PiP first cleanly returns tab A to its `gtk::Fixed` slot (hidden if A is not the active docked tab) before moving tab B into the PiP window.

2. **GTK3 Reparenting & Safety Invariants (`src-tauri/src/ai/web.rs`)**:
   *   **Dock out (`enabled = true`)**:
       1. Look up `slot` in `host.slots` for `label` and take an **owned `gtk::Widget` ref** (`let wv_widget = slot.children().into_iter().next()`) BEFORE removing from `slot` so its GTK refcount never drops to 0 across reparenting.
       2. `slot.remove(&wv_widget); slot.hide();` and hide `host.fixed` if no other visible non-PiP slot remains.
       3. Reset `wv_widget.set_size_request(-1, -1)` so the WebView can resize freely inside the PiP window down to minimum bounds.
       4. Create `pip_win = gtk::Window::new(gtk::WindowType::Toplevel)`:
          *   `pip_win.set_default_size(480, 290);`
          *   `pip_win.set_size_request(280, 180);`
          *   `pip_win.set_resizable(true);`
          *   `pip_win.set_keep_above(true);`
          *   `pip_win.set_skip_taskbar_hint(false);`
       5. Attach slim `gtk::HeaderBar` via `pip_win.set_titlebar(Some(&header))`:
          *   `header.set_show_close_button(true);`
          *   `header.set_decoration_layout(Some(":close"));`
          *   `header.set_title(Some(&pip_title));` (synced dynamically on `connect_title_notify` while in PiP).
          *   Pack **Always on top** `gtk::ToggleButton` (active by default; toggling calls `pip_win.set_keep_above(btn.is_active())`, updates `guard.pip_always_on_top`, and emits `td-ai-web-pip-state`).
          *   Pack **Return to panel** `gtk::Button` (`"Return"` / icon+label), whose `connect_clicked` spawns `tauri::async_runtime::spawn(async move { let _ = set_pip(&app, &state, &tab_key, false).await; });`.
       6. Pack `wv_widget` into `pip_box` (`gtk::Box::new(gtk::Orientation::Vertical, 0)`), `pip_win.add(&pip_box)`, `pip_win.show_all()`, `wv_widget.show()`, `pip_win.present()`.
       7. Connect `pip_win.connect_delete_event`: call `tauri::async_runtime::spawn(async move { let _ = set_pip(&app, &state, &tab_key, false).await; });` and return `gtk::glib::Propagation::Stop` immediately (never blocking synchronously inside the GTK signal handler, and docking back without destroying the WebView so YouTube playback continues).
   *   **Return to panel (`enabled = false`, idempotent)**:
       1. If `guard.pip_tab.as_ref() != Some(&tab_key)`, return current `WebPipState` cleanly without error (so duplicate calls from `delete-event` / `Return` button are safe).
       2. Inside `HOST.with(...)`, take `pip_entry` out of `host.pip` (`let pip_entry = host.pip.take();`) and hold an owned `gtk::Widget` ref to `wv_widget` while calling `pip_entry.container.remove(&wv_widget)` and packing `wv_widget` back into `host.slots[label]`.
       3. Reset `wv_widget.set_size_request(-1, -1)`. Check `should_show = guard.active.as_ref() == Some(&tab_key) && guard.visible`:
          *   If `should_show`: restore `slot.set_size_request(w, h)`, `host.fixed.move_(&slot, x, y)`, `slot.size_allocate(...)`, `slot.queue_resize()` from `entry.bounds`, and show `host.fixed`, `slot`, and `wv_widget`.
          *   Else: keep `slot.hide()` and `wv_widget.hide()`, and hide `host.fixed` if no other slot is visible.
       4. Drop the `HOST` `RefMut` borrow BEFORE calling `unsafe { pip_entry.window.destroy(); }` to prevent any `RefCell` `BorrowMutError` re-entrancy.
       5. Clear `guard.pip_tab` and emit `td-ai-web-pip-state` (`active: false`).

3. **Live WebView, Overlay & Mode-Switch Preservation (`web.rs`, `WebPane.svelte`)**:
   *   `open_or_focus` (`web.rs`): for `WebTabKey::Browser(_)`, if `guard.views.contains_key(&tab_key)`, NEVER close/recreate the WebView when `url` differs from `entry.custom_url`; instead preserve the live WebView (and if `guard.pip_tab.as_ref() == Some(&tab_key)`, do not touch `slot` visibility/bounds in `gtk::Fixed`, just update `guard.active = Some(tab_key)` and `guard.visible = visible` and emit current nav/pip state).
   *   `set_visible(app, state, visible)` (`ai_web_hide` / `ai_web_show`): if `guard.active == guard.pip_tab`, skip showing/hiding it inside `gtk::Fixed` so `App.svelte`'s overlay hide/show effects never affect the PiP window.
   *   `close_provider_or_all(app, state, None)`: when `provider_raw` is `None` (switching to `API` mode or closing panel when `!aiKeepWebSessions`), skip draining/closing `guard.pip_tab` from `guard.views` (and `guard.last_open`), while setting `guard.active = None; guard.visible = false;`. When `provider_raw` is `Some(id)` (e.g. closing a specific `tab-<id>` via its `x` button), return/destroy its PiP window first and close that tab's WebView.

4. **Non-Linux Fallback (`#[cfg(not(target_os = "linux"))]`)**:
   *   Implement `navigate`, `go_back`, `go_forward` (using `child.navigate(parsed)` / JS fallback where appropriate) and `set_pip` (returns `Err("Picture-in-Picture requires Linux WebKitGTK in this build".into())` or updates state cleanly without panicking) so `cargo check` / `cargo test` / `cargo clippy` pass on all targets.

### 5. Website "Add to Note" Parity

1. **`src/lib/ai/web_selectors.json`**: Add `"browser"` adapter alongside `"chatgpt"`, `"claude"`, `"gemini"`:
   *   `container`: `["main", "article", "#content", "#primary", "body"]`
   *   `message`: `["article", "main", "#above-the-fold", "#description", "#watch7-content", "body"]`
   *   `userExclude`: `["nav", "header", "footer", "aside"]`
   *   `streaming`: `[]`, `stopStreamingGlobal`: `[]`
   *   `content`: `["article", "main", "#description-inner", "#attributed-snippet-text", "#mw-content-text", ".markdown-body", "body"]`
   *   `actionRow`: `[]`, `codeBlock`: `["pre"]`
   *   `adExclude`: `["[data-ad]", "[data-sponsored]", "[aria-label*=\"Sponsored\" i]", "[aria-label*=\"Advertisement\" i]", "aside[aria-label*=\"Ad\" i]", "ytd-ad-slot-renderer", "ytd-promoted-sparkles-web-renderer", ".ad-showing"]`
   *   `composer`: `["textarea", "input[type=\"search\"]", "input[type=\"text\"]", "div[contenteditable=\"true\"]"]`
2. **`src-tauri/src/ai/web_inline.rs`**:
   *   Accept `&WebTabKey` in `boot_json` (emitting both `"provider": tab.id()` and `"adapterKey": tab.adapter_key()`), `is_inline_host_allowed` (using `is_loopback_host` so `https://`, `http://localhost`, `http://127.0.0.1`, and `http://[::1]` are permitted for `Browser`), `inline_allow_patterns` (returning `["https://*/*", "http://localhost/*", "http://127.0.0.1/*", "http://[::1]/*"]` for `Browser`), and `validate_and_parse_inline_message`.
   *   Preserve per-webview 256-bit `nonce`, constant-time check, `5 msg/sec` `InlineRateLimiter`, `2 MB` text limit, `20` image limit, `25 MB` raster sniffing, and host checks.
3. **`src-tauri/src/ai/web_inject.js`**:
   *   Read `adapterKey` from `__TD_BOOT__` (`chatgpt | claude | gemini | browser`, falling back to `DEFAULT_ADAPTERS[cfg.provider] ? cfg.provider : 'browser'`).
   *   Pass `cfg.adapterKey` (not `cfg.provider`) to `adapterFor(cfg.adapterKey)` inside `domToMarkdown`, `scanDomNow`, `updateSelectionPill`, `runPingHealth`, `extractLastReplyData`, `extractSelectionData`, `collectLastReplyImagesData`, `computeReplyStatus`, and `fillComposer`.
   *   Update `emitReplyStatusNow()` to allow `location.protocol === 'https:'` OR (`cfg.adapterKey === 'browser'` && `location.protocol === 'http:'` && loopback host `localhost | 127.0.0.1 | [::1]`).
   *   When `adapterKey === 'browser'`:
       *   `isEffectiveEnabled()` checks `cfg.enabled` (not `cfg.providers[cfg.provider]`).
       *   `scanDomNow()` injects hover `Add image` buttons onto qualifying `<img>` (`>= 32px` inside `main`/`article`/`body`, excluding nav/header/footer/ad chrome) without injecting per-reply footer buttons onto arbitrary sites.
       *   `updateSelectionPill()` allows selection anywhere in non-input, non-ad content (`isInsideAssistantMessage` returns `true` for `adapterKey === 'browser'`).
       *   `extractLastReplyData()` / `collectLastReplyImagesData()` include a clean generic page fallback (preferring `<article>`, `<main>`, or YouTube metadata `#title h1` + `#description-inner` when on `youtube.com`, falling back to `document.body` while stripping nav/header/footer/script/style/ad chrome).

### 6. Frontend UI & Mock Window

1. **`AiPanel.svelte`**:
   *   Keep `.head-switcher` horizontally scrollable (`overflow-x: auto; scrollbar-width: none;`) containing `<Segmented>` for the 4 mandatory fixed tabs (`API`, `ChatGPT`, `Claude`, `Gemini`) followed by custom browser tab chips (`tab-<id>`) each with title + close `x` button, and a `+` button (`aria-label={t('ai.browser.newTab')}`).
   *   Keep `.head-actions` intact (`New chat` when `prefs.aiMode === 'api'`, `Settings`, `Close`).
   *   When closing an active `tab-<id>`, call `api.aiWebClose(id)`, remove it from `prefs.aiBrowserTabs`, and switch `prefs.aiMode` to the adjacent custom tab or `'api'`.
   *   Mount `PipMockWindow.svelte` when `!isDesktop() && allowMockWeb && aiState.pipState?.active`.

2. **`WebPane.svelte`**:
   *   Accept `tabKey: WebTabKey` (and `kind: 'provider' | 'browser'`, `title`, `url`, `onNavigateUrl`, `onTitleChange`).
   *   **Live WebView & PiP lifecycle**:
       *   The reactive `$effect` that opens/switches WebViews MUST key only on `tabKey` (NOT on `url` changes emitted by `td-ai-web-nav` or in-tab navigation), so in-place navigation (`aiWebNavigate`) and PiP playback are never killed by reactive close/reopen.
       *   When switching from `prev` to `next` while `!prefs.aiKeepWebSessions`, NEVER call `api.aiWebClose(prev)` if `aiState.pipState?.active && aiState.pipState.provider === prev`.
       *   When user submits a URL/search or clicks a quick-launch card on a browser tab: if that `tabKey` has not been opened yet (`!openedTabs.has(tabKey)`), call `api.aiWebOpen(tabKey, targetUrl, bounds, ...)`; if already opened, call `api.aiWebNavigate(tabKey, targetUrl)`.
   *   When `kind === 'browser'`, render a compact browser navigation bar above the Add-to-note toolbar:
       *   `Back` (`disabled={!canGoBack}`), `Forward` (`disabled={!canGoForward}`), `Reload`
       *   URL/Search `<input>` (`aria-label={t('ai.browser.addressLabel')}`): Enter or pasting a URL triggers `normalizeBrowserInput`, updates the tab URL, and navigates immediately via `aiWebOpen` / `aiWebNavigate`.
       *   `PiP` toggle button (`aria-pressed={isThisTabPip}`, disabled when blank start page).
       *   `Open external` button.
   *   Also offer a `PiP` icon button on fixed web provider toolbars when a page is loaded.
   *   Toolbar labels on `kind === 'browser'`: show `Add selection`, `Add page` (calls `aiWebExtractLastReply(tabKey)`), `Add image`, `Paste clipboard` (omit AI-chat-only `Copy note` / `Fill chat box` / `Paste edit`, and omit the AI-provider login caveat bar).
   *   In `.web-slot`:
       *   If `kind === 'browser' && !url.trim()`: render New Tab start page with quick-launch cards (**YouTube**, **DuckDuckGo**, **Wikipedia**, **MDN**) and search prompt hint (no native webview shown).
       *   Else if `isThisTabPip`: render `"Floating in Picture-in-Picture"` card with **"Return to panel"** button.
       *   Else if `!isDesktop() && allowMockWeb` and `kind === 'browser'`: render deterministic mock webpage / YouTube player DOM so selection, Add page, Add image, and PiP work in browser E2E tests.

3. **`PipMockWindow.svelte` & `src/dev-mock.ts`**:
   *   Interactive floating window (`position: fixed`, initial `460x290` at bottom-right resolved to numeric `left/top/width/height`), pointer-draggable title bar (`[data-testid="pip-drag-handle"]`), corner resize handle (`[data-testid="pip-resize-handle"]`, min `280x180`), Always-on-Top indicator toggle, **"Return to panel"** button, close `x` button (returns to panel), and YouTube / webpage preview body.
   *   `dev-mock.ts` implements `ai_web_navigate`, `ai_web_go_back`, `ai_web_go_forward`, `ai_web_set_pip`, `ai_web_get_pip_state`, emits `td:mock-web-nav` & `td:mock-web-pip-state`, and returns mock webpage/YouTube payloads for `ai_web_extract_*` on `tab-*` tabs when no `localStorage` test override is present.

## Alternatives Considered

### Alternative A: Open a Separate Tauri `WebviewWindow` for PiP Instead of GTK3 Reparenting
*   **Pros**: Avoids `gtk::Fixed` reparenting code.
*   **Cons**: Creates a second WebView process with separate state, reloading YouTube from timestamp `0:00` and losing playback/auth state on every PiP toggle.
*   **Reason for Rejection**: Rejected by author: live reparenting of the existing `webkit2gtk::WebView` keeps video playback, scroll position, and session cookies continuous across dock and undock.

### Alternative B: Inline-Iframe Inside Main NotesDesk WebView for Browser Tabs
*   **Pros**: Works without child `Webview` management.
*   **Cons**: Blocked by `X-Frame-Options` / `frame-ancestors` on YouTube, Google, Wikipedia, and most sites, and restricted by `tauri.conf.json` CSP (`frame-src http://tdfile.localhost tdfile:`).
*   **Reason for Rejection**: Rejected by author: real websites require isolated child `WebKitWebView` instances.

## Non-Functional Requirements

*   **Security & Privacy**: Zero Tauri IPC in child webviews (`tdfile:` and `__TAURI_INTERNALS__` never exposed); `file://`, `tdfile://`, and `javascript:` blocked in top-level navigation and URL normalization; `thoughtdesk-addbtn` isolated world retains 256-bit per-webview nonce, constant-time compare, 5 msg/sec rate limit, 2 MB text cap, and 25 MB raster sniffing.
*   **i18n**: All new keys in `src/locales/en/ai.json` must be used in `src/`, paired with matching keys in `src/locales/es/ai.json` and `@key` notes for single-word or `{placeholder}` strings so `npm run i18n` passes with 0 errors.
*   **Backwards Compatibility**: `AiPanel.svelte` preserves `[role="radio"]` labels (`API`, `ChatGPT`, `Claude`, `Gemini`) inside `.head-switcher` and `New chat` button in `.head-actions`.

--------------------------------------------------------------------------------

## Detailed Implementation Plan

### Target Files to Create/Modify

#### 1. `src-tauri/src/ai/web_policy.rs` (Modify)
*   **Type / Scope**: Rust navigation/popup policy & tab key parsing.
*   **Proposed Changes**: Add `WebTabKey` (`Provider(WebProvider) | Browser(String)` with `is_valid_browser_tab_id`), `validate_browser_url`, `is_browser_allowed_url`. Generalize `decide_navigation_policy`, `decide_popup_policy`, `NewDiagEvent`, `WebDiagEvent` to accept `&WebTabKey` while keeping `WebProvider` APIs working. Add unit tests for `WebTabKey`, arbitrary HTTPS, YouTube, `http://localhost`, and blocked `file:`/`tdfile:`/`javascript:`/`http://evil.com`.

#### 2. `src-tauri/src/ai/web_inline.rs` (Modify)
*   **Type / Scope**: Rust isolated-world configuration & message validator.
*   **Proposed Changes**: Generalize `boot_json`, `is_inline_host_allowed`, `provider_inline_allow_patterns` (renamed/aliased `inline_allow_patterns`), and `validate_and_parse_inline_message` to `&WebTabKey`. Support `Browser(_)` on `https://*/*`, `http://localhost/*`, `http://127.0.0.1/*` with `"browser"` `adapterKey`. Add unit tests for browser inline validation and rejection of `file:`/`tdfile:`.

#### 3. `src/lib/ai/web_selectors.json` (Modify)
*   **Type / Scope**: Shared selector configuration embedded by Rust & TS.
*   **Proposed Changes**: Add `"browser"` adapter key with `main`/`article`/YouTube description selectors and ad exclusions.

#### 4. `src-tauri/src/ai/web_inject.js` & `src-tauri/src/ai/web_inject.css` (Modify)
*   **Type / Scope**: Isolated-world DOM extractor & UI injector.
*   **Proposed Changes**: Support `boot.adapterKey` (`browser` fallback), allow selection pill + hover `Add image` (`>= 32px`) + `extractLastReplyData` (`article`/`main`/YouTube fallback) + `collectLastReplyImagesData` on `browser` tabs without injecting chat-reply footer buttons onto generic sites.

#### 5. `src-tauri/src/ai/web.rs`, `src-tauri/src/commands.rs`, `src-tauri/src/main.rs` (Modify)
*   **Type / Scope**: Rust WebView lifecycle, media settings, navigation, and GTK3 PiP reparenting.
*   **Proposed Changes**:
    *   Update `WebManagerState` (`views`, `last_open`, `active`, `ping_waiters`, `crash_counts` keyed by `WebTabKey`, plus `pip_tab`, `pip_always_on_top`).
    *   Enable `mediasource`, `media`, `media_capabilities`, `fullscreen`, `media_playback_allows_inline`, and `media_playback_requires_user_gesture(false)` in `apply_webview_settings`.
    *   Implement `navigate`, `go_back`, `go_forward`, `set_pip`, `get_pip_state` and emit `td-ai-web-nav` and `td-ai-web-pip-state`.
    *   Implement GTK3 `gtk::Fixed` <-> `gtk::Window` reparenting with `gtk::HeaderBar`, Always-on-Top toggle, Return-to-panel button, and `delete-event` docking back cleanly without destroying the WebView. Keep `#[cfg(not(target_os = "linux"))]` compiling cleanly.
    *   Register the 5 new commands in `commands.rs` and `main.rs`.

#### 6. `src/lib/ai/browserTabs.ts` (Create) & `tests/unit/browser-tabs.test.mjs` (Create)
*   **Type / Scope**: Browser URL/search normalizer, ID validator, YouTube parser, and unit tests.
*   **Proposed Changes**: Implement `isBrowserTabId`, `createBrowserTabId`, `normalizeBrowserInput`, `parseYouTubeVideoId`, `formatBrowserTabTitle` and test all schemes, domains, loopback URLs, search queries, and YouTube URL variants in `tests/unit/browser-tabs.test.mjs`.

#### 7. `src/lib/ai/types.ts`, `src/lib/ai/ai.svelte.ts`, `src/lib/prefs.svelte.ts`, `src/lib/api.ts`, `src/lib/ai/webProviders.ts`, `src/App.svelte` (Modify)
*   **Type / Scope**: Frontend types, reactive state, persisted tabs, IPC bindings, and overlay visibility.
*   **Proposed Changes**: Add `BrowserTabId`, `WebTabKey`, `BrowserTabRecord`, `WebNavEvent`, `WebPipState`; widen `AiMode` and `PendingInsertRequest.sourceProvider` to accept `WebTabKey`; persist `aiBrowserTabs` in `prefs.svelte.ts`; track `pipState` in `aiState`; add `api.aiWebNavigate`, `api.aiWebGoBack`, `api.aiWebGoForward`, `api.aiWebSetPip`, `api.aiWebGetPipState`. Ensure `App.svelte` / `aiState` does not close an active PiP tab when switching to `'api'` or closing the panel unless explicitly closed.

#### 8. `src/lib/ai/AiPanel.svelte`, `src/lib/ai/WebPane.svelte`, `src/lib/ai/PipMockWindow.svelte` (Create/Modify), `src/lib/components/Icon.svelte` (Modify if needed)
*   **Type / Scope**: Svelte UI components.
*   **Proposed Changes**:
    *   `AiPanel.svelte`: add closable `tab-<id>` chips and `+` button beside `<Segmented>` inside `.head-switcher`; handle closing tabs and rendering `PipMockWindow`.
    *   `WebPane.svelte`: generalize `provider` prop to `tabKey: WebTabKey` + `kind: 'provider' | 'browser'`, add browser address/nav bar, Start Page quick-launch cards (including YouTube), PiP button & docked-out placeholder, browser Add-to-note toolbar (`Add selection`, `Add page`, `Add image`, `Paste clipboard`), and `td-ai-web-nav` / `td-ai-web-pip-state` listeners.
    *   `PipMockWindow.svelte`: draggable + corner-resizable floating PiP mock window with Always-on-Top toggle, Return-to-panel button, and live YouTube/webpage preview.

#### 9. `src/dev-mock.ts`, `src/locales/en/ai.json`, `src/locales/es/ai.json` (Modify)
*   **Type / Scope**: Browser dev mock & localization.
*   **Proposed Changes**: Mock all new `ai_web_*` commands and events in `dev-mock.ts` (including realistic webpage/YouTube extraction payloads for `tab-*` tabs); add all `ai.browser.*` and `ai.pip.*` keys in `en/ai.json` and `es/ai.json` following `i18n-check.mjs` rules.

#### 10. `tests/e2e/ai-browser-pip.spec.ts` (Create) & `docs/ai-panel.md` (Modify)
*   **Type / Scope**: Playwright E2E suite and documentation.
*   **Proposed Changes**: E2E coverage for mandatory tabs preserved, `+` browser tab creation, URL/search navigation, YouTube tab open, Add page/selection/image into open note, PiP open -> drag move -> resize -> Return to panel, and tab close. Update `docs/ai-panel.md`.

### Verification Plan

*   **Type Checking**: `npm run check` (0 errors)
*   **i18n Validation**: `npm run i18n` (0 errors)
*   **Frontend Unit Tests**: `node --test tests/unit/*.mjs` (all pass, including `browser-tabs.test.mjs`)
*   **Rust Tests & Lints**: `cd src-tauri && cargo test && cargo clippy -- -D warnings` (all pass, 0 warnings)
*   **Playwright E2E Suite**: `npx playwright test tests/e2e/ai-browser-pip.spec.ts tests/e2e/ai-panel.spec.ts tests/e2e/ai-live-edit.spec.ts tests/e2e/model-effort-picker.spec.ts tests/e2e/web-inline-add.spec.ts`
*   **Visual & Interactive Verification**: `playwright-cli` against `http://localhost:1420/?mockWeb=1` verifying mandatory tabs, URL load, Add-to-note popover/insert, and YouTube PiP drag + resize + Return to panel with screenshots.
*   **Release Build Check**: `CARGO_ENCODED_RUSTFLAGS="$(printf '%s\x1f%s' "--remap-path-prefix=$HOME=/build" "--remap-path-prefix=$PWD=/src")" npx tauri build --no-bundle`

--------------------------------------------------------------------------------

*Drafted with EGM*

