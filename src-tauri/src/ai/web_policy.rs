//! Pure navigation/popup policy engine, domain validation, URL redaction,
//! external-open deduplication, and bounded diagnostics ring buffer for Web mode.

use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use url::Url;

pub const MAX_DIAG_EVENTS: usize = 100;
pub const EXTERNAL_OPEN_DEDUP_WINDOW: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WebProvider {
    Chatgpt,
    Claude,
    Gemini,
}

impl WebProvider {
    pub fn id(self) -> &'static str {
        match self {
            Self::Chatgpt => "chatgpt",
            Self::Claude => "claude",
            Self::Gemini => "gemini",
        }
    }

    pub fn default_url(self) -> &'static str {
        match self {
            Self::Chatgpt => "https://chatgpt.com",
            Self::Claude => "https://claude.ai",
            Self::Gemini => "https://gemini.google.com",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "chatgpt" => Ok(Self::Chatgpt),
            "claude" => Ok(Self::Claude),
            "gemini" => Ok(Self::Gemini),
            _ => Err(format!("Unknown AI web provider: {raw}")),
        }
    }

    /// First-party domains owned by each provider. Keep mirrored in `src/lib/ai/webProviders.ts`.
    pub fn provider_domains(self) -> &'static [&'static str] {
        match self {
            Self::Chatgpt => CHATGPT_DOMAINS,
            Self::Claude => CLAUDE_DOMAINS,
            Self::Gemini => GEMINI_DOMAINS,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum WebTabKey {
    Provider(WebProvider),
    Browser(String),
}

impl From<WebProvider> for WebTabKey {
    fn from(p: WebProvider) -> Self {
        Self::Provider(p)
    }
}

impl WebTabKey {
    pub fn is_valid_browser_tab_id(raw: &str) -> bool {
        let Some(rest) = raw.strip_prefix("tab-") else {
            return false;
        };
        !rest.is_empty()
            && rest.len() <= 24
            && rest
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if let Ok(p) = WebProvider::parse(trimmed) {
            return Ok(Self::Provider(p));
        }
        if Self::is_valid_browser_tab_id(trimmed) {
            return Ok(Self::Browser(trimmed.to_string()));
        }
        Err(format!("Unknown AI web tab or provider: {raw}"))
    }

    pub fn id(&self) -> &str {
        match self {
            Self::Provider(p) => p.id(),
            Self::Browser(id) => id.as_str(),
        }
    }

    pub fn data_dir_name(&self) -> &str {
        match self {
            Self::Provider(p) => p.id(),
            Self::Browser(_) => "browser",
        }
    }

    pub fn adapter_key(&self) -> &str {
        match self {
            Self::Provider(p) => p.id(),
            Self::Browser(_) => "browser",
        }
    }

    pub fn default_url(&self) -> &str {
        match self {
            Self::Provider(p) => p.default_url(),
            Self::Browser(_) => "about:blank",
        }
    }

    pub fn is_browser(&self) -> bool {
        matches!(self, Self::Browser(_))
    }

    pub fn as_provider(&self) -> Option<WebProvider> {
        match self {
            Self::Provider(p) => Some(*p),
            Self::Browser(_) => None,
        }
    }
}

/// ChatGPT / OpenAI first-party & asset domains.
pub const CHATGPT_DOMAINS: &[&str] = &[
    "chatgpt.com",
    "openai.com",
    "oaistatic.com",
    "oaiusercontent.com",
    "auth.openai.com",
];

/// Claude / Anthropic first-party domains.
pub const CLAUDE_DOMAINS: &[&str] = &[
    "claude.ai",
    "claude.com",
    "anthropic.com",
];

/// Gemini / Google first-party & Google asset domains.
pub const GEMINI_DOMAINS: &[&str] = &[
    "gemini.google.com",
    "google.com",
    "gstatic.com",
    "googleusercontent.com",
    "googleapis.com",
    "youtube.com",
    "recaptcha.net",
];

/// Shared Google SSO / identity / helper domains allowed across providers.
pub const GOOGLE_SSO_DOMAINS: &[&str] = &[
    "google.com",
    "gstatic.com",
    "googleusercontent.com",
    "googleapis.com",
    "youtube.com",
    "recaptcha.net",
];

/// Apple Sign-In domains.
pub const APPLE_SSO_DOMAINS: &[&str] = &[
    "appleid.apple.com",
    "idmsa.apple.com",
    "apple.com",
    "cdn-apple.com",
];

/// Microsoft Sign-In domains.
pub const MICROSOFT_SSO_DOMAINS: &[&str] = &[
    "login.microsoftonline.com",
    "login.live.com",
    "microsoft.com",
    "live.com",
    "microsoftonline.com",
    "msauth.net",
    "msftauth.net",
];

/// Anti-bot and CAPTCHA providers used in login flows.
pub const ANTIBOT_DOMAINS: &[&str] = &[
    "hcaptcha.com",
    "challenges.cloudflare.com",
    "cloudflare.com",
    "arkoselabs.com",
    "funcaptcha.com",
    "turnstile.com",
];

/// Valid public-suffix endings for Google country-specific sign-in/consent hosts
/// (`accounts.google.<tld>` / `consent.google.<tld>`). Rejects look-alikes such as
/// `accounts.google.com.evil.io` or `accounts.google.evil.com`.
const GOOGLE_COUNTRY_TLDS: &[&str] = &[
    "ac", "ad", "ae", "af", "ag", "ai", "al", "am", "ao", "ar", "as", "at", "au", "aw", "ax",
    "az", "ba", "bb", "bd", "be", "bf", "bg", "bh", "bi", "bj", "bm", "bn", "bo", "br", "bs",
    "bt", "bv", "bw", "by", "bz", "ca", "cat", "cc", "cd", "cf", "cg", "ch", "ci", "ck", "cl",
    "cm", "cn", "co", "cr", "cu", "cv", "cw", "cx", "cy", "cz", "de", "dj", "dk", "dm", "do",
    "dz", "ec", "ee", "eg", "er", "es", "et", "eu", "fi", "fj", "fk", "fm", "fo", "fr", "ga",
    "gb", "gd", "ge", "gf", "gg", "gh", "gi", "gl", "gm", "gn", "gp", "gq", "gr", "gs", "gt",
    "gu", "gw", "gy", "hk", "hm", "hn", "hr", "ht", "hu", "id", "ie", "il", "im", "in", "io",
    "iq", "ir", "is", "it", "je", "jm", "jo", "jp", "ke", "kg", "kh", "ki", "km", "kn", "kp",
    "kr", "kw", "ky", "kz", "la", "lb", "lc", "li", "lk", "lr", "ls", "lt", "lu", "lv", "ly",
    "ma", "mc", "md", "me", "mg", "mh", "mk", "ml", "mm", "mn", "mo", "mp", "mq", "mr", "ms",
    "mt", "mu", "mv", "mw", "mx", "my", "mz", "na", "nc", "ne", "net", "nf", "ng", "ni", "nl",
    "no", "np", "nr", "nu", "nz", "off.ai", "om", "org", "org.uk", "pa", "pe", "pf", "pg",
    "ph", "pk", "pl", "pm", "pn", "pr", "ps", "pt", "pw", "py", "qa", "re", "ro", "rs", "ru",
    "rw", "sa", "sb", "sc", "sd", "se", "sg", "sh", "si", "sk", "sl", "sm", "sn", "so", "sr",
    "st", "sv", "sx", "sy", "sz", "tc", "td", "tf", "tg", "th", "tj", "tk", "tl", "tm", "tn",
    "to", "tr", "tt", "tv", "tw", "tz", "ua", "ug", "uk", "us", "uy", "uz", "va", "vc", "ve",
    "vg", "vi", "vn", "vu", "wf", "ws", "ye", "yt", "za", "zm", "zw",
    // Multi-label country SLDs used by Google (`accounts.google.co.in`, `.co.uk`, `.com.au`, ...)
    "co.ao", "co.bw", "co.ck", "co.cr", "co.id", "co.il", "co.in", "co.jp", "co.ke", "co.kr",
    "co.ls", "co.ma", "co.mz", "co.nz", "co.th", "co.tz", "co.ug", "co.uk", "co.uz", "co.ve",
    "co.vi", "co.za", "co.zm", "co.zw", "com", "com.ag", "com.ai", "com.ar", "com.au",
    "com.bd", "com.bh", "com.bn", "com.bo", "com.br", "com.bz", "com.co", "com.cu", "com.cy",
    "com.do", "com.ec", "com.eg", "com.et", "com.fj", "com.gh", "com.gi", "com.gt", "com.hk",
    "com.hn", "com.jm", "com.kh", "com.kw", "com.lb", "com.ly", "com.mm", "com.mt", "com.mx",
    "com.my", "com.na", "com.nf", "com.ng", "com.ni", "com.np", "com.om", "com.pa", "com.pe",
    "com.pg", "com.ph", "com.pk", "com.pr", "com.py", "com.qa", "com.sa", "com.sb", "com.sg",
    "com.sl", "com.sv", "com.tj", "com.tr", "com.tw", "com.ua", "com.uy", "com.vc", "com.vn",
    "ne.jp",
];

fn normalize_host(raw: &str) -> String {
    raw.trim().trim_end_matches('.').to_ascii_lowercase()
}

/// True iff `host` is `domain` itself or a strict subdomain (`*.domain`) on a dot boundary.
pub fn host_matches_domain(host: &str, domain: &str) -> bool {
    let h = normalize_host(host);
    let d = normalize_host(domain);
    if h.is_empty() || d.is_empty() {
        return false;
    }
    h == d || (h.len() > d.len() && h.ends_with(&d) && h.as_bytes()[h.len() - d.len() - 1] == b'.')
}

/// True iff `host` is `accounts.google.<ccTLD>` or `consent.google.<ccTLD>` (or a subdomain under it)
/// where `<ccTLD>` is a real public Google country suffix (never `accounts.google.com.evil.io`).
pub fn is_google_country_auth_host(host: &str) -> bool {
    let h = normalize_host(host);
    for prefix in ["accounts.google.", "consent.google."] {
        if let Some(rest) = h.strip_prefix(prefix) {
            return GOOGLE_COUNTRY_TLDS.contains(&rest);
        }
        let needle = format!(".{prefix}");
        if let Some(idx) = h.find(&needle) {
            let rest = &h[idx + needle.len()..];
            if GOOGLE_COUNTRY_TLDS.contains(&rest) {
                return true;
            }
        }
    }
    false
}

/// Known single-sign-on identity hosts permitted to spawn related sign-in popups.
pub fn is_known_sso_host(host: &str) -> bool {
    let h = normalize_host(host);
    if h.is_empty() {
        return false;
    }
    if is_google_country_auth_host(&h) {
        return true;
    }
    const SSO_EXACT_OR_SUFFIX: &[&str] = &[
        "accounts.google.com",
        "consent.google.com",
        "myaccount.google.com",
        "accounts.youtube.com",
        "appleid.apple.com",
        "idmsa.apple.com",
        "login.microsoftonline.com",
        "login.live.com",
        "auth.openai.com",
        "auth0.openai.com",
    ];
    SSO_EXACT_OR_SUFFIX
        .iter()
        .any(|d| host_matches_domain(&h, d))
}

pub fn is_loopback_host(host: &str) -> bool {
    let h = normalize_host(host);
    matches!(h.as_str(), "localhost" | "127.0.0.1" | "[::1]" | "::1")
}

pub fn is_browser_allowed_url(url: &Url) -> bool {
    match url.scheme() {
        "https" => url.host_str().is_some_and(|h| !normalize_host(h).is_empty()),
        "http" => url.host_str().is_some_and(is_loopback_host),
        _ => false,
    }
}

pub fn validate_browser_url(raw: Option<&str>) -> Result<Url, String> {
    let target = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Browser tab URL cannot be empty".to_string())?;
    let parsed = Url::parse(target).map_err(|_| "Invalid browser URL".to_string())?;
    if !is_browser_allowed_url(&parsed) {
        return Err("Browser URLs must use https:// (or http://localhost)".into());
    }
    Ok(parsed)
}

pub fn validate_tab_url(tab: &WebTabKey, raw: Option<&str>) -> Result<Url, String> {
    match tab {
        WebTabKey::Provider(p) => validate_provider_url(*p, raw),
        WebTabKey::Browser(_) => validate_browser_url(raw),
    }
}

pub fn validate_provider_url(provider: WebProvider, raw: Option<&str>) -> Result<Url, String> {
    let target = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| provider.default_url());
    let parsed = Url::parse(target).map_err(|_| format!("Invalid URL for {}", provider.id()))?;
    if parsed.scheme() != "https" {
        return Err("Web AI URLs must use https://".into());
    }
    if parsed.host_str().is_none() {
        return Err("Web AI URL is missing a host".into());
    }
    Ok(parsed)
}

/// Validates and normalizes one user-supplied extra allowed domain (e.g. `sso.example.com`).
pub fn normalize_valid_domain(raw: &str) -> Result<String, String> {
    let clean = raw.trim().trim_end_matches('.').to_ascii_lowercase();
    if clean.is_empty() {
        return Err("Domain cannot be empty".into());
    }
    if clean.contains("://")
        || clean.contains('*')
        || clean.contains('/')
        || clean.contains('?')
        || clean.contains('#')
        || clean.contains('@')
        || clean.contains(':')
        || clean.chars().any(char::is_whitespace)
    {
        return Err(format!(
            "Invalid domain \"{raw}\": enter a bare hostname like sso.example.com"
        ));
    }
    let labels: Vec<&str> = clean.split('.').collect();
    if labels.len() < 2 {
        return Err(format!(
            "Invalid domain \"{raw}\": include at least two domain labels"
        ));
    }
    if GOOGLE_COUNTRY_TLDS.contains(&clean.as_str()) {
        return Err(format!(
            "\"{raw}\" is too broad to allow; enter a specific domain"
        ));
    }
    for label in &labels {
        if label.is_empty() || label.len() > 63 {
            return Err(format!("Invalid domain label in \"{raw}\""));
        }
        if label.starts_with('-') || label.ends_with('-') {
            return Err(format!("Invalid hyphen placement in \"{raw}\""));
        }
        if !label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err(format!("Invalid character in domain \"{raw}\""));
        }
    }
    if clean.len() > 253 {
        return Err(format!("Domain \"{raw}\" is too long"));
    }
    Ok(clean)
}

pub fn sanitize_extra_domains(entries: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out = Vec::new();
    for item in entries {
        if let Ok(norm) = normalize_valid_domain(&item) {
            if !out.contains(&norm) {
                out.push(norm);
            }
        }
    }
    out
}

pub fn is_allowed_host(
    provider: WebProvider,
    custom_host: Option<&str>,
    extra_domains: &[String],
    host: &str,
) -> bool {
    let h = normalize_host(host);
    if h.is_empty() {
        return false;
    }
    if is_google_country_auth_host(&h) {
        return true;
    }
    if provider
        .provider_domains()
        .iter()
        .any(|d| host_matches_domain(&h, d))
    {
        return true;
    }
    if GOOGLE_SSO_DOMAINS
        .iter()
        .chain(APPLE_SSO_DOMAINS.iter())
        .chain(MICROSOFT_SSO_DOMAINS.iter())
        .chain(ANTIBOT_DOMAINS.iter())
        .any(|d| host_matches_domain(&h, d))
    {
        return true;
    }
    if let Some(ch) = custom_host {
        if host_matches_domain(&h, ch) {
            return true;
        }
    }
    extra_domains.iter().any(|d| host_matches_domain(&h, d))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavPolicyInput<'a> {
    pub url: &'a Url,
    pub is_main_frame: bool,
    pub is_redirect: bool,
    pub is_user_gesture: bool,
    pub redirect_chain_started_allowed: bool,
    pub is_popup: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavDecision {
    Allow,
    OpenExternal { host: String, url: String },
    Block { reason: &'static str },
}

/// Core navigation decision function used by WebKitGTK `decide-policy`.
pub fn decide_navigation_policy(
    tab: &WebTabKey,
    custom_host: Option<&str>,
    extra_domains: &[String],
    input: &NavPolicyInput<'_>,
) -> NavDecision {
    let raw = input.url.as_str();
    let scheme = input.url.scheme();

    if !input.is_main_frame {
        if scheme == "https"
            || (tab.is_browser() && is_browser_allowed_url(input.url))
            || raw == "about:blank"
            || raw == "about:srcdoc"
            || scheme == "blob"
            || scheme == "data"
        {
            return NavDecision::Allow;
        }
        return NavDecision::Block {
            reason: "disallowed_subframe_scheme",
        };
    }

    // Popups created via `window.open("", ...)` / `window.open("about:blank")` start on
    // `about:blank` before writing or redirecting to an HTTPS SSO URL.
    if input.is_popup && raw == "about:blank" {
        return NavDecision::Allow;
    }

    let provider = match tab {
        WebTabKey::Provider(p) => *p,
        WebTabKey::Browser(_) => {
            if !matches!(scheme, "https" | "http") {
                return NavDecision::Block {
                    reason: "disallowed_scheme",
                };
            }
            let Some(raw_host) = input.url.host_str() else {
                return NavDecision::Block {
                    reason: "missing_host",
                };
            };
            if normalize_host(raw_host).is_empty() {
                return NavDecision::Block {
                    reason: "missing_host",
                };
            }
            if is_browser_allowed_url(input.url) {
                return NavDecision::Allow;
            }
            return NavDecision::Block {
                reason: "disallowed_scheme",
            };
        }
    };

    if scheme != "https" {
        return NavDecision::Block {
            reason: "disallowed_scheme",
        };
    }

    let Some(raw_host) = input.url.host_str() else {
        return NavDecision::Block {
            reason: "missing_host",
        };
    };
    let host = normalize_host(raw_host);

    if is_allowed_host(provider, custom_host, extra_domains, &host) {
        return NavDecision::Allow;
    }

    if input.is_redirect {
        if input.redirect_chain_started_allowed {
            return NavDecision::Allow;
        }
        return NavDecision::Block {
            reason: "redirect_from_unallowed_host",
        };
    }

    if input.is_user_gesture {
        return NavDecision::OpenExternal {
            host,
            url: raw.to_string(),
        };
    }

    NavDecision::Block {
        reason: "scripted_top_level_navigation",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PopupDecision {
    AllowRelated,
    OpenExternal { host: String, url: String },
    Block { reason: &'static str },
}

/// Policy for WebKitGTK `create` / `NewWindowAction` signals.
pub fn decide_popup_policy(
    tab: &WebTabKey,
    custom_host: Option<&str>,
    extra_domains: &[String],
    target_url: Option<&Url>,
    is_user_gesture: bool,
) -> PopupDecision {
    match target_url {
        None => {
            if is_user_gesture {
                PopupDecision::AllowRelated
            } else {
                PopupDecision::Block {
                    reason: "unsolicited_blank_popup",
                }
            }
        }
        Some(url) if url.as_str() == "about:blank" => {
            if is_user_gesture {
                PopupDecision::AllowRelated
            } else {
                PopupDecision::Block {
                    reason: "unsolicited_blank_popup",
                }
            }
        }
        Some(url) => match tab {
            WebTabKey::Browser(_) => {
                if !is_browser_allowed_url(url) {
                    return PopupDecision::Block {
                        reason: "disallowed_popup_scheme",
                    };
                }
                let Some(raw_host) = url.host_str() else {
                    return PopupDecision::Block {
                        reason: "missing_popup_host",
                    };
                };
                let host = normalize_host(raw_host);
                if host.is_empty() {
                    return PopupDecision::Block {
                        reason: "missing_popup_host",
                    };
                }
                if is_known_sso_host(&host) || is_user_gesture {
                    PopupDecision::AllowRelated
                } else {
                    PopupDecision::Block {
                        reason: "unsolicited_unknown_popup",
                    }
                }
            }
            WebTabKey::Provider(provider) => {
                if url.scheme() != "https" {
                    return PopupDecision::Block {
                        reason: "disallowed_popup_scheme",
                    };
                }
                let Some(raw_host) = url.host_str() else {
                    return PopupDecision::Block {
                        reason: "missing_popup_host",
                    };
                };
                let host = normalize_host(raw_host);
                if is_known_sso_host(&host) {
                    return PopupDecision::AllowRelated;
                }
                if is_allowed_host(*provider, custom_host, extra_domains, &host) {
                    if is_user_gesture {
                        return PopupDecision::AllowRelated;
                    }
                    return PopupDecision::Block {
                        reason: "unsolicited_non_sso_popup",
                    };
                }
                if is_user_gesture {
                    PopupDecision::OpenExternal {
                        host,
                        url: url.as_str().to_string(),
                    }
                } else {
                    PopupDecision::Block {
                        reason: "unsolicited_unknown_popup",
                    }
                }
            }
        },
    }
}

/// Removes query string, fragment, and userinfo from a URL before diagnostic logging.
pub fn redact_url_for_log(raw: &str) -> (String, Option<String>) {
    if let Ok(mut parsed) = Url::parse(raw.trim()) {
        let host = parsed.host_str().map(normalize_host);
        let _ = parsed.set_username("");
        let _ = parsed.set_password(None);
        parsed.set_query(None);
        parsed.set_fragment(None);
        return (parsed.to_string(), host);
    }
    let stripped = raw
        .trim()
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .to_string();
    (stripped, None)
}

/// Strips query/fragment suffixes from any URL-like substring inside freeform error messages.
pub fn sanitize_diag_detail(detail: &str) -> String {
    detail
        .split_whitespace()
        .map(|tok| {
            if tok.contains("://") && (tok.contains('?') || tok.contains('#')) {
                redact_url_for_log(tok).0
            } else {
                tok.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Default)]
pub struct ExternalOpenDedup {
    recent: HashMap<String, Instant>,
}

impl ExternalOpenDedup {
    pub fn should_open(&mut self, url: &str, now: Instant) -> bool {
        self.recent
            .retain(|_, ts| now.saturating_duration_since(*ts) < Duration::from_secs(10));
        if let Some(prev) = self.recent.get(url) {
            if now.saturating_duration_since(*prev) < EXTERNAL_OPEN_DEDUP_WINDOW {
                return false;
            }
        }
        self.recent.insert(url.to_string(), now);
        true
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDiagEvent {
    pub id: u64,
    pub timestamp_ms: i64,
    pub provider: String,
    pub kind: String,
    pub url: String,
    pub host: Option<String>,
    pub frame_type: String,
    pub user_initiated: bool,
    pub redirect: bool,
    pub detail: String,
}

#[derive(Default)]
pub struct DiagnosticsLog {
    next_id: u64,
    events: VecDeque<WebDiagEvent>,
}

pub struct NewDiagEvent<'a> {
    pub provider: &'a WebTabKey,
    pub kind: &'a str,
    pub raw_url: &'a str,
    pub frame_type: &'a str,
    pub user_initiated: bool,
    pub redirect: bool,
    pub detail: &'a str,
}

impl DiagnosticsLog {
    pub fn record(&mut self, ev: NewDiagEvent<'_>) {
        self.next_id += 1;
        let (url, host) = redact_url_for_log(ev.raw_url);
        let timestamp_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        if self.events.len() >= MAX_DIAG_EVENTS {
            self.events.pop_front();
        }
        self.events.push_back(WebDiagEvent {
            id: self.next_id,
            timestamp_ms,
            provider: ev.provider.id().to_string(),
            kind: ev.kind.to_string(),
            url,
            host,
            frame_type: ev.frame_type.to_string(),
            user_initiated: ev.user_initiated,
            redirect: ev.redirect,
            detail: sanitize_diag_detail(ev.detail),
        });
    }

    pub fn snapshot(&self) -> Vec<WebDiagEvent> {
        self.events.iter().cloned().collect()
    }

    pub fn clear(&mut self) {
        self.events.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decide(
        provider: WebProvider,
        url_str: &str,
        is_main: bool,
        is_redir: bool,
        is_gesture: bool,
        chain_ok: bool,
    ) -> NavDecision {
        let url = Url::parse(url_str).unwrap();
        let tab = WebTabKey::Provider(provider);
        decide_navigation_policy(
            &tab,
            None,
            &[],
            &NavPolicyInput {
                url: &url,
                is_main_frame: is_main,
                is_redirect: is_redir,
                is_user_gesture: is_gesture,
                redirect_chain_started_allowed: chain_ok,
                is_popup: false,
            },
        )
    }

    fn decide_browser(
        url_str: &str,
        is_main: bool,
        is_redir: bool,
        is_gesture: bool,
        is_popup: bool,
    ) -> NavDecision {
        let url = Url::parse(url_str).unwrap();
        let tab = WebTabKey::Browser("tab-demo1".to_string());
        decide_navigation_policy(
            &tab,
            None,
            &[],
            &NavPolicyInput {
                url: &url,
                is_main_frame: is_main,
                is_redirect: is_redir,
                is_user_gesture: is_gesture,
                redirect_chain_started_allowed: true,
                is_popup,
            },
        )
    }

    #[test]
    fn allows_subframes_never_opens_external_tabs() {
        for sub_url in [
            "https://newassets.hcaptcha.com/captcha/v1/abc/static/hcaptcha.html#frame=checkbox-invisible&host=claude.ai",
            "https://challenges.cloudflare.com/cdn-cgi/challenge-platform/h/g/turnstile/f/ov2/av0/rch/123",
            "https://accounts.google.com/gsi/button?theme=outline",
            "https://accounts.google.co.in/gsi/iframe/select",
            "https://unlisted-partner-widget.example.org/embed",
            "about:blank",
            "about:srcdoc",
            "blob:https://claude.ai/42c3c0e0",
            "data:text/html,ok",
        ] {
            let dec = decide(WebProvider::Claude, sub_url, false, false, false, true);
            assert_eq!(dec, NavDecision::Allow, "subframe must allow: {sub_url}");
            // Even with a gesture inside an unknown subframe script/load, never blocks https subframes.
            let dec_redir = decide(WebProvider::Chatgpt, sub_url, false, true, false, true);
            assert_eq!(dec_redir, NavDecision::Allow);
        }
    }

    #[test]
    fn allows_google_country_domains_and_blocks_lookalikes() {
        for ok_url in [
            "https://accounts.google.com/o/oauth2/v2/auth?client_id=1",
            "https://accounts.google.co.in/accounts/SetSID?ssdc=1&continue=x",
            "https://accounts.google.co.uk/accounts/SetSID",
            "https://accounts.google.com.au/ServiceLogin",
            "https://accounts.google.de/v3/signin",
            "https://consent.google.co.in/m?continue=x",
            "https://accounts.youtube.com/accounts/SetSID",
            "https://appleid.apple.com/auth/authorize",
            "https://idmsa.apple.com/IDMSWebAuth/signin",
            "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            "https://login.live.com/oauth20_authorize.srf",
            "https://challenges.cloudflare.com/turnstile",
            "https://newassets.hcaptcha.com/captcha/v1/a",
        ] {
            assert_eq!(
                decide(WebProvider::Claude, ok_url, true, false, false, true),
                NavDecision::Allow,
                "expected allowed host for {ok_url}"
            );
        }

        for lookalike in [
            "https://evilgoogle.com/login",
            "https://accounts.google.com.evil.io/auth",
            "https://accounts.google.evil.com/SetSID",
            "https://not-chatgpt.com/chat",
            "https://claude.ai.attacker.org/login",
            "https://fakeapple.com/auth",
        ] {
            assert_eq!(
                decide(WebProvider::Claude, lookalike, true, false, false, true),
                NavDecision::Block {
                    reason: "scripted_top_level_navigation"
                },
                "expected lookalike blocked: {lookalike}"
            );
            assert!(matches!(
                decide(WebProvider::Claude, lookalike, true, false, true, true),
                NavDecision::OpenExternal { .. }
            ));
        }
    }

    #[test]
    fn allows_redirects_only_from_allowed_chain() {
        let bounce = Url::parse("https://sso.partner.example.net/bounce?code=123").unwrap();
        let allowed = decide_navigation_policy(
            &WebTabKey::Provider(WebProvider::Chatgpt),
            None,
            &[],
            &NavPolicyInput {
                url: &bounce,
                is_main_frame: true,
                is_redirect: true,
                is_user_gesture: false,
                redirect_chain_started_allowed: true,
                is_popup: false,
            },
        );
        assert_eq!(allowed, NavDecision::Allow);

        let blocked = decide_navigation_policy(
            &WebTabKey::Provider(WebProvider::Chatgpt),
            None,
            &[],
            &NavPolicyInput {
                url: &bounce,
                is_main_frame: true,
                is_redirect: true,
                is_user_gesture: false,
                redirect_chain_started_allowed: false,
                is_popup: false,
            },
        );
        assert_eq!(
            blocked,
            NavDecision::Block {
                reason: "redirect_from_unallowed_host"
            }
        );
    }

    #[test]
    fn top_level_unknown_user_click_opens_external_scripted_blocks() {
        let dec_click = decide(
            WebProvider::Chatgpt,
            "https://docs.python.org/3/library/os.html",
            true,
            false,
            true,
            true,
        );
        assert_eq!(
            dec_click,
            NavDecision::OpenExternal {
                host: "docs.python.org".into(),
                url: "https://docs.python.org/3/library/os.html".into(),
            }
        );

        let dec_scripted = decide(
            WebProvider::Chatgpt,
            "https://docs.python.org/3/library/os.html",
            true,
            false,
            false,
            true,
        );
        assert_eq!(
            dec_scripted,
            NavDecision::Block {
                reason: "scripted_top_level_navigation"
            }
        );
    }

    #[test]
    fn blocks_non_https_top_level_and_dangerous_schemes() {
        for bad in [
            "http://claude.ai/login",
            "file:///etc/passwd",
            "tdfile://localhost/image.png",
            "javascript:alert(document.cookie)",
            "data:text/html,<script>alert(1)</script>",
            "blob:https://claude.ai/1234",
            "about:blank",
        ] {
            assert!(
                matches!(
                    decide(WebProvider::Claude, bad, true, false, true, true),
                    NavDecision::Block { .. }
                ),
                "top-level non-https must block even with user gesture: {bad}"
            );
        }

        for bad_sub in ["http://example.com", "file:///etc/passwd", "tdfile://x/y", "javascript:alert(1)"] {
            assert_eq!(
                decide(WebProvider::Claude, bad_sub, false, false, false, true),
                NavDecision::Block {
                    reason: "disallowed_subframe_scheme"
                }
            );
        }

        // Popups created via window.open("about:blank") may initialize at about:blank.
        let blank = Url::parse("about:blank").unwrap();
        assert_eq!(
            decide_navigation_policy(
                &WebTabKey::Provider(WebProvider::Claude),
                None,
                &[],
                &NavPolicyInput {
                    url: &blank,
                    is_main_frame: true,
                    is_redirect: false,
                    is_user_gesture: false,
                    redirect_chain_started_allowed: true,
                    is_popup: true,
                }
            ),
            NavDecision::Allow
        );
    }

    #[test]
    fn supports_extra_allowed_domains_and_validates_entries() {
        assert_eq!(normalize_valid_domain("SSO.Example.Edu.").unwrap(), "sso.example.edu");
        assert!(normalize_valid_domain("https://sso.example.edu").is_err());
        assert!(normalize_valid_domain("*.example.edu").is_err());
        assert!(normalize_valid_domain("co.uk").is_err());
        assert!(normalize_valid_domain("localhost").is_err());

        let extra = sanitize_extra_domains(vec![
            "sso.example.edu".into(),
            "bad*domain.com".into(),
            "SSO.Example.Edu".into(),
        ]);
        assert_eq!(extra, vec!["sso.example.edu".to_string()]);

        let corp = Url::parse("https://login.sso.example.edu/auth").unwrap();
        let dec = decide_navigation_policy(
            &WebTabKey::Provider(WebProvider::Claude),
            None,
            &extra,
            &NavPolicyInput {
                url: &corp,
                is_main_frame: true,
                is_redirect: false,
                is_user_gesture: false,
                redirect_chain_started_allowed: true,
                is_popup: false,
            },
        );
        assert_eq!(dec, NavDecision::Allow);
    }

    #[test]
    fn popup_policy_requires_gesture_or_known_sso_and_redirects_unknown_user_clicks() {
        let claude = WebTabKey::Provider(WebProvider::Claude);
        let google = Url::parse("https://accounts.google.co.in/o/oauth2/v2/auth").unwrap();
        assert_eq!(
            decide_popup_policy(&claude, None, &[], Some(&google), false),
            PopupDecision::AllowRelated
        );

        let unknown = Url::parse("https://docs.python.org/3/").unwrap();
        assert!(matches!(
            decide_popup_policy(&claude, None, &[], Some(&unknown), true),
            PopupDecision::OpenExternal { .. }
        ));
        assert_eq!(
            decide_popup_policy(&claude, None, &[], Some(&unknown), false),
            PopupDecision::Block {
                reason: "unsolicited_unknown_popup"
            }
        );
        assert_eq!(
            decide_popup_policy(&claude, None, &[], None, false),
            PopupDecision::Block {
                reason: "unsolicited_blank_popup"
            }
        );
        assert_eq!(
            decide_popup_policy(&claude, None, &[], None, true),
            PopupDecision::AllowRelated
        );
    }

    #[test]
    fn external_open_dedup_suppresses_duplicates_for_two_seconds() {
        let mut dedup = ExternalOpenDedup::default();
        let t0 = Instant::now();
        let u = "https://docs.python.org/3/library/os.html";
        assert!(dedup.should_open(u, t0));
        assert!(!dedup.should_open(u, t0 + Duration::from_millis(500)));
        assert!(!dedup.should_open(u, t0 + Duration::from_millis(1999)));
        assert!(dedup.should_open(u, t0 + Duration::from_millis(2001)));
    }

    #[test]
    fn redacts_queries_fragments_and_credentials_and_caps_ring_buffer() {
        let (clean, host) = redact_url_for_log(
            "https://user:secret@accounts.google.co.in/accounts/SetSID?id_token=abc&state=xyz#access_token=123",
        );
        assert_eq!(clean, "https://accounts.google.co.in/accounts/SetSID");
        assert_eq!(host.as_deref(), Some("accounts.google.co.in"));
        assert!(!clean.contains("id_token"));
        assert!(!clean.contains("access_token"));
        assert!(!clean.contains("secret"));

        let mut log = DiagnosticsLog::default();
        let claude = WebTabKey::Provider(WebProvider::Claude);
        for i in 0..150 {
            let url = format!("https://evil{i}.example.com/oauth?code=secret_{i}#token=frag_{i}");
            log.record(NewDiagEvent {
                provider: &claude,
                kind: "blocked_nav",
                raw_url: &url,
                frame_type: "main",
                user_initiated: false,
                redirect: false,
                detail: "Blocked https://evil.com/cb?token=leak123",
            });
        }
        let snap = log.snapshot();
        assert_eq!(snap.len(), MAX_DIAG_EVENTS);
        assert_eq!(snap.first().unwrap().id, 51);
        assert_eq!(snap.last().unwrap().id, 150);
        for ev in &snap {
            assert!(!ev.url.contains('?'));
            assert!(!ev.url.contains('#'));
            assert!(!ev.url.contains("secret_"));
            assert!(!ev.detail.contains("leak123"));
        }
    }

    #[test]
    fn parses_web_tab_keys_and_validates_browser_urls() {
        assert_eq!(WebTabKey::parse("chatgpt").unwrap(), WebTabKey::Provider(WebProvider::Chatgpt));
        assert_eq!(WebTabKey::parse("CLAUDE").unwrap(), WebTabKey::Provider(WebProvider::Claude));
        let b = WebTabKey::parse("tab-study_1").unwrap();
        assert_eq!(b.id(), "tab-study_1");
        assert_eq!(b.data_dir_name(), "browser");
        assert_eq!(b.adapter_key(), "browser");
        assert!(b.is_browser());

        assert!(WebTabKey::parse("tab-").is_err());
        assert!(WebTabKey::parse("tab-UPPER").is_err());
        assert!(WebTabKey::parse("tab-bad/slash").is_err());
        assert!(WebTabKey::parse("tab-1234567890123456789012345").is_err());
        assert!(WebTabKey::parse("unknown").is_err());

        assert!(validate_browser_url(Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ")).is_ok());
        assert!(validate_browser_url(Some("https://en.wikipedia.org/wiki/Rust")).is_ok());
        assert!(validate_browser_url(Some("http://localhost:1420/?mockWeb=1")).is_ok());
        assert!(validate_browser_url(Some("http://127.0.0.1:8080/docs")).is_ok());
        assert!(validate_browser_url(Some("http://[::1]:3000/")).is_ok());

        for bad in [
            None,
            Some(""),
            Some("http://example.com"),
            Some("file:///etc/passwd"),
            Some("tdfile://localhost/img.png"),
            Some("javascript:alert(1)"),
            Some("data:text/html,hi"),
            Some("blob:https://youtube.com/abc"),
        ] {
            assert!(validate_browser_url(bad).is_err(), "must reject {bad:?}");
        }
    }

    #[test]
    fn browser_navigation_and_popup_policy_allows_https_and_loopback_blocks_dangerous_schemes() {
        for ok_url in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://duckduckgo.com/?q=rust+traits",
            "https://en.wikipedia.org/wiki/POSIX",
            "http://localhost:1420/",
            "http://127.0.0.1:5173/test",
            "http://[::1]:8000/",
        ] {
            assert_eq!(decide_browser(ok_url, true, false, false, false), NavDecision::Allow);
            assert_eq!(decide_browser(ok_url, true, true, false, false), NavDecision::Allow);
            assert_eq!(decide_browser(ok_url, false, false, false, false), NavDecision::Allow);
        }

        for bad_url in [
            "http://example.com/login",
            "file:///etc/passwd",
            "tdfile://localhost/note.png",
            "javascript:alert(1)",
            "data:text/html,<script>alert(1)</script>",
            "blob:https://youtube.com/123",
        ] {
            assert!(
                matches!(
                    decide_browser(bad_url, true, false, true, false),
                    NavDecision::Block { .. }
                ),
                "must block top-level browser nav: {bad_url}"
            );
        }

        for bad_sub in ["http://example.com/ad", "file:///etc/passwd", "tdfile://x/y", "javascript:alert(1)"] {
            assert_eq!(
                decide_browser(bad_sub, false, false, false, false),
                NavDecision::Block {
                    reason: "disallowed_subframe_scheme"
                }
            );
        }

        let browser = WebTabKey::Browser("tab-yt1".into());
        let yt_pop = Url::parse("https://accounts.google.com/ServiceLogin").unwrap();
        assert_eq!(
            decide_popup_policy(&browser, None, &[], Some(&yt_pop), false),
            PopupDecision::AllowRelated
        );
        let gesture_pop = Url::parse("https://www.youtube.com/watch?v=abc").unwrap();
        assert_eq!(
            decide_popup_policy(&browser, None, &[], Some(&gesture_pop), true),
            PopupDecision::AllowRelated
        );
        assert_eq!(
            decide_popup_policy(&browser, None, &[], Some(&gesture_pop), false),
            PopupDecision::Block {
                reason: "unsolicited_unknown_popup"
            }
        );
        let file_pop = Url::parse("file:///etc/passwd").unwrap();
        assert_eq!(
            decide_popup_policy(&browser, None, &[], Some(&file_pop), true),
            PopupDecision::Block {
                reason: "disallowed_popup_scheme"
            }
        );
    }
}
