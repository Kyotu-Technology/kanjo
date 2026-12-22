<script lang="ts">
  import type { KeepaliveRequest } from '../../lib/api/contract';
  import { queries } from '../../lib/api/queries';
  import { useQuery } from '../../lib/api/query.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { asApiError } from '../../lib/api/errors';
  import { hourOptions } from '../../lib/keep-warm';
  import { href } from '../../lib/router';
  import { api, app, cache, describeError } from '../../lib/stores/app.svelte';
  import Card from '../../lib/ui/Card.svelte';
  import Icon from '../../lib/ui/Icon.svelte';
  import Select from '../../lib/ui/Select.svelte';
  import Skeleton from '../../lib/ui/Skeleton.svelte';
  import Switch from '../../lib/ui/Switch.svelte';

  const MIN_CLAUDE_CODE = '2.1.335';
  const system = useQuery(() => queries.system());
  let hooks = $derived(system.data?.hooks);
  const demo = $derived(app.demo || !!system.data?.demo);
  let busy = $state(false);
  let error = $state<string | null>(null);
  /** The hours being saved, shown until the server answers. */
  let savingHours = $state<number | null>(null);
  let queue = Promise.resolve();

  function set(change: Partial<KeepaliveRequest>) {
    savingHours = change.keep_warm_hours ?? savingHours;
    queue = queue.then(() => save(change));
  }

  async function save(change: Partial<KeepaliveRequest>) {
    if (!hooks) return;
    const r: KeepaliveRequest = {
      session: hooks.keepalive_installed,
      agents: hooks.keepalive_agents_installed,
      cache_guard: hooks.cache_guard_installed,
      keep_warm: hooks.keep_warm_installed,
      keep_warm_hours: null,
      ...change,
    };
    busy = true;
    error = null;
    try {
      hooks = await api().setKeepalive(r);
      cache.invalidate(['system']);
    } catch (e) {
      const tooOld = asApiError(e).message.includes(MIN_CLAUDE_CODE);
      error = tooOld ? t('settings.keepalive.too_old', { version: MIN_CLAUDE_CODE }) : t('settings.keepalive.failed', { message: describeError(e) });
    } finally {
      busy = false;
      if (savingHours === change.keep_warm_hours) savingHours = null;
    }
  }
</script>

<Card id="keepalive" title={t('settings.keepalive.title')} subtitle={t('settings.keepalive.subtitle')}>
  {#snippet actions()}<span class="beta">{t('settings.keepalive.beta')}</span>{/snippet}
  {#if hooks}
    {@const h = hooks}
    {#if demo}<p class="note"><Icon name="info" size={16} /><span>{t('settings.keepalive.demo')}</span></p>{/if}
    <div class="rows">
      <Switch
        bind:checked={() => h.keepalive_installed, (session) => set({ session })}
        label={t('settings.keepalive.session')}
        description={t('settings.keepalive.session_help', { version: MIN_CLAUDE_CODE })}
        disabled={demo || busy}
      />
      <Switch
        bind:checked={() => h.keepalive_agents_installed, (agents) => set({ agents })}
        label={t('settings.keepalive.agents')}
        description={t('settings.keepalive.agents_help')}
        disabled={demo || busy}
      />
      <div class="warm">
        <Switch
          bind:checked={() => h.keep_warm_installed, (keep_warm) => set({ keep_warm })}
          label={t('settings.keepalive.warm')}
          description={t('settings.keepalive.warm_help', { version: MIN_CLAUDE_CODE })}
          disabled={demo || busy}
        />
        {#if h.keep_warm_installed}
          <Select
            label={t('settings.keepalive.warm_hours')}
            bind:value={() => savingHours ?? h.keep_warm_hours, (keep_warm_hours) => set({ keep_warm_hours })}
            options={[{ value: 0, label: t('settings.keepalive.warm_chosen') }, ...hourOptions()]}
            disabled={demo}
          />
          <p class="hint">{t('settings.keepalive.warm_hours_help')}</p>
        {/if}
        {#if !h.statusline_installed && !demo}
          <p class="note warn"><Icon name="info" size={16} /><span>{t('settings.keepalive.warm_statusline')} <a href={href('/system')}>{t('settings.keepalive.warm_connect')}</a></span></p>
        {/if}
      </div>
      <Switch
        bind:checked={() => h.cache_guard_installed, (cache_guard) => set({ cache_guard })}
        label={t('settings.keepalive.guard')}
        description={t('settings.keepalive.guard_help')}
        disabled={demo || busy}
      />
    </div>
    {#if error}<p class="err" role="alert">{error}</p>{/if}
    <p class="hint">{t('settings.keepalive.note')}</p>
  {:else if system.error}
    <p class="err" role="alert">{describeError(system.error)}</p>
  {:else}
    <Skeleton lines={3} />
  {/if}
</Card>

<style>
  .beta {
    padding: 1px 8px;
    border-radius: var(--r-pill);
    background: var(--surface-3);
    color: var(--ink-2);
    font-size: var(--fs-xs);
    font-weight: var(--fw-semibold);
  }
  .rows > :global(*) {
    padding: var(--sp-3) 0;
  }
  .rows > :global(* + *) {
    border-top: 1px solid var(--line);
  }
  .warm {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--sp-2);
  }
  .warm > :global(.row) {
    width: 100%;
    padding: 0;
  }
  .err {
    margin-top: var(--sp-2);
  }
  .rows ~ .hint {
    margin-top: var(--sp-3);
  }
</style>
