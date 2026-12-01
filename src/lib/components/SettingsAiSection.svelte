<script lang="ts">
  import { onMount } from 'svelte';
  import Icon from './Icon.svelte';
  import ModelPicker from '../ai/ModelPicker.svelte';
  import EffortControl from '../ai/EffortControl.svelte';
  import { lookupCapabilities, shortProviderName } from '../ai/modelCapabilities';
  import { isProviderConfigured } from '../ai/providerSelect';
  import Segmented from '../ui/Segmented.svelte';
  import Switch from '../ui/Switch.svelte';
  import { api } from '../api';
  import { prefs } from '../prefs.svelte';
  import { store } from '../store.svelte';
  import { ui } from '../ui.svelte';
  import { shortcuts } from '../shortcuts.svelte';
  import { t } from '../i18n';
  import {
    DEFAULT_AI_SYSTEM_PROMPT,
    DEFAULT_INLINE_CONFIG,
    type AiMode,
    type AiPanelSide,
    type ApiProviderId,
    type EffortLevel,
    type InlineButtonStyle,
    type InsertDestination,
    type SecretStatusReport,
    type SelectorHealthReport,
    type WebDiag,
    type WebDiagEvent,
    type WebProviderId,
  } from '../ai/types';
  import { parseExtraDomainsText, validateExtraDomain } from '../ai/webProviders';
  import { AI_PANEL_MIN_WIDTH, aiState } from '../ai/ai.svelte';

  const API_PROVIDERS: ApiProviderId[] = ['anthropic', 'openai', 'gemini', 'custom'];
  const WEB_PROVIDERS: WebProviderId[] = ['chatgpt', 'claude', 'gemini'];

  const PROVIDER_NAMES: Record<ApiProviderId, string> = {
    anthropic: t('ai.settings.providerNames.anthropic'),
    openai: t('ai.settings.providerNames.openai'),
    gemini: t('ai.settings.providerNames.gemini'),
    custom: t('ai.settings.providerNames.custom'),
  };

  const WEB_NAMES: Record<WebProviderId, string> = {
    chatgpt: t('ai.modes.chatgpt'),
    claude: t('ai.modes.claude'),
    gemini: t('ai.modes.gemini'),
  };

  const modeOptions: { value: AiMode; label: string }[] = [
    { value: 'api', label: t('ai.modes.api') },
    { value: 'chatgpt', label: t('ai.modes.chatgpt') },
    { value: 'claude', label: t('ai.modes.claude') },
    { value: 'gemini', label: t('ai.modes.gemini') },
  ];

  const sideOptions: { value: AiPanelSide; label: string }[] = [
    { value: 'right', label: t('ai.settings.sideRight') },
    { value: 'left', label: t('ai.settings.sideLeft') },
  ];

  const destOptions: { value: InsertDestination; label: string }[] = [
    { value: 'cursor', label: t('ai.settings.destCursor') },
    { value: 'end', label: t('ai.settings.destEnd') },
    { value: 'replace', label: t('ai.settings.destReplace') },
  ];

  const editModeOptions: { value: 'review' | 'live'; label: string }[] = [
    { value: 'review', label: t('ai.edit.modeReview') },
    { value: 'live', label: t('ai.edit.modeLive') },
  ];

  const inlineStyleOptions: { value: InlineButtonStyle; label: string }[] = [
    { value: 'icon', label: t('ai.settings.inlineStyleIcon') },
    { value: 'icon-label', label: t('ai.settings.inlineStyleIconLabel') },
  ];

  const secretStatus = $derived(aiState.secretStatus);
  let keyDrafts = $state<Record<ApiProviderId, string>>({
    anthropic: '',
    openai: '',
    gemini: '',
    custom: '',
  });
  let savingKey = $state<ApiProviderId | null>(null);
  let testingProvider = $state<ApiProviderId | null>(null);
  let testResult = $state<Partial<Record<ApiProviderId, { ok: boolean; message: string }>>>({});
  let defaultPickerOpen = $state(false);
  let defaultTriggerEl: HTMLButtonElement | undefined = $state();

  const defaultCaps = $derived(
    lookupCapabilities(
      prefs.aiDefaultChatProvider,
      prefs.aiDefaultChatModel.trim() || prefs.aiProviders[prefs.aiDefaultChatProvider].model.trim(),
      Boolean(prefs.aiProviders.custom.acceptsReasoningEffort),
    ),
  );
  const defaultDisplayModel = $derived(
    prefs.aiDefaultChatModel.trim() ||
      prefs.aiProviders[prefs.aiDefaultChatProvider].model.trim() ||
      t('ai.picker.chooseModelShort'),
  );

  function selectDefaultModel(nextProvider: ApiProviderId, nextModel: string) {
    prefs.aiDefaultChatProvider = nextProvider;
    prefs.aiDefaultChatModel = nextModel;
    const nextCaps = lookupCapabilities(
      nextProvider,
      nextModel,
      Boolean(prefs.aiProviders.custom.acceptsReasoningEffort),
    );
    if (
      prefs.aiDefaultEffort !== 'auto' &&
      (!nextCaps.supportsReasoning || !nextCaps.effortLevels.includes(prefs.aiDefaultEffort))
    ) {
      prefs.aiDefaultEffort = 'auto';
    }
    defaultPickerOpen = false;
    defaultTriggerEl?.focus();
    aiState.notifyConfigChanged();
  }

  function clearModelCache() {
    aiState.clearModelCache();
    ui.toast(t('ai.settings.cacheClearedToast'));
  }

  let extraDomainsText = $state(prefs.aiWebExtraDomains.join('\n'));
  let extraDomainsErrors = $state<string[]>([]);
  let diagSnapshot = $state<WebDiag | null>(null);
  let diagEvents = $state<WebDiagEvent[]>([]);
  let loadingDiag = $state(false);
  let checkingHealth = $state<WebProviderId | null>(null);
  let healthReports = $state<
    Partial<Record<WebProviderId, { report?: SelectorHealthReport; error?: string }>>
  >({});

  $effect(() => {
    const inlineCfg = $state.snapshot(prefs.aiWebInlineConfig);
    void api.aiWebSetInlineConfig(inlineCfg).catch(() => {});
  });

  async function testConnection(id: ApiProviderId) {
    testingProvider = id;
    testResult = { ...testResult, [id]: undefined };
    const cfg = prefs.aiProviders[id];
    const probeModel =
      prefs.aiDefaultChatProvider === id && prefs.aiDefaultChatModel.trim()
        ? prefs.aiDefaultChatModel.trim()
        : cfg.model.trim();
    try {
      const res = await api.aiTestConnection({
        provider: id,
        model: probeModel,
        baseUrl: cfg.baseUrl.trim(),
        maxTokens: cfg.maxTokens,
        temperature: cfg.temperature,
        acceptsReasoningEffort: Boolean(cfg.acceptsReasoningEffort),
      });
      aiState.modelsByProvider[id] = res.models;
      prefs.aiModelCache = {
        ...prefs.aiModelCache,
        [id]: { fetchedAt: Date.now(), models: res.models },
      };
      const defCfg = prefs.aiProviders[prefs.aiDefaultChatProvider];
      if (!isProviderConfigured(prefs.aiDefaultChatProvider, defCfg, aiState.secretStatus) && res.models.length > 0) {
        prefs.aiDefaultChatProvider = id;
        prefs.aiDefaultChatModel = res.models[0].id;
      } else if (prefs.aiDefaultChatProvider === id && !prefs.aiDefaultChatModel.trim() && res.models.length > 0) {
        prefs.aiDefaultChatModel = res.models[0].id;
      }
      aiState.notifyConfigChanged();
      testResult = { ...testResult, [id]: { ok: res.ok, message: res.message } };
      ui.toast(res.message);
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      testResult = { ...testResult, [id]: { ok: false, message: msg } };
      ui.error(msg);
    } finally {
      testingProvider = null;
    }
  }

  async function deleteCurrentNoteHistory() {
    if (!store.currentId) return;
    try {
      await api.aiHistoryClear(store.currentId);
      aiState.refreshHistory();
      ui.toast(t('ai.settings.historyCleared'));
    } catch (e) {
      ui.error(e);
    }
  }

  async function deleteAllHistory() {
    const ok = await ui.confirm({
      title: t('ai.settings.historyAllDeletedTitle'),
      message: t('ai.settings.historyAllDeletedBody'),
      confirmLabel: t('ai.settings.deleteAllHistory'),
      danger: true,
    });
    if (!ok) return;
    try {
      await api.aiHistoryDeleteAll();
      aiState.refreshHistory();
      ui.toast(t('ai.settings.historyAllDeletedDone'));
    } catch (e) {
      ui.error(e);
    }
  }

  async function loadSecretStatus() {
    try {
      await aiState.refreshSecretStatus();
    } catch (e) {
      ui.error(e);
    }
  }

  onMount(() => {
    void loadSecretStatus();
    void loadDiagnostics();
  });

  $effect(() => {
    if (aiState.focusDiagnostics) {
      aiState.focusDiagnostics = false;
      void loadDiagnostics();
      queueMicrotask(() => {
        document.getElementById('ai-web-diagnostics')?.scrollIntoView({ behavior: 'smooth', block: 'start' });
      });
    }
  });

  async function loadDiagnostics() {
    loadingDiag = true;
    try {
      const [snap, events] = await Promise.all([api.aiWebDiag(), api.aiWebDiagEvents()]);
      diagSnapshot = snap;
      diagEvents = [...events].reverse();
    } catch {
      /* ignore in environments without web backend */
    } finally {
      loadingDiag = false;
    }
  }

  async function applyExtraDomains() {
    const parsed = parseExtraDomainsText(extraDomainsText);
    extraDomainsErrors = parsed.errors;
    if (parsed.errors.length > 0) return;
    prefs.aiWebExtraDomains = parsed.domains;
    extraDomainsText = parsed.domains.join('\n');
    try {
      await api.aiWebSetExtraDomains(parsed.domains);
      ui.toast(t('ai.settings.extraDomainsSaved'));
    } catch (e) {
      ui.error(e);
    }
  }

  async function allowDiagnosticDomain(host: string) {
    const res = validateExtraDomain(host);
    if (!res.ok) {
      ui.error(res.error);
      return;
    }
    if (!prefs.aiWebExtraDomains.includes(res.domain)) {
      const next = [...prefs.aiWebExtraDomains, res.domain];
      prefs.aiWebExtraDomains = next;
      extraDomainsText = next.join('\n');
      extraDomainsErrors = [];
      try {
        await api.aiWebSetExtraDomains(next);
      } catch (e) {
        ui.error(e);
        return;
      }
    }
    ui.toast(t('ai.settings.diagDomainAllowed', { host: res.domain }));
  }

  function isDomainAllowed(host: string | null): boolean {
    if (!host) return true;
    const norm = host.trim().toLowerCase();
    return prefs.aiWebExtraDomains.some((d) => norm === d || norm.endsWith(`.${d}`));
  }

  function formatDiagTime(ts: number): string {
    try {
      return new Date(ts).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' });
    } catch {
      return '';
    }
  }

  async function copyDiagReport() {
    const report = {
      generatedAt: new Date().toISOString(),
      snapshot: diagSnapshot,
      extraDomains: prefs.aiWebExtraDomains,
      events: diagEvents,
    };
    try {
      await navigator.clipboard.writeText(JSON.stringify(report, null, 2));
      ui.toast(t('ai.settings.diagCopied'));
    } catch (e) {
      ui.error(e);
    }
  }

  async function clearDiagnostics() {
    try {
      await api.aiWebDiagClear();
      diagEvents = [];
      ui.toast(t('ai.settings.diagCleared'));
    } catch (e) {
      ui.error(e);
    }
  }

  async function runHealthCheck(wid: WebProviderId) {
    checkingHealth = wid;
    try {
      const report = await api.aiWebPingSelectors(wid);
      healthReports = { ...healthReports, [wid]: { report } };
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      healthReports = {
        ...healthReports,
        [wid]: {
          error: msg.includes('Open ')
            ? t('ai.settings.inlineHealthOpenFirst', { provider: WEB_NAMES[wid] })
            : msg,
        },
      };
    } finally {
      checkingHealth = null;
    }
  }

  async function copyHealthReport() {
    try {
      const payload = {
        generatedAt: new Date().toISOString(),
        config: $state.snapshot(prefs.aiWebInlineConfig),
        reports: healthReports,
      };
      await navigator.clipboard.writeText(JSON.stringify(payload, null, 2));
      ui.toast(t('ai.settings.inlineHealthCopied'));
    } catch (e) {
      ui.error(e);
    }
  }

  async function resetInlineSelectors() {
    prefs.aiWebInlineConfig = {
      ...$state.snapshot(prefs.aiWebInlineConfig),
      enabled: DEFAULT_INLINE_CONFIG.enabled,
      providers: { ...DEFAULT_INLINE_CONFIG.providers },
      features: { ...DEFAULT_INLINE_CONFIG.features },
      style: DEFAULT_INLINE_CONFIG.style,
      adapters: null,
    };
    healthReports = {};
    try {
      await api.aiWebSetInlineConfig($state.snapshot(prefs.aiWebInlineConfig));
      ui.toast(t('ai.settings.inlineHealthResetDone'));
    } catch (e) {
      ui.error(e);
    }
  }

  async function saveKey(p: ApiProviderId) {
    const val = keyDrafts[p].trim();
    if (!val) return;
    savingKey = p;
    try {
      const updated = await api.aiSecretSet(p, val);
      keyDrafts[p] = '';
      aiState.setSecretProviderStatus(p, updated);
    } catch (e) {
      ui.error(e);
    } finally {
      savingKey = null;
    }
  }

  async function clearKey(p: ApiProviderId) {
    savingKey = p;
    try {
      const updated = await api.aiSecretClear(p);
      keyDrafts[p] = '';
      aiState.setSecretProviderStatus(p, updated);
    } catch (e) {
      ui.error(e);
    } finally {
      savingKey = null;
    }
  }

  async function clearWeb(p?: WebProviderId) {
    try {
      await api.aiWebClearData(p);
      ui.toast(t('ai.settings.clearedWebData'));
    } catch (e) {
      ui.error(e);
    }
  }

  function jumpToShortcuts() {
    document.getElementById('settings-keyboard')?.scrollIntoView({ behavior: 'smooth', block: 'start' });
  }
</script>

<h3 class="group-title" id="settings-ai">{t('ai.settings.title')}</h3>
<div class="group">
  <div class="group-row">
    <div class="row-label">
      {t('ai.settings.enable')}
      <small>{t('ai.settings.enableHint')}</small>
    </div>
    <Switch on={prefs.aiEnabled} label={t('ai.settings.enable')} onchange={() => (prefs.aiEnabled = !prefs.aiEnabled)} />
  </div>
  <div class="group-row">
    <div class="row-label">
      {t('ai.settings.defaultMode')}
      <small>{t('ai.settings.titleDesc')}</small>
    </div>
    <Segmented
      options={modeOptions}
      value={prefs.aiDefaultMode}
      onchange={(v) => {
        prefs.aiDefaultMode = v;
        prefs.aiMode = v;
      }}
      label={t('ai.settings.defaultMode')}
    />
  </div>
  <div class="group-row">
    <div class="row-label">{t('ai.settings.panelSide')}</div>
    <Segmented options={sideOptions} value={prefs.aiPanelSide} onchange={(v) => (prefs.aiPanelSide = v)} label={t('ai.settings.panelSide')} />
  </div>
  <div class="group-row">
    <div class="row-label">
      {t('ai.settings.defaultWidth')}
      <small>{t('ai.settings.defaultWidthHint')}</small>
    </div>
    <div class="field num-field">
      <input
        type="number"
        min={AI_PANEL_MIN_WIDTH}
        max={960}
        step="10"
        value={prefs.aiPanelWidth}
        aria-label={t('ai.settings.defaultWidth')}
        onchange={(e) => {
          const v = Number(e.currentTarget.value);
          prefs.aiPanelWidth = Number.isFinite(v) ? Math.min(960, Math.max(AI_PANEL_MIN_WIDTH, Math.round(v))) : 400;
        }}
      />
      <span class="unit">px</span>
    </div>
  </div>
  <div class="group-row">
    <div class="row-label">
      {t('ai.settings.autoOpen')}
      <small>{t('ai.settings.autoOpenHint')}</small>
    </div>
    <Switch on={prefs.aiAutoOpen} label={t('ai.settings.autoOpen')} onchange={() => (prefs.aiAutoOpen = !prefs.aiAutoOpen)} />
  </div>
  <div class="group-row compact">
    <div class="row-label">
      {t('ai.settings.shortcutRow')}
      <small>{shortcuts.label('aiPanel') || t('settings.keyboard.none')}</small>
    </div>
    <button class="btn small raised" onclick={jumpToShortcuts}>{t('ai.settings.shortcutCustomize')}</button>
  </div>
</div>

<h3 class="group-title">{t('ai.settings.defaultsTitle')}</h3>
<div class="group">
  <div class="group-row">
    <div class="row-label">
      {t('ai.settings.defaultModelRow')}
      <small>{t('ai.settings.defaultsHint')}</small>
    </div>
    <div class="default-picker-wrap">
      <button
        type="button"
        class="btn raised default-model-btn"
        bind:this={defaultTriggerEl}
        aria-expanded={defaultPickerOpen}
        aria-haspopup="listbox"
        onclick={() => (defaultPickerOpen = !defaultPickerOpen)}
      >
        <span class="default-model-text">{shortProviderName(prefs.aiDefaultChatProvider)} · {defaultDisplayModel}</span>
        <Icon name={defaultPickerOpen ? 'chevron-up' : 'chevron-down'} size={12} stroke={2} />
      </button>
      {#if defaultPickerOpen}
        <ModelPicker
          provider={prefs.aiDefaultChatProvider}
          model={prefs.aiDefaultChatModel}
          {secretStatus}
          mode="default"
          onSelect={selectDefaultModel}
          onClose={() => {
            defaultPickerOpen = false;
            defaultTriggerEl?.focus();
          }}
        />
      {/if}
    </div>
  </div>
  <div class="group-row">
    <div class="row-label">
      {t('ai.settings.defaultEffortRow')}
      <small>{prefs.aiDefaultShowReasoning ? t('ai.effort.showSummary') : t('ai.effort.tooltip')}</small>
    </div>
    <EffortControl
      effort={prefs.aiDefaultEffort}
      showReasoning={prefs.aiDefaultShowReasoning}
      caps={defaultCaps}
      onChangeEffort={(lvl: EffortLevel) => (prefs.aiDefaultEffort = lvl)}
      onChangeShowReasoning={(val: boolean) => (prefs.aiDefaultShowReasoning = val)}
    />
  </div>
  <div class="group-row compact">
    <div class="row-label">{t('ai.picker.refresh')}</div>
    <button type="button" class="btn small raised" onclick={clearModelCache}>{t('ai.settings.clearCacheBtn')}</button>
  </div>
</div>

<h3 class="group-title">{t('ai.settings.apiProviders')}</h3>
<div class="group">
  {#each API_PROVIDERS as id (id)}
    {@const cfg = prefs.aiProviders[id]}
    {@const keyInfo = secretStatus?.providers[id]}
    <div id="ai-provider-{id}" class="group-row stack provider-block" class:deep-linked={ui.settingsAiProvider === id}>
      <div class="provider-top">
        <div class="row-label">
          {PROVIDER_NAMES[id]}
          <small>
            {#if keyInfo?.configured}
              {t('ai.settings.apiKeyConfigured', { last4: keyInfo.last4 ?? '••••' })}
            {:else}
              {t('ai.settings.apiKeyNotSet')}
            {/if}
          </small>
        </div>
        <div class="provider-head-actions">
          <button
            class="btn small raised"
            disabled={testingProvider === id}
            onclick={() => void testConnection(id)}
          >
            {testingProvider === id ? t('ai.settings.testingConnection') : t('ai.settings.testConnection')}
          </button>
          <Switch
            on={cfg.enabled}
            label={`${PROVIDER_NAMES[id]} ${t('ai.settings.enabled')}`}
            onchange={() => {
              cfg.enabled = !cfg.enabled;
              aiState.notifyConfigChanged();
            }}
          />
        </div>
      </div>

      {#if testResult[id]}
        {@const tr = testResult[id]}
        <p class="test-status" class:err={!tr?.ok}>{tr?.message}</p>
      {/if}

      <div class="provider-grid">
        <label class="sub-field">
          <span>{t('ai.settings.apiKey')}</span>
          <div class="key-row">
            <input
              class="field"
              type="password"
              autocomplete="off"
              spellcheck="false"
              placeholder={t('ai.settings.apiKeyPlaceholder')}
              bind:value={keyDrafts[id]}
            />
            <button
              class="btn small raised"
              disabled={savingKey === id || !keyDrafts[id].trim()}
              onclick={() => void saveKey(id)}
            >
              {t('ai.settings.saveKey')}
            </button>
            {#if keyInfo?.configured}
              <button class="btn small raised" disabled={savingKey === id} onclick={() => void clearKey(id)}>
                {t('ai.settings.clearKey')}
              </button>
            {/if}
          </div>
        </label>

        <label class="sub-field">
          <span>{t('ai.settings.baseUrl')}</span>
          <input
            class="field"
            type="url"
            spellcheck="false"
            placeholder={t('ai.settings.baseUrlPlaceholder')}
            bind:value={cfg.baseUrl}
            oninput={() => aiState.notifyConfigChanged()}
          />
        </label>

        <div class="num-pair">
          <label class="sub-field">
            <span>{t('ai.settings.maxTokens')}</span>
            <input
              class="field"
              type="number"
              min="128"
              max="128000"
              step="128"
              value={cfg.maxTokens}
              onchange={(e) => {
                const v = Number(e.currentTarget.value);
                cfg.maxTokens = Number.isFinite(v) && v >= 128 ? Math.round(v) : 2048;
              }}
            />
          </label>
          <label class="sub-field">
            <span>{t('ai.settings.temperature')}</span>
            <input
              class="field"
              type="number"
              min="0"
              max="2"
              step="0.1"
              placeholder={t('ai.settings.temperatureHint')}
              value={cfg.temperature ?? ''}
              onchange={(e) => {
                const raw = e.currentTarget.value.trim();
                if (!raw) {
                  cfg.temperature = null;
                  return;
                }
                const v = Number(raw);
                cfg.temperature = Number.isFinite(v) ? Math.min(2, Math.max(0, v)) : null;
              }}
            />
          </label>
        </div>

        {#if id === 'custom'}
          <div class="custom-toggle-row">
            <div class="row-label">
              {t('ai.settings.customAcceptsEffort')}
              <small>{t('ai.settings.customAcceptsEffortHint')}</small>
            </div>
            <Switch
              on={Boolean(cfg.acceptsReasoningEffort)}
              label={t('ai.settings.customAcceptsEffort')}
              onchange={() => (cfg.acceptsReasoningEffort = !cfg.acceptsReasoningEffort)}
            />
          </div>
        {/if}
      </div>
    </div>
  {/each}

  <div class="group-row stack">
    <div class="provider-top">
      <div class="row-label">
        {t('ai.settings.systemPrompt')}
        <small>{t('ai.settings.systemPromptHint')}</small>
      </div>
      <button class="btn small raised" onclick={() => (prefs.aiSystemPrompt = DEFAULT_AI_SYSTEM_PROMPT)}>
        <Icon name="restore" size={13} />
        {t('ai.settings.resetPrompt')}
      </button>
    </div>
    <textarea class="field prompt-area" rows="3" bind:value={prefs.aiSystemPrompt}></textarea>
  </div>
</div>

{#if secretStatus}
  <p class="group-note" class:warn-note={secretStatus.defaultBackend === 'file'}>
    {#if secretStatus.defaultBackend === 'keyring'}
      {t('ai.settings.storageKeyring')}
    {:else if secretStatus.defaultBackend === 'dpapi'}
      {t('ai.settings.storageDpapi')}
    {:else}
      {t('ai.settings.storageFileWarning')}
    {/if}
  </p>
{/if}

<h3 class="group-title">{t('ai.settings.contextTitle')}</h3>
<div class="group">
  <div class="group-row">
    <div class="row-label">
      {t('ai.settings.includeCourse')}
      <small>{t('ai.settings.includeCourseHint')}</small>
    </div>
    <Switch on={prefs.aiIncludeCourse} label={t('ai.settings.includeCourse')} onchange={() => (prefs.aiIncludeCourse = !prefs.aiIncludeCourse)} />
  </div>
  <div class="group-row">
    <div class="row-label">
      {t('ai.settings.includeNote')}
      <small>{t('ai.settings.includeNoteHint')}</small>
    </div>
    <Switch on={prefs.aiIncludeNote} label={t('ai.settings.includeNote')} onchange={() => (prefs.aiIncludeNote = !prefs.aiIncludeNote)} />
  </div>
  <div class="group-row">
    <div class="row-label">
      {t('ai.settings.includeSelection')}
      <small>{t('ai.settings.includeSelectionHint')}</small>
    </div>
    <Switch
      on={prefs.aiIncludeSelection}
      label={t('ai.settings.includeSelection')}
      onchange={() => (prefs.aiIncludeSelection = !prefs.aiIncludeSelection)}
    />
  </div>
  <div class="group-row">
    <div class="row-label">{t('ai.settings.maxContextChars')}</div>
    <div class="field num-field">
      <input
        type="number"
        min="500"
        max="100000"
        step="500"
        value={prefs.aiMaxContextChars}
        aria-label={t('ai.settings.maxContextChars')}
        onchange={(e) => {
          const v = Number(e.currentTarget.value);
          prefs.aiMaxContextChars = Number.isFinite(v) ? Math.min(100000, Math.max(500, Math.round(v))) : 12000;
        }}
      />
    </div>
  </div>
</div>

<h3 class="group-title">{t('ai.settings.insertTitle')}</h3>
<div class="group">
  <div class="group-row">
    <div class="row-label">{t('ai.settings.defaultDest')}</div>
    <Segmented options={destOptions} value={prefs.aiInsertDest} onchange={(v) => (prefs.aiInsertDest = v)} label={t('ai.settings.defaultDest')} />
  </div>
  <div class="group-row">
    <div class="row-label">
      {t('ai.settings.skipPreview')}
      <small>{t('ai.settings.skipPreviewHint')}</small>
    </div>
    <Switch on={prefs.aiSkipPreview} label={t('ai.settings.skipPreview')} onchange={() => (prefs.aiSkipPreview = !prefs.aiSkipPreview)} />
  </div>
  <div class="group-row">
    <div class="row-label">
      {t('ai.settings.convertImages')}
      <small>{t('ai.settings.convertImagesHint')}</small>
    </div>
    <span class="locked-pill">
      <Icon name="lock" size={12} />
      {t('ai.settings.locked')}
    </span>
  </div>
</div>

<h3 class="group-title">{t('ai.settings.editTitle')}</h3>
<div class="group">
  <div class="group-row">
    <div class="row-label">
      {t('ai.settings.editDefaultMode')}
      <small>{t('ai.settings.editDefaultModeHint')}</small>
    </div>
    <Segmented
      options={editModeOptions}
      value={prefs.aiEditDefaultMode}
      onchange={(v) => (prefs.aiEditDefaultMode = v)}
      label={t('ai.settings.editDefaultMode')}
    />
  </div>
  <div class="group-row">
    <div class="row-label">
      {t('ai.settings.editShowPreview')}
      <small>{t('ai.settings.editShowPreviewHint')}</small>
    </div>
    <Switch
      on={prefs.aiEditShowInlinePreview}
      label={t('ai.settings.editShowPreview')}
      onchange={() => (prefs.aiEditShowInlinePreview = !prefs.aiEditShowInlinePreview)}
    />
  </div>
  <div class="group-row">
    <div class="row-label">
      {t('ai.settings.editAllowWebFill')}
      <small>{t('ai.settings.editAllowWebFillHint')}</small>
    </div>
    <Switch
      on={prefs.aiEditAllowWebFillComposer}
      label={t('ai.settings.editAllowWebFill')}
      onchange={() => (prefs.aiEditAllowWebFillComposer = !prefs.aiEditAllowWebFillComposer)}
    />
  </div>
</div>

<h3 class="group-title">{t('ai.settings.webTitle')}</h3>
<div class="group">
  {#each WEB_PROVIDERS as wid (wid)}
    {@const wcfg = prefs.aiWebProviders[wid]}
    <div class="group-row stack">
      <div class="provider-top">
        <div class="row-label">{WEB_NAMES[wid]}</div>
        <div class="provider-head-actions">
          <button class="btn small raised" onclick={() => void clearWeb(wid)}>{t('ai.settings.clearData')}</button>
          <Switch on={wcfg.enabled} label={`${WEB_NAMES[wid]} ${t('ai.settings.enabled')}`} onchange={() => (wcfg.enabled = !wcfg.enabled)} />
        </div>
      </div>
      <label class="sub-field">
        <span>{t('ai.settings.webUrl')}</span>
        <input class="field" type="url" spellcheck="false" bind:value={wcfg.url} />
      </label>
    </div>
  {/each}
  <div class="group-row">
    <div class="row-label">
      {t('ai.settings.keepSessions')}
      <small>{t('ai.settings.keepSessionsHint')}</small>
    </div>
    <Switch on={prefs.aiKeepWebSessions} label={t('ai.settings.keepSessions')} onchange={() => (prefs.aiKeepWebSessions = !prefs.aiKeepWebSessions)} />
  </div>
  <div class="group-row compact">
    <div class="row-label">{t('ai.settings.clearAllWebData')}</div>
    <button class="btn small destructive raised" onclick={() => void clearWeb()}>{t('ai.settings.clearAllWebData')}</button>
  </div>
  <div class="group-row stack">
    <div class="provider-top">
      <div class="row-label">
        {t('ai.settings.extraDomainsTitle')}
        <small>{t('ai.settings.extraDomainsHint')}</small>
      </div>
      <button class="btn small raised" type="button" onclick={() => void applyExtraDomains()}>
        {t('ai.settings.saveExtraDomains')}
      </button>
    </div>
    <textarea
      class="field domains-area"
      rows="3"
      spellcheck="false"
      placeholder={t('ai.settings.extraDomainsPlaceholder')}
      aria-label={t('ai.settings.extraDomainsTitle')}
      bind:value={extraDomainsText}
      oninput={() => {
        extraDomainsErrors = parseExtraDomainsText(extraDomainsText).errors;
      }}
    ></textarea>
    {#if extraDomainsErrors.length > 0}
      <p class="test-status err">{extraDomainsErrors[0]}</p>
    {/if}
  </div>

  <div class="group-row stack">
    <div class="provider-top">
      <div class="row-label">
        {t('ai.settings.inlineEnable')}
        <small>{t('ai.settings.inlineEnableHint')}</small>
      </div>
      <Switch
        on={prefs.aiWebInlineConfig.enabled}
        label={t('ai.settings.inlineEnable')}
        onchange={() => (prefs.aiWebInlineConfig.enabled = !prefs.aiWebInlineConfig.enabled)}
      />
    </div>
    <p class="inline-privacy">{t('ai.settings.inlinePrivacyNote')}</p>

    {#if prefs.aiWebInlineConfig.enabled}
      <div class="inline-subgrid">
        <div class="inline-subhead">{t('ai.settings.inlineProvidersLabel')}</div>
        <div class="inline-toggle-row">
          {#each WEB_PROVIDERS as wid (wid)}
            <label class="inline-check">
              <input
                type="checkbox"
                checked={prefs.aiWebInlineConfig.providers[wid]}
                onchange={() => (prefs.aiWebInlineConfig.providers[wid] = !prefs.aiWebInlineConfig.providers[wid])}
              />
              <span>{WEB_NAMES[wid]}</span>
            </label>
          {/each}
        </div>
      </div>

      <div class="inline-subgrid">
        <div class="inline-subhead">{t('ai.settings.inlineFeaturesLabel')}</div>
        <div class="inline-feature-list">
          <div class="inline-feature-row">
            <span>{t('ai.settings.inlineFeatureMessage')}</span>
            <Switch
              on={prefs.aiWebInlineConfig.features.message}
              label={t('ai.settings.inlineFeatureMessage')}
              onchange={() => (prefs.aiWebInlineConfig.features.message = !prefs.aiWebInlineConfig.features.message)}
            />
          </div>
          <div class="inline-feature-row">
            <span>{t('ai.settings.inlineFeatureCode')}</span>
            <Switch
              on={prefs.aiWebInlineConfig.features.code}
              label={t('ai.settings.inlineFeatureCode')}
              onchange={() => (prefs.aiWebInlineConfig.features.code = !prefs.aiWebInlineConfig.features.code)}
            />
          </div>
          <div class="inline-feature-row">
            <span>{t('ai.settings.inlineFeatureImage')}</span>
            <Switch
              on={prefs.aiWebInlineConfig.features.image}
              label={t('ai.settings.inlineFeatureImage')}
              onchange={() => (prefs.aiWebInlineConfig.features.image = !prefs.aiWebInlineConfig.features.image)}
            />
          </div>
          <div class="inline-feature-row">
            <span>{t('ai.settings.inlineFeatureSelection')}</span>
            <Switch
              on={prefs.aiWebInlineConfig.features.selection}
              label={t('ai.settings.inlineFeatureSelection')}
              onchange={() => (prefs.aiWebInlineConfig.features.selection = !prefs.aiWebInlineConfig.features.selection)}
            />
          </div>
        </div>
      </div>

      <div class="provider-top">
        <div class="row-label">{t('ai.settings.inlineStyleLabel')}</div>
        <Segmented
          options={inlineStyleOptions}
          value={prefs.aiWebInlineConfig.style}
          onchange={(v) => (prefs.aiWebInlineConfig.style = v)}
          label={t('ai.settings.inlineStyleLabel')}
        />
      </div>
    {/if}

    <div class="inline-health-box">
      <div class="provider-top">
        <div class="row-label">
          {t('ai.settings.inlineHealthTitle')}
          <small>{t('ai.settings.inlineHealthHint')}</small>
        </div>
        <div class="provider-head-actions">
          <button class="btn small raised" type="button" onclick={() => void copyHealthReport()}>
            {t('ai.settings.inlineHealthCopy')}
          </button>
          <button class="btn small raised" type="button" onclick={() => void resetInlineSelectors()}>
            {t('ai.settings.inlineHealthReset')}
          </button>
        </div>
      </div>
      <div class="inline-toggle-row">
        {#each WEB_PROVIDERS as wid (wid)}
          <button
            class="btn small raised"
            type="button"
            disabled={checkingHealth === wid}
            onclick={() => void runHealthCheck(wid)}
          >
            {checkingHealth === wid
              ? t('ai.settings.inlineHealthChecking')
              : t('ai.settings.inlineHealthCheck', { provider: WEB_NAMES[wid] })}
          </button>
        {/each}
      </div>
      {#each WEB_PROVIDERS as wid (wid)}
        {@const hr = healthReports[wid]}
        {#if hr?.error}
          <p class="test-status err">{hr.error}</p>
        {:else if hr?.report}
          <p class="test-status" class:err={!hr.report.ok}>
            {hr.report.ok
              ? t('ai.settings.inlineHealthOk', {
                  provider: WEB_NAMES[wid],
                  finished: hr.report.counts.finishedMessages,
                  code: hr.report.counts.codeBlocks,
                  images: hr.report.counts.images,
                })
              : t('ai.settings.inlineHealthWarn', { provider: WEB_NAMES[wid] })}
          </p>
        {/if}
      {/each}
    </div>
  </div>

  <div class="group-row stack" id="ai-web-diagnostics">
    <div class="provider-top">
      <div class="row-label">
        {t('ai.settings.webDiagnosticsTitle')}
        <small>{t('ai.settings.webDiagnosticsHint')}</small>
      </div>
      <div class="provider-head-actions">
        <button class="btn small raised" type="button" disabled={loadingDiag} onclick={() => void loadDiagnostics()}>
          {t('ai.settings.diagRefresh')}
        </button>
        <button class="btn small raised" type="button" onclick={() => void copyDiagReport()}>
          {t('ai.settings.diagCopyReport')}
        </button>
        <button class="btn small raised" type="button" onclick={() => void clearDiagnostics()}>
          {t('ai.settings.diagClear')}
        </button>
      </div>
    </div>

    {#if diagEvents.length === 0}
      <p class="diag-empty">{t('ai.settings.diagEmpty')}</p>
    {:else}
      <div class="diag-list" role="log" aria-label={t('ai.settings.webDiagnosticsTitle')}>
        {#each diagEvents as ev (ev.id)}
          <div class="diag-item">
            <div class="diag-meta">
              <span class="diag-kind">{ev.kind}</span>
              <span class="diag-pill">{ev.provider}</span>
              <span class="diag-pill">{ev.frameType}</span>
              {#if ev.redirect}
                <span class="diag-pill">redirect</span>
              {/if}
              {#if ev.userInitiated}
                <span class="diag-pill">click</span>
              {/if}
              <span class="diag-time">{formatDiagTime(ev.timestampMs)}</span>
            </div>
            <div class="diag-url">{ev.url}</div>
            {#if ev.detail}
              <div class="diag-detail">{ev.detail}</div>
            {/if}
            {#if ev.host && (ev.kind === 'blocked_nav' || ev.kind === 'popup_blocked' || ev.kind === 'opened_external') && !isDomainAllowed(ev.host) && validateExtraDomain(ev.host).ok}
              <div class="diag-actions">
                <button
                  class="link-btn"
                  type="button"
                  onclick={() => void allowDiagnosticDomain(ev.host!)}
                >
                  {t('ai.settings.diagAllowDomain')} ({ev.host})
                </button>
              </div>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  </div>
</div>

<h3 class="group-title">{t('ai.settings.historyTitle')}</h3>
<div class="group">
  <div class="group-row compact">
    <div class="row-label">{t('ai.settings.deleteNoteHistory')}</div>
    <button
      class="btn small raised"
      disabled={!store.currentId}
      onclick={() => void deleteCurrentNoteHistory()}
    >
      {t('ai.settings.deleteNoteHistory')}
    </button>
  </div>
  <div class="group-row compact">
    <div class="row-label">{t('ai.settings.deleteAllHistory')}</div>
    <button class="btn small destructive raised" onclick={() => void deleteAllHistory()}>
      {t('ai.settings.deleteAllHistory')}
    </button>
  </div>
</div>

<style>
  .provider-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }
  .provider-head-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: none;
  }
  .provider-grid {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .sub-field {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: var(--fs-footnote);
    color: var(--text-2);
    min-width: 0;
  }
  .key-row {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .key-row .field {
    flex: 1;
  }
  .num-pair {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
  }
  .num-field {
    width: 112px;
    justify-content: space-between;
  }
  .unit {
    font-size: var(--fs-footnote);
    color: var(--text-3);
  }
  .prompt-area {
    width: 100%;
    padding: 8px 10px;
    resize: vertical;
    min-height: 76px;
    font-family: var(--font-ui);
    line-height: 1.45;
  }
  .locked-pill {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 4px 10px;
    border-radius: 999px;
    background: var(--fill-2);
    font-size: var(--fs-footnote);
    font-weight: var(--fw-550);
    color: var(--text-2);
  }
  .warn-note {
    color: var(--c-orange);
  }
  .test-status {
    margin: 2px 0 0;
    font-size: var(--fs-caption);
    color: var(--c-green);
  }
  .test-status.err {
    color: var(--c-red);
  }
  .default-picker-wrap {
    position: relative;
    flex: none;
  }
  .default-model-btn {
    max-width: 280px;
    gap: 6px;
  }
  .default-model-text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  :global(.default-picker-wrap .picker-pop) {
    width: min(380px, 82vw);
    left: auto;
    right: 0;
  }
  .custom-toggle-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding-top: 4px;
  }
  .provider-block.deep-linked {
    outline: 2px solid color-mix(in srgb, var(--accent) 55%, transparent);
    outline-offset: -2px;
    border-radius: var(--r-sm);
    animation: deepLinkFlash 2s var(--ease-out);
  }
  @keyframes deepLinkFlash {
    0% {
      background: color-mix(in srgb, var(--accent) 14%, transparent);
    }
    100% {
      background: transparent;
    }
  }
  .domains-area {
    width: 100%;
    padding: 8px 10px;
    resize: vertical;
    min-height: 68px;
    font-family: var(--font-mono);
    font-size: var(--fs-footnote);
    line-height: 1.45;
  }
  .diag-empty {
    margin: 2px 0 0;
    font-size: var(--fs-footnote);
    color: var(--text-3);
  }
  .diag-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: 240px;
    overflow-y: auto;
    padding-right: 2px;
  }
  .diag-item {
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding: 8px 10px;
    border-radius: var(--r-sm);
    border: 1px solid var(--hairline);
    background: var(--bg-elevated);
  }
  .diag-meta {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 5px;
    font-size: 11px;
  }
  .diag-kind {
    font-weight: var(--fw-550);
    color: var(--text);
  }
  .diag-pill {
    padding: 1px 6px;
    border-radius: 999px;
    background: var(--fill-2);
    color: var(--text-2);
  }
  .diag-time {
    margin-left: auto;
    color: var(--text-3);
    font-variant-numeric: tabular-nums;
  }
  .diag-url {
    font-family: var(--font-mono);
    font-size: 11px;
    color: var(--text-2);
    word-break: break-all;
  }
  .diag-detail {
    font-size: var(--fs-caption);
    color: var(--text-3);
  }
  .diag-actions {
    margin-top: 2px;
  }
  .inline-privacy {
    margin: 0;
    font-size: var(--fs-caption);
    color: var(--text-3);
  }
  .inline-subgrid {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .inline-subhead {
    font-size: var(--fs-caption);
    font-weight: var(--fw-550);
    color: var(--text-2);
  }
  .inline-toggle-row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px 14px;
    align-items: center;
  }
  .inline-check {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: var(--fs-footnote);
    color: var(--text);
    cursor: pointer;
  }
  .inline-feature-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 8px 10px;
    border-radius: var(--r-sm);
    border: 1px solid var(--hairline);
    background: var(--bg-elevated);
  }
  .inline-feature-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    font-size: var(--fs-footnote);
    color: var(--text);
  }
  .inline-health-box {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding-top: 6px;
    border-top: 1px solid var(--hairline);
  }
</style>
