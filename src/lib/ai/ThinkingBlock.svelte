<script lang="ts">
  import Icon from '../components/Icon.svelte';
  import { t } from '../i18n';

  let {
    text,
    streaming = false,
  }: {
    text: string;
    streaming?: boolean;
  } = $props();

  let expanded = $state(false);
</script>

{#if text.trim().length > 0 || streaming}
  <div class="thinking-wrap">
    <button
      class="thinking-toggle"
      type="button"
      aria-expanded={expanded}
      onclick={() => (expanded = !expanded)}
    >
      <Icon name={expanded ? 'chevron-down' : 'chevron-right'} size={12} />
      <Icon name="sparkle" size={12} />
      <span>{streaming && !expanded ? t('ai.chat.thinkingInProgress') : t('ai.chat.thoughtProcess')}</span>
    </button>
    {#if expanded && text.trim().length > 0}
      <div class="thinking-body" role="region" aria-label={t('ai.chat.thoughtProcess')}>
        <pre>{text}</pre>
      </div>
    {/if}
  </div>
{/if}

<style>
  .thinking-wrap {
    margin: 2px 0 4px;
    border-radius: var(--r-sm);
    border: 1px solid var(--hairline);
    background: color-mix(in srgb, var(--fill) 55%, transparent);
    overflow: hidden;
  }
  .thinking-toggle {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 5px;
    padding: 5px 8px;
    font-size: var(--fs-caption);
    color: var(--text-2);
    text-align: left;
  }
  .thinking-toggle:hover {
    background: var(--fill);
    color: var(--text);
  }
  .thinking-body {
    max-height: 180px;
    overflow-y: auto;
    padding: 6px 10px 8px;
    border-top: 1px solid var(--hairline);
  }
  .thinking-body pre {
    margin: 0;
    font-family: var(--font-mono);
    font-size: 11px;
    line-height: 1.45;
    color: var(--text-3);
    white-space: pre-wrap;
    word-break: break-word;
  }
</style>

