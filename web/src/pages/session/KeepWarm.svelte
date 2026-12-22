<script lang="ts">
  import { queries } from '../../lib/api/queries';
  import { useQuery } from '../../lib/api/query.svelte';
  import { fmt, i18n, t } from '../../lib/i18n/index.svelte';
  import { choices, describe, shown, type Choice } from '../../lib/keep-warm';
  import { href } from '../../lib/router';
  import { api, cache, describeError } from '../../lib/stores/app.svelte';
  import Card from '../../lib/ui/Card.svelte';
  import Icon from '../../lib/ui/Icon.svelte';
  import InlineHelp from '../../lib/ui/InlineHelp.svelte';
  import Select from '../../lib/ui/Select.svelte';

  let { id, active }: { id: string; active: boolean } = $props();
  const status = useQuery(() => queries.sessionKeepWarm(id));
  const k = $derived(status.data);
  /** The choice being saved, shown until the server answers. */
  let saving = $state<Choice | null>(null);
  let error = $state<string | null>(null);
  let queue = Promise.resolve();

  // A hold ends without a live event, so the state is read again on every tick of the shared clock.
  function refresh() {
    if (document.visibilityState === 'visible') void status.refetch();
  }
  $effect(() => {
    if (i18n.now) refresh();
  });

  function choose(v: Choice) {
    saving = v;
    queue = queue.then(() => save(v));
  }

  async function save(v: Choice) {
    error = null;
    try {
      const next = await api().setSessionKeepWarm(id, { hours: v === 'default' ? null : v });
      cache.update(queries.sessionKeepWarm(id).key, () => next);
      cache.invalidate(['system']);
    } catch (e) {
      error = t('pages.session.keep_warm.failed', { message: describeError(e) });
    } finally {
      if (saving === v) saving = null;
    }
  }
</script>

<svelte:document onvisibilitychange={refresh} />

{#if k ? shown(k, active) : active && status.error}
  <Card id="keep-warm" title={t('pages.session.keep_warm.title')}>
    {#snippet actions()}<InlineHelp text={t('pages.session.keep_warm.help')} label={t('pages.session.keep_warm.title')} />{/snippet}
    {#if k}
      <div class="body">
        <div class="now">
          {#if k.state === 'holding' && k.until !== null}<p class="left">{t('pages.session.keep_warm.left', { duration: fmt.duration(k.until - i18n.now) })}</p>{/if}
          <p class={['state', k.state]}>
            <Icon name={k.state === 'holding' || k.state === 'ready' ? 'clock' : 'info'} size={16} />
            <span>
              {describe(k)}
              {#if k.state === 'disabled'}<a href={href('/settings', { section: 'keepalive' })}>{t('pages.session.keep_warm.open_settings')}</a>{/if}
            </span>
          </p>
        </div>
        {#if k.state !== 'disabled'}
          <Select label={t('pages.session.keep_warm.label')} bind:value={() => saving ?? k.chosen_hours ?? 'default', choose} options={choices(k)} />
        {/if}
      </div>
      {#if error}<p class="err" role="alert">{error}</p>{/if}
    {:else}
      <p class="err" role="alert">{describeError(status.error)}</p>
    {/if}
  </Card>
{/if}

<style>
  .body {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-4) var(--sp-5);
  }
  .now {
    flex: 1 1 280px;
    min-width: 0;
  }
  .left {
    font-size: var(--fs-xl);
    font-weight: var(--fw-semibold);
    letter-spacing: var(--tracking-tight);
    font-variant-numeric: tabular-nums;
  }
  .state {
    display: flex;
    gap: var(--sp-2);
    align-items: flex-start;
    max-width: 72ch;
    color: var(--ink-2);
    font-size: var(--fs-sm);
  }
  .state :global(svg) {
    flex: none;
    margin-top: 2px;
    color: var(--ink-3);
  }
  .state.holding :global(svg) {
    color: var(--good-ink);
  }
  .err {
    margin-top: var(--sp-2);
    color: var(--critical-ink);
    font-size: var(--fs-sm);
  }
</style>
