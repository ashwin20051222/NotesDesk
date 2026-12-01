import test from 'node:test';
import assert from 'node:assert/strict';
import {
  isProviderConfigured,
  needsProviderKey,
  pickSmartDefaultProvider,
} from '../../src/lib/ai/providerSelect.ts';

function baseProviders() {
  return {
    anthropic: { enabled: true, model: '', baseUrl: '', maxTokens: 4096, temperature: null, acceptsReasoningEffort: false },
    openai: { enabled: true, model: '', baseUrl: '', maxTokens: 4096, temperature: null, acceptsReasoningEffort: false },
    gemini: { enabled: true, model: '', baseUrl: '', maxTokens: 4096, temperature: null, acceptsReasoningEffort: false },
    custom: { enabled: false, model: '', baseUrl: 'http://localhost:11434/v1', maxTokens: 4096, temperature: null, acceptsReasoningEffort: false },
  };
}

test('pickSmartDefaultProvider selects custom when only NVIDIA custom is configured and enabled', () => {
  const providers = baseProviders();
  providers.anthropic.enabled = false;
  providers.openai.enabled = false;
  providers.gemini.enabled = false;
  providers.custom.enabled = true;
  providers.custom.baseUrl = 'https://integrate.api.nvidia.com/v1';
  providers.custom.model = 'nvidia/nemotron-3.5-lightning-30b-a3b';

  const secrets = {
    defaultBackend: 'secret-service',
    providers: {
      anthropic: { configured: false, last4: null, backend: 'secret-service' },
      openai: { configured: false, last4: null, backend: 'secret-service' },
      gemini: { configured: false, last4: null, backend: 'secret-service' },
      custom: { configured: true, last4: 'M-ED', backend: 'secret-service' },
    },
  };

  const picked = pickSmartDefaultProvider({
    defaultProvider: 'openai',
    defaultModel: '',
    lastUsedProvider: 'openai',
    providers,
    secrets,
  });

  assert.equal(picked.provider, 'custom');
  assert.equal(picked.model, 'nvidia/nemotron-3.5-lightning-30b-a3b');
  assert.equal(needsProviderKey(picked.provider, secrets), false);
});

test('pickSmartDefaultProvider picks custom even if other providers are enabled without keys', () => {
  const providers = baseProviders();
  providers.custom.enabled = true;
  providers.custom.baseUrl = 'https://integrate.api.nvidia.com/v1';

  const secrets = {
    defaultBackend: 'secret-service',
    providers: {
      anthropic: { configured: false, last4: null, backend: 'secret-service' },
      openai: { configured: false, last4: null, backend: 'secret-service' },
      gemini: { configured: false, last4: null, backend: 'secret-service' },
      custom: { configured: true, last4: 'M-ED', backend: 'secret-service' },
    },
  };

  const cache = {
    custom: {
      fetchedAt: Date.now(),
      error: null,
      models: [{ id: 'nvidia/nemotron-3.5-lightning-30b-a3b', label: 'Nemotron' }],
    },
  };

  const picked = pickSmartDefaultProvider({
    defaultProvider: 'anthropic',
    defaultModel: '',
    lastUsedProvider: 'openai',
    providers,
    secrets,
    cache,
  });

  assert.equal(picked.provider, 'custom');
  assert.equal(picked.model, 'nvidia/nemotron-3.5-lightning-30b-a3b');
  assert.equal(isProviderConfigured('custom', providers.custom, secrets), true);
  assert.equal(isProviderConfigured('openai', providers.openai, secrets), false);
});

test('pickSmartDefaultProvider respects explicit defaultProvider when configured', () => {
  const providers = baseProviders();
  providers.custom.enabled = true;
  const secrets = {
    defaultBackend: 'secret-service',
    providers: {
      anthropic: { configured: true, last4: '1111', backend: 'secret-service' },
      openai: { configured: false, last4: null, backend: 'secret-service' },
      gemini: { configured: false, last4: null, backend: 'secret-service' },
      custom: { configured: true, last4: 'M-ED', backend: 'secret-service' },
    },
  };

  const picked = pickSmartDefaultProvider({
    defaultProvider: 'anthropic',
    defaultModel: 'claude-sonnet-4-6',
    lastUsedProvider: 'custom',
    providers,
    secrets,
  });

  assert.equal(picked.provider, 'anthropic');
  assert.equal(picked.model, 'claude-sonnet-4-6');
  assert.equal(needsProviderKey('anthropic', secrets), false);
  assert.equal(needsProviderKey('openai', secrets), true);
});

