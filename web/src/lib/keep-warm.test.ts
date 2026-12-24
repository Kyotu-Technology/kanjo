import { expect, test } from 'vitest';
import type { SessionKeepWarm } from './api/contract';
import { choices, describe, shown } from './keep-warm';

const warm = (k: Partial<SessionKeepWarm>): SessionKeepWarm => ({ state: 'ready', default_hours: 4, chosen_hours: null, until: null, cache_expires_at: 1, ...k });

test('a session offers the default, off and 2 to 12 hours', () => {
  expect(choices(warm({})).map((c) => c.label)).toEqual(['Default (4 h)', 'Off', '2 h', '3 h', '4 h', '5 h', '6 h', '7 h', '8 h', '9 h', '10 h', '11 h', '12 h']);
  expect(choices(warm({ default_hours: 0 }))[0]).toEqual({ value: 'default', label: 'Default (off)' });
});

test('only a session that is over and has no cache to keep is left out', () => {
  expect(shown(warm({ state: 'unavailable' }), false)).toBe(false);
  expect(shown(warm({ state: 'disabled', cache_expires_at: null }), false)).toBe(false);
  expect(shown(warm({ state: 'unavailable', cache_expires_at: null }), true)).toBe(true);
  for (const state of ['disabled', 'off', 'ready', 'holding', 'ended'] as const) expect(shown(warm({ state }), false), state).toBe(true);
});

test('every state reads as a sentence', () => {
  const until = new Date(2026, 10, 26, 19, 5).getTime();
  expect(describe(warm({ state: 'holding', until }))).toBe('The cache is kept warm until 19:05.');
  expect(describe(warm({ chosen_hours: 6 }))).toContain('6 h');
  expect(describe(warm({ state: 'unavailable' }))).toContain('5 minutes');
  expect(describe(warm({ state: 'unavailable', cache_expires_at: null }))).toContain('next turn ends');
  for (const state of ['disabled', 'off', 'ended'] as const) expect(describe(warm({ state }))).toMatch(/^[A-Z].*\.$/);
});
