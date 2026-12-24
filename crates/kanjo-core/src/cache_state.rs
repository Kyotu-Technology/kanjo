//! Per-session prompt cache state that `kanjo statusline` leaves for the
//! cache guard and keep-warm, or `kanjo keepalive` for a session without a
//! status line, one small JSON file per session in
//! `Paths::cache_state_dir`, beside the guard's own marker and the empty
//! file `kanjo hook` keeps while the session waits on background work.
//! Holds figures only, never prompt text.

use crate::paths::{create_private_dir, write_private_atomic};
use crate::statusline::StatuslineRecord;
use crate::time::{HOUR_MS, MINUTE_MS};
use crate::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Files in the directory older than this are removed by `prune`.
pub const MAX_AGE_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// The same for a session's own keep-warm hours, so "off" outlasts a longer pause.
const MAX_CHOICE_AGE_MS: i64 = 90 * 24 * 60 * 60 * 1000;

/// What the statusline, or the transcript, last said of a session's prompt cache.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheState {
    /// Epoch milliseconds when the cache expires.
    pub expires_at: i64,
    /// Tokens written again if the cache is cold; `None` when unknown (right after compaction, or read from the transcript).
    pub recache_tokens_if_cold: Option<i64>,
    /// `"1h"` or `"5m"` as Claude Code reports it.
    pub ttl: Option<String>,
    pub model_id: Option<String>,
    /// When the cache was found cold although no expiry said so; `expires_at` is not later then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cold_at: Option<i64>,
}

impl CacheState {
    /// The state of `record`, or `None` when it has no cache expiry time.
    pub fn from_record(record: &StatuslineRecord) -> Option<CacheState> {
        let cache = record.cache.as_ref()?;
        Some(CacheState {
            expires_at: cache.expires_at?,
            recache_tokens_if_cold: cache.recache_tokens_if_cold,
            ttl: cache.ttl.clone(),
            model_id: record.model_id.clone(),
            cold_at: None,
        })
    }

    /// Whether this state is of a later request than `other`, or of one after `other` was
    /// found cold. Requests are compared and not expiry times: a cache of 5 minutes can
    /// replace one of an hour.
    pub fn newer_than(&self, other: &CacheState) -> bool {
        /// The status line gives whole seconds, so two readings of one request differ a little.
        const SAME_REQUEST_MS: i64 = 5_000;
        let asked = |s: &CacheState| {
            let ttl = if s.ttl.as_deref() == Some("5m") { 5 * MINUTE_MS } else { HOUR_MS };
            s.cold_at.unwrap_or(s.expires_at.saturating_sub(ttl))
        };
        asked(self) > asked(other).saturating_add(SAME_REQUEST_MS)
    }
}

/// A session id Claude Code hands to hooks: 1 to 128 ASCII letters, digits, `_` or `-`,
/// so it is safe as a file name.
pub fn valid_session_id(id: &str) -> bool {
    (1..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// The state file of `session_id` in `dir`; `None` for an invalid session id.
pub fn state_file(dir: &Path, session_id: &str) -> Option<PathBuf> {
    valid_session_id(session_id).then(|| dir.join(format!("{session_id}.json")))
}

/// The cache guard's confirmation marker of `session_id` in `dir`; `None` for an invalid session id.
pub fn confirm_file(dir: &Path, session_id: &str) -> Option<PathBuf> {
    valid_session_id(session_id).then(|| dir.join(format!("{session_id}.confirm")))
}

/// The empty file `kanjo hook` keeps in `dir` while `session_id` waits on background work or a scheduled prompt; `None` for an invalid session id.
pub fn waiting_file(dir: &Path, session_id: &str) -> Option<PathBuf> {
    valid_session_id(session_id).then(|| dir.join(format!("{session_id}.waiting")))
}

/// The stored state of `session_id`; `None` when missing, unreadable or invalid.
pub fn read(dir: &Path, session_id: &str) -> Option<CacheState> {
    let bytes = std::fs::read(state_file(dir, session_id)?).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Stores `state` for `session_id` unless the file already holds it. Returns
/// whether the file was written. Creating a new file also prunes files older
/// than `MAX_AGE_MS` at `now` (epoch milliseconds).
pub fn write(dir: &Path, session_id: &str, state: &CacheState, now: i64) -> Result<bool> {
    let Some(path) = state_file(dir, session_id) else {
        return Err(crate::Error::Invalid(format!("invalid session id {session_id:?}")));
    };
    let existed = path.exists();
    if existed && read(dir, session_id).as_ref() == Some(state) {
        return Ok(false);
    }
    create_private_dir(dir)?;
    write_private_atomic(&path, &serde_json::to_vec(state)?)?;
    if !existed {
        prune(dir, now);
    }
    Ok(true)
}

/// Removes files in `dir` last modified more than `MAX_AGE_MS` before `now`, `.warm` files after 90 days.
/// Returns how many were removed; errors are skipped.
pub fn prune(dir: &Path, now: i64) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter(|e| {
            let max = if e.path().extension().is_some_and(|x| x == "warm") { MAX_CHOICE_AGE_MS } else { MAX_AGE_MS };
            modified_ms(e).is_some_and(|m| now - m > max)
        })
        .filter(|e| std::fs::remove_file(e.path()).is_ok())
        .count()
}

fn modified_ms(entry: &std::fs::DirEntry) -> Option<i64> {
    let since = entry.metadata().ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(since.as_millis()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::statusline::CacheRecord;

    fn state(expires_at: i64) -> CacheState {
        CacheState {
            expires_at,
            recache_tokens_if_cold: Some(80_000),
            ttl: Some("1h".into()),
            model_id: Some("claude-test-1".into()),
            cold_at: None,
        }
    }

    #[test]
    fn session_ids_that_are_not_plain_names_are_refused() {
        assert!(valid_session_id("abc-DEF_123"));
        for bad in ["", "../x", "a/b", "a.b", "a b", &"x".repeat(129)] {
            assert!(!valid_session_id(bad), "{bad:?}");
            assert!(state_file(Path::new("/d"), bad).is_none());
            assert!(waiting_file(Path::new("/d"), bad).is_none());
        }
        assert_eq!(state_file(Path::new("/d"), "s1"), Some(PathBuf::from("/d/s1.json")));
        assert_eq!(confirm_file(Path::new("/d"), "s1"), Some(PathBuf::from("/d/s1.confirm")));
        assert_eq!(waiting_file(Path::new("/d"), "s1"), Some(PathBuf::from("/d/s1.waiting")));
    }

    #[test]
    fn a_later_request_is_newer_whatever_its_lifetime() {
        let hour = state(HOUR_MS);
        let short = |expires_at| CacheState { ttl: Some("5m".into()), ..state(expires_at) };
        assert!(!state(HOUR_MS + 1_000).newer_than(&hour), "the same request, rounded");
        assert!(state(HOUR_MS + 6_000).newer_than(&hour));
        assert!(short(35 * MINUTE_MS).newer_than(&hour));
        assert!(!hour.newer_than(&short(35 * MINUTE_MS)));
        let cold = CacheState { cold_at: Some(10 * MINUTE_MS), ..state(10 * MINUTE_MS) };
        assert!(!hour.newer_than(&cold), "found cold after the request");
        assert!(state(HOUR_MS + 11 * MINUTE_MS).newer_than(&cold));
        assert!(cold.newer_than(&hour));
    }

    #[test]
    fn writes_only_when_missing_or_changed_and_reads_back() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("cache-state");
        let now = 1_795_645_900_000;
        assert_eq!(read(&dir, "s1"), None);
        assert!(write(&dir, "s1", &state(10), now).unwrap());
        assert_eq!(read(&dir, "s1"), Some(state(10)));
        assert!(!write(&dir, "s1", &state(10), now).unwrap());
        let cold = CacheState { recache_tokens_if_cold: None, ..state(20) };
        assert!(write(&dir, "s1", &cold, now).unwrap());
        assert_eq!(read(&dir, "s1"), Some(cold));
        assert!(write(&dir, "s1", &state(1), now).is_ok());
        assert!(write(&dir, "../s1", &state(1), now).is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        }
    }

    #[test]
    fn a_damaged_file_reads_as_none_and_is_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("s1.json"), b"{\"ttl\":\"1h\"}").unwrap();
        assert_eq!(read(tmp.path(), "s1"), None);
        assert!(write(tmp.path(), "s1", &state(5), 0).unwrap());
        assert_eq!(read(tmp.path(), "s1"), Some(state(5)));
    }

    #[test]
    fn prune_removes_only_old_files() {
        let tmp = tempfile::tempdir().unwrap();
        let now = crate::time::now_ms();
        write(tmp.path(), "s1", &state(5), now).unwrap();
        std::fs::write(tmp.path().join("s1.confirm"), b"{}").unwrap();
        std::fs::write(tmp.path().join("s1.warm"), b"{}").unwrap();
        assert_eq!(prune(tmp.path(), now), 0);
        assert_eq!(prune(tmp.path(), now + MAX_AGE_MS + 60_000), 2);
        assert_eq!(prune(tmp.path(), now + MAX_CHOICE_AGE_MS + 60_000), 1);
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
        assert_eq!(prune(&tmp.path().join("missing"), now), 0);
    }

    #[test]
    fn from_record_needs_an_expiry_and_keeps_an_unknown_token_figure_unknown() {
        let mut r = StatuslineRecord { model_id: Some("claude-test-1".into()), ..Default::default() };
        assert_eq!(CacheState::from_record(&r), None);
        r.cache = Some(CacheRecord { ttl: Some("5m".into()), ..Default::default() });
        assert_eq!(CacheState::from_record(&r), None);
        r.cache = Some(CacheRecord { ttl: Some("5m".into()), expires_at: Some(42), recache_tokens_if_cold: None, ..Default::default() });
        let s = CacheState::from_record(&r).unwrap();
        assert_eq!(
            s,
            CacheState {
                expires_at: 42,
                recache_tokens_if_cold: None,
                ttl: Some("5m".into()),
                model_id: Some("claude-test-1".into()),
                cold_at: None
            }
        );
        assert!(serde_json::to_string(&s).unwrap().contains("\"recache_tokens_if_cold\":null"));
    }
}
