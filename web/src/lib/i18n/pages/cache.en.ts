import { plural } from '../core';

/** Texts of the Cache page. */
export default {
  title: 'Cache',
  lede: 'Whether your prompt cache expires between requests, what writing it again costs, and whether keepalive would help.',
  verdict: {
    no_data: 'No cached requests in the last {days} days.',
    none: 'In the last {days} days the prompt cache never expired before Claude Code came back to it.',
    expired: plural({
      one: 'In the last {days} days the prompt cache expired once and about {tokens} tokens were written again (about {cost}, estimate).',
      other: 'In the last {days} days the prompt cache expired {count} times and about {tokens} tokens were written again (about {cost}, estimate).',
    }),
    expired_unpriced: plural({
      one: 'In the last {days} days the prompt cache expired once and about {tokens} tokens were written again.',
      other: 'In the last {days} days the prompt cache expired {count} times and about {tokens} tokens were written again.',
    }),
    idle_only: 'Keepalive would not have prevented any of them: each came after more than 12 hours away, or in a session whose cache lives only 5 minutes.',
    preventable: plural({ one: 'One of them could have been avoided with keepalive.', other: '{count} of them could have been avoided with keepalive.' }),
    switch_on: plural({
      one: 'One of them could have been avoided: keepalive for {parts} is off.',
      other: '{count} of them could have been avoided: keepalive for {parts} is off.',
    }),
    already_on: plural({
      one: 'One of them is of the kind keepalive prevents, and keepalive is already on; it may come from before you switched it on, or from a break or session your settings do not cover.',
      other: '{count} of them are of the kind keepalive prevents, and keepalive is already on; they may come from before you switched it on, or from breaks or sessions your settings do not cover.',
    }),
    action: 'Switch on keepalive',
    and: '{a} and {b}',
  },
  part: {
    session: 'the main session',
    agents: 'workflow agents',
    keep_warm: 'idle sessions',
  },
  tiles: {
    title: 'Cache reuse',
    today: 'Today',
    week: 'Last 7 days',
    month: 'Last 30 days',
  },
  daily: {
    title: 'Reuse and expiries by day',
    subtitle: 'Last 30 days',
    ratio: 'Reused from cache',
    expiries: 'Expiries',
    tokens: 'Written again',
    peak: plural({ one: 'Most expiries on {date}: {count}.', other: 'Most expiries on {date}: {count}.' }),
  },
  kinds: {
    title: 'Expiries by kind',
    subtitle: 'Last 30 days, estimate',
    count: 'Expiries',
    sessions: plural({ one: 'in {count} session', other: 'in {count} sessions' }),
    tokens: 'Written again',
    cost: 'Extra cost',
    prevented_by: 'Prevented by',
    nothing: 'Nothing',
    preventable: '{n} of {count} could have been avoided',
    keepalive_part: 'Keepalive for {part}',
    kind: {
      main_waiting: 'Main session waiting on background work',
      agent: 'Subagents and workflow agents',
      main_idle: 'Main session left idle',
    },
    about: {
      main_waiting: 'A subagent or workflow ran longer than the cache lasts, so the conversation that waited for it was written to the cache again.',
      agent: 'An agent waited longer than its 5-minute cache, for example on a long command, and wrote its context again.',
      main_idle: 'You came back after a break longer than the cache lasts. Keep warm covers breaks of up to 12 hours when the cache lives an hour.',
    },
  },
  recent: {
    title: 'Recent expiries',
    none: 'No expiries in the last 30 days.',
    col_when: 'When',
    col_session: 'Session',
    col_kind: 'Kind',
    col_agent: 'Agent type',
    col_gap: 'Pause',
    col_tokens: 'Written again',
    col_cost: 'Extra cost',
    gap: '{gap} (cache {ttl})',
    min_sec: '{m} min {s} s',
    kind: {
      main_waiting: 'Waiting on background work',
      agent: 'Agent',
      main_idle: 'Idle',
    },
  },
  summary: {
    title: 'Prompt cache',
    ratio: '{pct} reused from cache in the last 30 days',
    none: 'No cached requests in the last 30 days.',
    expiries: plural({ one: 'The cache expired once.', other: 'The cache expired {count} times.' }),
    no_expiries: 'The cache did not expire.',
    open: 'Open the Cache page',
  },
};
