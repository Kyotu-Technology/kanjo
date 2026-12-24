//! Prompt cache report: hit ratios and cache expiries over the last 30 days, read from request rows;
//! `KeepaliveWake` events only decide which expiries could have been prevented.
//!
//! A thread is the main conversation of a session or one agent of it (sidechain rows with the same `agent_id`;
//! sidechain rows without one, from older transcripts, cannot be told apart by agent and are never counted as expiries). An expiry is a request that came later than the cache lifetime after
//! the previous request of its thread and wrote most of that request's cached context again instead of reading it. The thresholds behind that
//! are estimates (see [`crate::thresholds`]).

use crate::insights::label_sql;
use crate::thresholds::*;
use kanjo_core::api::{CacheDay, CacheExpiry, CacheReport, ExpiryGroup, ExpiryKind};
use kanjo_core::model::TokenCounts;
use kanjo_core::pricing;
use kanjo_core::settings::Settings;
use kanjo_core::spool::KEEPALIVE_WAKE;
use kanjo_core::time::DAY_MS;
use kanjo_core::{Ctx, Result, Store};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{HashMap, HashSet};

/// An idle session whose user came back within this could have been kept warm.
const LONGEST_HOLD_MS: i64 = kanjo_core::keep_warm::MAX_HOURS as i64 * kanjo_core::time::HOUR_MS;

const KINDS: [ExpiryKind; 3] = [ExpiryKind::MainWaiting, ExpiryKind::Agent, ExpiryKind::MainIdle];

/// Hit ratios per window and day, and cache expiries by kind, over the last 30 days ending at `ctx.now`.
pub fn cache_report(store: &Store, ctx: &Ctx) -> Result<CacheReport> {
    let settings = Settings::load(store)?;
    store.read(|c| build(c, ctx, settings.privacy.redact_paths))
}

#[derive(Default, Clone, Copy)]
struct Sums {
    read: i64,
    write: i64,
    input: i64,
}

impl Sums {
    fn add(&mut self, read: i64, write: i64, input: i64) {
        self.read += read;
        self.write += write;
        self.input += input;
    }

    fn ratio(&self) -> Option<f64> {
        let denom = self.read + self.write + self.input;
        (denom > 0).then_some(self.read as f64 / denom as f64)
    }
}

#[derive(Default)]
struct Thread {
    last_ts: Option<i64>,
    /// The latest request that no keep-warm wake caused.
    last_own_ts: Option<i64>,
    /// Class of the latest cache write: true for 1 hour, false for 5 minutes.
    one_hour: Option<bool>,
    /// Cache read plus cache writes of the latest request.
    cached: i64,
}

struct Found {
    project_id: i64,
    preventable: bool,
    expiry: CacheExpiry,
}

fn build(conn: &Connection, ctx: &Ctx, redact: bool) -> Result<CacheReport> {
    let from = ctx.now - INSIGHTS_WINDOW_MS;
    let today = ctx.day_start(ctx.now);
    let week = ctx.now - 7 * DAY_MS;
    let prices = pricing::active(conn)?;

    let mut days: Vec<(i64, Sums, CacheDay)> = Vec::new();
    let mut d = ctx.day_start(from);
    while d <= today {
        let day =
            CacheDay { day: ctx.date_label(d), hit_ratio: None, cache_read: 0, cache_write: 0, input: 0, expiries: 0, rewritten_tokens: 0 };
        days.push((d, Sums::default(), day));
        d = ctx.day_shift(d, 1);
    }
    let (mut all, mut today_sums, mut week_sums) = (Sums::default(), Sums::default(), Sums::default());

    // Per session, from when to when each wake turn ran.
    let mut wakes: HashMap<String, Vec<(i64, i64)>> = HashMap::new();
    let mut events = conn.prepare(
        "SELECT w.session_id, w.ts, COALESCE((SELECT MIN(s.ts) FROM session_events s
             WHERE s.session_id = w.session_id AND s.event = 'Stop' AND s.ts BETWEEN w.ts AND w.ts + ?3), w.ts + ?3)
         FROM session_events w WHERE w.event = ?1 AND w.ts <= ?2",
    )?;
    let mut rows = events.query(params![KEEPALIVE_WAKE, ctx.now, KEEPALIVE_TURN_MS])?;
    while let Some(r) = rows.next()? {
        wakes.entry(r.get(0)?).or_default().push((r.get(1)?, r.get(2)?));
    }

    let mut stmt = conn.prepare(
        "SELECT session_id, project_id, ts, model, input, cache_read, cache_write_5m, cache_write_1h, is_sidechain, agent_id, agent_type
         FROM requests WHERE session_id IN (SELECT id FROM sessions WHERE last_at >= ?1) AND ts <= ?2 ORDER BY session_id, ts, id",
    )?;
    let mut rows = stmt.query(params![from, ctx.now])?;
    let mut session = String::new();
    let mut threads: HashMap<Option<String>, Thread> = HashMap::new();
    let mut last_side: Option<i64> = None;
    let mut found: Vec<Found> = Vec::new();
    while let Some(r) = rows.next()? {
        let sid: String = r.get(0)?;
        if sid != session {
            session = sid;
            threads.clear();
            last_side = None;
        }
        let ts: i64 = r.get(2)?;
        let (input, read, w5, w1h): (i64, i64, i64, i64) = (r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?);
        let side: bool = r.get(8)?;
        let writes = w5 + w1h;
        let key = if side { Some(r.get::<_, Option<String>>(9)?.unwrap_or_default()) } else { None };
        let anonymous = key.as_deref() == Some("");
        let thread = threads.entry(key).or_default();
        if ts >= from {
            all.add(read, writes, input);
            if ts >= today {
                today_sums.add(read, writes, input);
            }
            if ts >= week {
                week_sums.add(read, writes, input);
            }
            let i = days.partition_point(|(start, _, _)| *start <= ts).saturating_sub(1);
            let (_, sums, day) = &mut days[i];
            sums.add(read, writes, input);
            let ttl = if thread.one_hour.unwrap_or(!side) { CACHE_TTL_1H_MS } else { CACHE_TTL_5M_MS };
            let rewrote = writes >= EXPIRY_MIN_REWRITE_TOKENS
                && writes * 100 >= thread.cached * EXPIRY_MIN_REWRITE_PCT
                && read * 100 < thread.cached * EXPIRY_MAX_READ_PCT;
            if let Some(prev) = thread.last_ts.filter(|prev| !anonymous && rewrote && ts - prev > ttl) {
                let kind = if side {
                    ExpiryKind::Agent
                } else if last_side.is_some_and(|s| s > prev) {
                    ExpiryKind::MainWaiting
                } else {
                    ExpiryKind::MainIdle
                };
                let model: String = r.get(3)?;
                let written = prices.cost(&model, &TokenCounts { cache_write_5m: w5, cache_write_1h: w1h, ..Default::default() });
                let as_read = prices.cost(&model, &TokenCounts { cache_read: writes, ..Default::default() });
                day.expiries += 1;
                day.rewritten_tokens += writes;
                let away = ts - thread.last_own_ts.unwrap_or(prev);
                found.push(Found {
                    project_id: r.get(1)?,
                    preventable: kind == ExpiryKind::Agent || (ttl == CACHE_TTL_1H_MS && away <= LONGEST_HOLD_MS),
                    expiry: CacheExpiry {
                        ts,
                        session_id: session.clone(),
                        project: String::new(),
                        kind,
                        agent_type: r.get::<_, Option<String>>(10)?.filter(|a| !a.is_empty()),
                        gap_ms: ts - prev,
                        ttl_ms: ttl,
                        rewritten_tokens: writes,
                        cost_usd_estimate: written.zip(as_read).map(|(w, r)| w - r),
                    },
                });
            }
        }
        thread.last_ts = Some(ts);
        let woken = |(from, to): &(i64, i64)| (*from..=*to).contains(&ts);
        if side || !wakes.get(&session).is_some_and(|ws| ws.iter().any(woken)) {
            thread.last_own_ts = Some(ts);
        }
        thread.cached = read + writes;
        if w1h > 0 {
            thread.one_hour = Some(true);
        } else if w5 > 0 {
            thread.one_hour = Some(false);
        }
        if side {
            last_side = Some(ts);
        }
    }

    let expiries = KINDS
        .iter()
        .map(|kind| {
            let of: Vec<&CacheExpiry> = found.iter().map(|f| &f.expiry).filter(|e| e.kind == *kind).collect();
            let sessions: HashSet<&str> = of.iter().map(|e| e.session_id.as_str()).collect();
            ExpiryGroup {
                kind: *kind,
                count: of.len() as i64,
                sessions: sessions.len() as i64,
                rewritten_tokens: of.iter().map(|e| e.rewritten_tokens).sum(),
                cost_usd_estimate: of.iter().try_fold(0.0, |a, e| e.cost_usd_estimate.map(|c| a + c)),
                prevented_by: match kind {
                    ExpiryKind::MainWaiting => Some("session".into()),
                    ExpiryKind::Agent => Some("agents".into()),
                    ExpiryKind::MainIdle => Some("keep_warm".into()),
                },
                preventable: found.iter().filter(|f| f.expiry.kind == *kind && f.preventable).count() as i64,
            }
        })
        .collect();

    found.sort_by(|a, b| b.expiry.ts.cmp(&a.expiry.ts).then_with(|| a.expiry.session_id.cmp(&b.expiry.session_id)));
    found.truncate(RECENT_EXPIRIES);
    let mut label = conn.prepare(&format!("SELECT COALESCE({}, '') FROM projects p WHERE p.id = ?1", label_sql(redact)))?;
    let mut labels: HashMap<i64, String> = HashMap::new();
    let mut recent_expiries = Vec::with_capacity(found.len());
    for Found { project_id, mut expiry, .. } in found {
        expiry.project = match labels.get(&project_id) {
            Some(l) => l.clone(),
            None => {
                let l: String = label.query_row([project_id], |r| r.get(0)).optional()?.unwrap_or_default();
                labels.insert(project_id, l.clone());
                l
            }
        };
        recent_expiries.push(expiry);
    }

    Ok(CacheReport {
        generated_at: ctx.now,
        window_days: INSIGHTS_WINDOW_MS / DAY_MS,
        hit_ratio: all.ratio(),
        hit_ratio_today: today_sums.ratio(),
        hit_ratio_7d: week_sums.ratio(),
        daily: days
            .into_iter()
            .map(|(_, sums, mut day)| {
                day.hit_ratio = sums.ratio();
                day.cache_read = sums.read;
                day.cache_write = sums.write;
                day.input = sums.input;
                day
            })
            .collect(),
        expiries,
        recent_expiries,
    })
}
