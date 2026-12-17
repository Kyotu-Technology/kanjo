<script lang="ts">
  import type { KeepaliveInsights } from '../../lib/api/contract';
  import { fmt, t, tn } from '../../lib/i18n/index.svelte';
  import { href } from '../../lib/router';
  import Card from '../../lib/ui/Card.svelte';
  import EmptyState from '../../lib/ui/EmptyState.svelte';
  import Money from '../../lib/ui/Money.svelte';

  let { k, refreshing = false }: { k: KeepaliveInsights; refreshing?: boolean } = $props();
  const ran = $derived(k.wakes > 0 || k.agents_instructed > 0);
</script>

<Card title={t('pages.insights.cache_box.keepalive.title')} subtitle={t('pages.insights.cache_box.causes_sub')} {refreshing}>
  {#if ran}
    <dl class="figures">
      <div><dt>{t('pages.insights.cache_box.keepalive.wakes')}</dt><dd class="num">{fmt.number(k.wakes)}</dd></div>
      <div><dt>{t('pages.insights.cache_box.keepalive.confirmed')}</dt><dd class="num">{fmt.number(k.confirmed)}</dd></div>
      <div><dt>{t('pages.insights.cache_box.keepalive.needed')}</dt><dd class="num">{fmt.number(k.needed)}</dd></div>
      <div>
        <dt>{t('pages.insights.cache_box.keepalive.turn_cost')}</dt>
        <dd><Money usd={k.turn_cost_usd} confidence="estimate" size="lg" /><span class="sub">{tn('pages.insights.cache_box.keepalive.turn_tokens', k.turn_tokens)}</span></dd>
      </div>
      <div>
        <dt>{t('pages.insights.cache_box.keepalive.saved')}</dt>
        <dd><Money usd={k.saved_usd_estimate} confidence="estimate" size="lg" /><span class="sub">{tn('pages.insights.cache_box.keepalive.saved_tokens', k.saved_tokens_estimate)}</span></dd>
      </div>
      <div><dt>{t('pages.insights.cache_box.keepalive.agents')}</dt><dd class="num">{fmt.number(k.agents_instructed)}</dd></div>
      <div>
        <dt>{t('pages.insights.cache_box.keepalive.last')}</dt>
        <dd class="when">{k.last_wake_at === null ? t('pages.insights.cache_box.keepalive.never') : fmt.ago(k.last_wake_at)}</dd>
      </div>
    </dl>
  {:else}
    <EmptyState compact icon="info" title={t('pages.insights.cache_box.keepalive.none')} body={t('pages.insights.cache_box.keepalive.none_body')}>
      {#snippet action()}<a href={href('/settings', { section: 'keepalive' })}>{t('pages.insights.cache_box.keepalive.open')}</a>{/snippet}
    </EmptyState>
  {/if}
</Card>

<style>
  .figures {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(180px, 1fr));
    gap: var(--sp-4) var(--sp-5);
  }
  dt {
    color: var(--ink-2);
    font-size: var(--fs-sm);
  }
  dd {
    margin-top: var(--sp-1);
  }
  .num {
    font-size: var(--fs-xl);
    font-weight: var(--fw-semibold);
    font-variant-numeric: tabular-nums;
  }
  .when {
    font-weight: var(--fw-medium);
  }
  .sub {
    display: block;
    color: var(--ink-3);
    font-size: var(--fs-xs);
  }
</style>
