//! A group's quota is a sum of account percentages, never a synthetic
//! LimitWindow (which is bounded to 100 and has only one reset).
use super::{
    history::{Cycle, Series},
    limits::{LimitWindow, PaceTip, ProviderLimits},
    widget_data,
};
use crate::{
    providers::{instances::ProviderId, registry},
    usage::{DailyTokenUsage, TokenUsage, UsageStatistics},
};
use chrono::{DateTime, NaiveDate, Utc};
use std::collections::BTreeMap;

pub(crate) struct Segment {
    pub provider: ProviderId,
    pub remaining: u8,
    pub reset: Option<DateTime<Utc>>,
    /// Even-burn marker on the remaining bar. Missing until the window has moved.
    pub pace: Option<PaceTip>,
}

pub(crate) struct Quota {
    pub label: String,
    pub segments: Vec<Segment>,
}

impl Quota {
    pub fn remaining(&self) -> usize {
        self.segments.iter().map(|s| usize::from(s.remaining)).sum()
    }

    pub fn capacity(&self) -> usize {
        self.segments.len() * 100
    }

    pub fn next_reset(&self, now: DateTime<Utc>) -> Option<(DateTime<Utc>, usize)> {
        let at = self
            .segments
            .iter()
            .filter(|s| s.remaining < 100)
            .filter_map(|s| s.reset)
            .filter(|at| *at > now)
            .min()?;
        let amount = self
            .segments
            .iter()
            .filter(|s| s.reset == Some(at))
            .map(|s| 100 - usize::from(s.remaining))
            .sum();
        Some((at, amount))
    }
}

/// When a session window is gated by an exhausted weekly allowance, the
/// account cannot become usable before the weekly quota resets; if the
/// session itself is also at 0%, both windows must reset.
pub(crate) fn exhausted_session_reset(
    session: Option<&LimitWindow>,
    weekly: &LimitWindow,
) -> Option<DateTime<Utc>> {
    match (
        weekly.resets_at,
        session
            .filter(|window| window.remaining_percent() == Some(0))
            .and_then(|window| window.resets_at),
    ) {
        (Some(weekly_at), Some(session_at)) => Some(weekly_at.max(session_at)),
        (weekly_at, _) => weekly_at,
    }
}

pub(crate) fn quota(members: &[ProviderId], limits: &ProviderLimits, id: &str) -> Option<Quota> {
    let now = Utc::now();
    let mut label = None;
    let mut segments = Vec::new();
    for &provider in members {
        let account_limits = limits.get(provider);
        let exhausted_weekly = registry::backing_weekly_window(provider.kind(), account_limits, id)
            .filter(|window| window.blocks_session(provider.kind()));
        if let Some(metric) = widget_data::resolve_metric(provider, account_limits, id)
            .filter(|metric| metric.resolved_id == id)
            && let Some(raw_remaining) = metric.window.remaining_percent()
        {
            label.get_or_insert(metric.label);
            if let Some(weekly) = exhausted_weekly {
                segments.push(Segment {
                    provider,
                    remaining: 0,
                    reset: exhausted_session_reset(Some(&metric.window), weekly),
                    pace: None,
                });
            } else {
                segments.push(Segment {
                    provider,
                    remaining: raw_remaining,
                    reset: metric.window.resets_at,
                    // Group bars always draw remaining, so the marker uses that scale.
                    pace: metric.window.pace_tip(false, now),
                });
            }
        } else if let Some(weekly) = exhausted_weekly {
            segments.push(Segment {
                provider,
                remaining: 0,
                reset: exhausted_session_reset(None, weekly),
                pace: None,
            });
        }
    }
    let label = label.or_else(|| {
        let first = segments.first()?;
        let metric = registry::metric(first.provider.kind(), id)?;
        let group = registry::limit_group_for_source(first.provider.kind(), metric.source)?;
        group.family.map(|_| metric.localized_label().to_owned())
    })?;
    Some(Quota { label, segments })
}

pub(crate) fn usage(members: &[ProviderId], limits: &ProviderLimits) -> Option<UsageStatistics> {
    let mut today = TokenUsage::default();
    let mut history = TokenUsage::default();
    let mut history_days = 0u16;
    let mut daily_map: BTreeMap<NaiveDate, TokenUsage> = BTreeMap::new();
    let mut has_data = false;

    for &provider in members {
        let stats = &limits.get(provider).usage;
        if !stats.has_data() {
            continue;
        }
        has_data = true;
        today.add(&stats.today);
        history.add(&stats.history);
        history_days = history_days.max(stats.history_days);
        for day in &stats.daily {
            daily_map.entry(day.date).or_default().add(&day.usage);
        }
    }

    if !has_data {
        return None;
    }

    let daily = daily_map
        .into_iter()
        .map(|(date, usage)| DailyTokenUsage { date, usage })
        .collect();

    Some(UsageStatistics {
        accounts: BTreeMap::new(),
        error: None,
        account_id: None,
        today,
        history,
        history_days,
        daily,
    })
}

pub(crate) fn history_series(members: &[ProviderId], limits: &ProviderLimits) -> Vec<Series> {
    let mut ids: Vec<String> = Vec::new();
    for &provider in members {
        for series in &limits.get(provider).quota_history {
            if !series.cycles.is_empty() && !ids.contains(&series.id) {
                ids.push(series.id.clone());
            }
        }
    }

    let mut combined = Vec::new();
    for id in ids {
        let sources: Vec<&Series> = members
            .iter()
            .filter_map(|&provider| {
                limits
                    .get(provider)
                    .quota_history
                    .iter()
                    .find(|s| s.id == id && !s.cycles.is_empty())
            })
            .collect();
        if sources.len() == 1 {
            combined.push(sources[0].clone());
        } else if let Some(merged) = merge_history_series(&id, &sources) {
            combined.push(merged);
        }
    }
    combined
}

fn infer_period_secs(id: &str, sources: &[&Series]) -> i64 {
    let mut deltas: Vec<i64> = Vec::new();
    for series in sources {
        for pair in series.cycles.windows(2) {
            let delta = pair[1].reset - pair[0].reset;
            if (3_600..=35 * 86_400).contains(&delta) {
                deltas.push(delta);
            }
        }
    }
    if !deltas.is_empty() {
        deltas.sort_unstable();
        return deltas[deltas.len() / 2];
    }
    if id.contains("weekly") || id.contains("7d") {
        7 * 86_400
    } else if id.contains("monthly") {
        30 * 86_400
    } else if id.contains("session") || id.contains("5h") {
        5 * 3_600
    } else {
        sources
            .iter()
            .flat_map(|s| s.cycles.iter())
            .filter_map(|c| {
                let first = c.points.first()?.0;
                let span = c.reset - first;
                (span >= 3_600).then_some(span)
            })
            .max()
            .unwrap_or(5 * 3_600)
    }
}

fn member_used_at(series: &Series, t: i64) -> Option<u8> {
    let first_ts = series.cycles.first()?.points.first()?.0;
    let last_cycle = series.cycles.last()?;
    let last_end = last_cycle.reset.max(last_cycle.last);
    if t < first_ts || t > last_end {
        return None;
    }
    let cycle = series
        .cycles
        .iter()
        .rev()
        .find(|c| c.points.first().is_some_and(|&(first, _)| first <= t))?;
    if t <= cycle.reset.max(cycle.last) {
        cycle
            .points
            .iter()
            .rev()
            .find(|&&(pt, _)| pt <= t)
            .map(|&(_, used)| used)
    } else {
        Some(0)
    }
}

enum MemberCursor<'a> {
    Sorted {
        cycles: &'a [Cycle],
        first_ts: i64,
        last_end: i64,
        cycle_idx: usize,
        point_idx: usize,
    },
    Fallback(&'a Series),
}

impl<'a> MemberCursor<'a> {
    fn new(series: &'a Series) -> Self {
        let (Some(first_cycle), Some(last_cycle)) = (series.cycles.first(), series.cycles.last())
        else {
            return Self::Fallback(series);
        };
        let sorted = series
            .cycles
            .iter()
            .all(|c| !c.points.is_empty() && c.points.windows(2).all(|w| w[0].0 <= w[1].0))
            && series
                .cycles
                .windows(2)
                .all(|w| w[0].points[0].0 <= w[1].points[0].0);
        if !sorted {
            return Self::Fallback(series);
        }
        Self::Sorted {
            cycles: &series.cycles,
            first_ts: first_cycle.points[0].0,
            last_end: last_cycle.reset.max(last_cycle.last),
            cycle_idx: 0,
            point_idx: 0,
        }
    }

    /// Evaluates `member_used_at` across monotonically non-decreasing `t`.
    fn used_at(&mut self, t: i64) -> Option<u8> {
        match self {
            Self::Fallback(series) => member_used_at(series, t),
            Self::Sorted {
                cycles,
                first_ts,
                last_end,
                cycle_idx,
                point_idx,
            } => {
                if t < *first_ts || t > *last_end {
                    return None;
                }
                while *cycle_idx + 1 < cycles.len() && cycles[*cycle_idx + 1].points[0].0 <= t {
                    *cycle_idx += 1;
                    *point_idx = 0;
                }
                let cycle = &cycles[*cycle_idx];
                if t <= cycle.reset.max(cycle.last) {
                    while *point_idx + 1 < cycle.points.len() && cycle.points[*point_idx + 1].0 <= t
                    {
                        *point_idx += 1;
                    }
                    Some(cycle.points[*point_idx].1)
                } else {
                    Some(0)
                }
            }
        }
    }
}

fn merge_history_series(id: &str, sources: &[&Series]) -> Option<Series> {
    let mut timestamps: Vec<i64> = sources
        .iter()
        .flat_map(|s| s.cycles.iter())
        .flat_map(|c| c.points.iter().map(|&(t, _)| t))
        .collect();
    timestamps.sort_unstable();
    timestamps.dedup();
    if timestamps.is_empty() {
        return None;
    }

    let anchor_reset = sources
        .iter()
        .flat_map(|s| s.cycles.iter().map(|c| c.reset))
        .max()?;
    let period_secs = infer_period_secs(id, sources).max(3_600);

    let mut cursors: Vec<MemberCursor<'_>> =
        sources.iter().map(|&s| MemberCursor::new(s)).collect();
    // `timestamps` is strictly increasing, so computed `reset` buckets are non-decreasing.
    let mut buckets: Vec<(i64, Vec<(i64, u8)>)> = Vec::new();
    for t in timestamps {
        let mut sum = 0u64;
        let mut count = 0u64;
        for cursor in &mut cursors {
            if let Some(used) = cursor.used_at(t) {
                sum += u64::from(used);
                count += 1;
            }
        }
        if count == 0 {
            continue;
        }
        let avg = ((sum + count / 2) / count).min(100) as u8;
        let bucket_index = if t >= anchor_reset {
            0
        } else {
            (anchor_reset - t - 1) / period_secs
        };
        let reset = anchor_reset - bucket_index * period_secs;
        if let Some((_, pts)) = buckets.last_mut().filter(|(r, _)| *r == reset) {
            pts.push((t, avg));
        } else {
            buckets.push((reset, vec![(t, avg)]));
        }
    }

    let cycles: Vec<Cycle> = buckets
        .into_iter()
        .filter_map(|(reset, raw_points)| {
            let last = raw_points.last()?.0;
            let mut points: Vec<(i64, u8)> = Vec::with_capacity(raw_points.len());
            for (index, &(t, used)) in raw_points.iter().enumerate() {
                let is_last = index + 1 == raw_points.len();
                if points.last().is_none_or(|&(_, prev)| prev != used) || is_last {
                    points.push((t, used));
                }
            }
            Some(Cycle {
                reset,
                last,
                points,
            })
        })
        .collect();
    if cycles.is_empty() {
        return None;
    }

    Some(Series {
        id: id.to_owned(),
        title: sources.iter().find_map(|s| s.title.clone()),
        cycles,
        imported: sources.iter().all(|s| s.imported),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::{instances::ProviderInstance, registry::ProviderKind};

    #[test]
    fn sums_known_windows_and_combines_simultaneous_resets() {
        let members = (0..4)
            .map(|n| ProviderInstance::new(ProviderKind::Codex, n.to_string()).provider_id())
            .collect::<Vec<_>>();
        let now = Utc::now();
        let at = now + chrono::Duration::minutes(25);
        let mut limits = ProviderLimits::default();
        for (i, used) in [20, 50, 80].into_iter().enumerate() {
            let window = &mut limits.get_mut(members[i]).primary;
            window.used_percent = Some(used);
            window.resets_at = Some(if i == 0 {
                at + chrono::Duration::hours(1)
            } else {
                at
            });
        }
        let q = quota(&members, &limits, "codex.session").unwrap();
        assert_eq!((q.remaining(), q.capacity()), (150, 300));
        assert_eq!(q.next_reset(now), Some((at, 130)));
        assert_eq!(q.segments[2].remaining, 20);
        assert!(q.segments.iter().all(|segment| segment.pace.is_none()));
        assert!(quota(&members, &limits, "codex.weekly").is_none());
    }

    #[test]
    fn segment_pace_marks_expected_remaining() {
        let member = ProviderInstance::new(ProviderKind::Codex, "Main").provider_id();
        let now = Utc::now();
        let mut limits = ProviderLimits::default();
        let window = &mut limits.get_mut(member).primary;
        window.used_percent = Some(40);
        window.resets_at = Some(now + chrono::Duration::hours(1));
        window.duration_minutes = Some(300);
        let pace = quota(&[member], &limits, "codex.session").unwrap().segments[0]
            .pace
            .expect("an open window has a pace");
        // One hour of five is left: the remaining marker sits at 20%.
        assert!((pace.percent - 20.0).abs() < 1.0, "{}", pace.percent);
        assert!(pace.delta_percent < 0.0);
    }

    #[test]
    fn combines_usage_totals_and_daily_buckets() {
        let m1 = ProviderInstance::new(ProviderKind::Codex, "Main").provider_id();
        let m2 = ProviderInstance::new(ProviderKind::Codex, "Backup").provider_id();
        let mut limits = ProviderLimits::default();
        let d1 = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
        let d2 = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        let u = |input: u64, output: u64, req: u64, cost: u64| TokenUsage {
            input_tokens: input,
            output_tokens: output,
            requests: req,
            estimated_cost_microusd: cost,
            priced_requests: req,
            ..TokenUsage::default()
        };
        limits.get_mut(m1).usage = UsageStatistics {
            today: u(100, 50, 2, 1_000),
            history: u(300, 150, 5, 3_000),
            history_days: 30,
            daily: vec![
                DailyTokenUsage {
                    date: d1,
                    usage: u(200, 100, 3, 2_000),
                },
                DailyTokenUsage {
                    date: d2,
                    usage: u(100, 50, 2, 1_000),
                },
            ],
            ..UsageStatistics::default()
        };
        limits.get_mut(m2).usage = UsageStatistics {
            today: u(40, 20, 1, 500),
            history: u(40, 20, 1, 500),
            history_days: 7,
            daily: vec![DailyTokenUsage {
                date: d2,
                usage: u(40, 20, 1, 500),
            }],
            ..UsageStatistics::default()
        };

        let combined = usage(&[m1, m2], &limits).expect("combined usage");
        assert_eq!(combined.today.total_tokens(), 210);
        assert_eq!(combined.history.total_tokens(), 510);
        assert_eq!(combined.history.requests, 6);
        assert_eq!(combined.history.estimated_cost_microusd, 3_500);
        assert_eq!(combined.history_days, 30);
        assert_eq!(combined.daily.len(), 2);
        assert_eq!(combined.daily[0].date, d1);
        assert_eq!(combined.daily[0].usage.total_tokens(), 300);
        assert_eq!(combined.daily[1].date, d2);
        assert_eq!(combined.daily[1].usage.total_tokens(), 210);
    }

    #[test]
    fn merges_quota_history_series_across_members() {
        let m1 = ProviderInstance::new(ProviderKind::Codex, "Main").provider_id();
        let m2 = ProviderInstance::new(ProviderKind::Codex, "Backup").provider_id();
        let mut limits = ProviderLimits::default();
        limits.get_mut(m1).quota_history = vec![Series {
            id: "session".into(),
            title: None,
            cycles: vec![Cycle {
                reset: 18_000,
                last: 5_000,
                points: vec![(1_000, 20), (5_000, 60)],
            }],
            imported: false,
        }];
        limits.get_mut(m2).quota_history = vec![Series {
            id: "session".into(),
            title: None,
            cycles: vec![Cycle {
                reset: 18_000,
                last: 5_000,
                points: vec![(1_000, 40), (5_000, 80)],
            }],
            imported: false,
        }];

        let merged = history_series(&[m1, m2], &limits);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].id, "session");
        assert_eq!(merged[0].cycles.len(), 1);
        assert_eq!(merged[0].cycles[0].points, vec![(1_000, 30), (5_000, 70)]);
    }

    #[test]
    fn excludes_five_hour_session_when_backing_weekly_is_zero() {
        use crate::{
            providers::registry::{
                ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID, ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID,
            },
            quota::limits::AdditionalLimit,
        };

        let maria = ProviderId::new(ProviderKind::Antigravity, "antigravity-maria");
        let emilio = ProviderId::new(ProviderKind::Antigravity, "antigravity-emilio");
        let stacy = ProviderId::new(ProviderKind::Antigravity, "antigravity-stacy");
        let members = [maria, emilio, stacy];
        let now = Utc::now();
        let maria_5h_reset = now + chrono::Duration::hours(5) + chrono::Duration::minutes(1);
        let maria_weekly_reset = now + chrono::Duration::days(3) + chrono::Duration::hours(6);
        let emilio_5h_reset = now + chrono::Duration::hours(4) + chrono::Duration::minutes(53);
        let emilio_weekly_reset = now + chrono::Duration::days(6) + chrono::Duration::hours(18);
        let stacy_5h_reset = now + chrono::Duration::minutes(24);
        let stacy_weekly_reset = now + chrono::Duration::days(3) + chrono::Duration::hours(1);

        let mut limits = ProviderLimits::default();
        limits.get_mut(maria).primary = LimitWindow {
            used_percent: Some(0),
            resets_at: Some(maria_5h_reset),
            duration_minutes: Some(300),
        };
        limits.get_mut(maria).additional_limits = vec![AdditionalLimit {
            id: ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID.into(),
            title: "Gemini weekly".into(),
            window: LimitWindow {
                used_percent: Some(100),
                resets_at: Some(maria_weekly_reset),
                duration_minutes: Some(10_080),
            },
        }];

        limits.get_mut(emilio).primary = LimitWindow {
            used_percent: Some(0),
            resets_at: Some(emilio_5h_reset),
            duration_minutes: Some(300),
        };
        limits.get_mut(emilio).additional_limits = vec![AdditionalLimit {
            id: ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID.into(),
            title: "Gemini weekly".into(),
            window: LimitWindow {
                used_percent: Some(25),
                resets_at: Some(emilio_weekly_reset),
                duration_minutes: Some(10_080),
            },
        }];

        limits.get_mut(stacy).primary = LimitWindow {
            used_percent: Some(68),
            resets_at: Some(stacy_5h_reset),
            duration_minutes: Some(300),
        };
        limits.get_mut(stacy).additional_limits = vec![AdditionalLimit {
            id: ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID.into(),
            title: "Gemini weekly".into(),
            window: LimitWindow {
                used_percent: Some(97),
                resets_at: Some(stacy_weekly_reset),
                duration_minutes: Some(10_080),
            },
        }];

        let gemini_5h = quota(&members, &limits, "antigravity.gemini").unwrap();
        assert_eq!((gemini_5h.remaining(), gemini_5h.capacity()), (132, 300));
        assert_eq!(gemini_5h.segments[0].remaining, 0);
        assert_eq!(gemini_5h.segments[0].reset, Some(maria_weekly_reset));
        assert_eq!(gemini_5h.segments[0].pace, None);
        assert_eq!(gemini_5h.segments[1].remaining, 100);
        assert_eq!(gemini_5h.segments[2].remaining, 32);
        assert_eq!(gemini_5h.next_reset(now), Some((stacy_5h_reset, 68)));

        let gemini_weekly = quota(&members, &limits, "antigravity.geminiWeekly").unwrap();
        assert_eq!(
            (gemini_weekly.remaining(), gemini_weekly.capacity()),
            (78, 300)
        );

        // When the healthy accounts are at 100%, next_reset points to Maria's weekly reset.
        limits.get_mut(stacy).primary.used_percent = Some(0);
        let waiting_on_weekly = quota(&members, &limits, "antigravity.gemini").unwrap();
        assert_eq!(
            (waiting_on_weekly.remaining(), waiting_on_weekly.capacity()),
            (200, 300)
        );
        assert_eq!(
            waiting_on_weekly.next_reset(now),
            Some((maria_weekly_reset, 100))
        );

        // Exhausting Gemini weekly does not touch Claude + GPT 5h, and vice versa.
        limits.get_mut(maria).secondary = LimitWindow {
            used_percent: Some(10),
            resets_at: Some(maria_5h_reset),
            duration_minutes: Some(300),
        };
        limits.get_mut(emilio).secondary = LimitWindow {
            used_percent: Some(20),
            resets_at: Some(emilio_5h_reset),
            duration_minutes: Some(300),
        };
        let third_party_reset = now + chrono::Duration::days(4);
        limits
            .get_mut(emilio)
            .additional_limits
            .push(AdditionalLimit {
                id: ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID.into(),
                title: "Claude + GPT weekly".into(),
                window: LimitWindow {
                    used_percent: Some(100),
                    resets_at: Some(third_party_reset),
                    duration_minutes: Some(10_080),
                },
            });
        let third_party_5h = quota(&members, &limits, "antigravity.thirdParty").unwrap();
        assert_eq!(
            (third_party_5h.remaining(), third_party_5h.capacity()),
            (90, 200)
        );
        assert_eq!(third_party_5h.segments[0].remaining, 90);
        assert_eq!(third_party_5h.segments[1].remaining, 0);
        assert_eq!(third_party_5h.segments[1].reset, Some(third_party_reset));
        assert_eq!(third_party_5h.segments[1].pace, None);
    }

    #[test]
    fn antigravity_weekly_floor_only_gates_the_matching_session() {
        use crate::quota::limits::AdditionalLimit;
        let account = ProviderId::primary(ProviderKind::Antigravity);
        let mut limits = ProviderLimits::default();
        let raw = limits.get_mut(account);
        raw.primary.used_percent = Some(1);
        raw.secondary.used_percent = Some(10);
        raw.additional_limits.push(AdditionalLimit {
            id: registry::ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID.into(),
            title: "Gemini weekly".into(),
            window: LimitWindow::default(),
        });
        for (used, expected) in [
            (Some(98), 0),
            (Some(99), 0),
            (Some(100), 0),
            (Some(97), 99),
            (None, 99),
        ] {
            limits.get_mut(account).additional_limits[0]
                .window
                .used_percent = used;
            let display = limits.clone().for_display();
            assert_eq!(
                display.get(account).primary.remaining_percent(),
                Some(expected)
            );
            assert_eq!(display.get(account).secondary.remaining_percent(), Some(90));
            assert_eq!(
                display.get(account).additional_limits[0]
                    .window
                    .used_percent,
                used
            );
            assert_eq!(limits.get(account).primary.remaining_percent(), Some(99));
            assert_eq!(
                quota(&[account], &limits, "antigravity.gemini")
                    .unwrap()
                    .remaining(),
                usize::from(expected)
            );
        }
    }

    #[test]
    fn keeps_zero_percent_group_when_all_antigravity_weekly_windows_are_exhausted() {
        use crate::{
            providers::registry::ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID, quota::limits::AdditionalLimit,
        };

        let a1 = ProviderId::new(ProviderKind::Antigravity, "antigravity-a1");
        let a2 = ProviderId::new(ProviderKind::Antigravity, "antigravity-a2");
        let a3 = ProviderId::new(ProviderKind::Antigravity, "antigravity-a3");
        let now = Utc::now();
        let r1 = now + chrono::Duration::days(2);
        let r2 = now + chrono::Duration::days(1);
        let r3 = now + chrono::Duration::days(4);

        let mut limits = ProviderLimits::default();
        for (id, reset, include_5h) in [(a1, r1, true), (a2, r2, false), (a3, r3, false)] {
            if include_5h {
                limits.get_mut(id).primary = LimitWindow {
                    used_percent: Some(0),
                    resets_at: Some(now + chrono::Duration::hours(4)),
                    duration_minutes: Some(300),
                };
            }
            limits.get_mut(id).additional_limits = vec![AdditionalLimit {
                id: ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID.into(),
                title: "Gemini weekly".into(),
                window: LimitWindow {
                    used_percent: Some(100),
                    resets_at: Some(reset),
                    duration_minutes: Some(10_080),
                },
            }];
        }

        let with_5h = quota(&[a1, a2, a3], &limits, "antigravity.gemini").unwrap();
        assert_eq!((with_5h.remaining(), with_5h.capacity()), (0, 300));
        assert_eq!(with_5h.next_reset(now), Some((r2, 100)));

        // Even when every member omits its 5h bucket while weekly is at 0%, the family keeps 0%.
        limits.get_mut(a1).primary = LimitWindow::default();
        let omitted_5h = quota(&[a1, a2, a3], &limits, "antigravity.gemini").unwrap();
        assert_eq!((omitted_5h.remaining(), omitted_5h.capacity()), (0, 300));
        assert_eq!(omitted_5h.next_reset(now), Some((r2, 100)));
    }

    #[test]
    fn gates_claude_and_codex_sessions_without_breaking_luna_reserve() {
        use crate::quota::limits::{AdditionalLimit, GPT_RESERVE_LIMIT_ID, LUNA_RESERVE_TITLE};

        let c1 = ProviderId::new(ProviderKind::Claude, "claude-1");
        let c2 = ProviderId::new(ProviderKind::Claude, "claude-2");
        let now = Utc::now();
        let session_later = now + chrono::Duration::days(5);
        let weekly_sooner = now + chrono::Duration::days(2);

        let mut limits = ProviderLimits::default();
        // Both 5h and weekly at 0%, and 5h resets later -> uses max(weekly, session).
        limits.get_mut(c1).primary = LimitWindow {
            used_percent: Some(100),
            resets_at: Some(session_later),
            duration_minutes: Some(300),
        };
        limits.get_mut(c1).secondary = LimitWindow {
            used_percent: Some(100),
            resets_at: Some(weekly_sooner),
            duration_minutes: Some(10_080),
        };
        limits.get_mut(c2).primary = LimitWindow {
            used_percent: Some(25),
            resets_at: Some(now + chrono::Duration::hours(2)),
            duration_minutes: Some(300),
        };
        limits.get_mut(c2).secondary = LimitWindow {
            used_percent: Some(40),
            resets_at: Some(now + chrono::Duration::days(6)),
            duration_minutes: Some(10_080),
        };
        let claude = quota(&[c1, c2], &limits, "claude.session").unwrap();
        assert_eq!((claude.remaining(), claude.capacity()), (75, 200));
        assert_eq!(claude.segments[0].remaining, 0);
        assert_eq!(claude.segments[0].reset, Some(session_later));
        assert_eq!(claude.segments[0].pace, None);
        assert_eq!(claude.segments[1].remaining, 75);

        let x1 = ProviderId::new(ProviderKind::Codex, "codex-1");
        let x2 = ProviderId::new(ProviderKind::Codex, "codex-2");
        let codex_weekly_reset = now + chrono::Duration::days(3);
        limits.get_mut(x1).primary = LimitWindow {
            used_percent: Some(0),
            resets_at: Some(now + chrono::Duration::hours(5)),
            duration_minutes: Some(300),
        };
        limits.get_mut(x1).secondary = LimitWindow {
            used_percent: Some(100),
            resets_at: Some(codex_weekly_reset),
            duration_minutes: Some(10_080),
        };
        limits.get_mut(x2).primary = LimitWindow {
            used_percent: Some(10),
            resets_at: Some(now + chrono::Duration::hours(3)),
            duration_minutes: Some(300),
        };
        limits.get_mut(x2).secondary = LimitWindow {
            used_percent: Some(20),
            resets_at: Some(now + chrono::Duration::days(4)),
            duration_minutes: Some(10_080),
        };
        let codex_gated = quota(&[x1, x2], &limits, "codex.session").unwrap();
        assert_eq!((codex_gated.remaining(), codex_gated.capacity()), (90, 200));
        assert_eq!(codex_gated.segments[0].remaining, 0);
        assert_eq!(codex_gated.segments[0].reset, Some(codex_weekly_reset));

        // Codex weekly itself is not zeroed.
        let codex_weekly = quota(&[x1, x2], &limits, "codex.weekly").unwrap();
        assert_eq!(
            (codex_weekly.remaining(), codex_weekly.capacity()),
            (80, 200)
        );

        // Once Luna Reserve is present on x1, codex.session resolves to Luna Reserve untouched.
        limits.get_mut(x1).additional_limits = vec![AdditionalLimit {
            id: GPT_RESERVE_LIMIT_ID.into(),
            title: LUNA_RESERVE_TITLE.into(),
            window: LimitWindow {
                used_percent: Some(12),
                resets_at: Some(now + chrono::Duration::days(1)),
                duration_minutes: Some(10_080),
            },
        }];
        let codex_with_luna = quota(&[x1, x2], &limits, "codex.session").unwrap();
        assert_eq!(
            (codex_with_luna.remaining(), codex_with_luna.capacity()),
            (178, 200)
        );
        assert_eq!(codex_with_luna.segments[0].remaining, 88);
    }

    fn merge_history_series_reference(id: &str, sources: &[&Series]) -> Option<Series> {
        let mut timestamps: Vec<i64> = sources
            .iter()
            .flat_map(|s| s.cycles.iter())
            .flat_map(|c| c.points.iter().map(|&(t, _)| t))
            .collect();
        timestamps.sort_unstable();
        timestamps.dedup();
        if timestamps.is_empty() {
            return None;
        }

        let anchor_reset = sources
            .iter()
            .flat_map(|s| s.cycles.iter().map(|c| c.reset))
            .max()?;
        let period_secs = infer_period_secs(id, sources).max(3_600);

        let mut buckets: BTreeMap<i64, Vec<(i64, u8)>> = BTreeMap::new();
        for t in timestamps {
            let mut sum = 0u64;
            let mut count = 0u64;
            for series in sources {
                if let Some(used) = member_used_at(series, t) {
                    sum += u64::from(used);
                    count += 1;
                }
            }
            if count == 0 {
                continue;
            }
            let avg = ((sum + count / 2) / count).min(100) as u8;
            let bucket_index = if t >= anchor_reset {
                0
            } else {
                (anchor_reset - t - 1) / period_secs
            };
            let reset = anchor_reset - bucket_index * period_secs;
            buckets.entry(reset).or_default().push((t, avg));
        }

        let cycles: Vec<Cycle> = buckets
            .into_iter()
            .filter_map(|(reset, raw_points)| {
                let last = raw_points.last()?.0;
                let mut points: Vec<(i64, u8)> = Vec::with_capacity(raw_points.len());
                for (index, &(t, used)) in raw_points.iter().enumerate() {
                    let is_last = index + 1 == raw_points.len();
                    if points.last().is_none_or(|&(_, prev)| prev != used) || is_last {
                        points.push((t, used));
                    }
                }
                Some(Cycle {
                    reset,
                    last,
                    points,
                })
            })
            .collect();
        if cycles.is_empty() {
            return None;
        }

        Some(Series {
            id: id.to_owned(),
            title: sources.iter().find_map(|s| s.title.clone()),
            cycles,
            imported: sources.iter().all(|s| s.imported),
        })
    }

    fn series_fixture(id: &str, title: Option<&str>, imported: bool, cycles: Vec<Cycle>) -> Series {
        Series {
            id: id.into(),
            title: title.map(str::to_owned),
            cycles,
            imported,
        }
    }

    fn assert_matches_reference(id: &str, raw: &[Series]) {
        let refs: Vec<&Series> = raw.iter().collect();
        assert_eq!(
            merge_history_series(id, &refs),
            merge_history_series_reference(id, &refs),
            "mismatch for id={id}, sources={raw:#?}"
        );
    }

    #[test]
    fn merge_history_series_matches_reference_on_gaps_and_endpoints() {
        let s1 = series_fixture(
            "session",
            Some("Session"),
            false,
            vec![
                Cycle {
                    reset: 18_000,
                    last: 10_000,
                    points: vec![(1_000, 20), (10_000, 80)],
                },
                // Gap after 18_000 until 25_000; exact endpoint points at 18_000 and 18_001.
                Cycle {
                    reset: 36_000,
                    last: 36_500, // `last > reset` extends cycle_end and last_end
                    points: vec![(25_000, 10), (36_000, 40), (36_500, 50)],
                },
            ],
        );
        let s2 = series_fixture(
            "session",
            None,
            false,
            vec![
                Cycle {
                    reset: 18_000,
                    last: 18_000,
                    points: vec![
                        (500, 15),
                        (1_000, 30),
                        (18_000, 60),
                        (18_001, 70),
                        (24_999, 90),
                    ],
                },
                Cycle {
                    reset: 36_000,
                    last: 37_000,
                    points: vec![(25_000, 50), (36_500, 70), (36_501, 80), (37_000, 80)],
                },
            ],
        );
        assert_matches_reference("session", &[s1, s2]);
    }

    #[test]
    fn merge_history_series_matches_reference_on_empty_irregular_and_duplicate_cycles() {
        // Empty first cycle still contributes sample timestamps from later cycles,
        // while its own `member_used_at` returns `None`.
        let empty_first = series_fixture(
            "5h",
            None,
            true,
            vec![
                Cycle {
                    reset: 18_000,
                    last: 18_000,
                    points: vec![],
                },
                Cycle {
                    reset: 36_000,
                    last: 25_000,
                    points: vec![(20_000, 99), (25_000, 99)],
                },
            ],
        );
        // Duplicate timestamps, shadowed duplicate cycle starts, empty middle and trailing cycles,
        // overlapping points past next cycle start, and `cycle_start > cycle_end`.
        let irregular = series_fixture(
            "5h",
            Some("Irregular"),
            true,
            vec![
                Cycle {
                    reset: 18_000,
                    last: 18_000,
                    points: vec![(1_000, 10), (1_000, 40), (22_000, 75)],
                },
                Cycle {
                    reset: 18_000,
                    last: 18_000,
                    points: vec![],
                },
                Cycle {
                    reset: 20_000,
                    last: 15_000,
                    points: vec![(1_000, 55), (12_000, 120)],
                },
                Cycle {
                    reset: 21_000,
                    last: 21_000,
                    points: vec![(23_000, 88)], // cycle_start > cycle_end -> Some(0)
                },
                Cycle {
                    reset: 40_000,
                    last: 40_000,
                    points: vec![], // empty trailing cycle extends last_end to 40_000
                },
            ],
        );
        // `first_ts > last_end` always yields `None` but still contributes sample timestamps.
        let inverted_bounds = series_fixture(
            "5h",
            None,
            true,
            vec![
                Cycle {
                    reset: 10_000,
                    last: 10_000,
                    points: vec![(30_000, 50)],
                },
                Cycle {
                    reset: 5_000,
                    last: 5_000,
                    points: vec![(35_000, 60)],
                },
            ],
        );
        assert_matches_reference(
            "5h",
            &[empty_first.clone(), irregular.clone(), inverted_bounds],
        );
        assert_matches_reference("5h", &[empty_first]);
        assert_matches_reference("5h", &[]);

        // `last_end == i64::MAX` must not overflow when emitting post-end transitions.
        let max_end = series_fixture(
            "5h",
            None,
            false,
            vec![Cycle {
                reset: i64::MAX,
                last: i64::MAX,
                points: vec![(i64::MAX - 10, 25), (i64::MAX, 75)],
            }],
        );
        assert_matches_reference("5h", &[max_end]);
    }

    #[test]
    fn merge_history_series_matches_reference_on_unsorted_imported_fallback() {
        let sorted = series_fixture(
            "weekly",
            Some("Sorted"),
            false,
            vec![
                Cycle {
                    reset: 604_800,
                    last: 600_000,
                    points: vec![(10_000, 10), (300_000, 50), (600_000, 80)],
                },
                Cycle {
                    reset: 1_209_600,
                    last: 1_100_000,
                    points: vec![(700_000, 20), (1_100_000, 60)],
                },
            ],
        );
        let unsorted_points = series_fixture(
            "weekly",
            None,
            true,
            vec![Cycle {
                reset: 604_800,
                last: 604_800,
                points: vec![(100_000, 20), (400_000, 70), (200_000, 90)],
            }],
        );
        let unsorted_cycles = series_fixture(
            "weekly",
            None,
            true,
            vec![
                Cycle {
                    reset: 604_800,
                    last: 604_800,
                    points: vec![(50_000, 30)],
                },
                Cycle {
                    reset: 1_209_600,
                    last: 1_209_600,
                    points: vec![(900_000, 60)],
                },
                // Out-of-order cycle start appearing after a cycle that starts past last_end.
                Cycle {
                    reset: 800_000,
                    last: 800_000,
                    points: vec![(250_000, 45), (500_000, 85)],
                },
            ],
        );
        assert_matches_reference("weekly", &[sorted, unsorted_points, unsorted_cycles]);
    }

    #[test]
    fn merge_history_series_differential_fuzz_matches_reference() {
        struct XorShift64(u64);
        impl XorShift64 {
            fn next(&mut self) -> u64 {
                let mut x = self.0;
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                self.0 = x;
                x
            }
            fn range(&mut self, lo: i64, hi: i64) -> i64 {
                lo + (self.next() % ((hi - lo + 1) as u64)) as i64
            }
        }

        let mut rng = XorShift64(0x9E37_79B9_7F4A_7C15);
        let ids = ["5h", "session", "weekly", "monthly", "custom"];

        for _ in 0..1_000 {
            let member_count = rng.range(0, 6) as usize;
            let id = ids[(rng.next() as usize) % ids.len()];
            let mut raw = Vec::with_capacity(member_count);
            for idx in 0..member_count {
                let mode = rng.next() % 5;
                let cycle_count = rng.range(0, 7) as usize;
                let mut cycles = Vec::with_capacity(cycle_count);
                let mut base_t = rng.range(-50_000, 50_000);
                for _ in 0..cycle_count {
                    let point_count = if (mode == 2 || mode == 4) && rng.next().is_multiple_of(4) {
                        0
                    } else {
                        rng.range(0, 6) as usize
                    };
                    let mut points = Vec::with_capacity(point_count);
                    let mut t = base_t;
                    for _ in 0..point_count {
                        match mode {
                            0 => t += rng.range(1, 500),
                            1 => t += rng.range(0, 2_000),
                            2 => t += rng.range(0, 5),
                            3 => t = base_t + rng.range(-500, 1_000),
                            _ => t = rng.range(-100, 100),
                        }
                        let used = if rng.next().is_multiple_of(20) {
                            rng.range(0, 255) as u8
                        } else {
                            rng.range(0, 100) as u8
                        };
                        points.push((t, used));
                    }
                    let reset = match mode {
                        0 => base_t + 18_000,
                        1 => base_t + rng.range(-500, 25_000),
                        2 => base_t + rng.range(-10, 20),
                        3 => base_t + rng.range(-1_000, 20_000),
                        _ => rng.range(-100, 100),
                    };
                    let last = if rng.next().is_multiple_of(3) {
                        points.last().map_or(reset, |&(pt, _)| pt)
                    } else {
                        reset + rng.range(-20, 20)
                    };
                    cycles.push(Cycle {
                        reset,
                        last,
                        points,
                    });
                    match mode {
                        0 => base_t += 18_000 + rng.range(-100, 100),
                        1 => base_t += rng.range(0, 30_000),
                        2 => base_t += rng.range(0, 5),
                        3 => base_t += rng.range(-10_000, 20_000),
                        _ => base_t = rng.range(-100, 100),
                    }
                }
                raw.push(Series {
                    id: id.into(),
                    title: rng.next().is_multiple_of(3).then(|| format!("t{idx}")),
                    cycles,
                    imported: rng.next().is_multiple_of(2),
                });
            }
            assert_matches_reference(id, &raw);
        }
    }
}
