<script lang="ts">
  import type { CacheReport } from '../../lib/api/contract';
  import { fmt, t, tn } from '../../lib/i18n/index.svelte';
  import { href } from '../../lib/router';
  import Card from '../../lib/ui/Card.svelte';

  let { r, refreshing = false }: { r: CacheReport; refreshing?: boolean } = $props();
  const count = $derived(r.expiries.reduce((a, g) => a + g.count, 0));
</script>

<Card title={t('cache.summary.title')} {refreshing}>
  {#if r.hit_ratio !== null}
    <p class="big">{fmt.ratio(r.hit_ratio)}</p>
    <p>{t('cache.summary.ratio', { pct: fmt.ratio(r.hit_ratio) })}</p>
    <p class="muted">{count ? tn('cache.summary.expiries', count) : t('cache.summary.no_expiries')}</p>
  {:else}
    <p class="muted">{t('cache.summary.none')}</p>
  {/if}
  <p class="link"><a href={href('/cache')}>{t('cache.summary.open')}</a></p>
</Card>

<style>
  .big {
    font-size: var(--fs-3xl);
    font-weight: var(--fw-semibold);
    letter-spacing: -0.03em;
    line-height: 1.1;
  }
  .muted {
    margin-top: var(--sp-1);
    color: var(--ink-2);
    font-size: var(--fs-sm);
  }
  .link {
    margin-top: var(--sp-3);
    font-size: var(--fs-sm);
  }
</style>
