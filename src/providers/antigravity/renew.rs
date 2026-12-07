//! Renews an expired `agy` 1.5 profile sign-in the way T3 Code keeps its own
//! profiles signed in: start `agy acp` on the profile and authenticate. agy
//! then exchanges the refresh token it stored at sign-in and rewrites
//! `antigravity-acp/antigravity-oauth-token`; Minibar never handles that
//! refresh token itself.
//!
//! The exchange is the ACP `initialize` and `authenticate` requests only: no
//! session starts, so nothing is unpacked, no conversation is recorded and the
//! account's quota is untouched. Renewal never signs in interactively, and agy
//! is given a browser command that opens nothing.
//!
//! Every attempt has a hard deadline, fixed before agy starts: a watchdog
//! thread ends agy and everything it started when it passes, and no read or
//! write on agy's pipes is waited for past it. Failures carry only
//! Minibar's own description, the request and agy's numeric error code,
//! never text from agy.

use std::{
    env,
    ffi::OsStr,
    fmt, fs,
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

use serde_json::{Value, json};

use crate::providers::support;

/// First argument that makes Minibar exit at once. It is agy's browser
/// command during renewals, so a sign-in prompt can never open a page.
pub const DISCARD_URL_ARG: &str = "--antigravity-discard-url";

/// The ACP app data folder T3 Code and `agy acp --login` use in a profile.
const APP_DATA_DIR: &str = "antigravity-acp";

/// Longest one agy may run, from start to exit. agy answers in well under a
/// second once warm, but its first start after boot (a 235 MB binary the
/// antivirus scans) has taken over 20 seconds.
const ATTEMPT_DEADLINE: Duration = Duration::from_secs(120);
/// Longest a renewal may hold the renewal turn, across every agy it tries.
const RENEWAL_BUDGET: Duration = Duration::from_secs(180);
/// agy shuts down on its own once its input closes, in about half a second.
const EXIT_TIMEOUT: Duration = Duration::from_secs(10);
/// ACP messages during sign-in are a few kilobytes; anything longer is not
/// an answer worth buffering.
const MAX_LINE: usize = 1 << 20;
/// Lines read ahead of the exchange; agy waits when they are not taken.
const READ_AHEAD: usize = 64;
/// How often a write to a full non-blocking pipe is retried.
const WRITE_RETRY: Duration = Duration::from_millis(10);

/// ACP's `auth_required`: the one `authenticate` error that ends a renewal
/// early, because agy declined the account itself. agy 1.5 (the build T3
/// Code ships) answers a signed-out profile with JSON-RPC's generic internal
/// error (-32603), which a broken agy sends too, so that one and every other
/// failure move on to the next agy. The token on disk decides either way.
const AUTH_REQUIRED: i64 = -32000;

/// Inherited variables that would point agy at another account, project or
/// browser. T3 Code clears the same list before it starts agy.
pub(super) const CLEARED_ENVIRONMENT: &[&str] = &[
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "GOOGLE_CLOUD_PROJECT",
    "GOOGLE_CLOUD_LOCATION",
    "GOOGLE_CLOUD_QUOTA_PROJECT",
    "GOOGLE_GENAI_USE_VERTEXAI",
    "GCLOUD_PROJECT",
    "CLOUDSDK_CORE_PROJECT",
    "AGY_ACP_CCPA_PROJECT",
    "AGY_ACP_ENABLE_OAUTH",
    "GEMINI_HOME",
    "AGY_ACP_FORCE_FILE_STORAGE",
    "BROWSER",
    "ELECTRON_RUN_AS_NODE",
    "CHROME_CRASHPAD_PIPE_NAME",
];

/// One renewal at a time: profiles that expired together renew in turn.
static RENEWING: Mutex<()> = Mutex::new(());

/// Whether this process was started as agy's browser during a renewal.
pub fn is_discard_url_request() -> bool {
    env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == DISCARD_URL_ARG)
}

/// Why a renewal failed, in Minibar's words only: agy's own error text can
/// carry sign-in links or OAuth details, so it is never kept or logged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Failure {
    NotInstalled,
    NotStarted(io::ErrorKind),
    NoPipes,
    /// agy answered the request with a JSON-RPC error.
    Refused {
        method: &'static str,
        code: i64,
    },
    /// agy exited, or closed its output, before answering.
    Stopped {
        method: &'static str,
    },
    TimedOut {
        method: &'static str,
    },
    /// agy sent a line longer than [`MAX_LINE`].
    Oversized {
        method: &'static str,
    },
    /// agy stopped reading its input.
    Unwritable {
        method: &'static str,
    },
    /// The reply carried the request's id but was not a JSON-RPC 2.0
    /// response with exactly one of `result` and a well-formed `error`.
    Malformed {
        method: &'static str,
    },
    /// agy finished the exchange but the profile's token is still expired.
    LeftExpired,
    /// The worker that asked was retired (its instance was turned off or
    /// changed) before the renewal finished, so no further agy was started.
    Retired,
}

impl Failure {
    /// agy declining the account itself ends a renewal; see
    /// [`AUTH_REQUIRED`].
    fn is_sign_in_refusal(self) -> bool {
        matches!(
            self,
            Self::Refused {
                method: "authenticate",
                code: AUTH_REQUIRED
            }
        )
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInstalled => write!(f, "agy is not installed"),
            Self::NotStarted(kind) => write!(f, "agy could not start ({kind:?})"),
            Self::NoPipes => write!(f, "agy pipes are unavailable"),
            Self::Refused { method, code } => write!(f, "agy refused {method} (code {code})"),
            Self::Stopped { method } => write!(f, "agy stopped before answering {method}"),
            Self::TimedOut { method } => write!(f, "agy did not answer {method} in time"),
            Self::Oversized { method } => {
                write!(f, "agy sent an oversized message during {method}")
            }
            Self::Unwritable { method } => write!(f, "agy stopped reading during {method}"),
            Self::Malformed { method } => write!(f, "agy sent a malformed reply to {method}"),
            Self::LeftExpired => write!(f, "agy left the sign-in expired"),
            Self::Retired => write!(f, "the instance stopped before the renewal finished"),
        }
    }
}

impl std::error::Error for Failure {}

/// Lets agy renew the sign-in stored in the profile at `home`: the
/// configured or installed CLI first, then the copies T3 Code keeps for its
/// own profiles. `current` reads whether the profile's token is current now;
/// it decides success, whatever agy answered. `retired` turns true when the
/// worker that asked is shut down; no agy starts after that.
pub(super) fn renew(
    home: &Path,
    cli_folder: Option<&Path>,
    current: &dyn Fn() -> bool,
    retired: &AtomicBool,
) -> anyhow::Result<()> {
    let _turn = RENEWING.lock().unwrap_or_else(PoisonError::into_inner);
    let retired = || retired.load(Ordering::Acquire);
    // While this profile waited for its turn, its instance may have been
    // turned off or changed, or T3 Code may have renewed the token.
    if retired() {
        return Err(Failure::Retired.into());
    }
    if current() {
        return Ok(());
    }
    let budget = Instant::now() + RENEWAL_BUDGET;
    try_each(
        candidates(cli_folder),
        budget,
        |program, deadline| attempt(program, home, deadline),
        current,
        retired,
    )
    .map_err(anyhow::Error::new)
}

/// Tries each agy until the profile's token is current or the account is
/// declined, while `budget` lasts and the worker is not `retired`. The
/// token is checked after every attempt: agy can rewrite it and still fail
/// the exchange, or finish the exchange and leave it expired. The last
/// failure explains a renewal nobody made.
fn try_each(
    candidates: impl IntoIterator<Item = PathBuf>,
    budget: Instant,
    mut attempt: impl FnMut(&Path, Instant) -> Result<(), Failure>,
    current: impl Fn() -> bool,
    retired: impl Fn() -> bool,
) -> Result<(), Failure> {
    let mut last = Failure::NotInstalled;
    for program in candidates {
        if retired() {
            return Err(Failure::Retired);
        }
        let now = Instant::now();
        if now >= budget {
            break;
        }
        // Fixed before agy starts, so a slow start counts against it.
        let deadline = (now + ATTEMPT_DEADLINE).min(budget);
        let outcome = attempt(&program, deadline);
        if current() {
            return Ok(());
        }
        match outcome {
            Ok(()) => last = Failure::LeftExpired,
            Err(failure) if failure.is_sign_in_refusal() => return Err(failure),
            Err(failure) => last = failure,
        }
    }
    Err(last)
}

/// The configured or installed CLI first, then T3 Code's copies; one
/// binary reached by two paths (a symlink into T3 Code's tools) is tried
/// once, at its first place.
pub(super) fn candidates(cli_folder: Option<&Path>) -> Vec<PathBuf> {
    let tools = super::t3_code_home().map(|home| home.join("tools").join("antigravity-acp"));
    let copies = tools.as_deref().map(t3_code_copies).unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    super::cli_candidates(cli_folder)
        .into_iter()
        .chain(copies)
        .filter(|program| seen.insert(support::path_identity(program)))
        .collect()
}

/// T3 Code's folder for this platform and architecture, such as `win32-x64`.
fn native_tools_folder() -> String {
    let platform = if cfg!(windows) {
        "win32"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    };
    let arch = match env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    format!("{platform}-{arch}")
}

/// The agy builds T3 Code downloaded for this platform:
/// `<tools>/<platform>-<arch>/versions/<build>/agy[.exe]`. Builds for this
/// architecture come first, newest first; other architectures of the same
/// platform (which may run emulated) follow.
fn t3_code_copies(tools: &Path) -> Vec<PathBuf> {
    let native = native_tools_folder();
    let platform = native.split('-').next().unwrap_or_default().to_owned() + "-";
    let name = if cfg!(windows) { "agy.exe" } else { "agy" };
    let mut copies = fs::read_dir(tools)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let folder = entry.file_name().to_string_lossy().into_owned();
            folder
                .starts_with(&platform)
                .then(|| (folder == native, entry.path()))
        })
        .flat_map(|(is_native, folder)| {
            fs::read_dir(folder.join("versions"))
                .into_iter()
                .flatten()
                .flatten()
                .map(move |build| (is_native, build))
        })
        .filter_map(|(is_native, build)| {
            let program = build.path().join(name);
            let metadata = fs::metadata(&program).ok().filter(fs::Metadata::is_file)?;
            let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            Some((!is_native, std::cmp::Reverse(modified), program))
        })
        .collect::<Vec<_>>();
    copies.sort();
    copies.into_iter().map(|(_, _, program)| program).collect()
}

fn acp_command(program: &Path, home: &Path) -> Command {
    let mut command = support::cli_command(
        program,
        [
            OsStr::new("acp"),
            OsStr::new("--gemini-dir"),
            home.as_os_str(),
            OsStr::new("--app-data-dir"),
            OsStr::new(APP_DATA_DIR),
        ],
    );
    for key in CLEARED_ENVIRONMENT {
        command.env_remove(key);
    }
    // agy 1.5 keeps every Google sign-in in one OS keyring entry unless it
    // believes it runs over SSH; then it reads and rewrites the profile's
    // own token file, and it never tries to show a browser.
    command
        .env("SSH_CONNECTION", "127.0.0.1 0 127.0.0.1 0")
        .env("GEMINI_HOME", home)
        .env("AGY_ACP_FORCE_FILE_STORAGE", "1")
        .current_dir(home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(browser) = discard_browser_command() {
        command.env("BROWSER", browser);
    }
    command
}

/// agy splits `BROWSER` like a shell command line and puts the page where
/// `%s` stands; T3 Code quotes each word the same way. A path that cannot
/// be quoted safely leaves the SSH guard above as the only protection.
pub(super) fn discard_browser_command() -> Option<String> {
    let exe = env::current_exe().ok()?;
    browser_command_for(exe.to_str()?)
}

fn browser_command_for(exe: &str) -> Option<String> {
    // `\` separates folders only on Windows; elsewhere it is a name character.
    let exe = if cfg!(windows) {
        exe.replace('\\', "/")
    } else {
        exe.to_owned()
    };
    let list_separator = if cfg!(windows) { ';' } else { ':' };
    if exe.contains(['\'', '%', list_separator]) {
        return None;
    }
    Some(format!("'{exe}' '{DISCARD_URL_ARG}' '%s'"))
}

/// One agy run, ended with everything it started (a `.cmd`/`.ps1` or shell
/// wrapper's real agy included) when stopped or dropped: a kill-on-close
/// job on Windows, a process group elsewhere.
pub(super) struct Agy {
    pub(super) child: support::ManagedChild,
    #[cfg(windows)]
    job: job::Job,
}

impl Agy {
    pub(super) fn spawn(command: Command) -> io::Result<Self> {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};
            let mut command = command;
            // Suspended until it is in the job, so nothing it starts escapes.
            command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
            let mut child = command.spawn()?;
            match job::Job::adopt(&child) {
                Ok(job) => Ok(Self { child, job }),
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    Err(error)
                }
            }
        }
        #[cfg(not(windows))]
        {
            Ok(Self {
                child: support::spawn_command(command)?,
            })
        }
    }

    pub(super) fn stop(&mut self) {
        #[cfg(windows)]
        self.job.terminate();
        support::terminate(&mut self.child);
    }
}

fn lock(agy: &Mutex<Agy>) -> MutexGuard<'_, Agy> {
    agy.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs one agy on the profile at `home` until `deadline` at the latest.
fn attempt(program: &Path, home: &Path, deadline: Instant) -> Result<(), Failure> {
    let mut agy = Agy::spawn(acp_command(program, home))
        .map_err(|error| Failure::NotStarted(error.kind()))?;
    let (Some(stdin), Some(stdout)) = (agy.child.stdin.take(), agy.child.stdout.take()) else {
        agy.stop();
        return Err(Failure::NoPipes);
    };
    let agy = Arc::new(Mutex::new(agy));
    let watchdog = Watchdog::start(Arc::clone(&agy), deadline);
    #[cfg(not(windows))]
    set_nonblocking(&stdin);
    let mut input = Input::new(stdin, deadline);
    let result = authenticate(&mut input, &read_lines(stdout), deadline);
    // Closing its input lets agy shut down by itself and clean up after
    // the session; killing it leaves an empty crash report behind.
    drop(input);
    let exit_by = (Instant::now() + EXIT_TIMEOUT).min(deadline);
    if !exited_by(&agy, exit_by) {
        lock(&agy).stop();
    }
    drop(watchdog);
    result
}

/// Ends agy, with everything it started, once `deadline` passes, unless it
/// is dropped first. Ending agy's job or process group also closes the
/// pipes held there.
struct Watchdog {
    finished: Option<mpsc::Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Watchdog {
    fn start(agy: Arc<Mutex<Agy>>, deadline: Instant) -> Self {
        let (finished, watch) = mpsc::channel::<()>();
        let thread = thread::spawn(move || {
            let left = deadline.saturating_duration_since(Instant::now());
            if watch.recv_timeout(left) == Err(RecvTimeoutError::Timeout) {
                lock(&agy).stop();
            }
        });
        Self {
            finished: Some(finished),
            thread: Some(thread),
        }
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        drop(self.finished.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// agy's input, written on a thread of its own. Each write is waited for
/// only until the attempt's deadline, so input nobody reads cannot hold the
/// exchange, and with it the renewal turn, past it: a process that left
/// agy's process group (`setsid`) can keep the pipe open without reading,
/// and ending agy does not reach it.
///
/// Dropping this closes Minibar's end of the pipe as soon as no write is
/// pending. A pending write gives up at the deadline on a non-blocking
/// pipe, as agy's is outside Windows; on Windows nothing leaves agy's job,
/// so ending agy frees it.
struct Input {
    messages: Option<mpsc::Sender<Vec<u8>>>,
    written: Receiver<io::Result<()>>,
    deadline: Instant,
}

impl Input {
    fn new(pipe: impl Write + Send + 'static, deadline: Instant) -> Self {
        let (messages, pending) = mpsc::channel::<Vec<u8>>();
        let (done, written) = mpsc::channel();
        thread::spawn(move || {
            let mut pipe = pipe;
            for message in pending {
                let result = write_by(&mut pipe, &message, deadline);
                let failed = result.is_err();
                if done.send(result).is_err() || failed {
                    break;
                }
            }
        });
        Self {
            messages: Some(messages),
            written,
            deadline,
        }
    }
}

impl Write for Input {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let closed = || io::Error::from(io::ErrorKind::BrokenPipe);
        let messages = self.messages.as_ref().ok_or_else(closed)?;
        messages.send(buf.to_vec()).map_err(|_| closed())?;
        let left = self.deadline.saturating_duration_since(Instant::now());
        match self.written.recv_timeout(left) {
            Ok(result) => result.map(|()| buf.len()),
            Err(RecvTimeoutError::Timeout) => {
                // A later message would only queue behind this one.
                self.messages = None;
                Err(io::ErrorKind::TimedOut.into())
            }
            Err(RecvTimeoutError::Disconnected) => Err(closed()),
        }
    }

    /// Every write is flushed by the time it is answered.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Writes and flushes all of `message`, retrying a full non-blocking pipe
/// until `deadline`.
fn write_by(pipe: &mut impl Write, mut message: &[u8], deadline: Instant) -> io::Result<()> {
    while !message.is_empty() {
        match pipe.write(message) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(written) => message = &message[written..],
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                thread::sleep(WRITE_RETRY);
            }
            Err(error) => return Err(error),
        }
    }
    pipe.flush()
}

/// Lets a write to agy's input give up at the deadline instead of waiting
/// for a reader that may never come. Minibar's end of the pipe is its own,
/// so agy's end keeps blocking reads. If this fails, the deadline still
/// bounds the exchange through [`Input`].
#[cfg(not(windows))]
fn set_nonblocking(pipe: &impl std::os::fd::AsRawFd) {
    let fd = pipe.as_raw_fd();
    // SAFETY: `fd` is the open pipe end `pipe` owns; only its status flags
    // change.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags != -1 {
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
}

enum Line {
    Text(String),
    Oversized,
}

/// agy's output, a line at a time, read ahead on its own thread. A line
/// over [`MAX_LINE`] ends the reading.
fn read_lines(output: impl Read + Send + 'static) -> Receiver<Line> {
    let (sender, lines) = mpsc::sync_channel(READ_AHEAD);
    thread::spawn(move || {
        let mut reader = BufReader::new(output);
        let mut line = Vec::new();
        loop {
            line.clear();
            match (&mut reader)
                .take(MAX_LINE as u64 + 1)
                .read_until(b'\n', &mut line)
            {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            // One byte past the limit tells a longer line from one that
            // ends at the limit with the output.
            if line.len() > MAX_LINE && !line.ends_with(b"\n") {
                let _ = sender.send(Line::Oversized);
                break;
            }
            let text = String::from_utf8_lossy(&line).into_owned();
            if sender.send(Line::Text(text)).is_err() {
                break;
            }
        }
    });
    lines
}

/// `initialize`, then `authenticate` with the Google account the profile
/// signed in with, both before `deadline`.
fn authenticate(
    writer: &mut impl Write,
    lines: &Receiver<Line>,
    deadline: Instant,
) -> Result<(), Failure> {
    request(
        writer,
        lines,
        1,
        "initialize",
        json!({
            "protocolVersion": 1,
            "clientCapabilities": {
                "fs": { "readTextFile": false, "writeTextFile": false },
                "terminal": false,
            },
        }),
        deadline,
    )?;
    request(
        writer,
        lines,
        2,
        "authenticate",
        json!({ "methodId": "oauth-personal" }),
        deadline,
    )?;
    Ok(())
}

/// Sends one JSON-RPC request and waits for its answer. Requests agy makes
/// in the meantime are declined, so it never waits on Minibar. The deadline
/// is checked before every line, so a stream of notifications cannot
/// outlast it.
fn request(
    writer: &mut impl Write,
    lines: &Receiver<Line>,
    id: u64,
    method: &'static str,
    params: Value,
    deadline: Instant,
) -> Result<Value, Failure> {
    let unwritable = |error: io::Error| {
        if error.kind() == io::ErrorKind::TimedOut {
            Failure::TimedOut { method }
        } else {
            Failure::Unwritable { method }
        }
    };
    send(
        writer,
        &json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }),
    )
    .map_err(unwritable)?;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Failure::TimedOut { method });
        }
        let line = match lines.recv_timeout(left) {
            Ok(Line::Text(line)) => line,
            Ok(Line::Oversized) => return Err(Failure::Oversized { method }),
            Err(RecvTimeoutError::Timeout) => return Err(Failure::TimedOut { method }),
            Err(RecvTimeoutError::Disconnected) => return Err(Failure::Stopped { method }),
        };
        let Ok(message) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let asks = message.get("method").is_some();
        match message.get("id") {
            Some(answer) if !asks && answer.as_u64() == Some(id) => {
                let version = message.get("jsonrpc").and_then(Value::as_str);
                return match (version, message.get("result"), message.get("error")) {
                    (Some("2.0"), Some(result), None) => Ok(result.clone()),
                    (Some("2.0"), None, Some(error)) => match error_code(error) {
                        Some(code) => Err(Failure::Refused { method, code }),
                        None => Err(Failure::Malformed { method }),
                    },
                    _ => Err(Failure::Malformed { method }),
                };
            }
            Some(asked) if asks => send(
                writer,
                &json!({
                    "jsonrpc": "2.0",
                    "id": asked,
                    "error": { "code": -32601, "message": "Not supported" },
                }),
            )
            .map_err(unwritable)?,
            _ => {}
        }
    }
}

/// A JSON-RPC error object's code. The object must have an integer `code`
/// and a string `message`; only the code is kept.
fn error_code(error: &Value) -> Option<i64> {
    error.get("message").and_then(Value::as_str)?;
    error.get("code").and_then(Value::as_i64)
}

/// One message per line, handed to the writer whole.
fn send(writer: &mut impl Write, message: &Value) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    writer.write_all(&line)?;
    writer.flush()
}

fn exited_by(agy: &Mutex<Agy>, deadline: Instant) -> bool {
    loop {
        match lock(agy).child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(50)),
            _ => return false,
        }
    }
}

#[cfg(windows)]
mod job {
    //! A kill-on-close job object holding agy and every process it starts.

    use std::{
        io,
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::Child,
    };

    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First,
                Thread32Next,
            },
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject, TerminateJobObject,
            },
            Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME},
        },
    };

    pub(super) struct Job(OwnedHandle);

    impl Job {
        /// Puts `child`, started suspended, in a new job and then resumes
        /// it, so it cannot start anything outside the job. Closing the job
        /// ends whatever is still running in it.
        pub(super) fn adopt(child: &Child) -> io::Result<Self> {
            // SAFETY: every handle is owned and closes on all paths; the
            // structures passed are plain data of the sizes given.
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if job.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let job = OwnedHandle::from_raw_handle(job);
                let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if SetInformationJobObject(
                    job.as_raw_handle(),
                    JobObjectExtendedLimitInformation,
                    (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    std::mem::size_of_val(&limits) as u32,
                ) == 0
                {
                    return Err(io::Error::last_os_error());
                }
                if AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) == 0 {
                    return Err(io::Error::last_os_error());
                }
                resume(child.id())?;
                Ok(Self(job))
            }
        }

        pub(super) fn terminate(&self) {
            // SAFETY: the job handle stays owned and valid.
            unsafe {
                TerminateJobObject(self.0.as_raw_handle(), 1);
            }
        }
    }

    /// Resumes the threads of a process started suspended: just its first.
    fn resume(process_id: u32) -> io::Result<()> {
        // SAFETY: the snapshot and thread handles are owned; the entry is
        // sized as the API requires.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let snapshot = OwnedHandle::from_raw_handle(snapshot);
            let mut entry: THREADENTRY32 = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
            let mut resumed = false;
            let mut more = Thread32First(snapshot.as_raw_handle(), &mut entry) != 0;
            while more {
                if entry.th32OwnerProcessID == process_id {
                    let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID);
                    if !thread.is_null() {
                        let thread = OwnedHandle::from_raw_handle(thread);
                        resumed |= ResumeThread(thread.as_raw_handle()) != u32::MAX;
                    }
                }
                more = Thread32Next(snapshot.as_raw_handle(), &mut entry) != 0;
            }
            if resumed {
                Ok(())
            } else {
                Err(io::Error::other("agy could not be resumed"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn far() -> Instant {
        Instant::now() + Duration::from_secs(60)
    }

    /// Feeds `answers` as agy's output and records what Minibar sent.
    fn exchange_by(answers: &[&str], deadline: Instant) -> (Result<(), Failure>, Vec<Value>) {
        let (sender, lines) = mpsc::channel();
        for answer in answers {
            sender.send(Line::Text((*answer).to_owned())).unwrap();
        }
        drop(sender);
        let mut written = Vec::new();
        let result = authenticate(&mut written, &lines, deadline);
        let sent = String::from_utf8(written)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        (result, sent)
    }

    fn exchange(answers: &[&str]) -> (Result<(), Failure>, Vec<Value>) {
        exchange_by(answers, far())
    }

    #[test]
    fn initializes_then_authenticates_with_the_google_account() {
        let (result, sent) = exchange(&[
            r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"authMethods":[]}}"#,
            r#"{"jsonrpc":"2.0","method":"session/update","params":{}}"#,
            "not json",
            r#"{"jsonrpc":"2.0","id":2,"result":{"_meta":{}}}"#,
        ]);
        result.unwrap();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0]["method"], "initialize");
        assert_eq!(sent[1]["method"], "authenticate");
        assert_eq!(sent[1]["params"]["methodId"], "oauth-personal");
    }

    #[test]
    fn a_refused_sign_in_keeps_only_the_code() {
        let (result, _) = exchange(&[
            r#"{"jsonrpc":"2.0","id":1,"result":{}}"#,
            r#"{"jsonrpc":"2.0","id":2,"error":{"code":-32603,"message":"Visit https://accounts.google.com/o/oauth2/auth?code=secret"}}"#,
        ]);
        let failure = result.unwrap_err();
        assert_eq!(
            failure,
            Failure::Refused {
                method: "authenticate",
                code: -32603
            }
        );
        let text = failure.to_string();
        assert_eq!(text, "agy refused authenticate (code -32603)");
    }

    #[test]
    fn only_a_declined_account_is_a_sign_in_refusal() {
        let (initialize, _) = exchange(&[
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32000,"message":"unsupported"}}"#,
        ]);
        assert!(!initialize.unwrap_err().is_sign_in_refusal());
        // -32603 is JSON-RPC's generic internal error, which a broken agy
        // sends as well as a signed-out profile.
        for (code, declined) in [
            (-32000, true),
            (-32603, false),
            (-32601, false),
            (-32001, false),
        ] {
            let failure = Failure::Refused {
                method: "authenticate",
                code,
            };
            assert_eq!(failure.is_sign_in_refusal(), declined, "{code}");
        }
    }

    #[test]
    fn a_reply_must_be_a_json_rpc_response() {
        for reply in [
            r#"{"jsonrpc":"2.0","id":1}"#,
            r#"{"jsonrpc":"2.0","id":1,"result":{},"error":{"code":-32603,"message":"x"}}"#,
            r#"{"jsonrpc":"1.0","id":1,"result":{}}"#,
            r#"{"id":1,"result":{}}"#,
            // Error objects need an integer code and a message.
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32000}}"#,
            r#"{"jsonrpc":"2.0","id":1,"error":{"message":"x"}}"#,
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":"-32000","message":"x"}}"#,
            r#"{"jsonrpc":"2.0","id":1,"error":null}"#,
        ] {
            let (result, sent) = exchange(&[reply]);
            assert_eq!(
                result,
                Err(Failure::Malformed {
                    method: "initialize"
                }),
                "{reply}"
            );
            assert_eq!(sent.len(), 1, "authenticate follows only a real reply");
        }
        let (result, _) = exchange(&[
            r#"{"jsonrpc":"2.0","id":1,"result":null}"#,
            r#"{"jsonrpc":"2.0","id":2,"result":null}"#,
        ]);
        assert_eq!(result, Ok(()));
    }

    #[test]
    fn requests_from_agy_are_declined_instead_of_left_waiting() {
        let (result, sent) = exchange(&[
            r#"{"jsonrpc":"2.0","id":7,"method":"fs/read_text_file","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":1,"result":{}}"#,
            r#"{"jsonrpc":"2.0","id":2,"result":{}}"#,
        ]);
        result.unwrap();
        assert_eq!(sent[1]["id"], 7);
        assert_eq!(sent[1]["error"]["code"], -32601);
    }

    #[test]
    fn agy_exiting_early_is_an_error() {
        let (result, _) = exchange(&[r#"{"jsonrpc":"2.0","id":1,"result":{}}"#]);
        assert_eq!(
            result.unwrap_err(),
            Failure::Stopped {
                method: "authenticate"
            }
        );
    }

    #[test]
    fn queued_lines_do_not_outlast_the_deadline() {
        let notification = r#"{"jsonrpc":"2.0","method":"session/update","params":{}}"#;
        let mut answers = vec![notification; 50];
        answers.push(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#);
        let (result, _) = exchange_by(&answers, Instant::now());
        assert_eq!(
            result.unwrap_err(),
            Failure::TimedOut {
                method: "initialize"
            }
        );
    }

    #[test]
    fn an_oversized_line_ends_the_exchange() {
        let mut output = vec![b'x'; MAX_LINE + 10];
        output.extend_from_slice(b"\n{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}\n");
        let lines = read_lines(io::Cursor::new(output));
        let mut written = Vec::new();
        assert_eq!(
            authenticate(&mut written, &lines, far()).unwrap_err(),
            Failure::Oversized {
                method: "initialize"
            }
        );
    }

    #[test]
    fn lines_are_read_whole() {
        let lines = read_lines(io::Cursor::new(b"first\nsecond".to_vec()));
        let texts: Vec<_> = lines
            .iter()
            .map(|line| match line {
                Line::Text(text) => text,
                Line::Oversized => panic!("not oversized"),
            })
            .collect();
        assert_eq!(texts, ["first\n", "second"]);
    }

    #[test]
    fn a_last_line_at_the_limit_is_whole() {
        let at_limit = read_lines(io::Cursor::new(vec![b'x'; MAX_LINE]));
        assert!(matches!(at_limit.recv(), Ok(Line::Text(text)) if text.len() == MAX_LINE));
        let over = read_lines(io::Cursor::new(vec![b'x'; MAX_LINE + 1]));
        assert!(matches!(over.recv(), Ok(Line::Oversized)));
    }

    #[test]
    fn the_next_agy_is_tried_unless_the_account_is_declined() {
        let budget = Instant::now() + Duration::from_secs(60);
        let programs = || ["installed", "t3-new", "t3-old"].map(PathBuf::from);
        let renewed = std::cell::Cell::new(false);
        let mut tried = Vec::new();
        let result = try_each(
            programs(),
            budget,
            |program, _| {
                tried.push(program.to_path_buf());
                if program == Path::new("installed") {
                    return Err(Failure::Stopped {
                        method: "initialize",
                    });
                }
                renewed.set(true);
                Ok(())
            },
            || renewed.get(),
            || false,
        );
        assert_eq!(result, Ok(()));
        assert_eq!(tried, ["installed", "t3-new"].map(PathBuf::from));

        let mut tried = 0;
        let declined = Failure::Refused {
            method: "authenticate",
            code: AUTH_REQUIRED,
        };
        let result = try_each(
            programs(),
            budget,
            |_, _| {
                tried += 1;
                Err(declined)
            },
            || false,
            || false,
        );
        assert_eq!((result, tried), (Err(declined), 1));

        let result = try_each(
            programs(),
            budget,
            |_, _| Err(Failure::NotStarted(io::ErrorKind::NotFound)),
            || false,
            || false,
        );
        assert_eq!(result, Err(Failure::NotStarted(io::ErrorKind::NotFound)));
        assert_eq!(
            try_each(Vec::new(), budget, |_, _| Ok(()), || false, || false),
            Err(Failure::NotInstalled)
        );
    }

    #[test]
    fn a_broken_agy_cannot_hide_a_working_one() {
        let renewed = std::cell::Cell::new(false);
        let mut tried = Vec::new();
        let result = try_each(
            ["broken", "working"].map(PathBuf::from),
            Instant::now() + Duration::from_secs(60),
            |program, _| {
                tried.push(program.to_path_buf());
                if program == Path::new("broken") {
                    // A crashed agy's internal error, the same code agy 1.5
                    // answers for a signed-out profile.
                    return Err(Failure::Refused {
                        method: "authenticate",
                        code: -32603,
                    });
                }
                renewed.set(true);
                Ok(())
            },
            || renewed.get(),
            || false,
        );
        assert_eq!(result, Ok(()));
        assert_eq!(tried, ["broken", "working"].map(PathBuf::from));
    }

    #[test]
    fn the_token_on_disk_decides_whatever_agy_answered() {
        let budget = Instant::now() + Duration::from_secs(60);
        let programs = || ["first", "second"].map(PathBuf::from);
        // agy rewrote the token, then failed before answering.
        let mut tried = 0;
        let result = try_each(
            programs(),
            budget,
            |_, _| {
                tried += 1;
                Err(Failure::Stopped {
                    method: "authenticate",
                })
            },
            || true,
            || false,
        );
        assert_eq!((result, tried), (Ok(()), 1));
        // agy answered but left the token expired: the next one is tried.
        let mut tried = 0;
        let result = try_each(
            programs(),
            budget,
            |_, _| {
                tried += 1;
                Ok(())
            },
            || false,
            || false,
        );
        assert_eq!((result, tried), (Err(Failure::LeftExpired), 2));
    }

    #[test]
    fn a_token_renewed_while_waiting_starts_no_agy() {
        let missing = Path::new("no-such-profile");
        assert!(renew(missing, Some(missing), &|| true, &AtomicBool::new(false)).is_ok());
    }

    #[test]
    fn a_retired_worker_starts_no_further_agy() {
        // Retired while it waited for its turn: nothing starts.
        let missing = Path::new("no-such-profile");
        let error = renew(missing, Some(missing), &|| false, &AtomicBool::new(true)).unwrap_err();
        assert_eq!(error.downcast_ref(), Some(&Failure::Retired));
        // Retired during the renewal: the next agy does not start.
        let retired = std::cell::Cell::new(false);
        let mut tried = 0;
        let result = try_each(
            ["first", "second"].map(PathBuf::from),
            Instant::now() + Duration::from_secs(60),
            |_, _| {
                tried += 1;
                retired.set(true);
                Err(Failure::Stopped {
                    method: "initialize",
                })
            },
            || false,
            || retired.get(),
        );
        assert_eq!((result, tried), (Err(Failure::Retired), 1));
    }

    #[test]
    fn attempts_share_the_renewal_budget() {
        let mut deadlines = Vec::new();
        let budget = Instant::now() + Duration::from_secs(30);
        let _ = try_each(
            ["a", "b"].map(PathBuf::from),
            budget,
            |_, deadline| {
                deadlines.push(deadline);
                Err(Failure::TimedOut {
                    method: "initialize",
                })
            },
            || false,
            || false,
        );
        assert_eq!(deadlines.len(), 2);
        assert!(deadlines.iter().all(|deadline| *deadline <= budget));
        let spent = try_each(
            ["a"].map(PathBuf::from),
            Instant::now(),
            |_, _| Ok(()),
            || false,
            || false,
        );
        assert_eq!(spent, Err(Failure::NotInstalled));
    }

    #[test]
    fn input_agy_never_reads_does_not_outlast_the_deadline() {
        /// A pipe nobody reads: a write waits until the test lets it go.
        struct Unread(Receiver<()>);
        impl Write for Unread {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                let _ = self.0.recv();
                Err(io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let (release, unread) = mpsc::channel();
        let deadline = Instant::now() + Duration::from_millis(200);
        let mut input = Input::new(Unread(unread), deadline);
        let (_output, lines) = mpsc::channel::<Line>();
        let (sender, result) = mpsc::channel();
        thread::spawn(move || {
            let _ = sender.send(authenticate(&mut input, &lines, deadline));
        });
        assert_eq!(
            result.recv_timeout(Duration::from_secs(30)),
            Ok(Err(Failure::TimedOut {
                method: "initialize"
            }))
        );
        drop(release);
    }

    #[test]
    fn a_full_pipe_is_closed_at_the_deadline() {
        /// A non-blocking pipe that stays full. Says when it is closed.
        struct Full(mpsc::Sender<()>);
        impl Write for Full {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::WouldBlock.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        impl Drop for Full {
            fn drop(&mut self) {
                let _ = self.0.send(());
            }
        }
        let (sender, closed) = mpsc::channel();
        let mut input = Input::new(Full(sender), Instant::now() + Duration::from_millis(200));
        assert_eq!(
            input.write(b"{}\n").map_err(|error| error.kind()),
            Err(io::ErrorKind::TimedOut)
        );
        assert_eq!(
            closed.recv_timeout(Duration::from_secs(30)),
            Ok(()),
            "Minibar's end of the pipe stayed open"
        );
    }

    #[derive(Debug, PartialEq)]
    enum Output {
        Ready,
        Closed,
    }

    /// Starts, as agy, a wrapper whose child says `ready` and then keeps
    /// agy's output open, past the wrapper's own end. Reports the child's
    /// `ready`, then the output closing once nothing holds it.
    fn start_wrapper(folder: &Path) -> (Agy, Receiver<Output>) {
        let mut command = if cfg!(windows) {
            let script = folder.join("wrapper.cmd");
            fs::write(
                &script,
                "@start \"\" /b cmd /d /c \"echo ready& ping -n 60 127.0.0.1 >nul\"\r\n@ping -n 60 127.0.0.1 >nul\r\n",
            )
            .unwrap();
            let mut command = Command::new("cmd");
            command.args(["/d", "/c"]).arg(script);
            command
        } else {
            let mut command = Command::new("sh");
            command.args(["-c", "(echo ready; sleep 60) & sleep 60"]);
            command
        };
        command
            .current_dir(folder)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut agy = Agy::spawn(command).unwrap();
        let output = agy.child.stdout.take().unwrap();
        let (sender, events) = mpsc::channel();
        thread::spawn(move || {
            let mut reader = BufReader::new(output);
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|read| read > 0) {
                if line.trim() == "ready" {
                    let _ = sender.send(Output::Ready);
                }
                line.clear();
            }
            let _ = sender.send(Output::Closed);
        });
        (agy, events)
    }

    #[test]
    fn stopping_agy_ends_everything_it_started() {
        let folder = tempfile::tempdir().unwrap();
        let (mut agy, output) = start_wrapper(folder.path());
        assert_eq!(
            output.recv_timeout(Duration::from_secs(60)),
            Ok(Output::Ready),
            "the wrapper's child never started"
        );
        agy.stop();
        assert_eq!(
            output.recv_timeout(Duration::from_secs(30)),
            Ok(Output::Closed),
            "a process agy started kept running"
        );
    }

    #[test]
    fn the_deadline_ends_agy_with_everything_it_started() {
        let folder = tempfile::tempdir().unwrap();
        let (agy, output) = start_wrapper(folder.path());
        assert_eq!(
            output.recv_timeout(Duration::from_secs(60)),
            Ok(Output::Ready),
            "the wrapper's child never started"
        );
        let _watchdog = Watchdog::start(
            Arc::new(Mutex::new(agy)),
            Instant::now() + Duration::from_millis(100),
        );
        assert_eq!(
            output.recv_timeout(Duration::from_secs(30)),
            Ok(Output::Closed),
            "a process agy started outlived the deadline"
        );
    }

    #[test]
    fn an_agy_that_never_answers_is_ended_at_the_deadline() {
        let folder = tempfile::tempdir().unwrap();
        let program = if cfg!(windows) {
            let program = folder.path().join("agy.cmd");
            fs::write(&program, "@ping -n 60 127.0.0.1 >nul\r\n").unwrap();
            program
        } else {
            let program = folder.path().join("agy");
            fs::write(&program, "#!/bin/sh\nsleep 60\n").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
            }
            program
        };
        let started = Instant::now();
        let result = attempt(
            &program,
            folder.path(),
            Instant::now() + Duration::from_secs(1),
        );
        // Depending on when the watchdog ends agy, the request finds it
        // gone, its input closed, or no answer by the deadline.
        assert!(
            matches!(
                result,
                Err(Failure::TimedOut {
                    method: "initialize"
                } | Failure::Stopped {
                    method: "initialize"
                } | Failure::Unwritable {
                    method: "initialize"
                })
            ),
            "{result:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(30));
    }

    #[test]
    fn browser_command_quotes_each_word() {
        let command = browser_command_for(r"C:\Users\me\Codex Minibar\codex-minibar.exe");
        if cfg!(windows) {
            assert_eq!(
                command.as_deref(),
                Some(
                    "'C:/Users/me/Codex Minibar/codex-minibar.exe' '--antigravity-discard-url' '%s'"
                )
            );
        }
        if !cfg!(windows) {
            assert_eq!(
                browser_command_for(r"/opt/tools\local/minibar").as_deref(),
                Some(r"'/opt/tools\local/minibar' '--antigravity-discard-url' '%s'")
            );
        }
        assert_eq!(browser_command_for("/opt/it's/minibar"), None);
        assert_eq!(browser_command_for("/opt/100%/minibar"), None);
    }

    #[test]
    fn t3_code_copies_are_found_newest_first_for_this_platform() {
        let tools = tempfile::tempdir().unwrap();
        let native = native_tools_folder();
        let platform = native.split('-').next().unwrap();
        let emulated = if native.ends_with("-x64") {
            format!("{platform}-arm64")
        } else {
            format!("{platform}-x64")
        };
        let other_platform = if platform == "win32" {
            "linux-x64"
        } else {
            "win32-x64"
        };
        let name = if cfg!(windows) { "agy.exe" } else { "agy" };
        let build = |folder: &str, build: &str| {
            let folder = tools.path().join(folder).join("versions").join(build);
            fs::create_dir_all(&folder).unwrap();
            let program = folder.join(name);
            fs::write(&program, b"").unwrap();
            program
        };
        let old = build(&native, "old");
        let new = build(&native, "new");
        // Newest of all, but for another architecture: after native builds.
        let other_arch = build(&emulated, "newest");
        build(other_platform, "foreign");
        fs::create_dir_all(tools.path().join(&native).join("versions").join("empty")).unwrap();
        let file = fs::File::options().write(true).open(&old).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1))
            .unwrap();
        assert_eq!(t3_code_copies(tools.path()), vec![new, old, other_arch]);
        assert!(t3_code_copies(&tools.path().join("missing")).is_empty());
    }
}
