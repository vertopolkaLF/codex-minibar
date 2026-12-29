//! Account-wide OpenRouter analytics with atomic, persistent daily and hourly caches.
use super::OpenRouterClient;
use crate::platform::local_time::{HOURLY_WINDOW_HOURS, RETENTION_DAYS, truncate_hour};
use crate::{
    providers::instances::ProviderId,
    store::{self, ProviderStore},
    usage::{DailyTokenUsage, Rollup, TokenUsage, UsageStatistics, statistics_from_daily},
};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Duration, Local, NaiveDate, TimeZone, Utc};
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{self, DeserializeSeed, IgnoredAny, MapAccess, Visitor},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashSet},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration as StdDuration, Instant},
};

#[derive(Clone, Default, Serialize, Deserialize)]
struct Cache {
    revision: u64,
    accounts: Vec<String>,
    days: BTreeMap<NaiveDate, CachedDay>,
    #[serde(default)]
    hourly: Option<HourlyCache>,
    #[serde(default)]
    account_data: BTreeMap<String, AccountCache>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct AccountCache {
    identity: String,
    days: BTreeMap<NaiveDate, CachedDay>,
    hourly: Option<HourlyCache>,
    error: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
struct CachedDay {
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    fetched_at: DateTime<Utc>,
    models: BTreeMap<String, TokenUsage>,
}
#[derive(Clone, Serialize, Deserialize)]
struct HourlyCache {
    fetched_at: DateTime<Utc>,
    granularity: String,
    rows: Vec<HourlyRow>,
}
#[derive(Clone, Serialize, Deserialize)]
struct HourlyRow {
    at: DateTime<Utc>,
    model: String,
    usage: TokenUsage,
}

// Anchor to the chart's elapsed-hour grid. Rounding each wall-clock label
// separately misaligns samples across half-hour DST changes (e.g. Lord Howe).
fn window_bucket<T: TimeZone>(
    at: DateTime<Utc>,
    start: DateTime<T>,
    end: DateTime<T>,
) -> Option<DateTime<T>> {
    let elapsed = at.signed_duration_since(&start);
    if elapsed < Duration::zero() || at >= end + Duration::hours(1) {
        return None;
    }
    Some(start + Duration::hours(elapsed.num_hours()))
}

/// Stamped on the provider's usage metadata with each saved analytics cache.
const ANALYTICS_VERSION: u8 = 3;

/// `(model, hour, usage)` rows of the cached analytics in `[start, end]`.
pub(crate) fn hourly_rows(
    store: &ProviderStore,
    provider: ProviderId,
    start: DateTime<Local>,
    end: DateTime<Local>,
) -> Result<Vec<(String, DateTime<Local>, TokenUsage)>> {
    match store.load_openrouter_analytics(provider)? {
        Some(raw) => cached_hourly_rows(&raw, start, end),
        None => Ok(Vec::new()),
    }
}

/// `(model, date, usage)` rows of one account's cached analytics.
pub(crate) fn account_models(
    store: &ProviderStore,
    provider: ProviderId,
    account: &str,
    start: NaiveDate,
    end: NaiveDate,
) -> Result<Vec<(String, NaiveDate, TokenUsage)>> {
    match store.load_openrouter_analytics(provider)? {
        Some(raw) => cached_account_models(&raw, account, start, end),
        None => Ok(Vec::new()),
    }
}

struct HourlyProjection {
    hourly: Option<HourlyCache>,
}

impl<'de> Deserialize<'de> for HourlyProjection {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct HourlyProjectionVisitor;

        impl<'de> Visitor<'de> for HourlyProjectionVisitor {
            type Value = HourlyProjection;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an OpenRouter analytics cache object")
            }

            fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut hourly = None;
                while let Some(key) = map.next_key::<BorrowedStr<'de>>()? {
                    if key.0.as_ref() == "hourly" {
                        if hourly.is_some() {
                            return Err(de::Error::duplicate_field("hourly"));
                        }
                        hourly = Some(map.next_value::<Option<HourlyCache>>()?);
                    } else {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
                Ok(HourlyProjection {
                    hourly: hourly.flatten(),
                })
            }
        }

        deserializer.deserialize_map(HourlyProjectionVisitor)
    }
}

struct BorrowedStr<'de>(Cow<'de, str>);

impl<'de> Deserialize<'de> for BorrowedStr<'de> {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct BorrowedStrVisitor;

        impl<'de> Visitor<'de> for BorrowedStrVisitor {
            type Value = BorrowedStr<'de>;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a string")
            }

            fn visit_borrowed_str<E>(self, v: &'de str) -> std::result::Result<Self::Value, E> {
                Ok(BorrowedStr(Cow::Borrowed(v)))
            }

            fn visit_str<E>(self, v: &str) -> std::result::Result<Self::Value, E> {
                Ok(BorrowedStr(Cow::Owned(v.to_owned())))
            }

            fn visit_string<E>(self, v: String) -> std::result::Result<Self::Value, E> {
                Ok(BorrowedStr(Cow::Owned(v)))
            }
        }

        deserializer.deserialize_str(BorrowedStrVisitor)
    }
}

struct CachedDayModels {
    models: BTreeMap<String, TokenUsage>,
}

impl<'de> Deserialize<'de> for CachedDayModels {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct CachedDayModelsVisitor;

        impl<'de> Visitor<'de> for CachedDayModelsVisitor {
            type Value = CachedDayModels;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a cached OpenRouter day object")
            }

            fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut models = None;
                while let Some(key) = map.next_key::<BorrowedStr<'de>>()? {
                    if key.0.as_ref() == "models" {
                        if models.is_some() {
                            return Err(de::Error::duplicate_field("models"));
                        }
                        models = Some(map.next_value::<BTreeMap<String, TokenUsage>>()?);
                    } else {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
                Ok(CachedDayModels {
                    models: models.ok_or_else(|| de::Error::missing_field("models"))?,
                })
            }
        }

        deserializer.deserialize_map(CachedDayModelsVisitor)
    }
}

struct AccountModelsSeed<'a> {
    id: &'a str,
    start: NaiveDate,
    end: NaiveDate,
}

impl<'de> DeserializeSeed<'de> for AccountModelsSeed<'_> {
    type Value = BTreeMap<NaiveDate, BTreeMap<String, TokenUsage>>;

    fn deserialize<D>(self, deserializer: D) -> std::result::Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct RootVisitor<'a>(AccountModelsSeed<'a>);

        impl<'de> Visitor<'de> for RootVisitor<'_> {
            type Value = BTreeMap<NaiveDate, BTreeMap<String, TokenUsage>>;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an OpenRouter analytics cache object")
            }

            fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut account_data = None;
                while let Some(key) = map.next_key::<BorrowedStr<'de>>()? {
                    if key.0.as_ref() == "account_data" {
                        if account_data.is_some() {
                            return Err(de::Error::duplicate_field("account_data"));
                        }
                        account_data = Some(map.next_value_seed(AccountDataSeed {
                            id: self.0.id,
                            start: self.0.start,
                            end: self.0.end,
                        })?);
                    } else {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
                Ok(account_data.unwrap_or_default())
            }
        }

        deserializer.deserialize_map(RootVisitor(self))
    }
}

struct AccountDataSeed<'a> {
    id: &'a str,
    start: NaiveDate,
    end: NaiveDate,
}

impl<'de> DeserializeSeed<'de> for AccountDataSeed<'_> {
    type Value = BTreeMap<NaiveDate, BTreeMap<String, TokenUsage>>;

    fn deserialize<D>(self, deserializer: D) -> std::result::Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct AccountDataVisitor<'a>(AccountDataSeed<'a>);

        impl<'de> Visitor<'de> for AccountDataVisitor<'_> {
            type Value = BTreeMap<NaiveDate, BTreeMap<String, TokenUsage>>;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an account_data map")
            }

            fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut matched = None;
                while let Some(key) = map.next_key::<BorrowedStr<'de>>()? {
                    if key.0.as_ref() == self.0.id {
                        matched = Some(map.next_value_seed(AccountDaysSeed {
                            start: self.0.start,
                            end: self.0.end,
                        })?);
                    } else {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
                Ok(matched.unwrap_or_default())
            }
        }

        deserializer.deserialize_map(AccountDataVisitor(self))
    }
}

struct AccountDaysSeed {
    start: NaiveDate,
    end: NaiveDate,
}

impl<'de> DeserializeSeed<'de> for AccountDaysSeed {
    type Value = BTreeMap<NaiveDate, BTreeMap<String, TokenUsage>>;

    fn deserialize<D>(self, deserializer: D) -> std::result::Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct AccountVisitor(AccountDaysSeed);

        impl<'de> Visitor<'de> for AccountVisitor {
            type Value = BTreeMap<NaiveDate, BTreeMap<String, TokenUsage>>;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an OpenRouter account cache object")
            }

            fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut days = None;
                while let Some(key) = map.next_key::<BorrowedStr<'de>>()? {
                    if key.0.as_ref() == "days" {
                        if days.is_some() {
                            return Err(de::Error::duplicate_field("days"));
                        }
                        days = Some(map.next_value_seed(DayRangeSeed {
                            start: self.0.start,
                            end: self.0.end,
                        })?);
                    } else {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
                days.ok_or_else(|| de::Error::missing_field("days"))
            }
        }

        deserializer.deserialize_map(AccountVisitor(self))
    }
}

struct DayRangeSeed {
    start: NaiveDate,
    end: NaiveDate,
}

impl<'de> DeserializeSeed<'de> for DayRangeSeed {
    type Value = BTreeMap<NaiveDate, BTreeMap<String, TokenUsage>>;

    fn deserialize<D>(self, deserializer: D) -> std::result::Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct DayRangeVisitor(DayRangeSeed);

        impl<'de> Visitor<'de> for DayRangeVisitor {
            type Value = BTreeMap<NaiveDate, BTreeMap<String, TokenUsage>>;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a map of dates to cached days")
            }

            fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut days = BTreeMap::new();
                while let Some(date) = map.next_key::<NaiveDate>()? {
                    if date >= self.0.start && date <= self.0.end {
                        let day = map.next_value::<CachedDayModels>()?;
                        days.insert(date, day.models);
                    } else {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
                Ok(days)
            }
        }

        deserializer.deserialize_map(DayRangeVisitor(self))
    }
}

fn cached_hourly_rows(
    raw: &str,
    start: DateTime<Local>,
    end: DateTime<Local>,
) -> Result<Vec<(String, DateTime<Local>, TokenUsage)>> {
    let cache: HourlyProjection = serde_json::from_str(raw)?;
    let mut rows = BTreeMap::<(String, DateTime<Local>), TokenUsage>::new();
    if let Some(hourly) = cache.hourly {
        for row in hourly.rows {
            if let Some(at) = window_bucket(row.at, start, end) {
                rows.entry((row.model, at)).or_default().add(&row.usage);
            }
        }
    }
    Ok(rows
        .into_iter()
        .map(|((model, at), usage)| (model, at, usage))
        .collect())
}
fn credential_identity(key: Option<&str>) -> String {
    key.map(|key| format!("{:x}", Sha256::digest(key.as_bytes())))
        .unwrap_or_default()
}

fn sync_accounts(cache: &mut Cache, revision: u64, accounts: &[(String, String)]) {
    // Only a single-account legacy aggregate has an unambiguous owner. Never
    // assign a combined legacy history to the last account in the settings UI.
    if cache.account_data.is_empty()
        && cache.revision == revision
        && accounts.len() == 1
        && cache.accounts == vec![accounts[0].0.clone()]
        && !accounts[0].1.is_empty()
    {
        cache.account_data.insert(
            accounts[0].0.clone(),
            AccountCache {
                identity: accounts[0].1.clone(),
                days: cache.days.clone(),
                hourly: cache.hourly.clone(),
                error: None,
            },
        );
    }
    cache
        .account_data
        .retain(|id, _| accounts.iter().any(|(current, _)| current == id));
    let mut reusable = BTreeMap::<String, AccountCache>::new();
    for account in cache
        .account_data
        .values()
        .filter(|a| !a.identity.is_empty())
    {
        let entry = reusable
            .entry(account.identity.clone())
            .or_insert_with(|| account.clone());
        if account.days.len() > entry.days.len() {
            *entry = account.clone();
        }
    }
    for (id, identity) in accounts {
        let entry = cache.account_data.entry(id.clone()).or_default();
        if let Some(cached) = reusable.get(identity) {
            *entry = cached.clone();
        } else if entry.identity != *identity {
            *entry = AccountCache {
                identity: identity.clone(),
                ..Default::default()
            };
        }
        if identity.is_empty() {
            // Management keys are optional for spending. Clear the synthetic
            // warning from older caches as well as avoiding new warnings.
            entry.error = None;
        }
    }
    cache.revision = revision;
    cache.accounts = accounts.iter().map(|(id, _)| id.clone()).collect();
    cache.accounts.sort();
    combine_accounts(cache);
}

fn combine_accounts(cache: &mut Cache) {
    cache.days.clear();
    cache.hourly = None;
    let mut seen = HashSet::new();
    for account in cache.account_data.values() {
        // The same management key can be entered twice. Display it under both
        // account labels but include its usage only once in provider totals.
        if account.identity.is_empty() || !seen.insert(&account.identity) {
            continue;
        }
        for (&date, day) in &account.days {
            let combined = cache.days.entry(date).or_insert_with(|| CachedDay {
                start: day.start,
                end: day.end,
                fetched_at: day.fetched_at,
                models: BTreeMap::new(),
            });
            combined.fetched_at = combined.fetched_at.min(day.fetched_at);
            for (model, usage) in &day.models {
                combined.models.entry(model.clone()).or_default().add(usage);
            }
        }
        if let Some(hourly) = &account.hourly {
            let combined = cache.hourly.get_or_insert_with(|| HourlyCache {
                fetched_at: hourly.fetched_at,
                granularity: hourly.granularity.clone(),
                rows: Vec::new(),
            });
            combined.fetched_at = combined.fetched_at.min(hourly.fetched_at);
            combined.rows.extend(hourly.rows.clone());
        }
    }
}

fn cache(client: &OpenRouterClient) -> Result<Cache> {
    let raw = store::with_store(|s| s.load_openrouter_analytics(client.provider))?;
    let mut cached: Cache = raw
        .map(|s| serde_json::from_str(&s))
        .transpose()?
        .unwrap_or_default();
    let accounts: Vec<_> = client
        .accounts
        .iter()
        .map(|a| {
            (
                a.id.clone(),
                credential_identity(a.management_key.as_deref()),
            )
        })
        .collect();
    sync_accounts(&mut cached, client.credentials_revision, &accounts);
    Ok(cached)
}

fn daily_rows(days: &BTreeMap<NaiveDate, CachedDay>) -> Vec<DailyTokenUsage> {
    days.iter()
        .map(|(&date, day)| {
            let mut usage = TokenUsage::default();
            for model in day.models.values() {
                usage.add(model);
            }
            DailyTokenUsage { date, usage }
        })
        .collect()
}
fn daily(cache: &Cache) -> Vec<DailyTokenUsage> {
    daily_rows(&cache.days)
}
fn statistics(cache: &Cache, history_days: u16) -> UsageStatistics {
    let mut combined = statistics_from_daily(&daily(cache), history_days);
    for (id, account) in &cache.account_data {
        let mut usage = statistics_from_daily(&daily_rows(&account.days), history_days);
        usage.account_id = Some(id.clone());
        usage.error = account.error.clone();
        combined.accounts.insert(id.clone(), usage);
    }
    combined
}
fn persist(client: &OpenRouterClient, cache: &Cache, at: DateTime<Utc>) -> Result<()> {
    let models: Vec<_> = cache
        .days
        .iter()
        .flat_map(|(&date, day)| {
            day.models
                .iter()
                .map(move |(model, usage)| (model.clone(), date, usage.clone()))
        })
        .collect();
    let rollup = Rollup {
        daily: daily(cache),
        models,
        ..Rollup::default()
    };
    let encoded = serde_json::to_string(cache)?;
    store::with_store(|s| {
        s.save_openrouter_analytics(client.provider, &encoded, ANALYTICS_VERSION, &rollup, at)
    })
}

fn cached_account_models(
    raw: &str,
    id: &str,
    start: NaiveDate,
    end: NaiveDate,
) -> Result<Vec<(String, NaiveDate, TokenUsage)>> {
    ensure!(start <= end, "OpenRouter: invalid cached model date range");
    let mut de = serde_json::Deserializer::from_str(raw);
    let days = AccountModelsSeed { id, start, end }.deserialize(&mut de)?;
    de.end()?;
    Ok(days
        .into_iter()
        .flat_map(|(date, models)| {
            models
                .into_iter()
                .map(move |(model, usage)| (model, date, usage))
        })
        .collect())
}

pub(super) fn load(client: &OpenRouterClient, history_days: u16) -> Result<UsageStatistics> {
    let cached = cache(client)?;
    // Keep overview totals consistent with account removal/key replacement too.
    persist(client, &cached, Utc::now())?;
    Ok(statistics(&cached, history_days))
}
fn boundaries(date: NaiveDate) -> Result<(DateTime<Utc>, DateTime<Utc>)> {
    let midnight = |date: NaiveDate| {
        Local
            .from_local_datetime(&date.and_hms_opt(0, 0, 0).unwrap())
            .earliest()
            .context("OpenRouter: local midnight does not exist in this timezone")
            .map(|d| d.with_timezone(&Utc))
    };
    Ok((
        midnight(date)?,
        midnight(date.succ_opt().context("date overflow")?)?,
    ))
}
fn fresh(day: &CachedDay, start: DateTime<Utc>, end: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    let ttl = if now - end < Duration::days(1) {
        Duration::minutes(5)
    } else {
        Duration::days(1)
    };
    day.start == start && day.end == end && now >= day.fetched_at && now - day.fetched_at < ttl
}
fn wait_for_request(cancelled: &AtomicBool, duration: StdDuration) -> Result<()> {
    let deadline = Instant::now() + duration;
    loop {
        ensure!(
            !cancelled.load(Ordering::Acquire),
            "OpenRouter analytics refresh cancelled"
        );
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(());
        }
        std::thread::sleep(remaining.min(StdDuration::from_millis(100)));
    }
}

fn reserve_request(next: &mut Option<Instant>, now: Instant) -> StdDuration {
    let slot = next.unwrap_or(now).max(now);
    *next = Some(slot + StdDuration::from_millis(1100));
    slot.saturating_duration_since(now)
}

fn query(
    client: &OpenRouterClient,
    key: &str,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    granularity: Option<&str>,
) -> Result<String> {
    let mut body = json!({
        "metrics": ["request_count", "credits_usage", "tokens_prompt", "tokens_completion", "cached_tokens"],
        "dimensions": ["model"],
        "limit": 10000,
        "time_range": {
            "start": start.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            "end": end.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        }
    });
    if let Some(g) = granularity {
        body["granularity"] = json!(g);
    }
    // Shared by all clients, including workers being replaced after a settings edit.
    // Stay below the analytics API's 64 requests/minute limit.
    static NEXT_REQUEST: Mutex<Option<Instant>> = Mutex::new(None);
    for attempt in 0..3 {
        let wait = {
            let mut next = NEXT_REQUEST
                .lock()
                .map_err(|_| anyhow::anyhow!("OpenRouter request limiter unavailable"))?;
            reserve_request(&mut next, Instant::now())
        };
        ensure!(
            wait <= StdDuration::from_secs(61),
            "OpenRouter analytics rate limited; waiting for the server cooldown before retrying"
        );
        wait_for_request(&client.cancelled, wait)?;
        match client
            .agent
            .post("https://openrouter.ai/api/v1/analytics/query")
            .set("Authorization", &format!("Bearer {key}"))
            .set("Content-Type", "application/json")
            .send_string(&body.to_string())
        {
            Ok(response) => {
                return response
                    .into_string()
                    .context("read OpenRouter analytics response");
            }
            Err(ureq::Error::Status(429, response)) => {
                let delay = response
                    .header("Retry-After")
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(60);
                let mut next = NEXT_REQUEST
                    .lock()
                    .map_err(|_| anyhow::anyhow!("OpenRouter request limiter unavailable"))?;
                let retry = Instant::now()
                    .checked_add(StdDuration::from_secs(delay.max(1)))
                    .context("OpenRouter returned an invalid retry delay")?;
                *next = Some(next.unwrap_or(retry).max(retry));
                ensure!(
                    attempt < 2 && delay <= 60,
                    "OpenRouter analytics rate limited; retrying after the server cooldown on the next refresh"
                );
            }
            Err(ureq::Error::Status(401 | 403, _)) => anyhow::bail!(
                "OpenRouter usage stats: save a valid management key in Providers / OpenRouter"
            ),
            // A dropped connection or slow response is usually momentary.
            // Retry it instead of abandoning a long history recovery.
            Err(error @ ureq::Error::Transport(_)) if attempt < 2 => {
                crate::platform::logger::info(format!(
                    "OpenRouter analytics request failed, retrying: {error}"
                ));
            }
            Err(error) => {
                return Err(anyhow::anyhow!(
                    "OpenRouter analytics request failed: {error}"
                ));
            }
        }
    }
    unreachable!("the last request returns its response or error")
}
// The provider card's display period is independent of the Usage tab's range.
// Fetch enough history for every supported overview range, including on upgrades.
fn first_fetch_day(today: NaiveDate, history_days: u16) -> NaiveDate {
    let days = history_days
        .clamp(1, RETENTION_DAYS)
        .max(crate::usage::overview::OVERVIEW_MAX_DAYS);
    today - Duration::days(i64::from(days - 1))
}

/// Most local days one analytics request may cover. A first recovery fetches
/// months of history; one request per day burns the analytics rate limit.
const DAYS_PER_REQUEST: usize = 14;

// Unbucketed queries use coarse UTC rollups. A local day crossing UTC midnight
// can include the same rollup in neighboring days. Hour/minute queries use
// explicit timestamps; each day aggregates only the buckets inside its exact,
// non-overlapping local interval.
fn day_granularity(start: DateTime<Utc>, end: DateTime<Utc>) -> &'static str {
    if start.timestamp().rem_euclid(3600) == 0 && end.timestamp().rem_euclid(3600) == 0 {
        "hour"
    } else {
        "minute"
    }
}

/// A local day that needs fetching: its date and exact UTC interval.
type StaleDay = (NaiveDate, DateTime<Utc>, DateTime<Utc>);

/// Group newest-first stale days into runs of adjacent days that one request
/// can cover. Minute buckets are dense, so those days are still fetched alone.
fn stale_chunks(stale: &[StaleDay]) -> Vec<&[StaleDay]> {
    let hourly = |&(_, start, end): &StaleDay| day_granularity(start, end) == "hour";
    let mut chunks = Vec::new();
    let mut begin = 0;
    for index in 1..=stale.len() {
        let joins = stale.get(index).is_some_and(|older| {
            let (_, newer_start, _) = stale[index - 1];
            older.2 == newer_start
                && index - begin < DAYS_PER_REQUEST
                && hourly(&stale[begin])
                && hourly(older)
        });
        if !joins {
            chunks.push(&stale[begin..index]);
            begin = index;
        }
    }
    chunks
}

fn refresh_account(
    account: &mut AccountCache,
    history_days: u16,
    now: DateTime<Utc>,
    mut fetch: impl FnMut(DateTime<Utc>, DateTime<Utc>, Option<&str>) -> Result<String>,
) -> Result<()> {
    let today = now.with_timezone(&Local).date_naive();
    let first = first_fetch_day(today, history_days);
    // Newest days first: any saved progress contains the useful current usage.
    let mut stale = Vec::new();
    for date in first.iter_days().take_while(|date| *date <= today) {
        let (start, end) = boundaries(date)?;
        if !account
            .days
            .get(&date)
            .is_some_and(|day| fresh(day, start, end, now))
        {
            stale.push((date, start, end));
        }
    }
    stale.reverse();
    for chunk in stale_chunks(&stale) {
        let (_, start, _) = *chunk.last().context("empty OpenRouter analytics chunk")?;
        let (_, _, end) = chunk[0];
        let rows = if start < now {
            complete_bucket_rows(start, end.min(now), day_granularity(start, end), &mut fetch)?
        } else {
            Vec::new()
        };
        // Commit the chunk's days only once every one of its requests succeeded.
        for &(date, start, end) in chunk {
            let mut models = BTreeMap::<String, TokenUsage>::new();
            for row in rows.iter().filter(|row| row.at >= start && row.at < end) {
                models.entry(row.model.clone()).or_default().add(&row.usage);
            }
            account.days.insert(
                date,
                CachedDay {
                    start,
                    end,
                    fetched_at: now,
                    models,
                },
            );
        }
    }
    let current_hour = truncate_hour(now.with_timezone(&Local));
    let start = (current_hour - Duration::hours(HOURLY_WINDOW_HOURS - 1)).with_timezone(&Utc);
    let granularity = if (0..HOURLY_WINDOW_HOURS).all(|i| {
        (current_hour - Duration::hours(i))
            .offset()
            .local_minus_utc()
            % 3600
            == 0
    }) {
        "hour"
    } else {
        "minute"
    };
    if !account.hourly.as_ref().is_some_and(|h| {
        h.granularity == granularity
            && now >= h.fetched_at
            && now - h.fetched_at < Duration::minutes(5)
    }) {
        let rows = complete_bucket_rows(start, now, granularity, &mut fetch)?;
        account.hourly = Some(HourlyCache {
            fetched_at: now,
            granularity: granularity.into(),
            rows,
        });
    }
    account
        .days
        .retain(|date, _| *date >= today - Duration::days(364) && *date <= today);
    Ok(())
}

pub(super) fn refresh(client: &OpenRouterClient, history_days: u16) -> Result<UsageStatistics> {
    let mut cache = cache(client)?;
    let mut completed = BTreeMap::<String, AccountCache>::new();
    for credentials in &client.accounts {
        wait_for_request(&client.cancelled, StdDuration::ZERO)?;
        let account = cache
            .account_data
            .get_mut(&credentials.id)
            .context("OpenRouter account cache missing")?;
        if let Some(cached) = completed.get(&account.identity) {
            *account = cached.clone();
        } else if let Some(key) = credentials.management_key.as_deref() {
            let result = refresh_account(
                account,
                history_days,
                Utc::now(),
                |start, end, granularity| query(client, key, start, end, granularity),
            );
            if client.cancelled.load(Ordering::Acquire) {
                combine_accounts(&mut cache);
                persist(client, &cache, Utc::now())?;
                anyhow::bail!("OpenRouter analytics refresh cancelled");
            }
            account.error = result.err().map(|error| error.to_string());
            completed.insert(account.identity.clone(), account.clone());
        }
        // Persist completed days even after a failed request. Retrying resumes
        // from that point instead of repeating the entire 90-day recovery.
        wait_for_request(&client.cancelled, StdDuration::ZERO)?;
        combine_accounts(&mut cache);
        persist(client, &cache, Utc::now())?;
    }
    Ok(statistics(&cache, history_days))
}
fn count(row: &Value, field: &str) -> Result<u64> {
    let v = row
        .get(field)
        .with_context(|| format!("OpenRouter analytics missing {field}"))?;
    if v.is_null() {
        return Ok(0);
    }
    let n = if let Some(s) = v.as_str() {
        s.parse::<u64>().ok()
    } else {
        v.as_u64()
    };
    n.filter(|n| *n <= i64::MAX as u64)
        .with_context(|| format!("OpenRouter analytics invalid {field}"))
}
fn rows(body: &str) -> Result<Vec<Value>> {
    let value: Value = serde_json::from_str(body).context("parse OpenRouter analytics")?;
    ensure!(
        value
            .pointer("/data/metadata/truncated")
            .and_then(Value::as_bool)
            == Some(false),
        "OpenRouter analytics returned incomplete results; history was not replaced"
    );
    value
        .pointer("/data/data")
        .and_then(Value::as_array)
        .cloned()
        .context("OpenRouter analytics missing rows")
}
fn row_usage(row: &Value) -> Result<(String, TokenUsage)> {
    let model = row
        .get("model")
        .and_then(Value::as_str)
        .context("OpenRouter analytics missing model")?;
    let requests = count(row, "request_count")?;
    let cost = row
        .get("credits_usage")
        .context("OpenRouter analytics missing credits_usage")?;
    let cost = if let Some(s) = cost.as_str() {
        s.parse::<f64>().ok()
    } else {
        cost.as_f64()
    }
    .context("OpenRouter analytics invalid credits_usage")?;
    ensure!(
        cost.is_finite() && cost >= 0.0 && cost * 1_000_000.0 < i64::MAX as f64,
        "OpenRouter analytics invalid cost"
    );
    Ok((
        model.into(),
        TokenUsage {
            input_tokens: count(row, "tokens_prompt")?,
            output_tokens: count(row, "tokens_completion")?,
            cached_input_tokens: count(row, "cached_tokens")?,
            requests,
            priced_requests: requests,
            estimated_cost_microusd: crate::format::money::from_usd(cost),
            ..Default::default()
        },
    ))
}
#[cfg(test)]
fn parse(body: &str) -> Result<BTreeMap<String, TokenUsage>> {
    let mut models: BTreeMap<String, TokenUsage> = BTreeMap::new();
    for row in rows(body)? {
        let (model, usage) = row_usage(&row)?;
        models.entry(model).or_default().add(&usage);
    }
    Ok(models)
}
/// Split truncated time-series responses on bucket boundaries. No incomplete
/// child response is committed, and half-open intervals prevent double counting.
fn complete_bucket_rows(
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    granularity: &str,
    fetch: &mut impl FnMut(DateTime<Utc>, DateTime<Utc>, Option<&str>) -> Result<String>,
) -> Result<Vec<HourlyRow>> {
    let body = fetch(start, end, Some(granularity))?;
    let response: Value = serde_json::from_str(&body).context("parse OpenRouter analytics")?;
    if response
        .pointer("/data/metadata/truncated")
        .and_then(Value::as_bool)
        != Some(true)
    {
        return parse_hourly(&body, granularity, start, end);
    }
    let bucket_seconds = if granularity == "minute" { 60 } else { 3600 };
    let midpoint = start.timestamp() + (end.timestamp() - start.timestamp()) / 2;
    let split = DateTime::from_timestamp(midpoint.div_euclid(bucket_seconds) * bucket_seconds, 0)
        .context("OpenRouter analytics invalid split timestamp")?;
    ensure!(
        split > start && split < end,
        "OpenRouter analytics exceeded the row limit within a single time bucket"
    );
    let mut rows = complete_bucket_rows(start, split, granularity, fetch)?;
    rows.extend(complete_bucket_rows(split, end, granularity, fetch)?);
    Ok(rows)
}

fn parse_hourly(
    body: &str,
    granularity: &str,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> Result<Vec<HourlyRow>> {
    let mut output = Vec::new();
    let mut seen = HashSet::new();
    for row in rows(body)? {
        let timestamp = row
            .get(format!("date__{granularity}"))
            .or_else(|| row.get(format!("created_at__{granularity}")))
            .and_then(Value::as_str)
            .context("OpenRouter analytics missing bucket timestamp")?;
        // Analytics' SQL source returns UTC "YYYY-MM-DD HH:MM:SS";
        // its event source returns RFC3339 with an explicit offset.
        let at = if timestamp.contains('T') {
            DateTime::parse_from_rfc3339(timestamp)
                .context("OpenRouter analytics invalid bucket timestamp")?
                .with_timezone(&Utc)
        } else {
            chrono::NaiveDateTime::parse_from_str(timestamp, "%Y-%m-%d %H:%M:%S")
                .context("OpenRouter analytics invalid UTC bucket timestamp")?
                .and_utc()
        };
        ensure!(
            at >= start && at < end,
            "OpenRouter analytics bucket outside requested interval"
        );
        let (model, usage) = row_usage(&row)?;
        ensure!(
            seen.insert((at, model.clone())),
            "OpenRouter analytics duplicate model/time bucket"
        );
        output.push(HourlyRow { at, model, usage });
    }
    Ok(output)
}
#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Timelike;
    #[test]
    fn truncated_dense_minute_history_splits_without_missing_or_duplicate_buckets() {
        let start = DateTime::parse_from_rfc3339("2026-10-01T18:30:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let end = start + Duration::hours(24);
        let mut intervals = Vec::new();
        let result = complete_bucket_rows(start, end, "minute", &mut |from, to, granularity| {
            assert_eq!(granularity, Some("minute"));
            intervals.push((from, to));
            if to - from > Duration::hours(12) {
                return Ok(json!({"data":{"metadata":{"truncated":true},"data":[]}}).to_string());
            }
            let rows = (0..(to - from).num_minutes())
                .flat_map(|minute| {
                    let at = (from + Duration::minutes(minute)).to_rfc3339();
                    (0..7).map(move |model| {
                        let mut row = fixture(&at, "date__minute");
                        row["model"] = json!(format!("model-{model}"));
                        row
                    })
                })
                .collect();
            Ok(envelope(rows))
        })
        .unwrap();
        let split = start + Duration::hours(12);
        assert_eq!(intervals, vec![(start, end), (start, split), (split, end)]);
        assert_eq!(result.len(), 1440 * 7);
        let unique = result
            .iter()
            .map(|row| (row.at, row.model.as_str()))
            .collect::<HashSet<_>>();
        assert_eq!(unique.len(), result.len());
        assert_eq!(
            result
                .iter()
                .map(|row| row.usage.estimated_cost_microusd)
                .sum::<u64>(),
            1440 * 7 * 123456
        );
    }

    #[test]
    fn cached_models_reject_reversed_date_range() {
        let end = Local::now().date_naive();
        let start = end.succ_opt().unwrap();
        let raw = serde_json::json!({
            "revision": 0, "accounts": [], "days": {},
            "account_data": {"key": {"identity": "key", "days": {}, "hourly": null, "error": null}}
        })
        .to_string();
        assert!(cached_account_models(&raw, "key", start, end).is_err());
    }

    #[test]
    fn truncated_single_bucket_fails_without_recursing_forever() {
        let start = Utc.with_ymd_and_hms(2026, 10, 1, 0, 0, 0).unwrap();
        let mut calls = 0;
        let result = complete_bucket_rows(
            start,
            start + Duration::minutes(1),
            "minute",
            &mut |_, _, _| {
                calls += 1;
                Ok(json!({"data":{"metadata":{"truncated":true},"data":[]}}).to_string())
            },
        );
        assert!(result.is_err());
        assert_eq!(calls, 1);
    }

    #[test]
    fn failed_truncated_child_never_commits_a_partial_day() {
        let now = boundaries(Local::now().date_naive()).unwrap().0 + Duration::hours(12);
        let mut account = AccountCache::default();
        let mut calls = 0;
        let result = refresh_account(&mut account, 30, now, |_, _, _| {
            calls += 1;
            match calls {
                1 => Ok(json!({"data":{"metadata":{"truncated":true},"data":[]}}).to_string()),
                2 => Ok(envelope(vec![])),
                _ => anyhow::bail!("second half failed"),
            }
        });
        assert!(result.is_err());
        assert!(account.days.is_empty());
    }
    #[test]
    fn daily_history_requires_time_buckets_instead_of_overlapping_rollup_totals() {
        let now = boundaries(Local::now().date_naive()).unwrap().0 + Duration::hours(12);
        let mut account = AccountCache::default();
        refresh_account(&mut account, 30, now, |start, end, granularity| {
            assert!(
                granularity.is_some(),
                "Unbucketed daily queries can count neighboring UTC days twice"
            );
            Ok(morning_rows(start, end, granularity.unwrap()))
        })
        .unwrap();
        assert_eq!(account.days.len(), 90);
        assert!(
            account
                .days
                .values()
                .all(|day| day.models["test/model"].requests == 2)
        );
    }
    #[test]
    fn reported_cost_uses_account_credit_charges_instead_of_total_byok_value() {
        let (_, usage) = row_usage(&json!({
            "model": "test/model", "request_count": 2,
            "total_usage": "26.07", "credits_usage": "15.44",
            "tokens_prompt": 100, "tokens_completion": 20, "cached_tokens": 40,
        }))
        .unwrap();
        assert_eq!(usage.estimated_cost_microusd, 15_440_000);
    }
    fn fixture(at: &str, field: &str) -> Value {
        let mut row = json!({"model":"test/model","request_count":"2","credits_usage":"0.123456","tokens_prompt":"100","tokens_completion":20,"cached_tokens":40});
        row[field] = json!(at);
        row
    }
    /// One usage row at 06:00 local time of every day inside `[start, end)`.
    fn morning_rows(start: DateTime<Utc>, end: DateTime<Utc>, granularity: &str) -> String {
        let field = format!("date__{granularity}");
        let rows = std::iter::successors(Some(start), |at| Some(*at + Duration::hours(1)))
            .take_while(|at| *at < end)
            .filter(|at| at.with_timezone(&Local).hour() == 6)
            .map(|at| fixture(&at.to_rfc3339(), &field))
            .collect();
        envelope(rows)
    }
    fn envelope(rows: Vec<Value>) -> String {
        json!({"data":{"metadata":{"truncated":false},"data":rows}}).to_string()
    }
    #[test]
    fn parses_cost_strings_and_both_timestamp_fields() {
        let start = DateTime::parse_from_rfc3339("2026-09-10T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        for field in ["date__hour", "created_at__hour"] {
            let body = envelope(vec![fixture("2026-09-10T00:00:00Z", field)]);
            let rows = parse_hourly(&body, "hour", start, start + Duration::hours(1)).unwrap();
            assert_eq!(rows[0].usage.total_tokens(), 120);
            assert_eq!(rows[0].usage.estimated_cost_microusd, 123456);
            assert_eq!(rows[0].usage.priced_requests, 2);
        }
    }
    #[test]
    fn parses_sql_utc_timestamp_without_using_local_timezone() {
        let start = DateTime::parse_from_rfc3339("2026-09-10T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let rows = parse_hourly(
            &envelope(vec![fixture("2026-09-10 00:00:00", "date__hour")]),
            "hour",
            start,
            start + Duration::hours(1),
        )
        .unwrap();
        assert_eq!(rows[0].at, start);
    }
    #[test]
    fn rejects_incomplete_duplicate_and_out_of_window_data() {
        let start = DateTime::parse_from_rfc3339("2026-09-10T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let row = fixture("2026-09-10T00:00:00Z", "date__hour");
        assert!(
            parse_hourly(
                &envelope(vec![row.clone(), row.clone()]),
                "hour",
                start,
                start + Duration::hours(1)
            )
            .is_err()
        );
        assert!(
            parse_hourly(
                &envelope(vec![row]),
                "hour",
                start - Duration::hours(1),
                start
            )
            .is_err()
        );
        for body in [
            r#"{"data":{"metadata":{"truncated":true},"data":[]}}"#,
            r#"{"data":{"data":[]}}"#,
            r#"{"error":"denied"}"#,
        ] {
            assert!(parse(body).is_err());
        }
        assert!(count(&json!({"n":-1}), "n").is_err());
        assert!(count(&json!({"n":"1.2"}), "n").is_err());
    }
    #[test]
    fn repeated_hours_and_fractional_offsets_remain_distinct() {
        let first = DateTime::parse_from_rfc3339("2026-10-25T02:37:00+02:00").unwrap();
        let second = DateTime::parse_from_rfc3339("2026-10-25T02:37:00+01:00").unwrap();
        assert_eq!(
            truncate_hour(second).with_timezone(&Utc) - truncate_hour(first).with_timezone(&Utc),
            Duration::hours(1)
        );
        assert_eq!(truncate_hour(first).minute(), 0);
        let fractional = DateTime::parse_from_rfc3339("2026-09-10T12:37:00+05:45").unwrap();
        assert_eq!(
            truncate_hour(fractional).with_timezone(&Utc).to_rfc3339(),
            "2026-09-10T06:15:00+00:00"
        );
        // A spring-forward skips a local label but not an elapsed hour.
        let before = DateTime::parse_from_rfc3339("2026-03-29T01:37:00+01:00").unwrap();
        let after = DateTime::parse_from_rfc3339("2026-03-29T03:37:00+02:00").unwrap();
        assert_eq!(
            truncate_hour(after).with_timezone(&Utc) - truncate_hour(before).with_timezone(&Utc),
            Duration::hours(1)
        );
    }
    #[test]
    fn half_hour_dst_change_uses_the_same_elapsed_grid_as_the_chart() {
        let end = DateTime::parse_from_rfc3339("2026-04-05T03:00:00+10:30").unwrap();
        let start = end - Duration::hours(23);
        let before = DateTime::parse_from_rfc3339("2026-04-05T01:40:00+11:00")
            .unwrap()
            .with_timezone(&Utc);
        let after = DateTime::parse_from_rfc3339("2026-04-05T01:40:00+10:30")
            .unwrap()
            .with_timezone(&Utc);
        let first = window_bucket(before, start, end).unwrap();
        let second = window_bucket(after, start, end).unwrap();
        assert_eq!(first, end - Duration::hours(2));
        assert_eq!(second, first);
        assert_eq!((first - start).num_seconds() % 3600, 0);
        assert_eq!((second - start).num_seconds() % 3600, 0);
        assert!(
            window_bucket(start.with_timezone(&Utc) - Duration::seconds(1), start, end).is_none()
        );
        assert!(
            window_bucket((end + Duration::hours(1)).with_timezone(&Utc), start, end).is_none()
        );
    }

    #[test]
    fn rolling_window_includes_exactly_24_hours_and_aggregates_models() {
        let end = truncate_hour(Local::now());
        let start = end - Duration::hours(23);
        let cache = Cache {
            hourly: Some(HourlyCache {
                fetched_at: Utc::now(),
                granularity: "hour".into(),
                rows: (0..26)
                    .flat_map(|i| {
                        let at = (start + Duration::hours(i - 1)).with_timezone(&Utc);
                        ["a", "b"].map(|model| HourlyRow {
                            at,
                            model: model.into(),
                            usage: TokenUsage {
                                requests: 1,
                                ..Default::default()
                            },
                        })
                    })
                    .collect(),
            }),
            ..Default::default()
        };
        let raw = serde_json::to_string(&cache).unwrap();
        let rows = cached_hourly_rows(&raw, start, end).unwrap();
        assert_eq!(rows.len(), 48);
        assert_eq!(rows.iter().map(|(_, _, u)| u.requests).sum::<u64>(), 48);
        assert_eq!(cached_hourly_rows(&raw, start, end).unwrap(), rows);
        let legacy = r#"{"revision":0,"accounts":[],"days":{}}"#;
        assert!(cached_hourly_rows(legacy, start, end).unwrap().is_empty());
    }
    #[test]
    fn fetches_full_overview_history_without_changing_the_card_period() {
        let today = Local::now().date_naive();
        let first = first_fetch_day(today, 30);
        assert_eq!(
            (today - first).num_days() + 1,
            i64::from(crate::usage::overview::OVERVIEW_MAX_DAYS)
        );
        assert_eq!(first_fetch_day(today, 1), first);
        assert_eq!((today - first_fetch_day(today, 365)).num_days() + 1, 365);
        let mut cache = Cache::default();
        for date in first.iter_days().take_while(|date| *date <= today) {
            cache.days.insert(
                date,
                CachedDay {
                    start: date.and_hms_opt(0, 0, 0).unwrap().and_utc(),
                    end: date
                        .succ_opt()
                        .unwrap()
                        .and_hms_opt(0, 0, 0)
                        .unwrap()
                        .and_utc(),
                    fetched_at: Utc::now(),
                    models: BTreeMap::from([(
                        "test/model".into(),
                        TokenUsage {
                            requests: 1,
                            ..Default::default()
                        },
                    )]),
                },
            );
        }
        let stored_days = daily(&cache);
        let card = statistics_from_daily(&stored_days, 30);
        assert_eq!(card.history_days, 30);
        assert_eq!(card.history.requests, 30);
        assert_eq!(statistics_from_daily(&stored_days, 90).history.requests, 90);
    }

    #[test]
    fn multiple_accounts_cannot_burst_past_the_analytics_rate_limit() {
        let now = Instant::now();
        let mut next = None;
        let slots: Vec<_> = (0..182).map(|_| reserve_request(&mut next, now)).collect();
        assert_eq!(slots[0], StdDuration::ZERO);
        for window in slots.windows(64) {
            assert!(window[63] - window[0] > StdDuration::from_secs(60));
        }
        // Once the recovery is over, a later refresh can start immediately.
        assert_eq!(
            reserve_request(&mut next, now + StdDuration::from_secs(300)),
            StdDuration::ZERO
        );
    }

    #[test]
    fn retry_after_delays_all_accounts_and_worker_replacements() {
        let now = Instant::now();
        let mut next = Some(now + StdDuration::from_secs(30));
        assert_eq!(reserve_request(&mut next, now), StdDuration::from_secs(30));
        assert_eq!(
            reserve_request(&mut next, now),
            StdDuration::from_millis(31100)
        );
    }

    #[test]
    fn cancellation_interrupts_rate_limit_waits() {
        let cancelled = std::sync::Arc::new(AtomicBool::new(false));
        let worker_flag = cancelled.clone();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            started_tx.send(()).unwrap();
            done_tx
                .send(wait_for_request(&worker_flag, StdDuration::from_secs(60)).is_err())
                .unwrap();
        });
        started_rx.recv_timeout(StdDuration::from_secs(2)).unwrap();
        cancelled.store(true, Ordering::Release);
        assert!(done_rx.recv_timeout(StdDuration::from_secs(2)).unwrap());
        worker.join().unwrap();
    }

    fn account_fixture(identity: &str, requests: u64) -> AccountCache {
        let date = Local::now().date_naive();
        let (start, end) = boundaries(date).unwrap();
        AccountCache {
            identity: identity.into(),
            days: BTreeMap::from([(
                date,
                CachedDay {
                    start,
                    end,
                    fetched_at: Utc::now(),
                    models: BTreeMap::from([(
                        "test/model".into(),
                        TokenUsage {
                            requests,
                            input_tokens: requests * 10,
                            ..Default::default()
                        },
                    )]),
                },
            )]),
            ..Default::default()
        }
    }

    #[test]
    fn account_changes_keep_other_histories_and_aggregate_without_duplicates() {
        let mut cache = Cache {
            account_data: BTreeMap::from([("first".into(), account_fixture("key-a", 2))]),
            ..Default::default()
        };
        sync_accounts(
            &mut cache,
            2,
            &[
                ("first".into(), "key-a".into()),
                ("second".into(), "key-b".into()),
            ],
        );
        assert_eq!(statistics(&cache, 30).accounts["first"].history.requests, 2);
        assert!(cache.account_data["second"].days.is_empty());
        cache
            .account_data
            .insert("second".into(), account_fixture("key-b", 7));
        sync_accounts(
            &mut cache,
            3,
            &[
                ("second".into(), "key-b".into()),
                ("first".into(), "key-a".into()),
            ],
        );
        let stats = statistics(&cache, 30);
        assert_eq!(stats.history.requests, 9);
        assert_eq!(stats.accounts["second"].history.requests, 7);
        assert_eq!(stats.accounts["first"].account_id.as_deref(), Some("first"));
        sync_accounts(
            &mut cache,
            4,
            &[
                ("first".into(), "key-a".into()),
                ("duplicate".into(), "key-a".into()),
            ],
        );
        assert_eq!(statistics(&cache, 30).history.requests, 2);
        assert_eq!(
            statistics(&cache, 30).accounts["duplicate"]
                .history
                .requests,
            2
        );
        sync_accounts(
            &mut cache,
            5,
            &[
                ("first".into(), "key-a".into()),
                ("duplicate".into(), "replacement".into()),
            ],
        );
        assert_eq!(statistics(&cache, 30).accounts["first"].history.requests, 2);
        assert!(cache.account_data["duplicate"].days.is_empty());
    }

    #[test]
    fn legacy_single_account_is_preserved_but_combined_history_is_never_misattributed() {
        let mut single = Cache {
            revision: 1,
            accounts: vec!["a".into()],
            days: account_fixture("key", 12).days,
            ..Default::default()
        };
        sync_accounts(&mut single, 1, &[("a".into(), "key".into())]);
        assert_eq!(statistics(&single, 30).accounts["a"].history.requests, 12);
        let mut combined = Cache {
            revision: 1,
            accounts: vec!["a".into(), "b".into()],
            days: account_fixture("key", 12).days,
            ..Default::default()
        };
        sync_accounts(
            &mut combined,
            1,
            &[("a".into(), "key-a".into()), ("b".into(), "key-b".into())],
        );
        assert!(
            statistics(&combined, 30)
                .accounts
                .values()
                .all(|s| s.history.requests == 0)
        );
    }

    #[test]
    fn model_queries_are_scoped_and_errors_do_not_hide_a_healthy_account() {
        let mut failed = account_fixture("key-b", 7);
        failed.error = Some("Server rate limited this account".into());
        let mut cache = Cache {
            account_data: BTreeMap::from([
                ("a".into(), account_fixture("key-a", 2)),
                ("b".into(), failed),
            ]),
            ..Default::default()
        };
        combine_accounts(&mut cache);
        let stats = statistics(&cache, 30);
        assert!(stats.accounts["a"].error.is_none());
        assert!(stats.accounts["b"].error.is_some());
        let date = Local::now().date_naive();
        let raw = serde_json::to_string(&cache).unwrap();
        assert_eq!(
            cached_account_models(&raw, "a", date, date).unwrap()[0]
                .2
                .requests,
            2
        );
        assert_eq!(
            cached_account_models(&raw, "b", date, date).unwrap()[0]
                .2
                .requests,
            7
        );
        assert!(
            cached_account_models(&raw, "missing", date, date)
                .unwrap()
                .is_empty()
        );
        let round_trip: Cache = serde_json::from_str(&raw).unwrap();
        assert_eq!(statistics(&round_trip, 30), stats);
    }

    #[test]
    fn interrupted_recovery_resumes_completed_days_and_fresh_accounts_make_no_requests() {
        let now = boundaries(Local::now().date_naive()).unwrap().0 + Duration::hours(12);
        let mut account = AccountCache::default();
        let mut requests = 0;
        let hourly = (0..90).all(|days| {
            let (start, end) = boundaries(now.date_naive() - Duration::days(days)).unwrap();
            day_granularity(start, end) == "hour"
        });
        let result = refresh_account(&mut account, 30, now, |start, end, granularity| {
            requests += 1;
            if requests == 3 {
                anyhow::bail!("429");
            }
            Ok(morning_rows(start, end, granularity.unwrap()))
        });
        assert!(result.is_err());
        let saved = if hourly { 2 * DAYS_PER_REQUEST } else { 2 };
        assert_eq!(account.days.len(), saved);
        let encoded = serde_json::to_string(&account).unwrap();
        let mut restored: AccountCache = serde_json::from_str(&encoded).unwrap();
        let mut resumed = 0;
        refresh_account(&mut restored, 30, now, |start, end, granularity| {
            resumed += 1;
            Ok(morning_rows(start, end, granularity.unwrap()))
        })
        .unwrap();
        // Remaining history requests plus the hourly snapshot.
        let remaining = (90 - saved).div_ceil(if hourly { DAYS_PER_REQUEST } else { 1 });
        assert_eq!(resumed, remaining + 1);
        assert_eq!(restored.days.len(), 90);
        assert!(
            restored
                .days
                .values()
                .all(|day| day.models["test/model"].requests == 2)
        );
        refresh_account(&mut restored, 30, now, |_, _, _| {
            panic!("fresh account must reuse its cache")
        })
        .unwrap();
    }

    #[test]
    fn api_only_account_never_reports_a_missing_management_key_error() {
        let mut cache = Cache::default();
        sync_accounts(&mut cache, 1, &[("api-only".into(), String::new())]);
        assert!(statistics(&cache, 30).accounts["api-only"].error.is_none());
        cache.account_data.get_mut("api-only").unwrap().error =
            Some("Add a management key to load usage statistics.".into());
        sync_accounts(&mut cache, 1, &[("api-only".into(), String::new())]);
        assert!(statistics(&cache, 30).accounts["api-only"].error.is_none());
    }

    #[test]
    fn stale_days_batch_only_adjacent_hour_aligned_runs() {
        let day = |offset: i64| {
            let start =
                Utc.with_ymd_and_hms(2026, 10, 1, 0, 0, 0).unwrap() - Duration::days(offset);
            let date = start.date_naive();
            (date, start, start + Duration::days(1))
        };
        // Newest first: 20 adjacent days, a gap, then two more.
        let mut stale: Vec<_> = (0..20).map(day).collect();
        stale.extend([day(25), day(26)]);
        let sizes: Vec<_> = stale_chunks(&stale).iter().map(|c| c.len()).collect();
        assert_eq!(sizes, vec![DAYS_PER_REQUEST, 20 - DAYS_PER_REQUEST, 2]);
        // A day that is not hour-aligned is fetched with minute buckets, alone.
        let mut odd = day(30);
        odd.1 += Duration::minutes(30);
        let mixed = [day(28), day(29), odd];
        let sizes: Vec<_> = stale_chunks(&mixed).iter().map(|c| c.len()).collect();
        assert_eq!(sizes, vec![2, 1]);
    }

    #[test]
    fn cache_expires_and_detects_timezone_changes() {
        let now = Utc::now();
        let day = CachedDay {
            start: now - Duration::hours(12),
            end: now + Duration::hours(12),
            fetched_at: now,
            models: BTreeMap::new(),
        };
        assert!(fresh(&day, day.start, day.end, now + Duration::minutes(4)));
        assert!(!fresh(&day, day.start, day.end, now + Duration::minutes(5)));
        assert!(!fresh(&day, day.start + Duration::hours(1), day.end, now));
    }

    #[test]
    fn projections_match_full_cache_deserialization_with_ambiguous_ids_and_escaped_keys() {
        let end = truncate_hour(Local::now());
        let start = end - Duration::hours(23);
        let today = end.date_naive();
        let yesterday = today - Duration::days(1);
        let older = today - Duration::days(2);

        let make_account = |identity: &str, base_req: u64, error: Option<&str>| {
            let mut days = BTreeMap::new();
            for (offset, date) in [older, yesterday, today].into_iter().enumerate() {
                let (day_start, day_end) = boundaries(date).unwrap();
                days.insert(
                    date,
                    CachedDay {
                        start: day_start,
                        end: day_end,
                        fetched_at: Utc::now(),
                        models: BTreeMap::from([
                            (
                                "model/b".into(),
                                TokenUsage {
                                    requests: base_req + offset as u64,
                                    input_tokens: 100,
                                    ..Default::default()
                                },
                            ),
                            (
                                "model/a".into(),
                                TokenUsage {
                                    requests: base_req * 10 + offset as u64,
                                    output_tokens: 50,
                                    ..Default::default()
                                },
                            ),
                        ]),
                    },
                );
            }
            AccountCache {
                identity: identity.into(),
                days,
                hourly: Some(HourlyCache {
                    fetched_at: Utc::now(),
                    granularity: "hour".into(),
                    rows: vec![HourlyRow {
                        at: end.with_timezone(&Utc),
                        model: format!("model/{identity}"),
                        usage: TokenUsage {
                            requests: base_req,
                            ..Default::default()
                        },
                    }],
                }),
                error: error.map(str::to_owned),
            }
        };

        let tricky_ids = [
            "account-1",
            "account-10",
            "account-100",
            "prefix-account-1",
            "days",
            "hourly",
            "account_data",
            "acct\"quote\\slash",
            "",
        ];
        let mut cache = Cache::default();
        for (i, id) in tricky_ids.iter().enumerate() {
            // Embed another account's ID and JSON-looking syntax inside `error`
            // to ensure projection never confuses string payloads with map keys.
            let decoy_error = format!(r#""account-1":{{"days":{{"{today}":{{"models":{{}}}}}}}}"#);
            cache.account_data.insert(
                (*id).to_owned(),
                make_account(&format!("id-{i}"), (i + 1) as u64, Some(&decoy_error)),
            );
        }
        combine_accounts(&mut cache);
        let raw = serde_json::to_string(&cache).unwrap();

        // Compare hourly projection against full `Cache` deserialization.
        let full: Cache = serde_json::from_str(&raw).unwrap();
        let mut expected_hourly = BTreeMap::<(String, DateTime<Local>), TokenUsage>::new();
        for row in full.hourly.unwrap().rows {
            if let Some(at) = window_bucket(row.at, start, end) {
                expected_hourly
                    .entry((row.model, at))
                    .or_default()
                    .add(&row.usage);
            }
        }
        let expected_hourly: Vec<_> = expected_hourly
            .into_iter()
            .map(|((model, at), usage)| (model, at, usage))
            .collect();
        assert_eq!(
            cached_hourly_rows(&raw, start, end).unwrap(),
            expected_hourly
        );

        // Compare account model projection for every tricky ID and multiple date windows.
        for id in tricky_ids {
            for (q_start, q_end) in [(yesterday, today), (today, today), (older, today)] {
                let expected: Vec<_> = full
                    .account_data
                    .get(id)
                    .into_iter()
                    .flat_map(|account| account.days.range(q_start..=q_end))
                    .flat_map(|(&date, day)| {
                        day.models
                            .iter()
                            .map(move |(model, usage)| (model.clone(), date, usage.clone()))
                    })
                    .collect();
                assert_eq!(
                    cached_account_models(&raw, id, q_start, q_end).unwrap(),
                    expected,
                    "mismatch for id={id:?} range={q_start}..={q_end}"
                );
            }
        }

        // JSON-escaped account key (`\u002d` == `-`) and unsorted day keys still
        // match accurately and return rows sorted by `(date, model)`.
        let escaped_raw = format!(
            r#"{{
                "revision": 1,
                "accounts": ["account-1", "account-10"],
                "days": {{}},
                "account_data": {{
                    "account\u002d10": {{
                        "identity": "k10",
                        "days": {{
                            "{today}": {{"start":"2026-10-02T00:00:00Z","end":"2026-10-03T00:00:00Z","fetched_at":"2026-10-02T00:00:00Z","models":{{"m":{{"input_tokens":1,"cached_input_tokens":0,"output_tokens":0,"requests":99}}}}}}
                        }},
                        "hourly": null,
                        "error": null
                    }},
                    "account\u002d1": {{
                        "identity": "k1",
                        "days": {{
                            "{today}": {{"start":"2026-10-02T00:00:00Z","end":"2026-10-03T00:00:00Z","fetched_at":"2026-10-02T00:00:00Z","models":{{"z":{{"input_tokens":1,"cached_input_tokens":0,"output_tokens":0,"requests":2}},"a":{{"input_tokens":1,"cached_input_tokens":0,"output_tokens":0,"requests":1}}}}}},
                            "{older}": {{"start":"2026-09-30T00:00:00Z","end":"2026-10-01T00:00:00Z","fetched_at":"2026-09-30T00:00:00Z","models":{{"out-of-range":{{"input_tokens":1,"cached_input_tokens":0,"output_tokens":0,"requests":50}}}}}},
                            "{yesterday}": {{"start":"2026-10-01T00:00:00Z","end":"2026-10-02T00:00:00Z","fetched_at":"2026-10-01T00:00:00Z","models":{{"y":{{"input_tokens":1,"cached_input_tokens":0,"output_tokens":0,"requests":3}}}}}}
                        }},
                        "hourly": null,
                        "error": null
                    }}
                }}
            }}"#
        );
        let rows = cached_account_models(&escaped_raw, "account-1", yesterday, today).unwrap();
        let summary: Vec<_> = rows
            .iter()
            .map(|(model, date, usage)| (model.as_str(), *date, usage.requests))
            .collect();
        assert_eq!(
            summary,
            vec![("y", yesterday, 3), ("a", today, 1), ("z", today, 2)]
        );

        // Duplicate account and date keys keep last-wins semantics like `BTreeMap`.
        let dup_raw = format!(
            r#"{{
                "account_data": {{
                    "dup": {{"days": {{"{today}": {{"models": {{"old": {{"input_tokens":0,"cached_input_tokens":0,"output_tokens":0,"requests":1}}}}}}}}}},
                    "dup": {{"days": {{
                        "{today}": {{"models": {{"first": {{"input_tokens":0,"cached_input_tokens":0,"output_tokens":0,"requests":2}}}}}},
                        "{today}": {{"models": {{"second": {{"input_tokens":0,"cached_input_tokens":0,"output_tokens":0,"requests":3}}}}}}
                    }}}}
                }}
            }}"#
        );
        let dup_rows = cached_account_models(&dup_raw, "dup", today, today).unwrap();
        assert_eq!(dup_rows.len(), 1);
        assert_eq!(dup_rows[0].0, "second");
        assert_eq!(dup_rows[0].1, today);
        assert_eq!(dup_rows[0].2.requests, 3);
    }

    #[test]
    fn projections_handle_legacy_caches_and_reject_invalid_json_or_corrupted_needed_fields() {
        let end = truncate_hour(Local::now());
        let start = end - Duration::hours(23);
        let today = end.date_naive();

        // Legacy caches without `hourly` / `account_data`, or with `hourly: null`.
        for legacy in [
            r#"{"revision":0,"accounts":[],"days":{}}"#,
            r#"{"revision":0,"accounts":[],"days":{},"hourly":null}"#,
        ] {
            assert!(cached_hourly_rows(legacy, start, end).unwrap().is_empty());
            assert!(
                cached_account_models(legacy, "account-0", today, today)
                    .unwrap()
                    .is_empty()
            );
        }

        // Malformed JSON syntax (even in skipped sections or trailing garbage) must fail.
        let invalid_json_cases = [
            "",
            "[]",
            "[null]",
            "null",
            r#"{"hourly":null,"account_data":{"a":{"days":{}}}} trailing"#,
            r#"{"hourly":null,"account_data":{"other":{"days":{broken}},"a":{"days":{}}}}"#,
            r#"{"hourly":null,"account_data":{"a":{"days":{}},"other":{"days":{broken}}}}"#,
            r#"{"days":{broken},"hourly":null,"account_data":{}}"#,
            r#"{"hourly":{"fetched_at":"2026-10-01T00:00:00Z","granularity":"hour","rows":[]},"account_data":{"a":{"days":{}"#,
        ];
        for raw in invalid_json_cases {
            assert!(
                cached_hourly_rows(raw, start, end).is_err(),
                "expected hourly error for invalid JSON: {raw}"
            );
            assert!(
                cached_account_models(raw, "a", today, today).is_err(),
                "expected account_models error for invalid JSON: {raw}"
            );
        }

        // Corrupted needed fields for `cached_hourly_rows`.
        let bad_hourly_cases = [
            r#"{"hourly":123}"#,
            r#"{"hourly":[]}"#,
            r#"{"hourly":{"fetched_at":"not-a-date","granularity":"hour","rows":[]}}"#,
            r#"{"hourly":{"fetched_at":"2026-10-01T00:00:00Z","granularity":"hour"}}"#,
            r#"{"hourly":{"fetched_at":"2026-10-01T00:00:00Z","granularity":"hour","rows":[{"at":"bad","model":"m","usage":{"input_tokens":0,"cached_input_tokens":0,"output_tokens":0,"requests":1}}]}}"#,
            r#"{"hourly":{"fetched_at":"2026-10-01T00:00:00Z","granularity":"hour","rows":[{"at":"2026-10-01T00:00:00Z","model":"m","usage":{"input_tokens":"bad","cached_input_tokens":0,"output_tokens":0,"requests":1}}]}}"#,
            r#"{"hourly":null,"hourly":null}"#,
        ];
        for raw in bad_hourly_cases {
            assert!(
                cached_hourly_rows(raw, start, end).is_err(),
                "expected hourly error for corrupted needed field: {raw}"
            );
        }

        // Corrupted needed fields for `cached_account_models`.
        let bad_account_cases = [
            r#"{"account_data":null}"#,
            r#"{"account_data":[]}"#,
            r#"{"account_data":{},"account_data":{}}"#,
            r#"{"account_data":{"a":null}}"#,
            r#"{"account_data":{"a":{"identity":"k"}}}"#,
            r#"{"account_data":{"a":{"days":{},"days":{}}}}"#,
            r#"{"account_data":{"a":{"days":null}}}"#,
            r#"{"account_data":{"a":{"days":{"not-a-date":{"models":{}}}}}}"#,
            &format!(r#"{{"account_data":{{"a":{{"days":{{"{today}":{{}}}}}}}}}}"#),
            &format!(r#"{{"account_data":{{"a":{{"days":{{"{today}":[{{}}]}}}}}}}}"#),
            &format!(r#"{{"account_data":{{"a":{{"days":{{"{today}":{{"models":null}}}}}}}}}}"#),
            &format!(
                r#"{{"account_data":{{"a":{{"days":{{"{today}":{{"models":{{"m":{{"input_tokens":"bad","cached_input_tokens":0,"output_tokens":0,"requests":1}}}}}}}}}}}}}}"#
            ),
            &format!(
                r#"{{"account_data":{{"a":{{"days":{{"{today}":{{"models":{{}},"models":{{}}}}}}}}}}}}"#
            ),
        ];
        for raw in bad_account_cases {
            assert!(
                cached_account_models(raw, "a", today, today).is_err(),
                "expected account_models error for corrupted needed field: {raw}"
            );
        }
    }
}
