//! Ephemeral thread activity. No transcript text or activity state goes into the store.
mod claude;
mod cursor;
use crate::providers::registry::ProviderKind;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs::{self, File},
    io::{self, BufRead, BufReader, Seek, SeekFrom},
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
}

/// Codex appends renames here. Use only explicit names and subagent nicknames.
/// In particular the SQLite "title" column can contain the entire first prompt.
#[derive(Default)]
struct ThreadIndex {
    stamp: Option<(u64, SystemTime)>,
    names: BTreeMap<String, String>,
}

impl ThreadIndex {
    fn refresh(&mut self, path: &Path) {
        #[derive(Deserialize)]
        struct Entry {
            id: String,
            thread_name: String,
        }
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
        let mut names = BTreeMap::new();
        for line in BufReader::new(file).lines() {
            let Ok(line) = line else { return };
            if let Ok(entry) = serde_json::from_str::<Entry>(&line) {
                if let Some(name) = thread_name(entry.thread_name) {
                    names.insert(entry.id, name);
                } else {
                    names.remove(&entry.id);
                }
            }
        }
        self.names = names;
        self.stamp = stamp;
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
                if p.forked_from_id.is_some() || p.parent_thread_id.is_some() {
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
}
