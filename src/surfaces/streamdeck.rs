//! Local data bridge for the Codex Minibar Stream Deck companion.
//!
//! The Stream Deck plugin deliberately does not know how to authenticate with
//! any provider. It reads a short-lived local endpoint description and asks
//! Minibar for sanitized quota snapshots or popup actions.

use std::{
    collections::HashSet,
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    app::AppState,
    providers::instances::ProviderId,
    providers::registry::{self, ProviderKind},
    quota::limits::ProviderLimits,
    quota::widget_data::{self, ProviderSnapshot},
};

const PLUGIN_FILE_NAME: &str = "com.vertopolkalf.codex-minibar.streamDeckPlugin";
const PLUGIN_DOWNLOAD_URL: &str = "https://raw.githubusercontent.com/vertopolkaLF/codex-minibar/main/data/com.vertopolkalf.codex-minibar.streamDeckPlugin";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallPhase {
    Idle,
    Downloading,
    Launching,
    Launched,
    Failed(String),
}

/// Downloads the latest packaged plugin and hands it to the registered
/// Stream Deck installer without blocking the settings UI.
pub fn install_latest_plugin_async(on_phase: impl Fn(InstallPhase) + Send + 'static) {
    on_phase(InstallPhase::Downloading);
    thread::spawn(move || {
        let result = (|| -> anyhow::Result<()> {
            let plugin_path = download_latest_plugin()?;
            on_phase(InstallPhase::Launching);
            crate::platform::shell::open_path(&plugin_path)
        })();

        match result {
            Ok(()) => on_phase(InstallPhase::Launched),
            Err(error) => {
                let message = error.to_string();
                crate::surfaces::notifications::show_error("Stream Deck plugin", &message);
                on_phase(InstallPhase::Failed(message));
            }
        }
    });
}

fn download_latest_plugin() -> anyhow::Result<PathBuf> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let directory = std::env::temp_dir().join("Codex Minibar");
    fs::create_dir_all(&directory)?;
    let path = directory.join(format!(
        "codex-minibar-streamdeck-{}-{stamp}-{PLUGIN_FILE_NAME}",
        std::process::id()
    ));
    crate::platform::net::download(PLUGIN_DOWNLOAD_URL, &path)?;
    Ok(path)
}

pub const PROTOCOL_VERSION: u32 = 1;
const LOOPBACK_HOST: &str = "127.0.0.1";
/// Requests are one small JSON line; anything longer is hostile or broken.
const MAX_REQUEST_BYTES: u64 = 16 * 1024;
const MAX_CONCURRENT_CONNECTIONS: usize = 8;
const IO_TIMEOUT: Duration = Duration::from_secs(3);

/// Popup page requested by a Stream Deck key press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupTarget {
    Provider(ProviderId),
    Accounts(ProviderId),
}

/// Commands that must be executed by the existing tray/UI bridge thread.
#[derive(Clone, Debug)]
pub enum Command {
    #[cfg(not(windows))]
    ShowProvider {
        provider: ProviderId,
    },
    OpenPopup {
        target: Option<PopupTarget>,
    },
    RefreshData,
    #[cfg(not(windows))]
    RefreshAfterResume,
    /// Settings on the Command Palette page.
    OpenCommandPaletteSettings,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    Catalog {
        token: String,
    },
    Snapshot {
        token: String,
    },
    Refresh {
        token: String,
    },
    OpenPopup {
        token: String,
        provider: Option<String>,
    },
    /// Dock bands and provider summaries for the Command Palette extension.
    Palette {
        token: String,
    },
    OpenSettings {
        token: String,
    },
    /// The report `codex-minibar status` prints.
    Status {
        token: String,
    },
}

#[derive(Clone, Debug, Serialize)]
struct Endpoint {
    protocol: u32,
    host: String,
    port: u16,
    token: String,
    executable: String,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Response {
    Catalog {
        ok: bool,
        protocol: u32,
        providers: Vec<ProviderInfo>,
    },
    Snapshot {
        ok: bool,
        protocol: u32,
        observed_at: DateTime<Utc>,
        executable: String,
        providers: Vec<ProviderSnapshot>,
    },
    Palette {
        ok: bool,
        protocol: u32,
        observed_at: DateTime<Utc>,
        #[serde(flatten)]
        payload: crate::surfaces::cmdpal::Payload,
    },
    Status {
        ok: bool,
        protocol: u32,
        report: crate::surfaces::status::Report,
    },
    Accepted {
        ok: bool,
    },
    Error {
        ok: bool,
        error: String,
    },
}

/// One provider instance. `id` is the instance id (the primary instance
/// keeps the driver id) and `kind` the driver id shared by its instances.
#[derive(Debug, Serialize)]
struct ProviderInfo {
    id: String,
    kind: String,
    name: String,
    badge: Option<String>,
    enabled: bool,
    icon: String,
    metrics: Vec<MetricInfo>,
}

#[derive(Debug, Serialize)]
struct MetricInfo {
    id: String,
    label: String,
}

/// Starts the loopback server and returns the queue consumed by the UI-owned
/// background bridge. Starting it from that bridge keeps popup activation on
/// the same thread as tray activation and avoids a second application runtime.
pub fn start_server(state: Arc<AppState>) -> mpsc::Receiver<Command> {
    let (commands_tx, commands_rx) = mpsc::channel();
    #[cfg(not(windows))]
    crate::platform::linux::dbus::start(Arc::clone(&state), commands_tx.clone());
    #[cfg(not(windows))]
    crate::platform::linux::resume::start(commands_tx.clone());
    thread::spawn(move || {
        let endpoint_path = match crate::platform::paths::streamdeck_endpoint() {
            Ok(path) => path,
            Err(error) => {
                eprintln!("Stream Deck bridge could not resolve its endpoint path: {error:#}");
                return;
            }
        };
        if let Err(error) = run_server(state, commands_tx, endpoint_path) {
            eprintln!("Stream Deck bridge stopped: {error}");
        }
    });
    commands_rx
}

fn run_server(
    state: Arc<AppState>,
    commands_tx: mpsc::Sender<Command>,
    endpoint_path: PathBuf,
) -> io::Result<()> {
    let listener = TcpListener::bind((LOOPBACK_HOST, 0))?;
    let address = listener.local_addr()?;
    let token = generate_token()?;
    let executable = std::env::current_exe()
        .ok()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    let endpoint = Endpoint {
        protocol: PROTOCOL_VERSION,
        host: LOOPBACK_HOST.into(),
        port: address.port(),
        token: token.clone(),
        executable,
    };

    let endpoint_json = serde_json::to_vec_pretty(&endpoint)
        .map_err(|error| io::Error::other(format!("serialize endpoint: {error}")))?;
    write_endpoint(&endpoint_path, &endpoint_json)?;

    let active = Arc::new(AtomicUsize::new(0));
    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => {
                if active.fetch_add(1, Ordering::AcqRel) >= MAX_CONCURRENT_CONNECTIONS {
                    active.fetch_sub(1, Ordering::AcqRel);
                    continue;
                }
                let state = Arc::clone(&state);
                let commands_tx = commands_tx.clone();
                let token = token.clone();
                let slot = ConnectionSlot(Arc::clone(&active));
                // A failed spawn drops the closure, and with it the slot.
                let _ = thread::Builder::new().spawn(move || {
                    let _slot = slot;
                    serve_connection(stream, state, commands_tx, &token);
                });
            }
            Err(error) => eprintln!("Stream Deck bridge connection failed: {error}"),
        }
    }
    Ok(())
}

/// The endpoint contains the loopback authorization token. Publish complete
/// JSON in one rename, with private Unix permissions even when replacing an
/// older endpoint created with the user's default umask.
fn write_endpoint(path: &std::path::Path, contents: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("endpoint path has no parent directory"))?;
    fs::create_dir_all(parent)?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    staged.write_all(contents)?;
    staged.as_file().sync_all()?;
    publish_endpoint(staged, path)
}

#[cfg(not(windows))]
fn publish_endpoint(staged: tempfile::NamedTempFile, path: &std::path::Path) -> io::Result<()> {
    staged.persist(path).map_err(|error| error.error)?;
    Ok(())
}

/// ReplaceFile preserves existing readers' handles, unlike MoveFileEx (used by
/// tempfile::persist). Close our staging handle before Windows opens it again.
#[cfg(windows)]
fn publish_endpoint(staged: tempfile::NamedTempFile, path: &std::path::Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{Foundation::ERROR_FILE_NOT_FOUND, Storage::FileSystem::ReplaceFileW};
    let staged = staged.into_temp_path();
    let destination: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let source: Vec<u16> = staged.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: paths are NUL-terminated and live for the call; optional pointers
    // are null. The staging guard removes the temporary file on failure.
    if unsafe {
        ReplaceFileW(
            destination.as_ptr(),
            source.as_ptr(),
            std::ptr::null(),
            0,
            std::ptr::null(),
            std::ptr::null(),
        )
    } != 0
    {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() != Some(ERROR_FILE_NOT_FOUND as i32) {
        return Err(error);
    }
    // First publication has no destination. Do not overwrite one created by a
    // concurrent writer after ReplaceFile reported a missing file.
    staged
        .persist_noclobber(path)
        .map_err(|error| error.error)?;
    Ok(())
}

/// Releases a connection-handler slot even if the handler panics.
struct ConnectionSlot(Arc<AtomicUsize>);

impl Drop for ConnectionSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// 128 bits from the OS CSPRNG, hex encoded.
#[cfg(not(windows))]
fn generate_token() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    crate::platform::linux::random_bytes(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// 128 bits from the OS CSPRNG, hex encoded.
#[cfg(windows)]
fn generate_token() -> io::Result<String> {
    use windows_sys::Win32::Security::Cryptography::{
        BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
    };
    let mut bytes = [0u8; 16];
    // SAFETY: the buffer is valid for `bytes.len()` writable bytes and a null
    // algorithm handle is allowed with the system-preferred RNG flag.
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status != 0 {
        return Err(io::Error::other(format!(
            "BCryptGenRandom failed: {status:#x}"
        )));
    }
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn serve_connection(
    mut stream: TcpStream,
    state: Arc<AppState>,
    commands_tx: mpsc::Sender<Command>,
    expected_token: &str,
) {
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let mut line = String::new();
    let read_result = match stream.try_clone() {
        Ok(reader) => BufReader::new(reader.take(MAX_REQUEST_BYTES)).read_line(&mut line),
        Err(error) => Err(error),
    };
    if read_result.is_ok() && !line.ends_with('\n') && line.len() as u64 >= MAX_REQUEST_BYTES {
        let _ = write_response(
            &mut stream,
            &Response::Error {
                ok: false,
                error: "request too large".into(),
            },
        );
        return;
    }
    let response = match read_result {
        Ok(0) => Response::Error {
            ok: false,
            error: "empty request".into(),
        },
        Ok(_) => match serde_json::from_str::<Request>(line.trim()) {
            Ok(request) => handle_request(request, &state, &commands_tx, expected_token),
            Err(error) => Response::Error {
                ok: false,
                error: format!("invalid request: {error}"),
            },
        },
        Err(error) => Response::Error {
            ok: false,
            error: format!("read request: {error}"),
        },
    };
    let _ = write_response(&mut stream, &response);
}

fn handle_request(
    request: Request,
    state: &AppState,
    commands_tx: &mpsc::Sender<Command>,
    expected_token: &str,
) -> Response {
    let token = match &request {
        Request::Catalog { token }
        | Request::Snapshot { token }
        | Request::Refresh { token }
        | Request::OpenPopup { token, .. }
        | Request::Palette { token }
        | Request::OpenSettings { token }
        | Request::Status { token } => token,
    };
    if token != expected_token {
        return Response::Error {
            ok: false,
            error: "unauthorized bridge request".into(),
        };
    }

    match request {
        Request::Catalog { .. } => Response::Catalog {
            ok: true,
            protocol: PROTOCOL_VERSION,
            providers: build_catalog(state),
        },
        Request::Snapshot { .. } => build_snapshot(state),
        Request::Status { .. } => Response::Status {
            ok: true,
            protocol: PROTOCOL_VERSION,
            report: status_report(state),
        },
        Request::Palette { .. } => {
            let limits = state
                .limits
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            Response::Palette {
                ok: true,
                protocol: PROTOCOL_VERSION,
                observed_at: Utc::now(),
                payload: crate::surfaces::cmdpal::payload(&limits),
            }
        }
        Request::OpenSettings { .. } => match commands_tx.send(Command::OpenCommandPaletteSettings)
        {
            Ok(()) => Response::Accepted { ok: true },
            Err(error) => Response::Error {
                ok: false,
                error: format!("queue settings action: {error}"),
            },
        },
        Request::Refresh { .. } => match commands_tx.send(Command::RefreshData) {
            Ok(()) => Response::Accepted { ok: true },
            Err(error) => Response::Error {
                ok: false,
                error: format!("queue data refresh: {error}"),
            },
        },
        Request::OpenPopup { provider, .. } => {
            let target = match provider {
                Some(id) => {
                    let entries = published_entries();
                    match resolve_popup_target(&entries, &id) {
                        Ok(target) => target,
                        Err(error) => {
                            return Response::Error { ok: false, error };
                        }
                    }
                }
                None => None,
            };
            match commands_tx.send(Command::OpenPopup { target }) {
                Ok(()) => {
                    #[cfg(windows)]
                    super::taskbar::wake_bridge();
                    Response::Accepted { ok: true }
                }
                Err(error) => Response::Error {
                    ok: false,
                    error: format!("queue popup action: {error}"),
                },
            }
        }
    }
}

#[derive(Clone, Debug)]
struct PublishedEntry {
    provider: ProviderId,
    enabled: bool,
    group: Option<String>,
    standalone: bool,
}

impl PublishedEntry {
    fn in_group(&self, driver: ProviderKind, group_name: &str) -> bool {
        self.provider.kind() == driver
            && if group_name.is_empty() {
                !self.standalone && self.group.is_none()
            } else {
                self.group.as_deref() == Some(group_name)
            }
    }
}

fn published_entries() -> Vec<PublishedEntry> {
    let enabled = crate::providers::instances::published_enabled_providers();
    crate::providers::instances::published_providers()
        .into_iter()
        .map(|provider| PublishedEntry {
            provider,
            enabled: enabled.contains(&provider),
            group: provider.account_group(),
            standalone: provider.is_standalone(),
        })
        .collect()
}

fn group_members(
    entries: &[PublishedEntry],
    driver: ProviderKind,
    group_name: &str,
    enabled_only: bool,
) -> Vec<ProviderId> {
    entries
        .iter()
        .filter(|entry| (!enabled_only || entry.enabled) && entry.in_group(driver, group_name))
        .map(|entry| entry.provider)
        .collect()
}

fn named_group_names(entries: &[PublishedEntry], driver: ProviderKind) -> Vec<String> {
    let mut names = entries
        .iter()
        .filter(|entry| entry.provider.kind() == driver)
        .filter_map(|entry| entry.group.clone())
        .collect::<Vec<_>>();
    names.sort();
    names.dedup();
    names
}

fn resolve_popup_target(
    entries: &[PublishedEntry],
    id: &str,
) -> Result<Option<PopupTarget>, String> {
    if let Some((driver, group_name)) = widget_data::parse_group_id(id) {
        let members = group_members(entries, driver, group_name, true);
        return Ok(members.first().copied().map(PopupTarget::Accounts));
    }
    ProviderId::lookup(id)
        .map(|provider| Some(PopupTarget::Provider(provider)))
        .ok_or_else(|| format!("unknown provider: {id}"))
}

fn build_catalog(state: &AppState) -> Vec<ProviderInfo> {
    let limits = state
        .limits
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let entries = published_entries();
    build_catalog_for(&entries, &limits)
}

fn build_catalog_for(entries: &[PublishedEntry], limits: &ProviderLimits) -> Vec<ProviderInfo> {
    let mut catalog = Vec::new();
    let mut seen_drivers = HashSet::new();

    for entry in entries {
        let driver = entry.provider.kind();
        let descriptor = registry::descriptor(driver);
        if seen_drivers.insert(driver) {
            let all_shared = group_members(entries, driver, "", false);
            if all_shared.len() >= 2 {
                let enabled_shared = group_members(entries, driver, "", true);
                let metric_members = if enabled_shared.is_empty() {
                    &all_shared
                } else {
                    &enabled_shared
                };
                catalog.push(group_provider_info(
                    driver,
                    "",
                    None,
                    enabled_shared.len() >= 2,
                    metric_members,
                    limits,
                ));
            }
            for name in named_group_names(entries, driver) {
                let all_named = group_members(entries, driver, &name, false);
                let enabled_named = group_members(entries, driver, &name, true);
                let metric_members = if enabled_named.is_empty() {
                    &all_named
                } else {
                    &enabled_named
                };
                catalog.push(group_provider_info(
                    driver,
                    &name,
                    Some(crate::providers::instances::badge_text("", &name)),
                    !enabled_named.is_empty(),
                    metric_members,
                    limits,
                ));
            }
        }

        let metrics = widget_data::metric_catalog(driver, limits.get(entry.provider))
            .into_iter()
            .map(|(id, label)| MetricInfo { id, label })
            .collect();
        catalog.push(ProviderInfo {
            id: entry.provider.id().into(),
            kind: descriptor.id.into(),
            name: entry.provider.qualified_name(),
            badge: entry.provider.badge().map(|badge| badge.text),
            enabled: entry.enabled,
            icon: registry::icon(driver).into(),
            metrics,
        });
    }
    catalog
}

fn group_provider_info(
    driver: ProviderKind,
    group_name: &str,
    badge: Option<String>,
    enabled: bool,
    metric_members: &[ProviderId],
    limits: &ProviderLimits,
) -> ProviderInfo {
    let descriptor = registry::descriptor(driver);
    let metrics = widget_data::group_metric_catalog(driver, metric_members, limits)
        .into_iter()
        .map(|(id, label)| MetricInfo { id, label })
        .collect();
    ProviderInfo {
        id: widget_data::group_id(driver, group_name),
        kind: descriptor.id.into(),
        name: crate::surfaces::taskbar::model::group_title(driver, group_name),
        badge,
        enabled,
        icon: registry::icon(driver).into(),
        metrics,
    }
}

/// The report `codex-minibar status` and the Linux D-Bus service publish.
pub(crate) fn status_report(state: &AppState) -> crate::surfaces::status::Report {
    // Built from a copy: the D-Bus service polls this, and building can
    // rasterize provider marks, so workers must not wait on the lock.
    let limits = state
        .limits
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    crate::surfaces::status::report(&limits)
}

fn build_snapshot(state: &AppState) -> Response {
    let limits = state
        .limits
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let entries = published_entries();
    let now = Utc::now();
    Response::Snapshot {
        ok: true,
        protocol: PROTOCOL_VERSION,
        observed_at: now,
        executable: std::env::current_exe()
            .ok()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default(),
        providers: build_snapshot_providers(&entries, &limits, now),
    }
}

fn build_snapshot_providers(
    entries: &[PublishedEntry],
    limits: &ProviderLimits,
    now: DateTime<Utc>,
) -> Vec<ProviderSnapshot> {
    let mut providers = Vec::new();
    let mut seen_drivers = HashSet::new();

    for entry in entries {
        let driver = entry.provider.kind();
        if seen_drivers.insert(driver) {
            let driver_count = entries
                .iter()
                .filter(|other| other.provider.kind() == driver)
                .count();
            let enabled_shared = group_members(entries, driver, "", true);
            if driver_count >= 2 && !enabled_shared.is_empty() {
                providers.push(widget_data::group_snapshot(
                    driver,
                    "",
                    &enabled_shared,
                    limits,
                    now,
                ));
            }
            for name in named_group_names(entries, driver) {
                let enabled_named = group_members(entries, driver, &name, true);
                if !enabled_named.is_empty() {
                    providers.push(widget_data::group_snapshot(
                        driver,
                        &name,
                        &enabled_named,
                        limits,
                        now,
                    ));
                }
            }
        }
        providers.push(widget_data::snapshot(entry.provider, limits));
    }
    providers
}

fn write_response(stream: &mut impl Write, response: &Response) -> io::Result<()> {
    let mut stream = io::BufWriter::with_capacity(32 * 1024, stream);
    serde_json::to_writer(&mut stream, response)
        .map_err(|error| io::Error::other(format!("serialize response: {error}")))?;
    stream.write_all(b"\n")?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct ResponseWriter {
        bytes: Vec<u8>,
        writes: usize,
        flushed: bool,
        fail_flush: bool,
    }

    impl Write for ResponseWriter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.writes += 1;
            self.bytes.write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.flushed = true;
            if self.fail_flush {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            Ok(())
        }
    }

    #[test]
    fn response_batches_small_frames_and_streams_large_frames_verbatim() {
        for response in [
            Response::Accepted { ok: true },
            Response::Error {
                ok: false,
                error: "line\n\"quoted\"".repeat(8192),
            },
        ] {
            let mut expected = serde_json::to_vec(&response).unwrap();
            expected.push(b'\n');
            let mut writer = ResponseWriter::default();
            write_response(&mut writer, &response).unwrap();
            assert_eq!(writer.bytes, expected);
            assert!(writer.flushed);
            if matches!(response, Response::Accepted { .. }) {
                assert_eq!(writer.writes, 1);
            } else {
                assert!(writer.writes > 1);
            }
        }
    }

    #[test]
    fn response_propagates_write_and_flush_errors() {
        let response = Response::Accepted { ok: true };
        let mut short = &mut [0u8; 11][..];
        assert_eq!(
            write_response(&mut short, &response).unwrap_err().kind(),
            io::ErrorKind::WriteZero
        );
        let mut writer = ResponseWriter {
            fail_flush: true,
            ..Default::default()
        };
        assert_eq!(
            write_response(&mut writer, &response).unwrap_err().kind(),
            io::ErrorKind::BrokenPipe
        );
    }

    #[test]
    fn endpoint_publication_creates_then_replaces_a_complete_document() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory
            .path()
            .join("nested")
            .join("streamdeck-bridge.json");
        write_endpoint(&path, b"first-fixture").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"first-fixture");
        write_endpoint(&path, b"second-fixture").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second-fixture");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn endpoint_publication_replaces_the_file_instead_of_truncating_a_readers_copy() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("streamdeck-bridge.json");
        fs::write(&path, br#"{"token":"old-fixture"}"#).unwrap();
        let mut reader = fs::File::open(&path).unwrap();
        let new = br#"{"token":"new-fixture"}"#;
        write_endpoint(&path, new).unwrap();
        assert_eq!(fs::read(&path).unwrap(), new);
        let mut previous = String::new();
        reader.read_to_string(&mut previous).unwrap();
        assert_eq!(previous, r#"{"token":"old-fixture"}"#);
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn endpoint_publication_replaces_a_symlink_without_writing_its_target() {
        use std::os::unix::fs::symlink;
        let directory = tempfile::tempdir().unwrap();
        let outside = directory.path().join("unrelated.json");
        let endpoint = directory.path().join("streamdeck-bridge.json");
        fs::write(&outside, b"unchanged").unwrap();
        symlink(&outside, &endpoint).unwrap();
        write_endpoint(&endpoint, br#"{"token":"fixture"}"#).unwrap();
        assert_eq!(fs::read(&outside).unwrap(), b"unchanged");
        assert!(
            !fs::symlink_metadata(&endpoint)
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    fn extract_js_object_block<'a>(source: &'a str, anchor: &str) -> &'a str {
        let start = source
            .find(anchor)
            .unwrap_or_else(|| panic!("missing anchor: {anchor}"));
        let after_anchor = &source[start + anchor.len()..];
        let open_rel = after_anchor
            .find('{')
            .unwrap_or_else(|| panic!("missing opening brace after: {anchor}"));
        let block_start = start + anchor.len() + open_rel;
        let bytes = source.as_bytes();
        let mut depth = 0usize;
        let mut index = block_start;
        let mut quote: Option<u8> = None;
        while index < bytes.len() {
            let byte = bytes[index];
            if let Some(q) = quote {
                if byte == b'\\' {
                    index += 2;
                    continue;
                }
                if byte == q {
                    quote = None;
                }
                index += 1;
                continue;
            }
            match byte {
                b'"' | b'\'' | b'`' => quote = Some(byte),
                b'/' if bytes.get(index + 1) == Some(&b'/') => {
                    while index < bytes.len() && bytes[index] != b'\n' {
                        index += 1;
                    }
                    continue;
                }
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return &source[block_start..=index];
                    }
                }
                _ => {}
            }
            index += 1;
        }
        panic!("unterminated object block after: {anchor}");
    }

    fn top_level_js_object_keys(block: &str) -> Vec<String> {
        let bytes = block.as_bytes();
        let mut keys = Vec::new();
        let mut depth = 0usize;
        let mut index = 0usize;
        while index < bytes.len() {
            let byte = bytes[index];
            if byte == b'/' && bytes.get(index + 1) == Some(&b'/') {
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
                continue;
            }
            if byte == b'{' {
                depth += 1;
                index += 1;
                continue;
            }
            if byte == b'}' {
                depth -= 1;
                index += 1;
                continue;
            }
            if depth == 1 && (byte == b'"' || byte == b'\'' || byte.is_ascii_alphanumeric()) {
                let (key, next_index) = if byte == b'"' || byte == b'\'' {
                    let quote = byte;
                    let start = index + 1;
                    let mut end = start;
                    while end < bytes.len() && bytes[end] != quote {
                        end += 1;
                    }
                    (block[start..end].to_owned(), end + 1)
                } else {
                    let start = index;
                    let mut end = start;
                    while end < bytes.len()
                        && (bytes[end].is_ascii_alphanumeric()
                            || bytes[end] == b'_'
                            || bytes[end] == b'-')
                    {
                        end += 1;
                    }
                    (block[start..end].to_owned(), end)
                };
                let mut lookahead = next_index;
                while lookahead < bytes.len() && bytes[lookahead].is_ascii_whitespace() {
                    lookahead += 1;
                }
                if bytes.get(lookahead) == Some(&b':') {
                    keys.push(key);
                }
                index = next_index;
                continue;
            }
            if byte == b'"' || byte == b'\'' || byte == b'`' {
                let quote = byte;
                index += 1;
                while index < bytes.len() {
                    if bytes[index] == b'\\' {
                        index += 2;
                        continue;
                    }
                    if bytes[index] == quote {
                        index += 1;
                        break;
                    }
                    index += 1;
                }
                continue;
            }
            index += 1;
        }
        keys
    }

    #[test]
    fn streamdeck_plugin_covers_every_provider_icon_and_fallback() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));

        let render_ts = fs::read_to_string(root.join("streamdeck/src/render.ts"))
            .expect("read streamdeck/src/render.ts");
        let logos_block = extract_js_object_block(&render_ts, "const PROVIDER_LOGOS");
        let logo_keys = top_level_js_object_keys(logos_block);

        for descriptor in registry::PROVIDERS {
            assert!(
                logo_keys.iter().any(|key| key == descriptor.icon),
                "streamdeck/src/render.ts PROVIDER_LOGOS is missing icon '{}'",
                descriptor.icon
            );
        }
        assert!(
            logo_keys.iter().any(|key| key == "chatgpt"),
            "streamdeck/src/render.ts PROVIDER_LOGOS is missing icon 'chatgpt'"
        );

        let inspector_html = fs::read_to_string(
            root.join("streamdeck/com.vertopolkalf.codex-minibar.sdPlugin/ui/index.html"),
        )
        .expect("read streamdeck inspector index.html");
        let fallback_block = extract_js_object_block(&inspector_html, "const fallbackProviders");
        let fallback_keys = top_level_js_object_keys(fallback_block);

        for descriptor in registry::PROVIDERS {
            assert!(
                fallback_keys.iter().any(|key| key == descriptor.id),
                "streamdeck inspector fallbackProviders is missing provider '{}'",
                descriptor.id
            );
        }
    }

    fn entry(
        kind: ProviderKind,
        id: &str,
        enabled: bool,
        group: Option<&str>,
        standalone: bool,
    ) -> PublishedEntry {
        PublishedEntry {
            provider: ProviderId::new(kind, id),
            enabled,
            group: group.map(str::to_owned),
            standalone,
        }
    }

    #[test]
    fn catalog_and_snapshots_expose_shared_and_named_groups_in_driver_order() {
        let a1 = ProviderId::primary(ProviderKind::Antigravity);
        let a2 = ProviderId::new(ProviderKind::Antigravity, "antigravity-2");
        let a_work = ProviderId::new(ProviderKind::Antigravity, "antigravity-work");
        let a_solo = ProviderId::new(ProviderKind::Antigravity, "antigravity-solo");
        let codex = ProviderId::primary(ProviderKind::Codex);

        let entries = vec![
            entry(ProviderKind::Codex, "codex", true, None, false),
            entry(ProviderKind::Antigravity, "antigravity", true, None, false),
            entry(
                ProviderKind::Antigravity,
                "antigravity-2",
                true,
                None,
                false,
            ),
            entry(
                ProviderKind::Antigravity,
                "antigravity-work",
                true,
                Some("Work"),
                false,
            ),
            entry(
                ProviderKind::Antigravity,
                "antigravity-solo",
                true,
                None,
                true,
            ),
        ];

        let mut limits = ProviderLimits::default();
        limits.get_mut(a1).primary.used_percent = Some(20);
        limits.get_mut(a2).primary.used_percent = Some(40);
        limits.get_mut(a_work).primary.used_percent = Some(90);
        limits.get_mut(a_solo).primary.used_percent = Some(10);
        limits.get_mut(codex).primary.used_percent = Some(50);

        let catalog = build_catalog_for(&entries, &limits);
        let catalog_ids = catalog
            .iter()
            .map(|item| (item.id.as_str(), item.enabled, item.badge.as_deref()))
            .collect::<Vec<_>>();
        // Single-account Codex gets no group; Antigravity groups precede its instances.
        assert_eq!(
            catalog_ids,
            vec![
                ("codex", true, None),
                ("group:antigravity", true, None),
                ("group:antigravity:Work", true, Some("WO")),
                ("antigravity", true, None),
                ("antigravity-2", true, None),
                ("antigravity-work", true, None),
                ("antigravity-solo", true, None),
            ]
        );

        let now = Utc::now();
        let snapshots = build_snapshot_providers(&entries, &limits, now);
        let shared = snapshots
            .iter()
            .find(|item| item.id == "group:antigravity")
            .unwrap();
        assert_eq!(shared.primary.remaining_total, Some(140));
        assert_eq!(shared.primary.capacity, Some(200));

        let work = snapshots
            .iter()
            .find(|item| item.id == "group:antigravity:Work")
            .unwrap();
        assert_eq!(work.primary.remaining_total, Some(10));
        assert_eq!(work.primary.capacity, Some(100));
        assert_eq!(work.badge.as_deref(), Some("WO"));

        // Standalone account was excluded from Shared.
        assert!(!snapshots.iter().any(|item| item.id == "group:codex"));
    }

    #[test]
    fn partially_disabled_shared_group_keeps_snapshot_while_all_disabled_drops_it() {
        let a1 = ProviderId::primary(ProviderKind::Antigravity);
        let a2 = ProviderId::new(ProviderKind::Antigravity, "antigravity-2");
        let a_work = ProviderId::new(ProviderKind::Antigravity, "antigravity-work");

        let partial = vec![
            entry(ProviderKind::Antigravity, "antigravity", true, None, false),
            entry(
                ProviderKind::Antigravity,
                "antigravity-2",
                false,
                None,
                false,
            ),
            entry(
                ProviderKind::Antigravity,
                "antigravity-work",
                false,
                Some("Work"),
                false,
            ),
        ];

        let mut limits = ProviderLimits::default();
        limits.get_mut(a1).primary.used_percent = Some(25);
        limits.get_mut(a2).primary.used_percent = Some(90);
        limits.get_mut(a_work).primary.used_percent = Some(10);

        let catalog = build_catalog_for(&partial, &limits);
        let shared_info = catalog
            .iter()
            .find(|item| item.id == "group:antigravity")
            .unwrap();
        assert!(!shared_info.enabled);
        let work_info = catalog
            .iter()
            .find(|item| item.id == "group:antigravity:Work")
            .unwrap();
        assert!(!work_info.enabled);

        let now = Utc::now();
        let snapshots = build_snapshot_providers(&partial, &limits, now);
        let shared = snapshots
            .iter()
            .find(|item| item.id == "group:antigravity")
            .expect("shared snapshot stays alive while one shared member is enabled");
        assert_eq!(shared.primary.remaining_total, Some(75));
        assert_eq!(shared.primary.capacity, Some(100));
        assert!(
            !snapshots
                .iter()
                .any(|item| item.id == "group:antigravity:Work"),
            "all-disabled named group must not emit a snapshot"
        );

        let all_disabled = vec![
            entry(ProviderKind::Antigravity, "antigravity", false, None, false),
            entry(
                ProviderKind::Antigravity,
                "antigravity-2",
                false,
                None,
                false,
            ),
        ];
        assert!(
            !build_snapshot_providers(&all_disabled, &limits, now)
                .iter()
                .any(|item| item.id == "group:antigravity")
        );
    }

    #[test]
    fn popup_target_resolves_groups_disabled_groups_and_unknown_ids() {
        let a1 = ProviderId::primary(ProviderKind::Antigravity);
        let a2 = ProviderId::new(ProviderKind::Antigravity, "antigravity-2");
        let a_work = ProviderId::new(ProviderKind::Antigravity, "antigravity-work");
        let entries = vec![
            entry(ProviderKind::Antigravity, "antigravity", false, None, false),
            entry(
                ProviderKind::Antigravity,
                "antigravity-2",
                true,
                None,
                false,
            ),
            entry(
                ProviderKind::Antigravity,
                "antigravity-work",
                false,
                Some("Work"),
                false,
            ),
        ];

        assert_eq!(
            resolve_popup_target(&entries, "group:antigravity"),
            Ok(Some(PopupTarget::Accounts(a2)))
        );
        assert_eq!(
            resolve_popup_target(&entries, "group:antigravity:Work"),
            Ok(None)
        );
        assert_eq!(
            resolve_popup_target(&entries, "antigravity"),
            Ok(Some(PopupTarget::Provider(a1)))
        );
        assert_eq!(
            resolve_popup_target(&entries, "antigravity-work"),
            Ok(Some(PopupTarget::Provider(a_work)))
        );
        assert!(resolve_popup_target(&entries, "group:unknown").is_err());
        assert!(resolve_popup_target(&entries, "no-such-provider").is_err());
    }
}
