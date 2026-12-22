import { expect, test } from 'vitest';

/** Two rows with the same key stop the whole page, and events of parallel agents share a millisecond. */
const sources = import.meta.glob('./**/*.svelte', { query: '?raw', import: 'default', eager: true }) as Record<string, string>;

test('no list is keyed by a time', () => {
  const bad = Object.entries(sources).flatMap(([f, src]) => (src.match(/\{#each [^}]*\([^}]*\.ts\b[^}]*\)\}/g) ?? []).map((m) => `${f}: ${m}`));
  expect(Object.keys(sources).length).toBeGreaterThan(50);
  expect(bad).toEqual([]);
});
