//! Data-driven model capabilities, effort parameter mappings, and model list filtering.
//!
//! Reads the single shared specification in `src/lib/ai/model_capabilities.json` at compile time
//! so Rust and the Svelte UI stay 100% synchronized.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;

const SPEC_JSON: &str = include_str!("../../../src/lib/ai/model_capabilities.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EffortLevel {
    Auto,
    Low,
    Medium,
    High,
    Max,
}

impl EffortLevel {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "auto" => Some(Self::Auto),
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            "max" => Some(Self::Max),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Max => "max",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityRule {
    pub id: String,
    pub provider: String,
    pub prefixes: Vec<String>,
    pub supports_reasoning: bool,
    pub supports_summary: bool,
    pub effort_levels: Vec<String>,
    pub protocol: String,
    #[serde(default)]
    pub effort_map: HashMap<String, String>,
    #[serde(default)]
    pub budgets: HashMap<String, u32>,
    #[serde(default)]
    pub min_budget_tokens: Option<u32>,
    #[serde(default)]
    #[cfg_attr(not(test), allow(dead_code))]
    pub cannot_disable_thinking: bool,
    #[cfg_attr(not(test), allow(dead_code))]
    pub vision: Option<bool>,
    #[cfg_attr(not(test), allow(dead_code))]
    pub image_output: bool,
    #[cfg_attr(not(test), allow(dead_code))]
    pub context_window: Option<u32>,
    #[cfg_attr(not(test), allow(dead_code))]
    pub max_output_tokens: Option<u32>,
    pub omit_temperature_when_thinking: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CapabilitySpec {
    non_chat_substrings: Vec<String>,
    image_substrings: Vec<String>,
    rules: Vec<CapabilityRule>,
}

fn spec() -> &'static CapabilitySpec {
    static CACHE: OnceLock<CapabilitySpec> = OnceLock::new();
    CACHE.get_or_init(|| serde_json::from_str(SPEC_JSON).expect("valid model_capabilities.json"))
}

#[derive(Debug, Clone)]
pub struct ResolvedCapabilities {
    #[cfg_attr(not(test), allow(dead_code))]
    pub rule_id: String,
    pub supports_reasoning: bool,
    pub supports_summary: bool,
    pub effort_levels: Vec<EffortLevel>,
    pub protocol: String,
    pub effort_map: HashMap<String, String>,
    pub budgets: HashMap<String, u32>,
    pub min_budget_tokens: u32,
    #[cfg_attr(not(test), allow(dead_code))]
    pub cannot_disable_thinking: bool,
    #[cfg_attr(not(test), allow(dead_code))]
    pub vision: Option<bool>,
    #[cfg_attr(not(test), allow(dead_code))]
    pub image_output: bool,
    #[cfg_attr(not(test), allow(dead_code))]
    pub context_window: Option<u32>,
    #[cfg_attr(not(test), allow(dead_code))]
    pub max_output_tokens: Option<u32>,
    pub omit_temperature_when_thinking: bool,
}

impl Default for ResolvedCapabilities {
    fn default() -> Self {
        Self {
            rule_id: "unknown".into(),
            supports_reasoning: false,
            supports_summary: false,
            effort_levels: Vec::new(),
            protocol: "none".into(),
            effort_map: HashMap::new(),
            budgets: HashMap::new(),
            min_budget_tokens: 1024,
            cannot_disable_thinking: false,
            vision: None,
            image_output: false,
            context_window: None,
            max_output_tokens: None,
            omit_temperature_when_thinking: false,
        }
    }
}

pub fn normalize_model_id(provider: &str, model: &str) -> String {
    let mut clean = model.trim().to_ascii_lowercase();
    if provider.eq_ignore_ascii_case("gemini") {
        clean = clean.strip_prefix("models/").unwrap_or(&clean).to_string();
    }
    clean
}

pub fn is_non_chat_model(provider: &str, model: &str) -> bool {
    let norm = normalize_model_id(provider, model);
    if norm.is_empty() {
        return false;
    }
    let s = spec();
    if is_image_only_model(provider, model) {
        return true;
    }
    s.non_chat_substrings.iter().any(|sub| norm.contains(sub.as_str()))
}

pub fn is_image_only_model(provider: &str, model: &str) -> bool {
    let norm = normalize_model_id(provider, model);
    let s = spec();
    s.image_substrings.iter().any(|sub| norm.contains(sub.as_str()))
}

pub fn lookup_capabilities(
    provider: &str,
    model: &str,
    custom_accepts_effort: bool,
) -> ResolvedCapabilities {
    let prov = provider.trim().to_ascii_lowercase();
    let norm = normalize_model_id(&prov, model);

    if prov == "custom" {
        if custom_accepts_effort {
            let mut map = HashMap::new();
            map.insert("low".into(), "low".into());
            map.insert("medium".into(), "medium".into());
            map.insert("high".into(), "high".into());
            return ResolvedCapabilities {
                rule_id: "custom-effort".into(),
                supports_reasoning: true,
                supports_summary: true,
                effort_levels: vec![EffortLevel::Low, EffortLevel::Medium, EffortLevel::High],
                protocol: "openai_chat_effort".into(),
                effort_map: map,
                ..Default::default()
            };
        }
        return ResolvedCapabilities {
            rule_id: "custom-default".into(),
            ..Default::default()
        };
    }

    if norm.is_empty() {
        return ResolvedCapabilities::default();
    }

    for rule in &spec().rules {
        if rule.provider != prov {
            continue;
        }
        if rule
            .prefixes
            .iter()
            .any(|p| norm.starts_with(&p.to_ascii_lowercase()))
        {
            return ResolvedCapabilities {
                rule_id: rule.id.clone(),
                supports_reasoning: rule.supports_reasoning,
                supports_summary: rule.supports_summary,
                effort_levels: rule
                    .effort_levels
                    .iter()
                    .filter_map(|e| EffortLevel::parse(e))
                    .filter(|e| *e != EffortLevel::Auto)
                    .collect(),
                protocol: rule.protocol.clone(),
                effort_map: rule.effort_map.clone(),
                budgets: rule.budgets.clone(),
                min_budget_tokens: rule.min_budget_tokens.unwrap_or(1024),
                cannot_disable_thinking: rule.cannot_disable_thinking,
                vision: rule.vision,
                image_output: rule.image_output,
                context_window: rule.context_window,
                max_output_tokens: rule.max_output_tokens,
                omit_temperature_when_thinking: rule.omit_temperature_when_thinking,
            };
        }
    }

    ResolvedCapabilities::default()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffortPlan {
    pub effective_effort: EffortLevel,
    pub strip_reason: Option<String>,
    pub provider_effort_value: Option<String>,
    pub budget_tokens: Option<u32>,
    pub include_summary: bool,
    pub omit_temperature: bool,
    pub protocol: String,
    pub min_required_max_tokens: Option<u32>,
}

/// Validates and maps UI `effort` + `show_reasoning` into concrete provider protocol parameters.
/// Strips unsupported effort cleanly and returns `strip_reason` so the caller can notify the UI.
pub fn plan_effort_parameters(
    caps: &ResolvedCapabilities,
    requested_effort: EffortLevel,
    show_reasoning: bool,
    known_unsupported: bool,
) -> EffortPlan {
    let mut plan = EffortPlan {
        effective_effort: EffortLevel::Auto,
        strip_reason: None,
        provider_effort_value: None,
        budget_tokens: None,
        include_summary: show_reasoning && caps.supports_summary && !known_unsupported,
        omit_temperature: false,
        protocol: caps.protocol.clone(),
        min_required_max_tokens: None,
    };

    if known_unsupported && requested_effort != EffortLevel::Auto {
        plan.strip_reason = Some("Effort isn't supported by this model; sent without it".into());
        return plan;
    }

    if requested_effort == EffortLevel::Auto {
        if !caps.supports_reasoning {
            plan.include_summary = false;
        }
        return plan;
    }

    if !caps.supports_reasoning || caps.effort_levels.is_empty() {
        plan.include_summary = false;
        plan.strip_reason = Some(format!(
            "Ignored unsupported effort '{}' for this model; sent default request",
            requested_effort.as_str()
        ));
        return plan;
    }

    // Check if the exact requested level is supported; if not, report and drop cleanly.
    if !caps.effort_levels.contains(&requested_effort) {
        plan.strip_reason = Some(format!(
            "Model doesn't support '{}' effort; using provider default",
            requested_effort.as_str()
        ));
        return plan;
    }

    plan.effective_effort = requested_effort;
    plan.omit_temperature = caps.omit_temperature_when_thinking;

    match caps.protocol.as_str() {
        "anthropic_adaptive" | "openai_reasoning" | "openai_chat_effort" | "gemini_level" => {
            plan.provider_effort_value = caps
                .effort_map
                .get(requested_effort.as_str())
                .cloned()
                .or_else(|| Some(requested_effort.as_str().to_string()));
        }
        "anthropic_budget" | "gemini_budget" => {
            if let Some(&b) = caps.budgets.get(requested_effort.as_str()) {
                let clamped = b.max(caps.min_budget_tokens);
                plan.budget_tokens = Some(clamped);
                if caps.protocol == "anthropic_budget" {
                    plan.min_required_max_tokens = Some(clamped.saturating_add(1024));
                }
            }
        }
        _ => {}
    }

    plan
}

/// Checks if an HTTP 400 error body indicates rejection of thinking/reasoning/effort params.
pub fn is_unsupported_effort_http_error(err_body: &str) -> bool {
    let low = err_body.to_ascii_lowercase();
    let mentions_param = [
        "reasoning_effort",
        "reasoning.effort",
        "reasoning",
        "output_config",
        "effort",
        "thinking_budget",
        "thinkingbudget",
        "thinking_level",
        "thinkinglevel",
        "thinking",
        "budget_tokens",
        "include_thoughts",
        "includethoughts",
    ]
    .iter()
    .any(|kw| low.contains(kw));
    let mentions_invalid = [
        "unsupported",
        "not supported",
        "unknown parameter",
        "unrecognized",
        "invalid",
        "not allowed",
        "extra inputs",
        "unknown field",
    ]
    .iter()
    .any(|kw| low.contains(kw));
    mentions_param && mentions_invalid
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_lookup_covers_known_patterns_and_safe_unknowns() {
        let opus46 = lookup_capabilities("anthropic", "claude-opus-4-6-20260501", false);
        assert_eq!(opus46.rule_id, "anthropic-opus-4.6+");
        assert!(opus46.supports_reasoning);
        assert_eq!(opus46.vision, Some(true));
        assert!(!opus46.image_output);
        assert_eq!(opus46.context_window, Some(200_000));
        assert_eq!(opus46.max_output_tokens, Some(128_000));
        assert_eq!(opus46.protocol, "anthropic_adaptive");
        assert_eq!(
            opus46.effort_levels,
            vec![EffortLevel::Low, EffortLevel::Medium, EffortLevel::High, EffortLevel::Max]
        );
        assert!(opus46.omit_temperature_when_thinking);

        let sonnet45 = lookup_capabilities("anthropic", "claude-sonnet-4-5-20250929", false);
        assert_eq!(sonnet45.protocol, "anthropic_budget");
        assert_eq!(
            sonnet45.effort_levels,
            vec![EffortLevel::Low, EffortLevel::Medium, EffortLevel::High]
        );

        let gpt52 = lookup_capabilities("openai", "gpt-5.2", false);
        assert!(gpt52.supports_reasoning);
        assert_eq!(gpt52.effort_map.get("max").map(String::as_str), Some("xhigh"));

        let gpt4o = lookup_capabilities("openai", "gpt-4o", false);
        assert!(!gpt4o.supports_reasoning);
        assert!(gpt4o.effort_levels.is_empty());

        let gem3pro = lookup_capabilities("gemini", "models/gemini-3-pro-preview", false);
        assert_eq!(gem3pro.protocol, "gemini_level");
        assert_eq!(gem3pro.effort_levels, vec![EffortLevel::Low, EffortLevel::High]);
        assert!(gem3pro.cannot_disable_thinking);

        let gem25flash = lookup_capabilities("gemini", "gemini-2.5-flash", false);
        assert_eq!(gem25flash.protocol, "gemini_budget");
        assert_eq!(gem25flash.budgets.get("medium").copied(), Some(8192));

        let unknown = lookup_capabilities("openai", "totally-unknown-model-x", false);
        assert!(!unknown.supports_reasoning);
        assert!(unknown.effort_levels.is_empty());
        assert_eq!(unknown.vision, None);

        let custom_off = lookup_capabilities("custom", "llama3.3", false);
        assert!(!custom_off.supports_reasoning);
        let custom_on = lookup_capabilities("custom", "deepseek-r1", true);
        assert!(custom_on.supports_reasoning);
        assert_eq!(custom_on.protocol, "openai_chat_effort");
    }

    #[test]
    fn effort_mapping_respects_constraints_and_strips_unsupported() {
        let s45 = lookup_capabilities("anthropic", "claude-sonnet-4-5", false);
        let plan_high = plan_effort_parameters(&s45, EffortLevel::High, true, false);
        assert_eq!(plan_high.budget_tokens, Some(16384));
        assert_eq!(plan_high.min_required_max_tokens, Some(17408));
        assert!(plan_high.omit_temperature);
        assert!(plan_high.include_summary);
        assert!(plan_high.strip_reason.is_none());

        let gpt4o = lookup_capabilities("openai", "gpt-4o", false);
        let stripped = plan_effort_parameters(&gpt4o, EffortLevel::High, true, false);
        assert_eq!(stripped.effective_effort, EffortLevel::Auto);
        assert!(stripped.strip_reason.is_some());
        assert!(!stripped.include_summary);

        let auto_plan = plan_effort_parameters(&s45, EffortLevel::Auto, false, false);
        assert_eq!(auto_plan.budget_tokens, None);
        assert_eq!(auto_plan.provider_effort_value, None);
        assert!(!auto_plan.omit_temperature);
    }

    #[test]
    fn filters_non_chat_and_image_models() {
        assert!(is_non_chat_model("openai", "text-embedding-3-large"));
        assert!(is_non_chat_model("openai", "whisper-1"));
        assert!(is_non_chat_model("openai", "gpt-4o-mini-tts"));
        assert!(is_non_chat_model("openai", "gpt-image-1"));
        assert!(is_image_only_model("openai", "gpt-image-1"));
        assert!(is_image_only_model("gemini", "gemini-2.5-flash-image"));
        assert!(!is_non_chat_model("openai", "gpt-5"));
        assert!(!is_non_chat_model("anthropic", "claude-sonnet-4-6"));
    }
}

