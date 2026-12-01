/**
 * Frontend mirror of `src-tauri/src/ai/capabilities.rs` backed by the single
 * shared data file `src/lib/ai/model_capabilities.json`.
 */
import spec from './model_capabilities.json';
import { t } from '../i18n';
import type { AiModelOption, ApiProviderId, EffortLevel } from './types';

export interface ModelCapabilityInfo {
  ruleId: string;
  supportsReasoning: boolean;
  supportsSummary: boolean;
  effortLevels: EffortLevel[];
  cannotDisableThinking: boolean;
  vision: boolean | null;
  imageOutput: boolean;
  contextWindow: number | null;
  maxOutputTokens: number | null;
  omitTemperatureWhenThinking: boolean;
  restrictions: string[];
}

export function normalizeModelId(provider: ApiProviderId, modelId: string): string {
  let clean = modelId.trim().toLowerCase();
  if (provider === 'gemini') clean = clean.replace(/^models\//, '');
  return clean;
}

export function isImageOnlyModel(provider: ApiProviderId, modelId: string): boolean {
  const norm = normalizeModelId(provider, modelId);
  if (!norm) return false;
  return spec.imageSubstrings.some((sub) => norm.includes(sub));
}

export function isNonChatModel(provider: ApiProviderId, modelId: string): boolean {
  const norm = normalizeModelId(provider, modelId);
  if (!norm) return false;
  if (isImageOnlyModel(provider, modelId)) return true;
  return spec.nonChatSubstrings.some((sub) => norm.includes(sub));
}

export function filterChatModels(provider: ApiProviderId, models: AiModelOption[]): AiModelOption[] {
  return models.filter((m) => !isNonChatModel(provider, m.id) && !isImageOnlyModel(provider, m.id));
}

export function filterImageModels(provider: ApiProviderId, models: AiModelOption[]): AiModelOption[] {
  return models.filter((m) => isImageOnlyModel(provider, m.id));
}

export function fallbackModelsForProvider(provider: ApiProviderId): AiModelOption[] {
  const raw = spec.fallbackModels[provider] ?? [];
  return raw.map((m) => ({ id: m.id, label: m.label, createdAt: null }));
}

export function lookupCapabilities(
  provider: ApiProviderId,
  modelId: string,
  customAcceptsReasoningEffort = false,
): ModelCapabilityInfo {
  const norm = normalizeModelId(provider, modelId);
  if (provider === 'custom') {
    if (customAcceptsReasoningEffort) {
      return {
        ruleId: 'custom-effort',
        supportsReasoning: true,
        supportsSummary: true,
        effortLevels: ['low', 'medium', 'high'],
        cannotDisableThinking: false,
        vision: null,
        imageOutput: false,
        contextWindow: null,
        maxOutputTokens: null,
        omitTemperatureWhenThinking: false,
        restrictions: [],
      };
    }
    return {
      ruleId: 'custom-default',
      supportsReasoning: false,
      supportsSummary: false,
      effortLevels: [],
      cannotDisableThinking: false,
      vision: null,
      imageOutput: false,
      contextWindow: null,
      maxOutputTokens: null,
      omitTemperatureWhenThinking: false,
      restrictions: [],
    };
  }

  if (norm) {
    for (const rule of spec.rules) {
      if (rule.provider !== provider) continue;
      if (rule.prefixes.some((p) => norm.startsWith(p.toLowerCase()))) {
        return {
          ruleId: rule.id,
          supportsReasoning: rule.supportsReasoning,
          supportsSummary: rule.supportsSummary,
          effortLevels: rule.effortLevels as EffortLevel[],
          cannotDisableThinking: Boolean((rule as { cannotDisableThinking?: boolean }).cannotDisableThinking),
          vision: rule.vision,
          imageOutput: rule.imageOutput,
          contextWindow: rule.contextWindow,
          maxOutputTokens: rule.maxOutputTokens,
          omitTemperatureWhenThinking: rule.omitTemperatureWhenThinking,
          restrictions: rule.restrictions ?? [],
        };
      }
    }
  }

  return {
    ruleId: 'unknown',
    supportsReasoning: false,
    supportsSummary: false,
    effortLevels: [],
    cannotDisableThinking: false,
    vision: null,
    imageOutput: false,
    contextWindow: null,
    maxOutputTokens: null,
    omitTemperatureWhenThinking: false,
    restrictions: [],
  };
}

export function formatContextBadge(tokens: number | null): string | null {
  if (!tokens || tokens <= 0) return null;
  if (tokens >= 1_000_000) {
    const m = tokens / 1_000_000;
    return `${Number.isInteger(m) ? m : m.toFixed(1)}M`;
  }
  return `${Math.round(tokens / 1000)}k`;
}

export function shortProviderName(provider: ApiProviderId): string {
  switch (provider) {
    case 'anthropic':
      return 'Anthropic';
    case 'openai':
      return 'OpenAI';
    case 'gemini':
      return 'Gemini';
    case 'custom':
      return 'Custom';
  }
}

export function effortLabel(effort: string | undefined): string {
  switch (effort) {
    case 'low':
      return t('ai.effort.levels.low');
    case 'medium':
      return t('ai.effort.levels.medium');
    case 'high':
      return t('ai.effort.levels.high');
    case 'max':
      return t('ai.effort.levels.max');
    default:
      return t('ai.effort.levels.auto');
  }
}

export function compactModelLabel(modelId: string, fullLabel?: string): string {
  const clean = modelId.trim();
  if (!clean) return '';
  if (fullLabel && fullLabel !== clean) {
    // Strip trailing ` (model-id)` suffix for tight header display while preserving the readable name.
    const idx = fullLabel.indexOf(` (${clean})`);
    if (idx > 0) return fullLabel.slice(0, idx).trim();
    return fullLabel;
  }
  // Tidy common Anthropic dated suffixes (e.g. claude-sonnet-4-6-20260501 -> Sonnet 4.6) cleanly.
  const withoutDate = clean.replace(/-\d{8}$/, '');
  return withoutDate;
}

export function sanitizeEffortForModel(
  effort: EffortLevel,
  caps: ModelCapabilityInfo,
  unsupported: boolean,
): EffortLevel {
  if (unsupported || !caps.supportsReasoning || caps.effortLevels.length === 0) return 'auto';
  if (effort === 'auto') return 'auto';
  return caps.effortLevels.includes(effort) ? effort : 'auto';
}

