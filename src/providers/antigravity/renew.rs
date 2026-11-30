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

use std::{
    env,
    ffi::OsStr,
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Mutex,
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use crate::providers::support;

/// First argument that makes Minibar exit at once. It is agy's browser
/// command during renewals, so a sign-in prompt can never open a page.
pub const DISCARD_URL_ARG: &str = "--antigravity-discard-url";

/// The ACP app data folder T3 Code and `agy acp --login` use in a profile.
const APP_DATA_DIR: &str = "antigravity-acp";

/// agy answers in well under a second once warm, but its first start after
/// boot (a 235 MB binary the antivirus scans) has taken over 20 seconds.
const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(90);
const AUTHENTICATE_TIMEOUT: Duration = Duration::from_secs(60);
/// agy shuts down on its own once its input closes, in about half a second.
const EXIT_TIMEOUT: Duration = Duration::from_secs(10);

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

/// Lets agy renew the sign-in stored in the profile at `home`, using the
/// first agy that starts: the configured or installed CLI, then the copies
/// T3 Code keeps for its own profiles.
pub(super) fn renew(home: &Path, cli_folder: Option<&Path>) -> Result<()> {
    let _turn = RENEWING.lock().unwrap_or_else(|error| error.into_inner());
    let mut not_started = None;
    for program in candidates(cli_folder) {
        match acp_command(&program, home).spawn() {
            Ok(child) => return converse(child),
            Err(error) => not_started = Some(error),
        }
    }
    Err(match not_started {
        Some(error) => anyhow!(error).context("agy could not start"),
        None => anyhow!("agy is not installed"),
    })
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

fn converse(mut child: Child) -> Result<()> {
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        stop(&mut child);
        bail!("agy pipes are unavailable");
    };
    let (sender, lines) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    let result = authenticate(&mut stdin, &lines);
    // Closing its input lets agy shut down by itself and clean up after
    // the session; killing it leaves an empty crash report behind.
    drop(stdin);
    if !exited_within(&mut child, EXIT_TIMEOUT) {
        stop(&mut child);
    }
    result
}

/// `initialize`, then `authenticate` with the Google account the profile
/// signed in with. A sign-in agy cannot renew comes back as an error.
fn authenticate(writer: &mut impl Write, lines: &Receiver<String>) -> Result<()> {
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
        INITIALIZE_TIMEOUT,
    )?;
    request(
        writer,
        lines,
        2,
        "authenticate",
        json!({ "methodId": "oauth-personal" }),
        AUTHENTICATE_TIMEOUT,
    )?;
    Ok(())
}

/// Sends one JSON-RPC request and waits for its answer. Requests agy makes
/// in the meantime are declined, so it never waits on Minibar.
fn request(
    writer: &mut impl Write,
    lines: &Receiver<String>,
    id: u64,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value> {
    send(
        writer,
        &json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }),
    )?;
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let line = match lines.recv_timeout(left) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => bail!("agy did not answer {method} in time"),
            Err(RecvTimeoutError::Disconnected) => bail!("agy stopped before answering {method}"),
        };
        let Ok(message) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let asks = message.get("method").is_some();
        match message.get("id") {
            Some(answer) if !asks && answer.as_u64() == Some(id) => {
                if let Some(error) = message.get("error") {
                    let reason = error
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown error");
                    bail!("agy refused {method}: {reason}");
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
            )?,
            _ => {}
        }
    }
}

fn send(writer: &mut impl Write, message: &Value) -> Result<()> {
    serde_json::to_writer(&mut *writer, message).context("write to agy")?;
    writer.write_all(b"\n").context("write to agy")?;
    writer.flush().context("write to agy")
}

fn exited_within(child: &mut Child, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(50)),
            _ => return false,
        }
    }
}

fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feeds `answers` as agy's output and records what Minibar sent.
    fn exchange(answers: &[&str]) -> (Result<()>, Vec<Value>) {
        let (sender, lines) = mpsc::channel();
        for answer in answers {
            sender.send((*answer).to_owned()).unwrap();
        }
        drop(sender);
        let mut written = Vec::new();
        let result = authenticate(&mut written, &lines);
        let sent = String::from_utf8(written)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        (result, sent)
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
    fn a_refused_sign_in_is_an_error() {
        let (result, _) = exchange(&[
            r#"{"jsonrpc":"2.0","id":1,"result":{}}"#,
            r#"{"jsonrpc":"2.0","id":2,"error":{"code":-32603,"message":"No browser is available here"}}"#,
        ]);
        let error = result.unwrap_err().to_string();
        assert!(error.contains("No browser is available here"), "{error}");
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
        assert!(result.unwrap_err().to_string().contains("stopped"));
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
