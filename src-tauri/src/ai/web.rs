//! Native child webview host for AI web providers (ChatGPT, Claude, Gemini).
//!
//! Each provider runs in an isolated child webview with its own
//! `WebsiteDataManager` under `<app_local_data_dir>/ai-web/<provider>`, persistent
//! SQLite cookies (`cookies.sqlite`), `CookieAcceptPolicy::Always`, disabled ITP,
//! zero Tauri IPC capabilities, an explicit HTTPS navigation / related-popup policy,
//! and bounded redacted diagnostics.
//!
//! ## Platform strategy
//! - **Linux (WebKitGTK 4.1)**: `tauri::Window::add_child` packs new child
//!   webviews into `window.default_vbox()` (`GtkBox`), stacking vertically and
//!   making `set_bounds` a no-op. Wrapping the main webview in a `gtk::Overlay`
//!   with a pass-through `gtk::Fixed` overlay layer lets child webviews live at
//!   exact logical `(x, y, width, height)` coordinates over the panel slot on
//!   both X11 and Wayland, and hide instantaneously when overlays open.
//! - **Windows / macOS**: uses Tauri's standard `window.add_child` +
//!   `webview.set_bounds` (`WebView2` / `WKWebView`).

pub use super::web_inline::*;
pub use super::web_policy::*;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::{
    AppHandle, Emitter, EventTarget, LogicalPosition, LogicalSize, Manager, Runtime, Webview,
    WebviewUrl, Window,
};
use tauri_plugin_opener::OpenerExt;
use url::Url;

/// Logical pixel rectangle relative to the `main` window client area.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl WebBounds {
    fn sanitized(self) -> (i32, i32, i32, i32) {
        (
            self.x.round().max(0.0) as i32,
            self.y.round().max(0.0) as i32,
            self.width.round().max(1.0) as i32,
            self.height.round().max(1.0) as i32,
        )
    }
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardSnapshot {
    pub text: Option<String>,
    pub html: Option<String>,
    pub image_base64: Option<String>,
    pub image_mime: Option<String>,
    pub native_supported: bool,
}

pub fn decode_clipboard_html(raw: &[u8]) -> Option<String> {
    if raw.is_empty() {
        return None;
    }
    let decoded = if raw.len() >= 2 && raw[0] == 0xff && raw[1] == 0xfe {
        let u16s: Vec<u16> = raw[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else {
        String::from_utf8_lossy(raw).into_owned()
    };
    let clean = decoded.trim_matches('\0').trim().to_string();
    if clean.is_empty() {
        None
    } else {
        Some(clean)
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDiag {
    pub strategy: String,
    pub session_type: String,
    pub active_provider: Option<String>,
    pub loaded_providers: Vec<String>,
    pub visible: bool,
    pub container_ok: bool,
    pub child_allocation: Option<(i32, i32, i32, i32)>,
    pub current_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebStateEvent {
    pub provider: String,
    pub status: String,
    pub url: Option<String>,
    pub error: Option<String>,
    pub recreated: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebOpenedExternalEvent {
    pub provider: String,
    pub host: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebClearedEvent {
    pub provider: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebInlineErrorEvent {
    pub provider: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebExtractResponse {
    pub provider: String,
    pub ok: bool,
    pub error_code: Option<String>,
    pub markdown: String,
    pub images: Vec<InlineImagePayload>,
    pub diagnostics: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebFillComposerResponse {
    pub provider: String,
    pub ok: bool,
    pub error_code: Option<String>,
    pub selector: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebApplyEditEvent {
    pub provider: String,
    pub button_id: Option<String>,
    pub raw: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebNavEvent {
    pub provider: String,
    pub url: String,
    pub title: String,
    pub can_go_back: bool,
    pub can_go_forward: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WebPipState {
    pub active: bool,
    pub provider: Option<String>,
    pub url: Option<String>,
    pub title: Option<String>,
    pub always_on_top: bool,
}

struct ManagedWebview {
    webview_label: String,
    custom_url: Option<String>,
    bounds: WebBounds,
    current_url: Option<String>,
    current_title: Option<String>,
}

#[cfg(any(not(target_os = "linux"), test))]
#[derive(Debug, Clone, Default)]
struct NonLinuxNavState {
    history: Vec<String>,
    index: usize,
    can_go_back: bool,
    can_go_forward: bool,
}

#[cfg(any(not(target_os = "linux"), test))]
impl NonLinuxNavState {
    fn record_finished(&mut self, url: &str) {
        if url.is_empty() || url == "about:blank" {
            return;
        }
        if self.history.get(self.index).map(String::as_str) != Some(url) {
            if !self.history.is_empty() {
                self.history.truncate(self.index + 1);
            }
            self.history.push(url.to_string());
            self.index = self.history.len() - 1;
        }
        self.can_go_back = self.index > 0;
        self.can_go_forward = self.index + 1 < self.history.len();
    }

    #[cfg(any(all(not(target_os = "linux"), not(target_os = "windows")), test))]
    fn step_back(&mut self) -> Option<String> {
        if self.index == 0 || self.history.is_empty() {
            return None;
        }
        self.index -= 1;
        self.can_go_back = self.index > 0;
        self.can_go_forward = self.index + 1 < self.history.len();
        self.history.get(self.index).cloned()
    }

    #[cfg(any(all(not(target_os = "linux"), not(target_os = "windows")), test))]
    fn step_forward(&mut self) -> Option<String> {
        if self.index + 1 >= self.history.len() {
            return None;
        }
        self.index += 1;
        self.can_go_back = self.index > 0;
        self.can_go_forward = self.index + 1 < self.history.len();
        self.history.get(self.index).cloned()
    }
}

pub struct WebManagerState {
    views: HashMap<WebTabKey, ManagedWebview>,
    last_open: HashMap<WebTabKey, (Option<String>, WebBounds)>,
    active: Option<WebTabKey>,
    visible: bool,
    pip_tab: Option<WebTabKey>,
    pip_always_on_top: bool,
    #[cfg(not(target_os = "linux"))]
    non_linux_pip_win: Option<String>,
    #[cfg(not(target_os = "linux"))]
    pip_seq: u64,
    #[cfg(not(target_os = "linux"))]
    non_linux_nav: HashMap<WebTabKey, NonLinuxNavState>,
    extra_domains: Vec<String>,
    inline_config: InlineConfig,
    ping_waiters: HashMap<WebTabKey, tokio::sync::oneshot::Sender<SelectorHealthReport>>,
    extract_waiters: HashMap<String, tokio::sync::oneshot::Sender<WebExtractResponse>>,
    fill_waiters: HashMap<String, tokio::sync::oneshot::Sender<WebFillComposerResponse>>,
    req_seq: u64,
    diagnostics: DiagnosticsLog,
    open_dedup: ExternalOpenDedup,
    crash_counts: HashMap<WebTabKey, u8>,
}

impl Default for WebManagerState {
    fn default() -> Self {
        Self {
            views: HashMap::new(),
            last_open: HashMap::new(),
            active: None,
            visible: false,
            pip_tab: None,
            pip_always_on_top: true,
            #[cfg(not(target_os = "linux"))]
            non_linux_pip_win: None,
            #[cfg(not(target_os = "linux"))]
            pip_seq: 0,
            #[cfg(not(target_os = "linux"))]
            non_linux_nav: HashMap::new(),
            extra_domains: Vec::new(),
            inline_config: InlineConfig::default(),
            ping_waiters: HashMap::new(),
            extract_waiters: HashMap::new(),
            fill_waiters: HashMap::new(),
            req_seq: 0,
            diagnostics: DiagnosticsLog::default(),
            open_dedup: ExternalOpenDedup::default(),
            crash_counts: HashMap::new(),
        }
    }
}

#[derive(Clone, Default)]
pub struct WebPanelState {
    inner: Arc<Mutex<WebManagerState>>,
}

fn emit_to_main<R: Runtime, S: Serialize + Clone>(app: &AppHandle<R>, event: &str, payload: S) {
    let _ = app.emit_to(EventTarget::webview("main"), event, payload);
}

fn build_pip_state(guard: &WebManagerState) -> WebPipState {
    if let Some(ref tab) = guard.pip_tab {
        let entry = guard.views.get(tab);
        let url = entry
            .and_then(|e| e.current_url.clone().or_else(|| e.custom_url.clone()))
            .filter(|u| !u.is_empty() && u != "about:blank");
        let title = entry
            .and_then(|e| e.current_title.clone())
            .filter(|t| !t.trim().is_empty())
            .or_else(|| {
                url.as_deref()
                    .and_then(|u| Url::parse(u).ok())
                    .and_then(|p| p.host_str().map(str::to_string))
            })
            .or_else(|| Some(tab.id().to_string()));
        WebPipState {
            active: true,
            provider: Some(tab.id().to_string()),
            url,
            title,
            always_on_top: guard.pip_always_on_top,
        }
    } else {
        WebPipState {
            active: false,
            provider: None,
            url: None,
            title: None,
            always_on_top: guard.pip_always_on_top,
        }
    }
}

fn emit_pip_state<R: Runtime>(app: &AppHandle<R>, pip: &WebPipState) {
    emit_to_main(app, "td-ai-web-pip-state", pip.clone());
}

fn emit_pip_state_from_shared<R: Runtime>(app: &AppHandle<R>, shared: &Arc<Mutex<WebManagerState>>) {
    if let Ok(guard) = shared.lock() {
        let pip = build_pip_state(&guard);
        drop(guard);
        emit_pip_state(app, &pip);
    }
}

fn emit_state<R: Runtime>(
    app: &AppHandle<R>,
    provider: &WebTabKey,
    status: &str,
    raw_url: Option<&str>,
    error: Option<&str>,
    recreated: bool,
) {
    let url = raw_url.map(|u| redact_url_for_log(u).0);
    let clean_err = error.map(sanitize_diag_detail);
    emit_to_main(
        app,
        "td-ai-web-state",
        WebStateEvent {
            provider: provider.id().to_string(),
            status: status.to_string(),
            url,
            error: clean_err,
            recreated,
        },
    );
}

fn record_diag(shared: &Arc<Mutex<WebManagerState>>, ev: NewDiagEvent<'_>) {
    if let Ok(mut guard) = shared.lock() {
        guard.diagnostics.record(ev);
    }
}

fn extra_domains_snapshot(shared: &Arc<Mutex<WebManagerState>>) -> Vec<String> {
    shared
        .lock()
        .map(|g| g.extra_domains.clone())
        .unwrap_or_default()
}

fn open_external_deduped<R: Runtime>(
    app: &AppHandle<R>,
    shared: &Arc<Mutex<WebManagerState>>,
    provider: &WebTabKey,
    host: &str,
    url: &str,
    frame_type: &str,
) {
    let should_open = shared
        .lock()
        .map(|mut g| g.open_dedup.should_open(url, Instant::now()))
        .unwrap_or(false);
    if !should_open {
        return;
    }
    record_diag(
        shared,
        NewDiagEvent {
            provider,
            kind: "opened_external",
            raw_url: url,
            frame_type,
            user_initiated: true,
            redirect: false,
            detail: &format!("Opened external link in system browser: {host}"),
        },
    );
    if app.opener().open_url(url, None::<&str>).is_ok() {
        emit_to_main(
            app,
            "td-ai-web-opened-external",
            WebOpenedExternalEvent {
                provider: provider.id().to_string(),
                host: host.to_string(),
            },
        );
    }
}

pub fn set_extra_domains(state: &WebPanelState, domains: Vec<String>) -> Result<Vec<String>, String> {
    let sanitized = sanitize_extra_domains(domains);
    let mut guard = state
        .inner
        .lock()
        .map_err(|_| "Web panel mutex poisoned".to_string())?;
    guard.extra_domains = sanitized.clone();
    Ok(sanitized)
}

pub fn diag_events(state: &WebPanelState) -> Result<Vec<WebDiagEvent>, String> {
    let guard = state
        .inner
        .lock()
        .map_err(|_| "Web panel mutex poisoned".to_string())?;
    Ok(guard.diagnostics.snapshot())
}

pub fn clear_diag_events(state: &WebPanelState) -> Result<(), String> {
    let mut guard = state
        .inner
        .lock()
        .map_err(|_| "Web panel mutex poisoned".to_string())?;
    guard.diagnostics.clear();
    Ok(())
}

pub fn set_inline_config(
    app: &AppHandle<tauri::Wry>,
    state: &WebPanelState,
    config: InlineConfig,
) -> Result<(), String> {
    let clean = config.sanitized();
    let cfg_json = clean.update_json()?;
    let labels: Vec<String> = {
        let mut guard = state
            .inner
            .lock()
            .map_err(|_| "Web panel mutex poisoned".to_string())?;
        guard.inline_config = clean;
        guard.views.values().map(|v| v.webview_label.clone()).collect()
    };
    let script = format!(
        "if (typeof globalThis.__tdApplyConfig === 'function') globalThis.__tdApplyConfig({cfg_json});"
    );
    for lbl in labels {
        if let Some(wv) = app.get_webview(&lbl) {
            let _ = platform::eval_in_world(&wv, INLINE_WORLD_NAME, &script);
        }
    }
    Ok(())
}

pub fn mark_button_added(
    app: &AppHandle<tauri::Wry>,
    state: &WebPanelState,
    provider_raw: &str,
    button_id: &str,
) -> Result<bool, String> {
    if !is_valid_button_id(button_id) {
        return Err("Invalid inline button ID".into());
    }
    let tab = WebTabKey::parse(provider_raw)?;
    let label = {
        let guard = state
            .inner
            .lock()
            .map_err(|_| "Web panel mutex poisoned".to_string())?;
        guard.views.get(&tab).map(|e| e.webview_label.clone())
    };
    let Some(lbl) = label else {
        return Ok(false);
    };
    let Some(wv) = app.get_webview(&lbl) else {
        return Ok(false);
    };
    let quoted = serde_json::to_string(button_id).map_err(|e| format!("{e}"))?;
    let script = format!(
        "if (typeof globalThis.__tdMarkAdded === 'function') globalThis.__tdMarkAdded({quoted});"
    );
    platform::eval_in_world(&wv, INLINE_WORLD_NAME, &script)?;
    Ok(true)
}

pub async fn ping_selectors(
    app: &AppHandle<tauri::Wry>,
    state: &WebPanelState,
    provider_raw: &str,
) -> Result<SelectorHealthReport, String> {
    let tab = WebTabKey::parse(provider_raw)?;
    let (label, rx) = {
        let mut guard = state
            .inner
            .lock()
            .map_err(|_| "Web panel mutex poisoned".to_string())?;
        let Some(lbl) = guard.views.get(&tab).map(|e| e.webview_label.clone()) else {
            return Err(format!(
                "Open {} in the AI panel first to run a live selector health check.",
                tab.id()
            ));
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        guard.ping_waiters.insert(tab.clone(), tx);
        (lbl, rx)
    };
    let Some(wv) = app.get_webview(&label) else {
        let mut guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
        guard.ping_waiters.remove(&tab);
        return Err("Web view handle is no longer active".into());
    };
    platform::eval_in_world(
        &wv,
        INLINE_WORLD_NAME,
        "if (typeof globalThis.__tdRunPing === 'function') globalThis.__tdRunPing();",
    )?;
    tokio::time::timeout(std::time::Duration::from_secs(3), rx)
        .await
        .map_err(|_| "Timed out waiting for selector health report (wait until the page loads)".to_string())?
        .map_err(|_| "Selector health channel closed".to_string())
}

struct ResolveInlineJob {
    provider: WebTabKey,
    webview_label: String,
    kind: String,
    button_id: Option<String>,
    markdown: String,
    language: Option<String>,
    code: Option<String>,
    images: Vec<InlineImagePayload>,
}

async fn resolve_image_list(
    app: &AppHandle<tauri::Wry>,
    shared: &Arc<Mutex<WebManagerState>>,
    provider: &WebTabKey,
    webview_label: &str,
    mut updated_md: String,
    mut images: Vec<InlineImagePayload>,
    keep_unresolved_remote: bool,
) -> (String, Vec<InlineImagePayload>, bool) {
    use base64::engine::general_purpose::STANDARD as B64;
    use base64::Engine;

    let ai_state = app.state::<super::providers::AiChatState>();
    let mut resolved_images = Vec::with_capacity(images.len());
    let mut any_failed = false;

    for mut im in images.drain(..) {
        if im.data_url.is_none() {
            // Step 2: SSRF-safe Rust download for remote HTTP(S) images.
            if im.src.starts_with("https://") || im.src.starts_with("http://") {
                if let Ok((bytes, mime, _ext, _path)) =
                    super::images::fetch_image_bytes_in_memory(&ai_state, &im.src).await
                {
                    let data_url = format!("data:{mime};base64,{}", B64.encode(&bytes));
                    im.mime = Some(mime.to_string());
                    im.data_url = Some(data_url.clone());
                    if !updated_md.is_empty() {
                        updated_md = updated_md.replace(&im.src, &data_url);
                    }
                    im.src = data_url;
                    resolved_images.push(im);
                    continue;
                }
            }
            // Step 3: Cropped PNG snapshot of visible element rectangle inside child webview.
            if let Some(rect) = &im.rect {
                if let Some(data_url) = platform::capture_rect_png(app, webview_label, rect).await {
                    im.mime = Some("image/png".to_string());
                    im.data_url = Some(data_url.clone());
                    if !updated_md.is_empty() {
                        updated_md = updated_md.replace(&im.src, &data_url);
                    }
                    im.src = data_url;
                    resolved_images.push(im);
                    continue;
                }
            }
            any_failed = true;
            record_diag(
                shared,
                NewDiagEvent {
                    provider,
                    kind: "inline_image_failed",
                    raw_url: &im.src,
                    frame_type: "inline",
                    user_initiated: true,
                    redirect: false,
                    detail: "Failed client fetch, Rust fetch, and snapshot crop",
                },
            );
            if keep_unresolved_remote {
                resolved_images.push(im);
            }
        } else if let Some(du) = im.data_url.clone() {
            if !updated_md.is_empty() && !im.src.starts_with("data:") {
                updated_md = updated_md.replace(&im.src, &du);
            }
            im.src = du;
            resolved_images.push(im);
        }
    }

    (updated_md, resolved_images, any_failed)
}

async fn resolve_inline_images_and_emit(
    app: AppHandle<tauri::Wry>,
    shared: Arc<Mutex<WebManagerState>>,
    job: ResolveInlineJob,
) {
    let ResolveInlineJob {
        provider,
        webview_label,
        kind,
        button_id,
        markdown,
        language,
        code,
        images,
    } = job;

    let (updated_md, resolved_images, any_failed) = resolve_image_list(
        &app,
        &shared,
        &provider,
        &webview_label,
        markdown,
        images,
        kind != "add_image",
    )
    .await;

    if kind == "add_image" && (any_failed || resolved_images.is_empty()) {
        emit_to_main(
            &app,
            "td-ai-web-inline-error",
            WebInlineErrorEvent {
                provider: provider.id().to_string(),
                message: "Couldn't read this image. Right-click -> Copy image, then press Add image in the header.".into(),
            },
        );
        return;
    }

    emit_to_main(
        &app,
        "td-ai-web-inline-insert",
        InlineInsertEvent {
            provider: provider.id().to_string(),
            kind,
            button_id,
            markdown: updated_md,
            language,
            code,
            images: resolved_images,
        },
    );
}

fn tab_data_dir<R: Runtime>(app: &AppHandle<R>, tab: &WebTabKey) -> Result<PathBuf, String> {
    let base = app
        .path()
        .app_local_data_dir()
        .map_err(|e| format!("Failed to resolve local data dir: {e}"))?;
    let dir = base.join("ai-web").join(tab.data_dir_name());
    std::fs::create_dir_all(&dir).map_err(|e| format!("Failed to create web session folder: {e}"))?;
    Ok(dir)
}

fn label_for(tab: &WebTabKey) -> String {
    format!("ai-web-{}", tab.id())
}

// ---------------------------------------------------------------------------
// Linux (GTK3 + WebKitGTK 4.1) child webview container layer
// ---------------------------------------------------------------------------

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use gtk::prelude::*;
    use javascriptcore::ValueExt;
    use std::cell::RefCell;
    use std::collections::HashMap as StdHashMap;
    use std::rc::Rc;
    use tauri::Wry;
    use webkit2gtk::gio::Cancellable;
    use webkit2gtk::{
        CookieAcceptPolicy, CookieManagerExt, CookiePersistentStorage, LoadEvent,
        NavigationPolicyDecision, NavigationPolicyDecisionExt, NetworkError, PolicyDecisionExt,
        PolicyDecisionType, PolicyError, ResponsePolicyDecision, ResponsePolicyDecisionExt,
        SettingsExt, SnapshotOptions, SnapshotRegion, URIRequestExt, UserContentInjectedFrames,
        UserContentManagerExt, UserScript, UserScriptInjectionTime, UserStyleLevel,
        UserStyleSheet, WebContextExt, WebProcessTerminationReason, WebViewExt,
        WebsiteDataManagerExt, WebsiteDataManagerExtManual, WebsiteDataTypes,
    };

    struct LinuxPipWindow {
        window: gtk::Window,
        container: gtk::Box,
        header: gtk::HeaderBar,
        tab_key: WebTabKey,
        label: String,
    }

    struct LinuxHost {
        fixed: gtk::Fixed,
        slots: StdHashMap<String, gtk::Box>,
        pip: Option<LinuxPipWindow>,
    }

    thread_local! {
        static HOST: RefCell<Option<LinuxHost>> = const { RefCell::new(None) };
    }

    /// Wrap the `main` WebView in a `gtk::Overlay` + pass-through `gtk::Fixed`
    /// before the window is mapped so child webviews can live at exact `(x, y, w, h)`
    /// coordinates above the main webview without splitting the main `GtkBox`.
    pub fn init_host<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        let Some(main_win) = app.get_window("main") else {
            return Err("Main window not found".into());
        };
        let win_clone = main_win.clone();
        main_win
            .run_on_main_thread(move || {
                HOST.with(|cell| {
                    if cell.borrow().is_some() {
                        return;
                    }
                    let Ok(vbox) = win_clone.default_vbox() else {
                        return;
                    };
                    let children = vbox.children();
                    let Some(main_wv) = children.into_iter().next() else {
                        return;
                    };
                    vbox.remove(&main_wv);
                    let overlay = gtk::Overlay::new();
                    overlay.add(&main_wv);
                    let fixed = gtk::Fixed::new();
                    fixed.set_no_show_all(true);
                    fixed.set_can_focus(false);
                    overlay.add_overlay(&fixed);
                    overlay.set_overlay_pass_through(&fixed, true);
                    vbox.pack_start(&overlay, true, true, 0);
                    main_wv.show();
                    overlay.show();
                    fixed.hide();
                    *cell.borrow_mut() = Some(LinuxHost {
                        fixed,
                        slots: StdHashMap::new(),
                        pip: None,
                    });
                });
            })
            .map_err(|e| format!("Failed to initialize Linux overlay host: {e}"))
    }

    pub async fn attach_child(
        main_win: &Window<Wry>,
        child: &Webview<Wry>,
        bounds: WebBounds,
        visible: bool,
    ) -> Result<(), String> {
        let label = child.label().to_string();
        let (x, y, w, h) = bounds.sanitized();
        let win_clone = main_win.clone();
        let (tx, rx) = tokio::sync::oneshot::channel::<Result<(), String>>();
        child
            .with_webview(move |pv| {
                let res = HOST.with(|cell| -> Result<(), String> {
                    if cell.borrow().is_none() {
                        let Ok(vbox) = win_clone.default_vbox() else {
                            return Err("default_vbox unavailable".into());
                        };
                        let fixed = gtk::Fixed::new();
                        fixed.set_no_show_all(true);
                        vbox.pack_start(&fixed, true, true, 0);
                        fixed.show();
                        *cell.borrow_mut() = Some(LinuxHost {
                            fixed,
                            slots: StdHashMap::new(),
                            pip: None,
                        });
                    }
                    let mut borrow = cell.borrow_mut();
                    let host = borrow.as_mut().ok_or("LinuxHost missing")?;
                    let wv = pv.inner();
                    let widget: gtk::Widget = wv.upcast();
                    if let Some(parent) = widget.parent().and_then(|p| p.downcast::<gtk::Container>().ok()) {
                        parent.remove(&widget);
                    }
                    let slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
                    slot.set_no_show_all(true);
                    slot.set_size_request(w, h);
                    slot.pack_start(&widget, true, true, 0);
                    host.fixed.put(&slot, x, y);
                    host.fixed.queue_resize();
                    if visible {
                        host.fixed.show();
                        slot.show();
                        widget.show();
                    } else {
                        slot.hide();
                        widget.hide();
                    }
                    host.slots.insert(label, slot);
                    Ok(())
                });
                let _ = tx.send(res);
            })
            .map_err(|e| format!("Failed to attach Linux child webview: {e}"))?;
        rx.await.map_err(|_| "Attach channel closed".to_string())?
    }

    pub fn set_bounds(child: &Webview<Wry>, bounds: WebBounds) -> Result<(), String> {
        let label = child.label().to_string();
        let (x, y, w, h) = bounds.sanitized();
        child
            .run_on_main_thread(move || {
                HOST.with(|cell| {
                    let borrow = cell.borrow();
                    let Some(host) = borrow.as_ref() else {
                        return;
                    };
                    let Some(slot) = host.slots.get(&label) else {
                        return;
                    };
                    slot.set_size_request(w, h);
                    host.fixed.move_(slot, x, y);
                    slot.size_allocate(&gtk::Allocation::new(x, y, w, h));
                    slot.queue_resize();
                });
            })
            .map_err(|e| format!("set_bounds failed: {e}"))
    }

    pub fn set_visible(child: &Webview<Wry>, visible: bool, bounds: Option<WebBounds>) -> Result<(), String> {
        let label = child.label().to_string();
        child
            .run_on_main_thread(move || {
                HOST.with(|cell| {
                    let borrow = cell.borrow();
                    let Some(host) = borrow.as_ref() else {
                        return;
                    };
                    let Some(slot) = host.slots.get(&label) else {
                        return;
                    };
                    if visible {
                        host.fixed.show();
                        slot.show();
                        for c in slot.children() {
                            c.show();
                        }
                        if let Some(b) = bounds {
                            let (x, y, w, h) = b.sanitized();
                            slot.set_size_request(w, h);
                            host.fixed.move_(slot, x, y);
                            slot.size_allocate(&gtk::Allocation::new(x, y, w, h));
                        }
                    } else {
                        slot.hide();
                        let any_visible = host.slots.values().any(|s| s.is_visible());
                        if !any_visible {
                            host.fixed.hide();
                        }
                    }
                });
            })
            .map_err(|e| format!("set_visible failed: {e}"))
    }

    pub async fn detach_and_close(child: Webview<Wry>) -> Result<(), String> {
        let label = child.label().to_string();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let _ = child.run_on_main_thread(move || {
            let pip_to_destroy: Option<gtk::Window> = HOST.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let host = borrow.as_mut()?;
                let pip_win = if host.pip.as_ref().is_some_and(|p| p.label == label) {
                    host.pip.take().map(|pip| {
                        for c in pip.container.children() {
                            pip.container.remove(&c);
                        }
                        pip.window
                    })
                } else {
                    None
                };
                if let Some(slot) = host.slots.remove(&label) {
                    for c in slot.children() {
                        slot.remove(&c);
                    }
                    host.fixed.remove(&slot);
                }
                let any_visible = host.slots.values().any(|s| s.is_visible());
                if !any_visible {
                    host.fixed.hide();
                }
                pip_win
            });
            if let Some(win) = pip_to_destroy {
                unsafe {
                    win.destroy();
                }
            }
            let _ = tx.send(());
        });
        let _ = rx.await;
        child.close().map_err(|e| format!("Failed to close webview: {e}"))
    }

    pub fn dock_out_pip(
        app: &AppHandle<Wry>,
        shared: Arc<Mutex<WebManagerState>>,
        child: &Webview<Wry>,
        tab: &WebTabKey,
        pip_title: &str,
        always_on_top: bool,
    ) -> impl std::future::Future<Output = Result<(), String>> + Send {
        let label = child.label().to_string();
        let app_c = app.clone();
        let tab_c = tab.clone();
        let title_c = pip_title.to_string();
        let (tx, rx) = tokio::sync::oneshot::channel::<Result<(), String>>();
        let sched = child
            .run_on_main_thread(move || {
                let mut show_pair: Option<(gtk::Window, gtk::Widget)> = None;
                let res = HOST.with(|cell| -> Result<(), String> {
                    let mut borrow = cell.borrow_mut();
                    let host = borrow.as_mut().ok_or("LinuxHost missing")?;
                    if let Some(ref existing) = host.pip {
                        if existing.tab_key == tab_c {
                            existing.window.set_keep_above(always_on_top);
                            show_pair = Some((
                                existing.window.clone(),
                                existing.container.clone().upcast::<gtk::Widget>(),
                            ));
                            return Ok(());
                        }
                        return Err("Another PiP window is already open".into());
                    }
                    let slot = host.slots.get(&label).ok_or("Slot missing")?;
                    let wv_widget = slot
                        .children()
                        .into_iter()
                        .next()
                        .ok_or("WebView widget missing from slot")?;
                    slot.remove(&wv_widget);
                    slot.hide();
                    let any_visible = host.slots.values().any(|s| s.is_visible());
                    if !any_visible {
                        host.fixed.hide();
                    }
                    wv_widget.set_size_request(-1, -1);

                    let pip_win = gtk::Window::new(gtk::WindowType::Toplevel);
                    pip_win.set_default_size(480, 290);
                    pip_win.set_size_request(280, 180);
                    pip_win.set_resizable(true);
                    pip_win.set_keep_above(always_on_top);
                    pip_win.set_skip_taskbar_hint(false);
                    pip_win.set_title(&title_c);

                    let header = gtk::HeaderBar::new();
                    header.set_show_close_button(true);
                    header.set_decoration_layout(Some(":close"));
                    header.set_title(Some(&title_c));

                    let pin_btn = gtk::ToggleButton::with_label("Pin");
                    pin_btn.set_active(always_on_top);
                    pin_btn.set_tooltip_text(Some("Always on top"));
                    {
                        let win_pin = pip_win.clone();
                        let app_pin = app_c.clone();
                        let shared_pin = shared.clone();
                        pin_btn.connect_toggled(move |btn| {
                            let on_top = btn.is_active();
                            win_pin.set_keep_above(on_top);
                            if let Ok(mut g) = shared_pin.lock() {
                                g.pip_always_on_top = on_top;
                            }
                            emit_pip_state_from_shared(&app_pin, &shared_pin);
                        });
                    }
                    header.pack_start(&pin_btn);

                    let ret_btn = gtk::Button::with_label("Return");
                    ret_btn.set_tooltip_text(Some("Return to panel"));
                    {
                        let app_ret = app_c.clone();
                        let tab_id = tab_c.id().to_string();
                        ret_btn.connect_clicked(move |_| {
                            let app_inner = app_ret.clone();
                            let id = tab_id.clone();
                            tauri::async_runtime::spawn(async move {
                                let state = app_inner.state::<WebPanelState>();
                                let _ = set_pip(&app_inner, &state, &id, false).await;
                            });
                        });
                    }
                    header.pack_end(&ret_btn);
                    pip_win.set_titlebar(Some(&header));

                    let pip_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
                    pip_box.pack_start(&wv_widget, true, true, 0);
                    pip_win.add(&pip_box);

                    {
                        let app_del = app_c.clone();
                        let tab_id = tab_c.id().to_string();
                        pip_win.connect_delete_event(move |_, _| {
                            let app_inner = app_del.clone();
                            let id = tab_id.clone();
                            tauri::async_runtime::spawn(async move {
                                let state = app_inner.state::<WebPanelState>();
                                let _ = set_pip(&app_inner, &state, &id, false).await;
                            });
                            gtk::glib::Propagation::Stop
                        });
                    }

                    host.pip = Some(LinuxPipWindow {
                        window: pip_win.clone(),
                        container: pip_box,
                        header,
                        tab_key: tab_c,
                        label,
                    });
                    show_pair = Some((pip_win, wv_widget));
                    Ok(())
                });
                if let Some((pip_win, wv_widget)) = show_pair {
                    pip_win.show_all();
                    wv_widget.show();
                    pip_win.present();
                }
                let _ = tx.send(res);
            })
            .map_err(|e| format!("dock_out_pip failed: {e}"));
        async move {
            sched?;
            rx.await.map_err(|_| "dock_out_pip channel closed".to_string())?
        }
    }

    pub fn dock_in_pip(
        _app: &AppHandle<Wry>,
        _shared: Arc<Mutex<WebManagerState>>,
        child: &Webview<Wry>,
        tab: &WebTabKey,
        should_show: bool,
        bounds: Option<WebBounds>,
    ) -> impl std::future::Future<Output = Result<(), String>> + Send {
        let label = child.label().to_string();
        let tab_c = tab.clone();
        let (tx, rx) = tokio::sync::oneshot::channel::<Result<(), String>>();
        let sched = child
            .run_on_main_thread(move || {
                let mut destroy_win: Option<gtk::Window> = None;
                let res = HOST.with(|cell| -> Result<(), String> {
                    let mut borrow = cell.borrow_mut();
                    let Some(host) = borrow.as_mut() else {
                        return Ok(());
                    };
                    let Some(pip_entry) = host.pip.take() else {
                        return Ok(());
                    };
                    if pip_entry.tab_key != tab_c {
                        host.pip = Some(pip_entry);
                        return Ok(());
                    }
                    let wv_widget = pip_entry.container.children().into_iter().next();
                    if let Some(ref w) = wv_widget {
                        pip_entry.container.remove(w);
                        w.set_size_request(-1, -1);
                        if let Some(slot) = host.slots.get(&label) {
                            slot.pack_start(w, true, true, 0);
                            if should_show {
                                if let Some(b) = bounds {
                                    let (x, y, w_px, h_px) = b.sanitized();
                                    slot.set_size_request(w_px, h_px);
                                    host.fixed.move_(slot, x, y);
                                    slot.size_allocate(&gtk::Allocation::new(x, y, w_px, h_px));
                                    slot.queue_resize();
                                }
                                host.fixed.show();
                                slot.show();
                                w.show();
                            } else {
                                slot.hide();
                                w.hide();
                                let any_visible = host.slots.values().any(|s| s.is_visible());
                                if !any_visible {
                                    host.fixed.hide();
                                }
                            }
                        }
                    }
                    destroy_win = Some(pip_entry.window);
                    Ok(())
                });
                if let Some(win) = destroy_win {
                    unsafe {
                        win.destroy();
                    }
                }
                let _ = tx.send(res);
            })
            .map_err(|e| format!("dock_in_pip failed: {e}"));
        async move {
            sched?;
            rx.await.map_err(|_| "dock_in_pip channel closed".to_string())?
        }
    }

    fn update_pip_title_on_main(title: &str) {
        let t = title.to_string();
        HOST.with(|cell| {
            if let Some(host) = cell.borrow().as_ref() {
                if let Some(ref pip) = host.pip {
                    pip.header.set_title(Some(&t));
                    pip.window.set_title(&t);
                }
            }
        });
    }

    fn emit_nav_from_gtk(
        app: &AppHandle<Wry>,
        shared: &Arc<Mutex<WebManagerState>>,
        tab: &WebTabKey,
        wv: &webkit2gtk::WebView,
    ) {
        let url = wv.uri().map(|u| u.to_string()).unwrap_or_default();
        if url.is_empty() || url == "about:blank" {
            return;
        }
        let title = wv
            .title()
            .map(|t| t.to_string())
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| {
                Url::parse(&url)
                    .ok()
                    .and_then(|u| u.host_str().map(str::to_string))
                    .unwrap_or_else(|| url.clone())
            });
        let can_go_back = wv.can_go_back();
        let can_go_forward = wv.can_go_forward();
        let mut pip_updated = false;
        if let Ok(mut guard) = shared.lock() {
            if let Some(entry) = guard.views.get_mut(tab) {
                entry.current_url = Some(url.clone());
                entry.current_title = Some(title.clone());
            }
            if guard.pip_tab.as_ref() == Some(tab) {
                pip_updated = true;
            }
        }
        if pip_updated {
            update_pip_title_on_main(&title);
            emit_pip_state_from_shared(app, shared);
        }
        emit_to_main(
            app,
            "td-ai-web-nav",
            WebNavEvent {
                provider: tab.id().to_string(),
                url,
                title,
                can_go_back,
                can_go_forward,
            },
        );
    }

    pub fn navigate(child: &Webview<Wry>, url: &str) -> Result<(), String> {
        let target = url.to_string();
        child
            .with_webview(move |pv| {
                pv.inner().load_uri(&target);
            })
            .map_err(|e| format!("Navigate failed: {e}"))
    }

    pub async fn go_back(child: &Webview<Wry>) -> Result<bool, String> {
        let (tx, rx) = tokio::sync::oneshot::channel::<bool>();
        let (mut tx, rx) = (Some(tx), rx);
        child
            .with_webview(move |pv| {
                let wv = pv.inner();
                let moved = if wv.can_go_back() {
                    wv.go_back();
                    true
                } else {
                    false
                };
                if let Some(tx) = tx.take() {
                    let _ = tx.send(moved);
                }
            })
            .map_err(|e| format!("go_back failed: {e}"))?;
        rx.await.map_err(|_| "go_back channel closed".to_string())
    }

    pub async fn go_forward(child: &Webview<Wry>) -> Result<bool, String> {
        let (tx, rx) = tokio::sync::oneshot::channel::<bool>();
        let (mut tx, rx) = (Some(tx), rx);
        child
            .with_webview(move |pv| {
                let wv = pv.inner();
                let moved = if wv.can_go_forward() {
                    wv.go_forward();
                    true
                } else {
                    false
                };
                if let Some(tx) = tx.take() {
                    let _ = tx.send(moved);
                }
            })
            .map_err(|e| format!("go_forward failed: {e}"))?;
        rx.await.map_err(|_| "go_forward channel closed".to_string())
    }

    pub async fn eval_js(child: &Webview<Wry>, script: String) -> Result<String, String> {
        let (tx, rx) = tokio::sync::oneshot::channel::<Result<String, String>>();
        let (mut tx, rx) = (Some(tx), rx);
        child
            .with_webview(move |pv| {
                let wv = pv.inner();
                wv.evaluate_javascript(&script, None, None, Cancellable::NONE, move |res| {
                    let mapped = match res {
                        Ok(val) => Ok(val.to_str().to_string()),
                        Err(e) => Err(format!("JavaScript evaluation failed: {e}")),
                    };
                    if let Some(tx) = tx.take() {
                        let _ = tx.send(mapped);
                    }
                });
            })
            .map_err(|e| format!("with_webview failed: {e}"))?;
        tokio::time::timeout(std::time::Duration::from_secs(3), rx)
            .await
            .map_err(|_| "Timed out reading from web page".to_string())?
            .map_err(|_| "Evaluation channel closed".to_string())?
    }

    pub fn reload(child: &Webview<Wry>) -> Result<(), String> {
        child
            .with_webview(|pv| {
                pv.inner().reload();
            })
            .map_err(|e| format!("Reload failed: {e}"))
    }

    pub fn emit_existing_status(
        app: &AppHandle<Wry>,
        shared: &Arc<Mutex<WebManagerState>>,
        child: &Webview<Wry>,
        provider: &WebTabKey,
    ) {
        let app = app.clone();
        let shared = shared.clone();
        let provider = provider.clone();
        let _ = child.with_webview(move |pv| {
            let wv = pv.inner();
            let cur = wv.uri().map(|u| u.to_string());
            let status = if wv.is_loading() || cur.as_deref().unwrap_or("about:blank") == "about:blank" {
                "loading"
            } else {
                "ready"
            };
            emit_state(&app, &provider, status, cur.as_deref(), None, false);
            emit_nav_from_gtk(&app, &shared, &provider, &wv);
        });
    }

    pub async fn clear_webview_data(child: &Webview<Wry>) {
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let tx = Arc::new(Mutex::new(Some(tx)));
        let tx_done = tx.clone();
        let scheduled = child.with_webview(move |pv| {
            let wv = pv.inner();
            if let Some(ctx) = wv.context() {
                ctx.clear_cache();
            }
            if let Some(dm) = wv
                .website_data_manager()
                .or_else(|| wv.context().and_then(|c| c.website_data_manager()))
            {
                dm.clear(
                    WebsiteDataTypes::ALL,
                    webkit2gtk::glib::TimeSpan::from_seconds(0),
                    Cancellable::NONE,
                    move |_| {
                        if let Ok(mut g) = tx_done.lock() {
                            if let Some(sender) = g.take() {
                                let _ = sender.send(());
                            }
                        }
                    },
                );
            } else if let Ok(mut g) = tx_done.lock() {
                if let Some(sender) = g.take() {
                    let _ = sender.send(());
                }
            }
        });
        if scheduled.is_ok() {
            let _ = tokio::time::timeout(std::time::Duration::from_millis(800), rx).await;
        }
    }

    struct NavTrack {
        main_chain_allowed: bool,
        has_committed_once: bool,
        chain_allowed_urls: StdHashMap<String, bool>,
        popup_windows: StdHashMap<usize, gtk::Window>,
    }

    impl Default for NavTrack {
        fn default() -> Self {
            Self {
                main_chain_allowed: true,
                has_committed_once: false,
                chain_allowed_urls: StdHashMap::new(),
                popup_windows: StdHashMap::new(),
            }
        }
    }

    fn strip_fragment(raw: &str) -> String {
        raw.split('#').next().unwrap_or(raw).to_string()
    }

    fn urls_same_base(a: Option<&str>, b: &str) -> bool {
        let Some(left) = a else {
            return false;
        };
        let norm = |s: &str| strip_fragment(s).trim_end_matches('/').to_string();
        norm(left) == norm(b)
    }

    fn popup_title_for_url(url: Option<&Url>) -> String {
        url.and_then(|u| u.host_str())
            .map(str::to_string)
            .unwrap_or_else(|| "Sign in".to_string())
    }

    fn display_popup_url(url: &Url) -> String {
        let mut clean = url.clone();
        let _ = clean.set_username("");
        let _ = clean.set_password(None);
        clean.to_string()
    }

    fn apply_webview_settings(wv: &webkit2gtk::WebView) {
        if let Some(settings) = WebViewExt::settings(wv) {
            settings.set_enable_javascript(true);
            settings.set_enable_html5_local_storage(true);
            settings.set_enable_html5_database(true);
            settings.set_allow_universal_access_from_file_urls(false);
            settings.set_allow_file_access_from_file_urls(false);
            settings.set_enable_webgl(true);
            settings.set_enable_webaudio(true);
            settings.set_enable_mediasource(true);
            settings.set_enable_media(true);
            settings.set_enable_media_capabilities(true);
            settings.set_enable_fullscreen(true);
            settings.set_media_playback_allows_inline(true);
            settings.set_media_playback_requires_user_gesture(false);
            settings.set_enable_page_cache(true);
            settings.set_javascript_can_open_windows_automatically(true);
            settings.set_enable_developer_extras(cfg!(debug_assertions));
        }
        if let Some(ucm) = wv.user_content_manager() {
            ucm.remove_all_scripts();
            ucm.unregister_script_message_handler("ipc");
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn wire_webview_signals(
        wv: &webkit2gtk::WebView,
        is_popup: bool,
        app: AppHandle<Wry>,
        shared: Arc<Mutex<WebManagerState>>,
        provider: WebTabKey,
        custom_host: Option<String>,
        popup_ui: Option<(gtk::Window, gtk::Entry)>,
    ) {
        let track = Rc::new(RefCell::new(NavTrack::default()));

        // decide-policy: enforces navigation allowlist on main frame + responses,
        // allows subframes & redirects, deduplicates user-clicked external opens.
        {
            let app = app.clone();
            let shared = shared.clone();
            let custom_host = custom_host.clone();
            let track = track.clone();
            let provider = provider.clone();
            wv.connect_decide_policy(move |view, decision, policy_type| {
                match policy_type {
                    PolicyDecisionType::NewWindowAction => {
                        let Some(npd) = decision.downcast_ref::<NavigationPolicyDecision>() else {
                            return false;
                        };
                        let Some(action) = npd.navigation_action() else {
                            return false;
                        };
                        let uri_str = action
                            .request()
                            .and_then(|r| r.uri())
                            .map(|u| u.to_string())
                            .unwrap_or_default();
                        let parsed = Url::parse(&uri_str).ok();
                        let is_gesture = action.is_user_gesture();
                        let extra = extra_domains_snapshot(&shared);
                        match decide_popup_policy(
                            &provider,
                            custom_host.as_deref(),
                            &extra,
                            parsed.as_ref(),
                            is_gesture,
                        ) {
                            PopupDecision::AllowRelated => {
                                decision.use_();
                                true
                            }
                            PopupDecision::OpenExternal { host, url } => {
                                decision.ignore();
                                open_external_deduped(&app, &shared, &provider, &host, &url, "popup");
                                true
                            }
                            PopupDecision::Block { reason } => {
                                decision.ignore();
                                record_diag(
                                    &shared,
                                    NewDiagEvent {
                                        provider: &provider,
                                        kind: "popup_blocked",
                                        raw_url: &uri_str,
                                        frame_type: "popup",
                                        user_initiated: is_gesture,
                                        redirect: false,
                                        detail: reason,
                                    },
                                );
                                true
                            }
                        }
                    }
                    PolicyDecisionType::NavigationAction => {
                        let Some(npd) = decision.downcast_ref::<NavigationPolicyDecision>() else {
                            return false;
                        };
                        let Some(mut action) = npd.navigation_action() else {
                            return false;
                        };
                        let uri_str = action
                            .request()
                            .and_then(|r| r.uri())
                            .map(|u| u.to_string())
                            .unwrap_or_default();
                        let is_redirect = action.is_redirect();
                        let is_gesture = action.is_user_gesture();

                        let Ok(parsed) = Url::parse(&uri_str) else {
                            decision.ignore();
                            record_diag(
                                &shared,
                                NewDiagEvent {
                                    provider: &provider,
                                    kind: "blocked_nav",
                                    raw_url: &uri_str,
                                    frame_type: if is_popup { "popup" } else { "unknown" },
                                    user_initiated: is_gesture,
                                    redirect: is_redirect,
                                    detail: "invalid_url",
                                },
                            );
                            return true;
                        };

                        let current_uri = view.uri().map(|u| u.to_string());
                        let is_main_definite =
                            current_uri.as_deref() == Some(uri_str.as_str());
                        let frame_label = if is_popup {
                            "popup"
                        } else if is_main_definite {
                            "main"
                        } else {
                            "unknown"
                        };

                        let scheme = parsed.scheme();
                        let extra = extra_domains_snapshot(&shared);

                        if is_popup
                            && uri_str == "about:blank"
                            && matches!(current_uri.as_deref(), None | Some("about:blank"))
                        {
                            decision.use_();
                            return true;
                        }

                        if uri_str == "about:blank"
                            || uri_str == "about:srcdoc"
                            || matches!(scheme, "blob" | "data")
                        {
                            if is_main_definite {
                                let d = decide_navigation_policy(
                                    &provider,
                                    custom_host.as_deref(),
                                    &extra,
                                    &NavPolicyInput {
                                        url: &parsed,
                                        is_main_frame: true,
                                        is_redirect,
                                        is_user_gesture: is_gesture,
                                        redirect_chain_started_allowed: true,
                                        is_popup,
                                    },
                                );
                                if let NavDecision::Block { reason } = d {
                                    decision.ignore();
                                    record_diag(
                                        &shared,
                                        NewDiagEvent {
                                            provider: &provider,
                                            kind: "blocked_nav",
                                            raw_url: &uri_str,
                                            frame_type: frame_label,
                                            user_initiated: is_gesture,
                                            redirect: is_redirect,
                                            detail: reason,
                                        },
                                    );
                                    return true;
                                }
                            }
                            // Sub-frames (`about:`, `blob:`, `data:`) allowed; top-level `data:`/`blob:`
                            // is checked again in `PolicyDecisionType::Response` before commit.
                            decision.use_();
                            return true;
                        }

                        if provider.is_browser() {
                            if is_browser_allowed_url(&parsed) {
                                let key = strip_fragment(&uri_str);
                                let mut st = track.borrow_mut();
                                st.chain_allowed_urls.insert(key, true);
                                if !is_redirect || is_main_definite {
                                    st.main_chain_allowed = true;
                                }
                                decision.use_();
                                return true;
                            }
                            decision.ignore();
                            record_diag(
                                &shared,
                                NewDiagEvent {
                                    provider: &provider,
                                    kind: "blocked_nav",
                                    raw_url: &uri_str,
                                    frame_type: frame_label,
                                    user_initiated: is_gesture,
                                    redirect: is_redirect,
                                    detail: "disallowed_scheme",
                                },
                            );
                            return true;
                        }

                        if scheme != "https" {
                            decision.ignore();
                            record_diag(
                                &shared,
                                NewDiagEvent {
                                    provider: &provider,
                                    kind: "blocked_nav",
                                    raw_url: &uri_str,
                                    frame_type: frame_label,
                                    user_initiated: is_gesture,
                                    redirect: is_redirect,
                                    detail: "disallowed_scheme",
                                },
                            );
                            return true;
                        }

                        let key = strip_fragment(&uri_str);
                        let host = parsed.host_str().unwrap_or_default();
                        let fixed_provider = provider.as_provider().expect("non-browser tab must be provider");
                        if is_allowed_host(fixed_provider, custom_host.as_deref(), &extra, host) {
                            let mut st = track.borrow_mut();
                            st.chain_allowed_urls.insert(key, true);
                            if !is_redirect || is_main_definite {
                                st.main_chain_allowed = true;
                            }
                            decision.use_();
                            return true;
                        }

                        if is_redirect {
                            let chain_ok = {
                                let st = track.borrow();
                                current_uri
                                    .as_deref()
                                    .and_then(|u| st.chain_allowed_urls.get(&strip_fragment(u)).copied())
                                    .unwrap_or(st.main_chain_allowed)
                            };
                            let d = decide_navigation_policy(
                                &provider,
                                custom_host.as_deref(),
                                &extra,
                                &NavPolicyInput {
                                    url: &parsed,
                                    is_main_frame: true,
                                    is_redirect: true,
                                    is_user_gesture: is_gesture,
                                    redirect_chain_started_allowed: chain_ok,
                                    is_popup,
                                },
                            );
                            return match d {
                                NavDecision::Allow => {
                                    track.borrow_mut().chain_allowed_urls.insert(key, chain_ok);
                                    decision.use_();
                                    true
                                }
                                NavDecision::Block { reason } => {
                                    decision.ignore();
                                    record_diag(
                                        &shared,
                                        NewDiagEvent {
                                            provider: &provider,
                                            kind: "blocked_nav",
                                            raw_url: &uri_str,
                                            frame_type: frame_label,
                                            user_initiated: is_gesture,
                                            redirect: true,
                                            detail: reason,
                                        },
                                    );
                                    true
                                }
                                NavDecision::OpenExternal { .. } => {
                                    decision.ignore();
                                    true
                                }
                            };
                        }

                        if is_gesture {
                            decision.ignore();
                            open_external_deduped(&app, &shared, &provider, host, &uri_str, frame_label);
                            return true;
                        }

                        if is_main_definite {
                            decision.ignore();
                            record_diag(
                                &shared,
                                NewDiagEvent {
                                    provider: &provider,
                                    kind: "blocked_nav",
                                    raw_url: &uri_str,
                                    frame_type: frame_label,
                                    user_initiated: false,
                                    redirect: false,
                                    detail: "scripted_top_level_navigation",
                                },
                            );
                            return true;
                        }

                        // Ambiguous non-redirect, non-gesture HTTPS navigation whose provisional URI
                        // differs from the page URI: may be a third-party `<iframe>` (allowed) or a
                        // scripted `location.href` (blocked below at `Response` before commit).
                        track.borrow_mut().chain_allowed_urls.insert(key, false);
                        decision.use_();
                        true
                    }
                    PolicyDecisionType::Response => {
                        let Some(rpd) = decision.downcast_ref::<ResponsePolicyDecision>() else {
                            return false;
                        };
                        let is_main = rpd.is_main_frame_main_resource();
                        let uri_str = rpd
                            .request()
                            .and_then(|r| r.uri())
                            .map(|u| u.to_string())
                            .unwrap_or_default();
                        let Ok(parsed) = Url::parse(&uri_str) else {
                            if is_main {
                                decision.ignore();
                                return true;
                            }
                            return false;
                        };
                        if !is_main {
                            return false;
                        }
                        let extra = extra_domains_snapshot(&shared);
                        let key = strip_fragment(&uri_str);
                        let (chain_recorded, main_chain) = {
                            let st = track.borrow();
                            (
                                st.chain_allowed_urls.get(&key).copied(),
                                st.main_chain_allowed,
                            )
                        };
                        let is_unallowed_host = match provider.as_provider() {
                            Some(p) => parsed.host_str().is_some_and(|h| {
                                !is_allowed_host(p, custom_host.as_deref(), &extra, h)
                            }),
                            None => !is_browser_allowed_url(&parsed),
                        };
                        let d = decide_navigation_policy(
                            &provider,
                            custom_host.as_deref(),
                            &extra,
                            &NavPolicyInput {
                                url: &parsed,
                                is_main_frame: true,
                                is_redirect: chain_recorded == Some(true) && is_unallowed_host,
                                is_user_gesture: false,
                                redirect_chain_started_allowed: chain_recorded.unwrap_or(main_chain),
                                is_popup,
                            },
                        );
                        if let NavDecision::Block { reason } = d {
                            decision.ignore();
                            record_diag(
                                &shared,
                                NewDiagEvent {
                                    provider: &provider,
                                    kind: "blocked_nav",
                                    raw_url: &uri_str,
                                    frame_type: if is_popup { "popup" } else { "main" },
                                    user_initiated: false,
                                    redirect: false,
                                    detail: reason,
                                },
                            );
                            return true;
                        }
                        false
                    }
                    _ => false,
                }
            });
        }

        // create: spawn related WebView in a dedicated small GTK sign-in window with read-only URL bar.
        {
            let app = app.clone();
            let shared = shared.clone();
            let custom_host = custom_host.clone();
            let track = track.clone();
            let provider = provider.clone();
            wv.connect_create(move |opener, action| {
                let target_str = action.request().and_then(|r| r.uri()).map(|u| u.to_string());
                let parsed = target_str.as_deref().and_then(|s| Url::parse(s).ok());
                let is_gesture = action.is_user_gesture();
                let extra = extra_domains_snapshot(&shared);

                match decide_popup_policy(
                    &provider,
                    custom_host.as_deref(),
                    &extra,
                    parsed.as_ref(),
                    is_gesture,
                ) {
                    PopupDecision::OpenExternal { host, url } => {
                        open_external_deduped(&app, &shared, &provider, &host, &url, "popup");
                        None
                    }
                    PopupDecision::Block { reason } => {
                        record_diag(
                            &shared,
                            NewDiagEvent {
                                provider: &provider,
                                kind: "popup_blocked",
                                raw_url: target_str.as_deref().unwrap_or("about:blank"),
                                frame_type: "popup",
                                user_initiated: is_gesture,
                                redirect: false,
                                detail: reason,
                            },
                        );
                        None
                    }
                    PopupDecision::AllowRelated => {
                        let popup_wv = webkit2gtk::WebView::with_related_view(opener);
                        apply_webview_settings(&popup_wv);

                        let popup_win = gtk::Window::new(gtk::WindowType::Toplevel);
                        popup_win.set_default_size(520, 680);
                        popup_win.set_title(&popup_title_for_url(parsed.as_ref()));
                        if let Some(top) = opener.toplevel().and_then(|w| w.downcast::<gtk::Window>().ok()) {
                            popup_win.set_transient_for(Some(&top));
                            popup_win.set_position(gtk::WindowPosition::CenterOnParent);
                        }

                        let vbox = gtk::Box::new(gtk::Orientation::Vertical, 0);
                        let bar_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                        bar_row.set_margin_start(8);
                        bar_row.set_margin_end(8);
                        bar_row.set_margin_top(6);
                        bar_row.set_margin_bottom(6);

                        let url_bar = gtk::Entry::new();
                        url_bar.set_editable(false);
                        url_bar.set_can_focus(true);
                        url_bar.set_text(
                            parsed
                                .as_ref()
                                .map(display_popup_url)
                                .as_deref()
                                .unwrap_or("about:blank"),
                        );
                        bar_row.pack_start(&url_bar, true, true, 0);
                        vbox.pack_start(&bar_row, false, false, 0);
                        vbox.pack_start(&gtk::Separator::new(gtk::Orientation::Horizontal), false, false, 0);
                        vbox.pack_start(&popup_wv, true, true, 0);
                        popup_win.add(&vbox);

                        {
                            let show_win = popup_win.clone();
                            popup_wv.connect_ready_to_show(move |_| {
                                show_win.show_all();
                                show_win.present();
                            });
                        }
                        {
                            let close_win = popup_win.clone();
                            popup_wv.connect_close(move |_| {
                                close_win.close();
                            });
                        }
                        {
                            let title_win = popup_win.clone();
                            let bar = url_bar.clone();
                            popup_wv.connect_uri_notify(move |pv| {
                                if let Some(uri) = pv.uri() {
                                    let parsed_uri = Url::parse(uri.as_str()).ok();
                                    title_win.set_title(&popup_title_for_url(parsed_uri.as_ref()));
                                    bar.set_text(
                                        parsed_uri
                                            .as_ref()
                                            .map(display_popup_url)
                                            .as_deref()
                                            .unwrap_or(uri.as_str()),
                                    );
                                }
                            });
                        }

                        wire_webview_signals(
                            &popup_wv,
                            true,
                            app.clone(),
                            shared.clone(),
                            provider.clone(),
                            custom_host.clone(),
                            Some((popup_win.clone(), url_bar)),
                        );

                        {
                            let pop_id = popup_win.as_ptr() as usize;
                            let track_rm = track.clone();
                            popup_win.connect_destroy(move |_| {
                                track_rm.borrow_mut().popup_windows.remove(&pop_id);
                            });
                            track.borrow_mut().popup_windows.insert(pop_id, popup_win);
                        }

                        Some(popup_wv.upcast::<gtk::Widget>())
                    }
                }
            });
        }

        // Destroy open popups if the opener webview closes/reloads away cleanly.
        {
            let track = track.clone();
            wv.connect_destroy(move |_| {
                let wins: Vec<gtk::Window> = track.borrow_mut().popup_windows.drain().map(|(_, w)| w).collect();
                for win in wins {
                    unsafe {
                        win.destroy();
                    }
                }
            });
        }

        if let Some((title_win, _)) = popup_ui {
            let _ = title_win;
        }

        // Load lifecycle signals for WebPane states, TLS rejections, nav events, and crash recovery.
        if !is_popup {
            let app_u = app.clone();
            let shared_u = shared.clone();
            let provider_u = provider.clone();
            wv.connect_uri_notify(move |view| {
                emit_nav_from_gtk(&app_u, &shared_u, &provider_u, view);
            });

            let app_t = app.clone();
            let shared_t = shared.clone();
            let provider_t = provider.clone();
            wv.connect_title_notify(move |view| {
                emit_nav_from_gtk(&app_t, &shared_t, &provider_t, view);
            });
        }

        {
            let app = app.clone();
            let shared = shared.clone();
            let track = track.clone();
            let provider = provider.clone();
            wv.connect_load_changed(move |view, load_event| {
                if is_popup {
                    return;
                }
                let uri = view.uri().map(|u| u.to_string());
                match load_event {
                    LoadEvent::Started | LoadEvent::Redirected => {
                        emit_state(&app, &provider, "loading", uri.as_deref(), None, false);
                    }
                    LoadEvent::Committed => {
                        track.borrow_mut().has_committed_once = true;
                        emit_state(&app, &provider, "ready", uri.as_deref(), None, false);
                        emit_nav_from_gtk(&app, &shared, &provider, view);
                    }
                    LoadEvent::Finished => {
                        if let Ok(mut guard) = shared.lock() {
                            guard.crash_counts.remove(&provider);
                        }
                        emit_state(&app, &provider, "ready", uri.as_deref(), None, false);
                        emit_nav_from_gtk(&app, &shared, &provider, view);
                    }
                    _ => {}
                }
            });
        }

        {
            let app = app.clone();
            let shared = shared.clone();
            let track = track.clone();
            let provider = provider.clone();
            wv.connect_load_failed(move |view, _ev, failing_uri, err| {
                if err.matches(NetworkError::Cancelled)
                    || err.matches(PolicyError::FrameLoadInterruptedByPolicyChange)
                {
                    return false;
                }
                let msg = err.message().to_string();
                let is_main = is_popup
                    || !track.borrow().has_committed_once
                    || urls_same_base(view.uri().as_deref(), failing_uri);
                record_diag(
                    &shared,
                    NewDiagEvent {
                        provider: &provider,
                        kind: "load_failed",
                        raw_url: failing_uri,
                        frame_type: if is_popup {
                            "popup"
                        } else if is_main {
                            "main"
                        } else {
                            "subframe"
                        },
                        user_initiated: false,
                        redirect: false,
                        detail: &msg,
                    },
                );
                if !is_popup && is_main {
                    emit_state(
                        &app,
                        &provider,
                        "failed",
                        Some(failing_uri),
                        Some(&msg),
                        false,
                    );
                    return true;
                }
                false
            });
        }

        {
            let app = app.clone();
            let shared = shared.clone();
            let track = track.clone();
            let provider = provider.clone();
            wv.connect_load_failed_with_tls_errors(move |view, failing_uri, _cert, errors| {
                let msg = format!("TLS certificate validation failed ({errors:?})");
                let is_main = is_popup
                    || !track.borrow().has_committed_once
                    || urls_same_base(view.uri().as_deref(), failing_uri);
                record_diag(
                    &shared,
                    NewDiagEvent {
                        provider: &provider,
                        kind: "tls_error",
                        raw_url: failing_uri,
                        frame_type: if is_popup {
                            "popup"
                        } else if is_main {
                            "main"
                        } else {
                            "subframe"
                        },
                        user_initiated: false,
                        redirect: false,
                        detail: &msg,
                    },
                );
                if !is_popup && is_main {
                    emit_state(
                        &app,
                        &provider,
                        "failed",
                        Some(failing_uri),
                        Some(&msg),
                        false,
                    );
                }
                false
            });
        }

        if !is_popup {
            let app = app.clone();
            let shared = shared.clone();
            let provider = provider.clone();
            wv.connect_web_process_terminated(move |view, reason| {
                if matches!(reason, WebProcessTerminationReason::TerminatedByApi) {
                    return;
                }
                let reason_text = format!("{reason:?}");
                let uri = view.uri().map(|u| u.to_string());
                record_diag(
                    &shared,
                    NewDiagEvent {
                        provider: &provider,
                        kind: "process_crashed",
                        raw_url: uri.as_deref().unwrap_or(provider.default_url()),
                        frame_type: "main",
                        user_initiated: false,
                        redirect: false,
                        detail: &format!("Web process terminated: {reason_text}"),
                    },
                );
                let count = shared
                    .lock()
                    .map(|mut g| {
                        let c = g.crash_counts.entry(provider.clone()).or_insert(0);
                        *c = c.saturating_add(1);
                        *c
                    })
                    .unwrap_or(2);
                if count <= 1 {
                    emit_state(
                        &app,
                        &provider,
                        "loading",
                        uri.as_deref(),
                        Some("Web process restarted after crash"),
                        true,
                    );
                    let app_spawn = app.clone();
                    let tab_spawn = provider.clone();
                    tauri::async_runtime::spawn(async move {
                        let state = app_spawn.state::<WebPanelState>();
                        let _ = Box::pin(recreate_provider(&app_spawn, &state, tab_spawn)).await;
                    });
                } else {
                    emit_state(
                        &app,
                        &provider,
                        "failed",
                        uri.as_deref(),
                        Some("Web process terminated repeatedly"),
                        false,
                    );
                }
            });
        }
    }

    pub fn supports_isolated_world() -> bool {
        true
    }

    pub fn eval_in_world(child: &Webview<Wry>, world_name: &str, script: &str) -> Result<(), String> {
        let world = world_name.to_string();
        let js = script.to_string();
        child
            .with_webview(move |pv| {
                pv.inner()
                    .evaluate_javascript(&js, Some(&world), None, Cancellable::NONE, |_| {});
            })
            .map_err(|e| format!("Failed to evaluate in isolated world: {e}"))
    }

    pub async fn capture_rect_png(
        app: &AppHandle<Wry>,
        webview_label: &str,
        rect: &InlineImageRect,
    ) -> Option<String> {
        use base64::engine::general_purpose::STANDARD as B64;
        use base64::Engine;

        let wv = app.get_webview(webview_label)?;
        let (tx, rx) = tokio::sync::oneshot::channel::<Option<String>>();
        let tx = Arc::new(Mutex::new(Some(tx)));
        let tx_done = tx.clone();
        let rx_x = rect.x.max(0.0);
        let rx_y = rect.y.max(0.0);
        let rw = rect.width.clamp(2.0, 4096.0);
        let rh = rect.height.clamp(2.0, 4096.0);

        let ok = wv.with_webview(move |pv| {
            let web_view = pv.inner();
            web_view.snapshot(
                SnapshotRegion::Visible,
                SnapshotOptions::NONE,
                Cancellable::NONE,
                move |res| {
                    let encoded = res.ok().and_then(|src_surf| {
                        let (sx, sy) = src_surf.device_scale();
                        let sx = if sx > 0.0 { sx } else { 1.0 };
                        let sy = if sy > 0.0 { sy } else { 1.0 };
                        let px_w = (rw * sx).ceil().clamp(1.0, 8192.0) as i32;
                        let px_h = (rh * sy).ceil().clamp(1.0, 8192.0) as i32;
                        let dest = gtk::cairo::ImageSurface::create(
                            gtk::cairo::Format::ARgb32,
                            px_w,
                            px_h,
                        )
                        .ok()?;
                        let cr = gtk::cairo::Context::new(&dest).ok()?;
                        cr.scale(sx, sy);
                        cr.set_source_surface(&src_surf, -rx_x, -rx_y).ok()?;
                        cr.paint().ok()?;
                        drop(cr);
                        let pixbuf = gtk::gdk::pixbuf_get_from_surface(&dest, 0, 0, px_w, px_h)?;
                        let buf = pixbuf.save_to_bufferv("png", &[]).ok()?;
                        if buf.is_empty() || buf.len() > MAX_INLINE_IMAGE_BYTES {
                            return None;
                        }
                        Some(format!("data:image/png;base64,{}", B64.encode(buf)))
                    });
                    if let Ok(mut g) = tx_done.lock() {
                        if let Some(sender) = g.take() {
                            let _ = sender.send(encoded);
                        }
                    }
                },
            );
        });
        if ok.is_err() {
            return None;
        }
        tokio::time::timeout(std::time::Duration::from_secs(2), rx)
            .await
            .ok()
            .and_then(Result::ok)
            .flatten()
    }

    pub fn configure_and_load_child(
        app: &AppHandle<Wry>,
        shared: Arc<Mutex<WebManagerState>>,
        child: &Webview<Wry>,
        provider: WebTabKey,
        data_dir: PathBuf,
        initial_url: Url,
        custom_host: Option<String>,
    ) -> Result<(), String> {
        let app = app.clone();
        let initial = initial_url.as_str().to_string();
        let webview_label = child.label().to_string();
        child
            .with_webview(move |pv| {
                let wv = pv.inner();
                if let Some(dm) = wv
                    .website_data_manager()
                    .or_else(|| wv.context().and_then(|c| c.website_data_manager()))
                {
                    dm.set_itp_enabled(false);
                    dm.set_persistent_credential_storage_enabled(true);
                    if let Some(cm) = dm.cookie_manager() {
                        let cookie_db = data_dir.join("cookies.sqlite");
                        cm.set_persistent_storage(
                            &cookie_db.to_string_lossy(),
                            CookiePersistentStorage::Sqlite,
                        );
                        cm.set_accept_policy(CookieAcceptPolicy::Always);
                    }
                }
                apply_webview_settings(&wv);

                // Register isolated-world stylesheet, script, and private handler ("thoughtdesk-addbtn").
                // Page JS has zero visibility into `tdAdd` or `thoughtdesk-addbtn`.
                if let Some(ucm) = wv.user_content_manager() {
                    ucm.remove_all_style_sheets();
                    let nonce = format!(
                        "{}{}",
                        uuid::Uuid::new_v4().simple(),
                        uuid::Uuid::new_v4().simple()
                    );
                    let inline_cfg = shared
                        .lock()
                        .map(|g| g.inline_config.clone())
                        .unwrap_or_default();
                    let allow_patterns =
                        inline_allow_patterns(&provider, custom_host.as_deref());
                    let allow_refs: Vec<&str> = allow_patterns.iter().map(String::as_str).collect();
                    let boot_json = inline_cfg
                        .boot_json(&nonce, &provider)
                        .unwrap_or_else(|_| "{}".to_string());
                    let boot_source =
                        format!("globalThis.__TD_BOOT__ = {boot_json};\n{INLINE_SCRIPT_SOURCE}");

                    ucm.register_script_message_handler_in_world(
                        INLINE_HANDLER_NAME,
                        INLINE_WORLD_NAME,
                    );

                    let wv_weak = wv.downgrade();
                    let app_msg = app.clone();
                    let shared_msg = shared.clone();
                    let provider_msg = provider.clone();
                    let custom_host_msg = custom_host.clone();
                    let lbl_msg = webview_label.clone();
                    let rate_limiter = Rc::new(RefCell::new(InlineRateLimiter::default()));
                    ucm.connect_script_message_received(Some(INLINE_HANDLER_NAME), move |_, js_res| {
                        let Some(raw_val) = js_res.js_value() else {
                            return;
                        };
                        let raw_json = raw_val.to_str().to_string();
                        let cur_url = wv_weak
                            .upgrade()
                            .and_then(|v| v.uri().map(|u| u.to_string()))
                            .unwrap_or_default();

                        let mut rl = rate_limiter.borrow_mut();
                        let parsed = validate_and_parse_inline_message(
                            &raw_json,
                            &provider_msg,
                            custom_host_msg.as_deref(),
                            &cur_url,
                            &nonce,
                            &mut rl,
                            Instant::now(),
                        );
                        drop(rl);

                        match parsed {
                            Err(reason) => {
                                record_diag(
                                    &shared_msg,
                                    NewDiagEvent {
                                        provider: &provider_msg,
                                        kind: "inline_rejected",
                                        raw_url: &cur_url,
                                        frame_type: "inline",
                                        user_initiated: false,
                                        redirect: false,
                                        detail: reason,
                                    },
                                );
                            }
                            Ok(ValidatedInlineMessage::Ping(health)) => {
                                if !health.ok {
                                    record_diag(
                                        &shared_msg,
                                        NewDiagEvent {
                                            provider: &provider_msg,
                                            kind: "inline_selector_miss",
                                            raw_url: &cur_url,
                                            frame_type: "inline",
                                            user_initiated: true,
                                            redirect: false,
                                            detail: &format!(
                                                "messages={}, actionRows={}, codeBlocks={}",
                                                health.counts.messages,
                                                health.counts.action_rows,
                                                health.counts.code_blocks
                                            ),
                                        },
                                    );
                                }
                                if let Ok(mut guard) = shared_msg.lock() {
                                    if let Some(waiter) = guard.ping_waiters.remove(&provider_msg) {
                                        let _ = waiter.send(health.clone());
                                    }
                                }
                                emit_to_main(&app_msg, "td-ai-web-health", health);
                            }
                            Ok(ValidatedInlineMessage::Add {
                                kind,
                                button_id,
                                markdown,
                                language,
                                code,
                                images,
                            }) => {
                                let app_spawn = app_msg.clone();
                                let shared_spawn = shared_msg.clone();
                                let lbl_spawn = lbl_msg.clone();
                                let provider_spawn = provider_msg.clone();
                                tauri::async_runtime::spawn(resolve_inline_images_and_emit(
                                    app_spawn,
                                    shared_spawn,
                                    ResolveInlineJob {
                                        provider: provider_spawn,
                                        webview_label: lbl_spawn,
                                        kind,
                                        button_id,
                                        markdown,
                                        language,
                                        code,
                                        images,
                                    },
                                ));
                            }
                            Ok(ValidatedInlineMessage::ReplyStatus(status)) => {
                                emit_to_main(&app_msg, "td-ai-web-reply-status", status);
                            }
                            Ok(ValidatedInlineMessage::ExtractResult {
                                kind,
                                request_id,
                                ok,
                                error_code,
                                markdown,
                                images,
                                diagnostics,
                            }) => {
                                let app_spawn = app_msg.clone();
                                let shared_spawn = shared_msg.clone();
                                let lbl_spawn = lbl_msg.clone();
                                let provider_spawn = provider_msg.clone();
                                tauri::async_runtime::spawn(async move {
                                    let is_images_only = kind == "reply_images_result";
                                    let (final_md, final_imgs, _) = if ok && !images.is_empty() {
                                        resolve_image_list(
                                            &app_spawn,
                                            &shared_spawn,
                                            &provider_spawn,
                                            &lbl_spawn,
                                            markdown,
                                            images,
                                            !is_images_only,
                                        )
                                        .await
                                    } else {
                                        (markdown, images, false)
                                    };
                                    let final_ok = ok && (!is_images_only || !final_imgs.is_empty());
                                    let final_err = if final_ok {
                                        error_code
                                    } else {
                                        error_code.or_else(|| {
                                            if is_images_only {
                                                Some("image_fetch_failed".into())
                                            } else {
                                                Some("extraction_failed".into())
                                            }
                                        })
                                    };
                                    let resp = WebExtractResponse {
                                        provider: provider_spawn.id().to_string(),
                                        ok: final_ok,
                                        error_code: final_err,
                                        markdown: final_md,
                                        images: final_imgs,
                                        diagnostics,
                                    };
                                    if let Ok(mut guard) = shared_spawn.lock() {
                                        if let Some(waiter) = guard.extract_waiters.remove(&request_id) {
                                            let _ = waiter.send(resp);
                                        }
                                    }
                                });
                            }
                            Ok(ValidatedInlineMessage::FillComposerResult {
                                request_id,
                                ok,
                                error_code,
                                selector,
                            }) => {
                                let resp = WebFillComposerResponse {
                                    provider: provider_msg.id().to_string(),
                                    ok,
                                    error_code,
                                    selector,
                                };
                                if let Ok(mut guard) = shared_msg.lock() {
                                    if let Some(waiter) = guard.fill_waiters.remove(&request_id) {
                                        let _ = waiter.send(resp);
                                    }
                                }
                            }
                            Ok(ValidatedInlineMessage::ApplyEdit { button_id, raw }) => {
                                emit_to_main(
                                    &app_msg,
                                    "td-ai-web-apply-edit",
                                    WebApplyEditEvent {
                                        provider: provider_msg.id().to_string(),
                                        button_id,
                                        raw,
                                    },
                                );
                            }
                        }
                    });

                    let script = UserScript::for_world(
                        &boot_source,
                        UserContentInjectedFrames::AllFrames,
                        UserScriptInjectionTime::End,
                        INLINE_WORLD_NAME,
                        &allow_refs,
                        &[],
                    );
                    let style = UserStyleSheet::for_world(
                        INLINE_STYLE_SOURCE,
                        UserContentInjectedFrames::AllFrames,
                        UserStyleLevel::Author,
                        INLINE_WORLD_NAME,
                        &allow_refs,
                        &[],
                    );
                    ucm.add_script(&script);
                    ucm.add_style_sheet(&style);
                }

                wire_webview_signals(
                    &wv,
                    false,
                    app.clone(),
                    shared,
                    provider.clone(),
                    custom_host,
                    None,
                );
                emit_state(&app, &provider, "loading", Some(&initial), None, false);
                wv.load_uri(&initial);
            })
            .map_err(|e| format!("Failed to configure webview: {e}"))
    }

    pub async fn read_clipboard(app: &AppHandle<Wry>, want_image: bool) -> Result<ClipboardSnapshot, String> {
        use base64::engine::general_purpose::STANDARD as B64;
        use base64::Engine;

        let Some(main_win) = app.get_window("main") else {
            return Err("Main window not found".into());
        };
        let (tx, rx) = tokio::sync::oneshot::channel::<ClipboardSnapshot>();
        let (mut tx, rx) = (Some(tx), rx);
        main_win
            .run_on_main_thread(move || {
                let cb = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD);
                let text = cb
                    .wait_for_text()
                    .map(|g| g.to_string())
                    .filter(|s| !s.trim().is_empty());
                let html_atom = gtk::gdk::Atom::intern("text/html");
                let html = cb
                    .wait_for_contents(&html_atom)
                    .and_then(|sd| decode_clipboard_html(&sd.data()));
                let (image_base64, image_mime) = if want_image {
                    if let Some(pixbuf) = cb.wait_for_image() {
                        if let Ok(png) = pixbuf.save_to_bufferv("png", &[]) {
                            (Some(B64.encode(png)), Some("image/png".to_string()))
                        } else {
                            (None, None)
                        }
                    } else {
                        let mut found = (None, None);
                        for mime in ["image/png", "image/jpeg", "image/webp", "image/gif"] {
                            let atom = gtk::gdk::Atom::intern(mime);
                            if let Some(sd) = cb.wait_for_contents(&atom) {
                                let raw = sd.data();
                                if let Some((sniffed_mime, _)) = crate::ai::images::sniff_raster_image(&raw) {
                                    found = (Some(B64.encode(&raw)), Some(sniffed_mime.to_string()));
                                    break;
                                }
                            }
                        }
                        found
                    }
                } else {
                    (None, None)
                };
                if let Some(tx) = tx.take() {
                    let _ = tx.send(ClipboardSnapshot {
                        text,
                        html,
                        image_base64,
                        image_mime,
                        native_supported: true,
                    });
                }
            })
            .map_err(|e| format!("Failed to read clipboard: {e}"))?;
        tokio::time::timeout(std::time::Duration::from_secs(2), rx)
            .await
            .map_err(|_| "Timed out reading system clipboard".to_string())?
            .map_err(|_| "Clipboard channel closed".to_string())
    }

    pub async fn diag_info(
        app: &AppHandle<Wry>,
        child: Option<&Webview<Wry>>,
    ) -> (bool, Option<(i32, i32, i32, i32)>, Option<String>) {
        let Some(main_win) = app.get_window("main") else {
            return (false, None, None);
        };
        let label = child.map(|w| w.label().to_string());
        let url = child.and_then(|w| w.url().ok().map(|u| u.to_string()));
        let (tx, rx) = tokio::sync::oneshot::channel::<(bool, Option<(i32, i32, i32, i32)>)>();
        let _ = main_win.run_on_main_thread(move || {
            let res = HOST.with(|cell| {
                let borrow = cell.borrow();
                let Some(host) = borrow.as_ref() else {
                    return (false, None);
                };
                let alloc = label.and_then(|lbl| {
                    host.slots.get(&lbl).map(|slot| {
                        let a = slot.allocation();
                        (a.x(), a.y(), a.width(), a.height())
                    })
                });
                (true, alloc)
            });
            let _ = tx.send(res);
        });
        let (ok, alloc) = tokio::time::timeout(std::time::Duration::from_millis(500), rx)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or((false, None));
        (ok, alloc, url)
    }

    pub fn strategy_name() -> &'static str {
        "linux-overlay-fixed-child-webview"
    }
}

#[cfg(not(target_os = "linux"))]
mod platform {
    use super::*;
    use tauri::Wry;

    pub fn init_host<R: Runtime>(_app: &AppHandle<R>) -> Result<(), String> {
        Ok(())
    }

    pub async fn attach_child(
        _main_win: &Window<Wry>,
        child: &Webview<Wry>,
        bounds: WebBounds,
        visible: bool,
    ) -> Result<(), String> {
        set_bounds(child, bounds)?;
        if !visible {
            let _ = child.hide();
        }
        Ok(())
    }

    pub fn set_bounds(child: &Webview<Wry>, bounds: WebBounds) -> Result<(), String> {
        let (x, y, w, h) = bounds.sanitized();
        child
            .set_bounds(tauri::Rect {
                position: LogicalPosition::new(x, y).into(),
                size: LogicalSize::new(w, h).into(),
            })
            .map_err(|e| format!("set_bounds failed: {e}"))
    }

    pub fn set_visible(child: &Webview<Wry>, visible: bool, bounds: Option<WebBounds>) -> Result<(), String> {
        if visible {
            if let Some(b) = bounds {
                let _ = set_bounds(child, b);
            }
            child.show().map_err(|e| format!("show failed: {e}"))
        } else {
            child.hide().map_err(|e| format!("hide failed: {e}"))
        }
    }

    pub async fn detach_and_close(child: Webview<Wry>) -> Result<(), String> {
        child.close().map_err(|e| format!("close failed: {e}"))
    }

    #[cfg(target_os = "windows")]
    pub async fn eval_js(child: &Webview<Wry>, script: String) -> Result<String, String> {
        use webview2_com::ExecuteScriptCompletedHandler;
        use windows_core::HSTRING;

        let (tx, rx) = tokio::sync::oneshot::channel::<Result<String, String>>();
        let tx = Arc::new(Mutex::new(Some(tx)));
        let tx_err = tx.clone();
        child
            .with_webview(move |pv| {
                let core = match unsafe { pv.controller().CoreWebView2() } {
                    Ok(c) => c,
                    Err(e) => {
                        if let Ok(mut g) = tx_err.lock() {
                            if let Some(sender) = g.take() {
                                let _ = sender.send(Err(format!("CoreWebView2 unavailable: {e}")));
                            }
                        }
                        return;
                    }
                };
                let js = HSTRING::from(script.as_str());
                let tx_cb = tx_err.clone();
                let handler = ExecuteScriptCompletedHandler::create(Box::new(move |err, res| {
                    let mapped = match err {
                        Ok(()) => Ok(res),
                        Err(e) => Err(format!("JavaScript evaluation failed: {e}")),
                    };
                    if let Ok(mut g) = tx_cb.lock() {
                        if let Some(sender) = g.take() {
                            let _ = sender.send(mapped);
                        }
                    }
                    Ok(())
                }));
                if let Err(e) = unsafe { core.ExecuteScript(&js, &handler) } {
                    if let Ok(mut g) = tx_err.lock() {
                        if let Some(sender) = g.take() {
                            let _ = sender.send(Err(format!("ExecuteScript failed: {e}")));
                        }
                    }
                }
            })
            .map_err(|e| format!("with_webview failed: {e}"))?;
        tokio::time::timeout(std::time::Duration::from_secs(3), rx)
            .await
            .map_err(|_| "Timed out reading from web page".to_string())?
            .map_err(|_| "Evaluation channel closed".to_string())?
    }

    #[cfg(not(target_os = "windows"))]
    pub async fn eval_js(_child: &Webview<Wry>, _script: String) -> Result<String, String> {
        Err("Direct DOM script evaluation is not implemented on this platform; use the clipboard bridge buttons.".into())
    }

    pub fn reload(child: &Webview<Wry>) -> Result<(), String> {
        child.reload().map_err(|e| format!("Reload failed: {e}"))
    }

    fn resolve_nav_title(title_opt: Option<&str>, url: &str, fallback_id: &str) -> String {
        if let Some(t) = title_opt.map(str::trim).filter(|t| !t.is_empty()) {
            return t.to_string();
        }
        Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_else(|| {
                if url.is_empty() {
                    fallback_id.to_string()
                } else {
                    url.to_string()
                }
            })
    }

    fn sync_pip_title_if_active(
        app: &AppHandle<Wry>,
        shared: &Arc<Mutex<WebManagerState>>,
        tab: &WebTabKey,
        title: &str,
    ) {
        let pip_win_lbl = shared.lock().ok().and_then(|g| {
            if g.pip_tab.as_ref() == Some(tab) {
                g.non_linux_pip_win.clone()
            } else {
                None
            }
        });
        if let Some(lbl) = pip_win_lbl {
            if let Some(pip_win) = app.get_window(&lbl) {
                let _ = pip_win.set_title(title);
            }
            emit_pip_state_from_shared(app, shared);
        }
    }

    #[cfg(target_os = "windows")]
    fn refresh_windows_nav_async(
        app: AppHandle<Wry>,
        shared: Arc<Mutex<WebManagerState>>,
        tab: WebTabKey,
        wv: &Webview<Wry>,
        fallback_url: String,
        title_override: Option<String>,
    ) {
        let fallback_emit = fallback_url.clone();
        let app_cb = app.clone();
        let shared_cb = shared.clone();
        let tab_cb = tab.clone();
        let title_cb = title_override.clone();
        let scheduled = wv.with_webview(move |pv| {
            let (url, doc_title, can_go_back, can_go_forward) = unsafe {
                if let Ok(core) = pv.controller().CoreWebView2() {
                    let mut back = windows_core::BOOL(0);
                    let mut fwd = windows_core::BOOL(0);
                    let _ = core.CanGoBack(&mut back);
                    let _ = core.CanGoForward(&mut fwd);

                    let mut src_pwstr = windows_core::PWSTR::null();
                    let live_url = if core.Source(&mut src_pwstr).is_ok() {
                        let s = webview2_com::take_pwstr(src_pwstr);
                        if s.is_empty() { fallback_emit } else { s }
                    } else {
                        fallback_emit
                    };

                    let mut title_pwstr = windows_core::PWSTR::null();
                    let live_title = if core.DocumentTitle(&mut title_pwstr).is_ok() {
                        let t = webview2_com::take_pwstr(title_pwstr);
                        if t.trim().is_empty() { None } else { Some(t) }
                    } else {
                        None
                    };

                    (live_url, live_title, back.as_bool(), fwd.as_bool())
                } else {
                    (fallback_emit, None, false, false)
                }
            };

            if url.is_empty() || url == "about:blank" {
                return;
            }

            let chosen_title = title_cb.filter(|t| !t.trim().is_empty()).or(doc_title);
            let resolved_title = {
                let mut guard = match shared_cb.lock() {
                    Ok(g) => g,
                    Err(_) => return,
                };
                if let Some(entry) = guard.views.get_mut(&tab_cb) {
                    entry.current_url = Some(url.clone());
                    if let Some(ref t) = chosen_title {
                        entry.current_title = Some(t.clone());
                    }
                }
                let stored_title = guard
                    .views
                    .get(&tab_cb)
                    .and_then(|e| e.current_title.clone());
                let nav = guard.non_linux_nav.entry(tab_cb.clone()).or_default();
                nav.can_go_back = can_go_back;
                nav.can_go_forward = can_go_forward;
                resolve_nav_title(
                    chosen_title.as_deref().or(stored_title.as_deref()),
                    &url,
                    tab_cb.id(),
                )
            };

            sync_pip_title_if_active(&app_cb, &shared_cb, &tab_cb, &resolved_title);
            emit_to_main(
                &app_cb,
                "td-ai-web-nav",
                WebNavEvent {
                    provider: tab_cb.id().to_string(),
                    url,
                    title: resolved_title,
                    can_go_back,
                    can_go_forward,
                },
            );
        });

        if scheduled.is_err() && !fallback_url.is_empty() && fallback_url != "about:blank" {
            let (title, can_back, can_fwd) = shared
                .lock()
                .ok()
                .map(|g| {
                    let stored = g.views.get(&tab).and_then(|e| e.current_title.as_deref());
                    let t = resolve_nav_title(
                        title_override.as_deref().or(stored),
                        &fallback_url,
                        tab.id(),
                    );
                    let nav = g.non_linux_nav.get(&tab);
                    (
                        t,
                        nav.is_some_and(|n| n.can_go_back),
                        nav.is_some_and(|n| n.can_go_forward),
                    )
                })
                .unwrap_or_else(|| {
                    (
                        resolve_nav_title(title_override.as_deref(), &fallback_url, tab.id()),
                        false,
                        false,
                    )
                });
            emit_to_main(
                &app,
                "td-ai-web-nav",
                WebNavEvent {
                    provider: tab.id().to_string(),
                    url: fallback_url,
                    title,
                    can_go_back: can_back,
                    can_go_forward: can_fwd,
                },
            );
        }
    }

    pub fn handle_page_load(
        app: &AppHandle<Wry>,
        shared: &Arc<Mutex<WebManagerState>>,
        tab: &WebTabKey,
        wv: &Webview<Wry>,
        event: tauri::webview::PageLoadEvent,
        url_str: String,
    ) {
        #[cfg(not(target_os = "windows"))]
        let _ = wv;

        match event {
            tauri::webview::PageLoadEvent::Started => {
                if !url_str.is_empty() && url_str != "about:blank" {
                    emit_state(app, tab, "loading", Some(&url_str), None, false);
                }
            }
            tauri::webview::PageLoadEvent::Finished => {
                if url_str.is_empty() || url_str == "about:blank" {
                    return;
                }

                #[cfg(target_os = "windows")]
                {
                    if let Ok(mut guard) = shared.lock() {
                        guard.crash_counts.remove(tab);
                        if let Some(entry) = guard.views.get_mut(tab) {
                            entry.current_url = Some(url_str.clone());
                        }
                        guard
                            .non_linux_nav
                            .entry(tab.clone())
                            .or_default()
                            .record_finished(&url_str);
                    }
                    emit_state(app, tab, "ready", Some(&url_str), None, false);
                    refresh_windows_nav_async(
                        app.clone(),
                        shared.clone(),
                        tab.clone(),
                        wv,
                        url_str,
                        None,
                    );
                }

                #[cfg(not(target_os = "windows"))]
                {
                    let (resolved_title, can_go_back, can_go_forward) = {
                        let Ok(mut guard) = shared.lock() else {
                            emit_state(app, tab, "ready", Some(&url_str), None, false);
                            return;
                        };
                        guard.crash_counts.remove(tab);
                        if let Some(entry) = guard.views.get_mut(tab) {
                            entry.current_url = Some(url_str.clone());
                        }
                        let stored_title =
                            guard.views.get(tab).and_then(|e| e.current_title.clone());
                        let nav = guard.non_linux_nav.entry(tab.clone()).or_default();
                        nav.record_finished(&url_str);
                        let back = nav.can_go_back;
                        let fwd = nav.can_go_forward;
                        let title =
                            resolve_nav_title(stored_title.as_deref(), &url_str, tab.id());
                        (title, back, fwd)
                    };
                    emit_state(app, tab, "ready", Some(&url_str), None, false);
                    sync_pip_title_if_active(app, shared, tab, &resolved_title);
                    emit_to_main(
                        app,
                        "td-ai-web-nav",
                        WebNavEvent {
                            provider: tab.id().to_string(),
                            url: url_str,
                            title: resolved_title,
                            can_go_back,
                            can_go_forward,
                        },
                    );
                }
            }
        }
    }

    pub fn handle_title_changed(
        app: &AppHandle<Wry>,
        shared: &Arc<Mutex<WebManagerState>>,
        tab: &WebTabKey,
        wv: &Webview<Wry>,
        raw_title: String,
    ) {
        #[cfg(not(target_os = "windows"))]
        let _ = wv;

        let clean_title = raw_title.trim().to_string();
        let (fallback_url, stored_title, can_back, can_fwd) = {
            let Ok(mut guard) = shared.lock() else {
                return;
            };
            if !clean_title.is_empty() {
                if let Some(entry) = guard.views.get_mut(tab) {
                    entry.current_title = Some(clean_title.clone());
                }
            }
            let url = guard
                .views
                .get(tab)
                .and_then(|e| e.current_url.clone().or_else(|| e.custom_url.clone()))
                .or_else(|| {
                    guard
                        .last_open
                        .get(tab)
                        .and_then(|(cu, _)| cu.clone())
                })
                .unwrap_or_else(|| tab.default_url().to_string());
            let stored = guard.views.get(tab).and_then(|e| e.current_title.clone());
            let nav = guard.non_linux_nav.get(tab);
            (
                url,
                stored,
                nav.is_some_and(|n| n.can_go_back),
                nav.is_some_and(|n| n.can_go_forward),
            )
        };

        #[cfg(target_os = "windows")]
        {
            let _ = stored_title;
            let override_title = if clean_title.is_empty() {
                None
            } else {
                Some(clean_title)
            };
            refresh_windows_nav_async(
                app.clone(),
                shared.clone(),
                tab.clone(),
                wv,
                fallback_url,
                override_title,
            );
        }

        #[cfg(not(target_os = "windows"))]
        {
            if fallback_url.is_empty() || fallback_url == "about:blank" {
                return;
            }
            let title_arg = if clean_title.is_empty() {
                stored_title.as_deref()
            } else {
                Some(clean_title.as_str())
            };
            let resolved_title = resolve_nav_title(title_arg, &fallback_url, tab.id());
            sync_pip_title_if_active(app, shared, tab, &resolved_title);
            emit_to_main(
                app,
                "td-ai-web-nav",
                WebNavEvent {
                    provider: tab.id().to_string(),
                    url: fallback_url,
                    title: resolved_title,
                    can_go_back: can_back,
                    can_go_forward: can_fwd,
                },
            );
        }
    }

    pub fn emit_existing_status(
        app: &AppHandle<Wry>,
        shared: &Arc<Mutex<WebManagerState>>,
        child: &Webview<Wry>,
        provider: &WebTabKey,
    ) {
        let cur = child.url().ok().map(|u| u.to_string());
        emit_state(app, provider, "ready", cur.as_deref(), None, false);

        let fallback_url = cur
            .filter(|u| !u.is_empty() && u != "about:blank")
            .or_else(|| {
                shared.lock().ok().and_then(|g| {
                    g.views
                        .get(provider)
                        .and_then(|e| e.current_url.clone().or_else(|| e.custom_url.clone()))
                })
            })
            .unwrap_or_default();

        #[cfg(target_os = "windows")]
        {
            refresh_windows_nav_async(
                app.clone(),
                shared.clone(),
                provider.clone(),
                child,
                fallback_url,
                None,
            );
        }

        #[cfg(not(target_os = "windows"))]
        {
            if fallback_url.is_empty() || fallback_url == "about:blank" {
                return;
            }
            let (resolved_title, can_back, can_fwd) = shared
                .lock()
                .ok()
                .map(|g| {
                    let stored_title = g
                        .views
                        .get(provider)
                        .and_then(|e| e.current_title.as_deref());
                    let title = resolve_nav_title(stored_title, &fallback_url, provider.id());
                    let nav = g.non_linux_nav.get(provider);
                    (
                        title,
                        nav.is_some_and(|n| n.can_go_back),
                        nav.is_some_and(|n| n.can_go_forward),
                    )
                })
                .unwrap_or_else(|| {
                    (
                        resolve_nav_title(None, &fallback_url, provider.id()),
                        false,
                        false,
                    )
                });
            emit_to_main(
                app,
                "td-ai-web-nav",
                WebNavEvent {
                    provider: provider.id().to_string(),
                    url: fallback_url,
                    title: resolved_title,
                    can_go_back: can_back,
                    can_go_forward: can_fwd,
                },
            );
        }
    }

    pub async fn clear_webview_data(child: &Webview<Wry>) {
        let _ = child.clear_all_browsing_data();
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }

    pub fn supports_isolated_world() -> bool {
        false
    }

    pub fn eval_in_world(_child: &Webview<Wry>, _world_name: &str, _script: &str) -> Result<(), String> {
        Ok(())
    }

    pub async fn capture_rect_png(
        _app: &AppHandle<Wry>,
        _webview_label: &str,
        _rect: &InlineImageRect,
    ) -> Option<String> {
        None
    }

    pub fn configure_and_load_child(
        app: &AppHandle<Wry>,
        shared: Arc<Mutex<WebManagerState>>,
        child: &Webview<Wry>,
        provider: WebTabKey,
        _data_dir: PathBuf,
        initial_url: Url,
        _custom_host: Option<String>,
    ) -> Result<(), String> {
        let already_loaded = shared
            .lock()
            .ok()
            .and_then(|g| g.non_linux_nav.get(&provider).map(|n| !n.history.is_empty()))
            .unwrap_or(false);
        if already_loaded {
            let cur = child.url().ok().map(|u| u.to_string());
            emit_state(
                app,
                &provider,
                "ready",
                cur.as_deref().or(Some(initial_url.as_str())),
                None,
                false,
            );
        } else {
            emit_state(
                app,
                &provider,
                "loading",
                Some(initial_url.as_str()),
                None,
                false,
            );
        }
        Ok(())
    }

    pub fn navigate(child: &Webview<Wry>, url: &str) -> Result<(), String> {
        let parsed = Url::parse(url).map_err(|e| format!("Invalid URL: {e}"))?;
        child
            .navigate(parsed)
            .map_err(|e| format!("Navigate failed: {e}"))
    }

    #[cfg(target_os = "windows")]
    async fn step_windows_history(child: &Webview<Wry>, forward: bool) -> Result<bool, String> {
        let (tx, rx) = tokio::sync::oneshot::channel::<Result<bool, String>>();
        let tx = Arc::new(Mutex::new(Some(tx)));
        let tx_cb = tx.clone();
        let action_label = if forward { "go_forward" } else { "go_back" };
        child
            .with_webview(move |pv| {
                let res = unsafe {
                    match pv.controller().CoreWebView2() {
                        Ok(core) => {
                            let mut can = windows_core::BOOL(0);
                            if forward {
                                if core.CanGoForward(&mut can).is_ok() && can.as_bool() {
                                    core.GoForward()
                                        .map(|()| true)
                                        .map_err(|e| format!("GoForward failed: {e}"))
                                } else {
                                    Ok(false)
                                }
                            } else if core.CanGoBack(&mut can).is_ok() && can.as_bool() {
                                core.GoBack()
                                    .map(|()| true)
                                    .map_err(|e| format!("GoBack failed: {e}"))
                            } else {
                                Ok(false)
                            }
                        }
                        Err(e) => Err(format!("CoreWebView2 unavailable: {e}")),
                    }
                };
                if let Ok(mut g) = tx_cb.lock() {
                    if let Some(sender) = g.take() {
                        let _ = sender.send(res);
                    }
                }
            })
            .map_err(|e| format!("{action_label} failed: {e}"))?;
        rx.await
            .map_err(|_| format!("{action_label} channel closed"))?
    }

    #[cfg(target_os = "windows")]
    pub async fn go_back(child: &Webview<Wry>) -> Result<bool, String> {
        step_windows_history(child, false).await
    }

    #[cfg(target_os = "windows")]
    pub async fn go_forward(child: &Webview<Wry>) -> Result<bool, String> {
        step_windows_history(child, true).await
    }

    #[cfg(not(target_os = "windows"))]
    fn tab_from_webview(child: &Webview<Wry>) -> Option<WebTabKey> {
        child
            .label()
            .strip_prefix("ai-web-")
            .and_then(|id| WebTabKey::parse(id).ok())
    }

    #[cfg(not(target_os = "windows"))]
    async fn step_history(child: &Webview<Wry>, forward: bool) -> Result<bool, String> {
        let Some(tab) = tab_from_webview(child) else {
            return Ok(false);
        };
        let app = child.app_handle().clone();
        let state = app.state::<WebPanelState>();
        let nav_event = {
            let mut guard = state
                .inner
                .lock()
                .map_err(|_| "Web panel mutex poisoned".to_string())?;
            let next_url = guard.non_linux_nav.get_mut(&tab).and_then(|nav| {
                if forward {
                    nav.step_forward()
                } else {
                    nav.step_back()
                }
            });
            let Some(next_url) = next_url else {
                return Ok(false);
            };
            let (can_back, can_fwd) = guard
                .non_linux_nav
                .get(&tab)
                .map(|n| (n.can_go_back, n.can_go_forward))
                .unwrap_or((false, false));
            if let Some(entry) = guard.views.get_mut(&tab) {
                entry.current_url = Some(next_url.clone());
            }
            let stored_title = guard.views.get(&tab).and_then(|e| e.current_title.as_deref());
            let title = resolve_nav_title(stored_title, &next_url, tab.id());
            WebNavEvent {
                provider: tab.id().to_string(),
                url: next_url,
                title,
                can_go_back: can_back,
                can_go_forward: can_fwd,
            }
        };
        let (script, label) = if forward {
            ("window.history.forward()", "go_forward")
        } else {
            ("window.history.back()", "go_back")
        };
        child
            .eval(script)
            .map_err(|e| format!("{label} eval failed: {e}"))?;
        emit_to_main(&app, "td-ai-web-nav", nav_event);
        Ok(true)
    }

    #[cfg(not(target_os = "windows"))]
    pub async fn go_back(child: &Webview<Wry>) -> Result<bool, String> {
        step_history(child, false).await
    }

    #[cfg(not(target_os = "windows"))]
    pub async fn go_forward(child: &Webview<Wry>) -> Result<bool, String> {
        step_history(child, true).await
    }

    pub fn dock_out_pip(
        app: &AppHandle<Wry>,
        shared: Arc<Mutex<WebManagerState>>,
        child: &Webview<Wry>,
        tab: &WebTabKey,
        pip_title: &str,
        always_on_top: bool,
    ) -> impl std::future::Future<Output = Result<(), String>> + Send {
        let app = app.clone();
        let child = child.clone();
        let tab = tab.clone();
        let pip_title = pip_title.to_string();
        async move {
            let (existing_lbl, prev_orphan_lbl, pip_win_label) = {
                let mut guard = shared
                    .lock()
                    .map_err(|_| "Web panel mutex poisoned".to_string())?;
                if guard.pip_tab.as_ref() == Some(&tab) {
                    if let Some(ref lbl) = guard.non_linux_pip_win {
                        (Some(lbl.clone()), None, String::new())
                    } else {
                        guard.pip_seq = guard.pip_seq.wrapping_add(1);
                        (None, None, format!("ai-web-pip-{}", guard.pip_seq))
                    }
                } else {
                    let prev = guard.non_linux_pip_win.take();
                    guard.pip_seq = guard.pip_seq.wrapping_add(1);
                    (None, prev, format!("ai-web-pip-{}", guard.pip_seq))
                }
            };

            if let Some(lbl) = existing_lbl {
                if let Some(win) = app.get_window(&lbl) {
                    let _ = win.set_always_on_top(always_on_top);
                    let _ = win.unminimize();
                    let _ = win.show();
                    let _ = win.set_focus();
                    return Ok(());
                }
            }

            if let Some(old) = prev_orphan_lbl {
                if let Some(win) = app.get_window(&old) {
                    let _ = win.destroy();
                }
            }

            let pip_win_label = if pip_win_label.is_empty() {
                let mut guard = shared
                    .lock()
                    .map_err(|_| "Web panel mutex poisoned".to_string())?;
                guard.pip_seq = guard.pip_seq.wrapping_add(1);
                format!("ai-web-pip-{}", guard.pip_seq)
            } else {
                pip_win_label
            };

            let pip_win = tauri::window::WindowBuilder::new(&app, pip_win_label.as_str())
                .title(pip_title.as_str())
                .inner_size(480.0, 290.0)
                .min_inner_size(280.0, 180.0)
                .resizable(true)
                .decorations(true)
                .always_on_top(always_on_top)
                .build()
                .map_err(|e| format!("Failed to create PiP window: {e}"))?;

            if let Err(e) = child.reparent(&pip_win) {
                let _ = pip_win.destroy();
                return Err(format!("Failed to reparent webview into PiP window: {e}"));
            }

            if let Ok(phys) = pip_win.inner_size() {
                if phys.width > 0 && phys.height > 0 {
                    let _ = child.set_bounds(tauri::Rect {
                        position: tauri::PhysicalPosition::new(0i32, 0i32).into(),
                        size: tauri::Size::Physical(phys),
                    });
                }
            }
            if let Err(e) = child.show() {
                if let Some(main_win) = app.get_window("main") {
                    let _ = child.reparent(&main_win);
                }
                let _ = pip_win.destroy();
                return Err(format!("Failed to show PiP webview: {e}"));
            }

            {
                let mut guard = shared
                    .lock()
                    .map_err(|_| "Web panel mutex poisoned".to_string())?;
                guard.non_linux_pip_win = Some(pip_win_label.clone());
            }

            let child_ev = child.clone();
            let shared_ev = shared.clone();
            let pip_lbl_ev = pip_win_label.clone();
            let app_ev = app.clone();
            let tab_id = tab.id().to_string();
            pip_win.on_window_event(move |event| match event {
                tauri::WindowEvent::Resized(phys)
                | tauri::WindowEvent::ScaleFactorChanged {
                    new_inner_size: phys, ..
                } => {
                    if phys.width > 0
                        && phys.height > 0
                        && shared_ev.lock().ok().is_some_and(|g| {
                            g.non_linux_pip_win.as_deref() == Some(pip_lbl_ev.as_str())
                        })
                    {
                        let _ = child_ev.set_bounds(tauri::Rect {
                            position: tauri::PhysicalPosition::new(0i32, 0i32).into(),
                            size: tauri::Size::Physical(*phys),
                        });
                    }
                }
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    let app_inner = app_ev.clone();
                    let id = tab_id.clone();
                    tauri::async_runtime::spawn(async move {
                        let state = app_inner.state::<WebPanelState>();
                        let _ = set_pip(&app_inner, &state, &id, false).await;
                    });
                }
                _ => {}
            });

            let _ = pip_win.show();
            let _ = pip_win.set_focus();
            Ok(())
        }
    }

    pub fn dock_in_pip(
        app: &AppHandle<Wry>,
        shared: Arc<Mutex<WebManagerState>>,
        child: &Webview<Wry>,
        _tab: &WebTabKey,
        should_show: bool,
        bounds: Option<WebBounds>,
    ) -> impl std::future::Future<Output = Result<(), String>> + Send {
        let app = app.clone();
        let child = child.clone();
        async move {
            let pip_win_label = shared
                .lock()
                .ok()
                .and_then(|mut g| g.non_linux_pip_win.take());

            if let Some(main_win) = app.get_window("main") {
                if let Err(e) = child.reparent(&main_win) {
                    if let Some(lbl) = pip_win_label {
                        if let Ok(mut g) = shared.lock() {
                            g.non_linux_pip_win = Some(lbl);
                        }
                    }
                    return Err(format!("Failed to return webview to main window: {e}"));
                }
                if should_show {
                    if let Some(b) = bounds {
                        set_bounds(&child, b)?;
                    }
                    child
                        .show()
                        .map_err(|e| format!("Failed to show docked webview: {e}"))?;
                } else {
                    let _ = child.hide();
                }
            }

            if let Some(lbl) = pip_win_label {
                if let Some(pip_win) = app.get_window(&lbl) {
                    let _ = pip_win.destroy();
                }
            }

            Ok(())
        }
    }

    pub async fn read_clipboard(_app: &AppHandle<Wry>, _want_image: bool) -> Result<ClipboardSnapshot, String> {
        Ok(ClipboardSnapshot::default())
    }

    pub async fn diag_info(
        _app: &AppHandle<Wry>,
        child: Option<&Webview<Wry>>,
    ) -> (bool, Option<(i32, i32, i32, i32)>, Option<String>) {
        (true, None, child.and_then(|w| w.url().ok().map(|u| u.to_string())))
    }

    pub fn strategy_name() -> &'static str {
        "tauri-child-webview"
    }
}

pub fn init_linux_host<R: Runtime>(app: &AppHandle<R>) {
    let _ = platform::init_host(app);
}

pub async fn open_or_focus(
    app: &AppHandle<tauri::Wry>,
    state: &WebPanelState,
    provider_raw: &str,
    custom_url: Option<String>,
    bounds: WebBounds,
    visible: bool,
    extra_domains: Option<Vec<String>>,
) -> Result<(), String> {
    let tab = WebTabKey::parse(provider_raw)?;
    let normalized_custom_url = custom_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let url = validate_tab_url(&tab, normalized_custom_url.as_deref())?;
    let custom_host = if tab.is_browser() {
        None
    } else {
        normalized_custom_url
            .as_ref()
            .and_then(|_| url.host_str().map(str::to_string))
    };

    if let Some(domains) = extra_domains {
        let _ = set_extra_domains(state, domains);
    }

    let main_win = app
        .get_window("main")
        .ok_or_else(|| "Main window not found".to_string())?;

    let mut existing_label: Option<String>;
    let prev_to_hide: Option<String>;
    let mut url_changed = false;
    {
        let mut guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
        guard
            .last_open
            .insert(tab.clone(), (normalized_custom_url.clone(), bounds));
        let pip_ref = guard.pip_tab.as_ref();
        prev_to_hide = guard.active.as_ref().and_then(|prev| {
            if prev != &tab && pip_ref != Some(prev) {
                guard.views.get(prev).map(|e| e.webview_label.clone())
            } else {
                None
            }
        });
        if let Some(entry) = guard.views.get(&tab) {
            url_changed = !tab.is_browser() && entry.custom_url != normalized_custom_url;
            existing_label = Some(entry.webview_label.clone());
        } else {
            existing_label = None;
        }
    }

    if let Some(prev_lbl) = prev_to_hide {
        if let Some(prev_wv) = app.get_webview(&prev_lbl) {
            let _ = platform::set_visible(&prev_wv, false, None);
        }
    }

    if url_changed {
        close_provider_or_all(app, state, Some(tab.id())).await?;
        existing_label = None;
    }

    if let Some(lbl) = existing_label {
        if let Some(wv) = app.get_webview(&lbl) {
            let is_this_pip = {
                let mut guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
                if let Some(entry) = guard.views.get_mut(&tab) {
                    entry.bounds = bounds;
                }
                guard.active = Some(tab.clone());
                guard.visible = visible;
                guard.pip_tab.as_ref() == Some(&tab)
            };
            if !is_this_pip {
                platform::set_bounds(&wv, bounds)?;
                platform::set_visible(&wv, visible, Some(bounds))?;
            }
            platform::emit_existing_status(app, &state.inner, &wv, &tab);
            return Ok(());
        } else {
            let mut guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
            guard.views.remove(&tab);
        }
    }

    let label = label_for(&tab);
    let data_dir = tab_data_dir(app, &tab)?;

    let (x, y, w, h) = bounds.sanitized();

    #[cfg(target_os = "linux")]
    let builder = tauri::webview::WebviewBuilder::new(
        &label,
        WebviewUrl::External(Url::parse("about:blank").unwrap()),
    )
    .data_directory(data_dir.clone());

    #[cfg(not(target_os = "linux"))]
    let builder = {
        let nav_app = app.clone();
        let nav_shared = state.inner.clone();
        let nav_tab = tab.clone();
        let nav_custom_host = custom_host.clone();
        let pop_app = app.clone();
        let pop_shared = state.inner.clone();
        let pop_tab = tab.clone();
        let pop_custom_host = custom_host.clone();
        let load_app = app.clone();
        let load_shared = state.inner.clone();
        let load_tab = tab.clone();
        let title_app = app.clone();
        let title_shared = state.inner.clone();
        let title_tab = tab.clone();
        tauri::webview::WebviewBuilder::new(&label, WebviewUrl::External(url.clone()))
            .data_directory(data_dir.clone())
            .on_navigation(move |nav_url| {
                let extra = extra_domains_snapshot(&nav_shared);
                match decide_navigation_policy(
                    &nav_tab,
                    nav_custom_host.as_deref(),
                    &extra,
                    &NavPolicyInput {
                        url: nav_url,
                        is_main_frame: true,
                        is_redirect: false,
                        is_user_gesture: true,
                        redirect_chain_started_allowed: true,
                        is_popup: false,
                    },
                ) {
                    NavDecision::Allow => true,
                    NavDecision::OpenExternal { host, url } => {
                        open_external_deduped(&nav_app, &nav_shared, &nav_tab, &host, &url, "main");
                        false
                    }
                    NavDecision::Block { reason } => {
                        record_diag(
                            &nav_shared,
                            NewDiagEvent {
                                provider: &nav_tab,
                                kind: "blocked_nav",
                                raw_url: nav_url.as_str(),
                                frame_type: "main",
                                user_initiated: false,
                                redirect: false,
                                detail: reason,
                            },
                        );
                        false
                    }
                }
            })
            .on_new_window(move |pop_url, _features| {
                let extra = extra_domains_snapshot(&pop_shared);
                match decide_popup_policy(
                    &pop_tab,
                    pop_custom_host.as_deref(),
                    &extra,
                    Some(&pop_url),
                    true,
                ) {
                    PopupDecision::AllowRelated => tauri::webview::NewWindowResponse::Allow,
                    PopupDecision::OpenExternal { host, url } => {
                        open_external_deduped(&pop_app, &pop_shared, &pop_tab, &host, &url, "popup");
                        tauri::webview::NewWindowResponse::Deny
                    }
                    PopupDecision::Block { reason } => {
                        record_diag(
                            &pop_shared,
                            NewDiagEvent {
                                provider: &pop_tab,
                                kind: "popup_blocked",
                                raw_url: pop_url.as_str(),
                                frame_type: "popup",
                                user_initiated: false,
                                redirect: false,
                                detail: reason,
                            },
                        );
                        tauri::webview::NewWindowResponse::Deny
                    }
                }
            })
            .on_page_load(move |wv, payload| {
                platform::handle_page_load(
                    &load_app,
                    &load_shared,
                    &load_tab,
                    &wv,
                    payload.event(),
                    payload.url().as_str().to_string(),
                );
            })
            .on_document_title_changed(move |wv, title| {
                platform::handle_title_changed(&title_app, &title_shared, &title_tab, &wv, title);
            })
    };

    let child = main_win
        .add_child(
            builder,
            LogicalPosition::new(x, y),
            LogicalSize::new(w, h),
        )
        .map_err(|e| format!("Failed to create child webview: {e}"))?;

    platform::attach_child(&main_win, &child, bounds, visible).await?;

    {
        let mut guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
        #[cfg(not(target_os = "linux"))]
        guard.non_linux_nav.remove(&tab);
        guard.views.insert(
            tab.clone(),
            ManagedWebview {
                webview_label: label,
                custom_url: normalized_custom_url,
                bounds,
                current_url: Some(url.as_str().to_string()),
                current_title: None,
            },
        );
        guard.active = Some(tab.clone());
        guard.visible = visible;
    }

    platform::configure_and_load_child(
        app,
        state.inner.clone(),
        &child,
        tab,
        data_dir,
        url,
        custom_host,
    )?;
    Ok(())
}

pub async fn recreate_provider(
    app: &AppHandle<tauri::Wry>,
    state: &WebPanelState,
    provider: WebTabKey,
) -> Result<(), String> {
    let (custom_url, bounds, visible) = {
        let guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
        let (cu, b) = guard
            .last_open
            .get(&provider)
            .cloned()
            .unwrap_or((None, WebBounds { x: 0.0, y: 0.0, width: 400.0, height: 600.0 }));
        let vis = guard.active.as_ref() == Some(&provider) && guard.visible;
        (cu, b, vis)
    };
    close_provider_or_all(app, state, Some(provider.id())).await?;
    open_or_focus(app, state, provider.id(), custom_url, bounds, visible, None).await
}

pub async fn retry_provider(
    app: &AppHandle<tauri::Wry>,
    state: &WebPanelState,
    provider_raw: &str,
    custom_url: Option<String>,
    bounds: WebBounds,
    visible: bool,
    extra_domains: Option<Vec<String>>,
) -> Result<(), String> {
    let tab = WebTabKey::parse(provider_raw)?;
    if let Ok(mut guard) = state.inner.lock() {
        guard.crash_counts.remove(&tab);
    }
    close_provider_or_all(app, state, Some(tab.id())).await?;
    open_or_focus(
        app,
        state,
        tab.id(),
        custom_url,
        bounds,
        visible,
        extra_domains,
    )
    .await
}

pub fn set_bounds(app: &AppHandle<tauri::Wry>, state: &WebPanelState, bounds: WebBounds) -> Result<(), String> {
    let mut guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
    let Some(active) = guard.active.clone() else {
        return Ok(());
    };
    let is_pip = guard.pip_tab.as_ref() == Some(&active);
    let label = match guard.views.get_mut(&active) {
        Some(entry) => {
            entry.bounds = bounds;
            entry.webview_label.clone()
        }
        None => return Ok(()),
    };
    drop(guard);
    if is_pip {
        return Ok(());
    }
    if let Some(wv) = app.get_webview(&label) {
        platform::set_bounds(&wv, bounds)?;
    }
    Ok(())
}

pub fn set_visible(app: &AppHandle<tauri::Wry>, state: &WebPanelState, visible: bool) -> Result<(), String> {
    let mut guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
    guard.visible = visible;
    if guard.active.is_some() && guard.active == guard.pip_tab {
        return Ok(());
    }
    let active_info = guard
        .active
        .as_ref()
        .and_then(|p| guard.views.get(p).map(|e| (e.webview_label.clone(), e.bounds)));
    drop(guard);
    if let Some((label, bounds)) = active_info {
        if let Some(wv) = app.get_webview(&label) {
            platform::set_visible(&wv, visible, Some(bounds))?;
        }
    }
    Ok(())
}

pub async fn close_provider_or_all(
    app: &AppHandle<tauri::Wry>,
    state: &WebPanelState,
    provider_raw: Option<&str>,
) -> Result<(), String> {
    let target = match provider_raw {
        Some(raw) => Some(WebTabKey::parse(raw)?),
        None => None,
    };
    if let Some(ref p) = target {
        let is_pip = {
            let guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
            guard.pip_tab.as_ref() == Some(p)
        };
        if is_pip {
            let _ = Box::pin(set_pip(app, state, p.id(), false)).await?;
        }
    }
    let mut labels = Vec::new();
    {
        let mut guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
        match target {
            Some(p) => {
                if let Some(entry) = guard.views.remove(&p) {
                    labels.push(entry.webview_label);
                }
                #[cfg(not(target_os = "linux"))]
                guard.non_linux_nav.remove(&p);
                if guard.active.as_ref() == Some(&p) {
                    guard.active = None;
                    guard.visible = false;
                }
            }
            None => {
                let pip_tab = guard.pip_tab.clone();
                let keys_to_remove: Vec<WebTabKey> = guard
                    .views
                    .keys()
                    .filter(|k| pip_tab.as_ref() != Some(*k))
                    .cloned()
                    .collect();
                for k in keys_to_remove {
                    if let Some(entry) = guard.views.remove(&k) {
                        labels.push(entry.webview_label);
                    }
                    #[cfg(not(target_os = "linux"))]
                    guard.non_linux_nav.remove(&k);
                }
                guard.active = None;
                guard.visible = false;
            }
        }
    }
    for lbl in labels {
        if let Some(wv) = app.get_webview(&lbl) {
            platform::detach_and_close(wv).await?;
        }
    }
    Ok(())
}

pub async fn clear_data(
    app: &AppHandle<tauri::Wry>,
    state: &WebPanelState,
    provider_raw: Option<&str>,
) -> Result<(), String> {
    if provider_raw.is_none() {
        let pip_id = {
            let guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
            guard.pip_tab.as_ref().map(|t| t.id().to_string())
        };
        if let Some(id) = pip_id {
            let _ = Box::pin(set_pip(app, state, &id, false)).await?;
        }
    }

    let targets: Vec<WebTabKey> = match provider_raw {
        Some(raw) => vec![WebTabKey::parse(raw)?],
        None => {
            let mut list = vec![
                WebTabKey::Provider(WebProvider::Chatgpt),
                WebTabKey::Provider(WebProvider::Claude),
                WebTabKey::Provider(WebProvider::Gemini),
            ];
            let guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
            for k in guard.views.keys() {
                if !list.contains(k) {
                    list.push(k.clone());
                }
            }
            list
        }
    };

    // Flush WebsiteDataManager + cookies on any live webviews before closing them.
    let live_labels: Vec<String> = {
        let mut guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
        for p in &targets {
            guard.crash_counts.remove(p);
        }
        targets
            .iter()
            .filter_map(|p| guard.views.get(p).map(|e| e.webview_label.clone()))
            .collect()
    };
    for lbl in live_labels {
        if let Some(wv) = app.get_webview(&lbl) {
            platform::clear_webview_data(&wv).await;
        }
    }

    close_provider_or_all(app, state, provider_raw).await?;

    let mut dir_names: Vec<String> = Vec::new();
    for p in &targets {
        if p.is_browser() && provider_raw.is_some() {
            let other_browser_open = {
                let guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
                guard.views.keys().any(|k| k.is_browser())
            };
            if other_browser_open {
                continue;
            }
        }
        let name = p.data_dir_name().to_string();
        if !dir_names.contains(&name) {
            dir_names.push(name);
        }
    }

    for name in dir_names {
        let dir = app
            .path()
            .app_local_data_dir()
            .map_err(|e| format!("Failed to resolve local data dir: {e}"))?
            .join("ai-web")
            .join(&name);
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| format!("Failed to clear {name}: {e}"))?;
        }
    }
    emit_to_main(
        app,
        "td-ai-web-cleared",
        WebClearedEvent {
            provider: provider_raw.map(|s| s.to_ascii_lowercase()),
        },
    );
    Ok(())
}

pub fn navigate(
    app: &AppHandle<tauri::Wry>,
    state: &WebPanelState,
    provider_raw: &str,
    url_raw: &str,
) -> Result<(), String> {
    let tab = WebTabKey::parse(provider_raw)?;
    let url = validate_tab_url(&tab, Some(url_raw))?;
    let label = {
        let mut guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
        let Some(entry) = guard.views.get_mut(&tab) else {
            return Err(format!("Web view {} is not open", tab.id()));
        };
        entry.custom_url = Some(url.as_str().to_string());
        entry.current_url = Some(url.as_str().to_string());
        entry.webview_label.clone()
    };
    let wv = app
        .get_webview(&label)
        .ok_or_else(|| "Web view handle missing".to_string())?;
    platform::navigate(&wv, url.as_str())
}

pub async fn go_back(
    app: &AppHandle<tauri::Wry>,
    state: &WebPanelState,
    provider_raw: &str,
) -> Result<bool, String> {
    let tab = WebTabKey::parse(provider_raw)?;
    let label = {
        let guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
        guard
            .views
            .get(&tab)
            .map(|e| e.webview_label.clone())
            .ok_or_else(|| format!("Web view {} is not open", tab.id()))?
    };
    let wv = app
        .get_webview(&label)
        .ok_or_else(|| "Web view handle missing".to_string())?;
    platform::go_back(&wv).await
}

pub async fn go_forward(
    app: &AppHandle<tauri::Wry>,
    state: &WebPanelState,
    provider_raw: &str,
) -> Result<bool, String> {
    let tab = WebTabKey::parse(provider_raw)?;
    let label = {
        let guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
        guard
            .views
            .get(&tab)
            .map(|e| e.webview_label.clone())
            .ok_or_else(|| format!("Web view {} is not open", tab.id()))?
    };
    let wv = app
        .get_webview(&label)
        .ok_or_else(|| "Web view handle missing".to_string())?;
    platform::go_forward(&wv).await
}

pub fn get_pip_state(state: &WebPanelState) -> Result<WebPipState, String> {
    let guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
    Ok(build_pip_state(&guard))
}

pub async fn set_pip(
    app: &AppHandle<tauri::Wry>,
    state: &WebPanelState,
    provider_raw: &str,
    enabled: bool,
) -> Result<WebPipState, String> {
    let tab = WebTabKey::parse(provider_raw)?;
    if !enabled {
        let (label, should_show, bounds) = {
            let guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
            if guard.pip_tab.as_ref() != Some(&tab) {
                return Ok(build_pip_state(&guard));
            }
            let lbl = guard.views.get(&tab).map(|e| e.webview_label.clone());
            let show = guard.active.as_ref() == Some(&tab) && guard.visible;
            let b = guard.views.get(&tab).map(|e| e.bounds);
            (lbl, show, b)
        };
        if let Some(lbl) = label {
            let fut = app
                .get_webview(&lbl)
                .map(|wv| platform::dock_in_pip(app, state.inner.clone(), &wv, &tab, should_show, bounds));
            if let Some(f) = fut {
                f.await?;
            }
        }
        let pip_state = {
            let mut guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
            if guard.pip_tab.as_ref() == Some(&tab) {
                guard.pip_tab = None;
            }
            build_pip_state(&guard)
        };
        emit_pip_state(app, &pip_state);
        return Ok(pip_state);
    }

    let prev_pip = {
        let guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
        if guard.pip_tab.as_ref() == Some(&tab) {
            None
        } else {
            guard.pip_tab.clone()
        }
    };
    if let Some(prev) = prev_pip {
        let _ = Box::pin(set_pip(app, state, prev.id(), false)).await?;
    }

    let (label, pip_title, always_on_top) = {
        let mut guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
        let Some(entry) = guard.views.get(&tab) else {
            return Err(format!("Open {} before entering Picture-in-Picture", tab.id()));
        };
        let label = entry.webview_label.clone();
        let title = entry
            .current_title
            .clone()
            .filter(|t| !t.trim().is_empty())
            .or_else(|| {
                entry
                    .current_url
                    .as_deref()
                    .or(entry.custom_url.as_deref())
                    .and_then(|u| Url::parse(u).ok())
                    .and_then(|p| p.host_str().map(str::to_string))
            })
            .unwrap_or_else(|| tab.id().to_string());
        guard.pip_always_on_top = true;
        (label, title, guard.pip_always_on_top)
    };

    let fut = {
        let wv = app
            .get_webview(&label)
            .ok_or_else(|| "Web view handle missing".to_string())?;
        platform::dock_out_pip(app, state.inner.clone(), &wv, &tab, &pip_title, always_on_top)
    };
    fut.await?;

    let pip_state = {
        let mut guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
        guard.pip_tab = Some(tab);
        build_pip_state(&guard)
    };
    emit_pip_state(app, &pip_state);
    Ok(pip_state)
}

async fn run_isolated_extract(
    app: &AppHandle<tauri::Wry>,
    state: &WebPanelState,
    provider_raw: &str,
    js_fn: &str,
) -> Result<WebExtractResponse, String> {
    let tab = WebTabKey::parse(provider_raw)?;
    if !platform::supports_isolated_world() {
        return Ok(WebExtractResponse {
            provider: tab.id().to_string(),
            ok: false,
            error_code: Some("isolated_world_unsupported".into()),
            markdown: String::new(),
            images: Vec::new(),
            diagnostics: None,
        });
    }
    let (label, custom_host, req_id, rx) = {
        let mut guard = state
            .inner
            .lock()
            .map_err(|_| "Web panel mutex poisoned".to_string())?;
        let Some(entry) = guard.views.get(&tab) else {
            return Ok(WebExtractResponse {
                provider: tab.id().to_string(),
                ok: false,
                error_code: Some("webview_not_open".into()),
                markdown: String::new(),
                images: Vec::new(),
                diagnostics: None,
            });
        };
        let label = entry.webview_label.clone();
        let custom_host = if tab.is_browser() {
            None
        } else {
            entry
                .custom_url
                .as_deref()
                .and_then(|u| Url::parse(u).ok())
                .and_then(|p| p.host_str().map(|h| h.to_string()))
        };
        guard.req_seq = guard.req_seq.wrapping_add(1);
        let req_id = format!("req_{}_{}", tab.id(), guard.req_seq);
        let (tx, rx) = tokio::sync::oneshot::channel();
        guard.extract_waiters.insert(req_id.clone(), tx);
        (label, custom_host, req_id, rx)
    };

    let Some(wv) = app.get_webview(&label) else {
        if let Ok(mut guard) = state.inner.lock() {
            guard.extract_waiters.remove(&req_id);
        }
        return Ok(WebExtractResponse {
            provider: tab.id().to_string(),
            ok: false,
            error_code: Some("webview_not_open".into()),
            markdown: String::new(),
            images: Vec::new(),
            diagnostics: None,
        });
    };

    if let Ok(cur) = wv.url() {
        if !is_inline_host_allowed(&tab, custom_host.as_deref(), cur.as_str()) {
            if let Ok(mut guard) = state.inner.lock() {
                guard.extract_waiters.remove(&req_id);
            }
            return Ok(WebExtractResponse {
                provider: tab.id().to_string(),
                ok: false,
                error_code: Some("not_on_provider_page".into()),
                markdown: String::new(),
                images: Vec::new(),
                diagnostics: None,
            });
        }
    }

    let req_json = serde_json::to_string(&req_id).map_err(|e| format!("{e}"))?;
    let script = format!(
        "if (typeof globalThis.{js_fn} === 'function') globalThis.{js_fn}({req_json});"
    );
    if let Err(err) = platform::eval_in_world(&wv, INLINE_WORLD_NAME, &script) {
        if let Ok(mut guard) = state.inner.lock() {
            guard.extract_waiters.remove(&req_id);
        }
        return Err(err);
    }

    match tokio::time::timeout(std::time::Duration::from_secs(10), rx).await {
        Ok(Ok(resp)) => Ok(resp),
        Ok(Err(_)) => Ok(WebExtractResponse {
            provider: tab.id().to_string(),
            ok: false,
            error_code: Some("extraction_channel_closed".into()),
            markdown: String::new(),
            images: Vec::new(),
            diagnostics: None,
        }),
        Err(_) => {
            if let Ok(mut guard) = state.inner.lock() {
                guard.extract_waiters.remove(&req_id);
            }
            Ok(WebExtractResponse {
                provider: tab.id().to_string(),
                ok: false,
                error_code: Some("extraction_timed_out".into()),
                markdown: String::new(),
                images: Vec::new(),
                diagnostics: None,
            })
        }
    }
}

pub async fn extract_last_reply(
    app: &AppHandle<tauri::Wry>,
    state: &WebPanelState,
    provider_raw: &str,
) -> Result<WebExtractResponse, String> {
    run_isolated_extract(app, state, provider_raw, "__tdExtractLastReply").await
}

pub async fn extract_selection(
    app: &AppHandle<tauri::Wry>,
    state: &WebPanelState,
    provider_raw: &str,
) -> Result<WebExtractResponse, String> {
    run_isolated_extract(app, state, provider_raw, "__tdExtractSelection").await
}

pub async fn collect_reply_images(
    app: &AppHandle<tauri::Wry>,
    state: &WebPanelState,
    provider_raw: &str,
) -> Result<WebExtractResponse, String> {
    run_isolated_extract(app, state, provider_raw, "__tdCollectLastReplyImages").await
}

pub async fn fill_composer(
    app: &AppHandle<tauri::Wry>,
    state: &WebPanelState,
    provider_raw: &str,
    text: String,
) -> Result<WebFillComposerResponse, String> {
    let tab = WebTabKey::parse(provider_raw)?;
    if !platform::supports_isolated_world() {
        return Ok(WebFillComposerResponse {
            provider: tab.id().to_string(),
            ok: false,
            error_code: Some("isolated_world_unsupported".into()),
            selector: None,
        });
    }
    let (label, custom_host, req_id, rx) = {
        let mut guard = state
            .inner
            .lock()
            .map_err(|_| "Web panel mutex poisoned".to_string())?;
        let Some(entry) = guard.views.get(&tab) else {
            return Ok(WebFillComposerResponse {
                provider: tab.id().to_string(),
                ok: false,
                error_code: Some("webview_not_open".into()),
                selector: None,
            });
        };
        let label = entry.webview_label.clone();
        let custom_host = if tab.is_browser() {
            None
        } else {
            entry
                .custom_url
                .as_deref()
                .and_then(|u| Url::parse(u).ok())
                .and_then(|p| p.host_str().map(|h| h.to_string()))
        };
        guard.req_seq = guard.req_seq.wrapping_add(1);
        let req_id = format!("fill_{}_{}", tab.id(), guard.req_seq);
        let (tx, rx) = tokio::sync::oneshot::channel();
        guard.fill_waiters.insert(req_id.clone(), tx);
        (label, custom_host, req_id, rx)
    };

    let Some(wv) = app.get_webview(&label) else {
        if let Ok(mut guard) = state.inner.lock() {
            guard.fill_waiters.remove(&req_id);
        }
        return Ok(WebFillComposerResponse {
            provider: tab.id().to_string(),
            ok: false,
            error_code: Some("webview_not_open".into()),
            selector: None,
        });
    };

    if let Ok(cur) = wv.url() {
        if !is_inline_host_allowed(&tab, custom_host.as_deref(), cur.as_str()) {
            if let Ok(mut guard) = state.inner.lock() {
                guard.fill_waiters.remove(&req_id);
            }
            return Ok(WebFillComposerResponse {
                provider: tab.id().to_string(),
                ok: false,
                error_code: Some("not_on_provider_page".into()),
                selector: None,
            });
        }
    }

    let req_json = serde_json::to_string(&req_id).map_err(|e| format!("{e}"))?;
    let text_json = serde_json::to_string(&text).map_err(|e| format!("{e}"))?;
    let script = format!(
        "if (typeof globalThis.__tdFillComposer === 'function') globalThis.__tdFillComposer({req_json}, {text_json});"
    );
    if let Err(err) = platform::eval_in_world(&wv, INLINE_WORLD_NAME, &script) {
        if let Ok(mut guard) = state.inner.lock() {
            guard.fill_waiters.remove(&req_id);
        }
        return Err(err);
    }

    match tokio::time::timeout(std::time::Duration::from_secs(5), rx).await {
        Ok(Ok(resp)) => Ok(resp),
        _ => {
            if let Ok(mut guard) = state.inner.lock() {
                guard.fill_waiters.remove(&req_id);
            }
            Ok(WebFillComposerResponse {
                provider: tab.id().to_string(),
                ok: false,
                error_code: Some("composer_timed_out".into()),
                selector: None,
            })
        }
    }
}

pub async fn eval_active(
    app: &AppHandle<tauri::Wry>,
    state: &WebPanelState,
    script: String,
) -> Result<String, String> {
    let label = {
        let guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
        let active = guard
            .active
            .as_ref()
            .ok_or_else(|| "No active web AI view".to_string())?;
        guard
            .views
            .get(active)
            .map(|e| e.webview_label.clone())
            .ok_or_else(|| "Active web AI view is not open".to_string())?
    };
    let wv = app
        .get_webview(&label)
        .ok_or_else(|| "Web AI view handle missing".to_string())?;
    platform::eval_js(&wv, script).await
}

pub fn reload_active(app: &AppHandle<tauri::Wry>, state: &WebPanelState) -> Result<(), String> {
    let label = {
        let guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
        let active = guard
            .active
            .as_ref()
            .ok_or_else(|| "No active web AI view".to_string())?;
        guard
            .views
            .get(active)
            .map(|e| e.webview_label.clone())
            .ok_or_else(|| "Active web AI view is not open".to_string())?
    };
    let wv = app
        .get_webview(&label)
        .ok_or_else(|| "Web AI view handle missing".to_string())?;
    platform::reload(&wv)
}

pub async fn read_clipboard(app: &AppHandle<tauri::Wry>, want_image: bool) -> Result<ClipboardSnapshot, String> {
    platform::read_clipboard(app, want_image).await
}

pub async fn diag(app: &AppHandle<tauri::Wry>, state: &WebPanelState) -> Result<WebDiag, String> {
    let (active_provider, loaded_providers, visible, active_label) = {
        let guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
        (
            guard.active.as_ref().map(|p| p.id().to_string()),
            guard.views.keys().map(|p| p.id().to_string()).collect(),
            guard.visible,
            guard
                .active
                .as_ref()
                .and_then(|p| guard.views.get(p).map(|e| e.webview_label.clone())),
        )
    };

    let child = active_label.as_deref().and_then(|lbl| app.get_webview(lbl));
    let (container_ok, child_allocation, current_url) = platform::diag_info(app, child.as_ref()).await;
    let session_type = std::env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "unknown".into());
    Ok(WebDiag {
        strategy: platform::strategy_name().into(),
        session_type,
        active_provider,
        loaded_providers,
        visible,
        container_ok,
        child_allocation,
        current_url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_provider_urls() {
        assert!(validate_provider_url(WebProvider::Chatgpt, None).is_ok());
        assert!(validate_provider_url(WebProvider::Claude, Some("https://claude.ai/new")).is_ok());
        assert!(validate_provider_url(WebProvider::Gemini, Some("http://gemini.google.com")).is_err());
        assert!(validate_provider_url(WebProvider::Chatgpt, Some("javascript:alert(1)")).is_err());
    }

    #[test]
    fn enforces_navigation_allowlist() {
        let decide = |p: WebProvider, custom: Option<&str>, u: &str| {
            let parsed = Url::parse(u).unwrap();
            let tab = WebTabKey::Provider(p);
            decide_navigation_policy(
                &tab,
                custom,
                &[],
                &NavPolicyInput {
                    url: &parsed,
                    is_main_frame: true,
                    is_redirect: false,
                    is_user_gesture: false,
                    redirect_chain_started_allowed: true,
                    is_popup: false,
                },
            )
        };
        assert_eq!(
            decide(WebProvider::Chatgpt, None, "https://chatgpt.com/c/123"),
            NavDecision::Allow
        );
        assert_eq!(
            decide(WebProvider::Chatgpt, None, "https://auth.openai.com/authorize"),
            NavDecision::Allow
        );
        assert_eq!(
            decide(WebProvider::Claude, None, "https://accounts.google.co.in/accounts/SetSID"),
            NavDecision::Allow
        );
        assert!(matches!(
            decide(WebProvider::Chatgpt, None, "https://evil.example.com/phish"),
            NavDecision::Block { .. }
        ));
        assert!(matches!(
            decide(WebProvider::Claude, None, "http://claude.ai"),
            NavDecision::Block { .. }
        ));
        assert_eq!(
            decide(
                WebProvider::Chatgpt,
                Some("mirror.example.edu"),
                "https://mirror.example.edu/chat"
            ),
            NavDecision::Allow
        );
    }

    #[test]
    fn detects_auth_popups_only() {
        let claude = WebTabKey::Provider(WebProvider::Claude);
        assert_eq!(
            decide_popup_policy(
                &claude,
                None,
                &[],
                Some(&Url::parse("https://accounts.google.com/o/oauth2/v2/auth").unwrap()),
                false
            ),
            PopupDecision::AllowRelated
        );
        assert!(matches!(
            decide_popup_policy(
                &claude,
                None,
                &[],
                Some(&Url::parse("https://docs.python.org/3/").unwrap()),
                false
            ),
            PopupDecision::Block { .. }
        ));
    }

    #[test]
    fn decodes_utf8_and_utf16_clipboard_html() {
        assert_eq!(decode_clipboard_html(b"<p>Hi</p>\0").as_deref(), Some("<p>Hi</p>"));
        let mut utf16 = vec![0xffu8, 0xfe];
        for ch in "<p>x</p>".encode_utf16() {
            utf16.extend_from_slice(&ch.to_le_bytes());
        }
        assert_eq!(decode_clipboard_html(&utf16).as_deref(), Some("<p>x</p>"));
        assert_eq!(decode_clipboard_html(b"   \0"), None);
    }

    #[test]
    fn non_linux_nav_history_tracks_back_forward_and_truncates() {
        let mut nav = NonLinuxNavState::default();
        nav.record_finished("about:blank");
        assert!(nav.history.is_empty());

        nav.record_finished("https://en.wikipedia.org/wiki/Main_Page");
        assert!(!nav.can_go_back);
        assert!(!nav.can_go_forward);

        nav.record_finished("https://en.wikipedia.org/wiki/Rust");
        assert!(nav.can_go_back);
        assert!(!nav.can_go_forward);

        assert_eq!(
            nav.step_back().as_deref(),
            Some("https://en.wikipedia.org/wiki/Main_Page")
        );
        assert!(!nav.can_go_back);
        assert!(nav.can_go_forward);

        // Revisiting current index on PageLoadEvent::Finished preserves forward stack.
        nav.record_finished("https://en.wikipedia.org/wiki/Main_Page");
        assert!(!nav.can_go_back);
        assert!(nav.can_go_forward);

        assert_eq!(
            nav.step_forward().as_deref(),
            Some("https://en.wikipedia.org/wiki/Rust")
        );
        assert!(nav.can_go_back);
        assert!(!nav.can_go_forward);

        // Step back then navigate to a new page truncates forward branch.
        assert_eq!(
            nav.step_back().as_deref(),
            Some("https://en.wikipedia.org/wiki/Main_Page")
        );
        nav.record_finished("https://en.wikipedia.org/wiki/Tauri");
        assert!(nav.can_go_back);
        assert!(!nav.can_go_forward);
        assert_eq!(
            nav.history,
            vec![
                "https://en.wikipedia.org/wiki/Main_Page",
                "https://en.wikipedia.org/wiki/Tauri",
            ]
        );
    }
}
