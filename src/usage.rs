pub(crate) mod live;
pub mod overview;
pub mod pricing;
pub(crate) mod projects;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs::{self, File},
    io::{BufRead, BufReader, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use chrono::{DateTime, Duration, Local, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::platform::local_time::{
    HOURLY_WINDOW_HOURS, RETENTION_DAYS, hourly_window_start, truncate_hour,
};
use crate::{providers::instances::ProviderId, providers::registry::ProviderKind, store};
use pricing::RequestTokens;

// A different version rebuilds every Codex daily total from the logs. Bump it
// when the scan rules change; they follow T3/ccusage: the first session_meta
// wins, fork/subagent copied history is dropped, and unchanged token_count
// re-emits are ignored.
pub(crate) const CODEX_CACHE_VERSION: u8 = 9;
// Only Claude `assistant` usage lines count, matching T3. Cache reads are
// folded into input tokens only for lines scanned since version 4; bumping the
// version would rebuild from logs Claude Code may already have deleted.
pub(crate) const CLAUDE_CACHE_VERSION: u8 = 4;

/// Locally recorded Codex token usage. This is deliberately derived only from
/// session logs: it never reads credentials or contacts OpenAI directly.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub output_tokens: u64,
    pub requests: u64,
    /// Locally measured or model-priced request cost.
    #[serde(default)]
    pub estimated_cost_microusd: u64,
    #[serde(default)]
    pub priced_requests: u64,
    /// Estimated savings from cached prompt tokens versus uncached input rates.
    #[serde(default)]
    pub cache_savings_microusd: u64,
}

impl TokenUsage {
    /// `cached_input_tokens` is a subset of `input_tokens` in Codex session
    /// records, so it must not be counted twice in the displayed total.
    pub fn total_tokens(&self) -> u64 {
        self.input_tokens.saturating_add(self.output_tokens)
    }

    /// API-rate value is an estimate, not the user's subscription bill.
    pub fn estimated_api_value_usd(&self) -> Option<f64> {
        (self.requests > 0 && self.priced_requests > 0)
            .then(|| crate::format::money::to_usd(self.estimated_cost_microusd))
    }

    pub(crate) fn add(&mut self, other: &Self) {
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.cached_input_tokens = self
            .cached_input_tokens
            .saturating_add(other.cached_input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.requests = self.requests.saturating_add(other.requests);
        self.estimated_cost_microusd = self
            .estimated_cost_microusd
            .saturating_add(other.estimated_cost_microusd);
        self.priced_requests = self.priced_requests.saturating_add(other.priced_requests);
        self.cache_savings_microusd = self
            .cache_savings_microusd
            .saturating_add(other.cache_savings_microusd);
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageStatistics {
    /// Independently cached account histories for providers with multiple accounts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub accounts: BTreeMap<String, UsageStatistics>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Account scope for memoization and stale-response rejection.
    #[serde(default)]
    pub account_id: Option<String>,
    pub today: TokenUsage,
    pub history: TokenUsage,
    pub history_days: u16,
    /// One aggregate per local calendar day, ordered from oldest to newest.
    pub daily: Vec<DailyTokenUsage>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DailyTokenUsage {
    pub date: NaiveDate,
    pub usage: TokenUsage,
}

impl UsageStatistics {
    pub fn has_data(&self) -> bool {
        self.history.requests > 0
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct UsageCache {
    pub(crate) version: u8,
    /// Legacy totals are safe to show immediately, but need one full re-scan
    /// before new rows can use their logged model and service tier.
    #[serde(default)]
    pub(crate) pricing_rebuild_needed: bool,
    pub(crate) files: BTreeMap<String, CachedSessionFile>,
}

/// Shared rollout directories need a partition, even when the two CODEX_HOME
/// paths differ. Only a unique plan can select a secondary instance. Keep
/// ambiguous records on one reader, with the usual login attribution there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum RolloutFilter {
    #[default]
    All,
    Only(String),
    Except(BTreeSet<String>),
    None,
}

impl RolloutFilter {
    fn accepts(&self, plan: Option<&str>) -> bool {
        match self {
            Self::All => true,
            Self::None => false,
            Self::Only(expected) => plan.is_some_and(|p| p.trim().eq_ignore_ascii_case(expected)),
            Self::Except(plans) => {
                !plan.is_some_and(|p| plans.contains(&p.trim().to_ascii_lowercase()))
            }
        }
    }

    fn partition(provider: ProviderId, peers: &[(ProviderId, Option<String>)]) -> Self {
        if peers.len() < 2 {
            return Self::All;
        }
        let owner = peers
            .iter()
            .map(|(id, _)| *id)
            .min_by_key(|id| (!id.is_primary(), id.id()))
            .unwrap();
        let mut unique = BTreeMap::new();
        for (id, plan) in peers {
            let Some(plan) = plan.as_deref().map(str::trim).filter(|p| !p.is_empty()) else {
                // Until all plans are known we cannot establish uniqueness.
                return if provider == owner {
                    Self::All
                } else {
                    Self::None
                };
            };
            unique
                .entry(plan.to_ascii_lowercase())
                .and_modify(|v| *v = None)
                .or_insert(Some(*id));
        }
        if provider == owner {
            let excluded = unique
                .into_iter()
                .filter_map(|(plan, id)| id.filter(|id| *id != owner).map(|_| plan))
                .collect::<BTreeSet<_>>();
            if excluded.is_empty() {
                Self::All
            } else {
                Self::Except(excluded)
            }
        } else {
            unique
                .into_iter()
                .find_map(|(plan, id)| (id == Some(provider)).then_some(Self::Only(plan)))
                .unwrap_or(Self::None)
        }
    }
}

#[derive(Default)]
struct RolloutFilters {
    active: RolloutFilter,
    archived: RolloutFilter,
}

impl RolloutFilters {
    fn load(provider: ProviderId, root: &Path) -> Result<Self> {
        let settings = crate::settings::Settings::read(&crate::platform::paths::settings()?)?;
        let homes: Vec<_> = settings
            .instances
            .iter()
            .filter(|i| i.driver == ProviderKind::Codex && i.enabled && i.collects_usage_stats())
            .map(|i| {
                (
                    i.provider_id(),
                    i.config_folder().unwrap_or_else(codex_home),
                )
            })
            .collect();
        if homes.len() < 2 {
            return Ok(Self::default());
        }
        let plans = store::with_store(|store| {
            homes
                .iter()
                .map(|(id, _)| Ok((*id, store.load_limits(*id)?.and_then(|l| l.plan_type))))
                .collect::<Result<BTreeMap<_, _>>>()
        })?;
        let filter = |dir: &str| {
            let Ok(target) = root.join(dir).canonicalize() else {
                return RolloutFilter::All;
            };
            let peers = homes
                .iter()
                .filter(|(_, home)| home.join(dir).canonicalize().as_ref().ok() == Some(&target))
                .map(|(id, _)| (*id, plans[id].clone()))
                .collect::<Vec<_>>();
            RolloutFilter::partition(provider, &peers)
        };
        Ok(Self {
            active: filter("sessions"),
            archived: filter("archived_sessions"),
        })
    }

    fn for_source(&self, source: &str) -> &RolloutFilter {
        if source.starts_with("archived_sessions/") {
            &self.archived
        } else {
            &self.active
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct CachedSessionFile {
    #[serde(default)]
    pub(crate) filter: RolloutFilter,
    #[serde(default)]
    pub(crate) file_identity: Option<String>,
    /// Number of complete JSONL bytes already incorporated into `daily`.
    pub(crate) offset: u64,
    pub(crate) daily: Vec<DailyTokenUsage>,
    /// The most recent rollout context lets an incremental scan price the next
    /// token_count without reopening the whole session file.
    #[serde(default)]
    pub(crate) current_model: Option<String>,
    #[serde(default)]
    pub(crate) fast_service_tier: bool,
    /// Per-model daily aggregates for the Usage overview breakdown.
    #[serde(default)]
    pub(crate) model_daily: BTreeMap<String, Vec<DailyTokenUsage>>,
    /// JSON of the last counted `last_token_usage`. Codex re-emits an unchanged
    /// token_count on some stream boundaries; identical consecutive payloads
    /// must not be summed (T3 / ccusage).
    #[serde(default)]
    pub(crate) last_usage_signature: Option<String>,
    #[serde(default)]
    pub(crate) saw_session_meta: bool,
    #[serde(default)]
    pub(crate) suppressing_fork_copies: bool,
    #[serde(default)]
    pub(crate) fork_copy_anchor_ms: i64,
    #[serde(default)]
    pub(crate) session_id: String,
    /// Normalized working directory from the rollout's session metadata, for
    /// the per-project breakdown. `None` until looked up; empty when the log
    /// names none.
    #[serde(default)]
    pub(crate) cwd: Option<String>,
    /// True when the stored `cwd` row equals `cwd` and `session_id`.
    #[serde(skip)]
    pub(crate) cwd_persisted: bool,
    /// True when the stored rows for this file are known to equal this value.
    /// Defaults to false so freshly built files are always written; the store
    /// sets it on load and every mutation below clears it.
    #[serde(skip)]
    pub(crate) persisted: bool,
}

impl CachedSessionFile {
    // Offsets and aggregates from before a directory was shared (or before
    // plans were known) must never be reused under a different partition.
    fn set_filter(&mut self, filter: &RolloutFilter) {
        if self.filter != *filter {
            self.reset_scan_state();
            self.filter = filter.clone();
        }
    }

    fn reset_scan_state(&mut self) {
        // A replacement may omit context that existed in the previous log.
        // Keep only the filesystem identity; never inherit its project,
        // pricing model, service tier or event state into the rebuilt scan.
        *self = Self {
            file_identity: self.file_identity.take(),
            filter: std::mem::take(&mut self.filter),
            ..Self::default()
        };
    }

    fn set_cwd(&mut self, cwd: String) {
        if self.cwd.as_deref() != Some(cwd.as_str()) {
            self.cwd = Some(cwd);
            self.cwd_persisted = false;
        }
    }

    fn add(&mut self, timestamp: DateTime<Utc>, usage: TokenUsage, model: Option<&str>) {
        let date = timestamp.with_timezone(&Local).date_naive();
        if let Some(entry) = self.daily.iter_mut().find(|entry| entry.date == date) {
            entry.usage.add(&usage);
        } else {
            self.daily.push(DailyTokenUsage {
                date,
                usage: usage.clone(),
            });
        }
        if let Some(model) = model.map(str::trim).filter(|name| !name.is_empty()) {
            let model_key = model.to_ascii_lowercase();
            let entries = self.model_daily.entry(model_key).or_default();
            if let Some(entry) = entries.iter_mut().find(|entry| entry.date == date) {
                entry.usage.add(&usage);
            } else {
                entries.push(DailyTokenUsage { date, usage });
            }
        }
    }

    fn prune_before(&mut self, oldest: NaiveDate) {
        let rows =
            |file: &Self| file.daily.len() + file.model_daily.values().map(Vec::len).sum::<usize>();
        let before = rows(self);
        self.daily.retain(|entry| entry.date >= oldest);
        self.daily.sort_by_key(|entry| entry.date);
        for entries in self.model_daily.values_mut() {
            entries.retain(|entry| entry.date >= oldest);
            entries.sort_by_key(|entry| entry.date);
        }
        if rows(self) != before {
            self.persisted = false;
        }
    }
}

/// Returns an immediately available snapshot from the persisted local cache.
/// It never opens or scans Codex session logs.
pub fn load_cached_usage_statistics(
    provider: ProviderId,
    history_days: u16,
) -> Result<UsageStatistics> {
    store::with_store(|store| store.load_usage_daily(provider, history_days))
}

/// Incorporates only JSONL bytes appended since the previous scan, persists the
/// cache, and returns the refreshed aggregate. Truncated/replaced files are
/// safely rebuilt from their beginning.
pub fn refresh_usage_statistics(
    provider: ProviderId,
    home: Option<&Path>,
    history_days: u16,
) -> Result<UsageStatistics> {
    // Overview repair and the background worker may both request a scan.
    static SCAN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _scan = SCAN
        .lock()
        .map_err(|_| anyhow::anyhow!("Codex scan lock poisoned"))?;
    if !provider.is_primary() {
        return refresh_instance_usage_statistics(provider, home, history_days);
    }
    let before = store::codex_accounts::identity();
    let attribution = store::with_store(|store| store.initialize_codex_attribution())?;
    let codex_root = home.map_or_else(codex_home, Path::to_path_buf);
    let mut cache = store::with_store(|store| store.load_codex_cache(provider))?;
    if !attribution.ready {
        cache.files.clear();
    }
    if cache.pricing_rebuild_needed {
        // The old aggregate has already been published. Start a clean cache
        // now so re-reading the log cannot double-count it.
        cache.files.clear();
        cache.pricing_rebuild_needed = false;
    }
    if cache.version != CODEX_CACHE_VERSION {
        cache.files.clear();
        cache.pricing_rebuild_needed = false;
        cache.version = CODEX_CACHE_VERSION;
    }
    let filters = RolloutFilters::load(provider, &codex_root)?;
    let files = collect_codex_session_files(&codex_root)?;
    let known_paths: BTreeSet<String> = files.iter().map(|(_, key)| key.clone()).collect();
    cache.files.retain(|path, _| known_paths.contains(path));

    let oldest = Local::now().date_naive() - Duration::days(i64::from(RETENTION_DAYS) - 1);
    let mut account_events = Vec::new();
    let mut rebuilt_sources = Vec::new();
    for (path, key) in files {
        let cached = cache.files.entry(key.clone()).or_default();
        cached.set_filter(filters.for_source(&key));
        // Older caches kept daily totals but dropped per-model rows on load.
        // Rescanning from zero rebuilds the breakdown without double-counting.
        // Current scans only add a daily row together with a non-empty model
        // row, so this fires once for legacy data and never again afterwards.
        if cached.model_daily.is_empty() && !cached.daily.is_empty() {
            cached.reset_scan_state();
        }
        let delta = scan_file_delta(&path, &key, cached)?;
        if delta.rebuilt {
            rebuilt_sources.push(key);
        }
        account_events.extend(
            delta
                .events
                .into_iter()
                .filter(|event| event.timestamp.with_timezone(&Local).date_naive() >= oldest),
        );
        cached.prune_before(oldest);
    }
    cache.version = CODEX_CACHE_VERSION;
    let end = Utc::now();
    let after = store::codex_accounts::identity();
    // Commit attribution before offsets: a failed subsequent cache save can
    // replay these events safely, but can never skip an uncommitted event.
    store::with_store(|store| {
        store.save_account_scan(
            &account_events,
            &rebuilt_sources,
            &attribution,
            &before,
            &after,
            end,
        )
    })?;
    store::with_store(|store| store.save_codex_cache(provider, &cache, Vec::new()))?;
    load_cached_usage_statistics(provider, history_days)
}

/// Additional homes may link their active or archived logs to another home.
fn refresh_instance_usage_statistics(
    provider: ProviderId,
    home: Option<&Path>,
    history_days: u16,
) -> Result<UsageStatistics> {
    let Some(home) = home else {
        return load_cached_usage_statistics(provider, history_days);
    };
    let mut cache = store::with_store(|store| store.load_codex_cache(provider))?;
    if cache.pricing_rebuild_needed || cache.version != CODEX_CACHE_VERSION {
        cache.files.clear();
        cache.pricing_rebuild_needed = false;
        cache.version = CODEX_CACHE_VERSION;
    }
    let filters = RolloutFilters::load(provider, home)?;
    let files = collect_codex_session_files(home)?;
    let known_paths: BTreeSet<String> = files.iter().map(|(_, key)| key.clone()).collect();
    cache.files.retain(|path, _| known_paths.contains(path));
    let oldest = Local::now().date_naive() - Duration::days(i64::from(RETENTION_DAYS) - 1);
    let hourly_from = hourly_window_start(Local::now());
    // One hour of slack for files written just before the window opened.
    let recent_since = std::time::SystemTime::now()
        - std::time::Duration::from_secs((HOURLY_WINDOW_HOURS as u64 + 1) * 3600);
    // SCAN above serializes refreshes, including retiring workers. Keep only
    // recent, still-discovered files, and never retain raw transcript events.
    static HOURLY: std::sync::Mutex<BTreeMap<ProviderId, BTreeMap<PathBuf, HourlyFileScan>>> =
        std::sync::Mutex::new(BTreeMap::new());
    let mut hourly_cache = HOURLY
        .lock()
        .map_err(|_| anyhow::anyhow!("hourly scan lock poisoned"))?;
    let scans = hourly_cache.entry(provider).or_default();
    let paths: BTreeSet<_> = files.iter().map(|(path, _)| path).collect();
    scans.retain(|path, _| paths.contains(path));
    drop(paths);
    let mut hourly = BTreeMap::<DateTime<Local>, TokenUsage>::new();
    for (path, key) in files {
        let cached = cache.files.entry(key.clone()).or_default();
        cached.set_filter(filters.for_source(&key));
        if cached.model_daily.is_empty() && !cached.daily.is_empty() {
            cached.reset_scan_state();
        }
        scan_file_delta(&path, &key, cached)?;
        cached.prune_before(oldest);
        // Keep hourly totals incremental too, while retaining the same recent
        // file selection used by the Past 24h view.
        if fs::metadata(&path)
            .and_then(|meta| meta.modified())
            .is_ok_and(|modified| modified >= recent_since)
        {
            let scan = scans.entry(path.clone()).or_default();
            scan.refresh_filtered(&path, &key, hourly_from, filters.for_source(&key))?;
            for (at, usage) in &scan.hourly {
                hourly.entry(*at).or_default().add(usage);
            }
        } else {
            scans.remove(&path);
        }
    }
    store::with_store(|store| {
        store.save_codex_cache(provider, &cache, hourly.into_iter().collect())
    })?;
    load_cached_usage_statistics(provider, history_days)
}

/// In-memory hourly rollups for additional Codex accounts. The daily scan
/// remains persisted separately; hourly state can always be rebuilt on startup.
#[derive(Default)]
struct HourlyFileScan {
    state: CachedSessionFile,
    hourly: BTreeMap<DateTime<Local>, TokenUsage>,
    modified: Option<std::time::SystemTime>,
    size: u64,
    pricing_generation: u64,
    from: Option<DateTime<Local>>,
}

impl HourlyFileScan {
    #[cfg(test)]
    fn refresh(&mut self, path: &Path, source: &str, from: DateTime<Local>) -> Result<()> {
        self.refresh_filtered(path, source, from, &RolloutFilter::All)
    }

    fn refresh_filtered(
        &mut self,
        path: &Path,
        source: &str,
        from: DateTime<Local>,
        filter: &RolloutFilter,
    ) -> Result<()> {
        let metadata = fs::metadata(path)?;
        let modified = metadata.modified().ok();
        let generation = pricing::catalog_generation();
        // Appends preserve parser/dedupe state. A rewrite, replacement or new
        // price catalog requires a clean rebuild, just as a cold scan does.
        if self.state.filter != *filter
            || self.from.is_some_and(|previous| from < previous)
            || generation != self.pricing_generation
            || metadata.len() < self.size
            || session_file_identity(&metadata) != self.state.file_identity
            || (metadata.len() == self.size && modified != self.modified)
        {
            *self = Self::default();
            self.state.set_filter(filter);
        }
        if self.from.is_some() && metadata.len() == self.size && modified == self.modified {
            // Also skip unchanged unfinished lines; offset intentionally stays
            // before their bytes until a writer appends the terminating newline.
            self.hourly.retain(|at, _| *at >= from);
            self.from = Some(from);
            return Ok(());
        }
        let delta = scan_file_delta(path, source, &mut self.state)?;
        if delta.rebuilt {
            self.hourly.clear();
        }
        for event in delta.events {
            let at = event.timestamp.with_timezone(&Local);
            if at >= from {
                self.hourly
                    .entry(truncate_hour(at))
                    .or_default()
                    .add(&event.usage);
            }
        }
        self.hourly.retain(|at, _| *at >= from);
        // Only the parser's context and offset are needed between refreshes.
        self.state.daily.clear();
        self.state.model_daily.clear();
        self.modified = modified;
        self.size = metadata.len();
        self.pricing_generation = generation;
        self.from = Some(from);
        Ok(())
    }
}

/// Merges same-day rows and builds today/history totals for the requested window.
pub(crate) fn statistics_from_daily(
    days: &[DailyTokenUsage],
    history_days: u16,
) -> UsageStatistics {
    let history_days = history_days.clamp(1, RETENTION_DAYS);
    let today = Local::now().date_naive();
    let first_day = today - Duration::days(i64::from(history_days.saturating_sub(1)));
    let mut daily = BTreeMap::<NaiveDate, TokenUsage>::new();
    for entry in days {
        if entry.date >= first_day && entry.date <= today {
            daily.entry(entry.date).or_default().add(&entry.usage);
        }
    }
    let mut stats = UsageStatistics {
        history_days,
        daily: daily
            .into_iter()
            .map(|(date, usage)| DailyTokenUsage { date, usage })
            .collect(),
        ..Default::default()
    };
    for entry in &stats.daily {
        stats.history.add(&entry.usage);
        if entry.date == today {
            stats.today.add(&entry.usage);
        }
    }
    stats
}

/// Every derived row of one provider: daily totals, recent hours, and the
/// per-model and per-project daily breakdowns. The store replaces all of them
/// together.
#[derive(Clone, Debug, Default)]
pub(crate) struct Rollup {
    pub(crate) daily: Vec<DailyTokenUsage>,
    pub(crate) hourly: Vec<(DateTime<Local>, TokenUsage)>,
    pub(crate) models: Vec<(String, NaiveDate, TokenUsage)>,
    pub(crate) projects: Vec<(String, NaiveDate, TokenUsage)>,
}

/// Folds deduplicated usage events into a [`Rollup`]. Hours are kept only
/// inside the hourly window.
pub(crate) struct RollupBuilder {
    hourly_since: DateTime<Local>,
    daily: BTreeMap<NaiveDate, TokenUsage>,
    hourly: BTreeMap<DateTime<Local>, TokenUsage>,
    models: BTreeMap<(String, NaiveDate), TokenUsage>,
    projects: BTreeMap<(String, NaiveDate), TokenUsage>,
}

impl RollupBuilder {
    pub(crate) fn new(now: DateTime<Local>) -> Self {
        Self {
            hourly_since: hourly_window_start(now),
            daily: BTreeMap::new(),
            hourly: BTreeMap::new(),
            models: BTreeMap::new(),
            projects: BTreeMap::new(),
        }
    }

    /// An event at a known time.
    pub(crate) fn add(
        &mut self,
        at: DateTime<Local>,
        usage: &TokenUsage,
        model: Option<&str>,
        project: Option<&str>,
    ) {
        if at >= self.hourly_since {
            self.hourly.entry(truncate_hour(at)).or_default().add(usage);
        }
        self.add_on(at.date_naive(), usage, model, project);
    }

    /// An event only known by its local date.
    pub(crate) fn add_on(
        &mut self,
        date: NaiveDate,
        usage: &TokenUsage,
        model: Option<&str>,
        project: Option<&str>,
    ) {
        self.daily.entry(date).or_default().add(usage);
        if let Some(model) = model {
            self.models
                .entry((model.to_owned(), date))
                .or_default()
                .add(usage);
        }
        if let Some(project) = project {
            self.projects
                .entry((project.to_owned(), date))
                .or_default()
                .add(usage);
        }
    }

    pub(crate) fn finish(self) -> Rollup {
        let keyed = |rows: BTreeMap<(String, NaiveDate), TokenUsage>| {
            rows.into_iter()
                .map(|((key, date), usage)| (key, date, usage))
                .collect()
        };
        Rollup {
            daily: self
                .daily
                .into_iter()
                .map(|(date, usage)| DailyTokenUsage { date, usage })
                .collect(),
            hourly: self.hourly.into_iter().collect(),
            models: keyed(self.models),
            projects: keyed(self.projects),
        }
    }
}

impl UsageCache {
    /// Codex keeps per-file daily rows; the provider rollup sums them. A log
    /// without a known `cwd` counts toward the unknown project.
    pub(crate) fn rollup(&self, hourly: Vec<(DateTime<Local>, TokenUsage)>) -> Rollup {
        let mut rollup = RollupBuilder::new(Local::now());
        for file in self.files.values() {
            let project = file.cwd.as_deref().unwrap_or_default();
            for entry in &file.daily {
                rollup.add_on(entry.date, &entry.usage, None, Some(project));
            }
            for (model, days) in &file.model_daily {
                for entry in days {
                    rollup
                        .models
                        .entry((model.clone(), entry.date))
                        .or_default()
                        .add(&entry.usage);
                }
            }
        }
        Rollup {
            hourly,
            ..rollup.finish()
        }
    }
}

pub(crate) struct FileDelta {
    pub events: Vec<store::codex_accounts::AccountEvent>,
    pub rebuilt: bool,
}

fn session_file_identity(metadata: &fs::Metadata) -> Option<String> {
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::MetadataExt;
        Some(format!("{}:{}", metadata.dev(), metadata.ino()))
    }
    #[cfg(windows)]
    {
        let _ = metadata;
        None
    }
}

pub(crate) fn scan_file_delta(
    path: &Path,
    source: &str,
    cached: &mut CachedSessionFile,
) -> Result<FileDelta> {
    let mut events = Vec::new();
    let metadata =
        fs::metadata(path).with_context(|| format!("read metadata for {}", path.display()))?;
    let file_size = metadata.len();
    let identity = session_file_identity(&metadata);
    let replaced = identity.is_some() && cached.file_identity != identity;
    let rebuilt = cached.offset == 0 || file_size < cached.offset || replaced;
    if file_size < cached.offset || replaced {
        cached.reset_scan_state();
    }
    if cached.file_identity != identity {
        cached.file_identity = identity;
        cached.persisted = false;
    }
    if file_size == cached.offset {
        backfill_codex_cwd(path, cached);
        return Ok(FileDelta { events, rebuilt });
    }

    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut reader = BufReader::new(file);
    reader
        .seek(SeekFrom::Start(cached.offset))
        .with_context(|| format!("seek {}", path.display()))?;
    let mut offset = cached.offset;
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        let read = reader
            .read_until(b'\n', &mut bytes)
            .with_context(|| format!("read {}", path.display()))?;
        if read == 0 {
            break;
        }
        // Do not advance over an unfinished line. On the next refresh it will
        // be read again once Codex has appended its newline and completed JSON.
        if bytes.last() != Some(&b'\n') {
            break;
        }
        offset = offset.saturating_add(read as u64);
        let Ok(line) = std::str::from_utf8(&bytes) else {
            continue;
        };
        if let Some((timestamp, usage, model)) = ingest_codex_line(line, cached) {
            events.push(store::codex_accounts::AccountEvent {
                source: source.to_owned(),
                offset,
                session: if cached.session_id.is_empty() {
                    source.to_owned()
                } else {
                    cached.session_id.clone()
                },
                timestamp,
                signature: cached.last_usage_signature.clone().unwrap_or_default(),
                model: model.clone().unwrap_or_default(),
                usage: usage.clone(),
            });
            cached.add(timestamp, usage, model.as_deref());
        }
    }
    if offset != cached.offset {
        cached.persisted = false;
    }
    cached.offset = offset;
    backfill_codex_cwd(path, cached);
    Ok(FileDelta { events, rebuilt })
}

/// Logs scanned before projects were tracked already sit past their
/// session_meta line. Read just that header once instead of rescanning.
fn backfill_codex_cwd(path: &Path, cached: &mut CachedSessionFile) {
    if cached.cwd.is_some() {
        return;
    }
    cached.set_cwd(read_codex_cwd(path).unwrap_or_default());
}

fn read_codex_cwd(path: &Path) -> Option<String> {
    let reader = BufReader::new(File::open(path).ok()?);
    // session_meta is the first record; a few lines of slack cover writers
    // that emit a preamble.
    for line in reader.lines().take(8) {
        let line = line.ok()?;
        if !line.contains("\"session_meta\"") {
            continue;
        }
        let event: Value = serde_json::from_str(&line).ok()?;
        if event.get("type").and_then(Value::as_str) == Some("session_meta") {
            return event
                .pointer("/payload/cwd")
                .and_then(Value::as_str)
                .map(crate::usage::projects::normalize_cwd);
        }
    }
    None
}

/// Returns active rollouts plus archived ones. An active path wins when an
/// archive contains the same relative rollout, matching Codex's move/copy
/// behaviour and avoiding duplicate history after archival.
pub(crate) fn collect_codex_session_files(root: &Path) -> Result<Vec<(PathBuf, String)>> {
    let mut active = Vec::new();
    let sessions = root.join("sessions");
    collect_session_files(&sessions, &mut active)?;
    let mut files = Vec::new();
    let mut seen_relative = BTreeSet::new();
    for path in active {
        let key = path
            .strip_prefix(&sessions)
            .expect("active rollout was discovered below sessions")
            .to_string_lossy()
            .into_owned();
        seen_relative.insert(key.clone());
        files.push((path, format!("sessions/{key}")));
    }

    let archived = root.join("archived_sessions");
    let mut archived_files = Vec::new();
    collect_session_files(&archived, &mut archived_files)?;
    for path in archived_files {
        let key = path
            .strip_prefix(&archived)
            .expect("archived rollout was discovered below archived_sessions")
            .to_string_lossy()
            .into_owned();
        if seen_relative.insert(key.clone()) {
            files.push((path, format!("archived_sessions/{key}")));
        }
    }
    Ok(files)
}

fn collect_session_files(root: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    collect_session_files_in(root, files, &mut BTreeSet::new())
}

fn collect_session_files_in(
    root: &Path,
    files: &mut Vec<PathBuf>,
    visited: &mut BTreeSet<PathBuf>,
) -> Result<()> {
    let Ok(identity) = root.canonicalize() else {
        return Ok(());
    };
    if !visited.insert(identity) {
        return Ok(());
    }
    let Ok(entries) = fs::read_dir(root) else {
        return Ok(());
    };
    // Stable ordering keeps the chosen path deterministic when several
    // directory symlinks point to the same logs.
    let mut entries = entries.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.path());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            collect_session_files_in(&path, files, visited)?;
        } else if path
            .extension()
            .is_some_and(|extension| extension == "jsonl")
            && path.is_file()
        {
            files.push(path);
        }
    }
    Ok(())
}

pub(crate) fn codex_home() -> PathBuf {
    std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| directories::BaseDirs::new().map(|dirs| dirs.home_dir().join(".codex")))
        .unwrap_or_else(|| PathBuf::from(".codex"))
}

/// Cheap substring gate before `JSON.parse`, matching T3's `mightCarryUsage`.
fn might_carry_codex_line(line: &str) -> bool {
    line.contains("\"token_count\"")
        || line.contains("\"turn_context\"")
        || line.contains("\"session_meta\"")
        || line.contains("\"thread_settings_applied\"")
}

/// Copied parent history in a forked/subagent rollout is written in one burst
/// (0-40ms gaps). The child's first real turn lands seconds later. One second
/// is the T3 / ccusage split.
const FORK_COPY_MAX_GAP_MS: i64 = 1000;

fn is_forked_session_meta(payload: &Value) -> bool {
    if payload
        .get("forked_from_id")
        .and_then(Value::as_str)
        .is_some()
    {
        return true;
    }
    payload
        .pointer("/source/subagent/thread_spawn/parent_thread_id")
        .and_then(Value::as_str)
        .is_some()
}

fn parse_line_timestamp_ms(event: &Value) -> Option<i64> {
    DateTime::parse_from_rfc3339(event.get("timestamp")?.as_str()?)
        .ok()
        .map(|timestamp| timestamp.timestamp_millis())
}

/// Feeds one Codex rollout line into scan state. Returns a usage event when
/// the line is a real `token_count` that T3/ccusage would keep.
fn ingest_codex_line(
    line: &str,
    cached: &mut CachedSessionFile,
) -> Option<(DateTime<Utc>, TokenUsage, Option<String>)> {
    if !might_carry_codex_line(line) {
        return None;
    }
    let event: Value = serde_json::from_str(line).ok()?;
    let payload = event.get("payload")?;
    let event_type = event.get("type").and_then(Value::as_str);

    if event_type == Some("session_meta") {
        if cached.saw_session_meta {
            return None;
        }
        cached.saw_session_meta = true;
        let id = payload
            .get("id")
            .or_else(|| payload.get("session_id"))
            .and_then(Value::as_str);
        if let Some(id) = id {
            cached.session_id = id.to_owned();
        }
        if let Some(cwd) = payload.get("cwd").and_then(Value::as_str) {
            cached.set_cwd(crate::usage::projects::normalize_cwd(cwd));
        }
        if let Some(timestamp_ms) = parse_line_timestamp_ms(&event)
            && is_forked_session_meta(payload)
        {
            cached.suppressing_fork_copies = true;
            cached.fork_copy_anchor_ms = timestamp_ms;
        }
        return None;
    }

    if event_type == Some("turn_context") {
        if let Some(model) = payload.get("model").and_then(Value::as_str).map(str::trim)
            && !model.is_empty()
        {
            cached.current_model = Some(model.to_owned());
        }
        if cached.cwd.as_deref().is_none_or(str::is_empty)
            && let Some(cwd) = payload.get("cwd").and_then(Value::as_str)
        {
            cached.set_cwd(crate::usage::projects::normalize_cwd(cwd));
        }
        return None;
    }

    if event_type == Some("event_msg")
        && payload.get("type").and_then(Value::as_str) == Some("thread_settings_applied")
    {
        let tier = payload
            .pointer("/thread_settings/service_tier")
            .or_else(|| payload.get("service_tier"))
            .and_then(Value::as_str)
            .map(str::trim);
        if let Some(tier) = tier {
            cached.fast_service_tier = matches!(tier, "fast" | "priority");
        }
        return None;
    }

    if payload.get("type").and_then(Value::as_str) != Some("token_count") {
        return None;
    }

    let timestamp = DateTime::parse_from_rfc3339(event.get("timestamp")?.as_str()?)
        .ok()?
        .with_timezone(&Utc);
    let usage = event.pointer("/payload/info/last_token_usage")?;
    let model = usage
        .get("model")
        .or_else(|| usage.get("model_name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .or_else(|| cached.current_model.clone());
    // T3 skips token_count before a model is known so a later re-emit after
    // turn_context is not discarded as a duplicate of an unpriced event.
    if model.as_deref().is_none_or(str::is_empty) {
        return None;
    }

    let signature = usage.to_string();
    if cached.last_usage_signature.as_deref() == Some(signature.as_str()) {
        return None;
    }
    cached.last_usage_signature = Some(signature);

    let timestamp_ms = timestamp.timestamp_millis();
    if cached.suppressing_fork_copies {
        if timestamp_ms - cached.fork_copy_anchor_ms < FORK_COPY_MAX_GAP_MS {
            cached.fork_copy_anchor_ms = timestamp_ms;
            return None;
        }
        cached.suppressing_fork_copies = false;
    }

    // Advance the signature and fork state for every record, including
    // re-emissions that carry different rate-limit metadata.
    if !cached.filter.accepts(
        payload
            .pointer("/rate_limits/plan_type")
            .and_then(Value::as_str),
    ) {
        return None;
    }
    let token = |name: &str| usage.get(name).and_then(Value::as_u64).unwrap_or(0);
    let input_tokens = token("input_tokens");
    let cached_input_tokens = token("cached_input_tokens").max(token("cache_read_input_tokens"));
    let cache_creation_tokens = token("cache_write_input_tokens");
    let output_tokens = token("output_tokens");
    if input_tokens == 0 && cached_input_tokens == 0 && output_tokens == 0 {
        return None;
    }
    // Codex's `input_tokens` already includes cache reads and writes.
    let tokens = RequestTokens {
        input: input_tokens,
        cache_read: cached_input_tokens,
        cache_creation: cache_creation_tokens,
        output: output_tokens,
    };
    let usage = pricing::request_usage(ProviderKind::Codex, model.as_deref(), tokens, None);
    Some((timestamp, usage, model))
}

/// Cached representation of one Claude Code response. Keeping individual
/// messages (rather than just daily totals) lets us suppress the same
/// sidechain/replayed message when it appears in more than one session log.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct CachedClaudeUsageEntry {
    pub(crate) timestamp: DateTime<Utc>,
    pub(crate) message_id: Option<String>,
    pub(crate) request_id: Option<String>,
    pub(crate) is_sidechain: bool,
    pub(crate) has_speed: bool,
    pub(crate) usage: TokenUsage,
    #[serde(default)]
    pub(crate) model: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct ClaudeUsageCache {
    pub(crate) version: u8,
    pub(crate) files: BTreeMap<String, CachedClaudeSessionFile>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct CachedClaudeSessionFile {
    #[serde(default)]
    pub(crate) file_identity: Option<String>,
    /// Number of complete JSONL bytes incorporated into `entries`.
    pub(crate) offset: u64,
    pub(crate) entries: Vec<CachedClaudeUsageEntry>,
    /// `(offset, entry count)` as last stored, when `entries[..count]` is known
    /// to equal the stored rows `0..count`. `None` forces a full rewrite.
    #[serde(skip)]
    pub(crate) persisted: Option<(u64, usize)>,
    /// Normalized working directory named by the log, for the per-project
    /// breakdown. `None` until looked up; empty when the log names none.
    #[serde(default)]
    pub(crate) cwd: Option<String>,
    /// True when the stored `cwd` row equals `cwd`.
    #[serde(skip)]
    pub(crate) cwd_persisted: bool,
}

impl CachedClaudeSessionFile {
    fn set_cwd(&mut self, cwd: String) {
        if self.cwd.as_deref() != Some(cwd.as_str()) {
            self.cwd = Some(cwd);
            self.cwd_persisted = false;
        }
    }
}

/// Returns Claude Code usage from the on-disk cache without opening a log.
pub fn load_cached_claude_usage_statistics(
    provider: ProviderId,
    history_days: u16,
) -> Result<UsageStatistics> {
    store::with_store(|store| store.load_usage_daily(provider, history_days))
}

/// Scans Claude Code's `projects/**/*.jsonl` logs incrementally. The cache is
/// separate from Codex's and stores a byte offset per file, so reopening the
/// popup never causes a full re-read of an ever-growing Claude history.
pub fn refresh_claude_usage_statistics(
    provider: ProviderId,
    config_folder: Option<&Path>,
    history_days: u16,
) -> Result<UsageStatistics> {
    // A retiring worker's scan can still be running when its replacement
    // starts; serialize them so the incremental offsets are not applied twice.
    static SCAN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _scan = SCAN
        .lock()
        .map_err(|_| anyhow::anyhow!("Claude scan lock poisoned"))?;
    let roots = claude_projects_roots(config_folder);
    let files = collect_claude_session_files(&roots);
    // Idle refreshes usually find every log exactly where the last scan left
    // it. Answer those from the stored rollups instead of loading, rebuilding
    // and rewriting every cached event.
    if claude_logs_unchanged(provider, &roots, &files)?
        && !store::with_store(|store| store.claude_rollup_missing(provider))?
    {
        return load_cached_claude_usage_statistics(provider, history_days);
    }
    let mut cache = store::with_store(|store| store.load_claude_cache(provider))?;
    let known_paths: BTreeSet<String> = files
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    drop_foreign_claude_logs(&mut cache, &known_paths, &roots);
    for path in files {
        let key = path.to_string_lossy().into_owned();
        let cached = cache.files.entry(key).or_default();
        scan_claude_file_delta(&path, cached)?;
    }
    // Logs Claude Code already deleted can no longer be read for a `cwd`;
    // their project falls back to a sibling log or the project folder name.
    for (path, cached) in &mut cache.files {
        if cached.cwd.is_none() && !known_paths.contains(path) {
            cached.set_cwd(String::new());
        }
    }
    let oldest = Local::now().date_naive() - Duration::days(i64::from(RETENTION_DAYS) - 1);
    prune_claude_history(&mut cache, &known_paths, oldest);
    cache.version = CLAUDE_CACHE_VERSION;
    let rollup = claude_rollup(&cache);
    store::with_store(|store| {
        store.save_claude_cache(provider, &cache)?;
        store.save_rollup(provider, &rollup, None)
    })?;
    Ok(statistics_from_daily(&rollup.daily, history_days))
}

/// Claude Code deletes old transcripts (30 days by default), but their usage
/// stays counted for the cache's own retention. Only logs outside this
/// instance's folders are dropped: its folder was changed, so they belong to
/// another account.
fn drop_foreign_claude_logs(
    cache: &mut ClaudeUsageCache,
    known_paths: &BTreeSet<String>,
    roots: &[PathBuf],
) {
    cache
        .files
        .retain(|path, _| known_paths.contains(path) || under_any_root(Path::new(path), roots));
}

/// Applies the cache retention to every log, and forgets deleted logs once
/// none of their usage is retained.
fn prune_claude_history(
    cache: &mut ClaudeUsageCache,
    known_paths: &BTreeSet<String>,
    oldest: NaiveDate,
) {
    prune_claude_history_in(cache, known_paths, oldest, &Local);
}

/// Evaluates whether a UTC timestamp falls on or after `oldest` in `tz`.
///
/// Any `chrono::FixedOffset` is strictly within ±24h of UTC (`-86399..=86399`
/// seconds), so a UTC calendar date more than one day away from `oldest`
/// cannot cross `oldest` in any local timezone or across any DST transition.
/// Timestamps within `[oldest - 1 day, oldest + 1 day]` (or when `oldest` is
/// at `NaiveDate::MIN`/`MAX`) fall back to `with_timezone(tz).date_naive()`.
#[inline]
fn claude_entry_retained<Tz: chrono::TimeZone>(
    timestamp: DateTime<Utc>,
    oldest: NaiveDate,
    drop_before: Option<NaiveDate>,
    keep_after: Option<NaiveDate>,
    tz: &Tz,
) -> bool {
    let utc_date = timestamp.date_naive();
    if keep_after.is_some_and(|after| utc_date > after) {
        true
    } else if drop_before.is_some_and(|before| utc_date < before) {
        false
    } else {
        timestamp.with_timezone(tz).date_naive() >= oldest
    }
}

fn prune_claude_history_in<Tz: chrono::TimeZone>(
    cache: &mut ClaudeUsageCache,
    known_paths: &BTreeSet<String>,
    oldest: NaiveDate,
    tz: &Tz,
) {
    let drop_before = oldest.pred_opt();
    let keep_after = oldest.succ_opt();
    for cached in cache.files.values_mut() {
        let before = cached.entries.len();
        cached.entries.retain(|entry| {
            claude_entry_retained(entry.timestamp, oldest, drop_before, keep_after, tz)
        });
        if cached.entries.len() != before {
            // Event ordinals shift, so the stored rows must be rewritten.
            cached.persisted = None;
        }
    }
    cache
        .files
        .retain(|path, cached| !cached.entries.is_empty() || known_paths.contains(path));
}

/// True when the stored scan already covers every current Claude log with its
/// full length incorporated, and holds no log a full refresh would drop.
fn claude_logs_unchanged(
    provider: ProviderId,
    roots: &[PathBuf],
    files: &[PathBuf],
) -> Result<bool> {
    let Some(offsets) = store::with_store(|store| store.load_claude_scan_offsets(provider))? else {
        return Ok(false);
    };
    if !offsets
        .keys()
        .all(|path| under_any_root(Path::new(path), roots))
    {
        return Ok(false);
    }
    Ok(files.iter().all(|path| {
        offsets
            .get(path.to_string_lossy().as_ref())
            .is_some_and(|(offset, identity)| claude_log_matches_scan(path, *offset, identity))
    }))
}

fn claude_log_matches_scan(path: &Path, offset: u64, identity: &Option<String>) -> bool {
    fs::metadata(path)
        .is_ok_and(|meta| meta.len() == offset && session_file_identity(&meta) == *identity)
}

/// Folder below `projects` that holds a Claude log. Claude Code derives it
/// from the session's working directory, so it still identifies the project
/// after the log itself is deleted.
fn claude_project_folder(path: &str) -> Option<&str> {
    let mut parts = path.split(['/', '\\']);
    parts.find(|part| *part == "projects")?;
    parts.next().filter(|part| !part.is_empty())
}

/// Every derived row of a Claude cache, from its deduplicated responses. A
/// log without its own `cwd` (deleted, or no conversation line yet) shares
/// the project of its siblings in the same project folder.
pub(crate) fn claude_rollup(cache: &ClaudeUsageCache) -> Rollup {
    let projects = crate::usage::projects::LogProjects::new(
        cache
            .files
            .iter()
            .map(|(path, file)| (claude_project_folder(path), file.cwd.as_deref())),
    );
    let mut rollup = RollupBuilder::new(Local::now());
    for (path, entry) in deduplicate_claude_entries(cache) {
        let cwd = cache.files.get(path).and_then(|file| file.cwd.as_deref());
        rollup.add(
            entry.timestamp.with_timezone(&Local),
            &entry.usage,
            Some(entry.model.as_deref().unwrap_or("unknown")),
            Some(projects.project(claude_project_folder(path), cwd)),
        );
    }
    rollup.finish()
}

/// Mirrors Claude Code/OpenUsage's duplicate preference: the original message
/// beats a sidechain replay; otherwise retain the richer/larger record. Each
/// surviving entry keeps the log it came from.
fn deduplicate_claude_entries(cache: &ClaudeUsageCache) -> Vec<(&str, &CachedClaudeUsageEntry)> {
    let mut entries: Vec<(&str, &CachedClaudeUsageEntry)> = Vec::new();
    let mut exact = HashMap::<(&str, Option<&str>), usize>::new();
    let mut by_message = HashMap::<&str, Vec<usize>>::new();

    for (path, entry) in cache
        .files
        .iter()
        .flat_map(|(path, file)| file.entries.iter().map(move |entry| (path.as_str(), entry)))
    {
        let Some(message_id) = entry.message_id.as_deref() else {
            entries.push((path, entry));
            continue;
        };
        let key = (message_id, entry.request_id.as_deref());
        let collision = exact.get(&key).copied().or_else(|| {
            by_message.get(message_id).and_then(|indices| {
                indices
                    .iter()
                    .copied()
                    .find(|&index| entry.is_sidechain || entries[index].1.is_sidechain)
            })
        });
        if let Some(index) = collision {
            // Exact message+request repeats: T3 keeps the first. Sidechain
            // collisions across request ids still prefer the original message.
            if exact.contains_key(&key) {
                continue;
            }
            if claude_entry_should_replace(entry, entries[index].1) {
                let previous = entries[index].1;
                if let Some(previous_id) = previous.message_id.as_deref() {
                    exact.remove(&(previous_id, previous.request_id.as_deref()));
                }
                entries[index] = (path, entry);
                exact.insert(key, index);
            }
            continue;
        }

        let index = entries.len();
        entries.push((path, entry));
        exact.insert(key, index);
        by_message.entry(message_id).or_default().push(index);
    }
    entries
}

fn claude_entry_should_replace(
    candidate: &CachedClaudeUsageEntry,
    existing: &CachedClaudeUsageEntry,
) -> bool {
    if candidate.is_sidechain != existing.is_sidechain {
        return existing.is_sidechain;
    }
    let candidate_total = candidate.usage.total_tokens();
    let existing_total = existing.usage.total_tokens();
    candidate_total > existing_total
        || (candidate_total == existing_total && candidate.has_speed && !existing.has_speed)
}

fn scan_claude_file_delta(path: &Path, cached: &mut CachedClaudeSessionFile) -> Result<()> {
    let metadata =
        fs::metadata(path).with_context(|| format!("read metadata for {}", path.display()))?;
    let file_size = metadata.len();
    let identity = session_file_identity(&metadata);
    let replaced = identity.is_some() && cached.file_identity != identity;
    if file_size < cached.offset || replaced {
        cached.offset = 0;
        cached.entries.clear();
        cached.persisted = None;
        cached.cwd = None;
        cached.cwd_persisted = false;
    }
    if cached.file_identity != identity {
        cached.file_identity = identity;
        cached.persisted = None;
    }
    if file_size == cached.offset {
        backfill_claude_cwd(path, cached);
        return Ok(());
    }

    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut reader = BufReader::new(file);
    reader
        .seek(SeekFrom::Start(cached.offset))
        .with_context(|| format!("seek {}", path.display()))?;
    let mut offset = cached.offset;
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        let read = reader
            .read_until(b'\n', &mut bytes)
            .with_context(|| format!("read {}", path.display()))?;
        if read == 0 || bytes.last() != Some(&b'\n') {
            break;
        }
        offset = offset.saturating_add(read as u64);
        if cached.cwd.as_deref().is_none_or(str::is_empty)
            && let Some(cwd) = claude_cwd_from_line(&bytes)
        {
            cached.set_cwd(cwd);
        }
        if !std::str::from_utf8(&bytes).is_ok_and(|line| line.contains("\"usage\"")) {
            continue;
        }
        if let Some(entry) = claude_usage_from_line(&bytes) {
            cached.entries.push(entry);
        }
    }
    cached.offset = offset;
    backfill_claude_cwd(path, cached);
    Ok(())
}

/// Logs scanned before projects were tracked: read from the start until a
/// line names the working directory, once per log.
fn backfill_claude_cwd(path: &Path, cached: &mut CachedClaudeSessionFile) {
    if cached.cwd.is_some() {
        return;
    }
    let mut cwd = String::new();
    if let Ok(file) = File::open(path) {
        let mut reader = BufReader::new(file);
        let mut bytes = Vec::new();
        // Conversation lines all carry `cwd`; the bound only guards logs that
        // hold nothing but snapshots or summaries.
        for _ in 0..64 {
            bytes.clear();
            if !matches!(reader.read_until(b'\n', &mut bytes), Ok(read) if read > 0) {
                break;
            }
            if let Some(found) = claude_cwd_from_line(&bytes) {
                cwd = found;
                break;
            }
        }
    }
    cached.set_cwd(cwd);
}

fn claude_cwd_from_line(line: &[u8]) -> Option<String> {
    #[derive(Deserialize)]
    struct CwdLine {
        cwd: Option<Value>,
    }
    // Cheap substring gate before parsing the line.
    if !line.windows(6).any(|window| window == b"\"cwd\":") {
        return None;
    }
    let event: CwdLine = serde_json::from_slice(line).ok()?;
    let cwd = crate::usage::projects::normalize_cwd(event.cwd.as_ref()?.as_str()?);
    (!cwd.is_empty()).then_some(cwd)
}

/// The few fields a Claude log line contributes. Everything else (message
/// content, tool output, attachments) is skipped while parsing instead of
/// being materialized as a `Value` tree. Scalars stay `Value` so a field of an
/// unexpected type is ignored rather than rejecting the line.
#[derive(Deserialize)]
struct ClaudeLogLine {
    #[serde(rename = "type")]
    kind: Option<Value>,
    timestamp: Option<Value>,
    message: Option<ClaudeLogMessage>,
    #[serde(rename = "requestId")]
    request_id: Option<Value>,
    #[serde(rename = "isSidechain")]
    is_sidechain: Option<Value>,
    #[serde(rename = "costUSD")]
    cost_usd: Option<Value>,
}

#[derive(Deserialize)]
struct ClaudeLogMessage {
    id: Option<Value>,
    model: Option<Value>,
    usage: Option<Value>,
}

/// One assistant response of a Claude log, as both the scanner and repricing
/// read it.
pub(crate) struct ClaudeLine {
    pub(crate) timestamp: DateTime<Utc>,
    pub(crate) message_id: Option<String>,
    pub(crate) request_id: Option<String>,
    pub(crate) is_sidechain: bool,
    pub(crate) has_speed: bool,
    pub(crate) model: String,
    /// Claude's own `input_tokens` excludes cache traffic; `tokens.input`
    /// folds cache reads and writes in, as everywhere else.
    pub(crate) tokens: RequestTokens,
    pub(crate) reported_cost_microusd: Option<u64>,
}

impl ClaudeLine {
    fn into_entry(self) -> CachedClaudeUsageEntry {
        let usage = pricing::request_usage(
            ProviderKind::Claude,
            Some(&self.model),
            self.tokens,
            self.reported_cost_microusd,
        );
        CachedClaudeUsageEntry {
            timestamp: self.timestamp,
            message_id: self.message_id,
            request_id: self.request_id,
            is_sidechain: self.is_sidechain,
            has_speed: self.has_speed,
            usage,
            model: Some(self.model),
        }
    }
}

fn claude_usage_from_line(line: &[u8]) -> Option<CachedClaudeUsageEntry> {
    parse_claude_line(line).map(ClaudeLine::into_entry)
}

pub(crate) fn parse_claude_line(line: &[u8]) -> Option<ClaudeLine> {
    let event: ClaudeLogLine = serde_json::from_slice(line).ok()?;
    if event.kind.as_ref().and_then(Value::as_str) != Some("assistant") {
        return None;
    }
    let timestamp = DateTime::parse_from_rfc3339(event.timestamp.as_ref()?.as_str()?)
        .ok()?
        .with_timezone(&Utc);
    let message = event.message.as_ref()?;
    let usage_json = message.usage.as_ref()?;
    let input_tokens = usage_json.get("input_tokens")?.as_u64()?;
    let output_tokens = usage_json.get("output_tokens")?.as_u64()?;
    let cache_read = usage_json
        .get("cache_read_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cache_creation = usage_json
        .get("cache_creation_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cache_creation_details = usage_json.get("cache_creation");
    let cache_write_5m = cache_creation_details
        .and_then(|value| value.get("ephemeral_5m_input_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(cache_creation);
    let cache_write_1h = cache_creation_details
        .and_then(|value| value.get("ephemeral_1h_input_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cache_creation_tokens = cache_write_5m.saturating_add(cache_write_1h);
    let model = message
        .model
        .as_ref()
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())?;
    let reported_cost_microusd = event
        .cost_usd
        .as_ref()
        .and_then(Value::as_f64)
        .filter(|cost| cost.is_finite() && *cost >= 0.0)
        .map(crate::format::money::from_usd);
    Some(ClaudeLine {
        timestamp,
        message_id: message
            .id
            .as_ref()
            .and_then(Value::as_str)
            .map(str::to_owned),
        request_id: event
            .request_id
            .as_ref()
            .and_then(Value::as_str)
            .map(str::to_owned),
        is_sidechain: event
            .is_sidechain
            .as_ref()
            .and_then(Value::as_bool)
            .unwrap_or(false),
        has_speed: usage_json.get("speed").is_some(),
        model: model.to_owned(),
        tokens: RequestTokens {
            input: input_tokens
                .saturating_add(cache_creation_tokens)
                .saturating_add(cache_read),
            cache_read,
            cache_creation: cache_creation_tokens,
            output: output_tokens,
        },
        reported_cost_microusd,
    })
}

/// The `projects` folders holding an instance's Claude logs. `config_folder`
/// is the instance's own `CLAUDE_CONFIG_DIR`; `None` is this PC's standard
/// login, the same folder its credentials are read from. The process
/// environment is deliberately ignored: Minibar inherits whatever shell or
/// tool launched it, and an unrelated `CLAUDE_CONFIG_DIR` there would make
/// this instance count another account's logs.
pub(crate) fn claude_projects_roots(config_folder: Option<&Path>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(folder) = config_folder {
        roots.push(folder.join("projects"));
    } else if let Some(base) = directories::BaseDirs::new() {
        roots.push(
            base.home_dir()
                .join(".config")
                .join("claude")
                .join("projects"),
        );
        roots.push(base.home_dir().join(".claude").join("projects"));
    }
    roots.dedup();
    roots
}

fn under_any_root(path: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| path.starts_with(root))
}

pub(crate) fn collect_claude_session_files(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for projects in roots {
        let _ = collect_session_files(projects, &mut files);
    }
    files.sort();
    files.dedup();
    files
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn synthetic_codex_line(at: DateTime<Utc>, tokens: u64) -> String {
        format!(
            "{{\"timestamp\":\"{}\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"token_count\",\"info\":{{\"last_token_usage\":{{\"model\":\"gpt-5.4\",\"input_tokens\":{tokens},\"output_tokens\":2}}}}}}}}\n",
            at.to_rfc3339()
        )
    }

    fn full_hourly(path: &Path, from: DateTime<Local>) -> BTreeMap<DateTime<Local>, TokenUsage> {
        let delta = scan_file_delta(path, "fixture", &mut CachedSessionFile::default()).unwrap();
        let mut rows = BTreeMap::<_, TokenUsage>::new();
        for event in delta.events {
            let at = event.timestamp.with_timezone(&Local);
            if at >= from {
                rows.entry(truncate_hour(at)).or_default().add(&event.usage);
            }
        }
        rows
    }

    #[test]
    fn shared_codex_rollout_repartitions_cached_days_and_hours() {
        let main = ProviderId::primary(ProviderKind::Codex);
        let second = ProviderId::new(ProviderKind::Codex, "codex-other");
        let peers = [
            (second, Some("Plus".into())),
            (main, Some("prolite".into())),
        ];
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shared.jsonl");
        let now = Utc::now();
        let from = truncate_hour(now.with_timezone(&Local)) - Duration::hours(1);
        let line = |tokens, plan: &str| {
            let mut event: Value =
                serde_json::from_str(&synthetic_codex_line(now, tokens)).unwrap();
            event["payload"]["rate_limits"] = serde_json::json!({"plan_type": plan});
            format!("{event}\n")
        };
        // Re-emitting the same usage under different metadata is still one request.
        fs::write(
            &path,
            line(10, "prolite")
                + &line(10, "plus")
                + &line(20, "plus")
                + &synthetic_codex_line(now, 30),
        )
        .unwrap();
        let mut cached = CachedSessionFile::default();
        let mut hourly = HourlyFileScan::default();
        scan_file_delta(&path, "fixture", &mut cached).unwrap();
        hourly.refresh(&path, "fixture", from).unwrap();
        assert_eq!(cached.daily[0].usage.requests, 3);
        for (id, expected, requests) in [(main, 40, 2), (second, 20, 1)] {
            let filter = RolloutFilter::partition(id, &peers);
            cached.set_filter(&filter);
            let delta = scan_file_delta(&path, "fixture", &mut cached).unwrap();
            assert!(delta.rebuilt);
            assert_eq!(delta.events.len() as u64, requests);
            assert_eq!(cached.daily[0].usage.input_tokens, expected);
            assert_eq!(cached.model_daily["gpt-5.4"][0].usage.requests, requests);
            hourly
                .refresh_filtered(&path, "fixture", from, &filter)
                .unwrap();
            assert_eq!(
                hourly.hourly.values().next().unwrap(),
                &cached.daily[0].usage
            );
            cached.set_filter(&filter);
            assert!(
                scan_file_delta(&path, "fixture", &mut cached)
                    .unwrap()
                    .events
                    .is_empty()
            );
        }
        cached.set_filter(&RolloutFilter::All);
        scan_file_delta(&path, "fixture", &mut cached).unwrap();
        assert_eq!(cached.daily[0].usage.requests, 3);
    }

    #[test]
    fn shared_codex_ambiguous_plans_count_once_regardless_of_order() {
        let main = ProviderId::primary(ProviderKind::Codex);
        let second = ProviderId::new(ProviderKind::Codex, "codex-other");
        for plan in [Some(" Plus ".into()), None] {
            let peers = [(second, plan), (main, Some("plus".into()))];
            for event in [Some("plus"), Some("unknown"), None] {
                assert!(RolloutFilter::partition(main, &peers).accepts(event));
                assert!(!RolloutFilter::partition(second, &peers).accepts(event));
            }
            assert_eq!(
                RolloutFilter::partition(second, &peers[..1]),
                RolloutFilter::All
            );
        }
    }

    #[test]
    fn hourly_incremental_scan_matches_full_scan_through_log_changes() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.jsonl");
        let now = Utc::now();
        let from = truncate_hour(now.with_timezone(&Local)) - Duration::hours(1);
        let first = synthetic_codex_line(now, 10);
        fs::write(&path, first.repeat(2)).unwrap();
        let mut scan = HourlyFileScan::default();
        scan.refresh(&path, "fixture", from).unwrap();
        assert_eq!(scan.hourly, full_hourly(&path, from));
        assert_eq!(scan.hourly.values().map(|v| v.requests).sum::<u64>(), 1);
        let offset = scan.state.offset;
        scan.refresh(&path, "fixture", from).unwrap();
        assert_eq!(scan.state.offset, offset);
        // Consecutive duplicate suppression survives an incremental boundary.
        let next = synthetic_codex_line(now + Duration::hours(1), 20);
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        write!(file, "{first}{}", next.trim_end()).unwrap();
        scan.refresh(&path, "fixture", from).unwrap();
        assert_eq!(scan.hourly, full_hourly(&path, from));
        writeln!(file).unwrap();
        scan.refresh(&path, "fixture", from).unwrap();
        assert_eq!(scan.hourly, full_hourly(&path, from));
        assert_eq!(
            scan.hourly.values().map(|v| v.input_tokens).sum::<u64>(),
            30
        );
        // Truncation and replacement discard the previous hourly totals.
        fs::write(&path, synthetic_codex_line(now, 7)).unwrap();
        scan.refresh(&path, "fixture", from).unwrap();
        assert_eq!(scan.hourly, full_hourly(&path, from));
        assert_eq!(scan.hourly.values().map(|v| v.input_tokens).sum::<u64>(), 7);
        // A same-length rewrite must invalidate the hourly memo even on
        // Windows, where session_file_identity is unavailable.
        let modified = scan.modified.unwrap();
        fs::write(&path, synthetic_codex_line(now, 9)).unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(
                fs::FileTimes::new().set_modified(modified + std::time::Duration::from_secs(1)),
            )
            .unwrap();
        scan.refresh(&path, "fixture", from).unwrap();
        assert_eq!(scan.hourly, full_hourly(&path, from));
        assert_eq!(scan.hourly.values().map(|v| v.input_tokens).sum::<u64>(), 9);
        // Catalog updates must reprice all events, not just appended events.
        scan.pricing_generation = u64::MAX;
        scan.hourly.clear();
        scan.refresh(&path, "fixture", from).unwrap();
        assert_eq!(scan.hourly, full_hourly(&path, from));
        scan.refresh(&path, "fixture", from + Duration::hours(3))
            .unwrap();
        assert!(scan.hourly.is_empty());
    }

    #[test]
    fn daily_aggregation_merges_and_filters_without_changing_totals() {
        let today = Local::now().date_naive();
        let usage = TokenUsage {
            input_tokens: 10,
            output_tokens: 3,
            requests: 1,
            ..Default::default()
        };
        let days = [
            today,
            today,
            today - Duration::days(1),
            today - Duration::days(30),
            today + Duration::days(1),
        ];
        let days: Vec<_> = days
            .into_iter()
            .map(|date| DailyTokenUsage {
                date,
                usage: usage.clone(),
            })
            .collect();
        let stats = statistics_from_daily(&days, 7);
        assert_eq!(stats.daily.len(), 2);
        assert_eq!(stats.today.input_tokens, 20);
        assert_eq!(stats.history.total_tokens(), 39);
        assert_eq!(stats.history.requests, 3);
    }

    #[test]
    #[ignore = "synthetic performance measurement; run with --ignored --nocapture"]
    fn benchmark_incremental_hourly() {
        use std::time::Instant;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.jsonl");
        let now = Utc::now();
        let from = truncate_hour(now.with_timezone(&Local)) - Duration::hours(47);
        let transcript: String = (1..=20_000).map(|n| synthetic_codex_line(now, n)).collect();
        fs::write(&path, &transcript).unwrap();
        let mut scan = HourlyFileScan::default();
        scan.refresh(&path, "fixture", from).unwrap();
        let started = Instant::now();
        for _ in 0..10 {
            assert_eq!(full_hourly(&path, from), scan.hourly);
        }
        let full = started.elapsed();
        let started = Instant::now();
        for _ in 0..10 {
            scan.refresh(&path, "fixture", from).unwrap();
        }
        let idle = started.elapsed();
        eprintln!(
            "hourly: 20,000 events, {} bytes, 10 refreshes: full={full:?}, incremental idle={idle:?}",
            transcript.len()
        );
        use std::io::Write;
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(synthetic_codex_line(now, 20_001).as_bytes())
            .unwrap();
        let started = Instant::now();
        scan.refresh(&path, "fixture", from).unwrap();
        let appended = started.elapsed();
        assert_eq!(scan.hourly, full_hourly(&path, from));
        eprintln!("hourly: one appended event refresh={appended:?}");
    }

    #[cfg(not(windows))]
    #[test]
    fn session_scan_only_collects_regular_logs_including_linked_files() {
        use std::os::unix::{ffi::OsStrExt, fs::symlink, net::UnixListener};
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("regular.jsonl");
        fs::write(&file, "fixture").unwrap();
        let linked = root.path().join("linked.jsonl");
        symlink(&file, &linked).unwrap();
        symlink(
            root.path().join("missing"),
            root.path().join("broken.jsonl"),
        )
        .unwrap();
        let fifo = root.path().join("pipe.jsonl");
        let fifo_name = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: fifo_name is a valid NUL-terminated path in our test folder.
        assert_eq!(unsafe { libc::mkfifo(fifo_name.as_ptr(), 0o600) }, 0);
        let _socket = UnixListener::bind(root.path().join("socket.jsonl")).unwrap();
        let mut files = Vec::new();
        collect_session_files(root.path(), &mut files).unwrap();
        assert_eq!(files, vec![linked, file]);
    }

    #[cfg(not(windows))]
    #[test]
    fn session_scan_follows_linked_directories_once_and_stops_cycles() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let logs = root.path().join("logs");
        let external = root.path().join("external");
        fs::create_dir(&logs).unwrap();
        fs::create_dir(&external).unwrap();
        fs::write(external.join("session.jsonl"), "fixture").unwrap();
        symlink(&external, logs.join("a-link")).unwrap();
        symlink(&external, logs.join("b-link")).unwrap();
        symlink(&logs, external.join("cycle")).unwrap();
        let mut files = Vec::new();
        collect_session_files(&logs, &mut files).unwrap();
        assert_eq!(files, vec![logs.join("a-link/session.jsonl")]);
    }

    #[cfg(not(windows))]
    #[test]
    fn claude_same_length_replacement_invalidates_fast_path_and_rebuilds_events() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("claude.jsonl");
        let line = r#"{"type":"assistant","cwd":"/old","timestamp":"2026-07-14T10:00:00Z","message":{"id":"m1","model":"claude-sonnet-4-20250514","usage":{"output_tokens":0,"input_tokens":10}}}"#;
        fs::write(&path, format!("{line}\n")).unwrap();
        let mut cached = CachedClaudeSessionFile::default();
        scan_claude_file_delta(&path, &mut cached).unwrap();
        let identity = cached.file_identity.clone();
        let offset = cached.offset;
        assert!(claude_log_matches_scan(&path, offset, &identity));
        let replacement = root.path().join("replacement");
        fs::write(
            &replacement,
            format!(
                "{}\n",
                line.replace("/old", "/new")
                    .replace(":10}", ":20}")
                    .replace("m1", "m2")
            ),
        )
        .unwrap();
        fs::rename(replacement, &path).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().len(), offset);
        assert!(!claude_log_matches_scan(&path, offset, &identity));
        scan_claude_file_delta(&path, &mut cached).unwrap();
        assert_eq!(cached.entries.len(), 1);
        assert_eq!(cached.entries[0].usage.input_tokens, 20);
        assert_eq!(cached.cwd.as_deref(), Some("/new"));
    }

    #[test]
    fn reads_per_request_token_usage() {
        let line = r#"{"timestamp":"2026-07-14T10:00:00Z","type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":12,"cached_input_tokens":7,"output_tokens":4}}}}"#;
        let mut cached = CachedSessionFile {
            current_model: Some("gpt-5.4".into()),
            ..Default::default()
        };
        let (_, usage, _) = ingest_codex_line(line, &mut cached).unwrap();
        assert_eq!(usage.total_tokens(), 16);
        assert_eq!(usage.requests, 1);
        assert_eq!(usage.priced_requests, 0);
    }

    #[test]
    fn reads_claude_usage_and_uses_its_recorded_cost() {
        let line = r#"{"type":"assistant","timestamp":"2026-07-14T10:00:00Z","requestId":"request-1","message":{"id":"message-1","model":"claude-sonnet-4-20250514","usage":{"input_tokens":100,"cache_read_input_tokens":40,"output_tokens":25,"speed":"standard"}},"costUSD":0.0125}"#;
        let entry = claude_usage_from_line(line.as_bytes()).unwrap();
        assert_eq!(entry.usage.input_tokens, 140);
        assert_eq!(entry.usage.total_tokens(), 165);
        assert_eq!(entry.usage.cached_input_tokens, 40);
        assert_eq!(entry.usage.estimated_api_value_usd(), Some(0.0125));
        assert!(entry.has_speed);
    }

    #[test]
    fn claude_cache_reads_are_a_subset_of_input_even_when_larger_than_raw_input() {
        let line = r#"{"type":"assistant","timestamp":"2026-07-14T10:00:00Z","message":{"id":"m","model":"claude-sonnet-4-20250514","usage":{"input_tokens":3,"cache_read_input_tokens":40000,"cache_creation_input_tokens":10,"output_tokens":5}}}"#;
        let usage = claude_usage_from_line(line.as_bytes()).unwrap().usage;
        assert_eq!(usage.cached_input_tokens, 40_000);
        assert_eq!(usage.input_tokens, 40_013);
    }

    #[test]
    fn ignores_claude_events_that_are_not_assistant_or_have_no_model() {
        assert!(claude_usage_from_line(
            br#"{"type":"result","timestamp":"2026-07-14T10:00:00Z","message":{"id":"message-1","model":"claude-sonnet-4-20250514","usage":{"input_tokens":100,"output_tokens":25}},"costUSD":0.01}"#
        )
        .is_none());
        assert!(claude_usage_from_line(
            br#"{"type":"assistant","timestamp":"2026-07-14T10:00:00Z","message":{"id":"message-1","usage":{"input_tokens":100,"output_tokens":25}},"costUSD":0.01}"#
        )
        .is_none());
    }

    #[test]
    fn claude_exact_message_request_keeps_the_first() {
        let first = CachedClaudeUsageEntry {
            timestamp: Utc::now(),
            message_id: Some("message-1".into()),
            request_id: Some("request-1".into()),
            is_sidechain: false,
            has_speed: false,
            usage: TokenUsage {
                input_tokens: 10,
                output_tokens: 2,
                requests: 1,
                estimated_cost_microusd: 100,
                priced_requests: 1,
                ..Default::default()
            },
            model: Some("claude-sonnet-4-20250514".into()),
        };
        let repeat = CachedClaudeUsageEntry {
            usage: TokenUsage {
                input_tokens: 999,
                output_tokens: 999,
                requests: 1,
                estimated_cost_microusd: 9_999,
                priced_requests: 1,
                ..Default::default()
            },
            ..first.clone()
        };
        let cache = ClaudeUsageCache {
            version: CLAUDE_CACHE_VERSION,
            files: BTreeMap::from([(
                "a.jsonl".into(),
                CachedClaudeSessionFile {
                    offset: 0,
                    entries: vec![first.clone(), repeat],
                    persisted: None,
                    ..Default::default()
                },
            )]),
        };
        let kept = deduplicate_claude_entries(&cache);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].1.usage.input_tokens, 10);
    }

    #[test]
    fn claude_sidechain_replay_does_not_double_count() {
        let original = CachedClaudeUsageEntry {
            timestamp: Utc::now(),
            message_id: Some("message-1".into()),
            request_id: Some("request-parent".into()),
            is_sidechain: false,
            has_speed: true,
            usage: TokenUsage {
                input_tokens: 100,
                output_tokens: 20,
                requests: 1,
                estimated_cost_microusd: 1_000,
                priced_requests: 1,
                ..Default::default()
            },
            model: Some("claude-sonnet-4-20250514".into()),
        };
        let replay = CachedClaudeUsageEntry {
            request_id: Some("request-sidechain".into()),
            is_sidechain: true,
            ..original.clone()
        };
        let cache = ClaudeUsageCache {
            version: CLAUDE_CACHE_VERSION,
            files: BTreeMap::from([
                (
                    "a.jsonl".into(),
                    CachedClaudeSessionFile {
                        offset: 0,
                        entries: vec![original],
                        persisted: None,
                        ..Default::default()
                    },
                ),
                (
                    "b.jsonl".into(),
                    CachedClaudeSessionFile {
                        offset: 0,
                        entries: vec![replay],
                        persisted: None,
                        ..Default::default()
                    },
                ),
            ]),
        };
        assert_eq!(deduplicate_claude_entries(&cache).len(), 1);
    }

    fn claude_entry_at(timestamp: DateTime<Utc>, message_id: &str) -> CachedClaudeUsageEntry {
        CachedClaudeUsageEntry {
            timestamp,
            message_id: Some(message_id.into()),
            request_id: None,
            is_sidechain: false,
            has_speed: false,
            usage: TokenUsage {
                input_tokens: 10,
                requests: 1,
                ..Default::default()
            },
            model: Some("claude-sonnet-4-20250514".into()),
        }
    }

    fn claude_file(entries: Vec<CachedClaudeUsageEntry>) -> CachedClaudeSessionFile {
        CachedClaudeSessionFile {
            offset: 1,
            entries,
            persisted: None,
            ..Default::default()
        }
    }

    fn key(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn deleted_claude_logs_keep_their_usage_inside_the_instance_folder() {
        let root = PathBuf::from(r"C:\Users\me\.claude\projects");
        let live = root.join("a").join("live.jsonl");
        let deleted = root.join("a").join("deleted.jsonl");
        let foreign = PathBuf::from(r"C:\Users\me\.claude-other\projects\b\x.jsonl");
        let now = Utc::now();
        let mut cache = ClaudeUsageCache {
            version: CLAUDE_CACHE_VERSION,
            files: BTreeMap::from([
                (key(&live), claude_file(vec![claude_entry_at(now, "m1")])),
                (key(&deleted), claude_file(vec![claude_entry_at(now, "m2")])),
                (key(&foreign), claude_file(vec![claude_entry_at(now, "m3")])),
            ]),
        };
        let known = BTreeSet::from([key(&live)]);

        drop_foreign_claude_logs(&mut cache, &known, std::slice::from_ref(&root));

        assert!(cache.files.contains_key(&key(&live)));
        assert!(cache.files.contains_key(&key(&deleted)));
        assert!(!cache.files.contains_key(&key(&foreign)));
        assert_eq!(deduplicate_claude_entries(&cache).len(), 2);
    }

    #[test]
    fn deleted_claude_logs_are_forgotten_once_their_usage_expires() {
        let root = PathBuf::from(r"C:\Users\me\.claude\projects");
        let live = root.join("live.jsonl");
        let deleted = root.join("deleted.jsonl");
        let expired = root.join("expired.jsonl");
        let now = Utc::now();
        let old = now - Duration::days(400);
        let mut cache = ClaudeUsageCache {
            version: CLAUDE_CACHE_VERSION,
            files: BTreeMap::from([
                (key(&live), claude_file(vec![claude_entry_at(old, "m1")])),
                (
                    key(&deleted),
                    claude_file(vec![claude_entry_at(old, "m2"), claude_entry_at(now, "m3")]),
                ),
                (key(&expired), claude_file(vec![claude_entry_at(old, "m4")])),
            ]),
        };
        let known = BTreeSet::from([key(&live)]);
        let oldest = Local::now().date_naive() - Duration::days(i64::from(RETENTION_DAYS) - 1);

        prune_claude_history(&mut cache, &known, oldest);

        // A live log keeps its scan offset even with nothing retained.
        assert!(cache.files[&key(&live)].entries.is_empty());
        assert_eq!(cache.files[&key(&deleted)].entries.len(), 1);
        assert!(!cache.files.contains_key(&key(&expired)));
    }

    #[derive(Clone)]
    struct CountingDstTz {
        transition_utc: chrono::NaiveDateTime,
        before: chrono::FixedOffset,
        after: chrono::FixedOffset,
        lookups: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl CountingDstTz {
        fn new(
            transition_utc: DateTime<Utc>,
            before: chrono::FixedOffset,
            after: chrono::FixedOffset,
        ) -> Self {
            Self {
                transition_utc: transition_utc.naive_utc(),
                before,
                after,
                lookups: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            }
        }

        fn lookups(&self) -> usize {
            self.lookups.load(std::sync::atomic::Ordering::Relaxed)
        }

        fn reset_lookups(&self) {
            self.lookups.store(0, std::sync::atomic::Ordering::Relaxed);
        }
    }

    impl TimeZone for CountingDstTz {
        type Offset = chrono::FixedOffset;

        fn from_offset(offset: &Self::Offset) -> Self {
            Self {
                transition_utc: DateTime::<Utc>::UNIX_EPOCH.naive_utc(),
                before: *offset,
                after: *offset,
                lookups: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            }
        }

        fn offset_from_local_date(
            &self,
            _local: &NaiveDate,
        ) -> chrono::MappedLocalTime<Self::Offset> {
            chrono::MappedLocalTime::Single(self.before)
        }

        fn offset_from_local_datetime(
            &self,
            _local: &chrono::NaiveDateTime,
        ) -> chrono::MappedLocalTime<Self::Offset> {
            chrono::MappedLocalTime::Single(self.before)
        }

        fn offset_from_utc_date(&self, utc: &NaiveDate) -> Self::Offset {
            self.offset_from_utc_datetime(&utc.and_hms_opt(0, 0, 0).unwrap())
        }

        fn offset_from_utc_datetime(&self, utc: &chrono::NaiveDateTime) -> Self::Offset {
            self.lookups
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if *utc < self.transition_utc {
                self.before
            } else {
                self.after
            }
        }
    }

    fn boundary_probe_timestamps(oldest: NaiveDate) -> Vec<DateTime<Utc>> {
        let times = [
            (0, 0, 0, 0),
            (0, 0, 1, 0),
            (0, 59, 59, 999_999_999),
            (1, 0, 0, 0),
            (9, 59, 59, 999_999_999),
            (10, 0, 0, 0),
            (11, 59, 59, 999_999_999),
            (12, 0, 0, 0),
            (20, 59, 59, 999_999_999),
            (21, 0, 0, 0),
            (23, 59, 58, 0),
            (23, 59, 59, 999_999_999),
        ];
        let mut out = Vec::new();
        for delta_days in -3..=3 {
            let Some(day) = oldest.checked_add_signed(Duration::days(delta_days)) else {
                continue;
            };
            for (h, m, s, ns) in times {
                out.push(day.and_hms_nano_opt(h, m, s, ns).unwrap().and_utc());
            }
        }
        out
    }

    #[test]
    fn prune_claude_history_matches_direct_timezone_conversion_across_offsets_and_boundaries() {
        let oldest_dates = [
            NaiveDate::from_ymd_opt(2024, 2, 29).unwrap(),
            NaiveDate::from_ymd_opt(2024, 3, 1).unwrap(),
            NaiveDate::from_ymd_opt(2025, 3, 1).unwrap(),
            NaiveDate::from_ymd_opt(2025, 12, 31).unwrap(),
            NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            NaiveDate::from_ymd_opt(2026, 3, 8).unwrap(),
            NaiveDate::from_ymd_opt(2026, 3, 29).unwrap(),
            NaiveDate::from_ymd_opt(2026, 6, 15).unwrap(),
            NaiveDate::from_ymd_opt(2026, 10, 25).unwrap(),
            NaiveDate::from_ymd_opt(2026, 11, 1).unwrap(),
        ];
        let offsets = [
            -86_399, // chrono lower bound (-23:59:59)
            -12 * 3600,
            -8 * 3600,
            -5 * 3600,
            -(3 * 3600 + 1800),
            0,
            3 * 3600,
            5 * 3600 + 1800,
            5 * 3600 + 2700,
            9 * 3600,
            12 * 3600 + 2700,
            13 * 3600,
            14 * 3600,
            86_399, // chrono upper bound (+23:59:59)
        ];

        for oldest in oldest_dates {
            let probes = boundary_probe_timestamps(oldest);

            // Real Local timezone path through prune_claude_history.
            let entries: Vec<_> = probes
                .iter()
                .enumerate()
                .map(|(i, ts)| claude_entry_at(*ts, &format!("local-{i}")))
                .collect();
            let expected_local: Vec<_> = entries
                .iter()
                .filter(|e| e.timestamp.with_timezone(&Local).date_naive() >= oldest)
                .map(|e| e.message_id.clone())
                .collect();
            let mut local_cache = ClaudeUsageCache {
                version: CLAUDE_CACHE_VERSION,
                files: BTreeMap::from([("live.jsonl".into(), claude_file(entries.clone()))]),
            };
            let known = BTreeSet::from(["live.jsonl".to_owned()]);
            prune_claude_history(&mut local_cache, &known, oldest);
            let actual_local: Vec<_> = local_cache.files["live.jsonl"]
                .entries
                .iter()
                .map(|e| e.message_id.clone())
                .collect();
            assert_eq!(actual_local, expected_local, "Local mismatch at {oldest}");

            // Every FixedOffset including ±14h / ±12h and chrono's ±23:59:59 limits.
            for secs in offsets {
                let tz = chrono::FixedOffset::east_opt(secs).unwrap();
                let expected: Vec<_> = entries
                    .iter()
                    .filter(|e| e.timestamp.with_timezone(&tz).date_naive() >= oldest)
                    .map(|e| e.message_id.clone())
                    .collect();
                let mut cache = ClaudeUsageCache {
                    version: CLAUDE_CACHE_VERSION,
                    files: BTreeMap::from([("live.jsonl".into(), claude_file(entries.clone()))]),
                };
                prune_claude_history_in(&mut cache, &known, oldest, &tz);
                let actual: Vec<_> = cache.files["live.jsonl"]
                    .entries
                    .iter()
                    .map(|e| e.message_id.clone())
                    .collect();
                assert_eq!(
                    actual, expected,
                    "FixedOffset({secs}s) mismatch at {oldest}"
                );
            }
        }
    }

    #[test]
    fn prune_claude_history_handles_dst_transitions_day_rollover_and_bypasses_far_dates() {
        let dst_cases = [
            // US spring forward (-05:00 -> -04:00)
            (
                NaiveDate::from_ymd_opt(2026, 3, 8).unwrap(),
                Utc.with_ymd_and_hms(2026, 3, 8, 7, 0, 0).unwrap(),
                chrono::FixedOffset::west_opt(5 * 3600).unwrap(),
                chrono::FixedOffset::west_opt(4 * 3600).unwrap(),
            ),
            // EU fall back (+02:00 -> +01:00)
            (
                NaiveDate::from_ymd_opt(2026, 10, 25).unwrap(),
                Utc.with_ymd_and_hms(2026, 10, 25, 1, 0, 0).unwrap(),
                chrono::FixedOffset::east_opt(2 * 3600).unwrap(),
                chrono::FixedOffset::east_opt(3600).unwrap(),
            ),
            // Midnight DST jump (-04:00 -> -03:00 right at local 00:00)
            (
                NaiveDate::from_ymd_opt(2026, 9, 6).unwrap(),
                Utc.with_ymd_and_hms(2026, 9, 6, 4, 0, 0).unwrap(),
                chrono::FixedOffset::west_opt(4 * 3600).unwrap(),
                chrono::FixedOffset::west_opt(3 * 3600).unwrap(),
            ),
            // Samoa-style dateline jump (-11:00 -> +13:00, skipping an entire calendar day)
            (
                NaiveDate::from_ymd_opt(2011, 12, 30).unwrap(),
                Utc.with_ymd_and_hms(2011, 12, 30, 10, 0, 0).unwrap(),
                chrono::FixedOffset::west_opt(11 * 3600).unwrap(),
                chrono::FixedOffset::east_opt(13 * 3600).unwrap(),
            ),
        ];

        let known = BTreeSet::from(["dst.jsonl".to_owned()]);
        for (oldest, transition_utc, before, after) in dst_cases {
            let tz = CountingDstTz::new(transition_utc, before, after);
            let probes = boundary_probe_timestamps(oldest);
            let entries: Vec<_> = probes
                .iter()
                .enumerate()
                .map(|(i, ts)| claude_entry_at(*ts, &format!("dst-{i}")))
                .collect();
            let expected: Vec<_> = entries
                .iter()
                .filter(|e| e.timestamp.with_timezone(&tz).date_naive() >= oldest)
                .map(|e| e.message_id.clone())
                .collect();

            tz.reset_lookups();
            let mut cache = ClaudeUsageCache {
                version: CLAUDE_CACHE_VERSION,
                files: BTreeMap::from([("dst.jsonl".into(), claude_file(entries.clone()))]),
            };
            prune_claude_history_in(&mut cache, &known, oldest, &tz);

            let actual: Vec<_> = cache.files["dst.jsonl"]
                .entries
                .iter()
                .map(|e| e.message_id.clone())
                .collect();
            assert_eq!(actual, expected, "DST mismatch at {oldest}");

            // Only UTC dates within [oldest - 1, oldest + 1] should hit the timezone.
            let expected_lookups = entries
                .iter()
                .filter(|e| {
                    let d = e.timestamp.date_naive();
                    d >= oldest.pred_opt().unwrap() && d <= oldest.succ_opt().unwrap()
                })
                .count();
            assert_eq!(
                tz.lookups(),
                expected_lookups,
                "far-from-boundary timestamps must bypass timezone lookup at {oldest}"
            );

            // Day rollover on the very next refresh must immediately prune the next day
            // and invalidate `persisted`, with no cached timezone/boundary state.
            let next_oldest = oldest.succ_opt().unwrap();
            cache.files.get_mut("dst.jsonl").unwrap().persisted = Some((1, actual.len()));
            let before_rollover = cache.files["dst.jsonl"].entries.len();
            let expected_next: Vec<_> = cache.files["dst.jsonl"]
                .entries
                .iter()
                .filter(|e| e.timestamp.with_timezone(&tz).date_naive() >= next_oldest)
                .map(|e| e.message_id.clone())
                .collect();
            prune_claude_history_in(&mut cache, &known, next_oldest, &tz);
            let actual_next: Vec<_> = cache.files["dst.jsonl"]
                .entries
                .iter()
                .map(|e| e.message_id.clone())
                .collect();
            assert_eq!(actual_next, expected_next);
            if actual_next.len() != before_rollover {
                assert_eq!(cache.files["dst.jsonl"].persisted, None);
            }
        }
    }

    #[test]
    fn prune_claude_history_handles_extreme_naive_dates_without_overflow() {
        let known = BTreeSet::from(["edge.jsonl".to_owned()]);
        let normal_ts = Utc.with_ymd_and_hms(2026, 6, 15, 12, 0, 0).unwrap();
        let min_plus_one = NaiveDate::MIN
            .succ_opt()
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap()
            .and_utc();
        let max_minus_one_late = NaiveDate::MAX
            .pred_opt()
            .unwrap()
            .and_hms_opt(23, 0, 0)
            .unwrap()
            .and_utc();

        // oldest == NaiveDate::MIN: pred_opt() is None, must not underflow.
        let mut cache = ClaudeUsageCache {
            version: CLAUDE_CACHE_VERSION,
            files: BTreeMap::from([(
                "edge.jsonl".into(),
                claude_file(vec![
                    claude_entry_at(min_plus_one, "min+1"),
                    claude_entry_at(normal_ts, "normal"),
                ]),
            )]),
        };
        prune_claude_history_in(
            &mut cache,
            &known,
            NaiveDate::MIN,
            &chrono::FixedOffset::west_opt(5 * 3600).unwrap(),
        );
        assert_eq!(cache.files["edge.jsonl"].entries.len(), 2);

        // oldest == NaiveDate::MIN + 1: works cleanly.
        let mut cache = ClaudeUsageCache {
            version: CLAUDE_CACHE_VERSION,
            files: BTreeMap::from([(
                "edge.jsonl".into(),
                claude_file(vec![
                    claude_entry_at(min_plus_one, "min+1"),
                    claude_entry_at(normal_ts, "normal"),
                ]),
            )]),
        };
        prune_claude_history_in(
            &mut cache,
            &known,
            NaiveDate::MIN.succ_opt().unwrap(),
            &chrono::FixedOffset::west_opt(5 * 3600).unwrap(),
        );
        assert_eq!(cache.files["edge.jsonl"].entries.len(), 2);

        // oldest == NaiveDate::MAX: succ_opt() is None, must not overflow;
        // NaiveDate::MAX - 1 at 23:00Z rolls into NaiveDate::MAX in UTC+3 and is kept.
        let mut cache = ClaudeUsageCache {
            version: CLAUDE_CACHE_VERSION,
            files: BTreeMap::from([(
                "edge.jsonl".into(),
                claude_file(vec![
                    claude_entry_at(normal_ts, "normal"),
                    claude_entry_at(max_minus_one_late, "max-1-late"),
                ]),
            )]),
        };
        prune_claude_history_in(
            &mut cache,
            &known,
            NaiveDate::MAX,
            &chrono::FixedOffset::east_opt(3 * 3600).unwrap(),
        );
        assert_eq!(cache.files["edge.jsonl"].entries.len(), 1);
        assert_eq!(
            cache.files["edge.jsonl"].entries[0].message_id.as_deref(),
            Some("max-1-late")
        );

        // oldest == NaiveDate::MAX - 1: works cleanly.
        let mut cache = ClaudeUsageCache {
            version: CLAUDE_CACHE_VERSION,
            files: BTreeMap::from([(
                "edge.jsonl".into(),
                claude_file(vec![
                    claude_entry_at(normal_ts, "normal"),
                    claude_entry_at(max_minus_one_late, "max-1-late"),
                ]),
            )]),
        };
        prune_claude_history_in(
            &mut cache,
            &known,
            NaiveDate::MAX.pred_opt().unwrap(),
            &chrono::FixedOffset::east_opt(3 * 3600).unwrap(),
        );
        assert_eq!(cache.files["edge.jsonl"].entries.len(), 1);

        // Extreme UTC timestamps against a normal oldest date do not overflow Local.
        let oldest = NaiveDate::from_ymd_opt(2026, 6, 15).unwrap();
        let mut cache = ClaudeUsageCache {
            version: CLAUDE_CACHE_VERSION,
            files: BTreeMap::from([(
                "edge.jsonl".into(),
                claude_file(vec![
                    claude_entry_at(DateTime::<Utc>::MIN_UTC, "min-utc"),
                    claude_entry_at(DateTime::<Utc>::MAX_UTC, "max-utc"),
                ]),
            )]),
        };
        prune_claude_history(&mut cache, &known, oldest);
        assert_eq!(cache.files["edge.jsonl"].entries.len(), 1);
        assert_eq!(
            cache.files["edge.jsonl"].entries[0].message_id.as_deref(),
            Some("max-utc")
        );
    }

    #[test]
    fn prune_claude_history_preserves_persisted_and_deleted_log_semantics() {
        let oldest = NaiveDate::from_ymd_opt(2026, 6, 15).unwrap();
        let tz = chrono::FixedOffset::east_opt(3 * 3600).unwrap();
        let far_recent = Utc.with_ymd_and_hms(2026, 6, 20, 12, 0, 0).unwrap();
        let boundary_keep = Utc.with_ymd_and_hms(2026, 6, 14, 21, 0, 0).unwrap(); // 2026-06-15 00:00 +03:00
        let boundary_drop = Utc.with_ymd_and_hms(2026, 6, 14, 20, 59, 59).unwrap(); // 2026-06-14 23:59:59 +03:00
        let far_old = Utc.with_ymd_and_hms(2026, 6, 10, 12, 0, 0).unwrap();

        let persisted_file = |offset: u64, entries: Vec<CachedClaudeUsageEntry>| {
            let len = entries.len();
            CachedClaudeSessionFile {
                offset,
                entries,
                persisted: Some((offset, len)),
                ..Default::default()
            }
        };

        let mut cache = ClaudeUsageCache {
            version: CLAUDE_CACHE_VERSION,
            files: BTreeMap::from([
                (
                    "live-unchanged.jsonl".into(),
                    persisted_file(
                        100,
                        vec![
                            claude_entry_at(far_recent, "k1"),
                            claude_entry_at(boundary_keep, "k2"),
                        ],
                    ),
                ),
                (
                    "live-fast-pruned.jsonl".into(),
                    persisted_file(
                        200,
                        vec![
                            claude_entry_at(far_old, "d1"),
                            claude_entry_at(far_recent, "k3"),
                        ],
                    ),
                ),
                (
                    "live-boundary-pruned.jsonl".into(),
                    persisted_file(
                        300,
                        vec![
                            claude_entry_at(boundary_drop, "d2"),
                            claude_entry_at(boundary_keep, "k4"),
                        ],
                    ),
                ),
                (
                    "live-all-pruned.jsonl".into(),
                    persisted_file(400, vec![claude_entry_at(far_old, "d3")]),
                ),
                (
                    "deleted-unchanged.jsonl".into(),
                    persisted_file(500, vec![claude_entry_at(far_recent, "k5")]),
                ),
                (
                    "deleted-partial.jsonl".into(),
                    persisted_file(
                        600,
                        vec![
                            claude_entry_at(boundary_drop, "d4"),
                            claude_entry_at(far_recent, "k6"),
                        ],
                    ),
                ),
                (
                    "deleted-all-fast.jsonl".into(),
                    persisted_file(700, vec![claude_entry_at(far_old, "d5")]),
                ),
                (
                    "deleted-all-boundary.jsonl".into(),
                    persisted_file(800, vec![claude_entry_at(boundary_drop, "d6")]),
                ),
                (
                    "deleted-empty.jsonl".into(),
                    persisted_file(900, Vec::new()),
                ),
            ]),
        };
        let known = BTreeSet::from([
            "live-unchanged.jsonl".to_owned(),
            "live-fast-pruned.jsonl".to_owned(),
            "live-boundary-pruned.jsonl".to_owned(),
            "live-all-pruned.jsonl".to_owned(),
        ]);

        prune_claude_history_in(&mut cache, &known, oldest, &tz);

        assert_eq!(
            cache.files["live-unchanged.jsonl"].persisted,
            Some((100, 2))
        );
        assert_eq!(cache.files["live-unchanged.jsonl"].entries.len(), 2);

        assert_eq!(cache.files["live-fast-pruned.jsonl"].persisted, None);
        assert_eq!(cache.files["live-fast-pruned.jsonl"].entries.len(), 1);

        assert_eq!(cache.files["live-boundary-pruned.jsonl"].persisted, None);
        assert_eq!(cache.files["live-boundary-pruned.jsonl"].entries.len(), 1);

        assert_eq!(cache.files["live-all-pruned.jsonl"].persisted, None);
        assert!(cache.files["live-all-pruned.jsonl"].entries.is_empty());
        assert_eq!(cache.files["live-all-pruned.jsonl"].offset, 400);

        assert_eq!(
            cache.files["deleted-unchanged.jsonl"].persisted,
            Some((500, 1))
        );
        assert_eq!(cache.files["deleted-unchanged.jsonl"].entries.len(), 1);

        assert_eq!(cache.files["deleted-partial.jsonl"].persisted, None);
        assert_eq!(cache.files["deleted-partial.jsonl"].entries.len(), 1);

        assert!(!cache.files.contains_key("deleted-all-fast.jsonl"));
        assert!(!cache.files.contains_key("deleted-all-boundary.jsonl"));
        assert!(!cache.files.contains_key("deleted-empty.jsonl"));
    }

    #[test]
    #[ignore = "synthetic performance measurement; run with --ignored --nocapture"]
    fn benchmark_prune_claude_history() {
        use std::hint::black_box;
        use std::time::{Duration as StdDuration, Instant};

        // Verbatim pre-optimization implementation for apples-to-apples comparison.
        #[inline(never)]
        fn prune_claude_history_baseline(
            cache: &mut ClaudeUsageCache,
            known_paths: &BTreeSet<String>,
            oldest: NaiveDate,
        ) {
            for cached in cache.files.values_mut() {
                let before = cached.entries.len();
                cached
                    .entries
                    .retain(|entry| entry.timestamp.with_timezone(&Local).date_naive() >= oldest);
                if cached.entries.len() != before {
                    cached.persisted = None;
                }
            }
            cache
                .files
                .retain(|path, cached| !cached.entries.is_empty() || known_paths.contains(path));
        }

        fn build_cache(
            files: usize,
            total_events: usize,
            live_files: usize,
            mut ts_for: impl FnMut(usize) -> DateTime<Utc>,
        ) -> (ClaudeUsageCache, BTreeSet<String>) {
            let mut map = BTreeMap::new();
            let mut known = BTreeSet::new();
            let per_file = total_events / files;
            let extra = total_events % files;
            let mut index = 0usize;
            for file_idx in 0..files {
                let count = per_file + usize::from(file_idx < extra);
                let mut entries = Vec::with_capacity(count);
                for _ in 0..count {
                    entries.push(CachedClaudeUsageEntry {
                        timestamp: ts_for(index),
                        message_id: None,
                        request_id: None,
                        is_sidechain: false,
                        has_speed: false,
                        usage: TokenUsage {
                            input_tokens: 100,
                            output_tokens: 20,
                            requests: 1,
                            ..Default::default()
                        },
                        model: None,
                    });
                    index += 1;
                }
                let path = format!("C:\\Users\\me\\.claude\\projects\\p\\file-{file_idx:04}.jsonl");
                if file_idx < live_files {
                    known.insert(path.clone());
                }
                map.insert(
                    path,
                    CachedClaudeSessionFile {
                        offset: 4096,
                        persisted: Some((4096, count)),
                        entries,
                        ..Default::default()
                    },
                );
            }
            (
                ClaudeUsageCache {
                    version: CLAUDE_CACHE_VERSION,
                    files: map,
                },
                known,
            )
        }

        fn assert_same_cache(a: &ClaudeUsageCache, b: &ClaudeUsageCache) {
            assert_eq!(a.files.len(), b.files.len());
            for ((ka, fa), (kb, fb)) in a.files.iter().zip(b.files.iter()) {
                assert_eq!(ka, kb);
                assert_eq!(fa.persisted, fb.persisted);
                assert_eq!(fa.entries.len(), fb.entries.len());
                for (ea, eb) in fa.entries.iter().zip(fb.entries.iter()) {
                    assert_eq!(ea.timestamp, eb.timestamp);
                }
            }
        }

        fn stats(samples: &mut [StdDuration]) -> (f64, f64, f64) {
            samples.sort();
            let ms = |d: StdDuration| d.as_secs_f64() * 1000.0;
            let median = ms(samples[samples.len() / 2]);
            let min = ms(samples[0]);
            let mean = samples.iter().map(|d| ms(*d)).sum::<f64>() / samples.len() as f64;
            (median, mean, min)
        }

        let now = Utc::now();
        let oldest = Local::now().date_naive() - Duration::days(i64::from(RETENTION_DAYS) - 1);
        let boundary_base = oldest
            .pred_opt()
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc();
        let far_old_base = oldest
            .checked_sub_signed(Duration::days(30))
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap()
            .and_utc();

        let scenarios = [
            (
                "small_recent_1k (10 files, 30d window)",
                5,
                51,
                build_cache(10, 1_000, 10, |i| {
                    now - Duration::seconds((i as i64 * 2_592) % (30 * 86_400))
                }),
            ),
            (
                "large_recent_100k (500 files, 30d window)",
                3,
                15,
                build_cache(500, 100_000, 500, |i| {
                    now - Duration::seconds((i as i64 * 25) % (30 * 86_400))
                }),
            ),
            (
                "large_recent_250k (500 files, 30d window)",
                3,
                15,
                build_cache(500, 250_000, 500, |i| {
                    now - Duration::seconds((i as i64 * 10) % (30 * 86_400))
                }),
            ),
            (
                "mixed_100k (recent/expired/boundary mix, 400 live + 100 deleted incl. 50 expiring)",
                3,
                15,
                build_cache(500, 100_000, 400, |i| {
                    if (80_000..90_000).contains(&i) {
                        far_old_base - Duration::seconds((i as i64 * 25) % (60 * 86_400))
                    } else {
                        match i % 20 {
                            0..=8 => now - Duration::seconds((i as i64 * 25) % (30 * 86_400)),
                            9..=17 => {
                                far_old_base - Duration::seconds((i as i64 * 25) % (60 * 86_400))
                            }
                            _ => boundary_base + Duration::seconds((i as i64 * 13) % (3 * 86_400)),
                        }
                    }
                }),
            ),
            (
                "near_boundary_100k (500 files, 100% within +-1d of oldest)",
                3,
                15,
                build_cache(500, 100_000, 500, |i| {
                    boundary_base + Duration::seconds((i as i64 * 7) % (3 * 86_400))
                }),
            ),
            (
                "far_expired_100k (250 live + 250 deleted, 100% >2d older than oldest)",
                3,
                15,
                build_cache(500, 100_000, 250, |i| {
                    far_old_base - Duration::seconds((i as i64 * 25) % (60 * 86_400))
                }),
            ),
        ];

        for (name, warmup, runs, (template, known)) in scenarios {
            // Verify identical behavior before timing.
            let mut check_base = template.clone();
            let mut check_opt = template.clone();
            prune_claude_history_baseline(&mut check_base, &known, oldest);
            prune_claude_history(&mut check_opt, &known, oldest);
            assert_same_cache(&check_base, &check_opt);
            let kept_files = check_opt.files.len();
            let kept_events: usize = check_opt.files.values().map(|f| f.entries.len()).sum();

            for _ in 0..warmup {
                let mut a = template.clone();
                prune_claude_history_baseline(
                    black_box(&mut a),
                    black_box(&known),
                    black_box(oldest),
                );
                black_box(&a);
                let mut b = template.clone();
                prune_claude_history(black_box(&mut b), black_box(&known), black_box(oldest));
                black_box(&b);
            }

            let mut base_times = Vec::with_capacity(runs);
            let mut opt_times = Vec::with_capacity(runs);
            for iter in 0..runs {
                if iter % 2 == 0 {
                    let mut a = template.clone();
                    let started = Instant::now();
                    prune_claude_history_baseline(
                        black_box(&mut a),
                        black_box(&known),
                        black_box(oldest),
                    );
                    base_times.push(started.elapsed());
                    black_box(a);

                    let mut b = template.clone();
                    let started = Instant::now();
                    prune_claude_history(black_box(&mut b), black_box(&known), black_box(oldest));
                    opt_times.push(started.elapsed());
                    black_box(b);
                } else {
                    let mut b = template.clone();
                    let started = Instant::now();
                    prune_claude_history(black_box(&mut b), black_box(&known), black_box(oldest));
                    opt_times.push(started.elapsed());
                    black_box(b);

                    let mut a = template.clone();
                    let started = Instant::now();
                    prune_claude_history_baseline(
                        black_box(&mut a),
                        black_box(&known),
                        black_box(oldest),
                    );
                    base_times.push(started.elapsed());
                    black_box(a);
                }
            }

            let (b_med, b_mean, b_min) = stats(&mut base_times);
            let (o_med, o_mean, o_min) = stats(&mut opt_times);
            let speedup = b_med / o_med.max(1e-9);
            eprintln!(
                "{name}\n  kept: {kept_files} files, {kept_events} events\n  baseline:  median={b_med:.3} ms  mean={b_mean:.3} ms  min={b_min:.3} ms\n  optimized: median={o_med:.3} ms  mean={o_mean:.3} ms  min={o_min:.3} ms\n  speedup:   {speedup:.2}x"
            );
        }
    }

    #[test]
    fn primary_claude_logs_ignore_the_inherited_config_dir() {
        let home = directories::BaseDirs::new()
            .unwrap()
            .home_dir()
            .to_path_buf();
        assert_eq!(
            claude_projects_roots(None),
            vec![
                home.join(".config").join("claude").join("projects"),
                home.join(".claude").join("projects"),
            ]
        );
        let folder = PathBuf::from(r"D:\claude-work");
        assert_eq!(
            claude_projects_roots(Some(&folder)),
            vec![folder.join("projects")]
        );
    }

    #[test]
    fn token_usage_saturates() {
        let usage = TokenUsage {
            input_tokens: u64::MAX,
            cached_input_tokens: 1,
            output_tokens: 1,
            requests: 0,
            ..Default::default()
        };
        assert_eq!(usage.total_tokens(), u64::MAX);
    }

    #[test]
    fn incremental_scan_counts_only_new_complete_lines() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("session.jsonl");
        let context = r#"{"type":"turn_context","payload":{"model":"gpt-5.4"}}"#;
        let first = r#"{"timestamp":"2026-07-14T10:00:00Z","type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":10}}}}"#;
        let second = r#"{"timestamp":"2026-07-14T11:00:00Z","type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"output_tokens":5}}}}"#;
        fs::write(&path, format!("{context}\n{first}\n{second}")).unwrap();

        let mut cached = CachedSessionFile::default();
        let delta = scan_file_delta(&path, "sessions/session.jsonl", &mut cached).unwrap();
        assert!(delta.rebuilt);
        assert_eq!(cached.daily[0].usage.total_tokens(), 10);

        fs::write(&path, format!("{context}\n{first}\n{second}\n")).unwrap();
        let delta = scan_file_delta(&path, "sessions/session.jsonl", &mut cached).unwrap();
        assert!(!delta.rebuilt);
        assert_eq!(delta.events[0].source, "sessions/session.jsonl");
        assert_eq!(cached.daily[0].usage.total_tokens(), 15);
        assert_eq!(cached.daily[0].usage.requests, 2);

        fs::write(&path, format!("{context}\n{first}\n")).unwrap();
        let delta = scan_file_delta(&path, "sessions/session.jsonl", &mut cached).unwrap();
        assert!(delta.rebuilt);
        assert_eq!(delta.events.len(), 1);
        assert_eq!(cached.daily[0].usage.total_tokens(), 10);
        assert_eq!(cached.daily[0].usage.requests, 1);
    }

    #[test]
    fn truncated_codex_log_does_not_inherit_old_project_or_pricing_context() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("session.jsonl");
        fs::write(&path, "{\"type\":\"session_meta\",\"payload\":{\"id\":\"old\",\"cwd\":\"/old-project\"}}\n{\"type\":\"turn_context\",\"payload\":{\"model\":\"gpt-5.4\",\"service_tier\":\"fast\"}}\n").unwrap();
        let mut cached = CachedSessionFile::default();
        scan_file_delta(&path, "source", &mut cached).unwrap();
        assert_eq!(cached.current_model.as_deref(), Some("gpt-5.4"));
        assert_eq!(cached.cwd.as_deref(), Some("/old-project"));
        cached.fast_service_tier = true;
        fs::write(&path, "{}\n").unwrap();
        assert!(
            scan_file_delta(&path, "source", &mut cached)
                .unwrap()
                .rebuilt
        );
        assert_eq!(cached.current_model, None);
        assert!(!cached.fast_service_tier);
        assert_eq!(cached.cwd.as_deref(), Some(""));
        assert!(cached.session_id.is_empty());
    }

    #[cfg(not(windows))]
    #[test]
    fn replacing_a_codex_log_at_the_same_length_rebuilds_cached_usage() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("session.jsonl");
        let line = "{\"timestamp\":\"2026-07-14T10:00:00Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"token_count\",\"info\":{\"last_token_usage\":{\"input_tokens\":10}}}}\n";
        let line =
            format!("{{\"type\":\"turn_context\",\"payload\":{{\"model\":\"gpt-5.4\"}}}}\n{line}");
        fs::write(&path, &line).unwrap();
        let mut cached = CachedSessionFile::default();
        scan_file_delta(&path, "source", &mut cached).unwrap();
        let previous_identity = cached.file_identity.clone();
        let replacement = root.path().join("replacement");
        fs::write(&replacement, line.replace(":10}", ":20}")).unwrap();
        assert_eq!(fs::metadata(&replacement).unwrap().len(), cached.offset);
        fs::rename(replacement, &path).unwrap();
        let delta = scan_file_delta(&path, "source", &mut cached).unwrap();
        assert!(delta.rebuilt);
        assert_ne!(cached.file_identity, previous_identity);
        assert_eq!(cached.daily[0].usage.input_tokens, 20);
        assert_eq!(cached.daily[0].usage.requests, 1);
    }

    fn token_count(input: u64, output: u64, timestamp: &str) -> String {
        format!(
            r#"{{"timestamp":"{timestamp}","type":"event_msg","payload":{{"type":"token_count","info":{{"last_token_usage":{{"input_tokens":{input},"output_tokens":{output}}}}}}}}}"#
        )
    }

    fn session_meta(id: &str, timestamp: &str, forked_from: Option<&str>) -> String {
        let fork = match forked_from {
            Some(parent) => format!(r#","forked_from_id":"{parent}""#),
            None => String::new(),
        };
        format!(
            r#"{{"type":"session_meta","timestamp":"{timestamp}","payload":{{"type":"session_meta","id":"{id}"{fork}}}}}"#
        )
    }

    #[test]
    fn ignores_lines_that_are_not_a_priced_codex_request() {
        let no_model = token_count(10, 1, "2026-08-01T05:00:00.000Z");
        for line in [
            r#"{"type":"event_msg","payload":{"type":"task_started"}}"#,
            no_model.as_str(),
        ] {
            assert!(
                ingest_codex_line(line, &mut CachedSessionFile::default()).is_none(),
                "{line}"
            );
        }
    }

    #[test]
    fn rollup_splits_events_by_hour_day_model_and_project() {
        let now = Local.with_ymd_and_hms(2026, 8, 10, 12, 30, 0).unwrap();
        let today = now.date_naive();
        let old_day = today - Duration::days(5);
        let tokens = |input_tokens| TokenUsage {
            input_tokens,
            requests: 1,
            ..Default::default()
        };
        let mut builder = RollupBuilder::new(now);
        builder.add(
            now - Duration::minutes(25),
            &tokens(1),
            Some("a"),
            Some("p"),
        );
        builder.add(
            now + Duration::minutes(15),
            &tokens(2),
            Some("a"),
            Some("p"),
        );
        builder.add(now - Duration::days(5), &tokens(4), Some("a"), None);
        builder.add_on(today, &tokens(8), None, Some("q"));
        let rollup = builder.finish();

        let hour = Local.with_ymd_and_hms(2026, 8, 10, 12, 0, 0).unwrap();
        let hourly = rollup
            .hourly
            .iter()
            .map(|(at, usage)| (*at, usage.input_tokens))
            .collect::<Vec<_>>();
        // The five-day-old event is outside the hourly window; dated-only
        // events never have an hour.
        assert_eq!(hourly, vec![(hour, 3)]);
        let daily = rollup
            .daily
            .iter()
            .map(|day| (day.date, day.usage.input_tokens, day.usage.requests))
            .collect::<Vec<_>>();
        assert_eq!(daily, vec![(old_day, 4, 1), (today, 11, 3)]);
        let keyed = |rows: &[(String, NaiveDate, TokenUsage)]| {
            rows.iter()
                .map(|(key, date, usage)| (key.clone(), *date, usage.input_tokens))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            keyed(&rollup.models),
            vec![("a".into(), old_day, 4), ("a".into(), today, 3)]
        );
        assert_eq!(
            keyed(&rollup.projects),
            vec![("p".into(), today, 3), ("q".into(), today, 8)]
        );
    }

    #[test]
    fn skips_unchanged_consecutive_token_counts() {
        let mut cached = CachedSessionFile {
            current_model: Some("gpt-5.4".into()),
            ..Default::default()
        };
        assert!(
            ingest_codex_line(&token_count(10, 1, "2026-08-01T05:00:00.000Z"), &mut cached)
                .is_some()
        );
        assert!(
            ingest_codex_line(&token_count(10, 1, "2026-08-01T05:00:00.100Z"), &mut cached)
                .is_none()
        );
    }

    #[test]
    fn forked_rollout_drops_copied_burst_and_keeps_first_real_event() {
        let mut cached = CachedSessionFile::default();
        ingest_codex_line(
            &session_meta("child", "2026-08-01T05:00:00.000Z", Some("parent")),
            &mut cached,
        );
        ingest_codex_line(
            r#"{"type":"turn_context","payload":{"model":"gpt-5.4"}}"#,
            &mut cached,
        );
        assert!(
            ingest_codex_line(
                &token_count(100, 10, "2026-08-01T05:00:00.001Z"),
                &mut cached,
            )
            .is_none()
        );
        let real = ingest_codex_line(
            &token_count(300, 30, "2026-08-01T05:00:06.000Z"),
            &mut cached,
        );
        assert_eq!(real.unwrap().1.output_tokens, 30);
        assert_eq!(cached.session_id, "child");
    }

    #[test]
    fn later_session_meta_does_not_steal_child_id() {
        let mut cached = CachedSessionFile::default();
        ingest_codex_line(
            &session_meta("child", "2026-08-01T05:00:00.000Z", None),
            &mut cached,
        );
        ingest_codex_line(
            &session_meta("parent", "2026-08-01T05:00:00.000Z", None),
            &mut cached,
        );
        assert_eq!(cached.session_id, "child");
    }

    #[test]
    fn codex_session_meta_records_the_working_directory() {
        let mut cached = CachedSessionFile::default();
        ingest_codex_line(
            r#"{"timestamp":"2026-07-14T10:00:00Z","type":"session_meta","payload":{"id":"s","cwd":"/work/app/"}}"#,
            &mut cached,
        );
        assert_eq!(cached.cwd.as_deref(), Some("/work/app"));
        assert!(!cached.cwd_persisted);
        // A later turn in another folder does not move the session.
        ingest_codex_line(
            r#"{"type":"turn_context","payload":{"model":"gpt-5.4","cwd":"/elsewhere"}}"#,
            &mut cached,
        );
        assert_eq!(cached.cwd.as_deref(), Some("/work/app"));
    }

    #[test]
    fn codex_backfill_reads_cwd_from_an_already_scanned_log() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rollout.jsonl");
        std::fs::write(
            &path,
            "{\"type\":\"session_meta\",\"payload\":{\"id\":\"s\",\"cwd\":\"/work/app\"}}\n",
        )
        .unwrap();
        let mut cached = CachedSessionFile {
            offset: std::fs::metadata(&path).unwrap().len(),
            saw_session_meta: true,
            ..Default::default()
        };
        scan_file_delta(&path, "sessions/rollout.jsonl", &mut cached).unwrap();
        assert_eq!(cached.cwd.as_deref(), Some("/work/app"));
    }

    #[test]
    fn claude_projects_dedupe_and_fall_back_to_the_project_folder() {
        let entry = |id: &str, tokens: u64| CachedClaudeUsageEntry {
            timestamp: "2026-07-14T10:00:00Z".parse().unwrap(),
            message_id: Some(id.into()),
            request_id: Some(id.into()),
            is_sidechain: false,
            has_speed: false,
            usage: TokenUsage {
                input_tokens: tokens,
                requests: 1,
                ..Default::default()
            },
            model: Some("claude-sonnet-4-20250514".into()),
        };
        let file = |cwd: &str, entries| CachedClaudeSessionFile {
            entries,
            cwd: Some(cwd.into()),
            ..Default::default()
        };
        let cache = ClaudeUsageCache {
            version: CLAUDE_CACHE_VERSION,
            files: BTreeMap::from([
                (
                    "/h/.claude/projects/-work-app/a.jsonl".into(),
                    file("/work/app", vec![entry("m1", 10)]),
                ),
                // Deleted log: its cwd is unknown, but a sibling names it.
                // The repeated m1 must not be counted twice.
                (
                    "/h/.claude/projects/-work-app/b.jsonl".into(),
                    file("", vec![entry("m1", 10), entry("m2", 5)]),
                ),
                // No log in the folder names a cwd.
                (
                    "/h/.claude/projects/-old-tool/c.jsonl".into(),
                    file("", vec![entry("m3", 2)]),
                ),
            ]),
        };
        let rows = claude_rollup(&cache)
            .projects
            .into_iter()
            .map(|(project, _, usage)| (project, usage.input_tokens))
            .collect::<Vec<_>>();
        assert_eq!(
            rows,
            vec![("-old-tool".to_owned(), 2), ("/work/app".to_owned(), 15)]
        );
    }

    #[test]
    fn claude_cwd_is_read_from_conversation_lines() {
        assert_eq!(
            claude_cwd_from_line(br#"{"type":"user","cwd":"C:\\Dev\\app","message":{}}"#)
                .as_deref(),
            Some(r"C:\Dev\app")
        );
        assert_eq!(claude_cwd_from_line(br#"{"type":"summary"}"#), None);
    }
}
