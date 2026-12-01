/**
 * Pure provider selection and key-requirement logic shared by ChatView, ModelBar,
 * and unit tests so header labels, banners, Send state, and Rust requests always
 * derive from one single source of truth.
 */
import type {
  ApiProviderConfig,
  ApiProviderId,
  CachedProviderModels,
  SecretStatusReport,
} from './types';

export const PROVIDER_ORDER: readonly ApiProviderId[] = ['anthropic', 'openai', 'gemini', 'custom'];

export function isProviderConfigured(
  id: ApiProviderId,
  cfg: ApiProviderConfig | undefined,
  secrets: SecretStatusReport | null,
): boolean {
  if (!cfg || !cfg.enabled) return false;
  if (id === 'custom') {
    return Boolean(
      secrets?.providers?.custom?.configured ||
        cfg.baseUrl?.trim() ||
        cfg.model?.trim(),
    );
  }
  return Boolean(secrets?.providers?.[id]?.configured);
}

export function needsProviderKey(
  provider: ApiProviderId,
  secrets: SecretStatusReport | null,
): boolean {
  if (provider === 'custom') return false;
  return secrets !== null && !secrets.providers?.[provider]?.configured;
}

export interface SmartDefaultInput {
  defaultProvider: ApiProviderId;
  defaultModel: string;
  lastUsedProvider: ApiProviderId;
  providers: Record<ApiProviderId, ApiProviderConfig>;
  secrets: SecretStatusReport | null;
  cache?: Partial<Record<ApiProviderId, CachedProviderModels>>;
}

export function pickSmartDefaultProvider(input: SmartDefaultInput): {
  provider: ApiProviderId;
  model: string;
} {
  const { defaultProvider, defaultModel, lastUsedProvider, providers, secrets, cache } = input;

  let chosen: ApiProviderId | null = null;

  if (isProviderConfigured(defaultProvider, providers[defaultProvider], secrets)) {
    chosen = defaultProvider;
  } else if (isProviderConfigured(lastUsedProvider, providers[lastUsedProvider], secrets)) {
    chosen = lastUsedProvider;
  } else {
    for (const id of PROVIDER_ORDER) {
      if (isProviderConfigured(id, providers[id], secrets)) {
        chosen = id;
        break;
      }
    }
  }

  if (!chosen) {
    if (providers[defaultProvider]?.enabled) {
      chosen = defaultProvider;
    } else {
      chosen = PROVIDER_ORDER.find((id) => providers[id]?.enabled) ?? 'anthropic';
    }
  }

  const fromDefault = chosen === defaultProvider ? defaultModel.trim() : '';
  const fromLegacyCfg = providers[chosen]?.model?.trim() ?? '';
  const fromCache = cache?.[chosen]?.models?.[0]?.id?.trim() ?? '';
  const model = fromDefault || fromLegacyCfg || fromCache;

  return { provider: chosen, model };
}

