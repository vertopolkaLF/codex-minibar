use std::{
    ffi::OsStr,
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    sync::{OnceLock, mpsc},
    thread,
    time::Duration as StdDuration,
};

use crate::providers::support::{ManagedChild as Child, spawn_command};
use anyhow::{Context, Result, anyhow, bail};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, TimeZone, Utc};
use directories::BaseDirs;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::providers::drivers::{
    Driver, FolderField, InstallSource, InstallStatus, ResetResult, SettingsCopy, Sources,
    display_path,
};
use crate::providers::instances::{ProviderId, ProviderInstance};
use crate::providers::worker::{
    Activator, LimitProvider, UsageProvider, WorkerHandle, WorkerOptions,
};
use crate::quota::banked_reset::Outcome;
use crate::quota::limits::{
    AdditionalLimit, Credits, LimitWindow, RateLimitResetCredit, RateLimitResetCreditsSummary,
    RateLimits,
};
use crate::usage;

pub const ACTIVATION_PROMPT: &str = "Reply exactly: a";
pub const ACTIVATION_MODEL: &str = "gpt-5.6-luna";

/// ChatGPT WHAM quota endpoint used by CodexBar and the Codex CLI account
/// path. Prefer this over spawning `codex app-server` so periodic polls do not
/// touch the Windows sandbox / LSASS path (issue #25).
const WHAM_USAGE_URL: &str = "https://chatgpt.com/backend-api/wham/usage";
const WHAM_RESET_CREDITS_URL: &str =
    "https://chatgpt.com/backend-api/wham/rate-limit-reset-credits";

pub mod discovery;
pub(crate) mod profile_oauth;

/// Removes leftovers of the former temporary sign-in folders.
pub fn cleanup_abandoned_logins() -> Result<()> {
    profile_oauth::cleanup_abandoned_logins()
}

/// Reads one Codex instance's quota from its own `CODEX_HOME`.
#[derive(Clone)]
pub struct CodexClient {
    executable: PathBuf,
    timeout: StdDuration,
    provider: ProviderId,
    /// `None` reads this PC's standard Codex login.
    home: Option<PathBuf>,
    rate_limited: bool,
    /// Reused across polls so each one does not build a new Schannel
    /// credential and TLS handshake.
    oauth_agent: OnceLock<ureq::Agent>,
}

impl LimitProvider for CodexClient {
    fn read_limits(&mut self) -> Result<RateLimits> {
        let result = self.read_rate_limits();
        self.rate_limited |= result
            .as_ref()
            .err()
            .is_some_and(crate::platform::net::is_rate_limited_error);
        result
    }
    fn take_rate_limit_response(&mut self) -> bool {
        std::mem::take(&mut self.rate_limited)
    }
}

impl UsageProvider for CodexClient {
    fn account_identity(&self) -> Option<String> {
        // Only the standard login can switch accounts underneath one session
        // log; every other instance has a folder of its own.
        self.tracks_account_switches()
            .then(crate::store::codex_accounts::poll_identity)
            .flatten()
    }
    fn identity_poll_interval(&self) -> StdDuration {
        StdDuration::from_secs(1)
    }

    fn load_cached_usage_statistics(
        &mut self,
        history_days: u16,
    ) -> Result<usage::UsageStatistics> {
        usage::load_cached_usage_statistics(self.provider, history_days)
    }

    fn refresh_usage_statistics(&mut self, history_days: u16) -> Result<usage::UsageStatistics> {
        usage::refresh_usage_statistics(self.provider, self.home.as_deref(), history_days)
    }
}

pub struct CodexActivator {
    executable: PathBuf,
    timeout: StdDuration,
    home: Option<PathBuf>,
}

impl CodexActivator {
    pub fn new(executable: impl Into<PathBuf>) -> Self {
        Self {
            executable: executable.into(),
            timeout: StdDuration::from_secs(120),
            home: None,
        }
    }

    /// Runs activation against an instance's own `CODEX_HOME`.
    pub fn with_home(mut self, home: Option<PathBuf>) -> Self {
        self.home = home;
        self
    }

    pub fn activate_minimal(&self) -> Result<()> {
        // Persist a real (tiny) session so the ChatGPT 5-hour window starts.
        // `--ephemeral` exits 0 without opening the window.
        let workspace = activation_workspace_dir(self.home.as_deref())?;
        crate::platform::logger::info(format!(
            "Codex activation exec model={} reasoning_effort=low",
            ACTIVATION_MODEL
        ));
        let prepared = crate::providers::codex::discovery::prepare(&self.executable)?;
        let run = |legacy_effort| {
            let args = activation_args(&workspace, legacy_effort);
            self.run_activation(command_for_codex(
                &prepared.path,
                &args,
                self.home.as_deref(),
            ))
        };
        let (mut status, mut reply, mut stderr) = run(false)?;
        // Older CLIs reject --effort during argument parsing. Never retry a turn
        // that could already have reached the model.
        if status.code() == Some(2) && stderr.contains("unexpected argument '--effort'") {
            (status, reply, stderr) = run(true)?;
        }
        if !status.success() {
            bail!(
                "Codex activation exited with {status}{}",
                activation_diagnostic(&stderr)
            );
        }
        let reply = reply.trim();
        if reply.is_empty() {
            bail!(
                "Codex activation produced no model output{}",
                activation_diagnostic(&stderr)
            );
        }
        crate::platform::logger::info(format!("Codex activation reply: {reply}"));
        Ok(())
    }

    fn run_activation(&self, mut command: Command) -> Result<(ExitStatus, String, String)> {
        // exec prints the final answer on stdout. --output-last-message rejects
        // symlinked profile folders and a shared file can hold a stale reply.
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = spawn_command(command)
            .with_context(|| format!("launch activation through {}", self.executable.display()))?;
        let stdout = read_activation_pipe(child.stdout.take().expect("piped stdout"));
        let stderr = read_activation_pipe(child.stderr.take().expect("piped stderr"));
        let status = crate::providers::support::wait_with_timeout(&mut child, self.timeout)
            .context("wait for Codex activation")?;
        // A launcher can leave a descendant holding a pipe open after it exits.
        let grace = StdDuration::from_secs(1);
        let stderr = stderr.recv_timeout(grace).unwrap_or_default();
        let Some(status) = status else {
            bail!(
                "Codex activation timed out after {:?}{}",
                self.timeout,
                activation_diagnostic(&stderr)
            );
        };
        Ok((
            status,
            stdout.recv_timeout(grace).unwrap_or_default(),
            stderr,
        ))
    }
}

fn read_activation_pipe(mut pipe: impl Read + Send + 'static) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        let _ = tx.send(String::from_utf8_lossy(&bytes).into_owned());
    });
    rx
}

fn activation_diagnostic(stderr: &str) -> String {
    let stderr = stderr.trim();
    if stderr.is_empty() {
        return String::new();
    }
    // Keep the full transcript in the log, but put the actual error in the toast.
    let detail = stderr
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| {
            line.get(..6)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("error:"))
        })
        .unwrap_or_else(|| stderr.lines().next_back().unwrap_or_default());
    if detail != stderr {
        crate::platform::logger::info(format!("Codex activation stderr: {stderr}"));
    }
    format!(": {detail}")
}

impl Activator for CodexActivator {
    fn activate(&mut self) -> Result<()> {
        self.activate_minimal()
    }
}

impl CodexClient {
    pub fn new(executable: impl Into<PathBuf>) -> Self {
        Self {
            executable: executable.into(),
            timeout: StdDuration::from_secs(10),
            provider: ProviderId::primary(crate::providers::registry::ProviderKind::Codex),
            home: None,
            rate_limited: false,
            oauth_agent: OnceLock::new(),
        }
    }

    pub fn for_instance(executable: impl Into<PathBuf>, instance: &ProviderInstance) -> Self {
        Self {
            provider: instance.provider_id(),
            home: instance.config_folder(),
            ..Self::new(executable)
        }
    }

    fn tracks_account_switches(&self) -> bool {
        self.provider.is_primary() && self.home.is_none()
    }

    fn oauth_agent(&self) -> Result<ureq::Agent> {
        if let Some(agent) = self.oauth_agent.get() {
            return Ok(agent.clone());
        }
        let agent = crate::platform::net::native_tls_agent()
            .timeout(self.timeout)
            .build();
        Ok(self.oauth_agent.get_or_init(|| agent).clone())
    }

    pub fn with_timeout(mut self, timeout: StdDuration) -> Self {
        self.timeout = timeout;
        self.oauth_agent = OnceLock::new();
        self
    }

    pub fn read_rate_limits(&self) -> Result<RateLimits> {
        match self.read_rate_limits_via_oauth() {
            Ok(limits) => Ok(limits),
            Err(error) if crate::platform::net::is_rate_limited_error(&error) => Err(error),
            Err(oauth_error) => {
                crate::platform::logger::info(format!(
                    "Codex OAuth quota unavailable ({oauth_error:#}); falling back to app-server"
                ));
                self.read_rate_limits_via_app_server().map_err(|cli_error| {
                    cli_error.context(format!("OAuth quota failed: {oauth_error:#}"))
                })
            }
        }
    }

    fn read_rate_limits_via_oauth(&self) -> Result<RateLimits> {
        let auth = auth_json_path(self.home.as_deref());
        let credentials = load_oauth_credentials(&auth)?;
        let mut limits = self.read_credentials(&self.oauth_agent()?, &credentials)?;
        limits.quota_account = credentials.account_id;
        limits.account_name = local_account_name(&auth);
        Ok(limits)
    }

    fn read_credentials(
        &self,
        agent: &ureq::Agent,
        credentials: &OAuthCredentials,
    ) -> Result<RateLimits> {
        let mut request = agent
            .get(WHAM_USAGE_URL)
            .set(
                "Authorization",
                &format!("Bearer {}", credentials.access_token),
            )
            .set("Accept", "application/json")
            .set(
                "User-Agent",
                &format!("Codex-Minibar/{}", env!("CARGO_PKG_VERSION")),
            );
        if let Some(account_id) = credentials.account_id.as_deref() {
            request = request.set("ChatGPT-Account-Id", account_id);
        }
        let body = match request.call() {
            Ok(response) => response
                .into_string()
                .context("read Codex OAuth usage response")?,
            Err(ureq::Error::Status(401, _)) => return Err(OAuthUnauthorized.into()),
            Err(ureq::Error::Status(429, _)) => {
                return Err(crate::platform::net::rate_limit_error(
                    "Codex usage endpoint is rate limited. Try again in a few minutes.",
                ));
            }
            Err(ureq::Error::Status(status, _)) => {
                bail!("Codex OAuth usage request failed with HTTP {status}")
            }
            Err(error) => return Err(error).context("request Codex OAuth usage"),
        };
        let value: Value =
            serde_json::from_str(&body).context("parse Codex OAuth usage response")?;
        let mut limits = parse_wham_usage(&value, Utc::now())?;
        match fetch_wham_reset_credits(agent, credentials) {
            Ok(reset_credits) => limits.reset_credits = reset_credits,
            Err(error) if crate::platform::net::is_rate_limited_error(&error) => return Err(error),
            Err(_) => {}
        }
        Ok(limits)
    }

    fn read_rate_limits_via_app_server(&self) -> Result<RateLimits> {
        // Desktop Codex dropped the legacy `untrusted` approval policy; only
        // `never` / `on-request` remain. Keep `-a never` so rate-limit polls
        // never block on an interactive approval prompt.
        // The app-server refreshes an expired login in CODEX_HOME by itself.
        let mut child = spawn_codex(
            &self.executable,
            &["-s", "read-only", "-a", "never", "app-server"],
            self.home.as_deref(),
            Stdio::piped(),
        )?;
        let stderr = child.stderr.take();
        let result = self.exchange(&mut child);
        crate::providers::support::terminate(&mut child);
        let result = match (result, stderr) {
            (Err(error), Some(stderr)) => Err(enrich_with_stderr(error, stderr)),
            (result, _) => result,
        };
        result.map(|mut limits| {
            // The account name is a display-only claim from the locally
            // authenticated Codex session. Never let a missing or malformed
            // identity token make otherwise valid quota data unavailable.
            let auth = auth_json_path(self.home.as_deref());
            limits.account_name = local_account_name(&auth);
            limits.quota_account = load_oauth_credentials(&auth)
                .ok()
                .and_then(|login| login.account_id);
            limits
        })
    }

    fn exchange(&self, child: &mut Child) -> Result<RateLimits> {
        let response = self.exchange_request(child, "account/rateLimits/read", Value::Null)?;
        parse_rate_limits(&response, Utc::now())
    }

    /// The same account-level app-server method used by T3 Code. No model
    /// request is sent and CODEX_HOME stays scoped to this instance.
    pub(crate) fn consume_reset(&self) -> Result<Outcome> {
        let credentials = load_oauth_credentials(&auth_json_path(self.home.as_deref()))?;
        let account = credentials
            .account_id
            .context("Codex login has no account id")?;
        let auth = auth_json_path(self.home.as_deref());
        let account = crate::quota::banked_reset::account_key(
            "codex",
            auth.parent().context("locate Codex login directory")?,
            &account,
        );
        crate::quota::banked_reset::redeem(account, String::new(), |key, _| {
            let mut child = spawn_codex(
                &self.executable,
                &["-s", "read-only", "-a", "never", "app-server"],
                self.home.as_deref(),
                Stdio::null(),
            )?;
            let result = self.exchange_request(
                &mut child,
                "account/rateLimitResetCredit/consume",
                json!({"idempotencyKey": key}),
            );
            crate::providers::support::terminate(&mut child);
            let response = result?;
            reset_outcome(
                response
                    .pointer("/result/outcome")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            )
        })
    }

    fn exchange_request(&self, child: &mut Child, method: &str, params: Value) -> Result<Value> {
        let mut stdin = child
            .stdin
            .take()
            .context("Codex app-server stdin unavailable")?;
        let stdout = child
            .stdout
            .take()
            .context("Codex app-server stdout unavailable")?;
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                match line {
                    Ok(line) => {
                        if sender.send(line).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });

        send_request(
            &mut stdin,
            1,
            "initialize",
            json!({"clientInfo": {"name": "Codex Minibar", "version": env!("CARGO_PKG_VERSION")}, "capabilities": {"experimentalApi": true}}),
        )?;
        wait_for_response(&receiver, 1, self.timeout)?;
        // Complete the JSON-RPC initialize handshake required by current
        // Codex app-server builds before any other method is accepted.
        send_notification(&mut stdin, "initialized", json!({}))?;
        send_request(&mut stdin, 2, method, params)?;
        wait_for_response(&receiver, 2, self.timeout)
    }
}

#[derive(Deserialize)]
struct AuthFile {
    tokens: Option<AuthTokens>,
}

#[derive(Deserialize)]
struct AuthTokens {
    id_token: Option<String>,
    access_token: Option<String>,
    account_id: Option<String>,
}

#[derive(Debug)]
struct OAuthUnauthorized;
impl std::fmt::Display for OAuthUnauthorized {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Codex login expired or invalid. Sign in again.")
    }
}
impl std::error::Error for OAuthUnauthorized {}

struct OAuthCredentials {
    access_token: String,
    account_id: Option<String>,
}

#[derive(Deserialize)]
struct IdTokenClaims {
    name: Option<String>,
    email: Option<String>,
}

fn load_oauth_credentials(path: &Path) -> Result<OAuthCredentials> {
    let contents = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    let auth: AuthFile =
        serde_json::from_slice(&contents).with_context(|| format!("parse {}", path.display()))?;
    let tokens = auth
        .tokens
        .context("Codex auth.json has no OAuth tokens; run `codex login`")?;
    let access_token = tokens
        .access_token
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .context("Codex auth.json has no access token; run `codex login`")?;
    let account_id = tokens
        .account_id
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    Ok(OAuthCredentials {
        access_token,
        account_id,
    })
}

fn auth_json_path(home: Option<&Path>) -> PathBuf {
    home.map_or_else(crate::usage::codex_home, Path::to_path_buf)
        .join("auth.json")
}

fn local_account_name(auth: &Path) -> Option<String> {
    let contents = fs::read(auth).ok()?;
    let auth: AuthFile = serde_json::from_slice(&contents).ok()?;
    let token = auth.tokens?.id_token?;
    account_name_from_id_token(&token)
}

fn account_name_from_id_token(token: &str) -> Option<String> {
    let payload = token.split('.').nth(1)?;
    let decoded = URL_SAFE_NO_PAD.decode(payload).ok()?;
    let claims: IdTokenClaims = serde_json::from_slice(&decoded).ok()?;
    non_empty(claims.name).or_else(|| non_empty(claims.email))
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.and_then(|value| {
        let value = value.trim();
        (!value.is_empty()).then(|| value.to_owned())
    })
}

fn fetch_wham_reset_credits(
    agent: &ureq::Agent,
    credentials: &OAuthCredentials,
) -> Result<Option<RateLimitResetCreditsSummary>> {
    let mut request = agent
        .get(WHAM_RESET_CREDITS_URL)
        .set(
            "Authorization",
            &format!("Bearer {}", credentials.access_token),
        )
        .set("Accept", "application/json")
        .set(
            "User-Agent",
            &format!("Codex-Minibar/{}", env!("CARGO_PKG_VERSION")),
        );
    if let Some(account_id) = credentials.account_id.as_deref() {
        request = request.set("ChatGPT-Account-Id", account_id);
    }
    let body = request
        .call()
        .context("request Codex reset credits")?
        .into_string()
        .context("read Codex reset credits response")?;
    let value: Value = serde_json::from_str(&body).context("parse Codex reset credits response")?;
    Ok(parse_wham_reset_credits(Some(&value)))
}

pub fn parse_wham_usage(response: &Value, sampled_at: DateTime<Utc>) -> Result<RateLimits> {
    let rate_limit = response
        .get("rate_limit")
        .context("missing rate_limit in Codex OAuth usage response")?;
    let primary = parse_wham_window(rate_limit.get("primary_window"));
    let primary_window_is_unactivated = primary.looks_like_unactivated_five_hour(sampled_at);
    let account_name = response
        .get("email")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    Ok(RateLimits {
        primary,
        secondary: parse_wham_window(rate_limit.get("secondary_window")),
        primary_usage_amount: None,
        secondary_usage_amount: None,
        sampled_at,
        primary_window_is_unactivated,
        secondary_window_is_unactivated: false,
        account_name,
        login_expires_at: None,
        plan_type: response
            .get("plan_type")
            .and_then(Value::as_str)
            .map(str::to_owned),
        limit_name: None,
        secondary_limit_name: None,
        credits: parse_wham_credits(response.get("credits")),
        reset_credits: parse_wham_reset_credits(response.get("rate_limit_reset_credits")),
        cloud_session_credits: None,
        additional_limits: parse_wham_additional_limits(response.get("additional_rate_limits")),
        spending: None,
        openrouter_accounts: Default::default(),
        opencode_go_keys: Default::default(),
        quota_account: None,
        quota_history: Default::default(),
        legacy_accounts: Default::default(),
        usage: Default::default(),
    }
    .normalized(sampled_at))
}

fn parse_wham_window(value: Option<&Value>) -> LimitWindow {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return LimitWindow::default();
    };
    let used_percent = value
        .get("used_percent")
        .and_then(json_u64)
        .and_then(|value| u8::try_from(value.min(100)).ok());
    let resets_at = value
        .get("reset_at")
        .and_then(json_i64)
        .and_then(|timestamp| Utc.timestamp_opt(timestamp, 0).single());
    let duration_minutes = value
        .get("limit_window_seconds")
        .and_then(json_u64)
        .map(|seconds| (seconds / 60) as u32)
        .filter(|minutes| *minutes > 0);
    LimitWindow {
        used_percent,
        resets_at,
        duration_minutes,
    }
}

fn parse_wham_credits(value: Option<&Value>) -> Credits {
    Credits {
        has_credits: value
            .and_then(|v| v.get("has_credits"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        unlimited: value
            .and_then(|v| v.get("unlimited"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        balance: value.and_then(|v| v.get("balance")).and_then(|balance| {
            balance
                .as_str()
                .map(str::to_owned)
                .or_else(|| balance.as_f64().map(|value| value.to_string()))
                .or_else(|| balance.as_i64().map(|value| value.to_string()))
        }),
    }
}

fn parse_wham_reset_credits(value: Option<&Value>) -> Option<RateLimitResetCreditsSummary> {
    let value = value.filter(|value| !value.is_null())?;
    let available_count = value
        .get("available_count")
        .or_else(|| value.get("availableCount"))
        .and_then(json_u64)
        .and_then(|count| u32::try_from(count).ok())
        .unwrap_or(0);
    let credits = value
        .get("credits")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|credit| RateLimitResetCredit {
            reset_type: credit
                .get("reset_type")
                .or_else(|| credit.get("resetType"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            status: credit
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            granted_at: parse_flexible_timestamp(
                credit.get("granted_at").or_else(|| credit.get("grantedAt")),
            ),
            expires_at: parse_flexible_timestamp(
                credit.get("expires_at").or_else(|| credit.get("expiresAt")),
            ),
            title: credit
                .get("title")
                .and_then(Value::as_str)
                .map(str::to_owned),
            description: credit
                .get("description")
                .and_then(Value::as_str)
                .map(str::to_owned),
        })
        .collect();
    Some(RateLimitResetCreditsSummary {
        next_credit_id: None,
        available_count,
        credits,
    })
}

fn parse_wham_additional_limits(value: Option<&Value>) -> Vec<AdditionalLimit> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let id = entry
                .get("limit_name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())?
                .to_owned();
            let window = parse_wham_window(
                entry
                    .pointer("/rate_limit/primary_window")
                    .or_else(|| entry.get("primary_window")),
            );
            if window == LimitWindow::default() {
                return None;
            }
            Some(AdditionalLimit {
                title: additional_limit_title(&id),
                id,
                window,
            })
        })
        .collect()
}

fn additional_limit_title(id: &str) -> String {
    if id.eq_ignore_ascii_case(crate::quota::limits::GPT_RESERVE_LIMIT_ID) {
        crate::quota::limits::LUNA_RESERVE_TITLE.to_owned()
    } else {
        id.to_owned()
    }
}

fn json_u64(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_i64().and_then(|value| u64::try_from(value).ok()))
        .or_else(|| {
            value
                .as_f64()
                .and_then(|value| (value >= 0.0).then_some(value as u64))
        })
}

fn json_i64(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_u64().and_then(|value| i64::try_from(value).ok()))
        .or_else(|| value.as_f64().map(|value| value as i64))
}

fn parse_flexible_timestamp(value: Option<&Value>) -> Option<DateTime<Utc>> {
    let value = value?;
    if let Some(timestamp) = json_i64(value) {
        return Utc.timestamp_opt(timestamp, 0).single();
    }
    value
        .as_str()
        .and_then(|raw| DateTime::parse_from_rfc3339(raw).ok())
        .map(|parsed| parsed.with_timezone(&Utc))
}

fn send_request(stdin: &mut impl Write, id: u64, method: &str, params: Value) -> Result<()> {
    serde_json::to_writer(
        &mut *stdin,
        &json!({"id": id, "method": method, "params": params}),
    )?;
    stdin.write_all(b"\n")?;
    stdin.flush()?;
    Ok(())
}

fn send_notification(stdin: &mut impl Write, method: &str, params: Value) -> Result<()> {
    serde_json::to_writer(&mut *stdin, &json!({"method": method, "params": params}))?;
    stdin.write_all(b"\n")?;
    stdin.flush()?;
    Ok(())
}

fn enrich_with_stderr(error: anyhow::Error, mut stderr: impl std::io::Read) -> anyhow::Error {
    let mut message = String::new();
    let _ = stderr.read_to_string(&mut message);
    let message = message.trim();
    if message.is_empty() {
        error
    } else {
        error.context(format!("codex stderr: {message}"))
    }
}

fn wait_for_response(
    receiver: &mpsc::Receiver<String>,
    id: u64,
    timeout: StdDuration,
) -> Result<Value> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        let line = match receiver.recv_timeout(remaining) {
            Ok(line) => line,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                bail!("Codex app-server response timed out");
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                bail!("Codex app-server exited before responding");
            }
        };
        let value: Value =
            serde_json::from_str(&line).context("invalid JSON from Codex app-server")?;
        if value.get("id").and_then(Value::as_u64) == Some(id) {
            if let Some(error) = value.get("error") {
                bail!("Codex app-server error: {error}");
            }
            return Ok(value);
        }
    }
}

pub fn parse_rate_limits(
    response: &Value,
    sampled_at: chrono::DateTime<Utc>,
) -> Result<RateLimits> {
    let limits = response
        .pointer("/result/rateLimits")
        .context("missing result.rateLimits")?;
    let primary = parse_window(limits.get("primary"));
    // This only marks a single-response candidate. The scheduler compares two
    // or three neighboring responses before deciding whether the reset is
    // fixed (active) or follows each request by five hours (not activated).
    let primary_window_is_unactivated = primary.looks_like_unactivated_five_hour(sampled_at);
    Ok(RateLimits {
        primary,
        secondary: parse_window(limits.get("secondary")),
        primary_usage_amount: None,
        secondary_usage_amount: None,
        sampled_at,
        primary_window_is_unactivated,
        secondary_window_is_unactivated: false,
        account_name: None,
        login_expires_at: None,
        plan_type: limits
            .get("planType")
            .and_then(Value::as_str)
            .map(str::to_owned),
        limit_name: limits
            .get("limitName")
            .and_then(Value::as_str)
            .map(str::to_owned),
        secondary_limit_name: None,
        credits: parse_credits(limits.get("credits")),
        reset_credits: parse_reset_credits(response.pointer("/result/rateLimitResetCredits")),
        cloud_session_credits: None,
        additional_limits: Default::default(),
        spending: None,
        openrouter_accounts: Default::default(),
        opencode_go_keys: Default::default(),
        quota_account: None,
        quota_history: Default::default(),
        legacy_accounts: Default::default(),
        usage: Default::default(),
    }
    .normalized(sampled_at))
}

fn parse_window(value: Option<&Value>) -> LimitWindow {
    let used_percent = value
        .and_then(|v| v.get("usedPercent"))
        .and_then(Value::as_u64)
        .and_then(|value| u8::try_from(value.min(100)).ok());
    let resets_at = value
        .and_then(|v| v.get("resetsAt"))
        .and_then(Value::as_i64)
        .and_then(|timestamp| Utc.timestamp_opt(timestamp, 0).single());
    let duration_minutes = value
        .and_then(|v| v.get("windowDurationMins"))
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok());
    LimitWindow {
        used_percent,
        resets_at,
        duration_minutes,
    }
}

fn parse_credits(value: Option<&Value>) -> Credits {
    Credits {
        has_credits: value
            .and_then(|v| v.get("hasCredits"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        unlimited: value
            .and_then(|v| v.get("unlimited"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        balance: value
            .and_then(|v| v.get("balance"))
            .and_then(Value::as_str)
            .map(str::to_owned),
    }
}

fn parse_reset_credits(value: Option<&Value>) -> Option<RateLimitResetCreditsSummary> {
    let value = value?;
    let available_count = value
        .get("availableCount")
        .and_then(Value::as_u64)
        .and_then(|count| u32::try_from(count).ok())
        .unwrap_or(0);
    let credits = value
        .get("credits")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|credit| RateLimitResetCredit {
            reset_type: credit
                .get("resetType")
                .and_then(Value::as_str)
                .map(str::to_owned),
            status: credit
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            granted_at: parse_timestamp(credit.get("grantedAt")),
            expires_at: parse_timestamp(credit.get("expiresAt")),
            title: credit
                .get("title")
                .and_then(Value::as_str)
                .map(str::to_owned),
            description: credit
                .get("description")
                .and_then(Value::as_str)
                .map(str::to_owned),
        })
        .collect();
    Some(RateLimitResetCreditsSummary {
        next_credit_id: None,
        available_count,
        credits,
    })
}

fn parse_timestamp(value: Option<&Value>) -> Option<chrono::DateTime<Utc>> {
    value
        .and_then(Value::as_i64)
        .and_then(|timestamp| Utc.timestamp_opt(timestamp, 0).single())
}

fn activation_workspace_dir(home: Option<&Path>) -> Result<PathBuf> {
    let home = match home {
        Some(home) => home.to_path_buf(),
        None => BaseDirs::new()
            .context("resolve home directory")?
            .home_dir()
            .join(".codex"),
    };
    let dir = home.join("minibar-activation");
    fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    Ok(dir)
}

fn activation_args(workspace: &Path, legacy_effort: bool) -> Vec<String> {
    // Keep quota activation deterministic and cheap. Do not inherit the
    // user's interactive model or service tier from ~/.codex/config.toml.
    let mut args = vec![
        "exec".into(),
        ACTIVATION_PROMPT.into(),
        "--model".into(),
        ACTIVATION_MODEL.into(),
    ];
    if legacy_effort {
        args.extend(["--config".into(), "model_reasoning_effort=\"low\"".into()]);
    } else {
        args.extend(["--effort".into(), "low".into()]);
    }
    args.extend([
        "--config".into(),
        "mcp_servers={}".into(),
        "--config".into(),
        "notify=[]".into(),
        "--sandbox".into(),
        "read-only".into(),
        "--ignore-rules".into(),
        "--skip-git-repo-check".into(),
        "--color".into(),
        "never".into(),
        "--cd".into(),
        workspace.to_string_lossy().into_owned(),
        "--disable".into(),
        "plugins".into(),
        "--disable".into(),
        "apps".into(),
        "--disable".into(),
        "browser_use".into(),
        "--disable".into(),
        "in_app_browser".into(),
        "--disable".into(),
        "computer_use".into(),
        "--disable".into(),
        "image_generation".into(),
        "--disable".into(),
        "multi_agent".into(),
        "--disable".into(),
        "goals".into(),
        "--disable".into(),
        "workspace_dependencies".into(),
        "--disable".into(),
        "hooks".into(),
        "--disable".into(),
        "tool_suggest".into(),
    ]);
    args
}

fn spawn_codex(
    executable: &Path,
    args: &[&str],
    home: Option<&Path>,
    stderr: Stdio,
) -> Result<Child> {
    let prepared = crate::providers::codex::discovery::prepare(executable)?;
    // The lease covers the preparation-to-spawn gap. Windows protects the
    // executable mapping from deletion for the child's lifetime afterwards.
    let mut command = command_for_codex(&prepared.path, args, home);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(stderr);
    spawn_command(command).with_context(|| format!("launch {}", executable.display()))
}

fn command_for_codex(
    executable: &Path,
    args: impl IntoIterator<Item = impl AsRef<OsStr>>,
    home: Option<&Path>,
) -> Command {
    let mut command = crate::providers::support::cli_command(executable, args);
    if let Some(home) = home {
        command.env("CODEX_HOME", home);
        command.env_remove("OPENAI_API_KEY");
    }
    command
}

pub fn first_available(explicit: Option<&Path>) -> Result<PathBuf> {
    crate::providers::codex::discovery::discover(explicit)
        .into_iter()
        .next()
        .map(|candidate| candidate.path)
        .ok_or_else(|| anyhow!("Codex executable was not found"))
}

pub(crate) fn executable_for_instance(instance: &ProviderInstance) -> Result<PathBuf> {
    discovery::discover_with_app(
        instance.binary_path.as_deref(),
        instance.app_path.as_deref(),
    )
    .into_iter()
    .next()
    .map(|candidate| candidate.path)
    .ok_or_else(|| anyhow!("Codex executable was not found"))
}

pub(crate) static DRIVER: Driver = Driver {
    start: start_worker,
    detect,
    sources: Sources::APP_AND_CLI,
    copy: settings_copy,
    forget_secrets: None,
    consume_reset: Some(consume_reset),
};

fn start_worker(instance: &ProviderInstance, options: WorkerOptions) -> Result<WorkerHandle> {
    let executable = executable_for_instance(instance).unwrap_or_else(|_| PathBuf::from("codex"));
    crate::platform::logger::info(format!(
        "{} executable: {}",
        instance.provider_id().display_name(),
        executable.display()
    ));
    let client = CodexClient::for_instance(&executable, instance);
    let activator = CodexActivator::new(executable).with_home(instance.config_folder());
    Ok(crate::providers::worker::start_worker(
        client.clone(),
        client,
        Some(Box::new(activator)),
        options,
    ))
}

/// Filesystem-only, so detection never starts a provider process merely to
/// identify an installation.
fn detect(instance: &ProviderInstance) -> InstallStatus {
    let candidates = discovery::discover_with_app(
        instance.binary_path.as_deref(),
        instance.app_path.as_deref(),
    );
    let path = |desktop_app: bool| {
        candidates
            .iter()
            .find(|candidate| candidate.desktop_app == desktop_app)
            .map(|candidate| display_path(&candidate.path))
    };
    InstallStatus {
        app: path(true),
        cli: path(false),
        used: candidates.first().map(|candidate| {
            if candidate.desktop_app {
                InstallSource::App
            } else {
                InstallSource::Cli
            }
        }),
        ..InstallStatus::none(instance)
    }
}

fn settings_copy() -> SettingsCopy {
    SettingsCopy {
        app: crate::i18n::tr("codex-desktop-app"),
        cli: crate::i18n::tr("codex-cli"),
        folders: vec![FolderField::binary(
            crate::i18n::tr("codex-cli-folder"),
            crate::i18n::tr("folder-with-codex-exe-codex-cmd-or-codex-ps1-leave-empty-to-find"),
            r"C:\Users\you\AppData\Roaming\npm",
        )],
        config_env: "CODEX_HOME",
        ..SettingsCopy::new(crate::i18n::tr(
            "reads-the-signed-in-codex-cli-or-desktop-app",
        ))
    }
}

/// Codex picks the credit itself, so a requested grant is ignored.
fn consume_reset(instance: &ProviderInstance, _grant: Option<&str>) -> ResetResult {
    let executable = executable_for_instance(instance)?;
    let client = CodexClient::for_instance(executable, instance);
    let outcome = client.consume_reset()?;
    Ok((outcome, client.read_rate_limits()))
}

/// The app-server's `account/rateLimitResetCredit/consume` outcomes.
fn reset_outcome(value: &str) -> Result<Outcome> {
    Ok(match value {
        "reset" => Outcome::Reset,
        "nothingToReset" => Outcome::NothingToReset,
        "noCredit" => Outcome::NoCredit,
        "alreadyRedeemed" => Outcome::AlreadyRedeemed,
        _ => return Err(crate::quota::banked_reset::unconfirmed()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn app_server_timeout_stops_the_native_child_of_a_unix_shim() {
        use std::os::unix::fs::PermissionsExt;
        use std::time::Instant;
        let root = tempfile::tempdir().unwrap();
        let shim = root.path().join("codex");
        fs::write(
            &shim,
            "#!/bin/sh\n(sleep 1; echo survived > \"$0.survived\") &\nwait\n",
        )
        .unwrap();
        fs::set_permissions(&shim, fs::Permissions::from_mode(0o755)).unwrap();
        let client = CodexClient::new(&shim).with_timeout(StdDuration::from_millis(100));
        let started = Instant::now();
        assert!(client.read_rate_limits_via_app_server().is_err());
        assert!(started.elapsed() < StdDuration::from_secs(2));
        // The helper would write after the request timed out if only the shim
        // were killed. Its inherited stderr also must close immediately.
        thread::sleep(StdDuration::from_millis(1100));
        assert!(!shim.with_extension("survived").exists());
    }

    #[test]
    fn reset_outcomes_are_distinct_and_unknown_is_not_success() {
        for (value, outcome) in [
            ("reset", Outcome::Reset),
            ("nothingToReset", Outcome::NothingToReset),
            ("noCredit", Outcome::NoCredit),
            ("alreadyRedeemed", Outcome::AlreadyRedeemed),
        ] {
            assert_eq!(reset_outcome(value).unwrap(), outcome);
        }
        assert!(reset_outcome("unavailable").is_err());
        assert!(reset_outcome("").is_err());
    }

    #[test]
    fn cmd_shims_are_spawned_directly_without_a_shell_string() {
        let shim = Path::new(r"C:\Tools &b\codex.cmd");
        let command = command_for_codex(shim, ["--x&calc"], None);
        assert_eq!(command.get_program(), shim.as_os_str());
    }

    #[test]
    fn parses_present_and_missing_windows() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let value = json!({"id": 2, "result": {"rateLimits": {
            "primary": {"usedPercent": 27, "resetsAt": 1_700_003_600, "windowDurationMins": 300},
            "secondary": null
        }}});
        let parsed = parse_rate_limits(&value, now).unwrap();
        assert_eq!(parsed.primary.used_percent, Some(27));
        assert_eq!(parsed.primary.remaining_percent(), Some(73));
        assert_eq!(parsed.primary.duration_minutes, Some(300));
        assert_eq!(parsed.secondary, LimitWindow::default());
        assert!(!parsed.primary_window_is_unactivated);
        assert!(!parsed.five_hour_disabled());
    }

    #[test]
    fn remaps_weekly_primary_when_five_hour_is_gone() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let value = json!({"result": {"rateLimits": {
            "primary": {
                "usedPercent": 14,
                "resetsAt": 1_700_475_600,
                "windowDurationMins": 10080
            },
            "secondary": null
        }}});
        let parsed = parse_rate_limits(&value, now).unwrap();
        assert!(parsed.five_hour_disabled());
        assert_eq!(parsed.primary, LimitWindow::default());
        assert_eq!(parsed.secondary.used_percent, Some(14));
        assert_eq!(parsed.secondary.duration_minutes, Some(10_080));
        assert!(!parsed.primary_window_is_unactivated);
    }

    #[test]
    fn marks_codex_unactivated_five_hour_window() {
        let sampled_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let value = json!({"result": {"rateLimits": {
            "primary": {
                "usedPercent": 0,
                "resetsAt": sampled_at.timestamp() + 5 * 60 * 60,
                "windowDurationMins": 300
            },
            "secondary": {
                "usedPercent": 0,
                "resetsAt": sampled_at.timestamp() + 7 * 24 * 60 * 60,
                "windowDurationMins": 10080
            }
        }}});

        let parsed = parse_rate_limits(&value, sampled_at).unwrap();
        assert!(parsed.primary_window_is_unactivated);
        assert_eq!(parsed.primary.duration_minutes, Some(300));
        assert_eq!(parsed.secondary.duration_minutes, Some(10_080));
    }

    #[test]
    fn clamps_out_of_range_percentages() {
        let value = json!({"result": {"rateLimits": {"primary": {"usedPercent": 999}}}});
        let parsed = parse_rate_limits(&value, Utc::now()).unwrap();
        assert_eq!(parsed.primary.used_percent, Some(100));
    }

    #[test]
    fn account_name_prefers_name_and_falls_back_to_email() {
        let token = |claims: &str| {
            format!(
                "header.{}.signature",
                URL_SAFE_NO_PAD.encode(claims.as_bytes())
            )
        };

        assert_eq!(
            account_name_from_id_token(&token(
                r#"{"name":"Ada Lovelace","email":"ada@example.com"}"#
            )),
            Some("Ada Lovelace".into())
        );
        assert_eq!(
            account_name_from_id_token(&token(r#"{"name":"  ","email":"ada@example.com"}"#)),
            Some("ada@example.com".into())
        );
    }

    #[test]
    fn parses_banked_reset_credits_and_expiration() {
        let value = json!({"result": {
            "rateLimits": {"primary": null, "secondary": null},
            "rateLimitResetCredits": {
                "availableCount": 1,
                "credits": [{
                    "resetType": "codexRateLimits",
                    "status": "available",
                    "grantedAt": 1_783_965_251_i64,
                    "expiresAt": 1_786_557_251_i64,
                    "title": "Full reset",
                    "description": "One free rate limit reset."
                }]
            }
        }});

        let parsed = parse_rate_limits(&value, Utc::now()).unwrap();
        let summary = parsed.reset_credits.as_ref().unwrap();
        assert_eq!(summary.available_count, 1);
        assert_eq!(summary.credits[0].status, "available");
        assert_eq!(summary.credits[0].title.as_deref(), Some("Full reset"));
        assert_eq!(
            parsed.next_reset_credit_expiration(),
            Utc.timestamp_opt(1_786_557_251, 0).single()
        );
    }

    #[test]
    fn parses_wham_oauth_usage_windows_and_credits() {
        let sampled_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let value = json!({
            "email": "ada@example.com",
            "plan_type": "plus",
            "rate_limit": {
                "primary_window": {
                    "used_percent": 12,
                    "limit_window_seconds": 18_000,
                    "reset_at": 1_700_003_600
                },
                "secondary_window": {
                    "used_percent": 44,
                    "limit_window_seconds": 604_800,
                    "reset_at": 1_700_475_600
                }
            },
            "credits": {
                "has_credits": true,
                "unlimited": false,
                "balance": "12.5"
            },
            "rate_limit_reset_credits": {
                "available_count": 2
            },
            "additional_rate_limits": [{
                "limit_name": "gpt-reserve",
                "rate_limit": {
                    "primary_window": {
                        "used_percent": 0,
                        "limit_window_seconds": 604_800,
                        "reset_at": 1_700_604_800
                    }
                }
            }]
        });

        let parsed = parse_wham_usage(&value, sampled_at).unwrap();
        assert_eq!(parsed.account_name.as_deref(), Some("ada@example.com"));
        assert_eq!(parsed.plan_type.as_deref(), Some("plus"));
        assert_eq!(parsed.primary.used_percent, Some(12));
        assert_eq!(parsed.primary.duration_minutes, Some(300));
        assert_eq!(parsed.secondary.used_percent, Some(44));
        assert_eq!(parsed.secondary.duration_minutes, Some(10_080));
        assert!(parsed.credits.has_credits);
        assert_eq!(parsed.credits.balance.as_deref(), Some("12.5"));
        assert_eq!(parsed.reset_credits.as_ref().unwrap().available_count, 2);
        assert_eq!(parsed.additional_limits.len(), 1);
        assert_eq!(parsed.additional_limits[0].id, "gpt-reserve");
        assert_eq!(
            parsed.additional_limits[0].title,
            crate::quota::limits::LUNA_RESERVE_TITLE
        );
        assert_eq!(parsed.additional_limits[0].window.used_percent, Some(0));
    }

    #[test]
    fn parses_wham_reset_credit_iso_timestamps() {
        let value = json!({
            "available_count": 1,
            "credits": [{
                "reset_type": "codex_rate_limits",
                "status": "available",
                "granted_at": "2026-09-04T01:14:53.340415Z",
                "expires_at": "2026-10-04T01:14:53.340415Z",
                "title": "Full reset"
            }]
        });
        let summary = parse_wham_reset_credits(Some(&value)).unwrap();
        assert_eq!(summary.available_count, 1);
        assert_eq!(summary.credits[0].status, "available");
        assert_eq!(summary.credits[0].title.as_deref(), Some("Full reset"));
        assert!(summary.credits[0].expires_at.is_some());
    }

    #[test]
    fn activation_exec_persists_a_real_session_and_captures_the_reply() {
        let workspace = Path::new("minibar-activation");
        let args = activation_args(workspace, false);
        assert!(!args.contains(&"--output-last-message".into()));
        assert!(args.contains(&"--cd".into()));
        assert!(!args.iter().any(|arg| arg == "--ephemeral"));
        assert!(!args.iter().any(|arg| arg == "--ignore-user-config"));
        assert!(args.contains(&"--model".into()));
        assert!(args.contains(&ACTIVATION_MODEL.into()));
        assert!(args.windows(2).any(|pair| pair == ["--effort", "low"]));
        assert!(!args.iter().any(|arg| arg == "service_tier=\"priority\""));
        let legacy = activation_args(workspace, true);
        assert!(!legacy.contains(&"--effort".into()));
        assert!(legacy.contains(&"model_reasoning_effort=\"low\"".into()));
        assert!(!legacy.contains(&"--output-last-message".into()));
    }

    #[test]
    fn activation_uses_only_the_current_invocations_stdout() {
        let home = tempfile::tempdir().unwrap();
        let workspace = activation_workspace_dir(Some(home.path())).unwrap();
        let stale = workspace.join("last-message.txt");
        fs::write(&stale, "old answer").unwrap();
        // Simulate a pre-0.180 CLI that rejects --effort before starting a turn.
        #[cfg(windows)]
        let (shim, script) = (
            home.path().join("codex.cmd"),
            r#"@echo off
if "%~5"=="--effort" (
    echo error: unexpected argument '--effort' found 1>&2
    exit /b 2
)
if exist "%CODEX_HOME%\reply" echo a
exit /b 0
"#,
        );
        #[cfg(not(windows))]
        let (shim, script) = (
            home.path().join("codex"),
            r#"#!/bin/sh
if [ "$5" = "--effort" ]; then
    echo "error: unexpected argument '--effort' found" >&2
    exit 2
fi
if [ -f "$CODEX_HOME/reply" ]; then echo a; fi
"#,
        );
        fs::write(&shim, script).unwrap();
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&shim, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let activator = CodexActivator::new(shim).with_home(Some(home.path().to_owned()));
        let error = activator.activate_minimal().unwrap_err();
        assert_eq!(
            error.to_string(),
            "Codex activation produced no model output"
        );
        fs::write(home.path().join("reply"), "").unwrap();
        activator.activate_minimal().unwrap();
        assert_eq!(fs::read_to_string(stale).unwrap(), "old answer");
    }

    #[test]
    fn activation_diagnostic_skips_cli_noise_and_usage_hints() {
        let stderr = "Warning: deprecated option\nReading additional input from stdin.\nError: failed to open file\n\nUsage: codex exec\n";
        assert_eq!(
            activation_diagnostic(stderr),
            ": Error: failed to open file"
        );
        assert_eq!(activation_diagnostic("  \n"), "");
        assert_eq!(
            activation_diagnostic("setup\nlogin required\n"),
            ": login required"
        );
    }

    #[test]
    fn wham_null_windows_and_future_plan_do_not_invent_quota_or_credits() {
        let value = json!({
            "rate_limit": {"primary_window": null},
            "plan_type": "future-enterprise", "email": "  ada@example.com  ",
            "credits": null, "additional_rate_limits": null, "future": true
        });
        let parsed = parse_wham_usage(&value, Utc::now()).unwrap();
        assert_eq!(parsed.primary, LimitWindow::default());
        assert_eq!(parsed.secondary, LimitWindow::default());
        assert_eq!(parsed.plan_type.as_deref(), Some("future-enterprise"));
        assert_eq!(parsed.account_name.as_deref(), Some("ada@example.com"));
        assert!(!parsed.credits.has_credits);
        assert_eq!(parsed.credits.balance, None);
        assert!(parsed.additional_limits.is_empty());
        assert!(parse_wham_usage(&json!({}), Utc::now()).is_err());
    }

    #[test]
    fn reset_credit_future_status_and_bad_dates_remain_distinct_from_available() {
        let summary = parse_wham_reset_credits(Some(&json!({
            "credits": [
                {"status": "future-status", "expires_at": "2026-11-01T01:30:00-04:00"},
                {"status": null, "expires_at": "not-a-date", "granted_at": null}
            ]
        })))
        .unwrap();
        assert_eq!(summary.available_count, 0);
        assert_eq!(summary.credits[0].status, "future-status");
        assert_eq!(
            summary.credits[0].expires_at,
            Some("2026-11-01T05:30:00Z".parse().unwrap())
        );
        assert_eq!(summary.credits[1].expires_at, None);
        assert_eq!(summary.credits[1].granted_at, None);
    }
}
