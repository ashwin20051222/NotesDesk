# Cross-Platform Web/PiP Parity & Multi-Platform GitHub Release (v0.9.0)

*   **Author:** ashwin20051222
*   **Status:** Proposed
*   **Date:** 2026-12-15

--------------------------------------------------------------------------------

## Overview

This specification covers two coordinated deliverables for NotesDesk `v0.9.0`:

1. **Non-Linux (`Windows WebView2` & `macOS WKWebView`) Web/PiP Runtime Parity** in `src-tauri/src/ai/web.rs`: bringing navigation tracking (`td-ai-web-nav`), document title updates, Windows `WebView2` script evaluation (`Add selection` / `Add page` / blank watchdog), back/forward history, and native movable/resizable always-on-top Picture-in-Picture (`PiP`) window reparenting to Windows and macOS without regressing Linux WebKitGTK.
2. **Multi-Platform Packaging & Public GitHub Release Automation**: updating `src-tauri/tauri.conf.json`, creating `packaging/arch/PKGBUILD` + `packaging/linux/notesdesk.desktop`, updating `.github/workflows/release.yml` to build and publish a non-draft GitHub Release (`v0.9.0`) with Windows NSIS installer + portable `.exe`, Ubuntu/Debian `.deb`, Linux `.AppImage`, Arch Linux `.pkg.tar.zst`, macOS universal `.dmg`, and `SHA256SUMS`, and updating `README.md` / `CHANGELOG.md` install documentation.

## The Problem

1. In `src-tauri/src/ai/web.rs`, the `#[cfg(not(target_os = "linux"))]` `platform` module currently uses stub behavior for several Web/Browser/PiP features:
   *   `builder` in `open_or_focus` attaches `.on_navigation` and `.on_new_window`, but does not hook `on_page_load` or `on_document_title_changed`, so `td-ai-web-nav` (`url`, `title`, `canGoBack`, `canGoForward`) is never emitted and browser tab titles/history buttons do not update on Windows or macOS.
   *   `eval_js` returns `Err("Direct DOM script evaluation is not implemented on this platform...")`, disabling `WebPane.svelte`'s `extractSelectionScript()` / `extractLastReplyScript()` fallback and blank-page watchdog on Windows `WebView2`.
   *   `go_back` / `go_forward` fire `window.history.back()` blindly and always return `Ok(true)`.
   *   `dock_out_pip` unconditionally returns `Err("Picture-in-Picture requires Linux WebKitGTK in this build")`, even though `tauri 2.12.3` (with `unstable` already enabled in `Cargo.toml`) natively implements `Webview::reparent(&Window)` on both Windows (`SetParent` on `WebView2` HWND) and macOS (`addSubview` on `WKWebView`).
2. `src-tauri/tauri.conf.json` currently sets `bundle.targets: ["nsis"]` without Linux `.deb` dependencies or AppImage media framework settings, there is no Arch Linux `PKGBUILD` or `.desktop` file, and `.github/workflows/release.yml` creates a `--draft` release without a Windows portable `.exe` or Arch `.pkg.tar.zst` job.

## Goals

*   **Windows & macOS Web/Browser parity**: Wire `WebviewBuilder::on_page_load` and `WebviewBuilder::on_document_title_changed` in `src-tauri/src/ai/web.rs` to emit `td-ai-web-state` and `td-ai-web-nav` (`url`, `title`, `canGoBack`, `canGoForward`), plus real `go_back` / `go_forward` navigation.
*   **Windows `WebView2` `eval_js` parity**: Implement `eval_js` on `#[cfg(target_os = "windows")]` via `webview2_com` (`ICoreWebView2::ExecuteScript` + `ExecuteScriptCompletedHandler`) and `clear_webview_data` via `ICoreWebView2_13::Profile` / `ICoreWebView2Profile2::ClearBrowsingDataAll` so `Add selection`, `Add page`, and the blank-page watchdog work on Windows with zero Tauri IPC on remote origins.
*   **Cross-platform native PiP**: Implement movable, resizable, always-on-top floating PiP on `#[cfg(not(target_os = "linux"))]` using `tauri::window::WindowBuilder` + `child.reparent(&pip_win)` + `WindowEvent::Resized` bounds sync + `WindowEvent::CloseRequested` (`prevent_close()` -> async dock back into `main` window), keeping playback/cookies/history alive across dock and undock.
*   **Zero Linux regression**: Keep `#[cfg(target_os = "linux")]` WebKitGTK `Overlay` + `gtk::Fixed` + GTK3 `HeaderBar` PiP untouched and passing `cargo test` & `cargo clippy`.
*   **Complete release packaging**: Produce `NotesDesk-${version}-windows-x86_64-setup.exe`, `NotesDesk-${version}-windows-x86_64.exe`, `NotesDesk-${version}-linux-x86_64.deb`, `NotesDesk-${version}-linux-x86_64.AppImage`, `NotesDesk-${version}-linux-x86_64.pkg.tar.zst`, `NotesDesk-${version}-macos-universal.dmg`, and `SHA256SUMS` in a public, non-draft GitHub Release on `v*` tag push.

## Non-Goals

*   Enabling `supports_isolated_world()` off-Linux (Windows `WebView2` and macOS `WKWebView` in `wry 0.57.0` do not provide an isolated script world; keeping `supports_isolated_world() -> false` off-Linux preserves the security boundary where remote page JS has zero message-handler access and extraction runs strictly host-initiated on button click).
*   Code signing or notarization certificates (builds remain intentionally unsigned and verified via `SHA256SUMS`).
*   Re-enabling `tauri-plugin-updater` or any cloud defaults.
*   Modifying `~/.local/share/app.thoughtdesk.desktop/` or `/home/silicondoc/thought-desk`.

## Critical User Journeys (CUJs)

### CUJ 1: Windows / macOS Browser Tab Navigation & History
*   **Given**: A user runs NotesDesk on Windows (`WebView2`) or macOS (`WKWebView`) and opens a `+ 🌐` browser tab.
*   **When**: The user navigates to Wikipedia, follows a link, then clicks Back and Forward.
*   **Then**: `on_page_load` and `on_document_title_changed` update the tab title, URL bar, and `canGoBack` / `canGoForward` button states via `td-ai-web-nav`, and `ai_web_go_back` / `ai_web_go_forward` navigate the child webview cleanly.

### CUJ 2: Windows Website "Add to Note" via `WebView2` `ExecuteScript`
*   **Given**: A user has a note open on Windows and loads a webpage or AI chat thread in the AI panel.
*   **When**: The user highlights text or clicks `Add selection` / `Add page`.
*   **Then**: `run_isolated_extract` returns `isolated_world_unsupported`, `WebPane.svelte` falls back to `api.aiWebEvalSelection(...)`, Windows `eval_js` executes the DOM extractor via `ICoreWebView2::ExecuteScript` (zero page-world IPC), and `AddToNotePopover` opens and inserts cleanly into the note.

### CUJ 3: Windows / macOS Movable & Resizable Native PiP
*   **Given**: A user is watching a YouTube video inside a browser tab on Windows or macOS.
*   **When**: The user clicks **PiP**, drags and resizes the floating native OS window, then clicks the window `×` button or **Return to panel**.
*   **Then**: The live child `Webview` is reparented into a `480x290` (min `280x180`) always-on-top resizable `tauri::Window`, resizes with the window via `WindowEvent::Resized`, and reparents back into the `main` window on close/return without stopping YouTube playback.

### CUJ 4: Multi-Platform Release & Install
*   **Given**: Tag `v0.9.0` is pushed to `origin` (`ashwin20051222/NotesDesk`).
*   **When**: `.github/workflows/release.yml` runs `linux`, `arch`, `windows`, `macos`, and `publish`.
*   **Then**: All six platform artifacts plus `SHA256SUMS` are built cleanly without custom secrets and published in a non-draft GitHub Release `v0.9.0`.

## Technical Plan (Architecture)

### 1. Non-Linux WebView Lifecycle, Navigation & `WebView2` (`src-tauri/src/ai/web.rs`)

All symbols below are verified in `tauri 2.12.3`, `wry 0.57.0`, `webview2-com 0.39.1`, and `windows-core 0.62.2` (already declared in `src-tauri/Cargo.toml`):

1. **Per-WebView Navigation & Title Hooks (`open_or_focus` `#[cfg(not(target_os = "linux"))]` builder)**:
   *   Keep existing `.data_directory(data_dir.clone())`, `.on_navigation(...)`, and `.on_new_window(...)` policy enforcement untouched.
   *   Attach `.on_page_load({ ... })`:
       *   On `tauri::webview::PageLoadEvent::Started`: call `emit_state(&app, &tab, "loading", Some(payload.url().as_str()), None, false)`.
       *   On `tauri::webview::PageLoadEvent::Finished`:
           *   Clear `guard.crash_counts.remove(&tab)`, update `entry.current_url = Some(payload.url().as_str().to_string())`, and read `current_title` + `bounds`.
           *   On `#[cfg(target_os = "windows")]`, query live `(can_go_back, can_go_forward)` asynchronously via `ExecuteScript` (`JSON.stringify({ back: Boolean(window.navigation ? window.navigation.canGoBack : history.length > 1), forward: Boolean(window.navigation ? window.navigation.canGoForward : false) })`) and update `NonLinuxNavState`, or fall back to tracked stack state on macOS.
           *   Emit `td-ai-web-state` (`"ready"`) and `td-ai-web-nav` (`WebNavEvent { provider: tab.id(), url, title, can_go_back, can_go_forward }`).
   *   Attach `.on_document_title_changed({ ... })`:
       *   Update `entry.current_title = Some(title.clone())` in `WebManagerState` when non-empty.
       *   If `guard.pip_tab.as_ref() == Some(&tab)` and `pip_win_label` exists: update `pip_win.set_title(&title)` and emit `td-ai-web-pip-state`.
       *   Emit `td-ai-web-nav` with current URL, updated `title`, and current `can_go_back`/`can_go_forward` flags.

2. **Non-Linux Navigation History State (`NonLinuxNavState` inside `WebManagerState`)**:
   *   Track `nav_history: HashMap<WebTabKey, Vec<String>>` and `nav_index: HashMap<WebTabKey, usize>` (and `pending_history_step: HashMap<WebTabKey, bool>` so `go_back`/`go_forward` do not append duplicate entries when `PageLoadEvent::Finished` fires).
   *   On `go_back(child)`:
       *   On `#[cfg(target_os = "windows")]`: query `can_go_back` (using `ExecuteScript` or tracked stack) and call `unsafe { let Ok(core) = pv.controller().CoreWebView2() else { return; }; let _ = core.GoBack(); }` inside `child.with_webview(...)`; return `Ok(did_go_back)`.
       *   On `#[cfg(all(not(target_os = "linux"), not(target_os = "windows")))]`: if `nav_index > 0`, decrement `nav_index`, mark `pending_history_step`, call `child.eval("window.history.back()")`, emit `td-ai-web-nav`, return `Ok(true)`; else `Ok(false)`.
   *   On `go_forward(child)`: mirror `go_back` with `core.GoForward()` on Windows and `window.history.forward()` + `nav_index + 1 < history.len()` on macOS.
   *   On `reload(child)`: call `child.reload()` (`child.eval("window.location.reload()")`).

3. **Windows `WebView2` `eval_js` & `clear_webview_data`**:
   *   `#[cfg(target_os = "windows")] pub async fn eval_js(child: &Webview<Wry>, script: String) -> Result<String, String>`:
       *   Use `tokio::sync::oneshot::channel::<Result<String, String>>()` wrapped in `Arc<Mutex<Option<Sender<...>>>>`.
       *   Call `child.with_webview(move |pv| { ... })`:
           *   `let core = pv.controller().CoreWebView2();`
           *   `let js = windows_core::HSTRING::from(script.as_str());`
           *   `core.ExecuteScript(&js, &webview2_com::ExecuteScriptCompletedHandler::create(Box::new(move |err, res| { ... Ok(()) })))`
       *   Await with `tokio::time::timeout(Duration::from_secs(3), rx)` so DOM extraction (`extractSelectionScript()`, `extractLastReplyScript()`, blank watchdog) never hangs.
       *   Note: `ExecuteScript` returns JSON-encoded string literals (e.g. `"\"{\\\"ok\\\":true,...}\""`), which `src/lib/ai/webProviders.ts::parseWebEvalResult` and `WebPane.svelte::runBlankWatchdog` already unwrap cleanly!
   *   `#[cfg(target_os = "windows")] pub async fn clear_webview_data(child: &Webview<Wry>)`:
       *   Use `core.cast::<ICoreWebView2_13>()?.Profile()?.cast::<ICoreWebView2Profile2>()?.ClearBrowsingDataAll(&ClearBrowsingDataCompletedHandler::create(...))` with a short timeout (800 ms) matching Linux.
   *   Keep `#[cfg(all(not(target_os = "linux"), not(target_os = "windows")))]` (`macOS`) `eval_js` returning the clean unsupported message and `clear_webview_data` flushing/no-op without requiring new Objective-C crates.

4. **Non-Linux Native Floating PiP (`dock_out_pip` / `dock_in_pip` in `#[cfg(not(target_os = "linux"))]`)**:
   *   Add `non_linux_pip_win: Option<String>` and `pip_seq: u64` to `WebManagerState` (or `#[cfg(not(target_os = "linux"))]` fields on `WebManagerState`).
   *   Update `platform::dock_in_pip` signature on **both** `#[cfg(target_os = "linux")]` and `#[cfg(not(target_os = "linux"))]` (and the single call site in `set_pip`) to accept `(app: &AppHandle<Wry>, shared: Arc<Mutex<WebManagerState>>, child: &Webview<Wry>, tab: &WebTabKey, should_show: bool, bounds: Option<WebBounds>)`.
   *   **`dock_out_pip`**:
       1. Increment `pip_seq` and build unique label `format!("ai-web-pip-{seq}")` (preventing label collision if PiP is toggled rapidly while an old OS window finishes async `destroy()`).
       2. Create a native Tauri window (`tauri::window::WindowBuilder::new(app, &pip_win_label)`):
          *   `.title(pip_title)`
          *   `.inner_size(480.0, 290.0)`
          *   `.min_inner_size(280.0, 180.0)`
          *   `.resizable(true)`
          *   `.decorations(true)`
          *   `.always_on_top(always_on_top)`
          *   `.build()`
       3. Reparent the live child webview into the floating window:
          *   `child.reparent(&pip_win)?`
          *   Compute logical client size of `pip_win` (`let scale = pip_win.scale_factor().unwrap_or(1.0); let sz = pip_win.inner_size()?.to_logical::<f64>(scale);`) and call `set_bounds(child, WebBounds { x: 0.0, y: 0.0, width: sz.width, height: sz.height })?` and `child.show()?`.
       4. Hook `pip_win.on_window_event`:
          *   `tauri::WindowEvent::Resized(phys)`: convert `phys.to_logical::<f64>(scale)` and call `set_bounds(&child_clone, WebBounds { x: 0.0, y: 0.0, width: logical.width, height: logical.height })`.
          *   `tauri::WindowEvent::CloseRequested { api, .. }`: call `api.prevent_close()`, then `tauri::async_runtime::spawn(async move { let state = app_clone.state::<WebPanelState>(); let _ = set_pip(&app_clone, &state, tab_id.as_str(), false).await; });`.
       5. Store `non_linux_pip_win = Some(pip_win_label)` in `WebManagerState`.
   *   **`dock_in_pip`**:
       1. Take `pip_win_label` from `WebManagerState` (`guard.non_linux_pip_win.take()`).
       2. Look up `main_win = app.get_window("main")` and call `child.reparent(&main_win)?`.
       3. Restore `child` visibility & bounds in `main_win`: if `should_show` and `bounds` is `Some(b)`, call `set_bounds(child, b)` and `child.show()`; otherwise call `child.hide()`.
       4. If `let Some(lbl) = pip_win_label`, look up `app.get_window(&lbl)` and call `let _ = w.destroy();` **after** `reparent(&main_win)` has moved the child WebView out of the PiP window.

### 2. Multi-Platform Bundling & Arch Packaging

1. **`src-tauri/tauri.conf.json`**:
   *   Set `bundle.targets` to `["nsis", "deb", "appimage", "dmg"]`.
   *   Add `bundle.linux`:
       ```json
       "linux": {
         "deb": {
           "depends": [
             "libwebkit2gtk-4.1-0",
             "libgtk-3-0",
             "libsoup-3.0-0",
             "libssl3",
             "librsvg2-2"
           ]
         },
         "appimage": {
           "bundleMediaFramework": true
         }
       }
       ```

2. **`packaging/linux/notesdesk.desktop`**:
   *   Standard Freedesktop `.desktop` entry:
       *   `Name=NotesDesk`
       *   `Comment=A fast, local-first study notes app with a built-in AI side panel`
       *   `Exec=thought-desk %U`
       *   `Icon=notesdesk`
       *   `Terminal=false`
       *   `Type=Application`
       *   `Categories=Office;Education;Utility;`
       *   `StartupWMClass=thought-desk`

3. **`packaging/arch/PKGBUILD`**:
   *   Metadata: `pkgname=notesdesk`, `pkgver=0.9.0`, `pkgrel=1`, `pkgdesc="A fast, local-first study notes app with a built-in AI side panel"`, `arch=('x86_64')`, `url="https://github.com/ashwin20051222/NotesDesk"`, `license=('AGPL-3.0-or-later')`.
   *   Dependencies: `depends=('webkit2gtk-4.1' 'gtk3' 'libsoup3' 'openssl' 'librsvg')`, `makedepends=('nodejs' 'npm' 'rust' 'cargo' 'pkgconf')`.
   *   `source=("NotesDesk-${pkgver}.tar.gz::${url}/archive/refs/tags/v${pkgver}.tar.gz")` and `sha256sums=('SKIP')` (allowing CI to inject the exact `git archive` tarball for both tags and `workflow_dispatch`, and allowing local `makepkg` builds from GitHub release tarballs).
   *   `build()`:
       *   `cd "$srcdir/NotesDesk-$pkgver"`
       *   `npm ci`
       *   `CARGO_ENCODED_RUSTFLAGS="$(printf '%s\x1f%s' "--remap-path-prefix=$HOME=/build" "--remap-path-prefix=$PWD=/src")" npx tauri build --no-bundle`
   *   `package()`:
       *   Install binary `/usr/bin/thought-desk` (`755`) and convenience symlink `/usr/bin/notesdesk -> thought-desk`.
       *   Install `packaging/linux/notesdesk.desktop` -> `/usr/share/applications/notesdesk.desktop` (`644`).
       *   Install icons `src-tauri/icons/{32x32,128x128,128x128@2x}.png` -> `/usr/share/icons/hicolor/{32x32,128x128,256x256}/apps/notesdesk.png` (`icon.png` -> `512x512` if desired, plus `icon.svg` -> `/usr/share/icons/hicolor/scalable/apps/notesdesk.svg`).
       *   Install `LICENSE` -> `/usr/share/licenses/$pkgname/LICENSE` and `NOTICE.md` -> `/usr/share/doc/$pkgname/NOTICE.md`.

4. **`.github/workflows/release.yml`**:
   *   **`linux` job (`ubuntu-22.04`)**:
       *   Install `libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev libxdo-dev libssl-dev librsvg2-dev libdbus-1-dev libfuse2 file`.
       *   Run `APPIMAGE_EXTRACT_AND_RUN=1 npx tauri build --bundles appimage,deb` with `RUSTFLAGS` path remapping.
       *   Output `NotesDesk-${version}-linux-x86_64.AppImage` and `NotesDesk-${version}-linux-x86_64.deb`.
   *   **`arch` job (`ubuntu-22.04` with `container: archlinux:base-devel`)**:
       *   Install packages inside container: `pacman -Syu --noconfirm --needed base-devel nodejs npm rust webkit2gtk-4.1 gtk3 libsoup3 openssl librsvg git`.
       *   Configure `git config --global --add safe.directory "$GITHUB_WORKSPACE"`, create build user `builder`, generate `packaging/arch/NotesDesk-${version}.tar.gz` via `git archive --format=tar.gz --prefix="NotesDesk-${version}/" HEAD`, run `makepkg --noconfirm` as `builder`, and copy `notesdesk-${version}-*-x86_64.pkg.tar.zst` to `release/NotesDesk-${version}-linux-x86_64.pkg.tar.zst`.
       *   Upload `release-arch` artifact (`if-no-files-found: error`).
   *   **`windows` job (`windows-latest`)**:
       *   Build NSIS + release executable: `npx tauri build --bundles nsis`.
       *   Gather BOTH:
           *   `NotesDesk-${version}-windows-x86_64-setup.exe` (from `src-tauri/target/release/bundle/nsis/*-setup.exe`)
           *   `NotesDesk-${version}-windows-x86_64.exe` (standalone portable binary from `src-tauri/target/release/thought-desk.exe`)
   *   **`macos` job (`macos-latest`)**:
       *   Keep `NotesDesk-${version}-macos-universal.dmg`.
   *   **`publish` job (`needs: [linux, arch, windows, macos]`, `if: startsWith(github.ref, 'refs/tags/v')`)**:
       *   Download all `release-*` artifacts, generate `SHA256SUMS` (`sha256sum NotesDesk-* > SHA256SUMS`), and run `gh release create "$GITHUB_REF_NAME" release/* --title "NotesDesk ${GITHUB_REF_NAME#v}" --notes "..."` **without `--draft`** so the release is immediately public.

5. **Documentation Updates (`README.md`, `CHANGELOG.md`)**:
   *   Add an **Install** section in `README.md` covering Windows (`setup.exe` & portable `.exe`), Ubuntu/Debian (`sudo apt install ./NotesDesk-...-linux-x86_64.deb`), Arch Linux (`sudo pacman -U NotesDesk-...-linux-x86_64.pkg.tar.zst` or `makepkg` from `packaging/arch/`), Linux AppImage (`chmod +x` + run), macOS (`.dmg`), and `SHA256SUMS` verification.
   *   Update `CHANGELOG.md` under `## [0.9.0]` to document cross-platform Windows/macOS Web/PiP parity and `.deb` / `.AppImage` / `.pkg.tar.zst` / `.exe` / `.dmg` release packaging.

## Alternatives Considered

### Alternative A: Spawn a New `WebviewWindowBuilder` Window for Windows/macOS PiP Instead of `Webview::reparent`
*   **Pros**: Avoids `Webview::reparent` and `WindowEvent::Resized` forwarding.
*   **Cons**: Creates a separate WebView2/WKWebView instance on every PiP toggle, reloading YouTube from timestamp `0:00` and losing playback state.
*   **Reason for Rejection**: Rejected by author: `tauri::Webview::reparent(&Window)` is already built into `tauri 2.12.3` (`unstable` feature enabled) and `wry 0.57.0` on Windows and macOS, preserving live playback cleanly.

### Alternative B: Package the Ubuntu `ubuntu-22.04` Binary into Arch `.pkg.tar.zst`
*   **Pros**: Avoids building Rust inside an Arch container.
*   **Cons**: Links against Ubuntu `glibc` / `libwebkit2gtk` / `libssl` SONAMEs that frequently mismatch rolling Arch Linux libraries.
*   **Reason for Rejection**: Rejected by author: building natively inside `archlinux:base-devel` guarantees binary ABI compatibility on Arch Linux and validates `packaging/arch/PKGBUILD` in CI.

## Non-Functional Requirements

*   **Security & Privacy**: Zero Tauri IPC exposed to child or PiP webviews on any OS; remote origins cannot invoke `eval_js` (host-initiated only via `ExecuteScript` on Windows); zero secrets in CI workflows (`GITHUB_TOKEN` only); `--remap-path-prefix` strips build machine paths from Linux/Arch binaries.
*   **Compatibility**: `#[cfg(target_os = "linux")]` in `web.rs` remains unchanged in behavior; `#[cfg(not(target_os = "linux"))]` compiles cleanly on both Windows MSVC and macOS Clang/Swift targets.

--------------------------------------------------------------------------------

## Detailed Implementation Plan

### Target Files to Create/Modify

#### 1. `src-tauri/src/ai/web.rs` (Modify — `#[cfg(not(target_os = "linux"))]` & `#[cfg(not(target_os = "linux"))]` builder + `set_pip` call site)
*   **Type / Scope**: Cross-platform Rust WebView host.
*   **Proposed Changes**:
    *   Update `platform::dock_in_pip` signature (both Linux and non-Linux) and `set_pip` call site to pass `(app, state.inner.clone(), ...)`.
    *   Add `non_linux_pip_win: Option<String>`, `pip_seq: u64`, `nav_history`, `nav_index` fields to `WebManagerState`.
    *   Hook `on_page_load` and `on_document_title_changed` in `open_or_focus` non-Linux builder to emit `td-ai-web-state`, `td-ai-web-nav`, and live PiP title sync.
    *   Implement `#[cfg(target_os = "windows")]` `eval_js` (`ExecuteScript` + `ExecuteScriptCompletedHandler`), `clear_webview_data` (`ClearBrowsingDataAll`), and `go_back` / `go_forward` (`GoBack` / `GoForward`), plus macOS tracked history `go_back` / `go_forward`.
    *   Implement `dock_out_pip` and `dock_in_pip` using `tauri::window::WindowBuilder`, `child.reparent(&pip_win)` / `child.reparent(&main_win)`, `WindowEvent::Resized`, and `WindowEvent::CloseRequested`.

#### 2. `src-tauri/tauri.conf.json` (Modify)
*   **Type / Scope**: Tauri bundler configuration.
*   **Proposed Changes**: Set `bundle.targets` to `["nsis", "deb", "appimage", "dmg"]` and add `bundle.linux.deb.depends` + `bundle.linux.appimage.bundleMediaFramework`.

#### 3. `packaging/linux/notesdesk.desktop` & `packaging/arch/PKGBUILD` (Create)
*   **Type / Scope**: Linux desktop entry and Arch Linux package recipe.
*   **Proposed Changes**: Create standard Freedesktop desktop entry and Arch `PKGBUILD` installing `/usr/bin/thought-desk`, `/usr/bin/notesdesk`, desktop file, hicolor icons, `LICENSE`, and `NOTICE.md`.

#### 4. `.github/workflows/release.yml` (Modify)
*   **Type / Scope**: GitHub Actions release pipeline.
*   **Proposed Changes**: Update `linux` apt deps, add `arch` job (`archlinux:base-devel` container running `makepkg`), add portable `NotesDesk-${version}-windows-x86_64.exe` to `windows` job, depend on `arch` in `publish`, and remove `--draft` from `gh release create`.

#### 5. `README.md` & `CHANGELOG.md` (Modify)
*   **Type / Scope**: Release & installation documentation.
*   **Proposed Changes**: Add platform download/install instructions (`.exe` setup & portable, `.deb`, `.AppImage`, Arch `.pkg.tar.zst` / `PKGBUILD`, `.dmg`) and note cross-platform parity & multi-platform bundles in `CHANGELOG.md`.

### Verification Plan

*   **Frontend & i18n**: `npm run check`, `npm run i18n`, `node --test tests/unit/*.mjs`
*   **Linux Rust Tests & Lints**: `cd src-tauri && cargo test && cargo clippy -- -D warnings -A clippy::nonminimal_bool`
*   **Local Packaging Checks**: Verify `.deb` / `.AppImage` bundle generation (`npx tauri build --bundles deb` or `--no-bundle`) and `makepkg` / `PKGBUILD` syntax (`bash -n packaging/arch/PKGBUILD` / `makepkg --printsrcinfo` or container test if available)
*   **CI & Release Gate**: Push to `origin/main` after `[diff-approved]` + security audit, monitor `.github/workflows/check.yml` (`windows-latest`, `macos-latest`, `ubuntu-22.04`) and `.github/workflows/release.yml` on tag `v0.9.0` via `gh run watch`, and verify all 7 release assets (`setup.exe`, portable `.exe`, `.deb`, `.AppImage`, `.pkg.tar.zst`, `.dmg`, `SHA256SUMS`) on the public GitHub Release.

--------------------------------------------------------------------------------

*Drafted with EGM*

