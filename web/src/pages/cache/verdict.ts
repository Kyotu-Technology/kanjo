import type { CacheReport, ExpiryGroup } from '../../lib/api/contract';
import { fmt, t, tk, tn } from '../../lib/i18n/index.svelte';

export type Part = 'session' | 'agents' | 'keep_warm';

/** The keepalive part that prevents a group, if this version of the page knows it. */
export function partOf(g: ExpiryGroup): Part | null {
  return g.prevented_by === 'session' || g.prevented_by === 'agents' || g.prevented_by === 'keep_warm' ? g.prevented_by : null;
}

export interface Verdict {
  state: 'no_data' | 'none' | 'idle_only' | 'preventable' | 'switch_on' | 'already_on';
  count: number;
  tokens: number;
  cost: number | null;
  preventable: number;
  /** Keepalive parts that would prevent some of the expiries and are off. */
  off: Part[];
  /** Expiries the parts in `off` would prevent. */
  offCount: number;
}

/** What the page says first; `on` is the state of each keepalive part, null while unknown. */
export function verdict(r: CacheReport, on: Record<Part, boolean> | null): Verdict {
  const count = r.expiries.reduce((a, g) => a + g.count, 0);
  const tokens = r.expiries.reduce((a, g) => a + g.rewritten_tokens, 0);
  const cost = r.expiries.reduce<number | null>((a, g) => (a === null || g.cost_usd_estimate === null ? null : a + g.cost_usd_estimate), 0);
  const helped = r.expiries.filter((g) => g.preventable > 0 && partOf(g));
  const preventable = helped.reduce((a, g) => a + g.preventable, 0);
  const offGroups = on ? helped.filter((g) => !on[g.prevented_by as Part]) : [];
  const off = offGroups.map((g) => g.prevented_by as Part);
  const base = { count, tokens, cost, preventable, off, offCount: offGroups.reduce((a, g) => a + g.preventable, 0) };
  if (count === 0) return { ...base, state: r.hit_ratio === null ? 'no_data' : 'none' };
  if (preventable === 0) return { ...base, state: 'idle_only' };
  if (!on) return { ...base, state: 'preventable' };
  return { ...base, state: off.length ? 'switch_on' : 'already_on' };
}

/** The verdict as one or two sentences in the current language. */
export function sentences(r: CacheReport, v: Verdict): string[] {
  const days = r.window_days;
  if (v.state === 'no_data' || v.state === 'none') return [t(`cache.verdict.${v.state}`, { days })];
  const tokens = fmt.compact(v.tokens);
  const first =
    v.cost === null ? tn('cache.verdict.expired_unpriced', v.count, { days, tokens }) : tn('cache.verdict.expired', v.count, { days, tokens, cost: fmt.money(v.cost) });
  const names = v.off.map((p) => tk(`cache.part.${p}`));
  const parts = names.length > 1 ? t('cache.verdict.and', { a: names.slice(0, -1).join(', '), b: names[names.length - 1] }) : (names[0] ?? '');
  const second =
    v.state === 'idle_only'
      ? t('cache.verdict.idle_only')
      : tn(`cache.verdict.${v.state}` as 'cache.verdict.preventable', v.state === 'switch_on' ? v.offCount : v.preventable, { parts });
  return [first, second];
}
