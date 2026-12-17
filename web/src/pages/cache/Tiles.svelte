<script lang="ts">
  import type { CacheReport } from '../../lib/api/contract';
  import { fmt, t, tk } from '../../lib/i18n/index.svelte';
  import Card from '../../lib/ui/Card.svelte';
  import EmptyState from '../../lib/ui/EmptyState.svelte';
  import InlineHelp from '../../lib/ui/InlineHelp.svelte';
  import Stat from '../../lib/ui/Stat.svelte';
  import NextStep from '../insights/NextStep.svelte';

  let { r, refreshing = false }: { r: CacheReport; refreshing?: boolean } = $props();
  const tiles = $derived([
    { key: 'today', label: t('cache.tiles.today'), value: r.hit_ratio_today },
    { key: 'week', label: t('cache.tiles.week'), value: r.hit_ratio_7d },
    { key: 'month', label: t('cache.tiles.month'), value: r.hit_ratio },
  ]);
  const quality = $derived(r.hit_ratio === null ? null : r.hit_ratio >= 0.8 ? 'good' : r.hit_ratio >= 0.6 ? 'fair' : 'poor');
</script>

<Card title={t('cache.tiles.title')} {refreshing}>
  {#snippet actions()}<InlineHelp text={t('pages.insights.cache_help')} />{/snippet}
  {#if quality && r.hit_ratio !== null}
    <div class="tiles">
      {#each tiles as tile (tile.key)}
        <Stat label={tile.label}>
          {#snippet value()}
            {#if tile.value === null}<span class="unknown">{t('common.unknown')}</span>{:else}<span class="value">{fmt.ratio(tile.value)}</span>{/if}
          {/snippet}
        </Stat>
      {/each}
    </div>
    <p class="quality">{t('pages.insights.cache_box.sentence', { pct: fmt.ratio(r.hit_ratio) })} {tk(`pages.insights.cache_box.${quality}`)}</p>
    <NextStep text={t('pages.insights.cache_box.do')} />
  {:else}
    <EmptyState compact icon="info" title={t('pages.insights.cache_box.none')} />
  {/if}
</Card>

<style>
  .tiles {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    align-items: end;
    gap: var(--sp-4);
  }
  .value {
    font-size: var(--fs-2xl);
    font-weight: var(--fw-semibold);
    font-variant-numeric: tabular-nums;
  }
  .unknown {
    color: var(--ink-3);
    font-size: var(--fs-md);
  }
  .quality {
    margin-top: var(--sp-4);
    color: var(--ink-2);
    font-size: var(--fs-sm);
    max-width: 70ch;
  }
  @media (max-width: 420px) {
    .tiles {
      gap: var(--sp-2);
    }
    .value {
      font-size: var(--fs-xl);
    }
  }
</style>
