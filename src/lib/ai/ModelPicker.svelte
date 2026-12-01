<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';
  import Icon from '../components/Icon.svelte';
  import { api } from '../api';
  import { t } from '../i18n';
  import { prefs } from '../prefs.svelte';
  import { ui } from '../ui.svelte';
  import { aiState } from './ai.svelte';
  import {
    formatContextBadge,
    lookupCapabilities,
    normalizeModelId,
    shortProviderName,
  } from './modelCapabilities';
  import type { AiModelOption, ApiProviderId, SecretStatusReport } from './types';

  let {
    provider,
    model,
    secretStatus,
    mode = 'chat',
    onSelect,
    onSetAsDefault,
    onSecretUpdated,
    onClose,
  }: {
    provider: ApiProviderId;
    model: string;
    secretStatus: SecretStatusReport | null;
    mode?: 'chat' | 'default';
    onSelect: (provider: ApiProviderId, model: string, label?: string) => void;
    onSetAsDefault?: () => void;
    onSecretUpdated?: (next: SecretStatusReport) => void;
    onClose: () => void;
  } = $props();

  const ALL_PROVIDERS: ApiProviderId[] = ['anthropic', 'openai', 'gemini', 'custom'];
  const GROUP_TITLES: Record<ApiProviderId, string> = {
    anthropic: t('ai.settings.providerNames.anthropic'),
    openai: t('ai.settings.providerNames.openai'),
    gemini: t('ai.settings.providerNames.gemini'),
    custom: t('ai.settings.providerNames.custom'),
  };

  let query = $state('');
  let customProvider = $state<ApiProviderId>(untrack(() => provider));
  let customModelDraft = $state('');
  let pasteKeyOpenFor = $state<ApiProviderId | null>(null);
  let keyDraft = $state('');
  let savingKey = $state(false);
  let activeIndex = $state(0);

  let popoverEl: HTMLDivElement | undefined = $state();
  let searchEl: HTMLInputElement | undefined = $state();

  function keyConfigured(pid: ApiProviderId): boolean {
    if (pid === 'custom') return true;
    return Boolean(secretStatus?.providers[pid]?.configured);
  }

  function providerVisible(pid: ApiProviderId): boolean {
    return prefs.aiProviders[pid].enabled || pid === provider;
  }

  interface FlatRow {
    rowKey: string;
    section: 'pinned' | 'recent' | ApiProviderId;
    provider: ApiProviderId;
    model: string;
    label: string;
    isCurrent: boolean;
    missingFromRemote: boolean;
  }

  function matchesQuery(text: string): boolean {
    const q = query.trim().toLowerCase();
    if (!q) return true;
    return text.toLowerCase().includes(q);
  }

  function isSelected(pid: ApiProviderId, id: string): boolean {
    return pid === provider && normalizeModelId(pid, id) === normalizeModelId(pid, model);
  }

  function isMissingFromRemote(pid: ApiProviderId, id: string): boolean {
    const entry = aiState.cachedEntry(pid);
    if (!entry || entry.error || entry.models.length === 0) return false;
    const norm = normalizeModelId(pid, id);
    return !entry.models.some((m) => normalizeModelId(pid, m.id) === norm);
  }

  const providerLists = $derived.by(() => {
    const out: Record<
      ApiProviderId,
      { rows: AiModelOption[]; usingFallback: boolean; error: string | null }
    > = {
      anthropic: { rows: [], usingFallback: false, error: null },
      openai: { rows: [], usingFallback: false, error: null },
      gemini: { rows: [], usingFallback: false, error: null },
      custom: { rows: [], usingFallback: false, error: null },
    };
    for (const pid of ALL_PROVIDERS) {
      const info = aiState.modelsForPicker(pid);
      let rows = info.models.slice();
      if (pid === provider && model.trim()) {
        const curNorm = normalizeModelId(pid, model);
        if (!rows.some((r) => normalizeModelId(pid, r.id) === curNorm)) {
          rows = [{ id: model.trim(), label: model.trim(), createdAt: null }, ...rows];
        }
      }
      out[pid] = {
        rows: rows.filter((r) => matchesQuery(`${shortProviderName(pid)} ${GROUP_TITLES[pid]} ${r.label} ${r.id}`)),
        usingFallback: info.usingFallback,
        error: info.error,
      };
    }
    return out;
  });

  const pinnedRows = $derived(
    prefs.aiPinnedModels.filter((p) =>
      matchesQuery(`${shortProviderName(p.provider)} ${p.label ?? ''} ${p.model}`),
    ),
  );

  const recentRows = $derived(
    prefs.aiRecentModels
      .filter((r) => matchesQuery(`${shortProviderName(r.provider)} ${r.label ?? ''} ${r.model}`))
      .slice(0, 5),
  );

  const flatRows = $derived.by((): FlatRow[] => {
    const out: FlatRow[] = [];
    for (const p of pinnedRows) {
      out.push({
        rowKey: `pinned:${p.provider}:${p.model}`,
        section: 'pinned',
        provider: p.provider,
        model: p.model,
        label: p.label ?? p.model,
        isCurrent: isSelected(p.provider, p.model),
        missingFromRemote: isMissingFromRemote(p.provider, p.model),
      });
    }
    for (const r of recentRows) {
      out.push({
        rowKey: `recent:${r.provider}:${r.model}`,
        section: 'recent',
        provider: r.provider,
        model: r.model,
        label: r.label ?? r.model,
        isCurrent: isSelected(r.provider, r.model),
        missingFromRemote: isMissingFromRemote(r.provider, r.model),
      });
    }
    for (const pid of ALL_PROVIDERS) {
      if (!providerVisible(pid)) continue;
      for (const m of providerLists[pid].rows) {
        out.push({
          rowKey: `prov:${pid}:${m.id}`,
          section: pid,
          provider: pid,
          model: m.id,
          label: m.label || m.id,
          isCurrent: isSelected(pid, m.id),
          missingFromRemote: isSelected(pid, m.id) && isMissingFromRemote(pid, m.id),
        });
      }
    }
    return out;
  });

  $effect(() => {
    if (activeIndex >= flatRows.length) {
      activeIndex = Math.max(0, flatRows.length - 1);
    }
  });

  const anyRefreshing = $derived(ALL_PROVIDERS.some((p) => Boolean(aiState.loadingModels[p])));

  async function refreshAllConfigured() {
    const targets = ALL_PROVIDERS.filter(
      (pid) => providerVisible(pid) && (pid === 'custom' || keyConfigured(pid)),
    );
    await Promise.all(targets.map((pid) => aiState.refreshProviderModels(pid, true)));
  }

  async function saveInlineKey(pid: ApiProviderId) {
    const raw = keyDraft.trim();
    keyDraft = '';
    if (!raw || savingKey) return;
    savingKey = true;
    try {
      const updated = await api.aiSecretSet(pid, raw);
      pasteKeyOpenFor = null;
      aiState.setSecretProviderStatus(pid, updated);
      const fresh = await aiState.refreshSecretStatus();
      if (fresh) onSecretUpdated?.(fresh);
      await aiState.refreshProviderModels(pid, true);
    } catch (e) {
      ui.error(e);
    } finally {
      savingKey = false;
    }
  }

  function chooseRow(pid: ApiProviderId, id: string, label?: string) {
    onSelect(pid, id, label);
    onClose();
  }

  function submitCustomModel() {
    const clean = customModelDraft.trim();
    if (!clean) return;
    chooseRow(customProvider, clean);
  }

  function handleSearchKey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      onClose();
      return;
    }
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      if (flatRows.length > 0) activeIndex = (activeIndex + 1) % flatRows.length;
      return;
    }
    if (e.key === 'ArrowUp') {
      e.preventDefault();
      if (flatRows.length > 0) activeIndex = (activeIndex - 1 + flatRows.length) % flatRows.length;
      return;
    }
    if (e.key === 'Enter' && !e.shiftKey) {
      if (flatRows.length > 0 && flatRows[activeIndex]) {
        e.preventDefault();
        const row = flatRows[activeIndex];
        chooseRow(row.provider, row.model, row.label);
      }
    }
  }

  onMount(() => {
    void tick().then(() => searchEl?.focus());

    // Background-refresh stale (>24h) configured providers once on open.
    for (const pid of ALL_PROVIDERS) {
      if (providerVisible(pid) && keyConfigured(pid) && aiState.isCacheStale(pid)) {
        if (pid === 'custom' && !prefs.aiProviders.custom.baseUrl.trim()) continue;
        void aiState.refreshProviderModels(pid, true);
      }
    }

    const onDown = (e: PointerEvent) => {
      if (popoverEl && !popoverEl.contains(e.target as Node)) {
        onClose();
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener('pointerdown', onDown, true);
    window.addEventListener('keydown', onKey, true);
    return () => {
      window.removeEventListener('pointerdown', onDown, true);
      window.removeEventListener('keydown', onKey, true);
    };
  });
</script>

<div
  class="picker-pop"
  bind:this={popoverEl}
  role="dialog"
  aria-label={t('ai.picker.title')}
>
  <div class="picker-search-row">
    <div class="search-box">
      <Icon name="search" size={13} />
      <input
        bind:this={searchEl}
        type="text"
        class="search-input"
        role="combobox"
        aria-expanded="true"
        aria-autocomplete="list"
        aria-controls="ai-model-listbox"
        aria-activedescendant={flatRows[activeIndex]?.rowKey ?? undefined}
        aria-label={t('ai.picker.searchPlaceholder')}
        placeholder={t('ai.picker.searchPlaceholder')}
        bind:value={query}
        onkeydown={handleSearchKey}
      />
      {#if query}
        <button class="clear-q" type="button" aria-label={t('common.actions.clear')} onclick={() => (query = '')}>
          <Icon name="x" size={11} />
        </button>
      {/if}
    </div>
    <button
      class="btn small raised refresh-btn"
      type="button"
      disabled={anyRefreshing}
      data-tip={t('ai.picker.refresh')}
      aria-label={t('ai.picker.refresh')}
      onclick={() => void refreshAllConfigured()}
    >
      <Icon name="restore" size={12} />
      <span>{anyRefreshing ? t('ai.picker.refreshing') : t('ai.picker.refresh')}</span>
    </button>
  </div>

  <div class="picker-list" id="ai-model-listbox" role="listbox" aria-label={t('ai.picker.title')}>
    {#if pinnedRows.length > 0}
      <div class="section-head">{t('ai.picker.pinnedSection')}</div>
      {#each pinnedRows as p (p.provider + ':' + p.model)}
        {@const row = flatRows.find((f) => f.rowKey === `pinned:${p.provider}:${p.model}`)}
        {@const caps = lookupCapabilities(p.provider, p.model, Boolean(prefs.aiProviders.custom.acceptsReasoningEffort))}
        {@const ctxBadge = formatContextBadge(caps.contextWindow)}
        {@const idx = flatRows.findIndex((f) => f.rowKey === `pinned:${p.provider}:${p.model}`)}
        <div class="model-row" class:active={row?.isCurrent} class:focused={idx === activeIndex}>
          <button
            id={row?.rowKey}
            type="button"
            class="row-select"
            role="option"
            aria-selected={Boolean(row?.isCurrent)}
            onclick={() => chooseRow(p.provider, p.model, p.label)}
            onmouseenter={() => (activeIndex = idx)}
          >
            <span class="row-title">
              <span class="prov-tag">{shortProviderName(p.provider)}</span>
              <span class="model-name">{p.label || p.model}</span>
            </span>
            <span class="row-badges">
              {#if caps.supportsReasoning}
                <span class="cap-badge">{t('ai.picker.badgeReasoning')}</span>
              {/if}
              {#if caps.vision}
                <span class="cap-badge">{t('ai.picker.badgeVision')}</span>
              {/if}
              {#if ctxBadge}
                <span class="cap-badge">{ctxBadge}</span>
              {/if}
            </span>
          </button>
          <button
            type="button"
            class="star-btn pinned"
            aria-label={t('ai.picker.unpin')}
            onclick={() => aiState.togglePin(p.provider, p.model, p.label)}
          >
            <Icon name="star" size={12} filled={true} />
          </button>
        </div>
      {/each}
    {/if}

    {#if recentRows.length > 0}
      <div class="section-head">{t('ai.picker.recentSection')}</div>
      {#each recentRows as r (r.provider + ':' + r.model)}
        {@const rowKey = `recent:${r.provider}:${r.model}`}
        {@const idx = flatRows.findIndex((f) => f.rowKey === rowKey)}
        {@const caps = lookupCapabilities(r.provider, r.model, Boolean(prefs.aiProviders.custom.acceptsReasoningEffort))}
        {@const ctxBadge = formatContextBadge(caps.contextWindow)}
        {@const pinned = aiState.isPinned(r.provider, r.model)}
        <div class="model-row" class:active={isSelected(r.provider, r.model)} class:focused={idx === activeIndex}>
          <button
            id={rowKey}
            type="button"
            class="row-select"
            role="option"
            aria-selected={isSelected(r.provider, r.model)}
            onclick={() => chooseRow(r.provider, r.model, r.label)}
            onmouseenter={() => (activeIndex = idx)}
          >
            <span class="row-title">
              <span class="prov-tag">{shortProviderName(r.provider)}</span>
              <span class="model-name">{r.label || r.model}</span>
            </span>
            <span class="row-badges">
              {#if caps.supportsReasoning}
                <span class="cap-badge">{t('ai.picker.badgeReasoning')}</span>
              {/if}
              {#if caps.vision}
                <span class="cap-badge">{t('ai.picker.badgeVision')}</span>
              {/if}
              {#if ctxBadge}
                <span class="cap-badge">{ctxBadge}</span>
              {/if}
            </span>
          </button>
          <button
            type="button"
            class="star-btn"
            class:pinned
            aria-label={pinned ? t('ai.picker.unpin') : t('ai.picker.pin')}
            onclick={() => aiState.togglePin(r.provider, r.model, r.label)}
          >
            <Icon name="star" size={12} filled={pinned} />
          </button>
        </div>
      {/each}
    {/if}

    {#each ALL_PROVIDERS as pid (pid)}
      {#if providerVisible(pid)}
        {@const info = providerLists[pid]}
        {@const hasKey = keyConfigured(pid)}
        <div class="provider-section" class:unconfigured={!hasKey}>
          <div class="section-head with-actions">
            <span>{GROUP_TITLES[pid]}</span>
            {#if !hasKey}
              <div class="unconf-actions">
                <button
                  type="button"
                  class="link-action"
                  onclick={() => (pasteKeyOpenFor = pasteKeyOpenFor === pid ? null : pid)}
                >
                  {t('ai.picker.pasteKey')}
                </button>
                <button
                  type="button"
                  class="link-action accent"
                  onclick={() => {
                    onClose();
                    aiState.openSettings(pid);
                  }}
                >
                  {t('ai.picker.addKey')}
                </button>
              </div>
            {:else if info.usingFallback}
              <span class="subtle-note">{t('ai.picker.fallbackNote')}</span>
            {/if}
          </div>

          {#if pasteKeyOpenFor === pid}
            <div class="inline-key-row">
              <input
                type="password"
                class="field inline-key-input"
                autocomplete="off"
                spellcheck="false"
                placeholder={t('ai.settings.apiKeyPlaceholder')}
                bind:value={keyDraft}
                onkeydown={(e) => {
                  if (e.key === 'Enter') {
                    e.preventDefault();
                    void saveInlineKey(pid);
                  }
                }}
              />
              <button
                type="button"
                class="btn small primary"
                disabled={savingKey || !keyDraft.trim()}
                onclick={() => void saveInlineKey(pid)}
              >
                {t('ai.settings.saveKey')}
              </button>
            </div>
          {/if}

          {#if info.error}
            <div class="group-error">{t('ai.picker.fetchFailed', { error: info.error })}</div>
          {/if}

          {#if info.rows.length === 0}
            <div class="group-empty">
              {pid === 'custom' && !prefs.aiProviders.custom.baseUrl.trim()
                ? t('ai.picker.customEmptyHint')
                : t('ai.picker.noModelsMatch')}
            </div>
          {:else}
            {#each info.rows as m (m.id)}
              {@const rowKey = `prov:${pid}:${m.id}`}
              {@const idx = flatRows.findIndex((f) => f.rowKey === rowKey)}
              {@const caps = lookupCapabilities(pid, m.id, Boolean(prefs.aiProviders.custom.acceptsReasoningEffort))}
              {@const ctxBadge = formatContextBadge(caps.contextWindow)}
              {@const pinned = aiState.isPinned(pid, m.id)}
              {@const current = isSelected(pid, m.id)}
              {@const missingRemote = current && isMissingFromRemote(pid, m.id)}
              <div class="model-row" class:active={current} class:focused={idx === activeIndex}>
                <button
                  id={rowKey}
                  type="button"
                  class="row-select"
                  role="option"
                  aria-selected={current}
                  onclick={() => chooseRow(pid, m.id, m.label)}
                  onmouseenter={() => (activeIndex = idx)}
                >
                  <span class="row-title">
                    <span class="model-name">{m.label || m.id}</span>
                    {#if current}
                      <Icon name="check" size={12} />
                    {/if}
                    {#if missingRemote}
                      <span class="warn-badge" title={t('ai.picker.notListedHint')}>
                        {t('ai.picker.notListedBadge')}
                      </span>
                    {/if}
                  </span>
                  <span class="row-badges">
                    {#if caps.supportsReasoning}
                      <span class="cap-badge">{t('ai.picker.badgeReasoning')}</span>
                    {/if}
                    {#if caps.vision}
                      <span class="cap-badge">{t('ai.picker.badgeVision')}</span>
                    {/if}
                    {#if ctxBadge}
                      <span class="cap-badge">{ctxBadge}</span>
                    {/if}
                  </span>
                </button>
                <button
                  type="button"
                  class="star-btn"
                  class:pinned
                  aria-label={pinned ? t('ai.picker.unpin') : t('ai.picker.pin')}
                  onclick={() => aiState.togglePin(pid, m.id, m.label)}
                >
                  <Icon name="star" size={12} filled={pinned} />
                </button>
              </div>
            {/each}
          {/if}
        </div>
      {/if}
    {/each}
  </div>

  <div class="picker-custom">
    <div class="custom-label">{t('ai.picker.customIdLabel')}</div>
    <div class="custom-row">
      <select
        class="field custom-prov"
        aria-label={t('ai.chat.providerLabel')}
        bind:value={customProvider}
      >
        {#each ALL_PROVIDERS as pid (pid)}
          <option value={pid}>{shortProviderName(pid)}</option>
        {/each}
      </select>
      <input
        type="text"
        class="field custom-input"
        spellcheck="false"
        placeholder={t('ai.picker.customIdPlaceholder')}
        aria-label={t('ai.picker.customIdLabel')}
        bind:value={customModelDraft}
        onkeydown={(e) => {
          if (e.key === 'Enter') {
            e.preventDefault();
            submitCustomModel();
          }
        }}
      />
      <button
        type="button"
        class="btn small raised"
        disabled={!customModelDraft.trim()}
        onclick={submitCustomModel}
      >
        {t('ai.picker.useCustomId')}
      </button>
    </div>
  </div>

  <div class="picker-foot">
    {#if mode === 'chat' && model.trim() && onSetAsDefault}
      <button
        type="button"
        class="link-action"
        onclick={() => {
          onSetAsDefault();
        }}
      >
        {t('ai.picker.setAsDefault')}
      </button>
    {/if}
    <button
      type="button"
      class="link-action right"
      onclick={() => {
        onClose();
        aiState.openSettings(provider);
      }}
    >
      {t('ai.panel.openAiSettings')}
    </button>
  </div>
</div>

<style>
  .picker-pop {
    position: absolute;
    top: calc(100% + 4px);
    left: 0;
    right: 0;
    z-index: 65;
    max-height: min(440px, 72vh);
    display: flex;
    flex-direction: column;
    border-radius: var(--r-md);
    border: 1px solid var(--hairline);
    background: var(--bg-elevated);
    box-shadow: var(--shadow-pop);
    overflow: hidden;
  }
  .picker-search-row {
    flex: none;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 8px;
    border-bottom: 1px solid var(--hairline);
  }
  .search-box {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px 8px;
    border-radius: var(--r-sm);
    border: 1px solid var(--hairline);
    background: var(--bg);
    color: var(--text-3);
  }
  .search-input {
    flex: 1;
    min-width: 0;
    border: none;
    background: transparent;
    color: var(--text);
    font-size: var(--fs-footnote);
    outline: none;
  }
  .clear-q {
    color: var(--text-3);
    padding: 1px;
  }
  .refresh-btn {
    flex: none;
    gap: 4px;
  }
  .picker-list {
    flex: 1;
    min-height: 120px;
    overflow-y: auto;
    padding: 4px 6px;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .provider-section.unconfigured .section-head span {
    color: var(--text-3);
  }
  .provider-section.unconfigured .model-row .row-select {
    opacity: 0.6;
  }
  .section-head {
    padding: 6px 6px 2px;
    font-size: 11px;
    font-weight: var(--fw-600);
    color: var(--text-3);
    text-transform: uppercase;
    letter-spacing: 0.03em;
  }
  .section-head.with-actions {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
  }
  .unconf-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    text-transform: none;
    letter-spacing: 0;
  }
  .subtle-note {
    font-size: 10px;
    font-weight: var(--fw-400);
    text-transform: none;
    letter-spacing: 0;
    color: var(--text-3);
  }
  .link-action {
    font-size: var(--fs-caption);
    font-weight: var(--fw-500);
    color: var(--text-2);
    padding: 0;
  }
  .link-action:hover {
    color: var(--text);
    text-decoration: underline;
  }
  .link-action.accent {
    color: var(--accent);
  }
  .link-action.right {
    margin-left: auto;
  }
  .inline-key-row {
    display: flex;
    align-items: center;
    gap: 5px;
    padding: 4px 6px;
  }
  .inline-key-input {
    flex: 1;
    min-width: 0;
    height: 26px;
    padding: 2px 7px;
    font-size: var(--fs-caption);
  }
  .group-error {
    margin: 2px 6px 4px;
    padding: 4px 8px;
    border-radius: var(--r-sm);
    background: color-mix(in srgb, var(--c-red) 12%, transparent);
    color: var(--c-red);
    font-size: 11px;
    word-break: break-word;
  }
  .group-empty {
    padding: 4px 8px 6px;
    font-size: 11px;
    color: var(--text-3);
  }
  .model-row {
    display: flex;
    align-items: center;
    gap: 4px;
    border-radius: var(--r-sm);
  }
  .model-row.focused {
    background: var(--fill);
  }
  .model-row.active {
    background: color-mix(in srgb, var(--accent) 12%, transparent);
  }
  .row-select {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    padding: 5px 6px;
    text-align: left;
    color: var(--text);
  }
  .model-row.active .row-select {
    color: var(--accent);
  }
  .row-title {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 5px;
  }
  .prov-tag {
    flex: none;
    font-size: 10px;
    padding: 1px 5px;
    border-radius: 999px;
    background: var(--fill-2);
    color: var(--text-2);
  }
  .model-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--fs-footnote);
  }
  .row-badges {
    flex: none;
    display: flex;
    align-items: center;
    gap: 3px;
  }
  .cap-badge {
    font-size: 10px;
    padding: 1px 5px;
    border-radius: 999px;
    background: var(--fill);
    color: var(--text-3);
  }
  .warn-badge {
    flex: none;
    font-size: 10px;
    padding: 1px 5px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--c-orange) 18%, transparent);
    color: var(--c-orange);
  }
  .star-btn {
    flex: none;
    padding: 5px;
    color: var(--text-3);
    opacity: 0.6;
  }
  .star-btn:hover,
  .star-btn.pinned {
    opacity: 1;
    color: var(--c-orange);
  }
  .picker-custom {
    flex: none;
    padding: 7px 8px;
    border-top: 1px solid var(--hairline);
    background: var(--bg);
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .custom-label {
    font-size: 11px;
    color: var(--text-3);
  }
  .custom-row {
    display: flex;
    align-items: center;
    gap: 5px;
  }
  .custom-prov {
    flex: none;
    height: 26px;
    font-size: var(--fs-caption);
    padding: 0 6px;
  }
  .custom-input {
    flex: 1;
    min-width: 0;
    height: 26px;
    padding: 2px 7px;
    font-size: var(--fs-caption);
  }
  .picker-foot {
    flex: none;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 10px;
    border-top: 1px solid var(--hairline);
    background: var(--bg-sidebar);
  }
</style>
