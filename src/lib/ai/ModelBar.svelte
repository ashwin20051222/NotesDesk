<script lang="ts">
  import Icon from '../components/Icon.svelte';
  import { t } from '../i18n';
  import { aiState } from './ai.svelte';
  import EffortControl from './EffortControl.svelte';
  import ModelPicker from './ModelPicker.svelte';
  import {
    compactModelLabel,
    lookupCapabilities,
    normalizeModelId,
    shortProviderName,
  } from './modelCapabilities';
  import { prefs } from '../prefs.svelte';
  import type { ApiProviderId, EffortLevel, SecretStatusReport } from './types';

  let {
    provider,
    model,
    effort,
    showReasoning,
    secretStatus,
    canClear = false,
    disabled = false,
    pickerOpen = $bindable(false),
    onSelectModel,
    onChangeEffort,
    onChangeShowReasoning,
    onSetAsDefault,
    onClearChat,
    onSecretUpdated,
    onReturnFocus,
  }: {
    provider: ApiProviderId;
    model: string;
    effort: EffortLevel;
    showReasoning: boolean;
    secretStatus: SecretStatusReport | null;
    canClear?: boolean;
    disabled?: boolean;
    pickerOpen?: boolean;
    onSelectModel: (provider: ApiProviderId, model: string, label?: string) => void;
    onChangeEffort: (next: EffortLevel) => void;
    onChangeShowReasoning: (next: boolean) => void;
    onSetAsDefault: () => void;
    onClearChat: () => void;
    onSecretUpdated?: (next: SecretStatusReport) => void;
    onReturnFocus?: () => void;
  } = $props();

  const caps = $derived(
    lookupCapabilities(provider, model, Boolean(prefs.aiProviders.custom.acceptsReasoningEffort)),
  );
  const effortUnsupported = $derived(aiState.isEffortUnsupported(provider, model));

  const missingRemote = $derived.by(() => {
    const clean = model.trim();
    if (!clean) return false;
    const entry = aiState.cachedEntry(provider);
    if (!entry || entry.error || entry.models.length === 0) return false;
    const norm = normalizeModelId(provider, clean);
    return !entry.models.some((m) => normalizeModelId(provider, m.id) === norm);
  });

  const displayLabel = $derived.by(() => {
    const prov = shortProviderName(provider);
    const clean = model.trim();
    if (!clean) return `${prov} · ${t('ai.picker.chooseModelShort')}`;
    const cacheList = aiState.cachedEntry(provider)?.models ?? [];
    const match = cacheList.find((m) => normalizeModelId(provider, m.id) === normalizeModelId(provider, clean));
    return `${prov} - ${compactModelLabel(clean, match?.label)}`;
  });

  function closePicker() {
    pickerOpen = false;
    onReturnFocus?.();
  }
</script>

<div class="model-bar-wrap">
  <div class="model-bar">
    <button
      type="button"
      class="model-btn"
      class:warn={missingRemote || !model.trim()}
      aria-haspopup="dialog"
      aria-expanded={pickerOpen}
      title={model.trim() ? `${shortProviderName(provider)} · ${model}` : t('ai.picker.chooseModelShort')}
      onclick={() => (pickerOpen = !pickerOpen)}
      {disabled}
    >
      <span class="model-btn-text">{displayLabel}</span>
      {#if missingRemote}
        <span class="warn-dot" title={t('ai.picker.notListedHint')} aria-label={t('ai.picker.notListedBadge')}>
          <Icon name="info" size={12} />
        </span>
      {/if}
      <Icon name="chevron-down" size={12} />
    </button>

    <div class="bar-right">
      <EffortControl
        {effort}
        {showReasoning}
        {caps}
        unsupported={effortUnsupported}
        {disabled}
        {onChangeEffort}
        {onChangeShowReasoning}
        {onReturnFocus}
      />

      {#if canClear}
        <button
          class="icon-btn clear-chat-btn"
          type="button"
          data-tip={t('ai.chat.clearChat')}
          aria-label={t('ai.chat.clearChat')}
          onclick={onClearChat}
        >
          <Icon name="trash" size={13} />
        </button>
      {/if}
    </div>
  </div>

  {#if pickerOpen}
    <ModelPicker
      {provider}
      {model}
      {secretStatus}
      mode="chat"
      onSelect={onSelectModel}
      {onSetAsDefault}
      {onSecretUpdated}
      onClose={closePicker}
    />
  {/if}
</div>

<style>
  .model-bar-wrap {
    position: relative;
    z-index: 40;
    flex: none;
    padding: 7px 10px;
    border-bottom: 1px solid var(--hairline);
    background: var(--bg);
  }
  .model-bar {
    container-type: inline-size;
    container-name: modelbar;
    width: 100%;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    min-width: 0;
    flex-wrap: nowrap;
  }
  .model-btn {
    flex: 1 1 0%;
    min-width: 0;
    height: 26px;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 0 8px;
    border-radius: var(--r-sm);
    border: 1px solid var(--hairline);
    background: var(--bg-elevated);
    color: var(--text);
    font-size: var(--fs-caption);
    font-weight: var(--fw-550);
    transition: background var(--dur-fast) var(--ease-out);
  }
  .model-btn:hover:not(:disabled) {
    background: var(--fill);
  }
  .model-btn.warn {
    border-color: color-mix(in srgb, var(--c-orange) 45%, var(--hairline));
  }
  .model-btn-text {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    text-align: left;
  }
  .warn-dot {
    flex: none;
    display: inline-flex;
    color: var(--c-orange);
  }
  .bar-right {
    flex: none;
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .clear-chat-btn {
    flex: none;
    width: 26px;
    height: 26px;
    padding: 0;
  }
</style>

