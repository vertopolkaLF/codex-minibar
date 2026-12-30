use std::{fs, path::Path};

use anyhow::{Context, Result};
use chrono::{DateTime, Datelike, Duration, Local, TimeZone, Timelike, Utc};
use serde::{Deserialize, Serialize};

use crate::quota::limits::LimitWindow;
use crate::settings::{ActivationPool, AutoActivationPause, ScheduledActivation};

/// Auto activation must leave the upcoming planned window untouched.
pub const AUTO_ACTIVATION_SCHEDULE_GUARD: Duration = Duration::hours(6);

/// A real 5-hour window advance moves the deadline by hours. Smaller changes
/// are API timestamp jitter, including a value rounding across a minute.
const NEW_WINDOW_MINIMUM_ADVANCE: Duration = Duration::minutes(5);

/// Codex reset probes must be close enough to describe one continuous API
/// observation series rather than unrelated polls hours apart.
const UNACTIVATED_PROBE_MAX_GAP: Duration = Duration::minutes(5);

/// After a failed Codex exec, wait before spending another activation attempt.
/// A real ChatGPT session window is one-shot per five hours, so this must not
/// hammer the model while confirmation is still catching up.
pub const UNACTIVATED_RETRY_COOLDOWN: Duration = Duration::minutes(15);

/// A real 5-hour deadline stays put; second-level jitter is not a slide.
const FROZEN_RESET_TOLERANCE: Duration = Duration::seconds(2);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct UnactivatedResetObservation {
    sampled_at: DateTime<Utc>,
    resets_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivationState {
    /// Last observed primary `resets_at`, normalized to a whole minute.
    ///
    /// Claude's endpoint can vary seconds and fractional seconds of the same
    /// deadline on consecutive reads. That is not a new window and must never
    /// retrigger an activation.
    #[serde(default, alias = "last_activated_reset")]
    pub last_seen_resets_at: Option<DateTime<Utc>>,
    /// Last command attempt, successful or not. Surfaced in the UI.
    #[serde(default)]
    pub last_attempt_at: Option<DateTime<Utc>>,
    /// Prevent repeated activation attempts while a provider still reports no
    /// active 5h window after one attempt.
    #[serde(default)]
    pub attempted_without_active_window: bool,
    /// Up to two preceding Codex reset samples used to distinguish a fixed,
    /// active deadline from the moving `request time + 5h` placeholder.
    #[serde(default)]
    unactivated_reset_observations: Vec<UnactivatedResetObservation>,
    /// A reset observed unchanged in two neighboring Codex responses. While
    /// this stays fixed, the 5-hour window is known to be active.
    #[serde(default)]
    stable_unactivated_candidate_reset: Option<DateTime<Utc>>,
    /// The exact weekly occurrence already fired for each schedule rule.
    #[serde(default)]
    pub fired_scheduled_occurrences: std::collections::HashMap<String, DateTime<Utc>>,
    /// Cooldown only applies inside the current process. A restart after a
    /// failed exec must be allowed to try immediately with a new command.
    #[serde(skip)]
    attempted_this_process: bool,
    /// Independent state for a provider's secondary 5-hour pool (Antigravity
    /// Claude + GPT). Kept optional so single-pool TOML files stay unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary: Option<Box<ActivationState>>,
}

/// Resolve each wall-clock occurrence independently. Skip a missing spring
/// hour and use only the first occurrence of a repeated autumn hour.
fn scheduled_time(rule: &ScheduledActivation, date: chrono::NaiveDate) -> Option<DateTime<Utc>> {
    let local = date.and_hms_opt(
        u32::from(rule.time_minutes / 60),
        u32::from(rule.time_minutes % 60),
        0,
    )?;
    Local
        .from_local_datetime(&local)
        .earliest()
        .map(|time| time.with_timezone(&Utc))
}

fn next_scheduled_activation_on(
    rule: &ScheduledActivation,
    weekday: u8,
    now: DateTime<Utc>,
) -> DateTime<Utc> {
    let today = now.with_timezone(&Local).date_naive();
    let days = (u32::from(weekday) + 7 - today.weekday().num_days_from_monday()) % 7;
    // The first date may have passed and the next week may have a DST gap.
    [0, 7, 14]
        .into_iter()
        .filter_map(|offset| today.checked_add_signed(Duration::days(i64::from(days) + offset)))
        .filter_map(|date| scheduled_time(rule, date))
        .find(|time| *time > now)
        .unwrap_or(DateTime::<Utc>::MAX_UTC)
}

/// Returns the earliest next occurrence among all selected weekdays.
pub fn next_scheduled_activation(rule: &ScheduledActivation, now: DateTime<Utc>) -> DateTime<Utc> {
    rule.weekdays
        .iter()
        .copied()
        .map(|weekday| next_scheduled_activation_on(rule, weekday, now))
        .min()
        .unwrap_or_else(|| next_scheduled_activation_on(rule, rule.weekday, now))
}

/// Finds a rule due since the last poll for the primary pool.
pub fn due_scheduled_activation<'a>(
    rules: &'a [ScheduledActivation],
    state: &ActivationState,
    now: DateTime<Utc>,
) -> Option<(&'a ScheduledActivation, DateTime<Utc>)> {
    due_scheduled_activation_for(rules, state, ActivationPool::Primary, now)
}

/// Finds a rule due since the last poll for `pool`. A six-hour grace period
/// fires a planned activation after wake/resume without replaying stale calendar work.
pub fn due_scheduled_activation_for<'a>(
    rules: &'a [ScheduledActivation],
    state: &ActivationState,
    pool: ActivationPool,
    now: DateTime<Utc>,
) -> Option<(&'a ScheduledActivation, DateTime<Utc>)> {
    let fired = state
        .for_pool(pool)
        .map(|pool_state| &pool_state.fired_scheduled_occurrences);
    let today = now.with_timezone(&Local).date_naive();
    let dates = [Some(today), today.pred_opt()];
    rules
        .iter()
        .filter(|rule| rule.enabled && rule.target.includes(pool))
        .flat_map(|rule| {
            dates.into_iter().flatten().filter_map(move |date| {
                let weekday = date.weekday().num_days_from_monday() as u8;
                if !rule.weekdays.contains(&weekday) {
                    return None;
                }
                let occurrence = scheduled_time(rule, date)?;
                (occurrence <= now
                    && now - occurrence <= AUTO_ACTIVATION_SCHEDULE_GUARD
                    && fired.and_then(|map| map.get(&rule.id)) != Some(&occurrence))
                .then_some((rule, occurrence))
            })
        })
        .min_by_key(|(_, occurrence)| *occurrence)
}

pub fn scheduled_activation_within(
    rules: &[ScheduledActivation],
    now: DateTime<Utc>,
    within: Duration,
) -> bool {
    scheduled_activation_within_for(rules, ActivationPool::Primary, now, within)
}

pub fn scheduled_activation_within_for(
    rules: &[ScheduledActivation],
    pool: ActivationPool,
    now: DateTime<Utc>,
    within: Duration,
) -> bool {
    rules
        .iter()
        .filter(|rule| rule.enabled && rule.target.includes(pool))
        .any(|rule| next_scheduled_activation(rule, now) - now <= within)
}

/// Returns whether the current local time is inside any enabled pause for the
/// provider handled by the caller. Endpoints are inclusive so 00:00–23:59 is
/// a convenient way to express a whole-day pause.
pub fn auto_activation_paused(rules: &[AutoActivationPause], now: DateTime<Utc>) -> bool {
    let local_now = now.with_timezone(&Local);
    let weekday = local_now.weekday().num_days_from_monday() as u8;
    let previous_weekday = (weekday + 6) % 7;
    let minutes = (local_now.hour() * 60 + local_now.minute()) as u16;
    rules.iter().any(|rule| {
        if !rule.enabled {
            return false;
        }
        if rule.start_time_minutes <= rule.end_time_minutes {
            rule.occurs_on(weekday)
                && (rule.start_time_minutes..=rule.end_time_minutes).contains(&minutes)
        } else {
            // An overnight period starts on its selected day and ends on the
            // following day, so the early-morning half belongs to yesterday's
            // selected weekday rather than today's.
            (rule.occurs_on(weekday) && minutes >= rule.start_time_minutes)
                || (rule.occurs_on(previous_weekday) && minutes <= rule.end_time_minutes)
        }
    })
}

impl ActivationState {
    pub fn for_pool(&self, pool: ActivationPool) -> Option<&Self> {
        match pool {
            ActivationPool::Primary => Some(self),
            ActivationPool::Secondary => self.secondary.as_deref(),
        }
    }

    pub fn for_pool_mut(&mut self, pool: ActivationPool) -> &mut Self {
        match pool {
            ActivationPool::Primary => self,
            ActivationPool::Secondary => self.secondary.get_or_insert_with(Default::default),
        }
    }

    /// Antigravity reports a never-used 5-hour pool with no reset deadline
    /// (`resets_at == None`), and reports a previously-used, reset-and-idle
    /// 5-hour pool with a synthetic sliding `now + 5h` reset timestamp until
    /// a real request freezes the deadline. Never double-activate a window
    /// that is already running.
    pub fn decide_when_inactive(
        &self,
        window: &LimitWindow,
        is_unactivated_candidate: bool,
        sampled_at: DateTime<Utc>,
    ) -> Decision {
        if window.is_empty() {
            return Decision::Skip;
        }
        if is_unactivated_candidate {
            let Some(resets_at) = window.resets_at else {
                return Decision::Skip;
            };
            if self
                .stable_unactivated_candidate_reset
                .is_some_and(|stable| reset_is_stable(stable, resets_at))
            {
                return Decision::Skip;
            }
            return self.decide_sliding_window(sampled_at, resets_at);
        }
        if window.resets_at.is_none() && !self.attempted_without_active_window {
            Decision::ActivateNow
        } else {
            Decision::Skip
        }
    }

    fn decide_sliding_window(
        &self,
        sampled_at: DateTime<Utc>,
        resets_at: DateTime<Utc>,
    ) -> Decision {
        let current = UnactivatedResetObservation {
            sampled_at,
            resets_at,
        };
        match self.unactivated_reset_observations.as_slice() {
            [first, second] if unactivated_reset_series_is_moving(first, second, &current) => {
                Decision::ActivateNow
            }
            _ => Decision::Skip,
        }
    }

    pub fn record_scheduled_activation(&mut self, rule_id: &str, occurrence: DateTime<Utc>) {
        self.fired_scheduled_occurrences
            .insert(rule_id.into(), occurrence);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    ActivateNow,
    Skip,
}

impl ActivationState {
    /// Activate only when the primary reset timestamp changed since the last
    /// observation. Seconds and fractional-second jitter are ignored; the
    /// first normal sample only establishes a baseline.
    ///
    /// `is_unactivated_candidate` marks a response that resembles Codex's
    /// synthetic 5h placeholder. Two identical reset timestamps confirm an
    /// active window; activation requires three timestamps that each move
    /// forward inside one five-minute observation series.
    pub fn decide(
        &self,
        primary: &LimitWindow,
        is_unactivated_candidate: bool,
        sampled_at: DateTime<Utc>,
    ) -> Decision {
        // An empty primary window means the provider does not currently expose
        // a session limit. It is not evidence of an available-but-idle window.
        if primary.is_empty() {
            return Decision::Skip;
        }
        if is_unactivated_candidate {
            let Some(resets_at) = primary.resets_at else {
                return Decision::Skip;
            };
            if self
                .stable_unactivated_candidate_reset
                .is_some_and(|stable| reset_is_stable(stable, resets_at))
            {
                return Decision::Skip;
            }
            // A freshly reset real session also looks like `sampled_at + 5h`
            // during its first minutes. Preserve the normal reset-transition
            // behavior: a full-window jump from a previously established
            // deadline activates immediately. A synthetic probe already in
            // progress is excluded because its moving timestamps are not an
            // established active-window baseline.
            if self.unactivated_reset_observations.is_empty()
                && self.last_seen_resets_at.is_some_and(|previous| {
                    is_new_window(normalize_reset(previous), normalize_reset(resets_at))
                })
            {
                return Decision::ActivateNow;
            }
            return self.decide_sliding_window(sampled_at, resets_at);
        }
        let Some(resets_at) = primary.resets_at else {
            return if self.attempted_without_active_window {
                Decision::Skip
            } else {
                Decision::ActivateNow
            };
        };
        // A reset deadline can appear one poll after a successful activation.
        // Treat that as confirmation of the attempt, not as another new
        // window. `observe` will store the deadline and clear the guard.
        if self.attempted_without_active_window {
            return Decision::Skip;
        }
        let resets_at = normalize_reset(resets_at);
        match self.last_seen_resets_at {
            Some(previous) if is_new_window(normalize_reset(previous), resets_at) => {
                Decision::ActivateNow
            }
            _ => Decision::Skip,
        }
    }

    /// Remember the latest primary reset time so the next poll can detect a
    /// real new window rather than endpoint timestamp jitter. Codex
    /// placeholder candidates are tracked across neighboring samples until the
    /// deadline is either stable twice or moving three times.
    pub fn observe(
        &mut self,
        primary: &LimitWindow,
        is_unactivated_candidate: bool,
        sampled_at: DateTime<Utc>,
    ) {
        if !is_unactivated_candidate {
            self.unactivated_reset_observations.clear();
            self.stable_unactivated_candidate_reset = None;
        }
        if let Some(resets_at) = primary.resets_at {
            self.last_seen_resets_at = Some(normalize_reset(resets_at));
            if is_unactivated_candidate {
                if self
                    .stable_unactivated_candidate_reset
                    .is_some_and(|stable| reset_is_stable(stable, resets_at))
                {
                    self.unactivated_reset_observations.clear();
                    self.attempted_without_active_window = false;
                    return;
                }

                if self
                    .unactivated_reset_observations
                    .last()
                    .is_some_and(|previous| reset_is_stable(previous.resets_at, resets_at))
                {
                    self.stable_unactivated_candidate_reset = Some(resets_at);
                    self.unactivated_reset_observations.clear();
                    self.attempted_without_active_window = false;
                    return;
                }

                self.stable_unactivated_candidate_reset = None;
                let current = UnactivatedResetObservation {
                    sampled_at,
                    resets_at,
                };
                if self
                    .unactivated_reset_observations
                    .last()
                    .is_some_and(|previous| !unactivated_reset_moved(previous, &current))
                {
                    self.unactivated_reset_observations.clear();
                }
                self.unactivated_reset_observations.push(current);
                if self.unactivated_reset_observations.len() > 2 {
                    self.unactivated_reset_observations.remove(0);
                }
            } else {
                self.attempted_without_active_window = false;
            }
        }
    }

    /// Records the snapshot obtained after an activation succeeded and keeps a
    /// confirmed `now + 5h` reset marked stable so the next poll neither probes
    /// again nor re-triggers activation.
    pub fn observe_confirmed_activation(
        &mut self,
        window: &LimitWindow,
        is_unactivated_candidate: bool,
        sampled_at: DateTime<Utc>,
    ) {
        self.observe(window, false, sampled_at);
        if is_unactivated_candidate && let Some(resets_at) = window.resets_at {
            self.stable_unactivated_candidate_reset = Some(resets_at);
        }
    }

    /// Clears process-local and persisted retry guards when automatic
    /// activation is turned on in settings.
    pub fn clear_manual_retry_block(&mut self) {
        self.attempted_without_active_window = false;
        self.attempted_this_process = false;
    }

    /// The worker uses a short follow-up poll while a Codex reset series still
    /// needs a second or third neighboring sample.
    pub fn awaits_unactivated_confirmation(&self) -> bool {
        self.stable_unactivated_candidate_reset.is_none()
            && !self.unactivated_reset_observations.is_empty()
    }

    pub fn recently_attempted(&self, now: DateTime<Utc>) -> bool {
        self.attempted_this_process
            && self.last_attempt_at.is_some_and(|attempted| {
                now >= attempted && now - attempted < UNACTIVATED_RETRY_COOLDOWN
            })
    }

    pub fn record_attempt(&mut self, now: DateTime<Utc>) {
        self.last_attempt_at = Some(now);
        self.attempted_without_active_window = true;
        self.attempted_this_process = true;
    }

    pub fn load_or_default(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        toml::from_str(&raw).context("parse activation state")
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let parent = path
            .parent()
            .context("activation state path has no parent")?;
        fs::create_dir_all(parent)?;
        let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
        use std::io::Write;
        temporary.write_all(toml::to_string_pretty(self)?.as_bytes())?;
        temporary.as_file().sync_all()?;
        temporary.persist(path)?;
        Ok(())
    }
}

fn normalize_reset(reset: DateTime<Utc>) -> DateTime<Utc> {
    reset
        .with_second(0)
        .and_then(|value| value.with_nanosecond(0))
        .unwrap_or(reset)
}

fn is_new_window(previous: DateTime<Utc>, current: DateTime<Utc>) -> bool {
    current - previous >= NEW_WINDOW_MINIMUM_ADVANCE
}

fn reset_is_stable(previous: DateTime<Utc>, current: DateTime<Utc>) -> bool {
    (current - previous).abs() <= FROZEN_RESET_TOLERANCE
}

fn unactivated_reset_moved(
    previous: &UnactivatedResetObservation,
    current: &UnactivatedResetObservation,
) -> bool {
    let sample_gap = current.sampled_at - previous.sampled_at;
    let reset_shift = current.resets_at - previous.resets_at;
    sample_gap > Duration::zero()
        && sample_gap <= UNACTIVATED_PROBE_MAX_GAP
        && reset_shift > FROZEN_RESET_TOLERANCE
        && reset_shift <= UNACTIVATED_PROBE_MAX_GAP
}

fn unactivated_reset_series_is_moving(
    first: &UnactivatedResetObservation,
    second: &UnactivatedResetObservation,
    third: &UnactivatedResetObservation,
) -> bool {
    unactivated_reset_moved(first, second)
        && unactivated_reset_moved(second, third)
        && third.sampled_at - first.sampled_at <= UNACTIVATED_PROBE_MAX_GAP
        && third.resets_at - first.resets_at <= UNACTIVATED_PROBE_MAX_GAP
}

/// A single Codex sample of a just-started 5-hour window still looks like the
/// synthetic placeholder (0% used, reset ≈ now + 5h). Two neighboring samples
/// decide it: a real window keeps the same deadline, the placeholder slides
/// with the request clock. Uncertain pairs stay unconfirmed.
pub fn session_activation_confirmed(
    first: &LimitWindow,
    second: &LimitWindow,
    second_is_unactivated: bool,
) -> bool {
    if second.used_percent.is_some_and(|used| used > 1) {
        return true;
    }
    if !second_is_unactivated && !second.is_empty() {
        return true;
    }
    let (Some(first_reset), Some(second_reset)) = (first.resets_at, second.resets_at) else {
        return false;
    };
    (second_reset - first_reset).abs() <= FROZEN_RESET_TOLERANCE
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn unresolved_wall_time_cannot_fire_at_each_poll() {
        // An invalid wall time resolves to None just like a spring-forward gap.
        let rule = ScheduledActivation {
            id: "gap".into(),
            provider_id: "codex".into(),
            enabled: true,
            weekday: 0,
            weekdays: (0..7).collect(),
            time_minutes: 1440,
            target: crate::settings::ActivationTarget::Primary,
        };
        for now in [at(11, 0), at(11, 1)] {
            assert!(
                due_scheduled_activation(
                    std::slice::from_ref(&rule),
                    &ActivationState::default(),
                    now
                )
                .is_none()
            );
            assert_eq!(
                next_scheduled_activation(&rule, now),
                DateTime::<Utc>::MAX_UTC
            );
        }
    }

    fn at(hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 7, 10, hour, minute, 0).unwrap()
    }

    fn window_at(reset: DateTime<Utc>) -> LimitWindow {
        LimitWindow {
            used_percent: Some(0),
            resets_at: Some(reset),
            duration_minutes: Some(300),
        }
    }

    #[test]
    fn first_observation_only_baselines() {
        let state = ActivationState::default();
        assert_eq!(
            state.decide(&window_at(at(15, 0)), false, Utc::now()),
            Decision::Skip
        );
    }

    #[test]
    fn only_a_real_reset_advance_activates() {
        let precise = |second, nanosecond| {
            Utc.with_ymd_and_hms(2026, 7, 10, 15, 0, second)
                .unwrap()
                .with_nanosecond(nanosecond)
                .unwrap()
        };
        let cases = [
            ("new window", at(15, 0), at(15, 5), Decision::ActivateNow),
            ("unchanged", at(15, 0), at(15, 0), Decision::Skip),
            ("one-minute rounding", at(15, 0), at(15, 1), Decision::Skip),
            (
                "sub-minute jitter",
                precise(42, 824_588_000),
                precise(59, 965_796_000),
                Decision::Skip,
            ),
        ];
        for (name, previous, current, expected) in cases {
            let mut state = ActivationState::default();
            state.observe(&window_at(previous), false, Utc::now());
            assert_eq!(
                state.decide(&window_at(current), false, Utc::now()),
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn first_codex_candidate_only_starts_confirmation() {
        let sampled_at = at(15, 0);
        let primary = LimitWindow {
            used_percent: Some(0),
            resets_at: Some(sampled_at + Duration::hours(5)),
            duration_minutes: Some(300),
        };
        let mut state = ActivationState::default();

        assert_eq!(state.decide(&primary, true, sampled_at), Decision::Skip);
        state.observe(&primary, true, sampled_at);
        assert!(state.awaits_unactivated_confirmation());
    }

    #[test]
    fn two_equal_codex_resets_confirm_active_window() {
        let first_sample = at(15, 0);
        let second_sample = first_sample + Duration::seconds(30);
        let fixed_reset = first_sample + Duration::hours(5);
        let primary = window_at(fixed_reset);
        let mut state = ActivationState::default();

        state.observe(&primary, true, first_sample);
        assert_eq!(state.decide(&primary, true, second_sample), Decision::Skip);
        state.observe(&primary, true, second_sample);

        assert!(!state.awaits_unactivated_confirmation());
        assert_eq!(
            state.decide(&primary, true, second_sample + Duration::seconds(30)),
            Decision::Skip
        );
    }

    #[test]
    fn three_moving_codex_resets_trigger_activation() {
        let first_sample = at(15, 0);
        let second_sample = first_sample + Duration::seconds(30);
        let third_sample = second_sample + Duration::seconds(30);
        let mut state = ActivationState::default();

        state.observe(
            &window_at(first_sample + Duration::hours(5)),
            true,
            first_sample,
        );
        state.observe(
            &window_at(second_sample + Duration::hours(5)),
            true,
            second_sample,
        );

        assert_eq!(
            state.decide(
                &window_at(third_sample + Duration::hours(5)),
                true,
                third_sample,
            ),
            Decision::ActivateNow
        );
    }

    #[test]
    fn fresh_reset_codex_candidate_still_triggers_activation() {
        let previous_reset = at(15, 0);
        let sampled_at = previous_reset + Duration::minutes(1);
        let fresh_reset = sampled_at + Duration::hours(5);
        let mut state = ActivationState::default();
        state.observe(&window_at(previous_reset), false, Utc::now());

        assert_eq!(
            state.decide(&window_at(fresh_reset), true, sampled_at),
            Decision::ActivateNow
        );
    }

    #[test]
    fn codex_reset_series_longer_than_five_minutes_does_not_activate() {
        let first_sample = at(15, 0);
        let second_sample = first_sample + Duration::minutes(3);
        let third_sample = second_sample + Duration::minutes(3);
        let mut state = ActivationState::default();

        state.observe(
            &window_at(first_sample + Duration::hours(5)),
            true,
            first_sample,
        );
        state.observe(
            &window_at(second_sample + Duration::hours(5)),
            true,
            second_sample,
        );

        assert_eq!(
            state.decide(
                &window_at(third_sample + Duration::hours(5)),
                true,
                third_sample,
            ),
            Decision::Skip
        );
    }

    #[test]
    fn frozen_reset_after_exec_confirms_an_active_session() {
        let reset = at(15, 0) + Duration::hours(5);
        assert!(session_activation_confirmed(
            &window_at(reset),
            &window_at(reset),
            true,
        ));
        assert!(!session_activation_confirmed(
            &window_at(reset),
            &window_at(reset + Duration::seconds(10)),
            true,
        ));
        let used = LimitWindow {
            used_percent: Some(2),
            resets_at: Some(reset + Duration::seconds(10)),
            duration_minutes: Some(300),
        };
        assert!(session_activation_confirmed(
            &window_at(reset),
            &used,
            false,
        ));
    }

    #[test]
    fn recent_attempt_blocks_another_codex_exec() {
        let sampled_at = at(15, 0);
        let mut state = ActivationState::default();
        state.observe(
            &window_at(sampled_at + Duration::hours(5)),
            true,
            sampled_at,
        );
        state.record_attempt(sampled_at);
        assert!(
            state
                .recently_attempted(sampled_at + UNACTIVATED_RETRY_COOLDOWN - Duration::minutes(1))
        );
        assert!(!state.recently_attempted(sampled_at + UNACTIVATED_RETRY_COOLDOWN));
    }

    #[test]
    fn weekly_placeholder_does_not_trigger_activation() {
        let sampled_at = at(15, 0);
        let primary = LimitWindow {
            used_percent: Some(0),
            resets_at: Some(sampled_at + Duration::days(7)),
            duration_minutes: Some(10_080),
        };
        let state = ActivationState::default();

        assert_eq!(state.decide(&primary, false, sampled_at), Decision::Skip);
    }

    #[test]
    fn reset_appearing_after_activation_attempt_is_confirmation() {
        let mut state = ActivationState::default();
        state.observe(&window_at(at(15, 0)), false, Utc::now());
        state.record_attempt(at(15, 1));

        assert_eq!(
            state.decide(&window_at(at(20, 0)), false, Utc::now()),
            Decision::Skip
        );
        state.observe(&window_at(at(20, 0)), false, Utc::now());
        // The confirmed deadline is the new baseline and the next real advance
        // activates again.
        assert_eq!(
            state.decide(&window_at(at(20, 0)), false, Utc::now()),
            Decision::Skip
        );
        assert_eq!(
            state.decide(&window_at(at(23, 0)), false, Utc::now()),
            Decision::ActivateNow
        );
    }

    #[test]
    fn never_activates_when_the_session_window_is_absent() {
        let mut state = ActivationState {
            last_seen_resets_at: Some(at(15, 0)),
            ..ActivationState::default()
        };
        assert_eq!(
            state.decide(&LimitWindow::default(), false, Utc::now()),
            Decision::Skip
        );
        // An absent window keeps the previous baseline.
        state.observe(&LimitWindow::default(), false, Utc::now());
        assert_eq!(
            state.decide(&window_at(at(20, 0)), false, Utc::now()),
            Decision::ActivateNow
        );
        state.record_attempt(at(10, 0));
        assert_eq!(
            state.decide(&LimitWindow::default(), false, Utc::now()),
            Decision::Skip
        );
    }

    #[test]
    fn loads_legacy_last_activated_reset_as_baseline() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("activation.toml");
        fs::write(
            &path,
            "last_activated_reset = \"2026-07-10T15:00:00Z\"\nlast_attempt_at = \"2026-07-10T10:00:00Z\"\n",
        )
        .unwrap();
        let state = ActivationState::load_or_default(&path).unwrap();
        assert_eq!(state.last_seen_resets_at, Some(at(15, 0)));
        assert_eq!(state.last_attempt_at, Some(at(10, 0)));
    }

    #[test]
    fn state_survives_restart() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("activation.toml");
        let mut state = ActivationState::default();
        state.observe(&window_at(at(15, 0)), false, Utc::now());
        state.record_attempt(at(10, 0));
        state.save(&path).unwrap();
        let restored = ActivationState::load_or_default(&path).unwrap();
        assert_eq!(restored.last_seen_resets_at, Some(at(15, 0)));
        assert_eq!(restored.last_attempt_at, Some(at(10, 0)));
        assert!(restored.attempted_without_active_window);
        assert!(
            !restored.recently_attempted(at(10, 1)),
            "cooldown is process-local and must not survive restart"
        );
    }

    #[test]
    fn codex_confirmation_series_survives_restart() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("activation.toml");
        let sampled_at = at(15, 0);
        let primary = window_at(sampled_at + Duration::hours(5));
        let mut state = ActivationState::default();
        state.observe(&primary, true, sampled_at);

        state.save(&path).unwrap();
        let restored = ActivationState::load_or_default(&path).unwrap();

        assert_eq!(restored, state);
        assert!(restored.awaits_unactivated_confirmation());
    }

    fn schedule_at_local(when: DateTime<Local>) -> ScheduledActivation {
        ScheduledActivation {
            id: "test-rule".into(),
            provider_id: "codex".into(),
            weekday: when.weekday().num_days_from_monday() as u8,
            weekdays: vec![when.weekday().num_days_from_monday() as u8],
            time_minutes: (when.hour() * 60 + when.minute()) as u16,
            enabled: true,
            target: crate::settings::ActivationTarget::Primary,
        }
    }

    #[test]
    fn scheduled_occurrence_is_due_once_after_its_local_time() {
        let now = Utc::now();
        let rule = schedule_at_local((now - Duration::minutes(1)).with_timezone(&Local));
        let mut state = ActivationState::default();
        let rules = [rule.clone()];
        let (due_rule, occurrence) = due_scheduled_activation(&rules, &state, now).unwrap();
        assert_eq!(due_rule.id, rule.id);
        state.record_scheduled_activation(&rule.id, occurrence);
        assert!(due_scheduled_activation(&[rule], &state, now).is_none());
    }

    #[test]
    fn upcoming_schedule_blocks_automatic_activation_for_six_hours() {
        let now = Utc::now();
        let rule = schedule_at_local((now + Duration::hours(2)).with_timezone(&Local));
        assert!(scheduled_activation_within(
            &[rule],
            now,
            AUTO_ACTIVATION_SCHEDULE_GUARD
        ));
    }

    #[test]
    fn a_multi_day_rule_recognizes_the_latest_selected_day_as_due() {
        let now = Utc::now();
        let local_now = now.with_timezone(&Local);
        let today = local_now.weekday().num_days_from_monday() as u8;
        let tomorrow = (today + 1) % 7;
        let rule = ScheduledActivation {
            id: "weekdays".into(),
            provider_id: "claude".into(),
            weekday: today,
            weekdays: vec![today, tomorrow],
            time_minutes: (local_now.hour() * 60 + local_now.minute()) as u16,
            enabled: true,
            target: crate::settings::ActivationTarget::Primary,
        };

        let (_, occurrence) = due_scheduled_activation(&[rule], &ActivationState::default(), now)
            .expect("today's occurrence should be within the catch-up window");
        assert_eq!(
            occurrence
                .with_timezone(&Local)
                .weekday()
                .num_days_from_monday() as u8,
            today
        );
    }

    #[test]
    fn automatic_activation_pause_matches_selected_weekend_period() {
        let local = Local
            .with_ymd_and_hms(2026, 7, 11, 12, 0, 0)
            .single()
            .unwrap();
        let pause = AutoActivationPause {
            id: "weekend".into(),
            provider_id: "claude".into(),
            weekdays: vec![5, 6],
            start_time_minutes: 0,
            end_time_minutes: 23 * 60 + 59,
            enabled: true,
        };

        assert!(auto_activation_paused(
            std::slice::from_ref(&pause),
            local.with_timezone(&Utc)
        ));
        assert!(!auto_activation_paused(
            &[pause],
            (local + Duration::days(2)).with_timezone(&Utc),
        ));
    }

    #[test]
    fn automatic_activation_pause_supports_overnight_periods() {
        let pause = AutoActivationPause {
            id: "overnight".into(),
            provider_id: "codex".into(),
            weekdays: vec![4],
            start_time_minutes: 22 * 60,
            end_time_minutes: 7 * 60,
            enabled: true,
        };
        let late = Local
            .with_ymd_and_hms(2026, 7, 10, 23, 0, 0)
            .single()
            .unwrap();
        let morning = Local
            .with_ymd_and_hms(2026, 7, 11, 6, 0, 0)
            .single()
            .unwrap();

        assert!(auto_activation_paused(
            std::slice::from_ref(&pause),
            late.with_timezone(&Utc)
        ));
        assert!(auto_activation_paused(
            &[pause],
            morning.with_timezone(&Utc)
        ));
    }

    #[test]
    fn decide_when_inactive_only_activates_missing_reset_until_active_window_resets() {
        let inactive = LimitWindow {
            used_percent: Some(0),
            resets_at: None,
            duration_minutes: Some(300),
        };
        let active = LimitWindow {
            used_percent: Some(0),
            resets_at: Some(at(17, 0)),
            duration_minutes: Some(300),
        };

        let mut state = ActivationState::default();
        assert_eq!(
            state.decide_when_inactive(&inactive, false, at(12, 0)),
            Decision::ActivateNow
        );
        assert_eq!(
            state.decide_when_inactive(&active, false, at(12, 0)),
            Decision::Skip
        );

        state.record_attempt(at(12, 0));
        assert_eq!(
            state.decide_when_inactive(&inactive, false, at(12, 1)),
            Decision::Skip
        );

        state.observe(&active, false, at(12, 5));
        assert_eq!(
            state.decide_when_inactive(&active, false, at(12, 5)),
            Decision::Skip
        );
        assert_eq!(
            state.decide_when_inactive(&inactive, false, at(17, 5)),
            Decision::ActivateNow
        );
    }

    #[test]
    fn decide_when_inactive_activates_after_three_sliding_samples_and_keeps_confirmed_stable() {
        let s1 = at(12, 0);
        let s2 = s1 + Duration::seconds(30);
        let s3 = s2 + Duration::seconds(30);
        let sliding = |t: DateTime<Utc>| window_at(t + Duration::hours(5) + Duration::minutes(1));

        let mut state = ActivationState::default();
        assert_eq!(
            state.decide_when_inactive(&sliding(s1), true, s1),
            Decision::Skip
        );
        state.observe(&sliding(s1), true, s1);
        assert!(state.awaits_unactivated_confirmation());

        assert_eq!(
            state.decide_when_inactive(&sliding(s2), true, s2),
            Decision::Skip
        );
        state.observe(&sliding(s2), true, s2);
        assert!(state.awaits_unactivated_confirmation());

        assert_eq!(
            state.decide_when_inactive(&sliding(s3), true, s3),
            Decision::ActivateNow
        );

        let frozen = sliding(s3);
        state.observe_confirmed_activation(&frozen, true, s3 + Duration::seconds(10));
        assert!(!state.awaits_unactivated_confirmation());
        assert_eq!(
            state.decide_when_inactive(&frozen, true, s3 + Duration::seconds(40)),
            Decision::Skip
        );
    }

    #[test]
    fn decide_when_inactive_skips_frozen_zero_percent_candidate_despite_older_baseline() {
        let mut state = ActivationState::default();
        state.observe(&window_at(at(11, 0)), false, at(6, 0));

        let s1 = at(12, 0);
        let frozen_reset = s1 + Duration::hours(5) + Duration::minutes(1);
        assert_eq!(
            state.decide_when_inactive(&window_at(frozen_reset), true, s1),
            Decision::Skip
        );
        state.observe(&window_at(frozen_reset), true, s1);
        assert!(state.awaits_unactivated_confirmation());

        let s2 = s1 + Duration::seconds(30);
        // Second-level server rounding keeps the window frozen.
        let rounded = window_at(frozen_reset + Duration::seconds(1));
        assert_eq!(
            state.decide_when_inactive(&rounded, true, s2),
            Decision::Skip
        );
        state.observe(&rounded, true, s2);
        assert!(!state.awaits_unactivated_confirmation());
    }

    #[test]
    fn activation_state_toml_roundtrip_handles_optional_secondary_pool() {
        let mut single = ActivationState::default();
        single.observe(&window_at(at(17, 0)), false, at(12, 0));
        let single_toml = toml::to_string_pretty(&single).unwrap();
        assert!(!single_toml.contains("secondary"));
        let decoded_single: ActivationState = toml::from_str(&single_toml).unwrap();
        assert_eq!(decoded_single, single);

        let mut dual = single.clone();
        dual.for_pool_mut(ActivationPool::Secondary).observe(
            &window_at(at(18, 0)),
            false,
            at(13, 0),
        );
        let dual_toml = toml::to_string_pretty(&dual).unwrap();
        assert!(dual_toml.contains("secondary"));
        let decoded_dual: ActivationState = toml::from_str(&dual_toml).unwrap();
        assert_eq!(decoded_dual, dual);
    }

    #[test]
    fn scheduled_helpers_respect_activation_targets() {
        use crate::settings::ActivationTarget;

        let now = Utc::now();
        let past_local = (now - Duration::minutes(1)).with_timezone(&Local);
        let past_day = past_local.weekday().num_days_from_monday() as u8;
        let past_minutes = (past_local.hour() * 60 + past_local.minute()) as u16;
        let future_local = (now + Duration::hours(2)).with_timezone(&Local);
        let future_day = future_local.weekday().num_days_from_monday() as u8;
        let future_minutes = (future_local.hour() * 60 + future_local.minute()) as u16;

        let due_secondary = ScheduledActivation {
            id: "sec".into(),
            provider_id: "antigravity".into(),
            weekday: past_day,
            weekdays: vec![past_day],
            time_minutes: past_minutes,
            enabled: true,
            target: ActivationTarget::Secondary,
        };
        let state = ActivationState::default();
        assert!(
            due_scheduled_activation_for(
                std::slice::from_ref(&due_secondary),
                &state,
                ActivationPool::Primary,
                now
            )
            .is_none()
        );
        assert!(
            due_scheduled_activation_for(
                std::slice::from_ref(&due_secondary),
                &state,
                ActivationPool::Secondary,
                now
            )
            .is_some()
        );

        let due_both = ScheduledActivation {
            target: ActivationTarget::Both,
            ..due_secondary
        };
        assert!(
            due_scheduled_activation_for(
                std::slice::from_ref(&due_both),
                &state,
                ActivationPool::Primary,
                now
            )
            .is_some()
        );
        assert!(
            due_scheduled_activation_for(&[due_both], &state, ActivationPool::Secondary, now)
                .is_some()
        );

        let upcoming_primary = ScheduledActivation {
            id: "prim-soon".into(),
            provider_id: "antigravity".into(),
            weekday: future_day,
            weekdays: vec![future_day],
            time_minutes: future_minutes,
            enabled: true,
            target: ActivationTarget::Primary,
        };
        assert!(scheduled_activation_within_for(
            std::slice::from_ref(&upcoming_primary),
            ActivationPool::Primary,
            now,
            AUTO_ACTIVATION_SCHEDULE_GUARD
        ));
        assert!(!scheduled_activation_within_for(
            &[upcoming_primary],
            ActivationPool::Secondary,
            now,
            AUTO_ACTIVATION_SCHEDULE_GUARD
        ));
    }
}
