import { render } from 'svelte/server';
import { afterEach, expect, test } from 'vitest';
import { ApiClient } from '../../lib/api/client';
import { createMock } from '../../lib/mock/index';
import { app } from '../../lib/stores/app.svelte';
import StateBanners from './StateBanners.svelte';

afterEach(() => {
  app.demo = false;
});

test('without a status line reading, a real server offers to connect it and a demo server does not', async () => {
  const mock = createMock({ scenario: 'nostatusline', latencyMs: 0 });
  const overview = await new ApiClient({ baseUrl: 'http://127.0.0.1:7341/api/v1/', fetch: mock.fetch }).overview();
  const body = () => render(StateBanners, { props: { overview, ingest: null } }).body;

  expect(body()).toContain('Connect the status line');
  app.demo = true;
  expect(body()).not.toContain('Connect the status line');
});
