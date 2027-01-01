# Changelog

All notable changes to this project are documented in this file. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org/). The release workflow copies the section of the tagged version into the GitHub release notes, so every release needs a `## [x.y.z] - YYYY-MM-DD` heading here before it is tagged.

## [Unreleased]

## [0.5.2] - 2027-01-01

### Security

- Vulnerable or yanked dependencies updated: `zbus` 6.11.1 -> 6.12.0 ([RUSTSEC-2026-0752](https://rustsec.org/advisories/RUSTSEC-2026-0752)). Otherwise Kanjo is the same as 0.5.1.

## [0.5.1] - 2026-12-31

### Changed

- The database encryption is built from OpenSSL 4.1.1 instead of 3.6.3. Existing databases open as before. Otherwise Kanjo works the same as 0.5.0.

## [0.5.0] - 2026-12-31

### Changed

- Prompt cache keepalive, workflow agents: the instruction now says that the 240 seconds are for a whole reply, the waits of all its calls added up. Agents kept to the limit in each call but sent several in one reply, which run one after another, so their 5-minute cache still expired.

### Fixed

- Dashboard: help texts on the prompt cache say that text read from the cache costs a tenth of fresh text or less. They said a tenth, but the newest models charge a twentieth or a fortieth. Calculated costs were right.
- `kanjo demo`: the dashboard and the Limits page no longer offer to connect the status line, which a demo refuses. The dashboard offered it once the demo had run for about 15 minutes, the Limits page once the weekly window had reset.
- Keep-warm and the main session keepalive know sessions without a status line: those served by `claude remote-control`, the desktop app and editors. Kanjo learned when a cache expires only from its status line, which Claude Code does not draw there, so such a session was never kept warm and `kanjo warm` did not know it. The `Stop` hook now works the expiry out from the last request in the session's transcript, reading times, token counts and the model only. A session Remote Control is connected to counts as attended. The cold-resend confirmation still needs the status line.
- `kanjo up`, `kanjo doctor` and the System page show the same number of transcripts, the number Kanjo imports. `kanjo up` left out subagent transcripts, `kanjo doctor` and the System page those of workflow agents.
- Status line in chain mode: a status line command that runs `kanjo statusline` itself no longer starts an endless loop. Installing the integration saved such a wrapper script as the previous status line, Kanjo and the script then ran each other, and every refresh added thousands of processes that outlived the 2-second limit. The inner run now prints only Kanjo's line.
- A chained status line command that passes the 2-second limit is ended together with the processes it started, not only its shell.
- `kanjo doctor` and the System page no longer report four harmless record types of newer Claude Code versions (`api-request-route`, `call-started`, `denial-counts`, `declined-call`) as unrecognised. They carry no usage and are skipped; counts an older version stored are removed when the server starts or `kanjo import` runs.
- Session titles turned on while another Kanjo process, such as `kanjo import`, was starting are no longer cleared by it.

## [0.4.1] - 2026-12-31

### Security

- Vulnerable or yanked dependencies updated: `zbus` 6.5.0 -> 6.10.0 ([RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724), [RUSTSEC-2026-0740](https://rustsec.org/advisories/RUSTSEC-2026-0740)). Otherwise Kanjo is the same as 0.4.0.

## [0.4.0] - 2026-12-22

### Added

- Cache page: prompt cache hit ratio today, over 7 and over 30 days, a daily chart, and the cache expiries of the last 30 days by kind (a main session waiting on background work, an agent, an idle session) with the tokens written again and an estimated cost. A verdict says whether the keepalive would have prevented them (for an idle session: whether keep-warm would have; in a main session only for a 1-hour cache and a next request within 12 hours of the last one that was not a wake) and links to its switches. The cache section and keepalive card moved here from Insights, which keeps a short summary. `GET /api/v1/cache` serves the data.
- Prompt cache keepalive (beta, off by default): two opt-in settings in Settings, "main session" and "workflow agents". The first adds a `Stop` hook that wakes a session with a short model turn 50 minutes after it started waiting on background work, so the 1-hour prompt cache does not expire. It is 50 minutes and not closer to the hour because Claude Code compacts an idle conversation of 200K tokens or more at about 54 minutes. `UserPromptSubmit`, `StopFailure` and `Interrupt` hooks tell it when a turn runs, so a long turn is not interrupted. The second adds a `SubagentStart` hook and a 240-second command timeout for workflow agents, whose cache lives 5 minutes. The Cache page shows the wakes, how many were needed and an estimated saving. `kanjo up` does not enable it.
- Keep warm (beta, off by default): keeps the prompt cache of an idle session warm for a chosen number of hours after its last turn, so a session you come back to later does not write its whole context again. Settings has the switch and the default hours (4 at first, 2 to 12, or only the sessions you choose); a session can have its own hours or be switched off, on its page in the dashboard or with `kanjo warm [2-12|off|default]`, which as `! kanjo warm 6` works inside Claude Code. The status line shows the state behind the cache countdown, for example `cache 12m 123K | warm 3h12m left`, and links to the page of the session. Every 50 minutes the session is woken for a short model turn, which uses a little of your quota. It needs Kanjo's status line, Claude Code 2.1.335 or newer and a 1-hour cache.
- API: `GET` and `PUT /api/v1/sessions/{id}/keep-warm` read and set keep-warm of one session (audited as `keep_warm.set`), `PUT /api/v1/system/keepalive` takes `keep_warm` and `keep_warm_hours`, `HookStatus` has `keep_warm_installed` and `keep_warm_hours`, and each group in `expiries` of `GET /api/v1/cache` has `preventable`, with `prevented_by` set to `keep_warm` for idle sessions.
- Status line: the prompt cache gets its own second line with a countdown, for example `cache 12m 123K` (time left, tokens a cold resend would write; green from 10 minutes, yellow below) or `cache expired 80K` in red. It is printed in chain mode too, so it can replace a wrapper script; the first line then drops its cache segment.
- Prices for Claude Opus 5.6 and Sonnet 5.6, from Anthropic's pricing page (price table 2026-12-22; the other prices are unchanged). New requests are priced at once; `kanjo pricing reset` also prices those stored before the update, unless you use an imported price table, which it switches off.
- Cold-resend confirmation (beta, off by default): a switch in Settings, "confirm before a cold resend", adds a `UserPromptSubmit` hook (`kanjo cache-guard`). When the prompt cache of the session has expired and a resend would write at least 50,000 tokens, the first prompt is held with the time since expiry, the tokens and an estimated cost; sending it again within 2 minutes passes. Runs nobody attends (`claude -p`, the Agent SDK) are never held, and neither are the messages Claude Code sends itself: reports of background tasks and workflows, messages from other sessions, and any prompt while background work or a scheduled prompt (`/loop`) is pending. The hook reads the prompt only to recognise such a message by its first tag, and stores none of it.

### Fixed

- The page of a session and Insights open again when two events of a session share a millisecond (agents started together) or when the same model hint applies to several models. Two list rows with the same key stopped the whole page; the same could happen on System, in chart legends and in hourly tables, and is fixed there too.

## [0.3.0] - 2026-12-17

### Added

- Kanjo can be installed with Homebrew on macOS and Linux: `brew install kyotu-technology/tap/kanjo` installs the prebuilt release binary, whose build provenance the tap verifies, from the Kyotu Technology tap. After `brew upgrade kanjo`, run `kanjo service install` to restart the background service on the new version.
- A session renamed with `/rename` shows that name, which wins over the title Claude Code generates.
- While session titles are off, the Sessions page says so and links to the setting, and untitled sessions say that titles are off.

### Fixed

- On Windows the background service starts when Kanjo was installed with WinGet. WinGet marks the executable as downloaded from the internet, and the launcher then waited on a security warning that was never shown, so the dashboard did not start after `kanjo up` or at logon. Run `kanjo up` or `kanjo service install` once after upgrading to rewrite the launcher.
- Turning session titles on now fills the titles of sessions imported while they were off, instead of only those of sessions active afterwards. The first start after upgrading reads them once if titles are already on. The database schema moves to version 2, so a backup made by this version cannot be restored by 0.2.0.
- Session titles turned off are no longer written again by another Kanjo process, such as a running server or `kanjo import`, that started while they were on.

## [0.2.0] - 2026-11-26

### Added

- `kanjo token rotate` replaces the access token with a new random one and records the rotation in the audit log. A running server keeps accepting the old token, and the browsers signed in with it, until it restarts; the command says whether a server is running and how to restart it.

### Changed

- Plans follow Anthropic's current line-up: Max 20x is now Ultra, the $100 plan is Max, and the Team plan's seats are Team Standard and Team Premium with their current list prices of $25 and $125 a month per seat, billed monthly. In the settings and plan-fit JSON the plan values `max5x` and `max20x` became `max` and `ultra`; settings saved by 0.1.0 are read as before.
- A verified Ultra account has no 5-hour limit, so with Ultra chosen in Settings the plan advice can suggest Max on the weekly peak alone, and Kanjo no longer estimates a 5-hour limit in the dashboard, the Limits page, `kanjo status` or `limits.estimate` of the API.
- The plan advice moves Team seats between Standard and Premium, as it moves individual plans between Pro, Max and Ultra.
- Under Homebrew, `kanjo up`, `kanjo service install` and the dashboard's connect step record the `<prefix>/bin/kanjo` link instead of the versioned Cellar path for the statusline, the hooks and the background service, so the recorded path does not point into a keg that `brew upgrade` and `brew cleanup` remove.
- Each release archive now holds its files in `kanjo-<target>/` instead of `kanjo-<version>-<target>/`, so the binary's path inside an unpacked archive stays the same from one release to the next. The archive file names do not change, and both installers still install archives of either layout.

### Removed

- Releases are no longer prepared for a minisign signature. No release was ever signed with minisign; a release is verified with its cosign signature and build provenance attestations. The release workflow has no minisign step, the installers' verification summary has no minisign line, and the installers ignore `KANJO_MINISIGN_PUBKEY`.

## [0.1.0] - 2026-11-26

### Added

- Kanjo, an offline cost and limit monitor for Claude Code, shipped as one `kanjo` binary that contains the collector, a local HTTP API and the web dashboard. It reads Claude Code's files on the same machine and sends nothing over the network: no telemetry, no update checks, no price downloads.
- Collection: on first start Kanjo imports the existing transcript history, then follows new requests live. The statusline and session hooks add the official 5-hour and 7-day limit readings, cost and session state. Records in a format Kanjo does not know are set aside by type, never with their content, and `kanjo doctor` lists them.
- Usage reports by day, week, month and session, in the dashboard and as `kanjo daily`, `weekly`, `monthly` and `session` (also with `--json`), filtered by project, model, agent and client. They include the token breakdown with both cache-write lifetimes, the API-equivalent cost next to the subscription price, attribution to subagents, skills, MCP servers and tools, a split by request source, the part of Claude Code that sent each request (the main conversation and compaction are confirmed values; others are shown as recorded), an activity heatmap and a comparison of periods. Local days, weeks and months follow the system time zone, daylight saving changes included; hourly totals are stored per UTC hour, so in a zone with a fractional offset such as UTC+5:30 a day edge built from them is approximate to the hour. Every figure is labelled as official, an estimate or a lower bound.
- Limits: 5-hour blocks and the weekly limit with a forecast of when each runs out, the cost of one percent of the weekly limit, estimates when no statusline data exists, the spend limit, and a check whether the current plan fits the usage.
- Alerts for limit thresholds, forecast exhaustion, budgets (for all usage, a project or a client, per day, week or month), cost spikes, runaway sessions, agent loops and a cold cache, shown as desktop notifications and in the dashboard, and as a terminal bell when the server runs in a terminal.
- Insights: cache hit ratio with the causes of misses and the configuration changes that broke the cache, the most expensive sessions and turns, model mix suggestions and long-context warnings.
- A native statusline for Claude Code (model, cost, limits, reset times, cache) that can be chained with an existing one.
- `kanjo up` sets everything up in one step: it finds the Claude Code directory, asks before it changes `settings.json` and backs it up first, registers a background service (a systemd user unit, a LaunchAgent, or a per-user start entry on Windows) and opens the dashboard. `kanjo doctor` checks the installation.
- Dashboard with live updates, a "Demo data" marker in `kanjo demo`, dark and light themes, a mobile layout, Ctrl/Cmd+K search, English and Polish, CSV and JSON export, and a transcript viewer that is off by default and audits every use.
- Privacy and security: prompt and response text is never stored. The database is encrypted with SQLCipher, with its key in the OS keyring (Secret Service on Linux, the Keychain on macOS, Credential Manager on Windows) or in a key file. The server listens on loopback only and needs an access token; the browser is signed in with a one-time login code that reaches it through an owner-only local page, never on the command line of the program that opens the browser. A hash-chained audit log, retention settings and purge, and redaction of project names and paths in reports and exports.
- Operations: a built-in price table with signed offline price imports, schema migrations that take a backup first, `kanjo backup` and `kanjo restore`, and `kanjo demo` with synthetic data.
- A release workflow that builds binaries for Linux (static musl builds, x86_64 and aarch64), macOS (Intel and Apple silicon) and Windows (x86_64, with the C runtime linked in, so no Visual C++ redistributable is needed). Each release has a `SHA256SUMS` file signed with Sigstore cosign, build provenance attestations, CycloneDX SBOMs, and the dependency list embedded in every binary.
- Installers for Linux and macOS (`install.sh`) and Windows (`install.ps1`). They check the archive against `SHA256SUMS` and, when cosign is installed, check that `SHA256SUMS` was signed by this repository's release workflow for that version. A failed check stops the installation, and a skipped check is reported with its reason. `--skip-signature` (`-SkipSignature`) turns the signature checks off explicitly. When the install directory is not on `PATH`, the installer prints the full command to run and how to add the directory for bash, zsh, fish and PowerShell.
- One-line installs from the latest release, `curl -fsSL .../install.sh | sh` and `irm .../install.ps1 | iex`, which run safely from a pipe and leave nothing behind in the PowerShell session.
