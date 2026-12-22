import type { SessionKeepWarm } from './api/contract';
import { fmt, t } from './i18n/index.svelte';

/** Hours a session can be kept warm: the cache lives one hour by itself, and after 12 the wakes cost nearly as much as writing it again. */
const HOURS = [2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];

const hoursText = (hours: number) => t('units.h', { h: hours });

export const hourOptions = () => HOURS.map((h) => ({ value: h, label: hoursText(h) }));

/** What the control of one session offers; `default` stands for no choice of its own. */
export type Choice = 'default' | number;

export function choices(k: SessionKeepWarm): { value: Choice; label: string }[] {
  const byDefault = k.default_hours ? hoursText(k.default_hours) : t('pages.session.keep_warm.default_off');
  return [{ value: 'default', label: t('pages.session.keep_warm.default', { hours: byDefault }) }, { value: 0, label: t('pages.session.keep_warm.off_option') }, ...hourOptions()];
}

/** A session that is over and whose cache Kanjo knows nothing about, or that lives 5 minutes, has nothing to keep warm. */
export function shown(k: SessionKeepWarm, active: boolean): boolean {
  return active || (k.state !== 'unavailable' && k.cache_expires_at !== null);
}

/** The state as a sentence. */
export function describe(k: SessionKeepWarm): string {
  switch (k.state) {
    case 'disabled':
      return t('pages.session.keep_warm.disabled');
    case 'off':
      return t('pages.session.keep_warm.off');
    case 'unavailable':
      return t(k.cache_expires_at === null ? 'pages.session.keep_warm.unknown' : 'pages.session.keep_warm.short');
    case 'ready':
      return t('pages.session.keep_warm.ready', { hours: hoursText(k.chosen_hours ?? k.default_hours) });
    case 'holding':
      return k.until === null ? '' : t('pages.session.keep_warm.holding', { time: fmt.time(k.until) });
    case 'ended':
      return t('pages.session.keep_warm.ended');
  }
}
