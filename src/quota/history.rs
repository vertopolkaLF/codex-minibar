//! Weekly quota observations travel with the persisted instance snapshot.
//! No token-to-quota conversion or additional network requests.
use super::limits::{LimitWindow, RateLimits};
use crate::providers::registry::{
    ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID, ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID, ProviderKind,
};
use serde::{Deserialize, Serialize};

pub mod backfill;

const DAY: i64 = 86400;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Series {
    pub id: String,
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
    let mut observe = |id: &str, window: &LimitWindow| {
        let mut series = previous
            .quota_history
            .iter()
            .find(|s| same && s.id == id)
            .cloned()
            .unwrap_or_else(|| Series {
                id: id.into(),
                cycles: vec![],
                // Logs in a shared folder cannot identify older Claude logins.
                imported: !same
                    && previous.sampled_at.timestamp() > 0
                    && (kind == ProviderKind::Claude || previous.quota_account.is_some()),
            });
        // Existing installations already have one saved snapshot.
        if same && series.cycles.is_empty() && previous.sampled_at < next.sampled_at {
            let prior = match kind {
                ProviderKind::Antigravity => previous.additional_window(id),
                ProviderKind::OpenCodeGo => previous
                    .opencode_go_keys
                    .iter()
                    .find(|key| key.id == id && key.error.is_none())
                    .map(|key| &key.weekly),
                _ => Some(&previous.secondary),
            };
            if let Some(prior) = prior {
                series.observe(previous.sampled_at.timestamp(), prior);
            }
        }
        series.observe(next.sampled_at.timestamp(), window);
        if !series.cycles.is_empty() {
            result.push(series);
        }
    };
    match kind {
        ProviderKind::Antigravity => {
            for id in [
                ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID,
                ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID,
            ] {
                observe(
                    id,
                    next.additional_window(id)
                        .unwrap_or(&LimitWindow::default()),
                );
            }
        }
        ProviderKind::OpenCodeGo if !next.opencode_go_keys.is_empty() => {
            for key in &next.opencode_go_keys {
                if key.error.is_none() {
                    observe(&key.id, &key.weekly);
                } else {
                    observe(&key.id, &LimitWindow::default());
                }
            }
        }
        _ => observe("weekly", &next.secondary),
    }
    result
}

impl Series {
    fn observe(&mut self, now: i64, window: &LimitWindow) {
        if self.cycles.last().is_some_and(|c| c.last >= now) {
            return;
        }
        let cutoff = now - 30 * DAY;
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
        let used = used.min(100);
        if let Some(cycle) = self.cycles.last_mut() {
            let before = cycle.points.last().unwrap().1;
            // Ignore deadline rounding and sliding idle deadlines. An early
            // redemption can refill a window before its scheduled boundary.
            let refill =
                before > used && (used == 0 || before - used >= 10 || reset > cycle.reset + 1800);
            if now < cycle.reset && !refill {
                cycle.last = now;
                cycle.reset = reset;
                if before != used {
                    if cycle.points.len() > 1 && cycle.points.last().unwrap().0 / 900 == now / 900 {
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
        if self.cycles.len() > 30 {
            self.cycles.remove(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ProviderKind::Codex;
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
}
