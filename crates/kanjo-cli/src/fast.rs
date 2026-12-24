//! The commands Claude Code runs itself: `kanjo statusline` on every status
//! update, `kanjo hook` on session events, the keepalive hooks and the cache
//! guard. They must never fail: no database, no async runtime, no stored
//! language setting (the cache guard follows the locale), exit 0
//! (only `kanjo keepalive` exits 2, on purpose, to wake the session). What the
//! keepalive waits for comes from `config.toml` and `kanjo_core::keep_warm`.

use crate::i18n::Lang;
use kanjo_core::cache_state::{self, valid_session_id, CacheState};
use kanjo_core::config::{Config, KeepaliveConfig};
use kanjo_core::keep_warm::{self, Step, Wait};
use kanjo_core::model::TokenCounts;
use kanjo_core::paths::Paths;
use kanjo_core::pricing::PriceTable;
use kanjo_core::spool::{self, HookRecord, SpoolRecord};
use kanjo_core::statusline::{StatuslineInput, StatuslineRecord};
use kanjo_setup::server_file;
use kanjo_setup::statusline::{cache_is_warm, render, render_cache, render_warm, run_chain, RenderOptions, CHAIN_ENV};
use serde::de::{IgnoredAny, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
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

/// Keep-warm of the session, linked to its page in the dashboard when a server runs.
fn warm_segment(paths: &Paths, config: &KeepaliveConfig, rec: &StatuslineRecord, opts: &RenderOptions) -> Option<String> {
    if !config.keep_warm || !cache_is_warm(rec, opts.now) {
        return None;
    }
    let url = (opts.color && valid_session_id(&rec.session_id))
        .then(|| server_file::live_by_lock(paths))
        .flatten()
        .map(|s| format!("{}/#/sessions/{}", s.url.trim_end_matches('/'), rec.session_id));
    render_warm(&keep_warm::status(paths, config, &rec.session_id, opts.now), url.as_deref(), opts)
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
    // Run by the chained command: the outer run records the payload and prints the cache line, this one only Kanjo's line.
    let nested = std::env::var_os(CHAIN_ENV).is_some();
    if let (false, Some(paths), Some(SpoolRecord::Statusline(r))) = (nested, &paths, &record) {
        let mut spooled = r.clone();
        if !config.statusline.capture_titles {
            spooled.session_name = None;
        }
        let _ = spool::append(&paths.spool_dir(), now, &SpoolRecord::Statusline(spooled));
        let dir = paths.cache_state_dir();
        // A cache reported cold has no expiry time, so the one stored before must not stay in the future.
        let cold = || {
            r.cache.as_ref().filter(|c| c.warm == Some(false))?;
            match cache_state::read(&dir, &r.session_id) {
                Some(old) if old.cold_at.is_some() => None,
                Some(old) => Some(CacheState { expires_at: old.expires_at.min(now), cold_at: Some(now), ..old }),
                None => Some(CacheState {
                    expires_at: now,
                    recache_tokens_if_cold: None,
                    ttl: None,
                    model_id: r.model_id.clone(),
                    cold_at: Some(now),
                }),
            }
        };
        if let Some(state) = CacheState::from_record(r).or_else(cold) {
            let _ = cache_state::write(&dir, &r.session_id, &state, now);
        }
    }
    let mut opts = RenderOptions::from_env(now);
    if no_color {
        opts.color = false;
    }
    let own = || match &record {
        Some(SpoolRecord::Statusline(r)) => render(r, &opts),
        _ => render(&StatuslineRecord::default(), &opts),
    };
    let chain = config.statusline.chain_command.as_deref().map(str::trim).filter(|c| !nested && !c.is_empty());
    let line = match chain.and_then(|cmd| run_chain(cmd, &input, CHAIN_TIMEOUT)) {
        Some(out) if config.statusline.show_segment => format!("{}  {out}", own()),
        Some(out) => out,
        None => own(),
    };
    let line = if line.trim().is_empty() { FALLBACK.to_string() } else { line };
    let cache_line = match &record {
        Some(SpoolRecord::Statusline(r)) if !nested => {
            render_cache(r, &opts).map(|line| match paths.as_ref().and_then(|p| warm_segment(p, &config.keepalive, r, &opts)) {
                Some(warm) => format!("{line} | {warm}"),
                None => line,
            })
        }
        _ => None,
    };
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{line}");
    if let Some(cache_line) = cache_line {
        let _ = writeln!(stdout, "{cache_line}");
    }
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

#[derive(Default, Deserialize)]
#[serde(default)]
struct TasksInput {
    background_tasks: Vec<IgnoredAny>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct CronsInput {
    session_crons: Vec<IgnoredAny>,
}

/// Whether a Stop payload lists background tasks or scheduled prompts. The entries
/// hold commands and prompts and are skipped unread; each array is read on its own,
/// so one of another type does not hide the other.
fn waits(input: &[u8]) -> bool {
    serde_json::from_slice::<TasksInput>(input).is_ok_and(|t| !t.background_tasks.is_empty())
        || serde_json::from_slice::<CronsInput>(input).is_ok_and(|c| !c.session_crons.is_empty())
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
    // A session that starts or resumes has no waiter yet; a marker is left from a crash.
    let starts = record.event == "SessionStart" && record.source.as_deref() != Some("compact");
    if (record.event == "SessionEnd" || starts) && valid_session_id(&record.session_id) {
        let _ = std::fs::remove_file(paths.keepalive_dir().join(&record.session_id));
        let _ = std::fs::remove_file(paths.cache_state_dir().join(format!("{}.idle", record.session_id)));
    }
    // Tells the cache guard that Claude Code will send the next prompt itself: a task report or a scheduled prompt.
    let dir = paths.cache_state_dir();
    if let Some(waiting) = cache_state::waiting_file(&dir, &record.session_id) {
        if record.event == "Stop" && waits(&input) {
            let _ = kanjo_core::paths::create_private_dir(&dir).and_then(|_| kanjo_core::paths::write_private_atomic(&waiting, b""));
        } else if record.source.as_deref() != Some("compact") {
            let _ = std::fs::remove_file(&waiting);
        }
    }
    let _ = spool::append(&paths.spool_dir(), now, &SpoolRecord::Hook(record));
    ExitCode::SUCCESS
}

/// Longer than the hook's timeout, so a marker of a running waiter is never pruned.
const KEEPALIVE_MARKER_MAX_AGE_SECS: u64 = kanjo_setup::claude::KEEPALIVE_TIMEOUT_SECS + 3600;
const KEEPALIVE_WAKE_TEXT: &str = "Kanjo cache keepalive: background work may still be running. Do not start any other work, reply with one word and, if it is, keep waiting for it.";
const KEEP_WARM_WAKE_TEXT: &str = "Kanjo cache keep-warm: the user is away and nothing is wrong; this message only keeps the prompt cache warm. Do not start or continue any work, call no tools, reply with one word. Only if it arrives while you are in the middle of a turn, ignore it.";
const KEEPALIVE_AGENT_TEXT: &str = "Prompt cache of this agent expires after 5 minutes without an API request, and none is sent until every REPL or Bash call of your reply has ended. So one reply must never wait longer than 240 s in total: REPL calls sent in one reply run one after another, so their waits add up, and so do waits one after another inside a script; commands awaited together with Promise.all count as the longest one. Send a call that may wait long as the only call of its reply; quick calls can still go together. Give every command that may run long a timeout of 240000 ms: past it the command keeps running in the background and its output goes to a file. Then end the script and check on it in your next reply, again waiting at most 240 s. Never run standalone waits or polling loops longer than 240 s.";

/// The only fields of a keepalive hook payload Kanjo reads; the rest carries conversation text and is skipped.
#[derive(Default, Deserialize)]
#[serde(default)]
struct KeepaliveInput {
    hook_event_name: Option<serde_json::Value>,
    stop_hook_active: Option<serde_json::Value>,
    session_id: Option<serde_json::Value>,
    cwd: Option<serde_json::Value>,
    agent_type: Option<serde_json::Value>,
    background_tasks: Option<serde_json::Value>,
    transcript_path: Option<serde_json::Value>,
}

fn waits_on_agents(input: &KeepaliveInput) -> bool {
    let tasks = input.background_tasks.as_ref().and_then(serde_json::Value::as_array);
    tasks.into_iter().flatten().filter_map(|t| t.get("type")?.as_str()).any(|k| k.contains("subagent") || k.contains("workflow"))
}

/// False for `claude -p` and SDK runs, where Claude Code sets 0.
fn attended() -> bool {
    std::env::var("CLAUDE_CODE_SESSION_ATTENDED").map_or(true, |v| v.trim() != "0")
}

/// Whether Remote Control is connected to this session. A `claude -p` started from such
/// a session may inherit the variable, so the transcript has to say it as well.
fn remote_controlled(transcript: Option<&Path>) -> bool {
    std::env::var("CLAUDE_CODE_BRIDGE_SESSION_ID").is_ok_and(|v| !v.trim().is_empty())
        && transcript.is_some_and(kanjo_ingest::has_remote_control)
}

/// Notes the cache of a session from its transcript when that changed since `seen`: without a
/// status line (Remote Control server, desktop app, editors) nothing else does. What the status
/// line said about the same request stays.
fn note_cache(paths: &Paths, session_id: &str, transcript: &Path, seen: &mut Option<SystemTime>) {
    let modified = std::fs::metadata(transcript).and_then(|m| m.modified()).ok();
    if modified == *seen {
        return;
    }
    *seen = modified;
    let Ok(Some(state)) = kanjo_ingest::cache_from_transcript(transcript) else { return };
    let dir = paths.cache_state_dir();
    if cache_state::read(&dir, session_id).is_none_or(|old| state.newer_than(&old)) {
        let _ = cache_state::write(&dir, session_id, &state, kanjo_core::time::now_ms());
    }
}

/// Milliseconds.
fn keepalive_delay() -> i64 {
    #[cfg(debug_assertions)]
    if let Some(secs) = std::env::var("KANJO_KEEPALIVE_DELAY_SECS").ok().and_then(|v| v.trim().parse::<u32>().ok()) {
        return i64::from(secs) * 1000;
    }
    keep_warm::WAKE_AFTER_MS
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

/// Removes the marker unless a prompt or a later Stop of the session changed it. Returns whether it was still ours.
fn release_marker(marker: &std::path::Path, token: &str) -> bool {
    std::fs::read_to_string(marker).ok().as_deref() == Some(token) && std::fs::remove_file(marker).is_ok()
}

/// Stop hook run with `asyncRewake`: waits while background agents run or an
/// idle session is kept warm, and shortly before the session's one-hour cache
/// expires exits 2, so Claude Code wakes the session for a short turn.
/// `Wait::step` decides; settings, the session's choice, the transcript and the
/// cache state are read again on every check. The marker file in `Paths::keepalive_dir` says a
/// waiter is there: a later Stop replaces its token, which makes this waiter
/// stand down. The same command on UserPromptSubmit marks it busy, so nothing is
/// woken during a turn, and on StopFailure and Interrupt, which end a turn
/// without a Stop, idle again.
pub fn keepalive(home: Option<PathBuf>, claude_dir: Option<PathBuf>) -> ExitCode {
    std::panic::set_hook(Box::new(|_| std::process::exit(0)));
    let input = read_stdin();
    let Ok(k) = serde_json::from_slice::<KeepaliveInput>(&input) else { return ExitCode::SUCCESS };
    let Some(session_id) = text(&k.session_id).filter(|s| valid_session_id(s)) else { return ExitCode::SUCCESS };
    let Ok(paths) = Paths::resolve(home, claude_dir) else { return ExitCode::SUCCESS };
    let dir = paths.keepalive_dir();
    let marker = dir.join(&session_id);
    let event = text(&k.hook_event_name).unwrap_or_else(|| "Stop".into());
    if event != "Stop" {
        let held = std::fs::read_to_string(&marker).unwrap_or_default();
        let next = match (event.as_str(), held.strip_prefix(keep_warm::BUSY)) {
            ("UserPromptSubmit", None) if !held.is_empty() => format!("{}{held}", keep_warm::BUSY),
            ("StopFailure" | "Interrupt", Some(token)) => token.to_string(),
            _ => return ExitCode::SUCCESS,
        };
        let _ = kanjo_core::paths::write_private_atomic(&marker, next.as_bytes());
        return ExitCode::SUCCESS;
    }
    if kanjo_core::paths::create_private_dir(&dir).is_err() {
        return ExitCode::SUCCESS;
    }
    prune_markers(&dir);
    let transcript = text(&k.transcript_path)
        .map(PathBuf::from)
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "jsonl") && p.file_stem().is_some_and(|s| s == session_id.as_str()));
    let (agents, attended) = (waits_on_agents(&k), attended() || remote_controlled(transcript.as_deref()));
    // With a config that cannot be read nothing is known to be on, and nothing is woken.
    let config = || Config::load(&paths).map_or(KeepaliveConfig { session: false, ..Default::default() }, |c| c.keepalive);
    let on = config();
    let idle = on.keep_warm && attended;
    let continued = k.stop_hook_active == Some(serde_json::Value::Bool(true));
    if idle || on.session {
        let _ = keep_warm::turn_ended(&paths, &session_id, continued, kanjo_core::time::now_ms());
    }
    if !idle && !(agents && on.session) {
        let _ = std::fs::remove_file(&marker);
        return ExitCode::SUCCESS;
    }
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
    let token = format!("{}-{nanos}", std::process::id());
    if std::fs::write(&marker, &token).is_err() {
        return ExitCode::SUCCESS;
    }
    let delay = keepalive_delay();
    let poll = if delay < 60_000 { 1000 } else { 15_000 };
    let start = SystemTime::now();
    let mut seen = None;
    let background = loop {
        let held = std::fs::read_to_string(&marker).unwrap_or_default();
        let busy = held.strip_prefix(keep_warm::BUSY) == Some(token.as_str());
        if !busy && held != token {
            return ExitCode::SUCCESS;
        }
        // Read again on every check: at a Stop the file can still lack the end of the turn.
        if let Some(t) = &transcript {
            note_cache(&paths, &session_id, t, &mut seen);
        }
        let elapsed = SystemTime::now().duration_since(start).map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
        let pause = if elapsed < delay { poll.min(delay - elapsed) } else { poll };
        if elapsed >= delay {
            let (on, now) = (config(), kanjo_core::time::now_ms());
            let background = agents && on.session && keep_warm::within_longest_hold(&paths, &session_id, now);
            let until = keep_warm::hold_until(&paths, &on, &session_id).filter(|_| attended);
            let cache = cache_state::read(&paths.cache_state_dir(), &session_id);
            match (Wait { elapsed, delay, background, until, cache: cache.as_ref(), now }).step() {
                Step::Wake if !busy && release_marker(&marker, &token) => break background,
                Step::GiveUp => {
                    release_marker(&marker, &held);
                    return ExitCode::SUCCESS;
                }
                Step::Wait | Step::Wake => {}
            }
        }
        std::thread::sleep(Duration::from_millis(pause.unsigned_abs()));
    };
    if keep_warm::waking(&paths, &session_id).is_err() {
        return ExitCode::SUCCESS;
    }
    let now = kanjo_core::time::now_ms();
    let record = HookRecord { ts: now, event: spool::KEEPALIVE_WAKE.into(), session_id, cwd: text(&k.cwd), ..Default::default() };
    let _ = spool::append(&paths.spool_dir(), now, &SpoolRecord::Hook(record));
    let _ = writeln!(std::io::stderr(), "{}", if background { KEEPALIVE_WAKE_TEXT } else { KEEP_WARM_WAKE_TEXT });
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

const GUARD_MIN_TOKENS: i64 = 50_000;
const GUARD_CONFIRM_MS: i64 = 120_000;

/// How the messages Claude Code writes itself start: a finished background task, a message from another session, a channel message.
const OWN_MESSAGE_TAGS: [&str; 3] = ["task-notification", "cross-session-message", "channel"];

/// Whether a prompt starts with one of `OWN_MESSAGE_TAGS`. Only this answer leaves the parser, never the text.
fn own_message<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    struct Start;
    impl Visitor<'_> for Start {
        type Value = bool;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a string")
        }
        fn visit_str<E>(self, s: &str) -> Result<bool, E> {
            let rest = s.trim_start().strip_prefix('<');
            Ok(OWN_MESSAGE_TAGS.iter().any(|t| rest.and_then(|r| r.strip_prefix(t)).is_some_and(|r| r.starts_with(['>', ' ', '\n']))))
        }
    }
    d.deserialize_str(Start)
}

/// The only fields of a UserPromptSubmit payload Kanjo reads, beside the one bit of `PromptInput`.
#[derive(Default, Deserialize)]
#[serde(default)]
struct GuardInput {
    hook_event_name: Option<serde_json::Value>,
    session_id: Option<serde_json::Value>,
}

/// Read apart from `GuardInput`, so a prompt of another shape counts as typed and is still held.
#[derive(Default, Deserialize)]
#[serde(default)]
struct PromptInput {
    #[serde(rename = "prompt", deserialize_with = "own_message")]
    own_message: bool,
}

/// The cache expiry a prompt was blocked for, when, and whether a resend confirmed it.
#[derive(Serialize, Deserialize)]
struct GuardMarker {
    expires_at: i64,
    blocked_at: i64,
    confirmed: bool,
}

fn write_marker(dir: &std::path::Path, path: &std::path::Path, marker: &GuardMarker) -> bool {
    let Ok(bytes) = serde_json::to_vec(marker) else { return false };
    kanjo_core::paths::create_private_dir(dir).is_ok() && kanjo_core::paths::write_private_atomic(path, &bytes).is_ok()
}

fn guard_reason(lang: Lang, state: &CacheState, tokens: i64, now: i64) -> String {
    let ago = crate::fmt::duration(lang, now - state.expires_at);
    let n = crate::fmt::int(lang, tokens);
    let written = match state.ttl.as_deref() {
        Some("1h") => Some(TokenCounts { cache_write_1h: tokens, ..Default::default() }),
        Some("5m") => Some(TokenCounts { cache_write_5m: tokens, ..Default::default() }),
        _ => None,
    };
    let cost =
        state.model_id.as_deref().zip(written).and_then(|(m, w)| PriceTable::embedded().cost(m, &w)).map(|c| crate::fmt::money(lang, c));
    let cost = cost.map(|c| tr!(lang, " (about {c})", " (około {c})")).unwrap_or_default();
    let word = match lang {
        Lang::En => "tokens",
        Lang::Pl => crate::i18n::pl_plural(tokens, "token", "tokeny", "tokenów"),
    };
    tr!(
        lang,
        "Kanjo: the prompt cache of this session expired {ago} ago, so this prompt writes {n} {word} to the cache again{cost}. Send it again within 2 minutes to confirm.",
        "Kanjo: cache promptów tej sesji wygasł {ago} temu, więc ten prompt zapisze w cache ponownie {n} {word}{cost}. Wyślij go ponownie w ciągu 2 minut, aby potwierdzić."
    )
}

/// UserPromptSubmit hook (beta): blocks a prompt that would rebuild an expired
/// prompt cache of at least `GUARD_MIN_TOKENS` tokens, once per expiry. The
/// same prompt sent again within `GUARD_CONFIRM_MS` passes and confirms the
/// expiry. A message Claude Code wrote itself is never held, nor is a prompt
/// of a session whose last turn ended with background work or a scheduled
/// prompt pending: nobody is there to send those again. Reads the state
/// `kanjo statusline` and `kanjo hook` left; of the prompt, only its start.
pub fn cache_guard(home: Option<PathBuf>, claude_dir: Option<PathBuf>) -> ExitCode {
    std::panic::set_hook(Box::new(|_| std::process::exit(0)));
    let input = read_stdin();
    let Ok(g) = serde_json::from_slice::<GuardInput>(&input) else { return ExitCode::SUCCESS };
    if text(&g.hook_event_name).is_some_and(|e| e != "UserPromptSubmit") {
        return ExitCode::SUCCESS;
    }
    // Nobody is there to send the prompt again.
    if !attended() {
        return ExitCode::SUCCESS;
    }
    let (Some(session_id), Ok(paths)) = (text(&g.session_id), Paths::resolve(home, claude_dir)) else { return ExitCode::SUCCESS };
    let dir = paths.cache_state_dir();
    let (Some(state), Some(path)) = (cache_state::read(&dir, &session_id), cache_state::confirm_file(&dir, &session_id)) else {
        return ExitCode::SUCCESS;
    };
    let now = kanjo_core::time::now_ms();
    let Some(tokens) = state.recache_tokens_if_cold.filter(|t| *t >= GUARD_MIN_TOKENS) else { return ExitCode::SUCCESS };
    if state.expires_at > now {
        return ExitCode::SUCCESS;
    }
    let previous = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<GuardMarker>(&b).ok());
    match previous.filter(|m| m.expires_at == state.expires_at) {
        Some(m) if m.confirmed => return ExitCode::SUCCESS,
        Some(m) if (0..=GUARD_CONFIRM_MS).contains(&(now - m.blocked_at)) => {
            write_marker(&dir, &path, &GuardMarker { confirmed: true, ..m });
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    let own_message = serde_json::from_slice::<PromptInput>(&input).is_ok_and(|p| p.own_message);
    if own_message || cache_state::waiting_file(&dir, &session_id).is_some_and(|w| w.exists()) {
        write_marker(&dir, &path, &GuardMarker { expires_at: state.expires_at, blocked_at: now, confirmed: true });
        return ExitCode::SUCCESS;
    }
    if !write_marker(&dir, &path, &GuardMarker { expires_at: state.expires_at, blocked_at: now, confirmed: false }) {
        return ExitCode::SUCCESS;
    }
    let out = serde_json::json!({"decision": "block", "reason": guard_reason(Lang::from_env(), &state, tokens, now)});
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{out}");
    let _ = stdout.flush();
    ExitCode::SUCCESS
}
