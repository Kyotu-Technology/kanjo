<script lang="ts">
  import type { CacheExpiry } from '../../lib/api/contract';
  import { fmt, t, tk } from '../../lib/i18n/index.svelte';
  import { href } from '../../lib/router';
  import Card from '../../lib/ui/Card.svelte';
  import DataTable, { type Column } from '../../lib/ui/DataTable.svelte';
  import Money from '../../lib/ui/Money.svelte';

  let { items, refreshing = false }: { items: CacheExpiry[]; refreshing?: boolean } = $props();
  const gap = (ms: number) => (ms < 3_600_000 && ms % 60_000 > 0 ? t('cache.recent.min_sec', { m: Math.floor(ms / 60_000), s: Math.floor((ms % 60_000) / 1000) }) : fmt.duration(ms));
  let sortKey = $state('when');
  let sortDir = $state<'asc' | 'desc'>('desc');
  const columns = $derived<Column<CacheExpiry>[]>([
    { key: 'when', label: t('cache.recent.col_when'), value: (e) => e.ts },
    { key: 'session', label: t('cache.recent.col_session'), value: (e) => e.project },
    { key: 'kind', label: t('cache.recent.col_kind'), value: (e) => e.kind },
    { key: 'agent', label: t('cache.recent.col_agent'), value: (e) => e.agent_type ?? '', optional: true },
    { key: 'gap', label: t('cache.recent.col_gap'), align: 'end', value: (e) => e.gap_ms, optional: true },
    { key: 'tokens', label: t('cache.recent.col_tokens'), align: 'end', value: (e) => e.rewritten_tokens },
    { key: 'cost', label: t('cache.recent.col_cost'), align: 'end', value: (e) => e.cost_usd_estimate ?? -1, optional: true },
  ]);
</script>

<Card title={t('cache.recent.title')} flush {refreshing}>
  <DataTable caption={t('cache.recent.title')} rows={items} {columns} rowKey={(e) => e.session_id + e.ts + e.kind} bind:sortKey bind:sortDir dense empty={t('cache.recent.none')}>
    {#snippet cell(e, col)}
      {#if col.key === 'when'}<span class="nowrap">{fmt.dateTime(e.ts)}</span>
      {:else if col.key === 'session'}<a class="nowrap" href={href(`/sessions/${encodeURIComponent(e.session_id)}`)}>{e.project}</a>
      {:else if col.key === 'kind'}{tk(`cache.recent.kind.${e.kind}`)}
      {:else if col.key === 'agent'}{e.agent_type ?? ''}
      {:else if col.key === 'gap'}<span class="nowrap">{t('cache.recent.gap', { gap: gap(e.gap_ms), ttl: fmt.duration(e.ttl_ms) })}</span>
      {:else if col.key === 'cost'}<Money usd={e.cost_usd_estimate} confidence="estimate" badge="seal" />
      {:else}{fmt.compact(e.rewritten_tokens)}{/if}
    {/snippet}
  </DataTable>
</Card>

<style>
  .nowrap {
    white-space: nowrap;
  }
</style>
