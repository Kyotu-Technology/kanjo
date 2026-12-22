import { expect, test } from 'vitest';
import type { CacheReport, ExpiryGroup } from '../../lib/api/contract';
import en from '../../lib/i18n/en';
import { setLang } from '../../lib/i18n/index.svelte';
import { sentences, verdict } from './verdict';

const group = (kind: ExpiryGroup['kind'], count: number, cost: number | null = count, preventable = count): ExpiryGroup => ({
  kind,
  count,
  sessions: count,
  rewritten_tokens: count * 1000,
  cost_usd_estimate: cost,
  prevented_by: kind === 'main_waiting' ? 'session' : kind === 'agent' ? 'agents' : 'keep_warm',
  preventable,
});
const report = (w: number, a: number, i: number, ratio: number | null = 0.8, aCost: number | null = a, warm = 0): CacheReport => ({
  generated_at: 0,
  window_days: 30,
  hit_ratio: ratio,
  hit_ratio_today: ratio,
  hit_ratio_7d: ratio,
  daily: [],
  expiries: [group('main_waiting', w), group('agent', a, aCost), group('main_idle', i, i, warm)],
  recent_expiries: [],
});
const off = { session: false, agents: false, keep_warm: false };
const on = { session: true, agents: true, keep_warm: true };
const idle = (i: number, warm: number) => report(0, 0, i, 0.8, 0, warm);

test('the verdict tells each case apart', () => {
  expect(verdict(report(0, 0, 0, null), off).state).toBe('no_data');
  expect(verdict(report(0, 0, 0), off).state).toBe('none');
  expect(verdict(report(0, 0, 4), off)).toMatchObject({ state: 'idle_only', count: 4, preventable: 0, off: [] });
  expect(verdict(report(2, 3, 4), off)).toMatchObject({ state: 'switch_on', count: 9, tokens: 9000, cost: 9, preventable: 5, off: ['session', 'agents'] });
  expect(verdict(report(2, 3, 4), { ...on, agents: false })).toMatchObject({ state: 'switch_on', off: ['agents'], offCount: 3, preventable: 5 });
  expect(verdict(report(2, 0, 4), { ...on, agents: false })).toMatchObject({ state: 'already_on', preventable: 2, off: [] });
  expect(verdict(report(2, 3, 4), on).state).toBe('already_on');
  expect(verdict(idle(4, 3), off)).toMatchObject({ state: 'switch_on', count: 4, preventable: 3, off: ['keep_warm'], offCount: 3 });
  expect(verdict(idle(4, 3), on)).toMatchObject({ state: 'already_on', preventable: 3 });
  expect(verdict(report(2, 3, 4), null)).toMatchObject({ state: 'preventable', off: [] });
});

test('three parts read as a list in Polish', () => {
  setLang('pl');
  const r = report(2, 3, 4, 0.8, 3, 2);
  expect(sentences(r, verdict(r, off))[1]).toBe('7 z nich można było uniknąć: podtrzymanie dla głównej sesji, agentów workflow i bezczynnych sesji jest wyłączone.');
  setLang('en');
});

test('an unpriced expiry makes the cost unknown', () => {
  expect(verdict(report(2, 3, 4, 0.8, null), on).cost).toBeNull();
});

test('every verdict state has a sentence', () => {
  for (const s of ['no_data', 'none', 'idle_only', 'preventable', 'switch_on', 'already_on']) expect(Object.keys(en.cache.verdict)).toContain(s);
});

test('the sentences pick the count, the cost variant and the parts', () => {
  const say = (r: CacheReport, o: Parameters<typeof verdict>[1]) => sentences(r, verdict(r, o));
  expect(say(report(0, 0, 0), off)).toEqual(['In the last 30 days the prompt cache never expired before Claude Code came back to it.']);
  expect(say(report(2, 3, 4), off)[1]).toBe('5 of them could have been avoided: keepalive for the main session and workflow agents is off.');
  expect(say(report(2, 3, 4), { ...on, agents: false })[1]).toBe('3 of them could have been avoided: keepalive for workflow agents is off.');
  expect(say(report(2, 0, 4), { ...on, agents: false })[1]).toMatch(/^2 of them are of the kind keepalive prevents/);
  expect(say(report(2, 3, 4, 0.8, 3, 2), off)[1]).toBe('7 of them could have been avoided: keepalive for the main session, workflow agents and idle sessions is off.');
  expect(say(report(1, 0, 0), null)[1]).toBe('One of them could have been avoided with keepalive.');
  expect(say(report(0, 0, 1), off)[1]).toBe(en.cache.verdict.idle_only);
  expect(say(report(2, 3, 4, 0.8, null), on)[0]).toBe('In the last 30 days the prompt cache expired 9 times and about 9,000 tokens were written again.');
  expect(say(report(2, 3, 4), on)[0]).toMatch(/^In the last 30 days the prompt cache expired 9 times and about 9,000 tokens were written again \(about .*9.*, estimate\)\.$/);
});
