//! Native Rust HTTPS streaming client for Anthropic, OpenAI, Google Gemini,
//! and OpenAI-compatible endpoints (Ollama, LM Studio, OpenRouter, etc.).
//!
//! All API keys stay in Rust (`secrets.rs`) and are never sent to WebViews.

use crate::ai::capabilities::{
    is_image_only_model, is_non_chat_model, is_unsupported_effort_http_error, lookup_capabilities,
    normalize_model_id, plan_effort_parameters, EffortLevel, EffortPlan,
};
use crate::ai::history::{AiImageRecord, AiMessageRecord, NewAiImage};
use crate::ai::secret_name_for_provider;
use crate::db::{Db, Error, Result};
use crate::secrets::Secrets;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::ipc::Channel;
use tokio::sync::watch;

const MAX_ATTACHMENT_BYTES: usize = 20 * 1024 * 1024;
const MAX_GENERATED_IMAGE_BYTES: usize = 25 * 1024 * 1024;
const ALLOWED_IMAGE_MIMES: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/gif"];

pub struct AiChatState {
    client: reqwest::Client,
    no_redirect_client: reqwest::Client,
    active: Mutex<HashMap<String, watch::Sender<bool>>>,
    unsupported_effort: Mutex<HashSet<(String, String)>>,
}

impl Default for AiChatState {
    fn default() -> Self {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .user_agent(concat!("ThoughtDesk/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("reqwest client");
        let no_redirect_client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(15))
            .user_agent(concat!("ThoughtDesk/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("reqwest no-redirect client");
        Self {
            client,
            no_redirect_client,
            active: Mutex::new(HashMap::new()),
            unsupported_effort: Mutex::new(HashSet::new()),
        }
    }
}

impl AiChatState {
    pub(crate) fn no_redirect_client(&self) -> &reqwest::Client {
        &self.no_redirect_client
    }

    pub fn is_effort_unsupported(&self, provider: &str, model: &str) -> bool {
        let key = (
            provider.trim().to_ascii_lowercase(),
            normalize_model_id(provider, model),
        );
        self.unsupported_effort
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .contains(&key)
    }

    pub fn mark_effort_unsupported(&self, provider: &str, model: &str) {
        let key = (
            provider.trim().to_ascii_lowercase(),
            normalize_model_id(provider, model),
        );
        self.unsupported_effort
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(key);
    }

    pub fn cancel(&self, request_id: &str) -> bool {
        let guard = self.active.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(tx) = guard.get(request_id) {
            let _ = tx.send(true);
            true
        } else {
            false
        }
    }

    fn register(&self, request_id: String) -> (watch::Receiver<bool>, ActiveRequestGuard<'_>) {
        let (tx, rx) = watch::channel(false);
        {
            let mut guard = self.active.lock().unwrap_or_else(|p| p.into_inner());
            guard.insert(request_id.clone(), tx);
        }
        (
            rx,
            ActiveRequestGuard {
                state: self,
                id: request_id,
            },
        )
    }
}

struct ActiveRequestGuard<'a> {
    state: &'a AiChatState,
    id: String,
}

impl Drop for ActiveRequestGuard<'_> {
    fn drop(&mut self) {
        let mut guard = self.state.active.lock().unwrap_or_else(|p| p.into_inner());
        guard.remove(&self.id);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiProviderKind {
    Anthropic,
    OpenAi,
    Gemini,
    Custom,
}

impl ApiProviderKind {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "anthropic" => Ok(Self::Anthropic),
            "openai" => Ok(Self::OpenAi),
            "gemini" => Ok(Self::Gemini),
            "custom" => Ok(Self::Custom),
            _ => Err(Error(format!("Unknown AI API provider: {raw}"))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
            Self::Gemini => "gemini",
            Self::Custom => "custom",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Anthropic => "Anthropic (Claude)",
            Self::OpenAi => "OpenAI",
            Self::Gemini => "Google Gemini",
            Self::Custom => "Custom endpoint",
        }
    }

    pub fn requires_key(self) -> bool {
        !matches!(self, Self::Custom)
    }
}

fn default_max_tokens() -> u32 {
    2048
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiProviderSettings {
    pub provider: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default = "default_max_tokens")]
    pub max_tokens: u32,
    pub temperature: Option<f32>,
    #[serde(default)]
    pub accepts_reasoning_effort: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiChatInputAttachment {
    pub mime: String,
    pub data_base64: String,
    #[serde(default)]
    pub alt: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiChatSendRequest {
    pub request_id: String,
    pub page_id: String,
    pub chat_id: Option<String>,
    pub provider: AiProviderSettings,
    #[serde(default)]
    pub system_prompt: String,
    pub context_block: Option<String>,
    #[serde(default)]
    pub user_text: String,
    #[serde(default)]
    pub attachments: Vec<AiChatInputAttachment>,
    pub regenerate_message_id: Option<String>,
    #[serde(default)]
    pub effort: String,
    #[serde(default)]
    pub show_reasoning: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiModelOption {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiConnectionTestResult {
    pub ok: bool,
    pub message: String,
    pub models: Vec<AiModelOption>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "event", content = "data")]
pub enum AiStreamEvent {
    #[serde(rename_all = "camelCase")]
    Started {
        chat_id: String,
        user_message: Option<Box<AiMessageRecord>>,
        assistant_message: Box<AiMessageRecord>,
    },
    #[serde(rename_all = "camelCase")]
    Thinking { text: String },
    #[serde(rename_all = "camelCase")]
    Delta { text: String },
    #[serde(rename_all = "camelCase")]
    Image { image: AiImageRecord },
    #[serde(rename_all = "camelCase")]
    Notice {
        message: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        provider: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Done {
        content: String,
        #[serde(default)]
        reasoning: String,
        stopped: bool,
    },
    #[serde(rename_all = "camelCase")]
    Error { message: String },
}

fn resolve_base_url(kind: ApiProviderKind, override_url: &str) -> Result<String> {
    let raw = override_url.trim();
    let base = if raw.is_empty() {
        match kind {
            ApiProviderKind::Anthropic => "https://api.anthropic.com".to_string(),
            ApiProviderKind::OpenAi => "https://api.openai.com/v1".to_string(),
            ApiProviderKind::Gemini => {
                "https://generativelanguage.googleapis.com/v1beta".to_string()
            }
            ApiProviderKind::Custom => "http://localhost:11434/v1".to_string(),
        }
    } else {
        raw.trim_end_matches('/').to_string()
    };
    let parsed = url::Url::parse(&base).map_err(|_| Error("Invalid endpoint URL".into()))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(Error("Endpoint URL must start with https:// or http://".into()));
    }
    if kind == ApiProviderKind::Anthropic && base.ends_with("/v1") {
        return Ok(base.trim_end_matches("/v1").trim_end_matches('/').to_string());
    }
    Ok(base)
}

fn read_api_key(secrets: &Secrets, kind: ApiProviderKind) -> Result<Option<String>> {
    let secret_name = secret_name_for_provider(kind.as_str())?;
    let val = secrets
        .get(&secret_name)?
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if val.is_none() && kind.requires_key() {
        return Err(Error(format!(
            "No API key saved for {}. Add one in Settings -> AI.",
            kind.display_name()
        )));
    }
    Ok(val)
}

fn normalize_attachment(att: &AiChatInputAttachment) -> Result<NewAiImage> {
    let mime = att.mime.trim().to_ascii_lowercase();
    if !ALLOWED_IMAGE_MIMES.contains(&mime.as_str()) {
        return Err(Error(format!(
            "Unsupported image type '{mime}'. Allowed: PNG, JPEG, WebP, GIF."
        )));
    }
    let clean_b64: String = att.data_base64.chars().filter(|c| !c.is_whitespace()).collect();
    let raw = B64
        .decode(&clean_b64)
        .map_err(|_| Error("Invalid base64 image attachment".into()))?;
    if raw.is_empty() || raw.len() > MAX_ATTACHMENT_BYTES {
        return Err(Error("Image attachment must be non-empty and under 20 MB.".into()));
    }
    Ok(NewAiImage {
        mime: mime.clone(),
        alt: att.alt.trim().to_string(),
        file_id: None,
        data_url: format!("data:{mime};base64,{clean_b64}"),
        source: "attachment".into(),
    })
}

fn parse_data_url(data_url: &str) -> Option<(String, String)> {
    let rest = data_url.strip_prefix("data:")?;
    let (meta, data) = rest.split_once(',')?;
    let mime = meta.strip_suffix(";base64")?;
    if mime.starts_with("image/") && !data.is_empty() {
        Some((mime.to_string(), data.to_string()))
    } else {
        None
    }
}

fn combined_system_prompt(system_prompt: &str, context_block: Option<&str>) -> Option<String> {
    let sys = system_prompt.trim();
    let ctx = context_block.map(str::trim).unwrap_or("");
    match (sys.is_empty(), ctx.is_empty()) {
        (true, true) => None,
        (false, true) => Some(sys.to_string()),
        (true, false) => Some(ctx.to_string()),
        (false, false) => Some(format!("{sys}\n\n{ctx}")),
    }
}

fn mask_prefixed_tokens(input: &str, prefix: &str, keep_prefix: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    let is_tok = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.';
    while let Some(pos) = rest.find(prefix) {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + prefix.len()..];
        let tok_len = after.bytes().take_while(|b| is_tok(*b)).count();
        if tok_len >= 6 {
            if keep_prefix {
                out.push_str(prefix);
            }
            out.push_str("[REDACTED]");
            rest = &after[tok_len..];
        } else {
            out.push_str(prefix);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

pub fn redact_error_text(raw: &str) -> String {
    let mut s = raw.to_string();
    for pfx in ["Bearer ", "bearer "] {
        s = mask_prefixed_tokens(&s, pfx, true);
    }
    for pfx in ["nvapi-", "sk-", "AIza"] {
        s = mask_prefixed_tokens(&s, pfx, false);
    }
    for q in ["api_key=", "key=", "token="] {
        // Redact sensitive URL query values cleanly regardless of case.
        let lower = s.to_ascii_lowercase();
        let mut out = String::with_capacity(s.len());
        let mut i = 0usize;
        while let Some(rel) = lower[i..].find(q) {
            let start = i + rel;
            let val_start = start + q.len();
            let val_len = s.as_bytes()[val_start..]
                .iter()
                .take_while(|b| !matches!(b, b'&' | b' ' | b'"' | b'\'' | b'\n' | b'\r' | b')' | b'>'))
                .count();
            out.push_str(&s[i..val_start]);
            out.push_str("[REDACTED]");
            i = val_start + val_len;
        }
        out.push_str(&s[i..]);
        s = out;
    }
    s
}

fn extract_api_error(status: reqwest::StatusCode, body: &str) -> String {
    if let Ok(v) = serde_json::from_str::<Value>(body) {
        if let Some(msg) = v.pointer("/error/message").and_then(Value::as_str) {
            return format!("HTTP {status}: {}", redact_error_text(msg));
        }
        if let Some(msg) = v.get("error").and_then(Value::as_str) {
            return format!("HTTP {status}: {}", redact_error_text(msg));
        }
        if let Some(msg) = v.pointer("/detail").and_then(Value::as_str) {
            return format!("HTTP {status}: {}", redact_error_text(msg));
        }
        if let Some(msg) = v.pointer("/message").and_then(Value::as_str) {
            return format!("HTTP {status}: {}", redact_error_text(msg));
        }
        if let Some(msg) = v
            .as_array()
            .and_then(|arr| arr.first())
            .and_then(|item| item.pointer("/error/message"))
            .and_then(Value::as_str)
        {
            return format!("HTTP {status}: {}", redact_error_text(msg));
        }
    }
    let trimmed = body.trim();
    if trimmed.is_empty() {
        format!("Request failed with HTTP {status}")
    } else {
        let preview: String = redact_error_text(trimmed).chars().take(240).collect();
        format!("HTTP {status}: {preview}")
    }
}

pub async fn list_models(
    state: &AiChatState,
    secrets: &Secrets,
    settings: &AiProviderSettings,
) -> Result<Vec<AiModelOption>> {
    let kind = ApiProviderKind::parse(&settings.provider)?;
    let key = read_api_key(secrets, kind)?;
    let base = resolve_base_url(kind, &settings.base_url)?;
    let client = &state.client;

    match kind {
        ApiProviderKind::Anthropic => {
            let url = format!("{base}/v1/models?limit=100");
            let resp = client
                .get(&url)
                .timeout(Duration::from_secs(20))
                .header("x-api-key", key.as_deref().unwrap_or_default())
                .header("anthropic-version", "2023-06-01")
                .send()
                .await
                .map_err(|e| Error(format!("Network error: {e}")))?;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(Error(extract_api_error(status, &text)));
            }
            parse_anthropic_models(&text)
        }
        ApiProviderKind::OpenAi | ApiProviderKind::Custom => {
            let url = format!("{base}/models");
            let mut req = client.get(&url).timeout(Duration::from_secs(20));
            if let Some(k) = key.as_deref() {
                req = req.bearer_auth(k);
            }
            let resp = req
                .send()
                .await
                .map_err(|e| Error(format!("Network error: {e}")))?;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if status.is_success() {
                return parse_openai_or_ollama_models(&text);
            }
            // Fallback for Ollama entered without `/v1` or servers exposing `/api/tags`.
            if kind == ApiProviderKind::Custom && status.as_u16() == 404 {
                let root = base.trim_end_matches("/v1");
                let tags_url = format!("{root}/api/tags");
                if let Ok(r2) = client
                    .get(&tags_url)
                    .timeout(Duration::from_secs(10))
                    .send()
                    .await
                {
                    if r2.status().is_success() {
                        let t2 = r2.text().await.unwrap_or_default();
                        if let Ok(list) = parse_openai_or_ollama_models(&t2) {
                            return Ok(list);
                        }
                    }
                }
            }
            Err(Error(extract_api_error(status, &text)))
        }
        ApiProviderKind::Gemini => {
            let url = format!("{base}/models?pageSize=100");
            let resp = client
                .get(&url)
                .timeout(Duration::from_secs(20))
                .header("x-goog-api-key", key.as_deref().unwrap_or_default())
                .send()
                .await
                .map_err(|e| Error(format!("Network error: {e}")))?;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(Error(extract_api_error(status, &text)));
            }
            parse_gemini_models(&text)
        }
    }
}

pub async fn test_connection(
    state: &AiChatState,
    secrets: &Secrets,
    settings: &AiProviderSettings,
) -> Result<AiConnectionTestResult> {
    let kind = ApiProviderKind::parse(&settings.provider)?;
    let models = list_models(state, secrets, settings).await?;
    let count = models.len();
    let message = if count == 0 {
        format!(
            "Connected to {}, but no models were listed. Enter a model ID manually.",
            kind.display_name()
        )
    } else {
        format!(
            "Connected to {} ({count} model{} available).",
            kind.display_name(),
            if count == 1 { "" } else { "s" }
        )
    };
    Ok(AiConnectionTestResult {
        ok: true,
        message,
        models,
    })
}

fn keep_listed_model(provider: &str, id: &str) -> bool {
    !is_non_chat_model(provider, id) || is_image_only_model(provider, id)
}

fn gemini_version_key(id: &str) -> (u32, u32) {
    // Extract major.minor from e.g. "gemini-3-pro", "gemini-2.5-flash" for newest-first sorting.
    let rest = id
        .trim()
        .strip_prefix("gemini-")
        .unwrap_or(id);
    let mut nums = rest
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<u32>().ok());
    (nums.next().unwrap_or(0), nums.next().unwrap_or(0))
}

fn parse_anthropic_models(raw: &str) -> Result<Vec<AiModelOption>> {
    let v: Value =
        serde_json::from_str(raw).map_err(|e| Error(format!("Invalid models response: {e}")))?;
    let mut out = Vec::new();
    if let Some(arr) = v.get("data").and_then(Value::as_array) {
        for item in arr {
            let Some(id) = item.get("id").and_then(Value::as_str) else {
                continue;
            };
            if !keep_listed_model("anthropic", id) {
                continue;
            }
            let label = item
                .get("display_name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|name| format!("{name} ({id})"))
                .unwrap_or_else(|| id.to_string());
            let created_at = item
                .get("created_at")
                .and_then(Value::as_str)
                .and_then(|s| s.get(..10))
                .and_then(|ymd| ymd.replace('-', "").parse::<i64>().ok());
            out.push(AiModelOption {
                id: id.to_string(),
                label,
                created_at,
            });
        }
    }
    // Preserve Anthropic API newest-first ordering when timestamps are absent, or sort newest date first.
    if out.iter().any(|m| m.created_at.is_some()) {
        out.sort_by_key(|b| std::cmp::Reverse(b.created_at.unwrap_or(0)));
    }
    Ok(out)
}

fn parse_openai_or_ollama_models(raw: &str) -> Result<Vec<AiModelOption>> {
    let v: Value =
        serde_json::from_str(raw).map_err(|e| Error(format!("Invalid models response: {e}")))?;
    let mut out = Vec::new();
    if let Some(arr) = v.get("data").and_then(Value::as_array) {
        for item in arr {
            if let Some(id) = item.get("id").and_then(Value::as_str) {
                if !keep_listed_model("openai", id) {
                    continue;
                }
                let created_at = item.get("created").and_then(Value::as_i64);
                out.push(AiModelOption {
                    id: id.to_string(),
                    label: id.to_string(),
                    created_at,
                });
            }
        }
    } else if let Some(arr) = v.get("models").and_then(Value::as_array) {
        for item in arr {
            if let Some(id) = item
                .get("name")
                .or_else(|| item.get("model"))
                .and_then(Value::as_str)
            {
                if !keep_listed_model("custom", id) {
                    continue;
                }
                out.push(AiModelOption {
                    id: id.to_string(),
                    label: id.to_string(),
                    created_at: None,
                });
            }
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out.dedup_by(|a, b| a.id == b.id);
    out.sort_by(|a, b| {
        b.created_at
            .unwrap_or(0)
            .cmp(&a.created_at.unwrap_or(0))
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(out)
}

fn parse_gemini_models(raw: &str) -> Result<Vec<AiModelOption>> {
    let v: Value =
        serde_json::from_str(raw).map_err(|e| Error(format!("Invalid models response: {e}")))?;
    let mut out = Vec::new();
    if let Some(arr) = v.get("models").and_then(Value::as_array) {
        for item in arr {
            let Some(raw_name) = item.get("name").and_then(Value::as_str) else {
                continue;
            };
            let supports_generate = item
                .get("supportedGenerationMethods")
                .and_then(Value::as_array)
                .map(|m| {
                    m.iter()
                        .filter_map(Value::as_str)
                        .any(|s| s == "generateContent")
                })
                .unwrap_or(true);
            if !supports_generate {
                continue;
            }
            let id = raw_name.strip_prefix("models/").unwrap_or(raw_name);
            if !keep_listed_model("gemini", id) {
                continue;
            }
            let display = item
                .get("displayName")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let label = match display {
                Some(d) if d != id => format!("{d} ({id})"),
                _ => id.to_string(),
            };
            out.push(AiModelOption {
                id: id.to_string(),
                label,
                created_at: None,
            });
        }
    }
    out.sort_by(|a, b| {
        gemini_version_key(&b.id)
            .cmp(&gemini_version_key(&a.id))
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseFrame {
    pub event: Option<String>,
    pub data: String,
}

#[derive(Default)]
pub struct SseParser {
    line_buf: Vec<u8>,
    cur_event: Option<String>,
    cur_data: Vec<String>,
}

impl SseParser {
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<SseFrame> {
        let mut out = Vec::new();
        for &b in bytes {
            if b == b'\n' {
                let mut line = std::mem::take(&mut self.line_buf);
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                self.process_line(&String::from_utf8_lossy(&line), &mut out);
            } else {
                self.line_buf.push(b);
            }
        }
        out
    }

    pub fn finish(&mut self) -> Vec<SseFrame> {
        let mut out = Vec::new();
        if !self.line_buf.is_empty() {
            let mut line = std::mem::take(&mut self.line_buf);
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            self.process_line(&String::from_utf8_lossy(&line), &mut out);
        }
        self.flush(&mut out);
        out
    }

    fn process_line(&mut self, line: &str, out: &mut Vec<SseFrame>) {
        if line.is_empty() {
            self.flush(out);
            return;
        }
        if line.starts_with(':') {
            return;
        }
        if let Some(rest) = line.strip_prefix("event:") {
            self.cur_event = Some(rest.trim_start().to_string());
        } else if let Some(rest) = line.strip_prefix("data:") {
            self.cur_data
                .push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
        }
    }

    fn flush(&mut self, out: &mut Vec<SseFrame>) {
        if self.cur_data.is_empty() && self.cur_event.is_none() {
            return;
        }
        let event = self.cur_event.take();
        let data = self.cur_data.join("\n");
        self.cur_data.clear();
        if !data.is_empty() {
            out.push(SseFrame { event, data });
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ParsedChunk {
    pub text: String,
    pub thinking: String,
    pub images: Vec<(String, String)>, // (mime, base64_data)
    pub done: bool,
}

pub fn parse_sse_frame(kind: ApiProviderKind, frame: &SseFrame) -> Result<ParsedChunk> {
    let data = frame.data.trim();
    if data.is_empty() {
        return Ok(ParsedChunk::default());
    }
    if data == "[DONE]" {
        return Ok(ParsedChunk {
            done: true,
            ..Default::default()
        });
    }
    let val: Value = serde_json::from_str(data)
        .map_err(|e| Error(format!("Malformed SSE JSON from {}: {e}", kind.display_name())))?;

    match kind {
        ApiProviderKind::Anthropic => {
            let evt = frame
                .event
                .as_deref()
                .or_else(|| val.get("type").and_then(Value::as_str))
                .unwrap_or("");
            if evt == "error" || val.get("type").and_then(Value::as_str) == Some("error") {
                let msg = val
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .unwrap_or("Anthropic stream error");
                return Err(Error(msg.to_string()));
            }
            if evt == "message_stop" {
                return Ok(ParsedChunk {
                    done: true,
                    ..Default::default()
                });
            }
            if evt == "content_block_delta" {
                let dtype = val.pointer("/delta/type").and_then(Value::as_str);
                if dtype == Some("text_delta") {
                    let text = val
                        .pointer("/delta/text")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    return Ok(ParsedChunk {
                        text,
                        ..Default::default()
                    });
                }
                if dtype == Some("thinking_delta") {
                    let thinking = val
                        .pointer("/delta/thinking")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    return Ok(ParsedChunk {
                        thinking,
                        ..Default::default()
                    });
                }
            }
            Ok(ParsedChunk::default())
        }
        ApiProviderKind::OpenAi | ApiProviderKind::Custom => {
            let evt = frame
                .event
                .as_deref()
                .or_else(|| val.get("type").and_then(Value::as_str))
                .unwrap_or("");
            if evt == "response.failed" || evt == "error" {
                let msg = val
                    .pointer("/response/error/message")
                    .or_else(|| val.pointer("/error/message"))
                    .and_then(Value::as_str)
                    .unwrap_or("OpenAI stream error");
                return Err(Error(msg.to_string()));
            }
            if let Some(msg) = val.pointer("/error/message").and_then(Value::as_str) {
                return Err(Error(msg.to_string()));
            }
            // OpenAI Responses API events
            if evt == "response.completed" {
                return Ok(ParsedChunk {
                    done: true,
                    ..Default::default()
                });
            }
            if evt == "response.output_text.delta" {
                let text = val
                    .get("delta")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                return Ok(ParsedChunk {
                    text,
                    ..Default::default()
                });
            }
            if evt == "response.reasoning_summary_text.delta" {
                let thinking = val
                    .get("delta")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                return Ok(ParsedChunk {
                    thinking,
                    ..Default::default()
                });
            }

            // Standard Chat Completions API chunks (plus OpenAI-compatible reasoning_content/reasoning)
            let mut text = String::new();
            let mut thinking = String::new();
            if let Some(delta_reasoning) = val
                .pointer("/choices/0/delta/reasoning_content")
                .or_else(|| val.pointer("/choices/0/delta/reasoning"))
            {
                if let Some(s) = delta_reasoning.as_str() {
                    thinking.push_str(s);
                } else if let Some(parts) = delta_reasoning.as_array() {
                    for part in parts {
                        if let Some(t) = part.get("text").and_then(Value::as_str) {
                            thinking.push_str(t);
                        }
                    }
                }
            }
            if let Some(delta_content) = val.pointer("/choices/0/delta/content") {
                if let Some(s) = delta_content.as_str() {
                    text.push_str(s);
                } else if let Some(parts) = delta_content.as_array() {
                    for part in parts {
                        if let Some(t) = part.get("text").and_then(Value::as_str) {
                            text.push_str(t);
                        }
                    }
                }
            }
            Ok(ParsedChunk {
                text,
                thinking,
                ..Default::default()
            })
        }
        ApiProviderKind::Gemini => {
            if let Some(msg) = val.pointer("/error/message").and_then(Value::as_str) {
                return Err(Error(msg.to_string()));
            }
            let mut chunk = ParsedChunk::default();
            if let Some(parts) = val
                .pointer("/candidates/0/content/parts")
                .and_then(Value::as_array)
            {
                for part in parts {
                    let is_thought = part.get("thought").and_then(Value::as_bool) == Some(true);
                    if let Some(t) = part.get("text").and_then(Value::as_str) {
                        if is_thought {
                            chunk.thinking.push_str(t);
                        } else {
                            chunk.text.push_str(t);
                        }
                    }
                    if let Some(inline) = part.get("inlineData") {
                        let mime = inline
                            .get("mimeType")
                            .and_then(Value::as_str)
                            .unwrap_or("image/png");
                        if let Some(b64) = inline.get("data").and_then(Value::as_str) {
                            if ALLOWED_IMAGE_MIMES.contains(&mime) && !b64.is_empty() {
                                chunk.images.push((mime.to_string(), b64.to_string()));
                            }
                        }
                    }
                }
            }
            if chunk.text.is_empty() && chunk.thinking.is_empty() && chunk.images.is_empty() {
                if let Some(reason) = val
                    .pointer("/promptFeedback/blockReason")
                    .and_then(Value::as_str)
                {
                    return Err(Error(format!("Gemini blocked prompt: {reason}")));
                }
            }
            Ok(chunk)
        }
    }
}

#[derive(Clone)]
struct TurnSnapshot {
    role: String,
    text: String,
    images: Vec<(String, String)>, // (mime, b64)
}

fn build_turns(messages: &[AiMessageRecord]) -> Vec<TurnSnapshot> {
    let mut out = Vec::new();
    for m in messages {
        if m.role != "user" && m.role != "assistant" {
            continue;
        }
        let images: Vec<(String, String)> = if m.role == "user" {
            m.images
                .iter()
                .filter_map(|img| parse_data_url(&img.data_url))
                .collect()
        } else {
            Vec::new()
        };
        if m.content.trim().is_empty() && images.is_empty() {
            continue;
        }
        out.push(TurnSnapshot {
            role: m.role.clone(),
            text: m.content.clone(),
            images,
        });
    }
    out
}

fn coalesce_turns(turns: Vec<TurnSnapshot>) -> Vec<TurnSnapshot> {
    let mut out: Vec<TurnSnapshot> = Vec::new();
    for t in turns {
        if let Some(prev) = out.last_mut().filter(|p| p.role == t.role) {
            if !t.text.is_empty() {
                if !prev.text.is_empty() {
                    prev.text.push_str("\n\n");
                }
                prev.text.push_str(&t.text);
            }
            prev.images.extend(t.images);
        } else {
            out.push(t);
        }
    }
    // Anthropic & Gemini require conversation to start with a user turn.
    if let Some(first_user) = out.iter().position(|t| t.role == "user") {
        out.drain(0..first_user);
    } else {
        out.clear();
    }
    out
}

#[derive(Debug, Clone)]
pub struct BuiltProviderRequest {
    pub use_responses_api: bool,
    pub had_effort_params: bool,
    pub body: Value,
}

fn build_request_body(
    kind: ApiProviderKind,
    settings: &AiProviderSettings,
    system_prompt: Option<&str>,
    turns: Vec<TurnSnapshot>,
    plan: &EffortPlan,
    omit_temperature_override: bool,
) -> BuiltProviderRequest {
    let base_max = settings.max_tokens.clamp(64, 128_000);
    let max_tokens = plan
        .min_required_max_tokens
        .map(|req| base_max.max(req).min(128_000))
        .unwrap_or(base_max);
    let temp = if omit_temperature_override || plan.omit_temperature {
        None
    } else {
        settings.temperature.filter(|t| t.is_finite())
    };

    match kind {
        ApiProviderKind::Anthropic => {
            let msgs: Vec<Value> = coalesce_turns(turns)
                .into_iter()
                .map(|t| {
                    let mut content = Vec::new();
                    for (mime, b64) in t.images {
                        content.push(json!({
                            "type": "image",
                            "source": {
                                "type": "base64",
                                "media_type": mime,
                                "data": b64,
                            }
                        }));
                    }
                    if !t.text.is_empty() || content.is_empty() {
                        content.push(json!({
                            "type": "text",
                            "text": t.text,
                        }));
                    }
                    json!({
                        "role": t.role,
                        "content": content,
                    })
                })
                .collect();
            let mut body = json!({
                "model": settings.model.trim(),
                "max_tokens": max_tokens,
                "stream": true,
                "messages": msgs,
            });
            if let Some(sys) = system_prompt {
                body["system"] = Value::String(sys.to_string());
            }

            let mut had_effort_params = false;
            if plan.protocol == "anthropic_adaptive" {
                if plan.provider_effort_value.is_some() || plan.include_summary {
                    let mut thinking = json!({ "type": "adaptive" });
                    if plan.include_summary {
                        thinking["display"] = json!("summarized");
                    }
                    body["thinking"] = thinking;
                    had_effort_params = true;
                }
                if let Some(eff) = &plan.provider_effort_value {
                    body["output_config"] = json!({ "effort": eff });
                    had_effort_params = true;
                }
            } else if plan.protocol == "anthropic_budget" {
                if let Some(budget) = plan.budget_tokens {
                    body["thinking"] = json!({
                        "type": "enabled",
                        "budget_tokens": budget,
                    });
                    had_effort_params = true;
                }
            }

            if !had_effort_params {
                if let Some(t) = temp {
                    body["temperature"] = json!(t.clamp(0.0, 1.0));
                }
            }

            BuiltProviderRequest {
                use_responses_api: false,
                had_effort_params,
                body,
            }
        }
        ApiProviderKind::OpenAi => {
            let use_responses = plan.include_summary && plan.protocol == "openai_reasoning";
            if use_responses {
                let input: Vec<Value> = turns
                    .into_iter()
                    .map(|t| {
                        if t.images.is_empty() {
                            json!({ "role": t.role, "content": t.text })
                        } else {
                            let mut parts = Vec::new();
                            if !t.text.is_empty() {
                                parts.push(json!({
                                    "type": if t.role == "assistant" { "output_text" } else { "input_text" },
                                    "text": t.text
                                }));
                            }
                            for (mime, b64) in t.images {
                                parts.push(json!({
                                    "type": "input_image",
                                    "image_url": format!("data:{mime};base64,{b64}")
                                }));
                            }
                            json!({ "role": t.role, "content": parts })
                        }
                    })
                    .collect();
                let mut body = json!({
                    "model": settings.model.trim(),
                    "stream": true,
                    "input": input,
                    "max_output_tokens": max_tokens,
                });
                if let Some(sys) = system_prompt {
                    body["instructions"] = Value::String(sys.to_string());
                }
                let mut reasoning_obj = serde_json::Map::new();
                if let Some(eff) = &plan.provider_effort_value {
                    reasoning_obj.insert("effort".into(), json!(eff));
                }
                if plan.include_summary {
                    reasoning_obj.insert("summary".into(), json!("auto"));
                }
                let had_effort_params = !reasoning_obj.is_empty();
                if had_effort_params {
                    body["reasoning"] = Value::Object(reasoning_obj);
                }
                if !had_effort_params {
                    if let Some(t) = temp {
                        body["temperature"] = json!(t.clamp(0.0, 2.0));
                    }
                }
                BuiltProviderRequest {
                    use_responses_api: true,
                    had_effort_params,
                    body,
                }
            } else {
                let mut msgs: Vec<Value> = Vec::new();
                if let Some(sys) = system_prompt {
                    msgs.push(json!({ "role": "system", "content": sys }));
                }
                for t in turns {
                    if t.images.is_empty() {
                        msgs.push(json!({ "role": t.role, "content": t.text }));
                    } else {
                        let mut parts = Vec::new();
                        if !t.text.is_empty() {
                            parts.push(json!({ "type": "text", "text": t.text }));
                        }
                        for (mime, b64) in t.images {
                            parts.push(json!({
                                "type": "image_url",
                                "image_url": {
                                    "url": format!("data:{mime};base64,{b64}")
                                }
                            }));
                        }
                        msgs.push(json!({ "role": t.role, "content": parts }));
                    }
                }
                let mut body = json!({
                    "model": settings.model.trim(),
                    "stream": true,
                    "messages": msgs,
                    "max_completion_tokens": max_tokens,
                });
                let mut had_effort_params = false;
                if let Some(eff) = &plan.provider_effort_value {
                    body["reasoning_effort"] = json!(eff);
                    had_effort_params = true;
                }
                if let Some(t) = temp {
                    body["temperature"] = json!(t.clamp(0.0, 2.0));
                }
                BuiltProviderRequest {
                    use_responses_api: false,
                    had_effort_params,
                    body,
                }
            }
        }
        ApiProviderKind::Custom => {
            let mut msgs: Vec<Value> = Vec::new();
            if let Some(sys) = system_prompt {
                msgs.push(json!({ "role": "system", "content": sys }));
            }
            for t in turns {
                if t.images.is_empty() {
                    msgs.push(json!({ "role": t.role, "content": t.text }));
                } else {
                    let mut parts = Vec::new();
                    if !t.text.is_empty() {
                        parts.push(json!({ "type": "text", "text": t.text }));
                    }
                    for (mime, b64) in t.images {
                        parts.push(json!({
                            "type": "image_url",
                            "image_url": {
                                "url": format!("data:{mime};base64,{b64}")
                            }
                        }));
                    }
                    msgs.push(json!({ "role": t.role, "content": parts }));
                }
            }
            let mut body = json!({
                "model": settings.model.trim(),
                "stream": true,
                "messages": msgs,
                "max_tokens": max_tokens,
            });
            let mut had_effort_params = false;
            if plan.protocol == "openai_chat_effort" {
                if let Some(eff) = &plan.provider_effort_value {
                    body["reasoning_effort"] = json!(eff);
                    had_effort_params = true;
                }
            }
            if let Some(t) = temp {
                body["temperature"] = json!(t.clamp(0.0, 2.0));
            }
            BuiltProviderRequest {
                use_responses_api: false,
                had_effort_params,
                body,
            }
        }
        ApiProviderKind::Gemini => {
            let contents: Vec<Value> = coalesce_turns(turns)
                .into_iter()
                .map(|t| {
                    let role = if t.role == "assistant" { "model" } else { "user" };
                    let mut parts = Vec::new();
                    if !t.text.is_empty() {
                        parts.push(json!({ "text": t.text }));
                    }
                    for (mime, b64) in t.images {
                        parts.push(json!({
                            "inlineData": {
                                "mimeType": mime,
                                "data": b64,
                            }
                        }));
                    }
                    if parts.is_empty() {
                        parts.push(json!({ "text": "" }));
                    }
                    json!({ "role": role, "parts": parts })
                })
                .collect();
            let mut gen_cfg = json!({
                "maxOutputTokens": max_tokens,
            });
            if let Some(t) = temp {
                gen_cfg["temperature"] = json!(t.clamp(0.0, 2.0));
            }

            let mut thinking_cfg = serde_json::Map::new();
            if plan.protocol == "gemini_level" {
                if let Some(lvl) = &plan.provider_effort_value {
                    thinking_cfg.insert("thinkingLevel".into(), json!(lvl));
                }
            } else if plan.protocol == "gemini_budget" {
                if let Some(budget) = plan.budget_tokens {
                    thinking_cfg.insert("thinkingBudget".into(), json!(budget));
                }
            }
            if plan.include_summary {
                thinking_cfg.insert("includeThoughts".into(), json!(true));
            }
            let had_effort_params = !thinking_cfg.is_empty();
            if had_effort_params {
                gen_cfg["thinkingConfig"] = Value::Object(thinking_cfg);
            }

            let mut body = json!({
                "contents": contents,
                "generationConfig": gen_cfg,
            });
            if let Some(sys) = system_prompt {
                body["systemInstruction"] = json!({
                    "parts": [{ "text": sys }]
                });
            }
            BuiltProviderRequest {
                use_responses_api: false,
                had_effort_params,
                body,
            }
        }
    }
}

async fn send_provider_request(
    client: &reqwest::Client,
    kind: ApiProviderKind,
    base: &str,
    model: &str,
    key: Option<&str>,
    built: &BuiltProviderRequest,
) -> Result<reqwest::Response> {
    let url = match kind {
        ApiProviderKind::Anthropic => format!("{base}/v1/messages"),
        ApiProviderKind::OpenAi => {
            if built.use_responses_api {
                format!("{base}/responses")
            } else {
                format!("{base}/chat/completions")
            }
        }
        ApiProviderKind::Custom => format!("{base}/chat/completions"),
        ApiProviderKind::Gemini => {
            let clean_model = model.trim().strip_prefix("models/").unwrap_or(model.trim());
            let mut u = url::Url::parse(&format!("{base}/models"))
                .map_err(|_| Error("Invalid Gemini endpoint URL".into()))?;
            {
                let mut segs = u.path_segments_mut().map_err(|_| Error("Invalid URL".into()))?;
                segs.push(&format!("{clean_model}:streamGenerateContent"));
            }
            u.set_query(Some("alt=sse"));
            u.to_string()
        }
    };

    let mut req = client.post(&url).json(&built.body);
    match kind {
        ApiProviderKind::Anthropic => {
            req = req
                .header("x-api-key", key.unwrap_or_default())
                .header("anthropic-version", "2023-06-01");
        }
        ApiProviderKind::OpenAi | ApiProviderKind::Custom => {
            if let Some(k) = key {
                req = req.bearer_auth(k);
            }
        }
        ApiProviderKind::Gemini => {
            req = req.header("x-goog-api-key", key.unwrap_or_default());
        }
    }

    req.send()
        .await
        .map_err(|e| Error(format!("Network error: {e}")))
}

pub async fn stream_chat(
    db: &Db,
    secrets: &Secrets,
    state: &AiChatState,
    req: AiChatSendRequest,
    channel: Channel<AiStreamEvent>,
) -> Result<()> {
    let kind = ApiProviderKind::parse(&req.provider.provider)?;
    if req.provider.model.trim().is_empty() {
        return Err(Error("Select or enter a model ID first.".into()));
    }
    let key = read_api_key(secrets, kind)?;
    stream_chat_with_key(db, state, req, key, |ev| {
        let _ = channel.send(ev);
    })
    .await
}

async fn stream_chat_with_key<F>(
    db: &Db,
    state: &AiChatState,
    req: AiChatSendRequest,
    key: Option<String>,
    mut emit: F,
) -> Result<()>
where
    F: FnMut(AiStreamEvent),
{
    let kind = ApiProviderKind::parse(&req.provider.provider)?;
    let model_id = req.provider.model.trim().to_string();
    if model_id.is_empty() {
        return Err(Error("Select or enter a model ID first.".into()));
    }
    let base = resolve_base_url(kind, &req.provider.base_url)?;

    let caps = lookup_capabilities(kind.as_str(), &model_id, req.provider.accepts_reasoning_effort);
    let requested_effort = EffortLevel::parse(&req.effort).unwrap_or(EffortLevel::Auto);
    let known_unsupported = state.is_effort_unsupported(kind.as_str(), &model_id);
    let plan = plan_effort_parameters(&caps, requested_effort, req.show_reasoning, known_unsupported);

    let (chat_id, user_message, turns) = if let Some(ref regen_id) = req.regenerate_message_id {
        let cid = match req.chat_id {
            Some(c) => c,
            None => db.ai_ensure_chat(&req.page_id)?,
        };
        db.ai_truncate_from(&cid, regen_id)?;
        let msgs = db.ai_load_chat_messages(&cid)?;
        let turns = build_turns(&msgs);
        if turns.is_empty() {
            return Err(Error("Nothing to regenerate from.".into()));
        }
        (cid, None, turns)
    } else {
        let user_text = req.user_text.trim().to_string();
        if user_text.is_empty() && req.attachments.is_empty() {
            return Err(Error("Message is empty.".into()));
        }
        let mut norm_imgs = Vec::with_capacity(req.attachments.len());
        for att in &req.attachments {
            norm_imgs.push(normalize_attachment(att)?);
        }
        let cid = match req.chat_id {
            Some(c) => c,
            None => db.ai_ensure_chat(&req.page_id)?,
        };
        let u_msg = db.ai_insert_message_with_effort(
            &cid,
            "user",
            kind.as_str(),
            &model_id,
            plan.effective_effort.as_str(),
            &user_text,
            None,
            &norm_imgs,
        )?;
        let msgs = db.ai_load_chat_messages(&cid)?;
        let turns = build_turns(&msgs);
        (cid, Some(u_msg), turns)
    };

    let _ = db.ai_set_chat_options(
        &req.page_id,
        Some(&chat_id),
        kind.as_str(),
        &model_id,
        plan.effective_effort.as_str(),
        req.show_reasoning,
    );

    let a_msg = db.ai_insert_message_with_effort(
        &chat_id,
        "assistant",
        kind.as_str(),
        &model_id,
        plan.effective_effort.as_str(),
        "",
        None,
        &[],
    )?;
    let assistant_id = a_msg.id.clone();

    emit(AiStreamEvent::Started {
        chat_id: chat_id.clone(),
        user_message: user_message.map(Box::new),
        assistant_message: Box::new(a_msg),
    });

    if let Some(reason) = &plan.strip_reason {
        emit(AiStreamEvent::Notice {
            message: reason.clone(),
            code: Some("effort_stripped".into()),
            provider: Some(kind.as_str().into()),
            model: Some(model_id.clone()),
        });
    }

    let (mut cancel_rx, _guard) = state.register(req.request_id.clone());
    let sys_prompt = combined_system_prompt(&req.system_prompt, req.context_block.as_deref());

    let built = build_request_body(kind, &req.provider, sys_prompt.as_deref(), turns.clone(), &plan, false);

    // Wait for initial HTTP response while allowing immediate `Stop` cancellation during long high-effort thinking.
    let initial_resp = tokio::select! {
        changed = cancel_rx.changed() => {
            if changed.is_ok() && *cancel_rx.borrow() {
                let _ = db.ai_update_message_with_reasoning(&assistant_id, "", "", None);
                emit(AiStreamEvent::Done {
                    content: String::new(),
                    reasoning: String::new(),
                    stopped: true,
                });
                return Ok(());
            }
            send_provider_request(&state.client, kind, &base, &model_id, key.as_deref(), &built).await
        }
        res = send_provider_request(&state.client, kind, &base, &model_id, key.as_deref(), &built) => res
    };

    let mut resp = match initial_resp {
        Ok(r) => r,
        Err(e) => {
            let _ = db.ai_update_message_with_reasoning(&assistant_id, "", "", Some(&e.0));
            emit(AiStreamEvent::Error { message: e.0.clone() });
            return Err(e);
        }
    };

    if !resp.status().is_success() {
        let status = resp.status();
        let err_body = resp.text().await.unwrap_or_default();
        let temp_issue = err_body.to_ascii_lowercase().contains("temperature");
        let effort_issue = status.as_u16() == 400
            && built.had_effort_params
            && is_unsupported_effort_http_error(&err_body);

        if effort_issue {
            state.mark_effort_unsupported(kind.as_str(), &model_id);
            emit(AiStreamEvent::Notice {
                message: "Effort isn't supported by this model; sent without it".into(),
                code: Some("effort_unsupported".into()),
                provider: Some(kind.as_str().into()),
                model: Some(model_id.clone()),
            });
            let fallback_plan =
                plan_effort_parameters(&caps, EffortLevel::Auto, false, true);
            let retry_built = build_request_body(
                kind,
                &req.provider,
                sys_prompt.as_deref(),
                turns,
                &fallback_plan,
                temp_issue,
            );
            resp = send_provider_request(
                &state.client,
                kind,
                &base,
                &model_id,
                key.as_deref(),
                &retry_built,
            )
            .await?;
            if !resp.status().is_success() {
                let s2 = resp.status();
                let b2 = resp.text().await.unwrap_or_default();
                let msg = extract_api_error(s2, &b2);
                let _ = db.ai_update_message_with_reasoning(&assistant_id, "", "", Some(&msg));
                emit(AiStreamEvent::Error { message: msg.clone() });
                return Err(Error(msg));
            }
        } else if status.as_u16() == 400
            && temp_issue
            && (built.body.get("temperature").is_some()
                || built.body.pointer("/generationConfig/temperature").is_some())
        {
            let retry_built = build_request_body(
                kind,
                &req.provider,
                sys_prompt.as_deref(),
                turns,
                &plan,
                true,
            );
            resp = send_provider_request(
                &state.client,
                kind,
                &base,
                &model_id,
                key.as_deref(),
                &retry_built,
            )
            .await?;
            if !resp.status().is_success() {
                let s2 = resp.status();
                let b2 = resp.text().await.unwrap_or_default();
                let msg = extract_api_error(s2, &b2);
                let _ = db.ai_update_message_with_reasoning(&assistant_id, "", "", Some(&msg));
                emit(AiStreamEvent::Error { message: msg.clone() });
                return Err(Error(msg));
            }
        } else {
            let msg = extract_api_error(status, &err_body);
            let _ = db.ai_update_message_with_reasoning(&assistant_id, "", "", Some(&msg));
            emit(AiStreamEvent::Error { message: msg.clone() });
            return Err(Error(msg));
        }
    }

    let mut parser = SseParser::default();
    let mut stream = resp.bytes_stream();
    let mut full_text = String::new();
    let mut full_reasoning = String::new();
    let mut stopped = false;
    let mut last_flush = Instant::now();

    'stream: loop {
        tokio::select! {
            changed = cancel_rx.changed() => {
                if changed.is_ok() && *cancel_rx.borrow() {
                    stopped = true;
                    break 'stream;
                }
            }
            item = stream.next() => {
                match item {
                    Some(Ok(bytes)) => {
                        for frame in parser.feed(&bytes) {
                            match parse_sse_frame(kind, &frame) {
                                Ok(parsed) => {
                                    if !parsed.thinking.is_empty()
                                        && (plan.include_summary || kind == ApiProviderKind::Custom)
                                    {
                                        full_reasoning.push_str(&parsed.thinking);
                                        emit(AiStreamEvent::Thinking { text: parsed.thinking });
                                    }
                                    if !parsed.text.is_empty() {
                                        full_text.push_str(&parsed.text);
                                        emit(AiStreamEvent::Delta { text: parsed.text });
                                    }
                                    for (mime, b64) in parsed.images {
                                        let rec = db.ai_append_message_image(&assistant_id, &NewAiImage {
                                            mime: mime.clone(),
                                            alt: "Generated image".into(),
                                            file_id: None,
                                            data_url: format!("data:{mime};base64,{b64}"),
                                            source: "generated".into(),
                                        })?;
                                        emit(AiStreamEvent::Image { image: rec });
                                    }
                                    if parsed.done {
                                        break 'stream;
                                    }
                                }
                                Err(e) => {
                                    let _ = db.ai_update_message_with_reasoning(&assistant_id, &full_text, &full_reasoning, Some(&e.0));
                                    emit(AiStreamEvent::Error { message: e.0.clone() });
                                    return Err(e);
                                }
                            }
                        }
                        if last_flush.elapsed() >= Duration::from_millis(600) && (!full_text.is_empty() || !full_reasoning.is_empty()) {
                            let _ = db.ai_update_message_with_reasoning(&assistant_id, &full_text, &full_reasoning, None);
                            last_flush = Instant::now();
                        }
                    }
                    Some(Err(e)) => {
                        let msg = format!("Stream interrupted: {e}");
                        let _ = db.ai_update_message_with_reasoning(&assistant_id, &full_text, &full_reasoning, Some(&msg));
                        emit(AiStreamEvent::Error { message: msg.clone() });
                        return Err(Error(msg));
                    }
                    None => break 'stream,
                }
            }
        }
    }

    if !stopped {
        for frame in parser.finish() {
            match parse_sse_frame(kind, &frame) {
                Ok(parsed) => {
                    if !parsed.thinking.is_empty()
                        && (plan.include_summary || kind == ApiProviderKind::Custom)
                    {
                        full_reasoning.push_str(&parsed.thinking);
                        emit(AiStreamEvent::Thinking { text: parsed.thinking });
                    }
                    if !parsed.text.is_empty() {
                        full_text.push_str(&parsed.text);
                        emit(AiStreamEvent::Delta { text: parsed.text });
                    }
                    for (mime, b64) in parsed.images {
                        let rec = db.ai_append_message_image(
                            &assistant_id,
                            &NewAiImage {
                                mime: mime.clone(),
                                alt: "Generated image".into(),
                                file_id: None,
                                data_url: format!("data:{mime};base64,{b64}"),
                                source: "generated".into(),
                            },
                        )?;
                        emit(AiStreamEvent::Image { image: rec });
                    }
                }
                Err(e) => {
                    let _ = db.ai_update_message_with_reasoning(&assistant_id, &full_text, &full_reasoning, Some(&e.0));
                    emit(AiStreamEvent::Error {
                        message: e.0.clone(),
                    });
                    return Err(e);
                }
            }
        }
    }

    db.ai_update_message_with_reasoning(&assistant_id, &full_text, &full_reasoning, None)?;
    emit(AiStreamEvent::Done {
        content: full_text,
        reasoning: full_reasoning,
        stopped,
    });
    Ok(())
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiImageGenRequest {
    pub page_id: String,
    pub chat_id: Option<String>,
    pub provider: AiProviderSettings,
    pub prompt: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiImageGenResult {
    pub chat_id: String,
    pub user_message: AiMessageRecord,
    pub assistant_message: AiMessageRecord,
}

pub async fn generate_image(
    db: &Db,
    secrets: &Secrets,
    state: &AiChatState,
    req: AiImageGenRequest,
) -> Result<AiImageGenResult> {
    let kind = ApiProviderKind::parse(&req.provider.provider)?;
    if !matches!(kind, ApiProviderKind::OpenAi | ApiProviderKind::Gemini) {
        return Err(Error(
            "Image generation is only supported with OpenAI or Gemini.".into(),
        ));
    }
    let prompt = req.prompt.trim();
    if prompt.is_empty() {
        return Err(Error("Enter an image description first.".into()));
    }
    let key = read_api_key(secrets, kind)?;
    let base = resolve_base_url(kind, &req.provider.base_url)?;
    let chat_id = match req.chat_id {
        Some(c) => c,
        None => db.ai_ensure_chat(&req.page_id)?,
    };

    let (caption, images, used_model) = match kind {
        ApiProviderKind::OpenAi => {
            let configured = req.provider.model.trim();
            let model = if configured.contains("image") || configured.starts_with("dall-e") {
                configured.to_string()
            } else {
                "gpt-image-1".to_string()
            };
            let mut body = json!({
                "model": model,
                "prompt": prompt,
                "n": 1,
                "size": "1024x1024",
            });
            if model.starts_with("dall-e") {
                body["response_format"] = json!("b64_json");
            }
            let resp = state
                .client
                .post(format!("{base}/images/generations"))
                .timeout(Duration::from_secs(90))
                .bearer_auth(key.as_deref().unwrap_or_default())
                .json(&body)
                .send()
                .await
                .map_err(|e| Error(format!("Network error: {e}")))?;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(Error(extract_api_error(status, &text)));
            }
            let val: Value =
                serde_json::from_str(&text).map_err(|e| Error(format!("Invalid JSON: {e}")))?;
            let mut imgs = Vec::new();
            if let Some(arr) = val.get("data").and_then(Value::as_array) {
                for item in arr {
                    if let Some(b64) = item.get("b64_json").and_then(Value::as_str) {
                        imgs.push(NewAiImage {
                            mime: "image/png".into(),
                            alt: prompt.to_string(),
                            file_id: None,
                            data_url: format!("data:image/png;base64,{b64}"),
                            source: "generated".into(),
                        });
                    } else if let Some(img_url) = item.get("url").and_then(Value::as_str) {
                        let parsed = url::Url::parse(img_url)
                            .map_err(|_| Error("Invalid image URL returned".into()))?;
                        if parsed.scheme() != "https" {
                            return Err(Error("Generated image URL must be HTTPS".into()));
                        }
                        let r_img = state
                            .client
                            .get(img_url)
                            .timeout(Duration::from_secs(45))
                            .send()
                            .await
                            .map_err(|e| Error(format!("Image download failed: {e}")))?;
                        let ct = r_img
                            .headers()
                            .get(reqwest::header::CONTENT_TYPE)
                            .and_then(|v| v.to_str().ok())
                            .and_then(|v| v.split(';').next())
                            .unwrap_or("image/png")
                            .to_ascii_lowercase();
                        let mime = if ALLOWED_IMAGE_MIMES.contains(&ct.as_str()) {
                            ct
                        } else {
                            "image/png".into()
                        };
                        let bytes = r_img
                            .bytes()
                            .await
                            .map_err(|e| Error(format!("Image download failed: {e}")))?;
                        if bytes.len() > MAX_GENERATED_IMAGE_BYTES {
                            return Err(Error("Generated image exceeds 25 MB limit".into()));
                        }
                        let b64 = B64.encode(&bytes);
                        imgs.push(NewAiImage {
                            mime: mime.clone(),
                            alt: prompt.to_string(),
                            file_id: None,
                            data_url: format!("data:{mime};base64,{b64}"),
                            source: "generated".into(),
                        });
                    }
                }
            }
            if imgs.is_empty() {
                return Err(Error("OpenAI returned no generated image data.".into()));
            }
            (String::new(), imgs, model)
        }
        ApiProviderKind::Gemini => {
            let configured = req.provider.model.trim().strip_prefix("models/").unwrap_or(req.provider.model.trim());
            let model = if configured.contains("image") {
                configured.to_string()
            } else {
                "gemini-2.5-flash-image".to_string()
            };
            let mut u = url::Url::parse(&format!("{base}/models"))
                .map_err(|_| Error("Invalid Gemini URL".into()))?;
            {
                let mut segs = u.path_segments_mut().map_err(|_| Error("Invalid URL".into()))?;
                segs.push(&format!("{model}:generateContent"));
            }
            let body = json!({
                "contents": [{ "role": "user", "parts": [{ "text": prompt }] }],
                "generationConfig": { "responseModalities": ["TEXT", "IMAGE"] }
            });
            let resp = state
                .client
                .post(u)
                .timeout(Duration::from_secs(90))
                .header("x-goog-api-key", key.as_deref().unwrap_or_default())
                .json(&body)
                .send()
                .await
                .map_err(|e| Error(format!("Network error: {e}")))?;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(Error(extract_api_error(status, &text)));
            }
            let val: Value =
                serde_json::from_str(&text).map_err(|e| Error(format!("Invalid JSON: {e}")))?;
            let mut caption = String::new();
            let mut imgs = Vec::new();
            if let Some(parts) = val
                .pointer("/candidates/0/content/parts")
                .and_then(Value::as_array)
            {
                for part in parts {
                    if let Some(t) = part.get("text").and_then(Value::as_str) {
                        caption.push_str(t);
                    }
                    if let Some(inline) = part.get("inlineData") {
                        let mime = inline
                            .get("mimeType")
                            .and_then(Value::as_str)
                            .unwrap_or("image/png")
                            .to_ascii_lowercase();
                        if let Some(b64) = inline.get("data").and_then(Value::as_str) {
                            if ALLOWED_IMAGE_MIMES.contains(&mime.as_str()) && !b64.is_empty() {
                                imgs.push(NewAiImage {
                                    mime: mime.clone(),
                                    alt: prompt.to_string(),
                                    file_id: None,
                                    data_url: format!("data:{mime};base64,{b64}"),
                                    source: "generated".into(),
                                });
                            }
                        }
                    }
                }
            }
            if imgs.is_empty() {
                return Err(Error(
                    "Gemini did not return an image. Select a Gemini image-capable model in Settings -> AI.".into(),
                ));
            }
            (caption, imgs, model)
        }
        _ => unreachable!(),
    };

    let user_message = db.ai_insert_message(
        &chat_id,
        "user",
        kind.as_str(),
        &used_model,
        &format!("Generate image: {prompt}"),
        None,
        &[],
    )?;
    let assistant_message = db.ai_insert_message(
        &chat_id,
        "assistant",
        kind.as_str(),
        &used_model,
        &caption,
        None,
        &images,
    )?;

    Ok(AiImageGenResult {
        chat_id,
        user_message,
        assistant_message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_split_anthropic_sse_chunks() {
        let mut p = SseParser::default();
        let c1 = b"event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_de";
        let c2 = b"lta\",\"text\":\"Kernel \"}}\n\nevent: content_block_delta\r\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"stack\"}}\r\n\r\nevent: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";
        assert!(p.feed(c1).is_empty());
        let frames = p.feed(c2);
        assert_eq!(frames.len(), 3);
        assert_eq!(
            parse_sse_frame(ApiProviderKind::Anthropic, &frames[0]).unwrap().text,
            "Kernel "
        );
        assert_eq!(
            parse_sse_frame(ApiProviderKind::Anthropic, &frames[1]).unwrap().text,
            "stack"
        );
        assert!(parse_sse_frame(ApiProviderKind::Anthropic, &frames[2]).unwrap().done);
    }

    #[test]
    fn parses_openai_sse_and_done() {
        let mut p = SseParser::default();
        let raw = concat!(
            ": keep-alive\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Hello \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":[{\"type\":\"text\",\"text\":\"$O(n)$\"}]}}]}\n\n",
            "data: [DONE]\n\n"
        );
        let frames = p.feed(raw.as_bytes());
        assert_eq!(frames.len(), 3);
        assert_eq!(
            parse_sse_frame(ApiProviderKind::OpenAi, &frames[0]).unwrap().text,
            "Hello "
        );
        assert_eq!(
            parse_sse_frame(ApiProviderKind::OpenAi, &frames[1]).unwrap().text,
            "$O(n)$"
        );
        assert!(parse_sse_frame(ApiProviderKind::OpenAi, &frames[2]).unwrap().done);
    }

    #[test]
    fn parses_gemini_text_and_inline_image() {
        let mut p = SseParser::default();
        let raw = "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Diagram:\"},{\"inlineData\":{\"mimeType\":\"image/png\",\"data\":\"iVBORw0=\"}}]}}]}\n\n";
        let frames = p.feed(raw.as_bytes());
        let chunk = parse_sse_frame(ApiProviderKind::Gemini, &frames[0]).unwrap();
        assert_eq!(chunk.text, "Diagram:");
        assert_eq!(
            chunk.images,
            vec![("image/png".to_string(), "iVBORw0=".to_string())]
        );
    }

    #[test]
    fn surfaces_sse_errors_and_parses_model_lists() {
        let frame = SseFrame {
            event: Some("error".into()),
            data: "{\"type\":\"error\",\"error\":{\"message\":\"rate limited\"}}".into(),
        };
        let err = parse_sse_frame(ApiProviderKind::Anthropic, &frame).unwrap_err();
        assert!(err.0.contains("rate limited"));

        let g_models = parse_gemini_models(
            "{\"models\":[{\"name\":\"models/gemini-2.5-flash\",\"displayName\":\"Gemini 2.5 Flash\",\"supportedGenerationMethods\":[\"generateContent\"]},{\"name\":\"models/embedding-001\",\"supportedGenerationMethods\":[\"embedContent\"]}]}",
        )
        .unwrap();
        assert_eq!(g_models.len(), 1);
        assert_eq!(g_models[0].id, "gemini-2.5-flash");
    }

    #[test]
    fn validates_attachments_and_coalesces_turns() {
        let att = AiChatInputAttachment {
            mime: "image/svg+xml".into(),
            data_base64: "PHN2Zz4=".into(),
            alt: "".into(),
        };
        assert!(normalize_attachment(&att).is_err());

        let turns = vec![
            TurnSnapshot {
                role: "assistant".into(),
                text: "stale".into(),
                images: vec![],
            },
            TurnSnapshot {
                role: "user".into(),
                text: "First".into(),
                images: vec![],
            },
            TurnSnapshot {
                role: "user".into(),
                text: "Second".into(),
                images: vec![],
            },
        ];
        let coalesced = coalesce_turns(turns);
        assert_eq!(coalesced.len(), 1);
        assert_eq!(coalesced[0].text, "First\n\nSecond");
    }

    #[test]
    fn builds_anthropic_adaptive_and_budget_request_bodies() {
        let turns = vec![TurnSnapshot {
            role: "user".into(),
            text: "Derive Bayes rule".into(),
            images: vec![],
        }];

        // Anthropic Claude 4.6+ adaptive thinking: `thinking.type = adaptive`, `output_config.effort`, omits `temperature`.
        let mut s46 = AiProviderSettings {
            provider: "anthropic".into(),
            model: "claude-opus-4-6".into(),
            base_url: String::new(),
            max_tokens: 4096,
            temperature: Some(0.7),
            accepts_reasoning_effort: false,
        };
        let caps46 = lookup_capabilities("anthropic", &s46.model, false);
        let plan46 = plan_effort_parameters(&caps46, EffortLevel::Max, true, false);
        let req46 = build_request_body(ApiProviderKind::Anthropic, &s46, Some("Sys"), turns.clone(), &plan46, false);
        assert!(req46.had_effort_params);
        assert_eq!(req46.body["thinking"]["type"], "adaptive");
        assert_eq!(req46.body["thinking"]["display"], "summarized");
        assert_eq!(req46.body["output_config"]["effort"], "max");
        assert!(req46.body.get("temperature").is_none());

        // Anthropic Claude 4.5 budget thinking: `budget_tokens` = 16384 raises `max_tokens` above budget and omits `temperature`.
        s46.model = "claude-sonnet-4-5".into();
        s46.max_tokens = 2048;
        let caps45 = lookup_capabilities("anthropic", &s46.model, false);
        let plan45 = plan_effort_parameters(&caps45, EffortLevel::High, false, false);
        let req45 = build_request_body(ApiProviderKind::Anthropic, &s46, None, turns.clone(), &plan45, false);
        assert!(req45.had_effort_params);
        assert_eq!(req45.body["thinking"]["type"], "enabled");
        assert_eq!(req45.body["thinking"]["budget_tokens"], 16384);
        assert!(req45.body["max_tokens"].as_u64().unwrap() > 16384);
        assert!(req45.body.get("temperature").is_none());

        // Auto effort sends no thinking/effort params and preserves temperature.
        let plan_auto = plan_effort_parameters(&caps45, EffortLevel::Auto, false, false);
        let req_auto = build_request_body(ApiProviderKind::Anthropic, &s46, None, turns, &plan_auto, false);
        assert!(!req_auto.had_effort_params);
        assert!(req_auto.body.get("thinking").is_none());
        assert!(req_auto.body.get("temperature").is_some());
    }

    #[test]
    fn builds_openai_responses_and_chat_request_bodies() {
        let turns = vec![TurnSnapshot {
            role: "user".into(),
            text: "Prove sqrt(2) irrational".into(),
            images: vec![],
        }];
        let mut settings = AiProviderSettings {
            provider: "openai".into(),
            model: "gpt-5.2".into(),
            base_url: String::new(),
            max_tokens: 4096,
            temperature: Some(0.5),
            accepts_reasoning_effort: false,
        };
        let caps52 = lookup_capabilities("openai", &settings.model, false);

        // When show_reasoning=true on reasoning model -> OpenAI Responses API (`use_responses_api=true`), `reasoning.{effort,summary}`.
        let plan_summary = plan_effort_parameters(&caps52, EffortLevel::Max, true, false);
        let req_resp = build_request_body(ApiProviderKind::OpenAi, &settings, Some("System hint"), turns.clone(), &plan_summary, false);
        assert!(req_resp.use_responses_api);
        assert!(req_resp.had_effort_params);
        assert_eq!(req_resp.body["reasoning"]["effort"], "xhigh");
        assert_eq!(req_resp.body["reasoning"]["summary"], "auto");
        assert_eq!(req_resp.body["instructions"], "System hint");
        assert!(req_resp.body.get("temperature").is_none());

        // When show_reasoning=false -> Chat Completions (`use_responses_api=false`), `reasoning_effort`.
        let plan_no_sum = plan_effort_parameters(&caps52, EffortLevel::High, false, false);
        let req_chat = build_request_body(ApiProviderKind::OpenAi, &settings, Some("System hint"), turns.clone(), &plan_no_sum, false);
        assert!(!req_chat.use_responses_api);
        assert!(req_chat.had_effort_params);
        assert_eq!(req_chat.body["reasoning_effort"], "high");

        // gpt-4o ignores/strips effort cleanly without sending `reasoning_effort`.
        settings.model = "gpt-4o".into();
        let caps4o = lookup_capabilities("openai", &settings.model, false);
        let plan4o = plan_effort_parameters(&caps4o, EffortLevel::High, true, false);
        assert!(plan4o.strip_reason.is_some());
        let req4o = build_request_body(ApiProviderKind::OpenAi, &settings, None, turns, &plan4o, false);
        assert!(!req4o.use_responses_api);
        assert!(!req4o.had_effort_params);
        assert!(req4o.body.get("reasoning_effort").is_none());
    }

    #[test]
    fn builds_gemini_and_custom_request_bodies() {
        let turns = vec![TurnSnapshot {
            role: "user".into(),
            text: "Explain eigenvalue multiplicity".into(),
            images: vec![],
        }];

        // Gemini 3 uses `thinkingLevel` (`LOW`/`HIGH`), never `thinkingBudget`.
        let gem3 = AiProviderSettings {
            provider: "gemini".into(),
            model: "gemini-3-pro-preview".into(),
            base_url: String::new(),
            max_tokens: 4096,
            temperature: None,
            accepts_reasoning_effort: false,
        };
        let caps3 = lookup_capabilities("gemini", &gem3.model, false);
        let plan3 = plan_effort_parameters(&caps3, EffortLevel::High, true, false);
        let req3 = build_request_body(ApiProviderKind::Gemini, &gem3, Some("Math tutor"), turns.clone(), &plan3, false);
        assert_eq!(req3.body["generationConfig"]["thinkingConfig"]["thinkingLevel"], "HIGH");
        assert_eq!(req3.body["generationConfig"]["thinkingConfig"]["includeThoughts"], true);
        assert!(req3.body["generationConfig"]["thinkingConfig"].get("thinkingBudget").is_none());

        // Gemini 2.5 uses `thinkingBudget`, never `thinkingLevel`.
        let gem25 = AiProviderSettings {
            provider: "gemini".into(),
            model: "gemini-2.5-flash".into(),
            base_url: String::new(),
            max_tokens: 4096,
            temperature: None,
            accepts_reasoning_effort: false,
        };
        let caps25 = lookup_capabilities("gemini", &gem25.model, false);
        let plan25 = plan_effort_parameters(&caps25, EffortLevel::Medium, false, false);
        let req25 = build_request_body(ApiProviderKind::Gemini, &gem25, None, turns.clone(), &plan25, false);
        assert_eq!(req25.body["generationConfig"]["thinkingConfig"]["thinkingBudget"], 8192);
        assert!(req25.body["generationConfig"]["thinkingConfig"].get("thinkingLevel").is_none());
        assert!(req25.body["generationConfig"]["thinkingConfig"].get("includeThoughts").is_none());

        // Custom endpoint sends `reasoning_effort` only when `accepts_reasoning_effort` is true.
        let mut custom = AiProviderSettings {
            provider: "custom".into(),
            model: "deepseek-r1".into(),
            base_url: "http://127.0.0.1:11434/v1".into(),
            max_tokens: 2048,
            temperature: None,
            accepts_reasoning_effort: false,
        };
        let c_off = lookup_capabilities("custom", &custom.model, custom.accepts_reasoning_effort);
        let p_off = plan_effort_parameters(&c_off, EffortLevel::High, false, false);
        let r_off = build_request_body(ApiProviderKind::Custom, &custom, None, turns.clone(), &p_off, false);
        assert!(!r_off.had_effort_params);
        assert!(r_off.body.get("reasoning_effort").is_none());

        custom.accepts_reasoning_effort = true;
        let c_on = lookup_capabilities("custom", &custom.model, custom.accepts_reasoning_effort);
        let p_on = plan_effort_parameters(&c_on, EffortLevel::High, false, false);
        let r_on = build_request_body(ApiProviderKind::Custom, &custom, None, turns, &p_on, false);
        assert!(r_on.had_effort_params);
        assert_eq!(r_on.body["reasoning_effort"], "high");
    }

    #[test]
    fn parses_thinking_and_reasoning_sse_streams() {
        // 1. Anthropic `thinking_delta` + `text_delta`
        let ant_think = SseFrame {
            event: Some("content_block_delta".into()),
            data: "{\"type\":\"content_block_delta\",\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"Check base case\"}}".into(),
        };
        let p1 = parse_sse_frame(ApiProviderKind::Anthropic, &ant_think).unwrap();
        assert_eq!(p1.thinking, "Check base case");
        assert!(p1.text.is_empty());

        // 2. OpenAI Responses API reasoning summary + output delta + completed
        let oai_sum = SseFrame {
            event: Some("response.reasoning_summary_text.delta".into()),
            data: "{\"type\":\"response.reasoning_summary_text.delta\",\"delta\":\"Plan steps\"}".into(),
        };
        let p2 = parse_sse_frame(ApiProviderKind::OpenAi, &oai_sum).unwrap();
        assert_eq!(p2.thinking, "Plan steps");
        let oai_out = SseFrame {
            event: Some("response.output_text.delta".into()),
            data: "{\"type\":\"response.output_text.delta\",\"delta\":\"Final answer\"}".into(),
        };
        assert_eq!(parse_sse_frame(ApiProviderKind::OpenAi, &oai_out).unwrap().text, "Final answer");
        let oai_done = SseFrame {
            event: Some("response.completed".into()),
            data: "{\"type\":\"response.completed\"}".into(),
        };
        assert!(parse_sse_frame(ApiProviderKind::OpenAi, &oai_done).unwrap().done);

        // 3. OpenAI-compatible `delta.reasoning_content` (DeepSeek/OpenRouter/vLLM)
        let compat_think = SseFrame {
            event: None,
            data: "{\"choices\":[{\"delta\":{\"reasoning_content\":\"Chain of thought\"}}]}".into(),
        };
        assert_eq!(
            parse_sse_frame(ApiProviderKind::Custom, &compat_think).unwrap().thinking,
            "Chain of thought"
        );

        // 4. Gemini `parts[].thought == true`
        let gem_think = SseFrame {
            event: None,
            data: "{\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Drafting proof\",\"thought\":true},{\"text\":\"Result\"}]}}]}".into(),
        };
        let p4 = parse_sse_frame(ApiProviderKind::Gemini, &gem_think).unwrap();
        assert_eq!(p4.thinking, "Drafting proof");
        assert_eq!(p4.text, "Result");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn retries_http_400_unsupported_effort_and_caches_model_flag() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock listener");
        let port = listener.local_addr().unwrap().port();
        let captured_bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_clone = Arc::clone(&captured_bodies);

        let srv_handle = std::thread::spawn(move || {
            for attempt in 0..2 {
                let (mut sock, _) = listener.accept().expect("accept");
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                let mut header_end = None;
                let mut content_len = 0usize;
                loop {
                    let n = sock.read(&mut buf).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            let end = pos + 4;
                            header_end = Some(end);
                            let hdr = String::from_utf8_lossy(&raw[..end]).to_ascii_lowercase();
                            for line in hdr.lines() {
                                if let Some(v) = line.strip_prefix("content-length:") {
                                    content_len = v.trim().parse().unwrap_or(0);
                                }
                            }
                        }
                    }
                    if let Some(end) = header_end {
                        if raw.len() >= end + content_len {
                            break;
                        }
                    }
                }
                if let Some(end) = header_end {
                    let body_str = String::from_utf8_lossy(&raw[end..]).to_string();
                    captured_clone.lock().unwrap().push(body_str);
                }

                if attempt == 0 {
                    let err = "{\"error\":{\"message\":\"Unsupported parameter: reasoning_effort\"}}";
                    let resp = format!(
                        "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        err.len(),
                        err
                    );
                    let _ = sock.write_all(resp.as_bytes());
                } else {
                    let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"Recovered ok\"}}]}\n\ndata: [DONE]\n\n";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        sse.len(),
                        sse
                    );
                    let _ = sock.write_all(resp.as_bytes());
                }
            }
        });

        let dir = std::env::temp_dir().join(format!("td-ai-retry-{}", uuid::Uuid::new_v4().simple()));
        let db = Db::open(&dir).expect("open temp db");
        let page = db.create_page(None, None, "Retry test", "").unwrap();
        let state = AiChatState::default();
        let mut events: Vec<AiStreamEvent> = Vec::new();

        let req = AiChatSendRequest {
            request_id: "req-retry-1".into(),
            page_id: page.id.clone(),
            chat_id: None,
            provider: AiProviderSettings {
                provider: "custom".into(),
                model: "local-no-effort".into(),
                base_url: format!("http://127.0.0.1:{port}/v1"),
                max_tokens: 1024,
                temperature: None,
                accepts_reasoning_effort: true,
            },
            system_prompt: String::new(),
            context_block: None,
            user_text: "Hello".into(),
            attachments: vec![],
            regenerate_message_id: None,
            effort: "high".into(),
            show_reasoning: false,
        };

        stream_chat_with_key(&db, &state, req, None, |ev| events.push(ev))
            .await
            .expect("retry without effort succeeds");
        srv_handle.join().expect("mock server thread");

        let bodies = captured_bodies.lock().unwrap();
        assert_eq!(bodies.len(), 2);
        let b1: Value = serde_json::from_str(&bodies[0]).unwrap();
        let b2: Value = serde_json::from_str(&bodies[1]).unwrap();
        assert_eq!(b1["reasoning_effort"], "high");
        assert!(b2.get("reasoning_effort").is_none());

        assert!(state.is_effort_unsupported("custom", "local-no-effort"));
        assert!(events.iter().any(|ev| matches!(
            ev,
            AiStreamEvent::Notice { code: Some(c), .. } if c == "effort_unsupported"
        )));
        assert!(events.iter().any(|ev| matches!(
            ev,
            AiStreamEvent::Done { content, stopped: false, .. } if content == "Recovered ok"
        )));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_api_error_redacts_secrets_and_reads_detail() {
        let raw_nv = r#"{"detail":"Invalid token nvapi-secret-abc1234567890 in Authorization: Bearer supersecret999"}"#;
        let formatted = extract_api_error(reqwest::StatusCode::UNAUTHORIZED, raw_nv);
        assert!(formatted.contains("HTTP 401"));
        assert!(!formatted.contains("nvapi-secret-abc1234567890"));
        assert!(!formatted.contains("supersecret999"));
        assert!(formatted.contains("[REDACTED]"));

        let raw_url = "upstream https://example.test/v1?api_key=AIzaSySecretKey123456789 rejected sk-proj-abcdef123456";
        let red = redact_error_text(raw_url);
        assert!(!red.contains("AIzaSySecretKey123456789"));
        assert!(!red.contains("sk-proj-abcdef123456"));
    }

    #[test]
    fn parses_nvidia_style_sse_with_reasoning_content_null_deltas_and_done() {
        let mut p = SseParser::default();
        let raw = concat!(
            "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":null,\"reasoning_content\":\"Step A: \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning\":\"Step B\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Final \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{}}],\"usage\":{\"total_tokens\":42}}\n\n",
            "data: {\"choices\":[]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Answer\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        let frames = p.feed(raw.as_bytes());
        assert_eq!(frames.len(), 7);
        let c0 = parse_sse_frame(ApiProviderKind::Custom, &frames[0]).unwrap();
        assert_eq!(c0.thinking, "Step A: ");
        assert!(c0.text.is_empty());
        let c1 = parse_sse_frame(ApiProviderKind::Custom, &frames[1]).unwrap();
        assert_eq!(c1.thinking, "Step B");
        let c2 = parse_sse_frame(ApiProviderKind::Custom, &frames[2]).unwrap();
        assert_eq!(c2.text, "Final ");
        let c3 = parse_sse_frame(ApiProviderKind::Custom, &frames[3]).unwrap();
        assert!(c3.text.is_empty() && c3.thinking.is_empty() && !c3.done);
        let c4 = parse_sse_frame(ApiProviderKind::Custom, &frames[4]).unwrap();
        assert!(c4.text.is_empty() && !c4.done);
        let c5 = parse_sse_frame(ApiProviderKind::Custom, &frames[5]).unwrap();
        assert_eq!(c5.text, "Answer");
        let c6 = parse_sse_frame(ApiProviderKind::Custom, &frames[6]).unwrap();
        assert!(c6.done);
    }

    #[test]
    fn custom_model_id_with_slash_preserved() {
        let settings = AiProviderSettings {
            provider: "custom".into(),
            model: "nvidia/nemotron-3.5-lightning-30b-a3b".into(),
            base_url: "https://integrate.api.nvidia.com/v1".into(),
            max_tokens: 2048,
            temperature: Some(0.2),
            accepts_reasoning_effort: false,
        };
        let caps = lookup_capabilities("custom", &settings.model, false);
        let plan = plan_effort_parameters(&caps, EffortLevel::Auto, false, false);
        let turns = vec![TurnSnapshot {
            role: "user".into(),
            text: "Hi".into(),
            images: vec![],
        }];
        let built = build_request_body(ApiProviderKind::Custom, &settings, Some("Be brief."), turns, &plan, false);
        assert_eq!(built.body["model"], "nvidia/nemotron-3.5-lightning-30b-a3b");
        assert_eq!(built.body["stream"], true);
        assert_eq!(built.body["max_tokens"], 2048);
    }

    #[tokio::test(flavor = "current_thread")]
    #[ignore = "Requires saved ai.custom key in system keyring and live network access to integrate.api.nvidia.com"]
    async fn live_nvidia_custom_stream_with_saved_key() {
        let dir = std::env::temp_dir().join(format!("td-nv-live-{}", uuid::Uuid::new_v4().simple()));
        let secrets = Secrets::new(dir.join("secrets"));
        let key = read_api_key(&secrets, ApiProviderKind::Custom)
            .expect("read secrets")
            .expect("ai.custom key must be saved in system keyring for live verification");
        let db = Db::open(&dir).expect("open temp db");
        let page = db.create_page(None, None, "NVIDIA live test", "").unwrap();
        let state = AiChatState::default();
        let mut events: Vec<AiStreamEvent> = Vec::new();
        let req = AiChatSendRequest {
            request_id: "nv-live-1".into(),
            page_id: page.id,
            chat_id: None,
            provider: AiProviderSettings {
                provider: "custom".into(),
                model: "nvidia/nemotron-3.5-lightning-30b-a3b".into(),
                base_url: "https://integrate.api.nvidia.com/v1".into(),
                max_tokens: 256,
                temperature: Some(0.2),
                accepts_reasoning_effort: false,
            },
            system_prompt: "Be concise.".into(),
            context_block: None,
            user_text: "Reply with the word OK only.".into(),
            attachments: vec![],
            regenerate_message_id: None,
            effort: "auto".into(),
            show_reasoning: true,
        };
        stream_chat_with_key(&db, &state, req, Some(key), |ev| events.push(ev))
            .await
            .expect("live NVIDIA stream must succeed");
        let done = events.iter().find_map(|ev| match ev {
            AiStreamEvent::Done { content, reasoning, stopped } => Some((content.clone(), reasoning.clone(), *stopped)),
            _ => None,
        });
        let (content, reasoning, stopped) = done.expect("Done event");
        println!(
            "NVIDIA_LIVE_OK stopped={stopped} content_len={} reasoning_len={} content_preview={:?}",
            content.len(),
            reasoning.len(),
            content.chars().take(60).collect::<String>()
        );
        assert!(!stopped);
        assert!(!content.trim().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
