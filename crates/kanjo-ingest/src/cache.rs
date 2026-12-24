//! The prompt cache of a session as its transcript shows it, for sessions
//! without a status line: the Remote Control server, the desktop app, editors.
//! Reads times, token counts and the model, never conversation text.

use crate::record::{kind_of, parse_ts, process_line, Chunk, FileCtx, Kind, QueryRefs, Stamp};
use kanjo_core::cache_state::CacheState;
use kanjo_core::time::{HOUR_MS, MINUTE_MS};
use kanjo_core::Result;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// How much of the end of the file is read.
const TAIL_BYTES: u64 = 4 * 1024 * 1024;

/// The cache after the last request of the main conversation, or `None` when
/// that request did not use the cache or nothing says how long the cache lives.
/// The lifetime counts from the start of the request, as in the status line.
/// The tokens of a cold resend stay unknown.
pub fn cache_from_transcript(path: &Path) -> Result<Option<CacheState>> {
    let mut file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL_BYTES)))?;
    let mut bytes = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut bytes)?;

    let mut refs = QueryRefs::default();
    let mut ctx = FileCtx {
        subagent: false,
        session_id: String::new(),
        agent_id: None,
        agent_type: None,
        titles: false,
        refs: &mut refs,
        offset: 0,
        last_ts: 0,
    };
    let mut out = Chunk::default();
    let mut started = Vec::new();
    let mut asked = None;
    for line in bytes.split(|b| *b == b'\n') {
        match kind_of(line) {
            Kind::Known("user" | "attachment") => {
                let stamp = serde_json::from_slice::<Stamp>(line).ok();
                asked = stamp.and_then(|s| s.timestamp.get().and_then(parse_ts)).or(asked);
            }
            Kind::Known("assistant") => {
                process_line(line, &mut ctx, &mut out);
                // Later records of the same response add no row.
                if let Some(row) = out.rows.get(started.len()) {
                    started.push(asked.map_or(row.ts, |a: i64| a.min(row.ts)));
                }
            }
            _ => {}
        }
    }
    let mut requests = out.rows.iter().zip(started).filter(|(r, _)| !r.is_sidechain).rev().peekable();
    let Some((last, start)) = requests.peek().map(|(r, s)| (*r, *s)) else { return Ok(None) };
    if last.tokens.cache_read + last.tokens.cache_write_5m + last.tokens.cache_write_1h == 0 {
        return Ok(None);
    }
    let ttl = requests.find_map(|(r, _)| match (r.tokens.cache_write_5m, r.tokens.cache_write_1h) {
        (0, 0) => None,
        (0, _) => Some(("1h", HOUR_MS)),
        _ => Some(("5m", 5 * MINUTE_MS)),
    });
    Ok(ttl.map(|(name, ms)| CacheState {
        expires_at: start.saturating_add(ms),
        recache_tokens_if_cold: None,
        ttl: Some(name.into()),
        model_id: Some(last.model.clone()),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_795_645_900_000;

    fn at(ms: i64) -> String {
        format!("{}Z", kanjo_core::time::utc_datetime(T0 + ms))
    }

    fn user(ms: i64) -> String {
        format!(r#"{{"type":"user","timestamp":"{}","message":{{"role":"user","content":"x"}}}}"#, at(ms))
    }

    fn reply(ms: i64, id: &str, read: i64, w5m: i64, w1h: i64, side: bool) -> String {
        let usage = format!(
            r#"{{"input_tokens":1,"output_tokens":2,"cache_read_input_tokens":{read},"cache_creation_input_tokens":{},"cache_creation":{{"ephemeral_5m_input_tokens":{w5m},"ephemeral_1h_input_tokens":{w1h}}}}}"#,
            w5m + w1h
        );
        format!(
            r#"{{"type":"assistant","isSidechain":{side},"timestamp":"{}","message":{{"id":"{id}","model":"claude-test-1","usage":{usage}}}}}"#,
            at(ms)
        )
    }

    fn cache(lines: &[String]) -> Option<CacheState> {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("s1.jsonl");
        std::fs::write(&path, lines.join("\n")).unwrap();
        cache_from_transcript(&path).unwrap()
    }

    fn state(expires_at: i64, ttl: &str) -> Option<CacheState> {
        Some(CacheState { expires_at, recache_tokens_if_cold: None, ttl: Some(ttl.into()), model_id: Some("claude-test-1".into()) })
    }

    #[test]
    fn the_lifetime_counts_from_the_start_of_the_last_request() {
        let lines = [
            user(0),
            reply(2_000, "m1", 0, 0, 900, false),
            user(10_000),
            reply(12_000, "m2", 900, 0, 50, false),
            reply(90_000, "m2", 900, 0, 50, false),
        ];
        assert_eq!(cache(&lines), state(T0 + 10_000 + HOUR_MS, "1h"));
        assert_eq!(cache(&lines[3..]), state(T0 + 12_000 + HOUR_MS, "1h"), "without the prompt, the first record of the reply");
    }

    #[test]
    fn the_lifetime_comes_from_the_last_write_and_is_never_guessed() {
        let mut lines = vec![user(0), reply(1_000, "m1", 0, 0, 900, false), user(2_000), reply(3_000, "m2", 900, 0, 0, false)];
        assert_eq!(cache(&lines), state(T0 + 2_000 + HOUR_MS, "1h"));
        assert_eq!(cache(&lines[2..]), None, "reads alone do not tell the lifetime");
        lines.extend([user(4_000), reply(5_000, "m3", 0, 900, 0, false)]);
        assert_eq!(cache(&lines), state(T0 + 4_000 + 5 * MINUTE_MS, "5m"));
        lines.extend([user(6_000), reply(7_000, "m4", 0, 0, 0, false)]);
        assert_eq!(cache(&lines), None, "the last request did not use the cache");
    }

    #[test]
    fn subagents_and_broken_lines_do_not_count() {
        let lines = [
            "\"cut\"}".to_string(),
            user(0),
            reply(1_000, "m1", 0, 0, 900, false),
            user(5_000),
            reply(6_000, "a1", 0, 700, 0, true),
            r#"{"type":"assist"#.to_string(),
        ];
        assert_eq!(cache(&lines), state(T0 + HOUR_MS, "1h"));
        assert_eq!(cache(&[user(0)]), None);
        assert!(cache_from_transcript(Path::new("/missing/s1.jsonl")).is_err());
    }
}
