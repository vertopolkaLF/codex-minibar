//! Automatic resets: spends a banked reset credit shortly before it expires
//! for instances that opted in, so an unused credit is never lost. Checks run
//! on the bridge thread; redemption uses the same account-scoped path as the
//! popup's Use button and runs off-thread.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use chrono::{DateTime, Utc};

use super::state::AppState;
use crate::app::event::AppEvent;
use crate::providers::instances::{Capabilities, ProviderId, ProviderInstance};
use crate::quota::banked_reset::{AutoResetChoice, Outcome};
use crate::quota::limits::{ProviderLimits, RateLimits};
use crate::settings::{AutoResetLead, Settings};

/// The bridge ticks every 16–250 ms; quota snapshots change far less often.
const CHECK_INTERVAL: Duration = Duration::from_secs(5);

/// A credit that could not be spent yet (nothing to reset, a failed request)
/// is retried at this cadence until it expires.
const RETRY_INTERVAL: Duration = Duration::from_secs(10 * 60);

/// How long before an automatic reset the user is warned about it.
const WARNING_LEAD: chrono::Duration = chrono::Duration::minutes(10);

/// The nearest-expiring credit and when it will be spent, provided spending
/// it can clear something. An untouched quota has nothing to reset.
fn schedule(limits: &RateLimits, lead: AutoResetLead) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    if limits.available_reset_count() == 0 {
        return None;
    }
    let expires_at = limits.next_reset_credit_expiration()?;
    let used = [&limits.primary, &limits.secondary]
        .into_iter()
        .any(|window| window.used_percent.is_some_and(|percent| percent > 0));
    used.then(|| {
        (
            expires_at,
            expires_at - chrono::Duration::minutes(lead.minutes()),
        )
    })
}

/// Whether the credit is inside the lead window and should be spent now.
pub(super) fn due(limits: &RateLimits, lead: AutoResetLead, now: DateTime<Utc>) -> bool {
    schedule(limits, lead).is_some_and(|(expires_at, at)| at <= now && now < expires_at)
}

/// The planned spend time when it is close enough to warn about, and the
/// credit expiry identifying that one warning.
fn upcoming(
    limits: &RateLimits,
    lead: AutoResetLead,
    now: DateTime<Utc>,
) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    schedule(limits, lead).filter(|(_, at)| now < *at && *at - now <= WARNING_LEAD)
}

/// `MINIBAR_AUTO_RESET_DRY_RUN=1` runs the whole schedule against live
/// quotas but never redeems: it logs and toasts what would have happened.
fn dry_run_requested() -> bool {
    std::env::var_os("MINIBAR_AUTO_RESET_DRY_RUN").is_some_and(|value| value != "0")
}

// Persist only an opaque fingerprint, never account names or grant IDs.
fn credit_key(instance: &ProviderInstance, limits: &RateLimits) -> Option<String> {
    use sha2::{Digest, Sha256};
    let expires_at = limits.next_reset_credit_expiration()?;
    let identity = serde_json::to_vec(&(
        instance.id.as_str(),
        instance.credentials_revision,
        limits
            .quota_account
            .as_ref()
            .or(limits.account_name.as_ref()),
        limits.next_expiring_credit_id(),
        expires_at,
    ))
    .ok()?;
    Some(format!("{:x}", Sha256::digest(identity)))
}

type SkippedCredits = HashMap<String, DateTime<Utc>>;

fn load_skipped(path: &std::path::Path) -> anyhow::Result<SkippedCredits> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(HashMap::new()),
        Err(e) => Err(e.into()),
    }
}

fn save_skipped(path: &std::path::Path, skipped: &SkippedCredits) -> anyhow::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(
        path.parent().unwrap_or_else(|| std::path::Path::new(".")),
    )?;
    serde_json::to_writer(&mut file, skipped)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

pub(super) struct AutoReset {
    /// Snapshots sampled before this are cached from an earlier run. They may
    /// list a credit that is already spent, so they never trigger anything.
    started_at: DateTime<Utc>,
    next_check: Instant,
    last_attempt: HashMap<ProviderId, Instant>,
    running: Arc<Mutex<HashSet<ProviderId>>>,
    dry_run: bool,
    /// Dry run only: the last logged planned time per provider.
    planned: HashMap<ProviderId, Option<DateTime<Utc>>>,
    warned: HashMap<ProviderId, String>,
    skipped: SkippedCredits,
    skipped_path: Option<std::path::PathBuf>,
}

impl AutoReset {
    pub(super) fn new() -> Self {
        let dry_run = dry_run_requested();
        if dry_run {
            crate::platform::logger::info("Automatic resets: dry run, no credit will be redeemed");
        }
        let persisted = crate::platform::paths::config_dir().and_then(|dir| {
            let path = dir.join("skipped-resets.json");
            let skipped = load_skipped(&path)?;
            Ok((path, skipped))
        });
        let (skipped_path, skipped) = match persisted {
            Ok((path, skipped)) => (Some(path), skipped),
            Err(error) => {
                crate::platform::logger::info(format!(
                    "Automatic resets disabled: cannot load skipped credits: {error:#}"
                ));
                (None, HashMap::new())
            }
        };
        Self {
            started_at: crate::quota::banked_reset::process_started_at(),
            next_check: Instant::now(),
            last_attempt: HashMap::new(),
            running: Arc::default(),
            dry_run,
            planned: HashMap::new(),
            warned: HashMap::new(),
            skipped,
            skipped_path,
        }
    }

    /// Providers to warn about an automatic reset, with minutes until it
    /// happens. Each credit is announced once.
    fn take_warnings(
        &mut self,
        settings: &Settings,
        limits: &ProviderLimits,
        utc_now: DateTime<Utc>,
    ) -> Vec<(ProviderId, i64, String)> {
        let mut warnings = Vec::new();
        if !settings.notifications.auto_reset_upcoming {
            return warnings;
        }
        for instance in settings.instances.iter().filter(|instance| {
            instance.enabled && instance.auto_reset && Capabilities::of(instance).auto_reset
        }) {
            let provider = instance.provider_id();
            let limits = limits.get(provider);
            if limits.sampled_at < self.started_at {
                continue;
            }
            let Some((_, at)) = upcoming(limits, settings.auto_reset_lead, utc_now) else {
                continue;
            };
            let Some(key) = credit_key(instance, limits) else {
                continue;
            };
            if !self.skipped.contains_key(&key) && self.warned.get(&provider) != Some(&key) {
                self.warned.insert(provider, key.clone());
                let seconds = (at - utc_now).num_seconds().max(1);
                warnings.push((provider, (seconds + 59) / 60, key));
            }
        }
        warnings
    }

    /// Instances whose credit should be spent now. Marks them attempted and
    /// running; the attempt must clear `running` when it ends.
    fn take_due(
        &mut self,
        settings: &Settings,
        limits: &ProviderLimits,
        now: Instant,
        utc_now: DateTime<Utc>,
    ) -> Vec<ProviderInstance> {
        let candidates = settings
            .instances
            .iter()
            .filter(|instance| {
                instance.enabled && instance.auto_reset && Capabilities::of(instance).auto_reset
            })
            .collect::<Vec<_>>();
        self.last_attempt
            .retain(|provider, _| candidates.iter().any(|i| i.provider_id() == *provider));
        let mut due_now = Vec::new();
        for instance in candidates {
            let provider = instance.provider_id();
            let limits = limits.get(provider);
            if self.dry_run {
                self.log_plan(provider, limits, settings.auto_reset_lead);
            }
            if limits.sampled_at < self.started_at
                || !due(limits, settings.auto_reset_lead, utc_now)
                || credit_key(instance, limits).is_none_or(|key| self.skipped.contains_key(&key))
                || self
                    .last_attempt
                    .get(&provider)
                    .is_some_and(|at| now.duration_since(*at) < RETRY_INTERVAL)
                || !self.running.lock().unwrap().insert(provider)
            {
                continue;
            }
            self.last_attempt.insert(provider, now);
            due_now.push(instance.clone());
        }
        due_now
    }

    /// Logs the planned redemption time whenever it changes.
    fn log_plan(&mut self, provider: ProviderId, limits: &RateLimits, lead: AutoResetLead) {
        let at = (limits.available_reset_count() > 0)
            .then(|| limits.next_reset_credit_expiration())
            .flatten()
            .map(|expires_at| expires_at - chrono::Duration::minutes(lead.minutes()));
        if self.planned.insert(provider, at) == Some(at) {
            return;
        }
        let name = provider.qualified_name();
        crate::platform::logger::info(match at {
            Some(at) => format!(
                "{name} automatic reset planned at {} (dry run)",
                at.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M")
            ),
            None => format!("{name} automatic reset: no expiring credit (dry run)"),
        });
    }

    /// Applies the answers given on the warning notification.
    fn apply_choices(
        &mut self,
        settings: &Settings,
        state: &Arc<AppState>,
        choices: impl IntoIterator<Item = (AutoResetChoice, Option<String>)>,
    ) {
        for (choice, announced) in choices {
            let provider = match choice {
                AutoResetChoice::Skip(provider) | AutoResetChoice::ApplyNow(provider) => provider,
            };
            let Some(instance) = settings.instance(provider).filter(|instance| {
                instance.enabled && instance.auto_reset && Capabilities::of(instance).auto_reset
            }) else {
                continue;
            };
            let limits = state.current_provider_limits(provider);
            let Some(key) = credit_key(instance, &limits) else {
                continue;
            };
            if announced.is_some_and(|expected| expected != key)
                || limits.sampled_at < self.started_at
            {
                continue;
            }
            let Some(expires_at) = limits
                .next_reset_credit_expiration()
                .filter(|expiry| *expiry > Utc::now())
            else {
                continue;
            };
            match choice {
                AutoResetChoice::Skip(_) => {
                    self.skipped.retain(|_, expiry| *expiry > Utc::now());
                    self.skipped.insert(key, expires_at);
                    if let Some(path) = &self.skipped_path
                        && let Err(error) = save_skipped(path, &self.skipped)
                    {
                        crate::platform::logger::info(format!(
                            "Failed to save skipped credit: {error:#}"
                        ));
                        crate::surfaces::notifications::show_error(
                            &provider.qualified_name(),
                            &error.to_string(),
                        );
                    }
                }
                AutoResetChoice::ApplyNow(_) => {
                    if self.skipped.contains_key(&key)
                        || !self.running.lock().unwrap().insert(provider)
                    {
                        continue;
                    }
                    self.last_attempt.insert(provider, Instant::now());
                    self.spawn_attempt(instance.clone(), &limits, state, true);
                }
            }
        }
    }

    pub(super) fn poll(&mut self, settings: &Settings, state: &Arc<AppState>) {
        if self.skipped_path.is_none() {
            return;
        }
        self.apply_choices(settings, state, crate::quota::banked_reset::take_choices());
        let now = Instant::now();
        if now < self.next_check {
            return;
        }
        self.next_check = now + CHECK_INTERVAL;
        if !settings
            .instances
            .iter()
            .any(|instance| instance.auto_reset)
        {
            self.last_attempt.clear();
            return;
        }
        let limits = state.current_limits();
        let utc_now = Utc::now();
        for (provider, minutes, key) in self.take_warnings(settings, &limits, utc_now) {
            use crate::surfaces::notifications::{
                LimitFocus, Notification, NotificationAction, NotificationKind,
            };
            crate::platform::logger::info(format!(
                "{} automatic reset in {minutes} min",
                provider.qualified_name()
            ));
            // The quotas show what the reset is about to clear.
            crate::surfaces::notifications::notify(
                Notification::limit(
                    NotificationKind::Warning,
                    &crate::i18n::format(
                        "banked-reset-applies-in-minutes",
                        &[("minutes", minutes.to_string())],
                    ),
                    &provider.qualified_name(),
                    provider,
                    limits.get(provider),
                    LimitFocus::Primary,
                )
                .with_action(
                    crate::i18n::tr("apply-reset-now"),
                    NotificationAction::AnnouncedReset(
                        AutoResetChoice::ApplyNow(provider),
                        key.clone(),
                    ),
                )
                .with_action(
                    crate::i18n::tr("skip-automatic-reset"),
                    NotificationAction::AnnouncedReset(AutoResetChoice::Skip(provider), key),
                ),
            );
        }
        for instance in self.take_due(settings, &limits, now, utc_now) {
            let sample = limits.get(instance.provider_id());
            self.spawn_attempt(instance, sample, state, false);
        }
    }

    /// Redeems off-thread. `manual` attempts come from "Apply now" and report
    /// every outcome; scheduled ones stay quiet unless the reset applied.
    fn spawn_attempt(
        &self,
        instance: ProviderInstance,
        sample: &RateLimits,
        state: &Arc<AppState>,
        manual: bool,
    ) {
        let expected = credit_key(&instance, sample);
        let grant = sample.next_expiring_credit_id().map(str::to_owned);
        use crate::surfaces::notifications::{NotificationKind, show_kind};
        let provider = instance.provider_id();
        let running = Arc::clone(&self.running);
        let state = Arc::clone(state);
        let dry_run = self.dry_run;
        let applied_title = crate::i18n::tr(if manual {
            "banked-reset-applied"
        } else {
            "banked-reset-applied-automatically"
        });
        thread::spawn(move || {
            let name = provider.qualified_name();
            if dry_run {
                crate::platform::logger::info(format!("{name} reset would apply now (dry run)"));
                show_kind(
                    NotificationKind::Info,
                    &format!("[Dry run] {applied_title}"),
                    &name,
                );
                running.lock().unwrap().remove(&provider);
                return;
            }
            let current = state.current_provider_limits(provider);
            if expected.is_none()
                || credit_key(&instance, &current) != expected
                || current
                    .next_reset_credit_expiration()
                    .is_none_or(|expiry| expiry <= Utc::now())
                || current.available_reset_count() == 0
            {
                running.lock().unwrap().remove(&provider);
                return;
            }
            crate::platform::logger::info(if manual {
                format!("{name} applying banked reset from the notification")
            } else {
                format!("{name} banked reset expires soon; applying it automatically")
            });
            let result = crate::providers::drivers::consume_reset(&instance, grant.as_deref());
            match &result {
                Ok((Outcome::Reset, _)) => {
                    crate::platform::logger::info(format!("{name} banked reset applied"));
                    state.record_banked_reset_use(provider);
                    show_kind(NotificationKind::Reset, applied_title, &name);
                }
                Ok((outcome, _)) => {
                    let message = crate::i18n::tr(outcome.message_key());
                    crate::platform::logger::info(format!(
                        "{name} banked reset not applied: {message}"
                    ));
                    if manual {
                        show_kind(NotificationKind::Warning, &name, message);
                    }
                }
                Err(error) => {
                    crate::platform::logger::info(format!("{name} banked reset failed: {error}"));
                    if manual {
                        show_kind(NotificationKind::Error, &name, &error.to_string());
                    }
                }
            }
            // The worker revision check drops this snapshot if the
            // instance's login changed while the request ran.
            if let Ok((_, Ok(limits))) = result {
                let _ = state.worker_events_tx.send(AppEvent::limits(
                    provider,
                    instance.credentials_revision,
                    limits,
                ));
            }
            // Sibling instances sharing the account see the spent credit.
            state.refresh_all();
            running.lock().unwrap().remove(&provider);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::instances::InstanceSource;
    use crate::providers::registry::ProviderKind;
    use crate::quota::limits::{LimitWindow, RateLimitResetCredit, RateLimitResetCreditsSummary};

    fn limits(used: u8, expires_in: chrono::Duration, now: DateTime<Utc>) -> RateLimits {
        RateLimits {
            primary: LimitWindow {
                used_percent: Some(used),
                ..LimitWindow::default()
            },
            reset_credits: Some(RateLimitResetCreditsSummary {
                next_credit_id: None,
                available_count: 1,
                credits: vec![RateLimitResetCredit {
                    status: "available".into(),
                    expires_at: Some(now + expires_in),
                    ..RateLimitResetCredit::default()
                }],
            }),
            ..RateLimits::default()
        }
    }

    fn instance(driver: ProviderKind, enabled: bool, auto_reset: bool) -> ProviderInstance {
        ProviderInstance {
            enabled,
            auto_reset,
            ..ProviderInstance::primary(driver)
        }
    }

    fn settings_with(instance: ProviderInstance) -> Settings {
        Settings {
            instances: vec![instance],
            auto_reset_lead: AutoResetLead::Minutes30,
            ..Settings::default()
        }
    }

    fn scheduler() -> AutoReset {
        AutoReset {
            started_at: DateTime::<Utc>::MIN_UTC,
            next_check: Instant::now(),
            last_attempt: HashMap::new(),
            running: Arc::default(),
            dry_run: false,
            planned: HashMap::new(),
            warned: HashMap::new(),
            skipped: HashMap::new(),
            skipped_path: None,
        }
    }

    #[test]
    fn cached_snapshot_from_an_earlier_run_never_triggers() {
        let utc = Utc::now();
        let codex = instance(ProviderKind::Codex, true, true);
        let provider = codex.provider_id();
        let settings = settings_with(codex);
        let mut auto = AutoReset {
            started_at: utc,
            ..scheduler()
        };
        let mut cached = limits(40, chrono::Duration::minutes(5), utc);
        cached.sampled_at = utc - chrono::Duration::minutes(1);
        let stale = ProviderLimits::from_entries([(provider, cached.clone())]);
        let now = Instant::now();
        assert!(auto.take_due(&settings, &stale, now, utc).is_empty());
        assert!(auto.take_warnings(&settings, &stale, utc).is_empty());
        cached.sampled_at = utc;
        let live = ProviderLimits::from_entries([(provider, cached)]);
        assert_eq!(auto.take_due(&settings, &live, now, utc).len(), 1);
    }

    #[test]
    fn skipped_credit_is_not_spent_but_the_next_one_is() {
        let utc = Utc::now();
        let codex = instance(ProviderKind::Codex, true, true);
        let provider = codex.provider_id();
        let settings = settings_with(codex);
        let soon = limits(40, chrono::Duration::minutes(10), utc);
        let mut auto = scheduler();
        let key = credit_key(&settings.instances[0], &soon).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("skips.json");
        auto.skipped_path = Some(path.clone());
        let state = Arc::new(crate::app::state::idle_state());
        *state.limits.lock().unwrap() = ProviderLimits::from_entries([(provider, soon.clone())]);
        let stale = credit_key(
            &settings.instances[0],
            &limits(40, chrono::Duration::minutes(1), utc),
        );
        auto.apply_choices(
            &settings,
            &state,
            [(AutoResetChoice::Skip(provider), stale)],
        );
        assert!(
            auto.skipped.is_empty(),
            "an old warning must not cancel a newer credit"
        );
        auto.apply_choices(
            &settings,
            &state,
            [(AutoResetChoice::Skip(provider), Some(key.clone()))],
        );
        let mut auto = AutoReset {
            skipped: load_skipped(&path).unwrap(),
            ..scheduler()
        };
        let mut changed = soon.clone();
        changed.quota_account = Some("other".into());
        assert_ne!(credit_key(&settings.instances[0], &changed).unwrap(), key);
        let mut relogin = settings.instances[0].clone();
        relogin.credentials_revision += 1;
        assert_ne!(credit_key(&relogin, &soon).unwrap(), key);
        let now = Instant::now();
        let skipped = ProviderLimits::from_entries([(provider, soon)]);
        assert!(auto.take_due(&settings, &skipped, now, utc).is_empty());
        let next = ProviderLimits::from_entries([(
            provider,
            limits(40, chrono::Duration::minutes(5), utc),
        )]);
        assert_eq!(auto.take_due(&settings, &next, now, utc).len(), 1);
    }

    #[test]
    fn warns_once_within_ten_minutes_of_the_planned_reset() {
        let utc = Utc::now();
        let codex = instance(ProviderKind::Codex, true, true);
        let provider = codex.provider_id();
        let mut settings = settings_with(codex);
        settings.notifications.auto_reset_upcoming = true;
        let at =
            |expires_in| ProviderLimits::from_entries([(provider, limits(40, expires_in, utc))]);
        let mut auto = scheduler();
        let early = at(chrono::Duration::minutes(42));
        assert!(auto.take_warnings(&settings, &early, utc).is_empty());
        let soon = at(chrono::Duration::minutes(39));
        settings.notifications.auto_reset_upcoming = false;
        assert!(auto.take_warnings(&settings, &soon, utc).is_empty());
        settings.notifications.auto_reset_upcoming = true;
        assert_eq!(
            auto.take_warnings(&settings, &soon, utc),
            vec![(
                provider,
                9,
                credit_key(&settings.instances[0], soon.get(provider)).unwrap()
            )]
        );
        assert!(auto.take_warnings(&settings, &soon, utc).is_empty());
        // Already due: the reset itself is the notification.
        let mut fresh = scheduler();
        let due_now = at(chrono::Duration::minutes(20));
        assert!(fresh.take_warnings(&settings, &due_now, utc).is_empty());
    }

    #[test]
    fn due_only_for_a_used_quota_with_a_credit_inside_the_lead_window() {
        let now = Utc::now();
        let minutes = chrono::Duration::minutes;
        let mut spent = limits(40, minutes(5), now);
        spent.reset_credits.as_mut().unwrap().available_count = 0;
        let cases = [
            (
                "inside the lead",
                limits(40, minutes(20), now),
                AutoResetLead::Minutes30,
                true,
            ),
            (
                "before the lead",
                limits(40, minutes(45), now),
                AutoResetLead::Minutes30,
                false,
            ),
            (
                "credit expired",
                limits(40, minutes(-1), now),
                AutoResetLead::Minutes30,
                false,
            ),
            (
                "long lead",
                limits(40, chrono::Duration::hours(20), now),
                AutoResetLead::Hours24,
                true,
            ),
            (
                "untouched quota",
                limits(0, minutes(5), now),
                AutoResetLead::Hour1,
                false,
            ),
            ("no credit left", spent, AutoResetLead::Hour1, false),
        ];
        for (name, limits, lead, expected) in cases {
            assert_eq!(due(&limits, lead, now), expected, "{name}");
        }
    }

    #[test]
    fn take_due_fires_once_then_waits_for_the_retry_interval() {
        let utc = Utc::now();
        let codex = instance(ProviderKind::Codex, true, true);
        let provider = codex.provider_id();
        let settings = settings_with(codex);
        let limits = ProviderLimits::from_entries([(
            provider,
            limits(40, chrono::Duration::minutes(10), utc),
        )]);
        let mut auto = scheduler();
        let start = Instant::now();

        assert_eq!(auto.take_due(&settings, &limits, start, utc).len(), 1);
        // Still running: never a second concurrent attempt.
        assert!(auto.take_due(&settings, &limits, start, utc).is_empty());
        auto.running.lock().unwrap().remove(&provider);
        // Finished, but still inside the retry interval.
        let soon = start + Duration::from_secs(60);
        assert!(auto.take_due(&settings, &limits, soon, utc).is_empty());
        let later = start + RETRY_INTERVAL;
        assert_eq!(auto.take_due(&settings, &limits, later, utc).len(), 1);
    }

    #[test]
    fn take_due_skips_instances_that_cannot_or_did_not_opt_in() {
        let utc = Utc::now();
        let soon = limits(40, chrono::Duration::minutes(10), utc);
        let now = Instant::now();
        let manual_claude = ProviderInstance {
            source: InstanceSource::Manual,
            ..instance(ProviderKind::Claude, true, true)
        };
        for instance in [
            instance(ProviderKind::Codex, true, false),
            instance(ProviderKind::Codex, false, true),
            instance(ProviderKind::Cursor, true, true),
            manual_claude,
        ] {
            let limits = ProviderLimits::from_entries([(instance.provider_id(), soon.clone())]);
            let settings = settings_with(instance);
            assert!(
                scheduler()
                    .take_due(&settings, &limits, now, utc)
                    .is_empty()
            );
        }
    }
}
