//! In-app notifications for activations, rate-limit events and updates.
//!
//! Any thread can post a [`Notification`]. It travels to the [`Host`] the
//! app installs at startup, which shows it as an animated card and plays the
//! sound of its kind; the host also performs the cards' buttons.

use std::{
    collections::HashMap,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

use chrono::{DateTime, Duration, Timelike, Utc};

use crate::providers::registry::{self, LimitGroupDescriptor, MetricDescriptor, MetricSource};
use crate::quota::limits::{LimitWindow, RateLimits};
use crate::{
    providers::instances::ProviderId,
    settings::{ActivationPool, NotificationSettings},
};

/// App User Model ID of the process (taskbar identity of its windows).
pub const AUMID: &str = "dev.CodexMinibar";

const NEW_WINDOW_MINIMUM_ADVANCE: Duration = Duration::minutes(5);

static SOUND_ENABLED: AtomicBool = AtomicBool::new(true);
static FOLLOW_DO_NOT_DISTURB: AtomicBool = AtomicBool::new(true);

/// What a notification is about; picks its icon, color, sound and lifetime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NotificationKind {
    Info,
    Success,
    /// A rate-limit window came back.
    Reset,
    Warning,
    Error,
    Update,
}

impl NotificationKind {
    /// How long the card stays before it leaves on its own. Hovering pauses it.
    pub fn lifetime(self) -> std::time::Duration {
        std::time::Duration::from_secs(match self {
            Self::Info | Self::Success | Self::Reset => 6,
            Self::Warning => 8,
            Self::Error => 10,
            Self::Update => 14,
        })
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    fn sound(self) -> &'static [u8] {
        // Synthesized by tools/notification_sounds.py.
        match self {
            Self::Info => include_bytes!("../../assets/sounds/info.wav"),
            Self::Success => include_bytes!("../../assets/sounds/success.wav"),
            Self::Reset => include_bytes!("../../assets/sounds/reset.wav"),
            Self::Warning => include_bytes!("../../assets/sounds/warning.wav"),
            Self::Error => include_bytes!("../../assets/sounds/error.wav"),
            Self::Update => include_bytes!("../../assets/sounds/update.wav"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotificationAction {
    InstallUpdate,
    OpenUrl(String),
    /// Never treat this executable as a game again.
    IgnoreGame(String),
    /// Apply or skip an announced automatic reset.
    AutoReset(crate::quota::banked_reset::AutoResetChoice),
}

impl NotificationAction {
    /// Whether the card should stay after this button: release notes are
    /// read beside it, so it waits to be closed by hand.
    pub fn pins_card(&self) -> bool {
        matches!(self, Self::OpenUrl(_))
    }

    /// Runs the action off the GPUI thread: installing exits the process.
    pub fn run(&self) {
        let Some(host) = HOST.get() else {
            return;
        };
        let action = self.clone();
        std::thread::spawn(move || (host.run_action)(action));
    }
}

/// What the app provides to notifications.
pub struct Host {
    /// Shows a card.
    pub deliver: fn(Notification),
    /// Whether the user is looking at the app right now.
    pub user_engaged: fn() -> bool,
    pub game_mode_active: fn() -> bool,
    /// Performs a card's button.
    pub run_action: fn(NotificationAction),
}

static HOST: OnceLock<Host> = OnceLock::new();

/// Installs the app's [`Host`]; notifications posted before go nowhere.
pub fn install_host(host: Host) {
    let _ = HOST.set(host);
}

/// The quota window a limit notification is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LimitFocus {
    /// The 5-hour session (or primary metric).
    Primary,
    /// The weekly (or monthly, on free plans) window, or secondary session pool.
    Secondary,
    /// An additional named quota window such as a family-specific weekly allowance.
    Additional(&'static str),
}

impl LimitFocus {
    pub const fn from_source(source: MetricSource) -> Self {
        match source {
            MetricSource::Primary => Self::Primary,
            MetricSource::Secondary => Self::Secondary,
            MetricSource::Additional(id) => Self::Additional(id),
        }
    }

    pub const fn source(self) -> MetricSource {
        match self {
            Self::Primary => MetricSource::Primary,
            Self::Secondary => MetricSource::Secondary,
            Self::Additional(id) => MetricSource::Additional(id),
        }
    }
}

/// One quota lane rendered inside a limit notification card.
#[derive(Clone, Debug)]
pub struct AlertQuotaRow<'a> {
    pub title: String,
    pub full_label: String,
    pub window: &'a LimitWindow,
    pub focused: bool,
}

/// The quota group (session + weekly pair) attached to a [`LimitAlert`].
#[derive(Clone, Debug)]
pub struct AlertQuotaGroup<'a> {
    pub header: Option<(registry::LimitGroupKind, String)>,
    pub rows: Vec<AlertQuotaRow<'a>>,
}

/// Provider quotas drawn under a limit notification, so the card answers
/// "how much do I have now" without opening the popup.
#[derive(Clone, Debug)]
pub struct LimitAlert {
    pub provider: ProviderId,
    pub limits: RateLimits,
    pub focus: LimitFocus,
}

impl LimitAlert {
    /// Resolves the quota group that contains `self.focus`, pairing each
    /// session window with its own weekly allowance.
    pub fn quota_group(&self) -> AlertQuotaGroup<'_> {
        let kind = self.provider.kind();
        let limits = &self.limits;
        let focus_source = self.focus.source();
        let Some(group) = registry::limit_group_for_source(kind, focus_source)
            .or_else(|| registry::limit_groups(kind).first())
        else {
            return AlertQuotaGroup {
                header: None,
                rows: Vec::new(),
            };
        };

        let mut rows = Vec::new();
        let mut push_row = |source: MetricSource, title: String, full_label: String| {
            let Some(window) = source.window(limits).filter(|window| !window.is_empty()) else {
                return;
            };
            rows.push(AlertQuotaRow {
                title,
                full_label,
                window,
                focused: source == focus_source,
            });
        };

        if let Some(family) = group.family {
            if let Some(source) = group.session {
                let title = crate::i18n::tr("msg-5h-session").to_owned();
                let full_label = registry::metric_for_source(kind, source)
                    .map(|metric| metric.localized_label().to_owned())
                    .unwrap_or_else(|| title.clone());
                push_row(source, title, full_label);
            }
            if let Some(source) = group.weekly {
                let title = crate::i18n::tr("weekly").to_owned();
                let full_label = registry::metric_for_source(kind, source)
                    .map(|metric| metric.localized_label().to_owned())
                    .unwrap_or_else(|| title.clone());
                push_row(source, title, full_label);
            }
            let header = (!rows.is_empty())
                .then(|| (family, group.title(limits).unwrap_or_default().to_owned()));
            return AlertQuotaGroup { header, rows };
        }

        let descriptor = registry::descriptor(kind);
        let titles = descriptor.limit_titles;
        if descriptor.monthly_only || limits.is_free_plan() {
            if let Some(source) = group.weekly {
                let title = crate::i18n::tr(titles.monthly).to_owned();
                push_row(source, title.clone(), title);
            }
        } else {
            if let Some(source) = group.session {
                let title = crate::i18n::tr(titles.five_hour).to_owned();
                push_row(source, title.clone(), title);
            }
            if let Some(source) = group.weekly {
                let secondary_default = crate::i18n::tr(titles.secondary);
                let title = limits
                    .secondary_limit_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .unwrap_or(secondary_default)
                    .to_owned();
                push_row(source, title.clone(), title);
            }
        }

        AlertQuotaGroup { header: None, rows }
    }
}

/// A progress bar under the text of a long-running operation's card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Progress {
    /// Share done, `0.0..=1.0`.
    Fraction(f32),
    /// The total is unknown; the bar sweeps.
    Indeterminate,
}

/// Key of the card that follows an update from download to restart.
pub const UPDATE_PROGRESS_KEY: &str = "update-progress";

/// Key of the card announcing a finished update; the release summary,
/// once fetched, fills it in place.
pub const UPDATE_COMPLETE_KEY: &str = "update-complete";

/// Key of the card announcing game mode; turning it off replaces the "on"
/// card in place.
pub const GAME_MODE_KEY: &str = "game-mode";

#[derive(Clone, Debug)]
pub struct Notification {
    pub kind: NotificationKind,
    pub title: String,
    pub body: String,
    /// `(label, action)`; the first one is the primary button.
    pub actions: Vec<(String, NotificationAction)>,
    pub limits: Option<Box<LimitAlert>>,
    /// A visible card with the same key is updated in place instead of a new
    /// card entering, so one operation reads as one card.
    pub key: Option<&'static str>,
    /// While a card with this key is visible, this notification adds its
    /// summary and buttons to that card instead of entering as its own.
    pub fills: Option<&'static str>,
    /// Cards with progress stay until a notification without progress
    /// replaces them (or they are closed by hand).
    pub progress: Option<Progress>,
    /// A release summary drawn under the text. Cards with one stay until
    /// they are closed by hand.
    pub summary: Option<std::sync::Arc<crate::update::release_summary::Content>>,
}

impl Notification {
    pub fn new(kind: NotificationKind, title: &str, body: &str) -> Self {
        Self {
            kind,
            title: title.to_owned(),
            body: body.to_owned(),
            actions: Vec::new(),
            limits: None,
            key: None,
            fills: None,
            progress: None,
            summary: None,
        }
    }

    pub fn keyed(mut self, key: &'static str) -> Self {
        self.key = Some(key);
        self
    }

    pub fn filling(mut self, key: &'static str) -> Self {
        self.fills = Some(key);
        self
    }

    pub fn with_progress(mut self, progress: Progress) -> Self {
        self.progress = Some(progress);
        self
    }

    pub fn with_summary(mut self, summary: crate::update::release_summary::Content) -> Self {
        self.summary = Some(std::sync::Arc::new(summary));
        self
    }

    pub fn with_action(mut self, label: &str, action: NotificationAction) -> Self {
        self.actions.push((label.to_owned(), action));
        self
    }

    /// A notification about one quota window of `provider`. The body names
    /// the account; the card draws the quotas themselves.
    pub fn limit(
        kind: NotificationKind,
        title: &str,
        name: &str,
        provider: ProviderId,
        limits: &RateLimits,
        focus: LimitFocus,
    ) -> Self {
        let mut notification = Self::new(kind, title, &limit_identity(name, limits));
        let mut limits = limits.clone();
        limits.apply_session_availability(provider.kind());
        notification.limits = Some(Box::new(LimitAlert {
            provider,
            limits,
            focus,
        }));
        notification
    }

    /// Cards that wait for a decision or a read stay until closed by hand.
    pub fn stays_until_closed(&self) -> bool {
        self.summary.is_some()
            || self
                .actions
                .iter()
                .any(|(_, action)| matches!(action, NotificationAction::AutoReset(_)))
    }

    /// How long the card stays before it leaves on its own. Cards with
    /// quotas get a little longer to be read.
    pub fn lifetime(&self) -> std::time::Duration {
        let extra = if self.limits.is_some() { 3 } else { 0 };
        self.kind.lifetime() + std::time::Duration::from_secs(extra)
    }
}

/// `Codex · Pro · work@example.com`: instance, plan and account.
fn limit_identity(name: &str, limits: &RateLimits) -> String {
    let mut parts = vec![name.to_owned()];
    if let Some(plan) = limits
        .plan_type
        .as_deref()
        .filter(|plan| !plan.trim().is_empty())
    {
        parts.push(crate::format::capitalize_plan_name(plan));
    }
    if let Some(account) = limits
        .account_name
        .as_deref()
        .map(str::trim)
        .filter(|account| !account.is_empty() && *account != name)
    {
        parts.push(account.to_owned());
    }
    parts.join(" \u{00b7} ")
}

/// Mirrors `notifications.sound` so the toast host never needs settings.
pub fn set_sound_enabled(enabled: bool) {
    SOUND_ENABLED.store(enabled, Ordering::Relaxed);
}

/// Mirrors `notifications.follow_do_not_disturb`.
pub fn set_follow_do_not_disturb(enabled: bool) {
    FOLLOW_DO_NOT_DISTURB.store(enabled, Ordering::Relaxed);
}

/// Why an unsolicited notification is held back right now, if it is. The
/// card announcing game mode itself is exempt from the game-mode rule.
/// Whether cards should arrive silently right now: sounds are off or quiet
/// hours are on. Desktop notification servers play their own sound.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn sounds_muted() -> bool {
    !SOUND_ENABLED.load(Ordering::Relaxed) || quiet_reason(false).is_some()
}

fn quiet_reason(game_mode_card: bool) -> Option<&'static str> {
    if HOST.get().is_some_and(|host| (host.game_mode_active)()) && !game_mode_card {
        return Some("game mode");
    }
    #[cfg(windows)]
    if FOLLOW_DO_NOT_DISTURB.load(Ordering::Relaxed) && windows_impl::do_not_disturb_active() {
        return Some("Windows Do Not Disturb");
    }
    None
}

/// Whether the card answers something the user is doing right now: an
/// update they started, or anything while the popup or Settings is open.
/// Those always show; quiet hours only hold back what arrives unasked.
fn requested_by_user(notification: &Notification) -> bool {
    notification.progress.is_some()
        || matches!(
            notification.key,
            Some(UPDATE_PROGRESS_KEY | UPDATE_COMPLETE_KEY)
        )
        || HOST.get().is_some_and(|host| (host.user_engaged)())
}

/// Whether quiet hours hold back `notification` as its own card right now;
/// logs it when they do.
pub(crate) fn held_back(notification: &Notification) -> bool {
    if requested_by_user(notification) {
        return false;
    }
    let Some(reason) = quiet_reason(notification.key == Some(GAME_MODE_KEY)) else {
        return false;
    };
    crate::platform::logger::info(format!(
        "Notification held back ({reason}): {} — {}",
        notification.title, notification.body
    ));
    true
}

/// Registers the process AUMID so the taskbar and shell say "Codex Minibar".
pub fn initialize() {
    #[cfg(windows)]
    if let Err(error) = windows_impl::initialize() {
        eprintln!("failed to register the app identity: {error:#}");
    }
}

/// Posts a notification to the toast host. Safe from any thread.
pub fn notify(notification: Notification) {
    // Whether a filling card is held back depends on the card it would fill;
    // the host decides that with [`held_back`].
    if notification.fills.is_none() && held_back(&notification) {
        return;
    }
    // Progress ticks arrive many times a second; only results are logged.
    if notification.progress.is_none() {
        // A filling card may still be held back by the host.
        let outcome = if notification.fills.is_some() {
            "queued"
        } else {
            "shown"
        };
        crate::platform::logger::info(format!(
            "Notification {outcome}: {} — {}",
            notification.title, notification.body
        ));
    }
    if let Some(host) = HOST.get() {
        (host.deliver)(notification);
    }
}

/// An informational notification.
pub fn show(title: &str, body: &str) {
    show_kind(NotificationKind::Info, title, body);
}

pub fn show_kind(kind: NotificationKind, title: &str, body: &str) {
    notify(Notification::new(kind, title, body));
}

/// A failed operation the user should know about.
pub fn show_error(title: &str, body: &str) {
    show_kind(NotificationKind::Error, title, body);
}

/// A discovered app update with install and release-notes buttons.
pub fn show_update_available(version: &str, release_url: &str, installable: bool) {
    notify(update_available(version, release_url, installable));
}

/// Moves the update card to the next step, creating it on the first one.
pub fn show_update_progress(title: &str, body: &str, progress: Progress) {
    notify(
        Notification::new(NotificationKind::Update, title, body)
            .keyed(UPDATE_PROGRESS_KEY)
            .with_progress(progress),
    );
}

/// Turns the update card into the final error.
pub fn show_update_failed(error: &anyhow::Error) {
    notify(
        Notification::new(
            NotificationKind::Error,
            crate::i18n::tr("update-failed"),
            &format!("{error:#}"),
        )
        .keyed(UPDATE_PROGRESS_KEY),
    );
}

/// Game mode turned on or off; `game` is the `(name, executable)` that
/// turned it on, which the card offers to never treat as a game again.
pub fn show_game_mode_changed(active: bool, game: Option<(String, String)>) {
    let (title, body) = match (&game, active) {
        (Some((name, _)), true) => (
            crate::i18n::tr("game-mode-on-title"),
            crate::i18n::format("game-mode-on-game-body", &[("game", name.clone())]),
        ),
        (None, true) => (
            crate::i18n::tr("game-mode-on-title"),
            crate::i18n::tr("game-mode-on-body").to_owned(),
        ),
        (_, false) => (
            crate::i18n::tr("game-mode-off-title"),
            crate::i18n::tr("game-mode-off-body").to_owned(),
        ),
    };
    let mut notification =
        Notification::new(NotificationKind::Info, title, &body).keyed(GAME_MODE_KEY);
    if let Some((_, path)) = game.filter(|_| active) {
        notification = notification.with_action(
            crate::i18n::tr("not-a-game"),
            NotificationAction::IgnoreGame(path),
        );
    }
    notify(notification);
}

/// A new incident on a provider's public status page.
pub fn show_provider_incident(
    kind: crate::providers::registry::ProviderKind,
    incident: &crate::providers::status::StatusIncident,
) {
    let severity = if incident.impact == crate::providers::status::IncidentImpact::MajorOutage {
        NotificationKind::Error
    } else {
        NotificationKind::Warning
    };
    let mut notification = Notification::new(
        severity,
        &crate::i18n::format(
            "provider-incident-title",
            &[
                ("provider", kind.display_name().to_string()),
                ("impact", incident.impact.label().to_string()),
            ],
        ),
        &incident.title,
    );
    notification.actions = vec![(
        crate::i18n::tr("open-status-page").to_owned(),
        NotificationAction::OpenUrl(incident.url.clone()),
    )];
    notify(notification);
}

fn update_available(version: &str, release_url: &str, installable: bool) -> Notification {
    let mut notification = Notification::new(
        NotificationKind::Update,
        crate::i18n::tr("update-available-67fd3a"),
        &format!(
            "Codex Minibar {version}. {}",
            crate::i18n::tr("a-new-release-is-ready-to-install")
        ),
    );
    // Otherwise the update comes from the release page linked below.
    if installable {
        notification.actions.push((
            crate::i18n::tr("update-now").to_owned(),
            NotificationAction::InstallUpdate,
        ));
    }
    notification.actions.push((
        crate::i18n::tr("what-s-new").to_owned(),
        NotificationAction::OpenUrl(release_url.to_owned()),
    ));
    notification
}

fn activation_title(
    provider: ProviderId,
    pool: ActivationPool,
    limits: Option<&RateLimits>,
    base: &str,
) -> String {
    if let Some(group) = registry::limit_group_for_pool(provider.kind(), pool)
        && group.family.is_some()
        && let Some(group_title) = limits
            .and_then(|limits| group.title(limits))
            .or_else(|| group.default_title())
    {
        format!("{group_title} \u{00b7} {base}")
    } else {
        base.to_owned()
    }
}

/// Notification after a provider successfully starts a 5-hour limit, with
/// its quotas when they are known.
pub fn show_activation_succeeded(
    provider: ProviderId,
    pool: ActivationPool,
    limits: Option<&RateLimits>,
) {
    show_activation(
        NotificationKind::Success,
        &activation_title(
            provider,
            pool,
            limits,
            crate::i18n::tr("msg-5-hour-limit-started"),
        ),
        provider,
        pool,
        limits,
    );
}

/// Notification after automatic activation follows a newly reset 5-hour window.
pub fn show_activation_succeeded_after_reset(
    provider: ProviderId,
    pool: ActivationPool,
    limits: &RateLimits,
) {
    show_activation(
        NotificationKind::Reset,
        &activation_title(
            provider,
            pool,
            Some(limits),
            crate::i18n::tr("msg-5-hour-limit-reset-and-activated"),
        ),
        provider,
        pool,
        Some(limits),
    );
}

fn show_activation(
    kind: NotificationKind,
    title: &str,
    provider: ProviderId,
    pool: ActivationPool,
    limits: Option<&RateLimits>,
) {
    let name = provider.qualified_name();
    let focus = registry::limit_group_for_pool(provider.kind(), pool)
        .and_then(|group| group.session)
        .map(LimitFocus::from_source)
        .unwrap_or(match pool {
            ActivationPool::Primary => LimitFocus::Primary,
            ActivationPool::Secondary => LimitFocus::Secondary,
        });
    notify(match limits {
        Some(limits) => Notification::limit(kind, title, &name, provider, limits, focus),
        None => Notification::new(kind, title, &name),
    });
}

/// Plays the sound of `notification` unless sounds are off, quiet hours are
/// on, or Windows says the user is presenting, gaming full screen or
/// otherwise busy.
#[cfg(windows)]
pub(crate) fn play_sound(notification: &Notification) {
    // Cards that still show during quiet hours do so silently.
    if !SOUND_ENABLED.load(Ordering::Relaxed) || quiet_reason(false).is_some() {
        return;
    }
    #[cfg(windows)]
    {
        if !windows_impl::accepts_notifications() {
            return;
        }
        windows_impl::play(notification.kind.sound());
    }
    #[cfg(not(windows))]
    let _ = notification;
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct LimitNotificationResult {
    pub primary_reset: bool,
    pub secondary_reset: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct WindowTrackState {
    resets_at: Option<DateTime<Utc>>,
    /// Whether the initial snapshot was already inside the low-usage zone.
    /// This remains useful when the provider supplies `resets_at` later.
    startup_low_usage: Option<bool>,
    /// `resets_at` of the window we already notified for low usage.
    low_usage_notified: Option<DateTime<Utc>>,
}

/// Tracks the previous limit snapshot so reset and low-usage notifications
/// fire once per window. Public reset-feed announcements use a separate info-only path.
#[derive(Debug, Default)]
pub struct LimitNotificationTracker {
    primed: bool,
    windows: HashMap<MetricSource, WindowTrackState>,
    /// Shown in toasts instead of the provider name, to tell apart several
    /// accounts of one provider.
    name: Option<String>,
}

impl LimitNotificationTracker {
    pub fn named(&mut self, name: String) -> &mut Self {
        self.name = Some(name);
        self
    }

    #[cfg(test)]
    fn resets_at(&self, source: MetricSource) -> Option<DateTime<Utc>> {
        self.windows.get(&source).and_then(|state| state.resets_at)
    }

    pub fn observe(
        &mut self,
        limits: &RateLimits,
        settings: &NotificationSettings,
        provider: ProviderId,
    ) -> LimitNotificationResult {
        self.observe_at(limits, settings, provider, Utc::now(), false, false)
    }

    pub fn observe_with_primary_reset_deferred(
        &mut self,
        limits: &RateLimits,
        settings: &NotificationSettings,
        provider: ProviderId,
    ) -> LimitNotificationResult {
        self.observe_at(limits, settings, provider, Utc::now(), true, false)
    }

    pub fn observe_with_deferred_resets(
        &mut self,
        limits: &RateLimits,
        settings: &NotificationSettings,
        provider: ProviderId,
        defer_primary_reset: bool,
        defer_secondary_reset: bool,
    ) -> LimitNotificationResult {
        self.observe_at(
            limits,
            settings,
            provider,
            Utc::now(),
            defer_primary_reset,
            defer_secondary_reset,
        )
    }

    fn observe_at(
        &mut self,
        limits: &RateLimits,
        settings: &NotificationSettings,
        provider: ProviderId,
        now: DateTime<Utc>,
        defer_primary_reset: bool,
        defer_secondary_reset: bool,
    ) -> LimitNotificationResult {
        // An incomplete key set can select a healthier sibling's aggregate
        // without a real reset or recovery. Keep the last complete history so
        // a failed key returning cannot repeat its low-usage warning.
        if limits
            .opencode_go_keys
            .iter()
            .any(|key| key.error.is_some())
        {
            return LimitNotificationResult::default();
        }
        let kind = provider.kind();
        let groups = registry::limit_groups(kind);
        if !self.primed {
            self.windows.clear();
            for group in groups {
                for (source, threshold) in [
                    (group.session, settings.low_usage_threshold_percent),
                    (group.weekly, settings.weekly_low_usage_threshold_percent),
                ] {
                    let Some(source) = source else {
                        continue;
                    };
                    let window = source.window(limits);
                    self.windows.insert(
                        source,
                        WindowTrackState {
                            resets_at: window.and_then(|window| window.resets_at),
                            startup_low_usage: low_usage_state(
                                window.and_then(LimitWindow::remaining_percent),
                                threshold,
                            ),
                            low_usage_notified: None,
                        },
                    );
                }
            }
            self.primed = true;
            return LimitNotificationResult::default();
        }

        let name = self
            .name
            .clone()
            .unwrap_or_else(|| provider.qualified_name());
        let mut result = LimitNotificationResult::default();
        let empty = LimitWindow::default();
        let allow_weekly = can_notify_weekly(limits);

        for group in groups {
            // Exhausted weekly already blocks auto-activation. A 5h reset toast is
            // equally useless until that weekly quota comes back.
            let group_weekly_exhausted = group
                .weekly
                .and_then(|source| source.window(limits))
                .is_some_and(|window| window.blocks_session(kind));

            if let Some(source) = group.session {
                let window = source.window(limits).unwrap_or(&empty);
                let state = self.windows.entry(source).or_default();
                let did_reset = reset_has_occurred(state.resets_at, window.resets_at, now);
                let can_notify = !group_weekly_exhausted;
                let deferred = match group.activation_pool {
                    Some(ActivationPool::Primary) => defer_primary_reset,
                    Some(ActivationPool::Secondary) => defer_secondary_reset,
                    None => match source {
                        MetricSource::Primary => defer_primary_reset,
                        MetricSource::Secondary => defer_secondary_reset,
                        MetricSource::Additional(_) => false,
                    },
                };
                if did_reset {
                    state.startup_low_usage = None;
                }
                if did_reset && can_notify {
                    match source {
                        MetricSource::Primary => result.primary_reset = true,
                        MetricSource::Secondary => result.secondary_reset = true,
                        MetricSource::Additional(_) => {}
                    }
                    if let Some(metric) = registry::metric_for_source(kind, source)
                        && settings.limits_changed
                        && !deferred
                    {
                        notify(Notification::limit(
                            NotificationKind::Reset,
                            &reset_title(group, metric, limits, false),
                            &name,
                            provider,
                            limits,
                            LimitFocus::from_source(source),
                        ));
                    }
                }
                if let Some(metric) = registry::metric_for_source(kind, source)
                    && settings.low_usage_enabled
                {
                    let threshold = settings.low_usage_threshold_percent;
                    maybe_notify_low_usage(
                        &low_usage_label(group, metric, limits, &name, false),
                        (&name, provider, limits, LimitFocus::from_source(source)),
                        window.remaining_percent(),
                        window.resets_at,
                        threshold,
                        &mut state.low_usage_notified,
                        suppress_startup_low_usage(
                            state.startup_low_usage,
                            window.remaining_percent(),
                            threshold,
                        ),
                        now,
                    );
                }
                state.resets_at = window.resets_at;
            }

            // Free plans have no weekly limit. Their single monthly quota may shift
            // while the Codex API refreshes, which must not create a reset toast.
            if let Some(source) = group.weekly {
                let window = source.window(limits).unwrap_or(&empty);
                let state = self.windows.entry(source).or_default();
                let did_reset = reset_has_occurred(state.resets_at, window.resets_at, now);
                let deferred = matches!(source, MetricSource::Secondary) && defer_secondary_reset;
                if did_reset && allow_weekly {
                    state.startup_low_usage = None;
                    match source {
                        MetricSource::Primary => result.primary_reset = true,
                        MetricSource::Secondary => result.secondary_reset = true,
                        MetricSource::Additional(_) => {}
                    }
                    if let Some(metric) = registry::metric_for_source(kind, source)
                        && settings.limits_changed
                        && !deferred
                    {
                        notify(Notification::limit(
                            NotificationKind::Reset,
                            &reset_title(group, metric, limits, true),
                            &name,
                            provider,
                            limits,
                            LimitFocus::from_source(source),
                        ));
                    }
                }
                if let Some(metric) = registry::metric_for_source(kind, source)
                    && settings.weekly_low_usage_enabled
                    && allow_weekly
                {
                    let threshold = settings.weekly_low_usage_threshold_percent;
                    maybe_notify_low_usage(
                        &low_usage_label(group, metric, limits, &name, true),
                        (&name, provider, limits, LimitFocus::from_source(source)),
                        window.remaining_percent(),
                        window.resets_at,
                        threshold,
                        &mut state.low_usage_notified,
                        suppress_startup_low_usage(
                            state.startup_low_usage,
                            window.remaining_percent(),
                            threshold,
                        ),
                        now,
                    );
                }
                state.resets_at = window.resets_at;
            }
        }

        result
    }
}

fn low_usage_state(remaining: Option<u8>, threshold: u8) -> Option<bool> {
    remaining.map(|remaining| remaining <= threshold)
}

fn suppress_startup_low_usage(
    startup_low_usage: Option<bool>,
    remaining: Option<u8>,
    threshold: u8,
) -> bool {
    startup_low_usage == Some(true) && low_usage_state(remaining, threshold) == Some(true)
}

/// A reset toast is valid only after the previously advertised deadline has
/// elapsed, the replacement deadline is still ahead of us, and the provider
/// moves it forward by at least five minutes. `None -> Some` is just delayed
/// metadata becoming available, sub-minute corrections are not resets, and
/// replacing one stale deadline with another is not a new active window.
fn reset_has_occurred(
    previous: Option<DateTime<Utc>>,
    current: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> bool {
    let (Some(previous), Some(current)) = (previous, current) else {
        return false;
    };
    let previous = reset_minute(previous);
    let current = reset_minute(current);
    let now = reset_minute(now);
    previous <= now && current > now && current - previous >= NEW_WINDOW_MINIMUM_ADVANCE
}

fn reset_minute(reset: DateTime<Utc>) -> DateTime<Utc> {
    reset
        .with_second(0)
        .and_then(|value| value.with_nanosecond(0))
        .unwrap_or(reset)
}

fn can_notify_weekly(limits: &RateLimits) -> bool {
    !limits.is_free_plan()
}

/// `Codex 5-hour`, `Codex weekly`, `Kiro Monthly credits`.
fn window_label(metric: &MetricDescriptor, name: &str) -> String {
    match metric.label_key {
        "msg-5h-session" => crate::i18n::format("name-5-hour", &[("name", name.to_string())]),
        "weekly" => crate::i18n::format("name-weekly", &[("name", name.to_string())]),
        _ => format!("{name} {}", metric.localized_label()),
    }
}

fn low_usage_label(
    group: &LimitGroupDescriptor,
    metric: &MetricDescriptor,
    limits: &RateLimits,
    name: &str,
    is_weekly: bool,
) -> String {
    if group.family.is_none()
        && is_weekly
        && let Some(override_name) = limits
            .secondary_limit_name
            .as_deref()
            .map(str::trim)
            .filter(|label| !label.is_empty())
    {
        return override_name.to_owned();
    }
    window_label(metric, name)
}

fn reset_title(
    group: &LimitGroupDescriptor,
    metric: &MetricDescriptor,
    limits: &RateLimits,
    is_weekly: bool,
) -> String {
    if group.family.is_some() {
        let base = crate::i18n::tr(if is_weekly {
            "weekly-limit-reset"
        } else {
            "msg-5-hour-limit-reset"
        });
        return format!(
            "{} \u{00b7} {base}",
            group.title(limits).unwrap_or_default()
        );
    }
    match metric.label_key {
        "msg-5h-session" => crate::i18n::tr("msg-5-hour-limit-reset").to_owned(),
        "weekly" => crate::i18n::tr("weekly-limit-reset").to_owned(),
        _ => format!(
            "{} \u{00b7} {}",
            metric.localized_label(),
            crate::i18n::tr("reset")
        ),
    }
}

fn maybe_notify_low_usage(
    label: &str,
    (name, provider, limits, focus): (&str, ProviderId, &RateLimits, LimitFocus),
    remaining: Option<u8>,
    resets_at: Option<DateTime<Utc>>,
    threshold: u8,
    already_notified_for: &mut Option<DateTime<Utc>>,
    suppress_startup_low_usage: bool,
    now: DateTime<Utc>,
) {
    if suppress_startup_low_usage {
        return;
    }
    if !take_low_usage_notification(remaining, resets_at, threshold, already_notified_for, now) {
        return;
    }
    notify(Notification::limit(
        NotificationKind::Warning,
        &crate::i18n::format("label-limit-is-low", &[("label", label.to_string())]),
        name,
        provider,
        limits,
        focus,
    ));
}

/// Claims the one low-usage notification allowed for a rate-limit window.
fn take_low_usage_notification(
    remaining: Option<u8>,
    resets_at: Option<DateTime<Utc>>,
    threshold: u8,
    already_notified_for: &mut Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> bool {
    let Some(remaining) = remaining else {
        return false;
    };
    let Some(resets_at) = resets_at else {
        return false;
    };
    if remaining > threshold {
        // Quota readings can fluctuate across the threshold. An early
        // (banked) reset also moves the deadline into a new window.
        if let Some(previous) = *already_notified_for
            && resets_at - previous >= NEW_WINDOW_MINIMUM_ADVANCE
        {
            *already_notified_for = None;
        }
        return false;
    }

    // `resets_at` is not a reliable window identifier by itself: it can move or
    // disappear temporarily while Codex refreshes its rate-limit snapshot. Once
    // a low-usage toast has fired, keep it latched until that window's original
    // deadline has actually passed. This prevents timestamp corrections from
    // producing duplicate notifications during the same reset period.
    if let Some(notified_reset) = *already_notified_for
        && (now < notified_reset || resets_at <= notified_reset)
    {
        return false;
    }

    *already_notified_for = Some(resets_at);
    true
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use crate::providers::registry::ProviderKind;
    use crate::quota::limits::LimitWindow;

    use super::*;

    static DELIVERED: std::sync::Mutex<Vec<Notification>> = std::sync::Mutex::new(Vec::new());
    static GAME_MODE: AtomicBool = AtomicBool::new(false);
    static ENGAGED: AtomicBool = AtomicBool::new(false);
    static HOST_FLAGS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Installs a recording host and serializes the tests that flip its flags.
    fn test_host() -> std::sync::MutexGuard<'static, ()> {
        install_host(Host {
            deliver: |notification| DELIVERED.lock().unwrap().push(notification),
            user_engaged: || ENGAGED.load(Ordering::SeqCst),
            game_mode_active: || GAME_MODE.load(Ordering::SeqCst),
            run_action: |_| {},
        });
        // The developer's own Do Not Disturb state must not decide the result.
        set_follow_do_not_disturb(false);
        let guard = HOST_FLAGS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        GAME_MODE.store(false, Ordering::SeqCst);
        ENGAGED.store(false, Ordering::SeqCst);
        guard
    }

    /// Limit notifications delivered for the tracker named `name`.
    fn delivered_for(name: &str) -> Vec<(NotificationKind, LimitFocus, String)> {
        DELIVERED
            .lock()
            .unwrap()
            .iter()
            .filter(|notification| notification.body.starts_with(name))
            .filter_map(|notification| {
                let alert = notification.limits.as_ref()?;
                Some((notification.kind, alert.focus, notification.title.clone()))
            })
            .collect()
    }

    fn at(day: u32, hour: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 7, day, hour, 0, 0).unwrap()
    }

    fn secondary(used: u8, resets_at: DateTime<Utc>) -> LimitWindow {
        LimitWindow {
            used_percent: Some(used),
            resets_at: Some(resets_at),
            duration_minutes: Some(10_080),
        }
    }

    #[test]
    fn failed_go_polls_preserve_reset_notifications_on_recovery() {
        let _host = test_host();
        let provider = ProviderId::primary(ProviderKind::OpenCodeGo);
        let settings = NotificationSettings {
            limits_changed: true,
            low_usage_enabled: false,
            weekly_low_usage_enabled: false,
            ..Default::default()
        };
        let failed = RateLimits {
            opencode_go_keys: ["first", "second"]
                .into_iter()
                .map(|id| crate::quota::limits::OpenCodeGoKeySnapshot {
                    id: id.into(),
                    error: Some("Could not reach OpenCode Go".into()),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let sample = |reset| RateLimits {
            primary: LimitWindow {
                used_percent: Some(40),
                resets_at: Some(reset),
                duration_minutes: None,
            },
            ..Default::default()
        };
        let mut tracker = LimitNotificationTracker::default();
        let name = "go-recovery-reset";
        tracker.named(name.into());

        // An initial failed poll must not prime quota notification history.
        tracker.observe_at(&failed, &settings, provider, at(14, 8), false, false);
        assert!(!tracker.primed);
        tracker.observe_at(
            &sample(at(14, 10)),
            &settings,
            provider,
            at(14, 9),
            false,
            false,
        );
        assert!(delivered_for(name).is_empty());

        // Both normal and deferred notification paths must ignore diagnostics.
        for defer in [false, true] {
            let result = tracker.observe_at(&failed, &settings, provider, at(14, 10), defer, false);
            assert!(!result.primary_reset);
            assert_eq!(tracker.resets_at(MetricSource::Primary), Some(at(14, 10)));
        }
        assert!(delivered_for(name).is_empty());

        let recovered = sample(at(14, 15));
        let result = tracker.observe_at(&recovered, &settings, provider, at(14, 11), false, false);
        assert!(result.primary_reset);
        tracker.observe_at(&recovered, &settings, provider, at(14, 12), false, false);
        let delivered = delivered_for(name);
        assert_eq!(delivered.len(), 1);
        assert_eq!(delivered[0].0, NotificationKind::Reset);
        assert_eq!(delivered[0].1, LimitFocus::Primary);
    }

    #[test]
    fn partial_go_failures_do_not_repeat_primary_or_weekly_warnings() {
        let _host = test_host();
        let provider = ProviderId::primary(ProviderKind::OpenCodeGo);
        let settings = NotificationSettings {
            limits_changed: false,
            low_usage_enabled: true,
            low_usage_threshold_percent: 20,
            weekly_low_usage_enabled: true,
            weekly_low_usage_threshold_percent: 20,
            ..Default::default()
        };
        let sample = |used, primary_reset, weekly_reset, failed: bool| {
            let window = |used, resets_at| LimitWindow {
                used_percent: Some(used),
                resets_at: Some(resets_at),
                duration_minutes: None,
            };
            RateLimits {
                primary: window(used, primary_reset),
                secondary: window(used, weekly_reset),
                opencode_go_keys: vec![
                    crate::quota::limits::OpenCodeGoKeySnapshot {
                        id: "a".into(),
                        error: failed.then(|| "Could not reach OpenCode Go".into()),
                        rolling: if failed {
                            LimitWindow::default()
                        } else {
                            window(used, primary_reset)
                        },
                        weekly: if failed {
                            LimitWindow::default()
                        } else {
                            window(used, weekly_reset)
                        },
                        ..Default::default()
                    },
                    crate::quota::limits::OpenCodeGoKeySnapshot {
                        id: "b".into(),
                        rolling: window(10, primary_reset),
                        weekly: window(10, weekly_reset),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }
        };
        let mut tracker = LimitNotificationTracker::default();
        let name = "go-partial-warning-history";
        tracker.named(name.into());
        let complete = sample(90, at(14, 15), at(21, 15), false);
        let partial = sample(10, at(14, 16), at(22, 15), true);
        tracker.observe_at(&partial, &settings, provider, at(14, 8), false, false);
        assert!(!tracker.primed);
        tracker.observe_at(
            &sample(50, at(14, 15), at(21, 15), false),
            &settings,
            provider,
            at(14, 9),
            false,
            false,
        );
        tracker.observe_at(&complete, &settings, provider, at(14, 10), false, false);
        assert_eq!(delivered_for(name).len(), 2);
        for defer in [false, true, false] {
            tracker.observe_at(&partial, &settings, provider, at(14, 11), defer, false);
            assert_eq!(tracker.resets_at(MetricSource::Primary), Some(at(14, 15)));
            assert_eq!(tracker.resets_at(MetricSource::Secondary), Some(at(21, 15)));
            tracker.observe_at(&complete, &settings, provider, at(14, 12), false, false);
            assert_eq!(delivered_for(name).len(), 2);
        }
        // Complete samples in genuinely new windows can warn again.
        tracker.observe_at(
            &sample(50, at(22, 15), at(28, 15), false),
            &settings,
            provider,
            at(22, 9),
            false,
            false,
        );
        tracker.observe_at(
            &sample(90, at(22, 15), at(28, 15), false),
            &settings,
            provider,
            at(22, 10),
            false,
            false,
        );
        let delivered = delivered_for(name);
        assert_eq!(delivered.len(), 4);
        assert!(
            delivered
                .iter()
                .all(|alert| alert.0 == NotificationKind::Warning)
        );
        for focus in [LimitFocus::Primary, LimitFocus::Secondary] {
            assert_eq!(delivered.iter().filter(|alert| alert.1 == focus).count(), 2);
        }
    }

    #[test]
    fn quiet_hours_hold_back_only_unsolicited_cards() {
        let _host = test_host();
        let plain = || Notification::new(NotificationKind::Info, "plain", "quiet-hours-test");
        let cases = [
            ("no quiet hours", false, false, plain(), false),
            ("game mode", true, false, plain(), true),
            (
                "game mode announcement",
                true,
                false,
                plain().keyed(GAME_MODE_KEY),
                false,
            ),
            (
                "update the user started",
                true,
                false,
                plain().with_progress(Progress::Indeterminate),
                false,
            ),
            (
                "finished update",
                true,
                false,
                plain().keyed(UPDATE_COMPLETE_KEY),
                false,
            ),
            ("popup or Settings open", true, true, plain(), false),
        ];
        for (name, game_mode, engaged, notification, expected) in cases {
            GAME_MODE.store(game_mode, Ordering::SeqCst);
            ENGAGED.store(engaged, Ordering::SeqCst);
            assert_eq!(held_back(&notification), expected, "{name}");
        }

        GAME_MODE.store(true, Ordering::SeqCst);
        ENGAGED.store(false, Ordering::SeqCst);
        notify(Notification::new(
            NotificationKind::Info,
            "held",
            "quiet-hours-notify",
        ));
        assert!(
            !DELIVERED
                .lock()
                .unwrap()
                .iter()
                .any(|notification| notification.body == "quiet-hours-notify")
        );
    }

    #[test]
    fn free_plan_suppresses_weekly_reset_and_low_usage_notifications() {
        let _host = test_host();
        let settings = NotificationSettings {
            low_usage_enabled: false,
            ..Default::default()
        };
        for (name, plan) in [("weekly-free", Some("free")), ("weekly-paid", None)] {
            let limits = |used, resets_at| RateLimits {
                secondary: secondary(used, resets_at),
                plan_type: plan.map(Into::into),
                ..Default::default()
            };
            let mut tracker = LimitNotificationTracker::default();
            tracker.named(name.into());
            let provider = ProviderId::primary(ProviderKind::Codex);
            tracker.observe_at(
                &limits(50, at(14, 12)),
                &settings,
                provider,
                at(14, 11),
                false,
                false,
            );
            tracker.observe_at(
                &limits(90, at(21, 12)),
                &settings,
                provider,
                at(14, 12),
                false,
                false,
            );

            let delivered = delivered_for(name)
                .into_iter()
                .map(|(kind, focus, _)| (kind, focus))
                .collect::<Vec<_>>();
            let expected = if plan.is_some() {
                Vec::new()
            } else {
                vec![
                    (NotificationKind::Reset, LimitFocus::Secondary),
                    (NotificationKind::Warning, LimitFocus::Secondary),
                ]
            };
            assert_eq!(delivered, expected, "{name}");
        }
    }

    #[test]
    fn weekly_low_usage_title_names_the_window() {
        let _host = test_host();
        let settings = NotificationSettings::default();
        let cases = [
            (
                "label-cursor",
                ProviderKind::Cursor,
                Some("Cursor Models"),
                "Cursor Models",
            ),
            (
                "label-codex",
                ProviderKind::Codex,
                None,
                "label-codex weekly",
            ),
        ];
        for (name, kind, limit_name, expected) in cases {
            let limits = |used| RateLimits {
                secondary: secondary(used, at(21, 12)),
                secondary_limit_name: limit_name.map(Into::into),
                ..Default::default()
            };
            let mut tracker = LimitNotificationTracker::default();
            tracker.named(name.into());
            let provider = ProviderId::primary(kind);
            tracker.observe_at(&limits(50), &settings, provider, at(14, 12), false, false);
            tracker.observe_at(&limits(90), &settings, provider, at(14, 13), false, false);

            let delivered = delivered_for(name);
            assert_eq!(delivered.len(), 1, "{name}");
            let (kind, focus, title) = &delivered[0];
            assert_eq!(
                (*kind, *focus),
                (NotificationKind::Warning, LimitFocus::Secondary)
            );
            assert!(title.contains(expected), "{name}: {title}");
        }
    }

    #[test]
    fn reset_needs_an_elapsed_deadline_and_a_real_advance() {
        let previous = Utc.with_ymd_and_hms(2026, 7, 14, 12, 0, 0).unwrap();
        let next = Utc.with_ymd_and_hms(2026, 7, 14, 17, 0, 0).unwrap();
        let precise = Utc
            .with_ymd_and_hms(2026, 7, 14, 12, 0, 2)
            .unwrap()
            .with_nanosecond(100_000_000)
            .unwrap();
        let minute = chrono::Duration::minutes(1);
        let cases = [
            (
                "before the old deadline",
                Some(previous),
                Some(next),
                previous - chrono::Duration::seconds(1),
                false,
            ),
            (
                "at the old deadline",
                Some(previous),
                Some(next),
                previous,
                true,
            ),
            (
                "unchanged deadline",
                Some(previous),
                Some(previous),
                previous,
                false,
            ),
            ("deadline appears late", None, Some(next), previous, false),
            (
                "stale replacement",
                Some(previous),
                Some(next),
                next + chrono::Duration::hours(1),
                false,
            ),
            (
                "sub-minute correction",
                Some(precise),
                Some(precise.with_nanosecond(900_000_000).unwrap()),
                precise + minute,
                false,
            ),
            (
                "one-minute rounding",
                Some(previous - minute),
                Some(previous),
                previous,
                false,
            ),
        ];
        for (name, previous, current, now, expected) in cases {
            assert_eq!(
                reset_has_occurred(previous, current, now),
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn low_usage_notification_is_claimed_once_per_limit_window() {
        let first_reset = Utc.with_ymd_and_hms(2026, 7, 14, 12, 0, 0).unwrap();
        let next_reset = Utc.with_ymd_and_hms(2026, 7, 21, 12, 0, 0).unwrap();
        let mut notified_for = None;

        assert!(!take_low_usage_notification(
            Some(21),
            Some(first_reset),
            20,
            &mut notified_for,
            first_reset - chrono::Duration::hours(1),
        ));
        assert!(take_low_usage_notification(
            Some(20),
            Some(first_reset),
            20,
            &mut notified_for,
            first_reset - chrono::Duration::hours(1),
        ));
        assert!(!take_low_usage_notification(
            Some(19),
            Some(first_reset),
            20,
            &mut notified_for,
            first_reset - chrono::Duration::minutes(30),
        ));
        assert!(!take_low_usage_notification(
            Some(20),
            Some(first_reset),
            20,
            &mut notified_for,
            first_reset + chrono::Duration::minutes(1),
        ));
        // A corrected reset timestamp is still the same active period until the
        // reset we notified for has elapsed.
        assert!(!take_low_usage_notification(
            Some(19),
            Some(next_reset),
            20,
            &mut notified_for,
            first_reset - chrono::Duration::minutes(1),
        ));
        assert!(take_low_usage_notification(
            Some(20),
            Some(next_reset),
            20,
            &mut notified_for,
            first_reset + chrono::Duration::minutes(1),
        ));
    }

    #[test]
    fn fluctuating_remaining_quota_does_not_repeat_a_warning() {
        let now = Utc.with_ymd_and_hms(2026, 12, 20, 1, 17, 0).unwrap();
        let reset = now + Duration::days(4);
        let mut notified_for = None;
        for (minute, remaining) in [5, 6, 5, 6, 5].into_iter().enumerate() {
            assert_eq!(
                take_low_usage_notification(
                    Some(remaining),
                    Some(reset + Duration::seconds(minute as i64)),
                    5,
                    &mut notified_for,
                    now + Duration::minutes(minute as i64),
                ),
                minute == 0,
            );
        }
    }

    #[test]
    fn low_usage_notification_rearms_after_window_is_reset_early() {
        let old_reset = Utc.with_ymd_and_hms(2026, 7, 14, 12, 0, 0).unwrap();
        let new_reset = Utc.with_ymd_and_hms(2026, 7, 14, 16, 0, 0).unwrap();
        let now = old_reset - chrono::Duration::hours(1);
        let mut notified_for = None;

        assert!(take_low_usage_notification(
            Some(10),
            Some(old_reset),
            20,
            &mut notified_for,
            now,
        ));
        // Banked reset: usage recovered and a new window deadline appeared.
        assert!(!take_low_usage_notification(
            Some(100),
            Some(new_reset),
            20,
            &mut notified_for,
            now,
        ));
        assert!(take_low_usage_notification(
            Some(15),
            Some(new_reset),
            20,
            &mut notified_for,
            now,
        ));
    }

    #[test]
    fn startup_low_usage_stays_suppressed_when_reset_metadata_arrives_later() {
        let reset = Utc.with_ymd_and_hms(2026, 7, 14, 12, 0, 0).unwrap();
        let settings = NotificationSettings {
            low_usage_enabled: true,
            low_usage_threshold_percent: 20,
            ..Default::default()
        };
        let initial = RateLimits {
            primary: LimitWindow {
                used_percent: Some(80),
                resets_at: None,
                ..Default::default()
            },
            ..Default::default()
        };
        let reset_metadata = RateLimits {
            primary: LimitWindow {
                used_percent: Some(80),
                resets_at: Some(reset),
                ..Default::default()
            },
            ..Default::default()
        };
        let _host = test_host();
        let mut tracker = LimitNotificationTracker::default();
        tracker.named("startup-low".into());

        tracker.observe_at(
            &initial,
            &settings,
            ProviderId::primary(crate::providers::registry::ProviderKind::Codex),
            reset - chrono::Duration::hours(5),
            false,
            false,
        );
        tracker.observe_at(
            &reset_metadata,
            &settings,
            ProviderId::primary(crate::providers::registry::ProviderKind::Codex),
            reset - chrono::Duration::hours(1),
            false,
            false,
        );

        assert!(delivered_for("startup-low").is_empty());
    }

    #[test]
    fn deferred_primary_reset_reports_the_reset_for_combined_activation_toast() {
        let previous_reset = Utc.with_ymd_and_hms(2026, 7, 14, 12, 0, 0).unwrap();
        let next_reset = Utc.with_ymd_and_hms(2026, 7, 14, 17, 0, 0).unwrap();
        let settings = NotificationSettings {
            limits_changed: true,
            ..Default::default()
        };
        let initial = RateLimits {
            primary: LimitWindow {
                used_percent: Some(80),
                resets_at: Some(previous_reset),
                ..Default::default()
            },
            ..Default::default()
        };
        let updated = RateLimits {
            primary: LimitWindow {
                used_percent: Some(0),
                resets_at: Some(next_reset),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut tracker = LimitNotificationTracker::default();

        tracker.observe_at(
            &initial,
            &settings,
            ProviderId::primary(crate::providers::registry::ProviderKind::Codex),
            previous_reset,
            false,
            false,
        );
        let result = tracker.observe_at(
            &updated,
            &settings,
            ProviderId::primary(crate::providers::registry::ProviderKind::Codex),
            previous_reset,
            true,
            false,
        );

        assert_eq!(
            result,
            LimitNotificationResult {
                primary_reset: true,
                secondary_reset: false,
            }
        );
    }

    #[test]
    fn exhausted_weekly_does_not_report_a_five_hour_reset() {
        let previous_reset = Utc.with_ymd_and_hms(2026, 7, 14, 12, 0, 0).unwrap();
        let next_reset = Utc.with_ymd_and_hms(2026, 7, 14, 17, 0, 0).unwrap();
        let weekly = LimitWindow {
            used_percent: Some(100),
            resets_at: Some(Utc.with_ymd_and_hms(2026, 7, 21, 12, 0, 0).unwrap()),
            duration_minutes: Some(10_080),
        };
        let settings = NotificationSettings {
            limits_changed: true,
            ..Default::default()
        };
        let initial = RateLimits {
            primary: LimitWindow {
                used_percent: Some(80),
                resets_at: Some(previous_reset),
                ..Default::default()
            },
            secondary: weekly.clone(),
            ..Default::default()
        };
        let updated = RateLimits {
            primary: LimitWindow {
                used_percent: Some(0),
                resets_at: Some(next_reset),
                ..Default::default()
            },
            secondary: weekly,
            ..Default::default()
        };
        let mut tracker = LimitNotificationTracker::default();

        tracker.observe_at(
            &initial,
            &settings,
            ProviderId::primary(crate::providers::registry::ProviderKind::Codex),
            previous_reset,
            false,
            false,
        );
        let result = tracker.observe_at(
            &updated,
            &settings,
            ProviderId::primary(crate::providers::registry::ProviderKind::Codex),
            previous_reset,
            false,
            false,
        );

        assert_eq!(result, LimitNotificationResult::default());
    }

    #[test]
    fn antigravity_pools_gate_five_hour_resets_on_their_own_weekly_limits() {
        use crate::providers::registry::{
            ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID, ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID,
        };
        use crate::quota::limits::AdditionalLimit;

        let _host = test_host();
        let previous_reset = Utc.with_ymd_and_hms(2026, 7, 14, 12, 0, 0).unwrap();
        let next_reset = Utc.with_ymd_and_hms(2026, 7, 14, 17, 0, 0).unwrap();
        let weekly_reset = Utc.with_ymd_and_hms(2026, 7, 21, 12, 0, 0).unwrap();
        let provider = ProviderId::primary(ProviderKind::Antigravity);
        let settings = NotificationSettings {
            limits_changed: true,
            low_usage_enabled: false,
            weekly_low_usage_enabled: false,
            ..Default::default()
        };

        let sample = |primary_used,
                      primary_reset,
                      secondary_used,
                      secondary_reset,
                      gemini_weekly_used,
                      third_party_weekly_used| RateLimits {
            primary: LimitWindow {
                used_percent: Some(primary_used),
                resets_at: Some(primary_reset),
                duration_minutes: Some(300),
            },
            secondary: LimitWindow {
                used_percent: Some(secondary_used),
                resets_at: Some(secondary_reset),
                duration_minutes: Some(300),
            },
            additional_limits: vec![
                AdditionalLimit {
                    id: ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID.into(),
                    title: "Gemini weekly".into(),
                    window: secondary(gemini_weekly_used, weekly_reset),
                },
                AdditionalLimit {
                    id: ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID.into(),
                    title: "Claude + GPT weekly".into(),
                    window: secondary(third_party_weekly_used, weekly_reset),
                },
            ],
            ..Default::default()
        };

        // 3p-5h (`secondary`) at 100% must NOT suppress Gemini 5h (`primary`) reset.
        let mut tracker = LimitNotificationTracker::default();
        let name = "agy-reset-gating";
        tracker.named(name.into());
        tracker.observe_at(
            &sample(80, previous_reset, 100, previous_reset, 20, 100),
            &settings,
            provider,
            previous_reset,
            false,
            false,
        );
        let result = tracker.observe_at(
            &sample(0, next_reset, 0, next_reset, 20, 100),
            &settings,
            provider,
            previous_reset,
            false,
            true,
        );
        assert_eq!(
            result,
            LimitNotificationResult {
                primary_reset: true,
                secondary_reset: false,
            }
        );

        // Deferred secondary reset returns secondary_reset=true without sending a duplicate toast.
        let mut deferred_tracker = LimitNotificationTracker::default();
        let deferred_name = "agy-deferred-secondary";
        deferred_tracker.named(deferred_name.into());
        deferred_tracker.observe_at(
            &sample(20, previous_reset, 80, previous_reset, 20, 20),
            &settings,
            provider,
            previous_reset,
            false,
            false,
        );
        let result = deferred_tracker.observe_at(
            &sample(20, previous_reset, 0, next_reset, 20, 20),
            &settings,
            provider,
            previous_reset,
            false,
            true,
        );
        assert_eq!(
            result,
            LimitNotificationResult {
                primary_reset: false,
                secondary_reset: true,
            }
        );
        assert!(delivered_for(deferred_name).is_empty());

        // Exhausted antigravity-gemini-weekly suppresses Gemini 5h reset.
        let mut exhausted_tracker = LimitNotificationTracker::default();
        exhausted_tracker.observe_at(
            &sample(80, previous_reset, 20, previous_reset, 100, 10),
            &settings,
            provider,
            previous_reset,
            false,
            false,
        );
        let result = exhausted_tracker.observe_at(
            &sample(0, next_reset, 0, next_reset, 100, 10),
            &settings,
            provider,
            previous_reset,
            false,
            false,
        );
        assert_eq!(
            result,
            LimitNotificationResult {
                primary_reset: false,
                secondary_reset: true,
            }
        );
    }

    #[test]
    fn antigravity_notifications_pair_each_family_session_with_its_own_weekly() {
        use crate::providers::registry::{
            ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID, ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID,
            LimitGroupKind,
        };
        use crate::quota::limits::AdditionalLimit;

        let weekly_reset = Utc.with_ymd_and_hms(2026, 7, 21, 12, 0, 0).unwrap();
        let five_hour_reset = Utc.with_ymd_and_hms(2026, 7, 14, 17, 0, 0).unwrap();
        let ag_limits = RateLimits {
            primary: LimitWindow {
                used_percent: Some(15),
                resets_at: Some(five_hour_reset),
                duration_minutes: Some(300),
            },
            secondary: LimitWindow {
                used_percent: Some(45),
                resets_at: Some(five_hour_reset),
                duration_minutes: Some(300),
            },
            limit_name: Some("Gemini".into()),
            secondary_limit_name: Some("Claude + GPT".into()),
            additional_limits: vec![
                AdditionalLimit {
                    id: ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID.into(),
                    title: "Gemini weekly".into(),
                    window: secondary(25, weekly_reset),
                },
                AdditionalLimit {
                    id: ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID.into(),
                    title: "Claude + GPT weekly".into(),
                    window: secondary(65, weekly_reset),
                },
            ],
            ..Default::default()
        };
        let ag_provider = ProviderId::primary(ProviderKind::Antigravity);

        for (focus, expected_kind, expected_header, expected_used) in [
            (
                LimitFocus::Primary,
                LimitGroupKind::Gemini,
                "Gemini",
                [15, 25],
            ),
            (
                LimitFocus::Additional(ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID),
                LimitGroupKind::Gemini,
                "Gemini",
                [15, 25],
            ),
            (
                LimitFocus::Secondary,
                LimitGroupKind::ClaudeAndGpt,
                "Claude + GPT",
                [45, 65],
            ),
            (
                LimitFocus::Additional(ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID),
                LimitGroupKind::ClaudeAndGpt,
                "Claude + GPT",
                [45, 65],
            ),
        ] {
            let alert = LimitAlert {
                provider: ag_provider,
                limits: ag_limits.clone(),
                focus,
            };
            let group = alert.quota_group();
            assert_eq!(
                group.header,
                Some((expected_kind, expected_header.to_owned())),
                "{focus:?}"
            );
            assert_eq!(group.rows.len(), 2, "{focus:?}");
            assert_eq!(
                group
                    .rows
                    .iter()
                    .map(|row| row.window.used_percent.unwrap())
                    .collect::<Vec<_>>(),
                expected_used
            );
            assert_eq!(
                group.rows.iter().map(|row| row.focused).collect::<Vec<_>>(),
                [
                    matches!(focus, LimitFocus::Primary | LimitFocus::Secondary),
                    matches!(focus, LimitFocus::Additional(_)),
                ]
            );
        }

        // Partial data: when the 5h window is missing, only the weekly row remains under the group header.
        let mut partial_ag = ag_limits.clone();
        partial_ag.secondary = LimitWindow::default();
        let partial_alert = LimitAlert {
            provider: ag_provider,
            limits: partial_ag,
            focus: LimitFocus::Additional(ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID),
        };
        let partial_group = partial_alert.quota_group();
        assert_eq!(
            partial_group.header,
            Some((LimitGroupKind::ClaudeAndGpt, "Claude + GPT".into()))
        );
        assert_eq!(partial_group.rows.len(), 1);
        assert_eq!(partial_group.rows[0].window.used_percent, Some(65));
        assert!(partial_group.rows[0].focused);

        // Standard providers keep ungrouped rows, free-plan mapping, and custom secondary titles.
        let codex_paid = LimitAlert {
            provider: ProviderId::primary(ProviderKind::Codex),
            limits: RateLimits {
                primary: LimitWindow {
                    used_percent: Some(12),
                    resets_at: Some(five_hour_reset),
                    duration_minutes: Some(300),
                },
                secondary: secondary(34, weekly_reset),
                ..Default::default()
            },
            focus: LimitFocus::Primary,
        };
        let codex_paid_group = codex_paid.quota_group();
        assert_eq!(codex_paid_group.header, None);
        assert_eq!(codex_paid_group.rows.len(), 2);
        assert!(codex_paid_group.rows[0].focused);
        assert!(!codex_paid_group.rows[1].focused);

        let codex_free = LimitAlert {
            provider: ProviderId::primary(ProviderKind::Codex),
            limits: RateLimits {
                plan_type: Some("free".into()),
                secondary: secondary(50, weekly_reset),
                ..Default::default()
            },
            focus: LimitFocus::Secondary,
        };
        let codex_free_group = codex_free.quota_group();
        assert_eq!(codex_free_group.header, None);
        assert_eq!(codex_free_group.rows.len(), 1);
        assert_eq!(codex_free_group.rows[0].title, crate::i18n::tr("monthly"));
        assert!(codex_free_group.rows[0].focused);

        let cursor = LimitAlert {
            provider: ProviderId::primary(ProviderKind::Cursor),
            limits: RateLimits {
                secondary: secondary(22, weekly_reset),
                secondary_limit_name: Some("Cursor Models".into()),
                ..Default::default()
            },
            focus: LimitFocus::Secondary,
        };
        let cursor_group = cursor.quota_group();
        assert_eq!(cursor_group.header, None);
        assert_eq!(cursor_group.rows.len(), 1);
        assert_eq!(cursor_group.rows[0].title, "Cursor Models");

        let kiro = LimitAlert {
            provider: ProviderId::primary(ProviderKind::Kiro),
            limits: RateLimits {
                secondary: secondary(18, weekly_reset),
                ..Default::default()
            },
            focus: LimitFocus::Secondary,
        };
        let kiro_group = kiro.quota_group();
        assert_eq!(kiro_group.header, None);
        assert_eq!(kiro_group.rows.len(), 1);
        assert_eq!(kiro_group.rows[0].title, crate::i18n::tr("monthly-credits"));

        let grok = LimitAlert {
            provider: ProviderId::primary(ProviderKind::Grok),
            limits: RateLimits {
                primary: LimitWindow {
                    used_percent: Some(9),
                    resets_at: Some(five_hour_reset),
                    duration_minutes: Some(300),
                },
                ..Default::default()
            },
            focus: LimitFocus::Primary,
        };
        let grok_group = grok.quota_group();
        assert_eq!(grok_group.header, None);
        assert_eq!(grok_group.rows.len(), 1);
        assert_eq!(grok_group.rows[0].title, crate::i18n::tr("credits"));
    }

    #[test]
    fn antigravity_tracks_both_five_hour_and_both_weekly_notifications_with_matching_thresholds() {
        use crate::providers::registry::{
            ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID, ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID,
            LimitGroupKind,
        };
        use crate::quota::limits::AdditionalLimit;

        let _host = test_host();
        let initial_5h = Utc.with_ymd_and_hms(2026, 7, 21, 7, 0, 0).unwrap();
        let next_5h = Utc.with_ymd_and_hms(2026, 7, 21, 17, 0, 0).unwrap();
        let initial_7d = Utc.with_ymd_and_hms(2026, 7, 21, 12, 0, 0).unwrap();
        let next_7d = Utc.with_ymd_and_hms(2026, 7, 28, 12, 0, 0).unwrap();
        let provider = ProviderId::primary(ProviderKind::Antigravity);
        let settings = NotificationSettings {
            limits_changed: true,
            low_usage_enabled: true,
            low_usage_threshold_percent: 25,
            weekly_low_usage_enabled: true,
            weekly_low_usage_threshold_percent: 10,
            ..Default::default()
        };

        let sample = |g5, g5_reset, c5, c5_reset, g7, g7_reset, c7, c7_reset| RateLimits {
            primary: LimitWindow {
                used_percent: Some(g5),
                resets_at: Some(g5_reset),
                duration_minutes: Some(300),
            },
            secondary: LimitWindow {
                used_percent: Some(c5),
                resets_at: Some(c5_reset),
                duration_minutes: Some(300),
            },
            limit_name: Some("Gemini".into()),
            secondary_limit_name: Some("Claude + GPT".into()),
            additional_limits: vec![
                AdditionalLimit {
                    id: ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID.into(),
                    title: "Gemini weekly".into(),
                    window: secondary(g7, g7_reset),
                },
                AdditionalLimit {
                    id: ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID.into(),
                    title: "Claude + GPT weekly".into(),
                    window: secondary(c7, c7_reset),
                },
            ],
            ..Default::default()
        };

        let name = "agy-threshold-and-group-test";
        let mut tracker = LimitNotificationTracker::default();
        tracker.named(name.into());

        // Prime healthy windows.
        tracker.observe_at(
            &sample(
                10, initial_5h, 10, initial_5h, 10, initial_7d, 10, initial_7d,
            ),
            &settings,
            provider,
            initial_5h - chrono::Duration::hours(1),
            false,
            false,
        );

        // Drop both 5h sessions below the 5h threshold (<= 25% remaining => >= 75% used),
        // while both weekly windows are at 20% remaining (> 10% weekly threshold) so they stay silent.
        tracker.observe_at(
            &sample(
                80, initial_5h, 80, initial_5h, 80, initial_7d, 80, initial_7d,
            ),
            &settings,
            provider,
            initial_5h - chrono::Duration::minutes(30),
            false,
            false,
        );
        // Drop both weekly windows below the weekly threshold (<= 10% remaining => >= 90% used).
        tracker.observe_at(
            &sample(
                80, initial_5h, 80, initial_5h, 92, initial_7d, 95, initial_7d,
            ),
            &settings,
            provider,
            initial_5h - chrono::Duration::minutes(15),
            false,
            false,
        );
        // Reset Gemini 5h and Claude + GPT weekly.
        tracker.observe_at(
            &sample(0, next_5h, 80, initial_5h, 92, initial_7d, 0, next_7d),
            &settings,
            provider,
            initial_7d,
            false,
            false,
        );

        let notifications = DELIVERED
            .lock()
            .unwrap()
            .iter()
            .filter(|notification| notification.body.starts_with(name))
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(notifications.len(), 6);

        let summary = notifications
            .iter()
            .map(|notification| {
                let alert = notification.limits.as_ref().unwrap();
                (notification.kind, alert.focus, notification.title.clone())
            })
            .collect::<Vec<_>>();

        assert_eq!(
            summary[0],
            (
                NotificationKind::Warning,
                LimitFocus::Primary,
                crate::i18n::format(
                    "label-limit-is-low",
                    &[("label", format!("{name} {}", crate::i18n::tr("gemini-5h")))],
                ),
            )
        );
        assert_eq!(
            summary[1],
            (
                NotificationKind::Warning,
                LimitFocus::Secondary,
                crate::i18n::format(
                    "label-limit-is-low",
                    &[(
                        "label",
                        format!("{name} {}", crate::i18n::tr("claude-gpt-5h")),
                    )],
                ),
            )
        );
        assert_eq!(
            summary[2],
            (
                NotificationKind::Warning,
                LimitFocus::Additional(ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID),
                crate::i18n::format(
                    "label-limit-is-low",
                    &[(
                        "label",
                        format!("{name} {}", crate::i18n::tr("gemini-weekly")),
                    )],
                ),
            )
        );
        assert_eq!(
            summary[3],
            (
                NotificationKind::Warning,
                LimitFocus::Additional(ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID),
                crate::i18n::format(
                    "label-limit-is-low",
                    &[(
                        "label",
                        format!("{name} {}", crate::i18n::tr("claude-gpt-weekly")),
                    )],
                ),
            )
        );
        assert_eq!(
            summary[4],
            (
                NotificationKind::Reset,
                LimitFocus::Primary,
                format!(
                    "Gemini \u{00b7} {}",
                    crate::i18n::tr("msg-5-hour-limit-reset")
                ),
            )
        );
        assert_eq!(
            summary[5],
            (
                NotificationKind::Reset,
                LimitFocus::Additional(ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID),
                format!(
                    "Claude + GPT \u{00b7} {}",
                    crate::i18n::tr("weekly-limit-reset")
                ),
            )
        );

        for notification in &notifications {
            let alert = notification.limits.as_ref().unwrap();
            let group = alert.quota_group();
            let (expected_kind, expected_row_count) = match alert.focus {
                LimitFocus::Primary
                | LimitFocus::Additional(ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID) => {
                    (LimitGroupKind::Gemini, 2)
                }
                LimitFocus::Secondary
                | LimitFocus::Additional(ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID) => {
                    (LimitGroupKind::ClaudeAndGpt, 2)
                }
                other => panic!("unexpected focus {other:?}"),
            };
            assert_eq!(
                group.header.as_ref().map(|(kind, _)| *kind),
                Some(expected_kind)
            );
            assert_eq!(group.rows.len(), expected_row_count);
            assert_eq!(group.rows.iter().filter(|row| row.focused).count(), 1);
        }
    }
}

#[cfg(windows)]
mod windows_impl {
    use std::{path::PathBuf, sync::OnceLock};

    use anyhow::{Context, Result};
    use windows_sys::Win32::{
        Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT},
        System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
        UI::Shell::{
            QUNS_ACCEPTS_NOTIFICATIONS, QUNS_QUIET_TIME, SHQueryUserNotificationState,
            SetCurrentProcessExplicitAppUserModelID,
        },
    };

    use super::AUMID;

    pub(super) fn initialize() -> Result<()> {
        register_aumid().context("register AUMID")?;
        let aumid = crate::platform::win32::wide(AUMID);
        let status = unsafe { SetCurrentProcessExplicitAppUserModelID(aumid.as_ptr()) };
        anyhow::ensure!(
            status == 0,
            "SetCurrentProcessExplicitAppUserModelID: 0x{status:08X}"
        );
        Ok(())
    }

    /// False while presenting or running a full-screen game or app: the card
    /// still shows, silently.
    pub(super) fn accepts_notifications() -> bool {
        let mut state = 0;
        let status = unsafe { SHQueryUserNotificationState(&mut state) };
        status != 0 || state == QUNS_ACCEPTS_NOTIFICATIONS || state == QUNS_QUIET_TIME
    }

    /// Whether Do Not Disturb (Focus Assist on Windows 10) is on, including
    /// when a Focus session or an automatic rule turned it on. Windows has
    /// no public API for this outside packaged apps; the shell publishes the
    /// active quiet-hours profile as a WNF state (0 = off, 1 = priority
    /// only, 2 = alarms only). Any failure reads as "off".
    pub(super) fn do_not_disturb_active() -> bool {
        type NtQueryWnfStateData = unsafe extern "system" fn(
            state_name: *const u64,
            type_id: *const std::ffi::c_void,
            explicit_scope: *const std::ffi::c_void,
            change_stamp: *mut u32,
            buffer: *mut std::ffi::c_void,
            buffer_size: *mut u32,
        ) -> i32;
        const WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED: u64 = 0x0D83_063E_A3BF_1C75;
        static QUERY: OnceLock<Option<NtQueryWnfStateData>> = OnceLock::new();

        let Some(query) = *QUERY.get_or_init(|| {
            let module =
                unsafe { GetModuleHandleW(crate::platform::win32::wide("ntdll.dll").as_ptr()) };
            if module.is_null() {
                return None;
            }
            let address =
                unsafe { GetProcAddress(module, c"NtQueryWnfStateData".as_ptr().cast()) }?;
            Some(unsafe {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, NtQueryWnfStateData>(
                    address,
                )
            })
        }) else {
            return false;
        };
        let state_name = WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED;
        let mut change_stamp = 0u32;
        let mut profile = 0u32;
        let mut size = size_of::<u32>() as u32;
        let status = unsafe {
            query(
                &state_name,
                std::ptr::null(),
                std::ptr::null(),
                &mut change_stamp,
                (&raw mut profile).cast(),
                &mut size,
            )
        };
        status >= 0 && size as usize >= size_of::<u32>() && profile != 0
    }

    /// Plays a WAV image asynchronously; a newer sound replaces the current one.
    pub(super) fn play(wav: &'static [u8]) {
        unsafe {
            PlaySoundW(
                wav.as_ptr().cast(),
                std::ptr::null_mut(),
                SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
            );
        }
    }

    fn register_aumid() -> Result<()> {
        let key = format!(r"Software\Classes\AppUserModelId\{AUMID}");
        set_reg_sz(&key, "DisplayName", "Codex Minibar")?;
        if let Some(icon) = icon_path() {
            // Shell IconUri wants a normal Windows path with backslashes.
            set_reg_sz(&key, "IconUri", &icon.to_string_lossy().replace('/', "\\"))?;
        }
        Ok(())
    }

    fn icon_path() -> Option<PathBuf> {
        let candidates = [
            std::env::current_exe().ok().and_then(|path| {
                path.parent()
                    .map(|parent| parent.join("assets").join("icons").join("app-icon-64.png"))
            }),
            Some(
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("assets")
                    .join("icons")
                    .join("app-icon-64.png"),
            ),
        ];
        candidates
            .into_iter()
            .flatten()
            .find(|path| path.exists())
            .and_then(|path| path.canonicalize().ok().or(Some(path)))
            .map(strip_extended_path_prefix)
    }

    /// `\\?\C:\...` → `C:\...` which the shell accepts as an `IconUri`.
    fn strip_extended_path_prefix(path: PathBuf) -> PathBuf {
        let raw = path.to_string_lossy();
        if let Some(stripped) = raw.strip_prefix(r"\\?\") {
            PathBuf::from(stripped)
        } else {
            path
        }
    }

    fn set_reg_sz(subkey: &str, name: &str, value: &str) -> Result<()> {
        crate::platform::win32::RegKey::create_hkcu(subkey)?
            .set_string(name, value)
            .map_err(|status| anyhow::anyhow!("RegSetValueExW({name}): {status}"))
    }
}
