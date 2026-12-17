import type { CacheReport } from '../../lib/api/contract';

export type Part = 'session' | 'agents';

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
  const helped = r.expiries.filter((g) => g.count > 0 && (g.prevented_by === 'session' || g.prevented_by === 'agents'));
  const preventable = helped.reduce((a, g) => a + g.count, 0);
  const offGroups = on ? helped.filter((g) => !on[g.prevented_by as Part]) : [];
  const off = offGroups.map((g) => g.prevented_by as Part);
  const base = { count, tokens, cost, preventable, off, offCount: offGroups.reduce((a, g) => a + g.count, 0) };
  if (count === 0) return { ...base, state: r.hit_ratio === null ? 'no_data' : 'none' };
  if (preventable === 0) return { ...base, state: 'idle_only' };
  if (!on) return { ...base, state: 'preventable' };
  return { ...base, state: off.length ? 'switch_on' : 'already_on' };
}
