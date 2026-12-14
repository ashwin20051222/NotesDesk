<script lang="ts">
  import { onMount } from 'svelte';
  import Icon from '../components/Icon.svelte';
  import { api } from '../api';
  import { t } from '../i18n';
  import { aiState } from './ai.svelte';
  import { formatBrowserTabTitle, parseYouTubeVideoId } from './browserTabs';
  import type { WebPipState } from './types';

  let { pipState }: { pipState: WebPipState } = $props();

  const MIN_W = 280;
  const MIN_H = 180;
  const DEFAULT_W = 460;
  const DEFAULT_H = 290;

  let width = $state(DEFAULT_W);
  let height = $state(DEFAULT_H);
  let left = $state(24);
  let top = $state(24);
  let dragging = $state(false);
  let resizing = $state(false);
  let playing = $state(true);
  let elapsedSec = $state(42);

  const ytId = $derived(pipState.url ? parseYouTubeVideoId(pipState.url) : null);
  const displayTitle = $derived(
    formatBrowserTabTitle(pipState.url ?? '', pipState.title ?? null),
  );

  function clampPosition(nextLeft: number, nextTop: number, w = width, h = height) {
    const vw = typeof window !== 'undefined' ? window.innerWidth : 1280;
    const vh = typeof window !== 'undefined' ? window.innerHeight : 800;
    left = Math.max(8, Math.min(Math.max(8, vw - w - 8), Math.round(nextLeft)));
    top = Math.max(8, Math.min(Math.max(8, vh - h - 8), Math.round(nextTop)));
  }

  function applyPreset(w: number, h: number) {
    const vw = typeof window !== 'undefined' ? window.innerWidth : 1280;
    const vh = typeof window !== 'undefined' ? window.innerHeight : 800;
    width = Math.max(MIN_W, Math.min(vw - 16, w));
    height = Math.max(MIN_H, Math.min(vh - 16, h));
    clampPosition(left, top, width, height);
  }

  function startDrag(e: PointerEvent) {
    if (e.button !== 0) return;
    if ((e.target as HTMLElement | null)?.closest('button')) return;
    e.preventDefault();
    dragging = true;
    const startX = e.clientX;
    const startY = e.clientY;
    const startLeft = left;
    const startTop = top;
    const onMove = (ev: PointerEvent) => {
      clampPosition(startLeft + (ev.clientX - startX), startTop + (ev.clientY - startY));
    };
    const onUp = () => {
      dragging = false;
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      window.removeEventListener('pointercancel', onUp);
    };
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
    window.addEventListener('pointercancel', onUp);
  }

  function startResize(e: PointerEvent) {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    resizing = true;
    const startX = e.clientX;
    const startY = e.clientY;
    const startW = width;
    const startH = height;
    const vw = typeof window !== 'undefined' ? window.innerWidth : 1280;
    const vh = typeof window !== 'undefined' ? window.innerHeight : 800;
    const onMove = (ev: PointerEvent) => {
      const maxW = Math.max(MIN_W, vw - left - 8);
      const maxH = Math.max(MIN_H, vh - top - 8);
      width = Math.max(MIN_W, Math.min(maxW, Math.round(startW + (ev.clientX - startX))));
      height = Math.max(MIN_H, Math.min(maxH, Math.round(startH + (ev.clientY - startY))));
    };
    const onUp = () => {
      resizing = false;
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      window.removeEventListener('pointercancel', onUp);
    };
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
    window.addEventListener('pointercancel', onUp);
  }

  function toggleAlwaysOnTop() {
    const next: WebPipState = {
      ...pipState,
      alwaysOnTop: !pipState.alwaysOnTop,
    };
    aiState.setPipState(next);
    window.dispatchEvent(new CustomEvent('td:mock-web-pip-state', { detail: next }));
  }

  async function returnToPanel() {
    if (!pipState.provider) return;
    await api.aiWebSetPip(pipState.provider, false).catch(() => {});
  }

  function formatTime(sec: number): string {
    const m = Math.floor(sec / 60);
    const s = sec % 60;
    return `${m}:${String(s).padStart(2, '0')}`;
  }

  onMount(() => {
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    width = Math.min(DEFAULT_W, Math.max(MIN_W, vw - 32));
    height = Math.min(DEFAULT_H, Math.max(MIN_H, vh - 32));
    clampPosition(vw - width - 24, vh - height - 24, width, height);

    const timer = setInterval(() => {
      if (playing && ytId) {
        elapsedSec = (elapsedSec + 1) % 213;
      }
    }, 1000);
    return () => clearInterval(timer);
  });
</script>

<div
  class="pip-window"
  class:dragging
  class:resizing
  class:pinned={pipState.alwaysOnTop}
  data-testid="pip-mock-window"
  data-always-on-top={pipState.alwaysOnTop ? 'true' : 'false'}
  role="dialog"
  aria-label={t('ai.pip.windowLabel')}
  style:left="{left}px"
  style:top="{top}px"
  style:width="{width}px"
  style:height="{height}px"
  style:z-index={pipState.alwaysOnTop ? 220 : 120}
>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <header class="pip-header" data-testid="pip-drag-handle" onpointerdown={startDrag}>
    <div class="pip-title-wrap">
      <Icon name="pip" size={13} />
      <span class="pip-title">{displayTitle}</span>
    </div>
    <div class="pip-controls">
      <div class="pip-presets" role="group" aria-label={t('ai.pip.sizePresets')}>
        <button type="button" class="preset-btn" onclick={() => applyPreset(320, 200)}>S</button>
        <button type="button" class="preset-btn" onclick={() => applyPreset(460, 290)}>M</button>
        <button type="button" class="preset-btn" onclick={() => applyPreset(620, 390)}>L</button>
      </div>
      <button
        type="button"
        class="icon-btn pip-pin-btn"
        class:active={pipState.alwaysOnTop}
        aria-pressed={pipState.alwaysOnTop}
        aria-label={t('ai.pip.alwaysOnTop')}
        data-tip={t('ai.pip.alwaysOnTop')}
        onclick={toggleAlwaysOnTop}
      >
        <Icon name={pipState.alwaysOnTop ? 'pin' : 'pin-off'} size={13} />
      </button>
      <button
        type="button"
        class="btn small raised pip-return-btn"
        onclick={() => void returnToPanel()}
      >
        {t('ai.pip.returnToPanel')}
      </button>
      <button
        type="button"
        class="icon-btn"
        aria-label={t('ai.pip.close')}
        data-tip={t('ai.pip.close')}
        onclick={() => void returnToPanel()}
      >
        <Icon name="x" size={13} />
      </button>
    </div>
  </header>

  <div class="pip-body">
    {#if ytId}
      <div class="yt-pip-player" data-yt-id={ytId}>
        <div class="yt-stage">
          <div class="yt-badge">YouTube PiP · {ytId}</div>
          <div class="yt-video-title">{displayTitle}</div>
          <button
            type="button"
            class="yt-play-toggle"
            onclick={() => (playing = !playing)}
            aria-label={playing ? 'Pause' : 'Play'}
          >
            {playing ? '❚❚ Playing' : '▶ Paused'}
          </button>
        </div>
        <div class="yt-bar">
          <div class="yt-progress" style:width="{Math.round((elapsedSec / 213) * 100)}%"></div>
          <span class="yt-time">{formatTime(elapsedSec)} / 3:33</span>
        </div>
      </div>
    {:else}
      <div class="web-pip-preview">
        <Icon name="globe" size={20} />
        <div class="web-pip-host">{displayTitle}</div>
        {#if pipState.url}
          <div class="web-pip-url">{pipState.url}</div>
        {/if}
      </div>
    {/if}
  </div>

  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
  <div
    class="pip-resize-handle"
    data-testid="pip-resize-handle"
    role="separator"
    aria-label={t('ai.pip.resizeHandle')}
    tabindex="0"
    onpointerdown={startResize}
  ></div>
</div>

<style>
  .pip-window {
    position: fixed;
    display: flex;
    flex-direction: column;
    background: var(--bg);
    border: 1px solid var(--separator);
    border-radius: 10px;
    box-shadow: var(--shadow-modal);
    overflow: hidden;
  }
  .pip-window.dragging,
  .pip-window.resizing {
    user-select: none;
  }
  .pip-header {
    flex: none;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    padding: 5px 8px;
    background: var(--bg-sidebar);
    border-bottom: 1px solid var(--hairline);
    cursor: grab;
  }
  .pip-window.dragging .pip-header {
    cursor: grabbing;
  }
  .pip-title-wrap {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    color: var(--text);
    font-size: var(--fs-caption);
    font-weight: var(--fw-550);
  }
  .pip-title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pip-controls {
    display: flex;
    align-items: center;
    gap: 4px;
    flex: none;
  }
  .pip-presets {
    display: inline-flex;
    align-items: center;
    gap: 2px;
  }
  .preset-btn {
    border: 1px solid var(--hairline);
    background: var(--bg);
    color: var(--text-2);
    border-radius: 4px;
    padding: 1px 5px;
    font-size: 10px;
    font-weight: var(--fw-600);
    cursor: pointer;
  }
  .preset-btn:hover {
    color: var(--text);
    background: var(--fill-2);
  }
  .pip-pin-btn.active {
    color: var(--accent);
  }
  .pip-return-btn {
    font-size: 11px;
    padding: 2px 7px;
  }
  .pip-body {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    background: #0f1115;
    color: #f4f5f7;
  }
  .yt-pip-player {
    flex: 1;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    padding: 12px;
    background: radial-gradient(circle at 30% 25%, #2a1820 0%, #101218 70%);
  }
  .yt-stage {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 8px;
  }
  .yt-badge {
    display: inline-flex;
    align-items: center;
    padding: 2px 7px;
    border-radius: 999px;
    background: rgba(255, 59, 48, 0.2);
    color: #ff8a80;
    font-size: 10.5px;
    font-weight: 600;
  }
  .yt-video-title {
    font-size: 13px;
    font-weight: 600;
    line-height: 1.3;
    color: #ffffff;
  }
  .yt-play-toggle {
    border: 1px solid rgba(255, 255, 255, 0.22);
    background: rgba(255, 255, 255, 0.12);
    color: #ffffff;
    border-radius: 6px;
    padding: 4px 10px;
    font-size: 11.5px;
    cursor: pointer;
  }
  .yt-bar {
    position: relative;
    height: 18px;
    display: flex;
    align-items: center;
    justify-content: flex-end;
    background: rgba(255, 255, 255, 0.12);
    border-radius: 4px;
    overflow: hidden;
    padding: 0 6px;
  }
  .yt-progress {
    position: absolute;
    left: 0;
    top: 0;
    bottom: 0;
    background: #ef4444;
    opacity: 0.85;
  }
  .yt-time {
    position: relative;
    z-index: 1;
    font-size: 10.5px;
    font-variant-numeric: tabular-nums;
    color: #ffffff;
  }
  .web-pip-preview {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 16px;
    text-align: center;
    background: var(--bg);
    color: var(--text-2);
  }
  .web-pip-host {
    font-size: var(--fs-ui);
    font-weight: var(--fw-550);
    color: var(--text);
  }
  .web-pip-url {
    font-size: var(--fs-caption);
    color: var(--text-3);
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pip-resize-handle {
    position: absolute;
    right: 0;
    bottom: 0;
    width: 16px;
    height: 16px;
    cursor: nwse-resize;
    z-index: 3;
  }
  .pip-resize-handle::after {
    content: '';
    position: absolute;
    right: 4px;
    bottom: 4px;
    width: 7px;
    height: 7px;
    border-right: 2px solid var(--text-3);
    border-bottom: 2px solid var(--text-3);
    opacity: 0.7;
  }
</style>
