use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use anyhow::Result;
use chrono::Utc;

use crate::{
    providers::registry::ProviderKind,
    providers::scheduler::{self, ActivationState, Decision},
    quota::limits::RateLimits,
    settings::{ActivationPool, AutoActivationPause, ScheduledActivation},
    usage::UsageStatistics,
};

const UNACTIVATED_CONFIRMATION_INTERVAL: Duration = Duration::from_secs(30);
const ACTIVATION_CONFIRM_GAP: Duration = Duration::from_secs(10);
const RATE_LIMIT_FIRST_PAUSE: Duration = Duration::from_secs(5 * 60);
const RATE_LIMIT_ESCALATED_PAUSE: Duration = Duration::from_secs(15 * 60);
const RATE_LIMIT_ESCALATION_WINDOW: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
struct ProviderRateLimitPause {
    last_429_at: Option<Instant>,
    paused_until: Option<Instant>,
}

impl ProviderRateLimitPause {
    fn active_until(&self, now: Instant) -> Option<Instant> {
        self.paused_until.filter(|deadline| *deadline > now)
    }

    fn record_429(&mut self, now: Instant) -> (Instant, Duration) {
        let repeated = self.last_429_at.is_some_and(|last| {
            now.saturating_duration_since(last) <= RATE_LIMIT_ESCALATION_WINDOW
        });
        let duration = if repeated {
            RATE_LIMIT_ESCALATED_PAUSE
        } else {
            RATE_LIMIT_FIRST_PAUSE
        };
        self.last_429_at = Some(now);
        let deadline = now + duration;
        let paused_until = self
            .paused_until
            .map_or(deadline, |previous| previous.max(deadline));
        self.paused_until = Some(paused_until);
        (paused_until, paused_until.saturating_duration_since(now))
    }
}

fn active_rate_limit_pause(
    pause: &Arc<Mutex<ProviderRateLimitPause>>,
    now: Instant,
) -> Option<Instant> {
    pause
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .active_until(now)
}

fn record_provider_429(pause: &Arc<Mutex<ProviderRateLimitPause>>, now: Instant) -> Duration {
    pause
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .record_429(now)
        .1
}

fn usage_reports_rate_limit(usage: &UsageStatistics) -> bool {
    fn message_reports_rate_limit(message: &str) -> bool {
        let message = message.to_ascii_lowercase();
        message.contains("rate limited")
            || message.contains("http 429")
            || message.contains("status 429")
            || message.contains("status code 429")
    }

    usage
        .error
        .as_deref()
        .is_some_and(message_reports_rate_limit)
        || usage.accounts.values().any(usage_reports_rate_limit)
}

fn effective_limit_poll_interval(
    configured: Duration,
    automatic_activation: bool,
    automatic_activation_secondary: bool,
    state: &ActivationState,
    now: chrono::DateTime<Utc>,
) -> Duration {
    let awaiting_primary = automatic_activation
        && state.awaits_unactivated_confirmation()
        && !state.recently_attempted(now);
    let awaiting_secondary = automatic_activation_secondary
        && state
            .for_pool(ActivationPool::Secondary)
            .is_some_and(|pool| {
                pool.awaits_unactivated_confirmation() && !pool.recently_attempted(now)
            });
    if awaiting_primary || awaiting_secondary {
        configured.min(UNACTIVATED_CONFIRMATION_INTERVAL)
    } else {
        configured
    }
}

pub trait LimitProvider: Send + 'static {
    /// Lets a read that waits on shared work (such as a sign-in renewal
    /// queued behind other profiles) start nothing once this worker is
    /// replaced. The flag turns true as the worker shuts down.
    fn set_cancellation(&mut self, _cancelled: Arc<AtomicBool>) {}

    fn read_limits(&mut self) -> Result<RateLimits>;
    /// A failed poll can still carry per-key diagnostics worth publishing.
    /// Report its provider error after the snapshot so it stays visible.
    fn poll_error(&self, _limits: &RateLimits) -> Option<String> {
        None
    }
    /// A partial result may contain usable samples and a sibling account's 429.
    /// Consume that signal independently of whether the overall read succeeded.
    fn take_rate_limit_response(&mut self) -> bool {
        false
    }
}

pub trait UsageProvider: Send + 'static {
    /// Allows long remote history refreshes to stop when this worker is replaced.
    fn set_cancellation(&mut self, _cancelled: Arc<AtomicBool>) {}

    fn account_identity(&self) -> Option<String> {
        None
    }
    fn identity_poll_interval(&self) -> Duration {
        Duration::MAX
    }

    /// Some providers expose a provider-page usage card even when background
    /// collection is disabled. Load its existing cache without refreshing it.
    fn load_cached_usage_when_disabled(&self) -> bool {
        false
    }

    fn load_cached_usage_statistics(&mut self, history_days: u16) -> Result<UsageStatistics>;
    fn refresh_usage_statistics(&mut self, history_days: u16) -> Result<UsageStatistics>;

    /// Some providers have useful local history even when their remote quota
    /// endpoint is unavailable. By default the usage scan waits for the first
    /// successful quota read.
    fn refresh_without_limits(&self) -> bool {
        false
    }
}

pub trait Activator: Send + 'static {
    fn set_cancellation(&mut self, _cancelled: Arc<AtomicBool>) {}
    fn activate(&mut self) -> Result<()>;
    fn activate_pool(&mut self, pool: ActivationPool) -> Result<()> {
        match pool {
            ActivationPool::Primary => self.activate(),
            ActivationPool::Secondary => {
                anyhow::bail!("Secondary pool activation is not supported by this provider")
            }
        }
    }
    fn supports_secondary_pool(&self) -> bool {
        false
    }
    /// Antigravity activates a pool only when its 5-hour bucket has no active
    /// reset deadline yet (`resets_at == None`), rather than on reset advances.
    fn activates_only_when_inactive(&self) -> bool {
        false
    }
    fn provider_kind(&self) -> Option<ProviderKind> {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkerCommand {
    Refresh,
    /// Reschedule a regular poll without bypassing provider backoff.
    RefreshAutomatic,
    /// Wakes the sibling task after this provider's shared 429 cooldown changes.
    RateLimitPauseChanged,
    /// The first quota update is queued and any accompanying pause recorded.
    LimitsReady,
    ClearUsageData(u64),
    ResumeUsageRefresh(u64),
    SetLimitRefreshInterval(Duration),
    SetAutomaticActivation(bool),
    SetAutomaticActivationSecondary(bool),
    SetScheduledActivations(Vec<ScheduledActivation>),
    SetAutoActivationPauses(Vec<AutoActivationPause>),
    SetHistoryRetentionDays(u16),
    SetUsageRefreshInterval(Duration),
    SetUsageCollectionEnabled(bool),
    Shutdown,
}

/// Commands originating from a settings surface and handled by the
/// multi-provider coordinator rather than one provider worker.
pub enum UsageAction {
    ClearData(UsageClearReply),
}

pub type UsageClearReply = futures::channel::oneshot::Sender<Result<(), String>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestKind {
    Limits,
    Usage,
}

/// Output of one provider worker. The coordinator scopes it to the instance
/// that emitted it (see `crate::app::event::ProviderEvent`).
#[allow(clippy::large_enum_variant)] // moved once through a channel
#[derive(Clone, Debug)]
pub enum WorkerEvent {
    RequestStarted(RequestKind),
    RequestFinished(RequestKind),
    LimitsUpdated(RateLimits),
    UsageUpdated(UsageStatistics),
    /// A persisted usage snapshot loaded without contacting the provider.
    /// Cached diagnostics must not become a live provider error on startup.
    UsageLoadedFromCache(UsageStatistics),
    /// Barrier acknowledgement for `ClearUsageData`; the `u64` is the clear
    /// generation. It remains valid when the acknowledged worker is replaced
    /// while that clear is in flight.
    UsageDataCleared(u64),
    UsageRefreshFailed(String),
    ActivationStarted(ActivationPool),
    ActivationSucceeded(ActivationPool),
    ActivationFailed(ActivationPool, String),
    PollFailed(String),
}

pub struct WorkerHandle {
    pub commands: Sender<WorkerCommand>,
    events: Option<Receiver<WorkerEvent>>,
    join: Option<JoinHandle<()>>,
    /// Set once the worker is being shut down so event forwarders can drop
    /// whatever a still-running scan or request emits afterwards.
    retired: Arc<AtomicBool>,
}

impl WorkerHandle {
    pub fn refresh(&self) {
        let _ = self.commands.send(WorkerCommand::Refresh);
    }

    /// Flag that turns true as soon as this worker is told to shut down.
    pub fn retired_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.retired)
    }

    /// Signals shutdown and returns immediately. Scans and HTTP requests can
    /// run for a long time, so the join happens on a background thread instead
    /// of blocking the bridge/UI thread that disables or restarts a provider.
    /// Output from the retiring worker is discarded through `retired_flag`.
    pub fn shutdown(mut self) {
        self.stop();
    }

    fn stop(&mut self) {
        self.retired.store(true, Ordering::Release);
        let _ = self.commands.send(WorkerCommand::Shutdown);
        if let Some(join) = self.join.take() {
            // Drop can run on the UI bridge too (for example on teardown).
            // A provider request or transcript scan must not block that thread.
            thread::spawn(move || {
                let _ = join.join();
            });
        }
    }

    /// Hands the UI bridge the sole event receiver while this handle remains
    /// the owner responsible for joining both background tasks during shutdown.
    pub fn take_events(&mut self) -> Option<Receiver<WorkerEvent>> {
        self.events.take()
    }
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// What a worker starts with; later changes arrive as [`WorkerCommand`]s.
#[derive(Clone)]
pub struct WorkerOptions {
    pub activation_path: PathBuf,
    pub automatic_activation: bool,
    pub automatic_activation_secondary: bool,
    pub schedules: Vec<ScheduledActivation>,
    pub pauses: Vec<AutoActivationPause>,
    pub history_retention_days: u16,
    pub usage_refresh_interval: Duration,
    pub usage_collection_enabled: bool,
    pub limit_refresh_interval: Duration,
}

/// Starts independent background tasks. Rate limits remain on the fast polling
/// path; scanning local session logs starts only after the first successful
/// limit response and then runs at the much slower stats interval. Without an
/// activator the worker never starts a session window.
pub fn start_worker(
    provider: impl LimitProvider,
    usage_provider: impl UsageProvider,
    activator: Option<Box<dyn Activator>>,
    options: WorkerOptions,
) -> WorkerHandle {
    let (command_sender, command_receiver) = mpsc::channel();
    let (event_sender, event_receiver) = mpsc::channel();
    let cancelled = Arc::new(AtomicBool::new(false));
    let mut provider = provider;
    provider.set_cancellation(Arc::clone(&cancelled));
    let mut usage_provider = usage_provider;
    usage_provider.set_cancellation(Arc::clone(&cancelled));
    let mut activator = activator;
    if let Some(activator) = &mut activator {
        activator.set_cancellation(Arc::clone(&cancelled));
    }
    let (limit_commands, limit_commands_rx) = mpsc::channel();
    let (usage_commands, usage_commands_rx) = mpsc::channel();
    let limits_ready = usage_provider.refresh_without_limits();
    let rate_limit_pause = Arc::new(Mutex::new(ProviderRateLimitPause::default()));

    let limit_join = {
        let options = options.clone();
        let event_sender = event_sender.clone();
        let rate_limit_pause = Arc::clone(&rate_limit_pause);
        let usage_commands = usage_commands.clone();
        thread::spawn(move || {
            run_limit_task(
                provider,
                activator,
                options,
                limit_commands_rx,
                event_sender,
                limits_ready,
                rate_limit_pause,
                usage_commands,
            )
        })
    };
    let usage_join = {
        let event_sender = event_sender.clone();
        let rate_limit_pause = Arc::clone(&rate_limit_pause);
        let limit_commands = limit_commands.clone();
        thread::spawn(move || {
            enter_background_processing_mode();
            run_usage_task_with_rate_limit(
                usage_provider,
                options,
                usage_commands_rx,
                event_sender,
                limits_ready,
                rate_limit_pause,
                limit_commands,
            )
        })
    };

    let join = thread::spawn(move || {
        while let Ok(command) = command_receiver.recv() {
            match command {
                WorkerCommand::Shutdown => {
                    cancelled.store(true, Ordering::Release);
                    let _ = limit_commands.send(WorkerCommand::Shutdown);
                    let _ = usage_commands.send(WorkerCommand::Shutdown);
                    break;
                }
                WorkerCommand::Refresh => {
                    let _ = limit_commands.send(WorkerCommand::Refresh);
                    let _ = usage_commands.send(WorkerCommand::Refresh);
                }
                WorkerCommand::RefreshAutomatic => {
                    let _ = limit_commands.send(WorkerCommand::RefreshAutomatic);
                }
                WorkerCommand::RateLimitPauseChanged | WorkerCommand::LimitsReady => {}
                WorkerCommand::ClearUsageData(generation) => {
                    let _ = usage_commands.send(WorkerCommand::ClearUsageData(generation));
                }
                WorkerCommand::ResumeUsageRefresh(generation) => {
                    let _ = usage_commands.send(WorkerCommand::ResumeUsageRefresh(generation));
                }
                WorkerCommand::SetLimitRefreshInterval(interval) => {
                    let _ = limit_commands.send(WorkerCommand::SetLimitRefreshInterval(interval));
                }
                WorkerCommand::SetAutomaticActivation(enabled) => {
                    let _ = limit_commands.send(WorkerCommand::SetAutomaticActivation(enabled));
                }
                WorkerCommand::SetAutomaticActivationSecondary(enabled) => {
                    let _ = limit_commands
                        .send(WorkerCommand::SetAutomaticActivationSecondary(enabled));
                }
                WorkerCommand::SetScheduledActivations(schedules) => {
                    let _ = limit_commands.send(WorkerCommand::SetScheduledActivations(schedules));
                }
                WorkerCommand::SetAutoActivationPauses(pauses) => {
                    let _ = limit_commands.send(WorkerCommand::SetAutoActivationPauses(pauses));
                }
                WorkerCommand::SetHistoryRetentionDays(days) => {
                    let _ = usage_commands.send(WorkerCommand::SetHistoryRetentionDays(days));
                }
                WorkerCommand::SetUsageRefreshInterval(interval) => {
                    let _ = usage_commands.send(WorkerCommand::SetUsageRefreshInterval(interval));
                }
                WorkerCommand::SetUsageCollectionEnabled(enabled) => {
                    let _ = usage_commands.send(WorkerCommand::SetUsageCollectionEnabled(enabled));
                }
            }
        }
        cancelled.store(true, Ordering::Release);
        let _ = limit_commands.send(WorkerCommand::Shutdown);
        let _ = usage_commands.send(WorkerCommand::Shutdown);
        let _ = limit_join.join();
        let _ = usage_join.join();
    });

    WorkerHandle {
        commands: command_sender,
        events: Some(event_receiver),
        join: Some(join),
        retired: Arc::new(AtomicBool::new(false)),
    }
}

/// Usage scans are maintenance work. On Windows, background mode lowers CPU,
/// memory, and disk-I/O priority so a cold multi-gigabyte history rebuild does
/// not compete with input handling or the foreground application.
fn enter_background_processing_mode() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
        };

        let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
}

fn run_limit_task(
    mut provider: impl LimitProvider,
    mut activator: Option<Box<dyn Activator>>,
    options: WorkerOptions,
    commands: Receiver<WorkerCommand>,
    events: Sender<WorkerEvent>,
    mut limits_ready: bool,
    rate_limit_pause: Arc<Mutex<ProviderRateLimitPause>>,
    usage_commands: Sender<WorkerCommand>,
) {
    let WorkerOptions {
        activation_path: state_path,
        mut automatic_activation,
        mut automatic_activation_secondary,
        schedules: mut scheduled_activations,
        pauses: mut auto_activation_pauses,
        limit_refresh_interval: mut poll_interval,
        ..
    } = options;
    let mut state = ActivationState::load_or_default(&state_path).unwrap_or_default();
    // This worker belongs to one provider, so its deadline and any retry stay
    // provider-local. A failing provider cannot wake another provider's loop.
    let mut next_poll = Instant::now();
    // The regular deadline is measured from here, so an interval change can
    // reschedule without waiting a whole new interval.
    let mut last_poll: Option<Instant> = None;
    let mut manual_refresh_requested = false;
    loop {
        let now = Instant::now();
        if manual_refresh_requested || next_poll <= now {
            let manual_refresh = manual_refresh_requested;
            let pause_before_request = active_rate_limit_pause(&rate_limit_pause, now);
            if !manual_refresh && let Some(paused_until) = pause_before_request {
                next_poll = next_poll.max(paused_until);
                continue;
            }
            manual_refresh_requested = false;

            // Schedule from the end of each request. A manual refresh replaces
            // a regular deadline only when no rate-limit pause is active.
            let _ = events.send(WorkerEvent::RequestStarted(RequestKind::Limits));
            let mut rate_limited = false;
            let mut published_limits = false;
            match tick(
                &mut provider,
                activator.as_deref_mut(),
                &mut state,
                automatic_activation,
                automatic_activation_secondary,
                &scheduled_activations,
                &auto_activation_pauses,
            ) {
                Ok(worker_events) => {
                    if let Err(error) = state.save(&state_path) {
                        crate::platform::logger::info(format!(
                            "failed to save activation state: {error:#}"
                        ));
                    }
                    for event in worker_events {
                        let is_update = matches!(event, WorkerEvent::LimitsUpdated(_));
                        if events.send(event).is_ok() && is_update {
                            published_limits = true;
                        }
                    }
                    let _ = events.send(WorkerEvent::RequestFinished(RequestKind::Limits));
                }
                Err(error) => {
                    rate_limited = crate::platform::net::is_rate_limited_error(&error);
                    let _ = events.send(WorkerEvent::PollFailed(error.to_string()));
                    let _ = events.send(WorkerEvent::RequestFinished(RequestKind::Limits));
                }
            }
            let completed_at = Instant::now();
            rate_limited |= provider.take_rate_limit_response();
            if rate_limited {
                let remaining = record_provider_429(&rate_limit_pause, completed_at);
                crate::platform::logger::info(format!(
                    "Provider quota poll received HTTP 429; pausing this provider for {} minutes",
                    remaining.as_secs().div_ceil(60)
                ));
            }
            // A partial 429 opens the gate and signals the pause in one wakeup.
            if published_limits && !limits_ready {
                limits_ready = true;
                let _ = usage_commands.send(WorkerCommand::LimitsReady);
            } else if rate_limited {
                let _ = usage_commands.send(WorkerCommand::RateLimitPauseChanged);
            }
            // A manual request may probe during a pause, but a successful
            // probe must not clear or restart the existing cooldown. A new
            // 429 response can still escalate it through record_429 above.
            if !(manual_refresh && pause_before_request.is_some() && !rate_limited) {
                last_poll = Some(completed_at);
                next_poll = completed_at
                    + effective_limit_poll_interval(
                        poll_interval,
                        automatic_activation,
                        automatic_activation_secondary,
                        &state,
                        Utc::now(),
                    );
            }
            continue;
        }

        let wake_at = active_rate_limit_pause(&rate_limit_pause, now)
            .map_or(next_poll, |paused_until| next_poll.max(paused_until));
        match commands.recv_timeout(wake_at.saturating_duration_since(now)) {
            Ok(WorkerCommand::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(WorkerCommand::SetAutomaticActivation(enabled)) => {
                let changed = automatic_activation != enabled;
                automatic_activation = enabled;
                if changed && enabled {
                    state.clear_manual_retry_block();
                    next_poll = Instant::now();
                }
            }
            Ok(WorkerCommand::SetAutomaticActivationSecondary(enabled)) => {
                let changed = automatic_activation_secondary != enabled;
                automatic_activation_secondary = enabled;
                if changed && enabled {
                    state
                        .for_pool_mut(ActivationPool::Secondary)
                        .clear_manual_retry_block();
                    next_poll = Instant::now();
                }
            }
            Ok(WorkerCommand::SetScheduledActivations(schedules)) => {
                if scheduled_activations == schedules {
                    continue;
                }
                scheduled_activations = schedules;
                next_poll = Instant::now();
            }
            Ok(WorkerCommand::SetAutoActivationPauses(pauses)) => {
                if auto_activation_pauses == pauses {
                    continue;
                }
                auto_activation_pauses = pauses;
                next_poll = Instant::now();
            }
            Ok(WorkerCommand::SetLimitRefreshInterval(interval)) => {
                // Every settings change resends the interval. Only a real
                // change may move the deadline, or unrelated edits would keep
                // postponing the next poll.
                if poll_interval == interval {
                    continue;
                }
                poll_interval = interval;
                // Apply the setting immediately: a shorter interval that has
                // already elapsed polls now, a longer one extends the wait.
                if let Some(last_poll) = last_poll {
                    next_poll = last_poll
                        + effective_limit_poll_interval(
                            poll_interval,
                            automatic_activation,
                            automatic_activation_secondary,
                            &state,
                            Utc::now(),
                        );
                }
            }
            Ok(WorkerCommand::RefreshAutomatic) => next_poll = Instant::now(),
            Ok(WorkerCommand::Refresh) => manual_refresh_requested = true,
            Ok(WorkerCommand::RateLimitPauseChanged | WorkerCommand::LimitsReady) => {}
            Err(RecvTimeoutError::Timeout) => {}
            Ok(WorkerCommand::ClearUsageData(_) | WorkerCommand::ResumeUsageRefresh(_)) => {}
            Ok(
                WorkerCommand::SetHistoryRetentionDays(_)
                | WorkerCommand::SetUsageRefreshInterval(_)
                | WorkerCommand::SetUsageCollectionEnabled(_),
            ) => {}
        }
    }
}

fn run_usage_task_with_rate_limit(
    mut provider: impl UsageProvider,
    options: WorkerOptions,
    commands: Receiver<WorkerCommand>,
    events: Sender<WorkerEvent>,
    mut limits_ready: bool,
    rate_limit_pause: Arc<Mutex<ProviderRateLimitPause>>,
    limit_commands: Sender<WorkerCommand>,
) {
    let WorkerOptions {
        mut history_retention_days,
        mut usage_refresh_interval,
        mut usage_collection_enabled,
        ..
    } = options;
    let load_cached_usage_when_disabled = provider.load_cached_usage_when_disabled();
    // Cached aggregates are a fast local read and make the popup useful before
    // a provider's first quota request completes. Keep the potentially
    // expensive refresh scan behind `limits_ready` so it does not compete with
    // that first network request.
    if (usage_collection_enabled || load_cached_usage_when_disabled)
        && let Ok(usage) = provider.load_cached_usage_statistics(history_retention_days)
    {
        let _ = events.send(WorkerEvent::UsageLoadedFromCache(usage));
    }
    let mut next_refresh = Instant::now();
    #[cfg(not(test))]
    let mut healed_pricing = 0u64;
    let mut paused_after_clear = None::<u64>;
    while !limits_ready || !usage_collection_enabled {
        match commands.recv() {
            Ok(WorkerCommand::Shutdown) | Err(_) => return,
            Ok(WorkerCommand::LimitsReady) => limits_ready = true,
            Ok(WorkerCommand::SetUsageCollectionEnabled(enabled)) => {
                if enabled && !usage_collection_enabled {
                    usage_collection_enabled = true;
                    if let Ok(usage) = provider.load_cached_usage_statistics(history_retention_days)
                    {
                        let _ = events.send(WorkerEvent::UsageLoadedFromCache(usage));
                    }
                    next_refresh = Instant::now();
                } else {
                    usage_collection_enabled = enabled;
                }
            }
            Ok(WorkerCommand::SetHistoryRetentionDays(days)) => {
                let days = days.clamp(1, crate::platform::local_time::RETENTION_DAYS);
                if days != history_retention_days {
                    history_retention_days = days;
                    if (usage_collection_enabled || load_cached_usage_when_disabled)
                        && let Ok(usage) =
                            provider.load_cached_usage_statistics(history_retention_days)
                    {
                        let _ = events.send(WorkerEvent::UsageLoadedFromCache(usage));
                    }
                }
            }
            Ok(WorkerCommand::SetUsageRefreshInterval(interval)) => {
                usage_refresh_interval = interval.max(Duration::from_secs(60));
            }
            Ok(
                WorkerCommand::Refresh
                | WorkerCommand::RefreshAutomatic
                | WorkerCommand::RateLimitPauseChanged
                | WorkerCommand::SetLimitRefreshInterval(_)
                | WorkerCommand::SetAutomaticActivation(_)
                | WorkerCommand::SetAutomaticActivationSecondary(_)
                | WorkerCommand::SetScheduledActivations(_)
                | WorkerCommand::SetAutoActivationPauses(_),
            ) => {}
            Ok(WorkerCommand::ClearUsageData(generation)) => {
                // Barrier only: the bridge wipes the store exactly once after
                // every worker has acknowledged, so this worker must not scan
                // (and write fresh rows) until it is resumed.
                paused_after_clear = Some(generation);
                let _ = events.send(WorkerEvent::UsageDataCleared(generation));
            }
            Ok(WorkerCommand::ResumeUsageRefresh(generation)) => {
                if paused_after_clear == Some(generation) {
                    paused_after_clear = None;
                    next_refresh = Instant::now();
                }
            }
        }
    }

    // Preserve this deadline while processing commands that belong to the
    // limit task. Otherwise every settings update wakes this task and turns a
    // ten-minute maintenance scan into a tight loop.
    let mut manual_refresh_requested = false;
    let mut last_refresh = None::<Instant>;
    let mut usage_identity = provider.account_identity();
    loop {
        // `None` is an unreadable identity sample, not a logout. Ignore it so a
        // torn auth.json rewrite cannot clear the visible account.
        if let Some(identity) = provider.account_identity()
            && usage_identity.as_deref() != Some(identity.as_str())
        {
            usage_identity = Some(identity);
            let _ = events.send(WorkerEvent::UsageUpdated(UsageStatistics::default()));
            if usage_collection_enabled && paused_after_clear.is_none() {
                if let Ok(usage) = provider.load_cached_usage_statistics(history_retention_days) {
                    let _ = events.send(WorkerEvent::UsageLoadedFromCache(usage));
                }
                next_refresh = Instant::now();
            }
        }
        if !usage_collection_enabled {
            match commands.recv() {
                Ok(WorkerCommand::Shutdown) | Err(_) => break,
                Ok(WorkerCommand::SetUsageCollectionEnabled(true)) => {
                    usage_collection_enabled = true;
                    if let Ok(usage) = provider.load_cached_usage_statistics(history_retention_days)
                    {
                        let _ = events.send(WorkerEvent::UsageLoadedFromCache(usage));
                    }
                    next_refresh = Instant::now();
                }
                Ok(WorkerCommand::SetHistoryRetentionDays(days)) => {
                    history_retention_days =
                        days.clamp(1, crate::platform::local_time::RETENTION_DAYS);
                    if load_cached_usage_when_disabled
                        && let Ok(usage) =
                            provider.load_cached_usage_statistics(history_retention_days)
                    {
                        let _ = events.send(WorkerEvent::UsageLoadedFromCache(usage));
                    }
                }
                Ok(WorkerCommand::SetUsageRefreshInterval(interval)) => {
                    usage_refresh_interval = interval.max(Duration::from_secs(60));
                }
                Ok(WorkerCommand::ClearUsageData(generation)) => {
                    paused_after_clear = Some(generation);
                    let _ = events.send(WorkerEvent::UsageDataCleared(generation));
                }
                Ok(WorkerCommand::ResumeUsageRefresh(generation)) => {
                    if paused_after_clear == Some(generation) {
                        paused_after_clear = None;
                        next_refresh = Instant::now();
                    }
                }
                Ok(_) => {}
            }
            continue;
        }
        let now = Instant::now();
        if paused_after_clear.is_none() && (manual_refresh_requested || next_refresh <= now) {
            let manual_refresh = manual_refresh_requested;
            let pause_before_request = active_rate_limit_pause(&rate_limit_pause, now);
            if !manual_refresh && let Some(paused_until) = pause_before_request {
                next_refresh = next_refresh.max(paused_until);
                continue;
            }
            manual_refresh_requested = false;

            let _ = events.send(WorkerEvent::RequestStarted(RequestKind::Usage));
            #[cfg(not(test))]
            {
                if let Err(error) = crate::usage::pricing::refresh_if_stale() {
                    crate::platform::logger::info(format!(
                        "failed to refresh pricing catalog: {error:#}"
                    ));
                }
                // A new catalog (or the startup one) may price rows scanned
                // while their model was unknown. Heal them before this scan so
                // its snapshot already carries the corrected costs.
                if let Err(error) =
                    crate::store::repricing::reprice_for_current_catalog(&mut healed_pricing)
                {
                    crate::platform::logger::info(format!("failed to reprice usage: {error:#}"));
                }
            }
            let rate_limited = match provider.refresh_usage_statistics(history_retention_days) {
                Ok(usage) => {
                    let rate_limited = usage_reports_rate_limit(&usage);
                    let _ = events.send(WorkerEvent::UsageUpdated(usage));
                    rate_limited
                }
                Err(error) => {
                    let rate_limited = crate::platform::net::is_rate_limited_error(&error);
                    let _ = events.send(WorkerEvent::UsageRefreshFailed(error.to_string()));
                    rate_limited
                }
            };
            // The scan graph is already dropped. Compact before the next
            // provider's history is read, or the heap keeps the peak forever.
            crate::platform::memory::release_unused_pages();
            let _ = events.send(WorkerEvent::RequestFinished(RequestKind::Usage));
            let completed_at = Instant::now();
            if rate_limited {
                let remaining = record_provider_429(&rate_limit_pause, completed_at);
                let _ = limit_commands.send(WorkerCommand::RateLimitPauseChanged);
                crate::platform::logger::info(format!(
                    "Provider usage refresh received HTTP 429; pausing this provider for {} minutes",
                    remaining.as_secs().div_ceil(60)
                ));
            }
            if !(manual_refresh && pause_before_request.is_some() && !rate_limited) {
                next_refresh = completed_at + usage_refresh_interval;
                last_refresh = Some(completed_at);
            }
            continue;
        }

        let wake_at = active_rate_limit_pause(&rate_limit_pause, now)
            .map_or(next_refresh, |paused_until| next_refresh.max(paused_until));
        // A clear barrier suppresses scans even after their deadline passes.
        // Waiting on that expired deadline would spin until Resume arrives.
        let wait = if paused_after_clear.is_some() {
            provider.identity_poll_interval()
        } else {
            wake_at
                .saturating_duration_since(now)
                .min(provider.identity_poll_interval())
        };
        match commands.recv_timeout(wait) {
            Ok(WorkerCommand::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(WorkerCommand::SetHistoryRetentionDays(days)) => {
                let days = days.clamp(1, crate::platform::local_time::RETENTION_DAYS);
                if days != history_retention_days {
                    history_retention_days = days;
                    if let Ok(usage) = provider.load_cached_usage_statistics(history_retention_days)
                    {
                        let _ = events.send(WorkerEvent::UsageLoadedFromCache(usage));
                    }
                    next_refresh = Instant::now();
                }
            }
            Ok(WorkerCommand::SetUsageRefreshInterval(interval)) => {
                // Every settings commit resends the interval. Only a real
                // change may move the deadline, and it is anchored to the last
                // scan so repeated edits can never postpone stats forever.
                let interval = interval.max(Duration::from_secs(60));
                if interval == usage_refresh_interval {
                    continue;
                }
                usage_refresh_interval = interval;
                if paused_after_clear.is_none()
                    && let Some(last_refresh) = last_refresh
                {
                    next_refresh = last_refresh + usage_refresh_interval;
                }
            }
            Ok(WorkerCommand::SetUsageCollectionEnabled(false)) => {
                // Keep any clear barrier: only a matching resume may unpause.
                usage_collection_enabled = false;
                next_refresh = Instant::now();
            }
            Err(RecvTimeoutError::Timeout) => {}
            Ok(WorkerCommand::RefreshAutomatic) => {}
            Ok(WorkerCommand::Refresh) => manual_refresh_requested = true,
            Ok(WorkerCommand::ClearUsageData(generation)) => {
                let _ = events.send(WorkerEvent::UsageDataCleared(generation));
                paused_after_clear = Some(generation);
            }
            Ok(WorkerCommand::ResumeUsageRefresh(generation)) => {
                if paused_after_clear == Some(generation) {
                    paused_after_clear = None;
                    next_refresh = Instant::now();
                }
            }
            Ok(WorkerCommand::SetUsageCollectionEnabled(true)) => {}
            Ok(
                WorkerCommand::SetLimitRefreshInterval(_)
                | WorkerCommand::SetAutomaticActivation(_)
                | WorkerCommand::SetAutomaticActivationSecondary(_)
                | WorkerCommand::SetScheduledActivations(_)
                | WorkerCommand::SetAutoActivationPauses(_)
                | WorkerCommand::LimitsReady
                | WorkerCommand::RateLimitPauseChanged,
            ) => {}
        }
    }
}

#[cfg(test)]
fn run_usage_task(
    provider: impl UsageProvider,
    history_retention_days: u16,
    usage_refresh_interval: Duration,
    usage_collection_enabled: bool,
    commands: Receiver<WorkerCommand>,
    events: Sender<WorkerEvent>,
    limits_ready: bool,
) {
    let (limit_commands, _limit_commands_rx) = mpsc::channel();
    run_usage_task_with_rate_limit(
        provider,
        WorkerOptions {
            activation_path: PathBuf::new(),
            automatic_activation: false,
            automatic_activation_secondary: false,
            schedules: Vec::new(),
            pauses: Vec::new(),
            history_retention_days,
            usage_refresh_interval,
            usage_collection_enabled,
            limit_refresh_interval: Duration::MAX,
        },
        commands,
        events,
        limits_ready,
        Arc::new(Mutex::new(ProviderRateLimitPause::default())),
        limit_commands,
    );
}

/// Each instance reads exactly one login, so its sample is also the one that
/// decides activation.
fn activation_limits(limits: &RateLimits) -> Option<&RateLimits> {
    Some(limits)
}

fn tick(
    provider: &mut impl LimitProvider,
    activator: Option<&mut dyn Activator>,
    state: &mut ActivationState,
    automatic_activation: bool,
    automatic_activation_secondary: bool,
    scheduled_activations: &[ScheduledActivation],
    auto_activation_pauses: &[AutoActivationPause],
) -> Result<Vec<WorkerEvent>> {
    let mut limits = provider.read_limits()?;
    if let Some(error) = provider.poll_error(&limits) {
        return Ok(vec![
            WorkerEvent::LimitsUpdated(limits),
            WorkerEvent::PollFailed(error),
        ]);
    }
    let mut events = Vec::new();
    let mut any_auto_activation_succeeded = false;

    if let Some(activator) = activator {
        let now = Utc::now();
        let supports_secondary = activator.supports_secondary_pool();
        let inactive_only = activator.activates_only_when_inactive();
        let provider_kind = activator.provider_kind();
        let pools: &[ActivationPool] = if supports_secondary {
            &[ActivationPool::Primary, ActivationPool::Secondary]
        } else {
            &[ActivationPool::Primary]
        };

        for &pool in pools {
            let auto_enabled = match pool {
                ActivationPool::Primary => automatic_activation,
                ActivationPool::Secondary => automatic_activation_secondary,
            };
            let window = limits.activation_window(pool);
            // The UI hides an absent 5h window via this same predicate. Never turn
            // "this account has no session window" into a request to activate one.
            // Providers that activate only when inactive also require a 5h window.
            let session_window_available =
                !window.is_empty() && (!inactive_only || window.duration_minutes == Some(300));
            // Exhausted weekly also blocks auto-activation: burning a fresh 5h window
            // cannot help until the weekly quota returns.
            let weekly_blocks_auto_activation = match provider_kind {
                Some(kind) => limits.weekly_exhausted_for(kind, pool),
                None => pool == ActivationPool::Primary && limits.weekly_exhausted(),
            };
            let scheduled_due = session_window_available
                .then(|| {
                    scheduler::due_scheduled_activation_for(scheduled_activations, state, pool, now)
                })
                .flatten();
            let default_pool_state = ActivationState::default();
            let pool_state = state.for_pool(pool).unwrap_or(&default_pool_state);
            let is_unactivated = limits.activation_window_is_unactivated(pool);
            let should_activate = if inactive_only {
                pool_state.decide_when_inactive(window, is_unactivated, limits.sampled_at)
                    == Decision::ActivateNow
            } else {
                pool_state.decide(window, is_unactivated, limits.sampled_at)
                    == Decision::ActivateNow
            };
            let automatic_due = session_window_available
                && !weekly_blocks_auto_activation
                && auto_enabled
                && !scheduler::auto_activation_paused(auto_activation_pauses, now)
                && !scheduler::scheduled_activation_within_for(
                    scheduled_activations,
                    pool,
                    now,
                    scheduler::AUTO_ACTIVATION_SCHEDULE_GUARD,
                )
                && !pool_state.recently_attempted(now)
                && should_activate;

            if scheduled_due.is_some() || automatic_due {
                state.for_pool_mut(pool).record_attempt(Utc::now());
                events.push(WorkerEvent::ActivationStarted(pool));
                match activator.activate_pool(pool) {
                    Ok(()) => {
                        let fresh_read = provider.read_limits();
                        let fresh_read_ok = fresh_read.is_ok();
                        if let Ok(fresh) = fresh_read {
                            limits = fresh;
                        }
                        let antigravity = provider_kind == Some(ProviderKind::Antigravity);
                        let confirmed = if limits.activation_window_is_unactivated(pool)
                            || (antigravity && !fresh_read_ok)
                        {
                            confirm_unactivated_session(
                                provider,
                                &mut limits,
                                pool,
                                provider_kind,
                                fresh_read_ok,
                            )
                        } else {
                            true
                        };
                        let sample_at = limits.sampled_at;
                        let fresh_window = limits.activation_window(pool).clone();
                        let fresh_unactivated = limits.activation_window_is_unactivated(pool);
                        // Antigravity can drop the session or exhaust its weekly
                        // quota during activation, even when the CLI succeeded.
                        if confirmed && (!antigravity || limits.antigravity_session_available(pool))
                        {
                            // Treat the window as established so the next poll cannot
                            // spend another exec against the same 5-hour session.
                            let pool_state = state.for_pool_mut(pool);
                            pool_state.observe_confirmed_activation(
                                &fresh_window,
                                fresh_unactivated,
                                sample_at,
                            );
                            if let Some((rule, occurrence)) = scheduled_due {
                                pool_state.record_scheduled_activation(&rule.id, occurrence);
                            }
                            if auto_enabled {
                                any_auto_activation_succeeded = true;
                            }
                            events.push(WorkerEvent::ActivationSucceeded(pool));
                        } else {
                            state.for_pool_mut(pool).observe(
                                &fresh_window,
                                fresh_unactivated,
                                sample_at,
                            );
                            let provider_name =
                                provider_kind.map_or("Codex", ProviderKind::display_name);
                            events.push(WorkerEvent::ActivationFailed(
                                pool,
                                format!("{provider_name} 5-hour session window is still inactive"),
                            ));
                        }
                    }
                    Err(error) => {
                        events.push(WorkerEvent::ActivationFailed(pool, error.to_string()));
                    }
                }
            } else if pool == ActivationPool::Primary
                || !window.is_empty()
                || state.secondary.is_some()
            {
                let sample_at = limits.sampled_at;
                let window = window.clone();
                state
                    .for_pool_mut(pool)
                    .observe(&window, is_unactivated, sample_at);
            }
        }
    } else if let Some(sample) = activation_limits(&limits) {
        state.observe(
            &sample.primary,
            sample.primary_window_is_unactivated,
            sample.sampled_at,
        );
    }

    // When automatic activation succeeds, publish the activation result before
    // its fresh limit snapshot. The bridge can then combine the reset and
    // activation toasts without changing the usual order for other polls.
    if any_auto_activation_succeeded {
        events.push(WorkerEvent::LimitsUpdated(limits));
    } else {
        events.insert(0, WorkerEvent::LimitsUpdated(limits));
    }
    Ok(events)
}

fn activation_confirm_gap() -> Duration {
    if cfg!(test) {
        Duration::from_millis(0)
    } else {
        ACTIVATION_CONFIRM_GAP
    }
}

/// A just-started 5-hour window still looks unactivated on one sample
/// (`0Ã¢â‚¬â€œ1%` used and `reset Ã¢â€°Ë† now + 5h`). Wait, read again, and only then
/// decide whether the deadline froze.
fn confirm_unactivated_session(
    provider: &mut impl LimitProvider,
    limits: &mut RateLimits,
    pool: ActivationPool,
    provider_kind: Option<ProviderKind>,
    first_is_post_activation: bool,
) -> bool {
    let provider_name = provider_kind.map_or("Codex", ProviderKind::display_name);
    let gap = activation_confirm_gap();
    if !first_is_post_activation {
        if !gap.is_zero() {
            thread::sleep(gap);
        }
        match provider.read_limits() {
            Ok(fresh) => {
                *limits = fresh;
                if !limits.activation_window_is_unactivated(pool) {
                    let confirmed = !limits.activation_window(pool).is_empty();
                    crate::platform::logger::info(format!(
                        "{provider_name} {pool:?} 5-hour window activation confirmed={confirmed}"
                    ));
                    return confirmed;
                }
            }
            Err(error) => {
                crate::platform::logger::info(format!(
                    "{provider_name} {pool:?} 5-hour window could not be re-read after exec: {error:#}"
                ));
                return false;
            }
        }
    }
    let first = limits.activation_window(pool).clone();
    if !gap.is_zero() {
        thread::sleep(gap);
    }
    match provider.read_limits() {
        Ok(second) => {
            let confirmed = scheduler::session_activation_confirmed(
                &first,
                second.activation_window(pool),
                second.activation_window_is_unactivated(pool),
            );
            crate::platform::logger::info(format!(
                "{provider_name} {pool:?} 5-hour window activation confirmed={confirmed}"
            ));
            *limits = second;
            confirmed
        }
        Err(error) => {
            crate::platform::logger::info(format!(
                "{provider_name} {pool:?} 5-hour window could not be re-read after exec: {error:#}"
            ));
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use anyhow::anyhow;
    use chrono::{Datelike, Duration as ChronoDuration, Local, TimeZone, Timelike};

    use super::*;
    use crate::quota::limits::LimitWindow;

    struct ScriptedProvider {
        samples: Vec<RateLimits>,
        index: usize,
    }

    #[test]
    fn failed_go_poll_publishes_key_rows_before_the_provider_error() {
        struct FailedGoProvider;
        impl LimitProvider for FailedGoProvider {
            fn read_limits(&mut self) -> Result<RateLimits> {
                Ok(RateLimits {
                    opencode_go_keys: ["first", "second"]
                        .into_iter()
                        .map(|id| crate::quota::limits::OpenCodeGoKeySnapshot {
                            id: id.into(),
                            error: Some(format!("{id} failed")),
                            ..Default::default()
                        })
                        .collect(),
                    ..Default::default()
                })
            }
            fn poll_error(&self, limits: &RateLimits) -> Option<String> {
                crate::providers::opencode::OpenCodeClient::new(
                    crate::providers::instances::ProviderId::primary(
                        crate::providers::registry::ProviderKind::OpenCodeGo,
                    ),
                )
                .unwrap()
                .poll_error(limits)
            }
        }
        let mut activator = CountingActivator(0);
        let events = tick(
            &mut FailedGoProvider,
            Some(&mut activator),
            &mut ActivationState::default(),
            true,
            false,
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(activator.0, 0);
        assert_eq!(events.len(), 2);
        let WorkerEvent::LimitsUpdated(limits) = &events[0] else {
            panic!("key rows must precede the error");
        };
        assert_eq!(limits.opencode_go_keys.len(), 2);
        assert!(matches!(&events[1], WorkerEvent::PollFailed(error) if error == "first failed"));
    }

    #[test]
    fn dropping_worker_handle_does_not_wait_for_a_stalled_worker() {
        let (commands, _) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let (finished, done) = mpsc::channel();
        let retired = Arc::new(AtomicBool::new(false));
        let handle = WorkerHandle {
            commands,
            events: None,
            join: Some(thread::spawn(move || {
                let _ = wait.recv();
            })),
            retired: Arc::clone(&retired),
        };
        let dropping = thread::spawn(move || {
            drop(handle);
            finished.send(()).unwrap();
        });
        let result = done.recv_timeout(Duration::from_secs(2));
        // Release even on failure, so the regression cannot strand a test thread.
        let _ = release.send(());
        dropping.join().unwrap();
        assert!(result.is_ok());
        assert!(retired.load(Ordering::Acquire));
    }

    #[test]
    fn repeated_quota_updates_only_wake_a_waiting_usage_task_once() {
        let directory = tempfile::tempdir().unwrap();
        for initially_ready in [false, true] {
            let (commands, rx) = mpsc::channel();
            let (events, received) = mpsc::channel();
            let (usage, notifications) = mpsc::channel();
            commands.send(WorkerCommand::Refresh).unwrap();
            commands.send(WorkerCommand::Shutdown).unwrap();
            run_limit_task(
                ScriptedProvider::new(vec![limits_at(15, 0)]),
                None,
                WorkerOptions {
                    activation_path: directory.path().join("activation.toml"),
                    automatic_activation: false,
                    automatic_activation_secondary: false,
                    schedules: Vec::new(),
                    pauses: Vec::new(),
                    history_retention_days: 30,
                    usage_refresh_interval: Duration::from_secs(300),
                    usage_collection_enabled: true,
                    limit_refresh_interval: Duration::from_secs(300),
                },
                rx,
                events,
                initially_ready,
                Arc::new(Mutex::new(ProviderRateLimitPause::default())),
                usage,
            );
            assert_eq!(
                received
                    .try_iter()
                    .filter(|event| matches!(event, WorkerEvent::LimitsUpdated(_)))
                    .count(),
                2
            );
            if !initially_ready {
                assert_eq!(
                    notifications.try_recv().unwrap(),
                    WorkerCommand::LimitsReady
                );
            }
            assert!(notifications.try_iter().next().is_none());
        }
    }

    #[test]
    fn usage_gate_obeys_queued_commands_in_order() {
        use WorkerCommand::*;
        for (queue, expected) in [
            (vec![Shutdown, LimitsReady], 0),
            (vec![RateLimitPauseChanged, Shutdown], 0),
            (
                vec![SetUsageCollectionEnabled(false), LimitsReady, Shutdown],
                0,
            ),
            (
                vec![
                    SetUsageCollectionEnabled(false),
                    LimitsReady,
                    SetUsageCollectionEnabled(true),
                    Shutdown,
                ],
                1,
            ),
            (
                vec![
                    ClearUsageData(7),
                    LimitsReady,
                    ResumeUsageRefresh(6),
                    Shutdown,
                ],
                0,
            ),
            (
                vec![
                    ClearUsageData(7),
                    LimitsReady,
                    ResumeUsageRefresh(7),
                    Shutdown,
                ],
                1,
            ),
        ] {
            let (commands, rx) = mpsc::channel();
            let (events, _received) = mpsc::channel();
            for command in queue {
                commands.send(command).unwrap();
            }
            drop(commands);
            let refreshes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            run_usage_task(
                CountingUsageProvider {
                    refreshes: Arc::clone(&refreshes),
                    refresh_without_limits: false,
                },
                30,
                Duration::from_secs(300),
                true,
                rx,
                events,
                false,
            );
            assert_eq!(refreshes.load(Ordering::SeqCst), expected);
        }
    }

    #[test]
    fn automatic_resume_refresh_preserves_pause_after_a_partial_429_result() {
        struct PartialProvider(Arc<std::sync::atomic::AtomicUsize>);
        impl LimitProvider for PartialProvider {
            fn read_limits(&mut self) -> Result<RateLimits> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Ok(limits_at(15, 0))
            }
            fn take_rate_limit_response(&mut self) -> bool {
                true
            }
        }
        let directory = tempfile::tempdir().unwrap();
        let state_path = directory.path().join("activation.toml");
        let (commands_tx, commands_rx) = mpsc::channel();
        let (events_tx, events_rx) = mpsc::channel();
        let (usage_tx, usage_rx) = mpsc::channel();
        let pause = Arc::new(Mutex::new(ProviderRateLimitPause::default()));
        let task_pause = Arc::clone(&pause);
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let task_calls = Arc::clone(&calls);
        let task = thread::spawn(move || {
            run_limit_task(
                PartialProvider(task_calls),
                Some(Box::new(CountingActivator(0))),
                WorkerOptions {
                    activation_path: state_path,
                    automatic_activation: false,
                    automatic_activation_secondary: false,
                    schedules: Vec::new(),
                    pauses: Vec::new(),
                    history_retention_days: 30,
                    usage_refresh_interval: Duration::MAX,
                    usage_collection_enabled: false,
                    limit_refresh_interval: Duration::from_millis(1),
                },
                commands_rx,
                events_tx,
                false,
                task_pause,
                usage_tx,
            )
        });
        assert!(matches!(
            usage_rx.recv_timeout(Duration::from_secs(3)).unwrap(),
            WorkerCommand::LimitsReady
        ));
        assert!(active_rate_limit_pause(&pause, Instant::now()).is_some());
        assert!(
            events_rx
                .try_iter()
                .any(|event| matches!(event, WorkerEvent::LimitsUpdated(_)))
        );
        // FIFO processing must handle the resume before shutdown. A resume
        // incorrectly treated as manual refresh would make a second request
        // on the next loop iteration, before it can consume Shutdown.
        commands_tx.send(WorkerCommand::RefreshAutomatic).unwrap();
        commands_tx.send(WorkerCommand::Shutdown).unwrap();
        task.join().unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(usage_rx.try_iter().next().is_none());
    }

    #[test]
    fn shutdown_returns_while_a_scan_is_still_running() {
        struct BlockedScan(Arc<AtomicBool>);
        impl UsageProvider for BlockedScan {
            fn load_cached_usage_statistics(&mut self, _: u16) -> Result<UsageStatistics> {
                Ok(UsageStatistics::default())
            }
            fn refresh_usage_statistics(&mut self, _: u16) -> Result<UsageStatistics> {
                while !self.0.load(Ordering::Acquire) {
                    thread::sleep(Duration::from_millis(10));
                }
                Ok(UsageStatistics::default())
            }
            fn refresh_without_limits(&self) -> bool {
                true
            }
        }
        let directory = tempfile::tempdir().unwrap();
        let release = Arc::new(AtomicBool::new(false));
        let mut worker = start_worker(
            ScriptedProvider::new(vec![limits_at(15, 0)]),
            BlockedScan(Arc::clone(&release)),
            Some(Box::new(CountingActivator(0))),
            WorkerOptions {
                activation_path: directory.path().join("activation.toml"),
                automatic_activation: false,
                automatic_activation_secondary: false,
                schedules: Vec::new(),
                pauses: Vec::new(),
                history_retention_days: 30,
                usage_refresh_interval: Duration::from_secs(300),
                usage_collection_enabled: true,
                limit_refresh_interval: Duration::from_secs(300),
            },
        );
        let events_rx = worker.events.take().unwrap();
        let retired = worker.retired_flag();
        loop {
            match events_rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                WorkerEvent::RequestStarted(RequestKind::Usage) => break,
                _ => continue,
            }
        }
        let started = Instant::now();
        worker.shutdown();
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(retired.load(Ordering::Acquire));
        release.store(true, Ordering::Release);
    }

    #[test]
    fn the_limit_provider_learns_when_its_worker_shuts_down() {
        struct Watching(Arc<Mutex<Option<Arc<AtomicBool>>>>);
        impl LimitProvider for Watching {
            fn set_cancellation(&mut self, cancelled: Arc<AtomicBool>) {
                *self.0.lock().unwrap() = Some(cancelled);
            }
            fn read_limits(&mut self) -> Result<RateLimits> {
                Ok(limits_at(15, 0))
            }
        }
        let directory = tempfile::tempdir().unwrap();
        let given = Arc::new(Mutex::new(None));
        let worker = start_worker(
            Watching(Arc::clone(&given)),
            CountingUsageProvider {
                refreshes: Arc::default(),
                refresh_without_limits: false,
            },
            None,
            WorkerOptions {
                activation_path: directory.path().join("activation.toml"),
                automatic_activation: false,
                automatic_activation_secondary: false,
                schedules: Vec::new(),
                pauses: Vec::new(),
                history_retention_days: 30,
                usage_refresh_interval: Duration::from_secs(300),
                usage_collection_enabled: true,
                limit_refresh_interval: Duration::from_secs(300),
            },
        );
        let cancelled = given
            .lock()
            .unwrap()
            .clone()
            .expect("the provider was given the flag");
        assert!(!cancelled.load(Ordering::Acquire));
        worker.shutdown();
        let started = Instant::now();
        while !cancelled.load(Ordering::Acquire) {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "the flag did not turn on shutdown"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    impl ScriptedProvider {
        fn new(samples: Vec<RateLimits>) -> Self {
            Self { samples, index: 0 }
        }
    }

    impl LimitProvider for ScriptedProvider {
        fn read_limits(&mut self) -> Result<RateLimits> {
            let sample = self.samples[self.index.min(self.samples.len() - 1)].clone();
            self.index += 1;
            Ok(sample)
        }
    }

    struct CountingActivator(usize);
    impl Activator for CountingActivator {
        fn activate(&mut self) -> Result<()> {
            self.0 += 1;
            Ok(())
        }
    }

    struct CountingUsageProvider {
        refreshes: Arc<std::sync::atomic::AtomicUsize>,
        refresh_without_limits: bool,
    }

    impl UsageProvider for CountingUsageProvider {
        fn load_cached_usage_statistics(&mut self, _history_days: u16) -> Result<UsageStatistics> {
            Ok(UsageStatistics::default())
        }

        fn refresh_usage_statistics(&mut self, _history_days: u16) -> Result<UsageStatistics> {
            let requests = self.refreshes.fetch_add(1, Ordering::SeqCst) + 1;
            Ok(UsageStatistics {
                history: crate::usage::TokenUsage {
                    requests: requests as u64,
                    ..Default::default()
                },
                ..Default::default()
            })
        }

        fn refresh_without_limits(&self) -> bool {
            self.refresh_without_limits
        }
    }

    fn limits_at(hour: u32, minute: u32) -> RateLimits {
        RateLimits {
            primary: LimitWindow {
                used_percent: Some(0),
                resets_at: Some(Utc.with_ymd_and_hms(2026, 7, 10, hour, minute, 0).unwrap()),
                duration_minutes: Some(300),
            },
            secondary: LimitWindow::default(),
            sampled_at: Utc::now(),
            ..RateLimits::default()
        }
    }

    fn recv_usage_event(events: &Receiver<WorkerEvent>) -> Option<WorkerEvent> {
        loop {
            match events.recv_timeout(Duration::from_secs(1)) {
                Ok(
                    event @ (WorkerEvent::UsageUpdated(_) | WorkerEvent::UsageLoadedFromCache(_)),
                ) => return Some(event),
                Ok(_) => {}
                Err(_) => return None,
            }
        }
    }

    fn recv_usage_update(events: &Receiver<WorkerEvent>) -> bool {
        recv_usage_event(events).is_some()
    }

    fn no_usage_update(events: &Receiver<WorkerEvent>, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return true;
            }
            match events.recv_timeout(remaining) {
                Ok(WorkerEvent::UsageUpdated(_) | WorkerEvent::UsageLoadedFromCache(_)) => {
                    return false;
                }
                Ok(_) => {}
                Err(_) => return true,
            }
        }
    }

    #[test]
    fn codex_confirmation_temporarily_uses_fast_limit_polling() {
        let sampled_at = Utc.with_ymd_and_hms(2026, 7, 10, 15, 0, 0).unwrap();
        let primary = LimitWindow {
            used_percent: Some(0),
            resets_at: Some(sampled_at + ChronoDuration::hours(5)),
            duration_minutes: Some(300),
        };
        let mut state = ActivationState::default();
        state.observe(&primary, true, sampled_at);
        let configured = Duration::from_secs(15 * 60);

        assert_eq!(
            effective_limit_poll_interval(configured, true, false, &state, sampled_at),
            UNACTIVATED_CONFIRMATION_INTERVAL
        );
        assert_eq!(
            effective_limit_poll_interval(configured, false, false, &state, sampled_at),
            configured
        );

        let mut secondary_only = ActivationState::default();
        secondary_only
            .for_pool_mut(ActivationPool::Secondary)
            .observe(&primary, true, sampled_at);
        assert_eq!(
            effective_limit_poll_interval(configured, false, true, &secondary_only, sampled_at),
            UNACTIVATED_CONFIRMATION_INTERVAL
        );
        secondary_only
            .for_pool_mut(ActivationPool::Secondary)
            .record_attempt(sampled_at);
        assert_eq!(
            effective_limit_poll_interval(
                configured,
                false,
                true,
                &secondary_only,
                sampled_at + ChronoDuration::minutes(1)
            ),
            configured
        );
    }

    #[test]
    fn tick_baselines_then_activates_only_when_reset_changes() {
        let mut provider = ScriptedProvider::new(vec![
            limits_at(15, 0),
            limits_at(15, 0),
            limits_at(20, 1),
            limits_at(20, 1),
            limits_at(20, 1),
        ]);
        let mut activator = CountingActivator(0);
        let mut state = ActivationState::default();

        tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(activator.0, 0);
        tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(activator.0, 0);
        let events = tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(activator.0, 1);
        assert!(matches!(
            events[0],
            WorkerEvent::ActivationStarted(ActivationPool::Primary)
        ));
        assert!(matches!(
            events[1],
            WorkerEvent::ActivationSucceeded(ActivationPool::Primary)
        ));
        assert!(matches!(events[2], WorkerEvent::LimitsUpdated(_)));
        tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(activator.0, 1);
    }

    #[test]
    fn tick_activates_codex_unactivated_window_once() {
        let unactivated_at = |sampled_at: chrono::DateTime<Utc>| RateLimits {
            primary: LimitWindow {
                used_percent: Some(0),
                resets_at: Some(sampled_at + ChronoDuration::hours(5)),
                duration_minutes: Some(300),
            },
            secondary: LimitWindow {
                used_percent: Some(0),
                resets_at: Some(sampled_at + ChronoDuration::days(7)),
                duration_minutes: Some(10_080),
            },
            sampled_at,
            primary_window_is_unactivated: true,
            ..RateLimits::default()
        };
        let first_sample = Utc.with_ymd_and_hms(2026, 7, 10, 15, 0, 0).unwrap();
        let second_sample = first_sample + ChronoDuration::seconds(30);
        let third_sample = second_sample + ChronoDuration::seconds(30);
        let active_reset = third_sample + ChronoDuration::hours(5);
        let active = RateLimits {
            primary: LimitWindow {
                used_percent: Some(0),
                resets_at: Some(active_reset),
                duration_minutes: Some(300),
            },
            sampled_at: third_sample + ChronoDuration::seconds(30),
            primary_window_is_unactivated: true,
            ..RateLimits::default()
        };
        let mut provider = ScriptedProvider::new(vec![
            unactivated_at(first_sample),
            unactivated_at(second_sample),
            unactivated_at(third_sample),
            active.clone(),
            active,
        ]);
        let mut activator = CountingActivator(0);
        let mut state = ActivationState::default();

        tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(activator.0, 0);
        tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(activator.0, 0);
        tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(activator.0, 1);
        tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(activator.0, 1);
    }

    #[test]
    fn tick_still_activates_codex_after_a_fresh_reset() {
        let previous_reset = Utc.with_ymd_and_hms(2026, 7, 10, 15, 0, 0).unwrap();
        let sampled_at = previous_reset + ChronoDuration::minutes(1);
        let fresh = RateLimits {
            primary: LimitWindow {
                used_percent: Some(0),
                resets_at: Some(sampled_at + ChronoDuration::hours(5)),
                duration_minutes: Some(300),
            },
            sampled_at,
            primary_window_is_unactivated: true,
            ..RateLimits::default()
        };
        let reset = sampled_at + ChronoDuration::hours(5);
        let frozen_at = |later| RateLimits {
            primary: LimitWindow {
                used_percent: Some(0),
                resets_at: Some(reset),
                duration_minutes: Some(300),
            },
            sampled_at: later,
            primary_window_is_unactivated: true,
            ..RateLimits::default()
        };
        let mut provider = ScriptedProvider::new(vec![
            fresh,
            frozen_at(sampled_at + ChronoDuration::seconds(10)),
            frozen_at(sampled_at + ChronoDuration::seconds(20)),
        ]);
        let mut activator = CountingActivator(0);
        let mut state = ActivationState::default();
        state.last_seen_resets_at = Some(previous_reset);

        let events = tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            &[],
        )
        .unwrap();

        assert_eq!(activator.0, 1);
        assert!(
            events
                .iter()
                .any(|event| matches!(event, WorkerEvent::ActivationSucceeded(_)))
        );
    }

    #[test]
    fn tick_rejects_codex_exec_when_the_session_window_keeps_sliding() {
        let unactivated_at = |sampled_at: chrono::DateTime<Utc>| RateLimits {
            primary: LimitWindow {
                used_percent: Some(0),
                resets_at: Some(sampled_at + ChronoDuration::hours(5)),
                duration_minutes: Some(300),
            },
            sampled_at,
            primary_window_is_unactivated: true,
            ..RateLimits::default()
        };
        let first_sample = Utc.with_ymd_and_hms(2026, 7, 10, 15, 0, 0).unwrap();
        let second_sample = first_sample + ChronoDuration::seconds(30);
        let third_sample = second_sample + ChronoDuration::seconds(30);
        let mut provider = ScriptedProvider::new(vec![
            unactivated_at(first_sample),
            unactivated_at(second_sample),
            unactivated_at(third_sample),
            unactivated_at(third_sample + ChronoDuration::seconds(10)),
            unactivated_at(third_sample + ChronoDuration::seconds(20)),
        ]);
        let mut activator = CountingActivator(0);
        let mut state = ActivationState::default();

        tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            &[],
        )
        .unwrap();
        tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            &[],
        )
        .unwrap();
        let events = tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            &[],
        )
        .unwrap();

        assert_eq!(activator.0, 1);
        assert!(events.iter().any(|event| matches!(
            event,
            WorkerEvent::ActivationFailed(_, message)
                if message.contains("still inactive")
        )));
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, WorkerEvent::ActivationSucceeded(_)))
        );
    }

    #[test]
    fn automatic_activation_pause_blocks_only_the_automatic_path() {
        let weekday = Local::now().weekday().num_days_from_monday() as u8;
        let pause = AutoActivationPause {
            id: "current-day".into(),
            provider_id: crate::providers::registry::ProviderKind::Claude.id().into(),
            weekdays: vec![weekday],
            start_time_minutes: 0,
            end_time_minutes: 23 * 60 + 59,
            enabled: true,
        };
        let mut provider = ScriptedProvider::new(vec![limits_at(15, 0), limits_at(20, 1)]);
        let mut activator = CountingActivator(0);
        let mut state = ActivationState::default();

        tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            std::slice::from_ref(&pause),
        )
        .unwrap();
        tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            &[pause],
        )
        .unwrap();

        assert_eq!(activator.0, 0);
    }

    #[test]
    fn scheduled_activation_is_not_suppressed_by_auto_activation_pause() {
        let local_now = Local::now();
        let weekday = local_now.weekday().num_days_from_monday() as u8;
        let schedule = ScheduledActivation {
            id: "scheduled-now".into(),
            provider_id: crate::providers::registry::ProviderKind::Claude.id().into(),
            weekday,
            weekdays: vec![weekday],
            time_minutes: (local_now.hour() * 60 + local_now.minute()) as u16,
            enabled: true,
            target: crate::settings::ActivationTarget::Primary,
        };
        let pause = AutoActivationPause {
            id: "all-day".into(),
            provider_id: crate::providers::registry::ProviderKind::Claude.id().into(),
            weekdays: vec![weekday],
            start_time_minutes: 0,
            end_time_minutes: 23 * 60 + 59,
            enabled: true,
        };
        let mut activator = CountingActivator(0);
        let mut state = ActivationState::default();

        tick(
            &mut ScriptedProvider::new(vec![limits_at(15, 0), limits_at(15, 0)]),
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[schedule],
            &[pause],
        )
        .unwrap();

        assert_eq!(activator.0, 1);
    }

    #[test]
    fn tick_ignores_unmarked_five_hour_placeholder_shape() {
        let sampled_at = Utc.with_ymd_and_hms(2026, 7, 10, 15, 0, 0).unwrap();
        let sample = RateLimits {
            primary: LimitWindow {
                used_percent: Some(0),
                resets_at: Some(sampled_at + ChronoDuration::hours(5)),
                duration_minutes: Some(300),
            },
            sampled_at,
            ..RateLimits::default()
        };
        let mut activator = CountingActivator(0);
        let mut state = ActivationState::default();

        tick(
            &mut ScriptedProvider::new(vec![sample]),
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            &[],
        )
        .unwrap();

        assert_eq!(activator.0, 0);
    }

    #[test]
    fn delayed_reset_deadline_does_not_repeat_successful_activation() {
        let without_deadline = RateLimits {
            primary: LimitWindow {
                used_percent: Some(0),
                resets_at: None,
                duration_minutes: Some(300),
            },
            sampled_at: Utc::now(),
            ..RateLimits::default()
        };
        let mut provider = ScriptedProvider::new(vec![
            limits_at(15, 0),
            without_deadline.clone(),
            without_deadline,
            limits_at(20, 0),
        ]);
        let mut activator = CountingActivator(0);
        let mut state = ActivationState::default();

        tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            &[],
        )
        .unwrap();
        tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(activator.0, 1);

        tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(activator.0, 1);
    }

    #[test]
    fn absent_session_window_blocks_automatic_and_scheduled_activation() {
        let local_now = Local::now();
        let schedule = ScheduledActivation {
            id: "due-now".into(),
            provider_id: crate::providers::registry::ProviderKind::Codex.id().into(),
            weekday: local_now.weekday().num_days_from_monday() as u8,
            weekdays: vec![local_now.weekday().num_days_from_monday() as u8],
            time_minutes: (local_now.hour() * 60 + local_now.minute()) as u16,
            enabled: true,
            target: crate::settings::ActivationTarget::Primary,
        };
        let mut activator = CountingActivator(0);
        let mut state = ActivationState::default();
        let events = tick(
            &mut ScriptedProvider::new(vec![RateLimits::default()]),
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[schedule],
            &[],
        )
        .unwrap();

        assert_eq!(activator.0, 0);
        assert!(!events.iter().any(|event| matches!(
            event,
            WorkerEvent::ActivationStarted(_)
                | WorkerEvent::ActivationSucceeded(_)
                | WorkerEvent::ActivationFailed(_, _)
        )));
    }

    #[test]
    fn exhausted_weekly_blocks_automatic_activation_only() {
        let mut first = limits_at(15, 0);
        first.secondary = LimitWindow {
            used_percent: Some(100),
            resets_at: Some(Utc::now() + ChronoDuration::days(2)),
            duration_minutes: Some(10_080),
        };
        let mut second = limits_at(20, 1);
        second.secondary = first.secondary.clone();

        let mut provider = ScriptedProvider::new(vec![first, second]);
        let mut activator = CountingActivator(0);
        let mut state = ActivationState::default();

        tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            &[],
        )
        .unwrap();
        tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            &[],
        )
        .unwrap();

        assert_eq!(activator.0, 0);
    }

    struct FailingActivator;
    impl Activator for FailingActivator {
        fn activate(&mut self) -> Result<()> {
            Err(anyhow!("nope"))
        }
    }

    #[test]
    fn activation_failure_becomes_an_event() {
        let mut state = ActivationState::default();
        state.last_seen_resets_at = limits_at(15, 0).primary.resets_at;
        let events = tick(
            &mut ScriptedProvider::new(vec![limits_at(15, 5)]),
            Some(&mut FailingActivator),
            &mut state,
            true,
            false,
            &[],
            &[],
        )
        .unwrap();
        assert!(matches!(
            events
                .iter()
                .find(|event| matches!(event, WorkerEvent::ActivationFailed(_, _))),
            Some(WorkerEvent::ActivationFailed(_, _))
        ));
        assert_eq!(
            state.last_seen_resets_at,
            limits_at(15, 0).primary.resets_at
        );
    }

    #[test]
    fn manual_refresh_immediately_scans_for_missing_usage() {
        let (commands_tx, commands_rx) = mpsc::channel();
        let (events_tx, events_rx) = mpsc::channel();
        let refreshes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let provider = CountingUsageProvider {
            refreshes: Arc::clone(&refreshes),
            refresh_without_limits: false,
        };
        let task = thread::spawn(move || {
            run_usage_task(
                provider,
                30,
                Duration::from_secs(300),
                true,
                commands_rx,
                events_tx,
                true,
            );
        });

        // Cached snapshot, then the initial live usage scan.
        assert!(matches!(
            recv_usage_event(&events_rx),
            Some(WorkerEvent::UsageLoadedFromCache(_))
        ));
        assert!(matches!(
            recv_usage_event(&events_rx),
            Some(WorkerEvent::UsageUpdated(_))
        ));
        assert_eq!(refreshes.load(Ordering::SeqCst), 1);

        commands_tx.send(WorkerCommand::Refresh).unwrap();
        assert!(recv_usage_update(&events_rx));
        assert_eq!(refreshes.load(Ordering::SeqCst), 2);

        commands_tx.send(WorkerCommand::Shutdown).unwrap();
        task.join().unwrap();
    }

    fn recv_cleared(events: &Receiver<WorkerEvent>, generation: u64) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if let Ok(WorkerEvent::UsageDataCleared(g)) =
                events.recv_timeout(Duration::from_millis(50))
            {
                assert_eq!(g, generation);
                return;
            }
        }
        panic!("no clear acknowledgement");
    }

    #[test]
    fn clear_barrier_waits_instead_of_spinning_on_expired_scan_deadline() {
        use std::sync::atomic::AtomicUsize;
        struct IdentityCounter(Arc<AtomicUsize>);
        impl UsageProvider for IdentityCounter {
            fn account_identity(&self) -> Option<String> {
                self.0.fetch_add(1, Ordering::SeqCst);
                None
            }
            fn identity_poll_interval(&self) -> Duration {
                Duration::from_millis(20)
            }
            fn load_cached_usage_statistics(&mut self, _: u16) -> Result<UsageStatistics> {
                Ok(UsageStatistics::default())
            }
            fn refresh_usage_statistics(&mut self, _: u16) -> Result<UsageStatistics> {
                panic!("clear barrier must prevent scans");
            }
        }
        let polls = Arc::new(AtomicUsize::new(0));
        let provider = IdentityCounter(Arc::clone(&polls));
        let (tx, rx) = mpsc::channel();
        let (events, received) = mpsc::channel();
        // Queue the barrier before startup: next_refresh is already due when
        // limits become ready, making this exercise an expired scan deadline.
        tx.send(WorkerCommand::ClearUsageData(1)).unwrap();
        let task = thread::spawn(move || {
            run_usage_task(
                provider,
                30,
                Duration::from_secs(600),
                true,
                rx,
                events,
                false,
            );
        });
        recv_cleared(&received, 1);
        tx.send(WorkerCommand::LimitsReady).unwrap();
        thread::sleep(Duration::from_millis(200));
        tx.send(WorkerCommand::Shutdown).unwrap();
        task.join().unwrap();
        let count = polls.load(Ordering::SeqCst);
        eprintln!("clear barrier: {count} identity samples in 200ms");
        assert!(
            count <= 15,
            "busy-polled identity {count} times while paused"
        );
    }

    #[test]
    fn clear_pauses_pre_limits_worker_until_resume_then_rescans() {
        let (commands_tx, commands_rx) = mpsc::channel();
        let (events_tx, events_rx) = mpsc::channel();
        let refreshes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let provider = CountingUsageProvider {
            refreshes: Arc::clone(&refreshes),
            refresh_without_limits: false,
        };
        let task = thread::spawn(move || {
            run_usage_task(
                provider,
                30,
                Duration::from_secs(3600),
                true,
                commands_rx,
                events_tx,
                false,
            );
        });

        // Ack without wiping; the worker is paused even before limits are ready.
        commands_tx.send(WorkerCommand::ClearUsageData(7)).unwrap();
        recv_cleared(&events_rx, 7);

        commands_tx.send(WorkerCommand::LimitsReady).unwrap();
        thread::sleep(Duration::from_millis(400));
        assert_eq!(refreshes.load(Ordering::SeqCst), 0, "scanned while paused");

        // A resume for another generation is ignored.
        commands_tx
            .send(WorkerCommand::ResumeUsageRefresh(6))
            .unwrap();
        thread::sleep(Duration::from_millis(200));
        assert_eq!(refreshes.load(Ordering::SeqCst), 0);

        commands_tx
            .send(WorkerCommand::ResumeUsageRefresh(7))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while refreshes.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            refreshes.load(Ordering::SeqCst),
            1,
            "no rescan after resume"
        );

        commands_tx.send(WorkerCommand::Shutdown).unwrap();
        task.join().unwrap();
    }

    #[test]
    fn clear_does_not_wipe_store_in_worker() {
        // The worker only acknowledges; the single wipe is owned by the bridge.
        let (commands_tx, commands_rx) = mpsc::channel();
        let (events_tx, events_rx) = mpsc::channel();
        let provider = CountingUsageProvider {
            refreshes: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            refresh_without_limits: false,
        };
        let task = thread::spawn(move || {
            run_usage_task(
                provider,
                30,
                Duration::from_secs(3600),
                false,
                commands_rx,
                events_tx,
                true,
            );
        });
        commands_tx.send(WorkerCommand::ClearUsageData(1)).unwrap();
        recv_cleared(&events_rx, 1);
        // The worker itself never produces UsageUpdated(default).
        assert!(no_usage_update(&events_rx, Duration::from_millis(200)));
        commands_tx.send(WorkerCommand::Shutdown).unwrap();
        task.join().unwrap();
    }

    #[test]
    fn providers_with_local_usage_can_scan_before_remote_limits() {
        struct FailingLimits;
        impl LimitProvider for FailingLimits {
            fn read_limits(&mut self) -> Result<RateLimits> {
                Err(anyhow!("limits unavailable"))
            }
        }
        let directory = tempfile::tempdir().unwrap();
        let refreshes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut worker = start_worker(
            FailingLimits,
            CountingUsageProvider {
                refreshes: Arc::clone(&refreshes),
                refresh_without_limits: true,
            },
            None,
            WorkerOptions {
                activation_path: directory.path().join("activation.toml"),
                automatic_activation: false,
                automatic_activation_secondary: false,
                schedules: Vec::new(),
                pauses: Vec::new(),
                history_retention_days: 30,
                usage_refresh_interval: Duration::from_secs(300),
                usage_collection_enabled: true,
                limit_refresh_interval: Duration::from_secs(300),
            },
        );
        let events_rx = worker.events.take().unwrap();

        let deadline = Instant::now() + Duration::from_secs(3);
        while !matches!(
            events_rx.recv_timeout(Duration::from_millis(50)),
            Ok(WorkerEvent::UsageUpdated(_))
        ) {
            assert!(Instant::now() < deadline, "no usage scan without limits");
        }
        assert_eq!(refreshes.load(Ordering::SeqCst), 1);
        worker.shutdown();
    }

    #[test]
    fn disabled_usage_collection_stays_idle_until_enabled() {
        let (commands_tx, commands_rx) = mpsc::channel();
        let (events_tx, events_rx) = mpsc::channel();
        let refreshes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let provider = CountingUsageProvider {
            refreshes: Arc::clone(&refreshes),
            refresh_without_limits: false,
        };
        let task = thread::spawn(move || {
            run_usage_task(
                provider,
                30,
                Duration::from_secs(300),
                false,
                commands_rx,
                events_tx,
                true,
            );
        });

        assert!(no_usage_update(&events_rx, Duration::from_millis(200)));
        assert_eq!(refreshes.load(Ordering::SeqCst), 0);

        commands_tx
            .send(WorkerCommand::SetUsageCollectionEnabled(true))
            .unwrap();
        assert!(recv_usage_update(&events_rx));
        assert!(recv_usage_update(&events_rx));
        assert_eq!(refreshes.load(Ordering::SeqCst), 1);

        commands_tx
            .send(WorkerCommand::SetUsageCollectionEnabled(false))
            .unwrap();
        assert!(no_usage_update(&events_rx, Duration::from_millis(200)));
        assert_eq!(refreshes.load(Ordering::SeqCst), 1);

        commands_tx.send(WorkerCommand::Shutdown).unwrap();
        task.join().unwrap();
    }

    #[test]
    fn unrelated_commands_do_not_restart_usage_scan_or_republish_cache() {
        let (commands_tx, commands_rx) = mpsc::channel();
        let (events_tx, events_rx) = mpsc::channel();
        let refreshes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let provider = CountingUsageProvider {
            refreshes: Arc::clone(&refreshes),
            refresh_without_limits: false,
        };
        let task = thread::spawn(move || {
            run_usage_task(
                provider,
                30,
                Duration::from_secs(300),
                true,
                commands_rx,
                events_tx,
                true,
            );
        });

        assert!(recv_usage_update(&events_rx));
        assert!(recv_usage_update(&events_rx));
        assert_eq!(refreshes.load(Ordering::SeqCst), 1);

        commands_tx
            .send(WorkerCommand::SetAutomaticActivation(true))
            .unwrap();
        commands_tx
            .send(WorkerCommand::SetScheduledActivations(Vec::new()))
            .unwrap();
        commands_tx
            .send(WorkerCommand::SetLimitRefreshInterval(Duration::from_secs(
                60,
            )))
            .unwrap();
        commands_tx
            .send(WorkerCommand::SetUsageRefreshInterval(Duration::from_secs(
                60,
            )))
            .unwrap();
        commands_tx
            .send(WorkerCommand::SetHistoryRetentionDays(30))
            .unwrap();

        assert!(no_usage_update(&events_rx, Duration::from_millis(200)));
        assert_eq!(refreshes.load(Ordering::SeqCst), 1);

        commands_tx.send(WorkerCommand::Shutdown).unwrap();
        task.join().unwrap();
    }

    #[test]
    fn changed_history_range_reloads_cache_and_scans_once() {
        let (commands_tx, commands_rx) = mpsc::channel();
        let (events_tx, events_rx) = mpsc::channel();
        let refreshes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let provider = CountingUsageProvider {
            refreshes: Arc::clone(&refreshes),
            refresh_without_limits: false,
        };
        let task = thread::spawn(move || {
            run_usage_task(
                provider,
                30,
                Duration::from_secs(300),
                true,
                commands_rx,
                events_tx,
                true,
            );
        });

        assert!(recv_usage_update(&events_rx));
        assert!(recv_usage_update(&events_rx));
        assert_eq!(refreshes.load(Ordering::SeqCst), 1);

        commands_tx
            .send(WorkerCommand::SetHistoryRetentionDays(90))
            .unwrap();
        assert!(recv_usage_update(&events_rx));
        assert!(recv_usage_update(&events_rx));
        assert_eq!(refreshes.load(Ordering::SeqCst), 2);
        assert!(no_usage_update(&events_rx, Duration::from_millis(200)));

        commands_tx.send(WorkerCommand::Shutdown).unwrap();
        task.join().unwrap();
    }

    #[test]
    fn cached_usage_is_published_before_first_limits_update() {
        let (commands_tx, commands_rx) = mpsc::channel();
        let (events_tx, events_rx) = mpsc::channel();
        let refreshes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let provider = CountingUsageProvider {
            refreshes: Arc::clone(&refreshes),
            refresh_without_limits: false,
        };
        let task = thread::spawn(move || {
            run_usage_task(
                provider,
                30,
                Duration::from_secs(300),
                true,
                commands_rx,
                events_tx,
                false,
            );
        });

        // The cache arrives even while the first rate-limit request is still
        // pending; no filesystem refresh has happened yet.
        assert!(recv_usage_update(&events_rx));
        assert_eq!(refreshes.load(Ordering::SeqCst), 0);

        commands_tx
            .send(WorkerCommand::SetHistoryRetentionDays(30))
            .unwrap();
        commands_tx
            .send(WorkerCommand::SetAutomaticActivation(true))
            .unwrap();
        assert!(no_usage_update(&events_rx, Duration::from_millis(200)));
        assert_eq!(refreshes.load(Ordering::SeqCst), 0);

        commands_tx.send(WorkerCommand::LimitsReady).unwrap();
        assert!(recv_usage_update(&events_rx));
        assert_eq!(refreshes.load(Ordering::SeqCst), 1);

        commands_tx.send(WorkerCommand::Shutdown).unwrap();
        task.join().unwrap();
    }
    #[test]
    fn account_switch_refreshes_without_turning_identity_polling_into_scans() {
        use std::sync::atomic::AtomicUsize;
        struct Switching {
            account: Arc<AtomicUsize>,
            scans: Arc<AtomicUsize>,
        }
        impl UsageProvider for Switching {
            fn account_identity(&self) -> Option<String> {
                Some(self.account.load(Ordering::SeqCst).to_string())
            }
            fn identity_poll_interval(&self) -> Duration {
                Duration::from_millis(10)
            }
            fn load_cached_usage_statistics(&mut self, _: u16) -> Result<UsageStatistics> {
                Ok(UsageStatistics {
                    account_id: self.account_identity(),
                    ..Default::default()
                })
            }
            fn refresh_usage_statistics(&mut self, days: u16) -> Result<UsageStatistics> {
                self.scans.fetch_add(1, Ordering::SeqCst);
                self.load_cached_usage_statistics(days)
            }
        }
        let account = Arc::new(AtomicUsize::new(0));
        let scans = Arc::new(AtomicUsize::new(0));
        let provider = Switching {
            account: account.clone(),
            scans: scans.clone(),
        };
        let (tx, rx) = mpsc::channel();
        let (events, received) = mpsc::channel();
        let thread = thread::spawn(move || {
            run_usage_task(
                provider,
                30,
                Duration::from_secs(600),
                true,
                rx,
                events,
                true,
            )
        });
        let wait_for_scan = |expected| {
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline {
                if matches!(
                    received.recv_timeout(Duration::from_millis(50)),
                    Ok(WorkerEvent::RequestFinished(RequestKind::Usage))
                ) && scans.load(Ordering::SeqCst) >= expected
                {
                    return;
                }
            }
            panic!("account scan did not complete");
        };
        wait_for_scan(1);
        thread::sleep(Duration::from_millis(80));
        assert_eq!(scans.load(Ordering::SeqCst), 1);
        account.store(1, Ordering::SeqCst);
        wait_for_scan(2);
        account.store(0, Ordering::SeqCst);
        wait_for_scan(3);
        tx.send(WorkerCommand::Shutdown).unwrap();
        thread.join().unwrap();
        assert_eq!(scans.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn uncertain_identity_samples_do_not_count_as_account_switches() {
        use std::sync::atomic::AtomicUsize;
        struct Flicker {
            ticks: Arc<AtomicUsize>,
            scans: Arc<AtomicUsize>,
        }
        impl UsageProvider for Flicker {
            fn account_identity(&self) -> Option<String> {
                if self.ticks.fetch_add(1, Ordering::SeqCst).is_multiple_of(2) {
                    Some("acct".into())
                } else {
                    None
                }
            }
            fn identity_poll_interval(&self) -> Duration {
                Duration::from_millis(10)
            }
            fn load_cached_usage_statistics(&mut self, _: u16) -> Result<UsageStatistics> {
                Ok(UsageStatistics {
                    account_id: Some("acct".into()),
                    ..Default::default()
                })
            }
            fn refresh_usage_statistics(&mut self, days: u16) -> Result<UsageStatistics> {
                self.scans.fetch_add(1, Ordering::SeqCst);
                self.load_cached_usage_statistics(days)
            }
        }
        let scans = Arc::new(AtomicUsize::new(0));
        let provider = Flicker {
            ticks: Arc::new(AtomicUsize::new(0)),
            scans: scans.clone(),
        };
        let (tx, rx) = mpsc::channel();
        let (events, received) = mpsc::channel();
        let thread = thread::spawn(move || {
            run_usage_task(
                provider,
                30,
                Duration::from_secs(600),
                true,
                rx,
                events,
                true,
            )
        });
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if matches!(
                received.recv_timeout(Duration::from_millis(50)),
                Ok(WorkerEvent::RequestFinished(RequestKind::Usage))
            ) && scans.load(Ordering::SeqCst) >= 1
            {
                break;
            }
        }
        thread::sleep(Duration::from_millis(80));
        tx.send(WorkerCommand::Shutdown).unwrap();
        thread.join().unwrap();
        assert_eq!(scans.load(Ordering::SeqCst), 1);
    }

    struct MultiPoolActivator {
        calls: Vec<ActivationPool>,
        fail_pool: Option<ActivationPool>,
    }

    impl MultiPoolActivator {
        fn new() -> Self {
            Self {
                calls: Vec::new(),
                fail_pool: None,
            }
        }
    }

    impl Activator for MultiPoolActivator {
        fn activate(&mut self) -> Result<()> {
            self.activate_pool(ActivationPool::Primary)
        }

        fn activate_pool(&mut self, pool: ActivationPool) -> Result<()> {
            self.calls.push(pool);
            if self.fail_pool == Some(pool) {
                Err(anyhow!("failed {pool:?}"))
            } else {
                Ok(())
            }
        }

        fn supports_secondary_pool(&self) -> bool {
            true
        }

        fn activates_only_when_inactive(&self) -> bool {
            true
        }

        fn provider_kind(&self) -> Option<crate::providers::registry::ProviderKind> {
            Some(crate::providers::registry::ProviderKind::Antigravity)
        }
    }

    fn antigravity_limits(
        gemini_5h: LimitWindow,
        third_party_5h: LimitWindow,
        gemini_weekly_used: u8,
        third_party_weekly_used: u8,
    ) -> RateLimits {
        use crate::providers::registry::{
            ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID, ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID,
        };
        use crate::quota::limits::AdditionalLimit;
        RateLimits {
            primary: gemini_5h,
            secondary: third_party_5h,
            sampled_at: Utc::now(),
            additional_limits: vec![
                AdditionalLimit {
                    id: ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID.into(),
                    title: "Gemini weekly".into(),
                    window: LimitWindow {
                        used_percent: Some(gemini_weekly_used),
                        resets_at: Some(Utc::now() + ChronoDuration::days(3)),
                        duration_minutes: Some(10_080),
                    },
                },
                AdditionalLimit {
                    id: ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID.into(),
                    title: "Claude + GPT weekly".into(),
                    window: LimitWindow {
                        used_percent: Some(third_party_weekly_used),
                        resets_at: Some(Utc::now() + ChronoDuration::days(3)),
                        duration_minutes: Some(10_080),
                    },
                },
            ],
            ..RateLimits::default()
        }
    }

    fn agy_5h_window(used_percent: u8, resets_at: Option<chrono::DateTime<Utc>>) -> LimitWindow {
        LimitWindow {
            used_percent: Some(used_percent),
            resets_at,
            duration_minutes: Some(300),
        }
    }

    #[test]
    fn antigravity_rejects_unavailable_sessions_after_activation() {
        let active = agy_5h_window(1, Some(Utc::now() + ChronoDuration::hours(4)));
        for (session, weekly_used) in [
            (LimitWindow::default(), 100),
            (LimitWindow::default(), 10),
            (agy_5h_window(0, None), 10),
            (
                agy_5h_window(0, Some(Utc::now() - ChronoDuration::minutes(1))),
                10,
            ),
            (active.clone(), 98),
            (active.clone(), 100),
            (agy_5h_window(100, active.resets_at), 10),
        ] {
            let mut activator = MultiPoolActivator::new();
            let events = tick(
                &mut ScriptedProvider::new(vec![
                    antigravity_limits(agy_5h_window(0, None), active.clone(), 10, 10),
                    antigravity_limits(session, active.clone(), weekly_used, 10),
                ]),
                Some(&mut activator),
                &mut ActivationState::default(),
                true,
                false,
                &[],
                &[],
            )
            .unwrap();
            assert!(events.iter().any(|event| matches!(
                event,
                WorkerEvent::ActivationFailed(ActivationPool::Primary, _)
            )));
            assert!(
                !events
                    .iter()
                    .any(|event| matches!(event, WorkerEvent::ActivationSucceeded(_)))
            );
        }
    }

    #[test]
    fn antigravity_pools_activate_independently_and_respect_own_weekly_quotas() {
        let inactive = agy_5h_window(0, None);
        let full_active = agy_5h_window(100, Some(Utc::now() + ChronoDuration::hours(4)));

        // Gemini inactive + 3p-5h at 100% must still activate Gemini (primary),
        // because 3p-5h is NOT Gemini's weekly quota.
        let mut activator = MultiPoolActivator::new();
        let mut state = ActivationState::default();
        let events = tick(
            &mut ScriptedProvider::new(vec![
                antigravity_limits(inactive.clone(), full_active.clone(), 20, 100),
                antigravity_limits(
                    agy_5h_window(0, Some(Utc::now() + ChronoDuration::hours(5))),
                    full_active.clone(),
                    20,
                    100,
                ),
            ]),
            Some(&mut activator),
            &mut state,
            true,
            true,
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(activator.calls, vec![ActivationPool::Primary]);
        assert!(matches!(events.last(), Some(WorkerEvent::LimitsUpdated(_))));

        // Exhausted antigravity-gemini-weekly blocks primary, while secondary
        // activates independently when enabled.
        let mut activator = MultiPoolActivator::new();
        let mut state = ActivationState::default();
        tick(
            &mut ScriptedProvider::new(vec![
                antigravity_limits(inactive.clone(), inactive.clone(), 100, 10),
                antigravity_limits(
                    inactive.clone(),
                    agy_5h_window(0, Some(Utc::now() + ChronoDuration::hours(5))),
                    100,
                    10,
                ),
            ]),
            Some(&mut activator),
            &mut state,
            true,
            true,
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(activator.calls, vec![ActivationPool::Secondary]);

        // Secondary toggle off prevents Claude + GPT activation even when both
        // pools are inactive and primary toggle is on.
        let mut activator = MultiPoolActivator::new();
        let mut state = ActivationState::default();
        tick(
            &mut ScriptedProvider::new(vec![
                antigravity_limits(inactive.clone(), inactive.clone(), 10, 10),
                antigravity_limits(
                    agy_5h_window(0, Some(Utc::now() + ChronoDuration::hours(5))),
                    inactive,
                    10,
                    10,
                ),
            ]),
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(activator.calls, vec![ActivationPool::Primary]);
    }

    #[test]
    fn antigravity_schedules_and_partial_failures_track_each_pool_separately() {
        use crate::settings::ActivationTarget;

        let past_local = (Utc::now() - ChronoDuration::minutes(1)).with_timezone(&Local);
        let past_day = past_local.weekday().num_days_from_monday() as u8;
        let past_minutes = (past_local.hour() * 60 + past_local.minute()) as u16;
        let inactive = agy_5h_window(0, None);
        let schedule = ScheduledActivation {
            id: "agy-both".into(),
            provider_id: "antigravity".into(),
            weekday: past_day,
            weekdays: vec![past_day],
            time_minutes: past_minutes,
            enabled: true,
            target: ActivationTarget::Both,
        };

        let mut activator = MultiPoolActivator::new();
        activator.fail_pool = Some(ActivationPool::Secondary);
        let mut state = ActivationState::default();
        let active = agy_5h_window(1, Some(Utc::now() + ChronoDuration::hours(4)));
        let events = tick(
            &mut ScriptedProvider::new(vec![
                antigravity_limits(inactive.clone(), inactive.clone(), 10, 10),
                antigravity_limits(active.clone(), inactive.clone(), 10, 10),
            ]),
            Some(&mut activator),
            &mut state,
            false,
            false,
            std::slice::from_ref(&schedule),
            &[],
        )
        .unwrap();
        assert_eq!(
            activator.calls,
            vec![ActivationPool::Primary, ActivationPool::Secondary]
        );
        assert!(events.iter().any(|event| matches!(
            event,
            WorkerEvent::ActivationSucceeded(ActivationPool::Primary)
        )));
        assert!(events.iter().any(|event| matches!(
            event,
            WorkerEvent::ActivationFailed(ActivationPool::Secondary, _)
        )));

        // Retry on the next tick runs only the failed secondary pool; primary
        // stays recorded as fired.
        activator.calls.clear();
        activator.fail_pool = None;
        let events = tick(
            &mut ScriptedProvider::new(vec![
                antigravity_limits(active.clone(), inactive, 10, 10),
                antigravity_limits(active.clone(), active, 10, 10),
            ]),
            Some(&mut activator),
            &mut state,
            false,
            false,
            std::slice::from_ref(&schedule),
            &[],
        )
        .unwrap();
        assert_eq!(activator.calls, vec![ActivationPool::Secondary]);
        assert!(events.iter().any(|event| matches!(
            event,
            WorkerEvent::ActivationSucceeded(ActivationPool::Secondary)
        )));

        // A 6-hour schedule guard on Primary must not block Secondary auto-activation.
        let future_local = (Utc::now() + ChronoDuration::hours(2)).with_timezone(&Local);
        let future_day = future_local.weekday().num_days_from_monday() as u8;
        let future_minutes = (future_local.hour() * 60 + future_local.minute()) as u16;
        let primary_guard = ScheduledActivation {
            id: "agy-prim-guard".into(),
            provider_id: "antigravity".into(),
            weekday: future_day,
            weekdays: vec![future_day],
            time_minutes: future_minutes,
            enabled: true,
            target: ActivationTarget::Primary,
        };
        let mut guarded_activator = MultiPoolActivator::new();
        let mut clean_state = ActivationState::default();
        tick(
            &mut ScriptedProvider::new(vec![antigravity_limits(
                agy_5h_window(0, None),
                agy_5h_window(0, None),
                10,
                10,
            )]),
            Some(&mut guarded_activator),
            &mut clean_state,
            true,
            true,
            &[primary_guard],
            &[],
        )
        .unwrap();
        assert_eq!(guarded_activator.calls, vec![ActivationPool::Secondary]);
    }

    #[test]
    fn antigravity_sliding_windows_confirm_both_pools_and_stay_settled() {
        let s1 = Utc::now() - ChronoDuration::minutes(2);
        let s2 = s1 + ChronoDuration::seconds(30);
        let s3 = s2 + ChronoDuration::seconds(30);
        let sliding = |sampled_at: chrono::DateTime<Utc>, primary_on: bool, secondary_on: bool| {
            let mut limits = antigravity_limits(
                agy_5h_window(
                    0,
                    Some(sampled_at + ChronoDuration::hours(5) + ChronoDuration::minutes(1)),
                ),
                agy_5h_window(
                    0,
                    Some(sampled_at + ChronoDuration::hours(5) + ChronoDuration::minutes(1)),
                ),
                10,
                10,
            );
            limits.sampled_at = sampled_at;
            limits.primary_window_is_unactivated = primary_on;
            limits.secondary_window_is_unactivated = secondary_on;
            limits
        };
        let frozen_reset = s3 + ChronoDuration::hours(5) + ChronoDuration::minutes(1);
        let frozen_sample = |sampled_at: chrono::DateTime<Utc>| {
            let mut limits = antigravity_limits(
                agy_5h_window(0, Some(frozen_reset)),
                agy_5h_window(0, Some(frozen_reset)),
                10,
                10,
            );
            limits.sampled_at = sampled_at;
            limits.primary_window_is_unactivated = true;
            limits.secondary_window_is_unactivated = true;
            limits
        };

        let mut provider = ScriptedProvider::new(vec![
            sliding(s1, true, true),
            sliding(s2, true, true),
            sliding(s3, true, true),
            // Two confirmation reads after Primary activates (secondary still unactivated until its turn).
            frozen_sample(s3 + ChronoDuration::seconds(5)),
            frozen_sample(s3 + ChronoDuration::seconds(15)),
            // Two confirmation reads after Secondary activates.
            frozen_sample(s3 + ChronoDuration::seconds(20)),
            frozen_sample(s3 + ChronoDuration::seconds(30)),
            // Poll 4: both pools stay frozen at 0% and still within 5m of +5h.
            frozen_sample(s3 + ChronoDuration::seconds(60)),
        ]);
        let mut activator = MultiPoolActivator::new();
        let mut state = ActivationState::default();
        let configured = Duration::from_secs(15 * 60);

        tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            true,
            &[],
            &[],
        )
        .unwrap();
        assert!(activator.calls.is_empty());
        assert_eq!(
            effective_limit_poll_interval(configured, true, true, &state, s1),
            UNACTIVATED_CONFIRMATION_INTERVAL
        );

        tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            true,
            &[],
            &[],
        )
        .unwrap();
        assert!(activator.calls.is_empty());

        let events = tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            true,
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(
            activator.calls,
            vec![ActivationPool::Primary, ActivationPool::Secondary]
        );
        assert!(events.iter().any(|event| matches!(
            event,
            WorkerEvent::ActivationSucceeded(ActivationPool::Primary)
        )));
        assert!(events.iter().any(|event| matches!(
            event,
            WorkerEvent::ActivationSucceeded(ActivationPool::Secondary)
        )));
        assert_eq!(
            effective_limit_poll_interval(configured, true, true, &state, s3),
            configured
        );

        // Poll 4 neither double-activates nor drops back to 30s probing.
        activator.calls.clear();
        tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            true,
            &[],
            &[],
        )
        .unwrap();
        assert!(activator.calls.is_empty());
        assert_eq!(
            effective_limit_poll_interval(configured, true, true, &state, s3),
            configured
        );
    }

    #[test]
    fn antigravity_unconfirmed_sliding_activation_emits_provider_message_and_cools_down() {
        let s1 = Utc::now() - ChronoDuration::minutes(2);
        let s2 = s1 + ChronoDuration::seconds(30);
        let s3 = s2 + ChronoDuration::seconds(30);
        let sliding_primary = |sampled_at: chrono::DateTime<Utc>| {
            let mut limits = antigravity_limits(
                agy_5h_window(
                    0,
                    Some(sampled_at + ChronoDuration::hours(5) + ChronoDuration::minutes(1)),
                ),
                agy_5h_window(50, Some(sampled_at + ChronoDuration::hours(3))),
                10,
                10,
            );
            limits.sampled_at = sampled_at;
            limits.primary_window_is_unactivated = true;
            limits
        };

        let mut provider = ScriptedProvider::new(vec![
            sliding_primary(s1),
            sliding_primary(s2),
            sliding_primary(s3),
            sliding_primary(s3 + ChronoDuration::seconds(10)),
            sliding_primary(s3 + ChronoDuration::seconds(20)),
        ]);
        let mut activator = MultiPoolActivator::new();
        let mut state = ActivationState::default();
        let configured = Duration::from_secs(15 * 60);

        for _ in 0..2 {
            tick(
                &mut provider,
                Some(&mut activator),
                &mut state,
                true,
                false,
                &[],
                &[],
            )
            .unwrap();
        }
        let events = tick(
            &mut provider,
            Some(&mut activator),
            &mut state,
            true,
            false,
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(activator.calls, vec![ActivationPool::Primary]);
        assert!(events.iter().any(|event| matches!(
            event,
            WorkerEvent::ActivationFailed(ActivationPool::Primary, message)
                if message == "Antigravity 5-hour session window is still inactive"
        )));
        assert_eq!(
            effective_limit_poll_interval(configured, true, false, &state, Utc::now()),
            configured
        );
    }

    #[test]
    fn antigravity_frozen_zero_percent_window_with_old_baseline_never_activates() {
        let mut state = ActivationState::default();
        let old_reset = Utc::now() - ChronoDuration::hours(1);
        state.observe(&agy_5h_window(25, Some(old_reset)), false, old_reset);

        let now = Utc::now();
        let frozen_reset = now + ChronoDuration::hours(5) + ChronoDuration::minutes(1);
        let sample = |sampled_at: chrono::DateTime<Utc>, jitter_secs: i64| {
            let mut limits = antigravity_limits(
                agy_5h_window(0, Some(frozen_reset + ChronoDuration::seconds(jitter_secs))),
                agy_5h_window(50, Some(sampled_at + ChronoDuration::hours(3))),
                10,
                10,
            );
            limits.sampled_at = sampled_at;
            limits.primary_window_is_unactivated = true;
            limits
        };

        let mut provider = ScriptedProvider::new(vec![
            sample(now, 0),
            sample(now + ChronoDuration::seconds(30), 1),
            sample(now + ChronoDuration::seconds(60), 0),
        ]);
        let mut activator = MultiPoolActivator::new();

        for _ in 0..3 {
            tick(
                &mut provider,
                Some(&mut activator),
                &mut state,
                true,
                false,
                &[],
                &[],
            )
            .unwrap();
        }
        assert!(activator.calls.is_empty());
        assert!(!state.awaits_unactivated_confirmation());
    }
}
