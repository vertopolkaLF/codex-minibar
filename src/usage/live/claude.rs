//! Claude Code records tool requests and results inside the same turn.
//! A tool_use stop is not the final answer.
use super::*;
use crate::usage::claude_projects_roots;

#[cfg(windows)]
mod notify;

#[derive(Default)]
pub(super) struct Reader {
    files: BTreeMap<PathBuf, Tail<Transcript>>,
    #[cfg(windows)]
    watches: BTreeMap<PathBuf, notify::Watch>,
    #[cfg(windows)]
    root_ids: BTreeMap<PathBuf, notify::DirectoryId>,
}

impl Reader {
    pub(super) fn scan(&mut self, sources: &[Source], now: SystemTime, out: &mut Snapshot) {
        let mut next = BTreeMap::new();
        let mut roots = HashSet::new();
        let mut seen = HashSet::new();
        for source in sources
            .iter()
            .filter(|s| s.provider.kind() == ProviderKind::Claude)
        {
            let mut paths = BTreeSet::new();
            for root in claude_projects_roots(source.home.as_deref()) {
                if let Ok(path) = root.canonicalize()
                    && roots.insert(path.clone())
                {
                    #[cfg(windows)]
                    self.discover(&root, &path, now, &mut paths);
                    #[cfg(not(windows))]
                    discover(&path, now, &mut paths);
                }
            }
            for path in paths {
                #[cfg(windows)]
                let Ok(meta) = path.symlink_metadata() else {
                    continue;
                };
                #[cfg(not(windows))]
                let Ok(meta) = path.metadata() else { continue };
                #[cfg(windows)]
                if !meta.is_file() || !recent(&meta, now) {
                    continue;
                }
                let mut tail = self.files.remove(&path).unwrap_or_default();
                if tail.update(&path, &meta, Transcript::ingest).is_err() {
                    continue;
                }
                if let Some(row) = tail.state.session(&path, now)
                    && seen.insert(row.id.clone())
                {
                    out.entry(source.provider).or_default().push(row);
                }
                next.insert(path, tail);
            }
        }
        self.files = next;
        #[cfg(windows)]
        {
            self.watches.retain(|root, _| roots.contains(root));
            self.root_ids.retain(|root, _| roots.contains(root));
        }
    }
}

#[derive(Default)]
struct Transcript {
    id: Option<String>,
    agent: Option<String>,
    title: Option<String>,
    name: Option<String>,
    cwd: String,
    model: Option<String>,
    started: Option<DateTime<Utc>>,
    updated: Option<DateTime<Utc>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Event {
    #[serde(rename = "type")]
    kind: String,
    subtype: Option<String>,
    session_id: Option<String>,
    agent_id: Option<String>,
    custom_title: Option<String>,
    agent_name: Option<String>,
    cwd: Option<String>,
    timestamp: Option<DateTime<Utc>>,
    message: Option<Message>,
    params: Option<Message>,
    is_meta: Option<bool>,
    is_api_error_message: Option<bool>,
    prevented_continuation: Option<bool>,
    #[serde(rename = "sourceToolAssistantUUID")]
    tool_parent: Option<String>,
}

#[derive(Deserialize)]
struct Message {
    content: Option<serde_json::Value>,
    model: Option<String>,
    stop_reason: Option<String>,
}

impl Transcript {
    fn ingest(&mut self, line: &str) {
        let Ok(event) = serde_json::from_str::<Event>(line) else {
            return;
        };
        match event.kind.as_str() {
            "custom-title" => {
                self.title = event.custom_title.and_then(thread_name);
                return;
            }
            "agent-name" => {
                self.name = event.agent_name.and_then(thread_name);
                return;
            }
            _ => {}
        }
        let Some(at) = event.timestamp else { return };
        match event.kind.as_str() {
            "user" => {
                if event.tool_parent.is_none()
                    && event
                        .message
                        .as_ref()
                        .and_then(|message| message.content.as_ref())
                        .is_some_and(|content| {
                            let text = match content {
                                serde_json::Value::Array(blocks)
                                    if blocks.len() == 1 && blocks[0]["type"] == "text" =>
                                {
                                    blocks[0]["text"].as_str()
                                }
                                _ => content.as_str(),
                            };
                            matches!(
                                text,
                                Some(
                                    "[Request interrupted by user]"
                                        | "[Request interrupted by user for tool use]"
                                )
                            )
                        })
                {
                    self.started = None;
                    return;
                }
                if event.is_meta == Some(true) {
                    return;
                }
                if event.tool_parent.is_none() && !line.contains("\"tool_result\"") {
                    self.started = Some(at);
                } else {
                    self.started.get_or_insert(at);
                }
            }
            "assistant" => {
                let Some(message) = event.message else { return };
                if event.is_api_error_message == Some(true)
                    || matches!(
                        message.stop_reason.as_deref(),
                        Some(
                            "end_turn"
                                | "stop_sequence"
                                | "max_tokens"
                                | "refusal"
                                | "model_context_window_exceeded"
                        )
                    )
                {
                    self.started = None;
                    return;
                }
                if let Some(model) = message.model {
                    self.model = Some(model);
                }
                self.started.get_or_insert(at);
            }
            "api-request" if self.started.is_some() => {
                if let Some(model) = event.params.and_then(|p| p.model) {
                    self.model = Some(model);
                }
            }
            "call-started" | "progress" if self.started.is_some() => {}
            "system"
                if matches!(
                    event.subtype.as_deref(),
                    Some("turn_duration" | "stop_hook_summary" | "interrupted")
                ) && event.prevented_continuation != Some(true) =>
            {
                self.started = None;
                return;
            }
            _ => return,
        }
        if let Some(id) = event.session_id {
            self.id = Some(id);
        }
        if let Some(agent) = event.agent_id {
            self.agent = Some(agent);
        }
        if let Some(cwd) = event.cwd {
            self.cwd = projects::normalize_cwd(&cwd);
        }
        self.updated = Some(at);
    }

    fn session(&self, path: &Path, now: SystemTime) -> Option<Session> {
        let started = self.started?;
        if !fresh(self.updated?, now) {
            return None;
        }
        let stem = path.file_stem()?.to_str()?;
        let mut id = self.id.as_deref().unwrap_or(stem).to_owned();
        // Sidechains share their parent's sessionId but own a separate log.
        if let Some(agent) = self
            .agent
            .as_deref()
            .or_else(|| stem.strip_prefix("agent-"))
        {
            id.push('/');
            id.push_str(agent);
        }
        Some(Session {
            id,
            started,
            project: projects::resolve(&self.cwd),
            title: self.title.clone().or_else(|| self.name.clone()),
            model: self.model.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    #[test]
    fn quoting_an_interruption_is_a_user_request() {
        let mut transcript = Transcript::default();
        let now = Utc::now();
        transcript.ingest(&json!({"type":"user","timestamp":now,"message":{"content":"What does [Request interrupted by user] mean?"}}).to_string());
        assert_eq!(transcript.started, Some(now));
        transcript.ingest(&json!({"type":"user","timestamp":now,"message":{"content":[{"type":"text","text":"[Request interrupted by user]"}]}}).to_string());
        assert_eq!(transcript.started, None);
    }

    pub(super) fn source(home: &Path) -> Source {
        Source {
            provider: ProviderId::primary(ProviderKind::Claude),
            home: Some(home.to_owned()),
            plan: None,
            excluded_profiles: BTreeSet::new(),
        }
    }

    #[test]
    fn tool_results_continue_the_turn_and_terminal_responses_clear_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("projects/repo");
        fs::create_dir_all(&root).unwrap();
        let mut file = File::create(root.join("session.jsonl")).unwrap();
        let mut scanner = Scanner::default();
        let sources = [source(dir.path())];
        let provider = sources[0].provider;
        let start = Utc::now() - chrono::Duration::seconds(60);
        writeln!(file,"{}",json!({"type":"user","sessionId":"s","timestamp":start,"cwd":"repo","message":{"content":"private"}})).unwrap();
        writeln!(file,"{}",json!({"type":"api-request","sessionId":"s","timestamp":start,"params":{"model":"sonnet"}})).unwrap();
        let rows = scanner.scan(&sources);
        assert_eq!(rows[&provider][0].title, None);
        assert_eq!(rows[&provider][0].model.as_deref(), Some("sonnet"));
        writeln!(
            file,
            "{}",
            json!({"type":"custom-title","customTitle":"Fix tests"})
        )
        .unwrap();
        writeln!(file,"{}",json!({"type":"assistant","timestamp":Utc::now(),"message":{"stop_reason":"tool_use","model":"opus"}})).unwrap();
        writeln!(file,"{}",json!({"type":"user","timestamp":Utc::now(),"message":{"content":[{"type":"tool_result"}]}})).unwrap();
        let rows = scanner.scan(&sources);
        let row = &rows[&provider][0];
        assert_eq!(row.title.as_deref(), Some("Fix tests"));
        assert_eq!(row.model.as_deref(), Some("opus"));
        assert_eq!(row.started, start);
        assert_eq!(row.project.as_ref().unwrap().name, "repo");
        writeln!(
            file,
            "{}",
            json!({"type":"assistant","timestamp":Utc::now(),"message":{"stop_reason":"end_turn"}})
        )
        .unwrap();
        assert!(scanner.scan(&sources).is_empty());
    }

    #[test]
    fn sidechains_remain_distinct_and_cancelled_or_stale_threads_disappear() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("projects/app");
        let agents = root.join("s/subagents");
        fs::create_dir_all(&agents).unwrap();
        let now = Utc::now();
        let start = json!({"type":"user","sessionId":"s","timestamp":now});
        fs::write(root.join("s.jsonl"), format!("{start}\n")).unwrap();
        let mut agent = File::create(agents.join("agent-a.jsonl")).unwrap();
        writeln!(
            agent,
            "{}",
            json!({"type":"user","sessionId":"s","agentId":"a","timestamp":now})
        )
        .unwrap();
        let mut scanner = Scanner::default();
        let sources = [source(temp.path()), source(temp.path())];
        let provider = sources[0].provider;
        assert_eq!(scanner.scan(&sources)[&provider].len(), 2);
        writeln!(agent,"{}",json!({"type":"user","timestamp":now,"message":{"content":"[Request interrupted by user]"}})).unwrap();
        let rows = scanner.scan(&sources);
        assert_eq!(rows[&provider].len(), 1);
        assert_eq!(rows[&provider][0].id, "s");
        let mut stale = Transcript::default();
        stale.ingest(&start.to_string());
        assert!(
            stale
                .session(Path::new("s.jsonl"), SystemTime::from(now) + IDLE)
                .is_none()
        );
    }
}
