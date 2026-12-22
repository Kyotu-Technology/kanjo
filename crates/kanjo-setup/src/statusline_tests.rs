use super::*;
use kanjo_core::statusline::{CacheRecord, StatuslineInput};

const NOW: i64 = 1_738_417_560_000;

fn full() -> StatuslineRecord {
    let payload = br#"{
      "session_id": "s-1", "model": {"id": "claude-opus-5-5", "display_name": "Opus"},
      "cost": {"total_cost_usd": 1.254},
      "prompt_cache": {"warm": true, "hit_ratio": 0.912},
      "rate_limits": {"five_hour": {"used_percentage": 23.4, "resets_at": 1738425600},
                      "seven_day": {"used_percentage": 92.0, "resets_at": 1738857600}}
    }"#;
    StatuslineInput::parse(payload).unwrap().to_record(NOW).unwrap()
}

fn plain(columns: Option<u16>) -> RenderOptions {
    RenderOptions { now: NOW, color: false, columns }
}

#[test]
fn renders_a_full_record() {
    assert_eq!(render(&full(), &plain(None)), "Opus | $1.25 | 5h 23% 2h14m | 7d 92% 5d2h | cache warm 91%");
    let colored = render(&full(), &RenderOptions { color: true, ..plain(None) });
    assert_eq!(
        colored,
        "\x1b[2mOpus\x1b[0m | $1.25 | \x1b[32m5h 23% 2h14m\x1b[0m | \x1b[31m7d 92% 5d2h\x1b[0m | \x1b[32mcache warm 91%\x1b[0m"
    );
}

#[test]
fn renders_minimal_and_partial_records() {
    let minimal = StatuslineRecord { session_id: "s".into(), ts: NOW, ..Default::default() };
    assert_eq!(render(&minimal, &plain(None)), "kanjo");
    let partial = StatuslineRecord {
        model_id: Some("claude-sonnet-4-6".into()),
        cost_usd: Some(123.4),
        cache: Some(CacheRecord { warm: Some(false), ..Default::default() }),
        ..minimal.clone()
    };
    assert_eq!(render(&partial, &plain(None)), "sonnet-4-6 | $123 | cache cold");
    let mut past = full();
    if let Some(w) = past.five_hour.as_mut() {
        w.resets_at = NOW - 1;
        w.used_pct = 75.0;
    }
    past.seven_day = None;
    past.cache = Some(CacheRecord::default());
    assert_eq!(render(&past, &plain(None)), "Opus | $1.25 | 5h 75%");
    assert!(render(&past, &RenderOptions { color: true, ..plain(None) }).contains("\x1b[33m5h 75%"));
}

#[test]
fn fits_narrow_terminals() {
    let rec = full();
    let wide = render(&rec, &plain(Some(200)));
    assert_eq!(wide, render(&rec, &plain(None)));
    for (cols, expected) in [
        (68u16, "Opus | $1.25 | 5h 23% 2h14m | 7d 92% 5d2h | cache warm 91%"),
        (60, "Opus | $1.25 | 5h 23% | 7d 92% | cache warm"),
        (40, "Opus | $1.25 | 5h 23% | 7d 92%"),
        (30, "$1.25 | 5h 23% | 7d 92%"),
        (20, "$1.25 | 5h 23%"),
        (12, "5h 23%"),
        (3, "5h 23%"),
    ] {
        let line = render(&rec, &plain(Some(cols)));
        assert_eq!(line, expected, "columns {cols}");
        assert!(cols < 10 || line.chars().count() <= cols as usize - 4);
    }
    let colored = render(&rec, &RenderOptions { color: true, ..plain(Some(30)) });
    assert_eq!(colored, "$1.25 | \x1b[32m5h 23%\x1b[0m | \x1b[31m7d 92%\x1b[0m");
}

fn expiring(left_ms: i64, tokens: Option<i64>) -> StatuslineRecord {
    let mut rec = full();
    if let Some(c) = rec.cache.as_mut() {
        c.expires_at = Some(NOW + left_ms);
        c.recache_tokens_if_cold = tokens;
    }
    rec
}

#[test]
fn cache_countdown_while_warm() {
    let rec = expiring(11 * 60_000 + 30_000, Some(123_456));
    assert_eq!(render_cache(&rec, &plain(None)).as_deref(), Some("cache 12m 123K"));
    assert_eq!(render_cache(&rec, &RenderOptions { color: true, ..plain(None) }).as_deref(), Some("\x1b[32mcache 12m 123K\x1b[0m"));
    assert_eq!(render(&rec, &plain(None)), "Opus | $1.25 | 5h 23% 2h14m | 7d 92% 5d2h", "the countdown line replaces the cache segment");
    assert_eq!(render_cache(&expiring(65 * 60_000, Some(80_400)), &plain(None)).as_deref(), Some("cache 1h05m 80K"));
    assert_eq!(render_cache(&expiring(10 * 60_000, None), &plain(None)).as_deref(), Some("cache 10m"));
    assert_eq!(render_cache(&expiring(60_000, Some(800)), &plain(None)).as_deref(), Some("cache 1m 800"));
}

#[test]
fn cache_countdown_near_expiry() {
    let rec = expiring(4 * 60_000 + 1, Some(80_400));
    assert_eq!(render_cache(&rec, &plain(None)).as_deref(), Some("cache 5m 80K"));
    assert_eq!(render_cache(&rec, &RenderOptions { color: true, ..plain(None) }).as_deref(), Some("\x1b[33mcache 5m 80K\x1b[0m"));
    assert_eq!(render_cache(&expiring(1, None), &plain(None)).as_deref(), Some("cache 1m"));
}

#[test]
fn cache_countdown_once_expired() {
    let rec = expiring(0, Some(80_400));
    assert_eq!(render_cache(&rec, &plain(None)).as_deref(), Some("cache expired 80K"));
    assert_eq!(render_cache(&rec, &RenderOptions { color: true, ..plain(None) }).as_deref(), Some("\x1b[31mcache expired 80K\x1b[0m"));
    assert_eq!(render_cache(&expiring(-3_600_000, None), &plain(None)).as_deref(), Some("cache expired"));
    let mut cold = expiring(30 * 60_000, Some(80_400));
    if let Some(c) = cold.cache.as_mut() {
        c.warm = Some(false);
    }
    assert_eq!(render_cache(&cold, &plain(None)).as_deref(), Some("cache expired 80K"));
    assert_eq!(render_cache(&expiring(i64::MAX - NOW, None), &plain(None)).map(|l| l.starts_with("cache ")), Some(true));
}

#[test]
fn no_cache_countdown_without_an_expiry() {
    let rec = full();
    assert_eq!(render_cache(&rec, &plain(None)), None);
    assert!(render(&rec, &plain(None)).ends_with("cache warm 91%"));
    let none = StatuslineRecord { cache: None, ..full() };
    assert_eq!(render_cache(&none, &plain(None)), None);
}

#[test]
fn keep_warm_segment_per_state() {
    let warm = |state, chosen_hours, until| SessionKeepWarm { state, default_hours: 4, chosen_hours, until, cache_expires_at: None };
    let text = |w: &SessionKeepWarm| render_warm(w, None, &plain(None));
    let colored = |w: &SessionKeepWarm| render_warm(w, None, &RenderOptions { color: true, ..plain(None) });
    let holding = warm(KeepWarmState::Holding, None, Some(NOW + 192 * 60_000));
    assert_eq!(text(&holding).as_deref(), Some("warm 3h12m left"));
    assert_eq!(colored(&holding).as_deref(), Some("\x1b[32mwarm 3h12m left\x1b[0m"));
    for (state, chosen, expected) in [
        (KeepWarmState::Ready, None, "warm 4h"),
        (KeepWarmState::Ready, Some(6), "warm 6h"),
        (KeepWarmState::Off, Some(0), "warm off"),
        (KeepWarmState::Unavailable, None, "warm n/a"),
    ] {
        let w = warm(state, chosen, None);
        assert_eq!(text(&w).as_deref(), Some(expected));
        assert_eq!(colored(&w), Some(format!("\x1b[2m{expected}\x1b[0m")));
    }
    for state in [KeepWarmState::Disabled, KeepWarmState::Ended] {
        assert_eq!(text(&warm(state, None, None)), None);
    }
}

#[test]
fn keep_warm_segment_links_only_to_plain_web_addresses() {
    let off = SessionKeepWarm { state: KeepWarmState::Off, default_hours: 4, chosen_hours: Some(0), until: None, cache_expires_at: None };
    let color = RenderOptions { color: true, ..plain(None) };
    let url = "http://127.0.0.1:4747/#/sessions/s-1";
    assert_eq!(render_warm(&off, Some(url), &color), Some(format!("\x1b]8;;{url}\x1b\\\x1b[2mwarm off\x1b[0m\x1b]8;;\x1b\\")));
    assert_eq!(render_warm(&off, Some(url), &plain(None)).as_deref(), Some("warm off"));
    for bad in ["file:///etc/passwd", "http://h/a b", "http://h/\x1b]0;x\x07", "http://h/\u{17c}", ""] {
        assert_eq!(render_warm(&off, Some(bad), &color).as_deref(), Some("\x1b[2mwarm off\x1b[0m"), "{bad:?}");
    }
}

#[test]
fn render_is_fast() {
    let rec = full();
    let opts = plain(Some(80));
    let start = std::time::Instant::now();
    for _ in 0..1000 {
        std::hint::black_box(render(std::hint::black_box(&rec), &opts));
    }
    assert!(start.elapsed() < Duration::from_millis(200), "{:?}", start.elapsed());
}

#[cfg(unix)]
mod chain {
    use super::*;

    #[test]
    fn passes_the_payload_and_returns_stdout() {
        let out = run_chain("cat; printf '\\n\\n'", br#"{"session_id":"x"}"#, Duration::from_secs(5));
        assert_eq!(out.as_deref(), Some(r#"{"session_id":"x"}"#));
        assert_eq!(run_chain("printf 'a\\nb\\n'", b"", Duration::from_secs(5)).as_deref(), Some("a\nb"));
    }

    #[test]
    fn failure_gives_none() {
        assert_eq!(run_chain("echo partial; exit 3", b"{}", Duration::from_secs(5)), None);
        assert_eq!(run_chain("true", b"{}", Duration::from_secs(5)), None);
        assert_eq!(run_chain("/nonexistent/statusline-tool", b"{}", Duration::from_secs(5)), None);
    }

    #[test]
    fn large_payload_does_not_deadlock() {
        let payload = vec![b'x'; 1 << 20];
        assert_eq!(run_chain("cat > /dev/null; echo ok", &payload, Duration::from_secs(5)).as_deref(), Some("ok"));
    }

    #[test]
    fn enforces_the_timeout() {
        let start = Instant::now();
        assert_eq!(run_chain("sleep 5; echo late", b"{}", Duration::from_millis(200)), None);
        assert!(start.elapsed() < Duration::from_millis(1500), "{:?}", start.elapsed());

        let start = Instant::now();
        assert_eq!(run_chain("(sleep 5; echo late) & echo early", b"{}", Duration::from_secs(3)).as_deref(), Some("early"));
        assert!(start.elapsed() < Duration::from_millis(1000), "{:?}", start.elapsed());
    }

    #[test]
    fn the_timeout_ends_what_the_command_started() {
        let dir = tempfile::tempdir().unwrap();
        let survived = dir.path().join("survived");
        let cmd = format!("(sleep 1; echo x > '{}') | cat; true", survived.display());
        assert_eq!(run_chain(&cmd, b"{}", Duration::from_millis(200)), None);
        std::thread::sleep(Duration::from_millis(1500));
        assert!(!survived.exists());
    }
}
