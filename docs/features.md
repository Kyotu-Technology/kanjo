# What Kanjo answers

This page describes what the dashboard and the command line show, how far each figure can be trusted, and where the data comes from. The [README](../README.md) has the short version; installing and connecting Claude Code is described in [install.md](install.md).

Kanjo is an independent open-source project published by Kyotu Technology, not a product of Anthropic. "Claude" and "Claude Code" are Anthropic's names for its products.

A developer on a Pro, Max or Ultra subscription, on a Team seat, or on API billing directly or through a gateway, wants to know whether today's work will run into a limit. Someone in finance or operations wants to know what Claude Code costs and whether the plan is the right one. The dashboard is organised around those questions. It is available in English and Polish, with light and dark themes and a mobile layout.

## When will I hit my limit?

Claude Code reports the official 5-hour and 7-day usage percentages to its status line, and Kanjo records each reading. From the pace of the last few hours it forecasts when each limit runs out ("at this pace the 5-hour limit runs out today at 16:10"), shows when each one resets, and works out a daily budget until the weekly reset, so you can see whether to slow down on Tuesday rather than discover it on Thursday. It also tracks what one percent of the weekly limit buys at API prices, week by week, which shows whether the limit stretches further or less far as your way of working changes. 5-hour blocks are drawn on a timeline anchored to the real reset times.

![The Limits page: 5-hour and weekly meters, the daily budget until the weekly reset, 5-hour blocks of the last week and what one percent of the weekly limit buys](screenshots/limits.png)
*The Limits page.*

## What did this cost, and where did it go?

Every request in Claude Code's transcripts is priced at API list prices, so you see cost today, this week and this month, a spending rate per hour and a projection for the current 5-hour block. The Usage page breaks the cost down by project, model, subagent, skill, MCP server and tool, as well as by git branch, by request source (the part of Claude Code that sent the request, such as the main conversation or a compaction) and by client once you assign projects to clients. A period comparison explains what grew: this week against the same point last week, or this month against last month, by project, model and agent. Heatmaps show cost by weekday and hour and over the last twelve months. Days, weeks and months follow the system time zone, including the days on which daylight saving time starts or ends. Input, output, cache reads and both cache-write lifetimes are kept separately.

![The Usage page: cost over time by model, breakdown by project, cost by weekday and hour, what changed since last week and a calendar heatmap](screenshots/usage.png)
*The Usage page.*

## Is our plan the right one?

Kanjo compares the API-equivalent value of your usage with the price of your subscription (you choose the plan and can enter what you actually pay). It then suggests keeping the plan, moving up a tier because you keep reaching the limits, moving down because the limits are rarely used, or switching to API billing because the work would cost less there. The tiers are Pro, Max and Ultra for an individual subscription and the Standard and Premium seats of the Team plan. Kanjo starts from the plan's monthly list price, per seat for Team; Enterprise and custom plans have no list price in Kanjo, so enter what you pay.

## Where are we wasting money?

The Insights page suggests a cheaper model mix where one fits, for example a smaller model for short replies or for a particular subagent, with an estimated saving. It lists sessions that are close to their context limit, and the alert engine flags cost spikes, runaway sessions and agent loops.

The Cache page shows how much of what is sent to the model comes back from the prompt cache, today, over 7 and over 30 days, per project and session, and when the cache broke, why: Claude Code's reported cause of the miss, and changes to CLAUDE.md, settings, plugins or the set of tools that line up with it. It also finds cache expiries: requests that came after the cache lifetime of their conversation (1 hour for a main session, 5 minutes for an agent, or what its latest cache write chose) and wrote the context again instead of reading it. They are counted from request rows, so agents are covered, and grouped as a main session waiting on background work, an agent, or an idle main session, with the tokens written again and an estimated cost. A sentence at the top says how many could have been avoided and which keepalive switch would do it, so anyone can check whether Claude Code does this to them. For an idle session that is keep-warm. For a main session, waiting or idle, only expiries of a 1-hour cache whose session went on within 12 hours count as avoidable. The thresholds are estimates. Insights keeps a short cache summary that links to the page.

![The Cache page: cache reuse, expiries by day and by kind with their extra cost, and what the keepalive saved](screenshots/cache.png)
*The Cache page.*

![The Insights page: plan fit, value per month against the subscription, cheaper models for routine work, sessions close to their context limit and cache reuse](screenshots/insights.png)
*The Insights page.*

## Will someone tell me before it happens?

Alerts fire at limit thresholds (80, 90 and 95 percent by default, once per window), when the forecast says a limit will run out before it resets, when a budget is close or exceeded, on cost anomalies, a cold cache and long contexts. Budgets can be set for all usage, a project or a client, per day, week or month. Alerts appear in the dashboard and as desktop notifications, and can ring the terminal bell when the server runs in a terminal (`kanjo serve`; under the background service there is no terminal, and Settings says so). Nothing is sent by e-mail or to a chat service.

## And inside Claude Code itself?

`kanjo up` installs a status line that shows the model, the session cost, both limits and the time to their reset, and the cache state when Claude Code reports it, for example:

```
Opus | $1.23 | 5h 42% 59m | 7d 63% 2d23h
```

When Claude Code reports when the prompt cache expires, the status line prints a second line with a countdown, such as `cache 12m 123K` (minutes left and the tokens a cold resend would write; green from 10 minutes, yellow below) or `cache expired 80K` in red. This line is printed in chain mode too, and the first line then has no cache segment. With [keep-warm](#keep-warm) switched on, its state follows on the same line.

If you already use a status line of your own, Kanjo goes in front of it in chain mode: it records the payload, then runs your command with the same input and shows its output, so your status line keeps working. Your command can run `kanjo statusline` itself, for example to add something to Kanjo's line: that inner run prints only Kanjo's line, and records and chains nothing. A command that takes longer than 2 seconds is ended together with the processes it started, and Kanjo's own line is shown.

### Prompt cache keepalive

Claude Code keeps the prompt cache of a session for an hour, and of a workflow agent for five minutes, from the last request. A session that waits on a subagent or a workflow for longer, or that you come back to later, pays for the whole context again when it resumes. Kanjo can prevent this, and it is the only feature that makes the model answer: it is off by default and marked beta. In Settings, "Prompt cache keepalive" has a switch for each case: the main session, workflow agents and [keep-warm](#keep-warm). The main session switch adds a `Stop` hook that, when background subagents or workflows are running, wakes the session 50 minutes after its turn ended with a request to reply with one word; that turn reads the cache and renews it, and costs a small part of the context a rewrite would. A cache that lives 5 minutes is not kept. It wakes at 50 minutes because Claude Code compacts an idle conversation of 200K tokens or more at about 54 minutes. The same command runs on `UserPromptSubmit`, where it pauses the wait so a turn is not interrupted by the wake of the turn before it, and on `StopFailure` and `Interrupt`, where the wait goes on, because a turn that ends in an API error or an interruption has no `Stop`. Only a `Stop` reports what still runs, so after such a turn the session can be woken once although the background work has finished. The workflow agents switch adds a `SubagentStart` hook that tells each workflow agent never to wait longer than 240 seconds in one reply, the waits of all its calls added up, and sets `BASH_MAX_TIMEOUT_MS` and `BASH_DEFAULT_TIMEOUT_MS` to 240000 in the `env` of `settings.json`, keeping a value the user set there. The Cache page shows how many times the hook woke a session, how many wakes were followed by a request that read the cache, how many were needed because you came back more than an hour after the last request before that wake, what the wake turns cost and an estimated saving, which counts one rewrite for a chain of wakes. A session is not woken more than 12 hours after its last real turn, even when background work never ends. Both the main session switch and keep-warm need Claude Code 2.1.335 or newer.

### Keep warm

You miss that a session has finished, an hour passes, and continuing it writes the whole context to the cache again. Keep-warm (beta, off by default) keeps the cache of an idle session warm for a number of hours after its last turn. In Settings you switch it on and choose the default for every session: 4 hours at first, 2 to 12, or only the sessions you choose. One hour is not offered because the cache lives that long by itself, and 12 is the most because by then the wakes can have cost most of the rewrite they prevent, depending on the model. The page of a session in the dashboard has a Keep warm card that sets other hours for that session, switches it off or returns it to the default; `kanjo warm` does the same in a terminal, and `! kanjo warm 6` inside Claude Code.

The hours count from the end of the last turn that was not a wake. The wakes do not extend them; any other completed turn starts them again, also one Claude Code starts itself, such as a `/loop` iteration or the report of a finished background task. Every 50 minutes the waiting hook, the same one the main session switch installs, wakes the session with a fixed message that asks for one word, no tools and no further work, never while a turn runs. The wake turn has the permissions of the session. It does so only while the cache is still warm, lives an hour and would expire before the hours are over, so a laptop that slept past the expiry causes no wake. A cache that lives 5 minutes, as with an API key or usage credits beyond the plan, is not kept warm. The cache state comes from Kanjo's status line. Where Claude Code draws none (sessions served by `claude remote-control`, the desktop app, editors) the waiting hook works it out from the session's transcript: the time, the cache figures and the model of the last request. Such a session is known to Kanjo once its first turn has ended. A conversation that was compacted counts as cold until its next request. Runs nobody attends (`claude -p`, the Agent SDK) are never held, unless Remote Control is connected to the session.
A change of the hours reaches a waiting session at its next check, within 15 seconds once the 50 minutes have passed, as long as its cache is still warm; after the cache has expired it does nothing until the next turn. Switching keep-warm off in Settings reaches waiting sessions the same way; switching it on takes effect for a session when its next turn ends. A turn you interrupt does not start the hours; those of the turn before it go on, unless the cache expired during it. The hold ends until the next completed turn when a wake turn is interrupted or ends in an API error, and when another `UserPromptSubmit` hook rejects a prompt, because no turn follows it. Switching the model without sending a prompt goes unnoticed: each model has its own cache, so the next wake writes the context for the new one. A turn that another `Stop` hook keeps going looks ended to Kanjo, so if it makes no request for 50 minutes it can get a wake. A session stopped at a permission prompt or a question is not covered, because Claude Code runs no `Stop` hook there, and neither is a closed session.

Every wake is a real model turn. It uses a little of your quota, adds a short exchange to the transcript and runs your other `Stop` hooks, a notification sound for example.

The status line shows the state behind the countdown, while the cache is warm:

| Status line | Meaning |
| --- | --- |
| `cache 12m 123K \| warm 3h12m left` | The session is idle and kept warm for that much longer |
| `cache 58m 123K \| warm 4h` | The 4 hours start when the next turn ends |
| `cache 58m 123K \| warm off` | Switched off for this session |
| `cache 4m 123K \| warm n/a` | The cache cannot be kept warm, because it lives 5 minutes |

Nothing is added when keep-warm is off in Settings or the hours have run out. While a Kanjo server runs and colour is on, the segment is a link to the page of the session, which terminals with hyperlink support open on Ctrl or Cmd + click. A status line can only open a link, so the choice itself is made on the page.

### Confirm before a cold resend

Another switch, "confirm before a cold resend" (beta, off by default), adds a `UserPromptSubmit` hook. When the prompt cache of the session has expired and sending the next prompt would write at least 50,000 tokens to it again, the hook holds that prompt and shows how long ago the cache expired, the tokens and an estimated cost (left out for an unpriced model or an unknown cache lifetime). Sending the prompt again within 2 minutes passes it; the original prompt is shown in Claude Code so it can be copied. Runs nobody attends, such as `claude -p` and the Agent SDK, are never held. A message Claude Code writes itself (the report of a finished background task or workflow, a message from another session, a channel message) is never held, and neither is any prompt of a session whose last turn ended with background work running or a scheduled prompt such as a `/loop` iteration pending. Claude Code's own messages are recognised by the tag they start with (`<task-notification>`, `<cross-session-message>`, `<channel>`), which is the only use the hook makes of the prompt: the text is not stored, logged or passed on. The pending work comes from the `Stop` hook, which notes in an empty file (kept through a compaction, removed when a session starts or ends) whether Claude Code listed background tasks or scheduled prompts, without reading their commands or prompts. While that file is there, a prompt you type is not held either, which includes a session with a long-running background command such as a development server. The hook works from the cache state the status line records for each session, so a session without a status line is never held: what the transcript tells has no figure for the tokens of a resend.

## Can I get the numbers out?

The command line prints the same reports as the dashboard (`kanjo daily`, `weekly`, `monthly`, `session`, `blocks`, `status`) as tables or, with `--json`, as JSON; all of them except `status` also print CSV with `--csv`. The JSON of the period reports follows the shapes of ccusage's `--json` output (modelled on its documentation, not tested against ccusage itself). `kanjo export` writes the usage, breakdown, sessions, blocks, turns, alerts and audit views to CSV or JSON, and the same views are available from the local JSON API under `/api/v1`, described in [docs/api.md](api.md).

## How far each number can be trusted

Every figure in Kanjo carries one of three labels, in the dashboard and in the command line.

**Official** figures come from Claude Code itself: the 5-hour and weekly limit percentages, their reset times and the session cost that Claude Code reports to its status line. Kanjo stores them as they arrive.

**Estimates** are worked out by Kanjo: forecasts, the daily budget, plan advice, savings from a different model mix, and limit percentages calibrated from history when no status line reading exists.

**Lower bounds** (shown as "At least") are costs summed from the transcripts at API list prices. The transcripts are the only record of individual requests, but they can miss some (retries or interrupted responses, for example), so the real figure is at least the one shown. A model that is missing from the price table is never counted as free and never given a guessed price: its requests are counted as unpriced and the dashboard says so.

Two more things are worth knowing. API list prices are what the work would cost on pay-as-you-go billing; on a subscription you pay the plan price, which is why Kanjo shows both. And the limit percentages only exist when Claude Code sends them to the status line, which its documentation says it does for Pro, Max and Ultra subscriptions and behind a Claude apps gateway that sets a spend limit, after the first response of a session and while a session runs. A verified Ultra account has no 5-hour limit, only the weekly one, so with Ultra chosen in Settings Kanjo makes no 5-hour estimate and, when Claude Code reports no 5-hour reading, judges the plan by the weekly peak alone. On Max, Ultra and Team Premium seats, Fable models may use at most half of the weekly limit; the status line has no separate reading for that cap, so Kanjo does not show it. Without the status line installed, Kanjo can only estimate the 5-hour use from past blocks.

## How it works

Kanjo has three sources, all on the local machine. The **transcripts** that Claude Code writes under `~/.claude/projects` hold one record per request with its model and token counts; Kanjo imports the history once and then watches the files, reading only what was appended. The **status line payload** that Claude Code passes to `kanjo statusline` on every update carries the official limit percentages, the session cost, context usage and cache information. The **session hooks** mark when sessions start and end. Claude Code runs the status line and hook commands itself, so they are kept fast: they open no database, only append the payload to a spool file in the data directory (the status line also prints its text), and the collector moves it into the database.

```mermaid
flowchart LR
    subgraph cc["Claude Code"]
        T["Transcripts<br/>~/.claude/projects"]
        S["Status line payload"]
        H["Session hooks"]
    end
    S -->|"kanjo statusline"| SP["Spool files"]
    H -->|"kanjo hook"| SP
    T -->|"file watcher,<br/>usage numbers only"| C["Collector<br/>(kanjo serve)"]
    SP --> C
    C --> DB[("Encrypted database<br/>SQLCipher")]
    DB --> A["Analytics, alerts,<br/>insights"]
    A --> API["Local HTTP API<br/>127.0.0.1, access token"]
    API --> UI["Web dashboard"]
    API --> SCR["Your scripts"]
    A --> N["Desktop notifications"]
    DB --> CLI["Command-line reports"]
```

The code is a Rust workspace of eight crates with one job each: `kanjo-core` (types, storage, prices), `kanjo-ingest` (transcript parsing and watching), `kanjo-analytics` (every report), `kanjo-alerts` (alerts, budgets and insights), `kanjo-ops` (keys, audit, retention, backups, price import), `kanjo-setup` (Claude Code integration, the service, `kanjo doctor`), `kanjo-server` (HTTP API and the embedded UI) and `kanjo-cli` (the `kanjo` binary). The dashboard is a Svelte application in `web/`, built before the binary and embedded in it, so it loads nothing from the internet. [docs/architecture.md](architecture.md) explains the design and [docs/api.md](api.md) the HTTP API.
