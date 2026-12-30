//! Account attribution is an observation, not billing evidence: rollouts do
//! not identify the account. Never infer ownership from a plan or display name.
use super::*;
use crate::usage::codex_home;

pub(crate) const UNKNOWN: &str = "unattributed";
const STATE: &str = "codex.accounts.v1";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Identity {
    pub id: String,
    stamp: u128,
    #[serde(default)]
    session: Option<String>,
}

impl PartialEq for Identity {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && match (&self.session, &other.session) {
                (Some(a), Some(b)) => a == b,
                (None, None) => self.stamp == other.stamp,
                _ => false,
            }
    }
}
impl Eq for Identity {}

fn login_session(value: &serde_json::Value) -> Option<String> {
    use base64::Engine;
    let payload = value
        .pointer("/tokens/id_token")?
        .as_str()?
        .split('.')
        .nth(1)?;
    let claims: serde_json::Value = serde_json::from_slice(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(payload)
            .ok()?,
    )
    .ok()?;
    if let Some(id) = claims
        .get("sid")
        .and_then(|v| v.as_str())
        .filter(|v| !v.is_empty())
    {
        return Some(format!("sid:{id}"));
    }
    claims
        .get("auth_time")
        .and_then(|v| v.as_i64())
        .map(|at| format!("auth:{at}"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Observation {
    Account(Identity),
    LoggedOut,
    Uncertain,
}

static LAST_ID: Mutex<Option<String>> = Mutex::new(None);

fn remember(id: Option<String>) {
    if let Ok(mut last) = LAST_ID.lock() {
        *last = id;
    }
}

fn last_id() -> Option<String> {
    LAST_ID.lock().ok().and_then(|last| last.clone())
}

type AuthMemo = Option<(PathBuf, std::time::SystemTime, u64, Observation)>;

/// Last decoded `auth.json`, keyed by path, mtime and length. Usage queries
/// resolve the account several times per overview build; an unchanged file
/// then costs one metadata call instead of a read and a JWT decode.
static AUTH_MEMO: Mutex<AuthMemo> = Mutex::new(None);

fn observe_auth(path: &Path) -> Observation {
    let (before, len) = match fs::metadata(path).and_then(|meta| Ok((meta.modified()?, meta.len())))
    {
        Ok(stamp) => stamp,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Observation::LoggedOut;
        }
        Err(_) => return Observation::Uncertain,
    };
    if let Ok(memo) = AUTH_MEMO.lock()
        && let Some((memo_path, modified, memo_len, observed)) = memo.as_ref()
        && memo_path == path
        && *modified == before
        && *memo_len == len
    {
        return observed.clone();
    }
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Observation::LoggedOut;
        }
        Err(_) => return Observation::Uncertain,
    };
    let after = match fs::metadata(path).and_then(|meta| meta.modified()) {
        Ok(modified) => modified,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Observation::LoggedOut;
        }
        Err(_) => return Observation::Uncertain,
    };
    if before != after {
        return Observation::Uncertain;
    }
    let observed = decode_auth(&bytes, after);
    if !matches!(observed, Observation::Uncertain)
        && let Ok(mut memo) = AUTH_MEMO.lock()
    {
        *memo = Some((path.to_owned(), after, len, observed.clone()));
    }
    observed
}

fn decode_auth(bytes: &[u8], after: std::time::SystemTime) -> Observation {
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return Observation::Uncertain;
    };
    let Some(id) = value
        .pointer("/tokens/account_id")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|id| !id.is_empty())
    else {
        return Observation::LoggedOut;
    };
    let Some(stamp) = after.duration_since(std::time::UNIX_EPOCH).ok() else {
        return Observation::Uncertain;
    };
    Observation::Account(Identity {
        id: id.to_owned(),
        stamp: stamp.as_nanos(),
        session: login_session(&value),
    })
}

/// Raw observation for attribution. `None` is both logged-out and a torn
/// `auth.json` read; callers must not treat that as a new account.
pub(crate) fn identity() -> Option<Identity> {
    match observe_auth(&codex_home().join("auth.json")) {
        Observation::Account(identity) => Some(identity),
        Observation::LoggedOut | Observation::Uncertain => None,
    }
}

pub(crate) fn current_id() -> String {
    id_from_observation(observe_auth(&codex_home().join("auth.json")))
}

/// Last account observed by the usage workers. Render paths must use this
/// instead of reading and decoding auth.json on every animation frame.
pub(crate) fn cached_current_id() -> String {
    last_id().unwrap_or_else(|| UNKNOWN.into())
}

/// Stable identity for the usage worker. `None` means the file was unreadably
/// mid-update; keep the previous account instead of flashing logged-out.
pub(crate) fn poll_identity() -> Option<String> {
    poll_from_observation(observe_auth(&codex_home().join("auth.json")))
}

fn id_from_observation(observed: Observation) -> String {
    poll_from_observation(observed)
        .or_else(last_id)
        .unwrap_or_else(|| UNKNOWN.into())
}

fn poll_from_observation(observed: Observation) -> Option<String> {
    match observed {
        Observation::Account(identity) => {
            remember(Some(identity.id.clone()));
            Some(identity.id)
        }
        Observation::LoggedOut => {
            remember(None);
            Some(UNKNOWN.into())
        }
        Observation::Uncertain => None,
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Attribution {
    pub initialized_at: DateTime<Utc>,
    pub historical_owner: String,
    #[serde(default)]
    history_pending: bool,
    pub observed: Option<Identity>,
    pub observed_at: DateTime<Utc>,
    pub ready: bool,
    #[serde(default)]
    spans: Vec<ObservationSpan>,
}

#[derive(Clone, Serialize, Deserialize)]
struct ObservationSpan {
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    account: String,
}

impl Attribution {
    pub(crate) fn owner(
        &self,
        at: DateTime<Utc>,
        before: &Option<Identity>,
        after: &Option<Identity>,
        end: DateTime<Utc>,
    ) -> &str {
        if at <= self.initialized_at {
            return &self.historical_owner;
        }
        if let Some(span) = self
            .spans
            .iter()
            .find(|span| span.start <= at && at <= span.end)
        {
            return &span.account;
        }
        if let Some(observed) = &self.observed
            && at >= self.observed_at
            && at <= end
            && &self.observed == before
            && before == after
        {
            return &observed.id;
        }
        UNKNOWN
    }

    fn advance(&mut self, before: &Option<Identity>, after: &Option<Identity>, end: DateTime<Utc>) {
        if let Some(observed) = &self.observed
            && &self.observed == before
            && before == after
            && end >= self.observed_at
        {
            let account = observed.id.clone();
            if let Some(last) = self
                .spans
                .last_mut()
                .filter(|last| last.account == account && last.end == self.observed_at)
            {
                last.end = end;
            } else {
                self.spans.push(ObservationSpan {
                    start: self.observed_at,
                    end,
                    account,
                });
            }
        }
        self.observed = after.clone();
        self.observed_at = end;
        self.ready = true;
    }
}

#[derive(Clone)]
pub(crate) struct AccountEvent {
    pub source: String,
    pub offset: u64,
    pub session: String,
    pub timestamp: DateTime<Utc>,
    pub signature: String,
    pub model: String,
    pub usage: TokenUsage,
}

// The collector treats identical relative paths in sessions and archived_sessions
// as the same rollout, preferring the active copy. Keep this identity on moves.
fn archive_alias(source: &str) -> Option<String> {
    source
        .strip_prefix("sessions/")
        .map(|tail| format!("archived_sessions/{tail}"))
        .or_else(|| {
            source
                .strip_prefix("archived_sessions/")
                .map(|tail| format!("sessions/{tail}"))
        })
}

const VALUES: &str = "input_tokens,cached_input_tokens,output_tokens,requests,estimated_cost_microusd,priced_requests,cache_savings_microusd";
const ALIASED_SUMS: &str = "SUM(input_tokens) AS input_tokens, SUM(cached_input_tokens) AS cached_input_tokens, SUM(output_tokens) AS output_tokens, SUM(requests) AS requests, SUM(estimated_cost_microusd) AS estimated_cost_microusd, SUM(priced_requests) AS priced_requests, SUM(cache_savings_microusd) AS cache_savings_microusd";
const SUMS: &str = "SUM(input_tokens), SUM(cached_input_tokens), SUM(output_tokens), SUM(requests), SUM(estimated_cost_microusd), SUM(priced_requests), SUM(cache_savings_microusd)";

/// Deterministic 64-bit FNV-1a of an event key. Stored as the compact event
/// identity; it must never change (persisted), so do not use `DefaultHasher`.
fn sig_hash(key: &str) -> i64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in key.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash as i64
}

const COMPACT_VACUUM_PENDING: &str = "codex.compact_events.vacuum_pending";

const COMPACT_SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS codex_names(
        id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE);
    CREATE TABLE IF NOT EXISTS codex_events(
        session INTEGER NOT NULL, ts INTEGER NOT NULL, sig INTEGER NOT NULL,
        account INTEGER NOT NULL, date TEXT NOT NULL, model INTEGER NOT NULL,
        input_tokens INTEGER NOT NULL, cached_input_tokens INTEGER NOT NULL,
        output_tokens INTEGER NOT NULL, requests INTEGER NOT NULL,
        estimated_cost_microusd INTEGER NOT NULL, priced_requests INTEGER NOT NULL,
        cache_savings_microusd INTEGER NOT NULL, covered INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY(session, ts, sig)) WITHOUT ROWID;
    CREATE INDEX IF NOT EXISTS codex_events_date ON codex_events(account,date);
    CREATE INDEX IF NOT EXISTS codex_events_time ON codex_events(account,ts);
    CREATE TABLE IF NOT EXISTS codex_event_links(
        source INTEGER NOT NULL, session INTEGER NOT NULL, ts INTEGER NOT NULL,
        sig INTEGER NOT NULL, PRIMARY KEY(source, session, ts, sig)) WITHOUT ROWID;
    CREATE INDEX IF NOT EXISTS codex_event_links_event ON codex_event_links(session,ts,sig);";

fn name_id(conn: &Connection, name: &str) -> Result<Option<i64>> {
    Ok(conn
        .prepare_cached("SELECT id FROM codex_names WHERE name=?1")?
        .query_row([name], |r| r.get(0))
        .optional()?)
}

fn intern(conn: &Connection, name: &str) -> Result<i64> {
    if let Some(id) = name_id(conn, name)? {
        return Ok(id);
    }
    conn.prepare_cached("INSERT INTO codex_names(name) VALUES(?1)")?
        .execute([name])?;
    Ok(conn.last_insert_rowid())
}

impl ProviderStore {
    pub(super) fn migrate_codex_accounts(&self) -> Result<()> {
        for (kind, columns) in [
            ("daily", "date"),
            ("model_daily", "date,model"),
            ("hourly", "hour"),
        ] {
            self.conn.execute_batch(&format!("CREATE TABLE IF NOT EXISTS codex_legacy_{kind} AS SELECT CAST('' AS TEXT) AS account,{columns},{VALUES} FROM usage_{kind} WHERE 0;"))?;
        }
        self.conn.execute_batch("CREATE TABLE IF NOT EXISTS codex_legacy_cursors(source TEXT PRIMARY KEY, offset INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS codex_legacy_sessions(account TEXT NOT NULL,session TEXT NOT NULL,date TEXT NOT NULL,PRIMARY KEY(account,session,date));")?;
        self.migrate_compact_events()?;
        self.vacuum_after_compaction();
        Ok(())
    }

    /// Creates the compact event tables and, once, converts the earlier
    /// text-keyed preview/release tables (`codex_account_events`,
    /// `codex_event_sources`) into them inside a single transaction.
    fn migrate_compact_events(&self) -> Result<()> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        tx.execute_batch(COMPACT_SCHEMA)?;
        let has_old: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='codex_account_events')",
            [],
            |r| r.get(0),
        )?;
        if has_old {
            self.recover_preview_sources(&tx)?;
            Self::convert_old_events(&tx)?;
            tx.execute(
                "INSERT OR REPLACE INTO meta(key,value) VALUES(?1,'1')",
                [COMPACT_VACUUM_PENDING],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Existing preview databases did not persist sources. Recover links from
    /// the still-present scanner metadata. Operates on the old text tables.
    fn recover_preview_sources(&self, tx: &rusqlite::Transaction<'_>) -> Result<()> {
        self.ensure_column("codex_account_events", "source", "TEXT NOT NULL DEFAULT ''")?;
        self.ensure_column(
            "codex_account_events",
            "covered",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS codex_event_sources (
            source TEXT NOT NULL, session TEXT NOT NULL, ts INTEGER NOT NULL,
            signature TEXT NOT NULL, PRIMARY KEY(source,session,ts,signature));",
        )?;
        let migrated: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM meta WHERE key='codex.event_sources.v1')",
            [],
            |r| r.get(0),
        )?;
        if migrated {
            return Ok(());
        }
        tx.execute(
            "INSERT OR IGNORE INTO codex_event_sources
             SELECT source,session,ts,signature FROM codex_account_events WHERE source<>''",
            [],
        )?;
        let files = {
            let mut query =
                tx.prepare("SELECT path,meta_json FROM scan_files WHERE provider='codex'")?;
            query
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut basename_counts = BTreeMap::new();
        for (path, _) in &files {
            *basename_counts
                .entry(Path::new(path).file_name().unwrap_or_default().to_owned())
                .or_insert(0) += 1;
        }
        for (path, raw) in files {
            let meta: serde_json::Value = serde_json::from_str(&raw)?;
            let basename = Path::new(&path).file_name().unwrap_or_default();
            let old_name = basename.to_string_lossy();
            let session = meta
                .get("session_id")
                .and_then(|v| v.as_str())
                .filter(|v| !v.is_empty())
                .unwrap_or(&old_name);
            tx.execute(
                "INSERT OR IGNORE INTO codex_event_sources
                SELECT ?1,session,ts,signature FROM codex_account_events WHERE session=?2 AND source=''",
                params![path, session],
            )?;
            // Older preview cursors cannot be split if their basenames
            // collide. Never guess their offsets or change frozen totals.
            if basename_counts.get(basename) == Some(&1) {
                tx.execute("INSERT OR IGNORE INTO codex_legacy_cursors SELECT ?1,offset FROM codex_legacy_cursors WHERE source=?2",params![path,old_name.as_ref()])?;
            }
        }
        tx.execute(
            "INSERT INTO meta(key,value) VALUES('codex.event_sources.v1','1')",
            [],
        )?;
        Ok(())
    }

    fn convert_old_events(tx: &rusqlite::Transaction<'_>) -> Result<()> {
        tx.execute_batch(
            "INSERT OR IGNORE INTO codex_names(name)
                SELECT name FROM (
                    SELECT account AS name FROM codex_account_events
                    UNION SELECT session FROM codex_account_events
                    UNION SELECT model FROM codex_account_events
                    UNION SELECT source FROM codex_event_sources
                    UNION SELECT session FROM codex_event_sources) ORDER BY name;
             CREATE TEMP TABLE IF NOT EXISTS codex_sig_map(old TEXT PRIMARY KEY, new INTEGER NOT NULL) WITHOUT ROWID;
             DELETE FROM codex_sig_map;",
        )?;
        {
            let mut keys = tx.prepare(
                "SELECT signature FROM codex_account_events UNION SELECT signature FROM codex_event_sources",
            )?;
            let mut map = tx.prepare("INSERT OR IGNORE INTO codex_sig_map VALUES(?1,?2)")?;
            for key in keys.query_map([], |r| r.get::<_, String>(0))? {
                let key = key?;
                map.execute(params![key, sig_hash(&key)])?;
            }
        }
        tx.execute_batch(
            "INSERT OR IGNORE INTO codex_events(session,ts,sig,account,date,model,
                    input_tokens,cached_input_tokens,output_tokens,requests,
                    estimated_cost_microusd,priced_requests,cache_savings_microusd,covered)
                SELECT s.id,e.ts,m.new,a.id,e.date,md.id,
                    e.input_tokens,e.cached_input_tokens,e.output_tokens,e.requests,
                    e.estimated_cost_microusd,e.priced_requests,e.cache_savings_microusd,e.covered
                FROM codex_account_events e
                JOIN codex_names s ON s.name=e.session
                JOIN codex_sig_map m ON m.old=e.signature
                JOIN codex_names a ON a.name=e.account
                JOIN codex_names md ON md.name=e.model
                ORDER BY s.id,e.ts,m.new;
             INSERT OR IGNORE INTO codex_event_links(source,session,ts,sig)
                SELECT so.id,se.id,l.ts,m.new
                FROM codex_event_sources l
                JOIN codex_names so ON so.name=l.source
                JOIN codex_names se ON se.name=l.session
                JOIN codex_sig_map m ON m.old=l.signature
                ORDER BY so.id,se.id,l.ts,m.new;
             DROP TABLE codex_sig_map;
             DROP TABLE codex_account_events;
             DROP TABLE codex_event_sources;",
        )?;
        Ok(())
    }

    /// The file only shrinks after a VACUUM. It runs once, outside any
    /// transaction; a failure (e.g. another connection) retries next launch.
    fn vacuum_after_compaction(&self) {
        let pending = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM meta WHERE key=?1)",
                [COMPACT_VACUUM_PENDING],
                |r| r.get::<_, bool>(0),
            )
            .unwrap_or(false);
        if !pending || self.conn.execute_batch("VACUUM").is_err() {
            return;
        }
        let _ = self
            .conn
            .execute("DELETE FROM meta WHERE key=?1", [COMPACT_VACUUM_PENDING]);
        let _ = self
            .conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    }

    pub(crate) fn codex_attribution(&self) -> Result<Option<Attribution>> {
        self.conn
            .query_row("SELECT value FROM meta WHERE key=?1", [STATE], |r| {
                r.get::<_, String>(0)
            })
            .optional()?
            .map(|s| serde_json::from_str(&s).context("read Codex account attribution"))
            .transpose()
    }

    /// The account whose attributed history a read should use, or `None` while
    /// the legacy per-provider tables are still authoritative. Resolve it once
    /// per logical read so one result never mixes two accounts.
    pub(crate) fn codex_account_for_reads(&self) -> Result<Option<String>> {
        let Some(state) = self.codex_attribution()? else {
            return Ok(None);
        };
        let current = current_id();
        Ok((state.ready || state.historical_owner != current).then_some(current))
    }

    pub(crate) fn initialize_codex_attribution(&self) -> Result<Attribution> {
        self.initialize_codex_attribution_at(identity(), Utc::now())
    }

    fn initialize_codex_attribution_at(
        &self,
        observed: Option<Identity>,
        now: DateTime<Utc>,
    ) -> Result<Attribution> {
        // Serialize the first snapshot across connections/processes: checking
        // the marker outside the write transaction could migrate it twice.
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        if let Some(mut state) = self.codex_attribution()? {
            // An upgrade while logged out must not strand a single user's
            // existing history. Bind that snapshot once, at the first login.
            if state.history_pending
                && let Some(identity) = observed.as_ref()
            {
                for table in [
                    "codex_legacy_daily",
                    "codex_legacy_model_daily",
                    "codex_legacy_hourly",
                    "codex_legacy_sessions",
                ] {
                    tx.execute(
                        &format!("UPDATE {table} SET account=?1 WHERE account=?2"),
                        params![identity.id, state.historical_owner],
                    )?;
                }
                if let Some(old) = name_id(&tx, &state.historical_owner)? {
                    let new = intern(&tx, &identity.id)?;
                    tx.execute(
                        "UPDATE codex_events SET account=?1 WHERE account=?2 AND ts<=?3",
                        params![new, old, state.initialized_at.timestamp_millis()],
                    )?;
                }
                state.historical_owner = identity.id.clone();
                state.history_pending = false;
                self.set_meta(STATE, &serde_json::to_string(&state)?)?;
            }
            // Upgrade early account caches without discarding known ownership.
            if state.ready && state.spans.is_empty() {
                let mut query=self.conn.prepare("SELECT e.ts,n.name FROM codex_events e JOIN codex_names n ON n.id=e.account WHERE e.ts>?1 AND n.name<>?2 ORDER BY e.ts")?;
                for row in query.query_map(
                    params![state.initialized_at.timestamp_millis(), UNKNOWN],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
                )? {
                    let (at, account) = row?;
                    let at = Utc
                        .timestamp_millis_opt(at)
                        .single()
                        .context("invalid attribution timestamp")?;
                    state.spans.push(ObservationSpan {
                        start: at,
                        end: at,
                        account,
                    });
                }
                self.set_meta(STATE, &serde_json::to_string(&state)?)?;
            }
            tx.commit()?;
            return Ok(state);
        }
        // Optional one-time migration override. Never shipped with a user's ID.
        let owner: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key='codex.history_owner'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        let state = Attribution {
            initialized_at: now,
            history_pending: owner.is_none() && observed.is_none(),
            historical_owner: owner.unwrap_or_else(|| {
                observed
                    .as_ref()
                    .map(|i| i.id.clone())
                    .unwrap_or_else(|| UNKNOWN.into())
            }),
            observed,
            observed_at: now,
            ready: false,
            spans: Vec::new(),
        };
        // Freeze the existing cache before any rollout is rescanned. It remains
        // available even if old files were deleted, archived or are inaccessible.
        for (kind, columns) in [
            ("daily", "date"),
            ("model_daily", "date,model"),
            ("hourly", "hour"),
        ] {
            tx.execute(&format!("INSERT INTO codex_legacy_{kind} SELECT ?1,{columns},{VALUES} FROM usage_{kind} WHERE provider='codex'"), [&state.historical_owner])?;
        }
        {
            let mut paths = BTreeMap::new();
            let mut query =
                tx.prepare("SELECT path,offset,meta_json FROM scan_files WHERE provider='codex'")?;
            let files = query.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?;
            for file in files {
                let (path, offset, meta) = file?;
                let source = path.clone();
                let meta: serde_json::Value =
                    serde_json::from_str(&meta).context("read legacy Codex file metadata")?;
                let session = meta
                    .get("session_id")
                    .and_then(|id| id.as_str())
                    .filter(|id| !id.is_empty())
                    .unwrap_or(&source)
                    .to_owned();
                tx.execute("INSERT INTO codex_legacy_cursors VALUES(?1,?2) ON CONFLICT(source) DO UPDATE SET offset=MAX(offset,excluded.offset)", params![source,offset])?;
                paths.insert(path, session);
            }
            let mut query =
                tx.prepare("SELECT path,date FROM usage_file_daily WHERE provider='codex'")?;
            for row in query.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })? {
                let (path, date) = row?;
                let session = paths.get(&path).cloned().unwrap_or(path);
                tx.execute(
                    "INSERT OR IGNORE INTO codex_legacy_sessions VALUES(?1,?2,?3)",
                    params![state.historical_owner, session, date],
                )?;
            }
        }
        self.set_meta(STATE, &serde_json::to_string(&state)?)?;
        tx.commit()?;
        Ok(state)
    }

    #[cfg(test)]
    fn save_account_events(
        &self,
        events: &[AccountEvent],
        state: &Attribution,
        before: &Option<Identity>,
        after: &Option<Identity>,
        end: DateTime<Utc>,
    ) -> Result<()> {
        self.save_account_scan(events, &[], state, before, after, end)
    }

    pub(crate) fn save_account_scan(
        &self,
        events: &[AccountEvent],
        rebuilt_sources: &[String],
        state: &Attribution,
        before: &Option<Identity>,
        after: &Option<Identity>,
        end: DateTime<Utc>,
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let mut previous = std::collections::BTreeSet::new();
        if !rebuilt_sources.is_empty() {
            let mut move_alias_links = None;
            let mut source_links =
                tx.prepare("SELECT session,ts,sig FROM codex_event_links WHERE source=?1")?;
            let mut delete_links = tx.prepare("DELETE FROM codex_event_links WHERE source=?1")?;
            for source in rebuilt_sources {
                let source_id = intern(&tx, source)?;
                if let Some(alias) = archive_alias(source)
                    && let Some(alias_id) = name_id(&tx, &alias)?
                {
                    let move_links = match move_alias_links.as_mut() {
                        Some(stmt) => stmt,
                        None => move_alias_links.insert(tx.prepare(
                            "INSERT OR IGNORE INTO codex_event_links SELECT ?1,session,ts,sig FROM codex_event_links WHERE source=?2",
                        )?),
                    };
                    move_links.execute(params![source_id, alias_id])?;
                    delete_links.execute([alias_id])?;
                }
                for row in source_links.query_map([source_id], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                })? {
                    previous.insert(row?);
                }
                delete_links.execute([source_id])?;
            }
        }

        if !events.is_empty() {
            let cursors = if events.iter().any(|e| e.timestamp <= state.initialized_at) {
                let mut query = tx.prepare("SELECT source,offset FROM codex_legacy_cursors")?;
                query
                    .query_map([], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, u64>(1)?))
                    })?
                    .collect::<rusqlite::Result<BTreeMap<_, _>>>()?
            } else {
                BTreeMap::new()
            };
            let mut insert = tx.prepare("INSERT INTO codex_events(
                    account,session,ts,sig,date,model,input_tokens,cached_input_tokens,
                    output_tokens,requests,estimated_cost_microusd,priced_requests,cache_savings_microusd,covered)
                VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)
                ON CONFLICT(session,ts,sig) DO UPDATE SET
                    model=excluded.model,input_tokens=excluded.input_tokens,cached_input_tokens=excluded.cached_input_tokens,
                    output_tokens=excluded.output_tokens,requests=excluded.requests,estimated_cost_microusd=excluded.estimated_cost_microusd,
                    priced_requests=excluded.priced_requests,cache_savings_microusd=excluded.cache_savings_microusd
                WHERE model IS NOT excluded.model OR input_tokens IS NOT excluded.input_tokens OR cached_input_tokens IS NOT excluded.cached_input_tokens
                    OR output_tokens IS NOT excluded.output_tokens OR requests IS NOT excluded.requests OR estimated_cost_microusd IS NOT excluded.estimated_cost_microusd
                    OR priced_requests IS NOT excluded.priced_requests OR cache_savings_microusd IS NOT excluded.cache_savings_microusd")?;
            let mut link =
                tx.prepare("INSERT OR IGNORE INTO codex_event_links VALUES(?1,?2,?3,?4)")?;
            // Older previews keyed only by timestamp + usage. Promote their
            // existing row and every source link before inserting a record key,
            // retaining ownership/coverage instead of counting the old row twice.
            let mut legacy = tx.prepare(
                "SELECT EXISTS(SELECT 1 FROM codex_events WHERE session=?1 AND ts=?2 AND sig=?3)",
            )?;
            let mut promote = tx.prepare(&format!("INSERT OR IGNORE INTO codex_events(account,session,ts,sig,date,model,{VALUES},covered)
                SELECT account,session,ts,?4,date,model,{VALUES},covered FROM codex_events
                WHERE session=?1 AND ts=?2 AND sig=?3"))?;
            let mut promote_links = tx.prepare("INSERT OR IGNORE INTO codex_event_links
                SELECT source,session,ts,?4 FROM codex_event_links WHERE session=?1 AND ts=?2 AND sig=?3")?;
            let mut remove_legacy_links =
                tx.prepare("DELETE FROM codex_event_links WHERE session=?1 AND ts=?2 AND sig=?3")?;
            let mut remove_legacy =
                tx.prepare("DELETE FROM codex_events WHERE session=?1 AND ts=?2 AND sig=?3")?;
            let mut ids = std::collections::HashMap::<String, i64>::new();
            let mut id_of = |name: &str| -> Result<i64> {
                if let Some(id) = ids.get(name) {
                    return Ok(*id);
                }
                let id = intern(&tx, name)?;
                ids.insert(name.to_owned(), id);
                Ok(id)
            };
            for e in events {
                // Byte offsets distinguish repeated A/B/A records even when
                // timestamps collide. Moving a rollout to the archive preserves
                // its record offsets and therefore its persisted event identity.
                let record = sig_hash(&format!("record:{}:{}", e.offset, e.signature));
                let session = id_of(&e.session)?;
                let at = e.timestamp.timestamp_millis();
                let old_sig = sig_hash(&e.signature);
                let old_key = params![session, at, old_sig];
                if legacy.query_row(old_key, |r| r.get::<_, bool>(0))? {
                    let keys = params![session, at, old_sig, record];
                    promote.execute(keys)?;
                    promote_links.execute(keys)?;
                    remove_legacy_links.execute(old_key)?;
                    remove_legacy.execute(old_key)?;
                }
                link.execute(params![id_of(&e.source)?, session, at, record])?;
                let u = &e.usage;
                insert.execute(params![
                    id_of(state.owner(e.timestamp, before, after, end))?,
                    session,
                    at,
                    record,
                    e.timestamp.with_timezone(&Local).date_naive().to_string(),
                    id_of(&e.model)?,
                    u.input_tokens as i64,
                    u.cached_input_tokens as i64,
                    u.output_tokens as i64,
                    u.requests as i64,
                    u.estimated_cost_microusd as i64,
                    u.priced_requests as i64,
                    u.cache_savings_microusd as i64,
                    e.timestamp <= state.initialized_at
                        && cursors
                            .get(&e.source)
                            .or_else(
                                || archive_alias(&e.source).and_then(|alias| cursors.get(&alias))
                            )
                            .is_some_and(|offset| e.offset <= *offset)
                ])?;
            }
        }
        // Delete only obsolete events after replay, preserving both ownership
        // of surviving events and copies still present in another rollout.
        if !previous.is_empty() {
            let mut delete_obsolete = tx.prepare(
                "DELETE FROM codex_events WHERE session=?1 AND ts=?2 AND sig=?3
                AND NOT EXISTS(SELECT 1 FROM codex_event_links WHERE session=?1 AND ts=?2 AND sig=?3)",
            )?;
            for (session, at, sig) in previous {
                delete_obsolete.execute(params![session, at, sig])?;
            }
        }
        let mut updated = state.clone();
        updated.advance(before, after, end);
        tx.execute("INSERT INTO meta(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![STATE,serde_json::to_string(&updated)?])?;
        tx.commit()?;
        Ok(())
    }

    fn account_statistics_sql() -> String {
        // Pre-aggregate codex_events by date along codex_events_date(account, date)
        // so SQLite streams the index without an inner temp B-tree and the outer
        // UNION ALL + GROUP BY only merges per-day rows with codex_legacy_daily.

        format!(
            "SELECT date,{SUMS} FROM (
            SELECT date,{ALIASED_SUMS} FROM codex_events WHERE account=(SELECT id FROM codex_names WHERE name=?1) AND date>=?2 AND date<=?3 AND covered=0 GROUP BY date
            UNION ALL SELECT date,{VALUES} FROM codex_legacy_daily WHERE account=?1 AND date>=?2 AND date<=?3
            ) GROUP BY date ORDER BY date"
        )
    }

    pub(crate) fn account_statistics_for(
        &self,
        account: &str,
        days: u16,
    ) -> Result<UsageStatistics> {
        let today = Local::now().date_naive();
        let start = today - Duration::days(i64::from(days.clamp(1, RETENTION_DAYS) - 1));
        let mut query = self.conn.prepare(&Self::account_statistics_sql())?;
        let rows = query
            .query_map(
                params![account, start.to_string(), today.to_string()],
                |row| {
                    Ok(DailyTokenUsage {
                        date: parse_date(&row.get::<_, String>(0)?),
                        usage: token_usage_from_row(row, 1)?,
                    })
                },
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut stats = statistics_from_daily(&rows, days);
        stats.account_id = Some(account.into());
        Ok(stats)
    }

    pub(crate) fn account_daily_for(
        &self,
        account: &str,
        start: NaiveDate,
        end: NaiveDate,
    ) -> Result<Vec<(String, NaiveDate, TokenUsage)>> {
        let mut stmt = self.conn.prepare(&format!("SELECT model,date,{SUMS} FROM (
            SELECT n.name AS model,e.date AS date,{VALUES} FROM codex_events e JOIN codex_names n ON n.id=e.model WHERE e.account=(SELECT id FROM codex_names WHERE name=?1) AND e.date>=?2 AND e.date<=?3 AND e.covered=0
            UNION ALL SELECT model,date,{VALUES} FROM codex_legacy_model_daily WHERE account=?1 AND date>=?2 AND date<=?3
            ) GROUP BY date,model ORDER BY date,model"))?;
        let rows = stmt.query_map(params![account, start.to_string(), end.to_string()], |r| {
            Ok((
                r.get(0)?,
                r.get::<_, String>(1)?,
                token_usage_from_row(r, 2)?,
            ))
        })?;
        rows.map(|r| {
            let (model, date, usage) = r?;
            Ok((model, NaiveDate::parse_from_str(&date, "%Y-%m-%d")?, usage))
        })
        .collect()
    }

    /// Per-project usage of `account`, keyed by the session's stored `cwd`.
    /// Legacy snapshot rows predate session tracking and count as unknown.
    pub(crate) fn account_projects_for(
        &self,
        account: &str,
        start: NaiveDate,
        end: NaiveDate,
    ) -> Result<Vec<(String, TokenUsage)>> {
        let codex = ProviderId::primary(ProviderKind::Codex);
        // Sum per session first so the cwd lookup runs once per session.
        let mut stmt = self.conn.prepare(&format!("SELECT project,{SUMS} FROM (
            SELECT COALESCE((SELECT c.cwd FROM usage_source_cwd c WHERE c.provider=?4 AND c.session=n.name ORDER BY c.cwd='' LIMIT 1),'') AS project,{VALUES} FROM (
                SELECT session,{ALIASED_SUMS} FROM codex_events WHERE account=(SELECT id FROM codex_names WHERE name=?1) AND date>=?2 AND date<=?3 AND covered=0 GROUP BY session
            ) s JOIN codex_names n ON n.id=s.session
            UNION ALL SELECT '' AS project,{VALUES} FROM codex_legacy_daily WHERE account=?1 AND date>=?2 AND date<=?3
            ) GROUP BY project"))?;
        let rows = stmt.query_map(
            params![account, start.to_string(), end.to_string(), codex.id()],
            |r| Ok((r.get::<_, String>(0)?, token_usage_from_row(r, 1)?)),
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub(super) fn account_hourly_breakdown(
        &self,
        account: &str,
        start: DateTime<Local>,
        end: DateTime<Local>,
    ) -> Result<(u64, Rollup)> {
        // Aggregate before resolving model and project names, once per pair.
        let mut stmt = self.conn.prepare(&format!(
            "SELECT s.session, m.name, COALESCE((SELECT cwd FROM usage_source_cwd
                WHERE provider='codex' AND session=n.name ORDER BY cwd='' LIMIT 1),''), s.date, {VALUES}
             FROM (SELECT session, model, date, {ALIASED_SUMS} FROM codex_events
                WHERE account=(SELECT id FROM codex_names WHERE name=?1)
                AND ts>=?2 AND ts<?3 GROUP BY session, model, date) s
             JOIN codex_names n ON n.id=s.session JOIN codex_names m ON m.id=s.model"
        ))?;
        let mut rows = stmt.query(params![
            account,
            start.timestamp_millis(),
            (end + Duration::hours(1)).timestamp_millis()
        ])?;
        let mut sessions = BTreeSet::new();
        let mut detail = crate::usage::RollupBuilder::new(end);
        while let Some(row) = rows.next()? {
            sessions.insert(row.get::<_, i64>(0)?);
            detail.add_on(
                parse_date(row.get_ref(3)?.as_str()?),
                &token_usage_from_row(row, 4)?,
                Some(row.get_ref(1)?.as_str()?),
                Some(row.get_ref(2)?.as_str()?),
            );
        }
        Ok((sessions.len() as u64, detail.finish()))
    }

    pub(crate) fn account_hourly_for(
        &self,
        account: &str,
        start: DateTime<Local>,
        end: DateTime<Local>,
    ) -> Result<BTreeMap<DateTime<Local>, TokenUsage>> {
        let mut stmt = self.conn.prepare("SELECT ts,input_tokens,cached_input_tokens,output_tokens,requests,estimated_cost_microusd,priced_requests,cache_savings_microusd,covered FROM codex_events WHERE account=(SELECT id FROM codex_names WHERE name=?1) AND ts>=?2 AND ts<?3")?;
        let rows = stmt.query_map(
            params![
                account,
                start.timestamp_millis(),
                (end + Duration::hours(1)).timestamp_millis()
            ],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    token_usage_from_row(r, 1)?,
                    r.get::<_, bool>(8)?,
                ))
            },
        )?;
        let mut covered_hours = BTreeMap::<DateTime<Local>, TokenUsage>::new();
        let mut result = BTreeMap::<DateTime<Local>, TokenUsage>::new();
        for row in rows {
            let (at, usage, covered) = row?;
            let at = Utc
                .timestamp_millis_opt(at)
                .single()
                .context("invalid usage timestamp")?;
            let hours = if covered {
                &mut covered_hours
            } else {
                &mut result
            };
            hours
                .entry(truncate_hour(at.with_timezone(&Local)))
                .or_default()
                .add(&usage);
        }
        let mut query = self.conn.prepare(&format!(
            "SELECT hour,{VALUES} FROM codex_legacy_hourly WHERE account=?1"
        ))?;
        for row in query.query_map([account], |r| {
            Ok((r.get::<_, String>(0)?, token_usage_from_row(r, 1)?))
        })? {
            let (hour, usage) = row?;
            let hour = DateTime::parse_from_rfc3339(&hour)?.with_timezone(&Local);
            if hour >= start && hour <= end {
                // Prefer the saved snapshot for the covered portion, including
                // sessions whose files are no longer available. New tail events
                // are kept separately and added exactly once.
                covered_hours.insert(hour, usage);
            }
        }
        for (hour, usage) in covered_hours {
            result.entry(hour).or_default().add(&usage);
        }
        Ok(result)
    }

    pub(crate) fn account_sessions_for(
        &self,
        account: &str,
        start: NaiveDate,
        end: NaiveDate,
    ) -> Result<u64> {
        // Group in covering index order, then visit sessions in primary key order.
        // Unary + keeps the newest-first probe on the primary key. If one stored
        // date spans more than 24h, use the date index to avoid scanning other days.
        Ok(self.conn.query_row(
            "WITH sessions AS (
                SELECT account, date, session, MIN(ts) AS first_ts, MAX(ts) AS last_ts
                FROM codex_events
                WHERE account=(SELECT id FROM codex_names WHERE name=?1) AND date BETWEEN ?2 AND ?3
                GROUP BY account, date, session
                ORDER BY session
            )
            SELECT COUNT(*) FROM (
                SELECT n.name FROM sessions s JOIN codex_names n ON n.id=s.session
                WHERE CASE WHEN s.last_ts-s.first_ts > 24*60*60*1000 THEN EXISTS (
                    SELECT 1 FROM codex_events e INDEXED BY codex_events_date
                    WHERE e.account=s.account AND e.date=s.date AND e.session=s.session AND e.covered=0
                ) ELSE (
                    SELECT 1 FROM codex_events e
                    WHERE e.session=s.session AND e.ts BETWEEN s.first_ts AND s.last_ts
                      AND +e.account=s.account AND e.date=s.date AND e.covered=0
                    ORDER BY e.ts DESC LIMIT 1
                ) IS NOT NULL END
                UNION SELECT session FROM codex_legacy_sessions WHERE account=?1 AND date BETWEEN ?2 AND ?3
            )",
            params![account, start.to_string(), end.to_string()],
            |r| r.get::<_, i64>(0),
        )? as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> DateTime<Utc> {
        Utc.timestamp_opt(seconds, 0).unwrap()
    }
    fn identity_for(id: &str, stamp: u128) -> Option<Identity> {
        Some(Identity {
            id: id.into(),
            stamp,
            session: None,
        })
    }
    fn state() -> Attribution {
        Attribution {
            initialized_at: at(100),
            historical_owner: "old".into(),
            history_pending: false,
            observed: identity_for("new", 1),
            observed_at: at(110),
            ready: true,
            spans: Vec::new(),
        }
    }
    fn event(seconds: i64, tokens: u64) -> AccountEvent {
        AccountEvent {
            source: "same-conversation.jsonl".into(),
            offset: 200,
            session: "same-conversation".into(),
            timestamp: at(seconds),
            signature: format!("usage-{tokens}"),
            model: "model-a".into(),
            usage: TokenUsage {
                input_tokens: tokens,
                cached_input_tokens: tokens / 2,
                requests: 1,
                estimated_cost_microusd: tokens * 3,
                priced_requests: 1,
                ..Default::default()
            },
        }
    }
    /// Replaces the compact tables with the previous text-keyed layout.
    fn old_schema(db: &ProviderStore, with_sources: bool) {
        db.conn
            .execute_batch(
                "DROP TABLE codex_events; DROP TABLE codex_event_links; DROP TABLE codex_names;
                DELETE FROM meta WHERE key IN ('codex.event_sources.v1','codex.compact_events.vacuum_pending');
                CREATE TABLE codex_account_events (
                    account TEXT NOT NULL, source TEXT NOT NULL DEFAULT '',
                    session TEXT NOT NULL, ts INTEGER NOT NULL,
                    signature TEXT NOT NULL, date TEXT NOT NULL, model TEXT NOT NULL,
                    input_tokens INTEGER NOT NULL, cached_input_tokens INTEGER NOT NULL,
                    output_tokens INTEGER NOT NULL, requests INTEGER NOT NULL,
                    estimated_cost_microusd INTEGER NOT NULL, priced_requests INTEGER NOT NULL,
                    cache_savings_microusd INTEGER NOT NULL, covered INTEGER NOT NULL DEFAULT 0,
                    PRIMARY KEY(session, ts, signature));
                CREATE INDEX codex_account_date ON codex_account_events(account,date);
                CREATE INDEX codex_account_time ON codex_account_events(account,ts);
                CREATE INDEX codex_account_source ON codex_account_events(source);",
            )
            .unwrap();
        if with_sources {
            db.conn
                .execute_batch(
                    "CREATE TABLE codex_event_sources (
                    source TEXT NOT NULL, session TEXT NOT NULL, ts INTEGER NOT NULL,
                    signature TEXT NOT NULL, PRIMARY KEY(source,session,ts,signature));
                CREATE INDEX codex_event_sources_event ON codex_event_sources(session,ts,signature);",
                )
                .unwrap();
        }
    }
    fn old_event(
        db: &ProviderStore,
        e: &AccountEvent,
        account: &str,
        source_column: &str,
        record: bool,
        link: bool,
        covered: bool,
    ) {
        let signature = if record {
            format!("record:{}:{}", e.offset, e.signature)
        } else {
            e.signature.clone()
        };
        let u = &e.usage;
        db.conn
            .execute(
                "INSERT INTO codex_account_events(account,source,session,ts,signature,date,model,
                    input_tokens,cached_input_tokens,output_tokens,requests,estimated_cost_microusd,
                    priced_requests,cache_savings_microusd,covered)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
                params![
                    account,
                    source_column,
                    e.session,
                    e.timestamp.timestamp_millis(),
                    signature,
                    e.timestamp.with_timezone(&Local).date_naive().to_string(),
                    e.model,
                    u.input_tokens as i64,
                    u.cached_input_tokens as i64,
                    u.output_tokens as i64,
                    u.requests as i64,
                    u.estimated_cost_microusd as i64,
                    u.priced_requests as i64,
                    u.cache_savings_microusd as i64,
                    covered
                ],
            )
            .unwrap();
        if link {
            db.conn
                .execute(
                    "INSERT OR IGNORE INTO codex_event_sources VALUES(?1,?2,?3,?4)",
                    params![
                        e.source,
                        e.session,
                        e.timestamp.timestamp_millis(),
                        signature
                    ],
                )
                .unwrap();
        }
    }
    #[test]
    fn sig_hash_is_stable() {
        assert_eq!(sig_hash(""), 0xcbf2_9ce4_8422_2325_u64 as i64);
        assert_eq!(sig_hash("a"), 0xaf63_dc4c_8601_ec8c_u64 as i64);
    }
    #[test]
    fn migration_from_text_keyed_schema_preserves_every_semantic() {
        let db = store();
        let s = state();
        db.set_meta(STATE, &serde_json::to_string(&s).unwrap())
            .unwrap();
        old_schema(&db, true);
        let mut covered = event(90, 100);
        covered.source = "sessions/day/a.jsonl".into();
        covered.offset = 100;
        let mut owned = event(115, 10);
        owned.source = "sessions/day/a.jsonl".into();
        let mut shared = event(116, 20);
        shared.source = "sessions/day/a.jsonl".into();
        let mut copy = shared.clone();
        copy.source = "sessions/day/b.jsonl".into();
        let mut third = event(128, 7);
        third.source = "archived_sessions/day/c.jsonl".into();
        third.session = "other".into();
        old_event(&db, &covered, "old", "", true, true, true);
        old_event(&db, &owned, "new", "", true, true, false);
        old_event(&db, &shared, "new", "", true, true, false);
        db.conn
            .execute(
                "INSERT INTO codex_event_sources VALUES(?1,?2,?3,?4)",
                params![
                    copy.source,
                    copy.session,
                    copy.timestamp.timestamp_millis(),
                    format!("record:{}:{}", copy.offset, copy.signature)
                ],
            )
            .unwrap();
        old_event(&db, &third, "third", "", true, true, false);
        let count = |db: &ProviderStore, table: &str| -> i64 {
            db.conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
                .unwrap()
        };
        db.migrate_codex_accounts().unwrap();
        db.migrate_codex_accounts().unwrap();
        for gone in [
            "codex_account_events",
            "codex_event_sources",
            "codex_account_source",
        ] {
            assert_eq!(
                db.conn
                    .query_row(
                        "SELECT COUNT(*) FROM sqlite_master WHERE name=?1",
                        [gone],
                        |r| r.get::<_, i64>(0)
                    )
                    .unwrap(),
                0
            );
        }
        // The one-time VACUUM ran and cleared its marker.
        assert_eq!(
            db.conn
                .query_row(
                    "SELECT COUNT(*) FROM meta WHERE key='codex.compact_events.vacuum_pending'",
                    [],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
            0
        );
        assert_eq!(count(&db, "codex_events"), 4);
        assert_eq!(count(&db, "codex_event_links"), 5);
        let day = |db: &ProviderStore, who: &str| {
            db.account_daily_for(
                who,
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive(),
            )
            .unwrap()
            .iter()
            .map(|r| r.2.input_tokens)
            .sum::<u64>()
        };
        // The covered row stays out of live sums.
        assert_eq!(day(&db, "old"), 0);
        assert_eq!(day(&db, "new"), 30);
        assert_eq!(day(&db, "third"), 7);
        assert_eq!(
            db.conn
                .query_row("SELECT SUM(covered) FROM codex_events", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
        // Replay of the same records is idempotent and keeps ownership.
        db.save_account_scan(
            &[covered.clone(), owned.clone(), shared.clone()],
            &["sessions/day/a.jsonl".into()],
            &s,
            &None,
            &None,
            at(130),
        )
        .unwrap();
        assert_eq!(count(&db, "codex_events"), 4);
        assert_eq!(day(&db, "new"), 30);
        assert_eq!(day(&db, "old"), 0);
        // Links survived: dropping a.jsonl keeps the copy in b.jsonl.
        db.save_account_scan(
            &[],
            &["sessions/day/a.jsonl".into()],
            &s,
            &None,
            &None,
            at(140),
        )
        .unwrap();
        assert_eq!(day(&db, "new"), 20);
        db.save_account_scan(
            &[],
            &["sessions/day/b.jsonl".into()],
            &s,
            &None,
            &None,
            at(150),
        )
        .unwrap();
        assert_eq!(day(&db, "new"), 0);
        // Archive-alias handling: the migrated archived link is moved, then removed.
        db.save_account_scan(
            &[],
            &["sessions/day/c.jsonl".into()],
            &s,
            &None,
            &None,
            at(160),
        )
        .unwrap();
        assert_eq!(day(&db, "third"), 0);
    }
    use crate::store::memory_store as store;
    #[test]
    fn token_refresh_keeps_identity_but_a_new_login_does_not() {
        let a = Identity {
            id: "a".into(),
            stamp: 1,
            session: Some("login-a".into()),
        };
        let mut refreshed = a.clone();
        refreshed.stamp = 2;
        assert_eq!(a, refreshed);
        refreshed.session = Some("login-b".into());
        assert_ne!(a, refreshed);
        refreshed.session = None;
        refreshed.stamp = 1;
        assert_ne!(a, refreshed);
        assert_eq!(
            login_session(&json!({"tokens":{"id_token":"malformed"}})),
            None
        );
    }

    #[test]
    fn missing_or_empty_auth_is_logout_but_invalid_json_is_uncertain() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("auth.json");
        assert_eq!(observe_auth(&path), Observation::LoggedOut);
        fs::write(&path, json!({"tokens":{"account_id":"acct-a"}}).to_string()).unwrap();
        match observe_auth(&path) {
            Observation::Account(identity) => assert_eq!(identity.id, "acct-a"),
            other => panic!("expected account, got {other:?}"),
        }
        fs::write(&path, json!({"tokens":{"account_id":"  "}}).to_string()).unwrap();
        assert_eq!(observe_auth(&path), Observation::LoggedOut);
        fs::write(&path, "{").unwrap();
        assert_eq!(observe_auth(&path), Observation::Uncertain);
    }

    #[test]
    fn sticky_id_survives_uncertain_reads_and_clears_on_logout() {
        let account = Observation::Account(Identity {
            id: "acct-a".into(),
            stamp: 1,
            session: None,
        });
        remember(None);
        assert_eq!(cached_current_id(), UNKNOWN);
        assert_eq!(id_from_observation(account), "acct-a");
        assert_eq!(cached_current_id(), "acct-a");
        assert_eq!(id_from_observation(Observation::Uncertain), "acct-a");
        assert_eq!(poll_from_observation(Observation::Uncertain), None);
        assert_eq!(cached_current_id(), "acct-a");
        assert_eq!(
            poll_from_observation(Observation::LoggedOut).as_deref(),
            Some(UNKNOWN)
        );
        assert_eq!(id_from_observation(Observation::LoggedOut), UNKNOWN);
        assert_eq!(cached_current_id(), UNKNOWN);
        remember(None);
    }

    #[test]
    fn single_account_upgrade_preserves_cache_without_source_files() {
        let db = store();
        let today = Local::now().date_naive();
        let yesterday = today - Duration::days(1);
        let old = event(90, 100).usage;
        db.replace_usage_daily(
            crate::providers::instances::ProviderId::from(ProviderKind::Codex),
            &[DailyTokenUsage {
                date: yesterday,
                usage: old.clone(),
            }],
        )
        .unwrap();
        db.replace_usage_model_daily(
            crate::providers::instances::ProviderId::from(ProviderKind::Codex),
            &[("model-a".into(), yesterday, old.clone())],
        )
        .unwrap();
        let hour = truncate_hour(Local::now() - Duration::hours(2));
        db.write_usage_hourly(
            crate::providers::instances::ProviderId::from(ProviderKind::Codex),
            &[(hour, old.clone())],
        )
        .unwrap();
        let state = db
            .initialize_codex_attribution_at(identity_for("only-account", 1), Utc::now())
            .unwrap();
        assert_eq!(state.historical_owner, "only-account");
        // The scanner no longer finds the original file, so the old raw cache
        // is rebuilt empty. Its migration snapshot must still be visible.
        db.replace_usage_daily(
            crate::providers::instances::ProviderId::from(ProviderKind::Codex),
            &[],
        )
        .unwrap();
        db.replace_usage_model_daily(
            crate::providers::instances::ProviderId::from(ProviderKind::Codex),
            &[],
        )
        .unwrap();
        db.save_account_events(&[], &state, &state.observed, &state.observed, Utc::now())
            .unwrap();
        assert_eq!(
            db.account_statistics_for("only-account", 30)
                .unwrap()
                .history,
            old
        );
        assert_eq!(
            db.account_daily_for("only-account", yesterday, today)
                .unwrap()[0]
                .2,
            old
        );
        assert_eq!(
            db.account_hourly_for("only-account", hour, hour).unwrap()[&hour],
            old
        );
        assert_eq!(
            db.account_statistics_for("another-account", 30)
                .unwrap()
                .history,
            TokenUsage::default()
        );
        let again = db
            .initialize_codex_attribution_at(identity_for("another-account", 2), Utc::now())
            .unwrap();
        assert_eq!(again.historical_owner, "only-account");
        assert_eq!(
            db.account_statistics_for("only-account", 30)
                .unwrap()
                .history,
            old
        );
    }

    #[test]
    fn account_statistics_for_merges_events_and_legacy_across_filters_and_days() {
        let db = store();
        let today = Local::now().date_naive();
        let day_minus_2 = today - Duration::days(2);
        let day_minus_5 = today - Duration::days(5);
        let day_minus_6 = today - Duration::days(6);
        let day_minus_7 = today - Duration::days(7);

        let usage = |base: u64| TokenUsage {
            input_tokens: base * 10,
            cached_input_tokens: base * 4,
            output_tokens: base * 3,
            requests: base,
            estimated_cost_microusd: base * 100,
            priced_requests: base,
            cache_savings_microusd: base * 7,
        };
        let insert_event =
            |account: &str, date: NaiveDate, sig: i64, u: &TokenUsage, covered: bool| {
                let acct = intern(&db.conn, account).unwrap();
                let session = intern(&db.conn, "sess-1").unwrap();
                let model = intern(&db.conn, "gpt-5.4").unwrap();
                db.conn
                    .execute(
                        "INSERT INTO codex_events(
                            session,ts,sig,account,date,model,
                            input_tokens,cached_input_tokens,output_tokens,requests,
                            estimated_cost_microusd,priced_requests,cache_savings_microusd,covered)
                         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
                        params![
                            session,
                            1_700_000_000_000_i64 + sig,
                            sig,
                            acct,
                            date.to_string(),
                            model,
                            u.input_tokens as i64,
                            u.cached_input_tokens as i64,
                            u.output_tokens as i64,
                            u.requests as i64,
                            u.estimated_cost_microusd as i64,
                            u.priced_requests as i64,
                            u.cache_savings_microusd as i64,
                            i64::from(covered),
                        ],
                    )
                    .unwrap();
            };
        let insert_legacy = |account: &str, date: NaiveDate, u: &TokenUsage| {
            db.conn
                .execute(
                    &format!(
                        "INSERT INTO codex_legacy_daily(account,date,{VALUES})
                         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)"
                    ),
                    params![
                        account,
                        date.to_string(),
                        u.input_tokens as i64,
                        u.cached_input_tokens as i64,
                        u.output_tokens as i64,
                        u.requests as i64,
                        u.estimated_cost_microusd as i64,
                        u.priced_requests as i64,
                        u.cache_savings_microusd as i64,
                    ],
                )
                .unwrap();
        };

        // Target account: overlapping today (2 live events + 1 covered + 1 legacy),
        // event-only day_minus_2 (3 events), legacy-only day_minus_5, boundary day_minus_6,
        // and out-of-7d-window day_minus_7.
        let t_ev1 = usage(2);
        let t_ev2 = usage(3);
        let t_leg = usage(5);
        insert_event("acct-a", today, 1, &t_ev1, false);
        insert_event("acct-a", today, 2, &t_ev2, false);
        insert_event("acct-a", today, 3, &usage(99), true);
        insert_legacy("acct-a", today, &t_leg);

        let d2_ev1 = usage(4);
        let d2_ev2 = usage(6);
        let d2_ev3 = usage(1);
        insert_event("acct-a", day_minus_2, 4, &d2_ev1, false);
        insert_event("acct-a", day_minus_2, 5, &d2_ev2, false);
        insert_event("acct-a", day_minus_2, 6, &d2_ev3, false);

        let d5_leg = usage(8);
        insert_legacy("acct-a", day_minus_5, &d5_leg);

        let d6_ev = usage(9);
        insert_event("acct-a", day_minus_6, 7, &d6_ev, false);

        let d7_ev = usage(12);
        let d7_leg = usage(13);
        insert_event("acct-a", day_minus_7, 8, &d7_ev, false);
        insert_legacy("acct-a", day_minus_7, &d7_leg);

        // Other account, all-covered account, and legacy-only account absent from codex_names.
        insert_event("acct-b", today, 9, &usage(50), false);
        insert_legacy("acct-b", today, &usage(60));
        insert_event("all-covered", today, 10, &usage(70), true);
        let legacy_only = usage(11);
        insert_legacy("legacy-only-not-interned", today, &legacy_only);

        let mut expected_today = t_ev1.clone();
        expected_today.add(&t_ev2);
        expected_today.add(&t_leg);
        let mut expected_d2 = d2_ev1.clone();
        expected_d2.add(&d2_ev2);
        expected_d2.add(&d2_ev3);
        let mut expected_7d_history = expected_today.clone();
        expected_7d_history.add(&expected_d2);
        expected_7d_history.add(&d5_leg);
        expected_7d_history.add(&d6_ev);

        let stats_7d = db.account_statistics_for("acct-a", 7).unwrap();
        assert_eq!(stats_7d.account_id.as_deref(), Some("acct-a"));
        assert_eq!(stats_7d.today, expected_today);
        assert_eq!(stats_7d.history, expected_7d_history);
        assert_eq!(
            stats_7d.daily,
            vec![
                DailyTokenUsage {
                    date: day_minus_6,
                    usage: d6_ev.clone(),
                },
                DailyTokenUsage {
                    date: day_minus_5,
                    usage: d5_leg.clone(),
                },
                DailyTokenUsage {
                    date: day_minus_2,
                    usage: expected_d2.clone(),
                },
                DailyTokenUsage {
                    date: today,
                    usage: expected_today.clone(),
                },
            ]
        );

        let stats_1d = db.account_statistics_for("acct-a", 1).unwrap();
        assert_eq!(stats_1d.today, expected_today);
        assert_eq!(stats_1d.history, expected_today);
        assert_eq!(stats_1d.daily.len(), 1);

        let mut expected_30d_history = expected_7d_history.clone();
        expected_30d_history.add(&d7_ev);
        expected_30d_history.add(&d7_leg);
        let stats_30d = db.account_statistics_for("acct-a", 30).unwrap();
        assert_eq!(stats_30d.history, expected_30d_history);
        assert_eq!(stats_30d.daily.len(), 5);

        let covered_only = db.account_statistics_for("all-covered", 30).unwrap();
        assert!(covered_only.daily.is_empty());
        assert_eq!(covered_only.history, TokenUsage::default());

        let legacy_stats = db
            .account_statistics_for("legacy-only-not-interned", 30)
            .unwrap();
        assert_eq!(legacy_stats.today, legacy_only);
        assert_eq!(legacy_stats.history, legacy_only);

        let missing = db.account_statistics_for("missing-account", 30).unwrap();
        assert!(missing.daily.is_empty());
        assert_eq!(missing.history, TokenUsage::default());
        assert_eq!(missing.account_id.as_deref(), Some("missing-account"));
    }

    #[test]
    fn account_statistics_for_preserves_null_overflow_and_error_semantics() {
        let today = Local::now().date_naive();
        let today_str = today.to_string();

        // NULL in required legacy column on a legacy-only day stays an error.
        let db = store();
        db.conn
            .execute(
                &format!(
                    "INSERT INTO codex_legacy_daily(account,date,{VALUES})
                     VALUES('acct-null',?1,NULL,0,0,1,0,0,0)"
                ),
                [&today_str],
            )
            .unwrap();
        assert!(db.account_statistics_for("acct-null", 7).is_err());

        // NULL in cache_savings_microusd keeps the unwrap_or(0) fallback.
        let db = store();
        db.conn
            .execute(
                &format!(
                    "INSERT INTO codex_legacy_daily(account,date,{VALUES})
                     VALUES('acct-savings-null',?1,15,5,3,1,40,1,NULL)"
                ),
                [&today_str],
            )
            .unwrap();
        let stats = db.account_statistics_for("acct-savings-null", 7).unwrap();
        assert_eq!(stats.today.input_tokens, 15);
        assert_eq!(stats.today.cache_savings_microusd, 0);

        // NULL in legacy column on a day that also has a live event yields the event sum.
        let db = store();
        let acct = intern(&db.conn, "acct-mixed-null").unwrap();
        let session = intern(&db.conn, "sess-1").unwrap();
        let model = intern(&db.conn, "gpt-5.4").unwrap();
        db.conn
            .execute(
                "INSERT INTO codex_events(
                    session,ts,sig,account,date,model,
                    input_tokens,cached_input_tokens,output_tokens,requests,
                    estimated_cost_microusd,priced_requests,cache_savings_microusd,covered)
                 VALUES(?1,1000,1,?2,?3,?4,25,10,5,1,50,1,3,0)",
                params![session, acct, &today_str, model],
            )
            .unwrap();
        db.conn
            .execute(
                &format!(
                    "INSERT INTO codex_legacy_daily(account,date,{VALUES})
                     VALUES('acct-mixed-null',?1,NULL,2,0,1,0,0,0)"
                ),
                [&today_str],
            )
            .unwrap();
        let stats = db.account_statistics_for("acct-mixed-null", 7).unwrap();
        assert_eq!(stats.today.input_tokens, 25);
        assert_eq!(stats.today.cached_input_tokens, 12);
        assert_eq!(stats.today.requests, 2);

        // i64 overflow within codex_events returns an error.
        let db = store();
        let acct = intern(&db.conn, "acct-inner-overflow").unwrap();
        let session = intern(&db.conn, "sess-1").unwrap();
        let model = intern(&db.conn, "gpt-5.4").unwrap();
        for sig in [1_i64, 2] {
            db.conn
                .execute(
                    "INSERT INTO codex_events(
                        session,ts,sig,account,date,model,
                        input_tokens,cached_input_tokens,output_tokens,requests,
                        estimated_cost_microusd,priced_requests,cache_savings_microusd,covered)
                     VALUES(?1,1000,?2,?3,?4,?5,?6,0,0,1,0,0,0,0)",
                    params![session, sig, acct, &today_str, model, i64::MAX],
                )
                .unwrap();
        }
        assert!(db.account_statistics_for("acct-inner-overflow", 7).is_err());

        // i64 overflow across codex_events + codex_legacy_daily still returns an error.
        let db = store();
        let acct = intern(&db.conn, "acct-outer-overflow").unwrap();
        let session = intern(&db.conn, "sess-1").unwrap();
        let model = intern(&db.conn, "gpt-5.4").unwrap();
        db.conn
            .execute(
                "INSERT INTO codex_events(
                    session,ts,sig,account,date,model,
                    input_tokens,cached_input_tokens,output_tokens,requests,
                    estimated_cost_microusd,priced_requests,cache_savings_microusd,covered)
                 VALUES(?1,1000,1,?2,?3,?4,?5,0,0,1,0,0,0,0)",
                params![session, acct, &today_str, model, i64::MAX - 5],
            )
            .unwrap();
        db.conn
            .execute(
                &format!(
                    "INSERT INTO codex_legacy_daily(account,date,{VALUES})
                     VALUES('acct-outer-overflow',?1,10,0,0,1,0,0,0)"
                ),
                [&today_str],
            )
            .unwrap();
        assert!(db.account_statistics_for("acct-outer-overflow", 7).is_err());
    }

    #[test]
    fn account_statistics_for_uses_date_index_without_inner_temp_btree() {
        let db = store();
        let sql = format!(
            "EXPLAIN QUERY PLAN {}",
            ProviderStore::account_statistics_sql()
        );
        let mut stmt = db.conn.prepare(&sql).unwrap();
        let plans = stmt
            .query_map(params!["acct-a", "2026-01-01", "2026-12-31"], |row| {
                Ok((row.get::<_, i64>(1)?, row.get::<_, String>(3)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert!(
            plans
                .iter()
                .any(|(_, detail)| detail.contains("USING INDEX codex_events_date")),
            "expected codex_events_date index scan, got: {plans:?}"
        );
        assert!(
            !plans
                .iter()
                .any(|(parent, detail)| *parent != 0 && detail.contains("TEMP B-TREE")),
            "expected streaming GROUP BY date without inner temp B-tree, got: {plans:?}"
        );
    }

    #[test]
    fn concurrent_initialization_copies_the_legacy_snapshot_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("concurrent.sqlite");
        let db = ProviderStore::from_conn(Connection::open(&path).unwrap());
        db.migrate().unwrap();
        let day = Local::now().date_naive();
        db.replace_usage_daily(
            crate::providers::instances::ProviderId::from(ProviderKind::Codex),
            &[DailyTokenUsage {
                date: day,
                usage: event(90, 100).usage,
            }],
        )
        .unwrap();
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let handles: Vec<_> = (0..2)
            .map(|i| {
                let path = path.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    let db = ProviderStore::from_conn(Connection::open(path).unwrap());
                    barrier.wait();
                    db.initialize_codex_attribution_at(
                        identity_for(&format!("account-{i}"), 1),
                        Utc::now(),
                    )
                    .unwrap()
                    .historical_owner
                })
            })
            .collect();
        let owners: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert_eq!(owners[0], owners[1]);
        assert_eq!(
            db.account_statistics_for(&owners[0], 30)
                .unwrap()
                .today
                .input_tokens,
            100
        );
        assert_eq!(
            db.conn
                .query_row("SELECT COUNT(*) FROM codex_legacy_daily", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    #[test]
    fn logged_out_upgrade_binds_only_legacy_history_at_first_login() {
        let db = store();
        let initial = db.initialize_codex_attribution_at(None, at(100)).unwrap();
        assert!(initial.history_pending);
        db.save_account_events(
            &[event(90, 100), event(105, 7)],
            &initial,
            &None,
            &None,
            at(110),
        )
        .unwrap();
        let adopted = db
            .initialize_codex_attribution_at(identity_for("first-account", 1), at(120))
            .unwrap();
        assert_eq!(adopted.historical_owner, "first-account");
        assert!(!adopted.history_pending);
        assert_eq!(
            db.account_daily_for(
                "first-account",
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive()
            )
            .unwrap()[0]
                .2
                .input_tokens,
            100
        );
        assert_eq!(
            db.account_daily_for(
                UNKNOWN,
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive()
            )
            .unwrap()[0]
                .2
                .input_tokens,
            7
        );
        let later = db
            .initialize_codex_attribution_at(identity_for("second-account", 2), at(130))
            .unwrap();
        assert_eq!(later.historical_owner, "first-account");
    }

    #[test]
    fn account_sessions_for_counts_distinct_live_and_legacy_names_in_range() {
        let db = store();
        // Session 4 has uncovered events inside its covered bounds for another account
        // and another date. Session 6 has two signatures at the same negative timestamp.
        db.conn
            .execute_batch(
                "INSERT INTO codex_names(id,name) VALUES
                    (1,'a'),(2,'b'),(3,''),(4,'shared'),(5,'mixed'),(6,'rollout-no-id.jsonl'),
                    (7,'covered');
                 INSERT INTO codex_legacy_sessions VALUES
                    ('a','mixed','2026-01-02'),('a','','2026-01-02'),
                    ('a','legacy','2026-01-02'),('legacy-only','','2026-01-01');
                 WITH events(session,ts,sig,account,date,covered) AS (VALUES
                    (4,-20,1,1,'2026-01-01',1),
                    (4,-10,2,2,'2026-01-01',0),
                    (4,0,3,1,'2026-01-02',0),
                    (4,10,4,1,'2026-01-01',1),
                    (5,-5,5,1,'2026-01-01',0),
                    (5,5,6,1,'2026-01-01',1),
                    (3,0,7,1,'2026-01-01',0),
                    (6,-1,8,1,'2026-01-01',0),
                    (6,-1,9,1,'2026-01-01',1),
                    (6,-2,10,1,'2026-01-02',0),
                    (999,0,11,1,'2026-01-01',0),
                    (4,0,12,999,'2026-01-01',0),
                    (7,-9223372036854775808,13,1,'2026-01-02',1),
                    (7,9223372036854775807,14,1,'2026-01-02',1),
                    (4,-100000000,15,2,'2026-01-01',1)
                 )
                 INSERT INTO codex_events
                 SELECT session,ts,sig,account,date,99,0,0,0,1,0,0,0,covered FROM events;",
            )
            .unwrap();
        let first = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let second = first.succ_opt().unwrap();
        let count =
            |account: &str, start, end| db.account_sessions_for(account, start, end).unwrap();
        assert_eq!(count("a", first, first), 3);
        assert_eq!(count("a", second, second), 5);
        assert_eq!(count("a", first, second), 5);
        assert_eq!(count("b", first, second), 1);
        assert_eq!(count("legacy-only", first, second), 1);
        assert_eq!(count("missing", first, second), 0);
        assert_eq!(count("a", second, first), 0);
    }

    #[test]
    fn replay_of_migration_snapshot_adds_only_new_tail_once() {
        let db = store();
        let day = Local::now().date_naive();
        let now = day
            .and_hms_opt(12, 0, 0)
            .unwrap()
            .and_local_timezone(Local)
            .earliest()
            .unwrap()
            .with_timezone(&Utc);
        let mut old = event(90, 100);
        old.timestamp = now - Duration::seconds(20);
        let mut tail = event(95, 10);
        tail.timestamp = now - Duration::seconds(10);
        tail.offset = 300;
        db.replace_usage_daily(
            crate::providers::instances::ProviderId::from(ProviderKind::Codex),
            &[DailyTokenUsage {
                date: day,
                usage: old.usage.clone(),
            }],
        )
        .unwrap();
        db.replace_usage_model_daily(
            crate::providers::instances::ProviderId::from(ProviderKind::Codex),
            &[(old.model.clone(), day, old.usage.clone())],
        )
        .unwrap();
        db.conn
            .execute(
                "INSERT INTO scan_files VALUES('codex',?1,200,?2)",
                params![old.source, json!({"session_id":old.session}).to_string()],
            )
            .unwrap();
        db.conn.execute(&format!("INSERT INTO usage_file_daily SELECT provider,?1,date,{VALUES} FROM usage_daily WHERE provider='codex'"),[&old.source]).unwrap();
        let state = db
            .initialize_codex_attribution_at(identity_for("only-account", 1), now)
            .unwrap();
        let events = [old, tail];
        for _ in 0..2 {
            db.save_account_events(&events, &state, &state.observed, &state.observed, now)
                .unwrap();
            assert_eq!(
                db.account_statistics_for("only-account", 30)
                    .unwrap()
                    .today
                    .input_tokens,
                110
            );
            assert_eq!(
                db.account_daily_for("only-account", day, day).unwrap()[0]
                    .2
                    .input_tokens,
                110
            );
            assert_eq!(
                db.account_sessions_for("only-account", day, day).unwrap(),
                1
            );
        }
        let hour = truncate_hour(now.with_timezone(&Local));
        assert_eq!(
            db.account_hourly_for("only-account", hour - Duration::hours(1), hour)
                .unwrap()
                .values()
                .map(|u| u.input_tokens)
                .sum::<u64>(),
            110
        );
    }

    #[test]
    fn clearing_and_replaying_preserves_observed_account_ownership() {
        let db = store();
        let state = state();
        let a = state.observed.clone();
        db.save_account_events(&[event(90, 100), event(115, 10)], &state, &a, &a, at(120))
            .unwrap();
        let state = db.codex_attribution().unwrap().unwrap();
        let b = identity_for("third", 2);
        // A switch itself is ambiguous; the next stable interval belongs to B.
        db.save_account_events(&[], &state, &b, &b, at(125))
            .unwrap();
        let state = db.codex_attribution().unwrap().unwrap();
        db.save_account_events(&[event(128, 7)], &state, &b, &b, at(130))
            .unwrap();
        db.clear_usage_data().unwrap();
        let state = db.codex_attribution().unwrap().unwrap();
        assert!(!state.ready);
        db.save_account_events(
            &[event(90, 100), event(115, 10), event(128, 7)],
            &state,
            &b,
            &b,
            at(140),
        )
        .unwrap();
        for (owner, tokens) in [("old", 100), ("new", 10), ("third", 7)] {
            assert_eq!(
                db.account_daily_for(
                    owner,
                    at(0).with_timezone(&Local).date_naive(),
                    at(200).with_timezone(&Local).date_naive()
                )
                .unwrap()[0]
                    .2
                    .input_tokens,
                tokens
            );
        }
    }

    #[test]
    fn repricing_updates_values_without_reassigning_the_account() {
        let db = store();
        let state = state();
        let a = state.observed.clone();
        db.save_account_events(&[event(115, 10)], &state, &a, &a, at(120))
            .unwrap();
        let mut repriced = event(115, 10);
        repriced.usage.estimated_cost_microusd = 900;
        db.save_account_events(&[repriced], &state, &None, &None, at(130))
            .unwrap();
        let rows = db
            .account_daily_for(
                "new",
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive(),
            )
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].2.estimated_cost_microusd, 900);
        assert!(
            db.account_daily_for(
                UNKNOWN,
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive()
            )
            .unwrap()
            .is_empty()
        );
    }
    #[test]
    fn ownership_keeps_history_and_rejects_ambiguous_intervals() {
        let s = state();
        let new = identity_for("new", 1);
        assert_eq!(s.owner(at(90), &new, &new, at(120)), "old");
        assert_eq!(s.owner(at(115), &new, &new, at(120)), "new");
        assert_eq!(s.owner(at(105), &new, &new, at(120)), UNKNOWN);
        assert_eq!(s.owner(at(121), &new, &new, at(120)), UNKNOWN);
        assert_eq!(
            s.owner(at(115), &new, &identity_for("another", 2), at(120)),
            UNKNOWN
        );
        // Even A -> B -> A or a token refresh is treated conservatively.
        assert_eq!(
            s.owner(
                at(115),
                &identity_for("new", 2),
                &identity_for("new", 2),
                at(120)
            ),
            UNKNOWN
        );
        assert_eq!(s.owner(at(115), &None, &None, at(120)), UNKNOWN);
    }
    #[test]
    fn events_are_idempotent_and_never_reassigned_on_replay() {
        let db = store();
        let s = state();
        let new = identity_for("new", 1);
        db.save_account_events(&[event(90, 100), event(115, 10)], &s, &new, &new, at(120))
            .unwrap();
        let mut switched = db.codex_attribution().unwrap().unwrap();
        switched.observed = identity_for("third", 2);
        db.save_account_events(
            &[event(90, 100), event(115, 10), event(125, 7)],
            &switched,
            &switched.observed,
            &switched.observed,
            at(130),
        )
        .unwrap();
        for (owner, total) in [("old", 100), ("new", 10), ("third", 7)] {
            let rows = db
                .account_daily_for(
                    owner,
                    at(0).with_timezone(&Local).date_naive(),
                    at(200).with_timezone(&Local).date_naive(),
                )
                .unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].2.input_tokens, total);
            assert_eq!(rows[0].2.cached_input_tokens, total / 2);
            assert_eq!(rows[0].2.estimated_cost_microusd, total * 3);
        }
        assert_eq!(
            db.conn
                .query_row("SELECT COUNT(*) FROM codex_events", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            3
        );
    }
    #[test]
    fn account_projects_follow_the_session_cwd() {
        let db = store();
        let s = state();
        let new = identity_for("new", 1);
        let mut other = event(116, 5);
        other.session = "other-conversation".into();
        db.save_account_events(&[event(115, 10), other], &s, &new, &new, at(120))
            .unwrap();
        db.conn
            .execute(
                "INSERT INTO usage_source_cwd(provider, path, session, cwd)
                 VALUES('codex', 'sessions/a.jsonl', 'same-conversation', '/work/app'),
                       ('codex', 'archived_sessions/a.jsonl', 'same-conversation', '')",
                [],
            )
            .unwrap();
        let mut rows = db
            .account_projects_for(
                "new",
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive(),
            )
            .unwrap();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        let rows = rows
            .into_iter()
            .map(|(project, usage)| (project, usage.input_tokens))
            .collect::<Vec<_>>();
        assert_eq!(rows, vec![(String::new(), 5), ("/work/app".into(), 10)]);
    }
    #[test]
    fn failed_commit_keeps_events_and_checkpoint_atomic() {
        let db = store();
        let s = state();
        db.set_meta(STATE, &serde_json::to_string(&s).unwrap())
            .unwrap();
        db.conn.execute_batch("CREATE TRIGGER reject_checkpoint BEFORE UPDATE ON meta BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap();
        assert!(
            db.save_account_events(&[event(115, 10)], &s, &s.observed, &s.observed, at(120))
                .is_err()
        );
        assert_eq!(
            db.conn
                .query_row("SELECT COUNT(*) FROM codex_events", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(
            db.codex_attribution().unwrap().unwrap().observed_at,
            at(110)
        );
    }
    #[test]
    fn migration_override_is_one_time_and_persists_across_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sqlite");
        let db = ProviderStore::from_conn(Connection::open(&path).unwrap());
        db.migrate().unwrap();
        db.set_meta("codex.history_owner", "previous-account")
            .unwrap();
        let initial = db.initialize_codex_attribution().unwrap();
        assert_eq!(initial.historical_owner, "previous-account");
        drop(db);
        let db = ProviderStore::from_conn(Connection::open(&path).unwrap());
        db.migrate().unwrap();
        db.set_meta("codex.history_owner", "wrong-account").unwrap();
        let restored = db.initialize_codex_attribution().unwrap();
        assert_eq!(restored.historical_owner, "previous-account");
        assert_eq!(restored.initialized_at, initial.initialized_at);
    }

    #[test]
    fn truncated_rollout_replaces_events_and_empty_rewrite_clears_them() {
        let db = store();
        let s = state();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rollout.jsonl");
        let source = "sessions/2026/01/rollout.jsonl";
        let record = |tokens| {
            format!(
                "{}\n{}\n",
                json!({"type":"turn_context","payload":{"model":"gpt-5.4"}}),
                json!({"timestamp":"1970-01-01T00:01:55Z","type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":tokens}}}})
            )
        };
        let mut file = crate::usage::CachedSessionFile::default();
        let save = |delta: crate::usage::FileDelta| {
            let rebuilt = if delta.rebuilt {
                vec![source.to_owned()]
            } else {
                vec![]
            };
            db.save_account_scan(
                &delta.events,
                &rebuilt,
                &s,
                &s.observed,
                &s.observed,
                at(120),
            )
            .unwrap();
        };
        fs::write(&path, record(1000)).unwrap();
        save(crate::usage::scan_file_delta(&path, source, &mut file).unwrap());
        fs::write(&path, record(2)).unwrap();
        save(crate::usage::scan_file_delta(&path, source, &mut file).unwrap());
        assert_eq!(
            db.account_daily_for(
                "new",
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive()
            )
            .unwrap()[0]
                .2
                .input_tokens,
            2
        );
        // Replaying the same rebuild is idempotent and leaves the other account alone.
        file = crate::usage::CachedSessionFile::default();
        save(crate::usage::scan_file_delta(&path, source, &mut file).unwrap());
        assert_eq!(
            db.conn
                .query_row("SELECT COUNT(*) FROM codex_events", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
        fs::write(&path, "").unwrap();
        save(crate::usage::scan_file_delta(&path, source, &mut file).unwrap());
        assert!(
            db.account_daily_for(
                "new",
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive()
            )
            .unwrap()
            .is_empty()
        );
    }

    #[test]
    fn resetting_one_copy_keeps_other_sources_and_surviving_ownership() {
        let db = store();
        let s = state();
        let a = event(115, 10);
        let mut b = event(115, 10);
        b.source = "archived_sessions/copy.jsonl".into();
        let mut unrelated = event(115, 20);
        unrelated.source = "sessions/unrelated.jsonl".into();
        unrelated.session = "other-session".into();
        db.save_account_events(&[a, b, unrelated], &s, &s.observed, &s.observed, at(120))
            .unwrap();
        db.save_account_scan(
            &[],
            &["same-conversation.jsonl".into()],
            &s,
            &None,
            &None,
            at(125),
        )
        .unwrap();
        assert_eq!(
            db.account_daily_for(
                "new",
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive()
            )
            .unwrap()[0]
                .2
                .input_tokens,
            30
        );
        let mut replay = event(115, 10);
        replay.source = "archived_sessions/copy.jsonl".into();
        db.save_account_scan(
            &[replay],
            &["archived_sessions/copy.jsonl".into()],
            &s,
            &None,
            &None,
            at(130),
        )
        .unwrap();
        assert!(
            db.account_daily_for(
                UNKNOWN,
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive()
            )
            .unwrap()
            .is_empty()
        );
        db.save_account_scan(
            &[],
            &["archived_sessions/copy.jsonl".into()],
            &s,
            &None,
            &None,
            at(135),
        )
        .unwrap();
        assert_eq!(
            db.account_daily_for(
                "new",
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive()
            )
            .unwrap()[0]
                .2
                .input_tokens,
            20
        );
    }

    #[test]
    fn failed_replacement_rolls_back_deleted_sources_and_events() {
        let db = store();
        let s = state();
        db.save_account_events(&[event(115, 10)], &s, &s.observed, &s.observed, at(120))
            .unwrap();
        db.conn.execute_batch("CREATE TRIGGER reject_checkpoint BEFORE UPDATE ON meta BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap();
        assert!(
            db.save_account_scan(
                &[event(115, 2)],
                &["same-conversation.jsonl".into()],
                &s,
                &None,
                &None,
                at(125)
            )
            .is_err()
        );
        assert_eq!(
            db.account_daily_for(
                "new",
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive()
            )
            .unwrap()[0]
                .2
                .input_tokens,
            10
        );
        assert_eq!(
            db.conn
                .query_row("SELECT COUNT(*) FROM codex_event_links", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    #[test]
    fn migration_keeps_distinct_full_path_cursors_for_identical_basenames() {
        let db = store();
        let day = Local::now().date_naive();
        let now = day
            .and_hms_opt(12, 0, 0)
            .unwrap()
            .and_local_timezone(Local)
            .earliest()
            .unwrap()
            .with_timezone(&Utc);
        let mut old_a = event(90, 100);
        old_a.source = "sessions/first/same.jsonl".into();
        old_a.session = "first".into();
        old_a.offset = 100;
        old_a.timestamp = now - Duration::seconds(20);
        let mut old_b = event(90, 50);
        old_b.source = "sessions/second/same.jsonl".into();
        old_b.session = "second".into();
        old_b.offset = 500;
        old_b.timestamp = now - Duration::seconds(20);
        let mut frozen = old_a.usage.clone();
        frozen.add(&old_b.usage);
        db.replace_usage_daily(
            crate::providers::instances::ProviderId::from(ProviderKind::Codex),
            &[DailyTokenUsage {
                date: day,
                usage: frozen.clone(),
            }],
        )
        .unwrap();
        db.replace_usage_model_daily(
            crate::providers::instances::ProviderId::from(ProviderKind::Codex),
            &[("model-a".into(), day, frozen)],
        )
        .unwrap();
        for e in [&old_a, &old_b] {
            db.conn
                .execute(
                    "INSERT INTO scan_files VALUES('codex',?1,?2,?3)",
                    params![
                        e.source,
                        e.offset,
                        json!({"session_id":e.session}).to_string()
                    ],
                )
                .unwrap();
        }
        let state = db
            .initialize_codex_attribution_at(identity_for("only", 1), now)
            .unwrap();
        let mut tail = event(95, 7);
        tail.source = old_a.source.clone();
        tail.session = old_a.session.clone();
        tail.offset = 200;
        tail.timestamp = now - Duration::seconds(10);
        db.save_account_events(
            &[old_a, old_b, tail],
            &state,
            &state.observed,
            &state.observed,
            now,
        )
        .unwrap();
        assert_eq!(
            db.account_statistics_for("only", 30)
                .unwrap()
                .today
                .input_tokens,
            157
        );
        assert_eq!(
            db.account_daily_for("only", day, day).unwrap()[0]
                .2
                .input_tokens,
            157
        );
        assert_eq!(
            db.conn
                .query_row("SELECT COUNT(*) FROM codex_legacy_cursors", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            2
        );
    }

    #[test]
    fn upgrading_preview_recovers_source_links_without_reassigning_history() {
        let db = store();
        let s = state();
        db.set_meta(STATE, &serde_json::to_string(&s).unwrap())
            .unwrap();
        old_schema(&db, false);
        old_event(&db, &event(115, 10), "new", "", false, false, false);
        db.conn.execute("INSERT INTO scan_files VALUES('codex','sessions/path/same-conversation.jsonl',200,?1)",[json!({"session_id":"same-conversation"}).to_string()]).unwrap();
        db.conn
            .execute(
                "INSERT INTO codex_legacy_cursors VALUES('same-conversation.jsonl',100)",
                [],
            )
            .unwrap();
        db.migrate_codex_accounts().unwrap();
        db.migrate_codex_accounts().unwrap();
        assert_eq!(db.conn.query_row("SELECT offset FROM codex_legacy_cursors WHERE source='sessions/path/same-conversation.jsonl'",[],|r|r.get::<_,i64>(0)).unwrap(),100);
        assert_eq!(
            db.codex_attribution().unwrap().unwrap().historical_owner,
            "old"
        );
        db.save_account_scan(
            &[],
            &["sessions/path/same-conversation.jsonl".into()],
            &s,
            &None,
            &None,
            at(130),
        )
        .unwrap();
        assert!(
            db.account_daily_for(
                "new",
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive()
            )
            .unwrap()
            .is_empty()
        );
    }
    #[test]
    fn archival_preserves_migration_coverage_and_later_rewrites_remove_old_links() {
        let db = store();
        let s = state();
        let mut old = event(90, 100);
        old.source = "sessions/day/same.jsonl".into();
        old.offset = 100;
        db.conn
            .execute(
                "INSERT INTO codex_legacy_cursors VALUES(?1,100)",
                [&old.source],
            )
            .unwrap();
        old.source = "archived_sessions/day/same.jsonl".into();
        db.save_account_events(&[old], &s, &s.observed, &s.observed, at(120))
            .unwrap();
        assert!(
            db.conn
                .query_row("SELECT covered FROM codex_events", [], |r| r
                    .get::<_, bool>(0))
                .unwrap()
        );
        let mut live = event(115, 10);
        live.source = "sessions/day/same.jsonl".into();
        db.save_account_events(&[live], &s, &s.observed, &s.observed, at(120))
            .unwrap();
        let mut archived = event(115, 10);
        archived.source = "archived_sessions/day/same.jsonl".into();
        db.save_account_scan(
            &[archived],
            &["archived_sessions/day/same.jsonl".into()],
            &s,
            &s.observed,
            &s.observed,
            at(125),
        )
        .unwrap();
        db.save_account_scan(
            &[],
            &["archived_sessions/day/same.jsonl".into()],
            &s,
            &s.observed,
            &s.observed,
            at(130),
        )
        .unwrap();
        assert_eq!(
            db.conn
                .query_row("SELECT COUNT(*) FROM codex_events", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }

    #[test]
    fn source_reset_replaces_obsolete_account_events() {
        let db = store();
        let initial = state();
        let account = initial.observed.clone();
        let mut first = event(115, 10);
        first.source = "sessions/2026/09/session.jsonl".into();
        let mut second = event(116, 20);
        second.source = first.source.clone();
        let source = first.source.clone();
        db.save_account_events(&[first, second], &initial, &account, &account, at(120))
            .unwrap();

        let state = db.codex_attribution().unwrap().unwrap();
        let mut replacement = event(125, 7);
        replacement.source = source.clone();
        db.save_account_scan(
            &[replacement],
            &[source],
            &state,
            &account,
            &account,
            at(130),
        )
        .unwrap();

        let rows = db
            .account_daily_for(
                "new",
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive(),
            )
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].2.input_tokens, 7);
        assert_eq!(
            db.conn
                .query_row("SELECT COUNT(*) FROM codex_events", [], |row| {
                    row.get::<_, i64>(0)
                })
                .unwrap(),
            1
        );
    }
    #[test]
    fn upgrading_single_source_preview_recovers_explicit_links() {
        let db = store();
        let s = state();
        db.set_meta(STATE, &serde_json::to_string(&s).unwrap())
            .unwrap();
        // The maintainer's preview persisted a source directly on each event.
        // Its scanner metadata may already have been cleared for a rebuild.
        old_schema(&db, false);
        old_event(
            &db,
            &event(115, 10),
            "new",
            "sessions/old/rollout.jsonl",
            false,
            false,
            false,
        );
        db.migrate_codex_accounts().unwrap();
        db.migrate_codex_accounts().unwrap();
        assert_eq!(db.conn.query_row("SELECT COUNT(*) FROM codex_event_links l JOIN codex_names n ON n.id=l.source WHERE n.name='sessions/old/rollout.jsonl'", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        assert_eq!(
            db.account_daily_for(
                "new",
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive()
            )
            .unwrap()[0]
                .2
                .input_tokens,
            10
        );
        db.save_account_scan(
            &[],
            &["sessions/old/rollout.jsonl".into()],
            &s,
            &None,
            &None,
            at(130),
        )
        .unwrap();
        assert!(
            db.account_daily_for(
                "new",
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive()
            )
            .unwrap()
            .is_empty()
        );
    }
    #[test]
    fn legacy_shared_session_rows_survive_rebuilding_only_one_source() {
        let db = store();
        let s = state();
        db.set_meta(STATE, &serde_json::to_string(&s).unwrap())
            .unwrap();
        old_schema(&db, false);
        for e in [event(115, 10), event(116, 20)] {
            old_event(&db, &e, "new", "", false, false, false);
        }
        for path in ["sessions/a.jsonl", "sessions/b.jsonl"] {
            db.conn
                .execute(
                    "INSERT INTO scan_files VALUES('codex',?1,200,?2)",
                    params![path, json!({"session_id":"same-conversation"}).to_string()],
                )
                .unwrap();
        }
        db.migrate_codex_accounts().unwrap();
        // Before both old sources have been observed again, do not guess which
        // file contributed an event or erase another file's conversation rows.
        db.save_account_scan(&[], &["sessions/a.jsonl".into()], &s, &None, &None, at(130))
            .unwrap();
        assert_eq!(
            db.account_daily_for(
                "new",
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive()
            )
            .unwrap()[0]
                .2
                .input_tokens,
            30
        );
        let mut remaining = event(116, 20);
        remaining.source = "sessions/b.jsonl".into();
        db.save_account_scan(
            &[remaining],
            &["sessions/b.jsonl".into()],
            &s,
            &None,
            &None,
            at(140),
        )
        .unwrap();
        assert_eq!(
            db.account_daily_for(
                "new",
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive()
            )
            .unwrap()[0]
                .2
                .input_tokens,
            20
        );
    }
    #[test]
    fn equal_timestamp_nonconsecutive_usage_records_survive_incremental_scan_and_replay() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rollout.jsonl");
        let source = "sessions/day/rollout.jsonl";
        let line = |tokens| {
            json!({
                "timestamp": at(115).to_rfc3339(), "type":"event_msg",
                "payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":tokens}}}
            })
            .to_string()
        };
        let prefix = format!(
            "{}\n{}\n",
            json!({"type":"session_meta","payload":{"id":"conversation"}}),
            json!({"type":"turn_context","payload":{"model":"gpt-5.4"}})
        );
        fs::write(&path, format!("{prefix}{}\n", line(10))).unwrap();
        let db = store();
        let s = state();
        let mut cached = crate::usage::CachedSessionFile::default();
        let first = crate::usage::scan_file_delta(&path, source, &mut cached).unwrap();
        db.save_account_scan(
            &first.events,
            &[source.into()],
            &s,
            &s.observed,
            &s.observed,
            at(120),
        )
        .unwrap();
        fs::write(
            &path,
            format!("{prefix}{}\n{}\n{}\n", line(10), line(20), line(10)),
        )
        .unwrap();
        let tail = crate::usage::scan_file_delta(&path, source, &mut cached).unwrap();
        assert!(!tail.rebuilt);
        db.save_account_scan(&tail.events, &[], &s, &s.observed, &s.observed, at(120))
            .unwrap();
        assert_eq!(cached.daily[0].usage.input_tokens, 40);
        assert_eq!(
            db.account_daily_for(
                "new",
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive()
            )
            .unwrap()[0]
                .2
                .input_tokens,
            40
        );
        let archived = "archived_sessions/day/rollout.jsonl";
        let replay =
            crate::usage::scan_file_delta(&path, archived, &mut Default::default()).unwrap();
        db.save_account_scan(
            &replay.events,
            &[archived.into()],
            &s,
            &None,
            &None,
            at(130),
        )
        .unwrap();
        let rows = db
            .account_daily_for(
                "new",
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive(),
            )
            .unwrap();
        assert_eq!(rows[0].2.input_tokens, 40);
        assert_eq!(rows[0].2.requests, 3);
    }
    #[test]
    fn record_identity_upgrade_keeps_legacy_owner_coverage_and_other_sources() {
        let db = store();
        let s = state();
        let mut first = event(115, 10);
        first.source = "sessions/a.jsonl".into();
        let mut second = event(115, 10);
        second.source = "sessions/b.jsonl".into();
        db.save_account_events(&[first, second], &s, &s.observed, &s.observed, at(120))
            .unwrap();
        // Simulate a preview's old key, retained by a second unavailable file.
        db.conn
            .execute_batch(&format!(
                "UPDATE codex_events SET sig={0}, covered=1;
            UPDATE codex_event_links SET sig={0};",
                sig_hash("usage-10")
            ))
            .unwrap();
        let mut replay = event(115, 10);
        replay.source = "sessions/a.jsonl".into();
        db.save_account_scan(
            &[replay],
            &["sessions/a.jsonl".into()],
            &s,
            &None,
            &None,
            at(130),
        )
        .unwrap();
        let (owner, covered, signature): (String, bool, i64) = db
            .conn
            .query_row(
                "SELECT n.name,e.covered,e.sig FROM codex_events e JOIN codex_names n ON n.id=e.account",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(owner, "new");
        assert!(covered);
        assert_eq!(signature, sig_hash("record:200:usage-10"));
        assert_eq!(
            db.conn
                .query_row("SELECT COUNT(*) FROM codex_events", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
        db.save_account_scan(&[], &["sessions/a.jsonl".into()], &s, &None, &None, at(140))
            .unwrap();
        assert_eq!(
            db.conn
                .query_row("SELECT COUNT(*) FROM codex_events", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
        db.save_account_scan(&[], &["sessions/b.jsonl".into()], &s, &None, &None, at(150))
            .unwrap();
        assert_eq!(
            db.conn
                .query_row("SELECT COUNT(*) FROM codex_events", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }

    #[test]
    fn auth_decoder_distinguishes_torn_json_from_explicit_logout() {
        let stamp = std::time::UNIX_EPOCH + std::time::Duration::from_secs(100);
        for raw in [b"{".as_slice(), b"not JSON"] {
            assert_eq!(decode_auth(raw, stamp), Observation::Uncertain);
        }
        for raw in [
            r"{}",
            r#"{"tokens":null}"#,
            r#"{"tokens":{"account_id":null}}"#,
            r#"{"tokens":{"account_id":"  "}}"#,
        ] {
            assert_eq!(decode_auth(raw.as_bytes(), stamp), Observation::LoggedOut);
        }
        assert_eq!(
            decode_auth(br#"{"tokens":{"account_id":"  account-a  ","id_token":"malformed"},"future":true}"#, stamp),
            Observation::Account(Identity { id: "account-a".into(), stamp: 100_000_000_000, session: None })
        );
    }

    #[test]
    fn empty_rebuild_cleans_obsolete_events_and_advances_state_without_cursors() {
        let db = store();
        let s = state();
        let obs = s.observed.clone();
        let mut a = event(115, 10);
        a.source = "sessions/day/a.jsonl".into();
        let mut archived = event(116, 20);
        archived.source = "archived_sessions/day/b.jsonl".into();
        archived.session = "archived-session".into();
        let mut keep = event(117, 30);
        keep.source = "sessions/day/keep.jsonl".into();
        keep.session = "keep-session".into();
        db.save_account_events(&[a, archived, keep], &s, &obs, &obs, at(120))
            .unwrap();
        let s = db.codex_attribution().unwrap().unwrap();
        // Proves empty replay skips preparing/reading codex_legacy_cursors.
        db.conn
            .execute_batch("DROP TABLE codex_legacy_cursors;")
            .unwrap();
        let next = identity_for("next", 2);
        db.save_account_scan(
            &[],
            &["sessions/day/a.jsonl".into(), "sessions/day/b.jsonl".into()],
            &s,
            &obs,
            &next,
            at(130),
        )
        .unwrap();
        let rows = db
            .account_daily_for(
                "new",
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive(),
            )
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].2.input_tokens, 30);
        assert_eq!(
            db.conn
                .query_row("SELECT COUNT(*) FROM codex_events", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
        let updated = db.codex_attribution().unwrap().unwrap();
        assert_eq!(updated.observed, next);
        assert_eq!(updated.observed_at, at(130));
        assert!(updated.ready);
    }

    #[test]
    fn modern_scan_skips_legacy_cursors_and_preserves_ownership() {
        let db = store();
        let s = state();
        let obs = s.observed.clone();
        // Proves modern-only scans (all ts > initialized_at) skip codex_legacy_cursors.
        db.conn
            .execute_batch("DROP TABLE codex_legacy_cursors;")
            .unwrap();
        let mut modern = event(115, 12);
        modern.source = "sessions/day/modern.jsonl".into();
        modern.offset = 50;
        db.save_account_scan(&[modern], &[], &s, &obs, &obs, at(120))
            .unwrap();
        let rows = db
            .account_daily_for(
                "new",
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive(),
            )
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].2.input_tokens, 12);
        assert!(
            !db.conn
                .query_row("SELECT covered FROM codex_events", [], |r| r
                    .get::<_, bool>(0))
                .unwrap()
        );
        let updated = db.codex_attribution().unwrap().unwrap();
        assert_eq!(updated.observed_at, at(120));
        assert_eq!(updated.spans.len(), 1);
    }

    #[test]
    fn mixed_scan_applies_legacy_coverage_aliases_and_modern_ownership() {
        let db = store();
        let s = state();
        let obs = s.observed.clone();
        db.conn
            .execute_batch(
                "INSERT INTO codex_legacy_cursors VALUES
                    ('sessions/day/direct.jsonl', 200),
                    ('sessions/day/moved.jsonl', 200);",
            )
            .unwrap();
        let mut hist_covered = event(90, 100);
        hist_covered.source = "sessions/day/direct.jsonl".into();
        hist_covered.offset = 200;
        let mut hist_alias_boundary = event(100, 40);
        hist_alias_boundary.source = "archived_sessions/day/moved.jsonl".into();
        hist_alias_boundary.session = "moved-session".into();
        hist_alias_boundary.offset = 200;
        let mut hist_tail = event(95, 15);
        hist_tail.source = "sessions/day/direct.jsonl".into();
        hist_tail.offset = 250;
        let mut modern = event(115, 7);
        modern.source = "sessions/day/direct.jsonl".into();
        modern.offset = 100;
        db.save_account_scan(
            &[hist_covered, hist_alias_boundary, hist_tail, modern],
            &[],
            &s,
            &obs,
            &obs,
            at(120),
        )
        .unwrap();
        assert_eq!(
            db.conn
                .query_row("SELECT SUM(covered) FROM codex_events", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            2
        );
        assert_eq!(
            db.account_daily_for(
                "old",
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive()
            )
            .unwrap()[0]
                .2
                .input_tokens,
            15
        );
        assert_eq!(
            db.account_daily_for(
                "new",
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive()
            )
            .unwrap()[0]
                .2
                .input_tokens,
            7
        );
    }

    #[test]
    fn login_session_prefers_sid_and_falls_back_to_auth_time_only_when_valid() {
        use base64::Engine;
        for (claims, expected) in [
            (
                json!({"sid":"session-a","auth_time":123}),
                Some("sid:session-a"),
            ),
            (json!({"sid":"","auth_time":123}), Some("auth:123")),
            (json!({"sid":null,"auth_time":"123"}), None),
            (json!({"future":true}), None),
        ] {
            let token = format!(
                "header.{}.signature",
                base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(claims.to_string())
            );
            assert_eq!(
                login_session(&json!({"tokens":{"id_token":token}})).as_deref(),
                expected
            );
        }
    }

    #[test]
    fn multi_source_rebuild_handles_multiple_aliases_duplicates_and_mixed_obsolete_events() {
        let db = store();
        let s = state();
        let obs = s.observed.clone();

        // Source A was archived, now rebuilt as active: 1 surviving (replayed), 1 obsolete.
        let mut a_surviving = event(115, 10);
        a_surviving.source = "archived_sessions/day/a.jsonl".into();
        a_surviving.session = "sess-a".into();
        a_surviving.offset = 100;
        let mut a_obsolete = event(116, 20);
        a_obsolete.source = "archived_sessions/day/a.jsonl".into();
        a_obsolete.session = "sess-a".into();
        a_obsolete.offset = 200;

        // Source B was active, now rebuilt as archived: 1 shared with untouched source D, 1 obsolete.
        let mut b_shared = event(117, 30);
        b_shared.source = "sessions/day/b.jsonl".into();
        b_shared.session = "sess-b".into();
        b_shared.offset = 100;
        let mut d_shared_copy = b_shared.clone();
        d_shared_copy.source = "sessions/day/d-untouched.jsonl".into();
        let mut b_obsolete = event(118, 40);
        b_obsolete.source = "sessions/day/b.jsonl".into();
        b_obsolete.session = "sess-b".into();
        b_obsolete.offset = 200;

        // Source C has no archive alias: 1 obsolete, 1 newly added during rebuild.
        let mut c_obsolete = event(119, 50);
        c_obsolete.source = "sessions/day/c.jsonl".into();
        c_obsolete.session = "sess-c".into();
        c_obsolete.offset = 100;

        // Untouched source D also has its own independent event.
        let mut d_own = event(120, 60);
        d_own.source = "sessions/day/d-untouched.jsonl".into();
        d_own.session = "sess-d".into();
        d_own.offset = 100;

        db.save_account_events(
            &[
                a_surviving.clone(),
                a_obsolete,
                b_shared,
                d_shared_copy,
                b_obsolete,
                c_obsolete,
                d_own,
            ],
            &s,
            &obs,
            &obs,
            at(125),
        )
        .unwrap();

        let s = db.codex_attribution().unwrap().unwrap();
        let mut a_replayed = a_surviving;
        a_replayed.source = "sessions/day/a.jsonl".into();
        let mut c_new = event(126, 7);
        c_new.source = "sessions/day/c.jsonl".into();
        c_new.session = "sess-c".into();
        c_new.offset = 300;

        // Rebuild across multiple sources in one scan: two archive aliases (in opposite directions),
        // a normal source, a duplicate source entry, and a never-seen source with no prior links.
        let rebuilt = vec![
            "sessions/day/a.jsonl".into(),
            "archived_sessions/day/b.jsonl".into(),
            "sessions/day/c.jsonl".into(),
            "sessions/day/c.jsonl".into(),
            "sessions/day/empty-new.jsonl".into(),
        ];
        // Pass None/None so surviving events must retain original "new" ownership, while c_new
        // becomes UNKNOWN.
        db.save_account_scan(&[a_replayed, c_new], &rebuilt, &s, &None, &None, at(130))
            .unwrap();

        // Surviving "new" events: a_surviving (10) + b_shared via d (30) + d_own (60) = 100.
        let new_tokens: u64 = db
            .account_daily_for(
                "new",
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive(),
            )
            .unwrap()
            .iter()
            .map(|r| r.2.input_tokens)
            .sum();
        assert_eq!(new_tokens, 100);

        // Newly added c_new (7) attributed to UNKNOWN.
        let unknown_tokens: u64 = db
            .account_daily_for(
                UNKNOWN,
                at(0).with_timezone(&Local).date_naive(),
                at(200).with_timezone(&Local).date_naive(),
            )
            .unwrap()
            .iter()
            .map(|r| r.2.input_tokens)
            .sum();
        assert_eq!(unknown_tokens, 7);

        // Total events: a_surviving, b_shared, d_own, c_new = 4 (3 obsolete events removed).
        assert_eq!(
            db.conn
                .query_row("SELECT COUNT(*) FROM codex_events", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            4
        );
        // Old archive alias links must have been moved/deleted, leaving only active links:
        // sessions/day/a.jsonl -> a_surviving, sessions/day/c.jsonl -> c_new,
        // sessions/day/d-untouched.jsonl -> b_shared & d_own.
        assert_eq!(
            db.conn
                .query_row("SELECT COUNT(*) FROM codex_event_links", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            4
        );

        // Rebuilding sources that have no prior links (`previous.is_empty()`) keeps existing rows.
        let s = db.codex_attribution().unwrap().unwrap();
        db.save_account_scan(
            &[],
            &[
                "sessions/day/empty-new.jsonl".into(),
                "sessions/day/never-seen.jsonl".into(),
            ],
            &s,
            &None,
            &None,
            at(135),
        )
        .unwrap();
        assert_eq!(
            db.conn
                .query_row("SELECT COUNT(*) FROM codex_events", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            4
        );
        assert_eq!(
            db.codex_attribution().unwrap().unwrap().observed_at,
            at(135)
        );
    }
}
