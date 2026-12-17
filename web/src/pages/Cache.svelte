<script lang="ts">
  import { queries } from '../lib/api/queries';
  import { useQuery } from '../lib/api/query.svelte';
  import { fmt, t, tk, tn } from '../lib/i18n/index.svelte';
  import { href } from '../lib/router';
  import { api, describeError } from '../lib/stores/app.svelte';
  import { runExport } from '../lib/shell/actions';
  import { usePageExport, type PageExport } from '../lib/shell/exports.svelte';
  import Banner from '../lib/ui/Banner.svelte';
  import Button from '../lib/ui/Button.svelte';
  import Card from '../lib/ui/Card.svelte';
  import PageHeader from '../lib/ui/PageHeader.svelte';
  import Skeleton from '../lib/ui/Skeleton.svelte';
  import CacheSection from './cache/CacheSection.svelte';
  import DailyCard from './cache/DailyCard.svelte';
  import KeepaliveCard from './cache/KeepaliveCard.svelte';
  import KindsCard from './cache/KindsCard.svelte';
  import RecentCard from './cache/RecentCard.svelte';
  import Tiles from './cache/Tiles.svelte';
  import { verdict } from './cache/verdict';

  const report = useQuery(() => queries.cacheReport());
  const insights = useQuery(() => queries.insights());
  const system = useQuery(() => queries.system());
  const r = $derived(report.data);
  const hooks = $derived(system.data?.hooks);
  const on = $derived(hooks ? { session: hooks.keepalive_installed, agents: hooks.keepalive_agents_installed } : null);
  const v = $derived(r ? verdict(r, on) : null);

  const sentences = $derived.by(() => {
    if (!r || !v) return [];
    const days = r.window_days;
    if (v.state === 'no_data' || v.state === 'none') return [t(`cache.verdict.${v.state}`, { days })];
    const tokens = fmt.compact(v.tokens);
    const first =
      v.cost === null
        ? tn('cache.verdict.expired_unpriced', v.count, { days, tokens })
        : tn('cache.verdict.expired', v.count, { days, tokens, cost: fmt.money(v.cost) });
    const names = v.off.map((p) => tk(`cache.part.${p}`));
    const parts = names.length > 1 ? t('cache.verdict.and', { a: names[0], b: names[1] }) : (names[0] ?? '');
    const second = v.state === 'idle_only' ? t('cache.verdict.idle_only') : tn(`cache.verdict.${v.state}` as 'cache.verdict.preventable', v.state === 'switch_on' ? v.offCount : v.preventable, { parts });
    return [first, second];
  });

  const exp: PageExport = {
    kind: 'json',
    name: 'cache',
    data: async () => ({ cache: report.data ?? (await api().cacheReport()), insights: (insights.data ?? (await api().insights())).cache }),
  };
  usePageExport(() => exp);
</script>

<PageHeader title={t('cache.title')} lede={t('cache.lede')}>
  {#snippet meta()}
    {#if r}<span>{t('common.updated', { ago: fmt.ago(r.generated_at) })}</span>{/if}
    <Button size="sm" icon="download" onclick={() => runExport(exp)}>{t('common.export_json')}</Button>
  {/snippet}
</PageHeader>

{#if report.error && !r}
  <Banner tone="warning" title={t('common.error_title')} body={describeError(report.error)}>
    {#snippet action()}<Button icon="refresh" onclick={() => report.refetch()}>{t('common.retry')}</Button>{/snippet}
  </Banner>
{:else}
  {#if r && v}
    <section class="answer" aria-labelledby="cache-answer">
      <p id="cache-answer" class="sentence">{sentences[0]}</p>
      {#if sentences[1]}<p class="second">{sentences[1]}</p>{/if}
      {#if v.state === 'switch_on'}
        <p class="act"><Button variant="primary" icon="settings" href={href('/settings', { section: 'keepalive' })}>{t('cache.verdict.action')}</Button></p>
      {/if}
    </section>
  {:else}
    <div class="sk-answer" aria-busy="true"><Skeleton height="2.2rem" lines={2} /></div>
  {/if}

  <div class="stack">
    {#if r}
      <div class="two">
        <Tiles {r} refreshing={report.refreshing} />
        <DailyCard days={r.daily} refreshing={report.refreshing} />
      </div>
      <KindsCard groups={r.expiries} {on} refreshing={report.refreshing} />
    {:else}
      <div class="two">
        <Card><Skeleton lines={4} /></Card>
        <Card><Skeleton height="200px" radius="var(--r-md)" /></Card>
      </div>
    {/if}
    {#if insights.data}<KeepaliveCard k={insights.data.cache.keepalive} refreshing={insights.refreshing} />{/if}
    {#if r}<RecentCard items={r.recent_expiries} refreshing={report.refreshing} />{/if}
    {#if insights.data}
      <CacheSection cache={insights.data.cache} refreshing={insights.refreshing} />
    {:else if insights.error}
      <Banner tone="warning" title={t('common.error_title')} body={describeError(insights.error)}>
        {#snippet action()}<Button icon="refresh" onclick={() => insights.refetch()}>{t('common.retry')}</Button>{/snippet}
      </Banner>
    {:else}
      <Card><Skeleton height="200px" radius="var(--r-md)" /></Card>
    {/if}
  </div>
{/if}

<style>
  .answer {
    padding: 0 0 var(--sp-6);
  }
  .sentence {
    font-size: var(--fs-2xl);
    font-weight: var(--fw-medium);
    line-height: 1.22;
    letter-spacing: -0.02em;
    max-width: 44ch;
    text-wrap: balance;
  }
  .second {
    margin-top: var(--sp-3);
    color: var(--ink-2);
    font-size: var(--fs-md);
    max-width: 64ch;
  }
  .act {
    margin-top: var(--sp-4);
  }
  .sk-answer {
    max-width: 560px;
    padding-bottom: var(--sp-6);
  }
  .stack {
    display: flex;
    flex-direction: column;
    gap: var(--sp-5);
  }
  .two {
    display: grid;
    grid-template-columns: minmax(0, 5fr) minmax(0, 7fr);
    gap: var(--sp-5);
    align-items: start;
  }
  @media (max-width: 1180px) {
    .two {
      grid-template-columns: minmax(0, 1fr);
    }
  }
  @media (max-width: 860px) {
    .stack,
    .two {
      gap: var(--sp-4);
    }
    .sentence {
      font-size: var(--fs-xl);
    }
  }
</style>
