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

struct ManagedWebview {
    webview_label: String,
    custom_url: Option<String>,
    bounds: WebBounds,
}

#[derive(Default)]
pub struct WebManagerState {
    views: HashMap<WebProvider, ManagedWebview>,
    last_open: HashMap<WebProvider, (Option<String>, WebBounds)>,
    active: Option<WebProvider>,
    visible: bool,
    extra_domains: Vec<String>,
    inline_config: InlineConfig,
    ping_waiters: HashMap<WebProvider, tokio::sync::oneshot::Sender<SelectorHealthReport>>,
    extract_waiters: HashMap<String, tokio::sync::oneshot::Sender<WebExtractResponse>>,
    fill_waiters: HashMap<String, tokio::sync::oneshot::Sender<WebFillComposerResponse>>,
    req_seq: u64,
    diagnostics: DiagnosticsLog,
    open_dedup: ExternalOpenDedup,
    crash_counts: HashMap<WebProvider, u8>,
}

#[derive(Clone, Default)]
pub struct WebPanelState {
    inner: Arc<Mutex<WebManagerState>>,
}

fn emit_to_main<R: Runtime, S: Serialize + Clone>(app: &AppHandle<R>, event: &str, payload: S) {
    let _ = app.emit_to(EventTarget::webview("main"), event, payload);
}

fn emit_state<R: Runtime>(
    app: &AppHandle<R>,
    provider: WebProvider,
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
    provider: WebProvider,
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
    let provider = WebProvider::parse(provider_raw)?;
    let label = {
        let guard = state
            .inner
            .lock()
            .map_err(|_| "Web panel mutex poisoned".to_string())?;
        guard.views.get(&provider).map(|e| e.webview_label.clone())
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
    let provider = WebProvider::parse(provider_raw)?;
    let (label, rx) = {
        let mut guard = state
            .inner
            .lock()
            .map_err(|_| "Web panel mutex poisoned".to_string())?;
        let Some(lbl) = guard.views.get(&provider).map(|e| e.webview_label.clone()) else {
            return Err(format!(
                "Open {} in the AI panel first to run a live selector health check.",
                provider.id()
            ));
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        guard.ping_waiters.insert(provider, tx);
        (lbl, rx)
    };
    let Some(wv) = app.get_webview(&label) else {
        let mut guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
        guard.ping_waiters.remove(&provider);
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
    provider: WebProvider,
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
    provider: WebProvider,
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
        provider,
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

fn provider_data_dir<R: Runtime>(app: &AppHandle<R>, provider: WebProvider) -> Result<PathBuf, String> {
    let base = app
        .path()
        .app_local_data_dir()
        .map_err(|e| format!("Failed to resolve local data dir: {e}"))?;
    let dir = base.join("ai-web").join(provider.id());
    std::fs::create_dir_all(&dir).map_err(|e| format!("Failed to create web session folder: {e}"))?;
    Ok(dir)
}

fn label_for(provider: WebProvider) -> String {
    format!("ai-web-{}", provider.id())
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

    struct LinuxHost {
        fixed: gtk::Fixed,
        slots: StdHashMap<String, gtk::Box>,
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
            HOST.with(|cell| {
                if let Some(host) = cell.borrow_mut().as_mut() {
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
                }
            });
            let _ = tx.send(());
        });
        let _ = rx.await;
        child.close().map_err(|e| format!("Failed to close webview: {e}"))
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

    pub fn emit_existing_status(app: &AppHandle<Wry>, child: &Webview<Wry>, provider: WebProvider) {
        let app = app.clone();
        let _ = child.with_webview(move |pv| {
            let wv = pv.inner();
            let cur = wv.uri().map(|u| u.to_string());
            let status = if wv.is_loading() || cur.as_deref().unwrap_or("about:blank") == "about:blank" {
                "loading"
            } else {
                "ready"
            };
            emit_state(&app, provider, status, cur.as_deref(), None, false);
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
        provider: WebProvider,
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
                            provider,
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
                                open_external_deduped(&app, &shared, provider, &host, &url, "popup");
                                true
                            }
                            PopupDecision::Block { reason } => {
                                decision.ignore();
                                record_diag(
                                    &shared,
                                    NewDiagEvent {
                                        provider,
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
                                    provider,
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
                                    provider,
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
                                            provider,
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

                        if scheme != "https" {
                            decision.ignore();
                            record_diag(
                                &shared,
                                NewDiagEvent {
                                    provider,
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
                        if is_allowed_host(provider, custom_host.as_deref(), &extra, host) {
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
                                provider,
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
                                            provider,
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
                            open_external_deduped(&app, &shared, provider, host, &uri_str, frame_label);
                            return true;
                        }

                        if is_main_definite {
                            decision.ignore();
                            record_diag(
                                &shared,
                                NewDiagEvent {
                                    provider,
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
                        let d = decide_navigation_policy(
                            provider,
                            custom_host.as_deref(),
                            &extra,
                            &NavPolicyInput {
                                url: &parsed,
                                is_main_frame: true,
                                is_redirect: chain_recorded == Some(true)
                                    && parsed.host_str().is_some_and(|h| {
                                        !is_allowed_host(provider, custom_host.as_deref(), &extra, h)
                                    }),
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
                                    provider,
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
            wv.connect_create(move |opener, action| {
                let target_str = action.request().and_then(|r| r.uri()).map(|u| u.to_string());
                let parsed = target_str.as_deref().and_then(|s| Url::parse(s).ok());
                let is_gesture = action.is_user_gesture();
                let extra = extra_domains_snapshot(&shared);

                match decide_popup_policy(
                    provider,
                    custom_host.as_deref(),
                    &extra,
                    parsed.as_ref(),
                    is_gesture,
                ) {
                    PopupDecision::OpenExternal { host, url } => {
                        open_external_deduped(&app, &shared, provider, &host, &url, "popup");
                        None
                    }
                    PopupDecision::Block { reason } => {
                        record_diag(
                            &shared,
                            NewDiagEvent {
                                provider,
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
                            provider,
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

        // Load lifecycle signals for WebPane states, TLS rejections, and crash recovery.
        {
            let app = app.clone();
            let shared = shared.clone();
            let track = track.clone();
            wv.connect_load_changed(move |view, load_event| {
                if is_popup {
                    return;
                }
                let uri = view.uri().map(|u| u.to_string());
                match load_event {
                    LoadEvent::Started | LoadEvent::Redirected => {
                        emit_state(&app, provider, "loading", uri.as_deref(), None, false);
                    }
                    LoadEvent::Committed => {
                        track.borrow_mut().has_committed_once = true;
                        emit_state(&app, provider, "ready", uri.as_deref(), None, false);
                    }
                    LoadEvent::Finished => {
                        if let Ok(mut guard) = shared.lock() {
                            guard.crash_counts.remove(&provider);
                        }
                        emit_state(&app, provider, "ready", uri.as_deref(), None, false);
                    }
                    _ => {}
                }
            });
        }

        {
            let app = app.clone();
            let shared = shared.clone();
            let track = track.clone();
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
                        provider,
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
                        provider,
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
            wv.connect_load_failed_with_tls_errors(move |view, failing_uri, _cert, errors| {
                let msg = format!("TLS certificate validation failed ({errors:?})");
                let is_main = is_popup
                    || !track.borrow().has_committed_once
                    || urls_same_base(view.uri().as_deref(), failing_uri);
                record_diag(
                    &shared,
                    NewDiagEvent {
                        provider,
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
                        provider,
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
            wv.connect_web_process_terminated(move |view, reason| {
                if matches!(reason, WebProcessTerminationReason::TerminatedByApi) {
                    return;
                }
                let reason_text = format!("{reason:?}");
                let uri = view.uri().map(|u| u.to_string());
                record_diag(
                    &shared,
                    NewDiagEvent {
                        provider,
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
                        let c = g.crash_counts.entry(provider).or_insert(0);
                        *c = c.saturating_add(1);
                        *c
                    })
                    .unwrap_or(2);
                if count <= 1 {
                    emit_state(
                        &app,
                        provider,
                        "loading",
                        uri.as_deref(),
                        Some("Web process restarted after crash"),
                        true,
                    );
                    let app_spawn = app.clone();
                    tauri::async_runtime::spawn(async move {
                        let state = app_spawn.state::<WebPanelState>();
                        let _ = Box::pin(recreate_provider(&app_spawn, &state, provider)).await;
                    });
                } else {
                    emit_state(
                        &app,
                        provider,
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
        provider: WebProvider,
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
                        provider_inline_allow_patterns(provider, custom_host.as_deref());
                    let allow_refs: Vec<&str> = allow_patterns.iter().map(String::as_str).collect();
                    let boot_json = inline_cfg
                        .boot_json(&nonce, provider)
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
                            provider,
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
                                        provider,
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
                                            provider,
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
                                    if let Some(waiter) = guard.ping_waiters.remove(&provider) {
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
                                tauri::async_runtime::spawn(resolve_inline_images_and_emit(
                                    app_spawn,
                                    shared_spawn,
                                    ResolveInlineJob {
                                        provider,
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
                                tauri::async_runtime::spawn(async move {
                                    let is_images_only = kind == "reply_images_result";
                                    let (final_md, final_imgs, _) = if ok && !images.is_empty() {
                                        resolve_image_list(
                                            &app_spawn,
                                            &shared_spawn,
                                            provider,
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
                                        provider: provider.id().to_string(),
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
                                    provider: provider.id().to_string(),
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
                                        provider: provider.id().to_string(),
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

                wire_webview_signals(&wv, false, app.clone(), shared, provider, custom_host, None);
                emit_state(&app, provider, "loading", Some(&initial), None, false);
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

    pub async fn eval_js(_child: &Webview<Wry>, _script: String) -> Result<String, String> {
        Err("Direct DOM script evaluation is not implemented on this platform; use the clipboard bridge buttons.".into())
    }

    pub fn reload(child: &Webview<Wry>) -> Result<(), String> {
        child
            .eval("window.location.reload()")
            .map_err(|e| format!("Reload failed: {e}"))
    }

    pub fn emit_existing_status(app: &AppHandle<Wry>, child: &Webview<Wry>, provider: WebProvider) {
        let cur = child.url().ok().map(|u| u.to_string());
        emit_state(app, provider, "ready", cur.as_deref(), None, false);
    }

    pub async fn clear_webview_data(_child: &Webview<Wry>) {}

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
        _shared: Arc<Mutex<WebManagerState>>,
        child: &Webview<Wry>,
        provider: WebProvider,
        _data_dir: PathBuf,
        initial_url: Url,
        _custom_host: Option<String>,
    ) -> Result<(), String> {
        let cur = child.url().ok().map(|u| u.to_string());
        emit_state(
            app,
            provider,
            "ready",
            cur.as_deref().or(Some(initial_url.as_str())),
            None,
            false,
        );
        Ok(())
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
    let provider = WebProvider::parse(provider_raw)?;
    let normalized_custom_url = custom_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let url = validate_provider_url(provider, normalized_custom_url.as_deref())?;
    let custom_host = normalized_custom_url
        .as_ref()
        .and_then(|_| url.host_str().map(str::to_string));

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
            .insert(provider, (normalized_custom_url.clone(), bounds));
        prev_to_hide = guard.active.and_then(|prev| {
            if prev != provider {
                guard.views.get(&prev).map(|e| e.webview_label.clone())
            } else {
                None
            }
        });
        if let Some(entry) = guard.views.get(&provider) {
            url_changed = entry.custom_url != normalized_custom_url;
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
        close_provider_or_all(app, state, Some(provider.id())).await?;
        existing_label = None;
    }

    if let Some(lbl) = existing_label {
        if let Some(wv) = app.get_webview(&lbl) {
            {
                let mut guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
                if let Some(entry) = guard.views.get_mut(&provider) {
                    entry.bounds = bounds;
                }
                guard.active = Some(provider);
                guard.visible = visible;
            }
            platform::set_bounds(&wv, bounds)?;
            platform::set_visible(&wv, visible, Some(bounds))?;
            platform::emit_existing_status(app, &wv, provider);
            return Ok(());
        } else {
            let mut guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
            guard.views.remove(&provider);
        }
    }

    let label = label_for(provider);
    let data_dir = provider_data_dir(app, provider)?;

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
        let nav_custom_host = custom_host.clone();
        let pop_app = app.clone();
        let pop_shared = state.inner.clone();
        let pop_custom_host = custom_host.clone();
        tauri::webview::WebviewBuilder::new(&label, WebviewUrl::External(url.clone()))
            .data_directory(data_dir.clone())
            .on_navigation(move |nav_url| {
                let extra = extra_domains_snapshot(&nav_shared);
                match decide_navigation_policy(
                    provider,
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
                        open_external_deduped(&nav_app, &nav_shared, provider, &host, &url, "main");
                        false
                    }
                    NavDecision::Block { reason } => {
                        record_diag(
                            &nav_shared,
                            NewDiagEvent {
                                provider,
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
                    provider,
                    pop_custom_host.as_deref(),
                    &extra,
                    Some(&pop_url),
                    true,
                ) {
                    PopupDecision::AllowRelated => tauri::webview::NewWindowResponse::Allow,
                    PopupDecision::OpenExternal { host, url } => {
                        open_external_deduped(&pop_app, &pop_shared, provider, &host, &url, "popup");
                        tauri::webview::NewWindowResponse::Deny
                    }
                    PopupDecision::Block { reason } => {
                        record_diag(
                            &pop_shared,
                            NewDiagEvent {
                                provider,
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
        guard.views.insert(
            provider,
            ManagedWebview {
                webview_label: label,
                custom_url: normalized_custom_url,
                bounds,
            },
        );
        guard.active = Some(provider);
        guard.visible = visible;
    }

    platform::configure_and_load_child(
        app,
        state.inner.clone(),
        &child,
        provider,
        data_dir,
        url,
        custom_host,
    )?;
    Ok(())
}

pub async fn recreate_provider(
    app: &AppHandle<tauri::Wry>,
    state: &WebPanelState,
    provider: WebProvider,
) -> Result<(), String> {
    let (custom_url, bounds, visible) = {
        let guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
        let (cu, b) = guard
            .last_open
            .get(&provider)
            .cloned()
            .unwrap_or((None, WebBounds { x: 0.0, y: 0.0, width: 400.0, height: 600.0 }));
        let vis = guard.active == Some(provider) && guard.visible;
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
    let provider = WebProvider::parse(provider_raw)?;
    if let Ok(mut guard) = state.inner.lock() {
        guard.crash_counts.remove(&provider);
    }
    close_provider_or_all(app, state, Some(provider.id())).await?;
    open_or_focus(
        app,
        state,
        provider.id(),
        custom_url,
        bounds,
        visible,
        extra_domains,
    )
    .await
}

pub fn set_bounds(app: &AppHandle<tauri::Wry>, state: &WebPanelState, bounds: WebBounds) -> Result<(), String> {
    let mut guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
    let Some(active) = guard.active else {
        return Ok(());
    };
    let label = match guard.views.get_mut(&active) {
        Some(entry) => {
            entry.bounds = bounds;
            entry.webview_label.clone()
        }
        None => return Ok(()),
    };
    drop(guard);
    if let Some(wv) = app.get_webview(&label) {
        platform::set_bounds(&wv, bounds)?;
    }
    Ok(())
}

pub fn set_visible(app: &AppHandle<tauri::Wry>, state: &WebPanelState, visible: bool) -> Result<(), String> {
    let mut guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
    guard.visible = visible;
    let active_info = guard
        .active
        .and_then(|p| guard.views.get(&p).map(|e| (e.webview_label.clone(), e.bounds)));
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
        Some(raw) => Some(WebProvider::parse(raw)?),
        None => None,
    };
    let mut labels = Vec::new();
    {
        let mut guard = state.inner.lock().map_err(|_| "Web panel mutex poisoned".to_string())?;
        match target {
            Some(p) => {
                if let Some(entry) = guard.views.remove(&p) {
                    labels.push(entry.webview_label);
                }
                if guard.active == Some(p) {
                    guard.active = None;
                    guard.visible = false;
                }
            }
            None => {
                for (_, entry) in guard.views.drain() {
                    labels.push(entry.webview_label);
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
    let targets: Vec<WebProvider> = match provider_raw {
        Some(raw) => vec![WebProvider::parse(raw)?],
        None => vec![WebProvider::Chatgpt, WebProvider::Claude, WebProvider::Gemini],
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

    for p in targets {
        let dir = app
            .path()
            .app_local_data_dir()
            .map_err(|e| format!("Failed to resolve local data dir: {e}"))?
            .join("ai-web")
            .join(p.id());
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| format!("Failed to clear {}: {e}", p.id()))?;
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

async fn run_isolated_extract(
    app: &AppHandle<tauri::Wry>,
    state: &WebPanelState,
    provider_raw: &str,
    js_fn: &str,
) -> Result<WebExtractResponse, String> {
    let provider = WebProvider::parse(provider_raw)?;
    if !platform::supports_isolated_world() {
        return Ok(WebExtractResponse {
            provider: provider.id().to_string(),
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
        let Some(entry) = guard.views.get(&provider) else {
            return Ok(WebExtractResponse {
                provider: provider.id().to_string(),
                ok: false,
                error_code: Some("webview_not_open".into()),
                markdown: String::new(),
                images: Vec::new(),
                diagnostics: None,
            });
        };
        let label = entry.webview_label.clone();
        let custom_host = entry
            .custom_url
            .as_deref()
            .and_then(|u| Url::parse(u).ok())
            .and_then(|p| p.host_str().map(|h| h.to_string()));
        guard.req_seq = guard.req_seq.wrapping_add(1);
        let req_id = format!("req_{}_{}", provider.id(), guard.req_seq);
        let (tx, rx) = tokio::sync::oneshot::channel();
        guard.extract_waiters.insert(req_id.clone(), tx);
        (label, custom_host, req_id, rx)
    };

    let Some(wv) = app.get_webview(&label) else {
        if let Ok(mut guard) = state.inner.lock() {
            guard.extract_waiters.remove(&req_id);
        }
        return Ok(WebExtractResponse {
            provider: provider.id().to_string(),
            ok: false,
            error_code: Some("webview_not_open".into()),
            markdown: String::new(),
            images: Vec::new(),
            diagnostics: None,
        });
    };

    if let Ok(cur) = wv.url() {
        if !is_inline_host_allowed(provider, custom_host.as_deref(), cur.as_str()) {
            if let Ok(mut guard) = state.inner.lock() {
                guard.extract_waiters.remove(&req_id);
            }
            return Ok(WebExtractResponse {
                provider: provider.id().to_string(),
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
            provider: provider.id().to_string(),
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
                provider: provider.id().to_string(),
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
    let provider = WebProvider::parse(provider_raw)?;
    if !platform::supports_isolated_world() {
        return Ok(WebFillComposerResponse {
            provider: provider.id().to_string(),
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
        let Some(entry) = guard.views.get(&provider) else {
            return Ok(WebFillComposerResponse {
                provider: provider.id().to_string(),
                ok: false,
                error_code: Some("webview_not_open".into()),
                selector: None,
            });
        };
        let label = entry.webview_label.clone();
        let custom_host = entry
            .custom_url
            .as_deref()
            .and_then(|u| Url::parse(u).ok())
            .and_then(|p| p.host_str().map(|h| h.to_string()));
        guard.req_seq = guard.req_seq.wrapping_add(1);
        let req_id = format!("fill_{}_{}", provider.id(), guard.req_seq);
        let (tx, rx) = tokio::sync::oneshot::channel();
        guard.fill_waiters.insert(req_id.clone(), tx);
        (label, custom_host, req_id, rx)
    };

    let Some(wv) = app.get_webview(&label) else {
        if let Ok(mut guard) = state.inner.lock() {
            guard.fill_waiters.remove(&req_id);
        }
        return Ok(WebFillComposerResponse {
            provider: provider.id().to_string(),
            ok: false,
            error_code: Some("webview_not_open".into()),
            selector: None,
        });
    };

    if let Ok(cur) = wv.url() {
        if !is_inline_host_allowed(provider, custom_host.as_deref(), cur.as_str()) {
            if let Ok(mut guard) = state.inner.lock() {
                guard.fill_waiters.remove(&req_id);
            }
            return Ok(WebFillComposerResponse {
                provider: provider.id().to_string(),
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
                provider: provider.id().to_string(),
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
        let active = guard.active.ok_or_else(|| "No active web AI view".to_string())?;
        guard
            .views
            .get(&active)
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
        let active = guard.active.ok_or_else(|| "No active web AI view".to_string())?;
        guard
            .views
            .get(&active)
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
            guard.active.map(|p| p.id().to_string()),
            guard.views.keys().map(|p| p.id().to_string()).collect(),
            guard.visible,
            guard
                .active
                .and_then(|p| guard.views.get(&p).map(|e| e.webview_label.clone())),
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
            decide_navigation_policy(
                p,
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
        assert_eq!(
            decide_popup_policy(
                WebProvider::Claude,
                None,
                &[],
                Some(&Url::parse("https://accounts.google.com/o/oauth2/v2/auth").unwrap()),
                false
            ),
            PopupDecision::AllowRelated
        );
        assert!(matches!(
            decide_popup_policy(
                WebProvider::Claude,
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
}
