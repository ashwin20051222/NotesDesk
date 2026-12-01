//! Native AI assistant backend: Web mode child webview orchestration,
//! secret key management, and (in Phase 3/4) streaming LLM providers,
//! local history, and image import.

pub mod capabilities;
pub mod history;
pub mod images;
pub mod providers;
pub mod web;
pub mod web_inline;
pub mod web_policy;

use crate::db::{Error, Result};
use crate::secrets::Secrets;
use serde::Serialize;
use std::collections::HashMap;

pub const AI_API_PROVIDERS: [&str; 4] = ["anthropic", "openai", "gemini", "custom"];

pub fn secret_name_for_provider(provider: &str) -> Result<String> {
    let clean = provider.trim().to_ascii_lowercase();
    if AI_API_PROVIDERS.contains(&clean.as_str()) {
        Ok(format!("ai.{clean}"))
    } else {
        Err(Error(format!("Unknown AI API provider: {provider}")))
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretKeyStatus {
    pub configured: bool,
    pub last4: Option<String>,
    pub backend: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretStatusReport {
    pub default_backend: String,
    pub providers: HashMap<String, SecretKeyStatus>,
}

pub fn mask_last4(secret: &str) -> Option<String> {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        return None;
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 4 {
        Some("••••".into())
    } else {
        Some(chars[chars.len() - 4..].iter().collect())
    }
}

pub fn key_status_for(secrets: &Secrets, provider: &str) -> Result<SecretKeyStatus> {
    let key_name = secret_name_for_provider(provider)?;
    let val = secrets.get(&key_name)?;
    let last4 = val.as_deref().and_then(mask_last4);
    Ok(SecretKeyStatus {
        configured: last4.is_some(),
        last4,
        backend: secrets.backend_for(Some(&key_name)).into(),
    })
}

pub fn all_key_statuses(secrets: &Secrets) -> Result<SecretStatusReport> {
    let mut providers = HashMap::new();
    for p in AI_API_PROVIDERS {
        providers.insert(p.to_string(), key_status_for(secrets, p)?);
    }
    Ok(SecretStatusReport {
        default_backend: secrets.backend_for(None).into(),
        providers,
    })
}

pub fn set_provider_key(secrets: &Secrets, provider: &str, key: &str) -> Result<SecretKeyStatus> {
    let key_name = secret_name_for_provider(provider)?;
    let trimmed = key.trim();
    if trimmed.is_empty() {
        secrets.remove(&key_name)?;
    } else {
        secrets.set(&key_name, trimmed)?;
    }
    key_status_for(secrets, provider)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_only_last_four_chars() {
        assert_eq!(mask_last4(""), None);
        assert_eq!(mask_last4("   "), None);
        assert_eq!(mask_last4("abc"), Some("••••".into()));
        assert_eq!(mask_last4("sk-test-9876"), Some("9876".into()));
    }

    #[test]
    fn validates_provider_secret_names() {
        assert_eq!(secret_name_for_provider("Anthropic").unwrap(), "ai.anthropic");
        assert!(secret_name_for_provider("../evil").is_err());
    }
}
