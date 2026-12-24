//! Keep-warm (beta): the prompt cache of a session nobody is using stays warm
//! for a chosen number of hours after its last turn. The switch and the default
//! hours live in `config.toml`; beside a session's cache state,
//! `<session>.idle` holds when its last turn ended and `<session>.warm` the
//! hours chosen for it alone. Holds times and hours only, never prompt text.

use crate::api::{KeepWarmState, SessionKeepWarm};
use crate::cache_state::{self, valid_session_id, CacheState};
use crate::config::KeepaliveConfig;
use crate::paths::{create_private_dir, write_private_atomic, Paths};
use crate::time::{HOUR_MS, MINUTE_MS};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const MIN_HOURS: u8 = 2;
/// The longest hold. A wake reads the context at a twentieth or less of what writing it
/// again costs, so 14 wakes are still cheaper than one rewrite. Claude Code's own cap of
/// 8 wakes in a row covers only hooks that exit quickly, so this is the limit that holds.
pub const MAX_HOURS: u8 = 12;
pub const DEFAULT_HOURS: u8 = 4;

/// How long after a turn the waiter wakes the session: before Claude Code compacts
/// an idle conversation of 200K tokens or more, at about 54 minutes.
pub const WAKE_AFTER_MS: i64 = 50 * MINUTE_MS;
const CACHE_TTL_MS: i64 = HOUR_MS;
/// A cache closer to its expiry than this may be cold before the wake reaches the model.
const TOO_LATE_MS: i64 = 30_000;
/// How far past the wake time a waiter without cache state still wakes; later means the machine slept.
const SLEPT_GRACE_MS: i64 = 2 * MINUTE_MS;

/// 0 (off) or `MIN_HOURS` to `MAX_HOURS`.
pub fn valid_hours(hours: u8) -> bool {
    hours == 0 || (MIN_HOURS..=MAX_HOURS).contains(&hours)
}

/// Hours read from a file a person may have edited, brought into range.
pub fn in_range(hours: u8) -> u8 {
    if hours == 0 {
        0
    } else {
        hours.clamp(MIN_HOURS, MAX_HOURS)
    }
}

#[derive(Serialize, Deserialize)]
struct Idle {
    since: i64,
    /// Kanjo woke the session since then.
    #[serde(default)]
    woken: bool,
}

#[derive(Serialize, Deserialize)]
struct Chosen {
    hours: u8,
}

fn session_file(paths: &Paths, session_id: &str, ext: &str) -> Option<PathBuf> {
    valid_session_id(session_id).then(|| paths.cache_state_dir().join(format!("{session_id}.{ext}")))
}

fn read<T: for<'de> Deserialize<'de>>(path: Option<PathBuf>) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path?).ok()?).ok()
}

fn store<T: Serialize>(paths: &Paths, path: &Path, value: &T) -> Result<()> {
    create_private_dir(&paths.cache_state_dir())?;
    write_private_atomic(path, &serde_json::to_vec(value)?)
}

/// The hours chosen for this session alone (0 is off), `None` when it follows the default.
pub fn chosen_hours(paths: &Paths, session_id: &str) -> Option<u8> {
    read::<Chosen>(session_file(paths, session_id, "warm")).map(|c| in_range(c.hours))
}

/// Chooses the hours of one session, or lets it follow the default again with `None`.
pub fn choose_hours(paths: &Paths, session_id: &str, hours: Option<u8>) -> Result<()> {
    let path = session_file(paths, session_id, "warm").ok_or_else(|| Error::Invalid("invalid session id".into()))?;
    match hours {
        Some(h) if !valid_hours(h) => Err(Error::Invalid(format!("hours must be 0 (off) or {MIN_HOURS} to {MAX_HOURS}"))),
        Some(hours) => store(paths, &path, &Chosen { hours }),
        None => match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        },
    }
}

/// Records that a turn ended at `now`. A turn a Stop hook caused (`continued`)
/// keeps the time already there once Kanjo has woken the session, so a hold is
/// never extended by its own wakes; work another hook keeps going does count.
pub fn turn_ended(paths: &Paths, session_id: &str, continued: bool, now: i64) -> Result<()> {
    let path = session_file(paths, session_id, "idle").ok_or_else(|| Error::Invalid("invalid session id".into()))?;
    if continued && read::<Idle>(Some(path.clone())).is_some_and(|i| i.woken) {
        return Ok(());
    }
    store(paths, &path, &Idle { since: now, woken: false })?;
    // The directory is pruned by age; a choice lasts as long as its session is used.
    if let Some(f) = session_file(paths, session_id, "warm").and_then(|p| std::fs::File::options().write(true).open(p).ok()) {
        let _ = f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_millis(now.max(0).unsigned_abs()));
    }
    Ok(())
}

/// Records that Kanjo is about to wake the session. Without the record the wake
/// turn would count as a real one, so a caller that gets an error does not wake.
pub fn waking(paths: &Paths, session_id: &str) -> Result<()> {
    let path = session_file(paths, session_id, "idle").ok_or_else(|| Error::Invalid("invalid session id".into()))?;
    let since = idle_since(paths, session_id).ok_or_else(|| Error::Other("no turn has ended".into()))?;
    store(paths, &path, &Idle { since, woken: true })
}

/// Before the waiter's token in its marker file while a turn runs.
pub const BUSY: &str = "busy ";

/// Whether a waiter is there and no turn runs.
fn waiting(paths: &Paths, session_id: &str) -> bool {
    valid_session_id(session_id)
        && std::fs::read_to_string(paths.keepalive_dir().join(session_id)).is_ok_and(|token| !token.starts_with(BUSY))
}

pub fn idle_since(paths: &Paths, session_id: &str) -> Option<i64> {
    read::<Idle>(session_file(paths, session_id, "idle")).map(|i| i.since)
}

/// Whether the last real turn ended less than `MAX_HOURS` ago: past that nothing wakes the
/// session any more, not even background work that never ends.
pub fn within_longest_hold(paths: &Paths, session_id: &str, now: i64) -> bool {
    idle_since(paths, session_id).is_some_and(|since| now.saturating_sub(since) < i64::from(MAX_HOURS) * HOUR_MS)
}

/// Until when the session is held: `None` when keep-warm is off for it or no turn has ended.
pub fn hold_until(paths: &Paths, config: &KeepaliveConfig, session_id: &str) -> Option<i64> {
    if !config.keep_warm {
        return None;
    }
    let hours = chosen_hours(paths, session_id).unwrap_or(in_range(config.keep_warm_hours));
    (hours > 0).then_some(())?;
    idle_since(paths, session_id)?.checked_add(i64::from(hours) * HOUR_MS)
}

fn short_lived(cache: &CacheState) -> bool {
    cache.ttl.as_deref() == Some("5m")
}

/// What a waiting keepalive does now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Wait,
    Wake,
    GiveUp,
}

/// Why and until when a session is kept warm, as its waiter sees it at one moment.
#[derive(Debug, Clone, Copy)]
pub struct Wait<'a> {
    /// Milliseconds since the waiter started, at the end of a turn.
    pub elapsed: i64,
    /// Milliseconds after which it wakes the session, `WAKE_AFTER_MS` outside tests.
    pub delay: i64,
    /// The session waits on background agents and that keepalive is on.
    pub background: bool,
    pub until: Option<i64>,
    pub cache: Option<&'a CacheState>,
    pub now: i64,
}

impl Wait<'_> {
    /// Wakes only a cache that is still warm, lives an hour and would otherwise
    /// expire before the wait or the hold is over: waking a cold one would cause
    /// the very rewrite this prevents.
    pub fn step(&self) -> Step {
        // Right after a turn the cache state can still be the previous turn's.
        if self.elapsed < self.delay {
            return Step::Wait;
        }
        let Some(cache) = self.cache else {
            let on_time = self.elapsed <= self.delay.saturating_add(SLEPT_GRACE_MS);
            return if self.background && on_time { Step::Wake } else { Step::GiveUp };
        };
        let left = cache.expires_at.saturating_sub(self.now);
        if short_lived(cache) || left <= TOO_LATE_MS {
            return Step::GiveUp;
        }
        let wanted = self.background || self.until.is_some_and(|u| u > cache.expires_at);
        // A request after the turn (a recap, a prompt being answered) already renewed the cache.
        let due = left <= CACHE_TTL_MS - self.delay + MINUTE_MS;
        if wanted && due {
            Step::Wake
        } else {
            Step::Wait
        }
    }
}

/// Keep-warm of one session, for the statusline, the command line and the dashboard.
pub fn status(paths: &Paths, config: &KeepaliveConfig, session_id: &str, now: i64) -> SessionKeepWarm {
    let default_hours = in_range(config.keep_warm_hours);
    let chosen = chosen_hours(paths, session_id);
    let cache = cache_state::read(&paths.cache_state_dir(), session_id);
    let until = hold_until(paths, config, session_id);
    let waiting = waiting(paths, session_id);
    let state = if !config.keep_warm {
        KeepWarmState::Disabled
    } else if chosen.unwrap_or(default_hours) == 0 {
        KeepWarmState::Off
    } else {
        match &cache {
            None => KeepWarmState::Unavailable,
            Some(c) if short_lived(c) => KeepWarmState::Unavailable,
            Some(c) if waiting && c.expires_at > now && until.is_some_and(|u| u > now) => KeepWarmState::Holding,
            Some(c) if c.expires_at <= now || (waiting && until.is_some_and(|u| u <= now)) => KeepWarmState::Ended,
            Some(_) => KeepWarmState::Ready,
        }
    };
    SessionKeepWarm {
        state,
        default_hours,
        chosen_hours: chosen,
        until: until.filter(|_| state == KeepWarmState::Holding),
        cache_expires_at: cache.map(|c| c.expires_at),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_795_645_900_000;

    fn cache(expires_at: i64, ttl: &str) -> CacheState {
        CacheState { expires_at, recache_tokens_if_cold: Some(80_000), ttl: Some(ttl.into()), model_id: None, cold_at: None }
    }

    fn on(hours: u8) -> KeepaliveConfig {
        KeepaliveConfig { keep_warm: true, keep_warm_hours: hours, ..Default::default() }
    }

    fn setup() -> (tempfile::TempDir, Paths) {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::resolve(Some(tmp.path().join("kanjo")), Some(tmp.path().join("claude"))).unwrap();
        (tmp, paths)
    }

    #[test]
    fn the_longest_hold_takes_fourteen_wakes() {
        let until = i64::from(MAX_HOURS) * HOUR_MS;
        let (mut expires, mut turn, mut wakes) = (CACHE_TTL_MS, 0, 0);
        while expires < until {
            turn += WAKE_AFTER_MS;
            expires = turn + CACHE_TTL_MS;
            wakes += 1;
        }
        assert_eq!(wakes, 14);
    }

    #[test]
    fn a_wake_turn_does_not_extend_the_hold_and_a_real_turn_does() {
        let (_tmp, paths) = setup();
        assert!(waking(&paths, "s1").is_err());
        turn_ended(&paths, "s1", false, NOW - HOUR_MS).unwrap();
        turn_ended(&paths, "s1", true, NOW).unwrap();
        assert_eq!(hold_until(&paths, &on(4), "s1"), Some(NOW + 4 * HOUR_MS), "work another Stop hook keeps going counts");
        waking(&paths, "s1").unwrap();
        for wakes in 1..3 {
            turn_ended(&paths, "s1", true, NOW + wakes * HOUR_MS).unwrap();
            assert_eq!(hold_until(&paths, &on(4), "s1"), Some(NOW + 4 * HOUR_MS));
        }
        turn_ended(&paths, "s1", false, NOW + 2 * HOUR_MS).unwrap();
        assert_eq!(hold_until(&paths, &on(4), "s1"), Some(NOW + 6 * HOUR_MS));
    }

    #[test]
    fn a_choice_stays_as_young_as_the_last_turn() {
        let (_tmp, paths) = setup();
        choose_hours(&paths, "s1", Some(3)).unwrap();
        turn_ended(&paths, "s1", false, NOW).unwrap();
        let modified = std::fs::metadata(paths.cache_state_dir().join("s1.warm")).unwrap().modified().unwrap();
        assert_eq!(modified.duration_since(std::time::UNIX_EPOCH).unwrap().as_millis(), u128::from(NOW.unsigned_abs()));
    }

    #[test]
    fn a_session_choice_wins_over_the_default_and_hours_stay_in_range() {
        let (_tmp, paths) = setup();
        turn_ended(&paths, "s1", false, NOW).unwrap();
        assert_eq!(hold_until(&paths, &on(0), "s1"), None);
        assert_eq!(hold_until(&paths, &on(200), "s1"), Some(NOW + 12 * HOUR_MS));
        assert!(within_longest_hold(&paths, "s1", NOW + 12 * HOUR_MS - 1) && !within_longest_hold(&paths, "s1", NOW + 12 * HOUR_MS));
        choose_hours(&paths, "s1", Some(3)).unwrap();
        assert_eq!(hold_until(&paths, &on(0), "s1"), Some(NOW + 3 * HOUR_MS));
        choose_hours(&paths, "s1", Some(0)).unwrap();
        assert_eq!(hold_until(&paths, &on(4), "s1"), None);
        choose_hours(&paths, "s1", None).unwrap();
        choose_hours(&paths, "s1", None).unwrap();
        assert_eq!(hold_until(&paths, &on(4), "s1"), Some(NOW + 4 * HOUR_MS));
        assert_eq!(hold_until(&paths, &KeepaliveConfig::default(), "s1"), None);
        for bad in [1, 13, 255] {
            assert!(choose_hours(&paths, "s1", Some(bad)).is_err());
        }
        assert!(choose_hours(&paths, "../s1", Some(3)).is_err());
        assert!(turn_ended(&paths, "../s1", false, NOW).is_err());
    }

    #[test]
    fn wakes_only_a_warm_one_hour_cache_the_hold_outlives() {
        let warm = cache(NOW + 10 * MINUTE_MS, "1h");
        let base = Wait {
            elapsed: WAKE_AFTER_MS,
            delay: WAKE_AFTER_MS,
            background: false,
            until: Some(NOW + 3 * HOUR_MS),
            cache: Some(&warm),
            now: NOW,
        };
        assert_eq!(base.step(), Step::Wake);
        assert_eq!(Wait { elapsed: WAKE_AFTER_MS - 1, ..base }.step(), Step::Wait);
        assert_eq!(Wait { until: None, ..base }.step(), Step::Wait);
        assert_eq!(Wait { until: Some(warm.expires_at), ..base }.step(), Step::Wait);
        assert_eq!(Wait { until: None, background: true, ..base }.step(), Step::Wake);
        let renewed = cache(NOW + 40 * MINUTE_MS, "1h");
        assert_eq!(Wait { cache: Some(&renewed), ..base }.step(), Step::Wait);
        for cold in [cache(NOW - 1, "1h"), cache(NOW + 10_000, "1h"), cache(NOW + 4 * MINUTE_MS, "5m")] {
            assert_eq!(Wait { cache: Some(&cold), ..base }.step(), Step::GiveUp);
            assert_eq!(Wait { cache: Some(&cold), background: true, ..base }.step(), Step::GiveUp);
        }
        assert_eq!(Wait { cache: None, ..base }.step(), Step::GiveUp);
        assert_eq!(Wait { cache: None, background: true, ..base }.step(), Step::Wake);
        assert_eq!(Wait { cache: None, background: true, elapsed: 2 * WAKE_AFTER_MS, ..base }.step(), Step::GiveUp);
    }

    #[test]
    fn status_follows_the_switch_the_choice_the_waiter_and_the_cache() {
        let (_tmp, paths) = setup();
        let state = |c: &KeepaliveConfig, now| status(&paths, c, "s1", now).state;
        assert_eq!(state(&KeepaliveConfig::default(), NOW), KeepWarmState::Disabled);
        assert_eq!(state(&on(0), NOW), KeepWarmState::Off);
        assert_eq!(state(&on(4), NOW), KeepWarmState::Unavailable);
        cache_state::write(&paths.cache_state_dir(), "s1", &cache(NOW + HOUR_MS, "1h"), NOW).unwrap();
        assert_eq!(state(&on(4), NOW), KeepWarmState::Ready);
        turn_ended(&paths, "s1", false, NOW).unwrap();
        std::fs::create_dir_all(paths.keepalive_dir()).unwrap();
        std::fs::write(paths.keepalive_dir().join("s1"), b"t").unwrap();
        let s = status(&paths, &on(4), "s1", NOW);
        assert_eq!((s.state, s.until), (KeepWarmState::Holding, Some(NOW + 4 * HOUR_MS)));
        std::fs::write(paths.keepalive_dir().join("s1"), format!("{BUSY}t")).unwrap();
        assert_eq!(state(&on(4), NOW), KeepWarmState::Ready);
        std::fs::write(paths.keepalive_dir().join("s1"), b"t").unwrap();
        assert_eq!(state(&on(4), NOW + 2 * HOUR_MS), KeepWarmState::Ended);
        cache_state::write(&paths.cache_state_dir(), "s1", &cache(NOW + HOUR_MS, "5m"), NOW).unwrap();
        assert_eq!(state(&on(4), NOW), KeepWarmState::Unavailable);
        assert_eq!(status(&paths, &on(4), "../s1", NOW).state, KeepWarmState::Unavailable);
    }
}
