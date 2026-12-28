//! Grok Build's local SDK store (also used by T3 Code). Its persistent
//! driver and on-disk directory names are still "cursor".
use super::*;
use rusqlite::{Connection, OpenFlags};

#[derive(Default)]
pub(super) struct Reader {
    stores: BTreeSet<PathBuf>,
    active: BTreeSet<PathBuf>,
    desktop_starts: BTreeMap<String, DateTime<Utc>>,
}

impl Reader {
    pub(super) fn scan(
        &mut self,
        source: &Source,
        now: SystemTime,
        full: bool,
        out: &mut Snapshot,
    ) {
        let mut seen = HashSet::new();
        if source.home.is_none()
            && let Ok(rows) = desktop_runs(&crate::providers::cursor::cursor_state_db(), now)
        {
            let mut starts = BTreeMap::new();
            for mut row in rows {
                if let Some(started) = self.desktop_starts.get(&row.id) {
                    row.started = *started;
                }
                starts.insert(row.id.clone(), row.started);
                seen.insert(row.id.clone());
                out.entry(source.provider).or_default().push(row);
            }
            self.desktop_starts = starts;
        }
        let home = source
            .home
            .clone()
            .or_else(|| directories::BaseDirs::new().map(|dirs| dirs.home_dir().join(".cursor")));
        let Some(home) = home else { return };
        let Ok(projects) = fs::read_dir(home.join("projects")) else {
            return;
        };
        if full {
            self.stores.clear();
        }
        for entry in projects.flatten() {
            // A new workspace or a newly created SDK folder updates its parent.
            if !full && !entry.metadata().is_ok_and(|m| recent(&m, now)) {
                continue;
            }
            let store = entry.path().join("sdk-agent-store");
            if store.is_dir() {
                self.stores.insert(store);
            }
        }
        let mut active = BTreeSet::new();
        for store in &self.stores {
            let Ok(entries) = fs::read_dir(store) else {
                continue;
            };
            for entry in entries.flatten() {
                let dir = entry.path();
                let path = dir.join("index.db");
                // WAL writes can precede a checkpoint by many turns. Don't
                // use the age of a shared database as evidence for a run.
                if !self.active.contains(&path)
                    && ![&path, &dir.join("index.db-wal")]
                        .iter()
                        .any(|file| file.metadata().is_ok_and(|m| recent(&m, now)))
                {
                    continue;
                }
                let Ok(rows) = active_runs(&path, now) else {
                    continue;
                };
                if !rows.is_empty() {
                    active.insert(path);
                }
                for row in rows {
                    if seen.insert(row.id.clone()) {
                        out.entry(source.provider).or_default().push(row);
                    }
                }
            }
        }
        self.active = active;
    }
}

fn open(path: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(Duration::from_millis(10))?;
    Ok(db)
}

/// Restrict the desktop query to recently touched headers via the recency
/// index. The full IDE database can be several GB. Only project metadata,
/// generation state and model cross the SQLite boundary.
fn desktop_runs(path: &Path, now: SystemTime) -> rusqlite::Result<Vec<Session>> {
    let db = open(path)?;
    let mut query = db.prepare(
        "SELECT h.composerId, h.recency, json_extract(h.value,'$.name'),
                coalesce(json_extract(h.value,'$.workspaceIdentifier.uri.fsPath'),
                         json_extract(h.value,'$.workspaceIdentifier.uri.external')),
                json_extract(CAST(c.value AS TEXT),'$.modelConfig.modelName')
         FROM composerHeaders h JOIN cursorDiskKV c ON c.key='composerData:' || h.composerId
         WHERE h.recency >= ?1 AND h.isArchived=0
           AND coalesce(json_extract(h.value,'$.hasBlockingPendingActions'),0)=0
           AND json_extract(CAST(c.value AS TEXT),'$.status') NOT IN ('completed','aborted','error','cancelled')
           AND (json_array_length(CAST(c.value AS TEXT),'$.generatingBubbleIds')>0
                OR json_extract(CAST(c.value AS TEXT),'$.status') IN ('generating','streaming','running'))
         ORDER BY h.recency,h.composerId")?;
    let cutoff = DateTime::<Utc>::from(now).timestamp_millis() - IDLE.as_millis() as i64;
    let mut rows = query.query([cutoff])?;
    let mut sessions = Vec::new();
    while let Some(row) = rows.next()? {
        let Some(started) = DateTime::from_timestamp_millis(row.get(1)?) else {
            continue;
        };
        if !fresh(started, now) {
            continue;
        }
        let cwd = row.get::<_, Option<String>>(3)?.unwrap_or_default();
        sessions.push(Session {
            id: row.get(0)?,
            started,
            title: row.get::<_, Option<String>>(2)?.and_then(thread_name),
            model: row.get::<_, Option<String>>(4)?.and_then(thread_name),
            project: projects::resolve(&projects::normalize_cwd(&cwd)),
        });
    }
    Ok(sessions)
}

fn active_runs(path: &Path, now: SystemTime) -> rusqlite::Result<Vec<Session>> {
    let db = open(path)?;
    // Match the active pointer and both states. Interrupted clients can
    // leave old RUNNING records, and a queued request has not started.
    let mut query = db.prepare(
        "SELECT a.agent_id, a.name, a.workspace_ref, r.model, r.started_at,
                r.updated_at, (SELECT e.created_at FROM run_events e
                               WHERE e.run_id=r.run_id ORDER BY e.seq DESC LIMIT 1)
         FROM agents a JOIN runs r ON r.agent_id=a.agent_id AND r.run_id=a.active_run_id
         WHERE a.status='RUNNING' AND r.status='RUNNING'
           AND r.finished_at IS NULL AND r.cancelled_at IS NULL AND r.expired_at IS NULL
         ORDER BY r.started_at, a.agent_id",
    )?;
    let mut rows = query.query([])?;
    let mut sessions = Vec::new();
    while let Some(row) = rows.next()? {
        let time = |index: usize| {
            row.get::<_, String>(index)
                .ok()?
                .parse::<DateTime<Utc>>()
                .ok()
        };
        let Some(started) = time(4).filter(|at| at.timestamp() > 0) else {
            continue;
        };
        if ![Some(started), time(5), time(6)]
            .into_iter()
            .flatten()
            .any(|at| fresh(at, now))
        {
            continue;
        }
        let Ok(id) = row.get::<_, String>(0) else {
            continue;
        };
        if id.is_empty() {
            continue;
        }
        let project = row
            .get::<_, String>(2)
            .ok()
            .and_then(|cwd| projects::resolve(&projects::normalize_cwd(&cwd)));
        sessions.push(Session {
            title: row.get::<_, String>(1).ok().and_then(thread_name),
            model: row.get::<_, String>(3).ok().and_then(thread_name),
            id,
            project,
            started,
        });
    }
    Ok(sessions)
}

#[cfg(test)]
pub(super) fn fixture(home: &Path, now: DateTime<Utc>) -> Connection {
    let dir = home.join("projects/one/sdk-agent-store/account");
    fs::create_dir_all(&dir).unwrap();
    let db = Connection::open(dir.join("index.db")).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL;
        CREATE TABLE agents (agent_id TEXT, active_run_id TEXT, name TEXT, status TEXT, workspace_ref TEXT);
        CREATE TABLE runs (run_id TEXT, agent_id TEXT, status TEXT, model TEXT, started_at TEXT,
            updated_at TEXT, finished_at TEXT, cancelled_at TEXT, expired_at TEXT);
        CREATE TABLE run_events (run_id TEXT, seq INTEGER, created_at TEXT);
        INSERT INTO agents VALUES ('shared','r','Build tests','RUNNING','fourth');").unwrap();
    db.execute(
        "INSERT INTO runs VALUES ('r','shared','RUNNING','grok-4.7',?1,?1,NULL,NULL,NULL)",
        [now.to_rfc3339()],
    )
    .unwrap();
    db
}

#[test]
fn sdk_activity_tracks_events_and_ignores_abandoned_or_closed_runs() {
    let root = tempfile::tempdir().unwrap();
    let now = Utc::now();
    let db = fixture(root.path(), now - chrono::Duration::hours(1));
    let path = root
        .path()
        .join("projects/one/sdk-agent-store/account/index.db");
    let read = || active_runs(&path, now.into()).unwrap();
    assert!(read().is_empty());
    db.execute(
        "INSERT INTO run_events VALUES ('r',1,?1)",
        [now.to_rfc3339()],
    )
    .unwrap();
    let rows = read();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].model.as_deref(), Some("grok-4.7"));
    assert_eq!(rows[0].title.as_deref(), Some("Build tests"));
    db.execute("UPDATE agents SET active_run_id='other'", [])
        .unwrap();
    assert!(read().is_empty());
    db.execute("UPDATE agents SET active_run_id='r'", [])
        .unwrap();
    for status in ["QUEUED", "CANCELLED", "ERROR", "FINISHED"] {
        db.execute("UPDATE runs SET status=?1", [status]).unwrap();
        assert!(read().is_empty());
    }
}

#[test]
fn desktop_shows_only_recent_unblocked_generations() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("state.vscdb");
    let db = Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE composerHeaders (composerId TEXT, recency INTEGER, isArchived INTEGER, value TEXT);
        CREATE TABLE cursorDiskKV (key TEXT PRIMARY KEY, value BLOB);").unwrap();
    let now = Utc::now();
    for (id, status, age, pending, archived) in [
        ("live", "generating", 0, false, false),
        ("old", "generating", 3600, false, false),
        ("wait", "running", 0, true, false),
        ("archived", "generating", 0, false, true),
        ("ended", "completed", 0, false, false),
        ("untouched", "none", 0, false, false),
    ] {
        let header = serde_json::json!({"name":"Tests","workspaceIdentifier":{"uri":{"fsPath":"repo"}},"hasBlockingPendingActions":pending});
        db.execute(
            "INSERT INTO composerHeaders VALUES (?1,?2,?3,?4)",
            rusqlite::params![
                id,
                now.timestamp_millis() - age * 1000,
                archived,
                header.to_string()
            ],
        )
        .unwrap();
        let data = serde_json::json!({"status":status,"modelConfig":{"modelName":"grok-4.7"},"generatingBubbleIds":[]});
        db.execute(
            "INSERT INTO cursorDiskKV VALUES (?1,?2)",
            rusqlite::params![format!("composerData:{id}"), data.to_string().into_bytes()],
        )
        .unwrap();
    }
    let rows = desktop_runs(&path, now.into()).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, "live");
    assert_eq!(rows[0].project.as_ref().unwrap().name, "repo");
    assert_eq!(rows[0].model.as_deref(), Some("grok-4.7"));
}
