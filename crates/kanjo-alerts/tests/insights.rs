#![allow(clippy::unwrap_used)]

mod common;

use common::*;
use kanjo_alerts::insights;
use kanjo_core::api::{AnomalyKind, Confidence};
use kanjo_core::model::TokenCounts;
use kanjo_core::time::DAY_MS;

#[test]
fn cache_ratios_causes_and_breakers() {
    let t = store();
    let shop = t.project("shop");
    let blog = t.project("blog");
    let mut a = row(shop, "s1", NOW - 2 * DAY_MS, 0, 0);
    a.tokens = TokenCounts { input: 1000, output: 10, cache_read: 6000, cache_write_5m: 3000, cache_write_1h: 0 };
    t.insert(&a);
    let mut b = row(blog, "s2", NOW - 2 * DAY_MS, 0, 0);
    b.tokens = TokenCounts { input: 1000, output: 10, cache_read: 1000, ..Default::default() };
    t.insert(&b);
    let old = row(shop, "s0", NOW - 40 * DAY_MS, 50_000, 0);
    t.insert(&old);

    let t1 = NOW - DAY_MS;
    sql(
        &t,
        &format!(
            "INSERT INTO cache_misses (session_id, ts, causes) VALUES
               ('s1', {t1}, '[\"tools_changed\"]'),
               ('s1', {}, '[\"tools_changed\",\"system_changed\"]'),
               ('s2', {}, '[\"model_changed\"]'),
               ('s1', {}, '[\"tools_changed\"]');
             INSERT INTO config_changes (ts, kind, target, project_id, fingerprint) VALUES
               ({}, 'settings', 'project settings', {shop}, 'f1'),
               ({}, 'claude_md', 'user CLAUDE.md', NULL, 'f2'),
               ({}, 'plugins', 'project plugins', {blog}, 'f3'),
               ({}, 'tools', 'another-session', {shop}, 'f4');",
            t1 + 40 * MIN,
            t1 + 50 * MIN,
            NOW - 40 * DAY_MS,
            t1 - 10 * MIN,
            t1 + 35 * MIN,
            t1 - 5 * MIN,
            t1 - 3 * MIN,
        ),
    );

    let i = insights(&t.store, &ctx()).unwrap();
    let c = &i.cache;
    assert!((c.hit_ratio.unwrap() - 7000.0 / 12000.0).abs() < 1e-12);
    let rows: Vec<(&str, Option<f64>, i64, i64, i64)> =
        c.by_project.iter().map(|r| (r.label.as_str(), r.hit_ratio, r.cache_read, r.cache_write, r.input)).collect();
    assert_eq!(rows, vec![("shop", Some(0.6), 6000, 3000, 1000), ("blog", Some(0.5), 1000, 0, 1000)]);

    let causes: Vec<(&str, i64)> = c.miss_causes.iter().map(|m| (m.cause.as_str(), m.count)).collect();
    assert_eq!(causes, vec![("tools_changed", 2), ("model_changed", 1), ("system_changed", 1)]);

    let recent: Vec<(&str, &str, i64, Vec<&str>)> = c
        .recent_misses
        .iter()
        .map(|m| (m.session_id.as_str(), m.project.as_str(), m.ts, m.correlated_changes.iter().map(|ch| ch.target.as_str()).collect()))
        .collect();
    assert_eq!(
        recent,
        vec![
            ("s2", "blog", t1 + 50 * MIN, vec!["user CLAUDE.md"]),
            ("s1", "shop", t1 + 40 * MIN, vec!["user CLAUDE.md"]),
            ("s1", "shop", t1, vec!["project settings"]),
        ]
    );

    let breakers: Vec<(&str, i64, i64)> =
        c.breakers.iter().map(|b| (b.change.target.as_str(), b.misses_after, b.sessions_affected)).collect();
    assert_eq!(breakers, vec![("user CLAUDE.md", 2, 2), ("project settings", 1, 1)]);
}

#[test]
fn model_mix_reprices_subagents_and_short_turns() {
    let t = store();
    let p = t.project("shop");
    for _ in 0..10 {
        let mut r = row(p, "s1", NOW - DAY_MS, 1_000_000, 100_000);
        r.is_sidechain = true;
        r.agent_type = Some("Explore".into());
        t.insert(&r);
    }
    let mut small = row(p, "s1", NOW - DAY_MS, 100_000, 100);
    small.is_sidechain = true;
    small.agent_type = Some("Plan".into());
    t.insert(&small);
    for _ in 0..20 {
        t.insert(&row(p, "s1", NOW - DAY_MS, 500_000, 200));
    }
    for _ in 0..5 {
        t.insert(&row(p, "s1", NOW - DAY_MS, 500_000, 5_000));
    }
    let mut sonnet = row(p, "s1", NOW - DAY_MS, 5_000_000, 100_000);
    sonnet.model = "claude-sonnet-5-5".into();
    sonnet.agent_type = Some("Explore".into());
    t.insert(&sonnet);

    let mix = insights(&t.store, &ctx()).unwrap().model_mix;
    assert_eq!(mix.len(), 2, "{mix:?}");
    let s = &mix[0];
    assert_eq!(
        (s.code.as_str(), s.from_model.as_str(), s.to_model.as_str(), s.scope.as_str(), s.affected_requests),
        ("subagents_to_haiku", "claude-opus-5-5", "claude-haiku-5-5", "Explore", 10)
    );
    assert!((s.current_usd - 60.0).abs() < 1e-6 && (s.projected_usd - 1.5).abs() < 1e-6, "{s:?}");
    assert!((s.saving_usd - 58.5).abs() < 1e-6);
    assert_eq!(s.confidence, Confidence::Estimate);
    let s = &mix[1];
    assert_eq!(
        (s.code.as_str(), s.to_model.as_str(), s.scope.as_str(), s.affected_requests),
        ("short_turns_to_sonnet", "claude-sonnet-5-6", "main", 20)
    );
    assert!((s.current_usd - 40.08).abs() < 1e-6 && (s.saving_usd - 20.04).abs() < 1e-6, "{s:?}");
}

#[test]
fn context_warnings_and_anomalies_over_thirty_days() {
    let t = store();
    let p = t.project("shop");
    for d in 7..=20 {
        spend(&t, p, &format!("day-{d}"), NOW - d * DAY_MS, 5.0);
    }
    spend(&t, p, "pricey", NOW - 5 * DAY_MS, 40.0);
    for i in 0..70 {
        t.insert(&row(p, "loop", NOW - 3 * DAY_MS + i * 20_000, 1000, 0));
    }
    status(&t, "loop", NOW - 3 * DAY_MS + HOUR, &[("lines_added", "0"), ("lines_removed", "0")]);
    status(&t, "day-7", NOW - HOUR, &[("ctx_used_pct", "92"), ("ctx_size", "200000")]);
    status(&t, "day-8", NOW - HOUR, &[("ctx_used_pct", "50")]);

    let i = insights(&t.store, &ctx()).unwrap();
    let warnings: Vec<(&str, &str, f64)> =
        i.context_warnings.iter().map(|w| (w.session_id.as_str(), w.project.as_str(), w.ctx_used_pct)).collect();
    assert_eq!(warnings, vec![("day-7", "shop", 92.0)]);

    let found: Vec<(AnomalyKind, Option<&str>, f64, f64)> =
        i.anomalies.iter().map(|a| (a.kind, a.session_id.as_deref(), a.value, a.baseline)).collect();
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(found.contains(&(AnomalyKind::AgentLoop, Some("loop"), 70.0, 60.0)));
    let spike = i.anomalies.iter().find(|a| a.kind == AnomalyKind::CostSpike).unwrap();
    assert_eq!(spike.ts, ctx().day_start(NOW - 5 * DAY_MS));
    assert!((spike.value - 40.0).abs() < 1e-9 && (spike.baseline - 5.0).abs() < 1e-9);
    let runaway = i.anomalies.iter().find(|a| a.kind == AnomalyKind::RunawaySession).unwrap();
    assert_eq!(runaway.session_id.as_deref(), Some("pricey"));
    assert!((runaway.baseline - 5.0).abs() < 1e-9);
}

fn event(t: &kanjo_core::testkit::TestStore, session: &str, ts: i64, event: &str) {
    sql(t, &format!("INSERT INTO session_events (ts, session_id, event) VALUES ({ts}, '{session}', '{event}')"));
}

fn cached(pid: i64, session: &str, ts: i64, read: i64, write: i64) -> kanjo_core::model::RequestRow {
    let mut r = row(pid, session, ts, 5, 10);
    r.tokens.cache_read = read;
    r.tokens.cache_write_1h = write;
    r
}

#[test]
fn keepalive_is_zero_without_events() {
    let t = store();
    t.insert(&row(t.project("shop"), "s1", NOW - DAY_MS, 1000, 10));
    let k = insights(&t.store, &ctx()).unwrap().cache.keepalive;
    assert_eq!((k.wakes, k.confirmed, k.needed, k.turn_tokens, k.saved_tokens_estimate, k.agents_instructed), (0, 0, 0, 0, 0, 0));
    assert_eq!((k.turn_cost_usd, k.saved_usd_estimate, k.last_wake_at), (Some(0.0), Some(0.0), None));
}

#[test]
fn keepalive_counts_confirmed_and_needed_wakes() {
    let t = store();
    let p = t.project("shop");
    let prices = kanjo_core::pricing::PriceTable::embedded();

    let w1 = NOW - 2 * DAY_MS;
    t.insert(&cached(p, "needed", w1 - 55 * MIN, 0, 40_000));
    let mut side = cached(p, "needed", w1 + 5_000, 0, 9_000);
    side.is_sidechain = true;
    t.insert(&side);
    let keep = cached(p, "needed", w1 + 20_000, 50_000, 100);
    t.insert(&keep);
    t.insert(&cached(p, "needed", w1 + 30 * MIN, 50_000, 200));
    event(&t, "needed", w1, "KeepaliveWake");

    let w2 = NOW - DAY_MS;
    t.insert(&cached(p, "silent", w2 - 55 * MIN, 0, 30_000));
    t.insert(&cached(p, "silent", w2 + 6 * MIN, 30_000, 100));
    event(&t, "silent", w2, "KeepaliveWake");

    let w3 = NOW - 3 * HOUR;
    t.insert(&cached(p, "early", w3 - 10 * MIN, 0, 20_000));
    let quick = cached(p, "early", w3 + 10_000, 20_000, 50);
    t.insert(&quick);
    t.insert(&cached(p, "early", w3 + 20 * MIN, 20_000, 50));
    let mut late_side = cached(p, "early", w3 + 55 * MIN, 0, 5_000);
    late_side.is_sidechain = true;
    t.insert(&late_side);
    event(&t, "early", w3, "KeepaliveWake");

    let w4 = NOW - 5 * DAY_MS;
    t.insert(&cached(p, "resumed", w4 - 55 * MIN, 0, 30_000));
    let resumed = cached(p, "resumed", w4 + 10_000, 30_000, 100);
    t.insert(&resumed);
    t.insert(&cached(p, "resumed", w4 + 20 * HOUR, 0, 30_000));
    event(&t, "resumed", w4, "KeepaliveWake");

    event(&t, "old", NOW - 40 * DAY_MS, "KeepaliveWake");
    event(&t, "needed", w1 + MIN, "KeepaliveAgent");
    event(&t, "early", w3 + MIN, "KeepaliveAgent");
    event(&t, "old", NOW - 40 * DAY_MS, "KeepaliveAgent");

    let k = insights(&t.store, &ctx()).unwrap().cache.keepalive;
    assert_eq!((k.wakes, k.confirmed, k.needed, k.agents_instructed, k.last_wake_at), (4, 3, 1, 2, Some(w3)));
    assert_eq!(k.turn_tokens, keep.tokens.total() + quick.tokens.total() + resumed.tokens.total());
    let cost = [&keep, &quick, &resumed].iter().map(|r| prices.cost(MODEL, &r.tokens).unwrap()).sum::<f64>();
    assert!((k.turn_cost_usd.unwrap() - cost).abs() < 1e-12, "{k:?}");
    assert_eq!(k.saved_tokens_estimate, 50_000);
    let saved = prices.cost(MODEL, &TokenCounts { cache_write_1h: 50_000, ..Default::default() }).unwrap()
        - prices.cost(MODEL, &TokenCounts { cache_read: 50_000, ..Default::default() }).unwrap();
    assert!(saved > 0.0 && (k.saved_usd_estimate.unwrap() - saved).abs() < 1e-12, "{k:?}");
}

#[test]
fn keepalive_chain_is_needed_only_when_it_reaches_an_ordinary_request() {
    let t = store();
    let p = t.project("shop");
    let w = NOW - DAY_MS;
    for (session, resumed) in [("used", true), ("idle", false)] {
        t.insert(&cached(p, session, w - 55 * MIN, 0, 40_000));
        for wake in [w, w + 55 * MIN, w + 110 * MIN] {
            t.insert(&cached(p, session, wake + 10_000, 40_000, 100));
            event(&t, session, wake, "KeepaliveWake");
        }
        if resumed {
            t.insert(&cached(p, session, w + 140 * MIN, 40_000, 100));
        }
    }
    let k = insights(&t.store, &ctx()).unwrap().cache.keepalive;
    assert_eq!((k.wakes, k.confirmed, k.needed, k.saved_tokens_estimate), (6, 6, 3, 40_000), "a chain spares one rewrite");
}

#[test]
fn keepalive_chain_of_an_idle_session_is_needed_only_when_someone_came_back() {
    let wakes = 7;
    // Return time after the last wake turn, requests per wake turn -> needed wakes, tokens spared.
    let cases = [
        (Some(30 * MIN), 1, 7, 40_600),
        (Some(8 * MIN), 1, 6, 40_500),
        (Some(30 * MIN), 2, 7, 40_600),
        (Some(61 * MIN), 1, 0, 0),
        (None, 1, 0, 0),
        (None, 2, 0, 0),
    ];
    for (back, per_turn, needed, saved) in cases {
        let t = store();
        let p = t.project("shop");
        let start = NOW - DAY_MS;
        t.insert(&cached(p, "s1", start, 0, 40_000));
        let mut last = start;
        for n in 0..wakes {
            let wake = last + 50 * MIN;
            event(&t, "s1", wake, "KeepaliveWake");
            for i in 1..=per_turn {
                last = wake + i * 10_000;
                t.insert(&cached(p, "s1", last, 40_000 + n * 100, 100));
            }
        }
        if let Some(gap) = back {
            t.insert(&cached(p, "s1", last + gap, 40_700, 100));
        }
        let k = insights(&t.store, &ctx()).unwrap().cache.keepalive;
        let got = (k.wakes, k.confirmed, k.needed, k.saved_tokens_estimate);
        assert_eq!(got, (wakes, wakes, needed, saved), "back {back:?}, {per_turn} per turn");
    }
}

#[test]
fn a_return_right_after_a_wake_turn_is_told_apart_from_that_turn_by_its_stop() {
    // Requests after the last ordinary one at 0:00, with a wake at 50:00 whose turn stops at 50:20.
    for (requests, needed) in [(vec![52, 61], 0), (vec![62], 1)] {
        let t = store();
        let p = t.project("shop");
        let start = NOW - DAY_MS;
        t.insert(&cached(p, "s1", start, 0, 40_000));
        event(&t, "s1", start + 50 * MIN, "KeepaliveWake");
        t.insert(&cached(p, "s1", start + 50 * MIN + 10_000, 40_000, 100));
        event(&t, "s1", start + 50 * MIN + 20_000, "Stop");
        for m in &requests {
            t.insert(&cached(p, "s1", start + m * MIN, 40_000, 100));
        }
        assert_eq!(insights(&t.store, &ctx()).unwrap().cache.keepalive.needed, needed, "{requests:?}");
    }
    let t = store();
    let p = t.project("shop");
    let start = NOW - DAY_MS;
    t.insert(&cached(p, "s1", start, 0, 40_000));
    for wake in [start + 50 * MIN, start + 100 * MIN] {
        event(&t, "s1", wake, "KeepaliveWake");
        t.insert(&cached(p, "s1", wake + 10_000, 40_000, 100));
        event(&t, "s1", wake + 20_000, "Stop");
    }
    t.insert(&cached(p, "s1", start + 102 * MIN, 40_000, 100));
    assert_eq!(insights(&t.store, &ctx()).unwrap().cache.keepalive.needed, 1, "back two minutes after the last wake");
}

#[test]
fn keepalive_of_an_unpriced_model_has_no_cost() {
    let t = store();
    let p = t.project("shop");
    let w = NOW - DAY_MS;
    for (ts, read, write) in [(w - 55 * MIN, 0, 40_000), (w + 20_000, 40_000, 100), (w + 30 * MIN, 40_000, 100)] {
        let mut r = cached(p, "s1", ts, read, write);
        r.model = "claude-unknown-9".into();
        t.insert(&r);
    }
    event(&t, "s1", w, "KeepaliveWake");
    let k = insights(&t.store, &ctx()).unwrap().cache.keepalive;
    assert_eq!((k.wakes, k.confirmed, k.needed, k.saved_tokens_estimate), (1, 1, 1, 40_000));
    assert_eq!((k.turn_cost_usd, k.saved_usd_estimate), (None, None));
}
