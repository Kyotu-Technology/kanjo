import { describe, expect, test } from 'vitest';
import { ApiClient } from '../api/client';
import { createMock, type MockOptions } from './index';

const NOW = new Date(2026, 10, 26, 15, 30).getTime();

function client(opts: MockOptions = {}) {
  const mock = createMock({ clock: () => NOW, latencyMs: 0, ...opts });
  return { mock, api: new ApiClient({ baseUrl: 'http://127.0.0.1:7341/api/v1/', fetch: mock.fetch }) };
}

describe('mock system and settings', () => {
  test('doctor checks come in the requested language with stable ids', async () => {
    const { api } = client();
    const en = await api.system();
    const pl = await api.system({ lang: 'pl' });
    expect(en.checks.map((c) => c.id)).toEqual(pl.checks.map((c) => c.id));
    expect(en.checks).toHaveLength(16);
    expect(pl.checks.find((c) => c.id === 'database')?.title).toBe('Baza danych');
    expect(en.checks.every((c) => c.status === 'ok')).toBe(true);
    expect(en.hooks.statusline_chain).not.toBeNull();
  });

  test('checks follow the state: an unpriced model and quarantine warn, disconnecting warns', async () => {
    const { api } = client({ scenario: 'unpriced' });
    const s = await api.system();
    expect(s.checks.find((c) => c.id === 'pricing')?.status).toBe('warn');
    expect(s.quarantine.reduce((n, q) => n + q.count, 0)).toBe((await api.overview()).data.quarantined_records);
    await api.removeHooks();
    const after = await api.system();
    expect(after.checks.find((c) => c.id === 'statusline')?.status).toBe('warn');
    expect((await api.audit()).items[0].action).toBe('hooks.uninstall');
  });

  test('settings that the server would refuse are rejected and leave the stored settings alone', async () => {
    const { api } = client();
    const s = await api.settings();
    await expect(api.saveSettings({ ...s, currency: { code: 'zl', usd_rate: 4 } })).rejects.toMatchObject({ code: 'invalid', status: 400 });
    await expect(api.saveSettings({ ...s, alerts: { ...s.alerts, limit_thresholds: [120] } })).rejects.toMatchObject({ code: 'invalid' });
    expect((await api.settings()).currency.code).toBe('USD');
    const saved = await api.saveSettings({ ...s, currency: { code: 'PLN', usd_rate: 4.05 }, retention: { ...s.retention, requests_days: 0 } });
    expect(saved.currency.code).toBe('PLN');
  });

  test('the audit log pages and its chain verifies, unless it was tampered with', async () => {
    const { api } = client();
    const first = await api.audit({ limit: 10, offset: 0 });
    const second = await api.audit({ limit: 10, offset: 10 });
    expect(first.total).toBeGreaterThan(20);
    expect(first.items[0].ts).toBeGreaterThanOrEqual(second.items[0].ts);
    expect(new Set([...first.items, ...second.items].map((e) => e.id)).size).toBe(20);
    expect(first.chain_ok).toBe(true);
    await api.createBackup();
    expect((await api.audit({ limit: 1 })).chain_ok).toBe(true);
    expect((await client({ scenario: 'tampered' }).api.audit()).chain_ok).toBe(false);
  });

  test('purge needs exactly one selector and reports what it removed', async () => {
    const { api } = client();
    await expect(api.purge({ project: 1, session: null, before: null, everything: true })).rejects.toMatchObject({ code: 'invalid' });
    const projects = await api.projects();
    const p = projects[0];
    const report = await api.purge({ project: p.id, session: null, before: null, everything: false });
    expect(report.sessions).toBe(p.sessions);
    expect(report.requests).toBe(p.usage_total.requests);
    expect(report.aggregates).toBeGreaterThan(0);
    expect((await api.projects()).find((x) => x.id === p.id)?.sessions ?? 0).toBe(0);
    const all = await api.purge({ project: null, session: null, before: null, everything: true });
    expect(all.alerts).toBeGreaterThan(0);
    expect((await api.sessions({ limit: 10 })).total).toBe(0);
    expect((await api.audit({ limit: 1 })).items[0].action).toBe('data.purge');
  });

  test('a rescan starts reading the files again', async () => {
    const { api } = client();
    const st = await api.rescan();
    expect(st.backfill_running).toBe(true);
    expect(st.files_done).toBe(0);
  });

  test('the expired scenario refuses calls once the session has run out', async () => {
    let now = NOW;
    const { api } = client({ scenario: 'expired', clock: () => now });
    expect((await api.settings()).onboarding_done).toBe(true);
    now += 60_000;
    await expect(api.settings()).rejects.toMatchObject({ code: 'unauthorized', status: 401 });
  });

  test('keepalive sets the desired state of both parts, is audited and goes with disconnecting', async () => {
    const { api } = client();
    const off = await api.setKeepalive({ session: false, agents: true, cache_guard: true, keep_warm: true, keep_warm_hours: 6 });
    expect(off).toMatchObject({ keepalive_installed: false, keepalive_agents_installed: true, cache_guard_installed: true, keep_warm_installed: true, keep_warm_hours: 6, session_hooks_installed: true });
    expect((await api.system()).hooks.keepalive_agents_installed).toBe(true);
    expect((await api.audit()).items[0]).toMatchObject({ action: 'keepalive.set', detail: { session: false, agents: true, cache_guard: true, keep_warm: true, keep_warm_hours: 6 } });
    expect((await api.setKeepalive({ session: true, agents: true, cache_guard: false, keep_warm: true, keep_warm_hours: null })).keep_warm_hours).toBe(6);
    await expect(api.setKeepalive({ session: true, agents: true, cache_guard: false, keep_warm: true, keep_warm_hours: 13 })).rejects.toMatchObject({ code: 'invalid', status: 400 });
    await api.installHooks({ statusline: true, session_hooks: true, service: false });
    expect((await api.system()).hooks.keepalive_installed).toBe(true);
    expect(await api.removeHooks()).toMatchObject({ keepalive_installed: false, keepalive_agents_installed: false, keep_warm_installed: false, cache_guard_installed: false });
  });

  test('keep-warm of a session follows the default, its own choice and the switch, and is audited', async () => {
    const { api } = client();
    const all = (await api.sessions({ limit: 1000 })).items;
    const states = await Promise.all(all.map(async (s) => ({ id: s.id, k: await api.sessionKeepWarm(s.id), cache: (await api.session(s.id)).status?.cache ?? null })));
    for (const { k, cache } of states) expect(k.cache_expires_at).toBe(cache?.expires_at ?? null);
    expect(states.map((s) => s.k.state)).toEqual(expect.arrayContaining(['holding', 'ready', 'unavailable']));
    const { id, k } = states.find((s) => s.k.state === 'holding')!;
    expect(k).toMatchObject({ default_hours: 4, chosen_hours: null });
    expect((await api.session(id)).events.some((e) => e.event === 'SessionEnd')).toBe(false);
    const six = await api.setSessionKeepWarm(id, { hours: 6 });
    expect(six).toMatchObject({ state: 'holding', chosen_hours: 6, until: k.until! + 2 * 3_600_000 });
    expect((await api.audit()).items[0]).toMatchObject({ action: 'keep_warm.set', target: id, detail: { hours: 6 } });
    expect(await api.setSessionKeepWarm(id, { hours: 0 })).toMatchObject({ state: 'off', chosen_hours: 0, until: null });
    expect(await api.setSessionKeepWarm(id, { hours: null })).toEqual(k);
    await expect(api.setSessionKeepWarm(id, { hours: 1 })).rejects.toMatchObject({ code: 'invalid', status: 400 });
    await expect(api.sessionKeepWarm('missing')).rejects.toMatchObject({ code: 'not_found', status: 404 });
    await api.setKeepalive({ session: true, agents: true, cache_guard: false, keep_warm: false, keep_warm_hours: null });
    expect((await api.sessionKeepWarm(id)).state).toBe('disabled');
  });

  test('the demo scenario reports demo mode and refuses to change Claude Code settings, as kanjo demo does', async () => {
    const { api } = client({ scenario: 'demo' });
    expect((await api.health()).demo).toBe(true);
    const s = await api.system();
    expect(s.demo).toBe(true);
    expect(s.hooks.statusline_installed).toBe(false);
    expect((await api.settings()).onboarding_done).toBe(false);
    await expect(api.installHooks({ statusline: true, session_hooks: true, service: false })).rejects.toMatchObject({ code: 'disabled', status: 403 });
    await expect(api.removeHooks()).rejects.toMatchObject({ code: 'disabled', status: 403 });
    await expect(api.setKeepalive({ session: true, agents: false, cache_guard: false, keep_warm: false, keep_warm_hours: null })).rejects.toMatchObject({ code: 'disabled', status: 403 });
    expect((await client().api.system()).demo).toBe(false);
  });
});
