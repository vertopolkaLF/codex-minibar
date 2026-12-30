//! The serial settings writer.
//!
//! Every change to the settings file, from any window or thread, goes through
//! one writer thread: each job reloads the file, applies its change,
//! normalizes and saves. Load-modify-save cycles never interleave or drop each
//! other's edits, and no UI or tray thread waits on disk I/O. Once the queue
//! drains, the committed snapshot goes to the listener installed at startup.
//!
//! [`queue`] is fire-and-forget. [`queue_fallible`] returns a [`Receiver`]
//! with the outcome, answered after the listener has seen the commit; UI
//! threads wait for it on a background executor. [`update_blocking`] waits in
//! place, for worker threads only.

use std::{
    collections::BTreeMap,
    sync::{
        LazyLock, Mutex, Once, OnceLock,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::JoinHandle,
};

use anyhow::Result;

use super::{PopupSurfaceVisibility, PopupVisibility, Settings};
use crate::providers::instances::ProviderInstance;

/// Runs after the writer thread finished a job and announced its commit.
type Reply = Box<dyn FnOnce() + Send>;
type Job = Box<dyn FnOnce() -> Reply + Send>;
type Listener = Box<dyn Fn(Settings) + Send + Sync>;

/// Jobs queued but not yet finished. While any are pending, open windows keep
/// their own snapshot so they never flicker back to an intermediate commit.
static PENDING: AtomicUsize = AtomicUsize::new(0);
static LISTENER: OnceLock<Listener> = OnceLock::new();
/// The newest commit the listener has not seen yet.
static UNANNOUNCED: Mutex<Option<Settings>> = Mutex::new(None);

struct Writer {
    jobs: Sender<Job>,
    thread: JoinHandle<()>,
}

impl Writer {
    fn finish(self) {
        // Closing the channel lets recv drain every accepted job before it
        // returns an error and the writer exits.
        drop(self.jobs);
        if self.thread.join().is_err() {
            crate::platform::logger::info("the settings writer stopped unexpectedly");
        }
    }
}

static WRITER: LazyLock<Mutex<Option<Writer>>> = LazyLock::new(|| {
    let (tx, rx) = mpsc::channel::<Job>();
    let spawned = std::thread::Builder::new()
        .name("settings-writer".into())
        .spawn(move || {
            while let Ok(job) = rx.recv() {
                // In unwind builds a panic drops the reply channel and the writer survives.
                // Release builds abort on panic.
                let reply = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job))
                    .unwrap_or_else(|_| {
                        crate::platform::logger::info(
                            "a settings write panicked; the writer keeps running",
                        );
                        Box::new(|| {})
                    });
                if PENDING.fetch_sub(1, Ordering::SeqCst) == 1 {
                    announce();
                }
                reply();
            }
        });
    Mutex::new(match spawned {
        Ok(thread) => Some(Writer { jobs: tx, thread }),
        Err(error) => {
            crate::platform::logger::info(format!("could not start the settings writer: {error}"));
            None
        }
    })
});

/// Stops accepting edits and waits for all accepted jobs. Only call when
/// exiting. Concurrent exit paths wait for the same drain to finish.
pub(crate) fn shutdown() {
    static SHUTDOWN: Once = Once::new();
    SHUTDOWN.call_once(|| {
        let writer = WRITER
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        if let Some(writer) = writer {
            writer.finish();
        }
    });
}

/// Installs the one listener that receives every committed snapshot.
pub fn listen(listener: impl Fn(Settings) + Send + Sync + 'static) {
    if LISTENER.set(Box::new(listener)).is_err() {
        crate::platform::logger::info("the settings listener was already installed");
    }
}

fn announce() {
    let committed = UNANNOUNCED
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take();
    if let (Some(settings), Some(listener)) = (committed, LISTENER.get()) {
        listener(settings);
    }
}

/// Runs `job` on the serial writer. If the writer is unavailable the job is
/// dropped, which closes any reply channel it owned.
fn submit(job: impl FnOnce() -> Reply + Send + 'static) {
    let writer = WRITER.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(writer) = writer.as_ref() {
        PENDING.fetch_add(1, Ordering::SeqCst);
        if writer.jobs.send(Box::new(job)).is_ok() {
            return;
        }
        PENDING.fetch_sub(1, Ordering::SeqCst);
    }
    crate::platform::logger::info("failed to queue a settings change: writer unavailable");
}

/// Queues an edit without waiting for it.
pub fn queue(edit: impl FnOnce(&mut Settings) + Send + 'static) {
    queue_result(move |settings| {
        edit(settings);
        Ok(())
    });
}

fn queue_result(update: impl FnOnce(&mut Settings) -> Result<()> + Send + 'static) {
    submit(move || {
        if let Err(error) = commit(update) {
            crate::platform::logger::info(format!("failed to save settings: {error:#}"));
        }
        Box::new(|| {})
    });
}

/// Applies `edit` to a window's own snapshot at once, so the change shows
/// before it commits, and queues the settings it changed as absolute values.
/// The edit runs only here, so a move or a toggle lands in the file exactly
/// as the window shows it. Returns the snapshot as it was before the edit.
pub fn edit_snapshot(local: &mut Settings, edit: impl FnOnce(&mut Settings)) -> Settings {
    let before = local.clone();
    edit(local);
    local.normalize_all();
    match Patch::between(&before, local) {
        Ok(patch) if patch.is_empty() => {}
        Ok(patch) => queue_result(move |settings| patch.apply(settings)),
        Err(error) => {
            *local = before.clone();
            crate::platform::logger::info(format!("failed to queue a settings edit: {error:#}"))
        }
    }
    before
}

/// Top-level settings an edit changed, with their new values (`None` when
/// the value is no longer written). Provider instances and popup visibility
/// merge by id so a background discovery survives an edit in a window with
/// an older snapshot.
struct Patch {
    changes: Vec<(String, Option<toml::Value>)>,
    /// The window's instances before and after the edit, if it changed them.
    instances: Option<(Vec<ProviderInstance>, Vec<ProviderInstance>)>,
    visibility: Option<(PopupVisibility, PopupVisibility)>,
}

impl Patch {
    fn between(before: &Settings, after: &Settings) -> Result<Self> {
        if before == after {
            return Ok(Self {
                changes: Vec::new(),
                instances: None,
                visibility: None,
            });
        }
        let instances = (before.instances != after.instances)
            .then(|| (before.instances.clone(), after.instances.clone()));
        let visibility = (before.popup_visibility != after.popup_visibility).then(|| {
            (
                before.popup_visibility.clone(),
                after.popup_visibility.clone(),
            )
        });
        let (before, after) = (scalar_document(before)?, scalar_document(after)?);
        let mut changes = after
            .iter()
            .filter(|(key, value)| before.get(*key) != Some(*value))
            .map(|(key, value)| (key.clone(), Some(value.clone())))
            .collect::<Vec<_>>();
        changes.extend(
            before
                .keys()
                .filter(|key| !after.contains_key(*key))
                .map(|key| (key.clone(), None)),
        );
        Ok(Self {
            changes,
            instances,
            visibility,
        })
    }

    fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.instances.is_none() && self.visibility.is_none()
    }

    fn apply(self, settings: &mut Settings) -> Result<()> {
        if !self.changes.is_empty() {
            let instances = std::mem::take(&mut settings.instances);
            let visibility = std::mem::take(&mut settings.popup_visibility);
            let unknown = std::mem::take(&mut settings.unknown_entries);
            let next = document(settings).and_then(|mut document| {
                for (key, value) in self.changes {
                    match value {
                        Some(value) => document.insert(key, value),
                        None => document.remove(&key),
                    };
                }
                Ok(toml::Value::Table(document).try_into::<Settings>()?)
            });
            match next {
                Ok(mut next) => {
                    next.instances = instances;
                    next.popup_visibility = visibility;
                    next.unknown_entries = unknown;
                    *settings = next;
                }
                Err(error) => {
                    settings.instances = instances;
                    settings.popup_visibility = visibility;
                    settings.unknown_entries = unknown;
                    return Err(error);
                }
            }
        }
        if let Some((before, after)) = self.instances {
            let committed = std::mem::take(&mut settings.instances);
            settings.instances = merge_instances(&before, &after, committed);
        }
        if let Some((before, after)) = self.visibility {
            merge_visibility(&mut settings.popup_visibility, &before, &after);
        }
        Ok(())
    }
}

fn merge_visibility(
    current: &mut PopupVisibility,
    before: &PopupVisibility,
    after: &PopupVisibility,
) {
    merge_entries(
        &mut current.bricks,
        &before.bricks,
        &after.bricks,
        PopupVisibility::default_brick_visibility,
        PopupVisibility::default_brick_visibility,
    );
    merge_scoped_entries(
        &mut current.instances,
        &before.instances,
        &after.instances,
        before,
        &current.bricks,
    );
    merge_scoped_entries(
        &mut current.groups,
        &before.groups,
        &after.groups,
        before,
        &current.bricks,
    );
}

fn merge_scoped_entries(
    current: &mut BTreeMap<String, BTreeMap<String, super::PopupSurfaceVisibility>>,
    before: &BTreeMap<String, BTreeMap<String, super::PopupSurfaceVisibility>>,
    after: &BTreeMap<String, BTreeMap<String, super::PopupSurfaceVisibility>>,
    original: &PopupVisibility,
    defaults: &BTreeMap<String, PopupSurfaceVisibility>,
) {
    let empty = BTreeMap::new();
    let ids = before
        .keys()
        .chain(after.keys().filter(|id| !before.contains_key(*id)));
    for id in ids {
        let old = before.get(id).unwrap_or(&empty);
        let new = after.get(id).unwrap_or(&empty);
        if old == new {
            continue;
        }
        let bricks = current.entry(id.clone()).or_default();
        merge_entries(
            bricks,
            old,
            new,
            |key| original.visibility_for(key),
            |key| {
                defaults
                    .get(key)
                    .copied()
                    .unwrap_or_else(|| PopupVisibility::default_brick_visibility(key))
            },
        );
        if bricks.is_empty() {
            current.remove(id);
        }
    }
}

fn merge_entries(
    current: &mut BTreeMap<String, PopupSurfaceVisibility>,
    before: &BTreeMap<String, PopupSurfaceVisibility>,
    after: &BTreeMap<String, PopupSurfaceVisibility>,
    inherited_before: impl Fn(&str) -> PopupSurfaceVisibility,
    inherited_now: impl Fn(&str) -> PopupSurfaceVisibility,
) {
    for key in before.keys().filter(|key| !after.contains_key(*key)) {
        current.remove(key);
    }
    for (key, value) in after
        .iter()
        .filter(|(key, value)| before.get(*key) != Some(*value))
    {
        let old = before
            .get(key)
            .copied()
            .unwrap_or_else(|| inherited_before(key));
        let mut merged = current
            .get(key)
            .copied()
            .unwrap_or_else(|| inherited_now(key));
        if old.all_tab != value.all_tab {
            merged.all_tab = value.all_tab;
        }
        if old.provider_tab != value.provider_tab {
            merged.provider_tab = value.provider_tab;
        }
        current.insert(key.clone(), merged);
    }
}

/// The committed instances with one window's edit applied: the window's
/// order; each instance it added; the fields it changed on top of the
/// committed version of each instance it edited; the committed version of
/// each one it left alone; and every instance committed elsewhere since its
/// snapshot, after the instance it followed there. Instances the window
/// removed stay removed, and so do instances removed elsewhere, even if the
/// window edited them.
fn merge_instances(
    before: &[ProviderInstance],
    after: &[ProviderInstance],
    committed: Vec<ProviderInstance>,
) -> Vec<ProviderInstance> {
    let find = |list: &[ProviderInstance], id: &str| list.iter().position(|item| item.id == id);
    let mut merged = after
        .iter()
        .filter_map(|edited| match find(before, &edited.id) {
            None => Some(edited.clone()),
            Some(index) => {
                let current = &committed[find(&committed, &edited.id)?];
                Some(if before[index] == *edited {
                    current.clone()
                } else {
                    merge_instance(&before[index], edited, current)
                })
            }
        })
        .collect::<Vec<_>>();
    // Only an explicit move may override a newer order. Keep additions in
    // their edited slots while restoring the committed order of shared ids.
    if before
        .iter()
        .filter(|i| find(after, &i.id).is_some())
        .map(|i| &i.id)
        .eq(after
            .iter()
            .filter(|i| find(before, &i.id).is_some())
            .map(|i| &i.id))
    {
        let mut order = committed
            .iter()
            .filter(|i| find(before, &i.id).is_some() && find(after, &i.id).is_some());
        for index in 0..merged.len() {
            if find(before, &merged[index].id).is_some()
                && let Some(next) = order.next()
                && let Some(at) = find(&merged, &next.id)
            {
                merged.swap(index, at);
            }
        }
    }
    for (index, instance) in committed.iter().enumerate() {
        if find(before, &instance.id).is_some() || find(&merged, &instance.id).is_some() {
            continue;
        }
        let at = committed[..index]
            .iter()
            .rev()
            .find_map(|previous| find(&merged, &previous.id))
            .map_or(0, |position| position + 1);
        merged.insert(at, instance.clone());
    }
    merged
}

/// `committed` with the fields the window changed from `before` to `edited`,
/// so a rename in a window with an older snapshot keeps a credential saved
/// meanwhile from elsewhere.
fn merge_instance(
    before: &ProviderInstance,
    edited: &ProviderInstance,
    committed: &ProviderInstance,
) -> ProviderInstance {
    let table = |instance: &ProviderInstance| match toml::Value::try_from(instance) {
        Ok(toml::Value::Table(table)) => Some(table),
        _ => None,
    };
    let (Some(before), Some(edited_table), Some(mut merged)) =
        (table(before), table(edited), table(committed))
    else {
        return edited.clone();
    };
    for (key, value) in &edited_table {
        if before.get(key) != Some(value) {
            merged.insert(key.clone(), value.clone());
        }
    }
    for key in before.keys() {
        if !edited_table.contains_key(key) {
            merged.remove(key);
        }
    }
    toml::Value::Table(merged)
        .try_into()
        .unwrap_or_else(|_| edited.clone())
}

fn scalar_document(settings: &Settings) -> Result<toml::map::Map<String, toml::Value>> {
    let mut stripped = settings.clone();
    stripped.instances.clear();
    stripped.popup_visibility = PopupVisibility::default();
    document(&stripped)
}

fn document(settings: &Settings) -> Result<toml::map::Map<String, toml::Value>> {
    match toml::Value::try_from(settings)? {
        toml::Value::Table(table) => Ok(table),
        _ => anyhow::bail!("settings did not serialize to a table"),
    }
}

/// Queues an edit that can fail and may return a value. The receiver yields
/// the outcome once the change is committed (or failed).
pub fn queue_fallible<T: Send + 'static>(
    update: impl FnOnce(&mut Settings) -> Result<T> + Send + 'static,
) -> Receiver<Result<T>> {
    let (reply, outcome) = mpsc::channel();
    submit(move || {
        let result = commit(update);
        Box::new(move || {
            let _ = reply.send(result);
        })
    });
    outcome
}

/// Blocks until a queued write finishes. Never on the GPUI or bridge thread.
pub fn wait<T>(outcome: Receiver<Result<T>>) -> Result<T> {
    outcome
        .recv()
        .map_err(|_| anyhow::anyhow!("the settings writer stopped before saving"))?
}

/// Commits `update` and waits for it. Never on the GPUI or bridge thread.
pub fn update_blocking<T: Send + 'static>(
    update: impl FnOnce(&mut Settings) -> Result<T> + Send + 'static,
) -> Result<T> {
    wait(queue_fallible(update))
}

pub fn has_pending() -> bool {
    PENDING.load(Ordering::SeqCst) > 0
}

/// The settings file as it is now, for a window that opens. Never writes.
pub fn read() -> Settings {
    match crate::platform::paths::settings().and_then(|path| Settings::read(&path)) {
        Ok(settings) => settings,
        Err(error) => {
            crate::platform::logger::info(format!("failed to read settings: {error:#}"));
            Settings::default()
        }
    }
}

/// Runs on the writer thread only. Saving the file is the transaction
/// boundary: once it succeeds the change counts, whatever its listeners do.
fn commit<T>(update: impl FnOnce(&mut Settings) -> Result<T>) -> Result<T> {
    let path = crate::platform::paths::settings()?;
    let mut settings = Settings::load_or_create(&path)?;
    let value = match apply_and_save(&mut settings, update, |next| next.save(&path)) {
        Ok(value) => value,
        Err(error) => {
            *UNANNOUNCED
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = Some(settings);
            return Err(error);
        }
    };
    *UNANNOUNCED
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(settings);
    Ok(value)
}

fn apply_and_save<T>(
    settings: &mut Settings,
    update: impl FnOnce(&mut Settings) -> Result<T>,
    save: impl FnOnce(&Settings) -> Result<()>,
) -> Result<T> {
    let mut next = settings.clone();
    let value = update(&mut next)?;
    next.normalize_all();
    save(&next)?;
    *settings = next;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn committed_snapshot_is_announced_only_after_the_job_finishes() {
        let (ready, started) = mpsc::channel();
        let (release, resume) = mpsc::channel::<()>();
        submit(move || {
            *UNANNOUNCED.lock().unwrap() = Some(Settings::default());
            ready.send(()).unwrap();
            resume.recv().unwrap();
            Box::new(|| {})
        });
        started.recv().unwrap();
        // A very fast commit must not reach the windows while that write is
        // still marked pending.
        assert!(has_pending());
        assert!(UNANNOUNCED.lock().unwrap().is_some());
        release.send(()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while UNANNOUNCED.lock().unwrap().is_some() {
            assert!(
                std::time::Instant::now() < deadline,
                "commit never announced"
            );
            std::thread::yield_now();
        }
    }

    #[test]
    fn fallible_jobs_run_serially_in_submission_order() {
        let order = std::sync::Arc::new(Mutex::new(Vec::new()));
        let mut receivers = Vec::new();
        for n in 0..20 {
            let order = order.clone();
            // Exercise only the writer; the settings-touching commit is
            // bypassed by submitting plain jobs.
            let (reply, outcome) = mpsc::channel();
            submit(move || {
                order.lock().unwrap().push(n);
                Box::new(move || {
                    let _ = reply.send(Ok::<usize, anyhow::Error>(n));
                })
            });
            receivers.push(outcome);
        }
        for (n, outcome) in receivers.into_iter().enumerate() {
            assert_eq!(wait(outcome).unwrap(), n);
        }
        assert_eq!(*order.lock().unwrap(), (0..20).collect::<Vec<_>>());
    }

    #[test]
    fn failed_save_keeps_the_committed_snapshot_for_announcement() {
        let mut settings = Settings::default();
        let before = settings.clone();
        assert!(
            apply_and_save(
                &mut settings,
                |next| {
                    next.start_at_login = !next.start_at_login;
                    Ok(())
                },
                |_| anyhow::bail!("disk full")
            )
            .is_err()
        );
        assert_eq!(settings, before);
    }

    #[test]
    fn rename_preserves_a_concurrent_move() {
        let before = Settings::default().instances;
        let mut after = before.clone();
        after[0].name = "Renamed".into();
        let mut committed = before.clone();
        committed.swap(0, 1);
        let merged = merge_instances(&before, &after, committed);
        assert_eq!(merged[0].id, before[1].id);
        assert_eq!(merged[1].name, "Renamed");
    }

    #[test]
    fn independent_visibility_flags_merge_even_on_inherited_cards() {
        let mut before = PopupVisibility::default();
        before.set_brick("card", true, true);
        let mut current = before.clone();
        let mut after = before.clone();
        current.set_instance_brick("work", "card", false, true);
        after.set_instance_brick("work", "card", true, false);
        merge_visibility(&mut current, &before, &after);
        assert_eq!(
            current.instance_visibility_for("work", "card"),
            PopupSurfaceVisibility::both(false)
        );
    }

    #[test]
    fn a_patch_sets_only_what_the_edit_changed() {
        let before = Settings::default();
        let mut window = before.clone();
        window
            .tray_widgets
            .insert(0, crate::settings::TrayWidget::app_icon());
        window.popup_two_columns = !before.popup_two_columns;
        let patch = Patch::between(&before, &window).unwrap();
        let mut committed = before.clone();
        committed.show_usage_pace = !before.show_usage_pace;
        patch.apply(&mut committed).unwrap();
        assert_eq!(committed.tray_widgets, window.tray_widgets);
        assert_eq!(committed.popup_two_columns, window.popup_two_columns);
        assert_eq!(committed.show_usage_pace, !before.show_usage_pace);
    }

    #[test]
    fn discovered_popup_cards_and_window_edits_survive_in_either_order() {
        let before = Settings::default();
        let mut discovered = before.clone();
        discovered
            .popup_visibility
            .set_brick("codex.discovered", true, true);
        let mut window = before.clone();
        window
            .popup_visibility
            .set_instance_brick("codex", "codex.session", false, true);
        let mut group_edit = before.clone();
        group_edit.popup_visibility.set_group_brick(
            "group:antigravity",
            "antigravity.thirdParty",
            false,
            true,
        );

        for (first, second, third) in [
            (&discovered, &window, &group_edit),
            (&window, &group_edit, &discovered),
            (&group_edit, &discovered, &window),
        ] {
            let mut committed = before.clone();
            for edit in [first, second, third] {
                Patch::between(&before, edit)
                    .unwrap()
                    .apply(&mut committed)
                    .unwrap();
            }
            assert_eq!(
                committed.popup_visibility.bricks,
                discovered.popup_visibility.bricks
            );
            assert_eq!(
                committed.popup_visibility.instances,
                window.popup_visibility.instances
            );
            assert_eq!(
                committed.popup_visibility.groups,
                group_edit.popup_visibility.groups
            );
        }
    }

    #[test]
    fn a_toggle_lands_as_shown_even_when_the_commit_already_has_it() {
        let before = Settings::default();
        let mut window = before.clone();
        window.popup_two_columns = !window.popup_two_columns;
        let patch = Patch::between(&before, &window).unwrap();
        // Another surface already committed the same toggle; re-running the
        // edit would flip it back, the patch must not.
        let mut committed = window.clone();
        patch.apply(&mut committed).unwrap();
        assert_eq!(committed.popup_two_columns, window.popup_two_columns);
    }

    fn ids(instances: &[ProviderInstance]) -> Vec<&str> {
        instances
            .iter()
            .map(|instance| instance.id.as_str())
            .collect()
    }

    fn imported(name: &str) -> ProviderInstance {
        ProviderInstance::new(crate::providers::registry::ProviderKind::Antigravity, name)
    }

    #[test]
    fn an_instance_committed_meanwhile_survives_an_edit_of_another() {
        let before = Settings::default();
        // The window renames the first instance and moves the last one up.
        let mut window = before.clone();
        window.instances[0].name = "Renamed".into();
        let last = window.instances.pop().unwrap();
        window.instances.insert(1, last);
        let patch = Patch::between(&before, &window).unwrap();
        // Before the window saw it, the T3 Code importer committed an account.
        let mut committed = before.clone();
        let account = imported("account");
        committed.add_instance(account.clone());
        let predecessor = committed
            .instances
            .iter()
            .position(|instance| instance.id == account.id)
            .map(|index| committed.instances[index - 1].id.clone())
            .unwrap();
        patch.apply(&mut committed).unwrap();

        let at = |id: &str| {
            committed
                .instances
                .iter()
                .position(|instance| instance.id == id)
        };
        let account_at = at(&account.id).expect("the imported account was dropped");
        assert_eq!(at(&predecessor), Some(account_at - 1));
        let mut others = committed.instances.clone();
        others.remove(account_at);
        assert_eq!(ids(&others), ids(&window.instances), "the window's order");
        assert_eq!(committed.instances[0].name, "Renamed");
    }

    #[test]
    fn instances_the_window_left_alone_keep_their_committed_version() {
        let mut before = Settings::default();
        let gone = imported("gone");
        before.add_instance(gone.clone());
        let mut window = before.clone();
        window.instances.retain(|instance| instance.id != gone.id);
        window.instances[0].name = "Renamed".into();
        let patch = Patch::between(&before, &window).unwrap();
        let mut committed = before.clone();
        committed.instances[1].name = "Renamed elsewhere".into();
        let late = imported("late");
        committed.add_instance(late.clone());
        patch.apply(&mut committed).unwrap();
        assert_eq!(committed.instances[0].name, "Renamed");
        assert_eq!(committed.instances[1].name, "Renamed elsewhere");
        assert!(committed.instances.iter().all(|i| i.id != gone.id));
        assert!(committed.instances.iter().any(|i| i.id == late.id));
    }

    #[test]
    fn an_edit_keeps_fields_saved_meanwhile_on_the_same_instance() {
        let before = Settings::default();
        let mut window = before.clone();
        window.instances[0].name = "Renamed".into();
        let patch = Patch::between(&before, &window).unwrap();
        // A credential save committed before the window saw it.
        let mut committed = before.clone();
        committed.instances[0].credentials_revision += 1;
        committed.instances[0].badge = "work".into();
        patch.apply(&mut committed).unwrap();
        assert_eq!(committed.instances[0].name, "Renamed");
        assert_eq!(
            committed.instances[0].credentials_revision,
            before.instances[0].credentials_revision + 1
        );
        assert_eq!(committed.instances[0].badge, "work");
    }

    #[test]
    fn an_edit_never_brings_back_an_instance_removed_elsewhere() {
        let mut before = Settings::default();
        let account = imported("account");
        before.add_instance(account.clone());
        let mut window = before.clone();
        let provider = window.instance_by_id(&account.id).unwrap().provider_id();
        window.instance_mut(provider).unwrap().name = "Renamed".into();
        let patch = Patch::between(&before, &window).unwrap();
        let mut committed = before.clone();
        committed
            .instances
            .retain(|instance| instance.id != account.id);
        patch.apply(&mut committed).unwrap();
        assert!(committed.instances.iter().all(|i| i.id != account.id));
    }

    #[test]
    fn a_patch_without_instance_changes_keeps_the_committed_list() {
        let before = Settings::default();
        let mut window = before.clone();
        window.popup_two_columns = !window.popup_two_columns;
        let patch = Patch::between(&before, &window).unwrap();
        assert!(patch.instances.is_none());
        let mut committed = before.clone();
        committed.add_instance(imported("account"));
        let expected = committed.instances.clone();
        patch.apply(&mut committed).unwrap();
        assert_eq!(committed.instances, expected);
    }

    #[test]
    fn a_panicking_job_reports_an_error_and_keeps_the_writer_alive() {
        let (reply, outcome) = mpsc::channel::<Result<()>>();
        submit(move || {
            let _reply = reply;
            panic!("boom");
        });
        assert!(wait(outcome).is_err());
        let (reply, outcome) = mpsc::channel();
        submit(move || {
            Box::new(move || {
                let _ = reply.send(Ok(1));
            })
        });
        assert_eq!(wait(outcome).unwrap(), 1);
    }

    fn full_document_patch_between(before: &Settings, after: &Settings) -> Result<Patch> {
        let instances = (before.instances != after.instances)
            .then(|| (before.instances.clone(), after.instances.clone()));
        let visibility = (before.popup_visibility != after.popup_visibility).then(|| {
            (
                before.popup_visibility.clone(),
                after.popup_visibility.clone(),
            )
        });
        let merges_by_id = |key: &str| matches!(key, "instances" | "popup_visibility");
        let (before, after) = (document(before)?, document(after)?);
        let mut changes = after
            .iter()
            .filter(|(key, value)| !merges_by_id(key) && before.get(*key) != Some(*value))
            .map(|(key, value)| (key.clone(), Some(value.clone())))
            .collect::<Vec<_>>();
        changes.extend(
            before
                .keys()
                .filter(|key| !merges_by_id(key) && !after.contains_key(*key))
                .map(|key| (key.clone(), None)),
        );
        Ok(Patch {
            changes,
            instances,
            visibility,
        })
    }

    fn full_document_patch_apply(patch: Patch, settings: &mut Settings) -> Result<()> {
        let mut document = document(settings)?;
        for (key, value) in patch.changes {
            match value {
                Some(value) => document.insert(key, value),
                None => document.remove(&key),
            };
        }
        let unknown = std::mem::take(&mut settings.unknown_entries);
        *settings = toml::Value::Table(document).try_into()?;
        settings.unknown_entries = unknown;
        if let Some((before, after)) = patch.instances {
            let committed = std::mem::take(&mut settings.instances);
            settings.instances = merge_instances(&before, &after, committed);
        }
        if let Some((before, after)) = patch.visibility {
            merge_visibility(&mut settings.popup_visibility, &before, &after);
        }
        Ok(())
    }

    fn large_settings() -> Settings {
        let mut settings = Settings {
            font_family: Some("Segoe UI Variable".into()),
            popup_height_dip: Some(520),
            popup_vscode_theme: Some("One Dark Pro".into()),
            ..Settings::default()
        };
        let kinds = crate::providers::registry::ProviderKind::ALL;
        let mut extra = 0usize;
        while settings.instances.len() < 30 {
            let mut instance =
                ProviderInstance::new(kinds[extra % kinds.len()], format!("Account {extra}"));
            instance.enabled = true;
            instance.badge = format!("A{extra}");
            if extra.is_multiple_of(3) {
                instance.account_group = "Work".into();
            }
            instance.binary_path = Some(std::path::PathBuf::from(format!(
                "C:\\Tools\\provider-{extra}\\cli.exe"
            )));
            settings.add_instance(instance);
            extra += 1;
        }
        let mut idx = 0usize;
        while settings.popup_visibility.bricks.len() < 162 {
            settings.popup_visibility.set_brick(
                format!("codex.discovered.{idx}"),
                idx.is_multiple_of(2),
                true,
            );
            idx += 1;
        }
        let bricks: Vec<String> = settings
            .popup_visibility
            .bricks
            .keys()
            .take(6)
            .cloned()
            .collect();
        for (i, instance) in settings.instances.iter().enumerate() {
            for brick in &bricks {
                settings.popup_visibility.set_instance_brick(
                    instance.id.clone(),
                    brick.clone(),
                    i.is_multiple_of(2),
                    true,
                );
            }
        }
        for kind in kinds.iter().take(6) {
            for brick in bricks.iter().take(4) {
                settings.popup_visibility.set_group_brick(
                    format!("group:{}:Work", kind.id()),
                    brick.clone(),
                    true,
                    false,
                );
            }
        }
        settings
            .group_show_on_home
            .insert("group:codex:Work".into(), false);
        settings
            .group_combine_in_usage
            .insert("group:codex:Work".into(), true);
        settings.normalize_all();
        settings
    }

    fn assert_matches_full_document(before: &Settings, after: &Settings, committed: &Settings) {
        let orig = full_document_patch_between(before, after).unwrap();
        let fast = Patch::between(before, after).unwrap();
        assert_eq!(fast.is_empty(), orig.is_empty());

        let mut expected = committed.clone();
        full_document_patch_apply(orig, &mut expected).unwrap();
        let mut actual = committed.clone();
        fast.apply(&mut actual).unwrap();

        assert_eq!(actual, expected);
        assert_eq!(
            actual.unknown_entries.describe(),
            expected.unknown_entries.describe()
        );
    }

    #[test]
    fn patch_matches_full_document_semantics() {
        let mut small = Settings {
            font_family: Some("Inter".into()),
            popup_height_dip: Some(480),
            ..Settings::default()
        };
        small.group_show_on_home.insert("group:codex".into(), false);
        small.normalize_all();

        for base in [small, large_settings()] {
            // Unchanged / no-op.
            assert!(Patch::between(&base, &base).unwrap().is_empty());
            assert_matches_full_document(&base, &base, &base);

            // Scalar edit alongside concurrent scalar, instance and visibility commits.
            let mut scalar = base.clone();
            scalar.popup_two_columns = !scalar.popup_two_columns;
            scalar.theme = crate::settings::AppTheme::Dark;
            let mut concurrent = base.clone();
            concurrent.show_usage_pace = !concurrent.show_usage_pace;
            concurrent.add_instance(imported("concurrent"));
            concurrent
                .popup_visibility
                .set_brick("codex.concurrent", true, false);
            assert_matches_full_document(&base, &scalar, &concurrent);

            // Removals: Option Some -> None and skip_serializing_if maps cleared.
            let mut removed = base.clone();
            removed.font_family = None;
            removed.popup_height_dip = None;
            removed.popup_vscode_theme = None;
            removed.group_show_on_home.clear();
            removed.group_combine_in_usage.clear();
            assert_matches_full_document(&base, &removed, &concurrent);

            // Instance rename, add and remove with concurrent credential bump and import.
            let mut inst_edit = base.clone();
            inst_edit.instances[0].name = "Renamed".into();
            inst_edit.instances.remove(1);
            inst_edit.add_instance(imported("window-added"));
            let mut inst_committed = base.clone();
            inst_committed.instances[0].credentials_revision += 1;
            inst_committed.instances[0].badge = "cred".into();
            inst_committed.add_instance(imported("late-import"));
            assert_matches_full_document(&base, &inst_edit, &inst_committed);

            // Visibility edits and removals alongside concurrent visibility commits.
            let mut vis_edit = base.clone();
            let first_brick = vis_edit
                .popup_visibility
                .bricks
                .keys()
                .next()
                .unwrap()
                .clone();
            vis_edit
                .popup_visibility
                .set_brick(first_brick.clone(), false, false);
            vis_edit
                .popup_visibility
                .set_instance_brick("codex", first_brick.clone(), false, true);
            vis_edit.popup_visibility.set_group_brick(
                "group:codex:Work",
                first_brick.clone(),
                false,
                false,
            );
            assert_matches_full_document(&base, &vis_edit, &concurrent);

            let mut vis_cleared = vis_edit.clone();
            vis_cleared.popup_visibility.instances.remove("codex");
            vis_cleared.popup_visibility.bricks.remove(&first_brick);
            assert_matches_full_document(&vis_edit, &vis_cleared, &vis_edit);

            // Combined scalar + instance + visibility edit.
            let mut combined = scalar.clone();
            combined.font_family = None;
            combined.instances[0].name = "Combined".into();
            combined
                .popup_visibility
                .set_brick("codex.combined", true, false);
            assert_matches_full_document(&base, &combined, &concurrent);
        }
    }

    #[test]
    fn patch_keeps_unknown_entries_across_scalar_and_empty_scalar_apply() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let newer = format!(
            "version = {}\nstart_at_login = false\ngame_mode = \"future\"\n\n\
             [[instances]]\nid = \"codex\"\ndriver = \"codex\"\nname = \"Codex\"\nenabled = true\n\n\
             [[instances]]\nid = \"future\"\ndriver = \"future_provider\"\nname = \"Future\"\nenabled = true\n",
            crate::settings::SETTINGS_VERSION
        );
        std::fs::write(&path, newer).unwrap();
        let loaded = Settings::load_or_create(&path).unwrap();
        assert_eq!(
            loaded.unknown_entries.describe(),
            ["game_mode", "instances[]"]
        );

        let mut scalar = loaded.clone();
        scalar.popup_two_columns = !scalar.popup_two_columns;
        let mut applied_scalar = loaded.clone();
        Patch::between(&loaded, &scalar)
            .unwrap()
            .apply(&mut applied_scalar)
            .unwrap();
        assert_eq!(applied_scalar.popup_two_columns, scalar.popup_two_columns);
        assert_eq!(
            applied_scalar.unknown_entries.describe(),
            ["game_mode", "instances[]"]
        );

        let mut inst = loaded.clone();
        inst.instances[0].name = "Renamed".into();
        let mut applied_inst = loaded.clone();
        Patch::between(&loaded, &inst)
            .unwrap()
            .apply(&mut applied_inst)
            .unwrap();
        assert_eq!(applied_inst.instances[0].name, "Renamed");
        assert_eq!(
            applied_inst.unknown_entries.describe(),
            ["game_mode", "instances[]"]
        );
    }
}
