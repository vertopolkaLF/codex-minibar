//! A group's quota is a sum of account percentages, never a synthetic
//! LimitWindow (which is bounded to 100 and has only one reset).
use super::{
    history::{Cycle, Series},
    limits::{PaceTip, ProviderLimits},
    widget_data,
};
use crate::{
    providers::instances::ProviderId,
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

pub(crate) fn quota(members: &[ProviderId], limits: &ProviderLimits, id: &str) -> Option<Quota> {
    let mut label = None;
    let segments = members
        .iter()
        .copied()
        .filter_map(|provider| {
            let metric = widget_data::resolve_metric(provider, limits.get(provider), id)?;
            if metric.resolved_id != id {
                return None;
            }
            let remaining = metric.window.remaining_percent()?;
            label.get_or_insert(metric.label);
            Some(Segment {
                provider,
                remaining,
                reset: metric.window.resets_at,
                // Group bars always draw remaining, so the marker uses that scale.
                pace: metric.window.pace_tip(false, Utc::now()),
            })
        })
        .collect();
    Some(Quota {
        label: label?,
        segments,
    })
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
}
