//! Starts Antigravity 5-hour session windows via headless `agy -p`.
//!
//! Antigravity separates Gemini and Claude + GPT into two independent quota
//! pools (`gemini-5h` and `3p-5h`). Each pool is activated on demand with a
//! minimal prompt against a cheap model from that family while overriding user
//! settings so BYOK keys, AI credit overages, notifications, and auto tool
//! execution stay disabled.

use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use crate::{
    providers::{registry::ProviderKind, support, worker::Activator},
    settings::ActivationPool,
};

use super::{cli_usage, renew};

pub const ACTIVATION_PROMPT: &str = "Reply with letter a";
pub const GEMINI_ACTIVATION_MODEL: &str = "gemini-4-hydrogen";
pub const THIRD_PARTY_ACTIVATION_MODEL: &str = "claude-sonnet-5-5";
const ACTIVATION_EFFORT: &str = "low";
const ACTIVATION_TIMEOUT: Duration = Duration::from_secs(120);
const PRINT_TIMEOUT_ARG: &str = "110s";
const SETTINGS_OVERRIDE: &str = r#"{"modelProvider":"","useG1Credits":false,"notifications":false,"agentMode":"","toolPermission":"strict"}"#;
const MAX_STREAM_BYTES: usize = 256 * 1024;
const MAX_ERROR_CHARS: usize = 240;

pub struct AntigravityActivator {
    cli_folder: Option<PathBuf>,
    profile: Option<PathBuf>,
    timeout: Duration,
    retired: Arc<AtomicBool>,
}

impl AntigravityActivator {
    pub fn new(cli_folder: Option<PathBuf>, profile: Option<PathBuf>) -> Self {
        Self {
            cli_folder,
            profile,
            timeout: ACTIVATION_TIMEOUT,
            retired: Arc::default(),
        }
    }

    pub fn activate_pool_minimal(&self, pool: ActivationPool) -> Result<()> {
        if self.retired.load(Ordering::Acquire) {
            bail!("Antigravity activation cancelled");
        }
        let Some(program) = renew::candidates(self.cli_folder.as_deref())
            .into_iter()
            .next()
        else {
            bail!("Antigravity activation requires the `agy` CLI");
        };
        let workspace = crate::platform::paths::antigravity_activation_workspace()
            .context("resolve Antigravity activation workspace")?;
        fs::create_dir_all(&workspace).context("create Antigravity activation workspace")?;

        let usage_home = if let Some(profile) = &self.profile {
            anyhow::ensure!(
                profile.is_absolute(),
                "Choose an absolute Antigravity profile folder"
            );
            let path = profile.join("antigravity-acp/antigravity-oauth-token");
            let expected = read_profile_token(&path)?.1;
            Some((cli_usage::usage_home(profile)?, path, expected))
        } else {
            if !super::signed_in() {
                bail!("official Antigravity session not found; run `agy` and sign in");
            }
            None
        };

        let lock = usage_home
            .as_ref()
            .map(|(home, ..)| cli_usage::home_lock(home));
        let _guard = lock.as_ref().map(|lock| {
            lock.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        });
        let initial_model = default_model(pool);
        run_with_fallbacks(pool, initial_model, |model, include_effort| {
            let home = if let Some((home, path, expected)) = &usage_home {
                self.check_cancelled()?;
                let (token, current) = read_profile_token(path).map_err(RunError::Fatal)?;
                if !same_login(expected, &current) {
                    return Err(RunError::Fatal(anyhow::anyhow!(
                        "Antigravity profile changed accounts before activation"
                    )));
                }
                self.check_cancelled()?;
                cli_usage::copy_token(&token, home).map_err(RunError::Fatal)?;
                Some(home.as_path())
            } else {
                None
            };
            self.run_once(&program, &workspace, home, model, include_effort)
        })
    }

    fn check_cancelled(&self) -> std::result::Result<(), RunError> {
        if self.retired.load(Ordering::Acquire) {
            return Err(RunError::Fatal(anyhow::anyhow!(
                "Antigravity activation cancelled"
            )));
        }
        Ok(())
    }

    fn run_once(
        &self,
        program: &Path,
        workspace: &Path,
        home: Option<&Path>,
        model: &str,
        include_effort: bool,
    ) -> std::result::Result<(), RunError> {
        crate::platform::logger::info(format!(
            "Antigravity activation exec model={model} effort={}",
            if include_effort {
                ACTIVATION_EFFORT
            } else {
                "none"
            }
        ));
        let command = build_command(program, workspace, home, model, include_effort);
        self.check_cancelled()?;
        let mut agy = renew::Agy::spawn(command)
            .context("launch Antigravity activation through `agy`")
            .map_err(RunError::Fatal)?;
        let (Some(stdout), Some(stderr)) = (agy.child.stdout.take(), agy.child.stderr.take())
        else {
            agy.stop();
            return Err(RunError::Fatal(anyhow::anyhow!(
                "Antigravity activation pipes are unavailable"
            )));
        };

        let auth_prompted = Arc::new(AtomicBool::new(false));
        let stdout_rx = read_bounded(stdout, Arc::clone(&auth_prompted));
        let stderr_rx = read_bounded(stderr, Arc::clone(&auth_prompted));

        let deadline = Instant::now() + self.timeout;
        let status = loop {
            if self.retired.load(Ordering::Acquire) {
                agy.stop();
                return Err(RunError::Fatal(anyhow::anyhow!(
                    "Antigravity activation cancelled"
                )));
            }
            if auth_prompted.load(Ordering::Acquire) {
                agy.stop();
                return Err(RunError::Fatal(anyhow::anyhow!(
                    "Antigravity session expired; sign in again with `agy`"
                )));
            }
            match agy.child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(50));
                }
                Ok(None) => {
                    agy.stop();
                    return Err(RunError::Fatal(anyhow::anyhow!(
                        "Antigravity activation timed out after {:?}",
                        self.timeout
                    )));
                }
                Err(error) => {
                    agy.stop();
                    return Err(RunError::Fatal(
                        anyhow::Error::new(error).context("wait for Antigravity activation"),
                    ));
                }
            }
        };

        let stdout = stdout_rx
            .recv_timeout(Duration::from_secs(1))
            .unwrap_or_default();
        let stderr = stderr_rx
            .recv_timeout(Duration::from_secs(1))
            .unwrap_or_default();
        if auth_prompted.load(Ordering::Acquire) {
            return Err(RunError::Fatal(anyhow::anyhow!(
                "Antigravity session expired; sign in again with `agy`"
            )));
        }

        if let Some(parsed) = parse_print_response(&stdout) {
            if parsed.status.eq_ignore_ascii_case("SUCCESS")
                && (!parsed.response.trim().is_empty() || parsed.num_turns >= 1)
            {
                return Ok(());
            }
            let raw_error = parsed
                .error
                .filter(|error| !error.trim().is_empty())
                .unwrap_or_else(|| {
                    if !stderr.trim().is_empty() {
                        stderr.clone()
                    } else if parsed.status.is_empty() {
                        format!("agy exited with {status}")
                    } else {
                        format!("agy reported {}", parsed.status)
                    }
                });
            if is_unsupported_flag_error(&raw_error) {
                return Err(RunError::Fatal(anyhow::anyhow!(
                    "Antigravity activation requires a newer `agy` CLI"
                )));
            }
            return Err(RunError::Response { raw_error });
        }

        if is_unsupported_flag_error(&stderr) {
            return Err(RunError::Fatal(anyhow::anyhow!(
                "Antigravity activation requires a newer `agy` CLI"
            )));
        }
        if !status.success() {
            let raw_error = if stderr.trim().is_empty() {
                format!("Antigravity activation exited with {status}")
            } else {
                stderr
            };
            return Err(RunError::Response { raw_error });
        }
        Err(RunError::Fatal(anyhow::anyhow!(
            "Antigravity activation returned an unrecognized response"
        )))
    }
}

impl Activator for AntigravityActivator {
    fn set_cancellation(&mut self, cancelled: Arc<AtomicBool>) {
        self.retired = cancelled;
    }

    fn activate(&mut self) -> Result<()> {
        self.activate_pool_minimal(ActivationPool::Primary)
    }

    fn activate_pool(&mut self, pool: ActivationPool) -> Result<()> {
        self.activate_pool_minimal(pool)
    }

    fn supports_secondary_pool(&self) -> bool {
        true
    }

    fn activates_only_when_inactive(&self) -> bool {
        true
    }

    fn provider_kind(&self) -> Option<ProviderKind> {
        Some(ProviderKind::Antigravity)
    }
}

enum RunError {
    Fatal(anyhow::Error),
    Response { raw_error: String },
}

#[derive(Deserialize)]
struct PrintResponse {
    #[serde(default)]
    status: String,
    #[serde(default)]
    response: String,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    num_turns: u64,
}

fn default_model(pool: ActivationPool) -> &'static str {
    match pool {
        ActivationPool::Primary => GEMINI_ACTIVATION_MODEL,
        ActivationPool::Secondary => THIRD_PARTY_ACTIVATION_MODEL,
    }
}

fn activation_args(model: &str, include_effort: bool) -> Vec<String> {
    let mut args = vec![
        "-p".into(),
        ACTIVATION_PROMPT.into(),
        "--model".into(),
        model.into(),
    ];
    if include_effort {
        args.push("--effort".into());
        args.push(ACTIVATION_EFFORT.into());
    }
    args.extend([
        "--output-format".into(),
        "json".into(),
        "--disable-slash-commands".into(),
        "--print-timeout".into(),
        PRINT_TIMEOUT_ARG.into(),
        "--settings".into(),
        SETTINGS_OVERRIDE.into(),
    ]);
    args
}

fn read_profile_token(path: &Path) -> Result<(Vec<u8>, super::AntigravitySession)> {
    let token = fs::read(path)
        .context("Antigravity profile has no CLI sign-in; sign in with `agy` or T3 Code")?;
    let session = super::parse_credential_blob(&token)?;
    Ok((token, session))
}

fn same_login(expected: &super::AntigravitySession, current: &super::AntigravitySession) -> bool {
    match (&expected.email, &current.email) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        (None, None) => expected.access_token == current.access_token,
        _ => false,
    }
}

fn build_command(
    program: &Path,
    workspace: &Path,
    home: Option<&Path>,
    model: &str,
    include_effort: bool,
) -> Command {
    let args = activation_args(model, include_effort);
    let mut command = support::cli_command(program, &args);
    for key in renew::CLEARED_ENVIRONMENT {
        command.env_remove(key);
    }
    if let Some(browser) = renew::discard_browser_command() {
        command.env("BROWSER", browser);
    }
    if let Some(home) = home {
        cli_usage::configure_home(&mut command, home);
    } else {
        #[cfg(windows)]
        command.env_remove("SSH_CONNECTION");
    }
    command
        .current_dir(workspace)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

fn read_bounded(
    mut stream: impl Read + Send + 'static,
    auth_prompted: Arc<AtomicBool>,
) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut buffer = Vec::new();
        let mut tail = String::new();
        let mut chunk = [0_u8; 4096];
        loop {
            match stream.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    let bytes = &chunk[..read];
                    if buffer.len() < MAX_STREAM_BYTES {
                        let keep = (MAX_STREAM_BYTES - buffer.len()).min(bytes.len());
                        buffer.extend_from_slice(&bytes[..keep]);
                    }
                    // Scan rolling UTF-8 text so an auth prompt split across reads is still caught.
                    tail.push_str(&String::from_utf8_lossy(bytes));
                    if contains_auth_prompt(&tail) {
                        auth_prompted.store(true, Ordering::Release);
                    }
                    if tail.len() > 256 {
                        let keep_from =
                            tail.char_indices().rev().nth(128).map_or(0, |(idx, _)| idx);
                        tail.drain(..keep_from);
                    }
                }
            }
        }
        let _ = tx.send(String::from_utf8_lossy(&buffer).into_owned());
    });
    rx
}

fn contains_auth_prompt(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("authentication required") || lower.contains("please visit the url to log in")
}

fn parse_print_response(stdout: &str) -> Option<PrintResponse> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(parsed) = serde_json::from_str::<PrintResponse>(trimmed) {
        return Some(parsed);
    }
    trimmed
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str::<PrintResponse>(line.trim()).ok())
}

fn is_unsupported_flag_error(text: &str) -> bool {
    text.to_ascii_lowercase()
        .contains("flag provided but not defined")
}

fn is_model_selection_error(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("invalid model selection") || lower.contains("not recognized as a known model")
}

fn run_with_fallbacks(
    pool: ActivationPool,
    initial_model: &str,
    mut run: impl FnMut(&str, bool) -> std::result::Result<(), RunError>,
) -> Result<()> {
    match run(initial_model, true) {
        Ok(()) => Ok(()),
        Err(RunError::Fatal(error)) => Err(error),
        Err(RunError::Response { raw_error }) => {
            if is_effort_error(&raw_error) {
                match run(initial_model, false) {
                    Ok(()) => Ok(()),
                    Err(RunError::Fatal(error)) => Err(error),
                    Err(RunError::Response {
                        raw_error: retry_error,
                    }) if is_model_selection_error(&retry_error) => {
                        try_fallback(pool, initial_model, &retry_error, &mut run)
                    }
                    Err(RunError::Response {
                        raw_error: retry_error,
                    }) => bail!("{}", sanitize_error(&retry_error)),
                }
            } else if is_model_selection_error(&raw_error) {
                try_fallback(pool, initial_model, &raw_error, &mut run)
            } else {
                bail!("{}", sanitize_error(&raw_error))
            }
        }
    }
}

fn try_fallback(
    pool: ActivationPool,
    initial_model: &str,
    raw_error: &str,
    run: &mut impl FnMut(&str, bool) -> std::result::Result<(), RunError>,
) -> Result<()> {
    let available = parse_available_models(raw_error);
    if let Some(fallback) = pick_fallback_model(pool, &available)
        && !fallback.eq_ignore_ascii_case(initial_model)
    {
        let include_effort = !encodes_effort_suffix(&fallback);
        return match run(&fallback, include_effort) {
            Ok(()) => Ok(()),
            Err(RunError::Fatal(error)) => Err(error),
            Err(RunError::Response { raw_error }) => bail!("{}", sanitize_error(&raw_error)),
        };
    }
    bail!("{}", sanitize_error(raw_error))
}

fn is_effort_error(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("effort isn't adjustable")
        || lower.contains("--effort is not supported")
        || lower.contains("conflicts with --effort")
        || (lower.contains("has no \"") && lower.contains("effort"))
}

fn encodes_effort_suffix(model: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    [
        "(low)", "(medium)", "(high)", "(xhigh)", "(max)", "(extra)", "-low", "-medium", "-high",
        "-xhigh", "-max",
    ]
    .iter()
    .any(|suffix| lower.ends_with(suffix))
}

fn parse_available_models(text: &str) -> Vec<String> {
    let mut collecting = false;
    let mut models = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if !collecting {
            if trimmed
                .to_ascii_lowercase()
                .starts_with("available models:")
            {
                collecting = true;
            }
            continue;
        }
        if trimmed.is_empty() {
            if !models.is_empty() {
                break;
            }
            continue;
        }
        let cleaned = trimmed
            .trim_start_matches(['-', '*', '•'])
            .trim()
            .to_owned();
        if !cleaned.is_empty() {
            models.push(cleaned);
        }
    }
    models
}

fn pick_fallback_model(pool: ActivationPool, available: &[String]) -> Option<String> {
    available
        .iter()
        .enumerate()
        .filter_map(|(index, model)| {
            let lower = model.trim().to_ascii_lowercase();
            if lower.is_empty() || lower.contains("orchestrator") {
                return None;
            }
            let family_rank = match pool {
                ActivationPool::Primary => {
                    if !lower.contains("gemini") {
                        return None;
                    }
                    if lower.contains("hydrogen") {
                        0
                    } else if lower.contains("flash-lite") || lower.contains("flash lite") {
                        1
                    } else if lower.contains("flash") {
                        2
                    } else {
                        3
                    }
                }
                ActivationPool::Secondary => {
                    if !(lower.contains("gpt") || lower.contains("claude")) {
                        return None;
                    }
                    if lower.contains("gpt-oss") || lower.contains("gpt oss") {
                        0
                    } else if lower.contains("gpt") {
                        1
                    } else if lower.contains("haiku") {
                        2
                    } else if lower.contains("sonnet") {
                        3
                    } else if lower.contains("opus") {
                        4
                    } else {
                        5
                    }
                }
            };
            let effort_rank = if lower.ends_with("(low)") || lower.ends_with("-low") {
                0
            } else if !encodes_effort_suffix(&lower) {
                1
            } else if lower.ends_with("(medium)") || lower.ends_with("-medium") {
                2
            } else if lower.ends_with("(high)") || lower.ends_with("-high") {
                3
            } else {
                4
            };
            Some(((family_rank, effort_rank, index), model.clone()))
        })
        .min_by_key(|(rank, _)| *rank)
        .map(|(_, model)| model)
}

fn sanitize_error(raw: &str) -> String {
    let mut out = String::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if contains_auth_prompt(trimmed)
            || [
                "http://",
                "https://",
                "oauth",
                "code_challenge",
                "access_token",
                "refresh_token",
                "client_secret",
            ]
            .iter()
            .any(|needle| lower.contains(needle))
        {
            continue;
        }
        if lower.starts_with("available models:") {
            break;
        }
        if !out.is_empty() {
            out.push_str("; ");
        }
        out.push_str(trimmed);
        if out.chars().count() >= MAX_ERROR_CHARS {
            break;
        }
    }
    let truncated: String = out.chars().take(MAX_ERROR_CHARS).collect();
    let trimmed = truncated.trim();
    if trimmed.is_empty() {
        "Antigravity activation failed".into()
    } else {
        trimmed.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activation_args_pin_pool_model_effort_and_safe_overrides() {
        let primary = activation_args(default_model(ActivationPool::Primary), true);
        assert_eq!(
            primary,
            vec![
                "-p",
                ACTIVATION_PROMPT,
                "--model",
                GEMINI_ACTIVATION_MODEL,
                "--effort",
                "low",
                "--output-format",
                "json",
                "--disable-slash-commands",
                "--print-timeout",
                PRINT_TIMEOUT_ARG,
                "--settings",
                SETTINGS_OVERRIDE,
            ]
        );

        let secondary = activation_args(default_model(ActivationPool::Secondary), true);
        assert_eq!(
            secondary,
            vec![
                "-p",
                ACTIVATION_PROMPT,
                "--model",
                THIRD_PARTY_ACTIVATION_MODEL,
                "--effort",
                "low",
                "--output-format",
                "json",
                "--disable-slash-commands",
                "--print-timeout",
                PRINT_TIMEOUT_ARG,
                "--settings",
                SETTINGS_OVERRIDE,
            ]
        );

        let suffixed = activation_args(
            "Gemini 4 Hydrogen (Low)",
            !encodes_effort_suffix("Gemini 4 Hydrogen (Low)"),
        );
        assert!(!suffixed.contains(&"--effort".into()));
    }

    #[test]
    fn parses_print_json_response_variants() {
        let ok = parse_print_response(
            r#"{"conversation_id":"abc","status":"SUCCESS","response":"a","num_turns":1}"#,
        )
        .unwrap();
        assert_eq!(ok.status, "SUCCESS");
        assert_eq!(ok.response, "a");
        assert_eq!(ok.num_turns, 1);

        let err = parse_print_response(
            "notice\n{\"status\":\"ERROR\",\"response\":\"\",\"error\":\"model not found\",\"num_turns\":0}\n",
        )
        .unwrap();
        assert_eq!(err.status, "ERROR");
        assert_eq!(err.error.as_deref(), Some("model not found"));

        assert!(parse_print_response("").is_none());
        assert!(parse_print_response("not json").is_none());
    }

    #[test]
    fn picks_cheapest_non_orchestrator_fallback_model_per_pool() {
        let error = concat!(
            "invalid model selection (--model \"x\" --effort \"low\"): not recognized\n",
            "Available models:\n",
            "  Orchestrator (Neon)\n",
            "  Gemini 4 Neon (High)\n",
            "  Gemini 4 Hydrogen (Medium)\n",
            "  Gemini 4 Hydrogen (Low)\n",
            "  Gemini 3.6 Flash (Low)\n",
            "  Claude Opus 5.5 (High)\n",
            "  Claude Sonnet 5.5 (Low)\n",
            "  GPT-OSS 120B (Medium)\n",
        );
        let available = parse_available_models(error);
        assert_eq!(
            pick_fallback_model(ActivationPool::Primary, &available).as_deref(),
            Some("Gemini 4 Hydrogen (Low)")
        );
        assert_eq!(
            pick_fallback_model(ActivationPool::Secondary, &available).as_deref(),
            Some("GPT-OSS 120B (Medium)")
        );

        let claude_only = vec![
            "Orchestrator (Carbon)".into(),
            "Claude Opus 5.5 (Low)".into(),
            "Claude Sonnet 5.5 (High)".into(),
            "Claude Sonnet 5.5 (Low)".into(),
        ];
        assert_eq!(
            pick_fallback_model(ActivationPool::Secondary, &claude_only).as_deref(),
            Some("Claude Sonnet 5.5 (Low)")
        );
        assert_eq!(
            pick_fallback_model(ActivationPool::Primary, &claude_only),
            None
        );
    }

    #[test]
    fn sanitizes_oauth_urls_and_tokens_from_errors() {
        let raw = concat!(
            "Authentication required. Please visit the URL to log in:\n",
            "  https://accounts.google.com/o/oauth2/auth?code_challenge=secret123\n",
            "access_token=ya29.secret\n",
            "Model quota exceeded\n",
            "Available models:\n",
            "  Gemini 4 Hydrogen (Low)\n",
        );
        assert_eq!(sanitize_error(raw), "Model quota exceeded");
        assert_eq!(
            sanitize_error("https://accounts.google.com/o/oauth2/auth?oauth=1"),
            "Antigravity activation failed"
        );
    }

    #[test]
    fn profile_switch_invalidates_pending_activation_even_with_a_fresh_token() {
        let session = |email: &str, token: &str| super::super::AntigravitySession {
            email: (!email.is_empty()).then(|| email.to_owned()),
            access_token: token.into(),
            expires_at: None,
        };
        assert!(same_login(&session("a", "old"), &session("a", "new")));
        assert!(!same_login(&session("a", "old"), &session("b", "new")));
        assert!(!same_login(&session("", "old"), &session("", "new")));
    }

    #[test]
    fn profile_missing_cli_token_fails_without_touching_default_keyring() {
        let temp = tempfile::tempdir().unwrap();
        let cli_dir = temp.path().join("bin");
        fs::create_dir_all(&cli_dir).unwrap();
        let exe_name = if cfg!(windows) { "agy.exe" } else { "agy" };
        let fake_cli = cli_dir.join(exe_name);
        fs::write(&fake_cli, b"fixture").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&fake_cli, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let profile = temp.path().join("profile");
        fs::create_dir_all(&profile).unwrap();

        let activator = AntigravityActivator::new(Some(cli_dir), Some(profile));
        let error = activator
            .activate_pool_minimal(ActivationPool::Primary)
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Antigravity profile has no CLI sign-in"),
            "{error:#}"
        );
    }

    #[test]
    fn build_command_uses_isolated_workspace_and_clears_env() {
        let workspace = Path::new(if cfg!(windows) {
            r"C:\tmp\workspace"
        } else {
            "/tmp/workspace"
        });
        let home = Path::new(if cfg!(windows) {
            r"C:\tmp\usage-home"
        } else {
            "/tmp/usage-home"
        });
        let command = build_command(
            Path::new("agy"),
            workspace,
            Some(home),
            GEMINI_ACTIVATION_MODEL,
            true,
        );
        assert_eq!(command.get_current_dir(), Some(workspace));
        let envs: Vec<_> = command.get_envs().collect();
        assert!(envs.contains(&(std::ffi::OsStr::new("HOME"), Some(home.as_os_str()))));
        assert!(envs.contains(&(std::ffi::OsStr::new("USERPROFILE"), Some(home.as_os_str()))));
        assert!(envs.contains(&(
            std::ffi::OsStr::new("AGY_ACP_FORCE_FILE_STORAGE"),
            Some(std::ffi::OsStr::new("1"))
        )));
        assert!(envs.contains(&(std::ffi::OsStr::new("GEMINI_API_KEY"), None)));
        assert!(envs.contains(&(std::ffi::OsStr::new("GEMINI_HOME"), None)));

        let default_cmd = build_command(
            Path::new("agy"),
            workspace,
            None,
            GEMINI_ACTIVATION_MODEL,
            true,
        );
        let default_envs: Vec<_> = default_cmd.get_envs().collect();
        if cfg!(windows) {
            assert!(default_envs.contains(&(std::ffi::OsStr::new("SSH_CONNECTION"), None)));
        } else {
            assert!(
                !default_envs
                    .iter()
                    .any(|(key, _)| *key == std::ffi::OsStr::new("SSH_CONNECTION"))
            );
        }
    }

    #[test]
    fn effort_error_matches_agy_cli_messages() {
        for message in [
            "invalid model selection (--model \"x\" --effort \"low\"): --effort is not supported for model \"x\"",
            "invalid model selection (--model \"gemini-4-hydrogen\" --effort \"max\"): gemini-4-hydrogen has no \"max\" effort",
            "invalid model selection (--model \"gemini-4-hydrogen-low\" --effort \"max\"): --model gemini-4-hydrogen-low conflicts with --effort=max",
            "effort isn't adjustable for this model",
        ] {
            assert!(is_effort_error(message), "{message}");
        }
        assert!(!is_effort_error(
            "invalid model selection (--model \"x\" --effort \"\"): model x is not recognized as a known model"
        ));
    }

    #[test]
    fn run_with_fallbacks_handles_direct_effort_and_renamed_model_sequences() {
        let mut calls = Vec::new();
        run_with_fallbacks(
            ActivationPool::Primary,
            "gemini-4-hydrogen",
            |model, effort| {
                calls.push((model.to_owned(), effort));
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(calls, vec![("gemini-4-hydrogen".into(), true)]);

        let mut calls = Vec::new();
        run_with_fallbacks(ActivationPool::Primary, "gemini-4-hydrogen", |model, effort| {
            calls.push((model.to_owned(), effort));
            if effort {
                Err(RunError::Response {
                    raw_error: "invalid model selection (--model \"gemini-4-hydrogen\" --effort \"low\"): gemini-4-hydrogen has no \"low\" effort".into(),
                })
            } else {
                Ok(())
            }
        })
        .unwrap();
        assert_eq!(
            calls,
            vec![
                ("gemini-4-hydrogen".into(), true),
                ("gemini-4-hydrogen".into(), false),
            ]
        );

        let mut calls = Vec::new();
        run_with_fallbacks(ActivationPool::Secondary, "claude-sonnet-5-5", |model, effort| {
            calls.push((model.to_owned(), effort));
            match (model, effort) {
                ("claude-sonnet-5-5", true) => Err(RunError::Response {
                    raw_error: "invalid model selection (--model \"claude-sonnet-5-5\" --effort \"low\"): --effort is not supported for model \"claude-sonnet-5-5\"".into(),
                }),
                ("claude-sonnet-5-5", false) => Err(RunError::Response {
                    raw_error: concat!(
                        "invalid model selection (--model \"claude-sonnet-5-5\" --effort \"\"): model claude-sonnet-5-5 is not recognized as a known model\n",
                        "Available models:\n",
                        "  Orchestrator (Neon)\n",
                        "  Claude Sonnet 5.5 (Medium)\n",
                        "  Claude Sonnet 5.5 (Low)\n",
                    ).into(),
                }),
                ("Claude Sonnet 5.5 (Low)", false) => Ok(()),
                other => panic!("unexpected call: {other:?}"),
            }
        })
        .unwrap();
        assert_eq!(
            calls,
            vec![
                ("claude-sonnet-5-5".into(), true),
                ("claude-sonnet-5-5".into(), false),
                ("Claude Sonnet 5.5 (Low)".into(), false),
            ]
        );
    }
}
