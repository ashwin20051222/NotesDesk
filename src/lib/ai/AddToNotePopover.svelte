<script lang="ts">
  import { onMount } from 'svelte';
  import Icon from '../components/Icon.svelte';
  import Segmented from '../ui/Segmented.svelte';
  import { activeEditor } from '../editor/active.svelte';
  import { t } from '../i18n';
  import { prefs } from '../prefs.svelte';
  import { aiState } from './ai.svelte';
  import { executeInsert } from './insert';
  import RichContent from './RichContent.svelte';
  import type { InsertDestination, PendingInsertRequest } from './types';

  let {
    request,
    onClose,
    onInserted,
  }: {
    request: PendingInsertRequest;
    onClose: () => void;
    onInserted?: (messageId?: string) => void;
  } = $props();

  let dest = $state<InsertDestination>(prefs.aiInsertDest);
  let checkedKeys = $state<Set<string>>(new Set());
  let inserting = $state(false);
  let errorMsg = $state('');
  let dialogEl: HTMLDivElement | undefined = $state();

  $effect(() => {
    checkedKeys = new Set(request.images.map((i) => i.key));
    errorMsg = '';
  });

  const destOptions: { value: InsertDestination; label: string }[] = [
    { value: 'cursor', label: t('ai.settings.destCursor') },
    { value: 'end', label: t('ai.settings.destEnd') },
    { value: 'replace', label: t('ai.settings.destReplace') },
  ];

  const targetTitle = $derived(activeEditor.targetTitle());
  const hasEditorSel = $derived(activeEditor.hasSelection());

  onMount(() => {
    aiState.popoverOpen = true;
    dialogEl?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !inserting) {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener('keydown', onKey, true);
    return () => {
      aiState.popoverOpen = false;
      window.removeEventListener('keydown', onKey, true);
    };
  });

  function toggleImage(key: string) {
    const next = new Set(checkedKeys);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    checkedKeys = next;
  }

  function changeDest(next: InsertDestination) {
    dest = next;
    prefs.aiInsertDest = next;
  }

  async function confirmInsert() {
    if (inserting) return;
    inserting = true;
    errorMsg = '';
    try {
      const effectiveDest: InsertDestination = dest === 'replace' && !hasEditorSel ? 'cursor' : dest;
      await executeInsert(request, effectiveDest, checkedKeys);
      onInserted?.(request.messageId);
      onClose();
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    } finally {
      inserting = false;
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="backdrop" onclick={() => !inserting && onClose()}>
  <div
    bind:this={dialogEl}
    class="insert-dialog"
    role="dialog"
    aria-modal="true"
    aria-labelledby="ai-insert-title"
    tabindex="-1"
    onclick={(e) => e.stopPropagation()}
  >
    <header class="dlg-head">
      <div class="dlg-title-wrap">
        <div class="dlg-title-top">
          <h3 id="ai-insert-title">{t('ai.insert.title')}</h3>
          {#if request.sourceLabel}
            <span class="dlg-source">{t('ai.insert.fromSource', { source: request.sourceLabel })}</span>
          {/if}
        </div>
        <span class="dlg-target">{t('ai.insert.targetNote', { title: targetTitle })}</span>
      </div>
      <button
        class="icon-btn"
        type="button"
        disabled={inserting}
        aria-label={t('ai.insert.cancelBtn')}
        onclick={onClose}
      >
        <Icon name="x" size={16} />
      </button>
    </header>

    <div class="dlg-body">
      {#if request.markdown.trim()}
        <div class="preview-box">
          <RichContent text={request.markdown} />
        </div>
      {/if}

      {#if request.images.length > 0}
        <div class="img-section">
          <div class="img-head-row">
            <div class="img-heading">
              {t('ai.insert.imagesHeading')} ({checkedKeys.size}/{request.images.length})
            </div>
            {#if request.images.length > 1}
              <div class="img-bulk-btns">
                <button
                  type="button"
                  class="mini-link-btn"
                  disabled={inserting}
                  onclick={() => (checkedKeys = new Set(request.images.map((i) => i.key)))}
                >
                  {t('ai.insert.selectAllImages')}
                </button>
                <button
                  type="button"
                  class="mini-link-btn"
                  disabled={inserting}
                  onclick={() => (checkedKeys = new Set())}
                >
                  {t('ai.insert.clearImages')}
                </button>
              </div>
            {/if}
          </div>
          <p class="img-note">{t('ai.insert.imagesNote')}</p>
          <div class="img-checks" class:img-grid={request.images.length > 1}>
            {#each request.images as img (img.key)}
              <label class="img-check-row" class:checked={checkedKeys.has(img.key)}>
                <input
                  type="checkbox"
                  checked={checkedKeys.has(img.key)}
                  disabled={inserting}
                  onchange={() => toggleImage(img.key)}
                />
                <img src={img.src} alt={img.alt} />
                <span class="img-name">{img.alt || 'Image'}</span>
              </label>
            {/each}
          </div>
        </div>
      {/if}

      <div class="dest-row">
        <span class="dest-label">{t('ai.insert.destination')}</span>
        <Segmented
          options={destOptions}
          value={dest}
          onchange={changeDest}
          label={t('ai.insert.destination')}
        />
      </div>

      {#if dest === 'replace' && !hasEditorSel}
        <p class="hint-line">{t('ai.insert.noSelectionHint')}</p>
      {/if}

      {#if errorMsg}
        <p class="err-box">{errorMsg}</p>
      {/if}
    </div>

    <footer class="dlg-foot">
      <button class="btn raised" type="button" disabled={inserting} onclick={onClose}>
        {t('ai.insert.cancelBtn')}
      </button>
      <button class="btn primary" type="button" disabled={inserting} onclick={() => void confirmInsert()}>
        <Icon name={inserting ? 'sparkle' : 'check'} size={14} />
        {inserting ? t('ai.insert.importing') : t('ai.insert.insertBtn')}
      </button>
    </footer>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 75;
    display: grid;
    place-items: center;
    padding: 20px;
    background: var(--scrim);
  }
  .insert-dialog {
    width: min(540px, 100%);
    max-height: min(640px, 88vh);
    display: flex;
    flex-direction: column;
    border-radius: var(--r-lg);
    background: var(--bg-elevated);
    border: 1px solid var(--separator);
    box-shadow: var(--shadow-modal);
    overflow: hidden;
  }
  .dlg-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 12px;
    padding: 14px 16px 10px;
    border-bottom: 1px solid var(--hairline);
  }
  .dlg-title-wrap {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .dlg-title-top {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .dlg-source {
    font-size: 11px;
    font-weight: var(--fw-550);
    color: var(--accent);
    background: color-mix(in srgb, var(--accent) 12%, transparent);
    padding: 1px 7px;
    border-radius: 999px;
    white-space: nowrap;
  }
  .dlg-head h3 {
    margin: 0;
    font-size: var(--fs-callout);
    font-weight: var(--fw-600);
  }
  .dlg-target {
    font-size: var(--fs-caption);
    color: var(--text-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dlg-body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 14px 16px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .preview-box {
    max-height: 260px;
    overflow-y: auto;
    padding: 10px 12px;
    border-radius: var(--r-md);
    border: 1px solid var(--hairline);
    background: var(--bg);
  }
  .img-section {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .img-head-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .img-heading {
    font-size: var(--fs-footnote);
    font-weight: var(--fw-600);
    color: var(--text);
  }
  .img-bulk-btns {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .mini-link-btn {
    border: none;
    background: none;
    padding: 2px 4px;
    font-size: var(--fs-caption);
    font-weight: var(--fw-550);
    color: var(--accent);
    cursor: pointer;
    border-radius: 4px;
  }
  .mini-link-btn:hover {
    background: color-mix(in srgb, var(--accent) 12%, transparent);
  }
  .img-note {
    margin: 0;
    font-size: var(--fs-caption);
    color: var(--text-3);
  }
  .img-checks {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .img-checks.img-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(145px, 1fr));
    gap: 8px;
    max-height: 220px;
    overflow-y: auto;
  }
  .img-check-row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 8px;
    border-radius: var(--r-sm);
    border: 1px solid var(--hairline);
    background: var(--bg);
    cursor: pointer;
  }
  .img-check-row.checked {
    border-color: color-mix(in srgb, var(--accent) 45%, var(--hairline));
  }
  .img-grid .img-check-row {
    flex-direction: column;
    align-items: stretch;
    gap: 6px;
  }
  .img-check-row img {
    width: 44px;
    height: 44px;
    border-radius: var(--r-sm);
    object-fit: cover;
    flex: none;
  }
  .img-grid .img-check-row img {
    width: 100%;
    height: 84px;
    object-fit: contain;
    background: var(--bg-sidebar);
  }
  .img-name {
    font-size: var(--fs-footnote);
    color: var(--text-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dest-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }
  .dest-label {
    font-size: var(--fs-footnote);
    font-weight: var(--fw-550);
    color: var(--text-2);
  }
  .hint-line {
    margin: 0;
    font-size: var(--fs-caption);
    color: var(--text-3);
  }
  .err-box {
    margin: 0;
    padding: 8px 10px;
    border-radius: var(--r-sm);
    background: color-mix(in oklab, var(--c-red) 12%, transparent);
    color: var(--c-red);
    font-size: var(--fs-footnote);
  }
  .dlg-foot {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
    padding: 10px 16px 14px;
    border-top: 1px solid var(--hairline);
    background: var(--bg-sidebar);
  }
</style>
