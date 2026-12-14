//! Hardened message validation, per-webview rate limiting, allow-listed injection
//! patterns, and host->world configuration for Web-mode inline "Add to note" buttons.

use super::images::{sniff_raster_image, MAX_IMPORT_IMAGE_BYTES};
use super::web_policy::{host_matches_domain, is_browser_allowed_url, WebProvider, WebTabKey};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use url::Url;

pub const INLINE_WORLD_NAME: &str = "thoughtdesk-addbtn";
pub const INLINE_HANDLER_NAME: &str = "tdAdd";
pub const INLINE_SCRIPT_SOURCE: &str = include_str!("web_inject.js");
pub const INLINE_STYLE_SOURCE: &str = include_str!("web_inject.css");
pub const SELECTORS_JSON: &str = include_str!("../../../src/lib/ai/web_selectors.json");

fn default_adapters_value() -> serde_json::Value {
    serde_json::from_str(SELECTORS_JSON).unwrap_or_else(|_| serde_json::json!({}))
}

pub const MAX_INLINE_TEXT_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_INLINE_IMAGES: usize = 20;
pub const MAX_INLINE_IMAGE_BYTES: usize = MAX_IMPORT_IMAGE_BYTES;
pub const MAX_RAW_INLINE_JSON_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_INLINE_MESSAGES_PER_SEC: usize = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InlineProviderToggles {
    pub chatgpt: bool,
    pub claude: bool,
    pub gemini: bool,
}

impl Default for InlineProviderToggles {
    fn default() -> Self {
        Self {
            chatgpt: true,
            claude: true,
            gemini: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InlineFeatureToggles {
    pub message: bool,
    pub code: bool,
    pub image: bool,
    pub selection: bool,
}

impl Default for InlineFeatureToggles {
    fn default() -> Self {
        Self {
            message: true,
            code: true,
            image: true,
            selection: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InlineConfig {
    pub enabled: bool,
    pub providers: InlineProviderToggles,
    pub features: InlineFeatureToggles,
    pub style: String,
    #[serde(default)]
    pub adapters: Option<serde_json::Value>,
}

impl Default for InlineConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            providers: InlineProviderToggles::default(),
            features: InlineFeatureToggles::default(),
            style: "icon".to_string(),
            adapters: None,
        }
    }
}

impl InlineConfig {
    pub fn sanitized(mut self) -> Self {
        if self.style != "icon-label" {
            self.style = "icon".to_string();
        }
        self
    }

    pub fn boot_json(&self, nonce: &str, tab: &WebTabKey) -> Result<String, String> {
        let mut obj = serde_json::json!({
            "nonce": nonce,
            "provider": tab.id(),
            "adapterKey": tab.adapter_key(),
            "enabled": self.enabled,
            "providers": {
                "chatgpt": self.providers.chatgpt,
                "claude": self.providers.claude,
                "gemini": self.providers.gemini,
            },
            "features": {
                "message": self.features.message,
                "code": self.features.code,
                "image": self.features.image,
                "selection": self.features.selection,
            },
            "style": if self.style == "icon-label" { "icon-label" } else { "icon" },
            "defaultAdapters": default_adapters_value(),
        });
        if let Some(adapters) = &self.adapters {
            if adapters.is_object() {
                obj["adapters"] = adapters.clone();
            }
        }
        serde_json::to_string(&obj).map_err(|e| format!("Failed to serialize inline boot config: {e}"))
    }

    pub fn update_json(&self) -> Result<String, String> {
        let mut obj = serde_json::json!({
            "enabled": self.enabled,
            "providers": {
                "chatgpt": self.providers.chatgpt,
                "claude": self.providers.claude,
                "gemini": self.providers.gemini,
            },
            "features": {
                "message": self.features.message,
                "code": self.features.code,
                "image": self.features.image,
                "selection": self.features.selection,
            },
            "style": if self.style == "icon-label" { "icon-label" } else { "icon" },
        });
        if let Some(adapters) = &self.adapters {
            if adapters.is_object() {
                obj["adapters"] = adapters.clone();
            }
        }
        serde_json::to_string(&obj).map_err(|e| format!("Failed to serialize inline config: {e}"))
    }
}

#[derive(Default)]
pub struct InlineRateLimiter {
    timestamps: VecDeque<Instant>,
}

impl InlineRateLimiter {
    pub fn check_and_record(&mut self, now: Instant) -> bool {
        let cutoff = Duration::from_secs(1);
        while let Some(&front) = self.timestamps.front() {
            if now.saturating_duration_since(front) >= cutoff {
                self.timestamps.pop_front();
            } else {
                break;
            }
        }
        if self.timestamps.len() >= MAX_INLINE_MESSAGES_PER_SEC {
            return false;
        }
        self.timestamps.push_back(now);
        true
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InlineImageRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InlineImagePayload {
    pub src: String,
    pub alt: String,
    pub data_url: Option<String>,
    pub mime: Option<String>,
    pub rect: Option<InlineImageRect>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectorHealthCounts {
    pub messages: usize,
    pub finished_messages: usize,
    pub action_rows: usize,
    pub code_blocks: usize,
    pub images: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectorHealthMatched {
    pub container: Option<String>,
    pub message: Option<String>,
    pub content: Option<String>,
    pub action_row: Option<String>,
    pub code_block: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectorHealthReport {
    pub ok: bool,
    pub provider: String,
    pub matched_selectors: SelectorHealthMatched,
    pub counts: SelectorHealthCounts,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InlineInsertEvent {
    pub provider: String,
    pub kind: String,
    pub button_id: Option<String>,
    pub markdown: String,
    pub language: Option<String>,
    pub code: Option<String>,
    pub images: Vec<InlineImagePayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplyStatusReport {
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub has_finished_reply: bool,
    #[serde(default)]
    pub is_streaming: bool,
    #[serde(default)]
    pub last_reply_image_count: usize,
    #[serde(default)]
    pub has_selection: bool,
}

#[derive(Debug)]
pub enum ValidatedInlineMessage {
    Ping(SelectorHealthReport),
    ReplyStatus(ReplyStatusReport),
    Add {
        kind: String,
        button_id: Option<String>,
        markdown: String,
        language: Option<String>,
        code: Option<String>,
        images: Vec<InlineImagePayload>,
    },
    ExtractResult {
        kind: String,
        request_id: String,
        ok: bool,
        error_code: Option<String>,
        markdown: String,
        images: Vec<InlineImagePayload>,
        diagnostics: Option<serde_json::Value>,
    },
    FillComposerResult {
        request_id: String,
        ok: bool,
        error_code: Option<String>,
        selector: Option<String>,
    },
    ApplyEdit {
        button_id: Option<String>,
        raw: String,
    },
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawInlineMessage {
    nonce: Option<String>,
    #[serde(rename = "type")]
    msg_type: Option<String>,
    request_id: Option<String>,
    ok: Option<bool>,
    error_code: Option<String>,
    selector: Option<String>,
    diagnostics: Option<serde_json::Value>,
    status: Option<ReplyStatusReport>,
    button_id: Option<String>,
    markdown: Option<String>,
    language: Option<String>,
    code: Option<String>,
    raw: Option<String>,
    src: Option<String>,
    alt: Option<String>,
    data_url: Option<String>,
    mime: Option<String>,
    rect: Option<InlineImageRect>,
    images: Option<Vec<RawInlineImage>>,
    health: Option<SelectorHealthReport>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawInlineImage {
    src: Option<String>,
    alt: Option<String>,
    data_url: Option<String>,
    mime: Option<String>,
    rect: Option<InlineImageRect>,
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn is_valid_button_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn sanitize_text_payload(raw: &str) -> String {
    raw.replace("\r\n", "\n")
        .chars()
        .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
        .collect()
}

pub fn sanitize_language_tag(raw: &str) -> String {
    raw.trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '#' | '.' | '-'))
        .take(32)
        .collect()
}

pub fn format_fenced_code(language: &str, code: &str) -> String {
    let mut fence = String::from("```");
    while code.contains(&fence) {
        fence.push('`');
    }
    let lang = sanitize_language_tag(language);
    format!("{fence}{lang}\n{code}\n{fence}")
}

/// Only provider-owned hosts (and explicit custom provider host), or allowed browser URLs
/// (`https://` and loopback `http://`) for browser tabs, are permitted to send inline DOM
/// extraction messages — never SSO or unknown origins on fixed AI providers.
pub fn is_inline_host_allowed(
    tab: &WebTabKey,
    custom_host: Option<&str>,
    current_url: &str,
) -> bool {
    let Ok(parsed) = Url::parse(current_url.trim()) else {
        return false;
    };
    let provider = match tab {
        WebTabKey::Provider(p) => *p,
        WebTabKey::Browser(_) => return is_browser_allowed_url(&parsed),
    };
    if parsed.scheme() != "https" {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    if provider
        .provider_domains()
        .iter()
        .any(|d| host_matches_domain(host, d))
    {
        return true;
    }
    if let Some(ch) = custom_host {
        if host_matches_domain(host, ch) {
            return true;
        }
    }
    false
}

/// WebKitGTK `UserScript` / `UserStyleSheet` allow-list URL patterns scoped to the tab's
/// permitted origins.
pub fn inline_allow_patterns(tab: &WebTabKey, custom_host: Option<&str>) -> Vec<String> {
    let provider = match tab {
        WebTabKey::Provider(p) => *p,
        WebTabKey::Browser(_) => {
            return vec![
                "https://*/*".into(),
                "http://localhost/*".into(),
                "http://127.0.0.1/*".into(),
                "http://[::1]/*".into(),
            ];
        }
    };
    let mut patterns: Vec<String> = match provider {
        WebProvider::Chatgpt => vec![
            "https://chatgpt.com/*".into(),
            "https://*.chatgpt.com/*".into(),
            "https://chat.openai.com/*".into(),
        ],
        WebProvider::Claude => vec![
            "https://claude.ai/*".into(),
            "https://*.claude.ai/*".into(),
        ],
        WebProvider::Gemini => vec!["https://gemini.google.com/*".into()],
    };
    if let Some(ch) = custom_host {
        let clean = ch.trim().trim_end_matches('.').to_ascii_lowercase();
        if !clean.is_empty() {
            let p = format!("https://{clean}/*");
            if !patterns.contains(&p) {
                patterns.push(p);
            }
        }
    }
    patterns
}

fn validate_data_image_url(data_url: &str) -> Result<(String, String), &'static str> {
    let trimmed = data_url.trim();
    let Some((head, b64)) = trimmed.split_once(',') else {
        return Err("invalid_image_data_url");
    };
    if !head.starts_with("data:image/") || !head.contains(";base64") {
        return Err("invalid_image_data_url_header");
    }
    if b64.len() > ((MAX_INLINE_IMAGE_BYTES * 4) / 3) + 128 {
        return Err("image_exceeds_25mb_limit");
    }
    let clean_b64: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
    let decoded = B64
        .decode(&clean_b64)
        .map_err(|_| "invalid_image_base64")?;
    if decoded.is_empty() || decoded.len() > MAX_INLINE_IMAGE_BYTES {
        return Err("image_exceeds_25mb_limit");
    }
    let (mime, _) = sniff_raster_image(&decoded).ok_or("unsupported_image_format")?;
    Ok((format!("data:{mime};base64,{clean_b64}"), mime.to_string()))
}

fn validate_image_src(src: &str) -> Result<String, &'static str> {
    let s = src.trim();
    if s.is_empty() || s.len() > 8192 && !s.starts_with("data:image/") {
        return Err("invalid_image_src");
    }
    if let Ok(parsed) = Url::parse(s) {
        if matches!(parsed.scheme(), "https" | "http" | "blob" | "data") {
            return Ok(s.to_string());
        }
    }
    Err("disallowed_image_scheme")
}

fn validate_image_entry(raw: RawInlineImage) -> Result<InlineImagePayload, &'static str> {
    let src = validate_image_src(raw.src.as_deref().unwrap_or_default())?;
    let alt = sanitize_text_payload(raw.alt.as_deref().unwrap_or("image"))
        .chars()
        .take(200)
        .collect();
    let (data_url, mime) = match raw.data_url {
        Some(du) if !du.trim().is_empty() => {
            let (norm, m) = validate_data_image_url(&du)?;
            (Some(norm), Some(m))
        }
        _ if src.starts_with("data:image/") => {
            let (norm, m) = validate_data_image_url(&src)?;
            (Some(norm), Some(m))
        }
        _ => (None, raw.mime.filter(|m| m.starts_with("image/"))),
    };
    let rect = raw.rect.filter(|r| {
        r.width.is_finite()
            && r.height.is_finite()
            && r.x.is_finite()
            && r.y.is_finite()
            && r.width >= 1.0
            && r.height >= 1.0
    });
    Ok(InlineImagePayload {
        src,
        alt,
        data_url,
        mime,
        rect,
    })
}

pub fn validate_and_parse_inline_message(
    raw_json: &str,
    tab: &WebTabKey,
    custom_host: Option<&str>,
    current_url: &str,
    expected_nonce: &str,
    rate_limiter: &mut InlineRateLimiter,
    now: Instant,
) -> Result<ValidatedInlineMessage, &'static str> {
    if raw_json.is_empty() || raw_json.len() > MAX_RAW_INLINE_JSON_BYTES {
        return Err("message_exceeds_raw_size_limit");
    }
    if !is_inline_host_allowed(tab, custom_host, current_url) {
        return Err("disallowed_current_host");
    }

    let msg: RawInlineMessage =
        serde_json::from_str(raw_json).map_err(|_| "malformed_json_payload")?;

    let nonce = msg.nonce.as_deref().unwrap_or_default();
    if expected_nonce.is_empty() || !constant_time_eq(nonce.as_bytes(), expected_nonce.as_bytes()) {
        return Err("invalid_or_missing_nonce");
    }

    let msg_type = msg.msg_type.as_deref().unwrap_or_default();
    if !matches!(
        msg_type,
        "add_text"
            | "add_code"
            | "add_image"
            | "add_selection"
            | "apply_edit"
            | "ping"
            | "reply_status"
            | "extract_reply_result"
            | "extract_selection_result"
            | "reply_images_result"
            | "fill_composer_result"
    ) {
        return Err("unknown_message_type");
    }

    let is_correlated_or_status = matches!(
        msg_type,
        "reply_status"
            | "extract_reply_result"
            | "extract_selection_result"
            | "reply_images_result"
            | "fill_composer_result"
    );
    if !is_correlated_or_status && !rate_limiter.check_and_record(now) {
        return Err("rate_limit_exceeded");
    }

    if msg_type == "ping" {
        let mut health = msg.health.ok_or("missing_ping_health")?;
        health.provider = tab.id().to_string();
        return Ok(ValidatedInlineMessage::Ping(health));
    }

    if msg_type == "reply_status" {
        let mut status = msg.status.ok_or("missing_reply_status")?;
        status.provider = tab.id().to_string();
        return Ok(ValidatedInlineMessage::ReplyStatus(status));
    }

    if matches!(
        msg_type,
        "extract_reply_result" | "extract_selection_result" | "reply_images_result"
    ) {
        let request_id = msg.request_id.ok_or("missing_request_id")?;
        if !is_valid_button_id(&request_id) {
            return Err("invalid_request_id");
        }
        let ok = msg.ok.unwrap_or(false);
        let error_code = msg.error_code.map(|e| sanitize_language_tag(&e));
        let raw_md = msg.markdown.unwrap_or_default();
        if raw_md.len() > MAX_INLINE_TEXT_BYTES {
            return Err("text_exceeds_2mb_limit");
        }
        let markdown = sanitize_text_payload(&raw_md);
        let raw_images = msg.images.unwrap_or_default();
        if raw_images.len() > MAX_INLINE_IMAGES {
            return Err("too_many_images_in_message");
        }
        let mut images = Vec::with_capacity(raw_images.len());
        for im in raw_images {
            images.push(validate_image_entry(im)?);
        }
        return Ok(ValidatedInlineMessage::ExtractResult {
            kind: msg_type.to_string(),
            request_id,
            ok,
            error_code,
            markdown,
            images,
            diagnostics: msg.diagnostics,
        });
    }

    if msg_type == "fill_composer_result" {
        let request_id = msg.request_id.ok_or("missing_request_id")?;
        if !is_valid_button_id(&request_id) {
            return Err("invalid_request_id");
        }
        let error_code = msg.error_code.map(|e| sanitize_language_tag(&e));
        let selector = msg
            .selector
            .map(|s| sanitize_text_payload(&s).chars().take(160).collect());
        return Ok(ValidatedInlineMessage::FillComposerResult {
            request_id,
            ok: msg.ok.unwrap_or(false),
            error_code,
            selector,
        });
    }

    let button_id = match msg.button_id {
        Some(id) if !id.is_empty() => {
            if !is_valid_button_id(&id) {
                return Err("invalid_button_id");
            }
            Some(id)
        }
        _ => None,
    };

    match msg_type {
        "add_code" => {
            let raw_code = msg.code.unwrap_or_default();
            if raw_code.len() > MAX_INLINE_TEXT_BYTES {
                return Err("code_exceeds_2mb_limit");
            }
            let code = sanitize_text_payload(&raw_code);
            if code.trim().is_empty() {
                return Err("empty_code_payload");
            }
            let lang = sanitize_language_tag(msg.language.as_deref().unwrap_or_default());
            let markdown = format_fenced_code(&lang, &code);
            Ok(ValidatedInlineMessage::Add {
                kind: "add_code".into(),
                button_id,
                markdown,
                language: if lang.is_empty() { None } else { Some(lang) },
                code: Some(code),
                images: Vec::new(),
            })
        }
        "add_image" => {
            let item = validate_image_entry(RawInlineImage {
                src: msg.src,
                alt: msg.alt,
                data_url: msg.data_url,
                mime: msg.mime,
                rect: msg.rect,
            })?;
            Ok(ValidatedInlineMessage::Add {
                kind: "add_image".into(),
                button_id,
                markdown: String::new(),
                language: None,
                code: None,
                images: vec![item],
            })
        }
        "add_text" | "add_selection" => {
            let raw_md = msg.markdown.unwrap_or_default();
            if raw_md.len() > MAX_INLINE_TEXT_BYTES {
                return Err("text_exceeds_2mb_limit");
            }
            let markdown = sanitize_text_payload(&raw_md);
            let raw_images = msg.images.unwrap_or_default();
            if raw_images.len() > MAX_INLINE_IMAGES {
                return Err("too_many_images_in_message");
            }
            let mut images = Vec::with_capacity(raw_images.len());
            for im in raw_images {
                images.push(validate_image_entry(im)?);
            }
            if markdown.trim().is_empty() && images.is_empty() {
                return Err("empty_payload");
            }
            Ok(ValidatedInlineMessage::Add {
                kind: msg_type.to_string(),
                button_id,
                markdown,
                language: None,
                code: None,
                images,
            })
        }
        "apply_edit" => {
            let raw_payload = msg.raw.or(msg.code).or(msg.markdown).unwrap_or_default();
            if raw_payload.len() > MAX_INLINE_TEXT_BYTES {
                return Err("edit_exceeds_2mb_limit");
            }
            let raw = sanitize_text_payload(&raw_payload);
            if raw.trim().is_empty() {
                return Err("empty_edit_payload");
            }
            Ok(ValidatedInlineMessage::ApplyEdit { button_id, raw })
        }
        _ => Err("unknown_message_type"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONCE: &str = "abcdef0123456789abcdef0123456789";

    fn valid_png_b64() -> String {
        // Minimal 1x1 valid PNG magic header + IHDR bytes (enough for sniff_raster_image + non-empty)
        let bytes = [
            0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, b'I', b'H',
            b'D', b'R',
        ];
        format!("data:image/png;base64,{}", B64.encode(bytes))
    }

    #[test]
    fn rejects_missing_or_wrong_nonce() {
        let mut rl = InlineRateLimiter::default();
        let now = Instant::now();
        let bad = serde_json::json!({
            "nonce": "wrong",
            "type": "add_text",
            "markdown": "hello",
        })
        .to_string();
        assert_eq!(
            validate_and_parse_inline_message(
                &bad,
                &WebTabKey::Provider(WebProvider::Chatgpt),
                None,
                "https://chatgpt.com/c/1",
                NONCE,
                &mut rl,
                now
            )
            .unwrap_err(),
            "invalid_or_missing_nonce"
        );

        let missing = serde_json::json!({
            "type": "add_text",
            "markdown": "hello",
        })
        .to_string();
        assert_eq!(
            validate_and_parse_inline_message(
                &missing,
                &WebTabKey::Provider(WebProvider::Chatgpt),
                None,
                "https://chatgpt.com/c/1",
                NONCE,
                &mut rl,
                now
            )
            .unwrap_err(),
            "invalid_or_missing_nonce"
        );
    }

    #[test]
    fn rejects_unknown_message_type_and_disallowed_hosts() {
        let mut rl = InlineRateLimiter::default();
        let now = Instant::now();
        let bad_type = serde_json::json!({
            "nonce": NONCE,
            "type": "exec_shell",
            "markdown": "rm -rf /",
        })
        .to_string();
        assert_eq!(
            validate_and_parse_inline_message(
                &bad_type,
                &WebTabKey::Provider(WebProvider::Claude),
                None,
                "https://claude.ai/chat/1",
                NONCE,
                &mut rl,
                now
            )
            .unwrap_err(),
            "unknown_message_type"
        );

        let ok_msg = serde_json::json!({
            "nonce": NONCE,
            "type": "add_text",
            "markdown": "hello",
        })
        .to_string();
        assert_eq!(
            validate_and_parse_inline_message(
                &ok_msg,
                &WebTabKey::Provider(WebProvider::Claude),
                None,
                "https://accounts.google.com/o/oauth2/auth",
                NONCE,
                &mut rl,
                now
            )
            .unwrap_err(),
            "disallowed_current_host"
        );
    }

    #[test]
    fn enforces_size_and_image_count_limits() {
        let mut rl = InlineRateLimiter::default();
        let now = Instant::now();
        let huge_text = "a".repeat(MAX_INLINE_TEXT_BYTES + 1);
        let huge_msg = serde_json::json!({
            "nonce": NONCE,
            "type": "add_text",
            "markdown": huge_text,
        })
        .to_string();
        assert_eq!(
            validate_and_parse_inline_message(
                &huge_msg,
                &WebTabKey::Provider(WebProvider::Gemini),
                None,
                "https://gemini.google.com/app",
                NONCE,
                &mut rl,
                now
            )
            .unwrap_err(),
            "text_exceeds_2mb_limit"
        );

        let too_many_imgs: Vec<_> = (0..21)
            .map(|i| {
                serde_json::json!({
                    "src": format!("https://cdn.example.com/{i}.png"),
                    "alt": "img"
                })
            })
            .collect();
        let many_msg = serde_json::json!({
            "nonce": NONCE,
            "type": "add_text",
            "markdown": "ok",
            "images": too_many_imgs,
        })
        .to_string();
        assert_eq!(
            validate_and_parse_inline_message(
                &many_msg,
                &WebTabKey::Provider(WebProvider::Chatgpt),
                None,
                "https://chatgpt.com/",
                NONCE,
                &mut rl,
                now
            )
            .unwrap_err(),
            "too_many_images_in_message"
        );

        // SVG data URI disguised as image must be rejected
        let svg_msg = serde_json::json!({
            "nonce": NONCE,
            "type": "add_image",
            "src": "https://chatgpt.com/img.svg",
            "dataUrl": format!("data:image/svg+xml;base64,{}", B64.encode("<svg onload=alert(1)>")),
        })
        .to_string();
        assert_eq!(
            validate_and_parse_inline_message(
                &svg_msg,
                &WebTabKey::Provider(WebProvider::Chatgpt),
                None,
                "https://chatgpt.com/",
                NONCE,
                &mut rl,
                now
            )
            .unwrap_err(),
            "unsupported_image_format"
        );
    }

    #[test]
    fn enforces_five_messages_per_second_rate_limit() {
        let mut rl = InlineRateLimiter::default();
        let t0 = Instant::now();
        let valid = serde_json::json!({
            "nonce": NONCE,
            "type": "add_code",
            "language": "rust\n;alert(1)",
            "code": "fn main() {}\r\n",
            "buttonId": "td_code_1",
        })
        .to_string();

        for i in 0..5 {
            assert!(
                validate_and_parse_inline_message(
                    &valid,
                    &WebTabKey::Provider(WebProvider::Chatgpt),
                    None,
                    "https://chatgpt.com/",
                    NONCE,
                    &mut rl,
                    t0 + Duration::from_millis(i * 100)
                )
                .is_ok()
            );
        }
        assert_eq!(
            validate_and_parse_inline_message(
                &valid,
                &WebTabKey::Provider(WebProvider::Chatgpt),
                None,
                "https://chatgpt.com/",
                NONCE,
                &mut rl,
                t0 + Duration::from_millis(600)
            )
            .unwrap_err(),
            "rate_limit_exceeded"
        );
        // Window recovers cleanly after 1 second
        assert!(
            validate_and_parse_inline_message(
                &valid,
                &WebTabKey::Provider(WebProvider::Chatgpt),
                None,
                "https://chatgpt.com/",
                NONCE,
                &mut rl,
                t0 + Duration::from_secs(1)
            )
            .is_ok()
        );
    }

    #[test]
    fn accepts_valid_code_and_image_and_sanitizes_payloads() {
        let mut rl = InlineRateLimiter::default();
        let now = Instant::now();
        let code_msg = serde_json::json!({
            "nonce": NONCE,
            "type": "add_code",
            "language": "Python\n<script>",
            "code": "print(1)\x00\x07",
            "buttonId": "td_code_4",
        })
        .to_string();

        let parsed = validate_and_parse_inline_message(
            &code_msg,
            &WebTabKey::Provider(WebProvider::Claude),
            None,
            "https://claude.ai/chat/abc",
            NONCE,
            &mut rl,
            now,
        )
        .unwrap();

        match parsed {
            ValidatedInlineMessage::Add {
                kind,
                markdown,
                language,
                code,
                ..
            } => {
                assert_eq!(kind, "add_code");
                assert_eq!(language.as_deref(), Some("pythonscript"));
                assert_eq!(code.as_deref(), Some("print(1)"));
                assert_eq!(markdown, "```pythonscript\nprint(1)\n```");
            }
            _ => panic!("expected Add variant"),
        }

        let img_msg = serde_json::json!({
            "nonce": NONCE,
            "type": "add_image",
            "src": "https://chatgpt.com/backend-api/estuary/content?id=1",
            "alt": "Diagram\x00",
            "dataUrl": valid_png_b64(),
            "buttonId": "td_img_2",
        })
        .to_string();
        assert!(validate_and_parse_inline_message(
            &img_msg,
            &WebTabKey::Provider(WebProvider::Chatgpt),
            None,
            "https://chatgpt.com/",
            NONCE,
            &mut rl,
            now + Duration::from_secs(2),
        )
        .is_ok());

        assert!(!is_valid_button_id("bad'; alert(1);//"));
        assert!(is_valid_button_id("td_msg_42"));
    }

    #[test]
    fn boot_json_includes_default_adapters_and_parses_extract_and_status_results() {
        let boot: serde_json::Value = serde_json::from_str(
            &InlineConfig::default()
                .boot_json(NONCE, &WebTabKey::Provider(WebProvider::Chatgpt))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(boot["provider"], "chatgpt");
        assert_eq!(boot["adapterKey"], "chatgpt");
        assert!(boot["defaultAdapters"]["chatgpt"]["adExclude"].is_array());
        assert!(boot["defaultAdapters"]["claude"]["composer"].is_array());
        assert!(boot["defaultAdapters"]["gemini"]["composer"].is_array());
        assert!(boot["defaultAdapters"]["browser"]["content"].is_array());

        let mut rl = InlineRateLimiter::default();
        let now = Instant::now();
        let extract_msg = serde_json::json!({
            "nonce": NONCE,
            "type": "extract_reply_result",
            "requestId": "req_1",
            "ok": true,
            "markdown": "## SPI\n\n$$\nV = I R\n$$",
            "images": [{
                "src": "https://chatgpt.com/img.png",
                "alt": "Timing",
                "dataUrl": valid_png_b64()
            }]
        })
        .to_string();
        match validate_and_parse_inline_message(
            &extract_msg,
            &WebTabKey::Provider(WebProvider::Chatgpt),
            None,
            "https://chatgpt.com/c/1",
            NONCE,
            &mut rl,
            now,
        )
        .unwrap()
        {
            ValidatedInlineMessage::ExtractResult {
                kind,
                request_id,
                ok,
                markdown,
                images,
                ..
            } => {
                assert_eq!(kind, "extract_reply_result");
                assert_eq!(request_id, "req_1");
                assert!(ok);
                assert!(markdown.contains("V = I R"));
                assert_eq!(images.len(), 1);
            }
            _ => panic!("expected ExtractResult"),
        }

        let status_msg = serde_json::json!({
            "nonce": NONCE,
            "type": "reply_status",
            "status": {
                "hasFinishedReply": true,
                "isStreaming": false,
                "lastReplyImageCount": 2,
                "hasSelection": false
            }
        })
        .to_string();
        match validate_and_parse_inline_message(
            &status_msg,
            &WebTabKey::Provider(WebProvider::Gemini),
            None,
            "https://gemini.google.com/app",
            NONCE,
            &mut rl,
            now,
        )
        .unwrap()
        {
            ValidatedInlineMessage::ReplyStatus(s) => {
                assert_eq!(s.provider, "gemini");
                assert!(s.has_finished_reply);
                assert_eq!(s.last_reply_image_count, 2);
            }
            _ => panic!("expected ReplyStatus"),
        }
    }

    #[test]
    fn browser_tab_inline_validation_allows_https_and_loopback_blocks_file_and_remote_http() {
        let browser = WebTabKey::Browser("tab-wiki_1".into());
        let boot: serde_json::Value =
            serde_json::from_str(&InlineConfig::default().boot_json(NONCE, &browser).unwrap())
                .unwrap();
        assert_eq!(boot["provider"], "tab-wiki_1");
        assert_eq!(boot["adapterKey"], "browser");

        let patterns = inline_allow_patterns(&browser, None);
        assert!(patterns.contains(&"https://*/*".to_string()));
        assert!(patterns.contains(&"http://localhost/*".to_string()));
        assert!(patterns.contains(&"http://127.0.0.1/*".to_string()));

        let mut rl = InlineRateLimiter::default();
        let now = Instant::now();
        let sel_msg = serde_json::json!({
            "nonce": NONCE,
            "type": "add_selection",
            "markdown": "POSIX defines standard OS interfaces.",
        })
        .to_string();

        for allowed_url in [
            "https://en.wikipedia.org/wiki/POSIX",
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "http://localhost:1420/?mockWeb=1",
            "http://127.0.0.1:8080/docs",
            "http://[::1]:3000/page",
        ] {
            assert!(
                validate_and_parse_inline_message(
                    &sel_msg,
                    &browser,
                    None,
                    allowed_url,
                    NONCE,
                    &mut rl,
                    now + Duration::from_secs(10),
                )
                .is_ok(),
                "expected allowed browser inline url: {allowed_url}"
            );
            rl = InlineRateLimiter::default();
        }

        for blocked_url in [
            "file:///etc/passwd",
            "tdfile://localhost/image.png",
            "http://example.com/article",
            "javascript:alert(1)",
        ] {
            assert_eq!(
                validate_and_parse_inline_message(
                    &sel_msg,
                    &browser,
                    None,
                    blocked_url,
                    NONCE,
                    &mut rl,
                    now,
                )
                .unwrap_err(),
                "disallowed_current_host",
                "must reject browser inline url: {blocked_url}"
            );
        }
    }
}
