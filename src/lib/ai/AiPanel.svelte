<script lang="ts">
  import { onMount } from 'svelte';
  import { openUrl } from '@tauri-apps/plugin-opener';
  import Icon from '../components/Icon.svelte';
  import Segmented from '../ui/Segmented.svelte';
  import AddToNotePopover from './AddToNotePopover.svelte';
  import ChatView from './ChatView.svelte';
  import WebPane from './WebPane.svelte';
  import { executeInsert } from './insert';
  import { prefs } from '../prefs.svelte';
  import { store } from '../store.svelte';
  import { ui } from '../ui.svelte';
  import { api } from '../api';
  import { isDesktop } from '../platform';
  import { shortcuts } from '../shortcuts.svelte';
  import { t } from '../i18n';
  import {
    AI_PANEL_DEFAULT_WIDTH,
    AI_PANEL_MIN_WIDTH,
    aiState,
  } from './ai.svelte';
  import type { AiMode, PendingInsertRequest, WebProviderId } from './types';

  let {
    workspaceWidth,
    overlay = false,
    side = 'right',
  }: {
    workspaceWidth: number;
    overlay?: boolean;
    side?: 'right' | 'left';
  } = $props();

  const maxWidth = $derived(
    workspaceWidth > 0
      ? Math.max(AI_PANEL_MIN_WIDTH, Math.floor(workspaceWidth * 0.6))
      : 720,
  );
  const clampedWidth = $derived(
    Math.min(maxWidth, Math.max(AI_PANEL_MIN_WIDTH, prefs.aiPanelWidth)),
  );

  let pendingInsert = $state<PendingInsertRequest | null>(null);
  let lastAddedEvent = $state<{ messageId: string; seq: number } | null>(null);
  let addedSeq = 0;

  function markInserted(messageId?: string, req?: PendingInsertRequest) {
    if (messageId) {
      addedSeq += 1;
      lastAddedEvent = { messageId, seq: addedSeq };
    }
    if (req?.sourceProvider && req.inlineButtonId) {
      void api.aiWebMarkButtonAdded(req.sourceProvider, req.inlineButtonId).catch(() => {});
    }
  }

  async function requestInsert(req: PendingInsertRequest) {
    if (prefs.aiSkipPreview) {
      try {
        const checked = new Set(req.images.map((i) => i.key));
        await executeInsert(req, prefs.aiInsertDest, checked);
        markInserted(req.messageId, req);
      } catch (e) {
        ui.error(e);
      }
      return;
    }
    pendingInsert = req;
  }

  const modeOptions: { value: AiMode; label: string }[] = [
    { value: 'api', label: t('ai.modes.api') },
    { value: 'chatgpt', label: t('ai.modes.chatgpt') },
    { value: 'claude', label: t('ai.modes.claude') },
    { value: 'gemini', label: t('ai.modes.gemini') },
  ];

  const WEB_LABELS: Record<WebProviderId, string> = {
    chatgpt: t('ai.modes.chatgpt'),
    claude: t('ai.modes.claude'),
    gemini: t('ai.modes.gemini'),
  };

  const allowMockWeb =
    import.meta.env.DEV && typeof location !== 'undefined' && new URLSearchParams(location.search).has('mockWeb');

  function startResize(e: PointerEvent) {
    e.preventDefault();
    const el = e.currentTarget as HTMLElement;
    try {
      el.setPointerCapture(e.pointerId);
    } catch {
      /* synthetic events may lack pointer capture */
    }
    aiState.draggingDivider = true;
    const startX = e.clientX;
    const startW = clampedWidth;
    const dir = side === 'right' ? -1 : 1;
    const move = (ev: PointerEvent) => {
      const next = Math.round(startW + (ev.clientX - startX) * dir);
      prefs.aiPanelWidth = Math.min(maxWidth, Math.max(AI_PANEL_MIN_WIDTH, next));
    };
    const up = () => {
      aiState.draggingDivider = false;
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', up);
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', up);
  }

  function resizeKey(e: KeyboardEvent) {
    const dir = side === 'right' ? -1 : 1;
    if (e.key === 'ArrowLeft') {
      e.preventDefault();
      prefs.aiPanelWidth = Math.min(maxWidth, Math.max(AI_PANEL_MIN_WIDTH, clampedWidth - 16 * dir));
    } else if (e.key === 'ArrowRight') {
      e.preventDefault();
      prefs.aiPanelWidth = Math.min(maxWidth, Math.max(AI_PANEL_MIN_WIDTH, clampedWidth + 16 * dir));
    }
  }

  function openAiSettings() {
    ui.settingsSection = 'ai';
    ui.settingsOpen = true;
  }

  function openWebExternal(id: WebProviderId) {
    const url = prefs.aiWebProviders[id].url;
    void openUrl(url).catch((e) => ui.error(e));
  }

  onMount(() => {
    return () => {
      aiState.draggingDivider = false;
      if (!prefs.aiKeepWebSessions) {
        void api.aiWebClose().catch(() => {});
      } else {
        void api.aiWebHide().catch(() => {});
      }
    };
  });
</script>

<aside
  class="ai-panel"
  class:overlay
  class:left={side === 'left'}
  class:dragging={aiState.draggingDivider}
  style:width="{clampedWidth}px"
  aria-label={t('ai.panel.title')}
>
  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
  <div
    class="resize-edge"
    role="separator"
    aria-orientation="vertical"
    aria-label={t('ai.panel.resize')}
    aria-valuemin={AI_PANEL_MIN_WIDTH}
    aria-valuemax={maxWidth}
    aria-valuenow={clampedWidth}
    tabindex="0"
    onpointerdown={startResize}
    ondblclick={() => (prefs.aiPanelWidth = AI_PANEL_DEFAULT_WIDTH)}
    onkeydown={resizeKey}
  ></div>

  <header class="panel-head">
    <div class="head-switcher">
      <Segmented
        options={modeOptions}
        value={prefs.aiMode}
        onchange={(m) => aiState.setMode(m)}
        label={t('ai.panel.modeSwitcher')}
      />
    </div>
    <div class="head-actions">
      {#if prefs.aiMode === 'api'}
        <button
          class="icon-btn"
          onclick={() => aiState.newChat()}
          data-tip={t('ai.panel.newChat')}
          aria-label={t('ai.panel.newChat')}
        >
          <Icon name="plus" size={15} />
        </button>
      {/if}
      <button
        class="icon-btn"
        onclick={openAiSettings}
        data-tip={t('ai.panel.openSettings')}
        aria-label={t('ai.panel.openSettings')}
      >
        <Icon name="sliders" size={15} />
      </button>
      <button
        class="icon-btn"
        onclick={() => aiState.close()}
        data-tip={t('ai.panel.close')}
        data-tip-key={shortcuts.label('aiPanel')}
        aria-label={t('ai.panel.close')}
      >
        <Icon name="x" size={15} />
      </button>
    </div>
  </header>

  {#if prefs.aiMode === 'api'}
    <div class="panel-body">
      {#if store.currentId}
        <ChatView
          pageId={store.currentId}
          onRequestInsert={(req) => void requestInsert(req)}
          {lastAddedEvent}
        />
      {/if}
    </div>
  {:else}
    {@const webId = prefs.aiMode as WebProviderId}
    {@const webCfg = prefs.aiWebProviders[webId]}
    <div class="panel-body web-body">
      {#if !webCfg.enabled}
        <div class="panel-empty">
          <p>{t('ai.panel.providerDisabled', { provider: WEB_LABELS[webId] })}</p>
          <button class="btn small raised" onclick={openAiSettings}>{t('ai.panel.openAiSettings')}</button>
        </div>
      {:else if !isDesktop() && !allowMockWeb}
        <div class="panel-empty">
          <Icon name="external" size={20} />
          <p>{t('ai.panel.desktopOnly')}</p>
          <button class="btn small raised" onclick={() => openWebExternal(webId)}>
            <Icon name="arrow-up-right" size={14} />
            {t('ai.panel.openExternal')}
          </button>
        </div>
      {:else}
        <WebPane
          provider={webId}
          url={webCfg.url}
          onRequestInsert={(req) => void requestInsert(req)}
        />
      {/if}
    </div>
  {/if}
</aside>

{#if pendingInsert}
  <AddToNotePopover
    request={pendingInsert}
    onClose={() => (pendingInsert = null)}
    onInserted={(id) => markInserted(id, pendingInsert ?? undefined)}
  />
{/if}

<style>
  .ai-panel {
    position: relative;
    flex: none;
    display: flex;
    flex-direction: column;
    height: 100%;
    min-width: 320px;
    background: var(--bg-sidebar);
    border-left: 1px solid var(--separator);
    z-index: 25;
    animation: ai-slide-in var(--dur) var(--ease-out);
  }
  .ai-panel.left {
    border-left: none;
    border-right: 1px solid var(--separator);
    animation: ai-slide-in-left var(--dur) var(--ease-out);
  }
  .ai-panel.overlay {
    position: absolute;
    top: 0;
    right: 0;
    bottom: 0;
    z-index: 40;
    box-shadow: var(--shadow-modal);
  }
  .ai-panel.overlay.left {
    right: auto;
    left: 0;
  }
  .ai-panel.dragging {
    user-select: none;
  }
  @keyframes ai-slide-in {
    from {
      opacity: 0;
      transform: translateX(18px);
    }
  }
  @keyframes ai-slide-in-left {
    from {
      opacity: 0;
      transform: translateX(-18px);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .ai-panel,
    .ai-panel.left {
      animation: none;
    }
  }

  .resize-edge {
    position: absolute;
    top: 0;
    bottom: 0;
    left: -4px;
    width: 8px;
    cursor: col-resize;
    z-index: 5;
    outline: none;
  }
  .ai-panel.left .resize-edge {
    left: auto;
    right: -4px;
  }
  .resize-edge::after {
    content: '';
    position: absolute;
    top: 0;
    bottom: 0;
    left: 3px;
    width: 2px;
    background: transparent;
    transition: background-color var(--dur-fast) var(--ease);
  }
  .resize-edge:hover::after,
  .resize-edge:focus-visible::after,
  .ai-panel.dragging .resize-edge::after {
    background: var(--accent);
  }

  .panel-head {
    flex: none;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 8px 10px;
    border-bottom: 1px solid var(--hairline);
    background: var(--bg-sidebar);
  }
  .head-switcher {
    min-width: 0;
    overflow-x: auto;
    scrollbar-width: none;
  }
  .head-switcher :global(.segmented button) {
    padding: 0 9px;
    font-size: var(--fs-footnote);
  }
  .head-actions {
    display: flex;
    align-items: center;
    gap: 2px;
    flex: none;
  }

  .panel-body {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    background: var(--bg);
  }

  .panel-empty {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    padding: 24px;
    text-align: center;
    color: var(--text-2);
  }
  .panel-empty p {
    margin: 0;
    max-width: 260px;
    font-size: var(--fs-ui);
    line-height: 1.45;
  }
  .web-body {
    position: relative;
  }
</style>
