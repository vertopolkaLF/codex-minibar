//! Cross-provider usage aggregation for the popup Usage tab.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate};

use crate::{
    providers::instances::ProviderId,
    providers::registry,
    providers::registry::ProviderKind,
    quota::limits::ProviderLimits,
    settings::TotalSpendPeriod,
    store::{self},
    usage::{DailyTokenUsage, TokenUsage},
};

pub const OVERVIEW_MAX_DAYS: u16 = 90;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverviewMetric {
    #[default]
    Cost,
    Tokens,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverviewRange {
    Past24h,
    SevenDays,
    #[default]
    ThirtyDays,
    NinetyDays,
}

impl OverviewRange {
    pub const fn days(self) -> u16 {
        match self {
            Self::Past24h => 1,
            Self::SevenDays => 7,
            Self::ThirtyDays => 30,
            Self::NinetyDays => 90,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Past24h => crate::i18n::tr("past-24h"),
            Self::SevenDays => crate::i18n::tr("msg-7-days"),
            Self::ThirtyDays => crate::i18n::tr("msg-30-days"),
            Self::NinetyDays => crate::i18n::tr("msg-90-days"),
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Past24h => crate::i18n::tr("range-24h"),
            Self::SevenDays => crate::i18n::tr("range-7d"),
            Self::ThirtyDays => crate::i18n::tr("range-30d"),
            Self::NinetyDays => crate::i18n::tr("range-90d"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BreakdownMode {
    #[default]
    Model,
    Project,
    Day,
}

/// Identity of one entry in usage summaries (Home Usage widget & Usage tab):
/// either an individual provider instance or a combined multi-account group.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum UsageBucket {
    Instance(ProviderId),
    Group {
        driver: ProviderKind,
        group_name: Option<String>,
    },
}

impl Default for UsageBucket {
    fn default() -> Self {
        Self::Instance(ProviderId::default())
    }
}

impl From<ProviderId> for UsageBucket {
    fn from(provider: ProviderId) -> Self {
        Self::Instance(provider)
    }
}

impl UsageBucket {
    pub fn kind(&self) -> ProviderKind {
        match self {
            Self::Instance(provider) => provider.kind(),
            Self::Group { driver, .. } => *driver,
        }
    }

    pub fn badge(&self) -> Option<crate::providers::instances::Badge> {
        match self {
            Self::Instance(provider) => provider.badge(),
            Self::Group { .. } => None,
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::Instance(provider) => provider.qualified_name(),
            Self::Group { driver, group_name } => {
                let trimmed = group_name.as_deref().map(str::trim).unwrap_or("");
                if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case(driver.display_name()) {
                    format!("{} \u{00b7} {trimmed}", driver.display_name())
                } else {
                    driver.display_name().to_owned()
                }
            }
        }
    }

    pub fn tile_label(&self) -> String {
        match self {
            Self::Instance(provider) => provider.kind().display_name().to_owned(),
            Self::Group { .. } => self.label(),
        }
    }

    pub fn key(&self) -> String {
        match self {
            Self::Instance(provider) => format!("instance:{}", provider.id()),
            Self::Group { driver, group_name } => {
                crate::settings::HomeWidgetId::group(*driver, group_name.as_deref()).0
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ProviderOverview {
    pub provider: UsageBucket,
    pub sessions: u64,
    pub usage: TokenUsage,
    pub share_cost: f64,
    pub share_tokens: f64,
    /// Toggled off on the Usage tab: the tile keeps its own numbers, but the
    /// provider is left out of every total, share, chart and breakdown.
    pub excluded: bool,
}

#[derive(Clone, Debug)]
pub struct DailySeriesPoint {
    pub at: DateTime<Local>,
    pub date: NaiveDate,
    pub by_provider: BTreeMap<UsageBucket, u64>,
    pub total: u64,
}

#[derive(Clone, Debug, Default)]
pub struct BreakdownRow {
    pub label: String,
    pub weekday: Option<String>,
    pub provider: Option<UsageBucket>,
    pub cost_microusd: u64,
    pub tokens: u64,
    pub requests: u64,
    pub priced_requests: u64,
    pub share: f64,
    pub by_provider: BTreeMap<UsageBucket, TokenUsage>,
    /// Project row collecting usage whose working directory is unknown.
    pub unknown: bool,
    /// Project folder the row opens when clicked; only set for folders that
    /// exist on this PC.
    pub path: Option<String>,
}

/// Projects that cost less than this in the selected range are left out of
/// the project breakdown: ten cents, in micro-USD.
const MIN_PROJECT_COST_MICROUSD: u64 = 100_000;

#[derive(Clone, Debug, Default)]
pub struct OverviewSnapshot {
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
    pub hourly: bool,
    pub total_sessions: u64,
    pub totals: TokenUsage,
    pub providers: Vec<ProviderOverview>,
    pub daily_series: Vec<DailySeriesPoint>,
    pub model_rows: Vec<BreakdownRow>,
    /// One row per repository; `by_provider` holds each provider's share.
    pub project_rows: Vec<BreakdownRow>,
    pub day_rows: Vec<BreakdownRow>,
}

/// Both metric views (`Cost` and `Tokens`) projected from a single store read
/// so switching metrics on the Usage tab needs no extra database query.
#[derive(Clone, Debug, Default)]
pub struct OverviewSnapshots {
    pub cost: OverviewSnapshot,
    pub tokens: OverviewSnapshot,
}

impl OverviewSnapshots {
    pub fn get(&self, metric: OverviewMetric) -> &OverviewSnapshot {
        match metric {
            OverviewMetric::Cost => &self.cost,
            OverviewMetric::Tokens => &self.tokens,
        }
    }

    pub fn into_metric(self, metric: OverviewMetric) -> OverviewSnapshot {
        match metric {
            OverviewMetric::Cost => self.cost,
            OverviewMetric::Tokens => self.tokens,
        }
    }
}

/// Calendar window for the Home Usage Stats card. Thirty days matches the
/// Usage tab's 30-day Cost snapshot exactly; today/yesterday are slices of
/// that same store aggregation.
pub fn dates_for_total_spend(period: TotalSpendPeriod) -> (NaiveDate, NaiveDate) {
    let today = Local::now().date_naive();
    match period {
        TotalSpendPeriod::Today => (today, today),
        TotalSpendPeriod::Yesterday => {
            let yesterday = today - Duration::days(1);
            (yesterday, yesterday)
        }
        TotalSpendPeriod::ThirtyDays => {
            let start = today
                - Duration::days(i64::from(
                    OverviewRange::ThirtyDays.days().saturating_sub(1),
                ));
            (start, today)
        }
    }
}

pub fn spend_entries(snapshot: &OverviewSnapshot) -> Vec<(UsageBucket, u64)> {
    let mut entries: Vec<_> = snapshot
        .providers
        .iter()
        .map(|entry| (entry.provider.clone(), entry.usage.estimated_cost_microusd))
        .collect();
    sort_spend_entries(&mut entries);
    entries
}

/// Aggregated per-bucket spend entries ordered largest-first without cloning
/// the full `OverviewSnapshot`.
pub fn spend_entries_with_groups(
    snapshot: &OverviewSnapshot,
    mapping: &BTreeMap<ProviderId, UsageBucket>,
) -> Vec<(UsageBucket, u64)> {
    if mapping.is_empty() {
        return spend_entries(snapshot);
    }
    let mut totals = BTreeMap::<UsageBucket, u64>::new();
    for entry in &snapshot.providers {
        let bucket = resolve_bucket(&entry.provider, mapping);
        let sum = totals.entry(bucket).or_default();
        *sum = sum.saturating_add(entry.usage.estimated_cost_microusd);
    }
    let mut entries: Vec<_> = totals.into_iter().collect();
    sort_spend_entries(&mut entries);
    entries
}

fn sort_spend_entries(entries: &mut [(UsageBucket, u64)]) {
    entries.sort_by(|(left_id, left), (right_id, right)| {
        right.cmp(left).then_with(|| left_id.cmp(right_id))
    });
}

pub fn total_spend_snapshot(
    limits: &ProviderLimits,
    enabled: &[ProviderId],
    period: TotalSpendPeriod,
) -> OverviewSnapshot {
    match period {
        TotalSpendPeriod::ThirtyDays => build_overview_snapshot(
            limits,
            enabled,
            OverviewMetric::Cost,
            OverviewRange::ThirtyDays,
        ),
        TotalSpendPeriod::Today | TotalSpendPeriod::Yesterday => {
            let (start_date, end_date) = dates_for_total_spend(period);
            build_overview_snapshot_for_dates(
                limits,
                enabled,
                OverviewMetric::Cost,
                start_date,
                end_date,
            )
        }
    }
}

pub fn build_overview_snapshot(
    limits: &ProviderLimits,
    enabled: &[ProviderId],
    metric: OverviewMetric,
    range: OverviewRange,
) -> OverviewSnapshot {
    let now = Local::now();
    let hourly = range == OverviewRange::Past24h;
    let (start_hour, _) = hour_window(now);
    let end_date = now.date_naive();
    let start_date = if hourly {
        start_hour.date_naive()
    } else {
        end_date - Duration::days(i64::from(range.days().saturating_sub(1)))
    };
    assemble_overview_snapshot(limits, enabled, metric, start_date, end_date, hourly)
}

fn build_overview_snapshot_for_dates(
    limits: &ProviderLimits,
    enabled: &[ProviderId],
    metric: OverviewMetric,
    start_date: NaiveDate,
    end_date: NaiveDate,
) -> OverviewSnapshot {
    assemble_overview_snapshot(limits, enabled, metric, start_date, end_date, false)
}

/// The 24 local hours ending with the current one, as `(first, last)`.
fn hour_window(now: DateTime<Local>) -> (DateTime<Local>, DateTime<Local>) {
    let end_hour = crate::platform::local_time::truncate_hour(now);
    (end_hour - Duration::hours(23), end_hour)
}

/// One provider's stored usage for the snapshot window.
#[derive(Default)]
struct ProviderData {
    daily: Vec<DailyTokenUsage>,
    hourly: BTreeMap<DateTime<Local>, TokenUsage>,
    sessions: u64,
    models: Vec<(String, TokenUsage)>,
    projects: Vec<(String, TokenUsage)>,
}

fn load_provider_data(
    store: &store::ProviderStore,
    provider: ProviderId,
    load_days: u16,
    (start_date, end_date): (NaiveDate, NaiveDate),
    hours: Option<(DateTime<Local>, DateTime<Local>)>,
) -> anyhow::Result<ProviderData> {
    let mut data = ProviderData {
        daily: store.load_usage_daily(provider, load_days)?.daily,
        sessions: store.count_session_paths(provider, start_date, end_date)?,
        projects: store.load_project_breakdown(provider, start_date, end_date)?,
        ..Default::default()
    };
    match hours {
        // OpenRouter keeps hours per model in its analytics cache, aligned to
        // the chart's own hour grid.
        Some((start, end)) if provider.kind() == ProviderKind::OpenRouter => {
            for (model, at, usage) in
                crate::providers::openrouter::analytics::hourly_rows(store, provider, start, end)?
            {
                data.hourly.entry(at).or_default().add(&usage);
                data.models.push((model, usage));
            }
        }
        Some((start, end)) => {
            data.hourly = store.load_usage_hourly(provider, start, end)?;
            data.models = store.load_model_breakdown(provider, start_date, end_date)?;
        }
        None => data.models = store.load_model_breakdown(provider, start_date, end_date)?,
    }
    Ok(data)
}

fn assemble_overview_snapshot(
    limits: &ProviderLimits,
    enabled: &[ProviderId],
    metric: OverviewMetric,
    start_date: NaiveDate,
    end_date: NaiveDate,
    hourly: bool,
) -> OverviewSnapshot {
    let now = Local::now();
    let (start_hour, end_hour) = hour_window(now);
    // statistics_from_daily is always anchored to today, so load enough days
    // to include `start_date` even when the window ends on yesterday.
    let load_days = if hourly {
        2
    } else {
        let span = (now.date_naive() - start_date).num_days() + 1;
        u16::try_from(span.max(1))
            .unwrap_or(OVERVIEW_MAX_DAYS)
            .min(OVERVIEW_MAX_DAYS)
    };

    let mut snapshot = OverviewSnapshot {
        start_date,
        end_date,
        hourly,
        ..Default::default()
    };

    let spend_providers: Vec<ProviderId> = enabled
        .iter()
        .copied()
        .filter(|provider| registry::descriptor(provider.kind()).include_in_total_spend)
        .collect();

    if spend_providers.is_empty() {
        return snapshot;
    }

    // A provider whose rows cannot be read shows as empty; the others stay.
    let data: BTreeMap<ProviderId, ProviderData> = store::with_store(|store| {
        Ok(spend_providers
            .iter()
            .map(|&provider| {
                let data = load_provider_data(
                    store,
                    provider,
                    load_days,
                    (start_date, end_date),
                    hourly.then_some((start_hour, end_hour)),
                )
                .unwrap_or_else(|error| {
                    crate::platform::logger::info(format!(
                        "failed to read {} usage for the overview: {error:#}",
                        provider.id()
                    ));
                    ProviderData::default()
                });
                (provider, data)
            })
            .collect())
    })
    .unwrap_or_else(|error| {
        crate::platform::logger::info(format!("failed to open usage for the overview: {error:#}"));
        BTreeMap::new()
    });

    let mut daily_by_date: BTreeMap<NaiveDate, BTreeMap<UsageBucket, TokenUsage>> = BTreeMap::new();
    for (provider, provider_data) in &data {
        let bucket = UsageBucket::Instance(*provider);
        for entry in &provider_data.daily {
            if entry.date < start_date || entry.date > end_date {
                continue;
            }
            daily_by_date
                .entry(entry.date)
                .or_default()
                .entry(bucket.clone())
                .or_default()
                .add(&entry.usage);
        }
    }

    for provider in &spend_providers {
        let provider_data = data.get(provider);
        let usage = match provider_data {
            // No daily fallback: calendar days would pull in activity older
            // than 24 hours. Providers without hourly rows show zero here.
            Some(provider_data) if hourly => sum_usage(provider_data.hourly.values()),
            Some(provider_data) => slice_provider_usage(&provider_data.daily, start_date, end_date),
            None => TokenUsage::default(),
        };
        let tracked = provider_data.map_or(0, |provider_data| provider_data.sessions);
        // Codex/Claude have real session files or event paths. Cursor (and
        // anyone else with only a daily rollup) never writes those tables —
        // its CSV rows already live in `requests`. A stored 0 is not "unknown".
        let sessions = if tracked > 0 { tracked } else { usage.requests };
        snapshot.providers.push(ProviderOverview {
            provider: UsageBucket::Instance(*provider),
            sessions,
            usage,
            ..Default::default()
        });
    }
    // Keep in-memory limits as a fallback when the store has not hydrated yet.
    if snapshot
        .providers
        .iter()
        .all(|entry| entry.usage.requests == 0)
    {
        for entry in &mut snapshot.providers {
            if let UsageBucket::Instance(provider) = entry.provider {
                entry.usage = slice_provider_usage(
                    limits.get(provider).usage.daily.as_slice(),
                    start_date,
                    end_date,
                );
                entry.sessions = entry.usage.requests;
            }
        }
    }
    update_provider_totals(&mut snapshot, &BTreeSet::new());
    snapshot.providers.sort_by(|left, right| {
        right
            .usage
            .estimated_cost_microusd
            .cmp(&left.usage.estimated_cost_microusd)
    });

    let total_metric = metric_value(metric, &snapshot.totals).max(1);

    if hourly {
        snapshot.day_rows = (0..24)
            .rev()
            .map(|offset| {
                let at = start_hour + Duration::hours(offset);
                let by_provider: BTreeMap<UsageBucket, TokenUsage> = data
                    .iter()
                    .filter_map(|(provider, provider_data)| {
                        Some((
                            UsageBucket::Instance(*provider),
                            provider_data.hourly.get(&at)?.clone(),
                        ))
                    })
                    .collect();
                let mut row = BreakdownRow {
                    label: format_hour_label(at),
                    by_provider,
                    ..Default::default()
                };
                sum_row_providers(&mut row);
                row.share = share(row_metric(metric, &row), total_metric);
                row
            })
            .filter(|row| row.tokens > 0 || row.cost_microusd > 0)
            .collect();

        snapshot.daily_series = (0..24)
            .map(|offset| {
                let at = start_hour + Duration::hours(offset);
                let by_provider: BTreeMap<UsageBucket, u64> = data
                    .iter()
                    .filter_map(|(provider, provider_data)| {
                        let value = metric_value(metric, provider_data.hourly.get(&at)?);
                        (value > 0).then_some((UsageBucket::Instance(*provider), value))
                    })
                    .collect();
                DailySeriesPoint {
                    at,
                    date: at.date_naive(),
                    total: sum_values(by_provider.values()),
                    by_provider,
                }
            })
            .collect();
    } else {
        snapshot.day_rows = daily_by_date
            .iter()
            .rev()
            .map(|(date, providers)| {
                let mut row = BreakdownRow {
                    label: crate::i18n::month_day(*date),
                    weekday: Some(weekday_short(*date).to_owned()),
                    by_provider: providers.clone(),
                    ..Default::default()
                };
                sum_row_providers(&mut row);
                row.share = share(row_metric(metric, &row), total_metric);
                row
            })
            .collect();

        snapshot.daily_series = daily_by_date
            .into_iter()
            .map(|(date, by_provider)| {
                let by_provider: BTreeMap<UsageBucket, u64> = by_provider
                    .iter()
                    .map(|(provider, usage)| (provider.clone(), metric_value(metric, usage)))
                    .collect();
                DailySeriesPoint {
                    at: crate::platform::local_time::start_of_local_day(date),
                    date,
                    total: sum_values(by_provider.values()),
                    by_provider,
                }
            })
            .collect();
    }

    let mut model_rows = BTreeMap::<(UsageBucket, String), TokenUsage>::new();
    let mut project_cwds = Vec::<(ProviderId, String, TokenUsage)>::new();
    for (provider, provider_data) in data {
        for (model, usage) in provider_data.models {
            let model = if provider.kind() == ProviderKind::Cursor {
                crate::providers::cursor::normalize_cursor_model_name(&model)
            } else {
                model
            };
            model_rows
                .entry((UsageBucket::Instance(provider), model))
                .or_default()
                .add(&usage);
        }
        project_cwds.extend(
            provider_data
                .projects
                .into_iter()
                .map(|(cwd, usage)| (provider, cwd, usage)),
        );
    }
    snapshot.model_rows = model_rows
        .into_iter()
        .map(|((provider, model), usage)| BreakdownRow {
            label: model,
            provider: Some(provider),
            cost_microusd: usage.estimated_cost_microusd,
            tokens: usage.total_tokens(),
            requests: usage.requests,
            priced_requests: usage.priced_requests,
            share: share(metric_value(metric, &usage), total_metric),
            ..Default::default()
        })
        .collect();
    snapshot
        .model_rows
        .sort_by_key(|row| std::cmp::Reverse(row_metric(metric, row)));
    snapshot.project_rows = project_rows(project_cwds, metric, total_metric);
    snapshot
}

/// Builds both `Cost` and `Tokens` overview snapshots from a single store read.
pub fn build_overview_snapshots(
    limits: &ProviderLimits,
    enabled: &[ProviderId],
    range: OverviewRange,
) -> OverviewSnapshots {
    build_overview_snapshots_at(limits, enabled, range, Local::now())
}

#[cfg(test)]
static OVERVIEW_PAIR_STORE_QUERIES: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

#[cfg(test)]
fn record_overview_store_query() {
    OVERVIEW_PAIR_STORE_QUERIES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(not(test))]
fn record_overview_store_query() {}

fn load_overview_provider_data(
    store: &store::ProviderStore,
    provider: ProviderId,
    load_days: u16,
    (start_date, end_date): (NaiveDate, NaiveDate),
    hours: Option<(DateTime<Local>, DateTime<Local>)>,
) -> anyhow::Result<ProviderData> {
    record_overview_store_query();
    let daily = store.load_usage_daily(provider, load_days)?.daily;
    record_overview_store_query();
    let sessions = store.count_session_paths(provider, start_date, end_date)?;
    record_overview_store_query();
    let projects = store.load_project_breakdown(provider, start_date, end_date)?;
    let mut data = ProviderData {
        daily,
        sessions,
        projects,
        ..Default::default()
    };
    match hours {
        // OpenRouter keeps hours per model in its analytics cache, aligned to
        // the chart's own hour grid.
        Some((start, end)) if provider.kind() == ProviderKind::OpenRouter => {
            record_overview_store_query();
            for (model, at, usage) in
                crate::providers::openrouter::analytics::hourly_rows(store, provider, start, end)?
            {
                data.hourly.entry(at).or_default().add(&usage);
                data.models.push((model, usage));
            }
        }
        Some((start, end)) => {
            record_overview_store_query();
            data.hourly = store.load_usage_hourly(provider, start, end)?;
            record_overview_store_query();
            data.models = store.load_model_breakdown(provider, start_date, end_date)?;
        }
        None => {
            record_overview_store_query();
            data.models = store.load_model_breakdown(provider, start_date, end_date)?;
        }
    }
    Ok(data)
}

fn build_overview_snapshots_at(
    limits: &ProviderLimits,
    enabled: &[ProviderId],
    range: OverviewRange,
    now: DateTime<Local>,
) -> OverviewSnapshots {
    let hourly = range == OverviewRange::Past24h;
    let (start_hour, end_hour) = hour_window(now);
    let end_date = now.date_naive();
    let start_date = if hourly {
        start_hour.date_naive()
    } else {
        end_date - Duration::days(i64::from(range.days().saturating_sub(1)))
    };
    let load_days = if hourly {
        2
    } else {
        let span = (now.date_naive() - start_date).num_days() + 1;
        u16::try_from(span.max(1))
            .unwrap_or(OVERVIEW_MAX_DAYS)
            .min(OVERVIEW_MAX_DAYS)
    };

    let mut base = OverviewSnapshot {
        start_date,
        end_date,
        hourly,
        ..Default::default()
    };

    let spend_providers: Vec<ProviderId> = enabled
        .iter()
        .copied()
        .filter(|provider| registry::descriptor(provider.kind()).include_in_total_spend)
        .collect();

    if spend_providers.is_empty() {
        return OverviewSnapshots {
            cost: base.clone(),
            tokens: base,
        };
    }

    // A provider whose rows cannot be read shows as empty; the others stay.
    let data: BTreeMap<ProviderId, ProviderData> = store::with_store(|store| {
        Ok(spend_providers
            .iter()
            .map(|&provider| {
                let data = load_overview_provider_data(
                    store,
                    provider,
                    load_days,
                    (start_date, end_date),
                    hourly.then_some((start_hour, end_hour)),
                )
                .unwrap_or_else(|error| {
                    crate::platform::logger::info(format!(
                        "failed to read {} usage for the overview: {error:#}",
                        provider.id()
                    ));
                    ProviderData::default()
                });
                (provider, data)
            })
            .collect())
    })
    .unwrap_or_else(|error| {
        crate::platform::logger::info(format!("failed to open usage for the overview: {error:#}"));
        BTreeMap::new()
    });

    let mut daily_by_date: BTreeMap<NaiveDate, BTreeMap<UsageBucket, TokenUsage>> = BTreeMap::new();
    for (provider, provider_data) in &data {
        let bucket = UsageBucket::Instance(*provider);
        for entry in &provider_data.daily {
            if entry.date < start_date || entry.date > end_date {
                continue;
            }
            daily_by_date
                .entry(entry.date)
                .or_default()
                .entry(bucket.clone())
                .or_default()
                .add(&entry.usage);
        }
    }

    for provider in &spend_providers {
        let provider_data = data.get(provider);
        let usage = match provider_data {
            // No daily fallback: calendar days would pull in activity older
            // than 24 hours. Providers without hourly rows show zero here.
            Some(provider_data) if hourly => sum_usage(provider_data.hourly.values()),
            Some(provider_data) => slice_provider_usage(&provider_data.daily, start_date, end_date),
            None => TokenUsage::default(),
        };
        let tracked = provider_data.map_or(0, |provider_data| provider_data.sessions);
        // Codex/Claude have real session files or event paths. Cursor (and
        // anyone else with only a daily rollup) never writes those tables —
        // its CSV rows already live in `requests`. A stored 0 is not "unknown".
        let sessions = if tracked > 0 { tracked } else { usage.requests };
        base.providers.push(ProviderOverview {
            provider: UsageBucket::Instance(*provider),
            sessions,
            usage,
            ..Default::default()
        });
    }
    // Keep in-memory limits as a fallback when the store has not hydrated yet.
    if base.providers.iter().all(|entry| entry.usage.requests == 0) {
        for entry in &mut base.providers {
            if let UsageBucket::Instance(provider) = entry.provider {
                entry.usage = slice_provider_usage(
                    limits.get(provider).usage.daily.as_slice(),
                    start_date,
                    end_date,
                );
                entry.sessions = entry.usage.requests;
            }
        }
    }
    update_provider_totals(&mut base, &BTreeSet::new());
    base.providers.sort_by(|left, right| {
        right
            .usage
            .estimated_cost_microusd
            .cmp(&left.usage.estimated_cost_microusd)
    });

    project_overview_snapshots(base, data, daily_by_date, start_hour, hourly)
}

/// Projects both `Cost` and `Tokens` snapshots from one already-loaded store
/// dataset, preserving canonical tie-break order and hourly DST/zero rules.
fn project_overview_snapshots(
    base: OverviewSnapshot,
    data: BTreeMap<ProviderId, ProviderData>,
    daily_by_date: BTreeMap<NaiveDate, BTreeMap<UsageBucket, TokenUsage>>,
    start_hour: DateTime<Local>,
    hourly: bool,
) -> OverviewSnapshots {
    let total_cost = metric_value(OverviewMetric::Cost, &base.totals).max(1);
    let total_tokens = metric_value(OverviewMetric::Tokens, &base.totals).max(1);

    let mut cost = base.clone();
    let mut tokens = base;

    if hourly {
        let base_day_rows: Vec<BreakdownRow> = (0..24)
            .rev()
            .map(|offset| {
                let at = start_hour + Duration::hours(offset);
                let by_provider: BTreeMap<UsageBucket, TokenUsage> = data
                    .iter()
                    .filter_map(|(provider, provider_data)| {
                        Some((
                            UsageBucket::Instance(*provider),
                            provider_data.hourly.get(&at)?.clone(),
                        ))
                    })
                    .collect();
                let mut row = BreakdownRow {
                    label: format_hour_label(at),
                    by_provider,
                    ..Default::default()
                };
                sum_row_providers(&mut row);
                row
            })
            .filter(|row| row.tokens > 0 || row.cost_microusd > 0)
            .collect();
        cost.day_rows = with_row_shares(base_day_rows.clone(), OverviewMetric::Cost, total_cost);
        tokens.day_rows = with_row_shares(base_day_rows, OverviewMetric::Tokens, total_tokens);

        cost.daily_series.reserve(24);
        tokens.daily_series.reserve(24);
        for offset in 0..24 {
            let at = start_hour + Duration::hours(offset);
            let date = at.date_naive();
            let mut cost_by_provider = BTreeMap::new();
            let mut tokens_by_provider = BTreeMap::new();
            for (provider, provider_data) in &data {
                let Some(usage) = provider_data.hourly.get(&at) else {
                    continue;
                };
                let bucket = UsageBucket::Instance(*provider);
                let cost_val = metric_value(OverviewMetric::Cost, usage);
                if cost_val > 0 {
                    cost_by_provider.insert(bucket.clone(), cost_val);
                }
                let tokens_val = metric_value(OverviewMetric::Tokens, usage);
                if tokens_val > 0 {
                    tokens_by_provider.insert(bucket, tokens_val);
                }
            }
            cost.daily_series.push(DailySeriesPoint {
                at,
                date,
                total: sum_values(cost_by_provider.values()),
                by_provider: cost_by_provider,
            });
            tokens.daily_series.push(DailySeriesPoint {
                at,
                date,
                total: sum_values(tokens_by_provider.values()),
                by_provider: tokens_by_provider,
            });
        }
    } else {
        let base_day_rows: Vec<BreakdownRow> = daily_by_date
            .iter()
            .rev()
            .map(|(date, providers)| {
                let mut row = BreakdownRow {
                    label: crate::i18n::month_day(*date),
                    weekday: Some(weekday_short(*date).to_owned()),
                    by_provider: providers.clone(),
                    ..Default::default()
                };
                sum_row_providers(&mut row);
                row
            })
            .collect();
        cost.day_rows = with_row_shares(base_day_rows.clone(), OverviewMetric::Cost, total_cost);
        tokens.day_rows = with_row_shares(base_day_rows, OverviewMetric::Tokens, total_tokens);

        cost.daily_series.reserve(daily_by_date.len());
        tokens.daily_series.reserve(daily_by_date.len());
        for (date, by_provider) in daily_by_date {
            let at = crate::platform::local_time::start_of_local_day(date);
            let mut cost_by_provider = BTreeMap::new();
            let mut tokens_by_provider = BTreeMap::new();
            for (provider, usage) in &by_provider {
                cost_by_provider
                    .insert(provider.clone(), metric_value(OverviewMetric::Cost, usage));
                tokens_by_provider.insert(
                    provider.clone(),
                    metric_value(OverviewMetric::Tokens, usage),
                );
            }
            cost.daily_series.push(DailySeriesPoint {
                at,
                date,
                total: sum_values(cost_by_provider.values()),
                by_provider: cost_by_provider,
            });
            tokens.daily_series.push(DailySeriesPoint {
                at,
                date,
                total: sum_values(tokens_by_provider.values()),
                by_provider: tokens_by_provider,
            });
        }
    }

    let mut model_rows = BTreeMap::<(UsageBucket, String), TokenUsage>::new();
    let mut project_cwds = Vec::<(ProviderId, String, TokenUsage)>::new();
    for (provider, provider_data) in data {
        for (model, usage) in provider_data.models {
            let model = if provider.kind() == ProviderKind::Cursor {
                crate::providers::cursor::normalize_cursor_model_name(&model)
            } else {
                model
            };
            model_rows
                .entry((UsageBucket::Instance(provider), model))
                .or_default()
                .add(&usage);
        }
        project_cwds.extend(
            provider_data
                .projects
                .into_iter()
                .map(|(cwd, usage)| (provider, cwd, usage)),
        );
    }

    // Preserve canonical BTreeMap order before each metric's stable sort so
    // tied rows keep identical ordering across Cost and Tokens.
    let base_model_rows: Vec<BreakdownRow> = model_rows
        .into_iter()
        .map(|((provider, model), usage)| BreakdownRow {
            label: model,
            provider: Some(provider),
            cost_microusd: usage.estimated_cost_microusd,
            tokens: usage.total_tokens(),
            requests: usage.requests,
            priced_requests: usage.priced_requests,
            ..Default::default()
        })
        .collect();
    cost.model_rows =
        finalize_model_rows(base_model_rows.clone(), OverviewMetric::Cost, total_cost);
    tokens.model_rows = finalize_model_rows(base_model_rows, OverviewMetric::Tokens, total_tokens);

    let base_project_rows = build_base_project_rows(project_cwds);
    cost.project_rows =
        finalize_project_rows(base_project_rows.clone(), OverviewMetric::Cost, total_cost);
    tokens.project_rows =
        finalize_project_rows(base_project_rows, OverviewMetric::Tokens, total_tokens);

    OverviewSnapshots { cost, tokens }
}

fn with_row_shares(
    mut rows: Vec<BreakdownRow>,
    metric: OverviewMetric,
    total_metric: u64,
) -> Vec<BreakdownRow> {
    let total_metric = total_metric.max(1);
    for row in &mut rows {
        row.share = share(row_metric(metric, row), total_metric);
    }
    rows
}

fn finalize_model_rows(
    mut rows: Vec<BreakdownRow>,
    metric: OverviewMetric,
    total_metric: u64,
) -> Vec<BreakdownRow> {
    let total_metric = total_metric.max(1);
    for row in &mut rows {
        row.share = share(row_metric(metric, row), total_metric);
    }
    rows.sort_by_key(|row| std::cmp::Reverse(row_metric(metric, row)));
    rows
}

fn metric_value(metric: OverviewMetric, usage: &TokenUsage) -> u64 {
    match metric {
        OverviewMetric::Cost => usage.estimated_cost_microusd,
        OverviewMetric::Tokens => usage.total_tokens(),
    }
}

fn row_metric(metric: OverviewMetric, row: &BreakdownRow) -> u64 {
    match metric {
        OverviewMetric::Cost => row.cost_microusd,
        OverviewMetric::Tokens => row.tokens,
    }
}

/// Percentage of `total`, which callers keep at least 1.
fn share(value: u64, total: u64) -> f64 {
    value as f64 / total as f64 * 100.0
}

fn sum_usage<'a>(usages: impl IntoIterator<Item = &'a TokenUsage>) -> TokenUsage {
    usages
        .into_iter()
        .fold(TokenUsage::default(), |mut total, usage| {
            total.add(usage);
            total
        })
}

fn sum_values<'a>(values: impl IntoIterator<Item = &'a u64>) -> u64 {
    values
        .into_iter()
        .fold(0_u64, |sum, value| sum.saturating_add(*value))
}

/// Recomputes totals, sessions and both shares from the providers that are
/// not `excluded`; excluded ones get no share.
fn update_provider_totals(snapshot: &mut OverviewSnapshot, excluded: &BTreeSet<UsageBucket>) {
    snapshot.totals = TokenUsage::default();
    snapshot.total_sessions = 0;
    for entry in &mut snapshot.providers {
        entry.excluded = excluded.contains(&entry.provider);
        if !entry.excluded {
            snapshot.totals.add(&entry.usage);
            snapshot.total_sessions = snapshot.total_sessions.saturating_add(entry.sessions);
        }
    }
    let total_cost = snapshot.totals.estimated_cost_microusd.max(1);
    let total_tokens = snapshot.totals.total_tokens().max(1);
    for entry in &mut snapshot.providers {
        (entry.share_cost, entry.share_tokens) = if entry.excluded {
            (0.0, 0.0)
        } else {
            (
                share(entry.usage.estimated_cost_microusd, total_cost),
                share(entry.usage.total_tokens(), total_tokens),
            )
        };
    }
}

/// Maps enabled instances belonging to multi-account groups that have
/// `combine_group_in_usage` enabled onto their shared `UsageBucket::Group`.
pub fn usage_bucket_map(settings: &crate::settings::Settings) -> BTreeMap<ProviderId, UsageBucket> {
    let mut map = BTreeMap::new();
    for instance in &settings.instances {
        if !instance.enabled || instance.is_standalone() {
            continue;
        }
        let peer_count = settings
            .instances
            .iter()
            .filter(|other| other.enabled && instance.same_group(other))
            .count();
        if peer_count >= 2
            && settings.combines_group_in_usage(instance.driver, instance.group_name())
        {
            map.insert(
                instance.provider_id(),
                UsageBucket::Group {
                    driver: instance.driver,
                    group_name: instance.group_name().map(str::to_owned),
                },
            );
        }
    }
    map
}

fn resolve_bucket(
    bucket: &UsageBucket,
    mapping: &BTreeMap<ProviderId, UsageBucket>,
) -> UsageBucket {
    match bucket {
        UsageBucket::Instance(id) => mapping
            .get(id)
            .cloned()
            .unwrap_or(UsageBucket::Instance(*id)),
        UsageBucket::Group { .. } => bucket.clone(),
    }
}

/// Merges accounts belonging to combined groups into single `UsageBucket::Group`
/// display entries across totals, chart series, and breakdowns.
pub fn combine_groups(
    snapshot: &OverviewSnapshot,
    mapping: &BTreeMap<ProviderId, UsageBucket>,
    metric: OverviewMetric,
) -> OverviewSnapshot {
    if mapping.is_empty() {
        return snapshot.clone();
    }

    let mut out = OverviewSnapshot {
        start_date: snapshot.start_date,
        end_date: snapshot.end_date,
        hourly: snapshot.hourly,
        ..Default::default()
    };

    let mut grouped_providers = BTreeMap::<UsageBucket, ProviderOverview>::new();
    for entry in &snapshot.providers {
        let bucket = resolve_bucket(&entry.provider, mapping);
        let slot = grouped_providers
            .entry(bucket.clone())
            .or_insert_with(|| ProviderOverview {
                provider: bucket,
                ..Default::default()
            });
        slot.sessions = slot.sessions.saturating_add(entry.sessions);
        slot.usage.add(&entry.usage);
    }
    out.providers = grouped_providers.into_values().collect();
    out.providers.sort_by(|left, right| {
        right
            .usage
            .estimated_cost_microusd
            .cmp(&left.usage.estimated_cost_microusd)
            .then_with(|| left.provider.cmp(&right.provider))
    });
    update_provider_totals(&mut out, &BTreeSet::new());

    let total_metric = metric_value(metric, &out.totals).max(1);

    out.daily_series = snapshot
        .daily_series
        .iter()
        .map(|point| {
            let mut by_provider = BTreeMap::<UsageBucket, u64>::new();
            for (bucket, value) in &point.by_provider {
                let sum = by_provider
                    .entry(resolve_bucket(bucket, mapping))
                    .or_default();
                *sum = sum.saturating_add(*value);
            }
            DailySeriesPoint {
                at: point.at,
                date: point.date,
                total: sum_values(by_provider.values()),
                by_provider,
            }
        })
        .collect();

    out.day_rows = snapshot
        .day_rows
        .iter()
        .map(|row| {
            let mut by_provider = BTreeMap::<UsageBucket, TokenUsage>::new();
            for (bucket, usage) in &row.by_provider {
                by_provider
                    .entry(resolve_bucket(bucket, mapping))
                    .or_default()
                    .add(usage);
            }
            let mut next = BreakdownRow {
                label: row.label.clone(),
                weekday: row.weekday.clone(),
                by_provider,
                unknown: row.unknown,
                path: row.path.clone(),
                ..Default::default()
            };
            sum_row_providers(&mut next);
            next.share = share(row_metric(metric, &next), total_metric);
            next
        })
        .collect();

    let mut model_map = BTreeMap::<(Option<UsageBucket>, String), BreakdownRow>::new();
    for row in &snapshot.model_rows {
        let key = (
            row.provider
                .as_ref()
                .map(|bucket| resolve_bucket(bucket, mapping)),
            row.label.clone(),
        );
        let entry = model_map
            .entry(key.clone())
            .or_insert_with(|| BreakdownRow {
                label: row.label.clone(),
                provider: key.0,
                ..Default::default()
            });
        entry.cost_microusd = entry.cost_microusd.saturating_add(row.cost_microusd);
        entry.tokens = entry.tokens.saturating_add(row.tokens);
        entry.requests = entry.requests.saturating_add(row.requests);
        entry.priced_requests = entry.priced_requests.saturating_add(row.priced_requests);
    }
    out.model_rows = model_map
        .into_values()
        .map(|mut row| {
            row.share = share(row_metric(metric, &row), total_metric);
            row
        })
        .collect();
    out.model_rows
        .sort_by_key(|row| std::cmp::Reverse(row_metric(metric, row)));

    out.project_rows = snapshot
        .project_rows
        .iter()
        .map(|row| {
            let mut by_provider = BTreeMap::<UsageBucket, TokenUsage>::new();
            for (bucket, usage) in &row.by_provider {
                by_provider
                    .entry(resolve_bucket(bucket, mapping))
                    .or_default()
                    .add(usage);
            }
            let mut next = BreakdownRow {
                label: row.label.clone(),
                weekday: row.weekday.clone(),
                by_provider,
                unknown: row.unknown,
                path: row.path.clone(),
                ..Default::default()
            };
            sum_row_providers(&mut next);
            next.share = share(row_metric(metric, &next), total_metric);
            next
        })
        .collect();
    sort_rows(&mut out.project_rows, metric);

    out
}

/// Leaves `excluded` providers out of a built snapshot without touching the
/// store: totals, shares, the chart series and both breakdowns are recomputed
/// from the remaining providers. Excluded tiles keep their own usage.
pub fn exclude_providers(
    snapshot: &OverviewSnapshot,
    excluded: &BTreeSet<UsageBucket>,
    metric: OverviewMetric,
) -> OverviewSnapshot {
    let mut snapshot = snapshot.clone();
    if excluded.is_empty() {
        return snapshot;
    }
    update_provider_totals(&mut snapshot, excluded);
    let total_metric = metric_value(metric, &snapshot.totals).max(1);

    for point in &mut snapshot.daily_series {
        point
            .by_provider
            .retain(|provider, _| !excluded.contains(provider));
        point.total = sum_values(point.by_provider.values());
    }
    for row in &mut snapshot.day_rows {
        row.by_provider
            .retain(|provider, _| !excluded.contains(provider));
        sum_row_providers(row);
        row.share = share(row_metric(metric, row), total_metric);
    }
    snapshot.day_rows.retain(|row| !row.by_provider.is_empty());
    snapshot.model_rows.retain(|row| {
        row.provider
            .as_ref()
            .is_none_or(|provider| !excluded.contains(provider))
    });
    for row in &mut snapshot.model_rows {
        row.share = share(row_metric(metric, row), total_metric);
    }
    for row in &mut snapshot.project_rows {
        row.by_provider
            .retain(|provider, _| !excluded.contains(provider));
        sum_row_providers(row);
        row.share = share(row_metric(metric, row), total_metric);
    }
    snapshot
        .project_rows
        .retain(|row| row.cost_microusd >= MIN_PROJECT_COST_MICROUSD);
    sort_rows(&mut snapshot.project_rows, metric);
    snapshot
}

/// Folds `(provider, cwd, usage)` rows into one row per repository, largest
/// first. Usage without a known working directory is collected last.
fn project_rows(
    cwds: Vec<(ProviderId, String, TokenUsage)>,
    metric: OverviewMetric,
    total_metric: u64,
) -> Vec<BreakdownRow> {
    finalize_project_rows(build_base_project_rows(cwds), metric, total_metric)
}

/// Folds `(provider, cwd, usage)` rows in canonical `BTreeMap` key order,
/// resolving project names and folder paths once before per-metric sorting.
fn build_base_project_rows(cwds: Vec<(ProviderId, String, TokenUsage)>) -> Vec<BreakdownRow> {
    let mut projects =
        BTreeMap::<String, (String, String, BTreeMap<UsageBucket, TokenUsage>)>::new();
    for (provider, cwd, usage) in cwds {
        let (key, name, root) = match crate::usage::projects::resolve(&cwd) {
            Some(project) => (project.key, project.name, project.root),
            None => (String::new(), String::new(), String::new()),
        };
        projects
            .entry(key)
            .or_insert_with(|| (name, root, BTreeMap::new()))
            .2
            .entry(UsageBucket::Instance(provider))
            .or_default()
            .add(&usage);
    }
    let mut name_counts = BTreeMap::<String, usize>::new();
    for (key, (name, _, _)) in &projects {
        if !key.is_empty() {
            *name_counts.entry(name.to_lowercase()).or_default() += 1;
        }
    }
    projects
        .into_iter()
        .map(|(key, (name, root, by_provider))| {
            let label = if key.is_empty() {
                crate::i18n::tr("unknown-project").to_owned()
            } else if name_counts.get(&name.to_lowercase()).copied().unwrap_or(0) > 1 {
                // Same folder name in two places: prefix the parent folder.
                disambiguated_name(&root, &name)
            } else {
                name
            };
            let mut row = BreakdownRow {
                label,
                unknown: key.is_empty(),
                path: (!key.is_empty() && std::path::Path::new(&root).is_dir())
                    .then(|| root.clone()),
                by_provider,
                ..Default::default()
            };
            sum_row_providers(&mut row);
            row
        })
        .filter(|row| row.cost_microusd >= MIN_PROJECT_COST_MICROUSD)
        .collect()
}

fn finalize_project_rows(
    mut rows: Vec<BreakdownRow>,
    metric: OverviewMetric,
    total_metric: u64,
) -> Vec<BreakdownRow> {
    let total_metric = total_metric.max(1);
    for row in &mut rows {
        row.share = share(row_metric(metric, row), total_metric);
    }
    sort_rows(&mut rows, metric);
    rows
}

pub(crate) fn disambiguated_name(root: &str, name: &str) -> String {
    std::path::Path::new(root)
        .parent()
        .and_then(|parent| parent.file_name())
        .map(|parent| format!("{}/{name}", parent.to_string_lossy()))
        .unwrap_or_else(|| root.to_owned())
}

/// Recomputes a row's totals from its per-provider usage.
fn sum_row_providers(row: &mut BreakdownRow) {
    let usage = sum_usage(row.by_provider.values());
    row.cost_microusd = usage.estimated_cost_microusd;
    row.tokens = usage.total_tokens();
    row.requests = usage.requests;
    row.priced_requests = usage.priced_requests;
}

/// Largest first by the active metric; the unknown-project row always sinks
/// to the bottom.
fn sort_rows(rows: &mut [BreakdownRow], metric: OverviewMetric) {
    rows.sort_by(|left, right| {
        left.unknown
            .cmp(&right.unknown)
            .then_with(|| row_metric(metric, right).cmp(&row_metric(metric, left)))
    });
}

fn weekday_short(date: NaiveDate) -> &'static str {
    crate::i18n::weekday(date.weekday())
}

pub fn format_hour_label(at: DateTime<Local>) -> String {
    crate::settings::TimeFormat::current().format_hour_label(at)
}

fn slice_provider_usage(days: &[DailyTokenUsage], start: NaiveDate, end: NaiveDate) -> TokenUsage {
    sum_usage(
        days.iter()
            .filter(|entry| entry.date >= start && entry.date <= end)
            .map(|entry| &entry.usage),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn total_spend_periods_match_usage_tab_ranges() {
        let today = Local::now().date_naive();
        let yesterday = today - Duration::days(1);
        assert_eq!(
            dates_for_total_spend(TotalSpendPeriod::Today),
            (today, today)
        );
        assert_eq!(
            dates_for_total_spend(TotalSpendPeriod::Yesterday),
            (yesterday, yesterday)
        );
        let thirty_days = Duration::days(i64::from(
            OverviewRange::ThirtyDays.days().saturating_sub(1),
        ));
        assert_eq!(
            dates_for_total_spend(TotalSpendPeriod::ThirtyDays),
            (today - thirty_days, today)
        );
    }

    #[test]
    fn excluded_providers_leave_every_aggregate() {
        let claude = UsageBucket::Instance(ProviderId::from(ProviderKind::Claude));
        let codex = UsageBucket::Instance(ProviderId::from(ProviderKind::Codex));
        let usage = |cost| TokenUsage {
            estimated_cost_microusd: cost,
            input_tokens: cost,
            requests: 1,
            ..Default::default()
        };
        let date = NaiveDate::from_ymd_opt(2026, 10, 6).unwrap();
        let mut totals = usage(100);
        totals.add(&usage(300));
        let snapshot = OverviewSnapshot {
            total_sessions: 5,
            totals,
            providers: vec![
                ProviderOverview {
                    provider: claude.clone(),
                    sessions: 2,
                    usage: usage(100),
                    ..Default::default()
                },
                ProviderOverview {
                    provider: codex.clone(),
                    sessions: 3,
                    usage: usage(300),
                    ..Default::default()
                },
            ],
            daily_series: vec![DailySeriesPoint {
                at: crate::platform::local_time::start_of_local_day(date),
                date,
                by_provider: BTreeMap::from([(claude.clone(), 100), (codex.clone(), 300)]),
                total: 400,
            }],
            day_rows: vec![
                BreakdownRow {
                    by_provider: BTreeMap::from([
                        (claude.clone(), usage(100)),
                        (codex.clone(), usage(300)),
                    ]),
                    ..Default::default()
                },
                BreakdownRow {
                    by_provider: BTreeMap::from([(codex.clone(), usage(50))]),
                    ..Default::default()
                },
            ],
            model_rows: vec![
                BreakdownRow {
                    provider: Some(claude.clone()),
                    cost_microusd: 100,
                    ..Default::default()
                },
                BreakdownRow {
                    provider: Some(codex.clone()),
                    cost_microusd: 300,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let filtered = exclude_providers(&snapshot, &BTreeSet::from([codex]), OverviewMetric::Cost);
        assert_eq!(filtered.totals.estimated_cost_microusd, 100);
        assert_eq!(filtered.total_sessions, 2);
        assert!(filtered.providers[1].excluded);
        assert_eq!(filtered.providers[1].usage.estimated_cost_microusd, 300);
        assert_eq!(filtered.providers[0].share_cost, 100.0);
        assert_eq!(filtered.daily_series[0].total, 100);
        assert_eq!(filtered.day_rows.len(), 1);
        assert_eq!(filtered.day_rows[0].cost_microusd, 100);
        assert_eq!(filtered.day_rows[0].share, 100.0);
        assert_eq!(filtered.model_rows.len(), 1);
        assert_eq!(filtered.model_rows[0].provider, Some(claude));
    }

    #[test]
    fn spend_entries_use_overview_provider_costs() {
        let snapshot = OverviewSnapshot {
            providers: vec![
                ProviderOverview {
                    provider: UsageBucket::Instance(ProviderId::from(ProviderKind::Claude)),
                    usage: TokenUsage {
                        estimated_cost_microusd: 500_000,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                ProviderOverview {
                    provider: UsageBucket::Instance(ProviderId::from(ProviderKind::Codex)),
                    usage: TokenUsage {
                        estimated_cost_microusd: 2_000_000,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        assert_eq!(
            spend_entries(&snapshot),
            vec![
                (UsageBucket::Instance(ProviderKind::Codex.into()), 2_000_000),
                (UsageBucket::Instance(ProviderKind::Claude.into()), 500_000),
            ]
        );
    }

    #[test]
    fn combine_groups_merges_group_accounts_across_totals_series_and_breakdowns() {
        use crate::providers::instances::ProviderInstance;
        use crate::settings::Settings;

        let mut settings = Settings::default();
        for instance in &mut settings.instances {
            instance.enabled = matches!(
                instance.driver,
                ProviderKind::Antigravity | ProviderKind::Codex
            );
        }
        let ag_m = ProviderId::primary(ProviderKind::Antigravity);
        let mut emilio = ProviderInstance::new(ProviderKind::Antigravity, "Emilio");
        emilio.id = "antigravity-emilio".into();
        let ag_e = settings.add_instance(emilio);
        let mut stacy = ProviderInstance::new(ProviderKind::Antigravity, "Stacy");
        stacy.id = "antigravity-stacy".into();
        let ag_s = settings.add_instance(stacy);

        let mut work = ProviderInstance::new(ProviderKind::Antigravity, "Work");
        work.id = "antigravity-work".into();
        work.standalone = true;
        let ag_work = settings.add_instance(work);

        let codex = ProviderId::primary(ProviderKind::Codex);
        settings.set_group_combine_in_usage(ProviderKind::Antigravity, None, true);

        let map = usage_bucket_map(&settings);
        let shared_group = UsageBucket::Group {
            driver: ProviderKind::Antigravity,
            group_name: None,
        };
        assert_eq!(map.get(&ag_m), Some(&shared_group));
        assert_eq!(map.get(&ag_e), Some(&shared_group));
        assert_eq!(map.get(&ag_s), Some(&shared_group));
        assert!(!map.contains_key(&ag_work));
        assert!(!map.contains_key(&codex));

        assert_eq!(shared_group.label(), "Antigravity");
        assert_eq!(shared_group.tile_label(), "Antigravity");
        assert_eq!(shared_group.badge(), None);
        let named_group = UsageBucket::Group {
            driver: ProviderKind::Antigravity,
            group_name: Some("Team".into()),
        };
        assert_eq!(named_group.label(), "Antigravity \u{00b7} Team");
        assert_eq!(named_group.tile_label(), "Antigravity \u{00b7} Team");
        assert_eq!(named_group.badge(), None);

        let mk_usage = |cost: u64, tokens: u64| TokenUsage {
            input_tokens: tokens,
            estimated_cost_microusd: cost,
            requests: 1,
            priced_requests: 1,
            ..Default::default()
        };
        let date = NaiveDate::from_ymd_opt(2026, 10, 6).unwrap();
        let b_m = UsageBucket::Instance(ag_m);
        let b_e = UsageBucket::Instance(ag_e);
        let b_s = UsageBucket::Instance(ag_s);
        let b_work = UsageBucket::Instance(ag_work);
        let b_codex = UsageBucket::Instance(codex);

        let snapshot = OverviewSnapshot {
            start_date: date,
            end_date: date,
            providers: vec![
                ProviderOverview {
                    provider: b_m.clone(),
                    sessions: 10,
                    usage: mk_usage(2_000_000, 200),
                    ..Default::default()
                },
                ProviderOverview {
                    provider: b_e.clone(),
                    sessions: 5,
                    usage: mk_usage(1_500_000, 150),
                    ..Default::default()
                },
                ProviderOverview {
                    provider: b_s.clone(),
                    sessions: 2,
                    usage: mk_usage(500_000, 50),
                    ..Default::default()
                },
                ProviderOverview {
                    provider: b_codex.clone(),
                    sessions: 8,
                    usage: mk_usage(1_000_000, 100),
                    ..Default::default()
                },
                ProviderOverview {
                    provider: b_work.clone(),
                    sessions: 4,
                    usage: mk_usage(1_000_000, 100),
                    ..Default::default()
                },
            ],
            daily_series: vec![DailySeriesPoint {
                at: crate::platform::local_time::start_of_local_day(date),
                date,
                by_provider: BTreeMap::from([
                    (b_m.clone(), 2_000_000),
                    (b_e.clone(), 1_500_000),
                    (b_s.clone(), 500_000),
                    (b_codex.clone(), 1_000_000),
                ]),
                total: 5_000_000,
            }],
            day_rows: vec![BreakdownRow {
                label: "Oct 6".into(),
                by_provider: BTreeMap::from([
                    (b_m.clone(), mk_usage(2_000_000, 200)),
                    (b_e.clone(), mk_usage(1_500_000, 150)),
                    (b_s.clone(), mk_usage(500_000, 50)),
                    (b_codex.clone(), mk_usage(1_000_000, 100)),
                ]),
                cost_microusd: 5_000_000,
                tokens: 500,
                ..Default::default()
            }],
            model_rows: vec![
                BreakdownRow {
                    label: "gemini-2.5-pro".into(),
                    provider: Some(b_m.clone()),
                    cost_microusd: 2_000_000,
                    tokens: 200,
                    requests: 1,
                    priced_requests: 1,
                    ..Default::default()
                },
                BreakdownRow {
                    label: "gemini-2.5-pro".into(),
                    provider: Some(b_e.clone()),
                    cost_microusd: 1_500_000,
                    tokens: 150,
                    requests: 2,
                    priced_requests: 2,
                    ..Default::default()
                },
                BreakdownRow {
                    label: "gpt-5".into(),
                    provider: Some(b_codex.clone()),
                    cost_microusd: 1_000_000,
                    tokens: 100,
                    requests: 1,
                    priced_requests: 1,
                    ..Default::default()
                },
            ],
            project_rows: vec![BreakdownRow {
                label: "minibar".into(),
                by_provider: BTreeMap::from([
                    (b_m.clone(), mk_usage(2_000_000, 200)),
                    (b_s.clone(), mk_usage(500_000, 50)),
                    (b_codex.clone(), mk_usage(1_000_000, 100)),
                ]),
                cost_microusd: 3_500_000,
                tokens: 350,
                ..Default::default()
            }],
            ..Default::default()
        };

        let combined = combine_groups(&snapshot, &map, OverviewMetric::Cost);
        assert_eq!(combined.providers.len(), 3);
        assert_eq!(combined.providers[0].provider, shared_group);
        assert_eq!(
            combined.providers[0].usage.estimated_cost_microusd,
            4_000_000
        );
        assert_eq!(combined.providers[0].usage.total_tokens(), 400);
        assert_eq!(combined.providers[0].sessions, 17);
        assert_eq!(combined.totals.estimated_cost_microusd, 6_000_000);
        assert_eq!(combined.total_sessions, 29);

        assert_eq!(
            spend_entries(&combined),
            vec![
                (shared_group.clone(), 4_000_000),
                (b_codex.clone(), 1_000_000),
                (b_work.clone(), 1_000_000),
            ]
        );
        assert_eq!(
            spend_entries_with_groups(&snapshot, &map),
            spend_entries(&combined)
        );
        assert_eq!(
            spend_entries_with_groups(&snapshot, &BTreeMap::new()),
            spend_entries(&snapshot)
        );

        assert_eq!(
            combined.daily_series[0].by_provider.get(&shared_group),
            Some(&4_000_000)
        );
        assert_eq!(
            combined.day_rows[0]
                .by_provider
                .get(&shared_group)
                .map(|u| u.estimated_cost_microusd),
            Some(4_000_000)
        );
        assert_eq!(combined.model_rows.len(), 2);
        assert_eq!(combined.model_rows[0].provider, Some(shared_group.clone()));
        assert_eq!(combined.model_rows[0].cost_microusd, 3_500_000);
        assert_eq!(combined.model_rows[0].requests, 3);
        assert_eq!(combined.project_rows[0].by_provider.len(), 2);
        assert_eq!(
            combined.project_rows[0]
                .by_provider
                .get(&shared_group)
                .map(|u| u.estimated_cost_microusd),
            Some(2_500_000)
        );

        // Excluding the combined group excludes the entire group cleanly.
        let excluded = exclude_providers(
            &combined,
            &BTreeSet::from([shared_group.clone()]),
            OverviewMetric::Cost,
        );
        assert_eq!(excluded.totals.estimated_cost_microusd, 2_000_000);
        assert_eq!(excluded.total_sessions, 12);
        assert!(
            excluded
                .providers
                .iter()
                .find(|p| p.provider == shared_group)
                .unwrap()
                .excluded
        );
        assert_eq!(excluded.model_rows.len(), 1);
        assert_eq!(excluded.model_rows[0].provider, Some(b_codex));
    }

    #[test]
    fn project_rows_hide_projects_under_ten_cents() {
        let codex = ProviderId::primary(ProviderKind::Codex);
        let claude = ProviderId::primary(ProviderKind::Claude);
        let cost = |microusd| TokenUsage {
            input_tokens: 10,
            requests: 1,
            estimated_cost_microusd: microusd,
            priced_requests: 1,
            ..Default::default()
        };
        let rows = project_rows(
            vec![
                (codex, "big-app".into(), cost(60_000)),
                (claude, "big-app".into(), cost(50_000)),
                (codex, "tiny-app".into(), cost(99_999)),
                (codex, String::new(), cost(200_000)),
            ],
            OverviewMetric::Cost,
            310_000,
        );
        let labels = rows
            .iter()
            .map(|row| (row.label.as_str(), row.cost_microusd, row.unknown))
            .collect::<Vec<_>>();
        assert_eq!(
            labels,
            vec![
                ("big-app", 110_000, false),
                (crate::i18n::tr("unknown-project"), 200_000, true),
            ]
        );
        assert_eq!(rows[0].by_provider.len(), 2);
        // A name is not a folder on this PC, so the row is not clickable.
        assert_eq!(rows[0].path, None);
    }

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
    fn project_overview_snapshots_preserves_tied_ordering_and_zero_daily_buckets() {
        let codex = ProviderId::primary(ProviderKind::Codex);
        let claude = ProviderId::primary(ProviderKind::Claude);
        let cursor = ProviderId::primary(ProviderKind::Cursor);
        let mk = |cost: u64, tokens: u64| TokenUsage {
            input_tokens: tokens,
            requests: 1,
            estimated_cost_microusd: cost,
            priced_requests: u64::from(cost > 0),
            ..Default::default()
        };
        let d1 = NaiveDate::from_ymd_opt(2026, 10, 5).unwrap();
        let d2 = NaiveDate::from_ymd_opt(2026, 10, 6).unwrap();

        let mut data = BTreeMap::new();
        data.insert(
            codex,
            ProviderData {
                models: vec![
                    // Tied cost (500k) with different tokens -> Cost tie breaks by model name.
                    ("model-b".into(), mk(500_000, 900)),
                    ("model-a".into(), mk(500_000, 100)),
                    // Tied tokens (100) with different cost -> Tokens tie breaks by model name.
                    ("model-c".into(), mk(200_000, 100)),
                ],
                projects: vec![
                    // Cost-tied projects with different tokens, plus a tiny project and unknown.
                    ("proj-beta".into(), mk(400_000, 800)),
                    ("proj-alpha".into(), mk(400_000, 200)),
                    ("proj-gamma".into(), mk(150_000, 200)),
                    ("proj-tiny".into(), mk(99_999, 9999)),
                    (String::new(), mk(900_000, 9000)),
                ],
                ..Default::default()
            },
        );
        data.insert(
            cursor,
            ProviderData {
                models: vec![("composer-1".into(), mk(300_000, 500))],
                ..Default::default()
            },
        );

        // Daily series includes a zero-cost, nonzero-token provider bucket on d1.
        let mut daily_by_date = BTreeMap::new();
        daily_by_date.insert(
            d1,
            BTreeMap::from([
                (UsageBucket::Instance(codex), mk(0, 500)),
                (UsageBucket::Instance(claude), mk(100_000, 0)),
            ]),
        );
        daily_by_date.insert(
            d2,
            BTreeMap::from([(UsageBucket::Instance(codex), mk(1_200_000, 1_100))]),
        );

        let mut base = OverviewSnapshot {
            start_date: d1,
            end_date: d2,
            hourly: false,
            providers: vec![
                ProviderOverview {
                    provider: UsageBucket::Instance(codex),
                    sessions: 3,
                    usage: mk(1_200_000, 1_600),
                    ..Default::default()
                },
                ProviderOverview {
                    provider: UsageBucket::Instance(claude),
                    sessions: 1,
                    usage: mk(100_000, 0),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        update_provider_totals(&mut base, &BTreeSet::new());

        let start_hour = hour_window(Local::now()).0;
        let pair = project_overview_snapshots(base, data, daily_by_date, start_hour, false);

        // Daily mode preserves zero entries in daily_series for both metrics.
        assert_eq!(pair.cost.daily_series.len(), 2);
        assert_eq!(pair.tokens.daily_series.len(), 2);
        assert_eq!(
            pair.cost.daily_series[0]
                .by_provider
                .get(&UsageBucket::Instance(codex)),
            Some(&0)
        );
        assert_eq!(
            pair.tokens.daily_series[0]
                .by_provider
                .get(&UsageBucket::Instance(claude)),
            Some(&0)
        );
        assert_eq!(pair.cost.daily_series[0].total, 100_000);
        assert_eq!(pair.tokens.daily_series[0].total, 500);

        // Cost ties preserve canonical BTreeMap order: model-a before model-b.
        let cost_models: Vec<&str> = pair
            .cost
            .model_rows
            .iter()
            .filter(|row| row.provider == Some(UsageBucket::Instance(codex)))
            .map(|row| row.label.as_str())
            .collect();
        assert_eq!(cost_models, vec!["model-a", "model-b", "model-c"]);

        // Tokens ties preserve canonical BTreeMap order: model-a before model-c.
        let token_models: Vec<&str> = pair
            .tokens
            .model_rows
            .iter()
            .filter(|row| row.provider == Some(UsageBucket::Instance(codex)))
            .map(|row| row.label.as_str())
            .collect();
        assert_eq!(token_models, vec!["model-b", "model-a", "model-c"]);

        // Project ties preserve BTreeMap key order, filter < $0.10, and keep unknown last.
        let cost_projects: Vec<(&str, bool)> = pair
            .cost
            .project_rows
            .iter()
            .map(|row| (row.label.as_str(), row.unknown))
            .collect();
        assert_eq!(
            cost_projects,
            vec![
                ("proj-alpha", false),
                ("proj-beta", false),
                ("proj-gamma", false),
                (crate::i18n::tr("unknown-project"), true),
            ]
        );
        let token_projects: Vec<(&str, bool)> = pair
            .tokens
            .project_rows
            .iter()
            .map(|row| (row.label.as_str(), row.unknown))
            .collect();
        assert_eq!(
            token_projects,
            vec![
                ("proj-beta", false),
                ("proj-alpha", false),
                ("proj-gamma", false),
                (crate::i18n::tr("unknown-project"), true),
            ]
        );
    }

    #[test]
    fn project_overview_snapshots_preserves_hourly_zero_buckets_and_24_instants() {
        let codex = ProviderId::primary(ProviderKind::Codex);
        let claude = ProviderId::primary(ProviderKind::Claude);
        let mk = |cost: u64, tokens: u64| TokenUsage {
            input_tokens: tokens,
            requests: 1,
            estimated_cost_microusd: cost,
            priced_requests: u64::from(cost > 0),
            ..Default::default()
        };
        let (start_hour, _) = hour_window(Local::now());
        let h_unpriced = start_hour + Duration::hours(2);
        let h_priced = start_hour + Duration::hours(5);

        let mut data = BTreeMap::new();
        data.insert(
            codex,
            ProviderData {
                // Hour 2 has tokens > 0 but cost == 0 (unpriced).
                hourly: BTreeMap::from([(h_unpriced, mk(0, 750)), (h_priced, mk(250_000, 250))]),
                ..Default::default()
            },
        );
        data.insert(
            claude,
            ProviderData {
                hourly: BTreeMap::from([(h_priced, mk(500_000, 1000))]),
                ..Default::default()
            },
        );

        let mut base = OverviewSnapshot {
            start_date: start_hour.date_naive(),
            end_date: (start_hour + Duration::hours(23)).date_naive(),
            hourly: true,
            providers: vec![
                ProviderOverview {
                    provider: UsageBucket::Instance(claude),
                    sessions: 1,
                    usage: mk(500_000, 1000),
                    ..Default::default()
                },
                ProviderOverview {
                    provider: UsageBucket::Instance(codex),
                    sessions: 2,
                    usage: mk(250_000, 1000),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        update_provider_totals(&mut base, &BTreeSet::new());

        let pair = project_overview_snapshots(base, data, BTreeMap::new(), start_hour, true);

        // Always 24 consecutive UTC-hour instants (survives DST fall-back/spring-forward).
        assert_eq!(pair.cost.daily_series.len(), 24);
        assert_eq!(pair.tokens.daily_series.len(), 24);
        for offset in 0..24 {
            let expected_at = start_hour + Duration::hours(offset as i64);
            assert_eq!(pair.cost.daily_series[offset].at, expected_at);
            assert_eq!(pair.tokens.daily_series[offset].at, expected_at);
        }

        // Hour 2: omitted from cost.daily_series because cost == 0, kept in tokens.daily_series.
        assert!(pair.cost.daily_series[2].by_provider.is_empty());
        assert_eq!(pair.cost.daily_series[2].total, 0);
        assert_eq!(
            pair.tokens.daily_series[2]
                .by_provider
                .get(&UsageBucket::Instance(codex)),
            Some(&750)
        );
        assert_eq!(pair.tokens.daily_series[2].total, 750);

        // Empty hours are filtered out of day_rows, while unpriced hour 2 stays in both day_rows.
        assert_eq!(pair.cost.day_rows.len(), 2);
        assert_eq!(pair.tokens.day_rows.len(), 2);
        assert_eq!(pair.cost.day_rows[1].share, 0.0);
        assert!((pair.tokens.day_rows[1].share - 37.5).abs() < 1e-9);
    }

    #[test]
    fn build_overview_snapshots_empty_and_ineligible_match_single_metric() {
        let limits = ProviderLimits::default();
        let ineligible = [ProviderId::primary(ProviderKind::Copilot)];
        for enabled in [&[][..], &ineligible[..]] {
            for range in [
                OverviewRange::Past24h,
                OverviewRange::SevenDays,
                OverviewRange::ThirtyDays,
                OverviewRange::NinetyDays,
            ] {
                let pair = build_overview_snapshots(&limits, enabled, range);
                let cost = build_overview_snapshot(&limits, enabled, OverviewMetric::Cost, range);
                let tokens =
                    build_overview_snapshot(&limits, enabled, OverviewMetric::Tokens, range);
                assert_snapshot_eq(&pair.cost, &cost);
                assert_snapshot_eq(&pair.tokens, &tokens);
            }
        }
    }

    #[test]
    fn build_overview_snapshots_reads_store_once_for_both_metrics() {
        let Some(root) = std::env::var_os("MINIBAR_OVERVIEW_QUERY_COUNT_ROOT") else {
            let dir = tempfile::tempdir().unwrap();
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            for key in [
                "TMP",
                "TEMP",
                "TMPDIR",
                "CODEX_HOME",
                "MINIBAR_OVERVIEW_QUERY_COUNT_ROOT",
            ] {
                child.env(key, dir.path());
            }
            assert!(
                child
                    .env("MINIBAR_FAKE_PROVIDERS", "1")
                    .args([
                        "--exact",
                        "usage::overview::tests::build_overview_snapshots_reads_store_once_for_both_metrics",
                    ])
                    .status()
                    .unwrap()
                    .success()
            );
            return;
        };

        let db_path = crate::platform::paths::store_db().unwrap();
        assert!(crate::platform::paths::fake_sandbox() && db_path.starts_with(root));
        let _store = store::shared().unwrap();
        let limits = ProviderLimits::default();
        let codex = ProviderId::primary(ProviderKind::Codex);
        let claude = ProviderId::primary(ProviderKind::Claude);

        // Daily mode: 4 store queries per provider produces both Cost & Tokens.
        OVERVIEW_PAIR_STORE_QUERIES.store(0, std::sync::atomic::Ordering::SeqCst);
        let daily_pair = build_overview_snapshots(&limits, &[codex], OverviewRange::ThirtyDays);
        assert_eq!(
            OVERVIEW_PAIR_STORE_QUERIES.load(std::sync::atomic::Ordering::SeqCst),
            4
        );
        // Alternating metric reads execute zero additional DB queries.
        for step in 0..6 {
            let metric = if step % 2 == 0 {
                OverviewMetric::Cost
            } else {
                OverviewMetric::Tokens
            };
            let _ = daily_pair.get(metric);
        }
        assert_eq!(
            OVERVIEW_PAIR_STORE_QUERIES.load(std::sync::atomic::Ordering::SeqCst),
            4
        );

        // Hourly mode: 5 store queries per provider produces both Cost & Tokens.
        OVERVIEW_PAIR_STORE_QUERIES.store(0, std::sync::atomic::Ordering::SeqCst);
        let _hourly_pair = build_overview_snapshots(&limits, &[codex], OverviewRange::Past24h);
        assert_eq!(
            OVERVIEW_PAIR_STORE_QUERIES.load(std::sync::atomic::Ordering::SeqCst),
            5
        );

        // Multi-provider daily mode: 4 queries per provider (8 total for 2 providers).
        OVERVIEW_PAIR_STORE_QUERIES.store(0, std::sync::atomic::Ordering::SeqCst);
        let _two_pair =
            build_overview_snapshots(&limits, &[codex, claude], OverviewRange::SevenDays);
        assert_eq!(
            OVERVIEW_PAIR_STORE_QUERIES.load(std::sync::atomic::Ordering::SeqCst),
            8
        );
    }
}
