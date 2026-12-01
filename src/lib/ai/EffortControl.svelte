<script lang="ts">
  import { onMount } from 'svelte';
  import Icon from '../components/Icon.svelte';
  import Switch from '../ui/Switch.svelte';
  import { t } from '../i18n';
  import type { ModelCapabilityInfo } from './modelCapabilities';
  import type { EffortLevel } from './types';

  let {
    effort,
    showReasoning,
    caps,
    unsupported = false,
    disabled = false,
    onChangeEffort,
    onChangeShowReasoning,
    onReturnFocus,
  }: {
    effort: EffortLevel;
    showReasoning: boolean;
    caps: ModelCapabilityInfo;
    unsupported?: boolean;
    disabled?: boolean;
    onChangeEffort: (next: EffortLevel) => void;
    onChangeShowReasoning: (next: boolean) => void;
    onReturnFocus?: () => void;
  } = $props();

  let open = $state(false);
  let wrapEl: HTMLDivElement | undefined = $state();

  const canAdjust = $derived(caps.supportsReasoning && caps.effortLevels.length > 0 && !unsupported);
  const effectiveEffort: EffortLevel = $derived(canAdjust ? effort : 'auto');
  const availableLevels: EffortLevel[] = $derived(canAdjust ? ['auto', ...caps.effortLevels] : ['auto']);

  const EFFORT_NAMES: Record<EffortLevel, string> = {
    auto: t('ai.effort.levels.auto'),
    low: t('ai.effort.levels.low'),
    medium: t('ai.effort.levels.medium'),
    high: t('ai.effort.levels.high'),
    max: t('ai.effort.levels.max'),
  };

  const EFFORT_HINTS: Record<EffortLevel, string> = {
    auto: t('ai.effort.hints.auto'),
    low: t('ai.effort.hints.low'),
    medium: t('ai.effort.hints.medium'),
    high: t('ai.effort.hints.high'),
    max: t('ai.effort.hints.max'),
  };

  function closePopover(returnFocus = true) {
    open = false;
    if (returnFocus) onReturnFocus?.();
  }

  onMount(() => {
    const onDown = (e: PointerEvent) => {
      if (!open) return;
      if (wrapEl && !wrapEl.contains(e.target as Node)) {
        open = false;
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (!open) return;
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        closePopover(true);
      }
    };
    window.addEventListener('pointerdown', onDown, true);
    window.addEventListener('keydown', onKey, true);
    return () => {
      window.removeEventListener('pointerdown', onDown, true);
      window.removeEventListener('keydown', onKey, true);
    };
  });
</script>

<div class="effort-wrap" bind:this={wrapEl}>
  <button
    type="button"
    class="effort-btn"
    class:is-disabled={!canAdjust || disabled}
    disabled={!canAdjust || disabled}
    aria-haspopup="dialog"
    aria-expanded={open}
    aria-label={canAdjust
      ? t('ai.effort.ariaLabel', { level: EFFORT_NAMES[effectiveEffort] })
      : t('ai.effort.unsupportedTip')}
    data-tip={canAdjust ? t('ai.effort.tooltip') : t('ai.effort.unsupportedTip')}
    title={canAdjust
      ? effectiveEffort === 'max'
        ? t('ai.effort.maxWarning')
        : t('ai.effort.tooltip')
      : t('ai.effort.unsupportedTip')}
    onclick={() => {
      if (canAdjust && !disabled) open = !open;
    }}
  >
    <Icon name="sparkle" size={12} />
    <span class="effort-prefix">{t('ai.effort.prefix')}</span>
    <span class="effort-val">{EFFORT_NAMES[effectiveEffort]}</span>
    <Icon name="chevron-down" size={11} />
  </button>

  {#if open && canAdjust}
    <div class="effort-popover" role="dialog" aria-label={t('ai.effort.title')}>
      <div class="popover-title">{t('ai.effort.title')}</div>
      <div class="level-list" role="radiogroup" aria-label={t('ai.effort.title')}>
        {#each availableLevels as lvl (lvl)}
          <button
            type="button"
            class="level-row"
            class:active={effectiveEffort === lvl}
            role="radio"
            aria-checked={effectiveEffort === lvl}
            title={lvl === 'max' ? t('ai.effort.maxWarning') : undefined}
            onclick={() => {
              onChangeEffort(lvl);
              closePopover(true);
            }}
          >
            <div class="level-main">
              <span class="level-name">
                {EFFORT_NAMES[lvl]}
                {#if lvl === 'max'}
                  <span class="warn-chip">{t('ai.effort.costBadge')}</span>
                {/if}
              </span>
              <span class="level-hint">{EFFORT_HINTS[lvl]}</span>
            </div>
            {#if effectiveEffort === lvl}
              <Icon name="check" size={13} />
            {/if}
          </button>
        {/each}
      </div>

      {#if caps.supportsSummary}
        <div class="reasoning-row">
          <div class="reasoning-copy">
            <span>{t('ai.effort.showSummary')}</span>
            <small>{t('ai.effort.showSummaryHint')}</small>
          </div>
          <Switch
            on={showReasoning}
            label={t('ai.effort.showSummary')}
            onchange={() => onChangeShowReasoning(!showReasoning)}
          />
        </div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .effort-wrap {
    position: relative;
    flex: none;
  }
  .effort-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 26px;
    padding: 0 7px;
    border-radius: var(--r-sm);
    border: 1px solid var(--hairline);
    background: var(--bg-elevated);
    color: var(--text-2);
    font-size: var(--fs-caption);
    font-weight: var(--fw-500);
    white-space: nowrap;
    flex: none;
    transition: background var(--dur-fast) var(--ease-out), color var(--dur-fast) var(--ease-out);
  }
  .effort-btn:hover:not(:disabled) {
    background: var(--fill);
    color: var(--text);
  }
  .effort-btn:disabled,
  .effort-btn.is-disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
  .effort-prefix {
    color: var(--text-3);
  }
  /* Hide "Effort:" prefix inside ultra-narrow panes (~320px) so icon + level stays crisp on one line. */
  @container modelbar (max-width: 345px) {
    .effort-prefix {
      display: none;
    }
  }
  .effort-popover {
    position: absolute;
    top: calc(100% + 5px);
    right: 0;
    z-index: 60;
    width: 248px;
    max-width: calc(100vw - 24px);
    padding: 8px;
    border-radius: var(--r-md);
    border: 1px solid var(--hairline);
    background: var(--bg-elevated);
    box-shadow: var(--shadow-pop);
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .popover-title {
    padding: 2px 4px;
    font-size: var(--fs-caption);
    font-weight: var(--fw-600);
    color: var(--text-2);
  }
  .level-list {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .level-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 8px;
    border-radius: var(--r-sm);
    text-align: left;
    color: var(--text);
  }
  .level-row:hover {
    background: var(--fill);
  }
  .level-row.active {
    background: color-mix(in srgb, var(--accent) 12%, transparent);
    color: var(--accent);
  }
  .level-main {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }
  .level-name {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: var(--fs-footnote);
    font-weight: var(--fw-550);
  }
  .warn-chip {
    font-size: 10px;
    font-weight: var(--fw-500);
    padding: 0 5px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--c-orange) 16%, transparent);
    color: var(--c-orange);
  }
  .level-hint {
    font-size: 11px;
    color: var(--text-3);
    line-height: 1.3;
  }
  .reasoning-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 8px 6px 2px;
    margin-top: 2px;
    border-top: 1px solid var(--hairline);
  }
  .reasoning-copy {
    display: flex;
    flex-direction: column;
    gap: 1px;
    font-size: var(--fs-caption);
    color: var(--text);
  }
  .reasoning-copy small {
    font-size: 11px;
    color: var(--text-3);
    line-height: 1.3;
  }
</style>
