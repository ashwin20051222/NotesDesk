<script lang="ts">
  import { openUrl } from '@tauri-apps/plugin-opener';
  import Icon from '../components/Icon.svelte';
  import { renderMath } from '../math/katex';
  import { ui } from '../ui.svelte';
  import { t } from '../i18n';
  import { parseMarkdownBlocks, type InlineRun, type RenderBlock } from './markdownRender';
  import Self from './RichContent.svelte';

  let {
    text = '',
    blocks: presetBlocks,
    onAddImage,
  }: {
    text?: string;
    blocks?: RenderBlock[];
    onAddImage?: (img: { src: string; alt: string }) => void;
  } = $props();

  const blocks = $derived(presetBlocks ?? parseMarkdownBlocks(text));
  let copiedIndex = $state<number | null>(null);

  function katexNode(el: HTMLElement, opts: { latex: string; display: boolean }) {
    renderMath(el, opts.latex, opts.display);
    return {
      update(next: { latex: string; display: boolean }) {
        renderMath(el, next.latex, next.display);
      },
    };
  }

  async function copyCode(code: string, idx: number) {
    try {
      await navigator.clipboard.writeText(code);
      copiedIndex = idx;
      setTimeout(() => {
        if (copiedIndex === idx) copiedIndex = null;
      }, 1500);
    } catch (e) {
      ui.error(e);
    }
  }

  function openExternalLink(e: MouseEvent, href: string) {
    e.preventDefault();
    void openUrl(href).catch((err) => ui.error(err));
  }
</script>

{#snippet inlineList(runs: InlineRun[])}
  {#each runs as r, idx (idx)}
    {#if r.type === 'text'}
      {r.text}
    {:else if r.type === 'code'}
      <code>{r.text}</code>
    {:else if r.type === 'math'}
      <span class="ai-math-inline" use:katexNode={{ latex: r.latex, display: false }}></span>
    {:else if r.type === 'bold'}
      <strong>{@render inlineList(r.children)}</strong>
    {:else if r.type === 'italic'}
      <em>{@render inlineList(r.children)}</em>
    {:else if r.type === 'strike'}
      <s>{@render inlineList(r.children)}</s>
    {:else if r.type === 'highlight'}
      <mark>{@render inlineList(r.children)}</mark>
    {:else if r.type === 'link'}
      <a href={r.href} onclick={(e) => openExternalLink(e, r.href)}>{r.label}</a>
    {:else if r.type === 'image'}
      <span class="ai-inline-img-wrap">
        <img class="ai-inline-img" src={r.src} alt={r.alt} loading="lazy" />
        {#if onAddImage}
          <button class="ai-img-chip" type="button" onclick={() => onAddImage?.({ src: r.src, alt: r.alt })}>
            <Icon name="plus" size={11} />
            {t('ai.chat.addImage')}
          </button>
        {/if}
      </span>
    {/if}
  {/each}
{/snippet}

<div class="ai-rich prose">
  {#each blocks as b, i (i)}
    {#if b.type === 'heading'}
      {#if b.level === 1}
        <h1>{@render inlineList(b.runs)}</h1>
      {:else if b.level === 2}
        <h2>{@render inlineList(b.runs)}</h2>
      {:else}
        <h3>{@render inlineList(b.runs)}</h3>
      {/if}
    {:else if b.type === 'paragraph'}
      <p>{@render inlineList(b.runs)}</p>
    {:else if b.type === 'math'}
      <div class="ai-math-block" use:katexNode={{ latex: b.latex, display: true }}></div>
    {:else if b.type === 'code'}
      <div class="ai-code-block">
        <div class="ai-code-head">
          <span class="ai-code-lang">{b.language || 'text'}</span>
          <button class="ai-code-copy" type="button" onclick={() => void copyCode(b.code, i)}>
            <Icon name={copiedIndex === i ? 'check' : 'copy'} size={12} />
            <span>{copiedIndex === i ? t('ai.chat.copied') : t('ai.chat.copy')}</span>
          </button>
        </div>
        <pre><code>{b.code}</code></pre>
      </div>
    {:else if b.type === 'hr'}
      <hr />
    {:else if b.type === 'blockquote'}
      <blockquote>
        <Self blocks={b.blocks} {onAddImage} />
      </blockquote>
    {:else if b.type === 'bulletList'}
      <ul>
        {#each b.items as item, ii (ii)}
          <li>
            <p>{@render inlineList(item.runs)}</p>
            {#if item.children.length}
              <Self blocks={item.children} {onAddImage} />
            {/if}
          </li>
        {/each}
      </ul>
    {:else if b.type === 'orderedList'}
      <ol start={b.start}>
        {#each b.items as item, ii (ii)}
          <li>
            <p>{@render inlineList(item.runs)}</p>
            {#if item.children.length}
              <Self blocks={item.children} {onAddImage} />
            {/if}
          </li>
        {/each}
      </ol>
    {:else if b.type === 'taskList'}
      <ul data-type="taskList">
        {#each b.items as item, ii (ii)}
          <li data-checked={item.checked}>
            <label><input type="checkbox" checked={item.checked} disabled /></label>
            <div>
              <p>{@render inlineList(item.runs)}</p>
              {#if item.children.length}
                <Self blocks={item.children} {onAddImage} />
              {/if}
            </div>
          </li>
        {/each}
      </ul>
    {:else if b.type === 'table'}
      <div class="ai-table-scroll">
        <table>
          <thead>
            <tr>
              {#each b.headers as h, hi (hi)}
                <th style:text-align={b.aligns[hi] ?? undefined}>{@render inlineList(h)}</th>
              {/each}
            </tr>
          </thead>
          <tbody>
            {#each b.rows as row, ri (ri)}
              <tr>
                {#each row as cell, ci (ci)}
                  <td style:text-align={b.aligns[ci] ?? undefined}>{@render inlineList(cell)}</td>
                {/each}
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {:else if b.type === 'image'}
      <div class="ai-img-card">
        <img src={b.src} alt={b.alt} loading="lazy" />
        {#if b.alt || onAddImage}
          <div class="ai-img-foot">
            <span class="ai-img-alt">{b.alt}</span>
            {#if onAddImage}
              <button class="btn small raised" type="button" onclick={() => onAddImage?.({ src: b.src, alt: b.alt })}>
                <Icon name="plus" size={12} />
                {t('ai.chat.addImage')}
              </button>
            {/if}
          </div>
        {/if}
      </div>
    {:else if b.type === 'flashcard'}
      <div class="ai-fc-card">
        <div class="ai-fc-side">
          <span class="ai-fc-label">{t('blocks.flashcard.front')}</span>
          <span>{@render inlineList(b.front)}</span>
        </div>
        <div class="ai-fc-side">
          <span class="ai-fc-label">{t('blocks.flashcard.back')}</span>
          <span>{@render inlineList(b.back)}</span>
        </div>
      </div>
    {/if}
  {/each}
</div>

<style>
  .ai-rich {
    font-size: var(--fs-callout);
    line-height: 1.55;
    max-width: none;
    padding: 0;
    color: var(--text);
    word-break: break-word;
  }
  .ai-rich :global(> :first-child) {
    margin-top: 0;
  }
  .ai-rich :global(> :last-child) {
    margin-bottom: 0;
  }
  .ai-rich :global(h1) {
    font-size: 1.25em;
    margin: 0.7em 0 0.35em;
  }
  .ai-rich :global(h2) {
    font-size: 1.12em;
    margin: 0.65em 0 0.3em;
  }
  .ai-rich :global(h3) {
    font-size: 1.04em;
    margin: 0.55em 0 0.25em;
  }
  .ai-rich :global(p) {
    margin: 0.4em 0;
    padding: 0;
  }
  .ai-rich :global(ul),
  .ai-rich :global(ol) {
    margin: 0.35em 0;
    padding-left: 1.35em;
  }
  .ai-rich :global(> ul:not([data-type='taskList']) > li),
  .ai-rich :global(> ol > li) {
    margin-left: 0;
    padding-left: 0.3em;
  }
  .ai-rich :global(> ul:not([data-type='taskList']) > li::before) {
    left: -0.9em;
  }
  .ai-rich :global(> ol > li) {
    list-style: decimal;
  }
  .ai-rich :global(> ol > li::before) {
    content: none;
  }
  .ai-math-block {
    margin: 8px 0;
    padding: 8px 10px;
    border-radius: var(--r-md);
    background: var(--fill);
    overflow-x: auto;
    text-align: center;
  }
  .ai-math-inline {
    display: inline;
  }
  .ai-code-block {
    margin: 8px 0;
    border: 1px solid var(--hairline);
    border-radius: var(--r-md);
    overflow: hidden;
    background: var(--bg-elevated);
  }
  .ai-code-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 4px 10px;
    border-bottom: 1px solid var(--hairline);
    background: var(--fill);
    font-size: var(--fs-caption);
    color: var(--text-2);
  }
  .ai-code-lang {
    font-family: var(--font-mono);
    text-transform: lowercase;
  }
  .ai-code-copy {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 6px;
    border-radius: var(--r-sm);
    color: var(--text-2);
    font-size: var(--fs-caption);
  }
  .ai-code-copy:hover {
    background: var(--fill-2);
    color: var(--text);
  }
  .ai-code-block pre {
    margin: 0;
    padding: 10px 12px;
    border-radius: 0;
    background: transparent;
    overflow-x: auto;
    font-size: var(--fs-footnote);
  }
  .ai-table-scroll {
    margin: 8px 0;
    overflow-x: auto;
  }
  .ai-table-scroll table {
    width: 100%;
    border-collapse: collapse;
    font-size: var(--fs-footnote);
  }
  .ai-table-scroll th,
  .ai-table-scroll td {
    border: 1px solid var(--hairline);
    padding: 5px 8px;
    text-align: left;
  }
  .ai-table-scroll th {
    background: var(--fill);
    font-weight: var(--fw-600);
  }
  .ai-img-card,
  .ai-inline-img-wrap {
    display: inline-flex;
    flex-direction: column;
    gap: 6px;
    margin: 6px 0;
    max-width: 100%;
    border: 1px solid var(--hairline);
    border-radius: var(--r-md);
    overflow: hidden;
    background: var(--bg-elevated);
  }
  .ai-img-card img,
  .ai-inline-img {
    display: block;
    max-width: 100%;
    max-height: 260px;
    object-fit: contain;
  }
  .ai-img-foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 8px;
    border-top: 1px solid var(--hairline);
  }
  .ai-img-alt {
    font-size: var(--fs-caption);
    color: var(--text-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ai-img-chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    margin: 0 6px 6px;
    align-self: flex-end;
    padding: 2px 8px;
    border-radius: var(--r-sm);
    background: var(--fill-2);
    font-size: var(--fs-caption);
    color: var(--text);
  }
  .ai-fc-card {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
    margin: 6px 0;
    padding: 8px 10px;
    border: 1px solid var(--hairline);
    border-radius: var(--r-md);
    background: var(--bg-elevated);
    font-size: var(--fs-footnote);
  }
  .ai-fc-side {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .ai-fc-label {
    font-size: 10px;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--text-3);
    font-weight: var(--fw-600);
  }
</style>

