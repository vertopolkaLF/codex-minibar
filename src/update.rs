//! In-place updates from GitHub Releases: portable zip assets on Windows, the
//! AppImage or tarball on Linux (see [`crate::platform::linux::update`]).

pub mod release_summary;
pub mod whats_new;

#[cfg(windows)]
use std::process::{Command, Stdio};
use std::{
    fs,
    io::copy,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use semver::Version;
use serde::Deserialize;
use zip::ZipArchive;

use crate::app::single_instance::release_for_update;
use crate::surfaces::notifications;

pub const GITHUB_OWNER: &str = "vertopolkaLF";
pub const GITHUB_REPO: &str = "codex-minibar";
pub const RELEASES_URL: &str = "https://github.com/vertopolkaLF/codex-minibar/releases";
pub const REPO_URL: &str = "https://github.com/vertopolkaLF/codex-minibar";
pub const ISSUES_URL: &str = "https://github.com/vertopolkaLF/codex-minibar/issues";
pub const PROVIDER_REQUEST_ISSUE_URL: &str =
    "https://github.com/vertopolkaLF/codex-minibar/issues/new?template=03-provider-request.yml";
pub const CONTRIBUTING_URL: &str = "https://github.com/vertopolkaLF/codex-minibar#contributing";

const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/vertopolkaLF/codex-minibar/releases/latest";
const APP_EXE: &str = "codex-minibar.exe";
const UPDATE_SUCCESS_MARKER: &str = ".update-success-pending";
const UPDATE_STAGING_DIR: &str = ".update-staging";

/// Windows App SDK runtime that releases up to 0.7.0 shipped for the WinUI
/// Settings window. Zip updates from those releases only copy files over the
/// install, so the new binary has to remove them itself.
const LEGACY_WINUI_FILES: &[&str] = &[
    "CoreMessagingXP.dll",
    "dcompi.dll",
    "dwmcorei.dll",
    "DwmSceneI.dll",
    "DWriteCore.dll",
    "marshal.dll",
    "Microsoft.DirectManipulation.dll",
    "Microsoft.Graphics.Imaging.dll",
    "Microsoft.InputStateManager.dll",
    "Microsoft.Internal.FrameworkUdk.dll",
    "Microsoft.UI.Composition.OSSupport.dll",
    "Microsoft.UI.dll",
    "Microsoft.UI.Input.dll",
    "Microsoft.UI.pri",
    "Microsoft.UI.Windowing.Core.dll",
    "Microsoft.UI.Windowing.dll",
    "Microsoft.UI.Xaml.Controls.dll",
    "Microsoft.UI.Xaml.Controls.pri",
    "Microsoft.ui.xaml.dll",
    "Microsoft.UI.Xaml.Internal.dll",
    "Microsoft.UI.Xaml.Phone.dll",
    "Microsoft.ui.xaml.resources.19h1.dll",
    "Microsoft.ui.xaml.resources.common.dll",
    "Microsoft.Web.WebView2.Core.dll",
    "Microsoft.Windows.ApplicationModel.Resources.dll",
    "Microsoft.WindowsAppRuntime.dll",
    "Microsoft.WindowsAppRuntime.pri",
    "MRM.dll",
    "resources.pri",
    "SessionHandleIPCProxyStub.dll",
    "WinUIEdit.dll",
    "wuceffectsi.dll",
];
const LEGACY_WINUI_DIR: &str = "Microsoft.UI.Xaml";
/// Contents of the per-locale folders (`en-us`, `ru-RU`, ...) of that runtime.
const LEGACY_WINUI_LOCALE_FILES: &[&str] = &[
    "Microsoft.ui.xaml.dll.mui",
    "Microsoft.UI.Xaml.Phone.dll.mui",
];

struct UpdateRuntime {
    updates: Arc<UpdateController>,
    before_exit: Arc<dyn Fn() + Send + Sync>,
}

static RUNTIME: OnceLock<UpdateRuntime> = OnceLock::new();

/// Registers the single process-wide hook used by [`apply_pending_update`].
pub fn install_runtime(
    updates: Arc<UpdateController>,
    before_exit: impl Fn() + Send + Sync + 'static,
) {
    let _ = RUNTIME.set(UpdateRuntime {
        updates,
        before_exit: Arc::new(before_exit),
    });
}

/// Single entry point for installing a discovered update. All UI surfaces must
/// call this and only this when the user chooses to update now.
/// Progress and failures are shown on the update card.
pub fn apply_pending_update() -> Result<()> {
    let runtime = match RUNTIME.get().context("update runtime is not installed") {
        Ok(runtime) => runtime,
        Err(error) => return Err(report_update_failure(error)),
    };
    let Some(update) = runtime
        .updates
        .claim_update()
        .map_err(report_update_failure)?
    else {
        return Ok(());
    };
    // Distribution packages and other unmanaged installs use the release page.
    if update.asset_url.is_empty() {
        return crate::platform::shell::open_url(&update.html_url).map_err(report_update_failure);
    }
    if let Err(error) = apply_update(&update) {
        runtime.updates.set_phase(UpdatePhase::Available(update));
        return Err(report_update_failure(error));
    }
    // Let the card show its last step before the process goes away; the
    // helper waits for this process to exit anyway.
    thread::sleep(RESTART_NOTICE);
    crate::settings::store::shutdown();
    (runtime.before_exit)();
    crate::app::AppState::flush_limits_persistence();
    release_for_update();
    std::process::exit(0);
}

fn report_update_failure(error: anyhow::Error) -> anyhow::Error {
    crate::platform::logger::info(format!("failed to apply update: {error:#}"));
    notifications::show_update_failed(&error);
    error
}

/// Pauses before retrying a check that could not reach GitHub.
const MANUAL_RETRY_DELAYS: &[Duration] = &[Duration::from_secs(1)];
const STARTUP_RETRY_DELAYS: &[Duration] = &[
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(45),
];

/// Network failures may pass; an HTTP error status or a bad release will not.
fn is_transient_check_error(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<ureq::Error>(),
            Some(ureq::Error::Transport(_))
        ) || cause.downcast_ref::<std::io::Error>().is_some()
    })
}

/// How long the "Restarting" step stays up before the process exits.
const RESTART_NOTICE: Duration = Duration::from_millis(600);
/// Minimum spacing of progress updates sent to the update card.
const PROGRESS_INTERVAL: Duration = if cfg!(windows) {
    Duration::from_millis(80)
} else {
    // Each update is a round trip to the desktop's notification server.
    Duration::from_millis(500)
};

/// Rate-limits progress updates; the final one always goes through.
struct ProgressThrottle(Option<Instant>);

impl ProgressThrottle {
    fn new() -> Self {
        Self(None)
    }

    fn ready(&mut self, done: bool) -> bool {
        let now = Instant::now();
        if done
            || self
                .0
                .is_none_or(|last| now.duration_since(last) >= PROGRESS_INTERVAL)
        {
            self.0 = Some(now);
            return true;
        }
        false
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

/// Before the first byte arrives the bar sweeps under the version.
pub(crate) fn report_download_started(version: &str) {
    notifications::show_update_progress(
        crate::i18n::tr("update-downloading"),
        &format!("Codex Minibar {version}"),
        notifications::Progress::Indeterminate,
    );
}

fn report_download(downloaded: u64, total: Option<u64>) {
    let (body, progress) = match total.filter(|total| *total > 0) {
        Some(total) => (
            crate::i18n::format(
                "update-download-progress",
                &[
                    ("downloaded", megabytes(downloaded.min(total))),
                    ("total", megabytes(total)),
                ],
            ),
            notifications::Progress::Fraction(downloaded as f32 / total as f32),
        ),
        None => (
            crate::i18n::format(
                "update-downloaded",
                &[("downloaded", megabytes(downloaded))],
            ),
            notifications::Progress::Indeterminate,
        ),
    };
    notifications::show_update_progress(crate::i18n::tr("update-downloading"), &body, progress);
}

pub(crate) fn report_unpack(done: usize, total: usize) {
    notifications::show_update_progress(
        crate::i18n::tr("update-installing"),
        crate::i18n::tr("update-unpacking"),
        notifications::Progress::Fraction(if total == 0 {
            1.0
        } else {
            done as f32 / total as f32
        }),
    );
}

pub(crate) fn report_restart() {
    let title = crate::i18n::tr("update-restarting");
    let body = crate::i18n::tr("update-restarting-body");
    if cfg!(windows) {
        notifications::show_update_progress(title, body, notifications::Progress::Fraction(1.0));
    } else {
        // A desktop notification outlives this process and the next one cannot
        // replace it, so this card must not be a progress card, which stays
        // until replaced.
        notifications::notify(
            notifications::Notification::new(notifications::NotificationKind::Update, title, body)
                .keyed(notifications::UPDATE_PROGRESS_KEY),
        );
    }
}

/// Opens the GitHub release page for the pending update, or the releases index.
pub fn open_release_notes() -> Result<()> {
    let url = RUNTIME
        .get()
        .and_then(|runtime| runtime.updates.available_update())
        .map(|update| update.html_url)
        .unwrap_or_else(|| RELEASES_URL.to_string());
    crate::platform::shell::open_url(&url)
}

/// Announces a finished in-place update, then sweeps the install directory
/// in the background.
pub fn finish_startup() {
    let updated = match take_post_update_success_marker() {
        Ok(version) => version,
        Err(error) => {
            crate::platform::logger::info(format!("failed to read post-update marker: {error:#}"));
            None
        }
    };
    if let Some(version) = &updated {
        notifications::notify(update_complete_notification(version));
    }
    // The helper that relaunched us is still running and removes its own
    // staging (`finally` in apply-update.ps1); leave it to the helper then.
    let sweep_staging = updated.is_none();
    thread::spawn(move || {
        // A helper may still be copying from its staging even without the
        // success marker (it writes the marker last), e.g. when the user
        // starts the app by hand mid-update; give it time to finish first.
        thread::sleep(Duration::from_secs(30));
        cleanup_install_dir(sweep_staging);
    });
}

/// The finished-update card; [`crate::update::whats_new`] fills in the summary.
fn update_complete_notification(version: &str) -> notifications::Notification {
    notifications::Notification::new(
        notifications::NotificationKind::Success,
        crate::i18n::tr("update-complete"),
        &crate::i18n::format("now-running-version", &[("version", version.to_string())]),
    )
    .keyed(notifications::UPDATE_COMPLETE_KEY)
}

/// Keeps Windows "Installed apps" DisplayVersion in sync with this binary.
/// Zip updates replace files but do not rewrite the NSIS uninstall registry.
pub fn sync_installed_display_version() {
    #[cfg(windows)]
    if let Err(error) = sync_uninstall_display_version(env!("CARGO_PKG_VERSION")) {
        eprintln!("failed to sync installed display version: {error:#}");
    }
}

#[cfg(windows)]
fn sync_uninstall_display_version(version: &str) -> Result<()> {
    use crate::platform::win32::RegKey;
    use windows_sys::Win32::System::Registry::HKEY_CURRENT_USER;
    let key_path = format!(
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Codex Minibar {}",
        host_arch()
    );
    let Some(location) =
        RegKey::open(HKEY_CURRENT_USER, &key_path).and_then(|key| key.string("InstallLocation"))
    else {
        return Ok(());
    };
    // Portable copies and builds from another checkout share the same HKCU.
    if Path::new(&location).join(APP_EXE).canonicalize().ok()
        == Some(std::env::current_exe()?.canonicalize()?)
        && let Some(key) = RegKey::open_for_write(HKEY_CURRENT_USER, key_path)
        && let Err(status) = key.set_string("DisplayVersion", version)
    {
        bail!("RegSetValueExW(DisplayVersion): {status}");
    }
    Ok(())
}

/// Remove recognizable WinUI and staging leftovers only. Portable installations
/// may share their assets directory with unrelated files.
fn cleanup_install_dir(sweep_staging: bool) {
    // Linux has no install directory to sweep, only interrupted downloads.
    #[cfg(not(windows))]
    crate::platform::linux::update::remove_stale_staging();
    if !cfg!(windows) {
        return;
    }
    let dir = match install_dir() {
        Ok(dir) => dir,
        Err(error) => {
            eprintln!("install cleanup skipped: {error:#}");
            return;
        }
    };
    let mut removed = 0;
    removed += remove_legacy_winui(&dir);
    if sweep_staging {
        removed += remove_update_staging(&dir.join(UPDATE_STAGING_DIR));
    }
    if removed > 0 {
        crate::platform::logger::info(format!(
            "Removed {removed} stale item(s) from {}",
            dir.display()
        ));
    }
}

fn remove_legacy_winui(dir: &Path) -> usize {
    let mut removed = 0;
    if !dir.join("Microsoft.ui.xaml.dll").is_file()
        || !dir.join("Microsoft.WindowsAppRuntime.dll").is_file()
    {
        return 0;
    }
    for name in LEGACY_WINUI_FILES {
        removed += usize::from(fs::remove_file(dir.join(name)).is_ok());
    }
    let xaml = dir.join(LEGACY_WINUI_DIR);
    let _ = fs::remove_file(xaml.join("Assets/NoiseAsset_256x256_PNG.png"));
    let _ = fs::remove_dir(xaml.join("Assets"));
    removed += usize::from(fs::remove_dir(xaml).is_ok());

    let Ok(entries) = fs::read_dir(dir) else {
        return removed;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) && is_legacy_locale_dir(&path) {
            for name in LEGACY_WINUI_LOCALE_FILES {
                let _ = fs::remove_file(path.join(name));
            }
            removed += usize::from(fs::remove_dir(&path).is_ok());
        }
    }
    removed
}

/// True when the folder holds nothing but WinUI locale resources, so folders
/// with anything else in them are never touched.
fn is_legacy_locale_dir(path: &Path) -> bool {
    let Ok(entries) = fs::read_dir(path) else {
        return false;
    };
    let mut any = false;
    for entry in entries {
        let Ok(entry) = entry else {
            return false;
        };
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let known = LEGACY_WINUI_LOCALE_FILES
            .iter()
            .any(|legacy| legacy.eq_ignore_ascii_case(&name));
        if !known || !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            return false;
        }
        any = true;
    }
    any
}

/// Drops staging left by finished or failed updates, keeping this process's
/// own run directory in case an update is being applied right now.
fn remove_update_staging(staging: &Path) -> usize {
    let Ok(entries) = fs::read_dir(staging) else {
        return 0;
    };
    let own = format!("run-{}", std::process::id());
    let mut removed = 0;
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name();
        if name != own.as_str()
            && name
                .to_str()
                .and_then(|s| s.strip_prefix("run-"))
                .and_then(|s| s.parse::<u32>().ok())
                .is_some()
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
            && entry.path().join("package.zip").is_file()
        {
            removed += usize::from(fs::remove_dir_all(entry.path()).is_ok());
        }
    }
    removed + usize::from(fs::remove_dir(staging).is_ok())
}

/// Beside the app on Windows, where the helper script writes it. Linux keeps it
/// with the settings: an AppImage's own directory is a read-only mount.
pub(crate) fn update_success_marker() -> Result<PathBuf> {
    if cfg!(windows) {
        Ok(install_dir()?.join(UPDATE_SUCCESS_MARKER))
    } else {
        Ok(crate::platform::paths::settings()?.with_file_name(UPDATE_SUCCESS_MARKER))
    }
}

fn take_post_update_success_marker() -> Result<Option<String>> {
    let path = update_success_marker()?;
    if !path.exists() {
        return Ok(None);
    }
    let version = fs::read_to_string(&path)
        .with_context(|| format!("read {}", path.display()))?
        .trim()
        .to_string();
    let _ = fs::remove_file(&path);
    if version.trim_start_matches('\u{feff}') != env!("CARGO_PKG_VERSION") {
        return Ok(None);
    }
    Ok(Some(env!("CARGO_PKG_VERSION").to_owned()))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AvailableUpdate {
    pub version: String,
    pub asset_url: String,
    pub html_url: String,
    /// Asset size reported by the GitHub API, if any.
    pub size: Option<u64>,
    /// Expected lowercase hex SHA-256 reported by the GitHub API, if any.
    pub sha256: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdatePhase {
    Idle,
    Checking,
    UpToDate,
    Available(AvailableUpdate),
    Applying,
    Failed(String),
}

struct InnerState {
    phase: UpdatePhase,
    notified_version: Option<String>,
}

pub struct UpdateController {
    inner: Mutex<InnerState>,
    notifications_enabled: AtomicBool,
}

impl UpdateController {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            notifications_enabled: AtomicBool::new(true),
            inner: Mutex::new(InnerState {
                phase: UpdatePhase::Idle,
                notified_version: None,
            }),
        })
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, InnerState> {
        self.inner.lock().unwrap_or_else(|poisoned| {
            crate::platform::logger::info(
                "Update controller lock poisoned; resetting update state",
            );
            let mut state = poisoned.into_inner();
            *state = InnerState {
                phase: UpdatePhase::Failed(
                    "Update task interrupted; check for updates again".into(),
                ),
                notified_version: None,
            };
            self.inner.clear_poison();
            state
        })
    }

    pub fn snapshot(&self) -> UpdatePhase {
        self.lock_state().phase.clone()
    }

    pub fn available_update(&self) -> Option<AvailableUpdate> {
        match self.snapshot() {
            UpdatePhase::Available(update) => Some(update),
            _ => None,
        }
    }

    fn set_phase(&self, phase: UpdatePhase) {
        self.lock_state().phase = phase;
    }

    /// Also affects checks already in flight, whose result may arrive later.
    pub fn set_notifications_enabled(&self, enabled: bool) {
        self.notifications_enabled.store(enabled, Ordering::Relaxed);
    }

    /// Checks for an update in the background; `notify` announces a newly
    /// found version on a card.
    pub fn check_async(self: &Arc<Self>, notify: bool) {
        self.spawn_check("manual", notify, MANUAL_RETRY_DELAYS);
    }

    /// The check at launch, which may run before the network is up (start at
    /// login), so failures to reach GitHub are retried for longer.
    pub fn check_on_startup(self: &Arc<Self>, notify: bool) {
        self.spawn_check("startup", notify, STARTUP_RETRY_DELAYS);
    }

    fn spawn_check(
        self: &Arc<Self>,
        source: &'static str,
        notify: bool,
        retry_delays: &'static [Duration],
    ) {
        {
            let mut state = self.lock_state();
            if matches!(state.phase, UpdatePhase::Checking | UpdatePhase::Applying) {
                crate::platform::logger::info(format!(
                    "Update check ({source}) skipped: {:?} is in progress",
                    state.phase
                ));
                return;
            }
            state.phase = UpdatePhase::Checking;
        }
        let controller = Arc::clone(self);
        thread::spawn(move || {
            crate::platform::logger::info(format!(
                "Checking for updates ({source}); running {}",
                env!("CARGO_PKG_VERSION")
            ));
            let started = Instant::now();
            let mut retries = retry_delays.iter();
            let mut attempt = 1;
            let result = loop {
                match check_for_update() {
                    Err(error) if is_transient_check_error(&error) => {
                        let Some(delay) = retries.next() else {
                            break Err(error);
                        };
                        crate::platform::logger::info(format!(
                            "Update check attempt {attempt} failed: {error:#}; retrying in {}s",
                            delay.as_secs()
                        ));
                        thread::sleep(*delay);
                        attempt += 1;
                    }
                    result => break result,
                }
            };
            let elapsed = started.elapsed().as_millis();
            match result {
                Ok(update) => {
                    crate::platform::logger::info(match &update {
                        Some(update) => format!(
                            "Update check finished in {elapsed} ms: {} is available{}",
                            update.version,
                            if update.asset_url.is_empty() {
                                " (no installable asset; release page only)"
                            } else {
                                ""
                            }
                        ),
                        None => format!("Update check finished in {elapsed} ms: up to date"),
                    });
                    controller.finish_check(update, notify);
                }
                Err(error) => {
                    crate::platform::logger::info(format!(
                        "Update check failed after {attempt} attempt(s) in {elapsed} ms: {error:#}"
                    ));
                    controller.set_phase(UpdatePhase::Failed(error.to_string()));
                }
            }
        });
    }

    fn finish_check(&self, update: Option<AvailableUpdate>, notify: bool) {
        match update {
            Some(update) => {
                let should_notify = notify
                    && self.notifications_enabled.load(Ordering::Relaxed)
                    && self.lock_state().notified_version.as_deref()
                        != Some(update.version.as_str());
                if should_notify {
                    notifications::show_update_available(
                        &update.version,
                        &update.html_url,
                        !update.asset_url.is_empty(),
                    );
                    self.lock_state().notified_version = Some(update.version.clone());
                }
                self.set_phase(UpdatePhase::Available(update));
            }
            None => self.set_phase(UpdatePhase::UpToDate),
        }
    }

    /// Claims an install under the same lock that reads its release. While
    /// it runs, repeated clicks do nothing and update checks stay blocked.
    fn claim_update(&self) -> Result<Option<AvailableUpdate>> {
        let mut state = self.lock_state();
        match &state.phase {
            UpdatePhase::Applying => Ok(None),
            UpdatePhase::Available(update) => {
                let update = update.clone();
                if !update.asset_url.is_empty() {
                    state.phase = UpdatePhase::Applying;
                }
                Ok(Some(update))
            }
            _ => bail!("no update is available"),
        }
    }
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    html_url: String,
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    digest: Option<String>,
}

/// Hard upper bound for a downloaded release package.
const MAX_UPDATE_DOWNLOAD_BYTES: u64 = 200 * 1024 * 1024;

/// Extracts the lowercase hex SHA-256 from a GitHub `digest` field.
fn parse_sha256_digest(digest: &str) -> Option<String> {
    let hex = digest.trim().strip_prefix("sha256:")?;
    (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| hex.to_ascii_lowercase())
}

pub fn current_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or_else(|_| Version::new(0, 0, 0))
}

pub fn host_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        arch => arch,
    }
}

fn check_for_update() -> Result<Option<AvailableUpdate>> {
    let release: GhRelease = github_get(LATEST_RELEASE_API)?;
    let remote = parse_release_version(&release.tag_name)?;
    let current = current_version();
    if remote <= current {
        return Ok(None);
    }

    #[cfg(windows)]
    let update = portable_zip_update(&release, &remote)?;
    #[cfg(not(windows))]
    let update = linux_update(&release, &remote);
    Ok(Some(update))
}

#[cfg(windows)]
fn portable_zip_update(release: &GhRelease, version: &Version) -> Result<AvailableUpdate> {
    let arch = host_arch();
    let expected_suffix = format!("-{arch}-portable.zip");
    let asset = release
        .assets
        .iter()
        .find(|asset| asset.name.ends_with(&expected_suffix))
        .with_context(|| {
            format!(
                "release {} has no portable zip asset for {arch} (*{expected_suffix})",
                release.tag_name
            )
        })?;
    Ok(available_update(release, version, Some(asset)))
}

/// Without a matching asset the update is still announced, and installing it
/// opens the release page.
#[cfg(not(windows))]
fn linux_update(release: &GhRelease, version: &Version) -> AvailableUpdate {
    let suffix = crate::platform::linux::update::asset_suffix(host_arch());
    available_update(
        release,
        version,
        select_linux_asset(&release.assets, suffix.as_deref()),
    )
}

/// The asset to install on Linux. Installing replaces the running program, so
/// an asset without a published checksum does not qualify.
#[cfg(not(windows))]
fn select_linux_asset<'a>(assets: &'a [GhAsset], suffix: Option<&str>) -> Option<&'a GhAsset> {
    let suffix = suffix?;
    assets.iter().find(|asset| {
        asset.name.ends_with(suffix)
            && asset
                .digest
                .as_deref()
                .and_then(parse_sha256_digest)
                .is_some()
    })
}

fn available_update(
    release: &GhRelease,
    version: &Version,
    asset: Option<&GhAsset>,
) -> AvailableUpdate {
    AvailableUpdate {
        version: version.to_string(),
        asset_url: asset.map_or_else(String::new, |asset| asset.browser_download_url.clone()),
        html_url: release.html_url.clone(),
        size: asset.and_then(|asset| asset.size),
        sha256: asset
            .and_then(|asset| asset.digest.as_deref())
            .and_then(parse_sha256_digest),
    }
}

fn parse_release_version(tag: &str) -> Result<Version> {
    let trimmed = tag.trim();
    // Accept "v1.2.3", "V1.2.3", "v.1.2.3", "V.1.2.3", and bare "1.2.3".
    let without_prefix = trimmed
        .strip_prefix(['v', 'V'])
        .unwrap_or(trimmed)
        .trim_start_matches('.');
    Version::parse(without_prefix).with_context(|| format!("parse release tag {tag:?}"))
}

fn github_get(url: &str) -> Result<GhRelease> {
    let response = match crate::platform::net::shared_agent()
        .get(url)
        .set("Accept", "application/vnd.github+json")
        .call()
    {
        Ok(response) => response,
        // Keep GitHub's explanation (e.g. the hourly rate limit) for the log.
        Err(ureq::Error::Status(status, response)) => {
            let remaining = response.header("x-ratelimit-remaining").map(str::to_owned);
            let reset = response.header("x-ratelimit-reset").map(str::to_owned);
            let body = response.into_string().unwrap_or_default();
            let body: String = body.chars().take(300).collect();
            bail!(
                "GitHub API returned {status} (rate limit remaining {}, resets at {}): {body}",
                remaining.as_deref().unwrap_or("?"),
                reset.as_deref().unwrap_or("?"),
            );
        }
        Err(error) => return Err(error).with_context(|| format!("GET {url}")),
    };
    let status = response.status();
    let body = response
        .into_string()
        .with_context(|| format!("read GitHub response body ({status})"))?;
    if status / 100 != 2 {
        bail!("GitHub API returned {status}: {body}");
    }
    serde_json::from_str(&body).context("parse GitHub release JSON")
}

fn install_dir() -> Result<PathBuf> {
    std::env::current_exe()
        .context("resolve current executable")
        .and_then(|path| {
            path.parent()
                .map(Path::to_path_buf)
                .context("executable has no parent directory")
        })
}

/// Downloads the update's asset with progress on the update card, and verifies
/// it against the published checksum if there is one.
pub(crate) fn download_package(update: &AvailableUpdate, destination: &Path) -> Result<()> {
    let limit = update.size.map_or(MAX_UPDATE_DOWNLOAD_BYTES, |size| {
        size.min(MAX_UPDATE_DOWNLOAD_BYTES)
    });
    let mut throttle = ProgressThrottle::new();
    let digest = crate::platform::net::download_limited(
        &update.asset_url,
        destination,
        limit,
        &mut |downloaded, length| {
            let total = update.size.or(length);
            if throttle.ready(total == Some(downloaded)) {
                report_download(downloaded, total);
            }
        },
    )?;
    if let Some(expected) = &update.sha256
        && !digest.eq_ignore_ascii_case(expected)
    {
        let _ = fs::remove_file(destination);
        bail!("update package checksum mismatch (expected {expected}, got {digest})");
    }
    Ok(())
}

// Only reachable on Windows; see `apply_portable_zip`.
#[cfg_attr(not(windows), allow(dead_code))]
fn install_dir_writable(dir: &Path) -> bool {
    tempfile::NamedTempFile::new_in(dir).is_ok()
}

fn apply_update(update: &AvailableUpdate) -> Result<()> {
    #[cfg(windows)]
    return apply_portable_zip(update);
    #[cfg(not(windows))]
    return crate::platform::linux::update::install(update);
}

// Only reachable on Windows, but it keeps compiling and its tests keep running
// on Linux.
#[cfg_attr(not(windows), allow(dead_code))]
fn apply_portable_zip(update: &AvailableUpdate) -> Result<()> {
    report_download_started(&update.version);
    let install_dir = install_dir()?;
    if !install_dir_writable(&install_dir) {
        crate::platform::shell::open_url(&update.html_url)?;
        bail!(
            "cannot update in place because {} is not writable; opened the release page in your browser",
            install_dir.display()
        );
    }

    let staging_root = install_dir.join(".update-staging");
    let run_dir = staging_root.join(format!("run-{}", std::process::id()));
    if run_dir.exists() {
        fs::remove_dir_all(&run_dir)
            .with_context(|| format!("clear previous update staging at {}", run_dir.display()))?;
    }
    fs::create_dir_all(&run_dir)
        .with_context(|| format!("create update staging at {}", run_dir.display()))?;

    let zip_path = run_dir.join("package.zip");
    download_package(update, &zip_path)?;
    let extracted = run_dir.join("extracted");
    fs::create_dir_all(&extracted).context("create extraction directory")?;
    let mut throttle = ProgressThrottle::new();
    let payload_root = extract_portable_zip(&zip_path, &extracted, &mut |done, total| {
        if throttle.ready(done == total) {
            report_unpack(done, total);
        }
    })?;

    let pid = std::process::id();
    let script_path = run_dir.join("apply-update.ps1");
    let script = format!(
        r#"$ErrorActionPreference = 'Stop'
$pidToWait = {pid}
$install = '{install}'
$source = '{source}'
$staging = '{staging}'
$exe = Join-Path $install '{APP_EXE}'

while (Get-Process -Id $pidToWait -ErrorAction SilentlyContinue) {{
    Start-Sleep -Milliseconds 250
}}

try {{
    Get-ChildItem -LiteralPath $source -Force | ForEach-Object {{
        Copy-Item -LiteralPath $_.FullName -Destination $install -Recurse -Force
    }}
    Set-Content -LiteralPath (Join-Path $install '{marker}') -Value '{version}' -Encoding utf8 -NoNewline
    Start-Process -FilePath $exe -WorkingDirectory $install
}} finally {{
    Start-Sleep -Seconds 2
    if (Test-Path -LiteralPath $staging) {{
        Remove-Item -LiteralPath $staging -Recurse -Force -ErrorAction SilentlyContinue
    }}
}}
"#,
        install = escape_ps_single_quoted(&install_dir),
        source = escape_ps_single_quoted(&payload_root),
        staging = escape_ps_single_quoted(&run_dir),
        marker = UPDATE_SUCCESS_MARKER,
        version = escape_ps_single_quoted_str(&update.version),
    );
    write_powershell_script(&script_path, &script).context("write update helper script")?;
    spawn_hidden_helper(&script_path).context("spawn update helper")?;
    report_restart();

    Ok(())
}

fn write_powershell_script(path: &Path, script: &str) -> std::io::Result<()> {
    // Windows PowerShell 5.1 needs a BOM to read non-ASCII paths as UTF-8.
    fs::write(path, format!("\u{feff}{script}"))
}

#[cfg(windows)]
fn spawn_hidden_helper(script_path: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    Command::new("powershell")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-File",
        ])
        .arg(script_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .context("spawn hidden PowerShell update helper")
}

#[cfg(not(windows))]
fn spawn_hidden_helper(_script_path: &Path) -> Result<()> {
    bail!("in-place updates are only supported on Windows")
}

fn escape_ps_single_quoted(value: &Path) -> String {
    escape_ps_single_quoted_str(&value.to_string_lossy())
}

fn escape_ps_single_quoted_str(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        escaped.push(character);
        // PowerShell also recognizes U+2018 through U+201B as single quotes.
        if matches!(character, '\'' | '\u{2018}'..='\u{201b}') {
            escaped.push(character);
        }
    }
    escaped
}

/// Reports `(entries done, entries)` as it goes.
fn extract_portable_zip(
    archive_path: &Path,
    destination: &Path,
    on_progress: &mut dyn FnMut(usize, usize),
) -> Result<PathBuf> {
    let file =
        fs::File::open(archive_path).with_context(|| format!("open {}", archive_path.display()))?;
    let mut archive = ZipArchive::new(file).context("open update zip archive")?;
    let entries = archive.len();
    for index in 0..entries {
        on_progress(index, entries);
        let mut entry = archive.by_index(index).context("read zip entry")?;
        let Some(relative) = entry.enclosed_name() else {
            continue;
        };
        let target = destination.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&target).with_context(|| format!("create {}", target.display()))?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
        }
        let mut output =
            fs::File::create(&target).with_context(|| format!("create {}", target.display()))?;
        copy(&mut entry, &mut output).with_context(|| format!("extract {}", target.display()))?;
    }
    on_progress(entries, entries);

    payload_root_from_extracted(destination)
}

fn payload_root_from_extracted(destination: &Path) -> Result<PathBuf> {
    let mut entries = fs::read_dir(destination)?;
    let root = match (entries.next().transpose()?, entries.next().transpose()?) {
        (Some(only), None) if only.file_type()?.is_dir() => only.path(),
        _ => destination.to_path_buf(),
    };
    anyhow::ensure!(
        root.join(APP_EXE).is_file(),
        "update package is missing {APP_EXE}"
    );
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn powershell_helper_preserves_unicode_paths_with_a_utf8_bom() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("apply-update.ps1");
        let install = Path::new(r"D:\测试\O’Neil's ‘Minibar‚‛");
        let script = format!("$install = '{}'", escape_ps_single_quoted(install));

        write_powershell_script(&path, &script).unwrap();

        let bytes = fs::read(path).unwrap();
        let expected = r"$install = 'D:\测试\O’’Neil''s ‘‘Minibar‚‚‛‛'";
        assert_eq!(
            bytes.strip_prefix(b"\xef\xbb\xbf"),
            Some(expected.as_bytes())
        );
    }

    #[test]
    fn poisoned_update_state_recovers_without_a_second_panic() {
        let controller = UpdateController::new();
        let other = Arc::clone(&controller);
        assert!(
            thread::spawn(move || {
                let mut state = other.inner.lock().unwrap();
                state.phase = UpdatePhase::Applying;
                panic!("interrupted update task");
            })
            .join()
            .is_err()
        );
        assert!(matches!(controller.snapshot(), UpdatePhase::Failed(_)));
        controller.set_phase(UpdatePhase::Checking);
        assert_eq!(controller.snapshot(), UpdatePhase::Checking);
    }

    #[test]
    fn an_installable_update_can_only_be_claimed_once() {
        let release = GhRelease {
            tag_name: "v2.0.0".into(),
            html_url: "https://example.test/release".into(),
            assets: Vec::new(),
        };
        let asset = GhAsset {
            name: "package.zip".into(),
            browser_download_url: "https://example.test/package.zip".into(),
            size: None,
            digest: None,
        };
        let update = available_update(&release, &Version::new(2, 0, 0), Some(&asset));
        let controller = UpdateController::new();
        controller.set_phase(UpdatePhase::Available(update.clone()));
        let barrier = std::sync::Barrier::new(2);

        thread::scope(|scope| {
            let claim = || {
                barrier.wait();
                controller.claim_update().unwrap()
            };
            let other = scope.spawn(claim);
            let first = claim();
            let second = other.join().unwrap();
            assert_eq!(first.xor(second), Some(update));
        });
        assert_eq!(controller.snapshot(), UpdatePhase::Applying);
    }

    #[cfg(not(windows))]
    fn asset(name: &str, digest: Option<&str>) -> GhAsset {
        GhAsset {
            name: name.into(),
            browser_download_url: format!("https://example.test/{name}"),
            size: Some(1),
            digest: digest.map(str::to_owned),
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn linux_asset_needs_the_suffix_and_a_checksum() {
        let digest = format!("sha256:{}", "a".repeat(64));
        let assets = [
            asset("codex-minibar-2.0.0-x64-portable.zip", Some(&digest)),
            asset("codex-minibar-2.0.0-x86_64.tar.gz", None),
            asset("codex-minibar-2.0.0-x86_64.AppImage", Some(&digest)),
            // Copies under the old names, for updaters up to 1.5.x.
            asset("codex-minibar-2.0.0-linux-x64.AppImage", Some(&digest)),
        ];
        let select = |suffix| select_linux_asset(&assets, suffix).map(|a| a.name.as_str());
        assert_eq!(
            select(Some("-x86_64.AppImage")),
            Some("codex-minibar-2.0.0-x86_64.AppImage")
        );
        assert_eq!(select(Some("-x86_64.tar.gz")), None);
        assert_eq!(select(Some("-aarch64.AppImage")), None);
        assert_eq!(select(None), None);
    }

    #[cfg(not(windows))]
    #[test]
    fn a_linux_release_without_an_asset_falls_back_to_its_page() {
        let release = GhRelease {
            tag_name: "v2.0.0".into(),
            html_url: "https://example.test/release".into(),
            assets: Vec::new(),
        };
        let update = linux_update(&release, &Version::new(2, 0, 0));
        assert!(update.asset_url.is_empty());
        assert_eq!(update.html_url, release.html_url);
        assert_eq!(update.version, "2.0.0");
    }

    #[test]
    fn cleanup_removes_files_from_older_releases() {
        let install = tempfile::tempdir().unwrap();
        let dir = install.path();
        let touch = |relative: &str| {
            let path = dir.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"").unwrap();
        };
        touch("codex-minibar.exe");
        touch("Uninstall.exe");
        touch("Microsoft.ui.xaml.dll");
        touch("Microsoft.WindowsAppRuntime.dll");
        touch("resources.pri");
        touch("Microsoft.UI.Xaml/Assets/NoiseAsset_256x256_PNG.png");
        touch("ru-RU/Microsoft.ui.xaml.dll.mui");
        touch("ru-RU/Microsoft.UI.Xaml.Phone.dll.mui");
        touch("en-us/Microsoft.ui.xaml.dll.mui");
        touch("en-us/notes.txt");
        touch("assets/app-icon.ico");
        touch("assets/icons/ph-bell-fill.svg");
        touch("assets/retired/old.svg");
        touch(".update-staging/run-1/package.zip");
        let own = format!(".update-staging/run-{}/package.zip", std::process::id());
        touch(&own);

        remove_legacy_winui(dir);
        remove_update_staging(&dir.join(UPDATE_STAGING_DIR));

        for kept in [
            "codex-minibar.exe",
            "Uninstall.exe",
            "en-us/Microsoft.ui.xaml.dll.mui",
            "en-us/notes.txt",
            "assets/app-icon.ico",
            "assets/icons/ph-bell-fill.svg",
            "assets/retired/old.svg",
            &own,
        ] {
            assert!(dir.join(kept).exists(), "{kept} should be kept");
        }
        for gone in [
            "Microsoft.ui.xaml.dll",
            "resources.pri",
            "Microsoft.UI.Xaml",
            "ru-RU",
            ".update-staging/run-1",
        ] {
            assert!(!dir.join(gone).exists(), "{gone} should be removed");
        }

        fs::remove_dir_all(dir.join(UPDATE_STAGING_DIR)).unwrap();
        touch(".update-staging/run-1/package.zip");
        remove_update_staging(&dir.join(UPDATE_STAGING_DIR));
        assert!(!dir.join(UPDATE_STAGING_DIR).exists());
    }

    #[test]
    fn parses_sha256_digest() {
        let hex = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(
            parse_sha256_digest(&format!("sha256:{hex}")).as_deref(),
            Some(hex)
        );
        assert_eq!(parse_sha256_digest("sha1:abc"), None);
        assert_eq!(parse_sha256_digest("sha256:zz"), None);
    }

    #[test]
    fn parses_release_tags() {
        for tag in ["v1.2.3", "V1.2.3", "v.1.2.3", "1.2.3", "  v.1.2.3  "] {
            assert_eq!(parse_release_version(tag).unwrap(), Version::new(1, 2, 3));
        }
        assert_eq!(
            parse_release_version("V.0.1.0").unwrap(),
            Version::new(0, 1, 0)
        );
    }

    #[test]
    fn update_probe_preserves_existing_files_and_rejects_incomplete_packages() {
        let dir = tempfile::tempdir().unwrap();
        let old_probe = dir.path().join(".codex-minibar-update-write-test");
        fs::write(&old_probe, "mine").unwrap();
        assert!(install_dir_writable(dir.path()));
        assert_eq!(fs::read_to_string(old_probe).unwrap(), "mine");
        assert!(payload_root_from_extracted(dir.path()).is_err());
        let nested = dir.path().join("release");
        fs::create_dir(&nested).unwrap();
        fs::write(nested.join(APP_EXE), "exe").unwrap();
        assert!(payload_root_from_extracted(dir.path()).is_err());
        fs::remove_file(dir.path().join(".codex-minibar-update-write-test")).unwrap();
        assert_eq!(payload_root_from_extracted(dir.path()).unwrap(), nested);
        fs::write(dir.path().join(APP_EXE), "exe").unwrap();
        assert_eq!(payload_root_from_extracted(dir.path()).unwrap(), dir.path());
    }
}
