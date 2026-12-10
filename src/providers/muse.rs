//! Muse Code (Meta) subscription windows and local token history.
//!
//! `muse login` keeps a device-code (`dca:`) access token. The CLI itself
//! sends it to `POST https://api.meta.ai/muse-code/key`, whose response
//! carries the plan (`subs_tier_name`) and, while a window is active, the
//! 5-hour and weekly `subs_usage` percentages. The same response also carries
//! an inference API key; it is never deserialized here.
//!
//! The token is read from the CLI's metadata file
//! (`~/.config/muse/auth.json`, `providers.meta.access_token`) and otherwise
//! from the system credential store item the CLI writes
//! (`ai.meta.dev.credentials` / `meta`). Minibar never refreshes or writes it.
//!
//! Usage statistics come from the CLI's session logs in
//! `~/.local/share/muse/sessions/<YYYY>/<MM>/<DD>/<session>/session.jsonl`
//! (subagents nest their own `session.jsonl` deeper in the session folder).
//! Only `model_completed` and `automated_review_completed` events count:
//! `cached_tokens` is a subset of `input_tokens` and `reasoning_tokens` a
//! subset of `output_tokens`, so neither is added again.

use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Local, Utc};
use directories::BaseDirs;
use serde::Deserialize;
use serde_json::Value;
use zeroize::{Zeroize, Zeroizing};

use crate::{
    platform::net,
    providers::{
        drivers::{
            Driver, FolderField, InstallSource, InstallStatus, SettingsCopy, Sources, display_path,
        },
        instances::{ProviderId, ProviderInstance},
        registry::ProviderKind,
        support::{CliSearch, find_cli},
        worker::{LimitProvider, UsageProvider, WorkerHandle, WorkerOptions},
    },
    quota::limits::{LimitWindow, RateLimits},
    store,
    usage::{
        Rollup, RollupBuilder, UsageStatistics, pricing::RequestTokens, statistics_from_daily,
    },
};

const KEY_URL: &str = "https://api.meta.ai/muse-code/key";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_RESPONSE_BYTES: u64 = 1024 * 1024;
const MAX_AUTH_FILE_BYTES: u64 = 1024 * 1024;
const ACCESS_TOKEN_PREFIX: &str = "dca:";
const WEEKLY_MINUTES: u32 = 7 * 24 * 60;
/// Reset timestamps past year 3000 are treated as missing.
const MAX_RESET_SECONDS: i64 = 32_503_680_000;
const CREDENTIAL_SERVICE: &str = "ai.meta.dev.credentials";
const CREDENTIAL_ACCOUNT: &str = "meta";
const COUNTED_KINDS: &[&str] = &["model_completed", "automated_review_completed"];

#[cfg(windows)]
const CLI_NAMES: &[&str] = &["muse.exe", "muse.cmd", "muse.ps1"];
#[cfg(not(windows))]
const CLI_NAMES: &[&str] = &["muse"];

pub(crate) static DRIVER: Driver = Driver {
    start: start_worker,
    detect,
    sources: Sources::CLI,
    copy: settings_copy,
    forget_secrets: None,
    consume_reset: None,
};

fn start_worker(instance: &ProviderInstance, options: WorkerOptions) -> Result<WorkerHandle> {
    let client = MuseClient::new(instance.provider_id());
    Ok(crate::providers::worker::start_worker(
        client.clone(),
        client,
        None,
        options,
    ))
}

fn detect(instance: &ProviderInstance) -> InstallStatus {
    let cli = cli_available(instance.binary_path.as_deref());
    let signed_in = auth_file_path()
        .and_then(|path| read_auth_file(&path).ok())
        .is_some_and(|record| record.is_login());
    InstallStatus {
        used: (cli.is_some() || signed_in).then_some(InstallSource::Cli),
        cli: cli.as_deref().map(display_path),
        signed_in,
        ..InstallStatus::none(instance)
    }
}

fn settings_copy() -> SettingsCopy {
    SettingsCopy {
        cli: "Muse Code CLI",
        folders: vec![FolderField::binary(
            crate::i18n::tr("muse-cli-folder"),
            crate::i18n::tr("muse-cli-folder-description"),
            if cfg!(windows) {
                r"C:\Users\you\.local\bin"
            } else {
                "~/.local/bin"
            },
        )],
        found: crate::i18n::tr("muse-sign-in-found"),
        not_found: crate::i18n::tr("muse-sign-in-required"),
        ..SettingsCopy::new(crate::i18n::tr("muse-runtime-description"))
    }
}

fn cli_available(explicit: Option<&Path>) -> Option<PathBuf> {
    find_cli(
        explicit,
        &CliSearch {
            names: CLI_NAMES,
            known: Vec::new(),
            user_bins: true,
        },
    )
    .into_iter()
    .next()
}

#[derive(Clone)]
pub struct MuseClient {
    agent: ureq::Agent,
    provider: ProviderId,
    /// Parsed session logs keyed by path, reused while a file is unchanged.
    sessions: HashMap<PathBuf, SessionLog>,
}

impl MuseClient {
    pub fn new(provider: ProviderId) -> Self {
        Self {
            agent: net::native_tls_agent()
                .timeout(REQUEST_TIMEOUT)
                .redirects(0)
                .build(),
            provider,
            sessions: HashMap::new(),
        }
    }
}

impl LimitProvider for MuseClient {
    fn read_limits(&mut self) -> Result<RateLimits> {
        let token = load_access_token()?;
        let authorization = Zeroizing::new(format!("Bearer {}", token.as_str()));
        let response = net::provider_response(
            self.agent
                .post(KEY_URL)
                .set("Authorization", &authorization)
                .set("Accept", "application/json")
                .set("Content-Type", "application/json")
                .set("x-api-version", "1.0.0")
                .set("User-Agent", "Codex Minibar")
                .send_string("{}"),
            "Muse Code subscription",
            crate::i18n::tr("muse-sign-in-rejected"),
        )?;
        let body = net::read_limited(response, MAX_RESPONSE_BYTES)?
            .context("Muse Code response exceeds the size limit")?;
        let response: KeyResponse =
            serde_json::from_slice(&body).context("decode Muse Code subscription")?;
        response.into_limits(Utc::now())
    }
}

impl UsageProvider for MuseClient {
    fn load_cached_usage_statistics(&mut self, history_days: u16) -> Result<UsageStatistics> {
        store::with_store(|store| store.load_usage_daily(self.provider, history_days))
    }

    fn refresh_usage_statistics(&mut self, history_days: u16) -> Result<UsageStatistics> {
        // A retiring worker's scan can still be running when its replacement
        // starts; serialize them so their store writes cannot interleave.
        static SCAN: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _scan = SCAN
            .lock()
            .map_err(|_| anyhow::anyhow!("Muse Code scan lock poisoned"))?;
        let root = sessions_root().context("Muse Code home directory is unavailable")?;
        let now = Utc::now();
        let files = match session_files(&root, retention_cutoff(now)) {
            Ok(files) => files,
            Err(error) => {
                // A partial discovery is not authoritative; keep the stored history.
                crate::platform::logger::info(format!("Muse Code usage scan failed: {error:#}"));
                return store::with_store(|store| {
                    store.load_usage_daily(self.provider, history_days)
                });
            }
        };
        if released_sessions_match(&self.sessions, &files) {
            return self.load_cached_usage_statistics(history_days);
        }
        // Records from the previous scan were dropped. Re-read every log so a
        // changed file cannot be rolled up against empty siblings.
        self.sessions.clear();
        refresh_sessions(&mut self.sessions, &files);
        let rollup = rollup(&self.sessions, now);
        store::with_store(|store| store.save_rollup(self.provider, &rollup, None))?;
        release_session_records(&mut self.sessions);
        Ok(statistics_from_daily(&rollup.daily, history_days))
    }

    /// Local history stays useful while the subscription endpoint fails.
    fn refresh_without_limits(&self) -> bool {
        true
    }
}

// ----- credentials -----------------------------------------------------------

fn config_dir() -> Option<PathBuf> {
    if let Some(base) = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
    {
        return Some(base.join("muse"));
    }
    BaseDirs::new().map(|dirs| dirs.home_dir().join(".config").join("muse"))
}

fn auth_file_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("MUSE_AUTH_PATH").filter(|path| !path.is_empty()) {
        return Some(PathBuf::from(path));
    }
    config_dir().map(|dir| dir.join("auth.json"))
}

#[derive(Deserialize)]
struct AuthFile {
    providers: Option<AuthProviders>,
}

#[derive(Deserialize)]
struct AuthProviders {
    meta: Option<AuthMeta>,
}

/// Only the fields Minibar needs; the refresh token and inference key are
/// never deserialized.
#[derive(Deserialize)]
struct AuthMeta {
    mechanism: Option<String>,
    access_token: Option<String>,
}

impl Drop for AuthMeta {
    fn drop(&mut self) {
        self.access_token.zeroize();
    }
}

struct AuthRecord {
    oauth: bool,
    access_token: Option<Zeroizing<String>>,
}

impl AuthRecord {
    fn is_login(&self) -> bool {
        self.oauth || self.access_token.is_some()
    }
}

fn read_auth_file(path: &Path) -> Result<AuthRecord> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            bail!("{}", crate::i18n::tr("muse-sign-in-required"));
        }
        Err(error) => return Err(error).context("open the Muse Code login file"),
    };
    let mut raw = Zeroizing::new(Vec::new());
    std::io::Read::read_to_end(
        &mut std::io::Read::take(file, MAX_AUTH_FILE_BYTES + 1),
        &mut raw,
    )
    .context("read the Muse Code login file")?;
    anyhow::ensure!(
        raw.len() as u64 <= MAX_AUTH_FILE_BYTES,
        "Muse Code login file exceeds the size limit"
    );
    parse_auth_file(&raw)
}

fn parse_auth_file(raw: &[u8]) -> Result<AuthRecord> {
    let file: AuthFile = serde_json::from_slice(raw).context("decode the Muse Code login file")?;
    let mut meta = file
        .providers
        .and_then(|providers| providers.meta)
        .with_context(|| crate::i18n::tr("muse-sign-in-required"))?;
    Ok(AuthRecord {
        oauth: meta
            .mechanism
            .as_deref()
            .is_some_and(|mechanism| mechanism.trim().eq_ignore_ascii_case("oauth")),
        access_token: meta
            .access_token
            .take()
            .map(Zeroizing::new)
            .map(|token| Zeroizing::new(token.trim().to_owned()))
            .filter(|token| !token.is_empty()),
    })
}

/// A dashboard `LLM_` key or a minted `LLM|` inference key cannot read the
/// subscription; only the device-code login can.
fn require_device_token(token: Zeroizing<String>) -> Result<Zeroizing<String>> {
    if token.starts_with(ACCESS_TOKEN_PREFIX) && token.len() > ACCESS_TOKEN_PREFIX.len() {
        Ok(token)
    } else {
        bail!("{}", crate::i18n::tr("muse-device-login-required"))
    }
}

fn load_access_token() -> Result<Zeroizing<String>> {
    let path = auth_file_path().context("Muse Code home directory is unavailable")?;
    let file_error = match read_auth_file(&path) {
        Ok(AuthRecord {
            access_token: Some(token),
            ..
        }) => return require_device_token(token),
        Ok(_) => None,
        Err(error) => Some(error),
    };
    match read_store_token() {
        Ok(Some(token)) => require_device_token(token),
        Ok(None) => Err(file_error
            .unwrap_or_else(|| anyhow::anyhow!("{}", crate::i18n::tr("muse-sign-in-required")))),
        Err(error) => Err(file_error.unwrap_or(error)),
    }
}

/// The credential-store value is a JSON bundle with `access_token`; a bare
/// token is accepted too.
fn token_from_store_payload(payload: &[u8]) -> Result<Zeroizing<String>> {
    #[derive(Deserialize)]
    struct Bundle {
        access_token: Option<String>,
    }
    impl Drop for Bundle {
        fn drop(&mut self) {
            self.access_token.zeroize();
        }
    }
    let text = std::str::from_utf8(payload).context("decode the Muse Code credential")?;
    let token = match serde_json::from_str::<Bundle>(text) {
        Ok(mut bundle) => Zeroizing::new(
            bundle
                .access_token
                .take()
                .context("the Muse Code credential has no access token")?,
        ),
        Err(_) => Zeroizing::new(text.to_owned()),
    };
    Ok(Zeroizing::new(token.trim().to_owned()))
}

#[cfg(windows)]
fn read_store_token() -> Result<Option<Zeroizing<String>>> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        Foundation::ERROR_NOT_FOUND,
        Security::Credentials::{CRED_TYPE_GENERIC, CREDENTIALW, CredFree, CredReadW},
    };

    struct Credential(*mut CREDENTIALW);

    impl Drop for Credential {
        fn drop(&mut self) {
            // SAFETY: CredReadW allocated this buffer for CredFree.
            unsafe { CredFree(self.0.cast()) };
        }
    }

    // Node keychain bindings name the generic credential `service/account`;
    // the Rust keyring crate names it `account.service`.
    for target in [
        format!("{CREDENTIAL_SERVICE}/{CREDENTIAL_ACCOUNT}"),
        format!("{CREDENTIAL_ACCOUNT}.{CREDENTIAL_SERVICE}"),
    ] {
        let target: Vec<u16> = std::ffi::OsStr::new(&target)
            .encode_wide()
            .chain(Some(0))
            .collect();
        let mut raw = std::ptr::null_mut();
        // SAFETY: target is NUL-terminated and raw points to writable storage.
        if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut raw) } == 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_NOT_FOUND as i32) {
                continue;
            }
            return Err(error).context(crate::i18n::tr("muse-keychain-unavailable"));
        }
        let credential = Credential(raw);
        // SAFETY: the structure and blob returned by CredReadW live until CredFree.
        let credential = unsafe { &*credential.0 };
        if credential.CredentialBlob.is_null() || credential.CredentialBlobSize == 0 {
            continue;
        }
        // SAFETY: the blob is non-null and CredReadW returned this byte length.
        let blob = unsafe {
            std::slice::from_raw_parts(
                credential.CredentialBlob,
                credential.CredentialBlobSize as usize,
            )
        };
        return token_from_store_payload(blob).map(Some);
    }
    Ok(None)
}

#[cfg(not(windows))]
fn read_store_token() -> Result<Option<Zeroizing<String>>> {
    futures::executor::block_on(async {
        let service = oo7::dbus::Service::new().await?;
        let Some(collection) = service
            .with_alias(oo7::dbus::Service::DEFAULT_COLLECTION)
            .await?
        else {
            return Ok(None);
        };
        let attributes = std::collections::BTreeMap::from([
            ("service", CREDENTIAL_SERVICE),
            ("account", CREDENTIAL_ACCOUNT),
        ]);
        for item in collection.search_items(&attributes).await? {
            if !item.is_locked().await? {
                let secret = item.secret().await?;
                return token_from_store_payload(&secret).map(Some);
            }
        }
        Ok(None)
    })
    .context(crate::i18n::tr("muse-keychain-unavailable"))
}

// ----- subscription ------------------------------------------------------------

/// Quota-bearing fields only: serde skips the inference key, payment method
/// and every other account field.
#[derive(Deserialize)]
struct KeyResponse {
    #[serde(default)]
    require_payment: Option<bool>,
    #[serde(default)]
    is_subs_active: Option<bool>,
    #[serde(default)]
    subs_tier_name: Option<String>,
    #[serde(default)]
    user_email: Option<String>,
    #[serde(default)]
    subs_usage: Option<SubsUsage>,
}

#[derive(Deserialize)]
struct SubsUsage {
    #[serde(default)]
    window: Option<UsageWindow>,
    #[serde(default)]
    weekly: Option<UsageWindow>,
}

#[derive(Deserialize)]
struct UsageWindow {
    used_percent: f64,
    #[serde(default)]
    resets_at: Option<i64>,
    #[serde(default)]
    window_duration_mins: Option<f64>,
}

impl UsageWindow {
    fn limit_window(&self, minutes: u32, now: DateTime<Utc>) -> Result<LimitWindow> {
        anyhow::ensure!(
            self.used_percent.is_finite(),
            "Muse Code reported an invalid usage percentage"
        );
        let resets_at = self
            .resets_at
            .filter(|seconds| (1..=MAX_RESET_SECONDS).contains(seconds))
            .and_then(|seconds| DateTime::<Utc>::from_timestamp(seconds, 0));
        // An observation whose window already reset says nothing about the next one.
        let expired = resets_at.is_some_and(|reset| reset <= now);
        Ok(LimitWindow {
            used_percent: Some(if expired {
                0
            } else {
                self.used_percent.clamp(0.0, 100.0).round() as u8
            }),
            resets_at: resets_at.filter(|_| !expired),
            duration_minutes: Some(minutes),
        })
    }
}

impl KeyResponse {
    fn into_limits(self, now: DateTime<Utc>) -> Result<RateLimits> {
        if self.require_payment == Some(true) {
            bail!("{}", crate::i18n::tr("muse-payment-required"));
        }
        if self.is_subs_active != Some(true) {
            bail!("{}", crate::i18n::tr("muse-no-subscription"));
        }
        let mut limits = RateLimits {
            sampled_at: now,
            account_name: self
                .user_email
                .map(|email| email.trim().to_owned())
                .filter(|email| !email.is_empty()),
            plan_type: self.subs_tier_name.as_deref().and_then(plan_name),
            limit_name: Some("Muse Code".into()),
            ..RateLimits::default()
        };
        // Meta omits `subs_usage` while the 5-hour window is idle, even when
        // the week has usage; the windows then stay unknown rather than 0%.
        let Some(usage) = self.subs_usage else {
            return Ok(limits);
        };
        if let Some(window) = usage.window {
            let minutes = window
                .window_duration_mins
                .filter(|minutes| minutes.is_finite() && *minutes >= 1.0)
                .map_or(5 * 60, |minutes| {
                    minutes.round().min(f64::from(u32::MAX)) as u32
                });
            limits.primary = window.limit_window(minutes, now)?;
        }
        if let Some(weekly) = usage.weekly {
            limits.secondary = weekly.limit_window(WEEKLY_MINUTES, now)?;
        }
        Ok(limits)
    }
}

/// `Muse Code Power Usage` reads as `Power` next to the provider name.
fn plan_name(raw: &str) -> Option<String> {
    let mut name = raw.trim();
    for prefix in ["Muse Code ", "Muse "] {
        if let Some(rest) = name.strip_prefix(prefix) {
            name = rest.trim();
            break;
        }
    }
    if let Some(rest) = name.strip_suffix(" Usage") {
        name = rest.trim();
    }
    (!name.is_empty()).then(|| name.to_owned())
}

// ----- local usage -------------------------------------------------------------

fn sessions_root() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("MUSE_SESSIONS_DIR").filter(|path| !path.is_empty()) {
        return Some(PathBuf::from(path));
    }
    if let Some(base) = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
    {
        return Some(base.join("muse").join("sessions"));
    }
    BaseDirs::new().map(|dirs| {
        dirs.home_dir()
            .join(".local")
            .join("share")
            .join("muse")
            .join("sessions")
    })
}

fn retention_cutoff(now: DateTime<Utc>) -> SystemTime {
    SystemTime::from(now)
        .checked_sub(Duration::from_secs(
            u64::from(crate::platform::local_time::RETENTION_DAYS) * 24 * 60 * 60,
        ))
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

/// Every `session.jsonl` under `root` modified since `cutoff`. Dot folders
/// hold the CLI's indexes and snapshots, never a session log.
fn session_files(root: &Path, cutoff: SystemTime) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    match root.try_exists() {
        Ok(false) => return Ok(found),
        Ok(true) => (),
        Err(error) => return Err(error).context("inspect the Muse Code sessions folder"),
    }
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir)
            .with_context(|| format!("read Muse Code sessions folder {}", dir.display()))?;
        for entry in entries {
            let entry = entry.with_context(|| format!("read entry in {}", dir.display()))?;
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            let path = entry.path();
            let kind = entry
                .file_type()
                .with_context(|| format!("read Muse Code entry type {}", path.display()))?;
            // Inspect the entry itself: following links can duplicate history
            // or recurse through a link to an ancestor.
            if kind.is_dir() {
                stack.push(path);
            } else if kind.is_file()
                && name == "session.jsonl"
                && entry
                    .metadata()
                    .and_then(|metadata| metadata.modified())
                    .map_or(true, |modified| modified >= cutoff)
            {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

#[derive(Clone, Debug, Default, PartialEq)]
struct SessionLog {
    len: u64,
    modified: Option<SystemTime>,
    records: Vec<UsageRecord>,
}

#[derive(Clone, Debug, PartialEq)]
struct UsageRecord {
    id: String,
    timestamp: DateTime<Utc>,
    model: String,
    input: u64,
    cached: u64,
    output: u64,
}

/// True when `sessions` still describes `files` and no longer holds their records.
fn released_sessions_match(sessions: &HashMap<PathBuf, SessionLog>, files: &[PathBuf]) -> bool {
    sessions.len() == files.len()
        && files.iter().all(|path| {
            let Ok(metadata) = fs::metadata(path) else {
                return false;
            };
            sessions.get(path).is_some_and(|log| {
                log.records.is_empty()
                    && log.len == metadata.len()
                    && log.modified == metadata.modified().ok()
            })
        })
}

/// Drops parsed events. Stamps stay so the next refresh can skip a reread.
fn release_session_records(sessions: &mut HashMap<PathBuf, SessionLog>) {
    for log in sessions.values_mut() {
        log.records.clear();
        log.records.shrink_to_fit();
    }
}

/// Re-reads only logs whose size or modification time changed, and forgets
/// logs that disappeared.
fn refresh_sessions(sessions: &mut HashMap<PathBuf, SessionLog>, files: &[PathBuf]) {
    let known = files.iter().collect::<HashSet<_>>();
    sessions.retain(|path, _| known.contains(path));
    for path in files {
        let Ok(metadata) = fs::metadata(path) else {
            sessions.remove(path);
            continue;
        };
        let modified = metadata.modified().ok();
        if sessions
            .get(path)
            .is_some_and(|log| log.len == metadata.len() && log.modified == modified)
        {
            continue;
        }
        match read_session(path) {
            Ok(records) => {
                sessions.insert(
                    path.clone(),
                    SessionLog {
                        len: metadata.len(),
                        modified,
                        records,
                    },
                );
            }
            Err(error) => {
                crate::platform::logger::info(format!(
                    "Muse Code session log {} was skipped: {error:#}",
                    path.display()
                ));
            }
        }
    }
}

fn read_session(path: &Path) -> Result<Vec<UsageRecord>> {
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut records = Vec::new();
    for line in BufReader::new(file).split(b'\n') {
        let line = line.with_context(|| format!("read {}", path.display()))?;
        // Telemetry dominates session logs; skip it before parsing JSON.
        let Ok(text) = std::str::from_utf8(&line) else {
            continue;
        };
        if !COUNTED_KINDS.iter().any(|kind| text.contains(kind)) {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(text) else {
            continue;
        };
        if let Some(record) = usage_record(&value) {
            records.push(record);
        }
    }
    Ok(records)
}

fn unsigned(value: Option<&Value>) -> Option<u64> {
    value?.as_u64()
}

/// One inference turn. Other kinds reuse `usage` for CPU telemetry or child
/// rollups whose turns are recorded on their own, so they never count.
fn usage_record(value: &Value) -> Option<UsageRecord> {
    if value.get("record_type").and_then(Value::as_str) != Some("event") {
        return None;
    }
    let event = value.get("payload")?.get("event")?;
    let kind = event.get("kind").and_then(Value::as_str)?;
    if !COUNTED_KINDS.contains(&kind) {
        return None;
    }
    let usage = event.get("usage").filter(|usage| usage.is_object())?;
    let input = unsigned(usage.get("input_tokens"))?;
    let output = unsigned(usage.get("output_tokens"))?;
    if input == 0 && output == 0 {
        return None;
    }
    let cached = ["cache_read_tokens", "cached_input_tokens", "cached_tokens"]
        .into_iter()
        .find_map(|key| unsigned(usage.get(key)))
        .unwrap_or(0)
        .min(input);
    // Microseconds since the Unix epoch.
    let recorded_at = value
        .get("recorded_at")
        .and_then(Value::as_i64)
        .filter(|micros| *micros > 0)?;
    let timestamp = DateTime::<Utc>::from_timestamp_micros(recorded_at)?;
    let id = value
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())?
        .to_owned();
    // A model turn names its model; an automated review carries a descriptor.
    let model = event
        .get("model")
        .and_then(|model| {
            model
                .as_str()
                .or_else(|| model.get("model_id").and_then(Value::as_str))
        })
        .map(str::trim)
        .filter(|model| !model.is_empty())
        .unwrap_or("unknown")
        .to_owned();
    Some(UsageRecord {
        id,
        timestamp,
        model,
        input,
        cached,
        output,
    })
}

fn rollup(sessions: &HashMap<PathBuf, SessionLog>, now: DateTime<Utc>) -> Rollup {
    let oldest =
        now - chrono::Duration::days(i64::from(crate::platform::local_time::RETENTION_DAYS));
    let mut paths = sessions.keys().collect::<Vec<_>>();
    paths.sort();
    // A turn copied into a second log (a resumed session or a subagent rollup)
    // counts once.
    let mut seen = HashSet::new();
    let mut rollup = RollupBuilder::new(now.with_timezone(&Local));
    for path in paths {
        for record in &sessions[path].records {
            if record.timestamp < oldest || record.timestamp > now {
                continue;
            }
            if !seen.insert(record.id.as_str()) {
                continue;
            }
            let usage = crate::usage::pricing::request_usage(
                ProviderKind::Muse,
                Some(&record.model),
                RequestTokens {
                    input: record.input,
                    cache_read: record.cached,
                    cache_creation: 0,
                    output: record.output,
                },
                None,
            );
            rollup.add(
                record.timestamp.with_timezone(&Local),
                &usage,
                Some(&record.model),
                None,
            );
        }
    }
    rollup.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn now() -> DateTime<Utc> {
        Utc.timestamp_opt(1_791_936_000, 0).unwrap()
    }

    #[test]
    fn reads_both_windows_plan_and_email() {
        let response: KeyResponse = serde_json::from_str(
            r#"{
              "is_subs_active": true,
              "require_payment": false,
              "subs_tier_name": "Muse Code Power Usage",
              "user_email": " dev@example.test ",
              "api_key": "LLM|secret",
              "payment_method": {"brand": "visa", "last4": "4242"},
              "subs_usage": {
                "window": {"used_percent": 38.5, "resets_at": 1791942677, "window_duration_mins": 300},
                "weekly": {"used_percent": 34, "resets_at": 1792368000}
              }
            }"#,
        )
        .unwrap();
        let limits = response.into_limits(now()).unwrap();
        assert_eq!(limits.primary.used_percent, Some(39));
        assert_eq!(limits.primary.duration_minutes, Some(300));
        assert_eq!(
            limits.primary.resets_at,
            Utc.timestamp_opt(1_791_942_677, 0).single()
        );
        assert_eq!(limits.secondary.used_percent, Some(34));
        assert_eq!(limits.secondary.duration_minutes, Some(WEEKLY_MINUTES));
        assert_eq!(limits.plan_type.as_deref(), Some("Power"));
        assert_eq!(limits.account_name.as_deref(), Some("dev@example.test"));
    }

    #[test]
    fn idle_window_is_unknown_and_expired_window_restarts_at_zero() {
        let response: KeyResponse = serde_json::from_str(
            r#"{"is_subs_active": true, "subs_tier_name": "Muse Code Everyday Usage"}"#,
        )
        .unwrap();
        let limits = response.into_limits(now()).unwrap();
        assert_eq!(limits.primary, LimitWindow::default());
        assert_eq!(limits.secondary, LimitWindow::default());
        assert_eq!(limits.plan_type.as_deref(), Some("Everyday"));

        let response: KeyResponse = serde_json::from_str(
            r#"{"is_subs_active": true, "subs_usage": {
                "window": {"used_percent": 90, "resets_at": 1791935000, "window_duration_mins": 300}
            }}"#,
        )
        .unwrap();
        let limits = response.into_limits(now()).unwrap();
        assert_eq!(limits.primary.used_percent, Some(0));
        assert_eq!(limits.primary.resets_at, None);
        assert_eq!(limits.secondary, LimitWindow::default());
    }

    #[test]
    fn inactive_or_unpaid_accounts_are_errors() {
        for body in [
            r#"{"is_subs_active": false}"#,
            r#"{}"#,
            r#"{"is_subs_active": true, "require_payment": true}"#,
        ] {
            let response: KeyResponse = serde_json::from_str(body).unwrap();
            assert!(response.into_limits(now()).is_err(), "{body}");
        }
    }

    #[test]
    fn auth_file_accepts_inline_tokens_and_keychain_pointers() {
        let record = parse_auth_file(
            br#"{"providers":{"meta":{"mechanism":"oauth","access_token":" dca:abc ","refresh_token":"r","api_key":"k"}}}"#,
        )
        .unwrap();
        assert!(record.is_login());
        assert_eq!(
            record.access_token.as_deref().map(String::as_str),
            Some("dca:abc")
        );

        let record = parse_auth_file(
            br#"{"providers":{"meta":{"mechanism":"oauth","storage":"keychain"}}}"#,
        )
        .unwrap();
        assert!(record.is_login());
        assert!(record.access_token.is_none());

        assert!(parse_auth_file(br#"{"providers":{}}"#).is_err());
        assert!(require_device_token(Zeroizing::new("LLM|key".into())).is_err());
        assert!(require_device_token(Zeroizing::new("dca:".into())).is_err());
        assert!(require_device_token(Zeroizing::new("dca:token".into())).is_ok());
    }

    #[test]
    fn store_payload_reads_bundles_and_bare_tokens() {
        assert_eq!(
            token_from_store_payload(br#"{"access_token":"dca:x","api_key":"LLM|y"}"#)
                .unwrap()
                .as_str(),
            "dca:x"
        );
        assert_eq!(
            token_from_store_payload(b" dca:bare\n").unwrap().as_str(),
            "dca:bare"
        );
    }

    fn event(id: &str, micros: i64, kind: &str, model: &str, usage: &str) -> String {
        format!(
            r#"{{"schema_version":1,"id":"{id}","recorded_at":{micros},"record_type":"event","payload_type":"runtime.session","payload_schema_version":1,"payload":{{"event":{{"kind":"{kind}","model":{model},"usage":{usage}}}}}}}"#
        )
    }

    #[test]
    fn counts_inference_turns_once_and_ignores_telemetry() {
        let root = tempfile::tempdir().unwrap();
        let micros = (now() - chrono::Duration::hours(1)).timestamp_micros();
        let session = root.path().join("2026/10/28/s1");
        let subagent = session.join("subagent/u1");
        fs::create_dir_all(&subagent).unwrap();
        fs::create_dir_all(root.path().join(".msp-view-v1")).unwrap();
        let turn = event(
            "e1",
            micros,
            "model_completed",
            r#""muse-spark""#,
            r#"{"input_tokens":1000,"output_tokens":200,"cached_tokens":800,"reasoning_tokens":50}"#,
        );
        let lines = [
            turn.clone(),
            event(
                "e2",
                micros + 1,
                "automated_review_completed",
                r#"{"model_id":"muse-wonder"}"#,
                r#"{"input_tokens":300,"output_tokens":30,"total_tokens":330}"#,
            ),
            event(
                "e3",
                micros + 2,
                "resource_usage_sampled",
                r#""muse-spark""#,
                r#"{"input_tokens":999,"output_tokens":999}"#,
            ),
            "not json model_completed".into(),
        ];
        fs::write(session.join("session.jsonl"), lines.join("\n")).unwrap();
        // The subagent log repeats e1 and adds its own turn.
        let sub = [
            turn,
            event(
                "e4",
                micros + 3,
                "model_completed",
                r#""muse-spark""#,
                r#"{"input_tokens":10,"output_tokens":5}"#,
            ),
        ];
        fs::write(subagent.join("session.jsonl"), sub.join("\n")).unwrap();
        fs::write(root.path().join(".msp-view-v1/session.jsonl"), "").unwrap();

        let files = session_files(root.path(), SystemTime::UNIX_EPOCH).unwrap();
        assert_eq!(files.len(), 2);
        let mut sessions = HashMap::new();
        refresh_sessions(&mut sessions, &files);
        let rollup = rollup(&sessions, now());
        let mut total = crate::usage::TokenUsage::default();
        for day in &rollup.daily {
            total.add(&day.usage);
        }
        assert_eq!(total.requests, 3);
        assert_eq!(total.input_tokens, 1_310);
        assert_eq!(total.cached_input_tokens, 800);
        assert_eq!(total.output_tokens, 235);
        let mut models = rollup
            .models
            .iter()
            .map(|(model, _, usage)| (model.as_str(), usage.requests))
            .collect::<Vec<_>>();
        models.sort();
        assert_eq!(models, vec![("muse-spark", 2), ("muse-wonder", 1)]);
    }

    #[test]
    fn missing_sessions_folder_is_empty() {
        let root = tempfile::tempdir().unwrap();
        assert!(
            session_files(&root.path().join("missing"), SystemTime::UNIX_EPOCH)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn plan_names_drop_the_product_prefix() {
        assert_eq!(
            plan_name("Muse Code Maximum Usage").as_deref(),
            Some("Maximum")
        );
        assert_eq!(plan_name("High").as_deref(), Some("High"));
        assert_eq!(plan_name("  "), None);
    }
}
