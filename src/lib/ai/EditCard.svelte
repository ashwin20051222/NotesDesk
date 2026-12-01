<script lang="ts">
  import Icon from '../components/Icon.svelte';
  import { t } from '../i18n';
  import type { EditPlan, PlannedEditOp } from './noteEdit';

  let {
    plan,
    applied = false,
    appliedCount = 0,
    canUndo = false,
    readonlyNote = false,
    onToggleOp,
    onApply,
    onDismiss,
    onUndo,
  }: {
    plan: EditPlan;
    applied?: boolean;
    appliedCount?: number;
    canUndo?: boolean;
    readonlyNote?: boolean;
    onToggleOp: (index: number) => void;
    onApply: () => void;
    onDismiss: () => void;
    onUndo: () => void;
  } = $props();

  const selectedCount = $derived(plan.ops.filter((o) => o.valid && o.selected).length);

  function opBadgeLabel(op: PlannedEditOp): string {
    switch (op.op) {
      case 'replace':
        return t('ai.edit.opReplace', { target: op.target ?? '' });
      case 'insert_after':
        return t('ai.edit.opInsertAfter', { target: op.target ?? '' });
      case 'insert_before':
        return t('ai.edit.opInsertBefore', { target: op.target ?? '' });
      case 'delete':
        return t('ai.edit.opDelete', { target: op.target ?? '' });
      case 'append':
        return t('ai.edit.opAppend');
      case 'replace_range':
        return t('ai.edit.opRange', { from: op.fromBlock ?? '', to: op.toBlock ?? '' });
      case 'set_heading':
        return t('ai.edit.opHeading', { target: op.target ?? '' });
    }
  }

  function snippet(s: string): string {
    const clean = s.replace(/\s+/g, ' ').trim();
    return clean.length > 140 ? `${clean.slice(0, 137)}…` : clean;
  }
</script>

<div class="edit-card" data-testid="ai-edit-card">
  <header class="ec-head">
    <div class="ec-title-row">
      <Icon name="sparkle" size={14} />
      <span class="ec-title">{plan.summary || t('ai.edit.cardTitle')}</span>
    </div>
    <span class="ec-counts">
      {#if applied}
        {t('ai.edit.appliedBadge', { count: appliedCount })}
      {:else}
        {t('ai.edit.opsCount', { valid: selectedCount, total: plan.ops.length })}
      {/if}
    </span>
  </header>

  {#if plan.truncated}
    <p class="ec-warn">{t('ai.edit.truncatedWarn')}</p>
  {/if}
  {#if plan.parseErrors.length > 0 && plan.ops.length === 0}
    <p class="ec-warn">{plan.parseErrors[0]}</p>
  {/if}
  {#if readonlyNote}
    <p class="ec-warn">{t('ai.edit.readOnlyWarn')}</p>
  {/if}

  {#if plan.ops.length > 0}
    <div class="ec-ops">
      {#each plan.ops as op (op.index)}
        <label class="ec-op" class:invalid={!op.valid} class:unchecked={!op.selected}>
          <input
            type="checkbox"
            checked={op.selected}
            disabled={!op.valid || applied}
            onchange={() => onToggleOp(op.index)}
          />
          <div class="ec-op-body">
            <div class="ec-op-top">
              <span class="ec-op-badge kind-{op.op}">{opBadgeLabel(op)}</span>
              {#if op.reason}
                <span class="ec-op-reason">{op.reason}</span>
              {/if}
            </div>
            {#if op.error}
              <p class="ec-op-err">{op.error}</p>
            {:else}
              {#if op.beforeText}
                <div class="ec-diff del">− {snippet(op.beforeText)}</div>
              {/if}
              {#if op.afterMarkdown}
                <div class="ec-diff add">+ {snippet(op.afterMarkdown)}</div>
              {/if}
            {/if}
          </div>
        </label>
      {/each}
    </div>
  {/if}

  <footer class="ec-foot">
    {#if applied}
      {#if canUndo}
        <button class="btn small raised" type="button" onclick={onUndo}>
          <Icon name="undo" size={12} />
          {t('ai.edit.undoBtn')}
        </button>
      {/if}
      <button class="btn small raised" type="button" onclick={onDismiss}>
        {t('ai.edit.dismissBtn')}
      </button>
    {:else}
      <button class="btn small raised" type="button" onclick={onDismiss}>
        {t('ai.edit.dismissBtn')}
      </button>
      <button
        class="btn small primary"
        type="button"
        disabled={selectedCount === 0 || readonlyNote}
        onclick={onApply}
      >
        <Icon name="check" size={12} />
        {selectedCount === plan.ops.length && selectedCount > 0
          ? t('ai.edit.applyBtn')
          : t('ai.edit.applySelectedBtn', { count: selectedCount })}
      </button>
    {/if}
  </footer>
</div>

<style>
  .edit-card {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 11px;
    border-radius: var(--r-md);
    border: 1px solid color-mix(in srgb, var(--accent) 30%, var(--hairline));
    background: var(--bg-elevated);
  }
  .ec-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 8px;
  }
  .ec-title-row {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    color: var(--text);
    font-size: var(--fs-footnote);
    font-weight: var(--fw-600);
  }
  .ec-title {
    overflow-wrap: anywhere;
  }
  .ec-counts {
    flex: none;
    font-size: 11px;
    font-weight: var(--fw-550);
    color: var(--accent);
    background: color-mix(in srgb, var(--accent) 12%, transparent);
    padding: 1px 7px;
    border-radius: 999px;
  }
  .ec-warn {
    margin: 0;
    padding: 6px 8px;
    border-radius: var(--r-sm);
    background: color-mix(in oklab, var(--c-amber) 14%, transparent);
    color: var(--text);
    font-size: 11.5px;
    line-height: 1.35;
  }
  .ec-ops {
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: 220px;
    overflow-y: auto;
  }
  .ec-op {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    padding: 6px 8px;
    border-radius: var(--r-sm);
    border: 1px solid var(--hairline);
    background: var(--bg);
    cursor: pointer;
  }
  .ec-op.invalid {
    border-color: color-mix(in oklab, var(--c-red) 35%, var(--hairline));
    opacity: 0.78;
  }
  .ec-op.unchecked {
    opacity: 0.65;
  }
  .ec-op input {
    margin-top: 2px;
    flex: none;
  }
  .ec-op-body {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .ec-op-top {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .ec-op-badge {
    font-size: 11px;
    font-weight: var(--fw-600);
    padding: 1px 6px;
    border-radius: 4px;
    background: var(--fill-2);
    color: var(--text-2);
  }
  .ec-op-badge.kind-delete {
    background: color-mix(in oklab, var(--c-red) 14%, transparent);
    color: var(--c-red);
  }
  .ec-op-badge.kind-insert_after,
  .ec-op-badge.kind-insert_before,
  .ec-op-badge.kind-append {
    background: color-mix(in oklab, var(--c-green) 14%, transparent);
    color: var(--c-green);
  }
  .ec-op-reason {
    font-size: 11.5px;
    color: var(--text-2);
  }
  .ec-op-err {
    margin: 0;
    font-size: 11.5px;
    color: var(--c-red);
  }
  .ec-diff {
    font-size: 11.5px;
    line-height: 1.35;
    padding: 2px 6px;
    border-radius: 4px;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .ec-diff.del {
    background: color-mix(in oklab, var(--c-red) 10%, transparent);
    color: var(--text-2);
    text-decoration: line-through;
  }
  .ec-diff.add {
    background: color-mix(in oklab, var(--c-green) 10%, transparent);
    color: var(--text);
  }
  .ec-foot {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 6px;
  }
</style>
