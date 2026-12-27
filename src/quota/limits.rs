use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::providers::instances::ProviderId;
use crate::providers::registry::ProviderKind;
use crate::settings::ActivationPool;
use crate::usage::UsageStatistics;

/// Windows longer than this are treated as weekly (or similar), not the 5h session.
const SHORT_WINDOW_MAX_MINUTES: u32 = 12 * 60;
const FIVE_HOUR_WINDOW_MINUTES: u32 = 5 * 60;
/// Codex rounds the synthetic reset deadline and the request timestamp
/// independently. Keep this small so a real active window is not mistaken for
/// an unactivated one.
const UNACTIVATED_RESET_TOLERANCE: Duration = Duration::minutes(5);

/// Provider field name for Codex Plus Luna Reserve (`additional_rate_limits`).
pub const GPT_RESERVE_LIMIT_ID: &str = "gpt-reserve";
/// User-facing label for [`GPT_RESERVE_LIMIT_ID`].
pub const LUNA_RESERVE_TITLE: &str = "Luna Reserve";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LimitWindow {
    pub used_percent: Option<u8>,
    pub resets_at: Option<DateTime<Utc>>,
    pub duration_minutes: Option<u32>,
}

/// Exact provider-reported values behind a quota percentage, when available.
/// These remain separate from `LimitWindow` so existing providers can keep
/// reporting percentages without inventing absolute counts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageAmount {
    pub used: f64,
    pub limit: f64,
}

/// A granted dollar balance reported directly in USD: Claude's promotional
/// cloud-session credits or Cursor's credit grants.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CloudSessionCredits {
    pub limit_dollars: f64,
    pub used_dollars: f64,
    pub remaining_dollars: f64,
    pub locked: bool,
}

impl CloudSessionCredits {
    /// Spent share of the grant, for the card's progress bar.
    pub fn used_percent(&self) -> u8 {
        (self.used_dollars / self.limit_dollars * 100.0)
            .round()
            .clamp(0.0, 100.0) as u8
    }
}

/// A named quota window supplied in addition to the standard session and
/// weekly limits. Claude adds model- and feature-specific windows over time,
/// so these must remain data-driven rather than being discarded by a fixed
/// two-window model.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AdditionalLimit {
    /// Stable field name from the provider response, used as the UI identity.
    pub id: String,
    /// Human-readable title, such as "Fable" or "Opus".
    pub title: String,
    pub window: LimitWindow,
}

/// Provider-reported spending information which is not necessarily a quota
/// percentage. OpenRouter can report usage even when a key has no spending
/// limit, so this stays separate from [`LimitWindow`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SpendingSummary {
    pub used_microusd: u64,
    pub limit_microusd: Option<u64>,
    pub remaining_microusd: Option<u64>,
    pub resets_at: Option<DateTime<Utc>>,
    pub reset_kind: Option<String>,
    /// Account-level OpenRouter credit balance, independent from an API key's
    /// optional spending limit.
    #[serde(default)]
    pub balance_microusd: Option<u64>,
}

/// Per-key OpenRouter usage nested under an account snapshot.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OpenRouterApiKeySnapshot {
    /// User-selected name, separate from the cached remote label.
    #[serde(default)]
    pub local_name: Option<String>,
    pub id: String,
    pub label: Option<String>,
    /// Collapsed key fingerprint for display, never the full secret.
    #[serde(default)]
    pub masked_key: Option<String>,
    pub spending: SpendingSummary,
    /// False when the card is shown from cache/placeholder and live usage
    /// has not been fetched yet (or the latest fetch failed).
    #[serde(default = "default_true")]
    pub has_live_usage: bool,
    /// Absolute expiry from OpenRouter (`expires_at`), when known.
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
    /// True when OpenRouter reports the key as disabled (including after expiry).
    #[serde(default)]
    pub disabled: bool,
}

impl OpenRouterApiKeySnapshot {
    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        self.disabled || self.expires_at.is_some_and(|at| at <= now)
    }
}

fn default_true() -> bool {
    true
}

/// Independent OpenRouter account data. The account balance is shared by all
/// API keys in the account and is fetched through its management key.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OpenRouterAccountSnapshot {
    pub id: String,
    pub name: String,
    pub api_keys: Vec<OpenRouterApiKeySnapshot>,
    pub balance_microusd: Option<u64>,
    /// Account-wide purchased credits from `/credits`, independent of which
    /// API keys are tracked locally. Older persisted snapshots omit this.
    #[serde(default)]
    pub total_credits_microusd: Option<u64>,
}

/// One tracked OpenCode Go API key and the quota windows its own usage
/// endpoint reported. Go Teams members have independent limits, so one
/// provider instance can hold several keys.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OpenCodeGoKeySnapshot {
    /// Stable key identity from settings. The key material never leaves the
    /// protected secret store.
    pub id: String,
    /// User-selected name, separate from the stored key.
    #[serde(default)]
    pub local_name: Option<String>,
    /// Collapsed key fingerprint for display, never the full secret.
    #[serde(default)]
    pub masked_key: Option<String>,
    /// Five-hour window for this key.
    pub rolling: LimitWindow,
    /// Weekly window for this key.
    pub weekly: LimitWindow,
    /// Monthly window, absent when the API omits it.
    #[serde(default)]
    pub monthly: Option<LimitWindow>,
    /// Why this key produced no sample, such as an HTTP error or a missing
    /// credential. Successful keys keep their windows.
    #[serde(default)]
    pub error: Option<String>,
    pub sampled_at: DateTime<Utc>,
}

impl OpenCodeGoKeySnapshot {
    /// Whether the endpoint reported at least one usable window.
    pub fn has_windows(&self) -> bool {
        !self.rolling.is_empty()
            || !self.weekly.is_empty()
            || self
                .monthly
                .as_ref()
                .is_some_and(|monthly| !monthly.is_empty())
    }
}

/// A per-account sample cached before accounts became provider instances.
/// Only read, so startup can seed each migrated instance with its last quota.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LegacyAccountSnapshot {
    pub id: String,
    pub limits: RateLimits,
}

/// Pace tip on a usage progress bar (even-burn marker position).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaceTip {
    /// Marker position on the bar in the same units as the fill (used or remaining).
    pub percent: f64,
    /// Actual used percentage minus the expected even-burn percentage.
    pub delta_percent: f64,
}

/// Direction of usage relative to an even burn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaceTrend {
    OnPace,
    /// Used more than an even burn would have by now.
    Deficit,
    /// Used less than an even burn would have by now.
    Reserve,
}

impl PaceTip {
    pub fn trend(self) -> PaceTrend {
        const ON_PACE_TOLERANCE: f64 = 2.0;
        if self.delta_percent.abs() <= ON_PACE_TOLERANCE {
            PaceTrend::OnPace
        } else if self.delta_percent > 0.0 {
            PaceTrend::Deficit
        } else {
            PaceTrend::Reserve
        }
    }

    /// Rounded absolute deviation from an even burn, e.g. `"21%"`.
    pub fn delta_label(self) -> String {
        format!("{}%", self.delta_percent.abs().round() as u32)
    }

    /// Full CodexBar-style description, used for tooltips.
    pub fn summary(self) -> String {
        let delta = (self.delta_percent.abs().round() as u32).to_string();
        match self.trend() {
            PaceTrend::OnPace => crate::i18n::tr("on-pace").into(),
            PaceTrend::Deficit => crate::i18n::format("delta-in-deficit", &[("delta", delta)]),
            PaceTrend::Reserve => crate::i18n::format("delta-in-reserve", &[("delta", delta)]),
        }
    }
}

impl LimitWindow {
    pub(crate) fn blocks_session(&self, kind: ProviderKind) -> bool {
        // Antigravity can still report a fresh session near weekly exhaustion.
        let floor = if kind == ProviderKind::Antigravity {
            2
        } else {
            0
        };
        self.remaining_percent().is_some_and(|left| left <= floor)
    }

    pub fn remaining_percent(&self) -> Option<u8> {
        self.used_percent
            .map(|used| 100u8.saturating_sub(used.min(100)))
    }

    pub fn is_empty(&self) -> bool {
        self.used_percent.is_none() && self.resets_at.is_none()
    }

    /// True when this window is clearly longer than a 5-hour session.
    pub fn looks_like_weekly(&self, now: DateTime<Utc>) -> bool {
        if let Some(minutes) = self.duration_minutes {
            return minutes > SHORT_WINDOW_MAX_MINUTES;
        }
        self.resets_at
            .map(|reset| (reset - now).num_minutes() > i64::from(SHORT_WINDOW_MAX_MINUTES))
            .unwrap_or(false)
    }

    /// Codex reports a not-yet-started 5-hour quota as a nearly unused window
    /// whose reset is synthesized at roughly `sampled_at + 5h`. Claude does
    /// not need this heuristic because its unactivated session has no reset
    /// deadline.
    pub fn looks_like_unactivated_five_hour(&self, sampled_at: DateTime<Utc>) -> bool {
        if self.duration_minutes != Some(FIVE_HOUR_WINDOW_MINUTES)
            || !matches!(self.used_percent, Some(0..=1))
        {
            return false;
        }
        let Some(resets_at) = self.resets_at else {
            return false;
        };
        let expected_reset = sampled_at + Duration::minutes(i64::from(FIVE_HOUR_WINDOW_MINUTES));
        (resets_at - expected_reset).abs() <= UNACTIVATED_RESET_TOLERANCE
    }

    /// Expected used % for an even burn across the current window.
    ///
    /// With 1h left in a 5h window this is 80%; when the bar shows remaining,
    /// the tip is mirrored to 20%.
    pub fn expected_used_percent(&self, now: DateTime<Utc>) -> Option<f64> {
        let duration_minutes = self.duration_minutes.filter(|&minutes| minutes > 0)?;
        let resets_at = self.resets_at?;
        let duration_secs = f64::from(duration_minutes) * 60.0;
        let time_until_reset = (resets_at - now).num_milliseconds() as f64 / 1000.0;
        if time_until_reset <= 0.0 || time_until_reset > duration_secs {
            return None;
        }
        let elapsed = (duration_secs - time_until_reset).clamp(0.0, duration_secs);
        Some(((elapsed / duration_secs) * 100.0).clamp(0.0, 100.0))
    }

    /// Progress-bar pace tip for session and weekly bars.
    pub fn pace_tip(&self, show_used: bool, now: DateTime<Utc>) -> Option<PaceTip> {
        let expected_used = self.expected_used_percent(now)?;
        // Hide until ~3% of the window has elapsed (too noisy at the start).
        if expected_used < 3.0 {
            return None;
        }
        // Need a real usage sample; otherwise the bar itself is empty/unavailable.
        let actual_used = f64::from(self.used_percent?);
        let percent = if show_used {
            expected_used
        } else {
            100.0 - expected_used
        };
        Some(PaceTip {
            percent: percent.clamp(0.0, 100.0),
            delta_percent: actual_used - expected_used,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RateLimits {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quota_history: Vec<super::history::Series>,
    /// Stable Codex account, independent of the optional display name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quota_account: Option<String>,
    pub primary: LimitWindow,
    pub secondary: LimitWindow,
    /// Absolute amounts corresponding to the primary quota window, if known.
    #[serde(default)]
    pub primary_usage_amount: Option<UsageAmount>,
    /// Absolute amounts corresponding to the secondary quota window, if known.
    #[serde(default)]
    pub secondary_usage_amount: Option<UsageAmount>,
    pub sampled_at: DateTime<Utc>,
    /// Provider-derived marker for a possible synthetic 5h unactivated placeholder
    /// (such as Codex's or Antigravity's sliding `now + 5h` reset). The scheduler
    /// confirms it across neighboring reset timestamps; other providers leave
    /// this false.
    #[serde(default)]
    pub primary_window_is_unactivated: bool,
    /// Same sliding 5h placeholder marker for a secondary 5-hour pool
    /// (Antigravity's Claude + GPT `3p-5h` bucket in `secondary`).
    #[serde(default)]
    pub secondary_window_is_unactivated: bool,
    /// Human-readable account identity supplied by the provider, when available.
    pub account_name: Option<String>,
    /// When the login itself stops renewing and needs a new sign-in.
    #[serde(default)]
    pub login_expires_at: Option<DateTime<Utc>>,
    pub plan_type: Option<String>,
    pub limit_name: Option<String>,
    /// Provider-defined name for the secondary quota when it is not a
    /// conventional weekly window, such as Cursor's Auto allowance.
    #[serde(default)]
    pub secondary_limit_name: Option<String>,
    pub credits: Credits,
    pub reset_credits: Option<RateLimitResetCreditsSummary>,
    /// Provider-specific quota windows beyond primary and secondary.
    pub additional_limits: Vec<AdditionalLimit>,
    #[serde(default)]
    pub cloud_session_credits: Option<CloudSessionCredits>,
    /// Optional provider-reported spending summary, such as an OpenRouter key
    /// budget. Existing providers leave this unset.
    #[serde(default)]
    pub spending: Option<SpendingSummary>,
    /// OpenRouter account/key snapshots when more than one credential is
    /// configured. Other providers leave this empty.
    #[serde(default)]
    pub openrouter_accounts: Vec<OpenRouterAccountSnapshot>,
    /// OpenCode Go keys tracked for this instance, in settings order. Other
    /// providers leave this empty.
    #[serde(default)]
    pub opencode_go_keys: Vec<OpenCodeGoKeySnapshot>,
    /// Per-account samples written before provider instances existed.
    #[serde(
        default,
        rename = "claude_profiles",
        alias = "codex_profiles",
        skip_serializing
    )]
    pub legacy_accounts: Vec<LegacyAccountSnapshot>,
    /// Token statistics computed from local Codex session logs.
    pub usage: UsageStatistics,
}

/// Independent snapshots for every enabled provider. Provider data is never
/// merged: a Claude weekly limit must not overwrite Codex's five-hour window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProviderLimits {
    values: std::collections::HashMap<ProviderId, RateLimits>,
}

impl ProviderLimits {
    /// Apply availability only to display copies, never the stored usage history.
    pub(crate) fn for_display(mut self) -> Self {
        for (provider, limits) in &mut self.values {
            limits.apply_session_availability(provider.kind());
        }
        self
    }

    pub fn get(&self, provider: ProviderId) -> &RateLimits {
        static EMPTY: std::sync::OnceLock<RateLimits> = std::sync::OnceLock::new();
        self.values
            .get(&provider)
            .unwrap_or_else(|| EMPTY.get_or_init(RateLimits::default))
    }

    pub fn get_mut(&mut self, provider: ProviderId) -> &mut RateLimits {
        self.values.entry(provider).or_default()
    }

    pub fn remove(&mut self, provider: ProviderId) {
        self.values.remove(&provider);
    }

    pub fn retain(&mut self, mut keep: impl FnMut(ProviderId) -> bool) {
        self.values.retain(|provider, _| keep(*provider));
    }

    pub fn from_entries(entries: impl IntoIterator<Item = (ProviderId, RateLimits)>) -> Self {
        Self {
            values: entries.into_iter().collect(),
        }
    }

    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = (ProviderId, &mut RateLimits)> {
        self.values
            .iter_mut()
            .map(|(provider, limits)| (*provider, limits))
    }

    pub fn iter(&self) -> impl Iterator<Item = (ProviderId, &RateLimits)> {
        self.values
            .iter()
            .map(|(provider, limits)| (*provider, limits))
    }
}

impl RateLimits {
    /// A diagnostic snapshot with no successful OpenCode Go quota samples.
    /// Keep its key rows visible without treating it as a quota observation.
    pub fn all_opencode_go_keys_failed(&self) -> bool {
        !self.opencode_go_keys.is_empty()
            && self.opencode_go_keys.iter().all(|key| key.error.is_some())
    }

    /// OpenAI sometimes drops the 5h window and leaves weekly data in `primary`.
    /// Remap that so the UI/tray keep treating primary as the short session.
    pub fn normalized(mut self, now: DateTime<Utc>) -> Self {
        if self.secondary.is_empty()
            && !self.primary.is_empty()
            && self.primary.looks_like_weekly(now)
        {
            self.secondary = std::mem::take(&mut self.primary);
            self.secondary_usage_amount = self.primary_usage_amount.take();
            self.primary_window_is_unactivated = false;
            self.secondary_window_is_unactivated = false;
        }
        self
    }

    pub fn five_hour_disabled(&self) -> bool {
        self.primary.is_empty()
    }

    /// True when the weekly window reports no remaining usage.
    pub fn weekly_exhausted(&self) -> bool {
        self.secondary.remaining_percent() == Some(0)
    }

    pub fn additional_window(&self, id: &str) -> Option<&LimitWindow> {
        self.additional_limits
            .iter()
            .find(|limit| limit.id == id)
            .map(|limit| &limit.window)
    }

    pub fn activation_window(&self, pool: ActivationPool) -> &LimitWindow {
        match pool {
            ActivationPool::Primary => &self.primary,
            ActivationPool::Secondary => &self.secondary,
        }
    }

    pub fn activation_window_is_unactivated(&self, pool: ActivationPool) -> bool {
        match pool {
            ActivationPool::Primary => self.primary_window_is_unactivated,
            ActivationPool::Secondary => self.secondary_window_is_unactivated,
        }
    }

    pub(crate) fn antigravity_session_available(&self, pool: ActivationPool) -> bool {
        let session = self.activation_window(pool);
        session
            .resets_at
            .is_some_and(|reset| reset > self.sampled_at)
            && session.duration_minutes == Some(FIVE_HOUR_WINDOW_MINUTES)
            && session.remaining_percent() != Some(0)
            && !self.weekly_exhausted_for(ProviderKind::Antigravity, pool)
    }

    pub(crate) fn apply_session_availability(&mut self, kind: ProviderKind) {
        if kind != ProviderKind::Antigravity {
            return;
        }
        for pool in [ActivationPool::Primary, ActivationPool::Secondary] {
            let Some(weekly) = crate::providers::registry::limit_group_for_pool(kind, pool)
                .and_then(|group| group.weekly)
                .and_then(|source| source.window(self))
                .filter(|window| window.blocks_session(kind))
            else {
                continue;
            };
            let reset = crate::quota::groups::exhausted_session_reset(
                Some(self.activation_window(pool)),
                weekly,
            );
            let session = match pool {
                ActivationPool::Primary => &mut self.primary,
                ActivationPool::Secondary => &mut self.secondary,
            };
            session.used_percent = Some(100);
            session.resets_at = reset;
            session.duration_minutes = Some(300);
        }
    }

    /// True when the weekly quota blocks the session for this pool.
    pub fn weekly_exhausted_for(&self, kind: ProviderKind, pool: ActivationPool) -> bool {
        if let Some(group) = crate::providers::registry::limit_group_for_pool(kind, pool) {
            return group
                .weekly
                .and_then(|source| source.window(self))
                .is_some_and(|window| window.blocks_session(kind));
        }
        pool == ActivationPool::Primary && self.weekly_exhausted()
    }

    /// Codex Plus Luna Reserve window, when the provider reported one.
    pub fn luna_reserve(&self) -> Option<&AdditionalLimit> {
        self.additional_limits
            .iter()
            .find(|limit| limit.id.eq_ignore_ascii_case(GPT_RESERVE_LIMIT_ID))
            .filter(|limit| !limit.window.is_empty())
    }

    /// When Codex weekly is exhausted, session/weekly widgets fall onto Luna
    /// Reserve so the tray and popup still show a usable remaining quota.
    pub fn codex_luna_reserve_override(&self) -> Option<&AdditionalLimit> {
        self.weekly_exhausted()
            .then(|| self.luna_reserve())
            .flatten()
    }

    /// Free plans expose a single monthly window instead of a 5-hour session
    /// plus a weekly window.
    pub fn is_free_plan(&self) -> bool {
        self.plan_type
            .as_deref()
            .is_some_and(|plan| plan.trim().eq_ignore_ascii_case("free"))
    }

    pub fn available_reset_count(&self) -> u32 {
        self.reset_credits
            .as_ref()
            .map(|summary| summary.available_count)
            .unwrap_or(0)
    }

    /// The provider grant id of the available credit that expires first.
    /// Credits without an expiry sort last.
    pub fn next_expiring_credit_id(&self) -> Option<&str> {
        self.reset_credits
            .as_ref()?
            .credits
            .iter()
            .filter(|credit| credit.status.eq_ignore_ascii_case("available"))
            .filter_map(|credit| Some((credit.expires_at, credit.description.as_deref()?)))
            .min_by_key(|(expires_at, _)| (expires_at.is_none(), *expires_at))
            .map(|(_, id)| id)
    }

    pub fn next_reset_credit_expiration(&self) -> Option<DateTime<Utc>> {
        self.reset_credits
            .as_ref()?
            .credits
            .iter()
            .filter(|credit| credit.status.eq_ignore_ascii_case("available"))
            .filter_map(|credit| credit.expires_at)
            .min()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Credits {
    pub has_credits: bool,
    pub unlimited: bool,
    pub balance: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RateLimitResetCreditsSummary {
    /// Claude chooses the claimable grant; never guess from inventory order.
    #[serde(default)]
    pub next_credit_id: Option<String>,
    pub available_count: u32,
    pub credits: Vec<RateLimitResetCredit>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RateLimitResetCredit {
    pub reset_type: Option<String>,
    pub status: String,
    pub granted_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
    pub title: Option<String>,
    pub description: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn window_with_hour_left(used: u8) -> (LimitWindow, DateTime<Utc>) {
        let now = Utc.with_ymd_and_hms(2026, 7, 12, 15, 0, 0).unwrap();
        let window = LimitWindow {
            used_percent: Some(used),
            resets_at: Some(now + chrono::Duration::hours(1)),
            duration_minutes: Some(300),
        };
        (window, now)
    }

    #[test]
    fn pace_tip_compares_usage_with_elapsed_time() {
        // One hour of five is left: 80% of the window is expected to be used.
        let cases = [
            (40, false, 20.0, "40% in reserve"),
            (40, true, 80.0, "40% in reserve"),
            (70, false, 20.0, "10% in reserve"),
            (80, false, 20.0, "On pace"),
            (92, false, 20.0, "12% in deficit"),
        ];
        for (used, show_used, percent, summary) in cases {
            let (window, now) = window_with_hour_left(used);
            let tip = window.pace_tip(show_used, now).unwrap();
            assert!((tip.percent - percent).abs() < 0.01, "{used}% used");
            assert_eq!(tip.summary(), summary, "{used}% used");
        }
    }

    #[test]
    fn weekly_bar_also_gets_pace_tip() {
        let now = Utc.with_ymd_and_hms(2026, 7, 12, 15, 0, 0).unwrap();
        let weekly = LimitWindow {
            used_percent: Some(30),
            resets_at: Some(now + chrono::Duration::days(3)),
            duration_minutes: Some(10_080),
        };
        // Three of seven days are left.
        let tip = weekly.pace_tip(false, now).unwrap();
        assert!((tip.percent - 300.0 / 7.0).abs() < 0.01);
    }

    #[test]
    fn only_an_unused_fresh_five_hour_window_looks_unactivated() {
        let sampled_at = Utc.with_ymd_and_hms(2026, 7, 12, 15, 0, 0).unwrap();
        let cases = [
            ("unused 5h", 0, Duration::hours(5), 300, true),
            ("weekly placeholder", 0, Duration::days(7), 10_080, false),
            ("used 5h", 2, Duration::hours(5), 300, false),
        ];
        for (name, used, resets_in, duration, expected) in cases {
            let window = LimitWindow {
                used_percent: Some(used),
                resets_at: Some(sampled_at + resets_in),
                duration_minutes: Some(duration),
            };
            assert_eq!(
                window.looks_like_unactivated_five_hour(sampled_at),
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn identifies_free_plan_case_insensitively() {
        let limits = RateLimits {
            plan_type: Some(" FREE ".into()),
            ..Default::default()
        };

        assert!(limits.is_free_plan());
        assert!(!RateLimits::default().is_free_plan());
    }

    #[test]
    fn luna_reserve_overrides_when_weekly_is_exhausted() {
        let limits = RateLimits {
            primary: LimitWindow {
                used_percent: Some(7),
                duration_minutes: Some(300),
                ..Default::default()
            },
            secondary: LimitWindow {
                used_percent: Some(100),
                duration_minutes: Some(10_080),
                ..Default::default()
            },
            additional_limits: vec![AdditionalLimit {
                id: GPT_RESERVE_LIMIT_ID.into(),
                title: LUNA_RESERVE_TITLE.into(),
                window: LimitWindow {
                    used_percent: Some(12),
                    duration_minutes: Some(10_080),
                    ..Default::default()
                },
            }],
            ..Default::default()
        };

        assert!(limits.weekly_exhausted());
        assert_eq!(
            limits
                .codex_luna_reserve_override()
                .map(|limit| limit.window.used_percent),
            Some(Some(12))
        );
    }

    #[test]
    fn luna_reserve_stays_hidden_without_window_data() {
        let limits = RateLimits {
            secondary: LimitWindow {
                used_percent: Some(100),
                ..Default::default()
            },
            additional_limits: vec![AdditionalLimit {
                id: GPT_RESERVE_LIMIT_ID.into(),
                title: LUNA_RESERVE_TITLE.into(),
                window: LimitWindow::default(),
            }],
            ..Default::default()
        };

        assert!(limits.weekly_exhausted());
        assert!(limits.luna_reserve().is_none());
        assert!(limits.codex_luna_reserve_override().is_none());
    }
}
