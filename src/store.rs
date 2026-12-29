//! SQLite-backed provider store for limits and usage caches.
//!
//! The UI reads `AppState` in memory; workers and startup hydrate from this
//! WAL database, the only on-disk persistence for provider data.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Duration, Local, NaiveDate, SecondsFormat, TimeZone, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::platform::local_time::{
    HOURLY_WINDOW_HOURS, RETENTION_DAYS, start_of_local_day, truncate_hour,
};
use crate::quota::limits::{ProviderLimits, RateLimits};
use crate::usage::{
    CachedClaudeSessionFile, CachedClaudeUsageEntry, CachedSessionFile, ClaudeUsageCache,
    DailyTokenUsage, Rollup, TokenUsage, UsageCache, UsageStatistics, statistics_from_daily,
};
use crate::{providers::instances::ProviderId, providers::registry::ProviderKind};

pub(crate) mod codex_accounts;
pub(crate) mod repricing;

const SCHEMA_VERSION: i64 = 1;
const CODEX_CACHE_VERSION: u8 = crate::usage::CODEX_CACHE_VERSION;
const CLAUDE_CACHE_VERSION: u8 = crate::usage::CLAUDE_CACHE_VERSION;

static SHARED: OnceLock<Arc<Mutex<ProviderStore>>> = OnceLock::new();

/// Process-wide store. Opened once, shared by startup hydration and workers.
pub fn shared() -> Result<Arc<Mutex<ProviderStore>>> {
    if let Some(store) = SHARED.get() {
        return Ok(Arc::clone(store));
    }
    static OPEN: Mutex<()> = Mutex::new(());
    let _open = OPEN
        .lock()
        .map_err(|_| anyhow!("provider store initialization lock poisoned"))?;
    if let Some(store) = SHARED.get() {
        return Ok(Arc::clone(store));
    }
    let store = Arc::new(Mutex::new(ProviderStore::open()?));
    let _ = SHARED.set(Arc::clone(&store));
    Ok(SHARED.get().map(Arc::clone).unwrap_or(store))
}

pub struct ProviderStore {
    conn: Connection,
}

impl ProviderStore {
    pub fn open() -> Result<Self> {
        let path = crate::platform::paths::store_db()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create provider store dir {}", parent.display()))?;
        }
        let conn = Connection::open(&path)
            .with_context(|| format!("open provider store at {}", path.display()))?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA foreign_keys=ON;
             PRAGMA journal_size_limit=8388608;",
        )
        .context("configure sqlite")?;
        let store = Self { conn };
        // Shrink a WAL left large by earlier sessions before anything else.
        store.checkpoint_wal()?;
        store.migrate()?;
        if let Err(error) = store.prune_hourly() {
            eprintln!("failed to prune hourly usage: {error:#}");
        }
        store.migrate_legacy_json_caches();
        store.initialize_codex_attribution()?;
        Ok(store)
    }

    fn migrate(&self) -> Result<()> {
        self.conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS meta (
                key TEXT PRIMARY KEY NOT NULL,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS limits (
                provider TEXT PRIMARY KEY NOT NULL,
                fetched_at TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                stale INTEGER NOT NULL DEFAULT 1
            );
            CREATE TABLE IF NOT EXISTS usage_daily (
                provider TEXT NOT NULL,
                date TEXT NOT NULL,
                input_tokens INTEGER NOT NULL,
                cached_input_tokens INTEGER NOT NULL,
                output_tokens INTEGER NOT NULL,
                requests INTEGER NOT NULL,
                estimated_cost_microusd INTEGER NOT NULL,
                priced_requests INTEGER NOT NULL,
                PRIMARY KEY (provider, date)
            );
            CREATE TABLE IF NOT EXISTS scan_files (
                provider TEXT NOT NULL,
                path TEXT NOT NULL,
                offset INTEGER NOT NULL,
                meta_json TEXT NOT NULL DEFAULT '{}',
                PRIMARY KEY (provider, path)
            );
            CREATE TABLE IF NOT EXISTS usage_file_daily (
                provider TEXT NOT NULL,
                path TEXT NOT NULL,
                date TEXT NOT NULL,
                input_tokens INTEGER NOT NULL,
                cached_input_tokens INTEGER NOT NULL,
                output_tokens INTEGER NOT NULL,
                requests INTEGER NOT NULL,
                estimated_cost_microusd INTEGER NOT NULL,
                priced_requests INTEGER NOT NULL,
                PRIMARY KEY (provider, path, date)
            );
            CREATE TABLE IF NOT EXISTS usage_events (
                provider TEXT NOT NULL,
                path TEXT NOT NULL,
                event_ord INTEGER NOT NULL,
                ts TEXT NOT NULL,
                message_id TEXT,
                request_id TEXT,
                is_sidechain INTEGER NOT NULL,
                has_speed INTEGER NOT NULL,
                input_tokens INTEGER NOT NULL,
                cached_input_tokens INTEGER NOT NULL,
                output_tokens INTEGER NOT NULL,
                requests INTEGER NOT NULL,
                estimated_cost_microusd INTEGER NOT NULL,
                priced_requests INTEGER NOT NULL,
                PRIMARY KEY (provider, path, event_ord)
            );
            CREATE TABLE IF NOT EXISTS provider_meta (
                provider TEXT PRIMARY KEY NOT NULL,
                usage_fetched_at TEXT,
                schema_version INTEGER NOT NULL DEFAULT 1,
                flags_json TEXT NOT NULL DEFAULT '{}'
            );
            CREATE TABLE IF NOT EXISTS pricing_catalog (
                source TEXT PRIMARY KEY NOT NULL,
                fetched_at TEXT NOT NULL,
                payload_json TEXT NOT NULL
            );
            ",
        )?;
        self.migrate_schema_updates()?;
        self.migrate_codex_accounts()?;
        self.set_meta("schema_version", &SCHEMA_VERSION.to_string())?;
        Ok(())
    }

    fn migrate_schema_updates(&self) -> Result<()> {
        self.ensure_column(
            "usage_daily",
            "cache_savings_microusd",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        self.ensure_column(
            "usage_file_daily",
            "cache_savings_microusd",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        self.ensure_column("usage_events", "model", "TEXT")?;
        self.ensure_column(
            "usage_events",
            "cache_savings_microusd",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        self.conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS usage_model_daily (
                provider TEXT NOT NULL,
                date TEXT NOT NULL,
                model TEXT NOT NULL,
                input_tokens INTEGER NOT NULL,
                cached_input_tokens INTEGER NOT NULL,
                output_tokens INTEGER NOT NULL,
                requests INTEGER NOT NULL,
                estimated_cost_microusd INTEGER NOT NULL,
                priced_requests INTEGER NOT NULL,
                cache_savings_microusd INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (provider, date, model)
            );
            CREATE TABLE IF NOT EXISTS usage_hourly (
                provider TEXT NOT NULL,
                hour TEXT NOT NULL,
                input_tokens INTEGER NOT NULL,
                cached_input_tokens INTEGER NOT NULL,
                output_tokens INTEGER NOT NULL,
                requests INTEGER NOT NULL,
                estimated_cost_microusd INTEGER NOT NULL,
                priced_requests INTEGER NOT NULL,
                cache_savings_microusd INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (provider, hour)
            );
            CREATE TABLE IF NOT EXISTS usage_file_model_daily (
                provider TEXT NOT NULL,
                path TEXT NOT NULL,
                date TEXT NOT NULL,
                model TEXT NOT NULL,
                input_tokens INTEGER NOT NULL,
                cached_input_tokens INTEGER NOT NULL,
                output_tokens INTEGER NOT NULL,
                requests INTEGER NOT NULL,
                estimated_cost_microusd INTEGER NOT NULL,
                priced_requests INTEGER NOT NULL,
                cache_savings_microusd INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (provider, path, date, model)
            );
            CREATE TABLE IF NOT EXISTS usage_source_cwd (
                provider TEXT NOT NULL,
                path TEXT NOT NULL,
                session TEXT NOT NULL,
                cwd TEXT NOT NULL,
                PRIMARY KEY (provider, path)
            );
            CREATE INDEX IF NOT EXISTS usage_source_cwd_session
                ON usage_source_cwd(provider, session);
            CREATE TABLE IF NOT EXISTS usage_project_daily (
                provider TEXT NOT NULL,
                date TEXT NOT NULL,
                project TEXT NOT NULL,
                input_tokens INTEGER NOT NULL,
                cached_input_tokens INTEGER NOT NULL,
                output_tokens INTEGER NOT NULL,
                requests INTEGER NOT NULL,
                estimated_cost_microusd INTEGER NOT NULL,
                priced_requests INTEGER NOT NULL,
                cache_savings_microusd INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (provider, date, project)
            );
            ",
        )?;
        self.migrate_hourly_to_utc()?;
        self.migrate_event_path_bounds()?;
        self.conn.execute(
            "DELETE FROM meta WHERE key IN ('openrouter.analytics.v1', 'openrouter.analytics.v2')",
            [],
        )?;
        Ok(())
    }

    /// One-time rewrite of `usage_hourly.hour` from local-offset RFC3339 into
    /// canonical UTC (`...Z`) so lexical range compares survive DST/timezone
    /// changes. Rows that cannot be parsed are dropped.
    fn migrate_hourly_to_utc(&self) -> Result<()> {
        const KEY: &str = "usage_hourly.utc.v1";
        let done: Option<String> = self
            .conn
            .query_row("SELECT value FROM meta WHERE key = ?1", params![KEY], |r| {
                r.get(0)
            })
            .optional()?;
        if done.is_some() {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        let rows = {
            let mut statement = tx.prepare("SELECT provider, hour FROM usage_hourly")?;
            let rows = statement.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (provider, hour) in rows {
            match DateTime::parse_from_rfc3339(&hour) {
                Ok(parsed) => {
                    let canonical = hour_key(parsed);
                    if canonical != hour {
                        tx.execute(
                            "UPDATE OR REPLACE usage_hourly SET hour = ?1
                             WHERE provider = ?2 AND hour = ?3",
                            params![canonical, provider, hour],
                        )?;
                    }
                }
                Err(_) => {
                    tx.execute(
                        "DELETE FROM usage_hourly WHERE provider = ?1 AND hour = ?2",
                        params![provider, hour],
                    )?;
                }
            }
        }
        tx.execute(
            "INSERT INTO meta(key, value) VALUES(?1, '1')
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![KEY],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// One-time setup and backfill of `usage_event_path_bounds` (1 compact row
    /// per `(provider, path)` instead of a secondary index over every event)
    /// plus triggers that keep it in sync with every `usage_events` write.
    fn migrate_event_path_bounds(&self) -> Result<()> {
        const KEY: &str = "usage_event_path_bounds.v1";
        let done: Option<String> = self
            .conn
            .query_row("SELECT value FROM meta WHERE key = ?1", params![KEY], |r| {
                r.get(0)
            })
            .optional()?;
        if done.is_some() {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        tx.execute_batch(SQL_EVENT_PATH_BOUNDS_SCHEMA)?;
        tx.execute_batch(
            "DELETE FROM usage_event_path_bounds;
             INSERT INTO usage_event_path_bounds(provider, path, min_ts, max_ts)
             SELECT provider, path, MIN(ts), MAX(ts)
             FROM usage_events
             GROUP BY provider, path;",
        )?;
        tx.execute(
            "INSERT INTO meta(key, value) VALUES(?1, '1')
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![KEY],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Deletes hourly rows older than the retention window for all providers.
    fn prune_hourly(&self) -> Result<()> {
        self.conn.execute(
            "DELETE FROM usage_hourly WHERE hour < ?1",
            params![hourly_cutoff()],
        )?;
        Ok(())
    }

    /// Passive WAL checkpoint; call after large scans. Failures are logged,
    /// never fatal.
    pub(crate) fn checkpoint_wal(&self) -> Result<()> {
        if let Err(error) = self
            .conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        {
            eprintln!("provider store wal checkpoint failed: {error}");
        }
        Ok(())
    }

    /// Removes rows belonging to provider instances that are no longer
    /// configured. `known` must list every configured instance, enabled or
    /// not. An empty list skips pruning.
    pub fn prune_unknown_providers(&self, known: &[ProviderId]) -> Result<()> {
        if known.is_empty() {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        tx.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS known_providers(id TEXT PRIMARY KEY NOT NULL);
             DELETE FROM known_providers;",
        )?;
        {
            let mut insert =
                tx.prepare("INSERT OR IGNORE INTO temp.known_providers(id) VALUES(?1)")?;
            for provider in known {
                insert.execute(params![provider.id()])?;
            }
        }
        for table in [
            "limits",
            "usage_daily",
            "usage_hourly",
            "usage_model_daily",
            "usage_project_daily",
            "usage_file_daily",
            "usage_file_model_daily",
            "usage_source_cwd",
            "usage_events",
            "scan_files",
            "provider_meta",
        ] {
            tx.execute(
                &format!(
                    "DELETE FROM {table} WHERE provider NOT IN (SELECT id FROM temp.known_providers)"
                ),
                [],
            )?;
        }
        const PREFIX: &str = "openrouter.analytics.v3.";
        tx.execute(
            "DELETE FROM meta
             WHERE substr(key, 1, ?1) = ?2
               AND substr(key, ?1 + 1) NOT IN (SELECT id FROM temp.known_providers)",
            params![PREFIX.len() as i64, PREFIX],
        )?;
        tx.execute("DELETE FROM temp.known_providers", [])?;
        tx.commit()?;
        Ok(())
    }

    fn ensure_column(&self, table: &str, column: &str, definition: &str) -> Result<()> {
        let mut statement = self.conn.prepare(&format!("PRAGMA table_info({table})"))?;
        let rows = statement.query_map([], |row| row.get::<_, String>(1))?;
        for name in rows {
            if name? == column {
                return Ok(());
            }
        }
        self.conn
            .execute(
                &format!("ALTER TABLE {table} ADD COLUMN {column} {definition}"),
                [],
            )
            .with_context(|| format!("add column {column} to {table}"))?;
        Ok(())
    }

    pub fn hydrate_provider_limits(
        &self,
        providers: &[ProviderId],
        history_days: u16,
    ) -> Result<ProviderLimits> {
        let mut limits = ProviderLimits::default();
        let mut legacy_accounts = Vec::new();
        for provider in providers {
            let mut snapshot = self.load_limits(*provider)?.unwrap_or_default();
            legacy_accounts.extend(std::mem::take(&mut snapshot.legacy_accounts));
            snapshot.usage = self.load_usage_daily(*provider, history_days)?;
            *limits.get_mut(*provider) = snapshot;
        }
        // Samples cached per account before accounts became instances seed
        // each migrated instance until its own first read.
        for account in legacy_accounts {
            let Some(provider) = providers
                .iter()
                .find(|provider| !provider.is_primary() && provider.id() == account.id)
            else {
                continue;
            };
            let snapshot = limits.get_mut(*provider);
            if snapshot.sampled_at.timestamp() <= 0 {
                let usage = std::mem::take(&mut snapshot.usage);
                *snapshot = account.limits;
                snapshot.usage = usage;
            }
        }
        Ok(limits)
    }

    pub(crate) fn load_pricing_catalog(&self, source: &str) -> Result<Option<(String, String)>> {
        self.conn
            .query_row(
                "SELECT fetched_at, payload_json FROM pricing_catalog WHERE source = ?1",
                params![source],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .context("load cached pricing catalog")
    }

    // Only the non-test pricing download persists catalogs.
    #[cfg_attr(test, allow(dead_code))]
    pub(crate) fn save_pricing_catalog(
        &self,
        source: &str,
        fetched_at: DateTime<Utc>,
        payload: &str,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO pricing_catalog(source, fetched_at, payload_json)
             VALUES(?1, ?2, ?3)
             ON CONFLICT(source) DO UPDATE SET
                fetched_at=excluded.fetched_at,
                payload_json=excluded.payload_json",
            params![source, fetched_at.to_rfc3339(), payload],
        )?;
        Ok(())
    }

    pub fn load_limits(&self, provider: ProviderId) -> Result<Option<RateLimits>> {
        let mut statement = self
            .conn
            .prepare("SELECT payload_json FROM limits WHERE provider = ?1")?;
        let payload: Option<String> = statement
            .query_row(params![provider.id()], |row| row.get(0))
            .optional()?;
        let Some(payload) = payload else {
            return Ok(None);
        };
        let mut limits: RateLimits =
            serde_json::from_str(&payload).context("parse persisted rate limits")?;
        // Usage lives in usage_daily; avoid stale nested copies.
        limits.usage = UsageStatistics::default();
        Ok(Some(limits))
    }

    pub fn save_limits(&self, provider: ProviderId, limits: &RateLimits) -> Result<()> {
        let mut persisted = limits.clone();
        persisted.usage = UsageStatistics::default();
        let payload = serde_json::to_string(&persisted).context("serialize rate limits")?;
        let fetched_at = limits.sampled_at.to_rfc3339();
        self.conn.execute(
            "INSERT INTO limits(provider, fetched_at, payload_json, stale)
             VALUES(?1, ?2, ?3, 0)
             ON CONFLICT(provider) DO UPDATE SET
                fetched_at=excluded.fetched_at,
                payload_json=excluded.payload_json,
                stale=0",
            params![provider.id(), fetched_at, payload],
        )?;
        Ok(())
    }

    pub fn load_usage_daily(
        &self,
        provider: ProviderId,
        history_days: u16,
    ) -> Result<UsageStatistics> {
        match self.usage_reads(provider)? {
            UsageReads::Nothing => return Ok(UsageStatistics::default()),
            UsageReads::CodexAccount(account) => {
                return self.account_statistics_for(&account, history_days);
            }
            UsageReads::Stored => {}
        }
        let mut statement = self.conn.prepare(
            "SELECT date, input_tokens, cached_input_tokens, output_tokens,
                    requests, estimated_cost_microusd, priced_requests, cache_savings_microusd
             FROM usage_daily
             WHERE provider = ?1
             ORDER BY date ASC",
        )?;
        let rows = statement.query_map(params![provider.id()], |row| {
            let date_str = row.get::<_, String>(0)?;
            let usage = token_usage_from_row(row, 1)?;
            Ok((date_str, usage))
        })?;
        let mut daily = Vec::new();
        for row in rows {
            let (date_str, usage) = row?;
            if let Some(date) = parse_date_option(&date_str) {
                daily.push(DailyTokenUsage { date, usage });
            } else {
                eprintln!("Skipping usage_daily row with malformed date: {}", date_str);
            }
        }
        Ok(statistics_from_daily(&daily, history_days))
    }

    /// Deletes all locally derived usage data while preserving provider
    /// credentials, quota snapshots, and the cached pricing catalog.
    pub fn clear_usage_data(&self) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for table in [
            "usage_daily",
            "usage_hourly",
            "usage_model_daily",
            "usage_project_daily",
            "usage_file_daily",
            "usage_file_model_daily",
            "usage_source_cwd",
            "usage_events",
            "scan_files",
            "codex_events",
            "codex_event_links",
            "codex_names",
            "codex_legacy_daily",
            "codex_legacy_model_daily",
            "codex_legacy_hourly",
            "codex_legacy_sessions",
            "codex_legacy_cursors",
        ] {
            tx.execute(&format!("DELETE FROM {table}"), [])?;
        }
        tx.execute(
            "DELETE FROM meta WHERE key LIKE 'openrouter.analytics.%'",
            [],
        )?;
        // Rebuild existing attribution after a clear; never reassign history.
        if let Some(mut state) = self.codex_attribution()? {
            state.ready = false;
            tx.execute(
                "UPDATE meta SET value=?1 WHERE key='codex.accounts.v1'",
                [serde_json::to_string(&state)?],
            )?;
        }
        tx.execute("UPDATE provider_meta SET usage_fetched_at = NULL", [])?;
        tx.commit()?;
        Ok(())
    }

    /// Where reads of `provider`'s usage come from. Every read path routes
    /// through here so the special cases stay in one place.
    fn usage_reads(&self, provider: ProviderId) -> Result<UsageReads> {
        // OpenRouter rows from before credit-cost analytics stay hidden until
        // the analytics cache has been fetched.
        if provider.kind() == ProviderKind::OpenRouter
            && !self.has_openrouter_analytics(provider)?
        {
            return Ok(UsageReads::Nothing);
        }
        if provider == ProviderId::primary(ProviderKind::Codex)
            && let Some(account) = self.codex_account_for_reads()?
        {
            return Ok(UsageReads::CodexAccount(account));
        }
        Ok(UsageReads::Stored)
    }

    /// Hourly usage in `[start, end]`, local hours.
    pub fn load_usage_hourly(
        &self,
        provider: ProviderId,
        start: DateTime<Local>,
        end: DateTime<Local>,
    ) -> Result<BTreeMap<DateTime<Local>, TokenUsage>> {
        match self.usage_reads(provider)? {
            UsageReads::Nothing => return Ok(BTreeMap::new()),
            UsageReads::CodexAccount(account) => {
                return self.account_hourly_for(&account, start, end);
            }
            UsageReads::Stored => {}
        }
        let mut statement = self.conn.prepare(
            "SELECT hour, input_tokens, cached_input_tokens, output_tokens,
                    requests, estimated_cost_microusd, priced_requests, cache_savings_microusd
             FROM usage_hourly
             WHERE provider = ?1 AND hour >= ?2 AND hour <= ?3
             ORDER BY hour ASC",
        )?;
        let start_key = hour_key(start);
        let end_key = hour_key(end);
        let rows = statement.query_map(params![provider.id(), start_key, end_key], |row| {
            let hour_str = row.get::<_, String>(0)?;
            let usage = token_usage_from_row(row, 1)?;
            Ok((hour_str, usage))
        })?;
        let mut hourly = BTreeMap::<DateTime<Local>, TokenUsage>::new();
        for row in rows {
            let (hour_str, usage) = row?;
            if let Some(dt) = parse_datetime_option(&hour_str) {
                let hour = dt.with_timezone(&Local);
                hourly.entry(truncate_hour(hour)).or_default().add(&usage);
            } else {
                eprintln!(
                    "Skipping usage_hourly row with malformed hour: {}",
                    hour_str
                );
            }
        }
        Ok(hourly)
    }

    /// Replaces every derived row of `provider` in one transaction. With
    /// `daily_since`, only daily rows from that date on are authoritative and
    /// older days are kept. Hours are upserted rather than replaced, so a
    /// rollup without hours leaves the stored ones alone.
    pub(crate) fn save_rollup(
        &self,
        provider: ProviderId,
        rollup: &Rollup,
        daily_since: Option<NaiveDate>,
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        self.write_rollup(provider, rollup, daily_since)?;
        tx.commit()?;
        Ok(())
    }

    /// Replaces a full scan, including its recent hours and conversation days.
    pub(crate) fn replace_usage_rollup(
        &self,
        provider: ProviderId,
        rollup: &Rollup,
        files: &[(String, DailyTokenUsage)],
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM usage_hourly WHERE provider = ?1",
            [provider.id()],
        )?;
        tx.execute(
            "DELETE FROM usage_file_daily WHERE provider = ?1",
            [provider.id()],
        )?;
        {
            let mut insert = tx.prepare(
                "INSERT INTO usage_file_daily(
                    provider, path, date, input_tokens, cached_input_tokens, output_tokens,
                    requests, estimated_cost_microusd, priced_requests, cache_savings_microusd
                 ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for (path, entry) in files {
                insert.execute(params![
                    provider.id(),
                    path,
                    entry.date.to_string(),
                    entry.usage.input_tokens as i64,
                    entry.usage.cached_input_tokens as i64,
                    entry.usage.output_tokens as i64,
                    entry.usage.requests as i64,
                    entry.usage.estimated_cost_microusd as i64,
                    entry.usage.priced_requests as i64,
                    entry.usage.cache_savings_microusd as i64,
                ])?;
            }
        }
        self.write_rollup(provider, rollup, None)?;
        tx.commit()?;
        Ok(())
    }

    fn write_rollup(
        &self,
        provider: ProviderId,
        rollup: &Rollup,
        daily_since: Option<NaiveDate>,
    ) -> Result<()> {
        self.replace_usage_daily_bounded(provider, &rollup.daily, daily_since)?;
        self.replace_keyed_daily_in_transaction(
            "usage_model_daily",
            "model",
            provider,
            &rollup.models,
            daily_since,
        )?;
        self.replace_keyed_daily_in_transaction(
            "usage_project_daily",
            "project",
            provider,
            &rollup.projects,
            daily_since,
        )?;
        self.write_usage_hourly(provider, &rollup.hourly)
    }

    fn write_usage_hourly(
        &self,
        provider: ProviderId,
        hours: &[(DateTime<Local>, TokenUsage)],
    ) -> Result<()> {
        let cutoff = hourly_cutoff();
        // Retention applies to every provider, not just the one being written.
        self.conn
            .execute("DELETE FROM usage_hourly WHERE hour < ?1", params![cutoff])?;
        // Unchanged rows are skipped: rescans rewrite the whole window.
        let mut insert = self.conn.prepare(
            "INSERT INTO usage_hourly(
                provider, hour, input_tokens, cached_input_tokens, output_tokens,
                requests, estimated_cost_microusd, priced_requests, cache_savings_microusd
             ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(provider, hour) DO UPDATE SET
                input_tokens=excluded.input_tokens,
                cached_input_tokens=excluded.cached_input_tokens,
                output_tokens=excluded.output_tokens,
                requests=excluded.requests,
                estimated_cost_microusd=excluded.estimated_cost_microusd,
                priced_requests=excluded.priced_requests,
                cache_savings_microusd=excluded.cache_savings_microusd
             WHERE (usage_hourly.input_tokens, usage_hourly.cached_input_tokens,
                    usage_hourly.output_tokens, usage_hourly.requests,
                    usage_hourly.estimated_cost_microusd, usage_hourly.priced_requests,
                    usage_hourly.cache_savings_microusd)
                <> (excluded.input_tokens, excluded.cached_input_tokens,
                    excluded.output_tokens, excluded.requests,
                    excluded.estimated_cost_microusd, excluded.priced_requests,
                    excluded.cache_savings_microusd)",
        )?;
        for (hour, usage) in hours {
            let hour_key = hour_key(*hour);
            if hour_key < cutoff {
                continue;
            }
            insert.execute(params![
                provider.id(),
                hour_key,
                usage.input_tokens as i64,
                usage.cached_input_tokens as i64,
                usage.output_tokens as i64,
                usage.requests as i64,
                usage.estimated_cost_microusd as i64,
                usage.priced_requests as i64,
                usage.cache_savings_microusd as i64,
            ])?;
        }
        Ok(())
    }

    fn replace_usage_daily_bounded(
        &self,
        provider: ProviderId,
        days: &[DailyTokenUsage],
        since: Option<NaiveDate>,
    ) -> Result<()> {
        let mut retained = BTreeSet::new();
        {
            let mut insert = self.conn.prepare(
                "INSERT INTO usage_daily(
                    provider, date, input_tokens, cached_input_tokens, output_tokens,
                    requests, estimated_cost_microusd, priced_requests, cache_savings_microusd
                 ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(provider, date) DO UPDATE SET
                    input_tokens=excluded.input_tokens,
                    cached_input_tokens=excluded.cached_input_tokens,
                    output_tokens=excluded.output_tokens,
                    requests=excluded.requests,
                    estimated_cost_microusd=excluded.estimated_cost_microusd,
                    priced_requests=excluded.priced_requests,
                    cache_savings_microusd=excluded.cache_savings_microusd
                 WHERE input_tokens IS NOT excluded.input_tokens
                    OR cached_input_tokens IS NOT excluded.cached_input_tokens
                    OR output_tokens IS NOT excluded.output_tokens
                    OR requests IS NOT excluded.requests
                    OR estimated_cost_microusd IS NOT excluded.estimated_cost_microusd
                    OR priced_requests IS NOT excluded.priced_requests
                    OR cache_savings_microusd IS NOT excluded.cache_savings_microusd",
            )?;
            for entry in days {
                retained.insert(entry.date.to_string());
                insert.execute(params![
                    provider.id(),
                    entry.date.to_string(),
                    entry.usage.input_tokens as i64,
                    entry.usage.cached_input_tokens as i64,
                    entry.usage.output_tokens as i64,
                    entry.usage.requests as i64,
                    entry.usage.estimated_cost_microusd as i64,
                    entry.usage.priced_requests as i64,
                    entry.usage.cache_savings_microusd as i64,
                ])?;
            }
        }
        self.conn.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS retained_daily(date TEXT PRIMARY KEY NOT NULL);
             DELETE FROM retained_daily;",
        )?;
        {
            let mut keep = self
                .conn
                .prepare("INSERT OR IGNORE INTO temp.retained_daily(date) VALUES(?1)")?;
            for date in &retained {
                keep.execute(params![date])?;
            }
        }
        self.conn.execute(
            "DELETE FROM usage_daily
             WHERE provider = ?1 AND date >= ?2
               AND date NOT IN (SELECT date FROM temp.retained_daily)",
            params![
                provider.id(),
                since.map(|date| date.to_string()).unwrap_or_default()
            ],
        )?;
        self.conn.execute("DELETE FROM temp.retained_daily", [])?;
        Ok(())
    }

    pub fn usage_fetched_at(&self, provider: ProviderId) -> Result<Option<DateTime<Utc>>> {
        let mut statement = self
            .conn
            .prepare("SELECT usage_fetched_at FROM provider_meta WHERE provider = ?1")?;
        let value: Option<Option<String>> = statement
            .query_row(params![provider.id()], |row| row.get(0))
            .optional()?;
        Ok(value
            .flatten()
            .and_then(|raw| DateTime::parse_from_rfc3339(&raw).ok())
            .map(|dt| dt.with_timezone(&Utc)))
    }

    /// Records a remote usage fetch together with the caller's own format
    /// `version`, which [`Self::usage_version`] reads back.
    pub fn set_usage_fetched_at(
        &self,
        provider: ProviderId,
        fetched_at: DateTime<Utc>,
        version: u8,
    ) -> Result<()> {
        self.upsert_provider_meta(provider, Some(fetched_at), i64::from(version), None)
    }

    pub fn usage_version(&self, provider: ProviderId) -> Result<u8> {
        let mut statement = self
            .conn
            .prepare("SELECT schema_version FROM provider_meta WHERE provider = ?1")?;
        let version: Option<i64> = statement
            .query_row(params![provider.id()], |row| row.get(0))
            .optional()?;
        Ok(version.unwrap_or(0) as u8)
    }

    pub(crate) fn load_codex_cache(&self, provider: ProviderId) -> Result<UsageCache> {
        let flags = self.provider_flags(provider)?;
        let mut pricing_rebuild_needed = flags
            .get("pricing_rebuild_needed")
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        let version = flags
            .get("cache_version")
            .and_then(|value| value.as_u64())
            .unwrap_or(u64::from(CODEX_CACHE_VERSION)) as u8;
        if version != CODEX_CACHE_VERSION {
            pricing_rebuild_needed = true;
        }

        let mut files = BTreeMap::new();
        {
            let mut statement = self
                .conn
                .prepare("SELECT path, offset, meta_json FROM scan_files WHERE provider = ?1")?;
            let rows = statement.query_map(params![provider.id()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)? as u64,
                    row.get::<_, String>(2)?,
                ))
            })?;
            for row in rows {
                let (path, offset, meta_json) = row?;
                let meta: CodexFileMeta = serde_json::from_str(&meta_json).unwrap_or_default();
                files.insert(
                    path,
                    CachedSessionFile {
                        offset,
                        filter: meta.filter,
                        file_identity: meta.file_identity,
                        daily: Vec::new(),
                        current_model: meta.current_model,
                        fast_service_tier: meta.fast_service_tier,
                        model_daily: BTreeMap::new(),
                        last_usage_signature: meta.last_usage_signature,
                        saw_session_meta: meta.saw_session_meta,
                        suppressing_fork_copies: meta.suppressing_fork_copies,
                        fork_copy_anchor_ms: meta.fork_copy_anchor_ms,
                        session_id: meta.session_id,
                        cwd: None,
                        cwd_persisted: false,
                        persisted: true,
                    },
                );
            }
        }
        self.load_source_cwd(provider, |path, session, cwd| {
            if let Some(file) = files.get_mut(path) {
                // A row from another session predates a rebuild; rewrite it.
                file.cwd_persisted = session == codex_session_key(path, &file.session_id);
                file.cwd = Some(cwd);
            }
        })?;
        {
            let mut statement = self.conn.prepare(
                "SELECT path, date, input_tokens, cached_input_tokens, output_tokens,
                        requests, estimated_cost_microusd, priced_requests, cache_savings_microusd
                 FROM usage_file_daily WHERE provider = ?1",
            )?;
            let rows = statement.query_map(params![provider.id()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    token_usage_from_row(row, 2)?,
                ))
            })?;
            for row in rows {
                let (path, date_str, usage) = row?;
                if let Some(date) = parse_date_option(&date_str) {
                    let file = files.entry(path).or_default();
                    file.daily.push(DailyTokenUsage { date, usage });
                } else {
                    eprintln!(
                        "Skipping usage_file_daily row with malformed date: {}",
                        date_str
                    );
                }
            }
        }
        {
            let mut statement = self.conn.prepare(
                "SELECT path, date, model, input_tokens, cached_input_tokens, output_tokens,
                        requests, estimated_cost_microusd, priced_requests, cache_savings_microusd
                 FROM usage_file_model_daily WHERE provider = ?1",
            )?;
            let rows = statement.query_map(params![provider.id()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    token_usage_from_row(row, 3)?,
                ))
            })?;
            for row in rows {
                let (path, date_str, model, usage) = row?;
                if let Some(date) = parse_date_option(&date_str) {
                    let file = files.entry(path).or_default();
                    file.model_daily
                        .entry(model)
                        .or_default()
                        .push(DailyTokenUsage { date, usage });
                } else {
                    eprintln!(
                        "Skipping usage_file_model_daily row with malformed date: {}",
                        date_str
                    );
                }
            }
        }
        for file in files.values_mut() {
            file.daily.sort_by_key(|entry| entry.date);
            for days in file.model_daily.values_mut() {
                days.sort_by_key(|entry| entry.date);
            }
        }
        Ok(UsageCache {
            version,
            pricing_rebuild_needed,
            files,
        })
    }

    /// Saves the per-file scan state and replaces the provider rollup derived
    /// from it, with `hourly` as its recent hours.
    pub(crate) fn save_codex_cache(
        &self,
        provider: ProviderId,
        cache: &UsageCache,
        hourly: Vec<(DateTime<Local>, TokenUsage)>,
    ) -> Result<()> {
        // Files whose rows already equal the cache are never rewritten; only
        // dirty files are replaced and files that left the cache are deleted.
        let stale = self.stale_codex_paths(provider, cache)?;
        let dirty = cache.files.values().filter(|file| !file.persisted).count();
        if dirty > 0 || !stale.is_empty() {
            let tx = self.conn.unchecked_transaction()?;
            {
                let mut scan = tx.prepare(
                    "INSERT INTO scan_files(provider, path, offset, meta_json)
                     VALUES(?1, ?2, ?3, ?4)
                     ON CONFLICT(provider, path) DO UPDATE SET
                        offset=excluded.offset,
                        meta_json=excluded.meta_json",
                )?;
                let mut clear_daily =
                    tx.prepare("DELETE FROM usage_file_daily WHERE provider = ?1 AND path = ?2")?;
                let mut clear_models = tx.prepare(
                    "DELETE FROM usage_file_model_daily WHERE provider = ?1 AND path = ?2",
                )?;
                let mut daily = tx.prepare(
                    "INSERT INTO usage_file_daily(
                        provider, path, date, input_tokens, cached_input_tokens, output_tokens,
                        requests, estimated_cost_microusd, priced_requests, cache_savings_microusd
                     ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                )?;
                let mut models = tx.prepare(
                    "INSERT INTO usage_file_model_daily(
                        provider, path, date, model, input_tokens, cached_input_tokens,
                        output_tokens, requests, estimated_cost_microusd, priced_requests,
                        cache_savings_microusd
                     ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                )?;
                for (path, file) in cache.files.iter().filter(|(_, file)| !file.persisted) {
                    let meta = serde_json::to_string(&CodexFileMeta {
                        filter: file.filter.clone(),
                        file_identity: file.file_identity.clone(),
                        current_model: file.current_model.clone(),
                        fast_service_tier: file.fast_service_tier,
                        last_usage_signature: file.last_usage_signature.clone(),
                        saw_session_meta: file.saw_session_meta,
                        suppressing_fork_copies: file.suppressing_fork_copies,
                        fork_copy_anchor_ms: file.fork_copy_anchor_ms,
                        session_id: file.session_id.clone(),
                    })?;
                    scan.execute(params![provider.id(), path, file.offset as i64, meta])?;
                    clear_daily.execute(params![provider.id(), path])?;
                    clear_models.execute(params![provider.id(), path])?;
                    for entry in &file.daily {
                        daily.execute(params![
                            provider.id(),
                            path,
                            entry.date.to_string(),
                            entry.usage.input_tokens as i64,
                            entry.usage.cached_input_tokens as i64,
                            entry.usage.output_tokens as i64,
                            entry.usage.requests as i64,
                            entry.usage.estimated_cost_microusd as i64,
                            entry.usage.priced_requests as i64,
                            entry.usage.cache_savings_microusd as i64,
                        ])?;
                    }
                    for (model, days) in &file.model_daily {
                        for entry in days {
                            models.execute(params![
                                provider.id(),
                                path,
                                entry.date.to_string(),
                                model,
                                entry.usage.input_tokens as i64,
                                entry.usage.cached_input_tokens as i64,
                                entry.usage.output_tokens as i64,
                                entry.usage.requests as i64,
                                entry.usage.estimated_cost_microusd as i64,
                                entry.usage.priced_requests as i64,
                                entry.usage.cache_savings_microusd as i64,
                            ])?;
                        }
                    }
                }
            }
            delete_stale_file_rows(&tx, provider, &stale)?;
            tx.commit()?;
            if dirty + stale.len() >= 100 {
                self.checkpoint_wal()?;
            }
        }
        self.save_source_cwd(
            provider,
            cache
                .files
                .iter()
                .filter(|(_, file)| !file.cwd_persisted)
                .filter_map(|(path, file)| {
                    Some((
                        path.as_str(),
                        codex_session_key(path, &file.session_id),
                        file.cwd.as_deref()?,
                    ))
                }),
        )?;

        let flags = json!({
            "cache_version": cache.version,
            "pricing_rebuild_needed": cache.pricing_rebuild_needed,
        });
        self.upsert_provider_meta(
            provider,
            None,
            i64::from(cache.version),
            Some(flags.to_string()),
        )?;
        self.save_rollup(provider, &cache.rollup(hourly), None)
    }

    /// Paths with stored per-file Codex rows that are no longer in `cache`.
    fn stale_codex_paths(&self, provider: ProviderId, cache: &UsageCache) -> Result<Vec<String>> {
        let mut statement = self.conn.prepare(
            "SELECT path FROM scan_files WHERE provider = ?1
             UNION SELECT path FROM usage_file_daily WHERE provider = ?1
             UNION SELECT path FROM usage_file_model_daily WHERE provider = ?1",
        )?;
        let rows = statement.query_map(params![provider.id()], |row| row.get::<_, String>(0))?;
        let mut stale = Vec::new();
        for path in rows {
            let path = path?;
            if !cache.files.contains_key(&path) {
                stale.push(path);
            }
        }
        Ok(stale)
    }

    /// Scanned byte offset per Claude log, without loading any events. `None`
    /// when the stored cache predates the current version and needs a rebuild.
    pub(crate) fn load_claude_scan_offsets(
        &self,
        provider: ProviderId,
    ) -> Result<Option<ClaudeScanOffsets>> {
        let flags = self.provider_flags(provider)?;
        let version = flags
            .get("cache_version")
            .and_then(|value| value.as_u64())
            .unwrap_or(u64::from(CLAUDE_CACHE_VERSION)) as u8;
        if version != CLAUDE_CACHE_VERSION {
            return Ok(None);
        }
        let mut statement = self
            .conn
            .prepare("SELECT path, offset, meta_json FROM scan_files WHERE provider = ?1")?;
        let rows = statement.query_map(params![provider.id()], |row| {
            let raw: String = row.get(2)?;
            let meta: ClaudeFileMeta = serde_json::from_str(&raw).unwrap_or_default();
            Ok((
                row.get::<_, String>(0)?,
                (row.get::<_, i64>(1)? as u64, meta.file_identity),
            ))
        })?;
        Ok(Some(rows.collect::<rusqlite::Result<_>>()?))
    }

    pub(crate) fn load_claude_cache(&self, provider: ProviderId) -> Result<ClaudeUsageCache> {
        let flags = self.provider_flags(provider)?;
        let version = flags
            .get("cache_version")
            .and_then(|value| value.as_u64())
            .unwrap_or(u64::from(CLAUDE_CACHE_VERSION)) as u8;
        if version != CLAUDE_CACHE_VERSION {
            return Ok(ClaudeUsageCache::default());
        }

        let mut files = BTreeMap::new();
        let mut scanned = BTreeSet::new();
        {
            let mut statement = self
                .conn
                .prepare("SELECT path, offset, meta_json FROM scan_files WHERE provider = ?1")?;
            let rows = statement.query_map(params![provider.id()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)? as u64,
                    row.get::<_, String>(2)?,
                ))
            })?;
            for row in rows {
                let (path, offset, raw) = row?;
                let meta: ClaudeFileMeta = serde_json::from_str(&raw).unwrap_or_default();
                scanned.insert(path.clone());
                files.insert(
                    path,
                    CachedClaudeSessionFile {
                        offset,
                        file_identity: meta.file_identity,
                        entries: Vec::new(),
                        persisted: None,
                        cwd: None,
                        cwd_persisted: false,
                    },
                );
            }
        }
        {
            let mut statement = self.conn.prepare(
                "SELECT path, ts, message_id, request_id, is_sidechain, has_speed,
                        input_tokens, cached_input_tokens, output_tokens,
                        requests, estimated_cost_microusd, priced_requests,
                        cache_savings_microusd, model
                 FROM usage_events
                 WHERE provider = ?1
                 ORDER BY path ASC, event_ord ASC",
            )?;
            let rows = statement.query_map(params![provider.id()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, i64>(5)?,
                    token_usage_from_row(row, 6)?,
                    row.get(13)?,
                ))
            })?;
            for row in rows {
                let (
                    path,
                    ts_str,
                    message_id,
                    request_id,
                    is_sidechain_i64,
                    has_speed_i64,
                    usage,
                    model,
                ) = row?;
                if let Some(timestamp) = parse_datetime_option(&ts_str) {
                    let entry = CachedClaudeUsageEntry {
                        timestamp,
                        message_id,
                        request_id,
                        is_sidechain: is_sidechain_i64 != 0,
                        has_speed: has_speed_i64 != 0,
                        usage,
                        model,
                    };
                    files.entry(path).or_default().entries.push(entry);
                } else {
                    eprintln!(
                        "Skipping usage_events row with malformed timestamp: {}",
                        ts_str
                    );
                }
            }
        }
        self.load_source_cwd(provider, |path, _, cwd| {
            if let Some(file) = files.get_mut(path) {
                file.cwd = Some(cwd);
                file.cwd_persisted = true;
            }
        })?;
        // Only files with a stored scan row are trusted to match the DB;
        // anything else (orphan events) is rewritten in full on the next save.
        for (path, file) in &mut files {
            if scanned.contains(path) {
                file.persisted = Some((file.offset, file.entries.len()));
            }
        }
        Ok(ClaudeUsageCache { version, files })
    }

    pub(crate) fn save_claude_cache(
        &self,
        provider: ProviderId,
        cache: &ClaudeUsageCache,
    ) -> Result<()> {
        // A file is clean when its stored offset and event count match; then
        // only events appended past the stored count are written. Anything
        // else (new, rebuilt, pruned) is rewritten and its tail truncated.
        let pending = |file: &CachedClaudeSessionFile| {
            file.persisted != Some((file.offset, file.entries.len()))
        };
        let stale = self.stale_claude_paths(provider, cache)?;
        if !stale.is_empty() || cache.files.values().any(pending) {
            let tx = self.conn.unchecked_transaction()?;
            {
                let mut scan = tx.prepare(
                    "INSERT INTO scan_files(provider, path, offset, meta_json)
                     VALUES(?1, ?2, ?3, ?4)
                     ON CONFLICT(provider, path) DO UPDATE SET offset=excluded.offset, meta_json=excluded.meta_json
                     WHERE offset IS NOT excluded.offset OR meta_json IS NOT excluded.meta_json",
                )?;
                let mut events = tx.prepare(
                    "INSERT INTO usage_events(
                        provider, path, event_ord, ts, message_id, request_id,
                        is_sidechain, has_speed, input_tokens, cached_input_tokens,
                        output_tokens, requests, estimated_cost_microusd, priced_requests,
                        cache_savings_microusd, model
                     ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
                     ON CONFLICT(provider, path, event_ord) DO UPDATE SET
                        ts=excluded.ts,
                        message_id=excluded.message_id,
                        request_id=excluded.request_id,
                        is_sidechain=excluded.is_sidechain,
                        has_speed=excluded.has_speed,
                        input_tokens=excluded.input_tokens,
                        cached_input_tokens=excluded.cached_input_tokens,
                        output_tokens=excluded.output_tokens,
                        requests=excluded.requests,
                        estimated_cost_microusd=excluded.estimated_cost_microusd,
                        priced_requests=excluded.priced_requests,
                        cache_savings_microusd=excluded.cache_savings_microusd,
                        model=excluded.model
                     WHERE ts IS NOT excluded.ts
                        OR message_id IS NOT excluded.message_id
                        OR request_id IS NOT excluded.request_id
                        OR is_sidechain IS NOT excluded.is_sidechain
                        OR has_speed IS NOT excluded.has_speed
                        OR input_tokens IS NOT excluded.input_tokens
                        OR cached_input_tokens IS NOT excluded.cached_input_tokens
                        OR output_tokens IS NOT excluded.output_tokens
                        OR requests IS NOT excluded.requests
                        OR estimated_cost_microusd IS NOT excluded.estimated_cost_microusd
                        OR priced_requests IS NOT excluded.priced_requests
                        OR cache_savings_microusd IS NOT excluded.cache_savings_microusd
                        OR model IS NOT excluded.model",
                )?;
                let mut preseed_bounds = tx.prepare(
                    "INSERT INTO usage_event_path_bounds(provider, path, min_ts, max_ts)
                     VALUES(?1, ?2, ?3, ?4)
                     ON CONFLICT(provider, path) DO UPDATE SET
                        min_ts = CASE WHEN excluded.min_ts < min_ts THEN excluded.min_ts ELSE min_ts END,
                        max_ts = CASE WHEN excluded.max_ts > max_ts THEN excluded.max_ts ELSE max_ts END
                     WHERE excluded.min_ts < min_ts OR excluded.max_ts > max_ts",
                )?;
                let mut reset_bounds = tx.prepare(
                    "INSERT INTO usage_event_path_bounds(provider, path, min_ts, max_ts)
                     VALUES(?1, ?2, ?3, ?4)
                     ON CONFLICT(provider, path) DO UPDATE SET
                        min_ts = excluded.min_ts,
                        max_ts = excluded.max_ts",
                )?;
                for (path, file) in cache.files.iter().filter(|(_, file)| pending(file)) {
                    let meta = serde_json::to_string(&ClaudeFileMeta {
                        file_identity: file.file_identity.clone(),
                    })?;
                    scan.execute(params![provider.id(), path, file.offset as i64, meta])?;
                    let first_new = match file.persisted {
                        Some((_, stored)) if stored <= file.entries.len() => stored,
                        _ => 0,
                    };
                    let slice = &file.entries[first_new..];
                    let formatted_ts: Vec<String> = slice
                        .iter()
                        .map(|entry| entry.timestamp.to_rfc3339())
                        .collect();
                    let slice_bounds = formatted_ts.iter().fold(None::<(&str, &str)>, |acc, ts| {
                        let s = ts.as_str();
                        Some(match acc {
                            None => (s, s),
                            Some((lo, hi)) => (lo.min(s), hi.max(s)),
                        })
                    });
                    if let Some((min_ts, max_ts)) = slice_bounds {
                        // Pre-seed per-path bounds once before inserting the file's
                        // events so the AFTER INSERT trigger skips per-row rewrites.
                        preseed_bounds.execute(params![provider.id(), path, min_ts, max_ts])?;
                    }
                    for ((event_ord, entry), ts) in file
                        .entries
                        .iter()
                        .enumerate()
                        .skip(first_new)
                        .zip(&formatted_ts)
                    {
                        events.execute(params![
                            provider.id(),
                            path,
                            event_ord as i64,
                            ts,
                            entry.message_id,
                            entry.request_id,
                            i64::from(entry.is_sidechain),
                            i64::from(entry.has_speed),
                            entry.usage.input_tokens as i64,
                            entry.usage.cached_input_tokens as i64,
                            entry.usage.output_tokens as i64,
                            entry.usage.requests as i64,
                            entry.usage.estimated_cost_microusd as i64,
                            entry.usage.priced_requests as i64,
                            entry.usage.cache_savings_microusd as i64,
                            entry.model,
                        ])?;
                    }
                    if first_new == 0 {
                        // Rebuilt or pruned: drop ordinals past the new end.
                        tx.execute(
                            "DELETE FROM usage_events
                             WHERE provider = ?1 AND path = ?2 AND event_ord >= ?3",
                            params![provider.id(), path, file.entries.len() as i64],
                        )?;
                        if let Some((min_ts, max_ts)) = slice_bounds {
                            // Restore exact bounds after a full file rewrite/truncation
                            // in case UPDATE/DELETE triggers cleared a shrunk bound to NULL.
                            reset_bounds.execute(params![provider.id(), path, min_ts, max_ts])?;
                        }
                    }
                }
            }
            delete_stale_event_rows(&tx, provider, &stale)?;
            tx.commit()?;
            if stale.len() + cache.files.values().filter(|file| pending(file)).count() >= 100 {
                self.checkpoint_wal()?;
            }
        }
        self.save_source_cwd(
            provider,
            cache
                .files
                .iter()
                .filter(|(_, file)| !file.cwd_persisted)
                .filter_map(|(path, file)| {
                    Some((path.as_str(), path.clone(), file.cwd.as_deref()?))
                }),
        )?;

        let flags = json!({ "cache_version": cache.version });
        self.upsert_provider_meta(
            provider,
            None,
            i64::from(cache.version),
            Some(flags.to_string()),
        )?;
        Ok(())
    }

    /// Paths with stored scan or event rows that are no longer in `cache`.
    fn stale_claude_paths(
        &self,
        provider: ProviderId,
        cache: &ClaudeUsageCache,
    ) -> Result<Vec<String>> {
        let mut statement = self.conn.prepare(
            "SELECT path FROM scan_files WHERE provider = ?1
             UNION SELECT DISTINCT path FROM usage_events WHERE provider = ?1",
        )?;
        let rows = statement.query_map(params![provider.id()], |row| row.get::<_, String>(0))?;
        let mut stale = Vec::new();
        for path in rows {
            let path = path?;
            if !cache.files.contains_key(&path) {
                stale.push(path);
            }
        }
        Ok(stale)
    }

    fn provider_flags(&self, provider: ProviderId) -> Result<serde_json::Value> {
        let mut statement = self
            .conn
            .prepare("SELECT flags_json FROM provider_meta WHERE provider = ?1")?;
        let flags: Option<String> = statement
            .query_row(params![provider.id()], |row| row.get(0))
            .optional()?;
        Ok(flags
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_else(|| json!({})))
    }

    fn upsert_provider_meta(
        &self,
        provider: ProviderId,
        usage_fetched_at: Option<DateTime<Utc>>,
        schema_version: i64,
        flags_json: Option<String>,
    ) -> Result<()> {
        let existing_flags = self.provider_flags(provider)?;
        let flags = flags_json.unwrap_or_else(|| existing_flags.to_string());
        let fetched = usage_fetched_at.map(|at| at.to_rfc3339()).or_else(|| {
            self.usage_fetched_at(provider)
                .ok()
                .flatten()
                .map(|at| at.to_rfc3339())
        });
        self.conn.execute(
            "INSERT INTO provider_meta(provider, usage_fetched_at, schema_version, flags_json)
             VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(provider) DO UPDATE SET
                usage_fetched_at=COALESCE(excluded.usage_fetched_at, provider_meta.usage_fetched_at),
                schema_version=excluded.schema_version,
                flags_json=excluded.flags_json
             WHERE provider_meta.usage_fetched_at IS NOT COALESCE(excluded.usage_fetched_at, provider_meta.usage_fetched_at)
                OR provider_meta.schema_version IS NOT excluded.schema_version
                OR provider_meta.flags_json IS NOT excluded.flags_json",
            params![provider.id(), fetched, schema_version, flags],
        )?;
        Ok(())
    }

    pub(crate) fn load_openrouter_analytics(&self, provider: ProviderId) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                params![openrouter_analytics_key(provider)],
                |row| row.get(0),
            )
            .optional()?)
    }

    fn has_openrouter_analytics(&self, provider: ProviderId) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM meta WHERE key = ?1)",
            params![openrouter_analytics_key(provider)],
            |row| row.get(0),
        )?)
    }

    pub(crate) fn save_openrouter_analytics(
        &self,
        provider: ProviderId,
        cache: &str,
        version: u8,
        rollup: &Rollup,
        at: DateTime<Utc>,
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        self.write_rollup(provider, rollup, None)?;
        self.set_meta(&openrouter_analytics_key(provider), cache)?;
        self.set_usage_fetched_at(provider, at, version)?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn load_openrouter_key_directory(&self, account: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                params![format!("openrouter-key-directory:{account}")],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub(crate) fn save_openrouter_key_directory(&self, account: &str, value: &str) -> Result<()> {
        self.set_meta(&format!("openrouter-key-directory:{account}"), value)
    }

    fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta(key, value) VALUES(?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value
             WHERE meta.value IS NOT excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn count_session_paths(
        &self,
        provider: ProviderId,
        start: NaiveDate,
        end: NaiveDate,
    ) -> Result<u64> {
        match self.usage_reads(provider)? {
            UsageReads::Nothing => return Ok(0),
            UsageReads::CodexAccount(account) => {
                return self.account_sessions_for(&account, start, end);
            }
            UsageReads::Stored => {}
        }
        let from_files: i64 = self.conn.query_row(
            "SELECT COUNT(DISTINCT path) FROM usage_file_daily
             WHERE provider = ?1 AND date >= ?2 AND date <= ?3",
            params![provider.id(), start.to_string(), end.to_string()],
            |row| row.get(0),
        )?;
        if from_files > 0 {
            return Ok(from_files as u64);
        }

        // Claude (and any other event-scanned provider) never writes
        // usage_file_daily — only usage_events + rolled-up usage_daily.
        let start_ts = start_of_local_day(start).with_timezone(&Utc).to_rfc3339();
        let end_ts = start_of_local_day(end + Duration::days(1))
            .with_timezone(&Utc)
            .to_rfc3339();
        self.count_event_session_paths(provider.id(), &start_ts, &end_ts)
    }

    fn count_event_session_paths(
        &self,
        provider: &str,
        start_ts: &str,
        end_ts: &str,
    ) -> Result<u64> {
        if start_ts >= end_ts {
            return Ok(0);
        }
        let from_events: i64 = self.conn.query_row(
            SQL_COUNT_EVENT_PATHS,
            params![provider, start_ts, end_ts],
            |row| row.get(0),
        )?;
        Ok(from_events.max(0) as u64)
    }

    pub fn load_model_breakdown(
        &self,
        provider: ProviderId,
        start: NaiveDate,
        end: NaiveDate,
    ) -> Result<Vec<(String, TokenUsage)>> {
        match self.usage_reads(provider)? {
            UsageReads::Nothing => return Ok(Vec::new()),
            UsageReads::CodexAccount(account) => {
                let mut merged = BTreeMap::<String, TokenUsage>::new();
                for (model, _, usage) in self.account_daily_for(&account, start, end)? {
                    merged.entry(model).or_default().add(&usage);
                }
                return Ok(merged.into_iter().collect());
            }
            UsageReads::Stored => {}
        }
        let mut statement = self.conn.prepare(
            "SELECT model, input_tokens, cached_input_tokens, output_tokens,
                    requests, estimated_cost_microusd, priced_requests, cache_savings_microusd
             FROM usage_model_daily
             WHERE provider = ?1 AND date >= ?2 AND date <= ?3",
        )?;
        let rows = statement.query_map(
            params![provider.id(), start.to_string(), end.to_string()],
            |row| {
                let model: String = row.get(0)?;
                Ok((model, token_usage_from_row(row, 1)?))
            },
        )?;
        let mut merged = BTreeMap::<String, TokenUsage>::new();
        for row in rows {
            let (model, usage) = row?;
            merged.entry(model).or_default().add(&usage);
        }
        Ok(merged.into_iter().collect())
    }

    /// Date-preserving model rows for activity cards, using the same cached data
    /// as the Usage screen. Call off the UI thread; no provider requests.
    pub(crate) fn load_model_daily(
        &self,
        provider: ProviderId,
        start: NaiveDate,
        end: NaiveDate,
    ) -> Result<Vec<(String, NaiveDate, TokenUsage)>> {
        match self.usage_reads(provider)? {
            UsageReads::Nothing => return Ok(Vec::new()),
            UsageReads::CodexAccount(account) => {
                return self.account_daily_for(&account, start, end);
            }
            UsageReads::Stored => {}
        }
        let mut statement = self.conn.prepare(
            "SELECT model, date, input_tokens, cached_input_tokens, output_tokens,
                    requests, estimated_cost_microusd, priced_requests, cache_savings_microusd
             FROM usage_model_daily
             WHERE provider = ?1 AND date >= ?2 AND date <= ?3
             ORDER BY date, model",
        )?;
        let rows = statement.query_map(
            params![provider.id(), start.to_string(), end.to_string()],
            |row| {
                let model: String = row.get(0)?;
                let date: String = row.get(1)?;
                Ok((model, date, token_usage_from_row(row, 2)?))
            },
        )?;
        rows.map(|row| {
            let (model, date, usage) = row?;
            Ok((model, NaiveDate::parse_from_str(&date, "%Y-%m-%d")?, usage))
        })
        .collect()
    }

    /// Replaces a provider's `(date, key)` rollup in `table`, whose key column
    /// is `column`. Unchanged rows are left untouched.
    fn replace_keyed_daily_in_transaction(
        &self,
        table: &str,
        column: &str,
        provider: ProviderId,
        rows: &[(String, NaiveDate, TokenUsage)],
        since: Option<NaiveDate>,
    ) -> Result<()> {
        let mut retained = BTreeSet::new();
        {
            let mut insert = self.conn.prepare(&format!(
                "INSERT INTO {table}(
                    provider, date, {column}, input_tokens, cached_input_tokens, output_tokens,
                    requests, estimated_cost_microusd, priced_requests, cache_savings_microusd
                 ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(provider, date, {column}) DO UPDATE SET
                    input_tokens=excluded.input_tokens,
                    cached_input_tokens=excluded.cached_input_tokens,
                    output_tokens=excluded.output_tokens,
                    requests=excluded.requests,
                    estimated_cost_microusd=excluded.estimated_cost_microusd,
                    priced_requests=excluded.priced_requests,
                    cache_savings_microusd=excluded.cache_savings_microusd
                 WHERE input_tokens IS NOT excluded.input_tokens
                    OR cached_input_tokens IS NOT excluded.cached_input_tokens
                    OR output_tokens IS NOT excluded.output_tokens
                    OR requests IS NOT excluded.requests
                    OR estimated_cost_microusd IS NOT excluded.estimated_cost_microusd
                    OR priced_requests IS NOT excluded.priced_requests
                    OR cache_savings_microusd IS NOT excluded.cache_savings_microusd"
            ))?;
            for (key, date, usage) in rows {
                retained.insert((date.to_string(), key.clone()));
                insert.execute(params![
                    provider.id(),
                    date.to_string(),
                    key,
                    usage.input_tokens as i64,
                    usage.cached_input_tokens as i64,
                    usage.output_tokens as i64,
                    usage.requests as i64,
                    usage.estimated_cost_microusd as i64,
                    usage.priced_requests as i64,
                    usage.cache_savings_microusd as i64,
                ])?;
            }
        }
        self.conn.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS retained_keyed_daily(
                date TEXT NOT NULL, key TEXT NOT NULL, PRIMARY KEY (date, key)
             );
             DELETE FROM retained_keyed_daily;",
        )?;
        {
            let mut keep = self.conn.prepare(
                "INSERT OR IGNORE INTO temp.retained_keyed_daily(date, key) VALUES(?1, ?2)",
            )?;
            for (date, key) in &retained {
                keep.execute(params![date, key])?;
            }
        }
        self.conn.execute(
            &format!(
                "DELETE FROM {table}
                 WHERE provider = ?1 AND (?2 IS NULL OR date >= ?2) AND NOT EXISTS (
                    SELECT 1 FROM temp.retained_keyed_daily r
                    WHERE r.date = {table}.date AND r.key = {table}.{column}
                 )"
            ),
            params![provider.id(), since.map(|date| date.to_string())],
        )?;
        self.conn
            .execute("DELETE FROM temp.retained_keyed_daily", [])?;
        Ok(())
    }

    /// Calls `apply(path, session, cwd)` for every stored log `cwd` of `provider`.
    fn load_source_cwd(
        &self,
        provider: ProviderId,
        mut apply: impl FnMut(&str, String, String),
    ) -> Result<()> {
        let mut statement = self
            .conn
            .prepare("SELECT path, session, cwd FROM usage_source_cwd WHERE provider = ?1")?;
        let rows = statement.query_map(params![provider.id()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (path, session, cwd) = row?;
            apply(&path, session, cwd);
        }
        Ok(())
    }

    /// Upserts `(path, session, cwd)` rows. Only logs whose `cwd` changed are
    /// passed in, so an idle refresh writes nothing.
    fn save_source_cwd<'a>(
        &self,
        provider: ProviderId,
        rows: impl Iterator<Item = (&'a str, String, &'a str)>,
    ) -> Result<()> {
        let mut rows = rows.peekable();
        if rows.peek().is_none() {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut upsert = tx.prepare(
                "INSERT INTO usage_source_cwd(provider, path, session, cwd)
                 VALUES(?1, ?2, ?3, ?4)
                 ON CONFLICT(provider, path) DO UPDATE SET
                    session=excluded.session,
                    cwd=excluded.cwd",
            )?;
            for (path, session, cwd) in rows {
                upsert.execute(params![provider.id(), path, session, cwd])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// True while a scanned Claude log has no stored `cwd`, or logged usage
    /// has no project or recent hourly rollup yet. The next refresh must then
    /// skip the unchanged-logs shortcut, which would never fill them in.
    pub(crate) fn claude_rollup_missing(&self, provider: ProviderId) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM scan_files s
                WHERE s.provider = ?1 AND NOT EXISTS (
                    SELECT 1 FROM usage_source_cwd c
                    WHERE c.provider = s.provider AND c.path = s.path
                )
             ) OR (
                EXISTS(SELECT 1 FROM usage_events WHERE provider = ?1)
                AND NOT EXISTS(SELECT 1 FROM usage_project_daily WHERE provider = ?1)
             ) OR (
                EXISTS(SELECT 1 FROM usage_events WHERE provider = ?1 AND ts >= ?2)
                AND NOT EXISTS(SELECT 1 FROM usage_hourly WHERE provider = ?1)
             )",
            params![
                provider.id(),
                crate::platform::local_time::hourly_window_start(Local::now())
                    .with_timezone(&Utc)
                    .to_rfc3339()
            ],
            |row| row.get(0),
        )?)
    }

    /// Usage per project working directory in `[start, end]`. An empty `cwd`
    /// collects usage whose project is unknown.
    pub fn load_project_breakdown(
        &self,
        provider: ProviderId,
        start: NaiveDate,
        end: NaiveDate,
    ) -> Result<Vec<(String, TokenUsage)>> {
        match self.usage_reads(provider)? {
            UsageReads::Nothing => return Ok(Vec::new()),
            UsageReads::CodexAccount(account) => {
                return self.account_projects_for(&account, start, end);
            }
            UsageReads::Stored => {}
        }
        let mut statement = self.conn.prepare(
            "SELECT project, SUM(input_tokens), SUM(cached_input_tokens),
                    SUM(output_tokens), SUM(requests), SUM(estimated_cost_microusd),
                    SUM(priced_requests), SUM(cache_savings_microusd)
             FROM usage_project_daily
             WHERE provider = ?1 AND date >= ?2 AND date <= ?3
             GROUP BY project",
        )?;
        let rows = statement.query_map(
            params![provider.id(), start.to_string(), end.to_string()],
            |row| Ok((row.get::<_, String>(0)?, token_usage_from_row(row, 1)?)),
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Imports the previous JSON caches once so upgrading does not force a
    /// multi-gigabyte rescan of local session logs. Malformed caches remain on
    /// disk and the normal scanner can recover without losing their evidence.
    fn migrate_legacy_json_caches(&self) {
        let Ok(config) = crate::platform::paths::config_dir() else {
            return;
        };

        let codex = config.join("usage-cache.json");
        if self
            .provider_has_scan_cache(ProviderId::primary(ProviderKind::Codex))
            .unwrap_or(false)
            || self.import_codex_json(&codex).unwrap_or(false)
        {
            let _ = fs::remove_file(codex);
        }

        let claude = config.join("claude-usage-cache.json");
        if self
            .provider_has_scan_cache(ProviderId::primary(ProviderKind::Claude))
            .unwrap_or(false)
            || self.import_claude_json(&claude).unwrap_or(false)
        {
            let _ = fs::remove_file(claude);
        }

        let cursor = config.join("cursor-usage-cache.json");
        if self
            .provider_has_daily_cache(ProviderId::primary(ProviderKind::Cursor))
            .unwrap_or(false)
            || self.import_cursor_json(&cursor).unwrap_or(false)
        {
            let _ = fs::remove_file(cursor);
        }
    }

    fn provider_has_scan_cache(&self, provider: ProviderId) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM scan_files WHERE provider = ?1)",
            params![provider.id()],
            |row| row.get(0),
        )?)
    }

    fn provider_has_daily_cache(&self, provider: ProviderId) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM usage_daily WHERE provider = ?1)",
            params![provider.id()],
            |row| row.get(0),
        )?)
    }

    fn import_codex_json(&self, path: &Path) -> Result<bool> {
        let Ok(bytes) = fs::read(path) else {
            return Ok(false);
        };
        let Ok(mut cache) = serde_json::from_slice::<UsageCache>(&bytes) else {
            return Ok(false);
        };
        if cache.version > CODEX_CACHE_VERSION {
            return Ok(false);
        }
        if cache.version != CODEX_CACHE_VERSION {
            cache.pricing_rebuild_needed = true;
        }
        self.save_codex_cache(ProviderId::primary(ProviderKind::Codex), &cache, Vec::new())?;
        Ok(true)
    }

    fn import_claude_json(&self, path: &Path) -> Result<bool> {
        let Ok(bytes) = fs::read(path) else {
            return Ok(false);
        };
        let Ok(cache) = serde_json::from_slice::<ClaudeUsageCache>(&bytes) else {
            return Ok(false);
        };
        if cache.version != CLAUDE_CACHE_VERSION {
            return Ok(false);
        }
        let claude = ProviderId::primary(ProviderKind::Claude);
        self.save_claude_cache(claude, &cache)?;
        self.save_rollup(claude, &crate::usage::claude_rollup(&cache), None)?;
        Ok(true)
    }

    fn import_cursor_json(&self, path: &Path) -> Result<bool> {
        let Ok(bytes) = fs::read(path) else {
            return Ok(false);
        };
        let Ok(cache) = serde_json::from_slice::<LegacyCursorUsageCache>(&bytes) else {
            return Ok(false);
        };
        if cache.version != crate::providers::cursor::USAGE_CACHE_VERSION {
            return Ok(false);
        }
        let cursor = ProviderId::primary(ProviderKind::Cursor);
        let rollup = Rollup {
            daily: cache.daily,
            ..Rollup::default()
        };
        self.save_rollup(cursor, &rollup, None)?;
        self.set_usage_fetched_at(cursor, cache.fetched_at, cache.version)?;
        Ok(true)
    }
}

/// See [`ProviderStore::usage_reads`].
enum UsageReads {
    /// Nothing trustworthy is stored yet.
    Nothing,
    /// The primary Codex instance reads the active account's events.
    CodexAccount(String),
    Stored,
}

/// Single-table writers for tests that seed one kind of row at a time.
#[cfg(test)]
impl ProviderStore {
    pub(crate) fn replace_usage_daily(
        &self,
        provider: ProviderId,
        days: &[DailyTokenUsage],
    ) -> Result<()> {
        self.replace_usage_daily_bounded(provider, days, None)
    }

    pub(crate) fn replace_usage_daily_since(
        &self,
        provider: ProviderId,
        days: &[DailyTokenUsage],
        since: NaiveDate,
    ) -> Result<()> {
        self.replace_usage_daily_bounded(provider, days, Some(since))
    }

    pub(crate) fn replace_usage_hourly(
        &self,
        provider: ProviderId,
        hours: &[(DateTime<Local>, TokenUsage)],
    ) -> Result<()> {
        self.write_usage_hourly(provider, hours)
    }

    pub(crate) fn replace_usage_model_daily(
        &self,
        provider: ProviderId,
        rows: &[(String, NaiveDate, TokenUsage)],
    ) -> Result<()> {
        self.replace_keyed_daily_in_transaction("usage_model_daily", "model", provider, rows, None)
    }

    pub(crate) fn replace_usage_project_daily(
        &self,
        provider: ProviderId,
        rows: &[(String, NaiveDate, TokenUsage)],
    ) -> Result<()> {
        self.replace_keyed_daily_in_transaction(
            "usage_project_daily",
            "project",
            provider,
            rows,
            None,
        )
    }
}

#[derive(Deserialize)]
struct LegacyCursorUsageCache {
    version: u8,
    fetched_at: DateTime<Utc>,
    daily: Vec<DailyTokenUsage>,
}

const HOURLY_RETENTION_HOURS: i64 = 4 * HOURLY_WINDOW_HOURS;

/// Canonical UTC key for `usage_hourly.hour`; lexical order equals time order.
fn hour_key<Tz: TimeZone>(at: DateTime<Tz>) -> String {
    at.with_timezone(&Utc)
        .to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn hourly_cutoff() -> String {
    hour_key(Utc::now() - Duration::hours(HOURLY_RETENTION_HOURS))
}

fn openrouter_analytics_key(provider: ProviderId) -> String {
    if provider.is_primary() {
        "openrouter.analytics.v3".into()
    } else {
        format!("openrouter.analytics.v3.{}", provider.id())
    }
}

fn delete_stale_file_rows(
    tx: &rusqlite::Transaction<'_>,
    provider: ProviderId,
    stale: &[String],
) -> Result<()> {
    let provider = provider.id();
    for table in [
        "scan_files",
        "usage_file_daily",
        "usage_file_model_daily",
        "usage_source_cwd",
    ] {
        let mut delete = tx.prepare(&format!(
            "DELETE FROM {table} WHERE provider = ?1 AND path = ?2"
        ))?;
        for path in stale {
            delete.execute(params![provider, path])?;
        }
    }
    Ok(())
}

/// Files that left the cache lose their scan row and all stored events. Events
/// of retained files are handled per file by `save_claude_cache`.
fn delete_stale_event_rows(
    tx: &rusqlite::Transaction<'_>,
    provider: ProviderId,
    stale: &[String],
) -> Result<()> {
    let provider = provider.id();
    for table in ["scan_files", "usage_events", "usage_source_cwd"] {
        let mut delete = tx.prepare(&format!(
            "DELETE FROM {table} WHERE provider = ?1 AND path = ?2"
        ))?;
        for path in stale {
            delete.execute(params![provider, path])?;
        }
    }
    Ok(())
}

type ClaudeScanOffsets = BTreeMap<String, (u64, Option<String>)>;

#[derive(Default, Serialize, Deserialize)]
struct ClaudeFileMeta {
    file_identity: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct CodexFileMeta {
    #[serde(default)]
    filter: crate::usage::RolloutFilter,
    #[serde(default)]
    file_identity: Option<String>,
    current_model: Option<String>,
    #[serde(default)]
    fast_service_tier: bool,
    #[serde(default)]
    last_usage_signature: Option<String>,
    #[serde(default)]
    saw_session_meta: bool,
    #[serde(default)]
    suppressing_fork_copies: bool,
    #[serde(default)]
    fork_copy_anchor_ms: i64,
    #[serde(default)]
    session_id: String,
}

/// Session name a Codex log's account events are stored under: the rollout's
/// session id, or the log path when it never named one.
fn codex_session_key(path: &str, session_id: &str) -> String {
    if session_id.is_empty() {
        path.to_owned()
    } else {
        session_id.to_owned()
    }
}

fn token_usage_from_row(row: &rusqlite::Row<'_>, start: usize) -> rusqlite::Result<TokenUsage> {
    Ok(TokenUsage {
        input_tokens: row.get::<_, i64>(start)? as u64,
        cached_input_tokens: row.get::<_, i64>(start + 1)? as u64,
        output_tokens: row.get::<_, i64>(start + 2)? as u64,
        requests: row.get::<_, i64>(start + 3)? as u64,
        estimated_cost_microusd: row.get::<_, i64>(start + 4)? as u64,
        priced_requests: row.get::<_, i64>(start + 5)? as u64,
        cache_savings_microusd: row.get::<_, i64>(start + 6).unwrap_or(0) as u64,
    })
}

fn parse_date_option(raw: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(raw, "%Y-%m-%d").ok()
}

fn parse_date(raw: &str) -> NaiveDate {
    parse_date_option(raw).unwrap_or_else(|| Local::now().date_naive())
}

fn parse_datetime_option(raw: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw)
        .map(|dt| dt.with_timezone(&Utc))
        .ok()
}

/// Compact per-path timestamp bounds for `usage_events` (one row per distinct
/// `(provider, path)` instead of indexing every event) plus triggers that keep
/// bounds exact on any insert, update, or delete. When a boundary event is
/// removed or moved inward, that side is conservatively cleared to `NULL` in
/// O(1) so queries fall back to the `usage_events` PK for that path only.
const SQL_EVENT_PATH_BOUNDS_SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS usage_event_path_bounds (
        provider TEXT NOT NULL,
        path TEXT NOT NULL,
        min_ts TEXT,
        max_ts TEXT,
        PRIMARY KEY (provider, path)
    ) WITHOUT ROWID;
    CREATE TRIGGER IF NOT EXISTS usage_events_bounds_ai
    AFTER INSERT ON usage_events
    WHEN NOT EXISTS (
        SELECT 1 FROM usage_event_path_bounds b
        WHERE b.provider = NEW.provider AND b.path = NEW.path
          AND (b.min_ts IS NULL OR NEW.ts >= b.min_ts)
          AND (b.max_ts IS NULL OR NEW.ts <= b.max_ts)
    )
    BEGIN
        INSERT INTO usage_event_path_bounds(provider, path, min_ts, max_ts)
        VALUES (NEW.provider, NEW.path, NEW.ts, NEW.ts)
        ON CONFLICT(provider, path) DO UPDATE SET
            min_ts = CASE WHEN excluded.min_ts < min_ts THEN excluded.min_ts ELSE min_ts END,
            max_ts = CASE WHEN excluded.max_ts > max_ts THEN excluded.max_ts ELSE max_ts END
        WHERE excluded.min_ts < min_ts OR excluded.max_ts > max_ts;
    END;
    CREATE TRIGGER IF NOT EXISTS usage_events_bounds_au_ts
    AFTER UPDATE OF ts ON usage_events
    WHEN OLD.provider = NEW.provider AND OLD.path = NEW.path AND OLD.ts != NEW.ts
    BEGIN
        UPDATE usage_event_path_bounds
        SET min_ts = CASE
                WHEN min_ts = OLD.ts THEN NULL
                WHEN NEW.ts < min_ts THEN NEW.ts
                ELSE min_ts
            END,
            max_ts = CASE
                WHEN max_ts = OLD.ts THEN NULL
                WHEN NEW.ts > max_ts THEN NEW.ts
                ELSE max_ts
            END
        WHERE provider = NEW.provider AND path = NEW.path
          AND (min_ts = OLD.ts OR max_ts = OLD.ts OR NEW.ts < min_ts OR NEW.ts > max_ts);
    END;
    CREATE TRIGGER IF NOT EXISTS usage_events_bounds_au_key
    AFTER UPDATE OF provider, path ON usage_events
    WHEN OLD.provider != NEW.provider OR OLD.path != NEW.path
    BEGIN
        UPDATE usage_event_path_bounds
        SET min_ts = CASE WHEN min_ts = OLD.ts THEN NULL ELSE min_ts END,
            max_ts = CASE WHEN max_ts = OLD.ts THEN NULL ELSE max_ts END
        WHERE provider = OLD.provider AND path = OLD.path
          AND (min_ts = OLD.ts OR max_ts = OLD.ts);
        DELETE FROM usage_event_path_bounds
        WHERE provider = OLD.provider AND path = OLD.path
          AND NOT EXISTS (
              SELECT 1 FROM usage_events
              WHERE provider = OLD.provider AND path = OLD.path
          );
        INSERT INTO usage_event_path_bounds(provider, path, min_ts, max_ts)
        VALUES (NEW.provider, NEW.path, NEW.ts, NEW.ts)
        ON CONFLICT(provider, path) DO UPDATE SET
            min_ts = CASE WHEN excluded.min_ts < min_ts THEN excluded.min_ts ELSE min_ts END,
            max_ts = CASE WHEN excluded.max_ts > max_ts THEN excluded.max_ts ELSE max_ts END
        WHERE excluded.min_ts < min_ts OR excluded.max_ts > max_ts;
    END;
    CREATE TRIGGER IF NOT EXISTS usage_events_bounds_ad
    AFTER DELETE ON usage_events
    BEGIN
        UPDATE usage_event_path_bounds
        SET min_ts = CASE WHEN min_ts = OLD.ts THEN NULL ELSE min_ts END,
            max_ts = CASE WHEN max_ts = OLD.ts THEN NULL ELSE max_ts END
        WHERE provider = OLD.provider AND path = OLD.path
          AND (min_ts = OLD.ts OR max_ts = OLD.ts);
        DELETE FROM usage_event_path_bounds
        WHERE provider = OLD.provider AND path = OLD.path
          AND NOT EXISTS (
              SELECT 1 FROM usage_events
              WHERE provider = OLD.provider AND path = OLD.path
          );
    END;
";

/// Exact single-statement `COUNT(DISTINCT path)` over `usage_events` for
/// `[?2, ?3)`:
/// - Disjoint paths (`max_ts < ?2` or `min_ts >= ?3`) are skipped.
/// - Paths whose `min_ts` or `max_ts` lies inside `[?2, ?3)` are proven hits
///   because `min_ts`/`max_ts` are actual stored event timestamps.
/// - Only paths strictly straddling `[?2, ?3)` (or with a cleared `NULL` bound)
///   probe `usage_events` via its `(provider, path, event_ord)` primary key.
const SQL_COUNT_EVENT_PATHS: &str = "
    SELECT COUNT(*)
    FROM usage_event_path_bounds b
    WHERE b.provider = ?1
      AND (b.max_ts IS NULL OR b.max_ts >= ?2)
      AND (b.min_ts IS NULL OR b.min_ts < ?3)
      AND (
          (b.min_ts IS NOT NULL AND b.min_ts >= ?2 AND b.min_ts < ?3)
          OR (b.max_ts IS NOT NULL AND b.max_ts >= ?2 AND b.max_ts < ?3)
          OR EXISTS (
              SELECT 1 FROM usage_events e
              WHERE e.provider = ?1 AND e.path = b.path
                AND e.ts >= ?2 AND e.ts < ?3
          )
      )
";

/// Convenience helper used by workers that only need a short critical section.
pub fn with_store<R>(f: impl FnOnce(&mut ProviderStore) -> Result<R>) -> Result<R> {
    let store = shared()?;
    let mut guard = store
        .lock()
        .map_err(|_| anyhow!("provider store lock poisoned"))?;
    f(&mut guard)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Timelike;
    use tempfile::tempdir;

    fn id(kind: ProviderKind) -> ProviderId {
        ProviderId::primary(kind)
    }

    fn test_store(path: &Path) -> ProviderStore {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch("PRAGMA journal_mode=WAL;").unwrap();
        let store = ProviderStore { conn };
        store.migrate().unwrap();
        store
    }

    fn hour_usage(requests: u64) -> TokenUsage {
        TokenUsage {
            requests,
            ..Default::default()
        }
    }

    fn hourly_rows(store: &ProviderStore) -> Vec<(String, String)> {
        let mut statement = store
            .conn
            .prepare("SELECT provider, hour FROM usage_hourly ORDER BY provider, hour")
            .unwrap();
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    }

    #[test]
    fn unchanged_hourly_rollups_do_not_write_rows() {
        let dir = tempfile::tempdir().unwrap();
        let store = test_store(&dir.path().join("hourly.sqlite"));
        let provider = id(ProviderKind::Codex);
        let at = truncate_hour(Local::now());
        let rows = vec![(at, hour_usage(10))];
        store.replace_usage_hourly(provider, &rows).unwrap();
        let before = store.conn.total_changes();
        store.replace_usage_hourly(provider, &rows).unwrap();
        assert_eq!(store.conn.total_changes(), before);
        store
            .replace_usage_hourly(provider, &[(at, hour_usage(11))])
            .unwrap();
        assert_eq!(store.conn.total_changes(), before + 1);
        let loaded = store.load_usage_hourly(provider, at, at).unwrap();
        assert_eq!(loaded[&at], hour_usage(11));
    }

    #[test]
    fn hourly_retention_skips_old_rows_and_prunes_all_providers() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("hourly.sqlite"));
        let now = Local::now();
        let old = now - Duration::days(20);
        let recent = now - Duration::days(1);
        // Stale row for another provider written directly.
        store
            .conn
            .execute(
                "INSERT INTO usage_hourly(provider, hour, input_tokens, cached_input_tokens,
                    output_tokens, requests, estimated_cost_microusd, priced_requests)
                 VALUES('codex', ?1, 0, 0, 0, 1, 0, 0)",
                params![hour_key(old)],
            )
            .unwrap();
        store
            .replace_usage_hourly(
                id(ProviderKind::Cursor),
                &[(old, hour_usage(1)), (recent, hour_usage(2))],
            )
            .unwrap();
        let rows = hourly_rows(&store);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].0, "cursor");
        assert!(rows[0].1.ends_with('Z'));
    }

    #[test]
    fn hourly_offset_rows_migrate_to_utc_and_range_is_offset_independent() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("migrate.sqlite"));
        let at = Utc::now() - Duration::days(1);
        let at = at
            .with_timezone(&Local)
            .with_minute(0)
            .and_then(|t| t.with_second(0))
            .and_then(|t| t.with_nanosecond(0))
            .unwrap();
        // Legacy format: arbitrary non-UTC offset text.
        let legacy = at
            .with_timezone(&chrono::FixedOffset::east_opt(3 * 3600).unwrap())
            .to_rfc3339();
        assert!(legacy.ends_with("+03:00"));
        store
            .conn
            .execute(
                "INSERT INTO usage_hourly(provider, hour, input_tokens, cached_input_tokens,
                    output_tokens, requests, estimated_cost_microusd, priced_requests)
                 VALUES('codex', ?1, 0, 0, 0, 5, 0, 0)",
                params![legacy],
            )
            .unwrap();
        store
            .conn
            .execute("DELETE FROM meta WHERE key='usage_hourly.utc.v1'", [])
            .unwrap();
        store.migrate_hourly_to_utc().unwrap();
        let rows = hourly_rows(&store);
        assert_eq!(rows, vec![("codex".into(), hour_key(at))]);

        // The query window is expressed in a different offset than the stored
        // text ever was; the instant comparison must still include the row.
        let start = at - Duration::minutes(30);
        let end = at + Duration::minutes(30);
        let loaded = store
            .load_usage_hourly(id(ProviderKind::Codex), start, end)
            .unwrap();
        assert_eq!(loaded.values().map(|u| u.requests).sum::<u64>(), 5);
        let outside = store
            .load_usage_hourly(
                id(ProviderKind::Codex),
                at + Duration::minutes(1),
                at + Duration::hours(2),
            )
            .unwrap();
        assert!(outside.is_empty());
    }

    #[test]
    fn prune_unknown_providers_keeps_known_and_clears_legacy_meta() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("prune.sqlite"));
        let keep = id(ProviderKind::Claude);
        let gone = id(ProviderKind::Cursor);
        let day = NaiveDate::from_ymd_opt(2026, 9, 10).unwrap();
        for provider in [keep, gone] {
            store
                .replace_usage_model_daily(provider, &[("m".into(), day, hour_usage(1))])
                .unwrap();
            store
                .replace_usage_hourly(provider, &[(Local::now(), hour_usage(1))])
                .unwrap();
            store
                .set_meta(&openrouter_analytics_key(provider), "{}")
                .unwrap();
        }
        let router = ProviderId::new(ProviderKind::OpenRouter, "openrouter-2");
        store
            .set_meta(&openrouter_analytics_key(router), "{}")
            .unwrap();
        store.set_meta("openrouter.analytics.v1", "x").unwrap();
        store.set_meta("openrouter.analytics.v2", "x").unwrap();
        store
            .set_meta("openrouter.analytics.v3.stale", "x")
            .unwrap();
        // Legacy keys are removed by migration.
        store.migrate().unwrap();
        let meta_keys = |store: &ProviderStore| -> Vec<String> {
            let mut s = store
                .conn
                .prepare("SELECT key FROM meta WHERE key LIKE 'openrouter.analytics.%'")
                .unwrap();
            s.query_map([], |r| r.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        assert!(
            !meta_keys(&store)
                .iter()
                .any(|k| k.ends_with(".v1") || k.ends_with(".v2"))
        );

        store.prune_unknown_providers(&[]).unwrap();
        assert_eq!(hourly_rows(&store).len(), 2, "empty list must not prune");

        store.prune_unknown_providers(&[keep, router]).unwrap();
        let rows = hourly_rows(&store);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, keep.id());
        let models: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM usage_model_daily", [], |r| r.get(0))
            .unwrap();
        assert_eq!(models, 1);
        let mut keys = meta_keys(&store);
        keys.sort();
        assert_eq!(
            keys,
            vec![
                "openrouter.analytics.v3".to_owned(),
                openrouter_analytics_key(router),
            ]
        );
    }

    #[test]
    fn model_daily_keeps_dates_and_filters_provider_and_period() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("models.sqlite"));
        let day = NaiveDate::from_ymd_opt(2026, 9, 10).unwrap();
        let usage = TokenUsage {
            input_tokens: 10,
            requests: 1,
            ..Default::default()
        };
        store
            .replace_usage_model_daily(
                id(ProviderKind::Codex),
                &[
                    ("a".into(), day, usage.clone()),
                    ("a".into(), day + Duration::days(1), usage.clone()),
                    ("b".into(), day + Duration::days(1), usage.clone()),
                    ("old".into(), day - Duration::days(1), usage.clone()),
                ],
            )
            .unwrap();
        store
            .replace_usage_model_daily(
                id(ProviderKind::Claude),
                &[("other".into(), day, usage.clone())],
            )
            .unwrap();
        let rows = store
            .load_model_daily(
                crate::providers::instances::ProviderId::from(ProviderKind::Codex),
                day,
                day + Duration::days(1),
            )
            .unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], ("a".into(), day, usage.clone()));
        assert_eq!(rows[1], ("a".into(), day + Duration::days(1), usage));
        assert_eq!(rows[2].0, "b");
    }

    fn sample_codex_cache() -> UsageCache {
        UsageCache {
            version: CODEX_CACHE_VERSION,
            pricing_rebuild_needed: false,
            files: BTreeMap::from([(
                "sessions/sample.jsonl".into(),
                CachedSessionFile {
                    offset: 42,
                    daily: vec![DailyTokenUsage {
                        date: Local::now().date_naive(),
                        usage: TokenUsage {
                            input_tokens: 10,
                            output_tokens: 5,
                            requests: 1,
                            priced_requests: 1,
                            estimated_cost_microusd: 100,
                            ..Default::default()
                        },
                    }],
                    current_model: Some("gpt-5".into()),
                    fast_service_tier: false,
                    model_daily: BTreeMap::from([(
                        "gpt-5".into(),
                        vec![DailyTokenUsage {
                            date: Local::now().date_naive(),
                            usage: TokenUsage {
                                input_tokens: 10,
                                output_tokens: 5,
                                requests: 1,
                                priced_requests: 1,
                                estimated_cost_microusd: 100,
                                ..Default::default()
                            },
                        }],
                    )]),
                    ..Default::default()
                },
            )]),
        }
    }

    #[test]
    fn openrouter_analytics_is_atomic_and_cleared() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("test.sqlite"));
        let day = DailyTokenUsage {
            date: Local::now().date_naive(),
            usage: TokenUsage {
                requests: 2,
                ..Default::default()
            },
        };
        store
            .save_openrouter_analytics(
                id(ProviderKind::OpenRouter),
                "first",
                3,
                &Rollup {
                    daily: vec![day.clone()],
                    models: vec![("model".into(), day.date, day.usage.clone())],
                    ..Rollup::default()
                },
                Utc::now(),
            )
            .unwrap();
        store.conn.execute_batch("CREATE TRIGGER reject_analytics BEFORE INSERT ON usage_model_daily BEGIN SELECT RAISE(ABORT, 'test failure'); END;").unwrap();
        let mut changed = day.clone();
        changed.usage.requests = 10;
        assert!(
            store
                .save_openrouter_analytics(
                    id(ProviderKind::OpenRouter),
                    "second",
                    3,
                    &Rollup {
                        daily: vec![changed.clone()],
                        models: vec![("model".into(), changed.date, changed.usage)],
                        ..Rollup::default()
                    },
                    Utc::now()
                )
                .is_err()
        );
        assert_eq!(
            store
                .load_usage_daily(
                    crate::providers::instances::ProviderId::from(ProviderKind::OpenRouter),
                    30
                )
                .unwrap()
                .history
                .requests,
            2
        );
        assert_eq!(
            store
                .load_openrouter_analytics(id(ProviderKind::OpenRouter))
                .unwrap()
                .as_deref(),
            Some("first")
        );
        store.clear_usage_data().unwrap();
        assert!(
            store
                .load_openrouter_analytics(id(ProviderKind::OpenRouter))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn legacy_openrouter_total_usage_cache_is_hidden_until_credit_costs_are_refetched() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("test.sqlite"));
        let day = DailyTokenUsage {
            date: Local::now().date_naive(),
            usage: TokenUsage {
                requests: 1,
                priced_requests: 1,
                estimated_cost_microusd: 26_070_000,
                ..Default::default()
            },
        };
        store
            .save_openrouter_analytics(
                id(ProviderKind::OpenRouter),
                "old",
                3,
                &Rollup {
                    daily: vec![day.clone()],
                    models: vec![("model".into(), day.date, day.usage.clone())],
                    ..Rollup::default()
                },
                Utc::now(),
            )
            .unwrap();
        store
            .conn
            .execute(
                "UPDATE meta SET key='openrouter.analytics.v1' WHERE key='openrouter.analytics.v3'",
                [],
            )
            .unwrap();
        assert!(
            store
                .load_openrouter_analytics(id(ProviderKind::OpenRouter))
                .unwrap()
                .is_none()
        );
        assert_eq!(
            store
                .load_usage_daily(
                    crate::providers::instances::ProviderId::from(ProviderKind::OpenRouter),
                    30
                )
                .unwrap()
                .history
                .estimated_cost_microusd,
            0
        );
        assert!(
            store
                .load_model_breakdown(
                    crate::providers::instances::ProviderId::from(ProviderKind::OpenRouter),
                    day.date,
                    day.date
                )
                .unwrap()
                .is_empty()
        );
        assert!(
            store
                .load_model_daily(
                    crate::providers::instances::ProviderId::from(ProviderKind::OpenRouter),
                    day.date,
                    day.date
                )
                .unwrap()
                .is_empty()
        );
        let fresh = DailyTokenUsage {
            usage: TokenUsage {
                estimated_cost_microusd: 15_440_000,
                ..day.usage.clone()
            },
            ..day.clone()
        };
        store
            .save_openrouter_analytics(
                id(ProviderKind::OpenRouter),
                "fresh",
                3,
                &Rollup {
                    daily: vec![fresh.clone()],
                    models: vec![("model".into(), day.date, fresh.usage.clone())],
                    ..Rollup::default()
                },
                Utc::now(),
            )
            .unwrap();
        assert_eq!(
            store
                .load_usage_daily(
                    crate::providers::instances::ProviderId::from(ProviderKind::OpenRouter),
                    30
                )
                .unwrap()
                .history
                .estimated_cost_microusd,
            15_440_000
        );
    }

    #[test]
    fn clear_usage_data_removes_derived_rows_and_fetch_markers() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("test.sqlite"));
        let today = Local::now().date_naive();
        store
            .replace_usage_daily(
                id(ProviderKind::Cursor),
                &[DailyTokenUsage {
                    date: today,
                    usage: TokenUsage {
                        input_tokens: 10,
                        requests: 1,
                        ..Default::default()
                    },
                }],
            )
            .unwrap();
        store
            .set_usage_fetched_at(
                crate::providers::instances::ProviderId::from(ProviderKind::Cursor),
                Utc::now(),
                crate::providers::cursor::USAGE_CACHE_VERSION,
            )
            .unwrap();

        store.clear_usage_data().unwrap();

        assert!(
            store
                .load_usage_daily(
                    crate::providers::instances::ProviderId::from(ProviderKind::Cursor),
                    30
                )
                .unwrap()
                .daily
                .is_empty()
        );
        assert!(
            store
                .usage_fetched_at(crate::providers::instances::ProviderId::from(
                    ProviderKind::Cursor
                ))
                .unwrap()
                .is_none()
        );
    }

    /// Records which log path each write to a per-file Codex table touched.
    fn track_file_writes(store: &ProviderStore) {
        let mut sql =
            String::from("CREATE TEMP TABLE IF NOT EXISTS file_writes(path TEXT NOT NULL);");
        for table in ["scan_files", "usage_file_daily", "usage_file_model_daily"] {
            for (op, row) in [("INSERT", "NEW"), ("UPDATE", "NEW"), ("DELETE", "OLD")] {
                sql.push_str(&format!(
                    "CREATE TEMP TRIGGER IF NOT EXISTS count_{table}_{op} AFTER {op} ON main.{table}
                     BEGIN INSERT INTO file_writes VALUES({row}.path); END;"
                ));
            }
        }
        store.conn.execute_batch(&sql).unwrap();
    }

    fn written_paths(store: &ProviderStore) -> BTreeSet<String> {
        let mut statement = store
            .conn
            .prepare("SELECT path FROM temp.file_writes")
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn codex_rollout_filter_survives_reopening_the_cache() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("test.sqlite"));
        let codex = id(ProviderKind::Codex);
        let mut cache = sample_codex_cache();
        let filter = crate::usage::RolloutFilter::Only("plus".into());
        cache.files.values_mut().next().unwrap().filter = filter.clone();
        store.save_codex_cache(codex, &cache, Vec::new()).unwrap();
        let loaded = store.load_codex_cache(codex).unwrap();
        assert_eq!(loaded.files["sessions/sample.jsonl"].filter, filter);
    }

    #[test]
    fn unchanged_codex_cache_does_not_rewrite_rows() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("test.sqlite"));
        store
            .save_codex_cache(id(ProviderKind::Codex), &sample_codex_cache(), Vec::new())
            .unwrap();
        let cache = store.load_codex_cache(id(ProviderKind::Codex)).unwrap();
        track_file_writes(&store);
        store
            .save_codex_cache(id(ProviderKind::Codex), &cache, Vec::new())
            .unwrap();

        assert!(written_paths(&store).is_empty());
    }

    #[test]
    fn codex_save_rewrites_only_dirty_and_removes_stale_files() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("test.sqlite"));
        let codex = id(ProviderKind::Codex);
        let mut cache = sample_codex_cache();
        cache
            .files
            .get_mut("sessions/sample.jsonl")
            .unwrap()
            .file_identity = Some("7:42".into());
        let other = cache.files["sessions/sample.jsonl"].clone();
        cache.files.insert("sessions/other.jsonl".into(), other);
        store.save_codex_cache(codex, &cache, Vec::new()).unwrap();

        let mut cache = store.load_codex_cache(codex).unwrap();
        assert_eq!(
            cache.files["sessions/sample.jsonl"]
                .file_identity
                .as_deref(),
            Some("7:42")
        );
        assert_eq!(cache.files.len(), 2);
        track_file_writes(&store);
        {
            let file = cache.files.get_mut("sessions/other.jsonl").unwrap();
            file.offset = 99;
            file.persisted = false;
        }
        store.save_codex_cache(codex, &cache, Vec::new()).unwrap();
        assert_eq!(
            written_paths(&store),
            BTreeSet::from(["sessions/other.jsonl".to_owned()])
        );
        let loaded = store.load_codex_cache(codex).unwrap();
        assert_eq!(loaded.files["sessions/other.jsonl"].offset, 99);
        assert_eq!(loaded.files["sessions/sample.jsonl"].offset, 42);
        assert_eq!(loaded.files["sessions/other.jsonl"].daily.len(), 1);

        let mut cache = loaded;
        cache.files.remove("sessions/other.jsonl");
        store.save_codex_cache(codex, &cache, Vec::new()).unwrap();
        let loaded = store.load_codex_cache(codex).unwrap();
        assert_eq!(loaded.files.len(), 1);
        assert!(loaded.files.contains_key("sessions/sample.jsonl"));
    }

    #[test]
    fn claude_save_writes_only_new_tail_events() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("test.sqlite"));
        let claude = id(ProviderKind::Claude);
        let entry = |id: &str| CachedClaudeUsageEntry {
            timestamp: Utc::now(),
            message_id: Some(id.into()),
            request_id: None,
            is_sidechain: false,
            has_speed: false,
            usage: TokenUsage {
                input_tokens: 1,
                requests: 1,
                ..Default::default()
            },
            model: Some("claude-sonnet-4-20250514".into()),
        };
        let cache = ClaudeUsageCache {
            version: CLAUDE_CACHE_VERSION,
            files: BTreeMap::from([(
                "/p/a.jsonl".into(),
                CachedClaudeSessionFile {
                    offset: 10,
                    file_identity: Some("7:99".into()),
                    entries: vec![entry("m1"), entry("m2")],
                    persisted: None,
                    ..Default::default()
                },
            )]),
        };
        store.save_claude_cache(claude, &cache).unwrap();

        let event_rows = || -> Vec<(i64, String)> {
            let mut statement = store
                .conn
                .prepare("SELECT rowid, message_id FROM usage_events ORDER BY event_ord")
                .unwrap();
            statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        let mut cache = store.load_claude_cache(claude).unwrap();
        assert_eq!(
            cache.files["/p/a.jsonl"].file_identity.as_deref(),
            Some("7:99")
        );
        assert_eq!(
            store.load_claude_scan_offsets(claude).unwrap().unwrap()["/p/a.jsonl"],
            (10, Some("7:99".into()))
        );
        let before = store.conn.total_changes();
        store.save_claude_cache(claude, &cache).unwrap();
        assert_eq!(store.conn.total_changes(), before);

        let stored = event_rows();
        let file = cache.files.get_mut("/p/a.jsonl").unwrap();
        file.entries.push(entry("m3"));
        file.offset = 20;
        store.save_claude_cache(claude, &cache).unwrap();
        // The already stored events keep their rows; only the tail is added.
        let appended = event_rows();
        assert_eq!(appended[..2], stored[..]);
        assert_eq!(appended[2].1, "m3");
        let mut cache = store.load_claude_cache(claude).unwrap();
        assert_eq!(cache.files["/p/a.jsonl"].entries.len(), 3);

        // Rebuild with fewer events truncates the stored tail.
        let file = cache.files.get_mut("/p/a.jsonl").unwrap();
        file.entries.truncate(1);
        file.persisted = None;
        store.save_claude_cache(claude, &cache).unwrap();
        let mut cache = store.load_claude_cache(claude).unwrap();
        assert_eq!(cache.files["/p/a.jsonl"].entries.len(), 1);

        cache.files.clear();
        store.save_claude_cache(claude, &cache).unwrap();
        assert!(store.load_claude_cache(claude).unwrap().files.is_empty());
    }

    #[test]
    fn codex_json_migration_preserves_offsets_and_daily_usage() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("test.sqlite"));
        let legacy_path = dir.path().join("usage-cache.json");
        fs::write(
            &legacy_path,
            serde_json::to_vec_pretty(&sample_codex_cache()).unwrap(),
        )
        .unwrap();

        assert!(store.import_codex_json(&legacy_path).unwrap());
        let migrated = store.load_codex_cache(id(ProviderKind::Codex)).unwrap();
        let file = migrated.files.get("sessions/sample.jsonl").unwrap();
        assert_eq!(file.offset, 42);
        assert_eq!(file.daily[0].usage.total_tokens(), 15);
        assert_eq!(
            file.model_daily
                .get("gpt-5")
                .map(|days| days[0].usage.total_tokens()),
            Some(15)
        );
        assert_eq!(
            store
                .load_usage_daily(
                    crate::providers::instances::ProviderId::from(ProviderKind::Codex),
                    30
                )
                .unwrap()
                .history
                .requests,
            1
        );
    }

    #[test]
    fn claude_hourly_dedupes_copied_messages_and_includes_the_end_hour() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("test.sqlite"));
        let hour = truncate_hour(Local::now());
        let at = hour + Duration::minutes(30);
        let entry = |message: &str| CachedClaudeUsageEntry {
            timestamp: at.with_timezone(&Utc),
            message_id: Some(message.into()),
            request_id: Some("r1".into()),
            is_sidechain: false,
            has_speed: false,
            usage: TokenUsage {
                input_tokens: 10,
                requests: 1,
                ..Default::default()
            },
            model: Some("claude-sonnet-4-20250514".into()),
        };
        let file = |entries| CachedClaudeSessionFile {
            offset: 10,
            entries,
            persisted: None,
            ..Default::default()
        };
        let cache = ClaudeUsageCache {
            version: CLAUDE_CACHE_VERSION,
            files: BTreeMap::from([
                ("/p/a.jsonl".into(), file(vec![entry("m1")])),
                // A resumed session copies the earlier assistant line.
                ("/p/b.jsonl".into(), file(vec![entry("m1"), entry("m2")])),
            ]),
        };
        let claude = id(ProviderKind::Claude);
        store.save_claude_cache(claude, &cache).unwrap();
        store
            .save_rollup(claude, &crate::usage::claude_rollup(&cache), None)
            .unwrap();
        let hourly = store
            .load_usage_hourly(claude, hour - Duration::hours(23), hour)
            .unwrap();
        assert_eq!(hourly[&hour].requests, 2);
        assert_eq!(hourly[&hour].input_tokens, 20);
    }

    #[test]
    fn replacing_usage_rollup_removes_old_hours_and_sessions_for_that_provider() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("test.sqlite"));
        let antigravity = id(ProviderKind::Antigravity);
        let cursor = id(ProviderKind::Cursor);
        let hour = truncate_hour(Local::now());
        let date = hour.date_naive();
        let usage = TokenUsage {
            requests: 3,
            ..Default::default()
        };
        let files = [(
            "conversation.db".into(),
            DailyTokenUsage {
                date,
                usage: usage.clone(),
            },
        )];
        let rollup = Rollup {
            hourly: vec![(hour, usage)],
            ..Default::default()
        };
        store.save_rollup(cursor, &rollup, None).unwrap();
        store
            .replace_usage_rollup(antigravity, &rollup, &files)
            .unwrap();
        assert_eq!(
            store.count_session_paths(antigravity, date, date).unwrap(),
            1
        );
        assert_eq!(
            store.load_usage_hourly(antigravity, hour, hour).unwrap()[&hour].requests,
            3
        );
        store
            .replace_usage_rollup(antigravity, &Rollup::default(), &[])
            .unwrap();
        assert!(
            store
                .load_usage_hourly(antigravity, hour, hour)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            store.count_session_paths(antigravity, date, date).unwrap(),
            0
        );
        assert_eq!(
            store.load_usage_hourly(cursor, hour, hour).unwrap()[&hour].requests,
            3
        );
    }

    #[test]
    fn bounded_rollup_keeps_model_and_project_rows_before_the_cutoff() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("test.sqlite"));
        let cursor = id(ProviderKind::Cursor);
        let usage = |requests| TokenUsage {
            requests,
            ..Default::default()
        };
        let date = |text: &str| text.parse::<NaiveDate>().unwrap();
        let rollup = |rows: Vec<(&str, &str, u64)>| crate::usage::Rollup {
            models: rows
                .iter()
                .map(|(key, day, requests)| (key.to_string(), date(day), usage(*requests)))
                .collect(),
            projects: rows
                .iter()
                .map(|(key, day, requests)| (key.to_string(), date(day), usage(*requests)))
                .collect(),
            ..Default::default()
        };
        store
            .save_rollup(
                cursor,
                &rollup(vec![("a", "2026-01-01", 1), ("a", "2026-03-02", 2)]),
                None,
            )
            .unwrap();
        store
            .save_rollup(
                cursor,
                &rollup(vec![("b", "2026-03-02", 3)]),
                Some(date("2026-03-01")),
            )
            .unwrap();
        let models: Vec<_> = store
            .load_model_daily(cursor, date("2025-01-01"), date("2027-01-01"))
            .unwrap()
            .into_iter()
            .map(|(key, day, usage)| (key, day.to_string(), usage.requests))
            .collect();
        assert_eq!(
            models,
            vec![
                ("a".to_owned(), "2026-01-01".to_owned(), 1),
                ("b".to_owned(), "2026-03-02".to_owned(), 3),
            ]
        );
        let projects: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM usage_project_daily WHERE date < '2026-03-01'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(projects, 1);
    }

    #[test]
    fn daily_replace_since_keeps_older_history() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("test.sqlite"));
        let cursor = id(ProviderKind::Cursor);
        let day = |date: &str, requests| DailyTokenUsage {
            date: date.parse().unwrap(),
            usage: TokenUsage {
                requests,
                ..Default::default()
            },
        };
        store
            .replace_usage_daily(
                cursor,
                &[
                    day("2026-01-01", 1),
                    day("2026-03-01", 2),
                    day("2026-03-02", 3),
                ],
            )
            .unwrap();
        store
            .replace_usage_daily_since(
                cursor,
                &[day("2026-03-02", 4)],
                "2026-03-01".parse().unwrap(),
            )
            .unwrap();
        let dates: Vec<_> = store
            .load_usage_daily(cursor, 20_000)
            .unwrap()
            .daily
            .into_iter()
            .map(|entry| (entry.date.to_string(), entry.usage.requests))
            .collect();
        assert_eq!(
            dates,
            vec![("2026-01-01".to_owned(), 1), ("2026-03-02".to_owned(), 4)]
        );
    }

    #[test]
    fn counts_claude_sessions_from_events_not_file_daily() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("test.sqlite"));
        let cache = ClaudeUsageCache {
            version: CLAUDE_CACHE_VERSION,
            files: BTreeMap::from([(
                "/home/.claude/projects/a/session.jsonl".into(),
                CachedClaudeSessionFile {
                    offset: 10,
                    entries: vec![CachedClaudeUsageEntry {
                        timestamp: Utc::now(),
                        message_id: Some("m1".into()),
                        request_id: Some("r1".into()),
                        is_sidechain: false,
                        has_speed: true,
                        usage: TokenUsage {
                            input_tokens: 10,
                            output_tokens: 2,
                            requests: 1,
                            priced_requests: 1,
                            estimated_cost_microusd: 100,
                            ..Default::default()
                        },
                        model: Some("claude-sonnet-4-20250514".into()),
                    }],
                    persisted: None,
                    ..Default::default()
                },
            )]),
        };
        store
            .save_claude_cache(id(ProviderKind::Claude), &cache)
            .unwrap();
        let today = Local::now().date_naive();
        assert_eq!(
            store
                .count_session_paths(
                    crate::providers::instances::ProviderId::from(ProviderKind::Claude),
                    today,
                    today
                )
                .unwrap(),
            1
        );
    }

    #[test]
    fn claude_count_session_paths_exact_boundaries_and_distinct() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("claude-sessions.sqlite"));
        let claude = id(ProviderKind::Claude);
        let claude_alt = ProviderId::new(ProviderKind::Claude, "claude-2");
        let day = NaiveDate::from_ymd_opt(2026, 6, 15).unwrap();

        // Empty store returns 0 across every range shape.
        assert_eq!(store.count_session_paths(claude, day, day).unwrap(), 0);
        assert_eq!(
            store
                .count_session_paths(claude, day - Duration::days(364), day)
                .unwrap(),
            0
        );

        let insert_event = |provider: ProviderId, path: &str, ord: i64, ts: DateTime<Utc>| {
            store
                .conn
                .execute(
                    "INSERT INTO usage_events(
                        provider, path, event_ord, ts, message_id, request_id,
                        is_sidechain, has_speed, input_tokens, cached_input_tokens,
                        output_tokens, requests, estimated_cost_microusd, priced_requests,
                        cache_savings_microusd, model
                     ) VALUES(?1, ?2, ?3, ?4, NULL, NULL, 0, 0, 1, 0, 1, 1, 1, 1, 0, 'claude-sonnet-4-20250514')",
                    params![provider.id(), path, ord, ts.to_rfc3339()],
                )
                .unwrap();
        };

        let d0_start = start_of_local_day(day).with_timezone(&Utc);
        let d1_start = start_of_local_day(day + Duration::days(1)).with_timezone(&Utc);
        let d2_start = start_of_local_day(day + Duration::days(2)).with_timezone(&Utc);
        let d10_start = start_of_local_day(day + Duration::days(10)).with_timezone(&Utc);

        // Single-event path right before day 0 (must be excluded from [day, day]).
        insert_event(
            claude,
            "/p/before.jsonl",
            0,
            d0_start - Duration::milliseconds(1),
        );
        // Exact lower boundary (inclusive) + duplicate events on same path.
        insert_event(claude, "/p/exact-start.jsonl", 0, d0_start);
        insert_event(
            claude,
            "/p/exact-start.jsonl",
            1,
            d0_start + Duration::milliseconds(1),
        );
        // Fractional-second timestamp inside day 0.
        insert_event(
            claude,
            "/p/frac.jsonl",
            0,
            d0_start + Duration::milliseconds(500),
        );
        // Path spanning day 0 and day 2 with a gap on day 1.
        insert_event(claude, "/p/gap.jsonl", 0, d0_start + Duration::hours(12));
        insert_event(claude, "/p/gap.jsonl", 1, d2_start + Duration::hours(1));
        // Exact upper boundary of day 0 (= start of day 1): excluded from day 0, included in day 1.
        insert_event(claude, "/p/exact-end.jsonl", 0, d1_start);
        // Empty-string path edge case inside day 10 (also widens total span to exercise all 3 SQL branches).
        insert_event(claude, "", 0, d10_start + Duration::minutes(5));
        // Another Claude instance with overlapping paths & timestamps must stay isolated.
        insert_event(claude_alt, "/p/exact-start.jsonl", 0, d0_start);
        insert_event(claude_alt, "/p/other-provider.jsonl", 0, d1_start);

        let reference_count = |provider: ProviderId, start: NaiveDate, end: NaiveDate| -> u64 {
            let start_ts = start_of_local_day(start).with_timezone(&Utc).to_rfc3339();
            let end_ts = start_of_local_day(end + Duration::days(1))
                .with_timezone(&Utc)
                .to_rfc3339();
            store
                .conn
                .query_row(
                    "SELECT COUNT(DISTINCT path) FROM usage_events
                     WHERE provider = ?1 AND +ts >= ?2 AND +ts < ?3",
                    params![provider.id(), start_ts, end_ts],
                    |row| row.get::<_, i64>(0),
                )
                .unwrap() as u64
        };

        let cases = [
            // Disjoint before / after history
            (day - Duration::days(5), day - Duration::days(2), 0),
            (day + Duration::days(11), day + Duration::days(20), 0),
            // Inverted range
            (day + Duration::days(2), day, 0),
            // Narrow single-day windows (exact lower/upper boundaries, DISTINCT, gap)
            (day - Duration::days(1), day - Duration::days(1), 1),
            (day, day, 3),
            (day + Duration::days(1), day + Duration::days(1), 1),
            (day + Duration::days(2), day + Duration::days(2), 1),
            (day + Duration::days(10), day + Duration::days(10), 1),
            // Medium window (< 50% of 11-day span)
            (day, day + Duration::days(2), 4),
            // Wide partial window (>= 50% of 11-day span, excludes before.jsonl or "")
            (day, day + Duration::days(9), 4),
            (day, day + Duration::days(10), 5),
            (day - Duration::days(1), day + Duration::days(9), 5),
            // Full-history covering window (includes every stored event)
            (day - Duration::days(1), day + Duration::days(10), 6),
            (day - Duration::days(30), day + Duration::days(30), 6),
        ];

        for (start, end, expected) in cases {
            let actual = store.count_session_paths(claude, start, end).unwrap();
            let naive = reference_count(claude, start, end);
            assert_eq!(actual, expected, "range {start}..={end}");
            assert_eq!(actual, naive, "mismatch vs naive SQL on {start}..={end}");
        }

        // Provider isolation checks.
        assert_eq!(store.count_session_paths(claude_alt, day, day).unwrap(), 1);
        assert_eq!(
            store
                .count_session_paths(claude_alt, day, day + Duration::days(1))
                .unwrap(),
            2
        );
        assert_eq!(
            store
                .count_session_paths(
                    id(ProviderKind::Cursor),
                    day - Duration::days(10),
                    day + Duration::days(10)
                )
                .unwrap(),
            0
        );
    }

    #[test]
    fn claude_count_session_paths_snapshot_isolation_and_active_tx() {
        use std::sync::Barrier;

        let dir = tempdir().unwrap();
        let db_path = dir.path().join("claude-concurrency.sqlite");
        let store = test_store(&db_path);
        store
            .conn
            .execute_batch("PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000;")
            .unwrap();
        let claude = id(ProviderKind::Claude);
        let day = NaiveDate::from_ymd_opt(2026, 6, 15).unwrap();
        let d0_start = start_of_local_day(day).with_timezone(&Utc);
        let d1_start = start_of_local_day(day + Duration::days(1)).with_timezone(&Utc);
        let d5_start = start_of_local_day(day + Duration::days(5)).with_timezone(&Utc);

        let insert_on = |conn: &Connection,
                         provider: &str,
                         path: &str,
                         ord: i64,
                         ts: DateTime<Utc>| {
            conn.execute(
                "INSERT INTO usage_events(
                    provider, path, event_ord, ts, message_id, request_id,
                    is_sidechain, has_speed, input_tokens, cached_input_tokens,
                    output_tokens, requests, estimated_cost_microusd, priced_requests,
                    cache_savings_microusd, model
                 ) VALUES(?1, ?2, ?3, ?4, NULL, NULL, 0, 0, 1, 0, 1, 1, 1, 1, 0, 'claude-sonnet-4-20250514')",
                params![provider, path, ord, ts.to_rfc3339()],
            )
            .unwrap();
        };

        // 1. Caller already inside an open transaction: must reuse it cleanly
        // without failing on nested BEGIN or closing the caller's transaction.
        insert_on(&store.conn, claude.id(), "/p/committed.jsonl", 0, d0_start);
        {
            let _outer_tx = store.conn.unchecked_transaction().unwrap();
            assert!(!store.conn.is_autocommit());
            insert_on(
                &store.conn,
                claude.id(),
                "/p/uncommitted-in.jsonl",
                0,
                d0_start + Duration::hours(1),
            );
            insert_on(
                &store.conn,
                claude.id(),
                "/p/uncommitted-out.jsonl",
                0,
                d5_start,
            );
            assert_eq!(store.count_session_paths(claude, day, day).unwrap(), 2);
            assert_eq!(
                store
                    .count_session_paths(claude, day, day + Duration::days(10))
                    .unwrap(),
                3
            );
            assert!(
                !store.conn.is_autocommit(),
                "count_session_paths must not commit or roll back caller's active transaction"
            );
        }
        assert!(store.conn.is_autocommit());
        assert_eq!(
            store
                .count_session_paths(claude, day, day + Duration::days(10))
                .unwrap(),
            1
        );

        // 2. Multi-threaded two-connection WAL race across many providers while
        // a concurrent writer commits out-of-range inserts and deletes. Because
        // count_event_session_paths runs as a single SQL statement, SQLite
        // naturally evaluates it against one atomic WAL read snapshot.
        let writer = Connection::open(&db_path).unwrap();
        writer
            .execute_batch(
                "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000;",
            )
            .unwrap();
        let rounds = 25usize;
        let providers: Vec<ProviderId> = (0..rounds)
            .map(|r| {
                let name = format!("claude-race-{r}");
                ProviderId::new(ProviderKind::Claude, &name)
            })
            .collect();
        {
            let tx = store.conn.unchecked_transaction().unwrap();
            for &prov in &providers {
                insert_on(&tx, prov.id(), "/p/in-0.jsonl", 0, d0_start);
                insert_on(
                    &tx,
                    prov.id(),
                    "/p/in-1.jsonl",
                    0,
                    d0_start + Duration::hours(3),
                );
            }
            tx.commit().unwrap();
        }

        let barrier = Barrier::new(2);
        std::thread::scope(|s| {
            let providers_ref = &providers;
            let barrier_ref = &barrier;
            s.spawn(move || {
                barrier_ref.wait();
                for &prov in providers_ref {
                    for k in 0..4i64 {
                        let ts = if k % 2 == 0 {
                            d1_start + Duration::seconds(k)
                        } else {
                            d0_start - Duration::seconds(k + 1)
                        };
                        let path = format!("/p/out-{k}.jsonl");
                        insert_on(&writer, prov.id(), &path, 0, ts);
                    }
                    // Also delete one out-of-range path concurrently to exercise
                    // the DELETE trigger under concurrent readers.
                    writer
                        .execute(
                            "DELETE FROM usage_events WHERE provider = ?1 AND path = '/p/out-0.jsonl'",
                            params![prov.id()],
                        )
                        .unwrap();
                }
            });

            barrier.wait();
            for _ in 0..4 {
                for &prov in &providers {
                    let count = store.count_session_paths(prov, day, day).unwrap();
                    assert_eq!(
                        count,
                        2,
                        "concurrent out-of-range commit leaked into count for {}",
                        prov.id()
                    );
                    assert!(store.conn.is_autocommit());
                }
            }
        });
    }

    #[test]
    fn claude_count_session_paths_triggers_dml_and_migration() {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("claude-triggers.sqlite");
        let store = test_store(&db_path);
        let claude = id(ProviderKind::Claude);
        let claude_alt = ProviderId::new(ProviderKind::Claude, "claude-alt");
        let day = NaiveDate::from_ymd_opt(2026, 6, 15).unwrap();
        let d0 = start_of_local_day(day).with_timezone(&Utc);
        let d1 = start_of_local_day(day + Duration::days(1)).with_timezone(&Utc);
        let d2 = start_of_local_day(day + Duration::days(2)).with_timezone(&Utc);
        let d3 = start_of_local_day(day + Duration::days(3)).with_timezone(&Utc);

        let insert_ev = |provider: ProviderId, path: &str, ord: i64, ts: DateTime<Utc>| {
            store
                .conn
                .execute(
                    "INSERT INTO usage_events(
                        provider, path, event_ord, ts, message_id, request_id,
                        is_sidechain, has_speed, input_tokens, cached_input_tokens,
                        output_tokens, requests, estimated_cost_microusd, priced_requests,
                        cache_savings_microusd, model
                     ) VALUES(?1, ?2, ?3, ?4, NULL, NULL, 0, 0, 1, 0, 1, 1, 1, 1, 0, 'claude-sonnet-4-20250514')",
                    params![provider.id(), path, ord, ts.to_rfc3339()],
                )
                .unwrap();
        };

        let assert_matches_naive = |provider: ProviderId| {
            for offset_s in -1i64..=4 {
                for offset_e in offset_s..=4 {
                    let s = day + Duration::days(offset_s);
                    let e = day + Duration::days(offset_e);
                    let start_ts = start_of_local_day(s).with_timezone(&Utc).to_rfc3339();
                    let end_ts = start_of_local_day(e + Duration::days(1))
                        .with_timezone(&Utc)
                        .to_rfc3339();
                    let naive: i64 = store
                        .conn
                        .query_row(
                            "SELECT COUNT(DISTINCT path) FROM usage_events
                             WHERE provider = ?1 AND ts >= ?2 AND ts < ?3",
                            params![provider.id(), start_ts, end_ts],
                            |r| r.get(0),
                        )
                        .unwrap();
                    let actual = store.count_session_paths(provider, s, e).unwrap();
                    assert_eq!(
                        actual,
                        naive as u64,
                        "mismatch for {} {s}..={e}",
                        provider.id()
                    );
                }
            }
        };

        // 1. Out-of-order inserts + UPDATE OF ts (shrink min/max, widen, non-ts update).
        insert_ev(claude, "/p/mut.jsonl", 0, d2);
        insert_ev(claude, "/p/mut.jsonl", 1, d0);
        insert_ev(claude, "/p/mut.jsonl", 2, d3);
        assert_matches_naive(claude);

        // Non-ts update (like repricing) must preserve exact bounds.
        store
            .conn
            .execute(
                "UPDATE usage_events SET estimated_cost_microusd = 999
                 WHERE provider = ?1 AND path = '/p/mut.jsonl'",
                params![claude.id()],
            )
            .unwrap();
        assert_matches_naive(claude);

        // Move min boundary inward from d0 to d1 (triggers min_ts -> NULL fallback).
        store
            .conn
            .execute(
                "UPDATE usage_events SET ts = ?1
                 WHERE provider = ?2 AND path = '/p/mut.jsonl' AND event_ord = 1",
                params![d1.to_rfc3339(), claude.id()],
            )
            .unwrap();
        assert_matches_naive(claude);

        // Delete max boundary (triggers max_ts -> NULL fallback) while rows remain.
        store
            .conn
            .execute(
                "DELETE FROM usage_events
                 WHERE provider = ?1 AND path = '/p/mut.jsonl' AND event_ord = 2",
                params![claude.id()],
            )
            .unwrap();
        assert_matches_naive(claude);

        // Move remaining row across path & provider (exercises au_key trigger).
        store
            .conn
            .execute(
                "UPDATE usage_events SET provider = ?1, path = '/p/moved.jsonl'
                 WHERE provider = ?2 AND path = '/p/mut.jsonl' AND event_ord = 1",
                params![claude_alt.id(), claude.id()],
            )
            .unwrap();
        assert_matches_naive(claude);
        assert_matches_naive(claude_alt);

        // Delete last remaining row of /p/mut.jsonl -> bounds row must be removed.
        store
            .conn
            .execute(
                "DELETE FROM usage_events WHERE provider = ?1 AND path = '/p/mut.jsonl'",
                params![claude.id()],
            )
            .unwrap();
        let remaining_bounds: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM usage_event_path_bounds
                 WHERE provider = ?1 AND path = '/p/mut.jsonl'",
                params![claude.id()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(remaining_bounds, 0);
        assert_matches_naive(claude);

        // 2. save_claude_cache: initial save, incremental append, rebuild/prune, stale delete.
        let mk_entry = |ts: DateTime<Utc>, id_str: &str| CachedClaudeUsageEntry {
            timestamp: ts,
            message_id: Some(id_str.into()),
            request_id: Some(id_str.into()),
            is_sidechain: false,
            has_speed: false,
            usage: TokenUsage {
                input_tokens: 10,
                output_tokens: 5,
                requests: 1,
                priced_requests: 1,
                estimated_cost_microusd: 100,
                ..Default::default()
            },
            model: Some("claude-sonnet-4-20250514".into()),
        };
        let mut cache = ClaudeUsageCache {
            version: CLAUDE_CACHE_VERSION,
            files: BTreeMap::from([(
                "/p/cache.jsonl".into(),
                CachedClaudeSessionFile {
                    offset: 10,
                    entries: vec![mk_entry(d0, "m0"), mk_entry(d2, "m1")],
                    persisted: None,
                    ..Default::default()
                },
            )]),
        };
        store.save_claude_cache(claude, &cache).unwrap();
        assert_matches_naive(claude);

        // Incremental append (persisted matches stored len=2).
        let mut loaded = store.load_claude_cache(claude).unwrap();
        let entry_file = loaded.files.get_mut("/p/cache.jsonl").unwrap();
        entry_file.offset = 20;
        entry_file.entries.push(mk_entry(d3, "m2"));
        store.save_claude_cache(claude, &loaded).unwrap();
        assert_matches_naive(claude);

        // Full rebuild shrinking the file to only d1 (restores tight non-NULL bounds).
        cache.files.get_mut("/p/cache.jsonl").unwrap().entries = vec![mk_entry(d1, "m_rebuilt")];
        cache.files.get_mut("/p/cache.jsonl").unwrap().offset = 30;
        store.save_claude_cache(claude, &cache).unwrap();
        let (b_min, b_max): (Option<String>, Option<String>) = store
            .conn
            .query_row(
                "SELECT min_ts, max_ts FROM usage_event_path_bounds
                 WHERE provider = ?1 AND path = '/p/cache.jsonl'",
                params![claude.id()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(b_min.as_deref(), Some(d1.to_rfc3339().as_str()));
        assert_eq!(b_max.as_deref(), Some(d1.to_rfc3339().as_str()));
        assert_matches_naive(claude);

        // clear_usage_data must leave usage_event_path_bounds empty.
        store.clear_usage_data().unwrap();
        let total_bounds: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM usage_event_path_bounds", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(total_bounds, 0);

        // 3. Pre-migration upgrade on a populated usage_events DB + idempotent migrate().
        store
            .conn
            .execute_batch(
                "DROP TRIGGER usage_events_bounds_ai;
                 DROP TRIGGER usage_events_bounds_au_ts;
                 DROP TRIGGER usage_events_bounds_au_key;
                 DROP TRIGGER usage_events_bounds_ad;
                 DROP TABLE usage_event_path_bounds;
                 DELETE FROM meta WHERE key = 'usage_event_path_bounds.v1';",
            )
            .unwrap();
        insert_ev(claude, "/p/legacy-a.jsonl", 0, d0);
        insert_ev(claude, "/p/legacy-a.jsonl", 1, d2);
        insert_ev(claude, "/p/legacy-b.jsonl", 0, d1);
        store.migrate().unwrap();
        // Second migrate() must be an idempotent no-op.
        store.migrate().unwrap();
        assert_matches_naive(claude);
        // Triggers are active again after migration.
        insert_ev(claude, "/p/post-mig.jsonl", 0, d3);
        assert_matches_naive(claude);
    }

    #[test]
    fn claude_count_session_paths_query_plans_and_index() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("plans.sqlite"));
        // Migration must be idempotent.
        store.migrate().unwrap();

        // Verify no wide/redundant secondary index was added to usage_events.
        let mut idx_stmt = store
            .conn
            .prepare("PRAGMA index_list('usage_events')")
            .unwrap();
        let secondary_indexes: Vec<String> = idx_stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(1)?, row.get::<_, String>(3)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
            .into_iter()
            .filter(|(_, origin)| origin == "c")
            .map(|(name, _)| name)
            .collect();
        assert!(
            secondary_indexes.is_empty(),
            "expected no secondary index on usage_events, got: {secondary_indexes:?}"
        );

        // Verify usage_event_path_bounds is a compact WITHOUT ROWID table.
        let ddl: String = store
            .conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type='table' AND name='usage_event_path_bounds'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(
            ddl.contains("WITHOUT ROWID"),
            "expected WITHOUT ROWID: {ddl}"
        );

        let mut stmt = store
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN {SQL_COUNT_EVENT_PATHS}"))
            .unwrap();
        let plan: Vec<String> = stmt
            .query_map(
                params![
                    "claude",
                    "2026-12-28T00:00:00+00:00",
                    "2026-12-29T00:00:00+00:00"
                ],
                |row| row.get::<_, String>(3),
            )
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(
            plan.iter()
                .any(|line| line.contains("SEARCH b USING PRIMARY KEY (provider=?)")),
            "expected PK scan over compact usage_event_path_bounds, got: {plan:?}"
        );
        assert!(
            plan.iter().any(
                |line| line.contains("sqlite_autoindex_usage_events_1 (provider=? AND path=?)")
            ),
            "expected per-path PK seek in EXISTS fallback, got: {plan:?}"
        );
    }

    #[test]
    #[ignore = "reproducible on-disk WAL benchmark for count_session_paths (100k/500k events)"]
    fn bench_count_session_paths_claude_500k() {
        use std::time::Instant;

        #[derive(Clone, Copy)]
        enum Dist {
            Clustered,
            Realistic,
            Scattered,
        }

        fn open_existing(path: &Path) -> ProviderStore {
            let conn = Connection::open(path).unwrap();
            conn.execute_batch(
                "PRAGMA journal_mode=WAL;
                 PRAGMA synchronous=NORMAL;
                 PRAGMA foreign_keys=ON;
                 PRAGMA journal_size_limit=8388608;",
            )
            .unwrap();
            ProviderStore { conn }
        }

        fn open_wal(path: &Path, with_bounds: bool) -> ProviderStore {
            let store = open_existing(path);
            store.migrate().unwrap();
            if !with_bounds {
                store
                    .conn
                    .execute_batch(
                        "DROP TRIGGER IF EXISTS usage_events_bounds_ai;
                         DROP TRIGGER IF EXISTS usage_events_bounds_au_ts;
                         DROP TRIGGER IF EXISTS usage_events_bounds_au_key;
                         DROP TRIGGER IF EXISTS usage_events_bounds_ad;
                         DROP TABLE IF EXISTS usage_event_path_bounds;
                         DELETE FROM meta WHERE key = 'usage_event_path_bounds.v1';",
                    )
                    .unwrap();
            }
            store
        }

        fn make_path_90(i: usize) -> String {
            let prefix = format!("/Users/dev/.claude/projects/workspace-alpha/sess-{i:05}-");
            let suffix = ".jsonl";
            let pad = "a".repeat(90 - prefix.len() - suffix.len());
            let path = format!("{prefix}{pad}{suffix}");
            assert_eq!(path.len(), 90);
            path
        }

        fn seed_events(
            store: &ProviderStore,
            provider: ProviderId,
            num_paths: usize,
            events_per_path: usize,
            anchor_day: NaiveDate,
            dist: Dist,
            preseed_bounds: bool,
        ) -> std::time::Duration {
            let t0 = Instant::now();
            let tx = store.conn.unchecked_transaction().unwrap();
            {
                let mut preseed = preseed_bounds.then(|| {
                    tx.prepare(
                        "INSERT INTO usage_event_path_bounds(provider, path, min_ts, max_ts)
                         VALUES(?1, ?2, ?3, ?4)
                         ON CONFLICT(provider, path) DO UPDATE SET
                            min_ts = CASE WHEN excluded.min_ts < min_ts THEN excluded.min_ts ELSE min_ts END,
                            max_ts = CASE WHEN excluded.max_ts > max_ts THEN excluded.max_ts ELSE max_ts END
                         WHERE excluded.min_ts < min_ts OR excluded.max_ts > max_ts",
                    )
                    .unwrap()
                });
                let mut stmt = tx
                    .prepare(
                        "INSERT INTO usage_events(
                            provider, path, event_ord, ts, message_id, request_id,
                            is_sidechain, has_speed, input_tokens, cached_input_tokens,
                            output_tokens, requests, estimated_cost_microusd, priced_requests,
                            cache_savings_microusd, model
                         ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, 0, 0, 100, 20, 50, 1, 500, 1, 10, 'claude-sonnet-4-20250514')",
                    )
                    .unwrap();
                for p in 0..num_paths {
                    let path = make_path_90(p);
                    let base_day_offset = ((p * 131 + 17) % 365) as i64;
                    let mut timestamps = Vec::with_capacity(events_per_path);
                    for ord in 0..events_per_path {
                        let day_offset = match dist {
                            Dist::Clustered => base_day_offset,
                            Dist::Realistic => {
                                let bucket = p % 20;
                                if bucket < 17 {
                                    base_day_offset
                                } else if bucket < 19 {
                                    let span = 2 + (p % 6) as i64;
                                    (base_day_offset
                                        - ((ord as i64 * span) / events_per_path as i64))
                                        .max(0)
                                } else {
                                    let span = 14 + (p % 17) as i64;
                                    let step = if ord < 50 { 0 } else { span };
                                    (base_day_offset - step).max(0)
                                }
                            }
                            Dist::Scattered => ((p * 131 + ord * 37) % 365) as i64,
                        };
                        let day = anchor_day - Duration::days(day_offset);
                        let base = start_of_local_day(day).with_timezone(&Utc);
                        timestamps.push(
                            (base + Duration::seconds((ord as i64) * 60 + (p % 60) as i64))
                                .to_rfc3339(),
                        );
                    }
                    if let Some(ref mut ps) = preseed {
                        let min_ts = timestamps.iter().min().unwrap();
                        let max_ts = timestamps.iter().max().unwrap();
                        ps.execute(params![provider.id(), path, min_ts, max_ts])
                            .unwrap();
                    }
                    for (ord, ts) in timestamps.iter().enumerate() {
                        stmt.execute(params![
                            provider.id(),
                            path,
                            ord as i64,
                            ts,
                            format!("msg_{p}_{ord}"),
                            format!("req_{p}_{ord}"),
                        ])
                        .unwrap();
                    }
                }
            }
            tx.commit().unwrap();
            t0.elapsed()
        }

        fn baseline_count(
            store: &ProviderStore,
            provider: ProviderId,
            start: NaiveDate,
            end: NaiveDate,
        ) -> u64 {
            let start_ts = start_of_local_day(start).with_timezone(&Utc).to_rfc3339();
            let end_ts = start_of_local_day(end + Duration::days(1))
                .with_timezone(&Utc)
                .to_rfc3339();
            store
                .conn
                .query_row(
                    "SELECT COUNT(DISTINCT path) FROM usage_events
                     WHERE provider = ?1 AND ts >= ?2 AND ts < ?3",
                    params![provider.id(), start_ts, end_ts],
                    |row| row.get::<_, i64>(0),
                )
                .unwrap() as u64
        }

        fn median_ms(mut f: impl FnMut() -> u64, iters: usize) -> (u64, f64) {
            let mut times = Vec::with_capacity(iters);
            let mut value = 0;
            for _ in 0..iters {
                let t = Instant::now();
                value = f();
                times.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            times.sort_by(|a, b| a.total_cmp(b));
            (value, times[times.len() / 2])
        }

        let dir = tempdir().unwrap();
        let claude = id(ProviderKind::Claude);
        let anchor = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        let mid = anchor - Duration::days(180);

        let empty_base = open_wal(&dir.path().join("empty_base.sqlite"), false);
        let empty_opt = open_wal(&dir.path().join("empty_opt.sqlite"), true);
        let sqlite_ver: String = empty_opt
            .conn
            .query_row("SELECT sqlite_version()", [], |r| r.get(0))
            .unwrap();
        let (v0, base_empty_ms) =
            median_ms(|| baseline_count(&empty_base, claude, anchor, anchor), 9);
        let (v1, opt_empty_ms) = median_ms(
            || {
                empty_opt
                    .count_session_paths(claude, anchor, anchor)
                    .unwrap()
            },
            9,
        );
        assert_eq!(v0, 0);
        assert_eq!(v1, 0);
        println!(
            "SQLite {sqlite_ver} | empty: baseline={base_empty_ms:.3} ms, optimized={opt_empty_ms:.3} ms"
        );

        for &(label, num_paths, dist) in &[
            ("100k clustered", 1_000usize, Dist::Clustered),
            ("500k clustered", 5_000usize, Dist::Clustered),
            ("500k realistic", 5_000usize, Dist::Realistic),
            ("500k scattered", 5_000usize, Dist::Scattered),
        ] {
            println!("\n=== {label} ({num_paths} paths x 100 events, len=90, 365d) ===");
            let base_path = dir
                .path()
                .join(format!("base_{}.sqlite", label.replace(' ', "_")));
            let opt_path = dir
                .path()
                .join(format!("opt_{}.sqlite", label.replace(' ', "_")));

            let base_store = open_wal(&base_path, false);
            let base_insert = seed_events(&base_store, claude, num_paths, 100, anchor, dist, false);
            base_store.checkpoint_wal().unwrap();
            let base_bytes = fs::metadata(&base_path).unwrap().len();

            let opt_store = open_wal(&opt_path, true);
            let opt_insert = seed_events(&opt_store, claude, num_paths, 100, anchor, dist, true);
            opt_store.checkpoint_wal().unwrap();
            let opt_bytes = fs::metadata(&opt_path).unwrap().len();

            println!(
                "  DB size: {:.2} MB -> {:.2} MB (+{:.2} MB, +{:.2}%) | bulk insert (preseeded): {:.0} ms -> {:.0} ms",
                base_bytes as f64 / (1024.0 * 1024.0),
                opt_bytes as f64 / (1024.0 * 1024.0),
                (opt_bytes.saturating_sub(base_bytes)) as f64 / (1024.0 * 1024.0),
                ((opt_bytes as f64 - base_bytes as f64) / base_bytes as f64) * 100.0,
                base_insert.as_secs_f64() * 1000.0,
                opt_insert.as_secs_f64() * 1000.0,
            );

            for &(wlabel, start, end) in &[
                ("  1d", anchor, anchor),
                ("  7d", anchor - Duration::days(6), anchor),
                (" 30d", anchor - Duration::days(29), anchor),
                (" 90d", anchor - Duration::days(89), anchor),
                ("300d", anchor - Duration::days(299), anchor),
                ("365d", anchor - Duration::days(364), anchor),
                (" m1d", mid, mid),
                (" m7d", mid - Duration::days(6), mid),
                ("m30d", mid - Duration::days(29), mid),
            ] {
                let cold_base = open_existing(&base_path);
                let t = Instant::now();
                let b_cold_val = baseline_count(&cold_base, claude, start, end);
                let b_cold_ms = t.elapsed().as_secs_f64() * 1000.0;
                drop(cold_base);

                let cold_opt = open_existing(&opt_path);
                let t = Instant::now();
                let o_cold_val = cold_opt.count_session_paths(claude, start, end).unwrap();
                let o_cold_ms = t.elapsed().as_secs_f64() * 1000.0;
                drop(cold_opt);

                let (b_val, b_warm_ms) =
                    median_ms(|| baseline_count(&base_store, claude, start, end), 5);
                let (o_val, o_warm_ms) = median_ms(
                    || opt_store.count_session_paths(claude, start, end).unwrap(),
                    5,
                );
                assert_eq!(b_cold_val, b_val);
                assert_eq!(o_cold_val, o_val);
                assert_eq!(b_val, o_val, "exact count mismatch on {label} {wlabel}");
                println!(
                    "  {wlabel} (count={o_val:>4}): baseline cold={b_cold_ms:>6.2} warm={b_warm_ms:>6.2} ms | opt cold={o_cold_ms:>6.2} warm={o_warm_ms:>6.2} ms | speedup={:.1}x (warm)",
                    b_warm_ms / o_warm_ms.max(0.001)
                );
            }

            if label == "500k clustered" {
                let before_bytes = fs::metadata(&base_path).unwrap().len();
                let t_mig = Instant::now();
                base_store.migrate().unwrap();
                let mig_ms = t_mig.elapsed().as_secs_f64() * 1000.0;
                let wal_bytes = fs::metadata(base_path.with_extension("sqlite-wal"))
                    .map(|m| m.len())
                    .unwrap_or(0);
                base_store.checkpoint_wal().unwrap();
                let after_bytes = fs::metadata(&base_path).unwrap().len();
                println!(
                    "  migration on populated 500k DB: {mig_ms:.0} ms | size {:.2} -> {:.2} MB (+{:.2} MB, +{:.2}%) | wal={:.2} MB",
                    before_bytes as f64 / (1024.0 * 1024.0),
                    after_bytes as f64 / (1024.0 * 1024.0),
                    (after_bytes.saturating_sub(before_bytes)) as f64 / (1024.0 * 1024.0),
                    ((after_bytes as f64 - before_bytes as f64) / before_bytes as f64) * 100.0,
                    wal_bytes as f64 / (1024.0 * 1024.0),
                );
            }
        }
    }

    #[test]
    fn round_trips_codex_model_daily_into_breakdown() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("test.sqlite"));
        store
            .save_codex_cache(id(ProviderKind::Codex), &sample_codex_cache(), Vec::new())
            .unwrap();
        let loaded = store.load_codex_cache(id(ProviderKind::Codex)).unwrap();
        let file = loaded.files.get("sessions/sample.jsonl").unwrap();
        assert_eq!(
            file.model_daily
                .get("gpt-5")
                .map(|days| days[0].usage.total_tokens()),
            Some(15)
        );
        let today = Local::now().date_naive();
        let models = store
            .load_model_breakdown(
                crate::providers::instances::ProviderId::from(ProviderKind::Codex),
                today,
                today,
            )
            .unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].0, "gpt-5");
        assert_eq!(models[0].1.total_tokens(), 15);
    }

    #[test]
    fn codex_project_breakdown_joins_stored_log_cwd() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("test.sqlite"));
        let codex = id(ProviderKind::Codex);
        let mut cache = sample_codex_cache();
        let file = cache.files.get_mut("sessions/sample.jsonl").unwrap();
        file.cwd = Some("/work/app".into());
        store.save_codex_cache(codex, &cache, Vec::new()).unwrap();

        let loaded = store.load_codex_cache(codex).unwrap();
        let file = loaded.files.get("sessions/sample.jsonl").unwrap();
        assert_eq!(file.cwd.as_deref(), Some("/work/app"));
        assert!(file.cwd_persisted);

        let today = Local::now().date_naive();
        let projects = store.load_project_breakdown(codex, today, today).unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].0, "/work/app");
        assert_eq!(projects[0].1.total_tokens(), 15);

        // A log that left the cache takes its cwd row with it.
        store
            .save_codex_cache(codex, &UsageCache::default(), Vec::new())
            .unwrap();
        let rows: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM usage_source_cwd", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0);
    }

    #[test]
    fn claude_project_rollup_round_trips_and_clears_missing_flag() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("test.sqlite"));
        let claude = id(ProviderKind::Claude);
        let today = Local::now().date_naive();
        let usage = TokenUsage {
            input_tokens: 7,
            output_tokens: 3,
            requests: 1,
            ..Default::default()
        };
        let cache = ClaudeUsageCache {
            version: CLAUDE_CACHE_VERSION,
            files: BTreeMap::from([(
                "/home/me/.claude/projects/-work-app/s.jsonl".into(),
                CachedClaudeSessionFile {
                    offset: 10,
                    cwd: Some("/work/app".into()),
                    ..Default::default()
                },
            )]),
        };
        store.save_claude_cache(claude, &cache).unwrap();
        assert!(!store.claude_rollup_missing(claude).unwrap());
        store
            .replace_usage_project_daily(claude, &[("/work/app".into(), today, usage.clone())])
            .unwrap();
        let projects = store.load_project_breakdown(claude, today, today).unwrap();
        assert_eq!(projects, vec![("/work/app".to_owned(), usage)]);
        assert!(
            store
                .load_project_breakdown(id(ProviderKind::Cursor), today, today)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn every_provider_reads_back_its_project_rollup() {
        let dir = tempdir().unwrap();
        let store = test_store(&dir.path().join("test.sqlite"));
        let today = Local::now().date_naive();
        let usage = TokenUsage {
            input_tokens: 5,
            requests: 1,
            ..Default::default()
        };
        let rollup = Rollup {
            daily: vec![DailyTokenUsage {
                date: today,
                usage: usage.clone(),
            }],
            projects: vec![("C:\\Dev\\app".into(), today, usage.clone())],
            ..Rollup::default()
        };
        let command_code = id(ProviderKind::CommandCode);
        store.save_rollup(command_code, &rollup, None).unwrap();
        assert_eq!(
            store
                .load_project_breakdown(command_code, today, today)
                .unwrap(),
            vec![("C:\\Dev\\app".to_owned(), usage)]
        );
    }
}
