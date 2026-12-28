//! Read the live conversation index, not the modification time of a step database.
//! The latter also changes when Antigravity indexes a completed conversation.
use super::{
    BTreeSet, Connection, DateTime, Duration, OpenFlags, Path, PathBuf, Result, SystemTime, Utc,
    history_locations, metadata,
};
use crate::usage::{
    live::{Session, fresh, thread_name},
    projects,
};

pub(crate) fn live_sessions(
    profile: Option<&Path>,
    profiles: &BTreeSet<PathBuf>,
    now: SystemTime,
) -> Vec<Session> {
    let Ok((roots, excluded)) = history_locations(profile, || profiles.clone()) else {
        return Vec::new();
    };
    let mut sessions = Vec::new();
    for root in roots {
        let Ok(root) = root.canonicalize() else {
            continue;
        };
        if excluded.iter().any(|skip| root.starts_with(skip)) {
            continue;
        }
        // A busy or older index must not block any other profile.
        if let Ok(rows) = read_index(&root, now) {
            sessions.extend(rows);
        }
    }
    sessions
}

fn open(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(Duration::from_millis(25))?;
    Ok(db)
}

fn timestamp(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S%.f%:z")
        .or_else(|_| DateTime::parse_from_rfc3339(value))
        .ok()
        .map(|time| time.to_utc())
}

fn read_index(root: &Path, now: SystemTime) -> Result<Vec<Session>> {
    let db = open(&root.join("conversation_summaries.db"))?;
    let mut sql = String::from(
        "SELECT conversation_id, title, agent_name, workspace_uris,
        last_user_input_time, last_modified_time FROM conversation_summaries
        WHERE COALESCE(killed,0) = 0 AND (status = 'CASCADE_RUN_STATUS_RUNNING'",
    );
    let schema = db.prepare("SELECT * FROM conversation_summaries LIMIT 0")?;
    let columns = schema.column_names();
    // ACP can report IDLE while a scheduled tool is still running.
    if columns.contains(&"not_fully_idle") {
        sql.push_str(" OR not_fully_idle = 1");
    }
    sql.push(')');
    if columns.contains(&"has_waiting_steps") {
        sql.push_str(" AND COALESCE(has_waiting_steps,0) = 0");
    }
    let mut stmt = db.prepare(&sql)?;
    let mut rows = stmt.query([])?;
    let mut sessions = Vec::new();
    while let Some(row) = rows.next()? {
        let Ok(id) = row.get::<_, String>(0) else {
            continue;
        };
        let time = |index: usize| {
            row.get::<_, String>(index)
                .ok()
                .and_then(|s| timestamp(&s))
                .filter(|at| at.timestamp() > 0)
        };
        let input = time(4);
        // A new row may not have a modification time yet. Do not use the
        // index file's mtime: it changes for unrelated conversations.
        let Some(updated) = time(5).or(input) else {
            continue;
        };
        if id.is_empty() || !fresh(updated, now) {
            continue;
        }
        let started = input.unwrap_or(updated);
        let title = [1, 2]
            .into_iter()
            .find_map(|i| row.get::<_, String>(i).ok().and_then(thread_name));
        let project = row
            .get::<_, String>(3)
            .ok()
            .and_then(|uris| serde_json::from_str::<Vec<String>>(&uris).ok())
            .and_then(|uris| {
                uris.first()
                    .and_then(|uri| projects::resolve(&projects::normalize_cwd(uri)))
            });
        // Only use a plain conversation ID as the database filename.
        let model = if id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            open(&root.join("conversations").join(format!("{id}.db")))
                .ok()
                .and_then(|db| metadata::latest_model(&db, started))
        } else {
            None
        };
        sessions.push(Session {
            id,
            title,
            started,
            project,
            model,
        });
    }
    Ok(sessions)
}
