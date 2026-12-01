<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';
  import type { JSONContent } from '@tiptap/core';
  import Icon from '../components/Icon.svelte';
  import Segmented from '../ui/Segmented.svelte';
  import { api, fileUrl, storedName } from '../api';
  import { activeEditor } from '../editor/active.svelte';
  import { clearAiEditPreview, setAiEditPreview } from '../editor/ai-edit-preview';
  import { t } from '../i18n';
  import { prefs } from '../prefs.svelte';
  import { ui } from '../ui.svelte';
  import { aiState } from './ai.svelte';
  import EditCard from './EditCard.svelte';
  import { collectInsertImages } from './insert';
  import { createEditSession, type LiveSessionMode } from './liveEditSession';
  import Message from './Message.svelte';
  import ModelBar from './ModelBar.svelte';
  import {
    applyPlan,
    buildApiEditSystemPrompt,
    planToPreviewMarkers,
    restoreDocSnapshot,
    snapshotNote,
    type EditPlan,
  } from './noteEdit';
  import {
    compactModelLabel,
    effortLabel,
    filterImageModels,
    lookupCapabilities,
    normalizeModelId,
    sanitizeEffortForModel,
    shortProviderName,
  } from './modelCapabilities';
  import {
    isProviderConfigured,
    needsProviderKey,
    pickSmartDefaultProvider,
  } from './providerSelect';
  import type {
    AiChatInputAttachment,
    AiMessageRecord,
    ApiProviderId,
    EffortLevel,
    PendingInsertRequest,
  } from './types';

  let {
    pageId,
    onRequestInsert,
    lastAddedEvent = null,
  }: {
    pageId: string;
    onRequestInsert?: (req: PendingInsertRequest) => void;
    lastAddedEvent?: { messageId: string; seq: number } | null;
  } = $props();

  const PROVIDER_LABELS: Record<ApiProviderId, string> = {
    anthropic: t('ai.settings.providerNames.anthropic'),
    openai: t('ai.settings.providerNames.openai'),
    gemini: t('ai.settings.providerNames.gemini'),
    custom: t('ai.settings.providerNames.custom'),
  };

  interface DraftAttachment extends AiChatInputAttachment {
    id: string;
    previewUrl: string;
  }

  let chatId = $state<string | null>(null);
  let messages = $state<AiMessageRecord[]>([]);
  let loadingHistory = $state(false);
  let draft = $state('');
  let attachments = $state<DraftAttachment[]>([]);
  let streamingMsgId = $state<string | null>(null);
  let streamingThinking = $state(false);
  let activeRequestId = $state<string | null>(null);
  let stoppedMsgIds = $state<Set<string>>(new Set());
  let generatingImg = $state(false);
  const secretStatus = $derived(aiState.secretStatus);

  let chatProvider = $state<ApiProviderId>(prefs.aiDefaultChatProvider);
  let chatModel = $state<string>(prefs.aiDefaultChatModel);
  let chatEffort = $state<EffortLevel>(prefs.aiDefaultEffort);
  let chatShowReasoning = $state<boolean>(prefs.aiDefaultShowReasoning);
  let pickerOpen = $state(false);
  let userPickedModelForChat = false;
  let lastConfigRev = aiState.configRev;

  // Initialized from Settings defaults (Settings -> AI -> Context Defaults).
  let includeCourse = $state(prefs.aiIncludeCourse);
  let includeNote = $state(prefs.aiIncludeNote);
  let includeSelection = $state(prefs.aiIncludeSelection);

  let scrollEl: HTMLDivElement | undefined = $state();
  let fileInputEl: HTMLInputElement | undefined = $state();
  let composerEl: HTMLTextAreaElement | undefined = $state();
  let stickToBottom = true;
  let loadSeq = 0;
  let lastNewChatSeq = aiState.newChatSeq;
  let lastRefreshSeq = aiState.historyRefreshSeq;
  let lastPickerSeq = aiState.openModelPickerSeq;
  let lastCycleSeq = aiState.cycleEffortSeq;
  let lastMarkedSeq = 0;

  type PanelIntent = 'chat' | 'edit';
  interface EditCardEntry {
    plan: EditPlan;
    applied: boolean;
    appliedCount: number;
    undoDocJson: JSONContent | null;
    mode: LiveSessionMode;
  }

  let panelIntent = $state<PanelIntent>('chat');
  let editApplyMode = $state<LiveSessionMode>(prefs.aiEditDefaultMode);
  let activeEditSession = $state.raw<ReturnType<typeof createEditSession> | null>(null);
  let liveAppliedCount = $state(0);
  let editCardsByMsg = $state<Record<string, EditCardEntry>>({});
  let dismissedEditMsgs = $state<Set<string>>(new Set());
  let liveUndoBanner = $state<{ count: number; undoDocJson: JSONContent; msgId: string } | null>(null);

  const INTENT_OPTIONS: { value: PanelIntent; label: string }[] = [
    { value: 'chat', label: t('ai.edit.intentChat') },
    { value: 'edit', label: t('ai.edit.intentEdit') },
  ];
  const APPLY_MODE_OPTIONS: { value: LiveSessionMode; label: string }[] = [
    { value: 'review', label: t('ai.edit.modeReview') },
    { value: 'live', label: t('ai.edit.modeLive') },
  ];

  const targetEntry = $derived.by(() => {
    void activeEditor.revision;
    return activeEditor.target(pageId);
  });
  const editorReady = $derived(
    Boolean(targetEntry && !targetEntry.editor.isDestroyed && targetEntry.editor.isEditable),
  );
  const editorReadonly = $derived(
    Boolean(targetEntry && !targetEntry.editor.isDestroyed && !targetEntry.editor.isEditable),
  );
  const editorSnapMeta = $derived.by(() => {
    void activeEditor.revision;
    if (!targetEntry || targetEntry.editor.isDestroyed) return null;
    return {
      title: activeEditor.targetTitle(targetEntry.pageId),
      blocks: targetEntry.editor.state.doc.childCount,
      hasSelection: !targetEntry.editor.state.selection.empty,
    };
  });

  function cleanupPreviewAndLiveSession() {
    if (activeEditSession && !activeEditSession.aborted) {
      activeEditSession.abort();
      activeEditSession = null;
    }
    const ed = targetEntry?.editor;
    if (ed && !ed.isDestroyed) clearAiEditPreview(ed);
  }

  $effect(() => () => {
    untrack(() => cleanupPreviewAndLiveSession());
  });

  $effect(() => {
    const ev = lastAddedEvent;
    if (!ev || ev.seq === lastMarkedSeq) return;
    lastMarkedSeq = ev.seq;
    const idx = messages.findIndex((m) => m.id === ev.messageId);
    if (idx >= 0) {
      messages[idx] = { ...messages[idx], addedToNote: true };
    }
  });

  function handleAddToNote(msg: AiMessageRecord) {
    onRequestInsert?.({
      mode: msg.content.trim() ? 'markdown' : 'image',
      markdown: msg.content,
      messageId: msg.id,
      images: collectInsertImages(msg.content, msg.images),
    });
  }

  function handleAddSelection(msg: AiMessageRecord, selection: string) {
    onRequestInsert?.({
      mode: 'markdown',
      markdown: selection,
      messageId: msg.id,
      images: collectInsertImages(selection, []),
    });
  }

  function handleAddImage(msg: AiMessageRecord, img: { src: string; alt: string; recordId?: string }) {
    const rec = img.recordId ? msg.images.find((r) => r.id === img.recordId) : undefined;
    const key = rec ? `rec:${rec.id}` : `url:${img.src}`;
    const kind = rec
      ? 'record'
      : storedName(img.src)
        ? 'tdfile'
        : img.src.startsWith('data:image/')
          ? 'data'
          : 'remote';
    onRequestInsert?.({
      mode: 'image',
      markdown: '',
      messageId: msg.id,
      images: [
        {
          key,
          kind,
          src: rec?.stored ? fileUrl(rec.stored) : img.src,
          alt: img.alt || 'image',
          record: rec,
        },
      ],
    });
  }

  const activeCfg = $derived(prefs.aiProviders[chatProvider]);
  const activeCaps = $derived(
    lookupCapabilities(chatProvider, chatModel, Boolean(prefs.aiProviders.custom.acceptsReasoningEffort)),
  );
  const effortUnsupported = $derived(aiState.isEffortUnsupported(chatProvider, chatModel));
  const effectiveEffort = $derived(sanitizeEffortForModel(chatEffort, activeCaps, effortUnsupported));
  const courseName = $derived(aiState.courseForPage(pageId));
  const needsKey = $derived(needsProviderKey(chatProvider, secretStatus));
  const needsModel = $derived(!chatModel.trim());
  const canGenerateImage = $derived(chatProvider === 'openai' || chatProvider === 'gemini');
  const isBusy = $derived(streamingMsgId !== null || generatingImg);
  const chatHasImages = $derived(messages.some((m) => m.images.length > 0));
  const visionBlockedWithAttachments = $derived(attachments.length > 0 && activeCaps.vision === false);
  const visionWarnHistory = $derived(
    chatHasImages && activeCaps.vision === false && attachments.length === 0,
  );
  const composerThinkingHint = $derived.by(() => {
    if (!streamingMsgId) return false;
    const msg = messages.find((m) => m.id === streamingMsgId);
    if (streamingThinking && !msg?.content.trim()) return true;
    return (effectiveEffort === 'high' || effectiveEffort === 'max') && !msg?.content.trim();
  });

  function formatSwitchTarget(provRaw: string, modelRaw: string, effortRaw?: string): string {
    const provId = (['anthropic', 'openai', 'gemini', 'custom'].includes(provRaw)
      ? provRaw
      : 'anthropic') as ApiProviderId;
    const base = `${shortProviderName(provId)} ${compactModelLabel(modelRaw) || modelRaw}`.trim();
    const cleanEff = effortRaw && effortRaw !== 'auto' ? effortLabel(effortRaw) : '';
    return cleanEff ? `${base} · ${cleanEff}` : base;
  }

  function historicalSwitchLabel(index: number): string | null {
    const cur = messages[index];
    if (!cur || index === 0) return null;
    const prev = messages[index - 1];
    if (
      prev.provider !== cur.provider ||
      normalizeModelId(prev.provider as ApiProviderId, prev.model) !==
        normalizeModelId(cur.provider as ApiProviderId, cur.model)
    ) {
      return formatSwitchTarget(cur.provider, cur.model, cur.effort);
    }
    const prevEff = prev.effort || 'auto';
    const curEff = cur.effort || 'auto';
    if (prevEff !== curEff) {
      return formatSwitchTarget(cur.provider, cur.model, curEff);
    }
    return null;
  }

  const pendingSwitchTarget = $derived.by(() => {
    if (messages.length === 0 || !chatModel.trim()) return null;
    const last = messages[messages.length - 1];
    const lastEff =
      messages.slice().reverse().find((m) => m.role === 'assistant')?.effort || last.effort || 'auto';
    if (
      last.provider !== chatProvider ||
      normalizeModelId(last.provider as ApiProviderId, last.model) !== normalizeModelId(chatProvider, chatModel) ||
      lastEff !== effectiveEffort
    ) {
      return formatSwitchTarget(chatProvider, chatModel, effectiveEffort);
    }
    return null;
  });

  // Reactive note/selection context telemetry.
  const contextPreview = $derived.by(() => {
    void activeEditor.revision;
    if (!includeNote && !includeSelection) {
      return { text: '', rawLen: 0, shownLen: 0, truncated: false, hasText: false };
    }
    let raw = '';
    if (includeSelection) {
      raw = activeEditor.selectionText(pageId);
    }
    if (!raw && includeNote) {
      raw = activeEditor.noteMarkdown(pageId);
    }
    const maxChars = Math.max(500, prefs.aiMaxContextChars || 12000);
    const rawLen = raw.length;
    const truncated = rawLen > maxChars;
    const sliced = truncated ? `${raw.slice(0, maxChars)}\n…[truncated]` : raw;
    return {
      text: sliced,
      rawLen,
      shownLen: Math.min(rawLen, maxChars),
      truncated,
      hasText: rawLen > 0,
    };
  });

  function openAiSettings() {
    aiState.openSettings(chatProvider);
  }

  function validProviderOrDefault(raw?: string): ApiProviderId {
    if (raw === 'anthropic' || raw === 'openai' || raw === 'gemini' || raw === 'custom') return raw;
    return prefs.aiDefaultChatProvider;
  }

  function validEffort(raw?: string): EffortLevel {
    if (raw === 'auto' || raw === 'low' || raw === 'medium' || raw === 'high' || raw === 'max') return raw;
    return prefs.aiDefaultEffort;
  }

  function smartDefault() {
    return pickSmartDefaultProvider({
      defaultProvider: prefs.aiDefaultChatProvider,
      defaultModel: prefs.aiDefaultChatModel,
      lastUsedProvider: prefs.aiApiProvider,
      providers: prefs.aiProviders,
      secrets: aiState.secretStatus,
      cache: prefs.aiModelCache,
    });
  }

  function applyDefaultOptions() {
    userPickedModelForChat = false;
    const picked = smartDefault();
    chatProvider = picked.provider;
    chatModel = picked.model;
    const dcaps = lookupCapabilities(picked.provider, chatModel, Boolean(prefs.aiProviders.custom.acceptsReasoningEffort));
    chatEffort = sanitizeEffortForModel(
      prefs.aiDefaultEffort,
      dcaps,
      aiState.isEffortUnsupported(picked.provider, chatModel),
    );
    chatShowReasoning = prefs.aiDefaultShowReasoning;
  }

  async function persistChatOptions() {
    if (!pageId) return;
    try {
      const updated = await api.aiSetChatOptions(
        pageId,
        chatId,
        chatProvider,
        chatModel,
        effectiveEffort,
        chatShowReasoning,
      );
      if (updated?.chatId) chatId = updated.chatId;
    } catch (e) {
      ui.error(e);
    }
  }

  function handleSelectModel(nextProv: ApiProviderId, nextModel: string, nextLabel?: string) {
    userPickedModelForChat = true;
    chatProvider = nextProv;
    chatModel = nextModel.trim();
    prefs.aiApiProvider = nextProv;
    const nextCaps = lookupCapabilities(
      nextProv,
      chatModel,
      Boolean(prefs.aiProviders.custom.acceptsReasoningEffort),
    );
    chatEffort = sanitizeEffortForModel(
      chatEffort,
      nextCaps,
      aiState.isEffortUnsupported(nextProv, chatModel),
    );
    aiState.recordRecent(nextProv, chatModel, nextLabel);
    void persistChatOptions();
  }

  function handleChangeEffort(next: EffortLevel) {
    chatEffort = sanitizeEffortForModel(next, activeCaps, effortUnsupported);
    void persistChatOptions();
  }

  function handleChangeShowReasoning(next: boolean) {
    chatShowReasoning = next;
    void persistChatOptions();
  }

  function handleSetAsDefault() {
    prefs.aiDefaultChatProvider = chatProvider;
    prefs.aiDefaultChatModel = chatModel.trim();
    prefs.aiDefaultEffort = effectiveEffort;
    prefs.aiDefaultShowReasoning = chatShowReasoning;
    aiState.notifyConfigChanged();
    ui.toast(t('ai.picker.defaultSavedToast'));
  }

  async function refreshSecrets() {
    await aiState.refreshSecretStatus();
  }

  async function loadHistory(pid: string) {
    cleanupPreviewAndLiveSession();
    liveUndoBanner = null;
    editCardsByMsg = {};
    dismissedEditMsgs = new Set();
    const seq = ++loadSeq;
    loadingHistory = true;
    chatId = null;
    messages = [];
    applyDefaultOptions();
    try {
      if (!aiState.secretStatus) {
        await aiState.refreshSecretStatus();
        if (seq !== loadSeq) return;
      }
      const hist = await api.aiHistoryLoad(pid);
      if (seq !== loadSeq) return;
      if (hist) {
        chatId = hist.chatId;
        messages = hist.messages;
        const hp = hist.provider;
        const hasValidHistProv = hp === 'anthropic' || hp === 'openai' || hp === 'gemini' || hp === 'custom';
        const histProvUsable =
          hasValidHistProv &&
          (hist.messages.length > 0 ||
            isProviderConfigured(hp as ApiProviderId, prefs.aiProviders[hp as ApiProviderId], aiState.secretStatus));
        if (histProvUsable) {
          const p = validProviderOrDefault(hp);
          const m = hist.model?.trim() || prefs.aiProviders[p].model.trim() || (p === prefs.aiDefaultChatProvider ? prefs.aiDefaultChatModel.trim() : '');
          chatProvider = p;
          chatModel = m;
          userPickedModelForChat = hist.messages.length > 0 || Boolean(hist.model?.trim());
          const caps = lookupCapabilities(p, m, Boolean(prefs.aiProviders.custom.acceptsReasoningEffort));
          chatEffort = sanitizeEffortForModel(
            validEffort(hist.effort),
            caps,
            aiState.isEffortUnsupported(p, m),
          );
          chatShowReasoning = Boolean(hist.showReasoning);
        } else {
          applyDefaultOptions();
        }
      } else {
        applyDefaultOptions();
      }
      await tick();
      scrollToBottom(true);
    } catch (e) {
      if (seq === loadSeq) ui.error(e);
    } finally {
      if (seq === loadSeq) loadingHistory = false;
    }
  }

  function scrollToBottom(force = false) {
    if (!scrollEl || (!stickToBottom && !force)) return;
    scrollEl.scrollTop = scrollEl.scrollHeight;
  }

  function onScroll() {
    if (!scrollEl) return;
    const gap = scrollEl.scrollHeight - scrollEl.scrollTop - scrollEl.clientHeight;
    stickToBottom = gap < 48;
  }

  onMount(() => {
    void refreshSecrets();
    return () => {
      if (activeRequestId) void api.aiChatStop(activeRequestId).catch(() => {});
    };
  });

  // Load note-scoped history whenever page switches.
  $effect(() => {
    const pid = pageId;
    untrack(() => {
      if (pid) void loadHistory(pid);
    });
  });

  // React to "+ New chat" clicked in header.
  $effect(() => {
    const seq = aiState.newChatSeq;
    untrack(() => {
      if (seq === lastNewChatSeq) return;
      lastNewChatSeq = seq;
      if (!pageId || isBusy) return;
      applyDefaultOptions();
      void api
        .aiHistoryNewChat(pageId, {
          provider: chatProvider,
          model: chatModel,
          effort: effectiveEffort,
          showReasoning: chatShowReasoning,
        })
        .then((h) => {
          if (h.pageId === pageId) {
            chatId = h.chatId;
            messages = [];
          }
        })
        .catch((e) => ui.error(e));
    });
  });

  // React to shortcut "Open model picker" (`Mod+Shift+M`).
  $effect(() => {
    const seq = aiState.openModelPickerSeq;
    untrack(() => {
      if (seq === lastPickerSeq) return;
      lastPickerSeq = seq;
      pickerOpen = true;
    });
  });

  // React to shortcut "Cycle AI effort" (`Mod+Shift+R`).
  $effect(() => {
    const seq = aiState.cycleEffortSeq;
    untrack(() => {
      if (seq === lastCycleSeq) return;
      lastCycleSeq = seq;
      if (!activeCaps.supportsReasoning || activeCaps.effortLevels.length === 0 || effortUnsupported) {
        ui.toast(t('ai.effort.unsupportedTip'));
        return;
      }
      const order: EffortLevel[] = ['auto', ...activeCaps.effortLevels];
      const idx = order.indexOf(effectiveEffort);
      const next = order[(idx + 1) % order.length];
      handleChangeEffort(next);
      ui.toast(t('ai.effort.ariaLabel', { level: effortLabel(next) }));
    });
  });

  // React to Settings -> "Delete chat history".
  $effect(() => {
    const seq = aiState.historyRefreshSeq;
    untrack(() => {
      if (seq === lastRefreshSeq) return;
      lastRefreshSeq = seq;
      if (pageId) void loadHistory(pageId);
    });
  });

  // Refresh secret badge after closing Settings modal.
  let wasSettingsOpen = ui.settingsOpen;
  $effect(() => {
    const open = ui.settingsOpen;
    untrack(() => {
      if (wasSettingsOpen && !open) void refreshSecrets();
      wasSettingsOpen = open;
    });
  });

  // Live-update active chat provider/model immediately when keys, toggles, or defaults change in Settings.
  $effect(() => {
    const rev = aiState.configRev;
    untrack(() => {
      if (rev === lastConfigRev) return;
      lastConfigRev = rev;
      if (isBusy) return;
      const curCfg = prefs.aiProviders[chatProvider];
      const curUsable = isProviderConfigured(chatProvider, curCfg, aiState.secretStatus);
      const picked = smartDefault();
      const pickedUsable = isProviderConfigured(
        picked.provider,
        prefs.aiProviders[picked.provider],
        aiState.secretStatus,
      );
      if ((messages.length === 0 && !userPickedModelForChat) || (!curUsable && pickedUsable)) {
        chatProvider = picked.provider;
        if (!curUsable || !chatModel.trim() || !userPickedModelForChat) {
          chatModel = picked.model;
        }
        const caps = lookupCapabilities(
          chatProvider,
          chatModel,
          Boolean(prefs.aiProviders.custom.acceptsReasoningEffort),
        );
        chatEffort = sanitizeEffortForModel(
          chatEffort,
          caps,
          aiState.isEffortUnsupported(chatProvider, chatModel),
        );
      }
    });
  });

  function buildContextBlock(forceIncludeNote = false): string | null {
    const lines: string[] = [];
    if (includeCourse && courseName) {
      lines.push(`I am studying ${courseName}.`);
    }
    const title = activeEditor.targetTitle(pageId);
    let sourceText = '';
    let kindLabel = 'note';

    if (!forceIncludeNote && includeSelection) {
      const sel = activeEditor.selectionText(pageId);
      if (sel) {
        sourceText = sel;
        kindLabel = 'selected excerpt';
      }
    }
    if (!sourceText && (forceIncludeNote || includeNote)) {
      sourceText = activeEditor.noteMarkdown(pageId);
    }

    if (sourceText.trim()) {
      const maxChars = Math.max(500, prefs.aiMaxContextChars || 12000);
      const clipped =
        sourceText.length > maxChars
          ? `${sourceText.slice(0, maxChars)}\n…[truncated at ${maxChars} chars]`
          : sourceText;
      lines.push(`Current ${kindLabel} ("${title}"):\n${clipped}`);
    }
    return lines.length ? lines.join('\n\n') : null;
  }

  async function addFiles(fileList: FileList | File[]) {
    const allowed = new Set(['image/png', 'image/jpeg', 'image/webp', 'image/gif']);
    for (const f of Array.from(fileList)) {
      const mime = f.type.toLowerCase();
      if (!allowed.has(mime)) continue;
      if (f.size > 20 * 1024 * 1024) {
        ui.error('Image attachment exceeds 20 MB limit.');
        continue;
      }
      const dataUrl = await new Promise<string>((resolve, reject) => {
        const r = new FileReader();
        r.onload = () => resolve(String(r.result ?? ''));
        r.onerror = () => reject(new Error('Failed to read attached image'));
        r.readAsDataURL(f);
      });
      const b64 = dataUrl.split(',')[1] ?? '';
      if (!b64) continue;
      attachments = [
        ...attachments,
        {
          id: crypto.randomUUID(),
          mime,
          dataBase64: b64,
          alt: f.name,
          previewUrl: dataUrl,
        },
      ];
    }
  }

  function handlePaste(e: ClipboardEvent) {
    const items = e.clipboardData?.items;
    if (!items) return;
    const files: File[] = [];
    for (const item of Array.from(items)) {
      if (item.kind === 'file' && item.type.startsWith('image/')) {
        const f = item.getAsFile();
        if (f) files.push(f);
      }
    }
    if (files.length) {
      e.preventDefault();
      void addFiles(files);
    }
  }

  function handleDrop(e: DragEvent) {
    const files = e.dataTransfer?.files;
    if (files?.length) {
      e.preventDefault();
      void addFiles(files);
    }
  }

  async function sendPrompt(opts?: { text?: string; regenerateId?: string; forceIncludeNote?: boolean }) {
    if (isBusy || !pageId) return;
    const text = (opts?.text ?? draft).trim();
    const regenId = opts?.regenerateId ?? null;
    if (!regenId && !text && attachments.length === 0) return;

    if (needsKey) {
      openAiSettings();
      ui.toast(t('ai.chat.noKeyNotice', { provider: PROVIDER_LABELS[chatProvider] }));
      return;
    }

    if (needsModel) {
      pickerOpen = true;
      ui.toast(t('ai.chat.noModelNotice', { provider: PROVIDER_LABELS[chatProvider] }));
      return;
    }

    if (attachments.length > 0 && activeCaps.vision === false) {
      ui.toast(t('ai.chat.visionWarn', { model: chatModel }));
      return;
    }

    const isEditRun = panelIntent === 'edit' && !regenId;
    const edEntry = isEditRun ? targetEntry : null;
    if (isEditRun && (!edEntry || edEntry.editor.isDestroyed || !edEntry.editor.isEditable)) {
      ui.toast(t('ai.edit.readOnlyWarn'));
      return;
    }

    const requestId = crypto.randomUUID();
    const targetPageId = pageId;
    const cfg = prefs.aiProviders[chatProvider];
    const sendAtts: AiChatInputAttachment[] = regenId
      ? []
      : attachments.map(({ mime, dataBase64, alt }) => ({ mime, dataBase64, alt }));

    if (!regenId && opts?.text === undefined) draft = '';
    if (!regenId) attachments = [];

    let editSession: ReturnType<typeof createEditSession> | null = null;
    let promptSystem = prefs.aiSystemPrompt;
    let promptContext: string | null = null;

    if (isEditRun && edEntry) {
      cleanupPreviewAndLiveSession();
      const snapshot = snapshotNote(
        edEntry.editor,
        edEntry.pageId,
        activeEditor.targetTitle(edEntry.pageId),
      );
      promptSystem = buildApiEditSystemPrompt(snapshot);
      editSession = createEditSession(
        edEntry.editor,
        snapshot,
        editApplyMode,
        prefs.aiEditShowInlinePreview,
      );
      editSession.onUpdate(() => {
        liveAppliedCount = editSession?.liveAppliedCount ?? 0;
      });
      activeEditSession = editSession;
      liveAppliedCount = 0;
    } else {
      promptContext = buildContextBlock(opts?.forceIncludeNote);
    }

    activeRequestId = requestId;
    stickToBottom = true;
    streamingThinking = false;
    let currentAssistantId: string | null = null;

    if (regenId) {
      const idx = messages.findIndex((m) => m.id === regenId);
      if (idx >= 0) messages = messages.slice(0, idx);
    }

    try {
      aiState.recordRecent(chatProvider, chatModel.trim());
      await api.aiChatSend(
        {
          requestId,
          pageId: targetPageId,
          chatId,
          provider: {
            provider: chatProvider,
            model: chatModel.trim(),
            baseUrl: cfg.baseUrl.trim(),
            maxTokens: cfg.maxTokens,
            temperature: cfg.temperature,
            acceptsReasoningEffort: Boolean(cfg.acceptsReasoningEffort),
          },
          systemPrompt: promptSystem,
          contextBlock: promptContext,
          userText: text,
          attachments: sendAtts,
          regenerateMessageId: regenId,
          effort: effectiveEffort,
          showReasoning: chatShowReasoning,
        },
        (ev) => {
          if (pageId !== targetPageId) {
            if (editSession && !editSession.aborted) editSession.abort();
            return;
          }
          if (ev.event === 'started') {
            chatId = ev.data.chatId;
            const next = [...messages];
            if (ev.data.userMessage) next.push(ev.data.userMessage);
            next.push(ev.data.assistantMessage);
            messages = next;
            currentAssistantId = ev.data.assistantMessage.id;
            streamingMsgId = currentAssistantId;
            void tick().then(() => scrollToBottom());
          } else if (ev.event === 'thinking' && currentAssistantId) {
            streamingThinking = true;
            const idx = messages.findIndex((m) => m.id === currentAssistantId);
            if (idx >= 0) {
              messages[idx] = { ...messages[idx], reasoning: (messages[idx].reasoning ?? '') + ev.data.text };
              void tick().then(() => scrollToBottom());
            }
          } else if (ev.event === 'delta' && currentAssistantId) {
            streamingThinking = false;
            const idx = messages.findIndex((m) => m.id === currentAssistantId);
            if (idx >= 0) {
              messages[idx] = { ...messages[idx], content: messages[idx].content + ev.data.text };
              void tick().then(() => scrollToBottom());
            }
            if (editSession && !editSession.aborted) {
              editSession.pushChunk(ev.data.text);
              liveAppliedCount = editSession.liveAppliedCount;
            }
          } else if (ev.event === 'image' && currentAssistantId) {
            const idx = messages.findIndex((m) => m.id === currentAssistantId);
            if (idx >= 0) {
              messages[idx] = { ...messages[idx], images: [...messages[idx].images, ev.data.image] };
              void tick().then(() => scrollToBottom());
            }
          } else if (ev.event === 'notice') {
            ui.toast(ev.data.message);
            if (ev.data.code === 'effort_unsupported' && ev.data.provider && ev.data.model) {
              aiState.markEffortUnsupported(ev.data.provider as ApiProviderId, ev.data.model);
              chatEffort = 'auto';
              void persistChatOptions();
            }
          } else if (ev.event === 'done' && currentAssistantId) {
            streamingThinking = false;
            const idx = messages.findIndex((m) => m.id === currentAssistantId);
            if (idx >= 0) {
              const suffix = ev.data.stopped && ev.data.content ? `\n\n_${t('ai.chat.stoppedNote')}_` : '';
              messages[idx] = {
                ...messages[idx],
                content: ev.data.content + suffix,
                reasoning: ev.data.reasoning ?? messages[idx].reasoning ?? '',
              };
            }
            if (ev.data.stopped && currentAssistantId) {
              const next = new Set(stoppedMsgIds);
              next.add(currentAssistantId);
              stoppedMsgIds = next;
            }
            if (editSession && currentAssistantId && !editSession.aborted) {
              const finished = editSession.finish();
              const isLive = editApplyMode === 'live' && !ev.data.stopped && finished.liveAppliedCount > 0;
              editCardsByMsg = {
                ...editCardsByMsg,
                [currentAssistantId]: {
                  plan: finished.plan,
                  applied: isLive,
                  appliedCount: finished.liveAppliedCount,
                  undoDocJson: finished.undoDocJson,
                  mode: editApplyMode,
                },
              };
              if (isLive && finished.undoDocJson) {
                liveUndoBanner = {
                  count: finished.liveAppliedCount,
                  undoDocJson: finished.undoDocJson,
                  msgId: currentAssistantId,
                };
              }
            }
            if (activeEditSession === editSession) activeEditSession = null;
            streamingMsgId = null;
          } else if (ev.event === 'error' && currentAssistantId) {
            streamingThinking = false;
            if (editSession && !editSession.aborted) editSession.abort();
            if (activeEditSession === editSession) activeEditSession = null;
            const idx = messages.findIndex((m) => m.id === currentAssistantId);
            if (idx >= 0) {
              messages[idx] = { ...messages[idx], error: ev.data.message };
            }
            streamingMsgId = null;
          }
        },
      );
    } catch (e) {
      if (editSession && !editSession.aborted) editSession.abort();
      if (activeEditSession === editSession) activeEditSession = null;
      if (currentAssistantId && pageId === targetPageId) {
        const idx = messages.findIndex((m) => m.id === currentAssistantId);
        if (idx >= 0 && !messages[idx].error) {
          messages[idx] = { ...messages[idx], error: e instanceof Error ? e.message : String(e) };
        }
      } else {
        ui.error(e);
      }
    } finally {
      streamingThinking = false;
      if (activeEditSession === editSession) activeEditSession = null;
      if (activeRequestId === requestId) activeRequestId = null;
      if (streamingMsgId === currentAssistantId) streamingMsgId = null;
    }
  }

  function toggleEditCardOp(msgId: string, opIdx: number) {
    const entry = editCardsByMsg[msgId];
    if (!entry || entry.applied) return;
    const ops = entry.plan.ops.map((o) => (o.index === opIdx && o.valid ? { ...o, selected: !o.selected } : o));
    const nextPlan: EditPlan = { ...entry.plan, ops };
    editCardsByMsg = { ...editCardsByMsg, [msgId]: { ...entry, plan: nextPlan } };
    if (prefs.aiEditShowInlinePreview && targetEntry && !targetEntry.editor.isDestroyed) {
      setAiEditPreview(targetEntry.editor, planToPreviewMarkers(nextPlan));
    }
  }

  function applyEditCard(msgId: string) {
    const entry = editCardsByMsg[msgId];
    const ed = targetEntry?.editor;
    if (!entry || !ed || ed.isDestroyed || !ed.isEditable) {
      ui.toast(t('ai.edit.readOnlyWarn'));
      return;
    }
    try {
      const res = applyPlan(ed, entry.plan);
      clearAiEditPreview(ed);
      editCardsByMsg = {
        ...editCardsByMsg,
        [msgId]: {
          ...entry,
          applied: true,
          appliedCount: res.appliedCount,
          undoDocJson: res.undoDocJson,
        },
      };
      liveUndoBanner = { count: res.appliedCount, undoDocJson: res.undoDocJson, msgId };
      ui.toast(t('ai.edit.appliedToast', { count: res.appliedCount }));
    } catch (e) {
      ui.error(e);
    }
  }

  function undoEditCard(msgId: string) {
    const entry = editCardsByMsg[msgId];
    const ed = targetEntry?.editor;
    if (!entry?.undoDocJson || !ed || ed.isDestroyed || !ed.isEditable) return;
    if (restoreDocSnapshot(ed, entry.undoDocJson)) {
      editCardsByMsg = {
        ...editCardsByMsg,
        [msgId]: { ...entry, applied: false, appliedCount: 0, undoDocJson: null },
      };
      if (liveUndoBanner?.msgId === msgId) liveUndoBanner = null;
      ui.toast(t('ai.edit.undoneToast'));
    }
  }

  function dismissEditCard(msgId: string) {
    const next = new Set(dismissedEditMsgs);
    next.add(msgId);
    dismissedEditMsgs = next;
    const ed = targetEntry?.editor;
    if (ed && !ed.isDestroyed) clearAiEditPreview(ed);
  }

  function undoLiveBanner() {
    if (!liveUndoBanner) return;
    undoEditCard(liveUndoBanner.msgId);
    liveUndoBanner = null;
  }

  async function stopStream() {
    if (!activeRequestId) return;
    await api.aiChatStop(activeRequestId).catch(() => {});
  }

  async function generateImagePrompt() {
    if (isBusy || !pageId || !canGenerateImage) return;
    const prompt = draft.trim();
    if (!prompt) {
      ui.toast(t('ai.chat.placeholder'));
      return;
    }
    generatingImg = true;
    const targetPageId = pageId;
    const cfg = prefs.aiProviders[chatProvider];
    const cachedImgs = filterImageModels(chatProvider, aiState.cachedEntry(chatProvider)?.models ?? []);
    const genModel = cachedImgs[0]?.id || chatModel.trim();
    draft = '';
    try {
      const res = await api.aiGenerateImage({
        pageId: targetPageId,
        chatId,
        provider: {
          provider: chatProvider,
          model: genModel,
          baseUrl: cfg.baseUrl.trim(),
          maxTokens: cfg.maxTokens,
          temperature: cfg.temperature,
        },
        prompt,
      });
      if (pageId === targetPageId) {
        chatId = res.chatId;
        messages = [...messages, res.userMessage, res.assistantMessage];
        await tick();
        scrollToBottom(true);
      }
    } catch (e) {
      draft = prompt;
      ui.error(e);
    } finally {
      generatingImg = false;
    }
  }

  async function clearChat() {
    if (!pageId || isBusy) return;
    const ok = await ui.confirm({
      title: t('ai.chat.clearChatConfirmTitle'),
      message: t('ai.chat.clearChatConfirmBody'),
      confirmLabel: t('ai.chat.clearChat'),
      danger: true,
    });
    if (!ok) return;
    try {
      await api.aiHistoryClear(pageId);
      chatId = null;
      messages = [];
    } catch (e) {
      ui.error(e);
    }
  }

  function handleKeyDown(e: KeyboardEvent) {
    if (e.isComposing) return;
    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      void sendPrompt();
    }
  }
</script>

<div
  class="chat-shell"
  ondragover={(e) => e.preventDefault()}
  ondrop={handleDrop}
  role="region"
  aria-label={t('ai.modes.api')}
>
  <ModelBar
    provider={chatProvider}
    model={chatModel}
    effort={effectiveEffort}
    showReasoning={chatShowReasoning}
    {secretStatus}
    canClear={messages.length > 0 && !isBusy}
    disabled={isBusy}
    bind:pickerOpen
    onSelectModel={handleSelectModel}
    onChangeEffort={handleChangeEffort}
    onChangeShowReasoning={handleChangeShowReasoning}
    onSetAsDefault={handleSetAsDefault}
    onClearChat={() => void clearChat()}
    onSecretUpdated={(fresh) => {
      aiState.secretStatus = fresh;
      aiState.notifyConfigChanged();
    }}
    onReturnFocus={() => composerEl?.focus()}
  />

  {#if needsKey || needsModel}
    <div class="setup-banner">
      <span>
        {needsKey
          ? t('ai.chat.noKeyNotice', { provider: PROVIDER_LABELS[chatProvider] })
          : t('ai.chat.noModelNotice', { provider: PROVIDER_LABELS[chatProvider] })}
      </span>
      <button class="btn small raised" type="button" onclick={openAiSettings}>
        {t('ai.panel.openAiSettings')}
      </button>
    </div>
  {:else if visionBlockedWithAttachments}
    <div class="setup-banner warn">
      <span>{t('ai.chat.visionWarn', { model: compactModelLabel(chatModel) || chatModel })}</span>
    </div>
  {:else if visionWarnHistory}
    <div class="setup-banner warn">
      <span>{t('ai.chat.historyHasImagesWarn', { model: compactModelLabel(chatModel) || chatModel })}</span>
    </div>
  {/if}

  <div class="msg-list" bind:this={scrollEl} onscroll={onScroll}>
    {#if !loadingHistory && messages.length === 0}
      <div class="chat-empty">
        <div class="empty-icon">
          <Icon name="sparkle" size={20} />
        </div>
        <p class="empty-title">{t('ai.chat.emptyTitle')}</p>
        <p class="empty-sub">{t('ai.chat.emptySub')}</p>
        <div class="quick-prompts">
          <button
            class="quick-chip"
            type="button"
            onclick={() => void sendPrompt({ text: t('ai.chat.quickPromptExplain'), forceIncludeNote: true })}
          >
            {t('ai.chat.quickExplain')}
          </button>
          <button
            class="quick-chip"
            type="button"
            onclick={() => void sendPrompt({ text: t('ai.chat.quickPromptSummarize'), forceIncludeNote: true })}
          >
            {t('ai.chat.quickSummarize')}
          </button>
          <button
            class="quick-chip"
            type="button"
            onclick={() => void sendPrompt({ text: t('ai.chat.quickPromptExam'), forceIncludeNote: true })}
          >
            {t('ai.chat.quickExam')}
          </button>
          <button
            class="quick-chip"
            type="button"
            onclick={() => void sendPrompt({ text: t('ai.chat.quickPromptFlashcards'), forceIncludeNote: true })}
          >
            {t('ai.chat.quickFlashcards')}
          </button>
        </div>
      </div>
    {:else}
      {#each messages as msg, idx (msg.id)}
        {@const divTarget = historicalSwitchLabel(idx)}
        {#if divTarget}
          <div class="turn-divider" role="separator">
            <span>{t('ai.chat.switchedModel', { target: divTarget })}</span>
          </div>
        {/if}
        <Message
          message={msg}
          streaming={msg.id === streamingMsgId}
          thinkingStreaming={msg.id === streamingMsgId && streamingThinking}
          onRegenerate={msg.role === 'assistant' && !isBusy ? () => void sendPrompt({ regenerateId: msg.id }) : undefined}
          onAddToNote={onRequestInsert ? handleAddToNote : undefined}
          onAddSelection={onRequestInsert ? handleAddSelection : undefined}
          onAddImage={onRequestInsert ? (img) => handleAddImage(msg, img) : undefined}
        />
        {@const card = editCardsByMsg[msg.id]}
        {#if card && !dismissedEditMsgs.has(msg.id) && (card.plan.ops.length > 0 || card.plan.parseErrors.length > 0)}
          <EditCard
            plan={card.plan}
            applied={card.applied}
            appliedCount={card.appliedCount}
            canUndo={Boolean(card.undoDocJson)}
            readonlyNote={!editorReady}
            onToggleOp={(opIdx) => toggleEditCardOp(msg.id, opIdx)}
            onApply={() => applyEditCard(msg.id)}
            onUndo={() => undoEditCard(msg.id)}
            onDismiss={() => dismissEditCard(msg.id)}
          />
        {/if}
      {/each}
      {#if pendingSwitchTarget && !streamingMsgId}
        <div class="turn-divider" role="separator">
          <span>{t('ai.chat.switchedModel', { target: pendingSwitchTarget })}</span>
        </div>
      {/if}
    {/if}
  </div>

  <div class="composer-wrap">
    <div class="edit-intent-bar">
      <Segmented
        options={INTENT_OPTIONS}
        value={panelIntent}
        onchange={(v) => {
          panelIntent = v;
          if (v === 'chat') cleanupPreviewAndLiveSession();
        }}
        label={t('ai.edit.intentLabel')}
      />
      {#if panelIntent === 'edit'}
        <Segmented
          options={APPLY_MODE_OPTIONS}
          value={editApplyMode}
          onchange={(v) => (editApplyMode = v)}
          label={t('ai.edit.applyModeLabel')}
        />
      {/if}
    </div>

    {#if panelIntent === 'edit'}
      {#if !editorReady}
        <div class="edit-ctx-banner warn">
          <span>{editorReadonly ? t('ai.edit.readOnlyWarn') : t('ai.edit.noEditorWarn')}</span>
        </div>
      {:else if editorSnapMeta}
        <div class="edit-ctx-banner">
          <span>
            {t('ai.edit.contextPill', {
              title: editorSnapMeta.title,
              blocks: editorSnapMeta.blocks,
            })}
            {#if activeEditSession && liveAppliedCount > 0}
              · {t('ai.edit.liveProgress', { count: liveAppliedCount })}
            {/if}
          </span>
        </div>
      {/if}
      {#if liveUndoBanner}
        <div class="edit-undo-banner">
          <span>{t('ai.edit.liveUndoBanner', { count: liveUndoBanner.count })}</span>
          <div class="undo-banner-btns">
            <button class="btn small raised" type="button" onclick={undoLiveBanner}>
              <Icon name="undo" size={12} />
              {t('ai.edit.undoAllBtn')}
            </button>
            <button
              class="icon-btn"
              type="button"
              aria-label={t('ai.edit.dismissBtn')}
              onclick={() => (liveUndoBanner = null)}
            >
              <Icon name="x" size={12} />
            </button>
          </div>
        </div>
      {/if}
    {/if}

    {#if panelIntent === 'chat'}
      <div class="context-bar">
        {#if courseName && includeCourse}
          <span class="course-pill">{t('ai.panel.courseHint', { course: courseName })}</span>
        {/if}
        <label class="ctx-toggle" title={courseName ? undefined : t('ai.chat.noCourse')}>
          <input type="checkbox" bind:checked={includeCourse} disabled={!courseName} />
          <span>{t('ai.panel.includeCourse')}</span>
        </label>
        <label class="ctx-toggle">
          <input type="checkbox" bind:checked={includeNote} />
          <span>{t('ai.panel.includeNote')}</span>
        </label>
        <label class="ctx-toggle">
          <input type="checkbox" bind:checked={includeSelection} />
          <span>{t('ai.panel.includeSelection')}</span>
        </label>
        {#if (includeNote || includeSelection) && contextPreview.hasText}
          <span class="ctx-size" class:truncated={contextPreview.truncated}>
            {contextPreview.truncated
              ? t('ai.chat.contextTruncated', {
                  shown: contextPreview.shownLen.toLocaleString(),
                  total: contextPreview.rawLen.toLocaleString(),
                })
              : t('ai.chat.contextChars', { count: contextPreview.shownLen })}
          </span>
        {/if}
      </div>
    {/if}

    {#if attachments.length > 0}
      <div class="attach-strip">
        {#each attachments as att (att.id)}
          <div class="attach-thumb">
            <img src={att.previewUrl} alt={att.alt || 'attachment'} />
            <button
              class="attach-rm"
              type="button"
              aria-label={t('ai.chat.removeAttachment')}
              onclick={() => (attachments = attachments.filter((x) => x.id !== att.id))}
            >
              <Icon name="x" size={11} />
            </button>
          </div>
        {/each}
        <span class="attach-hint">{t('ai.chat.attachmentHint')}</span>
      </div>
    {/if}

    <div class="composer-box">
      <input
        bind:this={fileInputEl}
        type="file"
        accept="image/png,image/jpeg,image/webp,image/gif"
        multiple
        hidden
        onchange={(e) => {
          if (e.currentTarget.files) void addFiles(e.currentTarget.files);
          e.currentTarget.value = '';
        }}
      />
      <textarea
        bind:this={composerEl}
        class="composer-input"
        rows="2"
        placeholder={panelIntent === 'edit' ? t('ai.edit.composerPlaceholder') : t('ai.chat.placeholder')}
        bind:value={draft}
        onkeydown={handleKeyDown}
        onpaste={handlePaste}
        disabled={generatingImg}
      ></textarea>
      <div class="composer-actions">
        <div class="left-tools">
          <button
            class="icon-btn"
            type="button"
            data-tip={t('ai.chat.attachImage')}
            aria-label={t('ai.chat.attachImage')}
            onclick={() => fileInputEl?.click()}
            disabled={isBusy}
          >
            <Icon name="image" size={15} />
          </button>
          {#if canGenerateImage}
            <button
              class="btn small raised gen-img-btn"
              type="button"
              disabled={isBusy || !draft.trim()}
              onclick={() => void generateImagePrompt()}
            >
              <Icon name="sparkle" size={12} />
              {generatingImg ? t('ai.chat.generatingImage') : t('ai.chat.generateImage')}
            </button>
          {/if}
        </div>
        <div class="right-tools">
          {#if composerThinkingHint}
            <span class="thinking-footer-hint">{t('ai.chat.thinkingInProgress')}</span>
          {:else if chatModel.trim()}
            <span class="model-tag" title={chatModel}>{compactModelLabel(chatModel) || chatModel}</span>
          {/if}
          {#if streamingMsgId}
            <button class="btn small destructive stop-btn" type="button" onclick={() => void stopStream()}>
              <Icon name="square" size={12} />
              {t('ai.chat.stop')}
            </button>
          {:else}
            <button
              class="btn small primary send-btn"
              type="button"
              disabled={isBusy || needsKey || needsModel || visionBlockedWithAttachments || (panelIntent === 'edit' && !editorReady) || (!draft.trim() && attachments.length === 0)}
              onclick={() => void sendPrompt()}
              aria-label={t('ai.chat.send')}
            >
              <Icon name="arrow-up" size={13} />
              {t('ai.chat.send')}
            </button>
          {/if}
        </div>
      </div>
    </div>
  </div>
</div>

<style>
  .chat-shell {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .setup-banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin: 8px 12px 0;
    padding: 8px 10px;
    border-radius: var(--r-md);
    border: 1px solid var(--hairline);
    background: color-mix(in srgb, var(--accent) 9%, var(--bg));
    font-size: var(--fs-footnote);
    color: var(--text);
  }
  .setup-banner.warn {
    background: color-mix(in srgb, var(--c-orange) 10%, var(--bg));
    color: var(--text);
  }
  .turn-divider {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 2px 0;
    font-size: 11px;
    color: var(--text-3);
  }
  .turn-divider::before,
  .turn-divider::after {
    content: '';
    flex: 1;
    height: 1px;
    background: var(--hairline);
  }
  .thinking-footer-hint {
    font-size: 11px;
    color: var(--accent);
    white-space: nowrap;
  }
  .msg-list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .chat-empty {
    margin: auto 0;
    padding: 20px 10px;
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 8px;
  }
  .empty-icon {
    width: 40px;
    height: 40px;
    border-radius: 11px;
    display: grid;
    place-items: center;
    background: color-mix(in srgb, var(--accent) 11%, var(--bg));
    color: var(--accent);
  }
  .empty-title {
    margin: 2px 0 0;
    font-size: var(--fs-callout);
    font-weight: var(--fw-600);
    color: var(--text);
  }
  .empty-sub {
    margin: 0;
    font-size: var(--fs-footnote);
    color: var(--text-2);
    max-width: 280px;
  }
  .quick-prompts {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 6px;
    margin-top: 8px;
  }
  .quick-chip {
    padding: 5px 10px;
    border-radius: 999px;
    border: 1px solid var(--hairline);
    background: var(--bg);
    font-size: var(--fs-caption);
    color: var(--text-2);
  }
  .quick-chip:hover {
    background: var(--fill);
    color: var(--text);
    border-color: var(--separator);
  }
  .composer-wrap {
    flex: none;
    border-top: 1px solid var(--hairline);
    background: var(--bg-sidebar);
    padding: 8px 10px 10px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .context-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 10px;
  }
  .course-pill {
    padding: 2px 8px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--accent) 11%, var(--bg));
    color: var(--accent);
    font-size: 11px;
    font-weight: var(--fw-550);
  }
  .ctx-toggle {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: var(--fs-caption);
    color: var(--text-2);
    cursor: pointer;
    user-select: none;
  }
  .ctx-toggle input:disabled {
    opacity: 0.45;
  }
  .ctx-size {
    margin-left: auto;
    font-size: 11px;
    color: var(--text-3);
    font-variant-numeric: tabular-nums;
  }
  .ctx-size.truncated {
    color: var(--c-orange);
  }
  .attach-strip {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .attach-thumb {
    position: relative;
    width: 44px;
    height: 44px;
    border-radius: var(--r-sm);
    overflow: hidden;
    border: 1px solid var(--hairline);
  }
  .attach-thumb img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .attach-rm {
    position: absolute;
    top: 2px;
    right: 2px;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: rgba(0, 0, 0, 0.65);
    color: #fff;
  }
  .attach-hint {
    font-size: 11px;
    color: var(--text-3);
  }
  .composer-box {
    border: 1px solid var(--hairline);
    border-radius: var(--r-md);
    background: var(--bg);
    padding: 6px 8px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .composer-box:focus-within {
    border-color: var(--accent);
  }
  .composer-input {
    width: 100%;
    border: 0;
    outline: none;
    background: transparent;
    resize: none;
    min-height: 42px;
    max-height: 140px;
    font-family: var(--font-ui);
    font-size: var(--fs-callout);
    color: var(--text);
    line-height: 1.45;
  }
  .composer-actions {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
  }
  .left-tools,
  .right-tools {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .gen-img-btn {
    padding: 3px 8px;
    font-size: var(--fs-caption);
  }
  .model-tag {
    max-width: 120px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 11px;
    color: var(--text-3);
  }
  .send-btn,
  .stop-btn {
    padding: 4px 10px;
    font-size: var(--fs-caption);
  }
  .edit-intent-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    flex-wrap: wrap;
    margin-bottom: 6px;
  }
  .edit-ctx-banner,
  .edit-undo-banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 5px 8px;
    margin-bottom: 6px;
    border-radius: var(--r-sm);
    font-size: 11.5px;
    background: var(--bg-grouped);
    color: var(--text-2);
    border: 1px solid var(--hairline);
  }
  .edit-ctx-banner.warn {
    background: color-mix(in oklab, var(--c-amber) 14%, transparent);
    color: var(--text);
  }
  .edit-undo-banner {
    background: color-mix(in oklab, var(--c-green) 12%, transparent);
    color: var(--text);
  }
  .undo-banner-btns {
    display: flex;
    align-items: center;
    gap: 4px;
    flex: none;
  }
</style>
