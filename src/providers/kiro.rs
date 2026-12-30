//! Reads live Kiro subscription credits, preferring the IDE, then Kiro Crew,
//! and using the CLI installation when neither desktop app is available.

#[cfg(windows)]
use std::env;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Seek},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Months, Utc};
use rusqlite::{Connection, OpenFlags, params};
use serde::Deserialize;
use serde_json::Value;

use crate::{
    providers::drivers::{
        Driver, FolderField, InstallSource, InstallStatus, SettingsCopy, Sources, display_path,
    },
    providers::instances::{PathField, ProviderInstance},
    providers::worker::{LimitProvider, UsageProvider, WorkerHandle, WorkerOptions},
    quota::limits::{LimitWindow, RateLimits, UsageAmount},
    usage::UsageStatistics,
};

const STATE_KEY: &str = "kiro.kiroAgent";
const USAGE_STATE_KEY: &str = "kiro.resourceNotifications.usageState";
const USAGE_COMMAND: &str = "GetUsageLimitsCommand";

#[derive(Clone, Default)]
pub struct KiroClient {
    app_path: Option<PathBuf>,
    crew_path: Option<PathBuf>,
    cli_path: Option<PathBuf>,
    state_path: Option<PathBuf>,
    cli_identity_cache: Option<(Instant, KiroRuntimeMetadata)>,
}

impl KiroClient {
    pub fn new() -> Self {
        Self::with_paths(None, None, None)
    }

    pub fn with_paths(
        app_path: Option<&Path>,
        crew_path: Option<&Path>,
        cli_explicit_path: Option<&Path>,
    ) -> Self {
        let app_path = installation_path(app_path);
        let crew_path = crew_installation_path(crew_path);
        let cli_path = cli_path(cli_explicit_path);
        let state_path = state_database_path();
        Self {
            app_path,
            crew_path,
            cli_path,
            state_path,
            cli_identity_cache: None,
        }
    }

    fn with_cli_identity(
        &mut self,
        mut limits: RateLimits,
        expected: Option<String>,
    ) -> RateLimits {
        if limits.account_name.is_some() {
            return limits;
        }
        let Some(cli) = self.cli_path.as_deref() else {
            return limits;
        };
        let fresh = self
            .cli_identity_cache
            .as_ref()
            .is_some_and(|(at, metadata)| {
                let ttl = if metadata.account_name.is_some() {
                    600
                } else {
                    60
                };
                at.elapsed() < Duration::from_secs(ttl)
            });
        if !fresh {
            let metadata = cli_identity_account_name(cli).unwrap_or_default();
            self.cli_identity_cache = Some((Instant::now(), metadata));
        }
        if let Some((_, metadata)) = &self.cli_identity_cache
            && (expected.is_none() || metadata.user_id == expected)
        {
            limits.account_name.clone_from(&metadata.account_name);
        }
        limits
    }

    fn read_cached_usage_limits(&self) -> Result<(RateLimits, Option<String>)> {
        let mut user_id = None;
        let limits = self.read_cached_usage_limits_with(|| {
            let mut metadata = local_runtime_metadata();
            user_id = metadata.user_id.take();
            metadata
        })?;
        Ok((limits, user_id))
    }

    fn read_cached_usage_limits_with(
        &self,
        load_metadata: impl FnOnce() -> KiroRuntimeMetadata,
    ) -> Result<RateLimits> {
        let path = self
            .state_path
            .as_deref()
            .ok_or_else(|| anyhow!("Could not locate the Kiro IDE user-data directory"))?;
        if !path.is_file() {
            return Err(anyhow!(
                "Kiro IDE usage data was not found. Sign in to Kiro and open it once to load your credits."
            ));
        }

        let usage_state = read_cached_usage_state(path)?;
        let usage_state = usage_state
            .as_ref()
            .and_then(Value::as_object)
            .ok_or_else(|| {
                anyhow!(
                    "Kiro IDE has not cached subscription credits yet. Sign in and open Kiro to refresh its usage panel."
                )
            })?;
        let sampled_at = usage_state
            .get("timestamp")
            .and_then(Value::as_i64)
            .and_then(DateTime::<Utc>::from_timestamp_millis)
            .ok_or_else(|| anyhow!("Kiro IDE's usage cache has no valid sample time"))?;
        let breakdowns = usage_state
            .get("usageBreakdowns")
            .and_then(Value::as_array)
            .ok_or_else(|| anyhow!("Kiro IDE's usage cache has no credit breakdowns"))?;
        let credits = breakdowns
            .iter()
            .find(|breakdown| is_credit_breakdown(breakdown))
            .ok_or_else(|| anyhow!("Kiro IDE's usage cache has no monthly credit entry"))?;

        let used = numeric_field(credits, "currentUsage")
            .filter(|value| value.is_finite() && *value >= 0.0)
            .ok_or_else(|| anyhow!("Kiro IDE's monthly credit usage is unavailable"))?;
        let limit = numeric_field(credits, "usageLimit")
            .filter(|value| value.is_finite() && *value > 0.0)
            .ok_or_else(|| anyhow!("Kiro IDE's monthly credit limit is unavailable"))?;
        let resets_at = credits
            .get("resetDate")
            .and_then(Value::as_str)
            .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
            .map(|value| value.with_timezone(&Utc));
        Ok(credit_limits(
            sampled_at,
            load_metadata(),
            used,
            limit,
            resets_at,
        ))
    }
}

/// Reads and selectively parses only the top-level `USAGE_STATE_KEY` entry from
/// Kiro's `state.vscdb`, closing the read-only SQLite connection before JSON
/// parsing and any subsequent log I/O.
fn read_cached_usage_state(path: &Path) -> Result<Option<Value>> {
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .context("Could not open Kiro IDE's local usage cache read-only")?;
    connection
        .busy_timeout(Duration::from_millis(750))
        .context("Could not wait for Kiro IDE's usage cache")?;
    let raw: String = connection
        .query_row(
            "SELECT value FROM ItemTable WHERE key = ?1",
            params![STATE_KEY],
            |row| row.get(0),
        )
        .context("Kiro IDE has not saved its local usage state yet")?;
    drop(connection);
    parse_cached_usage_state(&raw).context("Kiro IDE's local usage state has an unsupported format")
}

#[derive(Deserialize)]
struct CachedAgentState {
    // Must stay identical to `USAGE_STATE_KEY` (verified by unit tests).
    #[serde(rename = "kiro.resourceNotifications.usageState")]
    usage_state: Option<Value>,
}

/// Fast path avoids building a full `Value` tree for unrelated keys by using
/// serde's derived unknown-field skipping (`IgnoredAny`, which validates JSON
/// syntax for ignored fields without `Value` numeric range checks). Falls back
/// to full `Value` decoding for non-object roots (guarding against positional
/// array deserialization) and any fast-path error such as duplicate keys.
fn parse_cached_usage_state(raw: &str) -> serde_json::Result<Option<Value>> {
    if raw.trim_ascii_start().starts_with('{')
        && let Ok(state) = serde_json::from_str::<CachedAgentState>(raw)
    {
        return Ok(state.usage_state);
    }
    let mut state: Value = serde_json::from_str(raw)?;
    Ok(state
        .as_object_mut()
        .and_then(|map| map.remove(USAGE_STATE_KEY)))
}

/// Kiro CLI can still identify its account after the IDE's older shared token
/// expires. Only invoke `whoami` when the CLI's own cached token is unexpired;
/// otherwise some CLI versions launch browser sign-in automatically.
fn cli_identity_account_name(executable: &Path) -> Option<KiroRuntimeMetadata> {
    if !cli_auth_cache_is_fresh() {
        return None;
    }

    let command =
        crate::providers::support::cli_command(executable, ["whoami", "--format", "json"]);
    cli_identity_from_command(command, Duration::from_secs(5))
}

fn cli_identity_from_command(
    mut command: Command,
    timeout: Duration,
) -> Option<KiroRuntimeMetadata> {
    // A file avoids filling a pipe while waiting for exit, and does not wait
    // for EOF from helpers that inherit the CLI output descriptor.
    let mut stdout = tempfile::tempfile().ok()?;
    command
        .stdin(Stdio::null())
        .stdout(stdout.try_clone().ok()?)
        .stderr(Stdio::null());
    let mut child = crate::providers::support::spawn_command(command).ok()?;
    let status = crate::providers::support::wait_with_timeout(&mut child, timeout)
        .ok()
        .flatten()?;
    if !status.success() {
        return None;
    }
    stdout.rewind().ok()?;
    let mut output = Vec::new();
    stdout.take(1024 * 1024 + 1).read_to_end(&mut output).ok()?;
    if output.len() > 1024 * 1024 {
        return None;
    }
    let response: Value = serde_json::from_slice(&output).ok()?;
    let user = response
        .get("userInfo")
        .or_else(|| response.get("user_info"))
        .unwrap_or(&response);
    let user: KiroUserInfo = serde_json::from_value(user.clone()).ok()?;
    Some(runtime_metadata(Some(&user), None))
}

fn cli_auth_cache_is_fresh() -> bool {
    let Some(base) = directories::BaseDirs::new() else {
        return false;
    };
    let folder = if cfg!(windows) {
        "Kiro-Cli"
    } else {
        "kiro-cli"
    };
    cli_auth_cache_is_fresh_at(
        &base.data_local_dir().join(folder).join("data.sqlite3"),
        Utc::now(),
    )
}

fn cli_auth_cache_is_fresh_at(path: &Path, now: DateTime<Utc>) -> bool {
    if !path.is_file() {
        return false;
    }
    let Ok(connection) = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return false;
    };
    if connection.busy_timeout(Duration::from_millis(250)).is_err() {
        return false;
    }
    let Ok(mut statement) =
        connection.prepare("SELECT value FROM auth_kv WHERE key LIKE 'kirocli:%:token'")
    else {
        return false;
    };
    let Ok(rows) = statement.query_map([], |row| row.get::<_, String>(0)) else {
        return false;
    };
    rows.flatten().any(|raw| {
        serde_json::from_str::<Value>(&raw)
            .ok()
            .is_some_and(|token| {
                let has_access_token = token
                    .get("access_token")
                    .and_then(Value::as_str)
                    .is_some_and(|value| !value.trim().is_empty());
                let not_expired = token
                    .get("expires_at")
                    .and_then(timestamp_value)
                    .is_some_and(|expires_at| expires_at > now + chrono::Duration::seconds(30));
                has_access_token && not_expired
            })
    })
}

impl LimitProvider for KiroClient {
    fn read_limits(&mut self) -> Result<RateLimits> {
        if self.app_path.is_none()
            && self.crew_path.is_none()
            && self.cli_path.is_none()
            && !self.state_path.as_ref().is_some_and(|path| path.is_file())
        {
            return Err(anyhow!("Kiro IDE, Kiro Crew, and Kiro CLI were not found"));
        }

        match read_live_usage_limits() {
            Ok((limits, user_id)) => Ok(self.with_cli_identity(limits, user_id)),
            Err(error) if crate::platform::net::is_rate_limited_error(&error) => Err(error),
            Err(live_error)
                if self.app_path.is_some()
                    || self.state_path.as_ref().is_some_and(|path| path.is_file()) =>
            {
                self.read_cached_usage_limits()
                    .map(|(limits, user_id)| self.with_cli_identity(limits, user_id))
                    .map_err(|cache_error| {
                    anyhow!(
                        "Kiro's live quota request failed ({live_error:#}) and its local cache could not be read ({cache_error:#})"
                    )
                    })
            }
            Err(error) => Err(error),
        }
    }
}

impl UsageProvider for KiroClient {
    fn load_cached_usage_statistics(&mut self, _history_days: u16) -> Result<UsageStatistics> {
        Ok(UsageStatistics::default())
    }

    fn refresh_usage_statistics(&mut self, _history_days: u16) -> Result<UsageStatistics> {
        Ok(UsageStatistics::default())
    }
}

pub(crate) static DRIVER: Driver = Driver {
    start: start_worker,
    detect,
    sources: Sources::ALL,
    copy: settings_copy,
    forget_secrets: None,
    consume_reset: None,
};

fn start_worker(instance: &ProviderInstance, options: WorkerOptions) -> Result<WorkerHandle> {
    let client = KiroClient::with_paths(
        instance.binary_path.as_deref(),
        instance.kiro_crew_path.as_deref(),
        instance.kiro_cli_path.as_deref(),
    );
    Ok(crate::providers::worker::start_worker(
        client.clone(),
        client,
        None,
        options,
    ))
}

fn detect(instance: &ProviderInstance) -> InstallStatus {
    let app = instance.binary_path.as_deref();
    let crew = instance.kiro_crew_path.as_deref();
    let cli = instance.kiro_cli_path.as_deref();
    InstallStatus {
        app: ide_source_path(app).as_deref().map(display_path),
        crew: crew_installation_path(crew).as_deref().map(display_path),
        cli: cli_path(cli).as_deref().map(display_path),
        used: selected_source(app, crew, cli).map(|source| match source {
            KiroSource::Ide => InstallSource::App,
            KiroSource::Crew => InstallSource::Crew,
            KiroSource::Cli => InstallSource::Cli,
        }),
        ..InstallStatus::none(instance)
    }
}

fn settings_copy() -> SettingsCopy {
    SettingsCopy {
        app: crate::i18n::tr("kiro-ide"),
        crew: crate::i18n::tr("kiro-crew"),
        cli: crate::i18n::tr("kiro-cli"),
        folders: vec![
            FolderField::binary(
                crate::i18n::tr("kiro-ide-folder"),
                crate::i18n::tr(if cfg!(windows) {
                    "folder-containing-kiro-exe-or-the-executable-itself-leave-empty-t"
                } else {
                    "linux-kiro-folder-hint"
                }),
                if cfg!(windows) {
                    r"C:\Users\you\AppData\Local\Programs\Kiro"
                } else {
                    "/usr/bin/kiro"
                },
            ),
            FolderField {
                field: PathField::KiroCrew,
                label: crate::i18n::tr("kiro-crew-app-path"),
                description: crate::i18n::tr(if cfg!(windows) {
                    "folder-containing-kirocrew-exe-or-the-executable-itself-leave-emp"
                } else {
                    "linux-kiro-crew-folder-hint"
                }),
                placeholder: if cfg!(windows) {
                    r"C:\Users\you\AppData\Local\Programs\KiroCrew"
                } else {
                    "/opt/kiro-crew/kiro-crew"
                },
            },
            FolderField {
                field: PathField::KiroCli,
                label: crate::i18n::tr("kiro-cli-folder"),
                description: crate::i18n::tr(if cfg!(windows) {
                    "folder-containing-kiro-cli-exe-or-the-executable-itself-leave-emp"
                } else {
                    "linux-kiro-cli-folder-hint"
                }),
                placeholder: if cfg!(windows) {
                    r"C:\Users\you\AppData\Local\kiro-cli"
                } else {
                    "/home/you/.local/bin/kiro-cli"
                },
            },
        ],
        found: crate::i18n::tr("found-kiro-ide-kiro-crew-or-a-signed-in-kiro-cli"),
        // Each Kiro source has its own path field.
        binary_source: None,
        not_found: crate::i18n::tr(
            "not-found-install-kiro-ide-or-kiro-crew-or-sign-in-to-kiro-cli",
        ),
        ..SettingsCopy::new(crate::i18n::tr(
            "fetches-kiro-s-live-monthly-credits-with-its-shared-sign-in-recog",
        ))
    }
}

/// Used for Settings and onboarding readiness without making a network call.
pub fn app_source_is_ready(explicit: Option<&Path>) -> bool {
    ide_source_path(explicit).is_some()
        && (live_token_ready()
            || KiroClient::with_paths(explicit, None, None)
                .read_cached_usage_limits_with(KiroRuntimeMetadata::default)
                .is_ok())
}

pub fn crew_source_is_ready(explicit: Option<&Path>) -> bool {
    crew_installation_path(explicit).is_some() && live_token_ready()
}

pub fn cli_source_is_ready(explicit: Option<&Path>) -> bool {
    cli_path(explicit).is_some() && live_token_ready()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KiroSource {
    Ide,
    Crew,
    Cli,
}

pub fn selected_source(
    app_path: Option<&Path>,
    crew_path: Option<&Path>,
    cli_path: Option<&Path>,
) -> Option<KiroSource> {
    if app_source_is_ready(app_path) {
        Some(KiroSource::Ide)
    } else if crew_source_is_ready(crew_path) {
        Some(KiroSource::Crew)
    } else if cli_source_is_ready(cli_path) {
        Some(KiroSource::Cli)
    } else {
        None
    }
}

pub fn ide_source_path(explicit: Option<&Path>) -> Option<PathBuf> {
    installation_path(explicit).or_else(|| state_database_path().filter(|path| path.is_file()))
}

/// Finds the desktop Kiro Crew app across per-user and all-users installs.
pub fn crew_installation_path(explicit: Option<&Path>) -> Option<PathBuf> {
    let explicit = explicit.and_then(|path| executable_from_crew_path(path, true));
    // Kiro Crew ships for Windows only; elsewhere only a configured path counts.
    #[cfg(windows)]
    {
        explicit.or_else(|| {
            let local_app_data = env::var_os("LOCALAPPDATA").map(PathBuf::from);
            let program_files = env::var_os("ProgramFiles").map(PathBuf::from);
            let program_files_x86 = env::var_os("ProgramFiles(x86)").map(PathBuf::from);
            let mut roots = Vec::new();
            if let Some(root) = local_app_data {
                roots.push(root.join("Programs"));
            }
            roots.extend(program_files);
            roots.extend(program_files_x86);
            roots
                .into_iter()
                .flat_map(|root| {
                    [
                        "KiroCrew",
                        "Kiro Crew",
                        "KiroCrew Nightly",
                        "Kiro Crew Nightly",
                    ]
                    .into_iter()
                    .map(move |folder| root.join(folder))
                })
                .chain(registered_crew_install_locations())
                .find_map(|path| executable_from_crew_path(&path, false))
        })
    }
    #[cfg(not(windows))]
    explicit
}

fn executable_from_crew_path(path: &Path, allow_explicit_file: bool) -> Option<PathBuf> {
    if path.is_file() {
        let stem = path
            .file_stem()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase();
        if allow_explicit_file || stem.starts_with("kirocrew") {
            return Some(path.to_path_buf());
        }
    }
    [
        "KiroCrew.exe",
        "Kiro Crew.exe",
        "KiroCrew Nightly.exe",
        "Kiro Crew Nightly.exe",
    ]
    .into_iter()
    .map(|name| path.join(name))
    .find(|candidate| candidate.is_file())
}

#[cfg(windows)]
fn registered_crew_install_locations() -> Vec<PathBuf> {
    use crate::platform::win32::RegKey;
    use windows_sys::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    const UNINSTALL_KEYS: [(HKEY, &str); 3] = [
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ];
    let read_value = |key: &RegKey, name: &str| -> Option<String> {
        Some(key.string(name)?.to_string_lossy().trim().to_owned())
    };

    let mut locations = Vec::new();
    for (hive, key_path) in UNINSTALL_KEYS {
        let Some(root) = RegKey::open(hive, key_path) else {
            continue;
        };
        for subkey_name in root.subkey_names() {
            let Some(install_key) = root.subkey(&subkey_name) else {
                continue;
            };
            let product_name = read_value(&install_key, "DisplayName")
                .unwrap_or_else(|| subkey_name.to_string_lossy().into_owned());
            let normalized_name = product_name
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .collect::<String>()
                .to_ascii_lowercase();
            if normalized_name.contains("kirocrew") {
                if let Some(location) =
                    read_value(&install_key, "InstallLocation").filter(|value| !value.is_empty())
                {
                    locations.push(PathBuf::from(location));
                }
                if let Some(icon) = read_value(&install_key, "DisplayIcon") {
                    let icon = icon.trim();
                    let icon_path = if let Some(quoted) = icon.strip_prefix('"') {
                        quoted.split_once('"').map_or(quoted, |(path, _)| path)
                    } else {
                        icon.split_once(',').map_or(icon, |(path, _)| path)
                    };
                    if !icon_path.trim().is_empty() {
                        locations.push(PathBuf::from(icon_path.trim()));
                    }
                }
            }
        }
    }
    locations
}

pub fn cli_path(explicit: Option<&Path>) -> Option<PathBuf> {
    #[cfg(windows)]
    const NAMES: &[&str] = &["kiro-cli.exe", "kiro-cli"];
    #[cfg(not(windows))]
    const NAMES: &[&str] = &["kiro-cli"];
    let mut known = Vec::new();
    #[cfg(windows)]
    if let Some(local_app_data) = env::var_os("LOCALAPPDATA") {
        known.push(PathBuf::from(local_app_data).join("kiro-cli/kiro-cli.exe"));
    }
    if let Some(base) = directories::BaseDirs::new() {
        known.extend(
            NAMES
                .iter()
                .map(|name| base.home_dir().join(".local/bin").join(name)),
        );
    }
    let search = crate::providers::support::CliSearch {
        names: NAMES,
        known,
        user_bins: false,
    };
    crate::providers::support::find_cli(explicit, &search)
        .into_iter()
        .next()
}

pub fn installation_path(explicit: Option<&Path>) -> Option<PathBuf> {
    const EXECUTABLE: &str = if cfg!(windows) { "Kiro.exe" } else { "kiro" };
    let explicit = explicit.and_then(|path| {
        if path.is_file() {
            Some(path.to_path_buf())
        } else {
            let executable = path.join(EXECUTABLE);
            executable.is_file().then_some(executable)
        }
    });
    if explicit.is_some() {
        return explicit;
    }
    #[cfg(windows)]
    {
        let local_app_data = env::var_os("LOCALAPPDATA").map(PathBuf::from);
        let program_files = env::var_os("ProgramFiles").map(PathBuf::from);
        let program_files_x86 = env::var_os("ProgramFiles(x86)").map(PathBuf::from);
        local_app_data
            .into_iter()
            .map(|path| path.join("Programs/Kiro/Kiro.exe"))
            .chain(
                program_files
                    .into_iter()
                    .map(|path| path.join("Kiro/Kiro.exe")),
            )
            .chain(
                program_files_x86
                    .into_iter()
                    .map(|path| path.join("Kiro/Kiro.exe")),
            )
            .find(|path| path.is_file())
    }
    #[cfg(not(windows))]
    {
        crate::platform::linux::apps::find_app(
            &["kiro"],
            &["/usr/share/kiro/kiro", "/opt/Kiro/kiro", "/opt/kiro/kiro"],
            "kiro",
        )
    }
}

fn state_database_path() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|base| {
        base.config_dir()
            .join("Kiro")
            .join("User")
            .join("globalStorage")
            .join("state.vscdb")
    })
}

#[derive(Clone, Default)]
struct KiroRuntimeMetadata {
    user_id: Option<String>,
    plan_name: Option<String>,
    account_name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KiroLogEntry {
    command_name: Option<String>,
    output: Option<KiroUsageResponse>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KiroUsageResponse {
    subscription_info: Option<KiroSubscriptionInfo>,
    user_info: Option<KiroUserInfo>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KiroSubscriptionInfo {
    subscription_title: Option<String>,
    #[serde(rename = "type")]
    subscription_type: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KiroUserInfo {
    user_id: Option<String>,
    account_name: Option<String>,
    display_name: Option<String>,
    name: Option<String>,
    user_name: Option<String>,
    username: Option<String>,
    email: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KiroAuthToken {
    access_token: Option<String>,
    auth_method: Option<String>,
    provider: Option<String>,
    profile_arn: Option<String>,
    expires_at: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KiroLiveUsageResponse {
    next_date_reset: Option<Value>,
    subscription_info: Option<KiroSubscriptionInfo>,
    #[serde(default)]
    usage_breakdown_list: Vec<KiroUsageBreakdown>,
    user_info: Option<KiroUserInfo>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KiroUsageBreakdown {
    resource_type: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    display_name: Option<String>,
    display_name_plural: Option<String>,
    current_usage: Option<Value>,
    current_usage_with_precision: Option<Value>,
    usage_limit: Option<Value>,
    usage_limit_with_precision: Option<Value>,
    next_date_reset: Option<Value>,
    reset_date: Option<Value>,
}

fn live_token_ready() -> bool {
    read_kiro_auth_token().is_ok_and(|token| usage_request(&token).is_ok())
}

fn usage_request(token: &KiroAuthToken) -> Result<(String, &str)> {
    let profile_arn = token
        .profile_arn
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| anyhow!("Kiro sign-in token has no profile ARN"))?;
    let region = profile_region(profile_arn)
        .ok_or_else(|| anyhow!("Kiro sign-in profile has no supported region"))?;
    let endpoint = usage_endpoint(region)
        .ok_or_else(|| anyhow!("Kiro usage is not available in region {region}"))?;
    let encoded_profile = encode_query_component(profile_arn);
    let url = format!(
        "{endpoint}/getUsageLimits?origin=AI_EDITOR&profileArn={encoded_profile}&resourceType=AGENTIC_REQUEST&isEmailRequired=true"
    );
    let access_token = token
        .access_token
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| anyhow!("Kiro sign-in token has no access token"))?;
    Ok((url, access_token))
}

/// Fetches the same monthly quota response used by Kiro's installed clients. The request
/// only reads Kiro data; credentials are read from its cache and never updated.
fn read_live_usage_limits() -> Result<(RateLimits, Option<String>)> {
    let token = read_kiro_auth_token()?;
    let (url, access_token) = usage_request(&token)?;
    let authorization = format!("Bearer {access_token}");
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout_read(Duration::from_secs(10))
        .build();
    let mut request = agent
        .get(&url)
        .set("Authorization", &authorization)
        .set("Accept", "application/json")
        .set(
            "User-Agent",
            concat!("Codex Minibar/", env!("CARGO_PKG_VERSION")),
        );
    if token.auth_method.as_deref().is_some_and(is_external_idp) {
        request = request.set("TokenType", "EXTERNAL_IDP");
    }
    if token
        .provider
        .as_deref()
        .is_some_and(|provider| provider.eq_ignore_ascii_case("internal"))
    {
        request = request.set("redirect-for-internal", "true");
    }

    let response = match request.call() {
        Err(ureq::Error::Transport(_)) => {
            return Err(anyhow!("Kiro usage endpoint is unreachable"));
        }
        result => crate::platform::net::provider_response(
            result,
            "Kiro usage",
            "Kiro rejected its saved access token; open Kiro IDE or sign in again with Kiro CLI",
        )?,
    };
    let raw = response
        .into_string()
        .context("could not read Kiro usage response")?;
    let response: KiroLiveUsageResponse =
        serde_json::from_str(&raw).context("Kiro returned an unsupported usage response")?;
    let user_id = response
        .user_info
        .as_ref()
        .and_then(|user| nonempty(user.user_id.as_deref()));
    Ok((limits_from_live_usage(response)?, user_id))
}

fn limits_from_live_usage(response: KiroLiveUsageResponse) -> Result<RateLimits> {
    let credits = response
        .usage_breakdown_list
        .iter()
        .find(|breakdown| {
            is_credit_type(
                breakdown.resource_type.as_deref(),
                breakdown.kind.as_deref(),
                breakdown.display_name.as_deref(),
                breakdown.display_name_plural.as_deref(),
            )
        })
        .ok_or_else(|| anyhow!("Kiro usage response has no monthly credit breakdown"))?;
    let used = credits
        .current_usage_with_precision
        .as_ref()
        .and_then(numeric_value)
        .or_else(|| credits.current_usage.as_ref().and_then(numeric_value))
        .filter(|value| value.is_finite() && *value >= 0.0)
        .ok_or_else(|| anyhow!("Kiro usage response has no current credit usage"))?;
    let limit = credits
        .usage_limit_with_precision
        .as_ref()
        .and_then(numeric_value)
        .or_else(|| credits.usage_limit.as_ref().and_then(numeric_value))
        .filter(|value| value.is_finite() && *value > 0.0)
        .ok_or_else(|| anyhow!("Kiro usage response has no monthly credit limit"))?;
    let mut resets_at = credits
        .next_date_reset
        .as_ref()
        .or(credits.reset_date.as_ref())
        .or(response.next_date_reset.as_ref())
        .and_then(timestamp_value);
    let mut metadata = runtime_metadata(
        response.user_info.as_ref(),
        response.subscription_info.as_ref(),
    );
    if resets_at.is_none() || metadata.plan_name.is_none() || metadata.account_name.is_none() {
        let cache = KiroClient {
            state_path: state_database_path(),
            ..KiroClient::default()
        };
        if let Ok(cached) = cache.read_cached_usage_limits_with(KiroRuntimeMetadata::default) {
            let local = local_runtime_metadata();
            if metadata.fill_missing(local) {
                resets_at = resets_at.or(cached.secondary.resets_at);
            }
        }
    }
    Ok(credit_limits(Utc::now(), metadata, used, limit, resets_at))
}

fn credit_limits(
    sampled_at: DateTime<Utc>,
    metadata: KiroRuntimeMetadata,
    used: f64,
    limit: f64,
    resets_at: Option<DateTime<Utc>>,
) -> RateLimits {
    let used_percent = ((used / limit) * 100.0).round().clamp(0.0, 100.0) as u8;
    let duration_minutes = resets_at.and_then(month_duration_minutes);

    RateLimits {
        sampled_at,
        account_name: metadata.account_name,
        plan_type: metadata.plan_name,
        secondary: LimitWindow {
            used_percent: Some(used_percent),
            resets_at,
            duration_minutes,
        },
        secondary_usage_amount: Some(UsageAmount { used, limit }),
        ..RateLimits::default()
    }
}

fn read_kiro_auth_token() -> Result<KiroAuthToken> {
    let path = directories::BaseDirs::new()
        .map(|base| base.home_dir().join(".aws/sso/cache/kiro-auth-token.json"))
        .ok_or_else(|| anyhow!("could not locate the Kiro sign-in token"))?;
    let metadata = fs::symlink_metadata(&path).context("Kiro sign-in token is unavailable")?;
    if metadata.file_type().is_symlink() {
        return Err(anyhow!("Kiro sign-in token must not be a symbolic link"));
    }
    let raw = fs::read(&path).context("could not read the Kiro sign-in token")?;
    let token: KiroAuthToken =
        serde_json::from_slice(&raw).context("Kiro sign-in token has an unsupported format")?;
    if token
        .expires_at
        .as_ref()
        .and_then(timestamp_value)
        .is_some_and(|expires_at| expires_at <= Utc::now() + chrono::Duration::seconds(30))
    {
        return Err(anyhow!(
            "Kiro's saved access token expired; open Kiro IDE or sign in again with Kiro CLI"
        ));
    }
    Ok(token)
}

fn profile_region(profile_arn: &str) -> Option<&str> {
    match profile_arn.split(':').collect::<Vec<_>>().as_slice() {
        ["arn", _, "codewhisperer", region, _, _, ..] => Some(*region),
        _ => None,
    }
}

/// These trusted q-service endpoints mirror the region table in the installed
/// Kiro extension. Unknown/custom regions fall back to the IDE's local cache.
fn usage_endpoint(region: &str) -> Option<&'static str> {
    match region {
        "us-east-1" => Some("https://q.us-east-1.amazonaws.com"),
        "eu-central-1" => Some("https://q.eu-central-1.amazonaws.com"),
        "us-gov-east-1" => Some("https://q-fips.us-gov-east-1.amazonaws.com"),
        "us-gov-west-1" => Some("https://q-fips.us-gov-west-1.amazonaws.com"),
        "us-iso-east-1" => Some("https://q.us-iso-east-1.c2s.ic.gov"),
        "us-isob-east-1" => Some("https://q.us-isob-east-1.sc2s.sgov.gov"),
        "us-isof-south-1" => Some("https://q.us-isof-south-1.csp.hci.ic.gov"),
        "us-isof-east-1" => Some("https://q.us-isof-east-1.csp.hci.ic.gov"),
        _ => None,
    }
}

fn is_external_idp(auth_method: &str) -> bool {
    auth_method.eq_ignore_ascii_case("external_idp")
        || auth_method.eq_ignore_ascii_case("externalidp")
}

fn encode_query_component(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(byte as char);
        } else {
            use std::fmt::Write as _;
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

fn timestamp_value(value: &Value) -> Option<DateTime<Utc>> {
    if let Some(value) = value.as_str() {
        if let Ok(value) = DateTime::parse_from_rfc3339(value) {
            return Some(value.with_timezone(&Utc));
        }
        return value.parse::<f64>().ok().and_then(unix_timestamp);
    }
    value.as_f64().and_then(unix_timestamp)
}

fn unix_timestamp(timestamp: f64) -> Option<DateTime<Utc>> {
    if !timestamp.is_finite() {
        return None;
    }
    let milliseconds = if timestamp.abs() >= 100_000_000_000.0 {
        timestamp
    } else {
        timestamp * 1_000.0
    };
    if milliseconds < i64::MIN as f64 || milliseconds > i64::MAX as f64 {
        return None;
    }
    DateTime::from_timestamp_millis(milliseconds.round() as i64)
}

/// Kiro logs the quota response locally. Read only its plan and identity labels;
/// unrelated request fields (including any future auth fields) are ignored by
/// the typed deserializer and are never copied into Minibar state.
fn local_runtime_metadata() -> KiroRuntimeMetadata {
    let mut logs = q_client_log_paths();
    logs.sort_by_key(|path| {
        fs::metadata(path)
            .and_then(|metadata| metadata.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH)
    });
    logs.reverse();

    let mut selected = KiroRuntimeMetadata::default();
    let mut found = false;
    for path in logs {
        let Some(candidate) = latest_usage_metadata_in_log(&path) else {
            continue;
        };
        if found {
            selected.fill_missing(candidate);
        } else {
            selected = candidate;
            found = true;
        }
        if selected.plan_name.is_some() && selected.account_name.is_some() {
            break;
        }
    }
    selected
}

fn q_client_log_paths() -> Vec<PathBuf> {
    let Some(base) = directories::BaseDirs::new() else {
        return Vec::new();
    };
    let logs_root = base.config_dir().join("Kiro").join("logs");
    let Ok(sessions) = fs::read_dir(logs_root) else {
        return Vec::new();
    };

    let mut paths = Vec::new();
    for session in sessions.flatten() {
        if !session.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let Ok(windows) = fs::read_dir(session.path()) else {
            continue;
        };
        for window in windows.flatten() {
            if !window.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let path = window
                .path()
                .join("exthost")
                .join("kiro.kiroAgent")
                .join("q-client.log");
            if path.is_file() {
                paths.push(path);
            }
        }
    }
    paths
}

fn latest_usage_metadata_in_log(path: &Path) -> Option<KiroRuntimeMetadata> {
    let file = fs::File::open(path).ok()?;
    let mut latest = None;
    for line in BufReader::new(file)
        .lines()
        .map_while(std::result::Result::ok)
    {
        if !line.contains(USAGE_COMMAND) || !line.contains("subscriptionInfo") {
            continue;
        }
        let Some(start) = line.find('{') else {
            continue;
        };
        let mut deserializer = serde_json::Deserializer::from_str(&line[start..]);
        let Ok(entry) = KiroLogEntry::deserialize(&mut deserializer) else {
            continue;
        };
        if entry.command_name.as_deref() != Some(USAGE_COMMAND) {
            continue;
        }
        let Some(output) = entry.output else {
            continue;
        };

        let mut candidate =
            runtime_metadata(output.user_info.as_ref(), output.subscription_info.as_ref());
        if candidate.plan_name.is_some()
            || candidate.account_name.is_some()
            || candidate.user_id.is_some()
        {
            if let Some(older) = latest {
                candidate.fill_missing(older);
            }
            latest = Some(candidate);
        }
    }
    latest
}

fn runtime_metadata(
    user: Option<&KiroUserInfo>,
    subscription: Option<&KiroSubscriptionInfo>,
) -> KiroRuntimeMetadata {
    KiroRuntimeMetadata {
        user_id: user.and_then(|user| nonempty(user.user_id.as_deref())),
        plan_name: subscription.and_then(display_plan_name),
        account_name: user.and_then(account_display_name),
    }
}

impl KiroRuntimeMetadata {
    fn fill_missing(&mut self, older: Self) -> bool {
        if self.user_id != older.user_id {
            return false;
        }
        self.plan_name = self.plan_name.take().or(older.plan_name);
        self.account_name = self.account_name.take().or(older.account_name);
        true
    }
}

fn display_plan_name(subscription: &KiroSubscriptionInfo) -> Option<String> {
    subscription
        .subscription_title
        .as_deref()
        .and_then(normalize_plan_name)
        .or_else(|| {
            subscription
                .subscription_type
                .as_deref()
                .and_then(known_plan_from_type)
        })
}

fn normalize_plan_name(value: &str) -> Option<String> {
    let value = value.trim();
    let value = if value
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("kiro "))
    {
        &value[5..]
    } else {
        value
    }
    .trim();
    nonempty(Some(value))
}

fn known_plan_from_type(value: &str) -> Option<String> {
    match value
        .trim()
        .to_ascii_lowercase()
        .replace([' ', '_', '-'], "")
        .as_str()
    {
        "free" => Some("Free".into()),
        "pro" => Some("Pro".into()),
        "proplus" => Some("Pro+".into()),
        "promax" => Some("Pro Max".into()),
        "power" => Some("Power".into()),
        _ => None,
    }
}

fn account_display_name(user: &KiroUserInfo) -> Option<String> {
    [
        user.account_name.as_deref(),
        user.display_name.as_deref(),
        user.name.as_deref(),
        user.user_name.as_deref(),
        user.username.as_deref(),
        user.email.as_deref(),
    ]
    .into_iter()
    .find_map(nonempty)
}

fn nonempty(value: Option<&str>) -> Option<String> {
    let value = value?.trim();
    if value.is_empty() || is_redaction_marker(value) {
        None
    } else {
        Some(value.to_owned())
    }
}

fn is_redaction_marker(value: &str) -> bool {
    let normalized: String = value
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    matches!(
        normalized.as_str(),
        "sensitiveinformation" | "redacted" | "redactedvalue"
    )
}

fn is_credit_breakdown(value: &Value) -> bool {
    is_credit_type(
        value.get("resourceType").and_then(Value::as_str),
        value.get("type").and_then(Value::as_str),
        value.get("displayName").and_then(Value::as_str),
        value.get("displayNamePlural").and_then(Value::as_str),
    )
}

fn is_credit_type(
    resource_type: Option<&str>,
    kind: Option<&str>,
    display_name: Option<&str>,
    display_name_plural: Option<&str>,
) -> bool {
    [resource_type, kind]
        .into_iter()
        .flatten()
        .any(|value| value.eq_ignore_ascii_case("CREDIT"))
        || [display_name, display_name_plural]
            .into_iter()
            .flatten()
            .any(|value| value.to_ascii_lowercase().contains("credit"))
}

fn numeric_field(value: &Value, name: &str) -> Option<f64> {
    value.get(name).and_then(numeric_value)
}

fn numeric_value(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
}

fn month_duration_minutes(resets_at: DateTime<Utc>) -> Option<u32> {
    let start = resets_at.checked_sub_months(Months::new(1))?;
    u32::try_from((resets_at - start).num_minutes()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn linux_cli_discovery_does_not_prefer_a_windows_binary_in_the_same_folder() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let unix = root.path().join("kiro-cli");
        for path in [&unix, &root.path().join("kiro-cli.exe")] {
            fs::write(path, b"fixture, never launched").unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(cli_path(Some(root.path())), Some(unix));
    }

    #[cfg(not(windows))]
    #[test]
    fn cli_identity_reads_large_output_without_filling_a_pipe() {
        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            "printf '%131072s{\"userInfo\":{\"email\":\"fixture@example.com\"}}' ' '",
        ]);
        assert_eq!(
            cli_identity_from_command(command, Duration::from_secs(2))
                .and_then(|identity| identity.account_name)
                .as_deref(),
            Some("fixture@example.com")
        );
        let mut oversized = Command::new("/bin/sh");
        oversized.args(["-c", "printf '%1048577s{}' ' '"]);
        assert!(cli_identity_from_command(oversized, Duration::from_secs(2)).is_none());
    }

    fn cached_client(path: &Path) -> KiroClient {
        KiroClient {
            state_path: Some(path.into()),
            ..KiroClient::default()
        }
    }

    #[test]
    fn malformed_or_incomplete_sign_in_is_not_ready() {
        for raw in [
            r#"{}"#,
            r#"{"profileArn":"broken","accessToken":"a"}"#,
            r#"{"profileArn":"arn:aws:codewhisperer:us-east-1:123:profile/a"}"#,
            r#"{"profileArn":"arn:aws:codewhisperer:moon:123:profile/a","accessToken":"a"}"#,
        ] {
            assert!(usage_request(&serde_json::from_str(raw).unwrap()).is_err());
        }
        assert_eq!(
            profile_region("arn:aws:codewhisperer:us-east-1:123:profile/a"),
            Some("us-east-1")
        );
    }

    #[test]
    fn ignores_labels_from_a_different_account() {
        let mut client = KiroClient {
            cli_path: Some("unused".into()),
            cli_identity_cache: Some((
                Instant::now(),
                KiroRuntimeMetadata {
                    user_id: Some("A".into()),
                    account_name: Some("Alice".into()),
                    ..Default::default()
                },
            )),
            ..Default::default()
        };
        assert!(
            client
                .with_cli_identity(RateLimits::default(), Some("B".into()))
                .account_name
                .is_none()
        );
        assert_eq!(
            client
                .with_cli_identity(RateLimits::default(), Some("A".into()))
                .account_name
                .as_deref(),
            Some("Alice")
        );
        let mut current = KiroRuntimeMetadata {
            user_id: Some("B".into()),
            ..Default::default()
        };
        current.fill_missing(KiroRuntimeMetadata {
            user_id: Some("A".into()),
            account_name: Some("alice".into()),
            plan_name: Some("Pro".into()),
        });
        assert!(current.plan_name.is_none() && current.account_name.is_none());
    }

    #[test]
    fn cli_auth_cache_requires_a_fresh_token_and_never_updates_the_database() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("data.sqlite3");
        let now: DateTime<Utc> = "2026-11-04T00:00:00Z".parse().unwrap();
        assert!(!cli_auth_cache_is_fresh_at(&path, now));
        assert!(!path.exists());
        let connection = Connection::open(&path).unwrap();
        connection
            .execute(
                "CREATE TABLE auth_kv (key TEXT PRIMARY KEY, value TEXT NOT NULL)",
                [],
            )
            .unwrap();
        for raw in [
            r#"{"access_token":"fixture","expires_at":"2026-11-03T23:59:00Z"}"#,
            r#"{"access_token":"","expires_at":"2026-11-05T00:00:00Z"}"#,
            "malformed JSON",
        ] {
            connection
                .execute(
                    "INSERT OR REPLACE INTO auth_kv VALUES ('kirocli:oidc:token', ?1)",
                    [raw],
                )
                .unwrap();
            assert!(!cli_auth_cache_is_fresh_at(&path, now));
        }
        connection
            .execute(
                "INSERT OR REPLACE INTO auth_kv VALUES ('kirocli:oidc:token', ?1)",
                [r#"{"access_token":"fixture","expires_at":"2026-11-04T01:00:00Z"}"#],
            )
            .unwrap();
        drop(connection);
        let before = std::fs::read(&path).unwrap();
        assert!(cli_auth_cache_is_fresh_at(&path, now));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn live_credits_prefer_precision_and_ignore_unrelated_resources() {
        let response = serde_json::from_value(serde_json::json!({
            "nextDateReset": "2024-03-01T03:00:00+03:00",
            "subscriptionInfo": {"subscriptionTitle": "Kiro Pro", "type": "FUTURE_PLAN"},
            "userInfo": {"email": "ada@example.com"},
            "usageBreakdownList": [
                {"resourceType": "FUTURE_RESOURCE", "currentUsage": 999, "usageLimit": 1},
                {"resourceType": "CREDIT", "currentUsage": 10,
                 "currentUsageWithPrecision": "12.75", "usageLimit": 100,
                 "usageLimitWithPrecision": "150", "nextDateReset": null}
            ],
            "futureField": true
        }))
        .unwrap();
        let limits = limits_from_live_usage(response).unwrap();
        let amount = limits.secondary_usage_amount.unwrap();
        assert_eq!(amount.used, 12.75);
        assert_eq!(amount.limit, 150.0);
        assert_eq!(limits.secondary.used_percent, Some(9));
        assert_eq!(limits.account_name.as_deref(), Some("ada@example.com"));
        assert_eq!(limits.plan_type.as_deref(), Some("Pro"));
        assert_eq!(
            limits.secondary.resets_at,
            Some("2024-03-01T00:00:00Z".parse().unwrap())
        );
        assert_eq!(limits.secondary.duration_minutes, Some(29 * 24 * 60));
    }

    #[test]
    fn live_credits_reject_absent_or_invalid_amounts() {
        for raw in [
            r"{}",
            r#"{"usageBreakdownList":[]}"#,
            r#"{"usageBreakdownList":[{"resourceType":"CREDIT","currentUsage":null,"usageLimit":100}]}"#,
            r#"{"usageBreakdownList":[{"resourceType":"CREDIT","currentUsage":-1,"usageLimit":100}]}"#,
            r#"{"usageBreakdownList":[{"resourceType":"CREDIT","currentUsage":1,"usageLimit":0}]}"#,
            r#"{"usageBreakdownList":[{"resourceType":"CREDIT","currentUsage":"NaN","usageLimit":100}]}"#,
        ] {
            assert!(
                limits_from_live_usage(serde_json::from_str(raw).unwrap()).is_err(),
                "{raw}"
            );
        }
    }

    #[test]
    fn reset_timestamps_accept_offsets_and_numeric_units_but_not_nonfinite_values() {
        let expected = timestamp_value(&serde_json::json!("2024-03-01T00:00:00Z"));
        for value in [
            serde_json::json!("2024-02-29T19:00:00-05:00"),
            serde_json::json!(1709251200),
            serde_json::json!(1709251200000_i64),
            serde_json::json!("1709251200"),
        ] {
            assert_eq!(timestamp_value(&value), expected, "{value}");
        }
        for value in [
            Value::Null,
            serde_json::json!("NaN"),
            serde_json::json!("Infinity"),
            serde_json::json!("not-a-date"),
        ] {
            assert_eq!(timestamp_value(&value), None);
        }
    }

    fn write_state_db_raw(path: &Path, raw_json: &str) {
        let connection = Connection::open(path).unwrap();
        connection
            .execute(
                "CREATE TABLE IF NOT EXISTS ItemTable(key TEXT PRIMARY KEY, value TEXT)",
                [],
            )
            .unwrap();
        connection
            .execute(
                "INSERT OR REPLACE INTO ItemTable VALUES (?1, ?2)",
                params![STATE_KEY, raw_json],
            )
            .unwrap();
    }

    fn write_synthetic_state_db(path: &Path, extra_keys: usize) -> usize {
        let mut json_blob = String::from("{");
        for k in 0..extra_keys {
            use std::fmt::Write as _;
            let _ = write!(
                json_blob,
                r#""kiro.ext.cache.item.{k}":{{"idx":{k},"history":["aaaaaaaaaaaaaaaaaaaaaaaa","bbbbbbbbbbbbbbbbbbbbbbbb","cccccccccccccccccccccccc"],"meta":{{"ok":true,"score":{k}}}}},"#
            );
        }
        json_blob.push_str(
            r#""kiro.resourceNotifications.usageState":{"timestamp":1798440000000,"usageBreakdowns":[{"resourceType":"CREDIT","currentUsage":42.5,"usageLimit":500.0,"resetDate":"2027-01-01T00:00:00Z"}]}}"#,
        );
        let len = json_blob.len();
        write_state_db_raw(path, &json_blob);
        len
    }

    #[test]
    fn cached_usage_limits_extract_strings_unsupported_fields_and_escaped_keys() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("state.vscdb");
        let raw = r#"{
            "unrelated.nested": {"kiro.resourceNotifications.usageState": {"timestamp": 1, "usageBreakdowns": []}},
            "unrelated.big": [1, "two", {"three": [true, false, null]}],
            "kiro\u002eresourceNotifications.usageState": {
                "timestamp": 1709251200000,
                "futureTopField": {"nested": [1, 2, 3]},
                "usageBreakdowns": [
                    {"resourceType": "OTHER", "currentUsage": 999, "usageLimit": 1},
                    {
                        "displayName": "Monthly Credits",
                        "currentUsage": "12.75",
                        "usageLimit": "150",
                        "resetDate": "2024-03-01T03:00:00+03:00",
                        "unsupportedBreakdownField": "ignored"
                    }
                ]
            }
        }"#;
        write_state_db_raw(&db_path, raw);
        let before = fs::read(&db_path).unwrap();
        let client = cached_client(&db_path);
        let limits = client
            .read_cached_usage_limits_with(|| KiroRuntimeMetadata {
                user_id: Some("u-1".into()),
                plan_name: Some("Pro".into()),
                account_name: Some("ada@example.test".into()),
            })
            .unwrap();
        assert_eq!(fs::read(&db_path).unwrap(), before);
        assert_eq!(
            limits.sampled_at,
            DateTime::<Utc>::from_timestamp_millis(1_709_251_200_000).unwrap()
        );
        let amount = limits.secondary_usage_amount.unwrap();
        assert_eq!(amount.used, 12.75);
        assert_eq!(amount.limit, 150.0);
        assert_eq!(limits.secondary.used_percent, Some(9));
        assert_eq!(
            limits.secondary.resets_at,
            Some("2024-03-01T00:00:00Z".parse().unwrap())
        );
        assert_eq!(limits.secondary.duration_minutes, Some(29 * 24 * 60));
        assert_eq!(limits.plan_type.as_deref(), Some("Pro"));
        assert_eq!(limits.account_name.as_deref(), Some("ada@example.test"));
    }

    #[test]
    fn cached_usage_limits_match_value_last_key_wins_on_duplicate_usage_key() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("state.vscdb");
        let client = cached_client(&db_path);

        // Second valid occurrence overrides first valid occurrence.
        write_state_db_raw(
            &db_path,
            r#"{
                "kiro.resourceNotifications.usageState": {"timestamp": 1000, "usageBreakdowns": [{"resourceType": "CREDIT", "currentUsage": 1, "usageLimit": 10}]},
                "other": "ignored",
                "kiro.resourceNotifications.usageState": {"timestamp": 2000, "usageBreakdowns": [{"resourceType": "CREDIT", "currentUsage": 25, "usageLimit": 100}]}
            }"#,
        );
        let limits = client
            .read_cached_usage_limits_with(KiroRuntimeMetadata::default)
            .unwrap();
        assert_eq!(limits.sampled_at.timestamp_millis(), 2000);
        assert_eq!(limits.secondary_usage_amount.unwrap().used, 25.0);

        // Second valid occurrence overrides an earlier non-object value.
        write_state_db_raw(
            &db_path,
            r#"{
                "kiro.resourceNotifications.usageState": null,
                "kiro.resourceNotifications.usageState": {"timestamp": 3000, "usageBreakdowns": [{"resourceType": "CREDIT", "currentUsage": 5, "usageLimit": 50}]}
            }"#,
        );
        let limits = client
            .read_cached_usage_limits_with(KiroRuntimeMetadata::default)
            .unwrap();
        assert_eq!(limits.sampled_at.timestamp_millis(), 3000);
        assert_eq!(limits.secondary_usage_amount.unwrap().used, 5.0);

        // Second non-object occurrence overrides an earlier valid value.
        write_state_db_raw(
            &db_path,
            r#"{
                "kiro.resourceNotifications.usageState": {"timestamp": 3000, "usageBreakdowns": [{"resourceType": "CREDIT", "currentUsage": 5, "usageLimit": 50}]},
                "kiro.resourceNotifications.usageState": "not-an-object"
            }"#,
        );
        let error = client
            .read_cached_usage_limits_with(KiroRuntimeMetadata::default)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("has not cached subscription credits yet"),
            "{error}"
        );
    }

    #[test]
    fn cached_agent_state_rename_matches_usage_state_key_constant() {
        let raw = format!(r#"  {{"{USAGE_STATE_KEY}": {{"timestamp": 42}}}}"#);
        let parsed: CachedAgentState = serde_json::from_str(&raw).unwrap();
        assert_eq!(
            parsed.usage_state,
            Some(serde_json::json!({"timestamp": 42}))
        );
        assert_eq!(parse_cached_usage_state(&raw).unwrap(), parsed.usage_state);
    }

    #[test]
    fn cached_usage_limits_preserve_errors_for_wrong_root_missing_keys_and_invalid_json() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("state.vscdb");
        let client = cached_client(&db_path);

        // Valid JSON with wrong root type or missing/non-object usageState.
        for raw in [
            "[]",
            r#"[{"timestamp":1000,"usageBreakdowns":[{"resourceType":"CREDIT","currentUsage":1,"usageLimit":10}]}]"#,
            r#"[{"kiro.resourceNotifications.usageState":{"timestamp":1000,"usageBreakdowns":[{"resourceType":"CREDIT","currentUsage":1,"usageLimit":10}]}}]"#,
            r#""just-a-string""#,
            "42",
            "-7",
            "3.14",
            "true",
            "false",
            "null",
            "{}",
            r#"{"other":{"kiro.resourceNotifications.usageState":{"timestamp":1000}}}"#,
            r#"{"kiro.resourceNotifications.usageState":null}"#,
            r#"{"kiro.resourceNotifications.usageState":"oops"}"#,
            r#"{"kiro.resourceNotifications.usageState":[]}"#,
            r#"{"kiro.resourceNotifications.usageState":123}"#,
        ] {
            write_state_db_raw(&db_path, raw);
            let error = client
                .read_cached_usage_limits_with(KiroRuntimeMetadata::default)
                .unwrap_err()
                .to_string();
            assert!(
                error.contains("has not cached subscription credits yet"),
                "raw={raw} error={error}"
            );
        }

        // Invalid JSON anywhere in the document (including after a valid usageState).
        for raw in [
            "",
            "not json",
            "[1, 2, bad]",
            r#"{"kiro.resourceNotifications.usageState":{"timestamp":1000}"#,
            r#"{"kiro.resourceNotifications.usageState":{"timestamp":1000,"usageBreakdowns":[]},"bad":[1,]}"#,
            r#"{"kiro.resourceNotifications.usageState":{"timestamp":1000,"usageBreakdowns":[]}} trailing"#,
            r#"{"bad":"\x20"}"#,
            r#"{123:456}"#,
        ] {
            write_state_db_raw(&db_path, raw);
            let error = client
                .read_cached_usage_limits_with(KiroRuntimeMetadata::default)
                .unwrap_err()
                .to_string();
            assert!(
                error.contains("unsupported format"),
                "raw={raw} error={error}"
            );
        }

        // Invalid fields inside usageState preserve existing extraction errors.
        for (raw, expected) in [
            (
                r#"{"kiro.resourceNotifications.usageState":{"timestamp":"1000","usageBreakdowns":[]}}"#,
                "no valid sample time",
            ),
            (
                r#"{"kiro.resourceNotifications.usageState":{"timestamp":1000,"usageBreakdowns":"nope"}}"#,
                "no credit breakdowns",
            ),
            (
                r#"{"kiro.resourceNotifications.usageState":{"timestamp":1000,"usageBreakdowns":[{"resourceType":"OTHER","currentUsage":1,"usageLimit":10}]}}"#,
                "no monthly credit entry",
            ),
            (
                r#"{"kiro.resourceNotifications.usageState":{"timestamp":1000,"usageBreakdowns":[{"resourceType":"CREDIT","currentUsage":-1,"usageLimit":10}]}}"#,
                "credit usage is unavailable",
            ),
            (
                r#"{"kiro.resourceNotifications.usageState":{"timestamp":1000,"usageBreakdowns":[{"resourceType":"CREDIT","currentUsage":"NaN","usageLimit":10}]}}"#,
                "credit usage is unavailable",
            ),
            (
                r#"{"kiro.resourceNotifications.usageState":{"timestamp":1000,"usageBreakdowns":[{"resourceType":"CREDIT","currentUsage":1,"usageLimit":0}]}}"#,
                "credit limit is unavailable",
            ),
        ] {
            write_state_db_raw(&db_path, raw);
            let error = client
                .read_cached_usage_limits_with(KiroRuntimeMetadata::default)
                .unwrap_err()
                .to_string();
            assert!(error.contains(expected), "raw={raw} error={error}");
        }

        // Non-TEXT value in ItemTable preserves SQLite read error context.
        {
            let connection = Connection::open(&db_path).unwrap();
            connection
                .execute(
                    "INSERT OR REPLACE INTO ItemTable VALUES (?1, ?2)",
                    params![STATE_KEY, &[0xFF_u8, 0xFE_u8][..]],
                )
                .unwrap();
        }
        let error = client
            .read_cached_usage_limits_with(KiroRuntimeMetadata::default)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("has not saved its local usage state yet"),
            "{error}"
        );
    }

    #[test]
    fn cached_usage_limits_release_sqlite_before_log_metadata_io_and_reflect_updates() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("state.vscdb");
        write_synthetic_state_db(&db_path, 20);
        let client = cached_client(&db_path);

        // Verify no SQLite read lock is held when metadata log I/O executes.
        let limits = client
            .read_cached_usage_limits_with(|| {
                let writer = Connection::open(&db_path).unwrap();
                writer.busy_timeout(Duration::from_millis(0)).unwrap();
                writer.execute_batch("BEGIN EXCLUSIVE; COMMIT;").unwrap();
                KiroRuntimeMetadata {
                    plan_name: Some("Pro".into()),
                    ..KiroRuntimeMetadata::default()
                }
            })
            .unwrap();
        assert_eq!(limits.secondary_usage_amount.unwrap().used, 42.5);
        assert_eq!(limits.plan_type.as_deref(), Some("Pro"));

        // Verify subsequent reads reflect updated DB contents (no stale cache).
        write_state_db_raw(
            &db_path,
            r#"{"kiro.resourceNotifications.usageState":{"timestamp":1798440005000,"usageBreakdowns":[{"resourceType":"CREDIT","currentUsage":99.0,"usageLimit":500.0}]}}"#,
        );
        let updated = client
            .read_cached_usage_limits_with(KiroRuntimeMetadata::default)
            .unwrap();
        assert_eq!(updated.secondary_usage_amount.unwrap().used, 99.0);
        assert_eq!(updated.plan_type, None);
    }

    #[test]
    #[ignore = "manual synthetic benchmark for Kiro state.vscdb cache parsing"]
    fn bench_synthetic_cached_usage_limits() {
        for (label, extra_keys, warmup, iters) in [
            ("small (600 keys ~100KB)", 600, 3, 25),
            ("large (30000 keys ~5MB)", 30_000, 2, 11),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let db_path = dir.path().join("state.vscdb");
            let json_bytes = write_synthetic_state_db(&db_path, extra_keys);
            let client = cached_client(&db_path);
            for _ in 0..warmup {
                let limits = client
                    .read_cached_usage_limits_with(KiroRuntimeMetadata::default)
                    .unwrap();
                assert_eq!(limits.secondary_usage_amount.unwrap().used, 42.5);
            }
            let mut samples_ms = Vec::with_capacity(iters);
            for _ in 0..iters {
                let start = Instant::now();
                let limits = client
                    .read_cached_usage_limits_with(KiroRuntimeMetadata::default)
                    .unwrap();
                samples_ms.push(start.elapsed().as_secs_f64() * 1000.0);
                assert_eq!(limits.secondary_usage_amount.unwrap().limit, 500.0);
            }
            samples_ms.sort_by(f64::total_cmp);
            let median = samples_ms[samples_ms.len() / 2];
            let min = samples_ms[0];
            let max = *samples_ms.last().unwrap();
            let mean = samples_ms.iter().sum::<f64>() / samples_ms.len() as f64;
            eprintln!(
                "BENCH e2e {label} ({json_bytes} bytes): median={median:.3}ms mean={mean:.3}ms min={min:.3}ms max={max:.3}ms (iters={iters})"
            );

            // Also compare pure JSON parse (Value DOM vs selective CachedUsageState) on the exact same blob.
            let connection =
                Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
            let raw: String = connection
                .query_row(
                    "SELECT value FROM ItemTable WHERE key = ?1",
                    params![STATE_KEY],
                    |row| row.get(0),
                )
                .unwrap();
            drop(connection);
            let mut dom_ms = Vec::with_capacity(iters);
            let mut sel_ms = Vec::with_capacity(iters);
            for _ in 0..warmup {
                let _ = serde_json::from_str::<Value>(&raw).unwrap();
                let _ = parse_cached_usage_state(&raw).unwrap();
            }
            for _ in 0..iters {
                let t0 = Instant::now();
                let dom: Value = serde_json::from_str(&raw).unwrap();
                dom_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
                let t1 = Instant::now();
                let sel = parse_cached_usage_state(&raw).unwrap();
                sel_ms.push(t1.elapsed().as_secs_f64() * 1000.0);
                assert_eq!(dom.get(USAGE_STATE_KEY), sel.as_ref());
            }
            dom_ms.sort_by(f64::total_cmp);
            sel_ms.sort_by(f64::total_cmp);
            eprintln!(
                "BENCH json-only {label}: full_value_median={:.3}ms selective_median={:.3}ms speedup={:.2}x",
                dom_ms[dom_ms.len() / 2],
                sel_ms[sel_ms.len() / 2],
                dom_ms[dom_ms.len() / 2] / sel_ms[sel_ms.len() / 2],
            );
        }
    }
}
