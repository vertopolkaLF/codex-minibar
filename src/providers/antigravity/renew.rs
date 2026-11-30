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
//! Every attempt has a hard deadline: a watchdog thread ends agy and
//! everything it started when it passes, which also unblocks any read or
//! write on its pipes. Failures carry only Minibar's own description, the
//! request and agy's numeric error code, never text from agy.

use std::{
    env,
    ffi::OsStr,
    fmt, fs,
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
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

/// JSON-RPC codes for a request agy could not take at all: its build does
/// not speak this protocol, rather than declining the account.
const PROTOCOL_ERRORS: [i64; 4] = [-32700, -32600, -32601, -32602];

/// Inherited variables that would point agy at another account, project or
/// browser. T3 Code clears the same list before it starts agy.
const CLEARED_ENVIRONMENT: &[&str] = &[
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
}

impl Failure {
    /// agy declining the account itself ends a renewal. Every other failure
    /// may belong to that agy build, so the next one is tried.
    fn is_sign_in_refusal(self) -> bool {
        matches!(
            self,
            Self::Refused { method: "authenticate", code } if !PROTOCOL_ERRORS.contains(&code)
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
        }
    }
}

impl std::error::Error for Failure {}

/// Lets agy renew the sign-in stored in the profile at `home`: the
/// configured or installed CLI first, then the copies T3 Code keeps for its
/// own profiles.
pub(super) fn renew(home: &Path, cli_folder: Option<&Path>) -> anyhow::Result<()> {
    let _turn = RENEWING.lock().unwrap_or_else(PoisonError::into_inner);
    let budget = Instant::now() + RENEWAL_BUDGET;
    try_each(candidates(cli_folder), budget, |program, deadline| {
        attempt(program, home, deadline)
    })
    .map_err(anyhow::Error::new)
}

/// Tries each agy until one renews the sign-in or declines the account,
/// while `budget` lasts. The last failure explains a renewal nobody made.
fn try_each(
    candidates: impl IntoIterator<Item = PathBuf>,
    budget: Instant,
    mut attempt: impl FnMut(&Path, Duration) -> Result<(), Failure>,
) -> Result<(), Failure> {
    let mut last = Failure::NotInstalled;
    for program in candidates {
        let left = budget.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match attempt(&program, left.min(ATTEMPT_DEADLINE)) {
            Ok(()) => return Ok(()),
            Err(failure) if failure.is_sign_in_refusal() => return Err(failure),
            Err(failure) => last = failure,
        }
    }
    Err(last)
}

fn candidates(cli_folder: Option<&Path>) -> Vec<PathBuf> {
    let mut candidates = super::cli_candidates(cli_folder);
    let tools = super::t3_code_home().map(|home| home.join("tools").join("antigravity-acp"));
    for program in tools.as_deref().map(t3_code_copies).unwrap_or_default() {
        if !candidates.contains(&program) {
            candidates.push(program);
        }
    }
    candidates
}

/// The agy builds T3 Code downloaded for this platform, newest first:
/// `<tools>/<platform>-<arch>/versions/<build>/agy[.exe]`.
fn t3_code_copies(tools: &Path) -> Vec<PathBuf> {
    let (platform, name) = if cfg!(windows) {
        ("win32", "agy.exe")
    } else if cfg!(target_os = "macos") {
        ("darwin", "agy")
    } else {
        ("linux", "agy")
    };
    let mut copies = fs::read_dir(tools)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(platform))
        .flat_map(|entry| {
            fs::read_dir(entry.path().join("versions"))
                .into_iter()
                .flatten()
                .flatten()
        })
        .filter_map(|build| {
            let program = build.path().join(name);
            let metadata = fs::metadata(&program).ok().filter(fs::Metadata::is_file)?;
            Some((
                metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                program,
            ))
        })
        .collect::<Vec<_>>();
    copies.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    copies.into_iter().map(|(_, program)| program).collect()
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
fn discard_browser_command() -> Option<String> {
    let exe = env::current_exe().ok()?;
    browser_command_for(exe.to_str()?)
}

fn browser_command_for(exe: &str) -> Option<String> {
    let exe = exe.replace('\\', "/");
    let list_separator = if cfg!(windows) { ';' } else { ':' };
    if exe.contains(['\'', '%', list_separator]) {
        return None;
    }
    Some(format!("'{exe}' '{DISCARD_URL_ARG}' '%s'"))
}

/// One agy run, ended with everything it started (a `.cmd`/`.ps1` or shell
/// wrapper's real agy included) when stopped or dropped: a kill-on-close
/// job on Windows, a process group elsewhere.
struct Agy {
    child: support::ManagedChild,
    #[cfg(windows)]
    job: job::Job,
}

impl Agy {
    fn spawn(command: Command) -> io::Result<Self> {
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

    fn stop(&mut self) {
        #[cfg(windows)]
        self.job.terminate();
        support::terminate(&mut self.child);
    }
}

fn lock(agy: &Mutex<Agy>) -> MutexGuard<'_, Agy> {
    agy.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs one agy on the profile at `home` for at most `deadline`.
fn attempt(program: &Path, home: &Path, deadline: Duration) -> Result<(), Failure> {
    let mut agy = Agy::spawn(acp_command(program, home))
        .map_err(|error| Failure::NotStarted(error.kind()))?;
    let (Some(mut stdin), Some(stdout)) = (agy.child.stdin.take(), agy.child.stdout.take()) else {
        agy.stop();
        return Err(Failure::NoPipes);
    };
    let ends_at = Instant::now() + deadline;
    let agy = Arc::new(Mutex::new(agy));
    let (finished, watch) = mpsc::channel::<()>();
    let watchdog = thread::spawn({
        let agy = Arc::clone(&agy);
        move || {
            // Ending agy closes its pipes, which frees a blocked write too.
            if watch.recv_timeout(deadline) == Err(RecvTimeoutError::Timeout) {
                lock(&agy).stop();
            }
        }
    });
    let result = authenticate(&mut stdin, &read_lines(stdout), ends_at);
    // Closing its input lets agy shut down by itself and clean up after
    // the session; killing it leaves an empty crash report behind.
    drop(stdin);
    let exit_by = (Instant::now() + EXIT_TIMEOUT).min(ends_at);
    if !exited_by(&agy, exit_by) {
        lock(&agy).stop();
    }
    drop(finished);
    let _ = watchdog.join();
    result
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
                .take(MAX_LINE as u64)
                .read_until(b'\n', &mut line)
            {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            if line.len() == MAX_LINE && !line.ends_with(b"\n") {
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
    let unwritable = |_| Failure::Unwritable { method };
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
                if let Some(error) = message.get("error") {
                    let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
                    return Err(Failure::Refused { method, code });
                }
                return Ok(message.get("result").cloned().unwrap_or(Value::Null));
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

fn send(writer: &mut impl Write, message: &Value) -> io::Result<()> {
    serde_json::to_writer(&mut *writer, message)?;
    writer.write_all(b"\n")?;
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
        assert!(failure.is_sign_in_refusal());
        let text = failure.to_string();
        assert_eq!(text, "agy refused authenticate (code -32603)");
    }

    #[test]
    fn protocol_errors_are_not_sign_in_refusals() {
        let (initialize, _) = exchange(&[
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32603,"message":"unsupported"}}"#,
        ]);
        assert!(!initialize.unwrap_err().is_sign_in_refusal());
        let (unknown_method, _) = exchange(&[
            r#"{"jsonrpc":"2.0","id":1,"result":{}}"#,
            r#"{"jsonrpc":"2.0","id":2,"error":{"code":-32601,"message":"Method not found"}}"#,
        ]);
        assert!(!unknown_method.unwrap_err().is_sign_in_refusal());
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
    fn the_next_agy_is_tried_unless_the_account_is_declined() {
        let budget = Instant::now() + Duration::from_secs(60);
        let programs = || ["installed", "t3-new", "t3-old"].map(PathBuf::from);
        let mut tried = Vec::new();
        let result = try_each(programs(), budget, |program, _| {
            tried.push(program.to_path_buf());
            match program.to_str() {
                Some("installed") => Err(Failure::Stopped {
                    method: "initialize",
                }),
                _ => Ok(()),
            }
        });
        assert_eq!(result, Ok(()));
        assert_eq!(tried, ["installed", "t3-new"].map(PathBuf::from));

        let mut tried = 0;
        let declined = Failure::Refused {
            method: "authenticate",
            code: -32000,
        };
        let result = try_each(programs(), budget, |_, _| {
            tried += 1;
            Err(declined)
        });
        assert_eq!((result, tried), (Err(declined), 1));

        let result = try_each(programs(), budget, |_, _| {
            Err(Failure::NotStarted(io::ErrorKind::NotFound))
        });
        assert_eq!(result, Err(Failure::NotStarted(io::ErrorKind::NotFound)));
        assert_eq!(
            try_each(Vec::new(), budget, |_, _| Ok(())),
            Err(Failure::NotInstalled)
        );
    }

    #[test]
    fn attempts_share_the_renewal_budget() {
        let mut deadlines = Vec::new();
        let budget = Instant::now() + Duration::from_secs(30);
        let _ = try_each(
            ["a", "b"].map(PathBuf::from),
            budget,
            |_, deadline: Duration| {
                deadlines.push(deadline);
                Err(Failure::TimedOut {
                    method: "initialize",
                })
            },
        );
        assert!(
            deadlines
                .iter()
                .all(|deadline| *deadline <= Duration::from_secs(30))
        );
        let spent = try_each(["a"].map(PathBuf::from), Instant::now(), |_, _| Ok(()));
        assert_eq!(spent, Err(Failure::NotInstalled));
    }

    /// A wrapper whose child keeps the output open after the wrapper dies.
    fn wrapper_with_a_child() -> Command {
        let mut command = if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.args(["/d", "/c", "ping -n 60 127.0.0.1"]);
            command
        } else {
            let mut command = Command::new("sh");
            command.args(["-c", "sleep 60; true"]);
            command
        };
        command
            .current_dir(env::temp_dir())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        command
    }

    #[test]
    fn stopping_agy_ends_everything_it_started() {
        let mut agy = Agy::spawn(wrapper_with_a_child()).unwrap();
        let mut output = agy.child.stdout.take().unwrap();
        let (sender, closed) = mpsc::channel();
        thread::spawn(move || {
            let _ = io::copy(&mut output, &mut io::sink());
            let _ = sender.send(());
        });
        // Long enough for the wrapper to start its child.
        thread::sleep(Duration::from_millis(500));
        agy.stop();
        assert!(
            closed.recv_timeout(Duration::from_secs(10)).is_ok(),
            "a process agy started kept running"
        );
    }

    #[test]
    fn an_agy_that_never_answers_is_ended_at_the_deadline() {
        let folder = tempfile::tempdir().unwrap();
        let program = if cfg!(windows) {
            let program = folder.path().join("agy.cmd");
            fs::write(&program, "@ping -n 60 127.0.0.1\r\n").unwrap();
            program
        } else {
            let program = folder.path().join("agy");
            fs::write(&program, "#!/bin/sh\nsleep 60\ntrue\n").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
            }
            program
        };
        let started = Instant::now();
        let result = attempt(&program, folder.path(), Duration::from_secs(2));
        // The watchdog may end agy just before the wait for its answer does.
        assert!(
            matches!(
                result,
                Err(Failure::TimedOut {
                    method: "initialize"
                } | Failure::Stopped {
                    method: "initialize"
                })
            ),
            "{result:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(15));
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
        assert_eq!(browser_command_for("/opt/it's/minibar"), None);
        assert_eq!(browser_command_for("/opt/100%/minibar"), None);
    }

    #[test]
    fn t3_code_copies_are_found_newest_first_for_this_platform() {
        let tools = tempfile::tempdir().unwrap();
        let (platform, other, name) = if cfg!(windows) {
            ("win32-x64", "linux-x64", "agy.exe")
        } else if cfg!(target_os = "macos") {
            ("darwin-arm64", "win32-x64", "agy")
        } else {
            ("linux-x64", "win32-x64", "agy")
        };
        let build = |platform: &str, build: &str| {
            let folder = tools.path().join(platform).join("versions").join(build);
            fs::create_dir_all(&folder).unwrap();
            let program = folder.join(name);
            fs::write(&program, b"").unwrap();
            program
        };
        let old = build(platform, "old");
        let new = build(platform, "new");
        build(other, "foreign");
        fs::create_dir_all(tools.path().join(platform).join("versions").join("empty")).unwrap();
        let file = fs::File::options().write(true).open(&old).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1))
            .unwrap();
        assert_eq!(t3_code_copies(tools.path()), vec![new, old]);
        assert!(t3_code_copies(&tools.path().join("missing")).is_empty());
    }
}
