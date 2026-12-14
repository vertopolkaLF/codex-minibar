//! Quota window observations travel with the persisted instance snapshot.
//! No token-to-quota conversion or additional network requests.
use super::limits::{GPT_RESERVE_LIMIT_ID, LimitWindow, RateLimits};
use crate::providers::registry::{
    ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID, ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID,
    CLAUDE_CLOUD_SESSION_CREDITS_LIMIT_ID, COMMAND_CODE_MONTHLY_LIMIT_ID,
    OPENCODE_GO_MONTHLY_LIMIT_ID, ProviderKind,
};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::HashSet};

pub mod backfill;

const DAY: i64 = 86400;
const DEFAULT_RETENTION_DAYS: i64 = 30;
const MONTHLY_RETENTION_DAYS: i64 = 180;
const SHORT_WINDOW_MAX_MINUTES: u32 = 12 * 60;
const MONTHLY_WINDOW_MIN_MINUTES: u32 = 14 * 24 * 60;
const SHORT_BUCKET_SECONDS: i64 = 300;
const LONG_BUCKET_SECONDS: i64 = 900;
const MAX_LONG_CYCLES: usize = 30;
const MAX_SHORT_CYCLES: usize = 180;

pub const SESSION_SERIES_ID: &str = "session";
pub const WEEKLY_SERIES_ID: &str = "weekly";
pub const ANTIGRAVITY_GEMINI_SESSION_SERIES_ID: &str = "antigravity-gemini-5h";
pub const ANTIGRAVITY_THIRD_PARTY_SESSION_SERIES_ID: &str = "antigravity-3p-5h";
pub const ADDITIONAL_SERIES_PREFIX: &str = "additional:";

pub fn additional_series_id(limit_id: &str) -> String {
    format!("{ADDITIONAL_SERIES_PREFIX}{limit_id}")
}

pub fn opencode_go_key_session_id(key_id: &str) -> String {
    format!("key:{key_id}:session")
}

pub fn opencode_go_key_monthly_id(key_id: &str) -> String {
    format!("key:{key_id}:monthly")
}

pub fn is_default_series(kind: ProviderKind, id: &str) -> bool {
    match kind {
        ProviderKind::Antigravity => id == ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID,
        ProviderKind::OpenCodeGo => {
            id == WEEKLY_SERIES_ID
                || (!id.starts_with("key:")
                    && !id.starts_with(ADDITIONAL_SERIES_PREFIX)
                    && id != SESSION_SERIES_ID)
        }
        _ => id == WEEKLY_SERIES_ID,
    }
}

pub fn is_trackable_additional(kind: ProviderKind, limit_id: &str) -> bool {
    !(kind == ProviderKind::Claude && limit_id == CLAUDE_CLOUD_SESSION_CREDITS_LIMIT_ID)
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Series {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub cycles: Vec<Cycle>,
    #[serde(default)]
    pub imported: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cycle {
    pub reset: i64,
    pub last: i64,
    // Timestamp and percent used. Retain changes, not identical polls.
    pub points: Vec<(i64, u8)>,
}

pub fn supported(kind: ProviderKind) -> bool {
    matches!(
        kind,
        ProviderKind::Codex
            | ProviderKind::Claude
            | ProviderKind::CommandCode
            | ProviderKind::Muse
            | ProviderKind::OpenCodeGo
            | ProviderKind::Antigravity
    )
}

fn unactivated_guarded(window: &LimitWindow, unactivated: bool) -> &LimitWindow {
    static EMPTY: LimitWindow = LimitWindow {
        used_percent: None,
        resets_at: None,
        duration_minutes: None,
    };
    if unactivated && window.used_percent == Some(0) {
        &EMPTY
    } else {
        window
    }
}

fn canonical_additional_window<'a>(
    kind: ProviderKind,
    limits: &'a RateLimits,
    limit_id: &str,
    raw: &'a LimitWindow,
) -> Cow<'a, LimitWindow> {
    if kind == ProviderKind::Codex
        && limit_id.eq_ignore_ascii_case(GPT_RESERVE_LIMIT_ID)
        && limits.secondary.resets_at.is_some()
    {
        let mut window = raw.clone();
        window.resets_at = limits.secondary.resets_at;
        if limits.secondary.duration_minutes.is_some() {
            window.duration_minutes = limits.secondary.duration_minutes;
        }
        return Cow::Owned(window);
    }
    Cow::Borrowed(raw)
}

fn stored_additional_title(kind: ProviderKind, limit_id: &str, title: &str) -> Option<String> {
    let known = (kind == ProviderKind::Codex
        && limit_id.eq_ignore_ascii_case(GPT_RESERVE_LIMIT_ID))
        || limit_id == COMMAND_CODE_MONTHLY_LIMIT_ID
        || limit_id == OPENCODE_GO_MONTHLY_LIMIT_ID;
    if known {
        return None;
    }
    let trimmed = title.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn is_monthly_series(id: &str, window: &LimitWindow, series: &Series) -> bool {
    window
        .duration_minutes
        .is_some_and(|minutes| minutes > MONTHLY_WINDOW_MIN_MINUTES)
        || id == additional_series_id(COMMAND_CODE_MONTHLY_LIMIT_ID)
        || id == additional_series_id(OPENCODE_GO_MONTHLY_LIMIT_ID)
        || (id.starts_with("key:") && id.ends_with(":monthly"))
        || series.cycles.last().is_some_and(|cycle| {
            cycle.points.first().is_some_and(|&(start, _)| {
                cycle.reset - start > i64::from(MONTHLY_WINDOW_MIN_MINUTES) * 60
            })
        })
}

fn retention_days_for(id: &str, window: &LimitWindow, series: &Series) -> i64 {
    if is_monthly_series(id, window, series) {
        MONTHLY_RETENTION_DAYS
    } else {
        DEFAULT_RETENTION_DAYS
    }
}

fn window_for_series<'a>(
    kind: ProviderKind,
    limits: &'a RateLimits,
    id: &str,
) -> Option<Cow<'a, LimitWindow>> {
    match kind {
        ProviderKind::Antigravity => match id {
            ANTIGRAVITY_GEMINI_SESSION_SERIES_ID => Some(Cow::Borrowed(unactivated_guarded(
                &limits.primary,
                limits.primary_window_is_unactivated,
            ))),
            ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID | ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID => {
                limits.additional_window(id).map(Cow::Borrowed)
            }
            ANTIGRAVITY_THIRD_PARTY_SESSION_SERIES_ID => Some(Cow::Borrowed(unactivated_guarded(
                &limits.secondary,
                limits.secondary_window_is_unactivated,
            ))),
            _ => id
                .strip_prefix(ADDITIONAL_SERIES_PREFIX)
                .and_then(|limit_id| limits.additional_window(limit_id))
                .map(Cow::Borrowed),
        },
        ProviderKind::OpenCodeGo if !limits.opencode_go_keys.is_empty() => {
            if let Some(key_id) = id
                .strip_prefix("key:")
                .and_then(|rest| rest.strip_suffix(":session"))
            {
                return limits
                    .opencode_go_keys
                    .iter()
                    .find(|key| key.id == key_id && key.error.is_none())
                    .map(|key| Cow::Borrowed(&key.rolling));
            }
            if let Some(key_id) = id
                .strip_prefix("key:")
                .and_then(|rest| rest.strip_suffix(":monthly"))
            {
                return limits
                    .opencode_go_keys
                    .iter()
                    .find(|key| key.id == key_id && key.error.is_none())
                    .and_then(|key| key.monthly.as_ref().map(Cow::Borrowed));
            }
            limits
                .opencode_go_keys
                .iter()
                .find(|key| key.id == id && key.error.is_none())
                .map(|key| Cow::Borrowed(&key.weekly))
        }
        _ => match id {
            WEEKLY_SERIES_ID => Some(Cow::Borrowed(&limits.secondary)),
            SESSION_SERIES_ID => Some(Cow::Borrowed(unactivated_guarded(
                &limits.primary,
                limits.primary_window_is_unactivated,
            ))),
            _ => id
                .strip_prefix(ADDITIONAL_SERIES_PREFIX)
                .and_then(|limit_id| {
                    limits
                        .additional_window(limit_id)
                        .map(|window| canonical_additional_window(kind, limits, limit_id, window))
                }),
        },
    }
}

pub fn record(kind: ProviderKind, previous: &RateLimits, next: &RateLimits) -> Vec<Series> {
    if !supported(kind) || next.sampled_at.timestamp() <= 0 {
        return vec![];
    }
    let same = match (&previous.quota_account, &next.quota_account) {
        (Some(a), Some(b)) => a == b,
        (None, None) => previous.account_name == next.account_name,
        _ => false,
    };
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    let mut observe = |id: &str, title: Option<String>, window: &LimitWindow| {
        if !seen.insert(id.to_owned()) {
            return;
        }
        let mut series = previous
            .quota_history
            .iter()
            .find(|s| same && s.id == id)
            .cloned()
            .unwrap_or_else(|| Series {
                id: id.into(),
                title: title.clone(),
                cycles: vec![],
                // Logs in a shared folder cannot identify older Claude logins.
                imported: !same
                    && previous.sampled_at.timestamp() > 0
                    && (kind == ProviderKind::Claude || previous.quota_account.is_some()),
            });
        if title.is_some() {
            series.title = title;
        }
        let retention_days = retention_days_for(id, window, &series);
        // Existing installations already have one saved snapshot.
        if same
            && series.cycles.is_empty()
            && previous.sampled_at < next.sampled_at
            && let Some(prior) = window_for_series(kind, previous, id)
        {
            let prior_retention = retention_days_for(id, prior.as_ref(), &series);
            series.observe_with_retention(
                previous.sampled_at.timestamp(),
                prior.as_ref(),
                prior_retention.max(retention_days),
            );
        }
        series.observe_with_retention(next.sampled_at.timestamp(), window, retention_days);
        let keep_imported_marker = series.imported
            && matches!(kind, ProviderKind::Codex | ProviderKind::Claude)
            && matches!(id, WEEKLY_SERIES_ID | SESSION_SERIES_ID);
        if !series.cycles.is_empty() || keep_imported_marker {
            result.push(series);
        }
    };
    let empty = LimitWindow::default();
    match kind {
        ProviderKind::Antigravity => {
            observe(
                ANTIGRAVITY_GEMINI_SESSION_SERIES_ID,
                None,
                unactivated_guarded(&next.primary, next.primary_window_is_unactivated),
            );
            observe(
                ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID,
                None,
                next.additional_window(ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID)
                    .unwrap_or(&empty),
            );
            observe(
                ANTIGRAVITY_THIRD_PARTY_SESSION_SERIES_ID,
                None,
                unactivated_guarded(&next.secondary, next.secondary_window_is_unactivated),
            );
            observe(
                ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID,
                None,
                next.additional_window(ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID)
                    .unwrap_or(&empty),
            );
            for limit in &next.additional_limits {
                if limit.id == ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID
                    || limit.id == ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID
                    || !is_trackable_additional(kind, &limit.id)
                {
                    continue;
                }
                let id = additional_series_id(&limit.id);
                let title = stored_additional_title(kind, &limit.id, &limit.title);
                observe(&id, title, &limit.window);
            }
        }
        ProviderKind::OpenCodeGo if !next.opencode_go_keys.is_empty() => {
            for key in &next.opencode_go_keys {
                let session_id = opencode_go_key_session_id(&key.id);
                let monthly_id = opencode_go_key_monthly_id(&key.id);
                if key.error.is_none() {
                    observe(&session_id, None, &key.rolling);
                    observe(&key.id, None, &key.weekly);
                    observe(&monthly_id, None, key.monthly.as_ref().unwrap_or(&empty));
                } else {
                    observe(&session_id, None, &empty);
                    observe(&key.id, None, &empty);
                    observe(&monthly_id, None, &empty);
                }
            }
        }
        _ => {
            observe(WEEKLY_SERIES_ID, None, &next.secondary);
            observe(
                SESSION_SERIES_ID,
                None,
                unactivated_guarded(&next.primary, next.primary_window_is_unactivated),
            );
            for limit in &next.additional_limits {
                if !is_trackable_additional(kind, &limit.id) {
                    continue;
                }
                let id = additional_series_id(&limit.id);
                let title = stored_additional_title(kind, &limit.id, &limit.title);
                let window = canonical_additional_window(kind, next, &limit.id, &limit.window);
                observe(&id, title, window.as_ref());
            }
        }
    }
    if same {
        for prev in &previous.quota_history {
            if let Some(raw_id) = prev.id.strip_prefix(ADDITIONAL_SERIES_PREFIX)
                && is_trackable_additional(kind, raw_id)
            {
                observe(&prev.id, None, &empty);
            }
        }
    }
    result
}

impl Series {
    fn observe(&mut self, now: i64, window: &LimitWindow) {
        self.observe_with_retention(now, window, DEFAULT_RETENTION_DAYS);
    }

    fn observe_with_retention(&mut self, now: i64, window: &LimitWindow, retention_days: i64) {
        if self.cycles.last().is_some_and(|c| c.last >= now) {
            return;
        }
        let cutoff = now - retention_days * DAY;
        self.cycles
            .retain(|c| c.last >= cutoff && !c.points.is_empty());
        if let Some(first) = self.cycles.first_mut() {
            let older = first.points.partition_point(|p| p.0 < cutoff);
            if older > 0 {
                first.points.drain(..older - 1);
                first.points[0].0 = cutoff;
            }
        }
        let (Some(used), Some(reset)) = (window.used_percent, window.resets_at) else {
            return;
        };
        let reset = reset.timestamp();
        if reset <= now || now <= 0 {
            return;
        }
        let is_short = window
            .duration_minutes
            .is_some_and(|minutes| minutes <= SHORT_WINDOW_MAX_MINUTES)
            || reset - now <= i64::from(SHORT_WINDOW_MAX_MINUTES) * 60;
        let bucket = if is_short {
            SHORT_BUCKET_SECONDS
        } else {
            LONG_BUCKET_SECONDS
        };
        let max_cycles = if is_short {
            MAX_SHORT_CYCLES
        } else {
            MAX_LONG_CYCLES
        };
        let used = used.min(100);
        if let Some(cycle) = self.cycles.last_mut() {
            let before = cycle.points.last().unwrap().1;
            // Ignore deadline rounding and sliding idle deadlines. An early
            // redemption can refill a window before its scheduled boundary, and
            // a new cycle can surpass the previous cycle's usage before the
            // next poll arrives.
            let refill = (before > used
                && (used == 0 || before - used >= 10 || reset > cycle.reset + 1800))
                || (before > 0 && reset > cycle.reset + 1800);
            if now < cycle.reset && !refill {
                cycle.last = now;
                cycle.reset = reset;
                if before != used {
                    if cycle.points.len() > 1
                        && cycle.points.last().unwrap().0 / bucket == now / bucket
                    {
                        cycle.points.pop();
                    }
                    cycle.points.push((now, used));
                }
                return;
            }
        }
        self.cycles.push(Cycle {
            reset,
            last: now,
            points: vec![(now, used)],
        });
        // Bound even pathological, rapidly oscillating provider responses.
        if self.cycles.len() > max_cycles {
            self.cycles.remove(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quota::limits::{AdditionalLimit, OpenCodeGoKeySnapshot};
    use ProviderKind::{Antigravity, Claude, Codex, OpenCodeGo};
    use chrono::DateTime;

    fn sample(previous: &RateLimits, day: i64, used: u8, reset: i64) -> RateLimits {
        let mut next = RateLimits {
            sampled_at: DateTime::from_timestamp(day * DAY, 0).unwrap(),
            secondary: LimitWindow {
                used_percent: Some(used),
                resets_at: DateTime::from_timestamp(reset * DAY, 0),
                duration_minutes: Some(10080),
            },
            ..Default::default()
        };
        next.quota_history = record(Codex, previous, &next);
        next
    }

    #[test]
    fn zero_and_idle_polls_survive_storage_without_duplicate_changes() {
        let first = sample(&RateLimits::default(), 1, 0, 8);
        let idle = sample(&first, 2, 0, 9);
        let json = serde_json::to_string(&idle).unwrap();
        let saved = serde_json::from_str(&json).unwrap();
        let active = sample(&saved, 3, 35, 9);
        let stale = sample(&active, 2, 5, 9);
        assert_eq!(active.quota_history, stale.quota_history);
        assert_eq!(
            active.quota_history[0].cycles[0].points,
            [(DAY, 0), (3 * DAY, 35)]
        );
    }

    #[test]
    fn separates_early_and_scheduled_resets_and_prunes_old_cycles() {
        let first = sample(&RateLimits::default(), 1, 99, 8);
        let early = sample(&first, 2, 3, 9);
        let natural = sample(&early, 9, 15, 16);
        assert_eq!(natural.quota_history[0].cycles.len(), 3);
        let recent = sample(&natural, 34, 11, 41);
        assert_eq!(recent.quota_history[0].cycles.len(), 2);
        assert_eq!(recent.quota_history[0].cycles[0].last, 9 * DAY);
    }

    #[test]
    fn credential_reset_or_new_account_cannot_reuse_previous_points() {
        let first = sample(&RateLimits::default(), 1, 65, 8);
        assert!(record(Codex, &first, &RateLimits::default()).is_empty());
        let mut other = sample(&first, 2, 80, 8);
        other.account_name = Some("other".into());
        assert_eq!(
            record(Codex, &first, &other)[0].cycles[0].points,
            [(2 * DAY, 80)]
        );
        assert!(record(ProviderKind::Cursor, &first, &other).is_empty());
    }

    #[test]
    fn tracks_five_hour_session_and_ignores_unactivated_placeholders() {
        let mut prev = RateLimits {
            sampled_at: DateTime::from_timestamp(DAY, 0).unwrap(),
            primary: LimitWindow {
                used_percent: Some(0),
                resets_at: DateTime::from_timestamp(DAY + 5 * 3600, 0),
                duration_minutes: Some(300),
            },
            primary_window_is_unactivated: true,
            ..Default::default()
        };
        prev.quota_history = record(Codex, &RateLimits::default(), &prev);
        assert!(prev.quota_history.is_empty());

        let mut active = RateLimits {
            sampled_at: DateTime::from_timestamp(DAY + 1800, 0).unwrap(),
            primary: LimitWindow {
                used_percent: Some(25),
                resets_at: DateTime::from_timestamp(DAY + 1800 + 5 * 3600, 0),
                duration_minutes: Some(300),
            },
            ..Default::default()
        };
        active.quota_history = record(Codex, &prev, &active);
        let session = active
            .quota_history
            .iter()
            .find(|s| s.id == SESSION_SERIES_ID)
            .unwrap();
        assert_eq!(session.cycles.len(), 1);
        assert_eq!(session.cycles[0].points, [(DAY + 1800, 25)]);

        // A banked reset followed by immediate heavy burn before the next poll
        // moves the deadline forward and exceeds the old usage: start a new cycle.
        let mut reset_and_burned = RateLimits {
            sampled_at: DateTime::from_timestamp(DAY + 5400, 0).unwrap(),
            primary: LimitWindow {
                used_percent: Some(40),
                resets_at: DateTime::from_timestamp(DAY + 5400 + 5 * 3600, 0),
                duration_minutes: Some(300),
            },
            ..Default::default()
        };
        reset_and_burned.quota_history = record(Codex, &active, &reset_and_burned);
        let session = reset_and_burned
            .quota_history
            .iter()
            .find(|s| s.id == SESSION_SERIES_ID)
            .unwrap();
        assert_eq!(session.cycles.len(), 2);
        assert_eq!(session.cycles[1].points, [(DAY + 5400, 40)]);
    }

    #[test]
    fn records_antigravity_four_pools_and_preserves_dynamic_additional_series() {
        let first = RateLimits {
            sampled_at: DateTime::from_timestamp(DAY, 0).unwrap(),
            primary: LimitWindow {
                used_percent: Some(10),
                resets_at: DateTime::from_timestamp(DAY + 5 * 3600, 0),
                duration_minutes: Some(300),
            },
            secondary: LimitWindow {
                used_percent: Some(0),
                resets_at: DateTime::from_timestamp(DAY + 5 * 3600, 0),
                duration_minutes: Some(300),
            },
            secondary_window_is_unactivated: true,
            additional_limits: vec![
                AdditionalLimit {
                    id: ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID.into(),
                    title: "Gemini weekly".into(),
                    window: LimitWindow {
                        used_percent: Some(30),
                        resets_at: DateTime::from_timestamp(5 * DAY, 0),
                        duration_minutes: Some(10080),
                    },
                },
                AdditionalLimit {
                    id: ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID.into(),
                    title: "Claude + GPT weekly".into(),
                    window: LimitWindow {
                        used_percent: Some(40),
                        resets_at: DateTime::from_timestamp(5 * DAY, 0),
                        duration_minutes: Some(10080),
                    },
                },
            ],
            ..Default::default()
        };
        let recorded = record(Antigravity, &RateLimits::default(), &first);
        let ids: Vec<_> = recorded.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                ANTIGRAVITY_GEMINI_SESSION_SERIES_ID,
                ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID,
                ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID,
            ]
        );

        let claude_first = RateLimits {
            sampled_at: DateTime::from_timestamp(DAY, 0).unwrap(),
            additional_limits: vec![
                AdditionalLimit {
                    id: "fable-promo".into(),
                    title: "Fable only".into(),
                    window: LimitWindow {
                        used_percent: Some(20),
                        resets_at: DateTime::from_timestamp(5 * DAY, 0),
                        duration_minutes: Some(10080),
                    },
                },
                AdditionalLimit {
                    id: CLAUDE_CLOUD_SESSION_CREDITS_LIMIT_ID.into(),
                    title: "Extra".into(),
                    window: LimitWindow {
                        used_percent: Some(50),
                        resets_at: DateTime::from_timestamp(30 * DAY, 0),
                        duration_minutes: None,
                    },
                },
            ],
            ..Default::default()
        };
        let mut claude_saved = claude_first.clone();
        claude_saved.quota_history = record(Claude, &RateLimits::default(), &claude_first);
        assert_eq!(claude_saved.quota_history.len(), 1);
        assert_eq!(claude_saved.quota_history[0].id, "additional:fable-promo");
        assert_eq!(
            claude_saved.quota_history[0].title.as_deref(),
            Some("Fable only")
        );

        let claude_omitted = RateLimits {
            sampled_at: DateTime::from_timestamp(2 * DAY, 0).unwrap(),
            ..Default::default()
        };
        let kept = record(Claude, &claude_saved, &claude_omitted);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].title.as_deref(), Some("Fable only"));
    }

    #[test]
    fn canonicalizes_luna_reserve_and_retains_monthly_series_past_thirty_days() {
        let weekly_reset = DateTime::from_timestamp(8 * DAY, 0).unwrap();
        let codex = RateLimits {
            sampled_at: DateTime::from_timestamp(DAY, 0).unwrap(),
            secondary: LimitWindow {
                used_percent: Some(100),
                resets_at: Some(weekly_reset),
                duration_minutes: Some(10080),
            },
            additional_limits: vec![AdditionalLimit {
                id: GPT_RESERVE_LIMIT_ID.into(),
                title: "Luna Reserve".into(),
                window: LimitWindow {
                    used_percent: Some(15),
                    resets_at: DateTime::from_timestamp(DAY + 5 * 3600, 0),
                    duration_minutes: Some(300),
                },
            }],
            ..Default::default()
        };
        let recorded = record(Codex, &RateLimits::default(), &codex);
        let reserve = recorded
            .iter()
            .find(|s| s.id == additional_series_id(GPT_RESERVE_LIMIT_ID))
            .unwrap();
        assert_eq!(reserve.cycles[0].reset, weekly_reset.timestamp());
        assert_eq!(reserve.title, None);

        let go_first = RateLimits {
            sampled_at: DateTime::from_timestamp(DAY, 0).unwrap(),
            opencode_go_keys: vec![OpenCodeGoKeySnapshot {
                id: "k1".into(),
                rolling: LimitWindow {
                    used_percent: Some(10),
                    resets_at: DateTime::from_timestamp(DAY + 5 * 3600, 0),
                    duration_minutes: Some(300),
                },
                weekly: LimitWindow {
                    used_percent: Some(20),
                    resets_at: DateTime::from_timestamp(8 * DAY, 0),
                    duration_minutes: Some(10080),
                },
                monthly: Some(LimitWindow {
                    used_percent: Some(35),
                    resets_at: DateTime::from_timestamp(60 * DAY, 0),
                    duration_minutes: Some(43200),
                }),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut go_saved = go_first.clone();
        go_saved.quota_history = record(OpenCodeGo, &RateLimits::default(), &go_first);
        let go_later = RateLimits {
            sampled_at: DateTime::from_timestamp(50 * DAY, 0).unwrap(),
            opencode_go_keys: vec![OpenCodeGoKeySnapshot {
                id: "k1".into(),
                error: Some("offline".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let after_error = record(OpenCodeGo, &go_saved, &go_later);
        assert!(after_error.iter().all(|s| s.id != "k1"));
        let monthly = after_error
            .iter()
            .find(|s| s.id == opencode_go_key_monthly_id("k1"))
            .unwrap();
        assert_eq!(monthly.cycles[0].points, [(DAY, 35)]);
    }
}
