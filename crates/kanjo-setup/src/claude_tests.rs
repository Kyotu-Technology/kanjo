use super::*;
use std::fs;

const EXE: &str = "/opt/kanjo/bin/kanjo";

struct Env {
    _dir: tempfile::TempDir,
    paths: Paths,
}

fn env(settings: Option<&str>) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::at(dir.path().join("home"), dir.path().join("claude"));
    if let Some(text) = settings {
        fs::create_dir_all(&paths.claude_dir).unwrap();
        fs::write(paths.claude_settings(), text).unwrap();
    }
    Env { _dir: dir, paths }
}

fn all() -> HookInstallRequest {
    HookInstallRequest { statusline: true, session_hooks: true, service: false }
}

fn install(e: &Env, cfg: &mut Config, exe: &str) -> InstallReport {
    install_with(&e.paths, cfg, &all(), Path::new(exe), None, Shell::Posix, 1_795_645_800_000).unwrap()
}

fn uninstall(e: &Env, cfg: &mut Config, exe: &str) -> InstallReport {
    uninstall_with(&e.paths, cfg, Path::new(exe), 1_795_645_860_000).unwrap()
}

fn text(e: &Env) -> String {
    fs::read_to_string(e.paths.claude_settings()).unwrap()
}

fn json_of(e: &Env) -> Value {
    serde_json::from_str(&text(e)).unwrap()
}

fn backups(e: &Env) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(&e.paths.claude_dir)
        .unwrap()
        .map(|d| d.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains(BACKUP_MARKER))
        .collect();
    v.sort();
    v
}

fn kanjo_hook_count(v: &Value, event: &str) -> usize {
    v["hooks"][event]
        .as_array()
        .map(|groups| groups.iter().flat_map(|g| g["hooks"].as_array().unwrap().iter()).filter(|h| is_kanjo_hook(h, None)).count())
        .unwrap_or(0)
}

const FOREIGN_STATUSLINE: &str = r#"{
  "model": "opus",
  "statusLine": {
    "type": "command",
    "command": "npx -y ccstatusline@latest",
    "padding": 0
  },
  "theme": "dark"
}
"#;

const FOREIGN_HOOKS: &str = r#"{
  "permissions": {
    "allow": [
      "Bash(git status)"
    ]
  },
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "Bash",
        "hooks": [
          {
            "type": "command",
            "command": "/usr/local/bin/guard"
          }
        ]
      }
    ],
    "Stop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "notify-send done"
          }
        ]
      }
    ]
  },
  "cleanupPeriodDays": 90
}
"#;

#[test]
fn creates_missing_settings() {
    let e = env(None);
    let mut cfg = Config::default();
    let r = install(&e, &mut cfg, EXE);
    assert!(r.changed && r.created && r.backup.is_none() && r.statusline_installed && r.session_hooks_installed);
    assert_eq!(r.chain_command, None);
    let v = json_of(&e);
    assert_eq!(v["statusLine"], json!({"type": "command", "command": "'/opt/kanjo/bin/kanjo' statusline", "refreshInterval": 30}));
    for ev in HOOK_EVENTS {
        assert_eq!(v["hooks"][ev], json!([{"hooks": [{"type": "command", "command": "'/opt/kanjo/bin/kanjo' hook"}]}]));
    }
    assert!(text(&e).ends_with("}\n"));
    assert!(backups(&e).is_empty());

    let again = install(&e, &mut cfg, EXE);
    assert!(!again.changed && again.backup.is_none());

    let u = uninstall(&e, &mut cfg, EXE);
    assert!(u.changed && !u.statusline_installed);
    assert_eq!(text(&e), "{}\n");
}

#[test]
fn empty_file_counts_as_empty_object() {
    let e = env(Some(""));
    let mut cfg = Config::default();
    let r = install(&e, &mut cfg, EXE);
    assert!(r.changed && !r.created);
    assert_eq!(kanjo_hook_count(&json_of(&e), "Stop"), 1);
}

#[test]
fn chains_foreign_statusline_and_restores_it() {
    let e = env(Some(FOREIGN_STATUSLINE));
    let mut cfg = Config::default();
    let r = install(&e, &mut cfg, EXE);
    assert_eq!(r.chain_command.as_deref(), Some("npx -y ccstatusline@latest"));
    assert_eq!(cfg.statusline.chain_command.as_deref(), Some("npx -y ccstatusline@latest"));
    assert_eq!(Config::load(&e.paths).unwrap().statusline.chain_command.as_deref(), Some("npx -y ccstatusline@latest"));

    let after = text(&e);
    let keys: Vec<String> = json_of(&e).as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys, ["model", "statusLine", "theme", "hooks"]);
    assert!(after.starts_with("{\n  \"model\": \"opus\",\n  \"statusLine\": {\n    \"type\": \"command\",\n    \"command\": \"'/opt/kanjo/bin/kanjo' statusline\",\n    \"padding\": 0\n  },"), "{after}");
    assert!(json_of(&e)["statusLine"].get("refreshInterval").is_none());

    let b = backups(&e);
    assert_eq!(b, vec!["settings.json.kanjo-backup-20261125T223000Z".to_string()]);
    assert_eq!(fs::read_to_string(e.paths.claude_dir.join(&b[0])).unwrap(), FOREIGN_STATUSLINE);

    let st = status(&e.paths, &cfg).unwrap();
    assert!(st.statusline_installed() && st.session_hooks_installed());
    assert_eq!(st.chain_command.as_deref(), Some("npx -y ccstatusline@latest"));

    let u = uninstall(&e, &mut cfg, EXE);
    assert!(u.changed);
    assert_eq!(text(&e), FOREIGN_STATUSLINE);
    assert_eq!(cfg.statusline.chain_command, None);
    assert_eq!(Config::load(&e.paths).unwrap().statusline.chain_command, None);
    assert_eq!(backups(&e).len(), 2);
}

#[test]
fn leaves_other_tools_hooks_alone() {
    let e = env(Some(FOREIGN_HOOKS));
    let mut cfg = Config::default();
    install(&e, &mut cfg, EXE);
    let v = json_of(&e);
    assert_eq!(v["hooks"]["PreToolUse"], serde_json::from_str::<Value>(FOREIGN_HOOKS).unwrap()["hooks"]["PreToolUse"]);
    let stop = v["hooks"]["Stop"].as_array().unwrap();
    assert_eq!(stop.len(), 2);
    assert_eq!(stop[0]["hooks"][0]["command"], "notify-send done");
    assert_eq!(kanjo_hook_count(&v, "Stop"), 1);
    assert_eq!(status(&e.paths, &cfg).unwrap().cleanup_period_days, Some(90));

    uninstall(&e, &mut cfg, EXE);
    assert_eq!(text(&e), FOREIGN_HOOKS);
}

#[test]
fn reinstall_is_a_no_op() {
    let e = env(Some(FOREIGN_HOOKS));
    let mut cfg = Config::default();
    install(&e, &mut cfg, EXE);
    let first = text(&e);
    let r = install(&e, &mut cfg, EXE);
    assert!(!r.changed && r.backup.is_none());
    assert_eq!(text(&e), first);
    assert_eq!(backups(&e).len(), 1);
    assert!(uninstall(&e, &mut cfg, EXE).changed);
    assert!(!uninstall(&e, &mut cfg, EXE).changed);
    assert_eq!(text(&e), FOREIGN_HOOKS);
}

#[test]
fn follows_a_moved_executable() {
    let e = env(Some(FOREIGN_STATUSLINE));
    let mut cfg = Config::default();
    install(&e, &mut cfg, "/old/place/kanjo");
    let r = install(&e, &mut cfg, "/new home/bin/kanjo");
    assert!(r.changed);
    assert_eq!(r.chain_command.as_deref(), Some("npx -y ccstatusline@latest"));
    let v = json_of(&e);
    assert_eq!(v["statusLine"]["command"], "'/new home/bin/kanjo' statusline");
    for ev in HOOK_EVENTS {
        assert_eq!(kanjo_hook_count(&v, ev), 1, "{ev}");
        assert_eq!(v["hooks"][ev][0]["hooks"][0]["command"], "'/new home/bin/kanjo' hook");
    }

    uninstall(&e, &mut cfg, "/somewhere/else/kanjo");
    assert_eq!(text(&e), FOREIGN_STATUSLINE);
}

#[test]
fn never_chains_to_itself() {
    let e = env(None);
    let mut cfg = Config::default();
    cfg.statusline.chain_command = Some("'/old/kanjo' statusline".into());
    let r = install(&e, &mut cfg, EXE);
    assert_eq!(r.chain_command, None);
    assert_eq!(cfg.statusline.chain_command, None);
}

#[test]
fn invalid_json_changes_nothing() {
    let bad = "{\n  \"model\": \"opus\",\n";
    let e = env(Some(bad));
    let mut cfg = Config::default();
    let err = install_with(&e.paths, &mut cfg, &all(), Path::new(EXE), None, Shell::Posix, 0).unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "{err}");
    assert!(uninstall_with(&e.paths, &mut cfg, Path::new(EXE), 0).is_err());
    assert_eq!(text(&e), bad);
    assert!(backups(&e).is_empty());
    assert!(!e.paths.config_file().exists());
    let st = status(&e.paths, &cfg).unwrap();
    assert!(st.settings_exists && st.settings_error.is_some() && !st.statusline_installed());

    let e = env(Some("[1, 2]"));
    assert!(install_with(&e.paths, &mut cfg, &all(), Path::new(EXE), None, Shell::Posix, 0).is_err());
    let e = env(Some(r#"{"hooks": []}"#));
    assert!(install_with(&e.paths, &mut cfg, &all(), Path::new(EXE), None, Shell::Posix, 0).is_err());
    assert_eq!(text(&e), r#"{"hooks": []}"#);
}

#[test]
fn keeps_indentation_and_partial_requests() {
    let e = env(Some("{\n    \"theme\": \"dark\"\n}"));
    let mut cfg = Config::default();
    let req = HookInstallRequest { statusline: false, session_hooks: true, service: true };
    let r = install_with(&e.paths, &mut cfg, &req, Path::new(EXE), None, Shell::Posix, 0).unwrap();
    assert!(!r.statusline_installed && r.session_hooks_installed);
    let t = text(&e);
    assert!(t.starts_with("{\n    \"theme\": \"dark\",\n    \"hooks\": {\n        \"SessionStart\""), "{t}");
    assert!(!t.ends_with('\n'));
    uninstall(&e, &mut cfg, EXE);
    assert_eq!(text(&e), "{\n    \"theme\": \"dark\"\n}");
}

#[test]
fn powershell_hooks_name_their_shell() {
    let e = env(None);
    let mut cfg = Config::default();
    let exe = Path::new(r"C:\Program Files\Kanjo\kanjo.exe");
    install_with(&e.paths, &mut cfg, &all(), exe, None, Shell::PowerShell, 0).unwrap();
    let v = json_of(&e);
    assert_eq!(v["statusLine"]["command"], "& 'C:/Program Files/Kanjo/kanjo.exe' statusline");
    assert_eq!(
        v["hooks"]["SessionEnd"][0]["hooks"][0],
        json!({"type": "command", "command": "& 'C:/Program Files/Kanjo/kanjo.exe' hook", "shell": "powershell"})
    );
    assert!(!install_with(&e.paths, &mut cfg, &all(), exe, None, Shell::PowerShell, 0).unwrap().changed);
    let r = install_with(&e.paths, &mut cfg, &all(), exe, None, Shell::GitBash, 0).unwrap();
    assert!(r.changed);
    assert_eq!(json_of(&e)["hooks"]["SessionEnd"][0]["hooks"][0]["command"], "'C:/Program Files/Kanjo/kanjo.exe' hook");
    assert_eq!(kanjo_hook_count(&json_of(&e), "SessionEnd"), 1);
}

#[cfg(unix)]
#[test]
fn writes_through_a_symlink() {
    let e = env(None);
    fs::create_dir_all(&e.paths.claude_dir).unwrap();
    let real = e.paths.claude_dir.join("dotfiles-settings.json");
    fs::write(&real, "{}").unwrap();
    std::os::unix::fs::symlink(&real, e.paths.claude_settings()).unwrap();
    let mut cfg = Config::default();
    install(&e, &mut cfg, EXE);
    assert!(fs::symlink_metadata(e.paths.claude_settings()).unwrap().file_type().is_symlink());
    assert!(fs::read_to_string(&real).unwrap().contains("statusline"));
}

#[test]
fn status_of_a_fresh_machine() {
    let e = env(None);
    let st = status(&e.paths, &Config::default()).unwrap();
    assert!(!st.settings_exists && st.settings_error.is_none());
    assert_eq!(st.statusline, StatuslineSlot::Missing);
    assert_eq!(st.hooks, [false; 3]);
    let hs = crate::hook_status(&e.paths, &Config::default());
    assert!(!hs.statusline_installed && !hs.session_hooks_installed && hs.last_statusline_at.is_none());

    let e = env(Some(FOREIGN_STATUSLINE));
    let st = status(&e.paths, &Config::default()).unwrap();
    assert_eq!(st.statusline, StatuslineSlot::Foreign { command: Some("npx -y ccstatusline@latest".into()) });
    assert_eq!(st.chain_command, None);
}

#[test]
fn a_custom_data_directory_is_named_in_every_command_and_still_recognised() {
    let e = env(Some(FOREIGN_HOOKS));
    let mut cfg = Config::default();
    let home = e.paths.home.clone();
    let r = install_with(&e.paths, &mut cfg, &all(), Path::new(EXE), Some(&home), Shell::Posix, 0).unwrap();
    assert!(r.statusline_installed && r.session_hooks_installed);
    let v = json_of(&e);
    let expect = |arg: &str| format!("'{EXE}' --home '{}' {arg}", home.display());
    assert_eq!(v["statusLine"]["command"], expect("statusline"));
    for ev in HOOK_EVENTS {
        assert_eq!(kanjo_hook_count(&v, ev), 1, "{ev}");
    }
    let hook_command = expect("hook");
    let start_hooks = v["hooks"]["SessionStart"].as_array().cloned().unwrap_or_default();
    assert!(start_hooks.iter().any(|g| g["hooks"].as_array().is_some_and(|hs| hs.iter().any(|h| h["command"] == hook_command.as_str()))));
    let again = install_with(&e.paths, &mut cfg, &all(), Path::new(EXE), Some(&home), Shell::Posix, 0).unwrap();
    assert!(!again.changed, "reinstalling with the same directory is a no-op");
    let moved = install_with(&e.paths, &mut cfg, &all(), Path::new(EXE), None, Shell::Posix, 0).unwrap();
    assert!(moved.changed && cfg.statusline.chain_command.is_none(), "Kanjo never chains to itself");
    for ev in HOOK_EVENTS {
        assert_eq!(kanjo_hook_count(&json_of(&e), ev), 1, "{ev}");
    }
    install_with(&e.paths, &mut cfg, &all(), Path::new(EXE), Some(&home), Shell::Posix, 0).unwrap();
    uninstall(&e, &mut cfg, EXE);
    let after = text(&e);
    assert!(!after.contains("statusline") && !after.contains(" hook"), "{after}");
    assert!(after.contains("/usr/local/bin/guard") && after.contains("notify-send done"));
}

#[test]
fn a_relative_data_directory_is_named_absolutely() {
    let paths = Paths::at("relative/kanjo-data", "/nowhere/claude");
    let home = home_arg(&paths).unwrap();
    assert!(home.is_absolute() && home.ends_with("relative/kanjo-data"), "{}", home.display());
}

const KEEPALIVE_OFF: KeepaliveRequest =
    KeepaliveRequest { session: false, agents: false, cache_guard: false, keep_warm: false, keep_warm_hours: None };

fn set_keepalive_as(e: &Env, req: KeepaliveRequest, exe: &str, version: Option<&str>) -> Result<KeepaliveReport> {
    let mut cfg = Config::load(&e.paths).unwrap();
    set_keepalive_with(&e.paths, &mut cfg, &req, Path::new(exe), version, None, Shell::Posix, 1_795_645_900_000)
}

fn keepalive(e: &Env, session: bool, agents: bool, version: Option<&str>) -> Result<KeepaliveReport> {
    set_keepalive_as(e, KeepaliveRequest { session, agents, ..KEEPALIVE_OFF }, EXE, version)
}

fn keep_warm(e: &Env, session: bool, keep_warm: bool, hours: Option<u8>) -> Result<KeepaliveReport> {
    set_keepalive_as(e, KeepaliveRequest { session, keep_warm, keep_warm_hours: hours, ..KEEPALIVE_OFF }, EXE, Some("2.1.348"))
}

fn keepalive_config(e: &Env) -> KeepaliveConfig {
    Config::load(&e.paths).unwrap().keepalive
}

fn keepalive_count(v: &Value, event: &str, arg: &str) -> usize {
    v["hooks"][event]
        .as_array()
        .map(|groups| groups.iter().flat_map(|g| g["hooks"].as_array().unwrap().iter()).filter(|h| is_kanjo_handler(h, arg, None)).count())
        .unwrap_or(0)
}

#[test]
fn keepalive_parts_install_and_remove_on_their_own() {
    let e = env(Some(FOREIGN_HOOKS));
    let mut cfg = Config::default();
    install(&e, &mut cfg, EXE);
    let with_session_hooks = text(&e);

    let r = keepalive(&e, true, false, Some("2.1.348")).unwrap();
    assert!(r.changed && r.keepalive && !r.keepalive_agents);
    let v = json_of(&e);
    assert_eq!(kanjo_hook_count(&v, "Stop"), 1, "the session hook stays");
    assert!(v["hooks"]["Stop"].as_array().unwrap().contains(&json!({"hooks": [{
        "type": "command", "command": "'/opt/kanjo/bin/kanjo' keepalive", "asyncRewake": true, "timeout": 46_800
    }]})));
    for ev in ["UserPromptSubmit", "StopFailure", "Interrupt"] {
        let plain = json!([{"hooks": [{"type": "command", "command": "'/opt/kanjo/bin/kanjo' keepalive"}]}]);
        assert_eq!(v["hooks"][ev], plain, "{ev} needs no wake");
    }
    assert!(v["hooks"].get("SubagentStart").is_none() && v.get("env").is_none());
    let st = status(&e.paths, &cfg).unwrap();
    assert!(st.keepalive && !st.keepalive_agents && st.session_hooks_installed());

    let r = keepalive(&e, true, true, None).unwrap();
    assert!(r.changed && r.keepalive && r.keepalive_agents, "an installed session part needs no version check");
    let v = json_of(&e);
    assert_eq!(
        v["hooks"]["SubagentStart"],
        json!([{"matcher": "workflow-subagent", "hooks": [{"type": "command", "command": "'/opt/kanjo/bin/kanjo' keepalive-agent"}]}])
    );
    assert_eq!(v["env"], json!({"BASH_MAX_TIMEOUT_MS": "240000", "BASH_DEFAULT_TIMEOUT_MS": "240000"}));
    let keys: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys, ["permissions", "hooks", "cleanupPeriodDays", "statusLine", "env"]);

    let before = text(&e);
    let again = keepalive(&e, true, true, None).unwrap();
    assert!(!again.changed && again.backup.is_none());
    assert_eq!(text(&e), before);

    let r = keepalive(&e, false, true, None).unwrap();
    assert!(r.changed && !r.keepalive && r.keepalive_agents);
    let v = json_of(&e);
    assert_eq!(keepalive_count(&v, "Stop", KEEPALIVE_ARG), 0);
    assert_eq!(kanjo_hook_count(&v, "Stop"), 1);
    assert_eq!(keepalive_count(&v, "SubagentStart", KEEPALIVE_AGENT_ARG), 1);

    let r = keepalive(&e, false, false, None).unwrap();
    assert!(r.changed && !r.keepalive && !r.keepalive_agents);
    assert_eq!(text(&e), with_session_hooks);
}

#[test]
fn keepalive_session_part_needs_a_known_recent_claude_code() {
    let e = env(Some(FOREIGN_HOOKS));
    for version in [None, Some("2.1.332"), Some("2.1.99"), Some("beta")] {
        let err = keepalive(&e, true, true, version).unwrap_err();
        assert!(matches!(err, Error::Invalid(ref m) if m.contains(MIN_CC_KEEPALIVE)), "{version:?}: {err}");
        assert_eq!(text(&e), FOREIGN_HOOKS, "nothing is written when refused");
    }
    assert!(keepalive(&e, true, false, Some("2.1.335")).unwrap().keepalive);
    assert!(keepalive(&e, true, false, Some("3.0.0 (Claude Code)")).unwrap().keepalive);
    assert!(keepalive_supported(Some("2.1.348")) && !keepalive_supported(Some("2.1.332")) && !keepalive_supported(None));
}

#[test]
fn keepalive_keeps_env_values_the_user_set() {
    let e = env(Some("{\n  \"env\": {\n    \"BASH_MAX_TIMEOUT_MS\": \"600000\",\n    \"FOO\": \"1\"\n  }\n}\n"));
    keepalive(&e, false, true, None).unwrap();
    assert_eq!(json_of(&e)["env"], json!({"BASH_MAX_TIMEOUT_MS": "600000", "FOO": "1", "BASH_DEFAULT_TIMEOUT_MS": "240000"}));
    keepalive(&e, false, false, None).unwrap();
    assert_eq!(json_of(&e)["env"], json!({"BASH_MAX_TIMEOUT_MS": "600000", "FOO": "1"}));
    assert!(json_of(&e).get("hooks").is_none());

    let e = env(Some("{\n  \"env\": {}\n}\n"));
    keepalive(&e, false, false, None).unwrap();
    assert_eq!(json_of(&e)["env"], json!({}), "an env object that was empty already stays");

    let own = "{\n  \"env\": {\n    \"BASH_MAX_TIMEOUT_MS\": \"240000\"\n  }\n}\n";
    let e = env(Some(own));
    keepalive(&e, true, false, Some("2.1.348")).unwrap();
    keepalive(&e, false, false, None).unwrap();
    let mut cfg = Config::default();
    uninstall(&e, &mut cfg, EXE);
    assert_eq!(text(&e), own, "without the agents hook the env keys are the user's");
}

#[test]
fn keepalive_leaves_foreign_hooks_and_missing_files_alone() {
    let e = env(None);
    let r = keepalive(&e, false, false, None).unwrap();
    assert!(!r.changed && !r.created);
    assert!(!e.paths.claude_settings().exists());

    let e = env(Some(FOREIGN_HOOKS));
    keepalive(&e, true, true, Some("2.1.348")).unwrap();
    let v = json_of(&e);
    assert_eq!(v["hooks"]["PreToolUse"], json!([{"matcher": "Bash", "hooks": [{"type": "command", "command": "/usr/local/bin/guard"}]}]));
    assert_eq!(v["hooks"]["Stop"][0], json!({"hooks": [{"type": "command", "command": "notify-send done"}]}));
    set_keepalive_as(&e, KeepaliveRequest { session: true, agents: true, ..KEEPALIVE_OFF }, "/usr/local/bin/kanjo", None).unwrap();
    let v = json_of(&e);
    for ev in KEEPALIVE_EVENTS {
        assert_eq!(keepalive_count(&v, ev, KEEPALIVE_ARG), 1, "a moved binary replaces its entry");
    }
    assert_eq!(keepalive_count(&v, "SubagentStart", KEEPALIVE_AGENT_ARG), 1);
    assert!(text(&e).contains("'/usr/local/bin/kanjo' keepalive\""));
}

#[test]
fn session_hook_install_does_not_enable_keepalive_and_uninstall_removes_it() {
    let e = env(Some(FOREIGN_HOOKS));
    let mut cfg = Config::default();
    install(&e, &mut cfg, EXE);
    let st = status(&e.paths, &cfg).unwrap();
    assert!(!st.keepalive && !st.keepalive_agents);
    let v = json_of(&e);
    assert!(v["hooks"].get("SubagentStart").is_none() && v.get("env").is_none());

    keepalive(&e, true, true, Some("2.1.348")).unwrap();
    install(&e, &mut cfg, EXE);
    let st = status(&e.paths, &cfg).unwrap();
    assert!(st.keepalive && st.keepalive_agents, "reinstalling the session hooks keeps keepalive");

    uninstall(&e, &mut cfg, EXE);
    assert_eq!(text(&e), FOREIGN_HOOKS);

    let e = env(None);
    keepalive(&e, true, true, Some("2.1.348")).unwrap();
    uninstall(&e, &mut cfg, EXE);
    assert_eq!(text(&e), "{}\n");
}

fn cache_guard(e: &Env, on: bool) -> KeepaliveReport {
    set_keepalive_as(e, KeepaliveRequest { cache_guard: on, ..KEEPALIVE_OFF }, EXE, None).unwrap()
}

#[test]
fn keep_warm_alone_installs_the_waiting_hook_and_saves_its_hours() {
    let e = env(Some(FOREIGN_HOOKS));
    let r = keep_warm(&e, false, true, Some(6)).unwrap();
    assert!(r.changed && r.keep_warm && !r.keepalive && !r.keepalive_agents);
    let v = json_of(&e);
    for ev in KEEPALIVE_EVENTS {
        assert_eq!(keepalive_count(&v, ev, KEEPALIVE_ARG), 1, "{ev}");
    }
    assert_eq!(keepalive_config(&e), KeepaliveConfig { session: false, keep_warm: true, keep_warm_hours: 6 });
    let cfg = Config::load(&e.paths).unwrap();
    let st = status(&e.paths, &cfg).unwrap();
    assert!(st.keep_warm && !st.keepalive);
    let hs = crate::hook_status(&e.paths, &cfg);
    assert_eq!((hs.keep_warm_installed, hs.keep_warm_hours, hs.keepalive_installed), (true, 6, false));

    assert!(!keep_warm(&e, false, true, None).unwrap().changed);
    assert_eq!(keepalive_config(&e).keep_warm_hours, 6, "no hours in the request keep the ones set");
    keep_warm(&e, false, true, Some(0)).unwrap();
    assert_eq!(keepalive_config(&e).keep_warm_hours, 0);
}

#[test]
fn the_session_part_and_keep_warm_share_one_hook() {
    let e = env(Some(FOREIGN_HOOKS));
    keep_warm(&e, true, true, None).unwrap();
    let both = text(&e);
    assert_eq!(keepalive_count(&json_of(&e), "Stop", KEEPALIVE_ARG), 1);
    for (session, warm) in [(true, false), (false, true)] {
        let r = keep_warm(&e, session, warm, None).unwrap();
        assert_eq!((r.changed, r.keepalive, r.keep_warm), (false, session, warm));
        assert_eq!(text(&e), both, "the other part still needs the hook");
        let st = status(&e.paths, &Config::load(&e.paths).unwrap()).unwrap();
        assert_eq!((st.keepalive, st.keep_warm), (session, warm));
    }
    keep_warm(&e, false, false, None).unwrap();
    assert_eq!(text(&e), FOREIGN_HOOKS);
}

#[test]
fn switching_the_waiting_hook_off_leaves_the_other_prompt_hooks() {
    let own = json!({"hooks": [{"type": "command", "command": "/usr/local/bin/lint-prompt"}]});
    let e = env(Some(&json!({"hooks": {"UserPromptSubmit": [own]}}).to_string()));
    cache_guard(&e, true);
    let guarded = json_of(&e);
    let on = KeepaliveRequest { session: true, keep_warm: true, cache_guard: true, ..KEEPALIVE_OFF };
    set_keepalive_as(&e, on, EXE, Some("2.1.348")).unwrap();
    assert_eq!(json_of(&e)["hooks"]["UserPromptSubmit"].as_array().unwrap().len(), 3);
    cache_guard(&e, true);
    assert_eq!(json_of(&e), guarded);
}

#[test]
fn refused_keep_warm_changes_nothing() {
    let e = env(Some(FOREIGN_HOOKS));
    for hours in [1, 13, 255] {
        assert!(matches!(keep_warm(&e, false, true, Some(hours)), Err(Error::Invalid(_))), "{hours}");
    }
    for version in [None, Some("2.1.332")] {
        let err = set_keepalive_as(&e, KeepaliveRequest { keep_warm: true, ..KEEPALIVE_OFF }, EXE, version).unwrap_err();
        assert!(matches!(err, Error::Invalid(ref m) if m.contains(MIN_CC_KEEPALIVE)), "{version:?}: {err}");
    }
    assert_eq!(text(&e), FOREIGN_HOOKS);
    assert!(!e.paths.config_file().exists());
}

#[cfg(unix)]
#[test]
fn settings_that_cannot_be_written_leave_the_switches_as_they_were() {
    use std::os::unix::fs::PermissionsExt;
    let e = env(Some(FOREIGN_HOOKS));
    let mode = |m| fs::set_permissions(&e.paths.claude_dir, fs::Permissions::from_mode(m)).unwrap();
    mode(0o500);
    let refused = keep_warm(&e, true, true, Some(6));
    mode(0o700);
    assert!(refused.is_err());
    assert_eq!(text(&e), FOREIGN_HOOKS);
    assert!(!e.paths.config_file().exists());
}

#[test]
fn a_keepalive_installed_before_the_config_section_still_counts() {
    let old = json!({"hooks": {"Stop": [{"hooks": [{
        "type": "command", "command": "'/opt/kanjo/bin/kanjo' keepalive", "asyncRewake": true, "timeout": 3400
    }]}]}});
    let e = env(Some(&old.to_string()));
    fs::create_dir_all(&e.paths.home).unwrap();
    fs::write(e.paths.config_file(), "[server]\nport = 4747\n").unwrap();
    let st = status(&e.paths, &Config::load(&e.paths).unwrap()).unwrap();
    assert!(st.keepalive && !st.keep_warm);
    assert!(keepalive(&e, true, false, Some("2.1.334")).is_err(), "the events it lacks need a newer Claude Code");
    assert!(keepalive(&e, true, false, Some("2.1.335")).unwrap().changed);
    assert_eq!(keepalive_count(&json_of(&e), "Interrupt", KEEPALIVE_ARG), 1);
}

#[test]
fn uninstall_removes_the_waiting_hook_and_switches_keep_warm_off() {
    let e = env(Some(FOREIGN_HOOKS));
    keep_warm(&e, true, true, Some(6)).unwrap();
    fs::create_dir_all(e.paths.keepalive_dir()).unwrap();
    let marker = e.paths.keepalive_dir().join("sess-1");
    fs::write(&marker, "1-1").unwrap();
    let mut cfg = Config::load(&e.paths).unwrap();
    uninstall(&e, &mut cfg, EXE);
    assert!(!marker.exists(), "a waiting session is not woken after the uninstall");
    assert_eq!(text(&e), FOREIGN_HOOKS);
    assert!(!keepalive_config(&e).keep_warm);
}

#[test]
fn cache_guard_installs_and_removes_on_its_own() {
    let foreign = "{\n  \"hooks\": {\n    \"UserPromptSubmit\": [\n      {\n        \"hooks\": [\n          {\n            \"type\": \"command\",\n            \"command\": \"/usr/local/bin/lint-prompt\"\n          }\n        ]\n      }\n    ]\n  }\n}\n";
    let e = env(Some(foreign));
    let mut cfg = Config::default();
    install(&e, &mut cfg, EXE);
    let installed = text(&e);
    assert!(!status(&e.paths, &cfg).unwrap().cache_guard);

    let r = cache_guard(&e, true);
    assert!(r.changed && r.cache_guard && !r.keepalive && !r.keepalive_agents);
    let v = json_of(&e);
    assert_eq!(
        v["hooks"]["UserPromptSubmit"],
        json!([
            {"hooks": [{"type": "command", "command": "/usr/local/bin/lint-prompt"}]},
            {"hooks": [{"type": "command", "command": "'/opt/kanjo/bin/kanjo' cache-guard"}]}
        ])
    );
    assert!(status(&e.paths, &cfg).unwrap().cache_guard);
    let before = text(&e);
    assert!(!cache_guard(&e, true).changed);
    assert_eq!(text(&e), before);

    let r = cache_guard(&e, false);
    assert!(r.changed && !r.cache_guard);
    assert_eq!(text(&e), installed);

    cache_guard(&e, true);
    uninstall(&e, &mut cfg, EXE);
    assert_eq!(text(&e), foreign, "uninstall removes the guard and keeps the foreign hook");

    let e = env(None);
    assert!(!cache_guard(&e, false).changed);
    assert!(!e.paths.claude_settings().exists());
}
