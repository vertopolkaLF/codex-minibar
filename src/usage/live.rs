//! Ephemeral thread activity. No transcript text or activity state goes into the store.
mod claude;
mod cursor;
use crate::providers::registry::ProviderKind;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use chrono::{DateTime, Local, Utc};
use serde::Deserialize;

use super::{ProviderId, RolloutFilter, codex_home, projects};

/// A killed CLI can leave an unmatched start. Long silent tools and approval
/// prompts also age out, then reappear on the next sign of activity.
const IDLE: Duration = Duration::from_secs(600);
const REDISCOVER: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Source {
    pub provider: ProviderId,
    pub home: Option<PathBuf>,
    pub plan: Option<String>,
    /// Including disabled profiles: the default reader must not inherit their data.
    pub excluded_profiles: BTreeSet<PathBuf>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Session {
    pub id: String,
    pub title: Option<String>,
    pub started: DateTime<Utc>,
    pub project: Option<projects::Project>,
    pub model: Option<String>,
}

pub(crate) const DRIVERS: [ProviderKind; 4] = [
    ProviderKind::Codex,
    ProviderKind::Claude,
    ProviderKind::Antigravity,
    ProviderKind::Cursor,
];

pub(crate) type Snapshot = BTreeMap<ProviderId, Vec<Session>>;

#[derive(Default)]
pub(crate) struct Scanner {
    files: BTreeMap<PathBuf, Tail<Log>>,
    claude: claude::Reader,
    cursor: cursor::Reader,
    discovery: Option<Instant>,
    names: BTreeMap<ProviderId, ThreadIndex>,
}

impl Scanner {
    /// Scan directory metadata on open and occasionally thereafter to catch
    /// resumed threads in old date folders. Between passes only visit today's
    /// folders and files touched in the idle window, reading appended lines.
    pub fn scan(&mut self, sources: &[Source]) -> Snapshot {
        let full = self.discovery.is_none_or(|at| at.elapsed() >= REDISCOVER);
        if full {
            self.discovery = Some(Instant::now());
        }
        let mut homes = BTreeMap::new();
        let mut roots = BTreeMap::<_, Vec<_>>::new();
        for source in sources
            .iter()
            .filter(|s| s.provider.kind() == ProviderKind::Codex)
        {
            let home = source.home.clone().unwrap_or_else(codex_home);
            if let Ok(dir) = home.join("sessions").canonicalize() {
                homes.insert(source.provider, home);
                roots
                    .entry(dir)
                    .or_default()
                    .push((source.provider, source.plan.clone()));
            }
        }
        let now = SystemTime::now();
        let mut found = BTreeMap::new();
        let mut snapshot = Snapshot::new();
        for (root, peers) in roots {
            let mut paths = BTreeSet::new();
            if full {
                discover(&root, now, &mut paths);
            } else {
                let local = Local::now().date_naive();
                let utc = Utc::now().date_naive();
                for date in std::iter::once(local).chain((local != utc).then_some(utc)) {
                    discover(
                        &root.join(date.format("%Y/%m/%d").to_string()),
                        now,
                        &mut paths,
                    );
                }
                paths.extend(
                    self.files
                        .keys()
                        .filter(|path| path.starts_with(&root))
                        .cloned(),
                );
            }
            let filters: Vec<_> = peers
                .iter()
                .map(|(id, _)| (*id, RolloutFilter::partition(*id, &peers)))
                .collect();
            let mut turns = HashSet::new();
            let mut threads = HashSet::new();
            for path in paths {
                let Ok(meta) = path.metadata() else { continue };
                if !recent(&meta, now) {
                    continue;
                }
                let mut tail = self.files.remove(&path).unwrap_or_default();
                if tail.update(&path, &meta, Log::ingest).is_err() {
                    continue;
                }
                let log = &tail.state;
                if let (Some(turn), Some(started)) = (&log.turn, log.started)
                    && log.last_event.is_some_and(|at| fresh(at, now))
                    && turns.insert(turn.clone())
                    && threads.insert(log.id.as_ref().unwrap_or(turn).clone())
                    && let Some((id, _)) =
                        filters.iter().find(|(_, f)| f.accepts(log.plan.as_deref()))
                {
                    snapshot.entry(*id).or_default().push(Session {
                        id: log.id.as_ref().unwrap_or(turn).clone(),
                        title: log.nickname.clone(),
                        started,
                        project: projects::resolve(&log.cwd),
                        model: log.model.clone(),
                    });
                }
                found.insert(path, tail);
            }
        }
        for (id, sessions) in &mut snapshot {
            let index = self.names.entry(*id).or_default();
            index.refresh(&homes[id].join("session_index.jsonl"));
            for session in sessions {
                if let Some(name) = index.names.get(&session.id) {
                    session.title = Some(name.clone());
                }
            }
        }
        Self::prune_cached_prefixes(&mut self.names, &snapshot, MAX_TOTAL_CACHED_INDEX_BYTES);
        self.files = found;
        self.claude.scan(sources, now, &mut snapshot);
        if let Some(source) = sources
            .iter()
            .find(|s| s.provider.kind() == ProviderKind::Cursor)
        {
            self.cursor.scan(source, now, full, &mut snapshot);
        }
        let mut seen = HashSet::new();
        for source in sources
            .iter()
            .filter(|s| s.provider.kind() == ProviderKind::Antigravity)
        {
            if source.home.is_none() && !source.provider.is_primary() {
                continue;
            }
            for row in crate::providers::antigravity::live_sessions(
                source.home.as_deref(),
                &source.excluded_profiles,
                now,
            ) {
                if seen.insert(row.id.clone()) {
                    snapshot.entry(source.provider).or_default().push(row);
                }
            }
        }
        snapshot
    }

    fn prune_cached_prefixes(
        indexes: &mut BTreeMap<ProviderId, ThreadIndex>,
        active_codex: &Snapshot,
        max_total_bytes: usize,
    ) {
        let mut retained = 0usize;
        for (id, index) in indexes.iter_mut() {
            if !active_codex.contains_key(id) {
                index.cached_prefix = None;
                continue;
            }
            if let Some(prefix) = index.cached_prefix.as_ref() {
                if retained.saturating_add(prefix.len()) <= max_total_bytes {
                    retained += prefix.len();
                } else {
                    index.cached_prefix = None;
                }
            }
        }
    }
}

/// Maximum `session_index.jsonl` size cached for exact-prefix incremental refreshes.
/// Covers thousands of Codex thread renames while bounding steady-state memory per
/// active Codex home; larger files fall back to streaming without keeping a buffer.
const MAX_CACHED_INDEX_BYTES: usize = 1024 * 1024;
/// Aggregate cap on retained `cached_prefix` bytes across concurrently active Codex profiles.
const MAX_TOTAL_CACHED_INDEX_BYTES: usize = 8 * 1024 * 1024;

/// Codex appends renames here. Use only explicit names and subagent nicknames.
/// In particular the SQLite "title" column can contain the entire first prompt.
#[derive(Default)]
struct ThreadIndex {
    stamp: Option<(u64, SystemTime)>,
    names: BTreeMap<String, String>,
    /// Exact UTF-8 bytes of the last cached file when `<= MAX_CACHED_INDEX_BYTES`
    /// and newline-terminated so appended bytes start on a clean line boundary.
    cached_prefix: Option<Vec<u8>>,
}

impl ThreadIndex {
    fn refresh(&mut self, path: &Path) {
        self.refresh_with_limit(path, MAX_CACHED_INDEX_BYTES);
    }

    fn refresh_with_limit(&mut self, path: &Path, max_cached_bytes: usize) {
        let Ok(meta) = path.metadata() else {
            *self = Self::default();
            return;
        };
        let stamp = meta.modified().ok().map(|at| (meta.len(), at));
        if stamp.is_some() && self.stamp == stamp {
            return;
        }
        let Ok(file) = File::open(path) else {
            return;
        };
        let (file_len, stamp) = match file.metadata() {
            Ok(open_meta) => (
                open_meta.len(),
                open_meta.modified().ok().map(|at| (open_meta.len(), at)),
            ),
            Err(_) => (meta.len(), stamp),
        };
        if stamp.is_some() && self.stamp == stamp {
            return;
        }

        if file_len > max_cached_bytes as u64 {
            let Some(names) = Self::parse_streaming(BufReader::new(file)) else {
                return;
            };
            self.names = names;
            self.stamp = stamp;
            self.cached_prefix = None;
            return;
        }

        // Leave spare capacity so `read_to_end` observes EOF without doubling the buffer.
        let mut bytes = Vec::with_capacity((file_len as usize).saturating_add(64));
        if (&file)
            .take((max_cached_bytes as u64).saturating_add(1))
            .read_to_end(&mut bytes)
            .is_err()
        {
            return;
        }

        if bytes.len() > max_cached_bytes {
            let Some(names) =
                Self::parse_streaming(BufReader::new(io::Cursor::new(bytes).chain(file)))
            else {
                return;
            };
            self.names = names;
            self.stamp = stamp;
            self.cached_prefix = None;
            return;
        }

        if let Some(prefix) = self.cached_prefix.as_deref()
            && bytes.starts_with(prefix)
        {
            let Ok(suffix) = std::str::from_utf8(&bytes[prefix.len()..]) else {
                return;
            };
            Self::apply_str(&mut self.names, suffix);
            self.stamp = stamp;
            self.cached_prefix = Self::cache_prefix(bytes);
            return;
        }

        let Ok(text) = std::str::from_utf8(&bytes) else {
            return;
        };
        let mut names = BTreeMap::new();
        Self::apply_str(&mut names, text);
        self.names = names;
        self.stamp = stamp;
        self.cached_prefix = Self::cache_prefix(bytes);
    }

    fn cache_prefix(mut bytes: Vec<u8>) -> Option<Vec<u8>> {
        if !bytes.ends_with(b"\n") {
            return None;
        }
        if bytes.capacity() > bytes.len().saturating_add(4096) {
            bytes.shrink_to_fit();
        }
        Some(bytes)
    }

    fn apply_str(names: &mut BTreeMap<String, String>, text: &str) {
        for line in text.lines() {
            Self::apply_line(names, line);
        }
    }

    fn parse_streaming(mut reader: impl BufRead) -> Option<BTreeMap<String, String>> {
        let mut names = BTreeMap::new();
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) => return Some(names),
                Ok(_) => Self::apply_line(&mut names, &line),
                Err(_) => return None,
            }
        }
    }

    fn apply_line(names: &mut BTreeMap<String, String>, line: &str) {
        #[derive(Deserialize)]
        struct Entry {
            id: String,
            thread_name: String,
        }
        if let Ok(entry) = serde_json::from_str::<Entry>(line) {
            if let Some(name) = thread_name(entry.thread_name) {
                names.insert(entry.id, name);
            } else {
                names.remove(&entry.id);
            }
        }
    }
}

pub(crate) fn thread_name(name: String) -> Option<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    (!name.is_empty()).then(|| name.chars().take(160).collect())
}

fn recent(meta: &fs::Metadata, now: SystemTime) -> bool {
    meta.modified()
        .is_ok_and(|at| now.duration_since(at).unwrap_or_default() < IDLE)
}

/// Do not convert provider timestamps to SystemTime. Antigravity may supply
/// year 1 while creating a conversation, before the Windows FILETIME epoch.
pub(crate) fn fresh(at: DateTime<Utc>, now: SystemTime) -> bool {
    let age = DateTime::<Utc>::from(now).signed_duration_since(at);
    age >= chrono::Duration::seconds(-30) && age.to_std().unwrap_or_default() < IDLE
}

fn discover(dir: &Path, now: SystemTime, paths: &mut BTreeSet<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            discover(&entry.path(), now, paths);
        } else if kind.is_file()
            && entry.path().extension().is_some_and(|ext| ext == "jsonl")
            && entry.metadata().is_ok_and(|meta| recent(&meta, now))
        {
            paths.insert(entry.path());
        }
    }
}

#[derive(Default)]
struct Tail<T> {
    state: T,
    offset: u64,
    stamp: Option<(u64, SystemTime)>,
    identity: Option<String>,
}

#[derive(Default)]
struct Log {
    fork_created: Option<i64>,
    has_header: bool,
    id: Option<String>,
    nickname: Option<String>,
    started: Option<DateTime<Utc>>,
    cwd: String,
    turn: Option<String>,
    model: Option<String>,
    plan: Option<String>,
    last_event: Option<DateTime<Utc>>,
}

impl<T: Default> Tail<T> {
    fn update(
        &mut self,
        path: &Path,
        meta: &fs::Metadata,
        ingest: fn(&mut T, &str),
    ) -> io::Result<()> {
        let stamp = (meta.len(), meta.modified()?);
        let identity = super::session_file_identity(meta);
        if identity != self.identity {
            *self = Self::default();
        }
        if let Some(old) = self.stamp {
            if stamp == old {
                return Ok(());
            }
            if stamp.0 <= old.0 {
                *self = Self::default();
            }
        }
        let mut reader = BufReader::new(File::open(path)?);
        reader.seek(SeekFrom::Start(self.offset))?;
        let mut line = Vec::new();
        while self.offset < stamp.0 {
            line.clear();
            let bytes = reader.read_until(b'\n', &mut line)?;
            if !line.ends_with(b"\n") {
                break;
            }
            self.offset += bytes as u64;
            if let Ok(line) = std::str::from_utf8(&line) {
                ingest(&mut self.state, line);
            }
        }
        self.identity = identity;
        self.stamp = Some(stamp);
        Ok(())
    }
}

impl Log {
    fn ingest(&mut self, line: &str) {
        // Large tool outputs account for most of a rollout. Skip them from
        // their envelope before looking for markers anywhere in the record.
        let prefix = &line[..line.floor_char_boundary(160)];
        if prefix.contains(r#""type":"response_item""#)
            || prefix.contains(r#""type":"item_completed""#)
        {
            return;
        }
        if ![
            "\"task_started\"",
            "\"task_complete\"",
            "\"turn_aborted\"",
            "\"turn_context\"",
            "\"session_meta\"",
            "\"token_count\"",
        ]
        .iter()
        .any(|key| line.contains(key))
        {
            return;
        }
        let Ok(event) = serde_json::from_str::<Event>(line) else {
            return;
        };
        let p = event.payload;
        match (event.kind.as_str(), p.kind.as_deref()) {
            ("session_meta", _) if !self.has_header => {
                self.has_header = true;
                self.id = p.id.or(p.session_id);
                self.nickname = p.agent_nickname.and_then(thread_name);
                if p.forked_from_id.is_some()
                    || p.parent_thread_id.is_some()
                    || p.source
                        .as_ref()
                        .and_then(|source| {
                            source.pointer("/subagent/thread_spawn/parent_thread_id")
                        })
                        .is_some_and(serde_json::Value::is_string)
                {
                    self.fork_created = Some(event.timestamp.timestamp());
                }
                self.cwd = projects::normalize_cwd(p.cwd.as_deref().unwrap_or_default());
            }
            ("event_msg", Some("task_started")) => {
                // Forks replay parent events with new envelope timestamps but
                // keep the original started_at. Don't resurrect the parent.
                if p.started_at
                    .zip(self.fork_created)
                    .is_some_and(|(at, created)| at < created)
                {
                    return;
                }
                self.turn = p.turn_id;
                self.started = Some(event.timestamp);
                self.model = None;
                self.plan = None;
                self.last_event = Some(event.timestamp);
            }
            ("event_msg", Some("task_complete" | "turn_aborted")) if self.matches(&p) => {
                self.turn = None
            }
            ("turn_context", _) if self.matches(&p) => {
                if let Some(cwd) = p.cwd {
                    self.cwd = projects::normalize_cwd(&cwd);
                }
                self.model = p.model;
                self.last_event = Some(event.timestamp);
            }
            ("event_msg", Some("token_count")) if self.matches(&p) => {
                if let Some(plan) = p.rate_limits.and_then(|limits| limits.plan_type) {
                    self.plan = Some(plan);
                }
                self.last_event = Some(event.timestamp);
            }
            _ => {}
        }
    }

    fn matches(&self, payload: &Payload) -> bool {
        self.turn.is_some() && (payload.turn_id.is_none() || payload.turn_id == self.turn)
    }
}

// Deserialize only the metadata needed by the indicator.
#[derive(Deserialize)]
struct Event {
    timestamp: DateTime<Utc>,
    #[serde(rename = "type")]
    kind: String,
    payload: Payload,
}

#[derive(Deserialize)]
struct Payload {
    #[serde(rename = "type")]
    kind: Option<String>,
    turn_id: Option<String>,
    id: Option<String>,
    session_id: Option<String>,
    agent_nickname: Option<String>,
    started_at: Option<i64>,
    forked_from_id: Option<String>,
    parent_thread_id: Option<String>,
    source: Option<serde_json::Value>,
    cwd: Option<String>,
    model: Option<String>,
    rate_limits: Option<Limits>,
}

#[derive(Deserialize)]
struct Limits {
    plan_type: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::registry::ProviderKind;
    use serde_json::json;
    use std::io::Write;

    const MAIN: ProviderId = ProviderId::primary(ProviderKind::Codex);

    fn source(home: &Path) -> Source {
        Source {
            provider: MAIN,
            home: Some(home.to_path_buf()),
            plan: Some("plus".into()),
            excluded_profiles: BTreeSet::new(),
        }
    }

    fn event(kind: &str, turn: &str) -> String {
        format!(
            "{}\n",
            json!({"timestamp": Utc::now(), "type":"event_msg","payload":{"type":kind,"turn_id":turn}})
        )
    }

    fn setup() -> (tempfile::TempDir, PathBuf, [Source; 1]) {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("sessions/2025/10/01");
        fs::create_dir_all(&dir).unwrap();
        let sources = [source(temp.path())];
        (temp, dir.join("resumed.jsonl"), sources)
    }

    #[test]
    fn names_follow_the_local_index_without_reading_messages() {
        let (temp, path, sources) = setup();
        let mut scanner = Scanner::default();
        let header = json!({"timestamp":Utc::now(),"type":"session_meta",
            "payload":{"id":"thread-1","agent_nickname":"Scout","cwd":"app"}});
        let start_at = Utc::now() - chrono::Duration::minutes(2);
        let start = json!({"type":"event_msg","timestamp":start_at,
            "payload":{"type":"task_started","turn_id":"turn-1"}});
        fs::write(&path, format!("{header}\n{start}\n")).unwrap();
        let first = scanner.scan(&sources);
        let row = &first[&MAIN][0];
        assert_eq!(row.title.as_deref(), Some("Scout"));
        assert_eq!(row.id, "thread-1");
        assert_eq!(row.started, start_at);
        let index = temp.path().join("session_index.jsonl");
        let mut file = File::create(&index).unwrap();
        writeln!(
            file,
            "{}",
            json!({"id":"thread-1","thread_name":"  Run\n tests "})
        )
        .unwrap();
        assert_eq!(
            scanner.scan(&sources)[&MAIN][0].title.as_deref(),
            Some("Run tests")
        );
        writeln!(file, "{}", json!({"id":"thread-1","thread_name":"Renamed"})).unwrap();
        writeln!(
            file,
            "{}",
            json!({"id":"thread-2","thread_name":"Unrelated"})
        )
        .unwrap();
        assert_eq!(
            scanner.scan(&sources)[&MAIN][0].title.as_deref(),
            Some("Renamed")
        );
    }

    #[test]
    fn resumed_turn_handles_partial_writes_late_completion_and_abort() {
        let (_temp, path, sources) = setup();
        let mut scanner = Scanner::default();
        let mut file = File::create(path).unwrap();
        let start = event("task_started", "new");
        let context = json!({"timestamp":Utc::now(),"type":"turn_context","payload":{"turn_id":"new","cwd":"app","model":"model-a"}});
        write!(file, "{}{}{}", event("task_started", "old"), start, context).unwrap();
        let rows = scanner.scan(&sources);
        assert_eq!(rows[&MAIN].len(), 1);
        assert_eq!(rows[&MAIN][0].model, None);
        writeln!(file, "\n{}", event("task_complete", "old")).unwrap();
        let rows = scanner.scan(&sources);
        assert_eq!(rows[&MAIN][0].model.as_deref(), Some("model-a"));
        assert_eq!(rows[&MAIN][0].project.as_ref().unwrap().name, "app");
        write!(file, "{}", event("turn_aborted", "new")).unwrap();
        assert!(scanner.scan(&sources).is_empty());
        write!(file, "{}{}", start, event("task_complete", "new")).unwrap();
        assert!(scanner.scan(&sources).is_empty());
    }

    #[test]
    fn copied_fork_history_and_stale_starts_are_not_live() {
        let (_temp, path, sources) = setup();
        let now = Utc::now();
        let meta = json!({"timestamp":now,"type":"session_meta","payload":{"cwd":"app","forked_from_id":"parent"}});
        let copy = json!({"timestamp":now,"type":"event_msg","payload":{"turn_id":"copied","type":"task_started","started_at":now.timestamp()-60}});
        fs::write(&path, format!("{meta}\n{copy}\n")).unwrap();
        let mut scanner = Scanner::default();
        assert!(scanner.scan(&sources).is_empty());
        let nested = json!({"timestamp":now,"type":"session_meta","payload":{"source":{"subagent":{"thread_spawn":{"parent_thread_id":"parent"}}}}});
        fs::write(&path, format!("{nested}\n{copy}\n")).unwrap();
        assert!(Scanner::default().scan(&sources).is_empty());
        let stale = json!({"timestamp":now-chrono::Duration::hours(2),"type":"event_msg","payload":{"type":"task_started","turn_id":"stale"}});
        fs::write(&path, format!("{stale}\n")).unwrap();
        assert!(scanner.scan(&sources).is_empty());
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        write!(file, "{}", event("token_count", "stale")).unwrap();
        assert_eq!(scanner.scan(&sources)[&MAIN].len(), 1);
        drop(file);
        fs::remove_file(path).unwrap();
        assert!(scanner.scan(&sources).is_empty());
    }

    #[test]
    fn shared_home_assigns_each_turn_once_and_keeps_concurrent_sessions() {
        let (_temp, path, [main]) = setup();
        let second = ProviderId::new(ProviderKind::Codex, "codex-live-test");
        let sources = [
            Source {
                provider: second,
                plan: Some("pro".into()),
                ..main.clone()
            },
            main,
        ];
        let pro = json!({"timestamp":Utc::now(),"type":"event_msg","payload":{"type":"token_count","rate_limits":{"plan_type":"pro"}}});
        fs::write(&path, format!("{}{pro}\n", event("task_started", "one"))).unwrap();
        fs::copy(&path, path.with_file_name("mirror.jsonl")).unwrap();
        for id in ["two", "three"] {
            fs::write(
                path.with_file_name(format!("{id}.jsonl")),
                event("task_started", id),
            )
            .unwrap();
        }
        let rows = Scanner::default().scan(&sources);
        assert_eq!(rows[&second].len(), 1);
        assert_eq!(rows[&MAIN].len(), 2);
    }

    #[test]
    fn invalid_provider_times_never_enter_the_windows_clock() {
        let now = SystemTime::now();
        assert!(!fresh(
            DateTime::parse_from_rfc3339("0001-01-01T00:00:00Z")
                .unwrap()
                .to_utc(),
            now
        ));
        assert!(!fresh(DateTime::<Utc>::MAX_UTC, now));
        assert!(!fresh(DateTime::<Utc>::MIN_UTC, now));
        assert!(fresh(DateTime::from(now), now));
    }

    #[test]
    fn all_drivers_keep_their_own_threads_even_when_ids_match() {
        let (home, path, _) = setup();
        let now = Utc::now();
        let header =
            json!({"type":"session_meta","timestamp":now,"payload":{"id":"shared","cwd":"first"}});
        fs::write(path, format!("{header}\n{}", event("task_started", "t"))).unwrap();
        let dir = home.path().join("projects/second");
        fs::create_dir_all(&dir).unwrap();
        let user = json!({"type":"user","timestamp":now,"sessionId":"shared","cwd":"second"});
        fs::write(dir.join("shared.jsonl"), format!("{user}\n")).unwrap();
        let agy = home.path().join("antigravity-acp");
        fs::create_dir_all(&agy).unwrap();
        let db = rusqlite::Connection::open(agy.join("conversation_summaries.db")).unwrap();
        db.execute_batch("CREATE TABLE conversation_summaries(conversation_id TEXT, title TEXT, agent_name TEXT,
            workspace_uris TEXT, last_user_input_time TEXT, last_modified_time TEXT, status TEXT, killed NUMERIC)").unwrap();
        db.execute("INSERT INTO conversation_summaries VALUES ('shared','title',NULL,'[\"third\"]',NULL,?1,'CASCADE_RUN_STATUS_RUNNING',0)",[now.to_rfc3339()]).unwrap();
        let _cursor = cursor::fixture(home.path(), now);
        let inputs = DRIVERS.map(|kind| Source {
            provider: ProviderId::primary(kind),
            ..source(home.path())
        });
        for mask in 0..(1 << DRIVERS.len()) {
            let enabled = inputs
                .iter()
                .enumerate()
                .filter(|(i, _)| (1 << i) & mask != 0)
                .map(|(_, s)| s.clone())
                .collect::<Vec<_>>();
            let rows = Scanner::default().scan(&enabled);
            assert_eq!(rows.len(), enabled.len());
            for (input, name) in inputs.iter().zip(["first", "second", "third", "fourth"]) {
                if !enabled.contains(input) {
                    assert!(!rows.contains_key(&input.provider));
                    continue;
                }
                let sessions = &rows[&input.provider];
                assert_eq!(sessions.len(), 1);
                assert_eq!(sessions[0].id, "shared");
                assert_eq!(sessions[0].project.as_ref().unwrap().name, name);
            }
        }
    }

    #[test]
    fn thread_index_incremental_append_rename_and_clear() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("session_index.jsonl");
        let mut index = ThreadIndex::default();

        let line1 = format!("{}\n", json!({"id": "t1", "thread_name": "Initial"}));
        let line2 = format!("{}\n", json!({"id": "t2", "thread_name": "Second"}));
        fs::write(&path, format!("{line1}{line2}")).unwrap();

        index.refresh(&path);
        assert_eq!(index.names.get("t1").map(String::as_str), Some("Initial"));
        assert_eq!(index.names.get("t2").map(String::as_str), Some("Second"));
        assert_eq!(
            index.cached_prefix.as_deref(),
            Some(format!("{line1}{line2}").as_bytes())
        );

        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "{}", json!({"id": "t1", "thread_name": "Renamed"})).unwrap();
        writeln!(
            file,
            "{}",
            json!({"id": "t3", "thread_name": "  Added\n  title  "})
        )
        .unwrap();
        drop(file);

        index.refresh(&path);
        assert_eq!(index.names.get("t1").map(String::as_str), Some("Renamed"));
        assert_eq!(index.names.get("t2").map(String::as_str), Some("Second"));
        assert_eq!(
            index.names.get("t3").map(String::as_str),
            Some("Added title")
        );
        assert!(index.cached_prefix.is_some());

        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "{}", json!({"id": "t2", "thread_name": "  \t\n "})).unwrap();
        writeln!(file, "{}", json!({"id": "t3", "thread_name": ""})).unwrap();
        drop(file);

        index.refresh(&path);
        assert_eq!(index.names.get("t1").map(String::as_str), Some("Renamed"));
        assert!(!index.names.contains_key("t2"));
        assert!(!index.names.contains_key("t3"));
        assert!(index.cached_prefix.is_some());

        fs::remove_file(&path).unwrap();
        index.refresh(&path);
        assert!(index.names.is_empty());
        assert!(index.stamp.is_none());
        assert!(index.cached_prefix.is_none());
    }

    #[test]
    fn thread_index_invalid_tail_and_rewrite_are_atomic() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("session_index.jsonl");
        let mut index = ThreadIndex::default();

        let initial = format!("{}\n", json!({"id": "t1", "thread_name": "Stable"}));
        fs::write(&path, &initial).unwrap();
        index.refresh(&path);
        let original_stamp = index.stamp;
        assert_eq!(index.names.get("t1").map(String::as_str), Some("Stable"));
        assert_eq!(index.cached_prefix.as_deref(), Some(initial.as_bytes()));

        // Appending a valid line followed by invalid UTF-8 must leave state untouched.
        let mut invalid_append = initial.as_bytes().to_vec();
        invalid_append.extend_from_slice(
            format!("{}\n", json!({"id": "t2", "thread_name": "Leak"})).as_bytes(),
        );
        invalid_append.extend_from_slice(&[0xff, 0xfe, b'\n']);
        fs::write(&path, &invalid_append).unwrap();

        index.refresh(&path);
        assert_eq!(index.names.len(), 1);
        assert_eq!(index.names.get("t1").map(String::as_str), Some("Stable"));
        assert_eq!(index.stamp, original_stamp);
        assert_eq!(index.cached_prefix.as_deref(), Some(initial.as_bytes()));

        // Rewriting the whole file with invalid UTF-8 must also leave state untouched.
        let mut invalid_rewrite =
            format!("{}\n", json!({"id": "t3", "thread_name": "Replaced"})).into_bytes();
        invalid_rewrite.push(0xff);
        fs::write(&path, &invalid_rewrite).unwrap();

        index.refresh(&path);
        assert_eq!(index.names.len(), 1);
        assert_eq!(index.names.get("t1").map(String::as_str), Some("Stable"));
        assert_eq!(index.stamp, original_stamp);
        assert_eq!(index.cached_prefix.as_deref(), Some(initial.as_bytes()));

        // Once valid UTF-8 returns, malformed JSON lines are skipped without blocking updates.
        let recovered = format!(
            "{}\nnot-json-at-all\n{}\n",
            json!({"id": "t1", "thread_name": "Recovered"}),
            json!({"id": "t4", "thread_name": "AfterMalformed"})
        );
        fs::write(&path, &recovered).unwrap();

        index.refresh(&path);
        assert_eq!(index.names.get("t1").map(String::as_str), Some("Recovered"));
        assert_eq!(
            index.names.get("t4").map(String::as_str),
            Some("AfterMalformed")
        );
        assert_eq!(index.cached_prefix.as_deref(), Some(recovered.as_bytes()));
    }

    #[test]
    fn thread_index_nonterminated_json_then_append() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("session_index.jsonl");
        let mut index = ThreadIndex::default();

        // Final JSON without trailing newline is accepted, and must not be cached as a prefix.
        let nonterminated = json!({"id": "t1", "thread_name": "NoNewline"}).to_string();
        fs::write(&path, &nonterminated).unwrap();

        index.refresh(&path);
        assert_eq!(index.names.get("t1").map(String::as_str), Some("NoNewline"));
        assert!(index.cached_prefix.is_none());

        // Appending a newline and another entry parses both and caches the newline-terminated file.
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "\n{}", json!({"id": "t2", "thread_name": "Second"})).unwrap();
        drop(file);

        index.refresh(&path);
        assert_eq!(index.names.get("t1").map(String::as_str), Some("NoNewline"));
        assert_eq!(index.names.get("t2").map(String::as_str), Some("Second"));
        assert!(index.cached_prefix.is_some());

        // Appending a valid non-terminated line applies it and drops the cached prefix so
        // trailing bytes on the same line trigger a full reparse.
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        write!(file, "{}", json!({"id": "t3", "thread_name": "Temporary"})).unwrap();
        drop(file);

        index.refresh(&path);
        assert_eq!(index.names.get("t3").map(String::as_str), Some("Temporary"));
        assert!(index.cached_prefix.is_none());

        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, " trailing-junk").unwrap();
        drop(file);

        index.refresh(&path);
        assert_eq!(index.names.get("t1").map(String::as_str), Some("NoNewline"));
        assert_eq!(index.names.get("t2").map(String::as_str), Some("Second"));
        assert!(!index.names.contains_key("t3"));
        assert!(index.cached_prefix.is_some());

        // Appending a split/partial JSON line then completing it later recovers on full reparse.
        let full_t4 = format!("{}\n", json!({"id": "t4", "thread_name": "Completed"}));
        let split = full_t4.len() / 2;
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(&full_t4.as_bytes()[..split]).unwrap();
        drop(file);

        index.refresh(&path);
        assert!(!index.names.contains_key("t4"));
        assert!(index.cached_prefix.is_none());

        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(&full_t4.as_bytes()[split..]).unwrap();
        drop(file);

        index.refresh(&path);
        assert_eq!(index.names.get("t4").map(String::as_str), Some("Completed"));
        assert!(index.cached_prefix.is_some());
    }

    #[test]
    fn thread_index_handles_shrink_and_larger_replacement() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("session_index.jsonl");
        let mut index = ThreadIndex::default();

        let initial = format!(
            "{}\n{}\n",
            json!({"id": "t1", "thread_name": "First"}),
            json!({"id": "t2", "thread_name": "Second"})
        );
        fs::write(&path, &initial).unwrap();
        index.refresh(&path);
        assert_eq!(index.names.get("t1").map(String::as_str), Some("First"));
        assert_eq!(index.names.get("t2").map(String::as_str), Some("Second"));
        assert!(index.cached_prefix.is_some());

        // Larger replacement that rewrites earlier lines and drops `t2`.
        let larger = format!(
            "{}\n{}\n",
            json!({"id": "t1", "thread_name": "Completely rewritten first title"}),
            json!({"id": "t3", "thread_name": "Brand new third thread entry"})
        );
        assert!(larger.len() > initial.len());
        fs::write(&path, &larger).unwrap();

        index.refresh(&path);
        assert_eq!(
            index.names.get("t1").map(String::as_str),
            Some("Completely rewritten first title")
        );
        assert!(!index.names.contains_key("t2"));
        assert_eq!(
            index.names.get("t3").map(String::as_str),
            Some("Brand new third thread entry")
        );
        assert_eq!(index.cached_prefix.as_deref(), Some(larger.as_bytes()));

        // Shrink to a smaller file containing only `t3`.
        let shrunk = format!("{}\n", json!({"id": "t3", "thread_name": "Short"}));
        assert!(shrunk.len() < larger.len());
        fs::write(&path, &shrunk).unwrap();

        index.refresh(&path);
        assert_eq!(index.names.len(), 1);
        assert_eq!(index.names.get("t3").map(String::as_str), Some("Short"));
        assert_eq!(index.cached_prefix.as_deref(), Some(shrunk.as_bytes()));

        // Same-size replacement with a bumped modification time.
        let same_size = format!("{}\n", json!({"id": "t3", "thread_name": "Brief"}));
        assert_eq!(same_size.len(), shrunk.len());
        fs::write(&path, &same_size).unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(SystemTime::now() + Duration::from_secs(5))
            .unwrap();

        index.refresh(&path);
        assert_eq!(index.names.get("t3").map(String::as_str), Some("Brief"));
        assert_eq!(index.cached_prefix.as_deref(), Some(same_size.as_bytes()));
    }

    #[test]
    fn thread_index_large_cap_streams_and_drops_cache() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("session_index.jsonl");
        let mut index = ThreadIndex::default();
        let cap = 160;

        let small = format!("{}\n", json!({"id": "t1", "thread_name": "Cached"}));
        assert!(small.len() <= cap);
        fs::write(&path, &small).unwrap();
        index.refresh_with_limit(&path, cap);
        assert_eq!(index.names.get("t1").map(String::as_str), Some("Cached"));
        assert!(index.cached_prefix.is_some());

        // Growing past the cap switches to streaming and drops the cached buffer.
        let mut oversized = small.clone();
        for i in 0..8 {
            oversized.push_str(&format!(
                "{}\n",
                json!({"id": format!("extra-{i}"), "thread_name": format!("Name {i}")})
            ));
        }
        oversized.push_str(&json!({"id": "t1", "thread_name": "StreamedNoNewline"}).to_string());
        assert!(oversized.len() > cap);
        fs::write(&path, &oversized).unwrap();

        index.refresh_with_limit(&path, cap);
        assert_eq!(
            index.names.get("t1").map(String::as_str),
            Some("StreamedNoNewline")
        );
        assert_eq!(
            index.names.get("extra-7").map(String::as_str),
            Some("Name 7")
        );
        assert!(index.cached_prefix.is_none());

        // Invalid UTF-8 in an oversized file keeps the previous state atomically.
        let oversized_stamp = index.stamp;
        let mut invalid_oversized = oversized.as_bytes().to_vec();
        invalid_oversized.extend_from_slice(b"\n");
        invalid_oversized.push(0xff);
        fs::write(&path, &invalid_oversized).unwrap();

        index.refresh_with_limit(&path, cap);
        assert_eq!(
            index.names.get("t1").map(String::as_str),
            Some("StreamedNoNewline")
        );
        assert_eq!(index.stamp, oversized_stamp);
        assert!(index.cached_prefix.is_none());

        // Shrinking back within the cap resumes prefix caching.
        let back_to_small = format!("{}\n", json!({"id": "t1", "thread_name": "SmallAgain"}));
        fs::write(&path, &back_to_small).unwrap();
        index.refresh_with_limit(&path, cap);
        assert_eq!(
            index.names.get("t1").map(String::as_str),
            Some("SmallAgain")
        );
        assert_eq!(index.names.len(), 1);
        assert_eq!(
            index.cached_prefix.as_deref(),
            Some(back_to_small.as_bytes())
        );

        // Also exercise the real production cap (> MAX_CACHED_INDEX_BYTES).
        let mut real_large = String::with_capacity(MAX_CACHED_INDEX_BYTES + 4096);
        let mut i = 0usize;
        while real_large.len() <= MAX_CACHED_INDEX_BYTES {
            real_large.push_str(&format!(
                "{{\"id\":\"id-{i:06}\",\"thread_name\":\"Session entry {i:06} with padding text\"}}\n"
            ));
            i += 1;
        }
        real_large.push_str("{\"id\":\"id-000000\",\"thread_name\":\"Final real cap rename\"}\n");
        fs::write(&path, &real_large).unwrap();
        index.refresh(&path);
        assert_eq!(
            index.names.get("id-000000").map(String::as_str),
            Some("Final real cap rename")
        );
        assert!(index.cached_prefix.is_none());
    }

    #[test]
    fn scanner_releases_cached_prefix_when_inactive_and_reparses_on_append() {
        let (temp, path, sources) = setup();
        let mut scanner = Scanner::default();
        let header = json!({"timestamp": Utc::now(), "type": "session_meta",
            "payload": {"id": "thread-1", "cwd": "app"}});
        fs::write(&path, format!("{header}\n{}", event("task_started", "t1"))).unwrap();

        let index_path = temp.path().join("session_index.jsonl");
        let initial = format!("{}\n", json!({"id": "thread-1", "thread_name": "Initial"}));
        fs::write(&index_path, &initial).unwrap();

        let first = scanner.scan(&sources);
        assert_eq!(first[&MAIN][0].title.as_deref(), Some("Initial"));
        let saved_stamp = scanner.names[&MAIN].stamp;
        assert!(saved_stamp.is_some());
        assert_eq!(
            scanner.names[&MAIN].cached_prefix.as_deref(),
            Some(initial.as_bytes())
        );

        // Ending the turn makes this profile inactive: cached_prefix is dropped while
        // names and stamp stay intact.
        let mut rollout = fs::OpenOptions::new().append(true).open(&path).unwrap();
        write!(rollout, "{}", event("task_complete", "t1")).unwrap();
        drop(rollout);
        assert!(scanner.scan(&sources).is_empty());
        assert!(scanner.names[&MAIN].cached_prefix.is_none());
        assert_eq!(scanner.names[&MAIN].stamp, saved_stamp);
        assert_eq!(
            scanner.names[&MAIN]
                .names
                .get("thread-1")
                .map(String::as_str),
            Some("Initial")
        );

        // Appending a rename while evicted must cleanly reparse when active again.
        let mut index_file = fs::OpenOptions::new()
            .append(true)
            .open(&index_path)
            .unwrap();
        writeln!(
            index_file,
            "{}",
            json!({"id": "thread-1", "thread_name": "AfterEviction"})
        )
        .unwrap();
        drop(index_file);

        let mut rollout = fs::OpenOptions::new().append(true).open(&path).unwrap();
        write!(rollout, "{}", event("task_started", "t2")).unwrap();
        drop(rollout);

        let resumed = scanner.scan(&sources);
        assert_eq!(resumed[&MAIN][0].title.as_deref(), Some("AfterEviction"));
        assert!(scanner.names[&MAIN].cached_prefix.is_some());

        // Missing sessions directory also releases cached_prefix without wiping names/stamp.
        let stamp_before_missing = scanner.names[&MAIN].stamp;
        fs::remove_dir_all(temp.path().join("sessions")).unwrap();
        assert!(scanner.scan(&sources).is_empty());
        assert!(scanner.names[&MAIN].cached_prefix.is_none());
        assert_eq!(scanner.names[&MAIN].stamp, stamp_before_missing);
        assert_eq!(
            scanner.names[&MAIN]
                .names
                .get("thread-1")
                .map(String::as_str),
            Some("AfterEviction")
        );
    }

    #[test]
    fn scanner_caps_total_cached_prefixes_across_many_active_profiles() {
        let temp = tempfile::tempdir().unwrap();
        let ids = [
            ProviderId::primary(ProviderKind::Codex),
            ProviderId::new(ProviderKind::Codex, "codex-a"),
            ProviderId::new(ProviderKind::Codex, "codex-b"),
            ProviderId::new(ProviderKind::Codex, "codex-c"),
        ];
        let mut indexes = BTreeMap::new();
        let mut active = Snapshot::new();
        let mut paths = Vec::new();
        let mut line_len = 0usize;

        for (i, id) in ids.iter().enumerate() {
            let p = temp.path().join(format!("index-{i}.jsonl"));
            let content = format!(
                "{}\n",
                json!({"id": format!("thread-{i}"), "thread_name": format!("Profile {i} title")})
            );
            line_len = content.len();
            fs::write(&p, &content).unwrap();
            let mut idx = ThreadIndex::default();
            idx.refresh(&p);
            assert!(idx.cached_prefix.is_some());
            indexes.insert(*id, idx);
            active.insert(*id, Vec::new());
            paths.push(p);
        }

        // Allow only two profiles' prefixes in deterministic ProviderId order.
        let cap = line_len * 2;
        Scanner::prune_cached_prefixes(&mut indexes, &active, cap);
        let retained_bytes: usize = indexes
            .values()
            .filter_map(|idx| idx.cached_prefix.as_ref().map(Vec::len))
            .sum();
        assert!(retained_bytes <= cap);
        assert!(indexes[&ids[0]].cached_prefix.is_some());
        assert!(indexes[&ids[1]].cached_prefix.is_some());
        assert!(indexes[&ids[2]].cached_prefix.is_none());
        assert!(indexes[&ids[3]].cached_prefix.is_none());
        // Evicted profiles keep their parsed names and stamps intact.
        for (i, id) in ids.iter().enumerate() {
            assert!(indexes[id].stamp.is_some());
            assert_eq!(
                indexes[id]
                    .names
                    .get(&format!("thread-{i}"))
                    .map(String::as_str),
                Some(format!("Profile {i} title").as_str())
            );
        }

        // Appending to an evicted profile still reparses accurately.
        let mut evicted_file = fs::OpenOptions::new().append(true).open(&paths[2]).unwrap();
        writeln!(
            evicted_file,
            "{}",
            json!({"id": "thread-2", "thread_name": "Renamed after cap eviction"})
        )
        .unwrap();
        drop(evicted_file);
        indexes.get_mut(&ids[2]).unwrap().refresh(&paths[2]);
        assert_eq!(
            indexes[&ids[2]].names.get("thread-2").map(String::as_str),
            Some("Renamed after cap eviction")
        );

        // Removing a profile from active_codex drops its cached_prefix while keeping others.
        let (home_a, path_a, [src_a]) = setup();
        let (home_b, path_b, _) = setup();
        let id_b = ProviderId::new(ProviderKind::Codex, "codex-second");
        let src_b = Source {
            provider: id_b,
            home: Some(home_b.path().to_path_buf()),
            plan: Some("pro".into()),
            excluded_profiles: BTreeSet::new(),
        };
        let header = json!({"timestamp": Utc::now(), "type": "session_meta",
            "payload": {"id": "t-live", "cwd": "app"}});
        fs::write(&path_a, format!("{header}\n{}", event("task_started", "a"))).unwrap();
        fs::write(&path_b, format!("{header}\n{}", event("task_started", "b"))).unwrap();
        fs::write(
            home_a.path().join("session_index.jsonl"),
            format!("{}\n", json!({"id": "t-live", "thread_name": "Alpha"})),
        )
        .unwrap();
        fs::write(
            home_b.path().join("session_index.jsonl"),
            format!("{}\n", json!({"id": "t-live", "thread_name": "Beta"})),
        )
        .unwrap();

        let mut scanner = Scanner::default();
        let both = scanner.scan(&[src_a.clone(), src_b]);
        assert_eq!(both[&MAIN][0].title.as_deref(), Some("Alpha"));
        assert_eq!(both[&id_b][0].title.as_deref(), Some("Beta"));
        assert!(scanner.names[&MAIN].cached_prefix.is_some());
        assert!(scanner.names[&id_b].cached_prefix.is_some());

        let only_first = scanner.scan(&[src_a]);
        assert_eq!(only_first[&MAIN][0].title.as_deref(), Some("Alpha"));
        assert!(scanner.names[&MAIN].cached_prefix.is_some());
        assert!(scanner.names[&id_b].cached_prefix.is_none());
        assert_eq!(
            scanner.names[&id_b].names.get("t-live").map(String::as_str),
            Some("Beta")
        );
    }

    #[test]
    #[ignore = "manual local rollout scan, prints only anonymous counts and timings"]
    fn local_rollouts() {
        let mut scanner = Scanner::default();
        for _ in 0..2 {
            let start = Instant::now();
            let sources = DRIVERS.map(|kind| Source {
                provider: ProviderId::primary(kind),
                home: None,
                plan: None,
                excluded_profiles: BTreeSet::new(),
            });
            let rows = scanner.scan(&sources);
            for kind in DRIVERS {
                eprintln!(
                    "{kind:?}: {}",
                    rows.get(&ProviderId::primary(kind)).map_or(0, Vec::len)
                );
            }
            let sessions = rows.values().flatten().collect::<Vec<_>>();
            eprintln!(
                "scan {:?}, recent files {}, active {}, with project {}, named {}, with model {}",
                start.elapsed(),
                scanner.files.len(),
                sessions.len(),
                sessions.iter().filter(|s| s.project.is_some()).count(),
                sessions.iter().filter(|s| s.title.is_some()).count(),
                sessions.iter().filter(|s| s.model.is_some()).count()
            );
        }
    }

    #[test]
    #[ignore = "manual benchmark for ThreadIndex::refresh across small, 3k, and large files"]
    fn bench_thread_index_refresh() {
        fn build_lines(count: usize, first_name: &str) -> String {
            let mut out = String::with_capacity(count * 128);
            for i in 0..count {
                let name = if i == 0 {
                    first_name.to_string()
                } else {
                    format!("Investigate session task number {i:05}")
                };
                out.push_str(&format!(
                    "{{\"id\":\"019d3f4a-0000-7000-8000-{i:012}\",\"thread_name\":\"{name}\",\"updated_at\":\"2026-04-01T12:00:00.000Z\"}}\n"
                ));
            }
            out
        }

        fn run_case(label: &str, base: &str, updated: &str, expected_first: &str, iters: usize) {
            let temp = tempfile::tempdir().unwrap();
            let path = temp.path().join("session_index.jsonl");
            let mut samples = Vec::with_capacity(iters);
            for _ in 0..iters {
                fs::write(&path, base).unwrap();
                let mut index = ThreadIndex::default();
                index.refresh(&path);
                assert_eq!(
                    index
                        .names
                        .get("019d3f4a-0000-7000-8000-000000000000")
                        .map(String::as_str),
                    Some("Initial title for thread zero")
                );
                fs::write(&path, updated).unwrap();
                let start = Instant::now();
                index.refresh(&path);
                samples.push(start.elapsed());
                assert_eq!(
                    index
                        .names
                        .get("019d3f4a-0000-7000-8000-000000000000")
                        .map(String::as_str),
                    Some(expected_first)
                );
            }
            samples.sort();
            let total: Duration = samples.iter().copied().sum();
            let mean = total / iters as u32;
            let median = samples[iters / 2];
            let p95 = samples[(iters * 95) / 100];
            eprintln!(
                "{label:<22} bytes={:<9} mean={mean:>9.3?} median={median:>9.3?} p95={p95:>9.3?}",
                updated.len()
            );
        }

        let rename_line = "{\"id\":\"019d3f4a-0000-7000-8000-000000000000\",\"thread_name\":\"Renamed thread zero after work\",\"updated_at\":\"2026-04-01T12:05:00.000Z\"}\n";
        for (name, count, iters) in [
            ("small-50", 50, 200),
            ("mid-3001", 3001, 60),
            ("large-12000", 12000, 20),
        ] {
            let base = build_lines(count, "Initial title for thread zero");
            let mut appended = base.clone();
            appended.push_str(rename_line);
            let rewritten = build_lines(count, "Rewritten longer title for thread zero!");
            run_case(
                &format!("{name} append"),
                &base,
                &appended,
                "Renamed thread zero after work",
                iters,
            );
            run_case(
                &format!("{name} rewrite"),
                &base,
                &rewritten,
                "Rewritten longer title for thread zero!",
                iters,
            );
        }
    }
}
