//! One asynchronous pass per saved weekly series, independent of token statistics.
use super::{DAY, LimitWindow, ProviderKind, RateLimits, Series};
use crate::{app::event::AppEvent, providers::instances::ProviderInstance, store, usage};
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
    sync::mpsc::Sender,
};

#[derive(Debug, Clone)]
pub struct Import {
    account: Option<String>,
    name: Option<String>,
    series: Series,
}

pub(crate) fn start(
    instance: &ProviderInstance,
    instances: &[ProviderInstance],
    limits: &RateLimits,
    events: Sender<AppEvent>,
) -> bool {
    if crate::platform::paths::fake_sandbox()
        || !matches!(instance.driver, ProviderKind::Codex | ProviderKind::Claude)
        || instance.uses_manual_credential()
        || !limits
            .quota_history
            .iter()
            .any(|s| s.id == "weekly" && !s.imported)
    {
        return false;
    }
    let provider = instance.provider_id();
    let revision = instance.credentials_revision;
    let folder = instance.config_folder();
    if folder.is_none() && !instance.is_primary() {
        return false;
    }
    let label = unique_label(instance, instances);
    let end = limits.sampled_at;
    let account = limits.quota_account.clone();
    let name = limits.account_name.clone();
    std::thread::Builder::new()
        .name("quota-import".into())
        .spawn(move || {
            let result = scan(
                provider.kind(),
                folder.as_deref(),
                account.as_deref(),
                end,
                label.as_deref(),
            )
            .map(|series| Import {
                account,
                name,
                series,
            });
            let _ = events.send(AppEvent::QuotaImported {
                provider,
                revision,
                result,
            });
        })
        .is_ok()
}

// Keep only timestamp, deadline and used percentage. Live observations win ties.
type Samples = BTreeMap<i64, (i64, u8)>;

impl Import {
    pub(crate) fn merge(self, limits: &mut RateLimits) -> bool {
        if self.account != limits.quota_account || self.name != limits.account_name {
            return false;
        }
        let Some(live) = limits
            .quota_history
            .iter_mut()
            .find(|s| s.id == "weekly" && !s.imported)
        else {
            return false;
        };
        let mut samples = Samples::new();
        for cycle in self.series.cycles.iter().chain(&live.cycles) {
            for &(at, used) in &cycle.points {
                samples.insert(at, (cycle.reset, used));
            }
            if let Some(&(_, used)) = cycle.points.last() {
                samples.insert(cycle.last, (cycle.reset, used));
            }
        }
        *live = replay(samples);
        live.imported = true;
        true
    }
}

fn replay(samples: Samples) -> Series {
    let mut series = Series {
        id: "weekly".into(),
        ..Default::default()
    };
    for (at, (reset, used)) in samples {
        series.observe(
            at,
            &LimitWindow {
                used_percent: Some(used),
                resets_at: DateTime::from_timestamp(reset, 0),
                duration_minutes: Some(10080),
            },
        );
    }
    series
}

fn scan(
    kind: ProviderKind,
    folder: Option<&Path>,
    account: Option<&str>,
    end: DateTime<Utc>,
    label: Option<&str>,
) -> Option<Series> {
    let primary = kind == ProviderKind::Codex && folder.is_none();
    let before = primary.then(store::codex_accounts::identity).flatten();
    if primary && (account.is_none() || before.as_ref().map(|id| id.id.as_str()) != account) {
        return None;
    }
    let paths = match kind {
        ProviderKind::Codex => {
            let root = folder.map_or_else(usage::codex_home, Path::to_path_buf);
            usage::collect_codex_session_files(&root)
                .ok()?
                .into_iter()
                .map(|(path, _)| path)
                .collect()
        }
        ProviderKind::Claude => {
            usage::collect_claude_session_files(&usage::claude_projects_roots(folder))
        }
        _ => return None,
    };
    let mut samples = Samples::new();
    let cutoff = end.timestamp() - 30 * DAY;
    for path in paths {
        if path
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|mtime| DateTime::<Utc>::from(mtime).timestamp() < cutoff)
        {
            continue;
        }
        let Ok(file) = File::open(path) else {
            continue;
        };
        let mut reader = BufReader::with_capacity(65536, file);
        let mut line = Vec::new();
        loop {
            line.clear();
            if !matches!(reader.read_until(b'\n', &mut line), Ok(1..)) {
                break;
            }
            if let Some((at, reset, used)) = sample(kind, &line)
                && at >= cutoff
                && at < end.timestamp()
            {
                samples
                    .entry(at)
                    .and_modify(|existing| *existing = (*existing).max((reset, used)))
                    .or_insert((reset, used));
            }
        }
    }
    if let Some(label) = label
        && let Some(dir) = crate::platform::logger::path().and_then(Path::parent)
    {
        read_minibar_logs(dir, label, cutoff, end.timestamp(), &mut samples);
    }
    if primary {
        let after = store::codex_accounts::identity();
        if before != after {
            return None;
        }
        // Reuse Usage's observed login spans. Never guess from the plan or name.
        let attribution = store::with_store(|db| db.codex_attribution()).ok()?;
        if let Some(attribution) = attribution {
            samples.retain(|&at, _| {
                DateTime::from_timestamp(at, 0).is_some_and(|time| {
                    Some(attribution.owner(time, &before, &after, end)) == account
                })
            });
        }
    }
    Some(replay(samples))
}

// Old Minibar logs have a display label only. Include disabled instances
// in the collision check: they may have written the same archived file.
fn unique_label(instance: &ProviderInstance, instances: &[ProviderInstance]) -> Option<String> {
    let label = instance.display_name();
    instances
        .iter()
        .all(|other| other.id == instance.id || other.display_name() != label)
        .then_some(label)
}

fn read_minibar_logs(dir: &Path, label: &str, cutoff: i64, end: i64, samples: &mut Samples) {
    let Ok(entries) = dir.read_dir() else {
        return;
    };
    let prefix = format!("{label} limits received: session used=");
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name != "log.txt" && !crate::platform::logger::is_archive_name(&name.to_string_lossy()) {
            continue;
        }
        if !entry.file_type().is_ok_and(|ty| ty.is_file()) {
            continue;
        }
        let Ok(file) = File::open(entry.path()) else {
            continue;
        };
        for line in BufReader::new(file).lines().map_while(Result::ok) {
            if let Some((at, reset, used)) = minibar_sample(&line, &prefix)
                && (cutoff..end).contains(&at)
            {
                samples.entry(at).or_insert((reset, used));
            }
        }
    }
}

fn minibar_sample(line: &str, prefix: &str) -> Option<(i64, i64, u8)> {
    let (stamp, body) = line.strip_prefix('[')?.split_once("] ")?;
    let (_, weekly) = body
        .strip_prefix(prefix)?
        .split_once("; weekly used=Some(")?;
    let (used, deadline) = weekly.split_once(")%, reset=Some(")?;
    let used = used.parse::<u8>().ok()?;
    let reset = DateTime::parse_from_rfc3339(deadline.strip_suffix(')')?)
        .ok()?
        .timestamp();
    let at = chrono::NaiveDateTime::parse_from_str(stamp, "%Y-%m-%d %H:%M:%S")
        .ok()?
        .and_local_timezone(chrono::Local)
        .single()?
        .timestamp();
    (used <= 100 && reset > at && reset <= at + 7 * DAY + 300).then_some((at, reset, used))
}

fn sample(kind: ProviderKind, line: &[u8]) -> Option<(i64, i64, u8)> {
    let marker = match kind {
        ProviderKind::Codex => "\"rate_limits\"",
        ProviderKind::Claude => "\"quotaLimits\"",
        _ => return None,
    };
    if !std::str::from_utf8(line).ok()?.contains(marker) {
        return None;
    }
    let event: Value = serde_json::from_slice(line).ok()?;
    let at = DateTime::parse_from_rfc3339(event["timestamp"].as_str()?)
        .ok()?
        .timestamp();
    let (reset, used) = match kind {
        ProviderKind::Codex => {
            let payload = &event["payload"];
            let quota = &payload["rate_limits"];
            let weekly = &quota["secondary"];
            if event["type"] != "event_msg"
                || payload["type"] != "token_count"
                || !(quota["limit_id"].is_null() || quota["limit_id"] == "codex")
                || weekly["window_minutes"].as_i64()? != 10080
            {
                return None;
            }
            let used = weekly["used_percent"].as_f64()?;
            if !(0.0..=100.0).contains(&used) {
                return None;
            }
            (weekly["resets_at"].as_i64()?, used as u8)
        }
        ProviderKind::Claude => {
            // Error records confirm exhaustion only. Do not infer a burn
            // curve from token totals, hourly caps or overage rejections.
            let quota = &event["quotaLimits"];
            if event["type"] != "assistant"
                || quota["status"] != "rejected"
                || quota["rateLimitType"] != "seven_day"
            {
                return None;
            }
            (quota["resetsAt"].as_i64()?, 100)
        }
        _ => return None,
    };
    (reset > at && reset <= at + 7 * DAY + 300).then_some((at, reset, used))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ProviderKind::{Claude, Codex};
    use serde_json::json;
    use std::fs;

    const T: i64 = 1600000000;

    fn codex(at: i64, used: f64, reset: i64) -> Value {
        json!({"type":"event_msg","timestamp":DateTime::from_timestamp(at,0).unwrap().to_rfc3339(),
            "payload":{"type":"token_count","rate_limits":{"limit_id":"codex",
            "secondary":{"used_percent":used,"window_minutes":10080,"resets_at":reset}}}})
    }

    #[test]
    fn codex_import_reads_archives_sorts_and_deduplicates_before_replay() {
        let folder = tempfile::tempdir().unwrap();
        let active = folder.path().join("sessions/2026/11");
        let archive = folder.path().join("archived_sessions");
        fs::create_dir_all(&active).unwrap();
        fs::create_dir_all(&archive).unwrap();
        let first = codex(T, 0., T + DAY);
        let second = codex(T + 3600, 99.9, T + DAY);
        let rollover = codex(T + DAY, 5., T + 7 * DAY);
        let expired = codex(T - 31 * DAY, 25., T - 30 * DAY);
        let future = codex(T + 3 * DAY, 19., T + 7 * DAY);
        fs::write(
            archive.join("old.jsonl"),
            format!("{expired}\n{second}\n{first}\n"),
        )
        .unwrap();
        fs::write(
            active.join("new.jsonl"),
            format!("{rollover}\n{second}\n{future}\n{{bad"),
        )
        .unwrap();
        let series = scan(
            Codex,
            Some(folder.path()),
            None,
            DateTime::from_timestamp(T + 2 * DAY, 0).unwrap(),
            None,
        )
        .unwrap();
        assert_eq!(series.cycles.len(), 2);
        assert_eq!(series.cycles[0].points, [(T, 0), (T + 3600, 99)]);
        assert_eq!(series.cycles[1].points, [(T + DAY, 5)]);
    }

    #[test]
    fn rejects_other_pools_wrong_event_types_and_invalid_windows() {
        let original = codex(T, 40., T + DAY);
        for (path, value) in [
            ("/type", json!("response_item")),
            ("/payload/type", json!("agent_message")),
            ("/payload/rate_limits/limit_id", json!("gpt-reserve")),
            ("/payload/rate_limits/secondary/window_minutes", json!(300)),
            ("/payload/rate_limits/secondary/used_percent", json!(-1)),
            ("/payload/rate_limits/secondary/resets_at", json!(T - 1)),
        ] {
            let mut event = original.clone();
            *event.pointer_mut(path).unwrap() = value;
            assert!(sample(Codex, event.to_string().as_bytes()).is_none());
        }
    }

    #[test]
    fn claude_only_recovers_confirmed_weekly_rejections() {
        let folder = tempfile::tempdir().unwrap();
        let projects = folder.path().join("projects/abc/subagents");
        fs::create_dir_all(&projects).unwrap();
        let mut lines = String::new();
        for (index, (status, pool)) in [
            ("rejected", "seven_day"),
            ("rejected", "five_hour"),
            ("allowed", "seven_day"),
            ("rejected", "seven_day_overage_included"),
            ("rejected", "seven_day"),
        ]
        .into_iter()
        .enumerate()
        {
            let event = json!({"type":"assistant","timestamp":DateTime::from_timestamp(T+index as i64,0).unwrap().to_rfc3339(),
                "quotaLimits":{"status":status,"rateLimitType":pool,"resetsAt":T+DAY}});
            let parsed = sample(Claude, event.to_string().as_bytes());
            assert_eq!(parsed.is_some(), index == 0 || index == 4);
            lines.push_str(&format!("{event}\n"));
        }
        fs::write(projects.join("session.jsonl"), lines).unwrap();
        let series = scan(
            Claude,
            Some(folder.path()),
            None,
            DateTime::from_timestamp(T + 2 * DAY, 0).unwrap(),
            None,
        )
        .unwrap();
        assert_eq!(series.cycles.len(), 1);
        assert_eq!(series.cycles[0].points, [(T, 100)]);
    }

    #[test]
    fn minibar_archives_match_one_exact_label_and_local_clock() {
        let mut instance = ProviderInstance::primary(Claude);
        instance.name = "Work".into();
        let mut other = ProviderInstance::primary(Codex);
        other.name = "Work".into();
        other.enabled = false;
        assert_eq!(unique_label(&instance, &[instance.clone(), other]), None);
        let label = unique_label(&instance, std::slice::from_ref(&instance)).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let stamp = DateTime::from_timestamp(T, 0)
            .unwrap()
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
        let reset = DateTime::from_timestamp(T + DAY, 0).unwrap();
        let line = format!(
            "[{stamp}] Work limits received: session used=Some(9)%, reset=None; weekly used=Some(44)%, reset=Some({reset:?})"
        );
        fs::write(folder.path().join("2026-12-10_12-00-00-log.txt"), &line).unwrap();
        fs::write(
            folder.path().join("log.txt"),
            line.replace("Work", "Work 2").replace("44", "88"),
        )
        .unwrap();
        let mut samples = Samples::new();
        read_minibar_logs(folder.path(), &label, T, T + 1, &mut samples);
        assert_eq!(samples, BTreeMap::from([(T, (T + DAY, 44))]));
        samples.clear();
        read_minibar_logs(folder.path(), "Wor", T, T + 1, &mut samples);
        assert!(samples.is_empty());
    }

    #[test]
    fn late_results_merge_once_and_cannot_replace_new_login_or_live_data() {
        let import = Import {
            name: None,
            account: Some("first".into()),
            series: replay(BTreeMap::from([
                (T, (T + DAY, 10)),
                (T + 3600, (T + DAY, 15)),
            ])),
        };
        let mut live = RateLimits {
            quota_account: Some("other".into()),
            quota_history: vec![replay(BTreeMap::from([
                (T + 3600, (T + DAY, 20)),
                (T + 7200, (T + DAY, 30)),
            ]))],
            ..Default::default()
        };
        assert!(!import.clone().merge(&mut live));
        live.quota_account = Some("first".into());
        assert!(import.clone().merge(&mut live));
        assert_eq!(
            live.quota_history[0].cycles[0].points,
            [(T, 10), (T + 3600, 20), (T + 7200, 30)]
        );
        let mut restored = serde_json::from_str(&serde_json::to_string(&live).unwrap()).unwrap();
        assert!(!import.merge(&mut restored));
    }
}
