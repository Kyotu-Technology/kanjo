//! The commands Claude Code runs itself: `kanjo statusline` on every status
//! update, `kanjo hook` on session events and the keepalive hooks. They must
//! never fail: no database, no async runtime, no language lookup, exit 0
//! (only `kanjo keepalive` exits 2, on purpose, to wake the session).

use kanjo_core::config::Config;
use kanjo_core::paths::Paths;
use kanjo_core::spool::{self, HookRecord, SpoolRecord};
use kanjo_core::statusline::{StatuslineInput, StatuslineRecord};
use kanjo_setup::statusline::{render, run_chain, RenderOptions};
use serde::Deserialize;
use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_PAYLOAD: u64 = 16 * 1024 * 1024;
const CHAIN_TIMEOUT: Duration = Duration::from_secs(2);
const FALLBACK: &str = "kanjo";

fn read_stdin() -> Vec<u8> {
    let mut input = Vec::new();
    let stdin = std::io::stdin();
    if !stdin.is_terminal() {
        let _ = stdin.lock().take(MAX_PAYLOAD).read_to_end(&mut input);
    }
    input
}

pub fn statusline(home: Option<PathBuf>, claude_dir: Option<PathBuf>, no_color: bool) -> ExitCode {
    std::panic::set_hook(Box::new(|_| {
        let _ = writeln!(std::io::stdout(), "{FALLBACK}");
        std::process::exit(0);
    }));
    let input = read_stdin();
    let now = kanjo_core::time::now_ms();
    let paths = Paths::resolve(home, claude_dir).ok();
    let config = match paths.as_ref().map(Config::load) {
        Some(Ok(c)) => c,
        Some(Err(e)) => {
            // Claude Code shows stderr of a statusline command only in its debug log, so the line costs nothing there.
            let first = e.to_string().lines().next().unwrap_or_default().to_string();
            let _ = writeln!(std::io::stderr(), "kanjo statusline: config.toml cannot be read, using the defaults ({first})");
            Config::default()
        }
        None => Config::default(),
    };
    let record = StatuslineInput::parse(&input).ok().and_then(|i| i.to_record(now)).map(SpoolRecord::Statusline);
    if let (Some(paths), Some(SpoolRecord::Statusline(r))) = (&paths, &record) {
        let mut spooled = r.clone();
        if !config.statusline.capture_titles {
            spooled.session_name = None;
        }
        let _ = spool::append(&paths.spool_dir(), now, &SpoolRecord::Statusline(spooled));
    }
    let mut opts = RenderOptions::from_env(now);
    if no_color {
        opts.color = false;
    }
    let own = || match &record {
        Some(SpoolRecord::Statusline(r)) => render(r, &opts),
        _ => render(&StatuslineRecord::default(), &opts),
    };
    let chain = config.statusline.chain_command.as_deref().map(str::trim).filter(|c| !c.is_empty());
    let line = match chain.and_then(|cmd| run_chain(cmd, &input, CHAIN_TIMEOUT)) {
        Some(out) if config.statusline.show_segment => format!("{}  {out}", own()),
        Some(out) => out,
        None => own(),
    };
    let line = if line.trim().is_empty() { FALLBACK.to_string() } else { line };
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{line}");
    let _ = stdout.flush();
    ExitCode::SUCCESS
}

/// The fields of a hook payload Kanjo keeps. Each is read leniently so a type
/// change in a future Claude Code version drops that field, not the event.
#[derive(Default, Deserialize)]
#[serde(default)]
struct HookInput {
    hook_event_name: Option<serde_json::Value>,
    session_id: Option<serde_json::Value>,
    cwd: Option<serde_json::Value>,
    source: Option<serde_json::Value>,
    model: Option<serde_json::Value>,
    agent_type: Option<serde_json::Value>,
}

fn text(v: &Option<serde_json::Value>) -> Option<String> {
    match v {
        Some(serde_json::Value::String(s)) if !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}

fn model_id(v: &Option<serde_json::Value>) -> Option<String> {
    match v {
        Some(serde_json::Value::Object(m)) => text(&m.get("id").cloned()),
        other => text(other),
    }
}

pub fn hook(home: Option<PathBuf>, claude_dir: Option<PathBuf>) -> ExitCode {
    std::panic::set_hook(Box::new(|_| std::process::exit(0)));
    let input = read_stdin();
    let Ok(h) = serde_json::from_slice::<HookInput>(&input) else { return ExitCode::SUCCESS };
    let (Some(event), Some(session_id)) = (text(&h.hook_event_name), text(&h.session_id)) else { return ExitCode::SUCCESS };
    let Ok(paths) = Paths::resolve(home, claude_dir) else { return ExitCode::SUCCESS };
    let now = kanjo_core::time::now_ms();
    let record = HookRecord {
        ts: now,
        event,
        session_id,
        cwd: text(&h.cwd),
        source: text(&h.source),
        model: model_id(&h.model),
        agent_type: text(&h.agent_type),
    };
    if record.event == "SessionEnd" && valid_session_id(&record.session_id) {
        let _ = std::fs::remove_file(paths.keepalive_dir().join(&record.session_id));
    }
    let _ = spool::append(&paths.spool_dir(), now, &SpoolRecord::Hook(record));
    ExitCode::SUCCESS
}

const KEEPALIVE_DELAY_SECS: u64 = 3300;
const KEEPALIVE_SLEPT_GRACE_SECS: u64 = 120;
const KEEPALIVE_MARKER_MAX_AGE_SECS: u64 = 2 * 3600;
const KEEPALIVE_WAKE_TEXT: &str = "Kanjo cache keepalive: background work is still running. Reply with one word and keep waiting.";
const KEEPALIVE_AGENT_TEXT: &str = "Prompt cache of this agent expires after 5 minutes without an API request, and a REPL or Bash call here blocks until it ends. So one call must never wait longer than 240 s. Give every command that may run long a timeout of 240000 ms: past it the command keeps running in the background and its output goes to a file. Return, then check on it in the next call, again waiting at most 240 s per call. Never run standalone waits or polling loops longer than 240 s in one call.";

/// The only fields of a keepalive hook payload Kanjo reads; the rest carries conversation text and is skipped.
#[derive(Default, Deserialize)]
#[serde(default)]
struct KeepaliveInput {
    session_id: Option<serde_json::Value>,
    cwd: Option<serde_json::Value>,
    agent_type: Option<serde_json::Value>,
    background_tasks: Option<serde_json::Value>,
}

fn valid_session_id(id: &str) -> bool {
    (1..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn waits_on_agents(input: &KeepaliveInput) -> bool {
    let tasks = input.background_tasks.as_ref().and_then(serde_json::Value::as_array);
    tasks.into_iter().flatten().filter_map(|t| t.get("type")?.as_str()).any(|k| k.contains("subagent") || k.contains("workflow"))
}

fn keepalive_delay() -> Duration {
    #[cfg(debug_assertions)]
    if let Some(secs) = std::env::var("KANJO_KEEPALIVE_DELAY_SECS").ok().and_then(|v| v.trim().parse().ok()) {
        return Duration::from_secs(secs);
    }
    Duration::from_secs(KEEPALIVE_DELAY_SECS)
}

/// Removes markers left by waiters that never finished (killed, or their session crashed).
fn prune_markers(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let age = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        if age.is_some_and(|a| a > Duration::from_secs(KEEPALIVE_MARKER_MAX_AGE_SECS)) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Removes the marker unless a later Stop of the session owns it now.
fn release_marker(marker: &std::path::Path, token: &str) {
    if std::fs::read_to_string(marker).ok().as_deref() == Some(token) {
        let _ = std::fs::remove_file(marker);
    }
}

/// Stop hook run with `asyncRewake`: while background agents run, waits until
/// shortly before the main session's one-hour cache expires and exits 2 so
/// Claude Code wakes the session for a short turn. A later Stop of the same
/// session replaces the marker token, which makes this waiter stand down.
pub fn keepalive(home: Option<PathBuf>, claude_dir: Option<PathBuf>) -> ExitCode {
    std::panic::set_hook(Box::new(|_| std::process::exit(0)));
    let input = read_stdin();
    let Ok(k) = serde_json::from_slice::<KeepaliveInput>(&input) else { return ExitCode::SUCCESS };
    let Some(session_id) = text(&k.session_id).filter(|s| valid_session_id(s)) else { return ExitCode::SUCCESS };
    let Ok(paths) = Paths::resolve(home, claude_dir) else { return ExitCode::SUCCESS };
    let dir = paths.keepalive_dir();
    if kanjo_core::paths::create_private_dir(&dir).is_err() {
        return ExitCode::SUCCESS;
    }
    prune_markers(&dir);
    let marker = dir.join(&session_id);
    if !waits_on_agents(&k) {
        let _ = std::fs::remove_file(&marker);
        return ExitCode::SUCCESS;
    }
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
    let token = format!("{}-{nanos}", std::process::id());
    if std::fs::write(&marker, &token).is_err() {
        return ExitCode::SUCCESS;
    }
    let delay = keepalive_delay();
    let poll = Duration::from_secs(if delay < Duration::from_secs(60) { 1 } else { 15 });
    let start = SystemTime::now();
    loop {
        let elapsed = SystemTime::now().duration_since(start).unwrap_or_default();
        if elapsed > delay.saturating_add(Duration::from_secs(KEEPALIVE_SLEPT_GRACE_SECS)) {
            release_marker(&marker, &token);
            return ExitCode::SUCCESS;
        }
        if std::fs::read_to_string(&marker).ok().as_deref() != Some(token.as_str()) {
            return ExitCode::SUCCESS;
        }
        if elapsed >= delay {
            break;
        }
        std::thread::sleep(poll.min(delay - elapsed));
    }
    release_marker(&marker, &token);
    let now = kanjo_core::time::now_ms();
    let record = HookRecord { ts: now, event: spool::KEEPALIVE_WAKE.into(), session_id, cwd: text(&k.cwd), ..Default::default() };
    let _ = spool::append(&paths.spool_dir(), now, &SpoolRecord::Hook(record));
    let _ = writeln!(std::io::stderr(), "{KEEPALIVE_WAKE_TEXT}");
    ExitCode::from(2)
}

/// SubagentStart hook for workflow agents: gives the agent the 240 s waiting rule.
pub fn keepalive_agent(home: Option<PathBuf>, claude_dir: Option<PathBuf>) -> ExitCode {
    std::panic::set_hook(Box::new(|_| std::process::exit(0)));
    let input = read_stdin();
    let k = serde_json::from_slice::<KeepaliveInput>(&input).unwrap_or_default();
    if let (Some(session_id), Ok(paths)) = (text(&k.session_id).filter(|s| valid_session_id(s)), Paths::resolve(home, claude_dir)) {
        let now = kanjo_core::time::now_ms();
        let record = HookRecord {
            ts: now,
            event: spool::KEEPALIVE_AGENT.into(),
            session_id,
            cwd: text(&k.cwd),
            agent_type: text(&k.agent_type),
            ..Default::default()
        };
        let _ = spool::append(&paths.spool_dir(), now, &SpoolRecord::Hook(record));
    }
    let out = serde_json::json!({"hookSpecificOutput": {"hookEventName": "SubagentStart", "additionalContext": KEEPALIVE_AGENT_TEXT}});
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{out}");
    let _ = stdout.flush();
    ExitCode::SUCCESS
}
