use rusqlite::params;

use super::*;

fn reader() -> Reader {
    Reader::new(ProviderId::primary(ProviderKind::Antigravity), None)
}

#[test]
fn an_empty_database_list_is_settled_only_after_a_successful_scan() {
    let mut reader = reader();
    let paths = BTreeSet::new();
    assert!(!reader.history_settled(&paths));
    reader.settled = Some(BTreeMap::new());
    assert!(reader.history_settled(&paths));
}

#[test]
fn relative_t3_home_is_ignored() {
    assert!(data_roots(None, None, Some("relative")).unwrap().is_empty());
}

fn varint(mut value: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    while value >= 128 {
        bytes.push(value as u8 | 128);
        value >>= 7;
    }
    bytes.push(value as u8);
    bytes
}

fn number(field: u64, value: u64) -> Vec<u8> {
    [varint(field << 3), varint(value)].concat()
}

fn message(field: u64, bytes: &[u8]) -> Vec<u8> {
    [
        varint((field << 3) | 2),
        varint(bytes.len() as u64),
        bytes.to_vec(),
    ]
    .concat()
}

fn timestamp(field: u64, at: DateTime<Local>) -> Vec<u8> {
    message(field, &number(1, at.timestamp() as u64))
}

fn usage(input: u64) -> Vec<u8> {
    [
        number(1, 1026),
        number(2, input),
        number(3, 5),
        number(4, 10),
        number(5, 20),
        number(9, 7),
        number(10, 5),
    ]
    .concat()
}

fn create_database(path: &Path) -> Connection {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let db = Connection::open(path).unwrap();
    db.execute_batch(
        "CREATE TABLE steps(idx INTEGER PRIMARY KEY, metadata BLOB);
         CREATE TABLE gen_metadata(idx INTEGER PRIMARY KEY, data BLOB);
         CREATE TABLE trajectory_metadata_blob(data BLOB);",
    )
    .unwrap();
    db
}

fn add_step(db: &Connection, idx: i64, fields: Vec<u8>) {
    db.execute("INSERT INTO steps VALUES (?1, ?2)", params![idx, fields])
        .unwrap();
}

fn add_generation(db: &Connection, idx: i64, fields: &[u8]) {
    db.execute(
        "INSERT INTO gen_metadata VALUES (?1, ?2)",
        params![idx, message(1, fields)],
    )
    .unwrap();
}

#[test]
fn pairs_mirrors_without_response_ids_and_retains_distinct_retries() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().to_owned();
    let db = create_database(&root.join("conversations/nested/conversation.db"));
    let now = Local::now();
    let primary = usage(100);
    let retry = [number(2, 50), number(1, 1035)].concat();
    for idx in 1..=2 {
        add_step(&db, idx, [timestamp(8, now), message(9, &primary)].concat());
        let mut generation = [
            message(4, &primary),
            message(17, &message(2, &primary)),
            message(19, b"Claude 4.6 Opus (Thinking)"),
            message(9, &timestamp(4, now)),
        ]
        .concat();
        if idx == 1 {
            generation.extend(message(17, &message(2, &retry)));
        }
        // The two tables can use different indexes for corresponding calls.
        add_generation(&db, idx + 10, &generation);
    }
    db.execute("INSERT INTO steps VALUES (3, NULL)", [])
        .unwrap();

    let scan = reader()
        .scan(vec![root.clone(), root.join("conversations")], &[], now)
        .unwrap();
    assert_eq!(scan.files.len(), 1);
    assert_eq!(scan.files[0].1.usage.requests, 3);
    let rollup = scan.rollup;
    let day = &rollup.daily[0].usage;
    assert_eq!(
        (
            day.requests,
            day.input_tokens,
            day.cached_input_tokens,
            day.output_tokens
        ),
        (3, 310, 40, 24)
    );
    assert_eq!(rollup.hourly[0].1, *day);
    assert_eq!(rollup.models.len(), 2);
    assert_eq!(rollup.models[0].0, "claude-opus-4-6-thinking");
    assert_eq!(rollup.models[0].2.requests, 2);
    assert_eq!(rollup.models[1].0, "claude-sonnet-4-6");
}

#[test]
fn merges_response_ids_across_files_and_prefers_recorded_timestamp_and_model() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().to_owned();
    let now = Local::now();
    let yesterday = now - chrono::Duration::days(1);
    let a = create_database(&root.join("a.db"));
    let b = create_database(&root.join("b.db"));
    let one = [usage(100), message(11, b"response")].concat();
    let link = [usage(120), message(11, b"response"), message(12, b"call")].concat();
    let two = [usage(80), message(12, b"call")].concat();
    let unrelated = [usage(120), message(11, b"unrelated")].concat();
    add_step(
        &a,
        1,
        [message(9, &one), message(9_000, b"ignored")].concat(),
    );
    add_step(&a, 2, [message(9, &link), timestamp(8, yesterday)].concat());
    add_generation(
        &b,
        1,
        &[message(4, &two), message(19, b"Gemini 3.6 Flash (High)")].concat(),
    );
    add_generation(
        &b,
        2,
        &[message(4, &unrelated), message(9, &timestamp(4, now))].concat(),
    );

    let scan = reader().scan(vec![root], &[], now).unwrap();
    assert_eq!(scan.files.len(), 2);
    assert!(scan.files[0].0.ends_with("a.db"));
    assert_eq!(scan.files[0].1.date, yesterday.date_naive());
    let rollup = scan.rollup;
    assert_eq!(rollup.daily[0].date, yesterday.date_naive());
    assert_eq!(rollup.daily[0].usage.input_tokens, 150);
    assert_eq!(rollup.daily[0].usage.requests, 1);
    assert_eq!(rollup.daily[1].usage.requests, 1);
    assert_eq!(rollup.models[0].0, "gemini-3.6-flash-high");
    assert_eq!(rate_model(&rollup.models[0].0), "gemini-3.6-flash");
}

#[test]
fn discovers_managed_profiles_and_reloads_when_the_wal_changes() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let profile = home.join(".t3/userdata/providers/antigravity/profile/antigravity-acp");
    let path = profile.join("conversations/conversation.db");
    let db = create_database(&path);
    db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;")
        .unwrap();
    let now = Local::now();
    let roots = data_roots(Some(home), Some("~/external, ~/other"), None).unwrap();
    assert_eq!(
        roots,
        vec![home.join("external"), home.join("other"), profile]
    );
    let mut reader = reader();
    assert!(
        reader
            .scan(roots.clone(), &[], now)
            .unwrap()
            .rollup
            .daily
            .is_empty()
    );
    let before = fs::metadata(&path).unwrap().modified().unwrap();
    db.execute(
        "INSERT INTO trajectory_metadata_blob VALUES (?1)",
        [timestamp(2, now)],
    )
    .unwrap();
    add_step(&db, 1, message(9, &usage(100)));
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
    let rollup = reader.scan(roots.clone(), &[], now).unwrap().rollup;
    assert_eq!(rollup.daily[0].usage.requests, 1);
    assert_eq!(rollup.daily[0].date, now.date_naive());
    assert_eq!(rollup.models[0].0, "claude-opus-4-6");
    let excluded = roots.last().unwrap().canonicalize().unwrap();
    assert!(
        reader
            .scan(roots, &[excluded], now)
            .unwrap()
            .rollup
            .daily
            .is_empty()
    );
}

#[test]
fn keeps_the_last_successful_database_when_a_rescan_fails() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().to_owned();
    let path = root.join("conversation.db");
    let now = Local::now();
    let db = create_database(&path);
    add_step(&db, 1, message(9, &usage(100)));
    let mut cached = reader();
    assert_eq!(
        cached
            .scan(vec![root.clone()], &[], now)
            .unwrap()
            .rollup
            .daily[0]
            .usage
            .requests,
        1
    );
    add_step(&db, 2, vec![0x80]);
    assert_eq!(
        cached
            .scan(vec![root.clone()], &[], now)
            .unwrap()
            .rollup
            .daily[0]
            .usage
            .requests,
        1
    );
    assert!(reader().scan(vec![root], &[], now).is_err());
}

#[test]
fn live_summary_respects_turn_time_waiting_killed_and_idle_state() {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("antigravity-acp");
    fs::create_dir_all(&profile).unwrap();
    let db = Connection::open(profile.join("conversation_summaries.db")).unwrap();
    db.execute_batch("CREATE TABLE conversation_summaries(conversation_id TEXT, title TEXT, agent_name TEXT,
        workspace_uris TEXT, last_user_input_time TEXT, last_modified_time TEXT, status TEXT, killed NUMERIC, has_waiting_steps NUMERIC);").unwrap();
    let now = Local::now();
    let start = now - chrono::Duration::minutes(4);
    for (id, status, killed, waiting, age) in [
        ("run", "RUNNING", 0, 0, 0),
        ("idle", "IDLE", 0, 0, 0),
        ("stop", "RUNNING", 1, 0, 0),
        ("ask", "RUNNING", 0, 1, 0),
        ("old", "RUNNING", 0, 0, 40),
    ] {
        let last = now - chrono::Duration::minutes(age);
        db.execute("INSERT INTO conversation_summaries VALUES (?1,'Build',NULL,'[\"file:///tmp/repo\"]',?2,?3,?4,?5,?6)",
            params![id,start.to_rfc3339(),last.format("%Y-%m-%d %H:%M:%S%.f%:z").to_string(),format!("CASCADE_RUN_STATUS_{status}"),killed,waiting]).unwrap();
    }
    let history = create_database(&profile.join("conversations/run.db"));
    add_generation(
        &history,
        1,
        &[message(19, b"Gemini 3 Pro"), message(9, &timestamp(4, now))].concat(),
    );
    let sessions = live_sessions(Some(temp.path()), &BTreeSet::new(), now.into());
    assert_eq!(sessions.len(), 1);
    let row = &sessions[0];
    assert_eq!(row.id, "run");
    assert_eq!(row.title.as_deref(), Some("Build"));
    assert_eq!(row.started, start.to_utc());
    assert_eq!(row.project.as_ref().unwrap().name, "repo");
    assert_eq!(row.model.as_deref(), Some("gemini-3-pro"));
    db.execute(
        "UPDATE conversation_summaries SET status='CASCADE_RUN_STATUS_IDLE'",
        [],
    )
    .unwrap();
    assert!(live_sessions(Some(temp.path()), &BTreeSet::new(), now.into()).is_empty());
}

#[test]
fn live_older_summary_does_not_require_waiting_or_model_metadata() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("antigravity-acp");
    fs::create_dir_all(&root).unwrap();
    let db = Connection::open(root.join("conversation_summaries.db")).unwrap();
    db.execute_batch("CREATE TABLE conversation_summaries(conversation_id TEXT, title TEXT, agent_name TEXT,
        workspace_uris TEXT, last_user_input_time TEXT, last_modified_time TEXT, status TEXT, killed NUMERIC);
        INSERT INTO conversation_summaries VALUES ('test',NULL,'Worker',NULL,NULL,'2026-12-17 05:43:11.4489901+00:00','CASCADE_RUN_STATUS_RUNNING',0);").unwrap();
    let now = DateTime::parse_from_rfc3339("2026-12-17T05:43:42Z")
        .unwrap()
        .to_utc();
    let sessions = live_sessions(Some(tmp.path()), &BTreeSet::new(), now.into());
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].title.as_deref(), Some("Worker"));
    assert!(sessions[0].model.is_none());
    assert!(!root.join("conversations/test.db").exists());
}

#[test]
fn live_acp_zero_date_and_background_tool_lifecycle() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("antigravity-acp");
    fs::create_dir_all(&root).unwrap();
    let db = Connection::open(root.join("conversation_summaries.db")).unwrap();
    db.execute_batch("CREATE TABLE conversation_summaries(conversation_id TEXT, title TEXT, agent_name TEXT,
        workspace_uris TEXT, last_user_input_time TEXT, last_modified_time TEXT, status TEXT, killed NUMERIC, not_fully_idle NUMERIC, has_waiting_steps NUMERIC);
        INSERT INTO conversation_summaries VALUES ('a','Test',NULL,NULL,'0001-01-01 00:00:00+00:00','0001-01-01 00:00:00+00:00','CASCADE_RUN_STATUS_RUNNING',0,1,0);").unwrap();
    let now = SystemTime::now();
    let read = || live_sessions(Some(tmp.path()), &BTreeSet::new(), now);
    assert!(read().is_empty());
    db.execute(
        "UPDATE conversation_summaries SET last_user_input_time=?1",
        [DateTime::<Utc>::from(now).to_rfc3339()],
    )
    .unwrap();
    assert_eq!(read().len(), 1);
    db.execute(
        "UPDATE conversation_summaries SET status='CASCADE_RUN_STATUS_IDLE'",
        [],
    )
    .unwrap();
    assert_eq!(read().len(), 1);
    db.execute("UPDATE conversation_summaries SET not_fully_idle=0", [])
        .unwrap();
    assert!(read().is_empty());
}
