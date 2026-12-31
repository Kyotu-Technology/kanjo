<script lang="ts">
  import type { ExpiryGroup } from '../../lib/api/contract';
  import { fmt, t, tk, tn } from '../../lib/i18n/index.svelte';
  import { href } from '../../lib/router';
  import Card from '../../lib/ui/Card.svelte';
  import Icon from '../../lib/ui/Icon.svelte';
  import Money from '../../lib/ui/Money.svelte';
  import { partOf, type Part } from './verdict';

  interface Props {
    groups: ExpiryGroup[];
    /** State of each keepalive part, null while unknown. */
    on: Record<Part, boolean> | null;
    refreshing?: boolean;
  }
  let { groups, on, refreshing = false }: Props = $props();
</script>

<Card title={t('cache.kinds.title')} subtitle={t('cache.kinds.subtitle')} {refreshing}>
  <ul class="kinds">
    {#each groups as g (g.kind)}
      {const p = $derived(partOf(g))}
      <li>
        <div class="head">
          <h3>{tk(`cache.kinds.kind.${g.kind}`)}</h3>
          <p class="about">{tk(`cache.kinds.about.${g.kind}`)}</p>
        </div>
        <dl>
          <div>
            <dt>{t('cache.kinds.count')}</dt>
            <dd><span class="num">{fmt.number(g.count)}</span>{#if g.sessions}<span class="sub">{tn('cache.kinds.sessions', g.sessions)}</span>{/if}</dd>
          </div>
          <div><dt>{t('cache.kinds.tokens')}</dt><dd class="num">{fmt.compact(g.rewritten_tokens)}</dd></div>
          <div><dt>{t('cache.kinds.cost')}</dt><dd><Money usd={g.cost_usd_estimate} confidence="estimate" badge="seal" /></dd></div>
          <div>
            <dt>{t('cache.kinds.prevented_by')}</dt>
            <dd class="part">
              {#if p}
                <a href={href('/settings', { section: 'keepalive' })}>{t('cache.kinds.keepalive_part', { part: tk(`cache.part.${p}`) })}</a>
                {#if on}
                  <span class={['state', on[p] ? 'on' : g.preventable ? 'off' : 'idle']}><Icon name={on[p] ? 'check' : 'x'} size={14} />{on[p] ? t('common.on') : t('common.off')}</span>
                {/if}
                {#if g.preventable < g.count}<span class="sub">{t('cache.kinds.preventable', { n: fmt.number(g.preventable), count: fmt.number(g.count) })}</span>{/if}
              {:else}
                <span class="muted">{t('cache.kinds.nothing')}</span>
              {/if}
            </dd>
          </div>
        </dl>
      </li>
    {/each}
  </ul>
</Card>

<style>
  .kinds li {
    display: grid;
    grid-template-columns: minmax(0, 2fr) minmax(0, 3fr);
    gap: var(--sp-3) var(--sp-5);
    padding: var(--sp-4) 0;
  }
  .kinds li:first-child {
    padding-top: 0;
  }
  .kinds li + li {
    border-top: 1px solid var(--line);
  }
  h3 {
    font-size: var(--fs-md);
    font-weight: var(--fw-semibold);
  }
  .about {
    margin-top: var(--sp-1);
    color: var(--ink-2);
    font-size: var(--fs-sm);
    max-width: 52ch;
  }
  dl {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(130px, 1fr));
    gap: var(--sp-3) var(--sp-4);
  }
  dt {
    color: var(--ink-2);
    font-size: var(--fs-xs);
  }
  dd {
    margin-top: var(--sp-1);
  }
  .num {
    font-size: var(--fs-lg);
    font-weight: var(--fw-semibold);
    font-variant-numeric: tabular-nums;
  }
  .sub {
    display: block;
    color: var(--ink-3);
    font-size: var(--fs-xs);
  }
  .part {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--sp-1);
    font-size: var(--fs-sm);
  }
  .state {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 1px 8px;
    border-radius: var(--r-pill);
    font-size: var(--fs-xs);
    font-weight: var(--fw-medium);
  }
  .on {
    background: var(--good-soft);
    color: var(--good-ink);
  }
  .off {
    background: var(--warning-soft);
    color: var(--warning-ink);
  }
  .idle {
    background: var(--surface-3);
    color: var(--ink-2);
  }
  .muted {
    color: var(--ink-3);
  }
  @media (max-width: 860px) {
    .kinds li {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
