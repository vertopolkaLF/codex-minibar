use std::collections::{BTreeMap, BTreeSet};

use chrono::{Duration, Local, SecondsFormat};
use codex_minibar::{
    platform::{local_time, paths},
    providers::{instances::ProviderId, registry::ProviderKind},
    quota::limits::ProviderLimits,
    store,
    usage::{DailyTokenUsage, TokenUsage, overview::*},
};

fn assert_breakdown_row_eq(left: &BreakdownRow, right: &BreakdownRow) {
    assert_eq!(left.label, right.label);
    assert_eq!(left.weekday, right.weekday);
    assert_eq!(left.provider, right.provider);
    assert_eq!(left.cost_microusd, right.cost_microusd);
    assert_eq!(left.tokens, right.tokens);
    assert_eq!(left.requests, right.requests);
    assert_eq!(left.priced_requests, right.priced_requests);
    assert_eq!(left.share.to_bits(), right.share.to_bits());
    assert_eq!(left.by_provider, right.by_provider);
    assert_eq!(left.unknown, right.unknown);
    assert_eq!(left.path, right.path);
}

fn assert_snapshot_eq(left: &OverviewSnapshot, right: &OverviewSnapshot) {
    assert_eq!(left.start_date, right.start_date);
    assert_eq!(left.end_date, right.end_date);
    assert_eq!(left.hourly, right.hourly);
    assert_eq!(left.total_sessions, right.total_sessions);
    assert_eq!(left.totals, right.totals);
    assert_eq!(left.providers.len(), right.providers.len());
    for (l, r) in left.providers.iter().zip(&right.providers) {
        assert_eq!(l.provider, r.provider);
        assert_eq!(l.sessions, r.sessions);
        assert_eq!(l.usage, r.usage);
        assert_eq!(l.share_cost.to_bits(), r.share_cost.to_bits());
        assert_eq!(l.share_tokens.to_bits(), r.share_tokens.to_bits());
        assert_eq!(l.excluded, r.excluded);
    }
    assert_eq!(left.daily_series.len(), right.daily_series.len());
    for (l, r) in left.daily_series.iter().zip(&right.daily_series) {
        assert_eq!(l.at, r.at);
        assert_eq!(l.date, r.date);
        assert_eq!(l.by_provider, r.by_provider);
        assert_eq!(l.total, r.total);
    }
    assert_eq!(left.model_rows.len(), right.model_rows.len());
    for (l, r) in left.model_rows.iter().zip(&right.model_rows) {
        assert_breakdown_row_eq(l, r);
    }
    assert_eq!(left.project_rows.len(), right.project_rows.len());
    for (l, r) in left.project_rows.iter().zip(&right.project_rows) {
        assert_breakdown_row_eq(l, r);
    }
    assert_eq!(left.day_rows.len(), right.day_rows.len());
    for (l, r) in left.day_rows.iter().zip(&right.day_rows) {
        assert_breakdown_row_eq(l, r);
    }
}

#[test]
fn dual_metric_overview_matches_single_metric_across_ranges_and_filters() {
    // Isolate the process-global store in a fresh temp directory.
    let Some(root) = std::env::var_os("MINIBAR_OVERVIEW_TEST_ROOT") else {
        let dir = tempfile::tempdir().unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        for key in [
            "TMP",
            "TEMP",
            "TMPDIR",
            "CODEX_HOME",
            "MINIBAR_OVERVIEW_TEST_ROOT",
        ] {
            child.env(key, dir.path());
        }
        assert!(
            child
                .env("MINIBAR_FAKE_PROVIDERS", "1")
                .args([
                    "--exact",
                    "dual_metric_overview_matches_single_metric_across_ranges_and_filters"
                ])
                .status()
                .unwrap()
                .success()
        );
        return;
    };

    let path = paths::store_db().unwrap();
    assert!(paths::fake_sandbox() && path.starts_with(&root) && !path.exists());
    let _store = store::shared().unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();

    let codex = ProviderId::primary(ProviderKind::Codex);
    let claude = ProviderId::primary(ProviderKind::Claude);
    let cursor = ProviderId::primary(ProviderKind::Cursor);
    let enabled = [codex, claude, cursor];

    let now = Local::now();
    let today = now.date_naive();
    let yesterday = today - Duration::days(1);
    let current_hour = local_time::truncate_hour(now);

    // 1. In-memory limits fallback before any store rows exist.
    let mut limits = ProviderLimits::default();
    limits.get_mut(cursor).usage.daily.push(DailyTokenUsage {
        date: today,
        usage: TokenUsage {
            input_tokens: 1200,
            output_tokens: 300,
            requests: 2,
            estimated_cost_microusd: 450_000,
            priced_requests: 2,
            ..Default::default()
        },
    });
    for range in [
        OverviewRange::Past24h,
        OverviewRange::SevenDays,
        OverviewRange::ThirtyDays,
        OverviewRange::NinetyDays,
    ] {
        let pair = build_overview_snapshots(&limits, &enabled, range);
        let single_cost = build_overview_snapshot(&limits, &enabled, OverviewMetric::Cost, range);
        let single_tokens =
            build_overview_snapshot(&limits, &enabled, OverviewMetric::Tokens, range);
        assert_snapshot_eq(&pair.cost, &single_cost);
        assert_snapshot_eq(&pair.tokens, &single_tokens);
    }

    // 2. Populate realistic multi-provider SQLite rows: tied models, tied
    //    projects, under-threshold projects, unknown project, hourly zero-cost
    //    buckets, and multiple days.
    db.execute_batch(
        "UPDATE meta SET value=json_set(value,'$.ready',json('true')) WHERE key='codex.accounts.v1';
         INSERT INTO codex_names VALUES
           (1, 'unattributed'),
           (2, 'gpt-5-alpha'),
           (3, 'gpt-5-beta'),
           (4, 'gpt-5-gamma'),
           (5, 'session-1'),
           (6, 'session-2');",
    )
    .unwrap();
    let ts_now_ms = (current_hour - Duration::hours(1)).timestamp_millis();
    let ts_unpriced_ms = (current_hour - Duration::hours(3)).timestamp_millis();
    // Codex events: tied cost on alpha & beta, tied tokens on alpha & gamma, plus an unpriced hour.
    db.execute(
        "INSERT INTO codex_events VALUES
           (5, ?1, 1, 1, ?2, 2, 500, 50, 100, 1, 400000, 1, 20, 0),
           (5, ?1, 2, 1, ?2, 3, 900, 0,  100, 1, 400000, 1, 0,  0),
           (6, ?3, 3, 1, ?4, 4, 500, 0,  100, 1, 0,      0, 0,  0)",
        rusqlite::params![
            ts_now_ms,
            today.to_string(),
            ts_unpriced_ms,
            (current_hour - Duration::hours(3)).date_naive().to_string(),
        ],
    )
    .unwrap();
    db.execute(
        "INSERT INTO usage_source_cwd VALUES
           ('codex', 'session-1', 'session-1', 'proj-b'),
           ('codex', 'session-2', 'session-2', '')",
        [],
    )
    .unwrap();

    // Claude daily, hourly, models, projects, and sessions.
    for (day, cost, tokens) in [(today, 800_000_i64, 2_000_i64), (yesterday, 200_000, 4_000)] {
        db.execute(
            "INSERT INTO usage_daily VALUES ('claude', ?1, ?2, 100, 500, 4, ?3, 4, 50)",
            rusqlite::params![day.to_string(), tokens, cost],
        )
        .unwrap();
    }
    db.execute(
        "INSERT INTO usage_file_daily VALUES ('claude', '/tmp/s1.jsonl', ?1, 2000, 100, 500, 4, 800000, 4, 50)",
        rusqlite::params![today.to_string()],
    )
    .unwrap();
    let h_priced = (current_hour - Duration::hours(1))
        .to_utc()
        .to_rfc3339_opts(SecondsFormat::Secs, true);
    let h_unpriced = (current_hour - Duration::hours(2))
        .to_utc()
        .to_rfc3339_opts(SecondsFormat::Secs, true);
    db.execute(
        "INSERT INTO usage_hourly VALUES
           ('claude', ?1, 1500, 100, 500, 3, 800000, 3, 50),
           ('claude', ?2, 600,  0,   0,   1, 0,      0, 0)",
        rusqlite::params![h_priced, h_unpriced],
    )
    .unwrap();
    db.execute(
        "INSERT INTO usage_model_daily VALUES
           ('claude', ?1, 'claude-sonnet', 1000, 0, 200, 2, 500000, 2, 0),
           ('claude', ?1, 'claude-haiku',  2000, 0, 500, 2, 300000, 2, 0)",
        rusqlite::params![today.to_string()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO usage_project_daily VALUES
           ('claude', ?1, 'proj-a', 1000, 0, 0, 2, 400000, 2, 0),
           ('claude', ?1, 'proj-b', 2000, 0, 0, 2, 400000, 2, 0),
           ('claude', ?1, 'proj-tiny', 9000, 0, 0, 1, 50000, 1, 0),
           ('claude', ?1, '', 500, 0, 0, 1, 200000, 1, 0)",
        rusqlite::params![today.to_string()],
    )
    .unwrap();

    // Cursor daily & model normalization.
    db.execute(
        "INSERT INTO usage_daily VALUES ('cursor', ?1, 400, 0, 100, 1, 300000, 1, 0)",
        rusqlite::params![today.to_string()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO usage_model_daily VALUES ('cursor', ?1, 'claude-4-sonnet-thinking', 400, 0, 100, 1, 300000, 1, 0)",
        rusqlite::params![today.to_string()],
    )
    .unwrap();

    let group_map = BTreeMap::from([(
        claude,
        UsageBucket::Group {
            driver: ProviderKind::Claude,
            group_name: Some("Team".into()),
        },
    )]);
    let excluded = BTreeSet::from([UsageBucket::Instance(codex)]);

    for range in [
        OverviewRange::Past24h,
        OverviewRange::SevenDays,
        OverviewRange::ThirtyDays,
        OverviewRange::NinetyDays,
    ] {
        let pair = build_overview_snapshots(&limits, &enabled, range);
        let single_cost = build_overview_snapshot(&limits, &enabled, OverviewMetric::Cost, range);
        let single_tokens =
            build_overview_snapshot(&limits, &enabled, OverviewMetric::Tokens, range);
        assert_snapshot_eq(&pair.cost, &single_cost);
        assert_snapshot_eq(&pair.tokens, &single_tokens);

        // Verify combine_groups and exclude_providers parity on both metrics.
        assert_snapshot_eq(
            &combine_groups(&pair.cost, &group_map, OverviewMetric::Cost),
            &combine_groups(&single_cost, &group_map, OverviewMetric::Cost),
        );
        assert_snapshot_eq(
            &combine_groups(&pair.tokens, &group_map, OverviewMetric::Tokens),
            &combine_groups(&single_tokens, &group_map, OverviewMetric::Tokens),
        );
        assert_snapshot_eq(
            &exclude_providers(&pair.cost, &excluded, OverviewMetric::Cost),
            &exclude_providers(&single_cost, &excluded, OverviewMetric::Cost),
        );
        assert_snapshot_eq(
            &exclude_providers(&pair.tokens, &excluded, OverviewMetric::Tokens),
            &exclude_providers(&single_tokens, &excluded, OverviewMetric::Tokens),
        );
    }
}
