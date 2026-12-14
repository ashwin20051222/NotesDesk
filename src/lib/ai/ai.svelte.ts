import { prefs } from '../prefs.svelte';
import { planner } from '../planner.svelte';
import { store } from '../store.svelte';
import { ui } from '../ui.svelte';
import type {
  AiMode,
  AiModelOption,
  ApiProviderId,
  BrowserTabId,
  BrowserTabRecord,
  CachedProviderModels,
  SecretKeyStatus,
  SecretStatusReport,
  WebPipState,
  WebTabKey,
} from './types';
import {
  MAX_BROWSER_TABS,
  createBrowserTabId,
  formatBrowserTabTitle,
  isBrowserTabId,
} from './browserTabs';
import { fallbackModelsForProvider, filterChatModels, normalizeModelId } from './modelCapabilities';
import { api } from '../api';
import { t } from '../i18n';

export const AI_PANEL_MIN_WIDTH = 320;
export const AI_PANEL_DEFAULT_WIDTH = 400;
export const AI_MIN_EDITOR_WIDTH = 420;
export const MODEL_CACHE_TTL_MS = 24 * 60 * 60 * 1000;

class AiPanelState {
  draggingDivider = $state(false);
  popoverOpen = $state(false);
  focusDiagnostics = $state(false);
  newChatSeq = $state(0);
  historyRefreshSeq = $state(0);
  openModelPickerSeq = $state(0);
  cycleEffortSeq = $state(0);
  autoOpenedPageId = $state<string | null>(null);
  manualClosedForAuto = $state(false);
  loadedWebProviders = $state<Set<WebTabKey>>(new Set());
  pipState = $state<WebPipState>({
    active: false,
    provider: null,
    url: null,
    title: null,
    alwaysOnTop: true,
  });
  modelsByProvider = $state<Partial<Record<ApiProviderId, AiModelOption[]>>>({});
  loadingModels = $state<Partial<Record<ApiProviderId, boolean>>>({});
  unsupportedEffortKeys = $state<Set<string>>(new Set());
  secretStatus = $state<SecretStatusReport | null>(null);
  configRev = $state(0);

  notifyConfigChanged() {
    this.configRev += 1;
  }

  async refreshSecretStatus(): Promise<SecretStatusReport | null> {
    try {
      const fresh = await api.aiSecretStatus();
      this.secretStatus = fresh;
      this.configRev += 1;
      return fresh;
    } catch {
      return this.secretStatus;
    }
  }

  setSecretProviderStatus(provider: ApiProviderId, updated: SecretKeyStatus) {
    if (this.secretStatus) {
      this.secretStatus = {
        ...this.secretStatus,
        providers: {
          ...this.secretStatus.providers,
          [provider]: updated,
        },
      };
      this.configRev += 1;
    } else {
      void this.refreshSecretStatus();
    }
  }

  /** Whether the current main view is a note or database row (non-database page). */
  get isNoteContext(): boolean {
    return store.view === 'page' && !!store.current && store.current.kind !== 'database';
  }

  /** Whether the AI panel should currently be rendered in the shell. */
  get isShowing(): boolean {
    if (!prefs.aiEnabled || !this.isNoteContext) return false;
    return prefs.aiPanelOpen;
  }

  /** True when a modal, picker, menu, welcome screen, or panel divider drag must occlude a child webview. */
  get overlayActive(): boolean {
    return (
      !prefs.welcomed ||
      ui.anyModalOpen ||
      ui.menu !== null ||
      ui.iconPicker !== null ||
      ui.filePicker !== null ||
      ui.tagPicker !== null ||
      this.popoverOpen ||
      this.draggingDivider
    );
  }

  open(mode?: AiMode) {
    if (!prefs.aiEnabled) return;
    if (!this.isNoteContext) {
      ui.toast(t('shell.aiNoteOnly'));
      return;
    }
    if (mode) prefs.aiMode = mode;
    this.manualClosedForAuto = false;
    prefs.aiPanelOpen = true;
  }

  close() {
    this.manualClosedForAuto = true;
    prefs.aiPanelOpen = false;
    this.popoverOpen = false;
    if (!prefs.aiKeepWebSessions) {
      const next = new Set<WebTabKey>();
      if (this.pipState.active && this.pipState.provider) {
        next.add(this.pipState.provider);
      }
      this.loadedWebProviders = next;
      void api.aiWebClose().catch(() => {});
    } else {
      void api.aiWebHide().catch(() => {});
    }
  }

  toggle() {
    if (!prefs.aiEnabled) return;
    if (!this.isNoteContext) {
      ui.toast(t('shell.aiNoteOnly'));
      return;
    }
    if (prefs.aiPanelOpen) this.close();
    else this.open();
  }

  setMode(mode: AiMode) {
    prefs.aiMode = mode;
    if (mode === 'api') {
      if (!prefs.aiKeepWebSessions) {
        const next = new Set<WebTabKey>();
        if (this.pipState.active && this.pipState.provider) {
          next.add(this.pipState.provider);
        }
        this.loadedWebProviders = next;
        void api.aiWebClose().catch(() => {});
      } else {
        void api.aiWebHide().catch(() => {});
      }
    }
  }

  setPipState(next: WebPipState) {
    this.pipState = next;
  }

  openBrowserTab(initialUrl = '', initialTitle = ''): BrowserTabId | null {
    if (prefs.aiBrowserTabs.length >= MAX_BROWSER_TABS) {
      ui.toast(t('ai.browser.maxTabsNotice', { max: MAX_BROWSER_TABS }));
      const last = prefs.aiBrowserTabs[prefs.aiBrowserTabs.length - 1];
      if (last) prefs.aiMode = last.id;
      return last?.id ?? null;
    }
    const id = createBrowserTabId(prefs.aiBrowserTabs.map((tab) => tab.id));
    const title = initialTitle.trim() || (initialUrl ? formatBrowserTabTitle(initialUrl) : '');
    const record: BrowserTabRecord = {
      id,
      title,
      url: initialUrl,
      createdAt: Date.now(),
    };
    prefs.aiBrowserTabs = [...prefs.aiBrowserTabs, record];
    prefs.aiMode = id;
    return id;
  }

  updateBrowserTab(id: BrowserTabId, patch: Partial<Pick<BrowserTabRecord, 'title' | 'url'>>) {
    let changed = false;
    const next = prefs.aiBrowserTabs.map((tab) => {
      if (tab.id !== id) return tab;
      const nextUrl = patch.url !== undefined ? patch.url : tab.url;
      const nextTitle = patch.title !== undefined ? patch.title : tab.title;
      if (nextUrl === tab.url && nextTitle === tab.title) return tab;
      changed = true;
      return { ...tab, url: nextUrl, title: nextTitle };
    });
    if (changed) prefs.aiBrowserTabs = next;
  }

  closeBrowserTab(id: BrowserTabId) {
    const idx = prefs.aiBrowserTabs.findIndex((tab) => tab.id === id);
    if (idx < 0) return;
    const remaining = prefs.aiBrowserTabs.filter((tab) => tab.id !== id);
    prefs.aiBrowserTabs = remaining;

    const nextLoaded = new Set(this.loadedWebProviders);
    nextLoaded.delete(id);
    this.loadedWebProviders = nextLoaded;

    if (this.pipState.active && this.pipState.provider === id) {
      this.pipState = {
        active: false,
        provider: null,
        url: null,
        title: null,
        alwaysOnTop: this.pipState.alwaysOnTop,
      };
    }

    void api.aiWebClose(id).catch(() => {});

    if (prefs.aiMode === id) {
      const neighbor = remaining[Math.min(idx, remaining.length - 1)];
      prefs.aiMode = neighbor ? neighbor.id : 'api';
    }
  }

  isBrowserMode(mode: AiMode): mode is BrowserTabId {
    return isBrowserTabId(mode);
  }

  newChat() {
    this.newChatSeq += 1;
  }

  refreshHistory() {
    this.historyRefreshSeq += 1;
  }

  openModelPicker() {
    if (!prefs.aiEnabled) return;
    if (!this.isNoteContext) {
      ui.toast(t('shell.aiNoteOnly'));
      return;
    }
    prefs.aiMode = 'api';
    if (!prefs.aiPanelOpen) {
      this.manualClosedForAuto = false;
      prefs.aiPanelOpen = true;
    }
    this.openModelPickerSeq += 1;
  }

  cycleEffort() {
    if (!prefs.aiEnabled || !prefs.aiPanelOpen || prefs.aiMode !== 'api' || !this.isNoteContext) return;
    this.cycleEffortSeq += 1;
  }

  openSettings(provider?: ApiProviderId) {
    ui.settingsSection = 'ai';
    ui.settingsAiProvider = provider ?? null;
    ui.settingsOpen = true;
  }

  modelKey(provider: ApiProviderId, model: string): string {
    return `${provider}:${normalizeModelId(provider, model)}`;
  }

  isEffortUnsupported(provider: ApiProviderId, model: string): boolean {
    return this.unsupportedEffortKeys.has(this.modelKey(provider, model));
  }

  markEffortUnsupported(provider: ApiProviderId, model: string) {
    const k = this.modelKey(provider, model);
    if (this.unsupportedEffortKeys.has(k)) return;
    const next = new Set(this.unsupportedEffortKeys);
    next.add(k);
    this.unsupportedEffortKeys = next;
  }

  isPinned(provider: ApiProviderId, model: string): boolean {
    const target = normalizeModelId(provider, model);
    return prefs.aiPinnedModels.some((p) => p.provider === provider && normalizeModelId(provider, p.model) === target);
  }

  togglePin(provider: ApiProviderId, model: string, label?: string) {
    const clean = model.trim();
    if (!clean) return;
    const norm = normalizeModelId(provider, clean);
    if (this.isPinned(provider, clean)) {
      prefs.aiPinnedModels = prefs.aiPinnedModels.filter(
        (p) => !(p.provider === provider && normalizeModelId(provider, p.model) === norm),
      );
    } else {
      prefs.aiPinnedModels = [{ provider, model: clean, ...(label ? { label } : {}) }, ...prefs.aiPinnedModels];
    }
  }

  recordRecent(provider: ApiProviderId, model: string, label?: string) {
    const clean = model.trim();
    if (!clean) return;
    const norm = normalizeModelId(provider, clean);
    const filtered = prefs.aiRecentModels.filter(
      (r) => !(r.provider === provider && normalizeModelId(provider, r.model) === norm),
    );
    prefs.aiRecentModels = [{ provider, model: clean, ...(label ? { label } : {}) }, ...filtered].slice(0, 5);
  }

  cachedEntry(provider: ApiProviderId): CachedProviderModels | undefined {
    return prefs.aiModelCache[provider];
  }

  isCacheStale(provider: ApiProviderId): boolean {
    const entry = prefs.aiModelCache[provider];
    if (!entry) return true;
    return Date.now() - entry.fetchedAt > MODEL_CACHE_TTL_MS;
  }

  modelsForPicker(provider: ApiProviderId): { models: AiModelOption[]; usingFallback: boolean; error: string | null } {
    const entry = prefs.aiModelCache[provider];
    const runtimeModels = this.modelsByProvider[provider];
    const source = entry?.models?.length
      ? entry.models
      : runtimeModels?.length
        ? runtimeModels
        : null;
    if (source) {
      return {
        models: filterChatModels(provider, source),
        usingFallback: false,
        error: entry?.error ?? null,
      };
    }
    return {
      models: filterChatModels(provider, fallbackModelsForProvider(provider)),
      usingFallback: true,
      error: entry?.error ?? null,
    };
  }

  async refreshProviderModels(provider: ApiProviderId, quiet = false): Promise<AiModelOption[]> {
    this.loadingModels = { ...this.loadingModels, [provider]: true };
    const cfg = prefs.aiProviders[provider];
    try {
      const models = await api.aiListModels({
        provider,
        model: cfg.model.trim(),
        baseUrl: cfg.baseUrl.trim(),
        maxTokens: cfg.maxTokens,
        temperature: cfg.temperature,
        acceptsReasoningEffort: Boolean(cfg.acceptsReasoningEffort),
      });
      this.modelsByProvider = { ...this.modelsByProvider, [provider]: models };
      prefs.aiModelCache = {
        ...prefs.aiModelCache,
        [provider]: { models, fetchedAt: Date.now(), error: null },
      };
      return models;
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      const prev = prefs.aiModelCache[provider];
      prefs.aiModelCache = {
        ...prefs.aiModelCache,
        [provider]: {
          models: prev?.models ?? [],
          fetchedAt: prev?.fetchedAt ?? Date.now(),
          error: msg,
        },
      };
      if (!quiet) ui.error(msg);
      return prev?.models ?? [];
    } finally {
      this.loadingModels = { ...this.loadingModels, [provider]: false };
    }
  }

  clearModelCache() {
    prefs.aiModelCache = {};
    this.modelsByProvider = {};
    this.unsupportedEffortKeys = new Set();
  }

  openDiagnostics() {
    this.focusDiagnostics = true;
    ui.settingsSection = 'ai';
    ui.settingsOpen = true;
  }
  /** Course name belonging to `pageId` (if the page itself or an ancestor is linked to a course). */
  courseForPage(pageId: string | null | undefined): string | null {
    if (!pageId) return null;
    const ids = new Set<string>([pageId, ...store.ancestors(pageId).map((a) => a.id)]);
    const match = planner.courses.find((c) => c.pageId && ids.has(c.pageId));
    return match ? match.name : null;
  }

  /** Called when active note changes while auto-open is enabled. */
  syncForPage(pageId: string | null) {
    if (!prefs.aiEnabled || !prefs.aiAutoOpen || !pageId || !this.isNoteContext) return;
    if (this.autoOpenedPageId === pageId) return;
    this.autoOpenedPageId = pageId;
    this.manualClosedForAuto = false;
    if (!prefs.aiPanelOpen) {
      prefs.aiMode = prefs.aiDefaultMode;
      prefs.aiPanelOpen = true;
    }
  }
}

export const aiState = new AiPanelState();
