use chrono::{Duration, Local};
use codex_minibar::{
    platform::paths,
    providers::registry::ProviderKind,
    quota::limits::ProviderLimits,
    settings::TotalSpendPeriod,
    store,
    usage::{DailyTokenUsage, TokenUsage, overview::*},
};

#[test]
fn home_matches_full_spend() {
    // The shared store is process-global. Isolate it even during parallel test runs.
    let Some(root) = std::env::var_os("MINIBAR_SPEND_TEST_ROOT") else {
        let dir = tempfile::tempdir().unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        for key in [
            "TMP",
            "TEMP",
            "TMPDIR",
            "CODEX_HOME",
            "MINIBAR_SPEND_TEST_ROOT",
        ] {
            child.env(key, dir.path());
        }
        assert!(
            child
                .env("MINIBAR_FAKE_PROVIDERS", "1")
                .status()
                .unwrap()
                .success()
        );
        return;
    };
    let path = paths::store_db().unwrap();
    assert!(paths::fake_sandbox() && path.starts_with(root) && !path.exists());
    let _store = store::shared().unwrap();
    let db = rusqlite::Connection::open(path).unwrap();
    let claude = ProviderKind::Claude.into();
    let cursor = ProviderKind::Cursor.into();
    let enabled = [cursor, claude];
    let today = Local::now().date_naive();
    let mut limits = ProviderLimits::default();
    limits.get_mut(cursor).usage.daily.push(DailyTokenUsage {
        date: today,
        usage: TokenUsage {
            requests: 1,
            estimated_cost_microusd: 77,
            ..Default::default()
        },
    });
    let compare = |period| {
        let full = total_spend_snapshot(&limits, &enabled, period);
        let home = home_spend_snapshot(&limits, &enabled, period);
        assert_eq!(
            (home.start_date, home.end_date),
            (full.start_date, full.end_date)
        );
        assert_eq!(home.totals, full.totals);
        assert_eq!(spend_entries(&home), spend_entries(&full));
        for (a, b) in home.providers.iter().zip(&full.providers) {
            assert_eq!((&a.provider, &a.usage), (&b.provider, &b.usage));
        }
        assert!(home.daily_series.is_empty() && home.day_rows.is_empty());
        assert!(home.model_rows.is_empty() && home.project_rows.is_empty());
        home.totals.estimated_cost_microusd
    };
    use TotalSpendPeriod::*;
    assert_eq!(compare(Today), 77);
    for days in [0, 1, 29, 30] {
        db.execute(
            "INSERT INTO usage_daily VALUES ('claude', ?1, 10, 3, 2, 1, ?2, 1, 4)",
            rusqlite::params![(today - Duration::days(days)).to_string(), days + 1],
        )
        .unwrap();
    }
    assert_eq!(compare(Today), 1);
    assert_eq!(compare(Yesterday), 2);
    assert_eq!(compare(ThirtyDays), 33);
    assert_eq!(
        home_spend_snapshot(&limits, &[cursor], Today)
            .totals
            .estimated_cost_microusd,
        77
    );
}
