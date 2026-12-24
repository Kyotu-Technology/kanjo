//! The prompt cache of a session as its transcript shows it, for sessions
//! without a status line: the Remote Control server, the desktop app, editors.
//! Reads times, token counts and the model, never conversation text.

use crate::record::{kind_of, parse_ts, Kind, Stamp, Str};
use kanjo_core::cache_state::CacheState;
use kanjo_core::time::{HOUR_MS, MINUTE_MS};
use kanjo_core::Result;
use serde::Deserialize;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// How much of the end of the file is read.
const TAIL_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Deserialize)]
struct Reply<'a> {
    #[serde(rename = "isSidechain", default)]
    side: Option<bool>,
    #[serde(borrow)]
    message: ReplyMessage<'a>,
}

#[derive(Deserialize)]
struct ReplyMessage<'a> {
    #[serde(borrow)]
    id: Str<'a>,
    #[serde(borrow)]
    model: Str<'a>,
    usage: Usage,
}

#[derive(Deserialize)]
struct Usage {
    cache_read_input_tokens: Option<i64>,
    cache_creation_input_tokens: Option<i64>,
    cache_creation: Option<Written>,
}

#[derive(Deserialize)]
struct Written {
    ephemeral_5m_input_tokens: Option<i64>,
    ephemeral_1h_input_tokens: Option<i64>,
}

#[derive(Deserialize)]
struct System<'a> {
    #[serde(borrow, default)]
    subtype: Str<'a>,
    #[serde(borrow, default)]
    timestamp: Str<'a>,
}

struct Request {
    id: String,
    model: Option<String>,
    started: Option<i64>,
    cached: bool,
}

fn tail(path: &Path) -> Result<Vec<u8>> {
    let mut file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL_BYTES)))?;
    let mut bytes = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The cache after the last request of the main conversation: cold when that
/// request did not use it or the conversation was compacted since, `None` when the end of the file does not show when the
/// request started or how long the cache lives. The lifetime counts from the start
/// of the request, as in the status line. The tokens of a cold resend stay unknown.
pub fn cache_from_transcript(path: &Path) -> Result<Option<CacheState>> {
    let (mut asked, mut last, mut ttl) = (None, None::<Request>, None);
    for line in tail(path)?.split(|b| *b == b'\n') {
        match kind_of(line) {
            Kind::Known("user" | "attachment") => {
                let stamp = serde_json::from_slice::<Stamp>(line).ok();
                asked = stamp.and_then(|s| s.timestamp.get().and_then(parse_ts)).or(asked);
            }
            Kind::Known("system") => {
                let Ok(s) = serde_json::from_slice::<System>(line) else { continue };
                if s.subtype.get() == Some("compact_boundary") {
                    let model = last.and_then(|l| l.model);
                    last = Some(Request { id: String::new(), model, started: s.timestamp.get().and_then(parse_ts), cached: false });
                }
            }
            Kind::Known("assistant") => {
                let Ok(Reply { side, message: m }) = serde_json::from_slice::<Reply>(line) else { continue };
                let (Some(id), Some(model)) = (m.id.get(), m.model.get().filter(|m| *m != "<synthetic>")) else { continue };
                if side == Some(true) {
                    continue;
                }
                // A response is several records with one id; the request started before the first.
                if last.as_ref().is_none_or(|l| l.id != id) {
                    last = Some(Request { id: id.into(), model: Some(model.into()), started: asked, cached: false });
                }
                let written = m.usage.cache_creation_input_tokens.unwrap_or(0);
                let (w5m, w1h) = m
                    .usage
                    .cache_creation
                    .map_or((0, 0), |c| (c.ephemeral_5m_input_tokens.unwrap_or(0), c.ephemeral_1h_input_tokens.unwrap_or(0)));
                if let Some(l) = last.as_mut() {
                    l.cached |= m.usage.cache_read_input_tokens.unwrap_or(0) + written + w5m + w1h > 0;
                }
                ttl = match (w5m, w1h) {
                    (0, 0) if written > 0 => None,
                    (0, 0) => ttl,
                    (0, _) => Some(("1h", HOUR_MS)),
                    _ => Some(("5m", 5 * MINUTE_MS)),
                };
            }
            _ => {}
        }
    }
    let Some(Request { model, started: Some(started), cached, .. }) = last else { return Ok(None) };
    let state = |expires_at, ttl: Option<&str>, cold_at| CacheState {
        expires_at,
        recache_tokens_if_cold: None,
        ttl: ttl.map(str::to_string),
        model_id: model,
        cold_at,
    };
    Ok(match ttl {
        _ if !cached => Some(state(started, None, Some(started))),
        Some((name, ms)) => Some(state(started.saturating_add(ms), Some(name), None)),
        None => None,
    })
}

/// Whether the transcript belongs to a session that has been connected to Remote Control.
pub fn has_remote_control(path: &Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else { return false };
    let mut lines = BufReader::new(file).split(b'\n').map_while(|l| l.ok());
    lines.any(|line| matches!(kind_of(&line), Kind::Known("bridge-session")))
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
        Some(CacheState {
            expires_at,
            recache_tokens_if_cold: None,
            ttl: Some(ttl.into()),
            model_id: Some("claude-test-1".into()),
            cold_at: None,
        })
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
        assert_eq!(cache(&lines[3..]), None, "the start of the request is not guessed from its reply");
    }

    #[test]
    fn the_lifetime_comes_from_the_last_write_and_is_never_guessed() {
        let mut lines = vec![user(0), reply(1_000, "m1", 0, 0, 900, false), user(2_000), reply(3_000, "m2", 900, 0, 0, false)];
        assert_eq!(cache(&lines), state(T0 + 2_000 + HOUR_MS, "1h"));
        assert_eq!(cache(&lines[2..]), None, "reads alone do not tell the lifetime");
        lines.extend([user(4_000), reply(5_000, "m3", 0, 900, 0, false)]);
        assert_eq!(cache(&lines), state(T0 + 4_000 + 5 * MINUTE_MS, "5m"));
        lines.extend([user(6_000), reply(7_000, "m4", 0, 0, 0, false)]);
        let cold = cache(&lines).unwrap();
        assert_eq!((cold.expires_at, cold.cold_at), (T0 + 6_000, Some(T0 + 6_000)), "the last request did not use the cache");
        let unsplit = reply(9_000, "m5", 0, 0, 900, false).replace("cache_creation\"", "other\"");
        lines.extend([user(8_000), unsplit]);
        assert_eq!(cache(&lines), None, "a write without a lifetime");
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

    #[test]
    fn a_compacted_conversation_is_cold_until_its_next_request() {
        let boundary = format!(r#"{{"type":"system","subtype":"compact_boundary","timestamp":"{}"}}"#, at(60_000));
        let mut lines = vec![user(0), reply(1_000, "m1", 0, 0, 900, false), boundary, user(61_000)];
        let cold = cache(&lines).unwrap();
        assert_eq!((cold.cold_at, cold.model_id.as_deref()), (Some(T0 + 60_000), Some("claude-test-1")));
        lines.push(reply(62_000, "m2", 0, 0, 300, false));
        assert_eq!(cache(&lines), state(T0 + 61_000 + HOUR_MS, "1h"));
    }

    #[test]
    fn a_prompt_longer_than_the_part_read_leaves_the_state_unknown() {
        let long = user(0).replace("\"x\"", &format!("\"{}\"", "x".repeat(TAIL_BYTES as usize)));
        assert_eq!(cache(&[long, reply(1_200_000, "m1", 0, 0, 900, false)]), None);
    }
}
