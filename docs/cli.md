# Command reference

Kanjo is an independent open-source project published by Kyotu Technology, not a product of Anthropic. "Claude" and "Claude Code" are Anthropic's names for its products.

Every command accepts `--home DIR` (the data directory), `--claude-dir DIR` (Claude Code's directory), `--lang en|pl`, `--no-color` and `--json`. `kanjo <command> --help` describes each one.

| Command | What it does |
| --- | --- |
| `kanjo up` | Connect Claude Code, install the background service and open the dashboard. `--yes`, `--no-hooks`, `--no-service`, `--no-open` |
| `kanjo demo` | The dashboard with invented data in a temporary directory. `--port N`, `--days N`, `--no-open` |
| `kanjo open` | Open the dashboard and sign the browser in |
| `kanjo status` | Limits, forecast and spending at a glance |
| `kanjo doctor` | Check the installation and say what to fix |
| `kanjo daily`, `weekly`, `monthly`, `session`, `blocks` | Cost reports. `--since` and `--until` (YYYY-MM-DD, local days), `--project NAME`, `--model NAME`, `--breakdown` (per model; `blocks` also lists the top three projects), `--csv`, or `--json` in the ccusage shape |
| `kanjo export VIEW --format csv\|json` | Write `usage`, `breakdown`, `sessions`, `blocks`, `turns`, `alerts` or `audit` to a file with `-o FILE`. `--by` picks the breakdown dimension (project, model, agent, skill, mcp, tool, branch, client, session, query-source), `--group` the bucket (hour, day, week, month) |
| `kanjo serve` | Run the server in this terminal (what the service runs). `--port N`, `--bind ADDR`, `--no-open` |
| `kanjo import` | Read transcripts into the database now; `--rescan` reads everything again without counting anything twice |
| `kanjo backup create`, `backup list`, `restore FILE` | Back up the database and restore a backup (restore refuses while Kanjo runs) |
| `kanjo pricing show`, `import FILE`, `reset` | Show, replace or reset the price table (see [Configuration](configuration.md)) |
| `kanjo purge` | Delete stored data: `--project NAME`, `--session ID`, `--before DATE` or `--all` |
| `kanjo retention apply` | Apply the retention settings now |
| `kanjo audit list`, `audit verify` | Show the audit log, check its hash chain |
| `kanjo token rotate` | Replace the access token. A running server keeps accepting the old token, and the browsers signed in with it, until it restarts; the command says whether one is running |
| `kanjo warm [2-12\|off\|default]` | Keep the prompt cache of one idle session warm for that many hours after its last turn, not at all, or as Settings says (beta). Without a value, show the state. `--session ID` names the session |
| `kanjo service install`, `uninstall`, `status` | Manage the background service on its own |
| `kanjo uninstall` | Remove Kanjo from Claude Code and stop the service. `--purge-data`, `--yes` |
| `kanjo completions SHELL` | Shell completion for bash, zsh, fish, elvish or PowerShell |

`kanjo warm` works on the session in `CLAUDE_CODE_SESSION_ID`, which Claude Code sets for the commands it runs, so `! kanjo warm 6` inside Claude Code sets that session; elsewhere pass `--session ID`. Claude answers a `!` command, so this is a turn of its own and the hours count from its end. It needs keep-warm switched on in Settings and a session in which Kanjo's status line has run or a turn has ended since, and says so when either is missing. With `--json` it prints the `SessionKeepWarm` object of the [API](api.md). It opens no database and writes no audit entry. What keep-warm does is described in [What Kanjo answers](features.md#keep-warm).

`kanjo statusline`, `kanjo hook`, `kanjo keepalive`, `kanjo keepalive-agent` and `kanjo cache-guard` are run by Claude Code, not by you. `keepalive` and `keepalive-agent` belong to the prompt cache keepalive, which is switched on in Settings and not by `kanjo up`: `keepalive` is the `Stop` hook that waits in the background and wakes the session after 50 minutes, for background agents, for keep-warm or for both, as `[keepalive]` in `config.toml` says, and that notes the cache state from the session's transcript when the status line has not; the same command on `UserPromptSubmit` pauses that wait while a turn runs, on `StopFailure` and `Interrupt` it lets the wait go on, and on all three it reads only the session id and the event name. `keepalive-agent` is the `SubagentStart` hook for workflow agents. Neither opens the database; they hand over through the spool. `cache-guard` is the `UserPromptSubmit` hook of the cold-resend confirmation, also switched on in Settings: it reads the session id, the event name and the start of the prompt from its input, holds the first prompt sent after the prompt cache expired when a resend would write at least 50,000 tokens, and lets the same prompt through when it is sent again within 2 minutes. Runs nobody attends (`claude -p`, the Agent SDK) are never held. Neither is a message Claude Code wrote itself, recognised by its first tag (`<task-notification>`, `<cross-session-message>`, `<channel>`), nor a prompt of a session that `kanjo hook` saw end its last turn with background tasks or scheduled prompts pending. It needs Kanjo's status line, which records the cache state it reads. It opens no database and always exits 0.
