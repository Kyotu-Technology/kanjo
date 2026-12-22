# HTTP API

The `kanjo` binary serves a JSON API under `/api/v1` for its own web UI, for scripts and for CI. It listens on the loopback interface unless told otherwise. All request and response bodies are the types defined in `crates/kanjo-core/src/api.rs` and `settings.rs`; the TypeScript equivalents are generated into `web/src/lib/api/bindings`.

Conventions: timestamps are Unix epoch milliseconds; money is USD; ratios run 0..1 and percentages 0..100. Read endpoints take the optional query parameters of `Query` (`from`, `to`, `project`, `model`, `agent`, `client`, `group`, `by`, `q`, `sort`, `limit`, `offset`, `period`, `lang`, `format`) and ignore the ones that do not apply. Without `from`/`to` an endpoint uses its natural default range (30 days for reports). Local days, weeks and months (buckets, labels, period boundaries, budgets, alert texts) follow the server's system time zone with the offset in force at each moment, so a range across a daylight saving change keeps every bucket on local midnight. Hourly totals are stored per UTC hour, so in a zone with a fractional offset (for example UTC+5:30) a day edge built from them is approximate to the hour. `limit` is clamped to 1..1000 and `offset` to 0..10000000; `from` after `to` and text parameters longer than 200 characters are refused with `400 invalid`.

## Signing in

Unless authentication is disabled for loopback in `config.toml`, every `/api` request except `/api/v1/health` needs a credential: the `kanjo_session` cookie or `Authorization: Bearer <access token>`. The access token lives in `access.token` in the data directory (owner-only). A missing or wrong credential yields `401 unauthorized`.

A browser signs in by opening `/?token=<value>` on any UI path. The server answers `303` to the same path without the `token` parameter and, when the value is right, sets the `kanjo_session` cookie (`HttpOnly; SameSite=Strict; Path=/`, plus `Secure` under TLS). The cookie is a derivative of the token, never the token itself. The value can be the access token, but neither `kanjo open` nor `kanjo up` ever puts the token into a URL. They use a login code instead: 32 random bytes as 64 lowercase hex characters, valid once and for two minutes, and accepted only by the server instance it was written for.

The login code flow works through two files in the data directory. A running server writes `server.json` (owner-only) with its process id, the address it listens on, its base URL, whether it asks for a credential, whether it is a demo, a random instance id, the version and its start time. It holds a shared lock on the file while it runs and removes it on a clean shutdown; a file nobody holds the lock on is stale and ignored, so a crashed server never blocks anything. A second server for the same data directory refuses to start. `kanjo open`, `kanjo up`, `kanjo restore`, `kanjo service status` and `kanjo uninstall --purge-data` find the server through this file, so a server started with `kanjo serve --port N` or `kanjo demo --home DIR` is found, and a process that merely holds the configured port is not mistaken for Kanjo. To sign a browser in, the command line writes a file named after the code into `login/` (owner-only) that names the instance id from `server.json`, and opens `<url>?token=<code>` through an owner-only HTML page in `open/` that forwards the browser to it, so the opener's command line names a local file, never the code (the file name is a one-way digest of the code). The page is removed when the code is presented or after 20 seconds, whichever comes first, and `open/` is cleared when a server starts. When the browser has not used the code within those 20 seconds, `kanjo open` and `kanjo up` print the sign-in address, and a server that opened the browser itself logs a warning. A sandboxed browser may be unable to read a page in a hidden directory or in `/tmp`: in the Linux virtual machine test, Firefox as a Snap could not read the page in the data directory and the address was printed after 20 seconds, while Firefox from Flathub read it and signed in ([status.md](status.md) has the details). With authentication off there is no code, and the plain URL is opened directly. The server deletes the file when the code is presented, whatever the outcome, and clears `login/` when it starts. A code that reaches some other process listening on the port is worthless to it. The browser the server opens itself, and the sign-in link that `kanjo demo` and an interactive `kanjo serve --no-open` print, use an equivalent code the server keeps in memory; the browser the server opens gets the same kind of page.

Wrong credentials are rate limited per peer: all of loopback counts as one peer and IPv6 peers count per /64. Ten distinct wrong values within five minutes lock the peer out for five minutes; one stale value repeated does not count as guessing. During a lockout further wrong values get `429` with code `unauthorized` and a `Retry-After` header in seconds. The right token, cookie or login code is always accepted, so nobody else's failures can lock the owner out. A wrong login link counts only when the browser marks it as a navigation that did not come from another site (`Sec-Fetch-Site` not `cross-site` or `same-site`, `Sec-Fetch-Mode` absent or `navigate`), so a web page that makes the browser fetch `/?token=...` cannot start a lockout. When more than 4096 peers are being tracked, the others share one overflow entry, and its lockout is enforced like any other.

Other guards: requests whose `Host` header does not name this server (a loopback name, the bind address or the address the connection arrived on, with the listening port) get `403 forbidden`, as do requests with a foreign `Origin` and `/api` requests marked `Sec-Fetch-Site: cross-site` or `same-site`. Requests that change state (`POST`, `PUT`, `PATCH`, `DELETE`) must carry `X-Kanjo-CSRF: 1`. At most 256 connections are open at once; when all are taken, the oldest connection that has not presented a valid credential is closed to make room, so idle or unauthenticated sockets cannot keep the owner out.

## Errors and limits

Any non-2xx response carries an `ApiError` body (`code`, `message`). Codes: `unauthorized` (401, and 429 during a lockout), `forbidden` (403), `not_found` (404), `invalid` (400, 405, 413 and other client errors), `disabled` (403, a feature that is switched off: the conversation viewer, or the hook installer in demo mode), `internal` (500, and 503 on a timeout).

Request bodies are limited to 256 KiB; a larger one gets `413` with code `invalid` and the message "request body too large". A handler that runs longer than 30 seconds is answered with `503`, code `internal`, message "the request took too long"; state-changing requests under `/api/v1/system/` (backup, purge, hooks, rescan) get 300 seconds, and the event stream has no limit.

## Endpoints

| Method | Path | Body | Response |
| --- | --- | --- | --- |
| GET | `/api/v1/health` | | `Health` (`status`, `version`, `demo`: true for `kanjo demo`); no credential needed |
| GET | `/api/v1/overview` | | `Overview` |
| GET | `/api/v1/usage` | | `UsageReport` (`group`, range, filters) |
| GET | `/api/v1/breakdown` | | `Breakdown` (`by` = `project` (default), `model`, `agent`, `client`, `branch`, `session`, `query_source`, `skill`, `mcp` or `tool`; range, filters). `branch`, `session`, `query_source`, `skill`, `mcp` and `tool` are read from request rows, so they cover only the stretch whose request rows retention has kept; `query_source` rows without a recorded source have the key `""` and the label `(none)` |
| GET | `/api/v1/sessions` | | `SessionList` (range, `project`, `q`, `sort`, `limit`, `offset`) |
| GET | `/api/v1/sessions/{id}` | | `SessionDetail` |
| GET | `/api/v1/sessions/{id}/transcript` | | `Transcript`; `403 disabled` unless the viewer is enabled, `404` in demo mode; audited |
| GET | `/api/v1/sessions/{id}/keep-warm` | | `SessionKeepWarm`; `404` for a session Kanjo does not know; in demo mode the `state` is always `disabled` |
| PUT | `/api/v1/sessions/{id}/keep-warm` | `SessionKeepWarmRequest` | `SessionKeepWarm`; `400 invalid` when keep-warm is off in Settings or `hours` is out of range; `404` for a session Kanjo does not know; `403 disabled` in demo mode; audited as `keep_warm.set` |
| GET | `/api/v1/turns` | | `Turn[]`, most expensive first (range, `project`, `limit`) |
| GET | `/api/v1/projects` | | `Project[]` |
| PATCH | `/api/v1/projects/{id}` | `ProjectPatch` | `Project` |
| GET | `/api/v1/blocks` | | `Block[]` (range) |
| GET | `/api/v1/limits` | | `LimitsDetail` |
| GET | `/api/v1/heatmap` | | `Heatmap` (range, `project`) |
| GET | `/api/v1/compare` | | `Comparison` (`period` = `week` or `month`, `offset` = periods back) |
| GET | `/api/v1/plan` | | `PlanFit` |
| GET | `/api/v1/insights` | | `Insights` |
| GET | `/api/v1/cache` | | `CacheReport`: prompt cache hit ratios and cache expiries over the last 30 days (below) |
| GET | `/api/v1/alerts` | | `AlertList` (`limit`, `offset`, `q=open` for unacknowledged, `lang`) |
| POST | `/api/v1/alerts/ack` | `{ "id": number or null }` (null or absent = all open alerts) | `{ "acknowledged": number }`, the number of alerts acknowledged by this call |
| GET | `/api/v1/budgets` | | `Budget[]` |
| POST | `/api/v1/budgets` | `BudgetInput` | `Budget` |
| PUT | `/api/v1/budgets/{id}` | `BudgetInput` | `Budget` |
| DELETE | `/api/v1/budgets/{id}` | | `204` |
| GET | `/api/v1/settings` | | `Settings` |
| PUT | `/api/v1/settings` | `Settings` | `Settings`; validated (below); audited |
| GET | `/api/v1/system` | | `SystemInfo`, with `demo` (true for `kanjo demo`), `bell_available` (whether the server has a terminal for the alert bell) and `ingest.requests_stored` counted from the database; `ingest.last_event_at` falls back to the newest stored request when nothing new arrived since start. `lang=en` or `pl` (also `en-*`, `pl-*`) chooses the language of the health checks; without it, or for another language, the language setting decides |
| POST | `/api/v1/system/hooks` | `HookInstallRequest` | `HookStatus`; `403 disabled` in demo mode; audited |
| DELETE | `/api/v1/system/hooks` | | `HookStatus`; `403 disabled` in demo mode; audited |
| PUT | `/api/v1/system/keepalive` | `KeepaliveRequest` | `HookStatus`; `400 invalid` when the waiting hook is being installed (`session` or `keep_warm`, and it was not there) and Claude Code is older than 2.1.335 or its version is unknown, or when `keep_warm_hours` is out of range; `403 disabled` in demo mode; audited as `keepalive.set` |
| GET | `/api/v1/system/backups` | | `BackupInfo[]` |
| POST | `/api/v1/system/backup` | | `BackupInfo`; audited |
| POST | `/api/v1/system/purge` | `PurgeRequest` | `PurgeReport`; exactly one selector or `400 invalid`; audited |
| POST | `/api/v1/system/rescan` | | `IngestStatus` |
| GET | `/api/v1/audit` | | `AuditPage` (`limit`, `offset`, `from`, `to`, `q`) |
| GET | `/api/v1/search` | | `SearchResult[]` (`q`) |
| GET | `/api/v1/export/{view}` | | File download (below); audited |
| GET | `/api/v1/events` | | Server-sent events; each `data:` line is one `LiveEvent`, starting with the current `Ingest` status (except in demo mode) |

Everything outside `/api` serves the embedded web UI, with `index.html` as the fallback for unknown paths.

`PUT /api/v1/settings` refuses values outside these ranges with `400 invalid`: `week_start` 0 (Monday) to 6 (Sunday); `currency.code` exactly three ASCII letters and `currency.usd_rate` above 0 and at most 1000000; `plan.monthly_usd` absent or at least 0; `alerts.limit_thresholds` one to ten values, each from 1 to 100; `alerts.context_threshold` from 10 to 100; every `retention` day count from 0 (keep forever) to 36500. Saving also applies the settings to the running server. Switching `privacy.session_titles` on reads the titles of transcripts imported while it was off, in the background, and then sends a `usage` event, naming the sessions whose title it changed; switching it off deletes the stored session titles, and the server keeps `statusline.capture_titles` in `config.toml` in step with it (at start and on every save), because the statusline fast path never opens the database and drops the session name before anything reaches the spool unless that flag is set.

`POST /api/v1/system/hooks` writes Kanjo's `statusLine` and the `SessionStart`, `Stop` and `SessionEnd` hooks into Claude Code's `settings.json` (a copy of the previous file is kept next to it). When the data directory is not the platform default, the commands carry `--home <data directory>` so they write where this server reads. With `"service": true` it also installs the background service. `DELETE /api/v1/system/hooks` removes Kanjo's entries from `settings.json` and puts a statusline command Kanjo was chained to back in place; it leaves the background service installed and running, which `kanjo service uninstall` removes.

`PUT /api/v1/system/keepalive` sets the desired state of the prompt cache keepalive: `session` (wakes a session that waits on background agents), `keep_warm` (wakes an idle session for some hours after its last turn) and `agents` (a `SubagentStart` hook for workflow agents and `BASH_MAX_TIMEOUT_MS` and `BASH_DEFAULT_TIMEOUT_MS` in `env`), each installed when true and removed when false or left out. `session` and `keep_warm` share one hook, `kanjo keepalive` on `Stop`, `UserPromptSubmit`, `StopFailure` and `Interrupt`, which is there while either is on; which of them it waits for is kept in the `[keepalive]` section of `config.toml`. `keep_warm_hours` is the default for sessions without their own choice: 2 to 12, or 0 to keep only sessions with their own choice warm; null or absent keeps the current value. Each of the two `env` keys is set only when absent, so a value the user set stays, and an agent held by a longer user timeout can still outlive its cache; turning the part off removes each key that holds 240000. The Claude Code version is checked only when the waiting hook, or one of the events it needs, is being installed; a request that keeps it or removes it is not refused for the version. `cache_guard` installs or removes a `UserPromptSubmit` hook (`kanjo cache-guard`) that holds the first prompt sent after the prompt cache expired. It answers `HookStatus`, which has `keepalive_installed` and `keep_warm_installed` (the waiting hook is there and that part is on), `keep_warm_hours`, `keepalive_agents_installed` and `cache_guard_installed`. The cache section of `GET /api/v1/insights` has a `keepalive` object with the wakes, the confirmed and needed ones, the tokens and cost of the wake turns, the estimated saving (one rewrite for a chain of wakes), the workflow agents instructed and the time of the last wake; wakes of both parts are counted together.

`GET /api/v1/sessions/{id}/keep-warm` answers the keep-warm state of one session. `state` is `disabled` (off in Settings), `off` (off for this session), `unavailable` (no cache state from the status line, or a cache that lives 5 minutes), `ready` (the hours start when the next turn ends), `holding`, or `ended` (the hours ran out or the cache expired; the next turn starts them again). `default_hours` is the default from Settings and `chosen_hours` the session's own choice, null when it follows the default. `until` is set only while holding: the cache is kept warm at least until then. `cache_expires_at` is the expiry the status line last reported. `PUT` takes `hours`: 2 to 12, 0 for off, or null to follow the default. A session is known when it is stored or the status line has recorded its cache. The `GET` changes nothing.

`GET /api/v1/cache` finds expiries from request rows, so it covers agents too; the recorded wakes only decide `preventable`. Each conversation thread (the main conversation of a session, or one agent) keeps the cache lifetime of its latest cache write: 1 hour or 5 minutes, and before any write 1 hour for the main conversation and 5 minutes for an agent. A request counts as an expiry when it came later than that lifetime after the previous request of its thread, wrote at least 1000 tokens to the cache, and when the previous request's cached context (its cache read plus cache writes) is C, wrote at least 50% of C and read less than 50% of C. So a shared prefix still read does not hide an expiry, a compaction writing a short summary after a long gap does not count, and new input added to a context read in full does not count either. Expiries of the main conversation are `main_waiting` when an agent of the session made a request during the gap, else `main_idle`; those of agents are `agent`; agent rows without an agent id, from older transcripts, are never counted. `expiries` always has the three kinds in the order `main_waiting`, `agent`, `main_idle`, each with `prevented_by` naming the keepalive part that would have kept the cache warm (`session`, `agents` or `keep_warm`, in that order; the field can be null) and `preventable`, how many of them it would have prevented: all of `agent`, and of the two main kinds those with a 1-hour cache whose session made its next request within 12 hours of its last one that was not a wake. The `agents` part reaches every agent through the 240-second command timeout in `env`, and workflow agents also through the `SubagentStart` instruction. `cost_usd_estimate` prices the tokens written again at their cache write price minus the cache read price, and is null when a model is unpriced. `daily` has one entry per local day the window touches, oldest first; `recent_expiries` the 50 newest, with project labels redacted like everywhere else. These thresholds are estimates.

`POST /api/v1/system/rescan` starts a re-import in the background and answers at once with the current `IngestStatus`. It forgets the transcript cursors and reads all history Claude Code still keeps from the start; stored requests deduplicate, so nothing is counted twice. The list of records set aside starts over too, so their counts and first-seen times reflect the files read again. Progress arrives as `Ingest` events, and a `Usage` event follows when new requests were added. While an import is already running the call starts nothing and only reports the status. A demo server has no collector, so there it does nothing and answers with an empty status; the stored request count is in `GET /api/v1/system`.

`GET /api/v1/export/{view}` serves one of `usage`, `breakdown`, `sessions`, `blocks`, `turns`, `alerts` and `audit` (anything else is `404`) with `Content-Disposition: attachment; filename="kanjo-<view>-<YYYY-MM-DD>.<csv|json>"`. `format=csv` (the default) gives `text/csv; charset=utf-8`; `format=json` gives the view's API type as pretty-printed JSON (`UsageReport`, `Breakdown`, `SessionList`, `Block[]`, `Turn[]`, `AlertList`, `AuditPage`); any other format is `400 invalid`. The view takes the same query parameters as its endpoint. The list views `sessions`, `turns`, `alerts` and `audit` return up to 1000 rows per request (`limit` asks for fewer, `offset` pages further); `usage`, `breakdown` and `blocks` cover the whole range in one file.

## Audit log

Every entry has an actor, an action, a target and a JSON detail. Actors: `local` for a request to this API (the dashboard or a script), `cli` for a `kanjo` command in a terminal, and `service` for the server acting on its own (the daily retention). Entries also carry `detail.user`, the OS user that ran the process (`demo` in demo mode); API entries carry `detail.client`, the peer address, and command line entries `detail.via = "cli"`. Demo data contains invented entries.

| Action | Written by | Target | Detail |
| --- | --- | --- | --- |
| `export` | API, CLI | the view | `format`, `from`, `to`, `project`, `bytes` (the CLI adds `file` and `model`) |
| `transcript.view` | API | the session id | `messages`, `truncated` |
| `settings.update` | API | `settings` | `changed`: the top-level sections that changed |
| `data.purge` | API, CLI | `project:<id>`, `session:<id>`, `before:<ts>` or `everything` | `request`, `deleted` (the project's display name, or its alias under path redaction; the session id; the local date of the cutoff; or `everything`), `report` |
| `backup.create` | API, CLI | the backup file name | `size_bytes` |
| `backup.restore` | CLI | the backup file | |
| `pricing.import` | CLI | the price table version | `file`, `signed`, `models` |
| `pricing.reset` | CLI | the price table version | |
| `hooks.install` | API, CLI | the path of settings.json | `statusline`, `session_hooks`, `service`, `changed`, `settings_backup` |
| `hooks.uninstall` | API, CLI | the path of settings.json | `changed` |
| `keepalive.set` | API | the path of settings.json | `session`, `agents`, `cache_guard`, `keep_warm`, `keep_warm_hours`, `changed`, `settings_backup` |
| `keep_warm.set` | API | `session:<id>` | `hours` (null when the session follows the default) |
| `service.install` | CLI | the executable | |
| `service.uninstall` | CLI | `service` | |
| `retention.apply` | CLI, service | `retention` | `report`, `settings` |
| `token.rotate` | CLI | `access.token` | `server_running` |
