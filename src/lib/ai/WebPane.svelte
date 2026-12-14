<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import type { JSONContent } from '@tiptap/core';
  import { listen } from '@tauri-apps/api/event';
  import { openUrl } from '@tauri-apps/plugin-opener';
  import Icon from '../components/Icon.svelte';
  import { api } from '../api';
  import { activeEditor } from '../editor/active.svelte';
  import { clearAiEditPreview, setAiEditPreview } from '../editor/ai-edit-preview';
  import { t } from '../i18n';
  import { isDesktop } from '../platform';
  import { prefs } from '../prefs.svelte';
  import { ui } from '../ui.svelte';
  import { aiState } from './ai.svelte';
  import {
    QUICK_LAUNCH_SITES,
    formatBrowserTabTitle,
    isBrowserTabId,
    normalizeBrowserInput,
    parseYouTubeVideoId,
  } from './browserTabs';
  import EditCard from './EditCard.svelte';
  import {
    applyPlan,
    buildWebCopyNotePrompt,
    parseEdit,
    planEdit,
    planToPreviewMarkers,
    restoreDocSnapshot,
    snapshotNote,
    type EditPlan,
  } from './noteEdit';
  import { formatWebExtractError } from './webErrors';
  import {
    buildClipboardImageRequest,
    buildWebInsertRequest,
    extractLastReplyScript,
    extractSelectionScript,
    htmlToMarkdownWithMath,
    parseWebEvalResult,
    readClipboardSnapshot,
  } from './webProviders';
  import type {
    InlineImagePayload,
    InlineInsertEvent,
    InsertImageCandidate,
    PendingInsertRequest,
    WebApplyEditEvent,
    WebBounds,
    WebExtractResponse,
    WebInlineErrorEvent,
    WebNavEvent,
    WebOpenedExternalEvent,
    WebProviderId,
    WebReplyStatus,
    WebStateEvent,
    WebTabKey,
  } from './types';

  let {
    tabKey,
    kind = 'provider',
    title = '',
    url,
    onNavigateUrl,
    onTitleChange,
    onRequestInsert,
  }: {
    tabKey: WebTabKey;
    kind?: 'provider' | 'browser';
    title?: string;
    url: string;
    onNavigateUrl?: (nextUrl: string) => void;
    onTitleChange?: (nextTitle: string) => void;
    onRequestInsert: (req: PendingInsertRequest) => void;
  } = $props();

  const PROVIDER_LABELS: Record<WebProviderId, string> = {
    chatgpt: t('ai.modes.chatgpt'),
    claude: t('ai.modes.claude'),
    gemini: t('ai.modes.gemini'),
  };

  const allowMockWeb =
    import.meta.env.DEV && typeof location !== 'undefined' && new URLSearchParams(location.search).has('mockWeb');

  const MOCK_PREVIEW_PNG =
    'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAACAAAAAgCAIAAAD8GO2jAAAAQklEQVR42u3NQQ0AAAgEIHXXP7Mln8BVAQ2Sye7kKBAgQIAAAQIECBAgQIAAAQIECBAgQIAAAQIECBAgQIDAfwEXhQB9x66r3AAAAABJRU5ErkJggg==';

  type ViewStatus = 'loading' | 'ready' | 'failed' | 'blank';

  interface TabNavState {
    url: string;
    title: string;
    canGoBack: boolean;
    canGoForward: boolean;
  }

  let slotEl: HTMLDivElement | undefined = $state();
  let busy = $state(false);
  let readyTab = $state<WebTabKey | null>(null);
  let viewStatus = $state<ViewStatus>('loading');
  let errorText = $state<string | null>(null);
  let recreatedHint = $state(false);
  let replyStatusByTab = $state<Record<string, WebReplyStatus>>({});
  let navStateByTab = $state<Record<string, TabNavState>>({});
  let addressInput = $state('');
  let addressFocused = $state(false);
  let addressError = $state<string | null>(null);
  let activeWebEdit = $state<{
    plan: EditPlan;
    applied: boolean;
    appliedCount: number;
    undoDocJson: JSONContent | null;
  } | null>(null);

  let rafId = 0;
  let settleTimer: ReturnType<typeof setTimeout> | undefined;
  let watchdogTimer: ReturnType<typeof setTimeout> | undefined;
  let openSeq = 0;
  let prevTab: WebTabKey | null = null;
  let lastSyncedTabKey: WebTabKey | null = null;
  let openedUrlFor = new Map<WebTabKey, string>();

  const currentNav = $derived(navStateByTab[tabKey] ?? null);
  const effectiveUrl = $derived((currentNav?.url || url).trim());
  const effectiveTitle = $derived((currentNav?.title || title).trim());
  const canGoBack = $derived(currentNav?.canGoBack ?? false);
  const canGoForward = $derived(currentNav?.canGoForward ?? false);
  const isBlankStart = $derived(kind === 'browser' && effectiveUrl.length === 0);
  const isThisTabPip = $derived(aiState.pipState.active && aiState.pipState.provider === tabKey);
  const ytVideoId = $derived(kind === 'browser' && effectiveUrl ? parseYouTubeVideoId(effectiveUrl) : null);

  const slotVisible = $derived(
    viewStatus === 'ready' && readyTab === tabKey && !isBlankStart && !isThisTabPip && !aiState.overlayActive,
  );
  const currentReplyStatus = $derived(replyStatusByTab[tabKey] ?? null);
  const webTargetEntry = $derived.by(() => {
    void activeEditor.revision;
    return activeEditor.target();
  });

  function labelForKey(key: WebTabKey): string {
    if (!isBrowserTabId(key)) {
      return PROVIDER_LABELS[key];
    }
    const nav = navStateByTab[key];
    return formatBrowserTabTitle(nav?.url || (key === tabKey ? url : ''), nav?.title || (key === tabKey ? title : ''));
  }

  $effect(() => {
    const hasModal = activeWebEdit !== null;
    untrack(() => {
      aiState.popoverOpen = hasModal;
    });
  });

  function openWebEditReview(rawPayload: string) {
    const entry = webTargetEntry;
    if (!entry || entry.editor.isDestroyed) {
      ui.toast(t('ai.edit.noEditorWarn'));
      return;
    }
    const parsed = parseEdit(rawPayload);
    if (parsed.ops.length === 0) {
      ui.toast(parsed.parseErrors[0] || t('ai.edit.noEditFound'));
      return;
    }
    const snapshot = snapshotNote(entry.editor, entry.pageId, activeEditor.targetTitle(entry.pageId));
    const plan = planEdit(snapshot, parsed.ops, parsed.summary, parsed.parseErrors);
    activeWebEdit = {
      plan,
      applied: false,
      appliedCount: 0,
      undoDocJson: null,
    };
    if (prefs.aiEditShowInlinePreview) {
      setAiEditPreview(entry.editor, planToPreviewMarkers(plan));
    }
  }

  async function copyNoteForAi() {
    const entry = webTargetEntry;
    if (!entry || entry.editor.isDestroyed) {
      ui.toast(t('ai.edit.noEditorWarn'));
      return;
    }
    const snapshot = snapshotNote(entry.editor, entry.pageId, activeEditor.targetTitle(entry.pageId));
    const promptText = buildWebCopyNotePrompt(snapshot);
    try {
      await navigator.clipboard.writeText(promptText);
      ui.toast(t('ai.edit.copiedNoteToast'));
    } catch {
      ui.toast(t('ai.edit.copiedNoteToast'));
    }
  }

  async function fillChatBox() {
    const entry = webTargetEntry;
    if (!entry || entry.editor.isDestroyed) {
      ui.toast(t('ai.edit.noEditorWarn'));
      return;
    }
    const snapshot = snapshotNote(entry.editor, entry.pageId, activeEditor.targetTitle(entry.pageId));
    const promptText = buildWebCopyNotePrompt(snapshot);
    try {
      const res = await api.aiWebFillComposer(tabKey, promptText);
      if (res.ok) {
        ui.toast(t('ai.edit.filledChatBoxToast'));
      } else {
        showExtractError(res.errorCode);
      }
    } catch (e) {
      showExtractError(null, e instanceof Error ? e.message : String(e));
    }
  }

  async function pasteEditFromClipboard() {
    if (busy) return;
    busy = true;
    try {
      const snap = await readClipboardSnapshot(false);
      const raw = snap.text ?? '';
      if (!raw.trim()) {
        ui.toast(t('ai.edit.noEditFound'));
        return;
      }
      openWebEditReview(raw);
    } catch (e) {
      ui.error(e);
    } finally {
      busy = false;
    }
  }

  function toggleWebEditOp(opIdx: number) {
    if (!activeWebEdit || activeWebEdit.applied) return;
    const ops = activeWebEdit.plan.ops.map((o) =>
      o.index === opIdx && o.valid ? { ...o, selected: !o.selected } : o,
    );
    const plan = { ...activeWebEdit.plan, ops };
    activeWebEdit = { ...activeWebEdit, plan };
    const ed = webTargetEntry?.editor;
    if (prefs.aiEditShowInlinePreview && ed && !ed.isDestroyed) {
      setAiEditPreview(ed, planToPreviewMarkers(plan));
    }
  }

  function applyWebEdit() {
    const ed = webTargetEntry?.editor;
    if (!activeWebEdit || !ed || ed.isDestroyed || !ed.isEditable) {
      ui.toast(t('ai.edit.readOnlyWarn'));
      return;
    }
    try {
      const res = applyPlan(ed, activeWebEdit.plan);
      clearAiEditPreview(ed);
      activeWebEdit = {
        ...activeWebEdit,
        applied: true,
        appliedCount: res.appliedCount,
        undoDocJson: res.undoDocJson,
      };
      ui.toast(t('ai.edit.appliedToast', { count: res.appliedCount }));
    } catch (e) {
      ui.error(e);
    }
  }

  function undoWebEdit() {
    const ed = webTargetEntry?.editor;
    if (!activeWebEdit?.undoDocJson || !ed || ed.isDestroyed || !ed.isEditable) return;
    if (restoreDocSnapshot(ed, activeWebEdit.undoDocJson)) {
      activeWebEdit = { ...activeWebEdit, applied: false, appliedCount: 0, undoDocJson: null };
      ui.toast(t('ai.edit.undoneToast'));
    }
  }

  function dismissWebEdit() {
    activeWebEdit = null;
    const ed = webTargetEntry?.editor;
    if (ed && !ed.isDestroyed) clearAiEditPreview(ed);
  }

  function toInsertImageCandidates(rawImages: InlineImagePayload[] | undefined): InsertImageCandidate[] {
    const images: InsertImageCandidate[] = [];
    for (let i = 0; i < (rawImages?.length ?? 0); i++) {
      const im = rawImages![i];
      if (im.dataUrl && im.dataUrl.startsWith('data:image/')) {
        images.push({
          key: `inline:${i}:${im.alt || i}`,
          kind: 'data',
          src: im.dataUrl,
          alt: im.alt || '',
        });
      } else if (im.src && /^https:\/\//i.test(im.src)) {
        images.push({
          key: `url:${im.src}`,
          kind: 'remote',
          src: im.src,
          alt: im.alt || '',
        });
      }
    }
    return images;
  }

  function showExtractError(errorCode: string | null | undefined, fallbackDetail?: string | null) {
    const formatted = formatWebExtractError(errorCode, fallbackDetail);
    ui.toast(
      formatted.message,
      formatted.showDiagnostics
        ? {
            label: t('ai.web.showDiagnostics'),
            run: () => aiState.openDiagnostics(),
          }
        : undefined,
    );
  }

  function buildInlineInsertRequest(ev: InlineInsertEvent): PendingInsertRequest | null {
    const label = labelForKey(ev.provider);
    const images = toInsertImageCandidates(ev.images);

    if (ev.kind === 'add_image') {
      if (!images.length) return null;
      return {
        mode: 'image',
        markdown: '',
        sourceLabel: label,
        sourceProvider: ev.provider,
        inlineButtonId: ev.buttonId ?? undefined,
        images,
      };
    }

    const md = (ev.markdown ?? '').trim();
    if (!md && !images.length) return null;
    return {
      mode: 'markdown',
      markdown: md,
      sourceLabel: label,
      sourceProvider: ev.provider,
      inlineButtonId: ev.buttonId ?? undefined,
      images,
    };
  }

  function clearWatchdog() {
    if (watchdogTimer !== undefined) {
      clearTimeout(watchdogTimer);
      watchdogTimer = undefined;
    }
  }

  function armWatchdog(p: WebTabKey, seq: number) {
    clearWatchdog();
    watchdogTimer = setTimeout(() => {
      void runBlankWatchdog(p, seq);
    }, 10_000);
  }

  async function runBlankWatchdog(p: WebTabKey, seq: number) {
    if (seq !== openSeq || tabKey !== p || viewStatus === 'failed') return;
    const label = labelForKey(p);
    if (viewStatus === 'loading') {
      viewStatus = 'blank';
      errorText = t('ai.web.blankTimeoutDesc', { provider: label });
      return;
    }
    if (viewStatus !== 'ready') return;

    if (!isDesktop()) {
      if (new URLSearchParams(location.search).has('mockWebBlank')) {
        viewStatus = 'blank';
        errorText = t('ai.web.blankTimeoutDesc', { provider: label });
      }
      return;
    }

    try {
      const raw = await api.aiWebEvalSelection(
        `(() => {
          const b = document.body;
          if (!b) return 'empty';
          const txt = (b.innerText || '').trim();
          if (txt.length > 0) return 'ok';
          const uiEl = b.querySelector('input,button,iframe,form,svg,img,textarea,canvas,a,video');
          return uiEl ? 'ok' : 'empty';
        })()`,
      );
      if (seq !== openSeq || tabKey !== p || viewStatus !== 'ready') return;
      const verdict = raw.replace(/^"|"$/g, '').trim();
      if (verdict === 'empty') {
        viewStatus = 'blank';
        errorText = t('ai.web.blankTimeoutDesc', { provider: label });
      }
    } catch {
      /* Ignore eval errors if view is mid-navigation or closed. */
    }
  }

  function applyStateEvent(ev: WebStateEvent) {
    if (ev.provider !== tabKey) return;
    if (ev.status === 'loading') {
      viewStatus = 'loading';
      recreatedHint = ev.recreated;
      if (ev.recreated) errorText = ev.error;
      else errorText = null;
    } else if (ev.status === 'ready') {
      clearWatchdog();
      readyTab = tabKey;
      viewStatus = 'ready';
      errorText = null;
      recreatedHint = false;
      clearTimeout(settleTimer);
      settleTimer = setTimeout(() => scheduleBoundsSync(), 180);
    } else if (ev.status === 'failed' || ev.status === 'crashed') {
      clearWatchdog();
      viewStatus = 'failed';
      errorText = ev.error ?? t('ai.web.loadFailedDefault');
      recreatedHint = false;
    }
  }

  function applyNavEvent(ev: WebNavEvent) {
    if (ev.url) {
      openedUrlFor.set(ev.provider, ev.url);
    }
    navStateByTab = {
      ...navStateByTab,
      [ev.provider]: {
        url: ev.url,
        title: ev.title,
        canGoBack: ev.canGoBack,
        canGoForward: ev.canGoForward,
      },
    };
    if (ev.provider !== tabKey) return;
    if (!addressFocused && ev.url) {
      addressInput = ev.url;
    }
    if (kind === 'browser') {
      if (ev.url && ev.url !== url) {
        onNavigateUrl?.(ev.url);
      }
      const formattedTitle = formatBrowserTabTitle(ev.url || url, ev.title);
      if (formattedTitle && formattedTitle !== title) {
        onTitleChange?.(formattedTitle);
      }
    }
  }

  function measureBounds(): WebBounds | null {
    if (!slotEl) return null;
    const rect = slotEl.getBoundingClientRect();
    if (rect.width < 80 || rect.height < 80) return null;
    const scale = isDesktop() ? prefs.zoom || 1 : 1;
    return {
      x: Math.round(rect.left * scale),
      y: Math.round(rect.top * scale),
      width: Math.round(rect.width * scale),
      height: Math.round(rect.height * scale),
    };
  }

  function scheduleBoundsSync() {
    if (rafId) cancelAnimationFrame(rafId);
    rafId = requestAnimationFrame(() => {
      rafId = 0;
      if (!slotVisible) return;
      const bounds = measureBounds();
      if (bounds) void api.aiWebSetBounds(bounds).catch(() => {});
    });
  }

  async function syncTabOpen(p: WebTabKey, targetUrl: string, forceReload = false) {
    const seq = ++openSeq;
    const prev = prevTab;
    prevTab = p;

    const isBrowser = isBrowserTabId(p);
    const prevIsPip = Boolean(prev && aiState.pipState.active && aiState.pipState.provider === prev);

    if (prev && prev !== p && !prefs.aiKeepWebSessions && !prevIsPip) {
      openedUrlFor.delete(prev);
      const nextSet = new Set(aiState.loadedWebProviders);
      nextSet.delete(prev);
      aiState.loadedWebProviders = nextSet;
      await api.aiWebClose(prev).catch(() => {});
    }

    if (isBrowser && !targetUrl.trim()) {
      clearWatchdog();
      viewStatus = 'ready';
      readyTab = null;
      errorText = null;
      recreatedHint = false;
      void api.aiWebHide().catch(() => {});
      return;
    }

    const thisIsPip = aiState.pipState.active && aiState.pipState.provider === p;
    if (thisIsPip && !forceReload) {
      clearWatchdog();
      openedUrlFor.set(p, targetUrl);
      readyTab = p;
      viewStatus = 'ready';
      errorText = null;
      recreatedHint = false;
      void api.aiWebHide().catch(() => {});
      return;
    }

    if (!isBrowser && (forceReload || (openedUrlFor.has(p) && openedUrlFor.get(p) !== targetUrl))) {
      openedUrlFor.delete(p);
      await api.aiWebClose(p).catch(() => {});
    } else if (isBrowser && forceReload) {
      openedUrlFor.delete(p);
      await api.aiWebClose(p).catch(() => {});
    } else if (isBrowser && !forceReload && prev === p && openedUrlFor.has(p)) {
      clearWatchdog();
      readyTab = p;
      viewStatus = 'ready';
      errorText = null;
      recreatedHint = false;
      clearTimeout(settleTimer);
      settleTimer = setTimeout(() => scheduleBoundsSync(), 180);
      return;
    }

    viewStatus = 'loading';
    errorText = null;
    recreatedHint = false;

    // Allow Svelte layout to paint slotEl before reading getBoundingClientRect()
    await new Promise((r) => requestAnimationFrame(r));
    if (seq !== openSeq) return;
    const bounds = measureBounds();
    if (!bounds) return;

    armWatchdog(p, seq);

    try {
      const domains = $state.snapshot(prefs.aiWebExtraDomains);
      if (forceReload) {
        await api.aiWebRetry(p, targetUrl, bounds, false, domains);
      } else {
        await api.aiWebOpen(p, targetUrl, bounds, false, domains);
      }
      if (seq !== openSeq) return;
      void api.aiWebSetInlineConfig($state.snapshot(prefs.aiWebInlineConfig)).catch(() => {});
      openedUrlFor.set(p, targetUrl);
      const nextSet = new Set(aiState.loadedWebProviders);
      nextSet.add(p);
      aiState.loadedWebProviders = nextSet;
      readyTab = p;
      clearTimeout(settleTimer);
      settleTimer = setTimeout(() => scheduleBoundsSync(), 240);

      if (!isDesktop()) {
        const params = new URLSearchParams(location.search);
        const mockState = params.get('mockWebState');
        if (mockState === 'failed') {
          applyStateEvent({
            provider: p,
            status: 'failed',
            url: targetUrl,
            error: 'Mock connection refused',
            recreated: false,
          });
        } else if (mockState === 'ready' || (isBrowser && !params.has('mockWebBlank'))) {
          applyStateEvent({ provider: p, status: 'ready', url: targetUrl, error: null, recreated: false });
        }
      }
    } catch (e) {
      if (seq === openSeq) {
        clearWatchdog();
        viewStatus = 'failed';
        errorText = e instanceof Error ? e.message : String(e);
      }
    }
  }

  async function navigateToInput(rawInput: string) {
    const res = normalizeBrowserInput(rawInput);
    if (!res.ok) {
      if (res.error === 'blocked_scheme') {
        addressError = t('ai.browser.blockedScheme');
        ui.toast(t('ai.browser.blockedScheme'));
      }
      return;
    }

    addressError = null;
    addressInput = res.url;
    const computedTitle = formatBrowserTabTitle(res.url);
    navStateByTab = {
      ...navStateByTab,
      [tabKey]: {
        url: res.url,
        title: computedTitle,
        canGoBack: openedUrlFor.has(tabKey),
        canGoForward: false,
      },
    };
    onNavigateUrl?.(res.url);
    onTitleChange?.(computedTitle);

    if (openedUrlFor.has(tabKey)) {
      try {
        if (!isThisTabPip) {
          viewStatus = 'loading';
          armWatchdog(tabKey, ++openSeq);
        }
        await api.aiWebNavigate(tabKey, res.url);
        openedUrlFor.set(tabKey, res.url);
        if (!isDesktop() && allowMockWeb) {
          const params = new URLSearchParams(location.search);
          if (!params.has('mockWebBlank') && params.get('mockWebState') !== 'failed') {
            applyStateEvent({ provider: tabKey, status: 'ready', url: res.url, error: null, recreated: false });
          }
        }
      } catch (e) {
        clearWatchdog();
        viewStatus = 'failed';
        errorText = e instanceof Error ? e.message : String(e);
      }
    } else {
      await syncTabOpen(tabKey, res.url);
    }
  }

  function handleAddressSubmit(e: SubmitEvent) {
    e.preventDefault();
    void navigateToInput(addressInput);
  }

  function handleAddressPaste(e: ClipboardEvent) {
    const pasted = e.clipboardData?.getData('text') ?? '';
    if (!pasted.trim()) return;
    const res = normalizeBrowserInput(pasted);
    if (!res.ok) {
      if (res.error === 'blocked_scheme') {
        e.preventDefault();
        addressError = t('ai.browser.blockedScheme');
        ui.toast(t('ai.browser.blockedScheme'));
      }
      return;
    }
    if (res.kind === 'url') {
      e.preventDefault();
      void navigateToInput(pasted);
    }
  }

  async function goBack() {
    if (!canGoBack) return;
    await api.aiWebGoBack(tabKey).catch(() => false);
  }

  async function goForward() {
    if (!canGoForward) return;
    await api.aiWebGoForward(tabKey).catch(() => false);
  }

  async function togglePip() {
    if (kind === 'browser' && isBlankStart && !isThisTabPip) return;
    const nextEnabled = !isThisTabPip;
    try {
      const st = await api.aiWebSetPip(tabKey, nextEnabled);
      aiState.setPipState(st);
      if (!nextEnabled) {
        setTimeout(() => scheduleBoundsSync(), 60);
      }
    } catch (e) {
      ui.error(e);
    }
  }

  onMount(() => {
    const ro = new ResizeObserver(() => scheduleBoundsSync());
    if (slotEl) ro.observe(slotEl);
    const onWinResize = () => scheduleBoundsSync();
    window.addEventListener('resize', onWinResize);

    const onMockState = (e: Event) => {
      const detail = (e as CustomEvent<WebStateEvent>).detail;
      if (detail) applyStateEvent(detail);
    };
    const onMockNav = (e: Event) => {
      const detail = (e as CustomEvent<WebNavEvent>).detail;
      if (detail) applyNavEvent(detail);
    };
    const onMockInline = (e: Event) => {
      const detail = (e as CustomEvent<InlineInsertEvent>).detail;
      if (!detail || detail.provider !== tabKey) return;
      const req = buildInlineInsertRequest(detail);
      if (req) onRequestInsert(req);
    };
    window.addEventListener('td:mock-web-state', onMockState);
    window.addEventListener('td:mock-web-nav', onMockNav);
    window.addEventListener('td:mock-web-inline-insert', onMockInline);

    let unlistenState: (() => void) | undefined;
    let unlistenNav: (() => void) | undefined;
    let unlistenExternal: (() => void) | undefined;
    let unlistenCleared: (() => void) | undefined;
    let unlistenInlineInsert: (() => void) | undefined;
    let unlistenInlineError: (() => void) | undefined;
    let unlistenReplyStatus: (() => void) | undefined;
    let unlistenApplyEdit: (() => void) | undefined;
    let disposed = false;

    const onMockReplyStatus = (e: Event) => {
      const detail = (e as CustomEvent<WebReplyStatus>).detail;
      if (!detail || !detail.provider) return;
      replyStatusByTab = { ...replyStatusByTab, [detail.provider]: detail };
    };
    const onMockApplyEdit = (e: Event) => {
      const detail = (e as CustomEvent<WebApplyEditEvent>).detail;
      if (!detail || detail.provider !== tabKey) return;
      openWebEditReview(detail.raw);
    };
    window.addEventListener('td:mock-web-reply-status', onMockReplyStatus);
    window.addEventListener('td:mock-web-apply-edit', onMockApplyEdit);

    if (isDesktop()) {
      void (async () => {
        const u1 = await listen<WebStateEvent>('td-ai-web-state', (ev) => applyStateEvent(ev.payload)).catch(
          () => undefined,
        );
        const uNav = await listen<WebNavEvent>('td-ai-web-nav', (ev) => {
          if (ev.payload) applyNavEvent(ev.payload);
        }).catch(() => undefined);
        const u2 = await listen<WebOpenedExternalEvent>('td-ai-web-opened-external', (ev) => {
          ui.toast(t('ai.web.openedExternalToast', { host: ev.payload.host }));
        }).catch(() => undefined);
        const u3 = await listen<{ provider: string | null }>('td-ai-web-cleared', (ev) => {
          const target = ev.payload?.provider;
          if (!target || target === tabKey) {
            openedUrlFor.delete(tabKey);
            readyTab = null;
            void syncTabOpen(tabKey, effectiveUrl || url, true);
          }
        }).catch(() => undefined);
        const u4 = await listen<InlineInsertEvent>('td-ai-web-inline-insert', (ev) => {
          if (!ev.payload || ev.payload.provider !== tabKey) return;
          const req = buildInlineInsertRequest(ev.payload);
          if (req) onRequestInsert(req);
        }).catch(() => undefined);
        const u5 = await listen<WebInlineErrorEvent>('td-ai-web-inline-error', (ev) => {
          if (!ev.payload || ev.payload.provider !== tabKey) return;
          ui.toast(ev.payload.message || t('ai.web.inlineErrorFallback'), {
            label: t('ai.web.showDiagnostics'),
            run: () => aiState.openDiagnostics(),
          });
        }).catch(() => undefined);
        const u6 = await listen<WebReplyStatus>('td-ai-web-reply-status', (ev) => {
          if (!ev.payload?.provider) return;
          replyStatusByTab = { ...replyStatusByTab, [ev.payload.provider]: ev.payload };
        }).catch(() => undefined);
        const u7 = await listen<WebApplyEditEvent>('td-ai-web-apply-edit', (ev) => {
          if (!ev.payload || ev.payload.provider !== tabKey) return;
          openWebEditReview(ev.payload.raw);
        }).catch(() => undefined);
        if (disposed) {
          u1?.();
          uNav?.();
          u2?.();
          u3?.();
          u4?.();
          u5?.();
          u6?.();
          u7?.();
          return;
        }
        unlistenState = u1;
        unlistenNav = uNav;
        unlistenExternal = u2;
        unlistenCleared = u3;
        unlistenInlineInsert = u4;
        unlistenInlineError = u5;
        unlistenReplyStatus = u6;
        unlistenApplyEdit = u7;
      })();
    }

    return () => {
      disposed = true;
      aiState.popoverOpen = false;
      if (rafId) cancelAnimationFrame(rafId);
      clearTimeout(settleTimer);
      clearWatchdog();
      ro.disconnect();
      window.removeEventListener('resize', onWinResize);
      window.removeEventListener('td:mock-web-state', onMockState);
      window.removeEventListener('td:mock-web-nav', onMockNav);
      window.removeEventListener('td:mock-web-inline-insert', onMockInline);
      window.removeEventListener('td:mock-web-reply-status', onMockReplyStatus);
      window.removeEventListener('td:mock-web-apply-edit', onMockApplyEdit);
      unlistenState?.();
      unlistenNav?.();
      unlistenExternal?.();
      unlistenCleared?.();
      unlistenInlineInsert?.();
      unlistenInlineError?.();
      unlistenReplyStatus?.();
      unlistenApplyEdit?.();
    };
  });

  // Key opening strictly on tabKey so in-place navigation and PiP never close/recreate the live view.
  $effect(() => {
    const p = tabKey;
    untrack(() => {
      if (lastSyncedTabKey === p) return;
      lastSyncedTabKey = p;
      const initial = (navStateByTab[p]?.url || url).trim();
      addressInput = initial;
      addressError = null;
      void syncTabOpen(p, initial);
    });
  });

  // For fixed providers, if the Settings custom URL changes while active, apply it.
  $effect(() => {
    const u = url;
    untrack(() => {
      if (kind === 'provider' && openedUrlFor.has(tabKey) && openedUrlFor.get(tabKey) !== u) {
        void syncTabOpen(tabKey, u);
      }
    });
  });

  // Hide/show child native webview whenever an overlay, modal, loading/failure card, blank start, or PiP occurs.
  $effect(() => {
    const visible = slotVisible;
    untrack(() => {
      if (!visible) {
        void api.aiWebHide().catch(() => {});
      } else {
        void api.aiWebShow().catch(() => {});
        scheduleBoundsSync();
      }
    });
  });

  // Keep Rust extra allowlist synchronized when user updates preferences.
  $effect(() => {
    const domains = $state.snapshot(prefs.aiWebExtraDomains);
    void api.aiWebSetExtraDomains(domains).catch(() => {});
  });

  // Keep isolated-world inline button configuration synchronized live.
  $effect(() => {
    const inlineCfg = $state.snapshot(prefs.aiWebInlineConfig);
    void api.aiWebSetInlineConfig(inlineCfg).catch(() => {});
  });

  // Resync bounds when shell geometry changes (panel side/width, sidebar, split view, zoom).
  $effect(() => {
    void prefs.zoom;
    void prefs.aiPanelSide;
    void prefs.aiPanelWidth;
    void prefs.splitOpen;
    void prefs.splitRatio;
    void prefs.sidebarOpen;
    void prefs.sidebarWidth;
    if (slotVisible) {
      scheduleBoundsSync();
    }
  });

  function openExtractResponse(res: WebExtractResponse): boolean {
    if (!res.ok) return false;
    const images = toInsertImageCandidates(res.images);
    const md = res.markdown.trim();
    if (!md && images.length === 0) return false;
    onRequestInsert({
      mode: md ? 'markdown' : 'image',
      markdown: res.markdown,
      sourceLabel: labelForKey(tabKey),
      sourceProvider: tabKey,
      images,
    });
    return true;
  }

  async function addSelection() {
    if (busy) return;
    busy = true;
    try {
      const res = await api.aiWebExtractSelection(tabKey);
      if (openExtractResponse(res)) return;
      if (res.errorCode === 'isolated_world_unsupported') {
        const raw = await api.aiWebEvalSelection(extractSelectionScript());
        const evalRes = parseWebEvalResult(raw);
        const md = evalRes.html ? htmlToMarkdownWithMath(evalRes.html) : (evalRes.text ?? '');
        const req = evalRes.ok ? buildWebInsertRequest(evalRes.html ?? '', md) : null;
        if (req) {
          req.sourceLabel = labelForKey(tabKey);
          onRequestInsert(req);
          return;
        }
      }
      showExtractError(res.errorCode);
    } catch (e) {
      showExtractError(null, e instanceof Error ? e.message : String(e));
    } finally {
      busy = false;
    }
  }

  async function addLastReply() {
    if (busy) return;
    busy = true;
    try {
      const res = await api.aiWebExtractLastReply(tabKey);
      if (openExtractResponse(res)) return;
      if (res.errorCode === 'isolated_world_unsupported') {
        const raw = await api.aiWebEvalSelection(extractLastReplyScript(tabKey));
        const evalRes = parseWebEvalResult(raw);
        const md = evalRes.html ? htmlToMarkdownWithMath(evalRes.html) : (evalRes.text ?? '');
        const req = evalRes.ok ? buildWebInsertRequest(evalRes.html ?? '', md) : null;
        if (req) {
          req.sourceLabel = labelForKey(tabKey);
          onRequestInsert(req);
          return;
        }
      }
      showExtractError(res.errorCode);
    } catch (e) {
      showExtractError(null, e instanceof Error ? e.message : String(e));
    } finally {
      busy = false;
    }
  }

  async function addClipboardImage() {
    if (busy) return;
    busy = true;
    try {
      const res = await api.aiWebCollectReplyImages(tabKey);
      if (res.ok && res.images.length > 0) {
        const candidates = toInsertImageCandidates(res.images);
        if (candidates.length > 0) {
          onRequestInsert({
            mode: 'image',
            markdown: '',
            sourceLabel: labelForKey(tabKey),
            sourceProvider: tabKey,
            images: candidates,
          });
          return;
        }
      }
      if (!res.ok && res.errorCode === 'still_streaming') {
        showExtractError('still_streaming');
        return;
      }

      const snap = await readClipboardSnapshot(true);
      const req = buildClipboardImageRequest(snap);
      if (req) {
        req.sourceLabel = labelForKey(tabKey);
        onRequestInsert(req);
        return;
      }
      showExtractError(
        res.errorCode && res.errorCode !== 'no_images_in_reply' && res.errorCode !== 'no_finished_reply'
          ? res.errorCode
          : 'no_images_in_reply',
      );
    } catch (e) {
      showExtractError(null, e instanceof Error ? e.message : String(e));
    } finally {
      busy = false;
    }
  }

  async function pasteClipboardContent() {
    if (busy) return;
    busy = true;
    try {
      const snap = await readClipboardSnapshot(false);
      const req = buildWebInsertRequest(snap.html ?? '', snap.text ?? '');
      if (!req) {
        ui.toast(t('ai.web.noClipboardText'));
        return;
      }
      req.sourceLabel = labelForKey(tabKey);
      onRequestInsert(req);
    } catch (e) {
      ui.error(e);
    } finally {
      busy = false;
    }
  }

  async function reloadPage() {
    if (kind === 'browser' && isBlankStart) return;
    try {
      viewStatus = 'loading';
      errorText = null;
      armWatchdog(tabKey, ++openSeq);
      await api.aiWebReload();
      if (!isDesktop() && allowMockWeb && kind === 'browser') {
        applyStateEvent({ provider: tabKey, status: 'ready', url: effectiveUrl, error: null, recreated: false });
      }
    } catch (e) {
      clearWatchdog();
      viewStatus = 'failed';
      errorText = e instanceof Error ? e.message : String(e);
    }
  }

  async function retryPage() {
    await syncTabOpen(tabKey, effectiveUrl || url, true);
  }

  async function openExternal() {
    try {
      const diag = await api.aiWebDiag().catch(() => null);
      const target = diag?.activeProvider === tabKey && diag.currentUrl ? diag.currentUrl : effectiveUrl || url;
      if (!target) return;
      await openUrl(target);
    } catch (e) {
      ui.error(e);
    }
  }

  async function clearSession() {
    if (kind !== 'provider') return;
    const label = labelForKey(tabKey);
    const ok = await ui.confirm({
      title: t('ai.web.clearConfirmTitle', { provider: label }),
      message: t('ai.web.clearConfirmBody', { provider: label }),
      confirmLabel: t('ai.web.clearSession'),
      danger: true,
    });
    if (!ok) return;
    try {
      readyTab = null;
      openedUrlFor.delete(tabKey);
      await api.aiWebClearData(tabKey);
      ui.toast(t('ai.web.sessionCleared', { provider: label }));
      await syncTabOpen(tabKey, url, true);
    } catch (e) {
      ui.error(e);
    }
  }
</script>

<div class="web-pane">
  {#if kind === 'browser'}
    <div class="browser-bar">
      <div class="browser-nav-btns">
        <button
          class="icon-btn"
          type="button"
          disabled={!canGoBack}
          data-tip={t('ai.browser.back')}
          aria-label={t('ai.browser.back')}
          onclick={() => void goBack()}
        >
          <Icon name="chevron-left" size={14} />
        </button>
        <button
          class="icon-btn"
          type="button"
          disabled={!canGoForward}
          data-tip={t('ai.browser.forward')}
          aria-label={t('ai.browser.forward')}
          onclick={() => void goForward()}
        >
          <Icon name="chevron-right" size={14} />
        </button>
        <button
          class="icon-btn"
          type="button"
          disabled={isBlankStart}
          data-tip={t('ai.web.reload')}
          aria-label={t('ai.web.reload')}
          onclick={() => void reloadPage()}
        >
          <Icon name="restore" size={14} />
        </button>
      </div>

      <form class="browser-address-form" onsubmit={handleAddressSubmit}>
        <input
          class="browser-url-input"
          class:invalid={Boolean(addressError)}
          type="text"
          spellcheck="false"
          autocomplete="off"
          aria-label={t('ai.browser.addressLabel')}
          placeholder={t('ai.browser.addressPlaceholder')}
          bind:value={addressInput}
          onfocus={() => (addressFocused = true)}
          onblur={() => (addressFocused = false)}
          onpaste={handleAddressPaste}
        />
      </form>

      <div class="browser-right-btns">
        <button
          class="icon-btn pip-toggle-btn"
          class:active={isThisTabPip}
          type="button"
          disabled={isBlankStart && !isThisTabPip}
          aria-pressed={isThisTabPip}
          data-tip={isThisTabPip ? t('ai.pip.returnToPanel') : t('ai.pip.popOut')}
          aria-label={isThisTabPip ? t('ai.pip.returnToPanel') : t('ai.pip.popOut')}
          onclick={() => void togglePip()}
        >
          <Icon name="pip" size={14} />
        </button>
        <button
          class="icon-btn"
          type="button"
          disabled={isBlankStart}
          data-tip={t('ai.web.openExternal')}
          aria-label={t('ai.web.openExternal')}
          onclick={() => void openExternal()}
        >
          <Icon name="arrow-up-right" size={14} />
        </button>
      </div>
    </div>
  {/if}

  <div class="web-toolbar">
    <div class="web-insert-btns">
      <button
        class="btn small primary"
        type="button"
        disabled={busy || (kind === 'browser' && isBlankStart)}
        onclick={() => void addSelection()}
      >
        {t('ai.web.addSelection')}
      </button>
      <button
        class="btn small raised"
        type="button"
        disabled={busy || (kind === 'browser' && isBlankStart)}
        onclick={() => void addLastReply()}
      >
        {kind === 'browser' ? t('ai.browser.addPage') : t('ai.web.addLastReply')}
      </button>
      <button
        class="btn small raised"
        type="button"
        disabled={busy || (kind === 'browser' && isBlankStart)}
        onclick={() => void addClipboardImage()}
      >
        <Icon name="image" size={12} />
        {t('ai.web.addImageClipboard')}
        {#if (currentReplyStatus?.lastReplyImageCount ?? 0) > 0}
          <span class="img-count-pill">{currentReplyStatus?.lastReplyImageCount}</span>
        {/if}
      </button>
      <button class="btn small raised" type="button" disabled={busy} onclick={() => void pasteClipboardContent()}>
        <Icon name="clipboard" size={12} />
        {t('ai.web.pasteClipboard')}
      </button>
      {#if kind === 'provider'}
        <button class="btn small raised" type="button" disabled={busy || !webTargetEntry} onclick={() => void copyNoteForAi()}>
          <Icon name="copy" size={12} />
          {t('ai.edit.copyNoteBtn')}
        </button>
        {#if prefs.aiEditAllowWebFillComposer}
          <button class="btn small raised" type="button" disabled={busy || !webTargetEntry} onclick={() => void fillChatBox()}>
            <Icon name="sparkle" size={12} />
            {t('ai.edit.fillChatBoxBtn')}
          </button>
        {/if}
        <button class="btn small raised" type="button" disabled={busy || !webTargetEntry} onclick={() => void pasteEditFromClipboard()}>
          <Icon name="check" size={12} />
          {t('ai.edit.pasteEditBtn')}
        </button>
      {/if}
    </div>

    {#if kind === 'provider'}
      <div class="web-utility-btns">
        <button
          class="icon-btn pip-toggle-btn"
          class:active={isThisTabPip}
          type="button"
          disabled={viewStatus !== 'ready' && !isThisTabPip}
          aria-pressed={isThisTabPip}
          data-tip={isThisTabPip ? t('ai.pip.returnToPanel') : t('ai.pip.popOut')}
          aria-label={isThisTabPip ? t('ai.pip.returnToPanel') : t('ai.pip.popOut')}
          onclick={() => void togglePip()}
        >
          <Icon name="pip" size={14} />
        </button>
        <button
          class="icon-btn"
          type="button"
          data-tip={t('ai.web.reload')}
          aria-label={t('ai.web.reload')}
          onclick={() => void reloadPage()}
        >
          <Icon name="restore" size={14} />
        </button>
        <button
          class="icon-btn"
          type="button"
          data-tip={t('ai.web.openExternal')}
          aria-label={t('ai.web.openExternal')}
          onclick={() => void openExternal()}
        >
          <Icon name="arrow-up-right" size={14} />
        </button>
        <button
          class="icon-btn"
          type="button"
          data-tip={t('ai.web.clearSession')}
          aria-label={t('ai.web.clearSession')}
          onclick={() => void clearSession()}
        >
          <Icon name="trash" size={14} />
        </button>
      </div>
    {/if}
  </div>

  {#if kind === 'provider'}
    <div class="web-notice">
      <span>{t('ai.web.privacyNotice')}</span>
      <span class="caveat">{t('ai.web.loginCaveat')}</span>
    </div>
  {/if}

  <div class="web-slot" bind:this={slotEl} data-provider={tabKey}>
    {#if isBlankStart}
      <div class="browser-start-page">
        <div class="start-head">
          <Icon name="globe" size={22} />
          <h3>{t('ai.browser.startTitle')}</h3>
          <p>{t('ai.browser.startSubtitle')}</p>
        </div>
        <div class="quick-launch-grid">
          {#each QUICK_LAUNCH_SITES as site (site.id)}
            <button
              type="button"
              class="quick-chip"
              data-quick-site={site.id}
              onclick={() => void navigateToInput(site.url)}
            >
              <span class="quick-label">{site.label}</span>
              <span class="quick-sub">{site.subtitle}</span>
            </button>
          {/each}
        </div>
      </div>
    {:else if isThisTabPip}
      <div class="slot-state pip-placeholder" data-testid="pip-docked-placeholder" role="status">
        <Icon name="pip" size={22} />
        <p class="state-title">{t('ai.pip.floatingTitle')}</p>
        <p class="state-sub">{effectiveTitle || effectiveUrl}</p>
        <button class="btn small primary" type="button" onclick={() => void togglePip()}>
          {t('ai.pip.returnToPanel')}
        </button>
      </div>
    {:else if viewStatus === 'loading' || readyTab !== tabKey}
      <div class="slot-state" role="status" aria-live="polite">
        <div class="spinner" aria-hidden="true"></div>
        <span class="state-title">{t('ai.web.loading', { provider: labelForKey(tabKey) })}</span>
        {#if recreatedHint}
          <span class="state-sub">{t('ai.web.recreatedNotice')}</span>
        {/if}
      </div>
    {:else if viewStatus === 'failed' || viewStatus === 'blank'}
      <div class="slot-state failed-card" role="alert">
        <Icon name="info" size={20} />
        <p class="state-title">
          {viewStatus === 'failed'
            ? t('ai.web.failedTitle', { provider: labelForKey(tabKey) })
            : t('ai.web.blankTitle', { provider: labelForKey(tabKey) })}
        </p>
        {#if errorText}
          <p class="state-sub">{errorText}</p>
        {/if}
        <div class="state-actions">
          <button class="btn small primary" type="button" onclick={() => void retryPage()}>
            <Icon name="restore" size={13} />
            {t('ai.web.retry')}
          </button>
          <button class="btn small raised" type="button" onclick={() => void openExternal()}>
            <Icon name="arrow-up-right" size={13} />
            {t('ai.web.openExternal')}
          </button>
          <button class="btn small raised" type="button" onclick={() => aiState.openDiagnostics()}>
            <Icon name="sliders" size={13} />
            {t('ai.web.showDiagnostics')}
          </button>
        </div>
      </div>
    {:else if !isDesktop() && allowMockWeb && kind === 'browser'}
      <div class="mock-browser-page" data-testid="mock-browser-page" data-url={effectiveUrl}>
        {#if ytVideoId}
          <div class="mock-yt-card" data-yt-id={ytVideoId}>
            <div class="mock-yt-video">
              <div class="mock-yt-pill">YouTube · {ytVideoId}</div>
              <div class="mock-yt-play">▶</div>
            </div>
            <h2 class="mock-page-heading">{effectiveTitle || 'Systems Lecture — Memory & Virtualization'}</h2>
            <p class="mock-page-text">
              Key lecture concepts: virtual address translation, page tables, TLB caching, and interrupt handling.
            </p>
            <img class="mock-page-img" src={MOCK_PREVIEW_PNG} alt="Video thumbnail diagram" width="64" height="64" />
          </div>
        {:else}
          <article class="mock-article">
            <div class="mock-url-pill">{effectiveUrl}</div>
            <h2 class="mock-page-heading">{effectiveTitle || formatBrowserTabTitle(effectiveUrl)}</h2>
            <p class="mock-page-text">
              POSIX defines a standard operating system interface and environment, including a command interpreter and common utility programs.
            </p>
            <img class="mock-page-img" src={MOCK_PREVIEW_PNG} alt="Reference diagram" width="64" height="64" />
          </article>
        {/if}
      </div>
    {/if}

    {#if activeWebEdit}
      <div class="web-edit-overlay" role="dialog" aria-modal="true" aria-label={t('ai.edit.cardTitle')}>
        <EditCard
          plan={activeWebEdit.plan}
          applied={activeWebEdit.applied}
          appliedCount={activeWebEdit.appliedCount}
          canUndo={Boolean(activeWebEdit.undoDocJson)}
          readonlyNote={!webTargetEntry?.editor.isEditable}
          onToggleOp={toggleWebEditOp}
          onApply={applyWebEdit}
          onUndo={undoWebEdit}
          onDismiss={dismissWebEdit}
        />
      </div>
    {/if}
  </div>
</div>

<style>
  .web-pane {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .browser-bar {
    flex: none;
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 6px 8px;
    border-bottom: 1px solid var(--hairline);
    background: var(--bg-sidebar);
  }
  .browser-nav-btns,
  .browser-right-btns {
    display: flex;
    align-items: center;
    gap: 2px;
    flex: none;
  }
  .browser-address-form {
    flex: 1;
    min-width: 0;
    display: flex;
  }
  .browser-url-input {
    width: 100%;
    min-width: 0;
    height: 26px;
    padding: 0 8px;
    border-radius: var(--r-sm);
    border: 1px solid var(--hairline);
    background: var(--bg);
    color: var(--text);
    font-size: var(--fs-caption);
  }
  .browser-url-input:focus {
    outline: none;
    border-color: var(--accent);
  }
  .browser-url-input.invalid {
    border-color: var(--danger, #e5484d);
  }
  .pip-toggle-btn.active {
    color: var(--accent);
    background: color-mix(in srgb, var(--accent) 14%, transparent);
  }
  .web-toolbar {
    flex: none;
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 6px;
    padding: 8px 10px 6px;
    border-bottom: 1px solid var(--hairline);
    background: var(--bg-sidebar);
  }
  .web-insert-btns {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
    min-width: 0;
  }
  .web-insert-btns .btn.small {
    padding: 4px 8px;
    font-size: var(--fs-caption);
  }
  .img-count-pill {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: 16px;
    height: 15px;
    padding: 0 4px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--accent) 16%, transparent);
    color: var(--accent);
    font-size: 10.5px;
    font-weight: var(--fw-600);
  }
  .web-utility-btns {
    display: flex;
    align-items: center;
    gap: 2px;
    flex: none;
  }
  .web-notice {
    flex: none;
    display: flex;
    flex-wrap: wrap;
    gap: 2px 10px;
    padding: 5px 10px;
    border-bottom: 1px solid var(--hairline);
    background: var(--bg-grouped);
    font-size: 11px;
    color: var(--text-3);
    line-height: 1.35;
  }
  .caveat {
    color: var(--text-3);
  }
  .web-slot {
    flex: 1;
    min-height: 0;
    position: relative;
    background: var(--bg);
    overflow: auto;
  }
  .browser-start-page {
    padding: 24px 16px;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 16px;
    text-align: center;
  }
  .start-head {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    color: var(--text-2);
  }
  .start-head h3 {
    margin: 0;
    font-size: var(--fs-ui);
    color: var(--text);
  }
  .start-head p {
    margin: 0;
    max-width: 260px;
    font-size: var(--fs-caption);
    color: var(--text-3);
    line-height: 1.4;
  }
  .quick-launch-grid {
    width: 100%;
    max-width: 300px;
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 8px;
  }
  .quick-chip {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
    padding: 10px;
    border-radius: var(--r-sm);
    border: 1px solid var(--hairline);
    background: var(--bg-sidebar);
    color: var(--text);
    text-align: left;
    cursor: pointer;
    transition: background-color var(--dur-fast) var(--ease), border-color var(--dur-fast) var(--ease);
  }
  .quick-chip:hover {
    background: var(--fill-2);
    border-color: var(--accent);
  }
  .quick-label {
    font-size: var(--fs-footnote);
    font-weight: var(--fw-550);
  }
  .quick-sub {
    font-size: 11px;
    color: var(--text-3);
  }
  .mock-browser-page {
    padding: 16px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    user-select: text;
  }
  .mock-yt-card,
  .mock-article {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .mock-yt-video {
    height: 148px;
    border-radius: 8px;
    background: linear-gradient(135deg, #271721 0%, #11131a 100%);
    color: #ffffff;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    position: relative;
  }
  .mock-yt-pill,
  .mock-url-pill {
    display: inline-flex;
    align-self: flex-start;
    padding: 2px 8px;
    border-radius: 999px;
    font-size: 11px;
    background: var(--fill-2);
    color: var(--text-2);
  }
  .mock-yt-pill {
    position: absolute;
    top: 8px;
    left: 8px;
    background: rgba(255, 59, 48, 0.25);
    color: #ffd6d2;
  }
  .mock-yt-play {
    width: 40px;
    height: 40px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.16);
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 16px;
  }
  .mock-page-heading {
    margin: 0;
    font-size: var(--fs-ui);
    color: var(--text);
  }
  .mock-page-text {
    margin: 0;
    font-size: var(--fs-footnote);
    color: var(--text-2);
    line-height: 1.5;
  }
  .mock-page-img {
    border-radius: 6px;
    border: 1px solid var(--hairline);
    object-fit: cover;
  }
  .slot-state {
    position: absolute;
    inset: 0;
    padding: 20px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    text-align: center;
    gap: 10px;
    color: var(--text-2);
    font-size: var(--fs-footnote);
    background: var(--bg);
  }
  .failed-card {
    color: var(--text);
  }
  .state-title {
    margin: 0;
    font-size: var(--fs-ui);
    font-weight: var(--fw-550);
    color: var(--text);
  }
  .state-sub {
    margin: 0;
    max-width: 300px;
    color: var(--text-3);
    font-size: var(--fs-caption);
    line-height: 1.4;
    word-break: break-word;
  }
  .state-actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 6px;
    margin-top: 4px;
  }
  .spinner {
    width: 18px;
    height: 18px;
    border-radius: 50%;
    border: 2px solid var(--fill-3);
    border-top-color: var(--accent);
    animation: td-spin 0.8s linear infinite;
  }
  .web-edit-overlay {
    position: absolute;
    inset: 0;
    z-index: 25;
    padding: 14px;
    background: var(--bg);
    overflow-y: auto;
  }
  @keyframes td-spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
