<script lang="ts">
  import type { CacheDay } from '../../lib/api/contract';
  import ChartCard from '../../lib/charts/ChartCard.svelte';
  import LineArea from '../../lib/charts/LineArea.svelte';
  import StackedBars, { type BarDatum } from '../../lib/charts/StackedBars.svelte';
  import { fmt, t, tn } from '../../lib/i18n/index.svelte';
  import DataTable, { type Column } from '../../lib/ui/DataTable.svelte';
  import EmptyState from '../../lib/ui/EmptyState.svelte';

  let { days, refreshing = false }: { days: CacheDay[]; refreshing?: boolean } = $props();

  const dayTs = (d: CacheDay) => {
    const [y, m, n] = d.day.split('-').map(Number);
    return new Date(y, m - 1, n).getTime();
  };
  const ratioSeries = $derived({ key: 'ratio', label: t('cache.daily.ratio'), color: 'var(--series-1)' });
  const expirySeries = $derived({ key: 'expiries', label: t('cache.daily.expiries'), color: 'var(--series-3)' });
  const points = $derived(days.filter((d) => d.hit_ratio !== null).map((d) => ({ x: dayTs(d), y: (d.hit_ratio ?? 0) * 100 })));
  const bars = $derived<BarDatum[]>(
    days.map((d, i) => {
      const ts = dayTs(d);
      return { key: d.day, label: fmt.date(ts, 'long'), tick: i === days.length - 1 ? t('time.today') : fmt.date(ts, 'short'), values: { expiries: d.expiries } };
    }),
  );
  const peak = $derived(days.reduce<CacheDay | null>((m, d) => (d.expiries > (m?.expiries ?? 0) ? d : m), null));
  let sortKey = $state('date');
  const columns = $derived<Column<CacheDay>[]>([
    { key: 'date', label: t('chart.date'), value: (d) => d.day },
    { key: 'ratio', label: t('cache.daily.ratio'), align: 'end', value: (d) => d.hit_ratio ?? -1 },
    { key: 'expiries', label: t('cache.daily.expiries'), align: 'end', value: (d) => d.expiries },
    { key: 'tokens', label: t('cache.daily.tokens'), align: 'end', value: (d) => d.rewritten_tokens, optional: true },
  ]);
</script>

<ChartCard title={t('cache.daily.title')} subtitle={t('cache.daily.subtitle')} legend={points.length ? [ratioSeries, expirySeries] : []} {refreshing}>
  {#snippet note()}
    {#if peak}{tn('cache.daily.peak', peak.expiries, { date: fmt.date(dayTs(peak), 'medium') })}{/if}
  {/snippet}
  {#snippet chart()}
    {#if points.length}
      <LineArea
        series={[{ ...ratioSeries, points }]}
        label={t('cache.daily.ratio')}
        format={(v) => fmt.pct(v)}
        xFormat={(x) => fmt.date(x, 'long')}
        xTick={(x) => fmt.date(x, 'short')}
        yMax={100}
        height={180}
      />
      <StackedBars data={bars} series={[expirySeries]} label={t('cache.daily.expiries')} format={(v) => fmt.number(v)} totalLabel={t('cache.daily.expiries')} height={140} />
    {:else}
      <EmptyState compact icon="info" title={t('pages.insights.cache_box.none')} />
    {/if}
  {/snippet}
  {#snippet table()}
    <DataTable caption={t('cache.daily.title')} rows={days} {columns} rowKey={(d) => d.day} bind:sortKey dense>
      {#snippet cell(d, col)}
        {#if col.key === 'date'}{fmt.date(dayTs(d), 'long')}
        {:else if col.key === 'ratio'}{d.hit_ratio === null ? t('common.unknown') : fmt.ratio(d.hit_ratio)}
        {:else if col.key === 'expiries'}{fmt.number(d.expiries)}
        {:else}{fmt.compact(d.rewritten_tokens)}{/if}
      {/snippet}
    </DataTable>
  {/snippet}
</ChartCard>
