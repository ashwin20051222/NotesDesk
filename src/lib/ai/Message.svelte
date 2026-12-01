<script lang="ts">
  import Icon from '../components/Icon.svelte';
  import { fileUrl } from '../api';
  import { t } from '../i18n';
  import { ui } from '../ui.svelte';
  import RichContent from './RichContent.svelte';
  import ThinkingBlock from './ThinkingBlock.svelte';
  import { compactModelLabel, effortLabel } from './modelCapabilities';
  import type { AiImageRecord, AiMessageRecord } from './types';

  let {
    message,
    streaming = false,
    thinkingStreaming = false,
    onRegenerate,
    onAddToNote,
    onAddSelection,
    onAddImage,
  }: {
    message: AiMessageRecord;
    streaming?: boolean;
    thinkingStreaming?: boolean;
    onRegenerate?: () => void;
    onAddToNote?: (msg: AiMessageRecord) => void;
    onAddSelection?: (msg: AiMessageRecord, selection: string) => void;
    onAddImage?: (img: { src: string; alt: string; recordId?: string }) => void;
  } = $props();

  let bodyEl: HTMLDivElement | undefined = $state();
  let selectedText = $state('');
  let copied = $state(false);

  const isUser = $derived(message.role === 'user');
  const hasContent = $derived(message.content.trim().length > 0 || message.images.length > 0);

  function imageSrc(img: AiImageRecord): string {
    return img.stored ? fileUrl(img.stored) : img.dataUrl;
  }

  function updateSelection() {
    if (!bodyEl || isUser) {
      selectedText = '';
      return;
    }
    const sel = window.getSelection();
    if (!sel || sel.isCollapsed || !sel.rangeCount) {
      selectedText = '';
      return;
    }
    const range = sel.getRangeAt(0);
    if (bodyEl.contains(range.commonAncestorContainer)) {
      selectedText = sel.toString().trim();
    } else {
      selectedText = '';
    }
  }

  async function copyMessage() {
    try {
      await navigator.clipboard.writeText(message.content);
      copied = true;
      setTimeout(() => (copied = false), 1500);
    } catch (e) {
      ui.error(e);
    }
  }
</script>

<article class="msg" class:user={isUser} class:assistant={!isUser}>
  <div class="msg-meta">
    <span class="role-label">
      {#if isUser}
        {t('ai.chat.you')}
      {:else}
        {message.model ? compactModelLabel(message.model) : message.provider}
        {#if message.effort && message.effort !== 'auto'}
          <span class="effort-meta"> · {effortLabel(message.effort)}</span>
        {/if}
      {/if}
    </span>
    {#if !isUser && message.addedToNote}
      <span class="added-badge">
        <Icon name="check" size={11} />
        {t('ai.chat.addedBadge')}
      </span>
    {/if}
  </div>

  {#if !isUser && ((message.reasoning && message.reasoning.trim().length > 0) || thinkingStreaming)}
    <ThinkingBlock text={message.reasoning ?? ''} streaming={thinkingStreaming} />
  {/if}

  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="msg-body" bind:this={bodyEl} onmouseup={updateSelection} onkeyup={updateSelection}>
    {#if isUser}
      {#if message.content}
        <p class="user-text">{message.content}</p>
      {/if}
    {:else if message.content}
      <RichContent
        text={message.content}
        onAddImage={onAddImage ? (img) => onAddImage(img) : undefined}
      />
    {:else if streaming}
      <span class="typing-dots" aria-hidden="true"><span></span><span></span><span></span></span>
    {/if}

    {#if message.images.length > 0}
      <div class="msg-images">
        {#each message.images as img (img.id)}
          <div class="msg-img-card">
            <img src={imageSrc(img)} alt={img.alt || 'AI image'} loading="lazy" />
            {#if !isUser && onAddImage}
              <button
                class="img-add-btn"
                type="button"
                onclick={() => onAddImage({ src: imageSrc(img), alt: img.alt, recordId: img.id })}
              >
                <Icon name="plus" size={11} />
                {t('ai.chat.addImage')}
              </button>
            {/if}
          </div>
        {/each}
      </div>
    {/if}

    {#if message.error}
      <p class="msg-error">{message.error}</p>
    {/if}
  </div>

  {#if !streaming && hasContent}
    <div class="msg-actions" class:has-selection={selectedText.length > 0}>
      {#if !isUser && onAddToNote}
        <button class="btn small primary add-btn" type="button" onclick={() => onAddToNote(message)}>
          <Icon name={message.addedToNote ? 'check' : 'plus'} size={12} />
          {t('ai.chat.addToNote')}
        </button>
      {/if}
      {#if !isUser && selectedText && onAddSelection}
        <button
          class="btn small raised"
          type="button"
          onclick={() => onAddSelection(message, selectedText)}
        >
          {t('ai.chat.addSelection')}
        </button>
      {/if}
      {#if message.content}
        <button class="icon-btn" type="button" data-tip={copied ? t('ai.chat.copied') : t('ai.chat.copy')} onclick={() => void copyMessage()}>
          <Icon name={copied ? 'check' : 'copy'} size={13} />
        </button>
      {/if}
      {#if !isUser && onRegenerate}
        <button class="icon-btn" type="button" data-tip={t('ai.chat.regenerate')} onclick={onRegenerate}>
          <Icon name="restore" size={13} />
        </button>
      {/if}
    </div>
  {/if}
</article>

<style>
  .msg {
    display: flex;
    flex-direction: column;
    gap: 5px;
    padding: 9px 11px;
    border-radius: var(--r-md);
    border: 1px solid transparent;
  }
  .msg.user {
    background: color-mix(in srgb, var(--accent) 9%, var(--bg));
    border-color: var(--hairline);
    align-self: flex-end;
    max-width: 92%;
  }
  .msg.assistant {
    background: var(--bg);
    border-color: var(--hairline);
  }
  .msg-meta {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-size: 11px;
    color: var(--text-3);
  }
  .role-label {
    font-weight: var(--fw-550);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .effort-meta {
    font-weight: var(--fw-400);
    color: var(--text-3);
  }
  .added-badge {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    padding: 1px 6px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--accent) 11%, var(--bg));
    color: var(--accent);
    font-weight: var(--fw-550);
  }
  .user-text {
    margin: 0;
    font-size: var(--fs-callout);
    line-height: 1.5;
    white-space: pre-wrap;
    word-break: break-word;
  }
  .msg-images {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 6px;
  }
  .msg-img-card {
    position: relative;
    display: inline-flex;
    flex-direction: column;
    border-radius: var(--r-sm);
    overflow: hidden;
    border: 1px solid var(--hairline);
    background: var(--bg-elevated);
  }
  .msg-img-card img {
    display: block;
    max-width: 220px;
    max-height: 180px;
    object-fit: contain;
  }
  .img-add-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 4px;
    padding: 4px 8px;
    border-top: 1px solid var(--hairline);
    font-size: var(--fs-caption);
    color: var(--text);
    background: var(--fill);
  }
  .img-add-btn:hover {
    background: var(--fill-2);
  }
  .msg-error {
    margin: 6px 0 0;
    padding: 6px 8px;
    border-radius: var(--r-sm);
    background: color-mix(in oklab, var(--c-red) 12%, transparent);
    color: var(--c-red);
    font-size: var(--fs-footnote);
  }
  .msg-actions {
    display: flex;
    align-items: center;
    gap: 4px;
    margin-top: 2px;
    opacity: 0.78;
    transition: opacity var(--dur-fast) var(--ease-out);
  }
  .msg:hover .msg-actions,
  .msg:focus-within .msg-actions,
  .msg-actions.has-selection {
    opacity: 1;
  }
  .add-btn {
    padding: 3px 9px;
    font-size: var(--fs-caption);
  }
  .typing-dots {
    display: inline-flex;
    gap: 4px;
    padding: 6px 2px;
  }
  .typing-dots span {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--text-3);
    animation: ai-pulse 1s infinite ease-in-out;
  }
  .typing-dots span:nth-child(2) {
    animation-delay: 0.15s;
  }
  .typing-dots span:nth-child(3) {
    animation-delay: 0.3s;
  }
  @keyframes ai-pulse {
    0%, 80%, 100% { opacity: 0.3; transform: scale(0.85); }
    40% { opacity: 1; transform: scale(1); }
  }
</style>
