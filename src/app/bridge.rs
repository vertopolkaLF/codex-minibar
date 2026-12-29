//! The tray bridge: one thread owns the tray icons and the shortcut, folds
//! worker events and settings commits into [`UiState`], and repaints every
//! surface from the shared snapshots when they change.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};

use chrono::{DateTime, Local, Utc};

use super::{
    auto_reset::AutoReset,
    state::{AppState, Changes},
};
use crate::{
    app::event::{AppEvent, ProviderEvent},
    format::format_reset_in,
    providers::instances::{ProviderId, ProviderInstance},
    providers::registry::ProviderKind,
    providers::worker::{UsageAction, UsageClearReply, WorkerCommand, WorkerEvent},
    quota::limits::{ProviderLimits, RateLimits},
    settings::{ActivationPool, NotificationSettings, Settings, TimeFormat, TrayWidget},
    surfaces::notifications::{self, LimitNotificationTracker},
    surfaces::tray::{MenuCommand, TrayManager},
    ui::popup::{self, Origin},
    ui::popup_window::{
        PendingPopupView, UiState,
        formatting::{format_activation_at, format_last_activation},
        publish_ui,
    },
    update::UpdatePhase,
};

fn activation_provider_label(provider: ProviderId, pool: ActivationPool) -> String {
    let kind = provider.kind();
    if crate::providers::registry::descriptor(kind).supports_secondary_activation
        && let Some(pool_label) = crate::providers::registry::limit_group_for_pool(kind, pool)
            .and_then(|group| group.session)
            .and_then(|source| crate::providers::registry::metric_for_source(kind, source))
            .map(|metric| metric.localized_label())
    {
        crate::i18n::format(
            "provider-pool-label",
            &[
                ("provider", provider.qualified_name()),
                ("pool", pool_label.to_owned()),
            ],
        )
    } else {
        provider.qualified_name()
    }
}

/// Rejects queued output from a worker that was replaced, and from instances
/// that were disabled or removed since the event was sent.
fn provider_worker_event_is_current(
    ui: &UiState,
    provider: ProviderId,
    worker_revision: u64,
) -> bool {
    ui.settings.is_enabled(provider) && worker_revision == ui.credentials_revision(provider)
}

/// Flatten provider usage errors, including per-account errors exposed by
/// OpenRouter, into the provider-scoped presentation used by the popup.
fn usage_error_message(statistics: &crate::usage::UsageStatistics) -> Option<String> {
    let mut errors = Vec::new();
    let mut add_error = |error: Option<&str>| {
        let Some(error) = error else {
            return;
        };
        let error = error.trim();
        if !error.is_empty() && !errors.iter().any(|seen| seen == error) {
            errors.push(error.to_owned());
        }
    };
    add_error(statistics.error.as_deref());
    for account in statistics.accounts.values() {
        add_error(account.error.as_deref());
    }
    (!errors.is_empty()).then(|| errors.join("; "))
}

fn forced_reset_info_body(reset: &crate::quota::reset_detection::AnnouncedReset) -> String {
    let local = reset.reset_at.with_timezone(&Local);
    let when = format!(
        "{}, {}",
        crate::i18n::month_day(local),
        TimeFormat::current().format_hm(local)
    );
    let countdown = format_reset_in(Some(reset.reset_at));
    let before = reset.timing == crate::quota::reset_detection::ResetTiming::Before;
    let mut args = vec![("when", when), ("countdown", countdown)];
    match reset.label.as_deref() {
        Some(label) => {
            args.push(("label", label.to_owned()));
            crate::i18n::format(
                if before {
                    "label-possible-reset-before-when-within-countdown"
                } else {
                    "label-possible-reset-on-when-in-countdown"
                },
                &args,
            )
        }
        None => crate::i18n::format(
            if before {
                "a-possible-codex-reset-is-expected-before-when-within-countdown"
            } else {
                "a-possible-codex-reset-is-scheduled-for-when-in-countdown"
            },
            &args,
        ),
    }
}

/// Notifies only that new feed information arrived. This is intentionally
/// unrelated to the API-driven `limits_changed` notification: the feed never
/// proves that a reset actually happened at `reset_at`.
fn notify_new_forced_reset_info(
    resets: &[crate::quota::reset_detection::AnnouncedReset],
    notified_ids: &mut HashSet<String>,
    settings: &NotificationSettings,
    state: &AppState,
) {
    if !settings.forced_reset_feed_enabled || !settings.forced_reset_notifications {
        return;
    }
    let now = Utc::now();
    for reset in resets.iter().filter(|reset| reset.reset_at > now) {
        if notified_ids.insert(reset.id.clone()) {
            notifications::show(
                match reset.kind {
                    crate::quota::reset_detection::ResetKind::Forced => {
                        crate::i18n::tr("new-codex-reset-info")
                    }
                    crate::quota::reset_detection::ResetKind::Banked => {
                        crate::i18n::tr("new-codex-banked-reset-info")
                    }
                },
                &forced_reset_info_body(reset),
            );
            state.mark_forced_reset_info_notified(reset.id.clone());
        }
    }
}

/// Notifies once per incident (never for maintenance) of a watched driver.
fn notify_new_provider_incidents(
    statuses: &[crate::providers::status::ProviderStatus],
    notified_ids: &mut HashSet<String>,
    settings: &NotificationSettings,
    state: &AppState,
) {
    if !settings.provider_status_enabled || !settings.provider_status_notifications {
        return;
    }
    for status in statuses {
        for incident in status
            .incidents
            .iter()
            .filter(|incident| !incident.is_maintenance())
        {
            if notified_ids.insert(incident.id.clone()) {
                notifications::show_provider_incident(status.kind, incident);
                state.mark_provider_incident_notified(incident.id.clone());
            }
        }
    }
}

/// Notifies once per login when it enters Claude Code's three-day warning
/// before it stops renewing. A new sign-in moves the deadline and re-arms it.
fn warn_login_expiry(provider: ProviderId, limits: &RateLimits) {
    static WARNED: Mutex<Vec<(ProviderId, DateTime<Utc>)>> = Mutex::new(Vec::new());
    let Some(expires_at) = limits.login_expires_at else {
        return;
    };
    let left = expires_at - Utc::now();
    if left <= chrono::Duration::zero() || left > chrono::Duration::days(3) {
        return;
    }
    let Ok(mut warned) = WARNED.lock() else {
        return;
    };
    if warned.contains(&(provider, expires_at)) {
        return;
    }
    warned.retain(|(warned, _)| *warned != provider);
    warned.push((provider, expires_at));
    let local = expires_at.with_timezone(&chrono::Local);
    crate::surfaces::notifications::show_kind(
        crate::surfaces::notifications::NotificationKind::Warning,
        &crate::i18n::format(
            "login-expires-soon",
            &[("v0", provider.qualified_name().to_string())],
        ),
        &crate::i18n::format(
            "it-stops-renewing-on-open-minibar-and-choose-sign-in-again",
            &[(
                "v0",
                (format!(
                    "{}, {}",
                    crate::i18n::month_day(local),
                    TimeFormat::current().format_hm(local)
                ))
                .to_string(),
            )],
        ),
    );
}

/// Instances whose worker must be replaced: their read-relevant settings
/// (paths, credential source, keys, revision) changed.
fn instances_needing_restart(
    before: &[ProviderInstance],
    after: &[ProviderInstance],
) -> Vec<ProviderId> {
    after
        .iter()
        .filter(|instance| instance.enabled)
        .filter(|instance| {
            before
                .iter()
                .find(|old| old.id == instance.id)
                .is_some_and(|old| old.enabled && old.runtime_key() != instance.runtime_key())
        })
        .map(ProviderInstance::provider_id)
        .collect()
}

/// Sends a worker the poll intervals it should use right now. Workers ignore
/// an unchanged interval, so resending after any change is safe.
fn send_refresh_intervals(
    provider: ProviderId,
    commands: &Sender<WorkerCommand>,
    settings: &Settings,
) {
    if let Some(instance) = settings.instance(provider) {
        let _ = commands.send(WorkerCommand::SetLimitRefreshInterval(
            crate::providers::limit_refresh_interval(instance),
        ));
    }
    let _ = commands.send(WorkerCommand::SetUsageRefreshInterval(
        crate::providers::usage_refresh_interval(settings),
    ));
}

/// Transient popups need frame-rate dismissal polling; pinned panels use the
/// idle cadence. GPUI drives their animations without polling this bridge.
fn bridge_surface_active() -> bool {
    (popup::is_visible() && !popup::is_pinned())
        || popup::is_closing()
        || crate::ui::settings_window::is_open()
        || crate::ui::popup_window::ui::gallery::is_open()
}

/// Idle tick is short enough for the 250 ms system-theme check, stream deck
/// and update toasts; window messages (tray) wake the idle wait immediately.
fn bridge_poll_interval(active: bool) -> Duration {
    Duration::from_millis(if active {
        16
    } else if crate::app::game_mode::is_active() {
        // Still meets the 250 ms theme check while waking less often.
        250
    } else {
        100
    })
}

fn visible_widgets(settings: &Settings) -> Vec<TrayWidget> {
    settings
        .tray_widgets
        .iter()
        .filter(|widget| widget.is_visible_for(&settings.instances))
        .cloned()
        .collect()
}

fn take<T>(slot: &Mutex<Option<T>>) -> Option<T> {
    slot.lock().ok().and_then(|mut slot| slot.take())
}

/// Cap on already-queued worker events drained before one `flush()` and
/// returning to `tick()` for UI/settings responsiveness.
const MAX_EVENT_BATCH: usize = 64;
/// Hard wall-clock budget for draining one burst of worker events so a
/// continuous stream never starves `tick()` (tray/hotkey/settings/exit)
/// within a 16 ms active UI frame.
const MAX_EVENT_BATCH_DURATION: Duration = Duration::from_millis(4);

/// Events that represent distinct control or status transitions whose visible
/// state (popup-level error, activation status text, or external feed status)
/// should publish immediately rather than being coalesced with subsequent
/// events in the same batch.
fn ends_event_batch(event: &AppEvent) -> bool {
    matches!(
        event,
        AppEvent::UsageClearFinished(_, _)
            | AppEvent::ForcedResetsUpdated(_)
            | AppEvent::ProviderStatusUpdated(_)
            | AppEvent::Provider(ProviderEvent {
                event: WorkerEvent::ActivationSucceeded(_) | WorkerEvent::ActivationFailed(_, _),
                ..
            })
    )
}

fn undiscovered_provider_bricks(
    visibility: &crate::settings::PopupVisibility,
    provider: ProviderKind,
    limits: &RateLimits,
) -> Vec<String> {
    crate::providers::registry::discovered_additional_brick_labels(provider, limits)
        .into_iter()
        .map(|(brick_id, _)| brick_id)
        .filter(|brick_id| !visibility.bricks.contains_key(brick_id))
        .collect()
}

fn has_undiscovered_bricks(
    visibility: &crate::settings::PopupVisibility,
    limits: &ProviderLimits,
) -> bool {
    limits.iter().any(|(provider, snapshot)| {
        crate::providers::registry::discovered_additional_brick_labels(provider.kind(), snapshot)
            .into_iter()
            .any(|(brick_id, _)| !visibility.bricks.contains_key(&brick_id))
    })
}

fn apply_discovered_bricks(
    visibility: &mut crate::settings::PopupVisibility,
    pending_bricks: &[String],
    limits: &ProviderLimits,
) -> bool {
    let mut changed = false;
    for brick_id in pending_bricks {
        if !visibility.bricks.contains_key(brick_id) {
            visibility.set_brick(brick_id.clone(), true, true);
            changed = true;
        }
    }
    changed |= visibility.absorb_discovered_bricks(limits);
    changed
}

/// What one flush repaints for the snapshots that changed.
#[derive(Debug, PartialEq, Eq)]
struct FanOut {
    /// Tray, taskbar and Settings take the live quota snapshot.
    sync_limits: bool,
    /// The popup takes `ui`.
    publish: bool,
}

impl FanOut {
    /// Folds usage changes into `ui` and decides the rest.
    fn plan(changes: Changes, ui: &mut UiState, ui_changed: bool) -> Self {
        if changes.contains(Changes::USAGE) {
            ui.usage_revision = ui.usage_revision.wrapping_add(1);
        }
        Self {
            sync_limits: changes.contains(Changes::LIMITS),
            publish: ui_changed || !changes.is_empty(),
        }
    }
}

pub(super) fn start(state: Arc<AppState>) {
    thread::spawn(move || Bridge::new(state).run());
}

struct Bridge {
    state: Arc<AppState>,
    /// The popup's view state; `settings` in it is the live settings.
    ui: UiState,
    /// `ui` changed since it was last published.
    ui_changed: bool,
    tray: TrayManager,
    widgets: Vec<TrayWidget>,
    #[cfg(windows)]
    hotkey: crate::app::hotkey::Registration,
    update_phase: UpdatePhase,
    events: Option<Receiver<AppEvent>>,
    /// The last wait delivered an event, so the next one does not wait.
    made_progress: bool,
    settings_rx: Option<Receiver<Settings>>,
    /// A settings commit observed while draining a worker burst, staged for
    /// `drain_settings()` in the immediately following `tick()`.
    pending_settings: Option<Settings>,
    /// Newly discovered additional-limit brick ids staged during a worker
    /// event batch and committed once in `sync_limits()` during `flush()`.
    pending_discovered_bricks: Vec<String>,
    usage_actions_rx: Option<Receiver<UsageAction>>,
    streamdeck_rx: Receiver<crate::surfaces::streamdeck::Command>,
    auto_reset: AutoReset,
    /// Keyed by instance id.
    limit_notifications: HashMap<String, LimitNotificationTracker>,
    /// Credential revision each tracker was primed with. A tracker primed
    /// on one login must not compare its reset time with another's.
    notified_revisions: HashMap<String, u64>,
    pending_auto_activation_successes: HashSet<(ProviderId, ActivationPool)>,
    importing_quota: HashSet<ProviderId>,
    forced_reset_notified_ids: HashSet<String>,
    incident_notified_ids: HashSet<String>,
    usage_clear_generation: u64,
    pending_usage_clear: Option<PendingUsageClear>,
    /// Display currency or rates last painted; see [`crate::format::currency`].
    currency_generation: u64,
}

struct PendingUsageClear {
    generation: u64,
    waiting_for: Vec<ProviderId>,
    replies: Vec<UsageClearReply>,
}

impl Bridge {
    fn new(state: Arc<AppState>) -> Self {
        let ui = UiState::initial(&state);
        let mut bridge = Self {
            streamdeck_rx: crate::surfaces::streamdeck::start_server(Arc::clone(&state)),
            tray: TrayManager::new(),
            // Registered from this thread so WM_HOTKEY reaches its message pump.
            #[cfg(windows)]
            hotkey: crate::app::hotkey::Registration::default(),
            widgets: visible_widgets(&ui.settings),
            update_phase: state.updates.snapshot(),
            events: state.take_worker_events(),
            made_progress: false,
            settings_rx: take(&state.settings_rx),
            pending_settings: None,
            pending_discovered_bricks: Vec::new(),
            usage_actions_rx: take(&state.usage_actions_rx),
            auto_reset: AutoReset::new(),
            limit_notifications: HashMap::new(),
            notified_revisions: HashMap::new(),
            pending_auto_activation_successes: HashSet::new(),
            importing_quota: HashSet::new(),
            forced_reset_notified_ids: HashSet::new(),
            incident_notified_ids: HashSet::new(),
            usage_clear_generation: 0,
            pending_usage_clear: None,
            currency_generation: crate::format::currency::generation(),
            ui,
            ui_changed: true,
            state,
        };
        crate::surfaces::taskbar::register_bridge_thread();
        // Start from the hydrated store while the first network refresh is
        // in flight. Local names live in settings; overlay them before the
        // first paint.
        bridge.state.apply_local_names(&bridge.ui.settings);
        bridge.state.mark(Changes::LIMITS);
        bridge.flush();
        bridge
    }

    fn run(mut self) {
        loop {
            if self.tick() {
                self.exit();
            }
            self.flush();
            if self.drain_worker_events() > 0 {
                self.flush();
            }
        }
    }

    fn exit(self) -> ! {
        drop(self.tray);
        crate::settings::store::shutdown();
        AppState::flush_limits_persistence();
        self.state.shutdown_worker();
        std::process::exit(0);
    }

    /// One pass over every input except worker events. Returns whether the
    /// app should exit.
    fn tick(&mut self) -> bool {
        popup::pump_messages();
        self.drain_streamdeck();
        self.drain_usage_actions();
        if let Err(error) = self
            .tray
            .refresh_system_theme_lazy(&self.widgets, || self.state.current_limits().for_display())
        {
            self.ui.set_popup_error(error.to_string());
            self.ui_changed = true;
        }
        self.drain_settings();
        self.drain_updates();
        self.sync_currency();
        self.auto_reset.poll(&self.ui.settings, &self.state);
        if crate::app::game_mode::take_transition() {
            for (provider, commands) in self.state.worker_commands() {
                send_refresh_intervals(provider, &commands, &self.ui.settings);
            }
        }
        // A popup opened below shows the state gathered so far.
        self.flush();
        self.pump_hotkey();
        let exit = self.pump_taskbar_actions();
        exit || self.pump_tray()
    }

    /// Active surfaces poll at frame rate and wake on worker events. Idle
    /// (popup hidden, Settings closed) the thread sleeps in the message wait,
    /// which tray and popup window messages interrupt, and only looks at the
    /// channels on a coarse tick. After an event the next wait is skipped, so
    /// bursts drain at full speed.
    fn next_event(&mut self) -> Option<AppEvent> {
        let active = bridge_surface_active();
        let Some(events) = &self.events else {
            popup::wait_for_messages(bridge_poll_interval(active));
            return None;
        };
        let next = if self.made_progress {
            events
                .try_recv()
                .map_err(|error| error == TryRecvError::Disconnected)
        } else if active {
            events
                .recv_timeout(bridge_poll_interval(true))
                .map_err(|error| error == RecvTimeoutError::Disconnected)
        } else {
            popup::wait_for_messages(bridge_poll_interval(false));
            events
                .try_recv()
                .map_err(|error| error == TryRecvError::Disconnected)
        };
        self.made_progress = next.is_ok();
        match next {
            Ok(event) => Some(event),
            Err(disconnected) => {
                if disconnected {
                    self.events = None;
                }
                None
            }
        }
    }

    /// Waits (if appropriate) for the next worker event, then drains a bounded
    /// batch of already-available events without waiting so one `flush()`
    /// repaints the whole burst.
    fn drain_worker_events(&mut self) -> usize {
        let Some(first) = self.next_event() else {
            return 0;
        };
        self.drain_event_batch(first, MAX_EVENT_BATCH, MAX_EVENT_BATCH_DURATION)
    }

    fn try_next_event(&mut self) -> Option<AppEvent> {
        let events = self.events.as_ref()?;
        match events.try_recv() {
            Ok(event) => Some(event),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.events = None;
                None
            }
        }
    }

    /// Processes `first` and up to `max_events - 1` additional already-queued
    /// events within `max_duration` in strict FIFO order. Stops early on a
    /// pending settings commit or a batch-ending control/status event.
    fn drain_event_batch(
        &mut self,
        first: AppEvent,
        max_events: usize,
        max_duration: Duration,
    ) -> usize {
        let started_at = Instant::now();
        let mut stop = ends_event_batch(&first);
        self.handle_event(first);
        let mut handled = 1;
        while !stop && handled < max_events && started_at.elapsed() < max_duration {
            if self.has_pending_settings() {
                break;
            }
            let Some(next) = self.try_next_event() else {
                break;
            };
            stop = ends_event_batch(&next);
            self.handle_event(next);
            handled += 1;
        }
        handled
    }

    /// Checks whether a settings commit arrived while draining a worker burst,
    /// staging it for `drain_settings()` in the immediately following `tick()`.
    fn has_pending_settings(&mut self) -> bool {
        if self.pending_settings.is_some() {
            return true;
        }
        match self.settings_rx.as_ref().map(Receiver::try_recv) {
            Some(Ok(settings)) => {
                self.pending_settings = Some(settings);
                true
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.settings_rx = None;
                false
            }
            Some(Err(TryRecvError::Empty)) | None => false,
        }
    }

    /// Repaints every surface from the shared snapshots that changed, then
    /// publishes the popup state if anything did.
    fn flush(&mut self) {
        let fan_out = FanOut::plan(self.state.take_changes(), &mut self.ui, self.ui_changed);
        if fan_out.sync_limits {
            self.sync_limits();
        }
        if fan_out.publish {
            self.ui_changed = false;
            publish_ui(&self.ui);
        }
    }

    /// Hands the live quota snapshot to every surface besides the popup,
    /// which re-reads it with each publish.
    fn sync_limits(&mut self) {
        let limits = self.state.current_limits().for_display();
        self.sync_tray(&limits);
        crate::ui::settings_window::publish_limits(&limits);
        if let Some(pending_bricks) = self.take_bricks_to_absorb(&limits) {
            self.ui.edit_settings(|settings| {
                apply_discovered_bricks(&mut settings.popup_visibility, &pending_bricks, &limits);
            });
        }
        crate::surfaces::taskbar::publish_display_limits(limits);
        self.ui_changed = true;
    }

    /// Repaints the existing native icons in place. Recreating them makes
    /// Explorer animate a remove/add sequence and causes a visible flash.
    fn sync_tray(&mut self, limits: &ProviderLimits) {
        let update_available = matches!(self.update_phase, UpdatePhase::Available(_));
        crate::surfaces::taskbar::set_update_available(update_available);
        if let Err(error) = self.tray.sync(&self.widgets, limits, update_available) {
            self.ui.set_popup_error(error.to_string());
        }
        self.ui_changed = true;
    }

    /// Rates arrive on their own thread; every surface that shows a usage
    /// cost repaints once they or the chosen currency change.
    fn sync_currency(&mut self) {
        let generation = crate::format::currency::generation();
        if generation != self.currency_generation {
            self.currency_generation = generation;
            self.state.mark(Changes::LIMITS);
            self.state.mark(Changes::USAGE);
        }
    }

    fn drain_settings(&mut self) {
        if let Some(settings) = self.pending_settings.take() {
            self.apply_settings(settings);
        }
        while let Some(settings) = self
            .settings_rx
            .as_ref()
            .and_then(|settings_rx| settings_rx.try_recv().ok())
        {
            self.apply_settings(settings);
        }
    }

    fn apply_settings(&mut self, settings: Settings) {
        let state = Arc::clone(&self.state);
        // Also affects checks already in flight, whose result may arrive later.
        state.updates.set_notifications_enabled(
            settings.check_for_updates && settings.notifications.update_available,
        );
        if settings.check_for_updates && !self.ui.settings.check_for_updates {
            state.updates.check_async(false);
        }
        let previous = Arc::clone(&self.ui.settings);
        let antigravity_profiles_changed =
            crate::providers::antigravity::configured_profiles(&previous.instances)
                != crate::providers::antigravity::configured_profiles(&settings.instances);
        let providers_changed = previous.enabled_providers() != settings.enabled_providers()
            || previous.instances.len() != settings.instances.len();
        let restart = instances_needing_restart(&previous.instances, &settings.instances);
        for provider in &restart {
            // A replaced credential or path must not present the old login's
            // quota as the new one's. The matching worker revision also
            // rejects output already queued by the worker being replaced.
            state.replace_limits(*provider, RateLimits::default());
        }
        state.apply_local_names(&settings);
        state.sync_reset_feed(&settings);
        state.sync_provider_status(&settings);
        if !settings.notifications.provider_status_enabled {
            state.replace_provider_statuses(Vec::new());
        }
        if !settings.notifications.forced_reset_feed_enabled {
            state.replace_forced_resets(Vec::new());
        }
        self.widgets = visible_widgets(&settings);
        for provider in self
            .ui
            .active_requests
            .iter()
            .map(|(provider, _)| *provider)
            .collect::<Vec<_>>()
        {
            if restart.contains(&provider) || !settings.is_enabled(provider) {
                self.ui.clear_provider_requests(provider);
            }
        }
        self.ui.set_settings(settings);
        // Presentation settings must visibly apply before any background
        // work. In particular, changing provider icons must never wait on a
        // worker lock, network request, or provider lifecycle change. The
        // tray and taskbar repaint once, in the flush that ends this tick.
        publish_ui(&self.ui);
        self.ui_changed = true;
        let settings = Arc::clone(&self.ui.settings);
        if providers_changed || !restart.is_empty() {
            for (provider, error) in state.sync_provider_workers(&settings, &restart) {
                self.ui.set_provider_error(provider, error);
            }
        }
        self.ui
            .provider_errors
            .retain(|provider, _| settings.is_enabled(*provider));
        self.ui
            .usage_errors
            .retain(|provider, _| settings.usage_stats_collection_enabled(*provider));
        // The visible tray widgets may have changed.
        state.mark(Changes::LIMITS);
        for (provider, commands) in state.worker_commands() {
            let _ = commands.send(WorkerCommand::SetAutomaticActivation(
                crate::providers::automatic_activation(provider, &settings),
            ));
            let _ = commands.send(WorkerCommand::SetAutomaticActivationSecondary(
                crate::providers::automatic_activation_secondary(provider, &settings),
            ));
            let _ = commands.send(WorkerCommand::SetScheduledActivations(
                crate::providers::schedules_for(provider, &settings),
            ));
            let _ = commands.send(WorkerCommand::SetAutoActivationPauses(
                crate::providers::auto_activation_pauses_for(provider, &settings),
            ));
            send_refresh_intervals(provider, &commands, &settings);
            // The worker reloads the selected history range immediately, so
            // the open popup reflects the change.
            let _ = commands.send(WorkerCommand::SetHistoryRetentionDays(
                settings.history_retention_days,
            ));
            let _ = commands.send(WorkerCommand::SetUsageCollectionEnabled(
                settings.usage_stats_collection_enabled(provider),
            ));
            if antigravity_profiles_changed
                && provider == ProviderId::primary(ProviderKind::Antigravity)
                && !restart.contains(&provider)
                && previous.is_enabled(provider)
                && settings.usage_stats_collection_enabled(provider)
                && settings
                    .instance(provider)
                    .is_some_and(|instance| instance.config_folder().is_none())
            {
                let _ = commands.send(WorkerCommand::Refresh);
            }
        }
        notify_new_forced_reset_info(
            &state.current_forced_resets(),
            &mut self.forced_reset_notified_ids,
            &settings.notifications,
            &state,
        );
    }

    fn drain_usage_actions(&mut self) {
        while let Some(UsageAction::ClearData(reply)) = self
            .usage_actions_rx
            .as_ref()
            .and_then(|actions| actions.try_recv().ok())
        {
            // A Settings window opened during a clear can join the same result.
            if let Some(pending) = &mut self.pending_usage_clear {
                pending.replies.push(reply);
                continue;
            }
            self.usage_clear_generation = self.usage_clear_generation.wrapping_add(1);
            let generation = self.usage_clear_generation;
            let targets = self
                .state
                .worker_commands()
                .into_iter()
                .filter_map(|(provider, commands)| {
                    commands
                        .send(WorkerCommand::ClearUsageData(generation))
                        .is_ok()
                        .then_some(provider)
                })
                .collect::<Vec<_>>();
            // The wipe itself runs once, off this thread, after the barrier
            // completes (immediately when nobody can ack).
            if targets.is_empty() {
                spawn_usage_wipe(self.state.worker_events_tx.clone(), generation);
            }
            self.pending_usage_clear = Some(PendingUsageClear {
                generation,
                waiting_for: targets,
                replies: vec![reply],
            });
        }
    }

    fn drain_updates(&mut self) {
        let next = self.state.updates.snapshot();
        if next == self.update_phase {
            return;
        }
        self.update_phase = next;
        self.ui.update_version = match &self.update_phase {
            UpdatePhase::Available(update) => Some(update.version.clone()),
            _ => None,
        };
        self.sync_tray(&self.state.current_limits().for_display());
    }

    fn drain_streamdeck(&mut self) {
        while let Ok(command) = self.streamdeck_rx.try_recv() {
            match command {
                crate::surfaces::streamdeck::Command::RefreshData => {
                    self.state.refresh_all();
                }
                #[cfg(not(windows))]
                crate::surfaces::streamdeck::Command::RefreshAfterResume => {
                    for (_, commands) in self.state.worker_commands() {
                        let _ = commands.send(WorkerCommand::RefreshAutomatic);
                    }
                }
                // Panel widgets ask for one provider; unlike a key press this
                // never hides a popup that is already up.
                #[cfg(not(windows))]
                crate::surfaces::streamdeck::Command::ShowProvider { provider } => {
                    crate::ui::popup_window::request_view(PendingPopupView::Provider(provider));
                    crate::ui::popup_window::ensure_shown(Origin::PrimaryMonitor);
                }
                crate::surfaces::streamdeck::Command::OpenPopup { target } => {
                    let view = match target {
                        None => PendingPopupView::Home,
                        Some(crate::surfaces::streamdeck::PopupTarget::Provider(provider)) => {
                            PendingPopupView::Provider(provider)
                        }
                        Some(crate::surfaces::streamdeck::PopupTarget::Accounts(anchor)) => {
                            PendingPopupView::Accounts(anchor)
                        }
                    };
                    crate::ui::popup_window::toggle(Origin::PrimaryMonitor, Some(view));
                }
                crate::surfaces::streamdeck::Command::OpenCommandPaletteSettings => {
                    crate::ui::settings_window::open_command_palette();
                }
            }
        }
    }

    /// Linux has no in-process hotkey: the desktop runs
    /// `codex-minibar --toggle`, which the single-instance socket delivers
    /// (`platform::linux::instance`).
    #[cfg(not(windows))]
    fn pump_hotkey(&mut self) {}

    /// Keeps the popup shortcut registered as configured and toggles the
    /// popup when it is pressed, the same way a tray click does.
    #[cfg(windows)]
    fn pump_hotkey(&mut self) {
        // Settings releases the shortcut while it records a new one; the flag
        // cannot outlive the window that set it.
        let recording = crate::app::hotkey::is_suspended() && crate::ui::settings_window::is_open();
        if self
            .hotkey
            .sync(self.ui.settings.popup_hotkey.filter(|_| !recording))
        {
            crate::ui::settings_window::refresh_hotkey_status();
        }
        if crate::app::hotkey::take_pressed() && !recording {
            crate::ui::popup_window::toggle(Origin::Cursor, None);
        }
    }

    /// Clicks and menu choices from the taskbar widgets. Returns whether the
    /// app should exit.
    fn pump_taskbar_actions(&mut self) -> bool {
        for action in crate::surfaces::taskbar::take_actions() {
            match action {
                crate::surfaces::taskbar::Action::Open {
                    named_group,
                    provider,
                    anchor,
                    page,
                } => {
                    use crate::settings::TaskbarClick;
                    let view = match (provider, page) {
                        (Some(provider), TaskbarClick::Tab | TaskbarClick::Nearest)
                            if named_group =>
                        {
                            PendingPopupView::Accounts(provider)
                        }
                        (Some(provider), TaskbarClick::Nearest) => {
                            PendingPopupView::Nearest(provider)
                        }
                        (Some(provider), TaskbarClick::Tab) => PendingPopupView::Provider(provider),
                        _ => PendingPopupView::Home,
                    };
                    crate::ui::popup_window::toggle(
                        Origin::TaskbarWidget(anchor.0, anchor.1),
                        Some(view),
                    );
                }
                crate::surfaces::taskbar::Action::Edit(id) => {
                    show_settings_preview();
                    crate::ui::settings_window::open_taskbar_widget(id);
                }
                crate::surfaces::taskbar::Action::Settings => {
                    show_settings_preview();
                    crate::ui::settings_window::open_taskbar();
                }
                crate::surfaces::taskbar::Action::Hide => {
                    crate::settings::store::queue(|settings| {
                        settings.taskbar.enabled = false;
                    });
                }
                crate::surfaces::taskbar::Action::App(command) => {
                    if run_menu_command(command) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Tray clicks and menu choices, and outside-click/Escape dismissal.
    /// Returns whether the app should exit.
    #[cfg(windows)]
    fn pump_tray(&mut self) -> bool {
        use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};

        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click {
                id,
                position,
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
                && self.tray.contains(&id)
            {
                crate::ui::popup_window::toggle(
                    Origin::Tray(position.x as i32, position.y as i32),
                    None,
                );
            }
        }

        for command in self.tray.drain_menu_actions() {
            if run_menu_command(command) {
                return true;
            }
        }

        // Settings and the Home widget gallery are live editors for the popup:
        // clicks outside the capsule must not dismiss it while either is open.
        if crate::ui::popup_window::ui::gallery::is_open() {
            let _ = popup::clicked_outside();
            if !popup::is_closing() && popup::escape_pressed() {
                crate::ui::popup_window::send_command(
                    crate::ui::popup_window::PopupCommand::StopHomeEditing,
                );
            }
        } else if !crate::ui::settings_window::is_open()
            && !popup::is_closing()
            && (popup::clicked_outside() || popup::escape_pressed())
        {
            popup::hide();
        }
        false
    }

    /// Tray input arrives from the StatusNotifierItem threads. Outside clicks
    /// and Escape are handled by the popup window itself (focus loss and key
    /// events): Linux clients cannot observe global input on Wayland.
    #[cfg(not(windows))]
    fn pump_tray(&mut self) -> bool {
        use crate::surfaces::tray::TrayEvent;

        for event in self.tray.drain_events() {
            match event {
                TrayEvent::Activate(x, y) => {
                    if popup::just_dismissed_by_focus_loss()
                        && (!popup::is_visible() || popup::is_closing())
                    {
                        // The click that closed the popup by taking its focus.
                        continue;
                    }
                    let origin = if (x, y) == (0, 0) {
                        Origin::Cursor
                    } else {
                        Origin::Tray(x, y)
                    };
                    crate::ui::popup_window::toggle(origin, None);
                }
                TrayEvent::ShowPopup => {
                    crate::ui::popup_window::ensure_shown(Origin::Cursor);
                }
                TrayEvent::Menu(command) => {
                    if run_menu_command(command) {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn handle_event(&mut self, event: AppEvent) {
        match event {
            AppEvent::ForcedResetsUpdated(snapshot) => {
                self.forced_reset_notified_ids.extend(snapshot.notified_ids);
                let notifications = &self.ui.settings.notifications;
                self.state
                    .replace_forced_resets(if notifications.forced_reset_feed_enabled {
                        snapshot.resets.clone()
                    } else {
                        Vec::new()
                    });
                notify_new_forced_reset_info(
                    &snapshot.resets,
                    &mut self.forced_reset_notified_ids,
                    notifications,
                    &self.state,
                );
            }
            AppEvent::ProviderStatusUpdated(snapshot) => {
                self.incident_notified_ids.extend(snapshot.notified_ids);
                let notifications = &self.ui.settings.notifications;
                let statuses = if notifications.provider_status_enabled {
                    snapshot.statuses
                } else {
                    Vec::new()
                };
                notify_new_provider_incidents(
                    &statuses,
                    &mut self.incident_notified_ids,
                    notifications,
                    &self.state,
                );
                self.state.replace_provider_statuses(statuses);
            }
            AppEvent::QuotaImported {
                provider,
                revision,
                result,
            } => {
                self.importing_quota.remove(&provider);
                if provider_worker_event_is_current(&self.ui, provider, revision)
                    && let Some(import) = result
                {
                    self.state.merge_quota_history(provider, import);
                }
            }
            AppEvent::UsageClearFinished(generation, error) => {
                let Some(pending) = self
                    .pending_usage_clear
                    .take_if(|pending| pending.generation == generation)
                else {
                    return;
                };
                if let Some(error) = &error {
                    self.ui.set_popup_error(crate::i18n::format(
                        "could-not-clear-usage-data-error",
                        &[("error", error.clone())],
                    ));
                    self.ui_changed = true;
                } else {
                    self.state.clear_usage_snapshot();
                }
                for (_, commands) in self.state.worker_commands() {
                    let _ = commands.send(WorkerCommand::ResumeUsageRefresh(generation));
                }
                let result = error.map_or(Ok(()), Err);
                for reply in pending.replies {
                    let _ = reply.send(result.clone());
                }
            }
            AppEvent::Provider(ProviderEvent {
                provider,
                revision,
                event,
            }) => self.handle_provider_event(provider, revision, event),
        }
    }

    fn handle_provider_event(&mut self, provider: ProviderId, revision: u64, event: WorkerEvent) {
        // The clear-barrier ack carries a clear generation instead of a
        // credential revision, so it is never stale.
        if !matches!(event, WorkerEvent::UsageDataCleared(_))
            && !provider_worker_event_is_current(&self.ui, provider, revision)
        {
            return;
        }
        let name = provider.display_name();
        match event {
            WorkerEvent::RequestStarted(kind) => self.ui.request_started(provider, kind),
            WorkerEvent::RequestFinished(kind) => self.ui.request_finished(provider, kind),
            WorkerEvent::LimitsUpdated(limits) => self.limits_updated(provider, limits),
            WorkerEvent::UsageUpdated(usage) => {
                if provider == ProviderId::primary(ProviderKind::Codex)
                    && usage
                        .account_id
                        .as_deref()
                        .is_some_and(|id| id != crate::store::codex_accounts::current_id())
                {
                    return;
                }
                crate::platform::logger::info(format!(
                    "{name} usage received: today={} tokens, history={} tokens",
                    usage.today.total_tokens(),
                    usage.history.total_tokens()
                ));
                let usage_error = self
                    .ui
                    .settings
                    .usage_stats_collection_enabled(provider)
                    .then(|| usage_error_message(&usage))
                    .flatten();
                self.state.replace_usage(provider, usage);
                match usage_error {
                    Some(error) => self.ui.set_usage_error(provider, error),
                    None => self.ui.clear_usage_error(provider),
                }
            }
            WorkerEvent::UsageLoadedFromCache(usage) => {
                crate::platform::logger::info(format!(
                    "{name} usage cache loaded: today={} tokens, history={} tokens",
                    usage.today.total_tokens(),
                    usage.history.total_tokens()
                ));
                // Cached account.error values are historical diagnostics, not
                // proof that the provider is failing now.
                self.state.replace_usage(provider, usage);
            }
            WorkerEvent::UsageRefreshFailed(error) => {
                if !self.ui.settings.usage_stats_collection_enabled(provider) {
                    return;
                }
                crate::platform::logger::info(format!("{name} usage refresh failed: {error}"));
                // Usage/analytics failures use the same provider-scoped
                // presentation as quota failures. The state keeps the source
                // separate so a successful quota poll does not clear an
                // active analytics error.
                self.ui.set_usage_error(provider, error);
            }
            WorkerEvent::UsageDataCleared(generation) => {
                let completed = self.pending_usage_clear.as_mut().is_some_and(|pending| {
                    if pending.generation != generation {
                        return false;
                    }
                    let waiting = &mut pending.waiting_for;
                    let before = waiting.len();
                    waiting.retain(|pending_provider| *pending_provider != provider);
                    before != waiting.len() && waiting.is_empty()
                });
                if completed {
                    // All targeted workers have acknowledged. Wipe the store
                    // off-thread, then clear the UI snapshot on success.
                    spawn_usage_wipe(self.state.worker_events_tx.clone(), generation);
                }
                return;
            }
            WorkerEvent::ActivationStarted(pool) => {
                crate::platform::logger::info(format!(
                    "{} activation started",
                    activation_provider_label(provider, pool)
                ));
                return;
            }
            WorkerEvent::ActivationSucceeded(pool) => {
                let label = activation_provider_label(provider, pool);
                crate::platform::logger::info(format!("{label} activation succeeded"));
                self.ui.last_activation = crate::i18n::format(
                    "succeeded-at",
                    &[("v0", label), ("v1", format_activation_at(Utc::now()))],
                );
                let settings = &self.ui.settings;
                let combine_activation_notification =
                    crate::providers::automatic_activation_for(provider, pool, settings)
                        && settings.notifications.limits_changed
                        && settings.notifications.activation_success;
                if combine_activation_notification {
                    self.pending_auto_activation_successes
                        .insert((provider, pool));
                } else if settings.notifications.activation_success {
                    notifications::show_activation_succeeded(provider, pool, None);
                }
            }
            WorkerEvent::ActivationFailed(pool, error) => {
                self.pending_auto_activation_successes
                    .remove(&(provider, pool));
                let label = activation_provider_label(provider, pool);
                crate::platform::logger::info(format!("{label} activation failed: {error}"));
                self.ui.last_activation = crate::i18n::format(
                    "failed-at-error",
                    &[
                        ("v0", label.clone()),
                        ("v1", format_activation_at(Utc::now())),
                        ("error", error.to_string()),
                    ],
                );
                if self.ui.settings.notifications.activation_failure {
                    notifications::show_error(&label, &self.ui.last_activation);
                }
            }
            WorkerEvent::PollFailed(error) => {
                crate::platform::logger::info(format!("{name} polling failed: {error}"));
                self.ui.set_provider_error(provider, error);
            }
        }
        self.ui_changed = true;
    }

    fn limits_updated(&mut self, provider: ProviderId, limits: RateLimits) {
        crate::platform::logger::info(format!(
            "{} limits received: session used={:?}%, reset={:?}; weekly used={:?}%, reset={:?}",
            provider.display_name(),
            limits.primary.used_percent,
            limits.primary.resets_at,
            limits.secondary.used_percent,
            limits.secondary.resets_at,
        ));
        warn_login_expiry(provider, &limits);
        let mut limits = limits;
        self.state.prepare_reset_limits(provider, &mut limits);
        // The running reader still has the names it started with.
        if let Some(instance) = self.ui.settings.instance(provider) {
            instance.apply_local_names(&mut limits);
        }
        self.state.replace_limits(provider, limits);
        // The tray repaint in this pass's flush reports its own failure.
        self.ui.error = None;
        self.ui.clear_provider_error(provider);
        let limits = self.state.current_provider_limits(provider);
        let limits = &limits;
        self.record_discovered_bricks(provider, limits);
        if !self.importing_quota.contains(&provider)
            && let Some(instance) = self.ui.settings.instance(provider)
            && crate::quota::history::backfill::start(
                instance,
                &self.ui.settings.instances,
                limits,
                self.state.worker_events_tx.clone(),
            )
        {
            self.importing_quota.insert(provider);
        }
        let defer_primary = self
            .pending_auto_activation_successes
            .remove(&(provider, ActivationPool::Primary));
        let defer_secondary = self
            .pending_auto_activation_successes
            .remove(&(provider, ActivationPool::Secondary));
        let revision = self.ui.credentials_revision(provider);
        if self
            .notified_revisions
            .insert(provider.id().to_owned(), revision)
            != Some(revision)
        {
            self.limit_notifications.remove(provider.id());
        }
        let settings = &self.ui.settings.notifications;
        let tracker = self
            .limit_notifications
            .entry(provider.id().to_owned())
            .or_default()
            .named(provider.qualified_name());
        if defer_primary || defer_secondary {
            let result = tracker.observe_with_deferred_resets(
                limits,
                settings,
                provider,
                defer_primary,
                defer_secondary,
            );
            for (deferred, pool, did_reset) in [
                (defer_primary, ActivationPool::Primary, result.primary_reset),
                (
                    defer_secondary,
                    ActivationPool::Secondary,
                    result.secondary_reset,
                ),
            ] {
                // Activating the other pool can replace the snapshot again.
                if deferred
                    && (provider.kind() != ProviderKind::Antigravity
                        || limits.antigravity_session_available(pool))
                {
                    if did_reset {
                        notifications::show_activation_succeeded_after_reset(
                            provider, pool, limits,
                        );
                    } else if settings.activation_success {
                        notifications::show_activation_succeeded(provider, pool, Some(limits));
                    }
                }
            }
        } else {
            tracker.observe(limits, settings, provider);
        }
        if provider == ProviderId::primary(ProviderKind::Codex) {
            self.ui.last_activation = format_last_activation(limits, self.state.last_activation_at);
        }
    }

    fn record_discovered_bricks(&mut self, provider: ProviderId, limits: &RateLimits) {
        for brick_id in undiscovered_provider_bricks(
            &self.ui.settings.popup_visibility,
            provider.kind(),
            limits,
        ) {
            if !self.pending_discovered_bricks.contains(&brick_id) {
                self.pending_discovered_bricks.push(brick_id);
            }
        }
    }

    /// Returns staged bricks to persist when `ui.settings` is current and
    /// either staged bricks or `limits` contain entries missing from
    /// `popup_visibility`. Defers while a newer `Settings` commit is waiting so
    /// we never write a patch against a stale snapshot and overwrite a user's
    /// manual visibility choice; `apply_settings` marks `Changes::LIMITS` so
    /// the next flush absorbs them against the fresh snapshot.
    fn take_bricks_to_absorb(&mut self, limits: &ProviderLimits) -> Option<Vec<String>> {
        if self.has_pending_settings() {
            return None;
        }
        let pending_bricks = std::mem::take(&mut self.pending_discovered_bricks);
        let visibility = &self.ui.settings.popup_visibility;
        let has_new_pending = pending_bricks
            .iter()
            .any(|brick_id| !visibility.bricks.contains_key(brick_id));
        (has_new_pending || has_undiscovered_bricks(visibility, limits)).then_some(pending_bricks)
    }
}

/// Settings opened from the tray menu or a widget keep the popup up as a
/// live preview, like Settings opened from the popup's footer.
fn show_settings_preview() {
    crate::ui::popup_window::ensure_shown(Origin::Cursor);
}

/// The app's own menu commands, from a tray icon or a taskbar widget.
/// Returns whether the app should exit.
fn run_menu_command(command: MenuCommand) -> bool {
    match command {
        MenuCommand::Update => {
            // Failures are reported on the update card.
            thread::spawn(|| {
                let _ = crate::update::apply_pending_update();
            });
        }
        MenuCommand::Settings => {
            show_settings_preview();
            crate::ui::settings_window::open();
        }
        MenuCommand::Exit => return true,
    }
    false
}

/// Runs the single usage-data wipe on a dedicated thread so the bridge never
/// blocks on the store mutex, then reports back through the worker event
/// channel so the bridge can surface errors and resume the workers.
fn spawn_usage_wipe(events: Sender<AppEvent>, generation: u64) {
    let fallback = events.clone();
    let spawned = thread::Builder::new()
        .name("usage-wipe".into())
        .spawn(move || {
            let error = crate::store::with_store(|store| store.clear_usage_data())
                .err()
                .map(|error| format!("{error:#}"));
            let _ = events.send(AppEvent::UsageClearFinished(generation, error));
        });
    if let Err(error) = spawned {
        let _ = fallback.send(AppEvent::UsageClearFinished(
            generation,
            Some(error.to_string()),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(kind: ProviderKind) -> ProviderId {
        ProviderId::primary(kind)
    }

    fn idle_state() -> AppState {
        let (worker_events_tx, worker_events_rx) = std::sync::mpsc::channel();
        let (usage_actions_tx, usage_actions_rx) = std::sync::mpsc::channel();
        AppState {
            settings: Settings::default(),
            limits: Mutex::new(ProviderLimits::default()),
            forced_resets: Mutex::new(Vec::new()),
            provider_statuses: Mutex::new(Vec::new()),
            changes: Default::default(),
            commands: Mutex::new(HashMap::new()),
            workers: Mutex::new(HashMap::new()),
            worker_events_rx: Mutex::new(Some(worker_events_rx)),
            worker_events_tx,
            reset_feed_worker: Mutex::new(None),
            provider_status_worker: Mutex::new(None),
            activation_path: std::path::PathBuf::new(),
            startup_provider_errors: Vec::new(),
            last_activation_at: None,
            settings_rx: Mutex::new(None),
            usage_actions_rx: Mutex::new(Some(usage_actions_rx)),
            usage_actions_tx,
            updates: crate::update::UpdateController::new(),
        }
    }

    #[test]
    fn changes_marked_within_a_tick_fan_out_once() {
        let state = idle_state();
        let mut ui = UiState::initial(&state);

        // A settings commit resets a provider and then marks the widgets.
        state.mark(Changes::LIMITS);
        state.mark(Changes::LIMITS);
        assert_eq!(
            FanOut::plan(state.take_changes(), &mut ui, false),
            FanOut {
                sync_limits: true,
                publish: true,
            }
        );
        assert_eq!(ui.usage_revision, 0);
        assert_eq!(
            FanOut::plan(state.take_changes(), &mut ui, false),
            FanOut {
                sync_limits: false,
                publish: false,
            }
        );

        state.replace_usage(id(ProviderKind::Codex), Default::default());
        assert_eq!(
            FanOut::plan(state.take_changes(), &mut ui, false),
            FanOut {
                sync_limits: false,
                publish: true,
            }
        );
        assert_eq!(ui.usage_revision, 1);

        assert_eq!(
            FanOut::plan(state.take_changes(), &mut ui, true),
            FanOut {
                sync_limits: false,
                publish: true,
            }
        );
        assert_eq!(ui.usage_revision, 1);
    }

    #[test]
    fn credential_worker_events_are_accepted_only_for_the_current_revision() {
        let mut settings = Settings::default();
        for instance in &mut settings.instances {
            instance.enabled = true;
        }
        settings
            .instance_mut(id(ProviderKind::OpenRouter))
            .unwrap()
            .credentials_revision = 7;
        settings
            .instance_mut(id(ProviderKind::Claude))
            .unwrap()
            .credentials_revision = 3;
        let work = settings.add_instance(ProviderInstance::new(ProviderKind::Claude, "Work"));
        let ui = UiState::new(settings.clone());

        let current =
            |provider, revision| provider_worker_event_is_current(&ui, provider, revision);
        assert!(current(id(ProviderKind::OpenRouter), 7));
        assert!(!current(id(ProviderKind::OpenRouter), 6));
        assert!(current(id(ProviderKind::Claude), 3));
        assert!(!current(id(ProviderKind::Claude), 2));
        // Another instance of the same driver has its own revision.
        assert!(current(work, 0));
        assert!(!current(work, 3));
        assert!(current(id(ProviderKind::OpenCodeZen), 0));
        // Disabled and removed instances drop queued output.
        let mut disabled = settings.clone();
        disabled.set_enabled(id(ProviderKind::Codex), false);
        let ui = UiState::new(disabled);
        assert!(!provider_worker_event_is_current(
            &ui,
            id(ProviderKind::Codex),
            0
        ));
        assert!(!provider_worker_event_is_current(
            &ui,
            ProviderId::new(ProviderKind::Claude, "claude-removed"),
            0
        ));
    }

    #[test]
    fn nested_usage_errors_are_promoted_to_provider_error_state() {
        let mut statistics = crate::usage::UsageStatistics::default();
        statistics.accounts.insert(
            "account".into(),
            crate::usage::UsageStatistics {
                error: Some("analytics request failed".into()),
                ..Default::default()
            },
        );

        assert_eq!(
            usage_error_message(&statistics).as_deref(),
            Some("analytics request failed")
        );
    }

    #[test]
    fn only_read_relevant_changes_restart_an_instance_worker() {
        let before = crate::ui::popup_window::tests::instance_fixture().instances;
        let mut after = before.clone();
        for instance in after.iter_mut().chain(&mut before.clone()) {
            instance.enabled = true;
        }
        let before = after.clone();
        let work = after
            .iter_mut()
            .find(|instance| instance.id == "claude-work")
            .unwrap();
        work.name = "Renamed".into();
        work.badge = "RN".into();
        work.show_on_home = false;
        assert!(instances_needing_restart(&before, &after).is_empty());
        let work = after
            .iter_mut()
            .find(|instance| instance.id == "claude-work")
            .unwrap();
        work.binary_path = Some("C:/tools".into());
        assert_eq!(
            instances_needing_restart(&before, &after),
            vec![ProviderId::new(ProviderKind::Claude, "claude-work")]
        );
        let codex = after
            .iter_mut()
            .find(|instance| instance.id == "codex")
            .unwrap();
        codex.credentials_revision += 1;
        assert_eq!(instances_needing_restart(&before, &after).len(), 2);
    }

    fn test_bridge(
        settings: Settings,
    ) -> (Arc<AppState>, Bridge, Sender<Settings>, Sender<AppEvent>) {
        let (worker_events_tx, worker_events_rx) = std::sync::mpsc::channel();
        let (usage_actions_tx, usage_actions_rx) = std::sync::mpsc::channel();
        let (settings_tx, settings_rx) = std::sync::mpsc::channel();
        let (_, streamdeck_rx) = std::sync::mpsc::channel();
        let state = Arc::new(AppState {
            settings: settings.clone(),
            limits: Mutex::new(ProviderLimits::default()),
            forced_resets: Mutex::new(Vec::new()),
            provider_statuses: Mutex::new(Vec::new()),
            changes: Default::default(),
            commands: Mutex::new(HashMap::new()),
            workers: Mutex::new(HashMap::new()),
            worker_events_rx: Mutex::new(Some(worker_events_rx)),
            worker_events_tx: worker_events_tx.clone(),
            reset_feed_worker: Mutex::new(None),
            provider_status_worker: Mutex::new(None),
            activation_path: std::path::PathBuf::new(),
            startup_provider_errors: Vec::new(),
            last_activation_at: None,
            settings_rx: Mutex::new(Some(settings_rx)),
            usage_actions_rx: Mutex::new(Some(usage_actions_rx)),
            usage_actions_tx,
            updates: crate::update::UpdateController::new(),
        });
        let ui = UiState::initial(&state);
        let bridge = Bridge {
            streamdeck_rx,
            tray: TrayManager::new(),
            #[cfg(windows)]
            hotkey: crate::app::hotkey::Registration::default(),
            widgets: visible_widgets(&ui.settings),
            update_phase: state.updates.snapshot(),
            events: state.take_worker_events(),
            made_progress: false,
            settings_rx: take(&state.settings_rx),
            pending_settings: None,
            pending_discovered_bricks: Vec::new(),
            usage_actions_rx: take(&state.usage_actions_rx),
            auto_reset: AutoReset::new(),
            limit_notifications: HashMap::new(),
            notified_revisions: HashMap::new(),
            pending_auto_activation_successes: HashSet::new(),
            importing_quota: HashSet::new(),
            forced_reset_notified_ids: HashSet::new(),
            incident_notified_ids: HashSet::new(),
            usage_clear_generation: 0,
            pending_usage_clear: None,
            currency_generation: crate::format::currency::generation(),
            ui,
            ui_changed: false,
            state: Arc::clone(&state),
        };
        (state, bridge, settings_tx, worker_events_tx)
    }

    #[test]
    fn worker_event_batch_coalesces_available_events_in_fifo_order() {
        use crate::providers::worker::RequestKind;
        use crate::usage::UsageStatistics;

        let mut settings = Settings::default();
        let codex = id(ProviderKind::Codex);
        let claude = id(ProviderKind::Claude);
        settings.set_enabled(codex, true);
        settings.set_enabled(claude, true);
        let (state, mut bridge, _settings_tx, tx) = test_bridge(settings);

        let mut usage_v1 = UsageStatistics::default();
        usage_v1.today.input_tokens = 1_000;
        let mut usage_v2 = UsageStatistics::default();
        usage_v2.today.input_tokens = 5_000;

        tx.send(AppEvent::Provider(ProviderEvent {
            provider: codex,
            revision: 0,
            event: WorkerEvent::RequestStarted(RequestKind::Limits),
        }))
        .unwrap();
        tx.send(AppEvent::Provider(ProviderEvent {
            provider: claude,
            revision: 0,
            event: WorkerEvent::PollFailed("timeout".into()),
        }))
        .unwrap();
        tx.send(AppEvent::Provider(ProviderEvent {
            provider: claude,
            revision: 0,
            event: WorkerEvent::UsageUpdated(usage_v1),
        }))
        .unwrap();
        tx.send(AppEvent::Provider(ProviderEvent {
            provider: claude,
            revision: 0,
            event: WorkerEvent::UsageUpdated(usage_v2.clone()),
        }))
        .unwrap();
        tx.send(AppEvent::Provider(ProviderEvent {
            provider: codex,
            revision: 0,
            event: WorkerEvent::RequestFinished(RequestKind::Limits),
        }))
        .unwrap();

        let first = bridge.try_next_event().unwrap();
        let handled = bridge.drain_event_batch(first, MAX_EVENT_BATCH, MAX_EVENT_BATCH_DURATION);
        assert_eq!(handled, 5);
        assert!(bridge.try_next_event().is_none());

        // Strict FIFO: later UsageUpdated wins, RequestStarted+Finished balanced,
        // Claude's error preserved, and a single FanOut flushes the whole batch.
        assert_eq!(
            state
                .current_provider_limits(claude)
                .usage
                .today
                .input_tokens,
            usage_v2.today.input_tokens
        );
        assert!(bridge.ui.active_requests.is_empty());
        assert!(!bridge.ui.refreshing);
        assert!(bridge.ui.provider_errors.contains_key(&claude));
        assert_eq!(
            FanOut::plan(state.take_changes(), &mut bridge.ui, bridge.ui_changed),
            FanOut {
                sync_limits: false,
                publish: true,
            }
        );
        assert_eq!(bridge.ui.usage_revision, 1);
    }

    #[test]
    fn worker_event_batch_respects_count_cap_and_time_budget() {
        use crate::providers::worker::RequestKind;

        let mut settings = Settings::default();
        let codex = id(ProviderKind::Codex);
        settings.set_enabled(codex, true);
        let (_state, mut bridge, _settings_tx, tx) = test_bridge(settings);

        for _ in 0..10 {
            tx.send(AppEvent::Provider(ProviderEvent {
                provider: codex,
                revision: 0,
                event: WorkerEvent::RequestStarted(RequestKind::Limits),
            }))
            .unwrap();
        }

        // Count cap stops early so tick() can interleave under continuous load.
        let first = bridge.try_next_event().unwrap();
        assert_eq!(
            bridge.drain_event_batch(first, 4, Duration::from_secs(1)),
            4
        );
        assert_eq!(bridge.ui.active_requests.len(), 4);

        // Zero duration budget processes the first event and immediately yields.
        let second = bridge.try_next_event().unwrap();
        assert_eq!(bridge.drain_event_batch(second, 64, Duration::ZERO), 1);
        assert_eq!(bridge.ui.active_requests.len(), 5);

        // Remaining 5 events drain cleanly on the next batch.
        let third = bridge.try_next_event().unwrap();
        assert_eq!(
            bridge.drain_event_batch(third, MAX_EVENT_BATCH, MAX_EVENT_BATCH_DURATION),
            5
        );
        assert_eq!(bridge.ui.active_requests.len(), 10);
    }

    #[test]
    fn worker_event_batch_yields_immediately_when_settings_commit_arrives() {
        use crate::providers::worker::RequestKind;

        let mut settings = Settings::default();
        let codex = id(ProviderKind::Codex);
        let claude = id(ProviderKind::Claude);
        settings.set_enabled(codex, true);
        settings.set_enabled(claude, true);
        let (_state, mut bridge, settings_tx, tx) = test_bridge(settings.clone());

        tx.send(AppEvent::Provider(ProviderEvent {
            provider: codex,
            revision: 0,
            event: WorkerEvent::RequestStarted(RequestKind::Limits),
        }))
        .unwrap();
        tx.send(AppEvent::Provider(ProviderEvent {
            provider: claude,
            revision: 0,
            event: WorkerEvent::PollFailed("stale error from disabled provider".into()),
        }))
        .unwrap();

        // A settings commit disabling Claude is waiting on settings_rx.
        let mut updated = settings;
        updated.set_enabled(claude, false);
        settings_tx.send(updated).unwrap();

        // Batch stops right after the first event and stages pending_settings
        // before touching Claude's queued event.
        let first = bridge.try_next_event().unwrap();
        assert_eq!(
            bridge.drain_event_batch(first, MAX_EVENT_BATCH, MAX_EVENT_BATCH_DURATION),
            1
        );
        assert!(bridge.pending_settings.is_some());
        assert!(!bridge.ui.provider_errors.contains_key(&claude));

        // Applying the staged settings disables Claude; the next batch then
        // rejects Claude's stale queued event cleanly.
        let staged = bridge.pending_settings.take().unwrap();
        bridge.ui.set_settings(staged);
        let next = bridge.try_next_event().unwrap();
        assert_eq!(
            bridge.drain_event_batch(next, MAX_EVENT_BATCH, MAX_EVENT_BATCH_DURATION),
            1
        );
        assert!(!bridge.ui.provider_errors.contains_key(&claude));
    }

    #[test]
    fn worker_event_batch_stops_at_semantic_barriers() {
        use crate::providers::status::{ProviderStatus, ProviderStatusSnapshot};
        use crate::providers::worker::RequestKind;
        use crate::quota::reset_feed::ResetFeedSnapshot;

        let mut settings = Settings::default();
        let codex = id(ProviderKind::Codex);
        settings.set_enabled(codex, true);
        settings.notifications.provider_status_enabled = true;
        settings.notifications.provider_status_notifications = false;
        settings.notifications.forced_reset_feed_enabled = true;
        settings.notifications.forced_reset_notifications = false;
        settings.notifications.activation_failure = false;
        let (state, mut bridge, _settings_tx, tx) = test_bridge(settings);

        // 1. Two status updates must not overwrite each other before a flush.
        let status_1 = ProviderStatusSnapshot {
            statuses: vec![ProviderStatus {
                kind: ProviderKind::Codex,
                page_url: "",
                incidents: Vec::new(),
            }],
            notified_ids: Vec::new(),
        };
        let status_2 = ProviderStatusSnapshot {
            statuses: Vec::new(),
            notified_ids: Vec::new(),
        };
        tx.send(AppEvent::ProviderStatusUpdated(status_1)).unwrap();
        tx.send(AppEvent::ProviderStatusUpdated(status_2)).unwrap();
        let first = bridge.try_next_event().unwrap();
        assert_eq!(
            bridge.drain_event_batch(first, MAX_EVENT_BATCH, MAX_EVENT_BATCH_DURATION),
            1
        );
        assert_eq!(state.current_provider_statuses().len(), 1);
        let second = bridge.try_next_event().unwrap();
        assert_eq!(
            bridge.drain_event_batch(second, MAX_EVENT_BATCH, MAX_EVENT_BATCH_DURATION),
            1
        );
        assert!(state.current_provider_statuses().is_empty());

        // 2. ForcedResetsUpdated ends the batch.
        tx.send(AppEvent::ForcedResetsUpdated(ResetFeedSnapshot {
            resets: Vec::new(),
            notified_ids: Vec::new(),
        }))
        .unwrap();
        tx.send(AppEvent::Provider(ProviderEvent {
            provider: codex,
            revision: 0,
            event: WorkerEvent::RequestStarted(RequestKind::Limits),
        }))
        .unwrap();
        let first = bridge.try_next_event().unwrap();
        assert_eq!(
            bridge.drain_event_batch(first, MAX_EVENT_BATCH, MAX_EVENT_BATCH_DURATION),
            1
        );
        assert!(bridge.ui.active_requests.is_empty());
        let _ = bridge.try_next_event();

        // 3. UsageClearFinished ends the batch so popup error flushes before any
        // subsequent LimitsUpdated can clear `self.ui.error`.
        let (reply_tx, mut reply_rx) = futures::channel::oneshot::channel();
        bridge.pending_usage_clear = Some(PendingUsageClear {
            generation: 7,
            waiting_for: Vec::new(),
            replies: vec![reply_tx],
        });
        tx.send(AppEvent::UsageClearFinished(7, Some("disk full".into())))
            .unwrap();
        tx.send(AppEvent::Provider(ProviderEvent {
            provider: codex,
            revision: 0,
            event: WorkerEvent::RequestStarted(RequestKind::Limits),
        }))
        .unwrap();
        let first = bridge.try_next_event().unwrap();
        assert_eq!(
            bridge.drain_event_batch(first, MAX_EVENT_BATCH, MAX_EVENT_BATCH_DURATION),
            1
        );
        assert!(bridge.ui.error.is_some());
        assert_eq!(
            reply_rx.try_recv().unwrap(),
            Some(Err("disk full".to_string()))
        );
        let _ = bridge.try_next_event();

        // 4. ActivationFailed ends the batch so failure text flushes before any
        // subsequent Codex LimitsUpdated overwrites `last_activation`.
        tx.send(AppEvent::Provider(ProviderEvent {
            provider: codex,
            revision: 0,
            event: WorkerEvent::ActivationFailed(ActivationPool::Primary, "boom".into()),
        }))
        .unwrap();
        tx.send(AppEvent::Provider(ProviderEvent {
            provider: codex,
            revision: 0,
            event: WorkerEvent::RequestStarted(RequestKind::Limits),
        }))
        .unwrap();
        let first = bridge.try_next_event().unwrap();
        assert_eq!(
            bridge.drain_event_batch(first, MAX_EVENT_BATCH, MAX_EVENT_BATCH_DURATION),
            1
        );
        assert!(bridge.ui.last_activation.contains("boom"));
        assert!(bridge.ui.active_requests.is_empty());
    }

    #[test]
    fn worker_event_batch_handles_channel_disconnect_mid_burst() {
        use crate::providers::worker::RequestKind;

        let mut settings = Settings::default();
        let codex = id(ProviderKind::Codex);
        settings.set_enabled(codex, true);
        let (state, mut bridge, _settings_tx, tx) = test_bridge(settings);

        for _ in 0..3 {
            tx.send(AppEvent::Provider(ProviderEvent {
                provider: codex,
                revision: 0,
                event: WorkerEvent::RequestStarted(RequestKind::Limits),
            }))
            .unwrap();
        }
        drop(tx);
        // State still holds a clone of worker_events_tx; replace events with a
        // dedicated disconnected channel to exercise TryRecvError::Disconnected.
        let (isolated_tx, isolated_rx) = std::sync::mpsc::channel();
        for _ in 0..3 {
            isolated_tx
                .send(AppEvent::Provider(ProviderEvent {
                    provider: codex,
                    revision: 0,
                    event: WorkerEvent::RequestStarted(RequestKind::Limits),
                }))
                .unwrap();
        }
        drop(isolated_tx);
        bridge.events = Some(isolated_rx);
        let _ = state;

        let first = bridge.try_next_event().unwrap();
        let handled = bridge.drain_event_batch(first, MAX_EVENT_BATCH, MAX_EVENT_BATCH_DURATION);
        assert_eq!(handled, 3);
        assert!(bridge.events.is_none());
        assert_eq!(bridge.ui.active_requests.len(), 3);
    }

    #[test]
    fn undiscovered_provider_bricks_detects_only_missing_additional_limits() {
        use crate::quota::limits::{AdditionalLimit, LimitWindow};
        use crate::settings::PopupVisibility;

        let mut visibility = PopupVisibility::build_defaults();
        let codex = id(ProviderKind::Codex);
        let mut limits = RateLimits::default();
        limits.additional_limits.push(AdditionalLimit {
            id: "custom-model-pool".into(),
            title: "Custom Model Pool".into(),
            window: LimitWindow::default(),
        });

        let missing = undiscovered_provider_bricks(&visibility, codex.kind(), &limits);
        assert_eq!(missing.len(), 1);
        let mut all_limits = ProviderLimits::default();
        *all_limits.get_mut(codex) = limits.clone();
        assert!(has_undiscovered_bricks(&visibility, &all_limits));

        visibility.set_brick(missing[0].clone(), true, true);
        assert!(undiscovered_provider_bricks(&visibility, codex.kind(), &limits).is_empty());
        assert!(!has_undiscovered_bricks(&visibility, &all_limits));
    }

    #[test]
    fn worker_event_batch_stops_on_activation_succeeded_before_subsequent_events() {
        use crate::providers::worker::RequestKind;

        let mut settings = Settings::default();
        let codex = id(ProviderKind::Codex);
        let claude = id(ProviderKind::Claude);
        settings.set_enabled(codex, true);
        settings.set_enabled(claude, true);
        settings.notifications.activation_success = false;
        let (_state, mut bridge, _settings_tx, tx) = test_bridge(settings.clone());

        // Non-combined activation success must flush before a later event
        // (e.g. Codex LimitsUpdated) can overwrite `ui.last_activation`.
        tx.send(AppEvent::Provider(ProviderEvent {
            provider: claude,
            revision: 0,
            event: WorkerEvent::ActivationSucceeded(ActivationPool::Primary),
        }))
        .unwrap();
        tx.send(AppEvent::Provider(ProviderEvent {
            provider: codex,
            revision: 0,
            event: WorkerEvent::RequestStarted(RequestKind::Limits),
        }))
        .unwrap();
        let first = bridge.try_next_event().unwrap();
        assert_eq!(
            bridge.drain_event_batch(first, MAX_EVENT_BATCH, MAX_EVENT_BATCH_DURATION),
            1
        );
        assert!(bridge.ui.last_activation.contains("Claude"));
        assert!(bridge.ui.active_requests.is_empty());
        let _ = bridge.try_next_event();

        // Combined automatic activation drains ActivationStarted +
        // ActivationSucceeded, stops at the barrier, and keeps
        // pending_auto_activation_successes armed for the next batch's
        // LimitsUpdated so the combined reset+activation toast still fires.
        let mut auto_settings = settings;
        auto_settings.instance_mut(codex).unwrap().auto_activation = true;
        auto_settings.notifications.limits_changed = true;
        auto_settings.notifications.activation_success = true;
        bridge.ui.set_settings(auto_settings);
        tx.send(AppEvent::Provider(ProviderEvent {
            provider: codex,
            revision: 0,
            event: WorkerEvent::ActivationStarted(ActivationPool::Primary),
        }))
        .unwrap();
        tx.send(AppEvent::Provider(ProviderEvent {
            provider: codex,
            revision: 0,
            event: WorkerEvent::ActivationSucceeded(ActivationPool::Primary),
        }))
        .unwrap();
        tx.send(AppEvent::Provider(ProviderEvent {
            provider: codex,
            revision: 0,
            event: WorkerEvent::RequestStarted(RequestKind::Limits),
        }))
        .unwrap();
        let first = bridge.try_next_event().unwrap();
        assert_eq!(
            bridge.drain_event_batch(first, MAX_EVENT_BATCH, MAX_EVENT_BATCH_DURATION),
            2
        );
        assert!(
            bridge
                .pending_auto_activation_successes
                .contains(&(codex, ActivationPool::Primary))
        );
        assert!(bridge.ui.active_requests.is_empty());
    }

    #[test]
    fn discovered_bricks_stage_in_fifo_order_and_preserve_mid_batch_manual_visibility() {
        use crate::quota::limits::{AdditionalLimit, LimitWindow};
        use crate::settings::PopupSurfaceVisibility;

        let mut settings = Settings::default();
        let codex = id(ProviderKind::Codex);
        let claude = id(ProviderKind::Claude);
        settings.set_enabled(codex, true);
        settings.set_enabled(claude, true);
        let (_state, mut bridge, settings_tx, _tx) = test_bridge(settings.clone());

        let mut codex_v1 = RateLimits::default();
        codex_v1.additional_limits.push(AdditionalLimit {
            id: "pool-a".into(),
            title: "Pool A".into(),
            window: LimitWindow::default(),
        });
        let codex_v2 = RateLimits::default();
        let mut claude_v1 = RateLimits::default();
        claude_v1.additional_limits.push(AdditionalLimit {
            id: "pool-b".into(),
            title: "Pool B".into(),
            window: LimitWindow::default(),
        });

        let brick_a = undiscovered_provider_bricks(
            &bridge.ui.settings.popup_visibility,
            codex.kind(),
            &codex_v1,
        )[0]
        .clone();
        let brick_b = undiscovered_provider_bricks(
            &bridge.ui.settings.popup_visibility,
            claude.kind(),
            &claude_v1,
        )[0]
        .clone();

        // Stage across multiple snapshots in one batch, including an overwrite
        // that drops `pool-a` and a duplicate discovery.
        bridge.record_discovered_bricks(codex, &codex_v1);
        bridge.record_discovered_bricks(codex, &codex_v2);
        bridge.record_discovered_bricks(claude, &claude_v1);
        bridge.record_discovered_bricks(codex, &codex_v1);

        // Mid-batch staging must not mutate `ui.settings` or queue settings writes.
        assert!(
            !bridge
                .ui
                .settings
                .popup_visibility
                .bricks
                .contains_key(&brick_a)
        );
        assert!(
            !bridge
                .ui
                .settings
                .popup_visibility
                .bricks
                .contains_key(&brick_b)
        );
        assert_eq!(
            bridge.pending_discovered_bricks,
            vec![brick_a.clone(), brick_b.clone()]
        );

        // User hides `pool-a` in Settings while the batch is in flight.
        let mut user_settings = settings;
        user_settings
            .popup_visibility
            .set_brick(brick_a.clone(), false, false);
        settings_tx.send(user_settings).unwrap();

        let mut latest_limits = ProviderLimits::default();
        *latest_limits.get_mut(codex) = codex_v2;
        *latest_limits.get_mut(claude) = claude_v1;

        // `take_bricks_to_absorb` defers while the user's commit is pending,
        // leaving staged bricks intact instead of writing against stale settings.
        assert!(bridge.take_bricks_to_absorb(&latest_limits).is_none());
        assert_eq!(bridge.pending_discovered_bricks.len(), 2);

        // After `drain_settings()` installs the user's commit, flushing the
        // staged bricks keeps `pool-a` hidden while adding `pool-b`.
        let staged_settings = bridge.pending_settings.take().unwrap();
        bridge.ui.set_settings(staged_settings);
        let pending = bridge.take_bricks_to_absorb(&latest_limits).unwrap();
        let mut visibility = bridge.ui.settings.popup_visibility.clone();
        assert!(apply_discovered_bricks(
            &mut visibility,
            &pending,
            &latest_limits
        ));
        assert_eq!(
            visibility.bricks.get(&brick_a),
            Some(&PopupSurfaceVisibility::both(false))
        );
        assert_eq!(
            visibility.bricks.get(&brick_b),
            Some(&PopupSurfaceVisibility::both(true))
        );
        assert!(!apply_discovered_bricks(
            &mut visibility,
            &[],
            &latest_limits
        ));
    }
}
