//! End-to-end tests of the `kanjo` binary. Every run points KANJO_HOME,
//! KANJO_CLAUDE_DIR, HOME and the XDG directories into a temporary directory
//! and disables the OS keyring, so nothing on this machine is read or changed.

#![allow(clippy::unwrap_used)]

use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const PAYLOAD: &str = r#"{
  "cwd": "/work/app", "session_id": "sess-1", "session_name": "refactor", "transcript_path": "/x/y.jsonl",
  "model": {"id": "claude-opus-5-5", "display_name": "Opus"},
  "workspace": {"current_dir": "/work/app", "project_dir": "/work/app"},
  "version": "2.1.332",
  "cost": {"total_cost_usd": 1.25, "total_duration_ms": 45000, "total_api_duration_ms": 2300, "total_lines_added": 156, "total_lines_removed": 23},
  "context_window": {"total_input_tokens": 15500, "context_window_size": 200000, "used_percentage": 8},
  "rate_limits": {"five_hour": {"used_percentage": 23.5, "resets_at": 4102444800}, "seven_day": {"used_percentage": 41.2, "resets_at": 4102444800}}
}"#;

struct Env {
    _dir: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    claude: PathBuf,
    port: u16,
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

impl Env {
    fn new() -> Env {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let home = root.join("kanjo-home");
        let claude = root.join("claude");
        std::fs::create_dir_all(claude.join("projects")).unwrap();
        std::fs::create_dir_all(root.join("user-home")).unwrap();
        let port = free_port();
        let env = Env { _dir: dir, root, home, claude, port };
        env.write_config("");
        env
    }

    fn write_config(&self, extra: &str) {
        std::fs::create_dir_all(&self.home).unwrap();
        std::fs::write(self.home.join("config.toml"), format!("[server]\nport = {}\n{extra}", self.port)).unwrap();
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_kanjo"));
        let user_home = self.root.join("user-home");
        c.args(args)
            .env("KANJO_HOME", &self.home)
            .env("KANJO_CLAUDE_DIR", &self.claude)
            .env("KANJO_NO_KEYRING", "1")
            .env("HOME", &user_home)
            .env("XDG_CONFIG_HOME", user_home.join(".config"))
            .env("XDG_DATA_HOME", user_home.join(".local/share"))
            .env("NO_COLOR", "1")
            .env("LANG", "en_US.UTF-8")
            .env("PATH", "/usr/bin:/bin")
            .env_remove("LC_ALL")
            .env_remove("LC_MESSAGES")
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CLAUDE_CODE_SESSION_ATTENDED")
            .env_remove("CLAUDE_CODE_BRIDGE_SESSION_ID")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("BROWSER");
        c
    }

    fn run(&self, args: &[&str]) -> Output {
        self.cmd(args).stdin(Stdio::null()).output().unwrap()
    }

    fn run_stdin(&self, args: &[&str], input: &[u8]) -> Output {
        let mut child = self.cmd(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        child.wait_with_output().unwrap()
    }

    fn spool_lines(&self) -> Vec<Value> {
        let Ok(dir) = std::fs::read_dir(self.home.join("spool")) else { return Vec::new() };
        let mut out = Vec::new();
        for f in dir.flatten() {
            for line in std::fs::read_to_string(f.path()).unwrap().lines() {
                out.push(serde_json::from_str(line).unwrap());
            }
        }
        out
    }

    fn seed(&self) {
        let o = self.run(&["demo", "--seed-only", "--days", "30"]);
        assert!(o.status.success(), "seed failed: {}", text(&o.stderr));
    }
}

/// Runs a command that may not exit on its own (a foreground server), collects
/// stdout until `marker` appears or `limit` passes, then kills it.
fn run_until(cmd: Command, marker: &str, limit: Duration) -> String {
    let (mut child, seen) = spawn_until(cmd, marker, limit);
    let _ = child.kill();
    let _ = child.wait();
    seen
}

/// Starts a command and collects stdout until `marker` appears or `limit`
/// passes; the process keeps running.
fn spawn_until(mut cmd: Command, marker: &str, limit: Duration) -> (std::process::Child, String) {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::BufRead;
        for line in std::io::BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let start = Instant::now();
    let mut seen = String::new();
    while let Some(left) = limit.checked_sub(start.elapsed()) {
        match rx.recv_timeout(left) {
            Ok(line) => {
                seen.push_str(&line);
                seen.push('\n');
                if line.contains(marker) {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    (child, seen)
}

/// A plain HTTP/1.1 GET on 127.0.0.1; returns the raw response.
#[cfg(feature = "server")]
fn http_get(port: u16, path: &str) -> String {
    use std::io::Read;
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    write!(s, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").unwrap();
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    out
}

/// A GET on 127.0.0.1 with a bearer token; returns the raw response.
#[cfg(feature = "server")]
fn http_bearer(port: u16, path: &str, token: &str) -> String {
    use std::io::Read;
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    write!(s, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n").unwrap();
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    out
}

/// The path and query of a URL on 127.0.0.1.
#[cfg(feature = "server")]
fn path_of(url: &str) -> &str {
    &url[url.find("/?").unwrap()..]
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn ok(o: &Output) -> String {
    assert!(o.status.success(), "exit {:?}\nstdout: {}\nstderr: {}", o.status.code(), text(&o.stdout), text(&o.stderr));
    text(&o.stdout)
}

fn json(o: &Output) -> Value {
    serde_json::from_str(&ok(o)).unwrap()
}

#[test]
fn statusline_records_and_prints_on_valid_input() {
    let env = Env::new();
    let o = env.run_stdin(&["statusline"], PAYLOAD.as_bytes());
    let out = ok(&o);
    assert!(!out.trim().is_empty());
    assert!(out.contains("Opus") || out.contains("opus"), "{out}");
    let lines = env.spool_lines();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["kind"], "statusline");
    assert_eq!(lines[0]["session_id"], "sess-1");
    assert!(lines[0]["session_name"].is_null(), "titles are off by default, so none reaches the spool: {}", lines[0]);
    assert!(!env.home.join("kanjo.db").exists(), "the fast path must not create the database");

    env.write_config("[statusline]\ncapture_titles = true\n");
    ok(&env.run_stdin(&["statusline"], PAYLOAD.as_bytes()));
    let lines = env.spool_lines();
    assert!(lines.iter().any(|l| l["session_name"] == "refactor"), "{lines:?}");
}

#[test]
fn the_home_option_reaches_the_fast_path() {
    let env = Env::new();
    let other = env.root.join("other-home");
    let mut cmd = env.cmd(&["--home", other.to_str().unwrap(), "hook"]);
    cmd.env_remove("KANJO_HOME").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    child.stdin.take().unwrap().write_all(br#"{"hook_event_name":"Stop","session_id":"s-1"}"#).unwrap();
    assert!(child.wait_with_output().unwrap().status.success());
    assert_eq!(std::fs::read_dir(other.join("spool")).unwrap().count(), 1);
    assert!(env.spool_lines().is_empty());
}

#[test]
fn statusline_survives_empty_and_garbage_input() {
    let env = Env::new();
    for input in [&b""[..], b"not json at all", b"{\"session_id\": 5}", b"[1,2,3]", &[0xff, 0xfe, 0x00]] {
        let o = env.run_stdin(&["statusline"], input);
        let out = ok(&o);
        assert!(!out.trim().is_empty(), "nothing printed for {input:?}");
        assert!(o.stderr.is_empty(), "{}", text(&o.stderr));
    }
    assert!(env.spool_lines().is_empty());
}

#[test]
fn statusline_survives_a_broken_config() {
    let env = Env::new();
    std::fs::write(env.home.join("config.toml"), "this is = = not toml").unwrap();
    let o = env.run_stdin(&["statusline"], PAYLOAD.as_bytes());
    let out = ok(&o);
    assert!(!out.trim().is_empty());
    let err = text(&o.stderr);
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.contains("config.toml cannot be read"), "{err}");
}

#[cfg(unix)]
#[test]
fn statusline_passes_the_chained_output_through() {
    let env = Env::new();
    env.write_config("[statusline]\nchain_command = \"cat > /dev/null; echo chained-line\"\n");
    let out = ok(&env.run_stdin(&["statusline"], PAYLOAD.as_bytes()));
    assert_eq!(out.trim(), "chained-line");
    assert_eq!(env.spool_lines().len(), 1);

    env.write_config("[statusline]\nchain_command = \"exit 3\"\n");
    let out = ok(&env.run_stdin(&["statusline"], PAYLOAD.as_bytes()));
    assert!(!out.trim().is_empty() && !out.contains("chained"), "a failing chain falls back to Kanjo's line: {out}");
}

#[cfg(unix)]
#[test]
fn a_chained_wrapper_that_runs_kanjo_does_not_loop() {
    let env = Env::new();
    let plain = ok(&env.run_stdin(&["statusline"], PAYLOAD.as_bytes()));
    let runs = env.root.join("runs");
    let wrapper = env.root.join("wrapper.sh");
    // The limit ends the loop when the guard under test is missing.
    let script = format!(
        "echo run >> '{runs}'\n[ $(wc -l < '{runs}') -gt 5 ] && exit 1\n'{kanjo}' statusline | sed 's/$/ + mine/'\n",
        runs = runs.display(),
        kanjo = env!("CARGO_BIN_EXE_kanjo"),
    );
    std::fs::write(&wrapper, script).unwrap();
    env.write_config(&format!("[statusline]\nchain_command = \"sh '{}'\"\n", wrapper.display()));

    let out = ok(&env.run_stdin(&["statusline"], PAYLOAD.as_bytes()));
    assert_eq!(out.trim_end(), format!("{} + mine", plain.trim_end()));
    assert_eq!(std::fs::read_to_string(&runs).unwrap().lines().count(), 1);
    assert_eq!(env.spool_lines().len(), 2, "one record for each status update, none for the nested run");
}

#[test]
fn statusline_prints_the_cache_countdown_and_leaves_the_cache_state() {
    let env = Env::new();
    let state_file = env.home.join("cache-state").join("sess-1.json");
    let out = ok(&env.run_stdin(&["statusline"], PAYLOAD.as_bytes()));
    assert_eq!(out.lines().count(), 1, "no countdown without prompt_cache: {out}");
    assert!(!state_file.exists());

    let mut payload: Value = serde_json::from_str(PAYLOAD).unwrap();
    payload["prompt_cache"] =
        serde_json::json!({"warm": true, "ttl": "1h", "expires_at": 1738429200, "hit_ratio": 0.9, "recache_tokens_if_cold": 80400});
    let out = ok(&env.run_stdin(&["statusline"], payload.to_string().as_bytes()));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2, "{out}");
    assert!(lines[0].contains("Opus") && !lines[0].contains("cache"), "{out}");
    assert_eq!(lines[1], "cache expired 80K");
    let state: Value = serde_json::from_slice(&std::fs::read(&state_file).unwrap()).unwrap();
    assert_eq!(
        state,
        serde_json::json!({"expires_at": 1738429200000i64, "recache_tokens_if_cold": 80400, "ttl": "1h", "model_id": "claude-opus-5-5"})
    );

    payload["prompt_cache"]["expires_at"] = 4102444800i64.into();
    payload["prompt_cache"]["recache_tokens_if_cold"] = Value::Null;
    #[cfg(unix)]
    env.write_config("[statusline]\nshow_segment = false\nchain_command = \"cat > /dev/null; echo chained-line\"\n");
    let out = ok(&env.run_stdin(&["statusline"], payload.to_string().as_bytes()));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2, "{out}");
    #[cfg(unix)]
    assert_eq!(lines[0], "chained-line");
    assert!(lines[1].starts_with("cache ") && !lines[1].contains("expired") && !lines[1].ends_with('K'), "{out}");
    let state: Value = serde_json::from_slice(&std::fs::read(&state_file).unwrap()).unwrap();
    assert_eq!(state["expires_at"], 4102444800000i64);
    assert!(state["recache_tokens_if_cold"].is_null(), "{state}");
    assert!(!std::fs::read_to_string(&state_file).unwrap().contains("refactor"));
}

#[test]
fn cache_guard_asks_once_per_expiry_before_a_prompt_rebuilds_the_cache() {
    let env = Env::new();
    let guard = |sid: &str, lang: &str| {
        let input = serde_json::json!({"hook_event_name": "UserPromptSubmit", "session_id": sid, "prompt": "hello", "cwd": "/work/app"});
        let mut child = env.cmd(&["cache-guard"]).env("LANG", lang).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
        let o = child.wait_with_output().unwrap();
        assert!(o.status.success());
        let out = text(&o.stdout);
        (!out.trim().is_empty()).then(|| serde_json::from_str::<Value>(&out).unwrap())
    };
    let seed = |sid: &str, model: &str, expires_at: i64, tokens: Value| {
        let mut payload: Value = serde_json::from_str(PAYLOAD).unwrap();
        payload["session_id"] = sid.into();
        payload["model"]["id"] = model.into();
        payload["prompt_cache"] =
            serde_json::json!({"warm": false, "ttl": "1h", "expires_at": expires_at, "recache_tokens_if_cold": tokens});
        ok(&env.run_stdin(&["statusline"], payload.to_string().as_bytes()));
    };
    assert_eq!(guard("sess-1", "en_US.UTF-8"), None, "no state, no block");

    seed("sess-1", "claude-opus-5-5", 1738429200, 123_456.into());
    let block = guard("sess-1", "en_US.UTF-8").expect("an expired cache asks first");
    assert_eq!(block["decision"], "block");
    assert_eq!(block.as_object().unwrap().len(), 2, "the original prompt stays visible: {block}");
    let reason = block["reason"].as_str().unwrap();
    assert!(reason.contains("expired") && reason.contains("123,456 tokens") && reason.contains("(about $"), "{reason}");
    assert!(reason.ends_with("Send it again within 2 minutes to confirm."), "{reason}");
    assert_eq!(guard("sess-1", "en_US.UTF-8"), None, "the resend confirms");
    assert_eq!(guard("sess-1", "en_US.UTF-8"), None, "a confirmed expiry stays confirmed");

    seed("sess-3", "claude-opus-5-5", 1738429200, 123_456.into());
    let input = serde_json::json!({"hook_event_name": "UserPromptSubmit", "session_id": "sess-3"});
    let mut child =
        env.cmd(&["cache-guard"]).env("CLAUDE_CODE_SESSION_ATTENDED", "0").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
    assert_eq!(text(&child.wait_with_output().unwrap().stdout).trim(), "", "a run nobody attends is never held");

    let marker = env.home.join("cache-state").join("sess-1.confirm");
    let stale = serde_json::json!({"expires_at": 1738429200000i64, "blocked_at": 1738429200000i64, "confirmed": false});
    std::fs::write(&marker, stale.to_string()).unwrap();
    assert!(guard("sess-1", "en_US.UTF-8").is_some(), "a block older than two minutes needs a new confirmation");
    assert_eq!(guard("sess-1", "en_US.UTF-8"), None);

    seed("sess-1", "claude-opus-5-5", 1738432800, 123_456.into());
    assert!(guard("sess-1", "en_US.UTF-8").is_some(), "a later expiry asks again");

    seed("sess-2", "claude-unknown-9", 1738429200, 52_002.into());
    let reason = guard("sess-2", "pl_PL.UTF-8").unwrap()["reason"].as_str().unwrap().to_string();
    assert!(reason.contains("52\u{a0}002 tokeny") && reason.contains("2 minut") && !reason.contains('$'), "unpriced, Polish: {reason}");

    seed("sess-3", "claude-opus-5-5", 1738429200, Value::Null);
    seed("sess-4", "claude-opus-5-5", 1738429200, 49_999.into());
    seed("sess-5", "claude-opus-5-5", 4102444800, 123_456.into());
    for sid in ["sess-3", "sess-4", "sess-5", "../sess-1", "sess-6"] {
        assert_eq!(guard(sid, "en_US.UTF-8"), None, "{sid}");
    }
    for input in [&b"not json"[..], br#"{"hook_event_name":"Stop","session_id":"sess-1"}"#] {
        let o = env.run_stdin(&["cache-guard"], input);
        assert!(o.status.success() && o.stdout.is_empty());
    }
}

#[test]
fn cache_guard_lets_claude_codes_own_messages_and_waiting_sessions_through() {
    let env = Env::new();
    let seed = |sid: &str| {
        let mut payload: Value = serde_json::from_str(PAYLOAD).unwrap();
        payload["session_id"] = sid.into();
        payload["prompt_cache"] = serde_json::json!({"ttl": "1h", "expires_at": 1738429200, "recache_tokens_if_cold": 123_456});
        ok(&env.run_stdin(&["statusline"], payload.to_string().as_bytes()));
    };
    let held = |sid: &str, prompt: &str| {
        let input = serde_json::json!({"hook_event_name": "UserPromptSubmit", "session_id": sid, "prompt": prompt});
        let o = env.run_stdin(&["cache-guard"], input.to_string().as_bytes());
        assert!(o.status.success());
        !o.stdout.is_empty()
    };
    let hook = |sid: &str, event: &str, tasks: Value, crons: Value| {
        let input = serde_json::json!({"hook_event_name": event, "session_id": sid, "background_tasks": tasks, "session_crons": crons});
        ok(&env.run_stdin(&["hook"], input.to_string().as_bytes()));
    };
    let task = || serde_json::json!([{"id": "t1", "type": "shell", "status": "running", "command": "sleep 20"}]);
    let cron = || serde_json::json!([{"id": "c1", "schedule": "*/1 * * * *", "recurring": true, "prompt": "tick"}]);
    let none = || serde_json::json!([]);
    let waiting = |sid: &str| env.home.join("cache-state").join(format!("{sid}.waiting")).exists();

    let own = [
        "<task-notification>\n<task-id>t1</task-id>\n<status>completed</status>",
        "<cross-session-message from=\"uds:/run/x.sock\" from-name=\"peer\">ping</cross-session-message>",
        "\n  <channel source=\"panel\">hello</channel>",
    ];
    for (i, prompt) in own.iter().enumerate() {
        let sid = format!("own-{i}");
        seed(&sid);
        assert!(!held(&sid, prompt), "{prompt}");
        assert!(!held(&sid, "hello"), "the turn of {prompt} rebuilds the cache, so the next prompt passes");
    }
    let typed = ["<task-notifications>", "task-notification", "see <task-notification>", "<channels>", "<channel", ""];
    for (i, prompt) in typed.iter().enumerate() {
        let sid = format!("typed-{i}");
        seed(&sid);
        assert!(held(&sid, prompt), "{prompt:?}");
    }

    for (sid, tasks, crons) in [("wait-task", task(), none()), ("wait-cron", none(), cron())] {
        seed(sid);
        hook(sid, "Stop", tasks, crons);
        assert!(waiting(sid), "{sid}");
        assert!(!held(sid, "tick"), "{sid}");
    }
    let compact = serde_json::json!({"hook_event_name": "SessionStart", "session_id": "wait-cron", "source": "compact"});
    ok(&env.run_stdin(&["hook"], compact.to_string().as_bytes()));
    assert!(waiting("wait-cron"), "compaction keeps the scheduled prompts, so the file stays");
    for event in ["Stop", "SessionStart", "SessionEnd"] {
        let sid = format!("cleared-{event}");
        seed(&sid);
        hook(&sid, "Stop", task(), cron());
        assert!(waiting(&sid));
        hook(&sid, event, none(), none());
        assert!(!waiting(&sid), "{event} with nothing pending clears the file");
        assert!(held(&sid, "hello"), "{event}");
    }
    seed("odd");
    hook("odd", "Stop", Value::Null, "soon".into());
    hook("../odd", "Stop", task(), none());
    assert!(!waiting("odd") && !env.home.join("odd.waiting").exists(), "arrays of another type count as nothing pending");
    hook("odd", "Stop", Value::Null, cron());
    assert!(waiting("odd"), "one array of another type does not hide the other");
    hook("odd", "Stop", task(), Value::Null);
    assert!(waiting("odd"));
    let lone_surrogate = format!("\"cut {}ud83d\"", '\\');
    for (i, prompt) in ["7", "null", r#"["x"]"#, lone_surrogate.as_str()].iter().enumerate() {
        let sid = format!("shape-{i}");
        seed(&sid);
        let input = format!(r#"{{"hook_event_name":"UserPromptSubmit","session_id":"{sid}","prompt":{prompt}}}"#);
        let o = env.run_stdin(&["cache-guard"], input.as_bytes());
        assert!(o.status.success() && !o.stdout.is_empty(), "a prompt of another shape is held like a typed one: {prompt}");
    }
}

fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            files_under(&p, out);
        } else {
            out.push(p);
        }
    }
}

#[test]
fn cache_guard_never_writes_the_prompt_text() {
    let env = Env::new();
    let secret = "SENTINEL-prompt-text-4f7e";
    let mut payload: Value = serde_json::from_str(PAYLOAD).unwrap();
    payload["prompt_cache"] = serde_json::json!({"ttl": "5m", "expires_at": 1738429200, "recache_tokens_if_cold": 90_000});
    ok(&env.run_stdin(&["statusline"], payload.to_string().as_bytes()));
    let input = serde_json::json!({"hook_event_name": "UserPromptSubmit", "session_id": "sess-1", "prompt": format!("fix {secret}")});
    let outputs: Vec<Output> = (0..3).map(|_| env.run_stdin(&["cache-guard"], input.to_string().as_bytes())).collect();
    assert!(!outputs[0].stdout.is_empty() && outputs[1].stdout.is_empty(), "blocked, then confirmed");
    payload["session_id"] = "sess-own".into();
    ok(&env.run_stdin(&["statusline"], payload.to_string().as_bytes()));
    let own = serde_json::json!({"hook_event_name": "UserPromptSubmit", "session_id": "sess-own", "prompt": format!("<task-notification>{secret}")});
    let stop = serde_json::json!({
        "hook_event_name": "Stop",
        "session_id": "sess-1",
        "last_assistant_message": secret,
        "background_tasks": [{"id": "t1", "type": "shell", "status": "running", "description": secret, "command": secret}],
        "session_crons": [{"id": "c1", "schedule": "* * * * *", "recurring": true, "prompt": secret}],
    });
    let outputs = [env.run_stdin(&["cache-guard"], own.to_string().as_bytes()), env.run_stdin(&["hook"], stop.to_string().as_bytes())];
    for o in &outputs {
        assert!(!text(&o.stdout).contains(secret) && !text(&o.stderr).contains(secret));
    }
    let mut files = Vec::new();
    files_under(&env.root, &mut files);
    assert!(
        files.iter().any(|f| f.ends_with("sess-1.confirm"))
            && files.iter().any(|f| f.ends_with("sess-own.confirm"))
            && files.iter().any(|f| f.ends_with("sess-1.waiting"))
    );
    for f in files {
        let bytes = std::fs::read(&f).unwrap();
        assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()), "{} holds the prompt", f.display());
    }
}

#[test]
fn hook_appends_a_marker_and_prints_nothing() {
    let env = Env::new();
    let payload = br#"{"hook_event_name":"SessionStart","session_id":"s-9","cwd":"/work/app","source":"startup","model":"claude-opus-5-5","transcript_path":"/x.jsonl"}"#;
    let o = env.run_stdin(&["hook"], payload);
    assert!(o.status.success());
    assert!(o.stdout.is_empty() && o.stderr.is_empty());
    let lines = env.spool_lines();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["kind"], "hook");
    assert_eq!(lines[0]["event"], "SessionStart");
    assert_eq!(lines[0]["source"], "startup");
    assert_eq!(lines[0]["model"], "claude-opus-5-5");

    for bad in [&b""[..], b"garbage", br#"{"session_id":"x"}"#] {
        let o = env.run_stdin(&["hook"], bad);
        assert!(o.status.success() && o.stdout.is_empty());
    }
    assert_eq!(env.spool_lines().len(), 1);
}

#[test]
fn reports_on_demo_data() {
    let env = Env::new();
    env.seed();
    let daily = json(&env.run(&["daily", "--json"]));
    assert!(!daily["daily"].as_array().unwrap().is_empty());
    assert!(daily["totals"]["totalCost"].as_f64().unwrap() > 0.0);

    let table = ok(&env.run(&["daily"]));
    assert!(table.contains("Total") && table.contains("lower bound"), "{table}");
    let breakdown = ok(&env.run(&["daily", "--breakdown", "--since", "20200101"]));
    assert!(breakdown.contains("- "), "{breakdown}");
    assert!(ok(&env.run(&["weekly"])).contains("Week"));
    assert!(ok(&env.run(&["monthly", "--csv"])).contains(','));
    assert!(json(&env.run(&["blocks", "--json"]))["blocks"].is_array());
    assert!(ok(&env.run(&["blocks"])).contains("Window"));
    let sessions = json(&env.run(&["session", "--json"]));
    assert!(!sessions["sessions"].as_array().unwrap().is_empty());

    let status = ok(&env.run(&["status"]));
    assert!(status.contains("5-hour limit") && status.contains("Today"), "{status}");
    assert!(!status.contains("Burn rate") || status.contains("tokens/min"), "{status}");
    let blocks = ok(&env.run(&["blocks", "--breakdown"]));
    assert!(blocks.contains("- project "), "{blocks}");
    let export = ok(&env.run(&["export", "breakdown", "--by", "query-source", "--format", "csv"]));
    assert!(export.contains("repl_main_thread"), "{export}");
    assert!(status.lines().count() <= 16, "{status}");
    assert!(json(&env.run(&["status", "--json"]))["today"].is_object());

    let bad = env.run(&["daily", "--project", "no-such-project"]);
    assert_eq!(bad.status.code(), Some(1));
    let err = text(&bad.stderr);
    assert!(err.contains("Error:") && err.contains("What to do:"), "{err}");
    assert!(!err.contains("panicked"));
}

#[test]
fn doctor_reports_as_json_with_an_exit_code() {
    let env = Env::new();
    env.seed();
    let o = env.run(&["doctor", "--json"]);
    assert!(matches!(o.status.code(), Some(0) | Some(1)), "{}", text(&o.stderr));
    let checks: Value = serde_json::from_slice(&o.stdout).unwrap();
    let checks = checks.as_array().unwrap();
    assert!(checks.iter().any(|c| c["id"] == "database" && c["status"] == "ok"), "{checks:?}");
    let failed = checks.iter().any(|c| c["status"] == "fail");
    assert_eq!(o.status.code(), Some(if failed { 1 } else { 0 }));
    let human = env.run(&["doctor"]);
    assert!(text(&human.stdout).contains("[ok]"));
}

#[test]
fn export_purge_backup_restore_pricing_and_audit() {
    let env = Env::new();
    env.seed();
    let csv = env.root.join("usage.csv");
    let o = env.run(&["export", "usage", "--format", "csv", "-o", csv.to_str().unwrap()]);
    ok(&o);
    assert!(std::fs::read_to_string(&csv).unwrap().lines().count() > 2);
    let sessions: Value = serde_json::from_str(&ok(&env.run(&["export", "sessions", "--format", "json"]))).unwrap();
    assert!(sessions["items"].is_array());

    let id = json(&env.run(&["session", "--json"]))["sessions"][0]["sessionId"].as_str().unwrap().to_string();
    let refused = env.run(&["purge", "--session", &id]);
    assert_eq!(refused.status.code(), Some(1), "no terminal and no --yes must refuse");
    let report = json(&env.run(&["purge", "--session", &id, "--yes", "--json"]));
    assert!(report["requests"].as_i64().unwrap() > 0, "{report}");

    let made = json(&env.run(&["backup", "create", "--json"]));
    let file = made["file"].as_str().unwrap().to_string();
    let list = json(&env.run(&["backup", "list", "--json"]));
    assert!(list.as_array().unwrap().iter().any(|b| b["file"] == file.as_str()));

    let squatter = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let taken = squatter.local_addr().unwrap().port();
    std::fs::write(env.home.join("config.toml"), format!("[server]\nport = {taken}\n[storage]\nencryption = \"off\"\n")).unwrap();
    assert!(ok(&env.run(&["restore", &file])).contains("Restored"), "a foreign listener on the configured port is not Kanjo");
    drop(squatter);

    #[cfg(feature = "server")]
    {
        let port = free_port();
        let (mut server, seen) =
            spawn_until(env.cmd(&["serve", "--port", &port.to_string(), "--no-open"]), "Kanjo dashboard on", Duration::from_secs(60));
        assert!(seen.contains(&format!("http://127.0.0.1:{port}/")), "{seen}");
        let busy = env.run(&["restore", &file]);
        assert_eq!(busy.status.code(), Some(1), "a server on a --port override is found");
        assert!(text(&busy.stderr).contains("running") && text(&busy.stderr).contains(&port.to_string()), "{}", text(&busy.stderr));

        let url = json(&env.run(&["--json", "open"]))["url"].as_str().unwrap().to_string();
        let token = std::fs::read_to_string(env.home.join("access.token")).unwrap();
        assert!(url.starts_with(&format!("http://127.0.0.1:{port}/?token=")), "{url}");
        assert!(!url.contains(token.trim()), "kanjo open never hands out the access token");
        let first = http_get(port, path_of(&url));
        assert!(first.starts_with("HTTP/1.1 303") && first.to_lowercase().contains("set-cookie: kanjo_session="), "{first}");
        assert!(!http_get(port, path_of(&url)).to_lowercase().contains("set-cookie"), "the code works once");

        let _ = server.kill();
        let _ = server.wait();
        assert!(env.home.join("server.json").exists(), "a killed server leaves its record behind");
    }
    let restored = ok(&env.run(&["restore", &file]));
    assert!(restored.contains("Restored"), "a stale record does not block");

    let prices = env.root.join("prices.json");
    std::fs::write(
        &prices,
        r#"{"version":"test-1","source":"test","models":{"claude-opus-5-5":{"input_cost_per_token":0.000004,"output_cost_per_token":0.00002}}}"#,
    )
    .unwrap();
    let unsigned = env.run(&["pricing", "import", prices.to_str().unwrap()]);
    assert_eq!(unsigned.status.code(), Some(1));
    assert!(text(&unsigned.stderr).contains("not signed"));
    let imported = json(&env.run(&["pricing", "import", prices.to_str().unwrap(), "--allow-unsigned", "--json"]));
    assert_eq!(imported["version"], "test-1");
    assert_eq!(imported["signed"], false);
    assert!(ok(&env.run(&["pricing", "reset"])).contains("Price table"));

    ok(&env.run(&["retention", "apply"]));
    assert!(ok(&env.run(&["audit", "verify"])).contains("intact"));
    let audit = json(&env.run(&["audit", "list", "--limit", "50", "--json"]));
    let actions: Vec<&str> = audit["items"].as_array().unwrap().iter().filter_map(|e| e["action"].as_str()).collect();
    for want in ["export", "data.purge", "backup.create", "backup.restore", "pricing.import", "pricing.reset", "retention.apply"] {
        assert!(actions.contains(&want), "{want} missing from {actions:?}");
    }
}

#[test]
fn token_rotate_writes_a_new_token_and_says_what_a_running_server_does() {
    let env = Env::new();
    let token_file = env.home.join("access.token");
    let refused = env.run(&["token", "rotate"]);
    assert_eq!(refused.status.code(), Some(1), "without a database there is no audit log to record the rotation in");
    assert!(!token_file.exists());

    env.seed();
    let said = ok(&env.run(&["token", "rotate"]));
    assert!(said.contains("A new access token") && said.contains("No server is running"), "{said}");
    let first = std::fs::read_to_string(&token_file).unwrap().trim().to_string();
    assert!(first.len() == 64 && first.bytes().all(|b| b.is_ascii_hexdigit()), "{first}");
    assert!(!said.contains(&first), "the token is never printed");
    let pl = ok(&env.run(&["--lang", "pl", "token", "rotate"]));
    assert!(pl.contains("Nowy token dostępu") && pl.contains("nie działa żaden serwer"), "{pl}");
    let second = std::fs::read_to_string(&token_file).unwrap().trim().to_string();
    assert_ne!(first, second);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&token_file).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[cfg(feature = "server")]
    {
        let port = free_port();
        let (mut server, seen) =
            spawn_until(env.cmd(&["serve", "--port", &port.to_string(), "--no-open"]), "Kanjo dashboard on", Duration::from_secs(60));
        assert!(seen.contains("Kanjo dashboard on"), "{seen}");
        let said = ok(&env.run(&["token", "rotate"]));
        assert!(said.contains("still accepts the old token") && said.contains(&server.id().to_string()), "{said}");
        let third = std::fs::read_to_string(&token_file).unwrap().trim().to_string();
        assert!(http_bearer(port, "/api/v1/settings", &second).starts_with("HTTP/1.1 200"), "the running server keeps the old token");
        assert!(http_bearer(port, "/api/v1/settings", &third).starts_with("HTTP/1.1 401"), "and learns the new one only at a restart");
        let _ = server.kill();
        let _ = server.wait();
    }

    let audit = ok(&env.run(&["audit", "list", "--limit", "50", "--json"]));
    let entries: Value = serde_json::from_str(&audit).unwrap();
    let rotations: Vec<&Value> = entries["items"].as_array().unwrap().iter().filter(|e| e["action"] == "token.rotate").collect();
    assert_eq!(rotations.len(), if cfg!(feature = "server") { 3 } else { 2 }, "{audit}");
    assert_eq!(rotations[0]["target"], "access.token");
    assert_eq!(rotations[0]["detail"]["server_running"], cfg!(feature = "server"));
    assert!(!audit.contains(&first) && !audit.contains(&second), "the audit log never holds a token");
}

#[test]
fn up_edits_settings_json_and_keeps_a_backup() {
    let env = Env::new();
    let settings = env.claude.join("settings.json");
    std::fs::write(&settings, "{\n  \"model\": \"opus\"\n}\n").unwrap();
    let mut child = env
        .cmd(&["up", "--yes", "--no-service", "--no-open"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    let backup = |dir: &Path| {
        std::fs::read_dir(dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("settings.json.kanjo-backup-"))
    };
    while start.elapsed() < Duration::from_secs(60) {
        let edited = std::fs::read_to_string(&settings).unwrap_or_default().contains("statusLine");
        if (edited && backup(&env.claude)) || child.try_wait().unwrap().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let o = child.wait_with_output().unwrap();
    let text_now = std::fs::read_to_string(&settings).unwrap();
    assert!(text_now.contains("statusLine") && text_now.contains("SessionStart"), "{text_now}\n{}", text(&o.stderr));
    let home_in_command = env.home.display().to_string().replace('\\', "/");
    assert!(
        text_now.contains("--home ") && text_now.replace("\\\\", "/").replace('\\', "/").contains(&home_in_command),
        "a data directory other than the default is named in the command: {text_now}"
    );
    assert!(text_now.contains("\"model\": \"opus\""));
    assert!(backup(&env.claude));
    let out = text(&o.stdout);
    assert!(out.contains("Kanjo found") && out.contains("Kanjo will"), "{out}");

    let before = std::fs::read_to_string(&settings).unwrap();
    let seen = run_until(env.cmd(&["up", "--yes", "--no-service", "--no-open"]), "already set up", Duration::from_secs(60));
    assert!(seen.contains("already set up"), "{seen}");
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), before, "a second run changes nothing");

    let refused = env.run(&["up", "--no-service", "--no-open"]);
    assert_eq!(refused.status.code(), Some(1), "no consent without a terminal");
    assert!(text(&refused.stderr).contains("--yes"));
}

#[test]
fn up_and_doctor_count_the_transcripts_import_reads() {
    let env = Env::new();
    let projects = env.claude.join("projects");
    let workflow = projects.join("-work-app/s1/subagents/workflows/wf-1");
    std::fs::create_dir_all(&workflow).unwrap();
    std::fs::create_dir_all(projects.join("-work-empty")).unwrap();
    for file in [
        projects.join("-work-app/s1.jsonl"),
        projects.join("-work-app/s1/subagents/agent-a1.jsonl"),
        workflow.join("agent-b2.jsonl"),
        workflow.join("journal.jsonl"),
    ] {
        std::fs::write(file, "").unwrap();
    }
    let up = env.run(&["up", "--no-service", "--no-open"]);
    assert_eq!(up.status.code(), Some(1), "stops at the question");
    let doctor = env.run(&["doctor"]);
    let imported = json(&env.run(&["import", "--json"]));
    let (up, doctor) = (text(&up.stdout), text(&doctor.stdout));
    assert!(up.contains(" 3 transcripts in 1 project;"), "{up}");
    assert!(doctor.contains(" 3 transcripts in 1 project\n"), "{doctor}");
    assert_eq!(imported["files"], 3);
}

#[test]
fn messages_in_both_languages() {
    let env = Env::new();
    let empty_en = env.run(&["status"]);
    assert_eq!(empty_en.status.code(), Some(1));
    assert!(text(&empty_en.stderr).contains("What to do:"));
    let empty_pl = env.run(&["--lang", "pl", "status"]);
    let err = text(&empty_pl.stderr);
    assert!(err.contains("Błąd:") && err.contains("Co zrobić:"), "{err}");
    let by_env = env.cmd(&["status"]).env("LANG", "pl_PL.UTF-8").stdin(Stdio::null()).output().unwrap();
    assert!(text(&by_env.stderr).contains("Błąd:"));

    env.seed();
    let en = ok(&env.run(&["--lang", "en", "status"]));
    assert!(en.contains("Weekly limit"));
    let pl = ok(&env.run(&["--lang", "pl", "status"]));
    assert!(pl.contains("Limit tygodniowy") && pl.contains("Dzisiaj"), "{pl}");
    let pl_daily = ok(&env.run(&["--lang", "pl", "daily"]));
    assert!(pl_daily.contains("Razem") && pl_daily.contains("dolna granica"), "{pl_daily}");
}

#[test]
fn the_stored_language_setting_beats_lang() {
    let env = Env::new();
    env.seed();
    let paths = kanjo_core::paths::Paths::at(&env.home, &env.claude);
    let config = kanjo_core::config::Config::load(&paths).unwrap();
    let (store, _) = kanjo_ops::open_store_with(&paths, &config, None).unwrap();
    let mut settings = kanjo_core::settings::Settings::load(&store).unwrap();
    settings.language = kanjo_core::settings::Language::Pl;
    settings.save(&store).unwrap();
    drop(store);
    let pl = ok(&env.run(&["status"]));
    assert!(pl.contains("Dzisiaj"), "{pl}");
    let en = ok(&env.run(&["--lang", "en", "status"]));
    assert!(en.contains("Today"), "{en}");
}

#[cfg(feature = "server")]
#[test]
fn demo_serves_on_the_given_port() {
    let env = Env::new();
    let home = env.root.join("demo-home");
    let port = free_port();
    let args = ["--home", home.to_str().unwrap(), "demo", "--port", &port.to_string(), "--no-open", "--days", "3"];
    let (mut child, seen) = spawn_until(env.cmd(&args), "--home", Duration::from_secs(60));
    assert!(seen.contains(&format!("http://127.0.0.1:{port}/")), "{seen}");
    let link = seen.split_whitespace().find(|w| w.contains("?token=")).unwrap_or_else(|| panic!("no sign-in link: {seen}"));
    let token = std::fs::read_to_string(home.join("access.token")).unwrap();
    assert!(!link.contains(token.trim()), "the printed link carries a login code, not the token");
    assert!(http_get(port, path_of(link)).to_lowercase().contains("set-cookie: kanjo_session="));
    assert!(http_get(port, "/api/v1/health").contains("\"ok\""));
    let url = json(&env.run(&["--home", home.to_str().unwrap(), "--json", "open"]))["url"].as_str().unwrap().to_string();
    assert!(http_get(port, path_of(&url)).to_lowercase().contains("set-cookie: kanjo_session="), "kanjo open finds the demo");
    let _ = child.kill();
    let _ = child.wait();

    let daily = json(&env.run(&["--home", home.to_str().unwrap(), "daily", "--json"]));
    let days = daily["daily"].as_array().unwrap().len();
    assert!((1..=4).contains(&days), "--days 3 reaches the server: {days} days");
}

#[cfg(feature = "server")]
#[test]
fn demo_leaves_the_data_directory_of_kanjo_home_alone() {
    let env = Env::new();
    let real = env.root.join("real-home");
    std::fs::create_dir_all(&real).unwrap();
    let port = free_port();
    let mut cmd = env.cmd(&["demo", "--port", &port.to_string(), "--no-open"]);
    cmd.env("KANJO_HOME", &real);
    let seen = run_until(cmd, "Kanjo dashboard on", Duration::from_secs(60));
    assert!(seen.contains("Kanjo dashboard on"), "{seen}");
    assert_eq!(std::fs::read_dir(&real).unwrap().count(), 0, "nothing was written to KANJO_HOME");
}

#[test]
fn demo_refuses_a_real_installation() {
    let env = Env::new();
    let real = env.root.join("real");
    std::fs::create_dir_all(real.join("spool")).unwrap();
    std::fs::write(real.join("kanjo.key"), "k").unwrap();
    let o = env.run(&["--home", real.to_str().unwrap(), "demo", "--no-open"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o.stderr).contains("real Kanjo installation"), "{}", text(&o.stderr));
    std::fs::remove_file(real.join("kanjo.key")).unwrap();
    let o = env.cmd(&["demo", "--seed-only"]).env("KANJO_HOME", &real).stdin(Stdio::null()).output().unwrap();
    assert_eq!(o.status.code(), Some(1), "a home with a spool is in use");
    assert!(!real.join("kanjo.db").exists());
}

#[cfg(feature = "server")]
#[test]
fn a_refused_bind_says_why_instead_of_blaming_the_port() {
    let env = Env::new();
    let o = env.run(&["serve", "--bind", "0.0.0.0", "--port", &free_port().to_string(), "--no-open"]);
    assert_eq!(o.status.code(), Some(1));
    let err = text(&o.stderr);
    assert!(err.contains("tls_cert") && !err.contains("already taken"), "{err}");
    assert!(!text(&o.stdout).contains("Kanjo dashboard on"), "no banner for a server that never started");
}

#[test]
fn a_database_made_without_encryption_says_how_to_open_it() {
    let env = Env::new();
    env.seed();
    env.write_config("");
    let o = env.run(&["status"]);
    assert_eq!(o.status.code(), Some(1));
    let err = text(&o.stderr);
    assert!(err.contains("never encrypted") && err.contains("encryption = \"off\""), "{err}");
}

#[test]
fn open_says_how_to_start_the_dashboard() {
    let env = Env::new();
    let squatter = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    std::fs::write(env.home.join("config.toml"), format!("[server]\nport = {}\n", squatter.local_addr().unwrap().port())).unwrap();
    let o = env.run(&["--json", "open"]);
    assert_eq!(o.status.code(), Some(1));
    let err = text(&o.stderr);
    assert!(err.contains("not running") && err.contains("kanjo up"), "{err}");
    assert!(o.stdout.is_empty(), "nothing is handed to whatever holds the port");
    assert!(!env.home.join("access.token").exists());
    drop(squatter);
}

#[test]
fn completions_and_help() {
    let env = Env::new();
    assert!(ok(&env.run(&["completions", "bash"])).contains("kanjo"));
    assert!(ok(&env.run(&["--version"])).contains("kanjo"));
}

/// Kanjo is neuter in Polish, as in the web UI: "Kanjo znalazło", never "Kanjo znalazł".
#[test]
fn polish_texts_treat_kanjo_as_neuter() {
    let sources = [
        include_str!("../src/setup.rs"),
        include_str!("../src/data.rs"),
        include_str!("../src/reports.rs"),
        include_str!("../src/app.rs"),
        include_str!("../src/error.rs"),
        include_str!("../../kanjo-setup/src/doctor.rs"),
        include_str!("../../kanjo-setup/src/claude.rs"),
        include_str!("../../kanjo-setup/src/service.rs"),
    ];
    for src in sources {
        for (i, _) in src.match_indices("Kanjo ") {
            let rest = &src[i + "Kanjo ".len()..];
            let rest = rest.strip_prefix("nie ").unwrap_or(rest);
            let word: String = rest.chars().take_while(|c| c.is_alphabetic()).collect();
            assert!(!word.ends_with('ł') && word != "sam" && word != "gotowy", "masculine form: Kanjo {word}");
        }
    }
}

fn keepalive_payload(session: &str, tasks: &str) -> String {
    format!(
        r#"{{"hook_event_name":"Stop","session_id":"{session}","cwd":"/work/app","last_assistant_message":"secret text","background_tasks":[{tasks}]}}"#
    )
}

const SUBAGENT_TASK: &str = r#"{"id":"t1","type":"subagent","description":"secret task"}"#;

fn wake_lines(env: &Env) -> Vec<Value> {
    env.spool_lines().into_iter().filter(|l| l["event"] == "KeepaliveWake").collect()
}

#[test]
fn keepalive_without_background_agents_exits_at_once() {
    let env = Env::new();
    let shell = r#"{"id":"t1","type":"shell","command":"sleep 1000"}"#;
    let o = env.run_stdin(&["keepalive"], keepalive_payload("sess-1", shell).as_bytes());
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    assert!(o.stdout.is_empty() && o.stderr.is_empty());
    assert!(!env.home.join("keepalive/sess-1").exists(), "no waiter, no marker");
    assert!(env.spool_lines().is_empty());
}

#[test]
fn keepalive_wakes_the_session_while_agents_run() {
    let env = Env::new();
    let start = Instant::now();
    let mut cmd = env.cmd(&["--claude-dir", env.claude.to_str().unwrap(), "keepalive"]);
    cmd.env("KANJO_KEEPALIVE_DELAY_SECS", "1");
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(keepalive_payload("sess-2", SUBAGENT_TASK).as_bytes()).unwrap();
    let o = child.wait_with_output().unwrap();
    assert_eq!(o.status.code(), Some(2), "{}", text(&o.stderr));
    assert!(start.elapsed() >= Duration::from_secs(1));
    assert!(text(&o.stderr).contains("Kanjo cache keepalive: background work may still be running."));
    let lines = wake_lines(&env);
    assert_eq!(lines.len(), 1);
    assert_eq!((lines[0]["session_id"].as_str(), lines[0]["cwd"].as_str()), (Some("sess-2"), Some("/work/app")));
    let spooled = env.spool_lines().iter().map(|l| l.to_string()).collect::<String>();
    assert!(!spooled.contains("secret"), "no conversation text is kept: {spooled}");
    assert!(!env.home.join("keepalive/sess-2").exists(), "the waiter removes its marker when it wakes");
}

#[test]
fn background_work_that_never_ends_is_not_waited_on_past_the_longest_hold() {
    let env = Env::new();
    let payload = keepalive_payload("sess-2", SUBAGENT_TASK).replace(r#""cwd""#, r#""stop_hook_active":true,"cwd""#);
    for (hours, code) in [(13, 0), (11, 2)] {
        let since = now_ms() - hours * 3_600_000;
        std::fs::write(env.cache_file("sess-2.idle"), format!(r#"{{"since":{since},"woken":true}}"#)).unwrap();
        assert_eq!(ended(env.keepalive(&payload, &[])).0, Some(code), "{hours} h");
    }
    assert_eq!(wake_lines(&env).len(), 1);
}

#[test]
fn keepalive_stands_down_when_a_later_stop_replaces_the_marker() {
    let env = Env::new();
    let mut cmd = env.cmd(&["keepalive"]);
    cmd.env("KANJO_KEEPALIVE_DELAY_SECS", "30");
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(keepalive_payload("sess-3", SUBAGENT_TASK).as_bytes()).unwrap();
    let marker = env.home.join("keepalive/sess-3");
    let start = Instant::now();
    while std::fs::read_to_string(&marker).unwrap_or_default().is_empty() && start.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let first = std::fs::read_to_string(&marker).unwrap();
    assert!(!first.is_empty());
    let o = env.run_stdin(&["keepalive"], keepalive_payload("sess-3", "").as_bytes());
    assert_eq!(o.status.code(), Some(0));
    assert!(!marker.exists(), "a Stop without agents removes the marker");
    let o = child.wait_with_output().unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    assert!(o.stderr.is_empty());
    assert!(wake_lines(&env).is_empty());

    std::fs::write(&marker, "left").unwrap();
    let o = env.run_stdin(&["hook"], br#"{"hook_event_name":"SessionEnd","session_id":"sess-3"}"#);
    assert_eq!(o.status.code(), Some(0));
    assert!(!marker.exists(), "SessionEnd removes the marker");

    let stale = env.home.join("keepalive/crashed");
    std::fs::write(&stale, "1-1").unwrap();
    let old = std::time::SystemTime::now() - Duration::from_secs(15 * 3600);
    std::fs::File::options().write(true).open(&stale).unwrap().set_modified(old).unwrap();
    std::fs::write(env.home.join("keepalive/recent"), "1-2").unwrap();
    env.run_stdin(&["keepalive"], keepalive_payload("sess-5", "").as_bytes());
    assert!(!stale.exists(), "markers no waiter can hold any more are pruned");
    assert!(env.home.join("keepalive/recent").exists());
}

#[test]
fn keepalive_ignores_bad_session_ids_and_input() {
    let env = Env::new();
    let long = "a".repeat(129);
    for id in ["", "../config", "a b", "sess/1", long.as_str()] {
        let mut cmd = env.cmd(&["keepalive"]);
        cmd.env("KANJO_KEEPALIVE_DELAY_SECS", "1");
        let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(keepalive_payload(id, SUBAGENT_TASK).as_bytes()).unwrap();
        let o = child.wait_with_output().unwrap();
        assert_eq!(o.status.code(), Some(0), "{id}: {}", text(&o.stderr));
    }
    for bad in [&b""[..], b"garbage", b"[]", br#"{"session_id":"s","background_tasks":"x"}"#] {
        assert_eq!(env.run_stdin(&["keepalive"], bad).status.code(), Some(0));
        assert_eq!(env.run_stdin(&["keepalive-agent"], bad).status.code(), Some(0));
    }
    assert!(wake_lines(&env).is_empty());
    let markers: Vec<String> =
        std::fs::read_dir(env.home.join("keepalive")).unwrap().map(|d| d.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert!(markers.is_empty(), "no marker without a valid session id and agents: {markers:?}");

    let o = env.run_stdin(&["hook"], br#"{"hook_event_name":"SessionEnd","session_id":"../config.toml"}"#);
    assert_eq!(o.status.code(), Some(0));
    assert!(env.home.join("config.toml").exists(), "a session id never names a file outside the marker directory");
}

#[test]
fn keepalive_agent_prints_the_waiting_rule() {
    let env = Env::new();
    let payload =
        br#"{"hook_event_name":"SubagentStart","session_id":"sess-4","cwd":"/work/app","agent_type":"workflow-subagent","agent_id":"a1"}"#;
    let o = env.run_stdin(&["keepalive-agent"], payload);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let v = json(&o);
    assert_eq!(v["hookSpecificOutput"]["hookEventName"], "SubagentStart");
    let text = v["hookSpecificOutput"]["additionalContext"].as_str().unwrap();
    assert!(text.contains("240000 ms") && text.contains("one reply must never wait longer than 240 s in total"), "{text}");
    let lines = env.spool_lines();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["event"], "KeepaliveAgent");
    assert_eq!(lines[0]["agent_type"], "workflow-subagent");
    assert_eq!(lines[0]["session_id"], "sess-4");
}

const KEEP_WARM: &str = "[keepalive]\nsession = true\nkeep_warm = true\nkeep_warm_hours = 4\n";

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}

fn stop_payload(session: &str, continued: bool) -> String {
    serde_json::json!({"hook_event_name": "Stop", "session_id": session, "cwd": "/work/app", "stop_hook_active": continued,
        "last_assistant_message": "secret text", "background_tasks": []})
    .to_string()
}

impl Env {
    fn cache_file(&self, name: &str) -> PathBuf {
        let dir = self.home.join("cache-state");
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    fn cache_expires_in(&self, session: &str, secs: i64, ttl: &str) {
        let state =
            serde_json::json!({"expires_at": now_ms() + secs * 1000, "recache_tokens_if_cold": 80400, "ttl": ttl, "model_id": null});
        std::fs::write(self.cache_file(&format!("{session}.json")), state.to_string()).unwrap();
    }

    fn idle_since(&self, session: &str) -> Option<i64> {
        let bytes = std::fs::read(self.cache_file(&format!("{session}.idle"))).ok()?;
        serde_json::from_slice::<Value>(&bytes).unwrap()["since"].as_i64()
    }

    /// Starts the keepalive hook with a delay of one second instead of 50 minutes.
    fn keepalive(&self, payload: &str, vars: &[(&str, &str)]) -> std::process::Child {
        let mut cmd = self.cmd(&["keepalive"]);
        cmd.env("KANJO_KEEPALIVE_DELAY_SECS", "1").envs(vars.iter().copied());
        let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(payload.as_bytes()).unwrap();
        child
    }
}

/// The exit code and stderr of a hook that must end within 20 seconds.
fn ended(mut child: std::process::Child) -> (Option<i32>, String) {
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(20) {
            let _ = child.kill();
            panic!("the hook still waits");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let o = child.wait_with_output().unwrap();
    (o.status.code(), text(&o.stderr))
}

/// Lets the delay and a check pass and makes sure the hook still waits.
fn still_waits(child: &mut std::process::Child) {
    std::thread::sleep(Duration::from_millis(2500));
    assert!(child.try_wait().unwrap().is_none(), "the hook ended early");
}

#[test]
fn keep_warm_wakes_an_idle_session_before_its_cache_expires() {
    let env = Env::new();
    env.write_config(KEEP_WARM);
    env.cache_expires_in("idle-1", 600, "1h");
    let before = now_ms();
    let (code, err) = ended(env.keepalive(&stop_payload("idle-1", false), &[]));
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("the user is away") && err.contains("reply with one word") && !err.contains("background work"), "{err}");
    let wakes = wake_lines(&env);
    assert_eq!(wakes.len(), 1);
    assert_eq!((wakes[0]["session_id"].as_str(), wakes[0]["cwd"].as_str()), (Some("idle-1"), Some("/work/app")));
    assert!(!wakes[0].to_string().contains("secret"));
    assert!(!env.home.join("keepalive/idle-1").exists());
    assert!(env.idle_since("idle-1").unwrap() >= before);

    let mut agents: Value = serde_json::from_str(&stop_payload("idle-1", false)).unwrap();
    agents["background_tasks"] = serde_json::json!([{"id": "t1", "type": "subagent"}]);
    let (code, err) = ended(env.keepalive(&agents.to_string(), &[]));
    assert_eq!(code, Some(2));
    assert!(err.contains("background work may still be running"), "the text for background work wins: {err}");
}

#[test]
fn keep_warm_never_wakes_what_it_should_not() {
    let env = Env::new();
    env.write_config(KEEP_WARM);
    let no_wake = |sid: &str, vars: &[(&str, &str)]| {
        assert_eq!(ended(env.keepalive(&stop_payload(sid, true), vars)), (Some(0), String::new()), "{sid}");
        assert!(!env.home.join("keepalive").join(sid).exists(), "{sid} leaves no marker");
    };
    env.cache_expires_in("cold", -1, "1h");
    no_wake("cold", &[]);
    env.cache_expires_in("short", 240, "5m");
    no_wake("short", &[]);
    no_wake("no-status-line", &[]);

    env.cache_expires_in("nobody", 600, "1h");
    no_wake("nobody", &[("CLAUDE_CODE_SESSION_ATTENDED", "0")]);

    // These wait until the cache is too close to its expiry, 30 s before it.
    env.cache_expires_in("over", 33, "1h");
    std::fs::write(env.cache_file("over.idle"), format!(r#"{{"since":{},"woken":true}}"#, now_ms() - 5 * 3_600_000)).unwrap();
    no_wake("over", &[]);
    env.cache_expires_in("off", 33, "1h");
    std::fs::write(env.cache_file("off.warm"), r#"{"hours":0}"#).unwrap();
    no_wake("off", &[]);

    env.cache_expires_in("disabled", 600, "1h");
    for config in ["", "[keepalive]\nkeep_warm = 3\n"] {
        env.write_config(config);
        no_wake("disabled", &[]);
    }
    assert!(wake_lines(&env).is_empty());
}

/// The end of a transcript whose last request started `ago` seconds before now.
fn transcript(env: &Env, session: &str, ago: i64, ttl: &str) -> PathBuf {
    let at = |ms: i64| jiff::Timestamp::from_millisecond(now_ms() - ago * 1000 + ms).unwrap().to_string();
    let write = format!("ephemeral_{ttl}_input_tokens");
    let lines = [
        serde_json::json!({"type": "user", "timestamp": at(0), "message": {"role": "user", "content": "secret text"}}),
        serde_json::json!({"type": "assistant", "timestamp": at(500), "message": {"id": "m1", "model": "claude-opus-5-5",
            "usage": {"input_tokens": 1, "output_tokens": 2, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 90_000,
                "cache_creation": {write: 90_000}}}}),
    ];
    let path = env.home.join(format!("{session}.jsonl"));
    std::fs::write(&path, lines.map(|l| l.to_string() + "\n").concat()).unwrap();
    path
}

#[test]
fn a_session_without_a_status_line_is_kept_warm_from_its_transcript() {
    let env = Env::new();
    env.write_config(KEEP_WARM);
    let run = |sid: &str, path: &Path, vars: &[(&str, &str)]| {
        let mut payload: Value = serde_json::from_str(&stop_payload(sid, false)).unwrap();
        payload["transcript_path"] = path.to_str().unwrap().into();
        ended(env.keepalive(&payload.to_string(), vars)).0
    };
    let state = |sid: &str| std::fs::read_to_string(env.cache_file(&format!("{sid}.json"))).ok();

    let rc = [("CLAUDE_CODE_SESSION_ATTENDED", "0"), ("CLAUDE_CODE_BRIDGE_SESSION_ID", "session_x")];
    let path = transcript(&env, "rc-1", 3000, "1h");
    assert_eq!(run("rc-1", &path, &rc), Some(0), "the variable alone can come from the session that started this one");
    let bridge = "{\"type\":\"bridge-session\",\"sessionId\":\"rc-1\"}\n";
    std::fs::write(&path, bridge.to_string() + &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(run("rc-1", &path, &rc[..1]), Some(0), "Remote Control is no longer connected");
    assert_eq!(run("rc-1", &path, &rc), Some(2));
    let noted = state("rc-1").unwrap();
    assert!(noted.contains("\"recache_tokens_if_cold\":null") && noted.contains("claude-opus-5-5") && !noted.contains("secret"), "{noted}");
    ok(&env.run(&["warm", "6", "--session", "rc-1"]));
    transcript(&env, "nobody", 3000, "1h");
    assert_eq!(run("nobody", &env.home.join("nobody.jsonl"), &rc[..1]), Some(0), "a run nobody attends");
    assert_eq!(state("nobody"), None);

    assert_eq!(run("cold", &transcript(&env, "cold", 3700, "1h"), &[]), Some(0));
    assert_eq!(run("short", &transcript(&env, "short", 60, "5m"), &[]), Some(0));
    assert_eq!(run("other", &path, &[]), Some(0), "the transcript of another session");
    assert_eq!(state("other"), None);

    env.cache_expires_in("both", 600, "1h");
    let before = state("both");
    assert_eq!(run("both", &transcript(&env, "both", 3000, "1h"), &[]), Some(2));
    assert_eq!(state("both"), before, "the status line knows more about the same request");
    env.cache_expires_in("both", -600, "1h");
    assert_eq!(run("both", &transcript(&env, "both", 3000, "1h"), &[]), Some(2), "a later turn without a status line");
    let cold = now_ms() - 60_000;
    std::fs::write(env.cache_file("both.json"), format!(r#"{{"expires_at":{cold},"ttl":"1h","cold_at":{cold}}}"#)).unwrap();
    assert_eq!(run("both", &transcript(&env, "both", 3000, "1h"), &[]), Some(0), "reported cold after its last request");

    let uncached = transcript(&env, "uncached", 2900, "1h");
    env.cache_expires_in("uncached", 600, "1h");
    std::fs::write(&uncached, std::fs::read_to_string(&uncached).unwrap().replace("90000", "0")).unwrap();
    assert_eq!(run("uncached", &uncached, &[]), Some(0), "the last request did not use the cache");
}

#[test]
fn a_change_made_while_a_session_waits_takes_effect() {
    let env = Env::new();
    env.write_config(&KEEP_WARM.replace("= 4", "= 0"));
    env.cache_expires_in("sess-1", 600, "1h");
    let mut waiter = env.keepalive(&stop_payload("sess-1", false), &[]);
    still_waits(&mut waiter);
    assert!(ok(&env.run(&["warm", "3", "--session", "sess-1"])).contains("is kept warm until"));
    assert_eq!(ended(waiter).0, Some(2));

    ok(&env.run(&["warm", "off", "--session", "sess-1"]));
    let mut waiter = env.keepalive(&stop_payload("sess-1", false), &[]);
    still_waits(&mut waiter);
    std::fs::write(env.home.join("config.toml"), "not a config").unwrap();
    std::fs::remove_file(env.cache_file("sess-1.warm")).unwrap();
    still_waits(&mut waiter);
    env.run_stdin(&["hook"], br#"{"hook_event_name":"SessionEnd","session_id":"sess-1"}"#);
    assert_eq!(ended(waiter), (Some(0), String::new()));
    assert_eq!(wake_lines(&env).len(), 1);
}

#[test]
fn a_running_turn_is_not_woken_and_one_without_a_stop_event_resumes_the_wait() {
    let env = Env::new();
    env.write_config(KEEP_WARM);
    env.cache_expires_in("sess-1", 600, "1h");
    let send = |event: &str| {
        let payload = format!(r#"{{"hook_event_name":"{event}","session_id":"sess-1","prompt":"secret"}}"#);
        let o = env.run_stdin(&["keepalive"], payload.as_bytes());
        assert!(o.status.success() && o.stdout.is_empty() && o.stderr.is_empty(), "{event}");
    };
    let state = || json(&env.run(&["warm", "--session", "sess-1", "--json"]))["state"].clone();
    let marker = env.home.join("keepalive/sess-1");
    for end in ["Interrupt", "StopFailure"] {
        let mut waiter = env.keepalive(&stop_payload("sess-1", false), &[("KANJO_KEEPALIVE_DELAY_SECS", "8")]);
        let start = Instant::now();
        while !marker.exists() {
            assert!(start.elapsed() < Duration::from_secs(8), "no waiter");
            std::thread::sleep(Duration::from_millis(20));
        }
        send(end);
        assert_eq!(state(), "holding", "nothing to resume");
        send("UserPromptSubmit");
        send("UserPromptSubmit");
        assert_eq!(state(), "ready");
        std::thread::sleep(Duration::from_secs(8).saturating_sub(start.elapsed()));
        still_waits(&mut waiter);
        send(end);
        assert_eq!(ended(waiter).0, Some(2), "{end}");
        send("UserPromptSubmit");
        assert!(!marker.exists(), "a prompt without a waiter leaves no marker");
    }

    let waiter = env.keepalive(&stop_payload("sess-1", false), &[("KANJO_KEEPALIVE_DELAY_SECS", "30")]);
    while !marker.exists() {
        std::thread::sleep(Duration::from_millis(20));
    }
    env.run_stdin(&["hook"], br#"{"hook_event_name":"SessionStart","source":"compact","session_id":"sess-1"}"#);
    assert!(marker.exists());
    env.run_stdin(&["hook"], br#"{"hook_event_name":"SessionStart","source":"resume","session_id":"sess-1"}"#);
    assert_eq!(ended(waiter), (Some(0), String::new()), "a resumed session has no waiter");
    assert_eq!(state(), "ready");
}

#[test]
fn wake_turns_do_not_extend_the_hold_and_other_turns_do() {
    let env = Env::new();
    env.write_config(KEEP_WARM);
    env.cache_expires_in("sess-1", 600, "1h");
    let turn = |continued: bool| {
        assert_eq!(ended(env.keepalive(&stop_payload("sess-1", continued), &[])).0, Some(2));
        env.idle_since("sess-1").unwrap()
    };
    let first = turn(false);
    assert_eq!((turn(true), turn(true)), (first, first));
    assert!(turn(false) > first);

    env.run_stdin(&["hook"], br#"{"hook_event_name":"SessionEnd","session_id":"sess-1"}"#);
    assert_eq!(env.idle_since("sess-1"), None);
    assert!(env.cache_file("sess-1.json").exists());
}

#[test]
fn background_keepalive_follows_its_own_switch() {
    let env = Env::new();
    let payload = keepalive_payload("sess-1", SUBAGENT_TASK);
    env.write_config("[keepalive]\nsession = false\n");
    assert_eq!(ended(env.keepalive(&payload, &[])), (Some(0), String::new()));
    assert_eq!(env.idle_since("sess-1"), None, "nothing is on, nothing is stored");
    env.write_config("[keepalive]\nsession = true\n");
    env.cache_expires_in("sess-1", 600, "1h");
    assert_eq!(ended(env.keepalive(&payload, &[("CLAUDE_CODE_SESSION_ATTENDED", "0")])).0, Some(2), "agents of an unattended run count");
    env.cache_expires_in("sess-1", -60, "1h");
    assert_eq!(ended(env.keepalive(&payload, &[])).0, Some(0), "a cold cache is not written again");
    assert_eq!(wake_lines(&env).len(), 1);
}

#[test]
fn statusline_shows_keep_warm_behind_the_countdown() {
    let env = Env::new();
    let mut payload: Value = serde_json::from_str(PAYLOAD).unwrap();
    payload["prompt_cache"] = serde_json::json!({"warm": true, "ttl": "1h", "expires_at": now_ms() / 1000 + 1770});
    let cache_line = |payload: &Value, color: bool| {
        let mut cmd = env.cmd(&["statusline"]);
        if color {
            cmd.env_remove("NO_COLOR");
        }
        let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(payload.to_string().as_bytes()).unwrap();
        ok(&child.wait_with_output().unwrap()).lines().nth(1).unwrap_or_default().to_string()
    };
    assert_eq!(cache_line(&payload, false), "cache 30m", "nothing while keep-warm is switched off");
    env.write_config(KEEP_WARM);
    assert_eq!(cache_line(&payload, false), "cache 30m | warm 4h");
    std::fs::write(env.cache_file("sess-1.idle"), format!(r#"{{"since":{}}}"#, now_ms() - 30_000)).unwrap();
    std::fs::create_dir_all(env.home.join("keepalive")).unwrap();
    std::fs::write(env.home.join("keepalive/sess-1"), "1-1").unwrap();
    assert_eq!(cache_line(&payload, false), "cache 30m | warm 4h00m left");

    let record = serde_json::json!({"pid": 1, "addr": "127.0.0.1:9", "url": "http://127.0.0.1:9/", "auth": true, "demo": false,
        "instance": "i", "version": "test", "started_at": 1});
    std::fs::write(env.home.join("server.json"), record.to_string()).unwrap();
    assert!(!cache_line(&payload, true).contains("\x1b]8"), "no link to a server that is gone");
    let server = std::fs::File::open(env.home.join("server.json")).unwrap();
    server.lock_shared().unwrap();
    let linked = "\x1b]8;;http://127.0.0.1:9/#/sessions/sess-1\x1b\\\x1b[32mwarm 4h00m left\x1b[0m\x1b]8;;\x1b\\";
    assert!(cache_line(&payload, true).ends_with(linked), "{:?}", cache_line(&payload, true));
    assert_eq!(cache_line(&payload, false), "cache 30m | warm 4h00m left", "no link without colour");
    drop(server);

    std::fs::write(env.cache_file("sess-1.warm"), r#"{"hours":0}"#).unwrap();
    assert_eq!(cache_line(&payload, false), "cache 30m | warm off");
    std::fs::remove_file(env.cache_file("sess-1.warm")).unwrap();
    payload["prompt_cache"]["ttl"] = "5m".into();
    assert_eq!(cache_line(&payload, false), "cache 30m | warm n/a");
    payload["prompt_cache"]["warm"] = false.into();
    assert_eq!(cache_line(&payload, false), "cache expired");

    env.cache_expires_in("sess-1", 600, "1h");
    payload["prompt_cache"] = serde_json::json!({"warm": false, "ttl": "1h", "expires_at": null});
    cache_line(&payload, false);
    let state: Value = serde_json::from_slice(&std::fs::read(env.cache_file("sess-1.json")).unwrap()).unwrap();
    assert!(state["expires_at"].as_i64().unwrap() <= now_ms() && state["recache_tokens_if_cold"] == 80400, "{state}");
    assert_eq!(state["cold_at"], state["expires_at"]);
    let first = state["cold_at"].clone();
    cache_line(&payload, false);
    let again: Value = serde_json::from_slice(&std::fs::read(env.cache_file("sess-1.json")).unwrap()).unwrap();
    assert_eq!(again["cold_at"], first, "the first report counts");
    std::fs::remove_file(env.cache_file("sess-1.json")).unwrap();
    cache_line(&payload, false);
    let alone: Value = serde_json::from_slice(&std::fs::read(env.cache_file("sess-1.json")).unwrap()).unwrap();
    assert!(alone["cold_at"].is_i64() && alone["ttl"].is_null(), "{alone}");
    assert_eq!(ended(env.keepalive(&stop_payload("sess-1", false), &[])), (Some(0), String::new()), "a cache reported cold is not woken");
}

#[test]
fn warm_shows_and_changes_keep_warm_of_a_session() {
    let env = Env::new();
    let refused = |args: &[&str], needle: &str| {
        let o = env.run(args);
        assert_eq!(o.status.code(), Some(1), "{args:?}");
        assert!(o.stdout.is_empty() && text(&o.stderr).contains(needle), "{args:?}: {}", text(&o.stderr));
    };
    env.cache_expires_in("sess-1", 600, "1h");
    refused(&["warm", "4", "--session", "sess-1"], "switched off");
    env.write_config(KEEP_WARM);
    refused(&["warm"], "no session was named");
    for id in ["unknown", "../config", "a b"] {
        refused(&["warm", "4", "--session", id], "knows no session");
    }
    for hours in ["1", "13", "0", "4m", "x", ""] {
        refused(&["warm", hours, "--session", "sess-1"], "2 to 12, off or default");
    }
    assert!(!env.cache_file("sess-1.warm").exists());

    let inside = |args: &[&str]| env.cmd(args).env("CLAUDE_CODE_SESSION_ID", "sess-1").stdin(Stdio::null()).output().unwrap();
    assert!(ok(&inside(&["warm"])).contains("4 h after the next turn ends (the default)"));
    for (hours, chosen) in [("6", 6), ("5h", 5), ("off", 0)] {
        let v = json(&inside(&["warm", hours, "--json"]));
        assert_eq!((v["chosen_hours"].as_i64(), v["default_hours"].as_i64()), (Some(chosen), Some(4)), "{hours}");
    }
    assert!(ok(&inside(&["warm"])).contains("is not kept warm (chosen for this session)"));
    assert!(ok(&inside(&["--lang", "pl", "warm"])).contains("nie jest podtrzymywany (wybrane dla tej sesji)"));
    let v = json(&inside(&["warm", "default", "--json"]));
    assert_eq!((v["state"].as_str(), &v["chosen_hours"]), (Some("ready"), &Value::Null));

    std::fs::write(env.cache_file("sess-1.idle"), format!(r#"{{"since":{}}}"#, now_ms())).unwrap();
    std::fs::create_dir_all(env.home.join("keepalive")).unwrap();
    std::fs::write(env.home.join("keepalive/sess-1"), "1-1").unwrap();
    let out = ok(&inside(&["warm", "3"]));
    assert!(out.contains("(2 h 59 min left): 3 h after its last turn (chosen for this session)"), "{out}");
    assert!(!env.home.join("kanjo.db").exists(), "the command opens no database");
}
