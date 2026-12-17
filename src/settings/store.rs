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

use super::{PopupVisibility, Settings};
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
                // A panicking edit must not kill the writer for the session.
                // Its reply sender is dropped, which the caller sees as an
                // error.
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
        let mut document = document(settings)?;
        for (key, value) in self.changes {
            match value {
                Some(value) => document.insert(key, value),
                None => document.remove(&key),
            };
        }
        let unknown = std::mem::take(&mut settings.unknown_entries);
        *settings = toml::Value::Table(document).try_into()?;
        settings.unknown_entries = unknown;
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
    merge_entries(&mut current.bricks, &before.bricks, &after.bricks);
    merge_scoped_entries(&mut current.instances, &before.instances, &after.instances);
    merge_scoped_entries(&mut current.groups, &before.groups, &after.groups);
}

fn merge_scoped_entries(
    current: &mut BTreeMap<String, BTreeMap<String, super::PopupSurfaceVisibility>>,
    before: &BTreeMap<String, BTreeMap<String, super::PopupSurfaceVisibility>>,
    after: &BTreeMap<String, BTreeMap<String, super::PopupSurfaceVisibility>>,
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
        merge_entries(bricks, old, new);
        if bricks.is_empty() {
            current.remove(id);
        }
    }
}

fn merge_entries<T: Copy + PartialEq>(
    current: &mut BTreeMap<String, T>,
    before: &BTreeMap<String, T>,
    after: &BTreeMap<String, T>,
) {
    for key in before.keys().filter(|key| !after.contains_key(*key)) {
        current.remove(key);
    }
    for (key, value) in after
        .iter()
        .filter(|(key, value)| before.get(*key) != Some(*value))
    {
        current.insert(key.clone(), *value);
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
    let value = update(&mut settings)?;
    settings.normalize_all();
    settings.save(&path)?;
    *UNANNOUNCED
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(settings);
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
            Patch::between(&before, first)
                .unwrap()
                .apply(&mut committed)
                .unwrap();
            Patch::between(&before, second)
                .unwrap()
                .apply(&mut committed)
                .unwrap();
            Patch::between(&before, third)
                .unwrap()
                .apply(&mut committed)
                .unwrap();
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
}
