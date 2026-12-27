//! One asynchronous pass per saved quota series, independent of token statistics.
use super::{
    DAY, LimitWindow, ProviderKind, RateLimits, SESSION_SERIES_ID, Series, WEEKLY_SERIES_ID,
};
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

const FIVE_HOUR_SECONDS: i64 = 5 * 3600;
const FIVE_HOUR_MINUTES: u32 = 300;
const WEEKLY_MINUTES: u32 = 10080;

#[derive(Debug, Clone)]
pub struct Import {
    kind: ProviderKind,
    account: Option<String>,
    name: Option<String>,
    weekly: Option<Series>,
    session: Option<Series>,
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
        || limits.sampled_at.timestamp() <= 0
    {
        return false;
    }
    let need_weekly = !limits
        .quota_history
        .iter()
        .any(|s| s.id == WEEKLY_SERIES_ID && s.imported);
    let need_session = !limits
        .quota_history
        .iter()
        .any(|s| s.id == SESSION_SERIES_ID && s.imported);
    if !need_weekly && !need_session {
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
                need_weekly,
                need_session,
            )
            .map(|(weekly, session)| Import {
                kind: provider.kind(),
                account,
                name,
                weekly,
                session,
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

#[derive(Default)]
struct ExtractedSamples {
    weekly: Option<(i64, i64, u8)>,
    session: Option<(i64, i64, u8)>,
}

impl Import {
    pub(crate) fn merge(self, limits: &mut RateLimits) -> bool {
        if self.account != limits.quota_account || self.name != limits.account_name {
            return false;
        }
        let merged_weekly = merge_series(
            self.kind,
            limits,
            WEEKLY_SERIES_ID,
            WEEKLY_MINUTES,
            self.weekly,
        );
        let merged_session = merge_series(
            self.kind,
            limits,
            SESSION_SERIES_ID,
            FIVE_HOUR_MINUTES,
            self.session,
        );
        merged_weekly | merged_session
    }
}

fn merge_series(
    kind: ProviderKind,
    limits: &mut RateLimits,
    id: &str,
    duration_minutes: u32,
    imported_series: Option<Series>,
) -> bool {
    let Some(imported_series) = imported_series else {
        return false;
    };
    let existing = limits.quota_history.iter().position(|s| s.id == id);
    if let Some(index) = existing
        && limits.quota_history[index].imported
    {
        return false;
    }
    let live_cycles = existing
        .map(|index| limits.quota_history[index].cycles.as_slice())
        .unwrap_or(&[]);
    let mut samples = Samples::new();
    for cycle in imported_series.cycles.iter().chain(live_cycles) {
        for &(at, used) in &cycle.points {
            samples.insert(at, (cycle.reset, used));
        }
        if let Some(&(_, used)) = cycle.points.last() {
            samples.insert(cycle.last, (cycle.reset, used));
        }
    }
    let mut merged = replay(kind, id, duration_minutes, samples);
    merged.imported = true;
    if let Some(index) = existing {
        limits.quota_history[index] = merged;
    } else {
        limits.quota_history.push(merged);
    }
    true
}

fn replay(kind: ProviderKind, id: &str, duration_minutes: u32, samples: Samples) -> Series {
    let mut series = Series {
        id: id.into(),
        ..Default::default()
    };
    for (at, (reset, used)) in samples {
        let window = LimitWindow {
            used_percent: Some(used),
            resets_at: DateTime::from_timestamp(reset, 0),
            duration_minutes: Some(duration_minutes),
        };
        if kind != ProviderKind::Codex || !series.is_replay(at, &window) {
            series.observe(at, &window);
        }
    }
    series
}

fn scan(
    kind: ProviderKind,
    folder: Option<&Path>,
    account: Option<&str>,
    end: DateTime<Utc>,
    label: Option<&str>,
    need_weekly: bool,
    need_session: bool,
) -> Option<(Option<Series>, Option<Series>)> {
    if !need_weekly && !need_session {
        return None;
    }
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
    let mut weekly_samples = Samples::new();
    let mut session_samples = Samples::new();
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
            let extracted = sample_line(kind, &line);
            if need_weekly
                && let Some((at, reset, used)) = extracted.weekly
                && at >= cutoff
                && at < end.timestamp()
            {
                weekly_samples
                    .entry(at)
                    .and_modify(|existing| *existing = (*existing).max((reset, used)))
                    .or_insert((reset, used));
            }
            if need_session
                && let Some((at, reset, used)) = extracted.session
                && at >= cutoff
                && at < end.timestamp()
            {
                session_samples
                    .entry(at)
                    .and_modify(|existing| *existing = (*existing).max((reset, used)))
                    .or_insert((reset, used));
            }
        }
    }
    if let Some(label) = label
        && let Some(dir) = crate::platform::logger::path().and_then(Path::parent)
    {
        read_minibar_logs(
            dir,
            kind,
            label,
            cutoff,
            end.timestamp(),
            need_weekly.then_some(&mut weekly_samples),
            need_session.then_some(&mut session_samples),
        );
    }
    if primary {
        let after = store::codex_accounts::identity();
        if before != after {
            return None;
        }
        // Reuse Usage's observed login spans. Never guess from the plan or name.
        let attribution = store::with_store(|db| db.codex_attribution()).ok()?;
        if let Some(attribution) = attribution {
            let keep = |at: &i64, _: &mut (i64, u8)| {
                DateTime::from_timestamp(*at, 0).is_some_and(|time| {
                    Some(attribution.owner(time, &before, &after, end)) == account
                })
            };
            weekly_samples.retain(keep);
            session_samples.retain(keep);
        }
    }
    let weekly =
        need_weekly.then(|| replay(kind, WEEKLY_SERIES_ID, WEEKLY_MINUTES, weekly_samples));
    let session =
        need_session.then(|| replay(kind, SESSION_SERIES_ID, FIVE_HOUR_MINUTES, session_samples));
    Some((weekly, session))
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

fn read_minibar_logs(
    dir: &Path,
    kind: ProviderKind,
    label: &str,
    cutoff: i64,
    end: i64,
    mut weekly_samples: Option<&mut Samples>,
    mut session_samples: Option<&mut Samples>,
) {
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
            let extracted = minibar_sample(kind, &line, &prefix);
            if let Some(samples) = weekly_samples.as_deref_mut()
                && let Some((at, reset, used)) = extracted.weekly
                && (cutoff..end).contains(&at)
            {
                samples.entry(at).or_insert((reset, used));
            }
            if let Some(samples) = session_samples.as_deref_mut()
                && let Some((at, reset, used)) = extracted.session
                && (cutoff..end).contains(&at)
            {
                samples.entry(at).or_insert((reset, used));
            }
        }
    }
}

fn parse_minibar_window(part: &str) -> Option<(u8, i64)> {
    let used = part.strip_prefix("Some(")?;
    let (used, deadline) = used.split_once(")%, reset=Some(")?;
    let used = used.parse::<u8>().ok()?;
    let reset = DateTime::parse_from_rfc3339(deadline.strip_suffix(')')?)
        .ok()?
        .timestamp();
    Some((used, reset))
}

fn minibar_sample(kind: ProviderKind, line: &str, prefix: &str) -> ExtractedSamples {
    let mut extracted = ExtractedSamples::default();
    let Some((stamp, body)) = line.strip_prefix('[').and_then(|s| s.split_once("] ")) else {
        return extracted;
    };
    let Some(rest) = body.strip_prefix(prefix) else {
        return extracted;
    };
    let Some((session_part, weekly_part)) = rest.split_once("; weekly used=") else {
        return extracted;
    };
    let Some(at) = chrono::NaiveDateTime::parse_from_str(stamp, "%Y-%m-%d %H:%M:%S")
        .ok()
        .and_then(|dt| dt.and_local_timezone(chrono::Local).single())
        .map(|dt| dt.timestamp())
    else {
        return extracted;
    };
    if let Some((used, reset)) = parse_minibar_window(weekly_part)
        && used <= 100
        && reset > at
        && reset <= at + 7 * DAY + 300
    {
        extracted.weekly = Some((at, reset, used));
    }
    if let Some((used, reset)) = parse_minibar_window(session_part)
        && used <= 100
        && reset > at
        && reset <= at + FIVE_HOUR_SECONDS + 300
        && !(kind == ProviderKind::Codex
            && used == 0
            && (reset - at - FIVE_HOUR_SECONDS).abs() <= 300)
    {
        extracted.session = Some((at, reset, used));
    }
    extracted
}

fn sample_line(kind: ProviderKind, line: &[u8]) -> ExtractedSamples {
    let mut extracted = ExtractedSamples::default();
    let marker = match kind {
        ProviderKind::Codex => "\"rate_limits\"",
        ProviderKind::Claude => "\"quotaLimits\"",
        _ => return extracted,
    };
    let Ok(text) = std::str::from_utf8(line) else {
        return extracted;
    };
    if !text.contains(marker) {
        return extracted;
    }
    let Ok(event) = serde_json::from_str::<Value>(text) else {
        return extracted;
    };
    let Some(at) = event["timestamp"]
        .as_str()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.timestamp())
    else {
        return extracted;
    };
    match kind {
        ProviderKind::Codex => {
            let payload = &event["payload"];
            let quota = &payload["rate_limits"];
            if event["type"] != "event_msg"
                || payload["type"] != "token_count"
                || !(quota["limit_id"].is_null() || quota["limit_id"] == "codex")
            {
                return extracted;
            }
            let weekly = &quota["secondary"];
            if weekly["window_minutes"].as_i64() == Some(i64::from(WEEKLY_MINUTES))
                && let Some(used) = weekly["used_percent"].as_f64()
                && (0.0..=100.0).contains(&used)
                && let Some(reset) = weekly["resets_at"].as_i64()
                && reset > at
                && reset <= at + 7 * DAY + 300
            {
                extracted.weekly = Some((at, reset, used as u8));
            }
            let primary = &quota["primary"];
            if primary["window_minutes"].as_i64() == Some(i64::from(FIVE_HOUR_MINUTES))
                && let Some(used) = primary["used_percent"].as_f64()
                && (0.0..=100.0).contains(&used)
                && let Some(reset) = primary["resets_at"].as_i64()
                && reset > at
                && reset <= at + FIVE_HOUR_SECONDS + 300
            {
                let used = used as u8;
                if !(used == 0 && (reset - at - FIVE_HOUR_SECONDS).abs() <= 300) {
                    extracted.session = Some((at, reset, used));
                }
            }
        }
        ProviderKind::Claude => {
            // Error records confirm exhaustion only. Do not infer a burn
            // curve from token totals, hourly caps or overage rejections.
            let quota = &event["quotaLimits"];
            if event["type"] != "assistant" || quota["status"] != "rejected" {
                return extracted;
            }
            let Some(reset) = quota["resetsAt"].as_i64() else {
                return extracted;
            };
            match quota["rateLimitType"].as_str() {
                Some("seven_day") if reset > at && reset <= at + 7 * DAY + 300 => {
                    extracted.weekly = Some((at, reset, 100));
                }
                Some("five_hour") if reset > at && reset <= at + FIVE_HOUR_SECONDS + 300 => {
                    extracted.session = Some((at, reset, 100));
                }
                _ => {}
            }
        }
        _ => {}
    }
    extracted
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

    fn codex_both(
        at: i64,
        session_used: f64,
        session_reset: i64,
        weekly_used: f64,
        weekly_reset: i64,
    ) -> Value {
        json!({"type":"event_msg","timestamp":DateTime::from_timestamp(at,0).unwrap().to_rfc3339(),
            "payload":{"type":"token_count","rate_limits":{"limit_id":"codex",
            "primary":{"used_percent":session_used,"window_minutes":300,"resets_at":session_reset},
            "secondary":{"used_percent":weekly_used,"window_minutes":10080,"resets_at":weekly_reset}}}})
    }

    #[test]
    fn archived_codex_polls_replay_one_reset_despite_a_stale_replica() {
        let old = T + 6 * DAY;
        let new = T + 7 * DAY;
        let samples = Samples::from([
            (T, (old, 99)),
            (T + 63, (new, 0)),
            (T + 125, (new + 1, 0)),
            (T + 187, (old, 99)),
            (T + 249, (old, 99)),
            (T + 311, (old, 99)),
            (T + 374, (new, 0)),
            (T + 811, (new, 1)),
        ]);
        let series = replay(Codex, WEEKLY_SERIES_ID, WEEKLY_MINUTES, samples);
        assert_eq!(series.cycles.len(), 2);
        assert_eq!(series.cycles[1].points, [(T + 63, 0), (T + 811, 1)]);
        assert_eq!(series.cycles[1].reset, new);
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
        let (weekly, session) = scan(
            Codex,
            Some(folder.path()),
            None,
            DateTime::from_timestamp(T + 2 * DAY, 0).unwrap(),
            None,
            true,
            true,
        )
        .unwrap();
        let weekly = weekly.unwrap();
        assert_eq!(weekly.cycles.len(), 2);
        assert_eq!(weekly.cycles[0].points, [(T, 0), (T + 3600, 99)]);
        assert_eq!(weekly.cycles[1].points, [(T + DAY, 5)]);
        assert!(session.unwrap().cycles.is_empty());
    }

    #[test]
    fn codex_import_recovers_five_hour_sessions_and_skips_unactivated_placeholders() {
        let folder = tempfile::tempdir().unwrap();
        let active = folder.path().join("sessions/2026/11");
        fs::create_dir_all(&active).unwrap();
        let unactivated = codex_both(T, 0., T + FIVE_HOUR_SECONDS, 5., T + 7 * DAY);
        let first = codex_both(T + 1800, 12., T + FIVE_HOUR_SECONDS, 10., T + 7 * DAY);
        let second = codex_both(T + 3600, 48., T + FIVE_HOUR_SECONDS, 15., T + 7 * DAY);
        let next_session = codex_both(T + 6 * 3600, 20., T + 11 * 3600, 18., T + 7 * DAY);
        fs::write(
            active.join("session.jsonl"),
            format!("{unactivated}\n{first}\n{second}\n{next_session}\n"),
        )
        .unwrap();
        let (weekly, session) = scan(
            Codex,
            Some(folder.path()),
            None,
            DateTime::from_timestamp(T + DAY, 0).unwrap(),
            None,
            true,
            true,
        )
        .unwrap();
        let weekly = weekly.unwrap();
        let session = session.unwrap();
        assert_eq!(weekly.cycles.len(), 1);
        assert_eq!(session.cycles.len(), 2);
        assert_eq!(session.cycles[0].points, [(T + 1800, 12), (T + 3600, 48)]);
        assert_eq!(session.cycles[1].points, [(T + 6 * 3600, 20)]);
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
            assert!(
                sample_line(Codex, event.to_string().as_bytes())
                    .weekly
                    .is_none()
            );
        }
    }

    #[test]
    fn claude_only_recovers_confirmed_weekly_and_five_hour_rejections() {
        let folder = tempfile::tempdir().unwrap();
        let projects = folder.path().join("projects/abc/subagents");
        fs::create_dir_all(&projects).unwrap();
        let mut lines = String::new();
        for (index, (status, pool, reset)) in [
            ("rejected", "seven_day", T + DAY),
            ("rejected", "five_hour", T + FIVE_HOUR_SECONDS),
            ("allowed", "seven_day", T + DAY),
            ("rejected", "seven_day_overage_included", T + DAY),
            ("rejected", "seven_day", T + DAY),
            ("rejected", "five_hour", T + 2 * DAY),
        ]
        .into_iter()
        .enumerate()
        {
            let event = json!({"type":"assistant","timestamp":DateTime::from_timestamp(T+index as i64,0).unwrap().to_rfc3339(),
                "quotaLimits":{"status":status,"rateLimitType":pool,"resetsAt":reset}});
            let parsed = sample_line(Claude, event.to_string().as_bytes());
            assert_eq!(parsed.weekly.is_some(), index == 0 || index == 4);
            assert_eq!(parsed.session.is_some(), index == 1);
            lines.push_str(&format!("{event}\n"));
        }
        fs::write(projects.join("session.jsonl"), lines).unwrap();
        let (weekly, session) = scan(
            Claude,
            Some(folder.path()),
            None,
            DateTime::from_timestamp(T + 2 * DAY, 0).unwrap(),
            None,
            true,
            true,
        )
        .unwrap();
        let weekly = weekly.unwrap();
        let session = session.unwrap();
        assert_eq!(weekly.cycles.len(), 1);
        assert_eq!(weekly.cycles[0].points, [(T, 100)]);
        assert_eq!(session.cycles.len(), 1);
        assert_eq!(session.cycles[0].points, [(T + 1, 100)]);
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
        let stamp_later = DateTime::from_timestamp(T + 60, 0)
            .unwrap()
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
        let reset = DateTime::from_timestamp(T + DAY, 0).unwrap();
        let session_reset = DateTime::from_timestamp(T + FIVE_HOUR_SECONDS, 0).unwrap();
        let line1 = format!(
            "[{stamp}] Work limits received: session used=Some(9)%, reset=None; weekly used=Some(44)%, reset=Some({reset:?})"
        );
        let line2 = format!(
            "[{stamp_later}] Work limits received: session used=Some(14)%, reset=Some({session_reset:?}); weekly used=Some(45)%, reset=Some({reset:?})"
        );
        fs::write(
            folder.path().join("2026-12-10_12-00-00-log.txt"),
            format!("{line1}\n{line2}\n"),
        )
        .unwrap();
        fs::write(
            folder.path().join("log.txt"),
            line1.replace("Work", "Work 2").replace("44", "88"),
        )
        .unwrap();
        let mut weekly_samples = Samples::new();
        let mut session_samples = Samples::new();
        read_minibar_logs(
            folder.path(),
            Claude,
            &label,
            T,
            T + 120,
            Some(&mut weekly_samples),
            Some(&mut session_samples),
        );
        assert_eq!(
            weekly_samples,
            BTreeMap::from([(T, (T + DAY, 44)), (T + 60, (T + DAY, 45))])
        );
        assert_eq!(
            session_samples,
            BTreeMap::from([(T + 60, (T + FIVE_HOUR_SECONDS, 14))])
        );
        weekly_samples.clear();
        session_samples.clear();
        read_minibar_logs(
            folder.path(),
            Claude,
            "Wor",
            T,
            T + 120,
            Some(&mut weekly_samples),
            Some(&mut session_samples),
        );
        assert!(weekly_samples.is_empty());
        assert!(session_samples.is_empty());
    }

    #[test]
    fn late_results_merge_once_and_cannot_replace_new_login_or_live_data() {
        let import = Import {
            kind: ProviderKind::Codex,
            name: None,
            account: Some("first".into()),
            weekly: Some(replay(
                ProviderKind::Codex,
                WEEKLY_SERIES_ID,
                WEEKLY_MINUTES,
                BTreeMap::from([(T, (T + DAY, 10)), (T + 3600, (T + DAY, 15))]),
            )),
            session: Some(replay(
                ProviderKind::Codex,
                SESSION_SERIES_ID,
                FIVE_HOUR_MINUTES,
                BTreeMap::from([(T, (T + FIVE_HOUR_SECONDS, 25))]),
            )),
        };
        let mut live = RateLimits {
            quota_account: Some("other".into()),
            quota_history: vec![replay(
                ProviderKind::Codex,
                WEEKLY_SERIES_ID,
                WEEKLY_MINUTES,
                BTreeMap::from([(T + 3600, (T + DAY, 20)), (T + 7200, (T + DAY, 30))]),
            )],
            ..Default::default()
        };
        assert!(!import.clone().merge(&mut live));
        live.quota_account = Some("first".into());
        assert!(import.clone().merge(&mut live));
        assert_eq!(
            live.quota_history[0].cycles[0].points,
            [(T, 10), (T + 3600, 20), (T + 7200, 30)]
        );
        let session = live
            .quota_history
            .iter()
            .find(|s| s.id == SESSION_SERIES_ID)
            .unwrap();
        assert!(session.imported);
        assert_eq!(session.cycles[0].points, [(T, 25)]);
        let mut restored = serde_json::from_str(&serde_json::to_string(&live).unwrap()).unwrap();
        assert!(!import.merge(&mut restored));
    }

    #[test]
    fn upgraded_install_imports_session_without_overwriting_already_imported_weekly() {
        let mut existing_weekly = replay(
            ProviderKind::Codex,
            WEEKLY_SERIES_ID,
            WEEKLY_MINUTES,
            BTreeMap::from([(T, (T + DAY, 50))]),
        );
        existing_weekly.imported = true;
        let mut limits = RateLimits {
            quota_account: Some("acct".into()),
            quota_history: vec![existing_weekly.clone()],
            ..Default::default()
        };
        let import = Import {
            kind: ProviderKind::Codex,
            account: Some("acct".into()),
            name: None,
            weekly: None,
            session: Some(replay(
                ProviderKind::Codex,
                SESSION_SERIES_ID,
                FIVE_HOUR_MINUTES,
                Samples::new(),
            )),
        };
        assert!(import.clone().merge(&mut limits));
        assert_eq!(limits.quota_history[0], existing_weekly);
        let session = limits
            .quota_history
            .iter()
            .find(|s| s.id == SESSION_SERIES_ID)
            .unwrap();
        assert!(session.imported);
        assert!(session.cycles.is_empty());
        assert!(!import.merge(&mut limits));
    }
}
