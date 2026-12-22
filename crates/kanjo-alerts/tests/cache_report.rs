#![allow(clippy::unwrap_used)]

mod common;

use common::*;
use kanjo_alerts::cache_report;
use kanjo_core::api::{CacheReport, ExpiryKind};
use kanjo_core::model::{RequestRow, TokenCounts};
use kanjo_core::pricing::PriceTable;
use kanjo_core::testkit::TestStore;
use kanjo_core::time::DAY_MS;

fn req(pid: i64, session: &str, ts: i64, read: i64, w5: i64, w1h: i64) -> RequestRow {
    let mut r = row(pid, session, ts, 10, 50);
    r.tokens.cache_read = read;
    r.tokens.cache_write_5m = w5;
    r.tokens.cache_write_1h = w1h;
    r
}

fn agent(mut r: RequestRow, id: &str) -> RequestRow {
    r.is_sidechain = true;
    r.agent_id = Some(id.into());
    r.agent_type = Some("Explore".into());
    r
}

fn report(t: &TestStore) -> CacheReport {
    cache_report(&t.store, &ctx()).unwrap()
}

fn counts(r: &CacheReport) -> Vec<(ExpiryKind, i64)> {
    r.expiries.iter().map(|g| (g.kind, g.count)).collect()
}

fn only(r: &CacheReport, kind: ExpiryKind, n: i64) {
    let want: Vec<(ExpiryKind, i64)> =
        [ExpiryKind::MainWaiting, ExpiryKind::Agent, ExpiryKind::MainIdle].iter().map(|k| (*k, if *k == kind { n } else { 0 })).collect();
    assert_eq!(counts(r), want);
}

fn none(r: &CacheReport) {
    assert!(r.expiries.iter().all(|g| g.count == 0), "{:?}", counts(r));
}

#[test]
fn each_kind_is_told_apart() {
    let t = store();
    let p = t.project("shop");
    let s = NOW - DAY_MS;
    t.insert(&req(p, "s1", s, 0, 0, 30_000));
    t.insert(&agent(req(p, "s1", s + MIN, 0, 10_000, 0), "a1"));
    t.insert(&agent(req(p, "s1", s + 2 * MIN, 10_000, 500, 0), "a1"));
    t.insert(&agent(req(p, "s1", s + 8 * MIN, 0, 11_000, 0), "a1"));
    t.insert(&req(p, "s1", s + 70 * MIN, 0, 0, 31_000));
    t.insert(&req(p, "s1", s + 200 * MIN, 0, 0, 32_000));

    let r = report(&t);
    assert_eq!(counts(&r), vec![(ExpiryKind::MainWaiting, 1), (ExpiryKind::Agent, 1), (ExpiryKind::MainIdle, 1)]);
    let prevented: Vec<Option<&str>> = r.expiries.iter().map(|g| g.prevented_by.as_deref()).collect();
    assert_eq!(prevented, vec![Some("session"), Some("agents"), Some("keep_warm")]);
    assert_eq!(r.expiries.iter().map(|g| g.preventable).collect::<Vec<_>>(), vec![1, 1, 1]);
    let recent: Vec<(ExpiryKind, i64, i64, i64, Option<&str>)> =
        r.recent_expiries.iter().map(|e| (e.kind, e.gap_ms, e.ttl_ms, e.rewritten_tokens, e.agent_type.as_deref())).collect();
    assert_eq!(
        recent,
        vec![
            (ExpiryKind::MainIdle, 130 * MIN, HOUR, 32_000, None),
            (ExpiryKind::MainWaiting, 70 * MIN, HOUR, 31_000, None),
            (ExpiryKind::Agent, 6 * MIN, 5 * MIN, 11_000, Some("Explore")),
        ]
    );
    assert_eq!((r.expiries[0].sessions, r.expiries[0].rewritten_tokens), (1, 31_000));

    let prices = PriceTable::embedded();
    let w = prices.cost(MODEL, &TokenCounts { cache_write_1h: 31_000, ..Default::default() }).unwrap();
    let rd = prices.cost(MODEL, &TokenCounts { cache_read: 31_000, ..Default::default() }).unwrap();
    assert!((r.expiries[0].cost_usd_estimate.unwrap() - (w - rd)).abs() < 1e-12);
    let w = prices.cost(MODEL, &TokenCounts { cache_write_5m: 11_000, ..Default::default() }).unwrap();
    let rd = prices.cost(MODEL, &TokenCounts { cache_read: 11_000, ..Default::default() }).unwrap();
    assert!((r.expiries[1].cost_usd_estimate.unwrap() - (w - rd)).abs() < 1e-12);

    let day = r.daily.iter().find(|d| d.day == ctx().date_label(s)).unwrap();
    assert_eq!(day.expiries + r.daily.iter().filter(|d| d.day != day.day).map(|d| d.expiries).sum::<i64>(), 3);
    assert_eq!(r.daily.iter().map(|d| d.cache_write).sum::<i64>(), 30_000 + 10_000 + 500 + 11_000 + 31_000 + 32_000);
}

#[test]
fn ttl_class_follows_the_latest_cache_write() {
    let t = store();
    let p = t.project("shop");
    let s = NOW - DAY_MS;
    t.insert(&req(p, "s1", s, 0, 20_000, 0));
    t.insert(&req(p, "s1", s + 10 * MIN, 0, 21_000, 0));
    t.insert(&req(p, "s1", s + 11 * MIN, 21_000, 0, 500));
    t.insert(&req(p, "s1", s + 30 * MIN, 0, 22_000, 0));
    let r = report(&t);
    only(&r, ExpiryKind::MainIdle, 1);
    assert_eq!((r.recent_expiries[0].ts, r.recent_expiries[0].ttl_ms), (s + 10 * MIN, 5 * MIN), "a 1-hour write lifts the TTL");
}

#[test]
fn time_away_counts_from_the_last_request_no_wake_caused() {
    let t = store();
    let p = t.project("shop");
    let s = NOW - 2 * DAY_MS;
    let event = |session: &str, ts: i64, event: &str| {
        let sql = "INSERT INTO session_events (ts, session_id, event) VALUES (?1, ?2, ?3)";
        t.store.write(|c| Ok(c.execute(sql, (ts, session, event))?)).unwrap();
    };
    for (session, back) in [("within", 11 * HOUR), ("beyond", 13 * HOUR), ("used-between", 13 * HOUR)] {
        t.insert(&req(p, session, s, 0, 0, 30_000));
        for n in 1..=4 {
            let wake = s + n * 50 * MIN;
            event(session, wake, "KeepaliveWake");
            t.insert(&req(p, session, wake + 10_000, 30_000, 0, 100));
            event(session, wake + 20_000, "Stop");
        }
        if session == "used-between" {
            t.insert(&req(p, session, s + 202 * MIN, 30_000, 0, 100));
        }
        t.insert(&req(p, session, s + back, 0, 0, 30_000));
    }
    let r = report(&t);
    only(&r, ExpiryKind::MainIdle, 3);
    assert_eq!(r.expiries[2].preventable, 2);
}

#[test]
fn the_session_part_prevents_only_expiries_of_a_one_hour_cache() {
    let t = store();
    let p = t.project("shop");
    let s = NOW - DAY_MS;
    for (session, gap, w5, w1h) in [("hour", 2 * HOUR, 0, 30_000), ("five-minutes", 10 * MIN, 30_000, 0)] {
        t.insert(&req(p, session, s, 0, w5, w1h));
        t.insert(&agent(req(p, session, s + 5 * MIN, 0, 2_000, 0), "a1"));
        t.insert(&req(p, session, s + gap, 0, w5, w1h));
    }
    let r = report(&t);
    only(&r, ExpiryKind::MainWaiting, 2);
    assert_eq!(r.expiries[0].preventable, 1);
}

#[test]
fn keep_warm_prevents_idle_expiries_of_a_one_hour_cache_within_its_longest_hold() {
    let t = store();
    let p = t.project("shop");
    let s = NOW - DAY_MS;
    for (session, gap, w5, w1h) in
        [("at-limit", 12 * HOUR, 0, 30_000), ("too-long", 12 * HOUR + 1, 0, 30_000), ("five-minutes", 10 * MIN, 30_000, 0)]
    {
        t.insert(&req(p, session, s, 0, w5, w1h));
        t.insert(&req(p, session, s + gap, 0, w5, w1h));
    }
    let r = report(&t);
    only(&r, ExpiryKind::MainIdle, 3);
    assert_eq!((r.expiries[2].preventable, r.expiries[2].prevented_by.as_deref()), (1, Some("keep_warm")));
}

#[test]
fn a_gap_just_under_the_ttl_is_no_expiry() {
    for (gap, n) in [(5 * MIN, 0), (5 * MIN + 1, 1)] {
        let t = store();
        let p = t.project("shop");
        let s = NOW - DAY_MS;
        t.insert(&agent(req(p, "s1", s, 0, 10_000, 0), "a1"));
        t.insert(&agent(req(p, "s1", s + gap, 0, 10_000, 0), "a1"));
        only(&report(&t), ExpiryKind::Agent, n);
    }
    for (gap, n) in [(HOUR, 0), (HOUR + 1, 1)] {
        let t = store();
        let p = t.project("shop");
        t.insert(&req(p, "s1", NOW - DAY_MS, 0, 0, 10_000));
        t.insert(&req(p, "s1", NOW - DAY_MS + gap, 0, 0, 10_000));
        only(&report(&t), ExpiryKind::MainIdle, n);
    }
}

#[test]
fn small_rewrites_and_read_heavy_requests_are_ignored() {
    let t = store();
    let p = t.project("shop");
    let s = NOW - DAY_MS;
    t.insert(&req(p, "s1", s, 0, 0, 999));
    t.insert(&req(p, "s1", s + 2 * HOUR, 0, 0, 999));
    t.insert(&req(p, "s2", s, 0, 0, 40_000));
    t.insert(&req(p, "s2", s + 2 * HOUR, 40_000, 0, 2_000));
    t.insert(&req(p, "s3", s, 10_000, 0, 30_000));
    t.insert(&req(p, "s3", s + 2 * HOUR, 20_000, 0, 20_000));
    t.insert(&req(p, "s4", s, 10_000, 0, 30_000));
    t.insert(&req(p, "s4", s + 2 * HOUR, 19_999, 0, 20_000));
    let r = report(&t);
    only(&r, ExpiryKind::MainIdle, 1);
    assert_eq!(r.recent_expiries[0].session_id, "s4", "a read just under half the previous context still counts");
}

#[test]
fn a_shared_prefix_still_read_does_not_hide_a_rewrite() {
    let t = store();
    let p = t.project("shop");
    let s = NOW - DAY_MS;
    t.insert(&req(p, "s1", s, 0, 0, 20_000));
    t.insert(&req(p, "s1", s + 10 * MIN, 18_000, 0, 62_000));
    t.insert(&req(p, "s1", s + 3 * HOUR, 18_000, 0, 63_000));
    let r = report(&t);
    only(&r, ExpiryKind::MainIdle, 1);
    assert_eq!((r.recent_expiries[0].gap_ms, r.recent_expiries[0].rewritten_tokens), (170 * MIN, 63_000));
}

#[test]
fn a_compaction_after_a_long_gap_is_no_expiry() {
    let t = store();
    let p = t.project("shop");
    let s = NOW - DAY_MS;
    t.insert(&req(p, "s1", s, 120_000, 0, 2_000));
    t.insert(&req(p, "s1", s + 3 * HOUR, 0, 0, 9_000));
    none(&report(&t));
}

#[test]
fn new_input_on_a_context_read_in_full_is_no_expiry() {
    let t = store();
    let p = t.project("shop");
    let s = NOW - DAY_MS;
    t.insert(&req(p, "s1", s, 0, 0, 30_000));
    t.insert(&req(p, "s1", s + 3 * HOUR, 30_000, 0, 45_000));
    none(&report(&t));
}

#[test]
fn the_previous_request_may_lie_before_the_window() {
    let t = store();
    let p = t.project("shop");
    let edge = NOW - 30 * DAY_MS;
    t.insert(&req(p, "s1", edge - HOUR, 0, 0, 30_000));
    t.insert(&req(p, "s1", edge + HOUR, 0, 0, 30_000));
    t.insert(&req(p, "s2", edge - 3 * HOUR, 0, 0, 30_000));
    t.insert(&req(p, "s2", edge - HOUR, 0, 0, 30_000));
    t.insert(&req(p, "s2", edge + 10 * MIN, 30_000, 0, 100));
    let r = report(&t);
    only(&r, ExpiryKind::MainIdle, 1);
    assert_eq!((r.recent_expiries[0].session_id.as_str(), r.recent_expiries[0].gap_ms), ("s1", 2 * HOUR));
    assert_eq!(r.daily.iter().map(|d| d.cache_write).sum::<i64>(), 30_000 + 100, "only rows inside the window are summed");
}

#[test]
fn interleaved_agents_keep_their_own_gaps() {
    let t = store();
    let p = t.project("shop");
    let s = NOW - DAY_MS;
    t.insert(&req(p, "s1", s, 0, 0, 30_000));
    t.insert(&agent(req(p, "s1", s + 10_000, 0, 8_000, 0), "busy"));
    t.insert(&agent(req(p, "s1", s + 20_000, 0, 8_000, 0), "idle"));
    for i in 1..=10 {
        t.insert(&agent(req(p, "s1", s + 20_000 + i * MIN, 8_000, 1_500, 0), "busy"));
        t.insert(&req(p, "s1", s + i * 4 * MIN, 30_000, 0, 1_500));
    }
    t.insert(&agent(req(p, "s1", s + 20_000 + 7 * MIN, 0, 9_000, 0), "idle"));
    let r = report(&t);
    only(&r, ExpiryKind::Agent, 1);
    assert_eq!(r.recent_expiries[0].gap_ms, 7 * MIN);
}

#[test]
fn agents_without_an_id_are_never_expiries() {
    let t = store();
    let p = t.project("shop");
    let s = NOW - DAY_MS;
    let mut a = agent(req(p, "s1", s, 30_000, 10_000, 0), "a");
    a.agent_id = None;
    let mut b = agent(req(p, "s1", s + 6 * MIN, 0, 30_000, 0), "b");
    b.agent_id = None;
    t.insert(&a);
    t.insert(&b);
    none(&report(&t));
}

#[test]
fn agent_traffic_turns_a_main_gap_into_waiting() {
    let t = store();
    let p = t.project("shop");
    let s = NOW - DAY_MS;
    t.insert(&req(p, "s1", s, 0, 0, 30_000));
    for i in 1..=40 {
        t.insert(&agent(req(p, "s1", s + i * 2 * MIN, 8_000, 2_000, 0), "a1"));
    }
    t.insert(&req(p, "s1", s + 90 * MIN, 0, 0, 31_000));
    let r = report(&t);
    only(&r, ExpiryKind::MainWaiting, 1);
    assert_eq!(r.recent_expiries[0].gap_ms, 90 * MIN, "agent requests do not shorten the main gap");
}

#[test]
fn an_unpriced_model_has_no_cost() {
    let t = store();
    let p = t.project("shop");
    let s = NOW - DAY_MS;
    for (session, model) in [("s1", "claude-unknown-9"), ("s2", MODEL)] {
        for ts in [s, s + 2 * HOUR] {
            let mut r = req(p, session, ts, 0, 0, 20_000);
            r.model = model.into();
            t.insert(&r);
        }
    }
    let mut a1 = agent(req(p, "s2", s, 0, 9_000, 0), "a1");
    a1.model = MODEL.into();
    t.insert(&a1);
    t.insert(&agent(req(p, "s2", s + HOUR, 0, 9_000, 0), "a1"));
    let r = report(&t);
    assert_eq!(counts(&r), vec![(ExpiryKind::MainWaiting, 1), (ExpiryKind::Agent, 1), (ExpiryKind::MainIdle, 1)]);
    assert_eq!(r.expiries[2].cost_usd_estimate, None, "one unpriced expiry makes its group unknown");
    assert!(r.expiries[0].cost_usd_estimate.unwrap() > 0.0 && r.expiries[1].cost_usd_estimate.unwrap() > 0.0);
    let unpriced = r.recent_expiries.iter().find(|e| e.session_id == "s1").unwrap();
    assert_eq!(unpriced.cost_usd_estimate, None);
}

#[test]
fn project_labels_follow_redaction() {
    let t = store();
    let p = t.project("shop");
    t.insert(&req(p, "s1", NOW - DAY_MS, 0, 0, 20_000));
    t.insert(&req(p, "s1", NOW - DAY_MS + 2 * HOUR, 0, 0, 20_000));
    assert_eq!(report(&t).recent_expiries[0].project, "shop");
    configure(&t, |s| s.privacy.redact_paths = true);
    let alias = t.store.read(|c| kanjo_core::store::write::project_alias(c, "shop")).unwrap();
    assert_ne!(alias, "shop");
    assert_eq!(report(&t).recent_expiries[0].project, alias);
}

#[test]
fn ratios_cover_today_the_week_and_the_window() {
    let t = store();
    let p = t.project("shop");
    t.insert(&req(p, "s1", NOW - 20 * DAY_MS, 0, 0, 1_000));
    t.insert(&req(p, "s2", NOW - 3 * DAY_MS, 1_000, 0, 990));
    t.insert(&req(p, "s3", NOW - HOUR, 3_000, 0, 990));
    let r = report(&t);
    assert_eq!(r.window_days, 30);
    let ratio = |read: f64, total: f64| Some(read / total);
    assert_eq!(r.hit_ratio_today, ratio(3_000.0, 4_000.0));
    assert_eq!(r.hit_ratio_7d, ratio(4_000.0, 6_000.0));
    assert_eq!(r.hit_ratio, ratio(4_000.0, 7_010.0));
    assert_eq!(r.daily.last().unwrap().day, ctx().date_label(NOW));
    assert!(r.daily.len() == 31 && r.daily.windows(2).all(|w| w[0].day < w[1].day));
    none(&r);
    assert!(r.expiries.iter().all(|g| g.cost_usd_estimate == Some(0.0) && g.sessions == 0));
}
