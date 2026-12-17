import { expect, test } from 'vitest';
import type { CacheReport, ExpiryGroup } from '../../lib/api/contract';
import en from '../../lib/i18n/en';
import { verdict } from './verdict';

const group = (kind: ExpiryGroup['kind'], count: number, cost: number | null = count): ExpiryGroup => ({
  kind,
  count,
  sessions: count,
  rewritten_tokens: count * 1000,
  cost_usd_estimate: cost,
  prevented_by: kind === 'main_waiting' ? 'session' : kind === 'agent' ? 'agents' : null,
});
const report = (w: number, a: number, i: number, ratio: number | null = 0.8, aCost: number | null = a): CacheReport => ({
  generated_at: 0,
  window_days: 30,
  hit_ratio: ratio,
  hit_ratio_today: ratio,
  hit_ratio_7d: ratio,
  daily: [],
  expiries: [group('main_waiting', w), group('agent', a, aCost), group('main_idle', i)],
  recent_expiries: [],
});
const off = { session: false, agents: false };
const on = { session: true, agents: true };

test('the verdict tells each case apart', () => {
  expect(verdict(report(0, 0, 0, null), off).state).toBe('no_data');
  expect(verdict(report(0, 0, 0), off).state).toBe('none');
  expect(verdict(report(0, 0, 4), off)).toMatchObject({ state: 'idle_only', count: 4, preventable: 0, off: [] });
  expect(verdict(report(2, 3, 4), off)).toMatchObject({ state: 'switch_on', count: 9, tokens: 9000, cost: 9, preventable: 5, off: ['session', 'agents'] });
  expect(verdict(report(2, 3, 4), { session: true, agents: false })).toMatchObject({ state: 'switch_on', off: ['agents'], offCount: 3, preventable: 5 });
  expect(verdict(report(2, 0, 4), { session: true, agents: false })).toMatchObject({ state: 'already_on', preventable: 2, off: [] });
  expect(verdict(report(2, 3, 4), on).state).toBe('already_on');
  expect(verdict(report(2, 3, 4), null)).toMatchObject({ state: 'preventable', off: [] });
});

test('an unpriced expiry makes the cost unknown', () => {
  expect(verdict(report(2, 3, 4, 0.8, null), on).cost).toBeNull();
});

test('every verdict state has a sentence', () => {
  for (const s of ['no_data', 'none', 'idle_only', 'preventable', 'switch_on', 'already_on']) expect(Object.keys(en.cache.verdict)).toContain(s);
});
