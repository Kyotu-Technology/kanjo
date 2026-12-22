import { describe, expect, test } from 'vitest';
import { ApiClient } from '../api/client';
import { createDataset, type MockRecord } from './data';
import { createMock, type MockOptions } from './index';
import { cacheReport } from './views';

const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

const NOW = new Date(2026, 10, 26, 15, 30).getTime();

function client(opts: MockOptions = {}) {
  const mock = createMock({ clock: () => NOW, latencyMs: 0, ...opts });
  return new ApiClient({ baseUrl: 'http://127.0.0.1:7341/api/v1/', fetch: mock.fetch });
}

describe('mock limits, insights, alerts and budgets', () => {
  test('blocks distinguish anchored windows from inferred ones', async () => {
    const d = await client().limits();
    expect(d.blocks.some((b) => b.anchored)).toBe(true);
    expect(d.blocks.every((b) => b.anchored === (b.peak_pct !== null))).toBe(true);
    const all = await client().blocks();
    expect(all.some((b) => !b.anchored)).toBe(true);
    const est = await client({ scenario: 'nostatusline' }).limits();
    expect(est.blocks.every((b) => !b.anchored && b.peak_pct === null)).toBe(true);
    expect(est.usd_per_pct_weekly.every((w) => w.usd_per_pct === null)).toBe(true);
  });

  test('cost per percentage point varies by week and matches the live window', async () => {
    const d = await client().limits();
    const read = d.usd_per_pct_weekly.filter((w) => w.usd_per_pct !== null);
    expect(read.length).toBeGreaterThanOrEqual(4);
    expect(new Set(read.map((w) => w.usd_per_pct!.toFixed(2))).size).toBeGreaterThan(2);
    expect(d.usd_per_pct_weekly.some((w) => w.usd_per_pct === null)).toBe(true);
    expect(read.at(-1)!.usd_per_pct!).toBeCloseTo(d.current.seven_day!.usd_per_pct!, 6);
  });

  test('the gateway scenario reports a spend limit', async () => {
    expect((await client().limits()).current.spend).toBeNull();
    const s = (await client({ scenario: 'gateway' }).overview()).limits.spend!;
    expect(s.limit_usd).toBe(150);
    expect(s.used_pct).toBeCloseTo((s.used_usd! / s.limit_usd!) * 100, 6);
    expect(s.resets_at).toBeGreaterThan(NOW);
  });

  test('insights link to real sessions', async () => {
    const api = client();
    const i = await api.insights();
    expect(i.cache.recent_misses.length).toBeGreaterThan(2);
    expect(i.cache.breakers.length).toBeGreaterThan(0);
    expect(i.cache.recent_misses.some((m) => m.correlated_changes.length > 0)).toBe(true);
    expect(i.model_mix.map((m) => m.code)).toContain('subagents_to_haiku');
    for (const m of i.model_mix) expect(m.saving_usd).toBeCloseTo(m.current_usd - m.projected_usd, 6);
    const ids = [...i.cache.recent_misses.map((m) => m.session_id), ...i.anomalies.flatMap((a) => (a.session_id ? [a.session_id] : []))];
    for (const id of ids) expect((await api.session(id)).summary.id).toBe(id);
    expect(i.anomalies.map((a) => a.kind)).toEqual(expect.arrayContaining(['runaway_session', 'agent_loop']));
  });

  test('the cache report has every expiry kind in order and agrees with its days', async () => {
    for (const now of [NOW, new Date(2026, 2, 3, 9, 0).getTime()]) {
      const api = client({ clock: () => now });
      const r = await api.cacheReport();
      expect(r.expiries.map((g) => g.kind)).toEqual(['main_waiting', 'agent', 'main_idle']);
      expect(r.expiries.map((g) => g.prevented_by)).toEqual(['session', 'agents', 'keep_warm']);
      expect(r.expiries[1].preventable).toBe(r.expiries[1].count);
      expect(r.expiries[0].preventable).toBeLessThanOrEqual(r.expiries[0].count);
      expect(r.expiries[2].preventable).toBeGreaterThan(0);
      expect(r.expiries[2].preventable).toBeLessThan(r.expiries[2].count);
      expect(r.expiries.every((g) => g.count > 0 && g.sessions > 0 && g.cost_usd_estimate! > 0)).toBe(true);
      expect(r.hit_ratio).toBeCloseTo((await api.insights()).cache.hit_ratio!, 6);
      expect(r.daily.reduce((a, d) => a + d.expiries, 0)).toBe(r.expiries.reduce((a, g) => a + g.count, 0));
      expect(r.daily.reduce((a, d) => a + d.rewritten_tokens, 0)).toBe(r.expiries.reduce((a, g) => a + g.rewritten_tokens, 0));
      expect(r.recent_expiries.length).toBeLessThanOrEqual(50);
      expect(r.recent_expiries.every((e, i, xs) => e.gap_ms > e.ttl_ms && (i === 0 || xs[i - 1].ts >= e.ts))).toBe(true);
    }
    const empty = await client({ scenario: 'empty' }).cacheReport();
    expect(empty.expiries.every((g) => g.count === 0 && g.cost_usd_estimate === 0)).toBe(true);
    expect([empty.hit_ratio, empty.recent_expiries.length]).toEqual([null, 0]);
    const redacted = await client({ scenario: 'redacted' }).cacheReport();
    expect(redacted.recent_expiries.every((e) => /^Project \d+$/.test(e.project))).toBe(true);
  });

  test('the cache report tells expiry kinds apart as the server does', () => {
    const ds = createDataset({ scenario: 'empty', clock: () => NOW });
    const s = NOW - DAY;
    const tk = (read: number, w5: number, w1h: number) => ({ input: 10, output: 50, cache_read: read, cache_write_5m: w5, cache_write_1h: w1h });
    const rec = (ts: number, agent: string | null, tokens: ReturnType<typeof tk>): MockRecord => ({
      id: `r${ts}`, ts, session: 's1', project: 1, model: 'claude-opus-4-5', agent, tokens, cost: null, requests: 1, tools: [], skill: null, mcp: null,
    });
    ds.sessions.push({ id: 's1', project: 1, title: 't', branch: 'main', started: s, last: s + 200 * MIN, ctxPct: 0 });
    ds.records.push(
      rec(s, null, tk(0, 0, 30_000)),
      rec(s + MIN, 'Explore', tk(0, 10_000, 0)),
      rec(s + 2 * MIN, 'Explore', tk(10_000, 500, 0)),
      rec(s + 8 * MIN, 'Explore', tk(0, 11_000, 0)),
      rec(s + 70 * MIN, null, tk(0, 0, 31_000)),
      rec(s + 90 * MIN, null, tk(30_000, 0, 2_000)),
      rec(s + 200 * MIN, null, tk(0, 0, 32_000)),
    );
    const r = cacheReport(ds);
    expect(r.expiries.map((g) => g.count)).toEqual([1, 1, 1]);
    expect(r.recent_expiries.map((e) => [e.kind, e.gap_ms, e.ttl_ms, e.rewritten_tokens, e.agent_type])).toEqual([
      ['main_idle', 110 * MIN, HOUR, 32_000, null],
      ['main_waiting', 70 * MIN, HOUR, 31_000, null],
      ['agent', 6 * MIN, 5 * MIN, 11_000, 'Explore'],
    ]);
    expect(r.expiries[0].cost_usd_estimate).toBeCloseTo((31_000 * (10 - 0.5)) / 1e6, 9);
    expect(r.expiries.map((g) => g.preventable)).toEqual([1, 1, 1]);
    ds.records.push(rec(s + 200 * MIN + 13 * HOUR, null, tk(0, 0, 33_000)));
    expect(cacheReport(ds).expiries[2]).toMatchObject({ count: 2, preventable: 1 });
    ds.records.pop();
    ds.records[4] = rec(s + 70 * MIN, null, tk(25_000, 0, 31_000));
    ds.records[6] = { ...rec(s + 200 * MIN, null, tk(0, 0, 32_000)), model: 'claude-nova-preview' };
    const after = cacheReport(ds);
    expect(after.expiries.map((g) => g.count)).toEqual([0, 1, 1]);
    expect(after.expiries[2].cost_usd_estimate).toBeNull();
  });

  test('keepalive figures agree with the session events and the request list', async () => {
    const api = client();
    const k = (await api.insights()).cache.keepalive;
    expect(k.wakes).toBeGreaterThan(0);
    expect(k.confirmed).toBeLessThanOrEqual(k.wakes);
    expect(k.needed).toBeLessThanOrEqual(k.wakes);
    expect(k.agents_instructed).toBeGreaterThan(0);
    expect(k.turn_tokens).toBeGreaterThan(0);
    expect(k.saved_tokens_estimate).toBeGreaterThan(0);
    expect(k.saved_usd_estimate).toBeGreaterThan(0);
    const sessions = await api.sessions({ from: NOW - 30 * 86_400_000, limit: 1000 });
    let wakes = 0;
    let last = 0;
    for (const s of sessions.items) {
      for (const e of (await api.session(s.id)).events) {
        if (e.event === 'KeepaliveWake' && e.ts >= NOW - 30 * 86_400_000) (wakes++, (last = Math.max(last, e.ts)));
      }
    }
    expect(wakes).toBe(k.wakes);
    expect(last).toBe(k.last_wake_at);
    const empty = (await client({ scenario: 'empty' }).insights()).cache.keepalive;
    expect(empty).toMatchObject({ wakes: 0, agents_instructed: 0, turn_cost_usd: 0, last_wake_at: null });
  });

  test('alerts carry link targets and budgets honour every scope', async () => {
    const api = client();
    const alerts = await api.alerts({ limit: 50 });
    const ctx = alerts.items.find((a) => a.kind === 'context_near_limit')!;
    const sid = (ctx.params as { session_id: string }).session_id;
    expect((await api.session(sid)).summary.id).toBe(sid);
    expect(alerts.items.some((a) => a.severity === 'critical')).toBe(true);
    const budgets = await api.budgets();
    const client_ = budgets.find((b) => b.scope === 'client')!;
    const global = budgets.find((b) => b.scope === 'global' && b.period === 'month')!;
    expect(client_.scope_label).toBe('Northwind Logistics');
    expect(client_.spent_usd).toBeGreaterThan(0);
    expect(client_.spent_usd).toBeLessThan(global.spent_usd);
    const created = await api.createBudget({ name: 'Team account', scope: 'account', scope_value: 'acct-team', period: 'week', amount_usd: 200, warn_pct: 80, enabled: true });
    expect(created.scope_label).toBe('acct-team');
    await api.deleteBudget(created.id);
    expect((await api.budgets()).some((b) => b.id === created.id)).toBe(false);
    expect(await client({ scenario: 'empty' }).budgets()).toEqual([]);
  });
});
