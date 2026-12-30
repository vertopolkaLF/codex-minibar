pub mod desktop;

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use directories::BaseDirs;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{
    platform::secrets,
    providers::drivers::{
        Driver, FolderField, InstallSource, InstallStatus, ResetResult, SettingsCopy, Sources,
        display_path,
    },
    providers::instances::{ProviderId, ProviderInstance},
    providers::worker::{Activator, LimitProvider, UsageProvider, WorkerHandle, WorkerOptions},
    quota::banked_reset::Outcome,
    quota::limits::{
        AdditionalLimit, LimitWindow, RateLimitResetCredit, RateLimitResetCreditsSummary,
        RateLimits, SpendingSummary,
    },
    usage,
};

pub(crate) mod profile_oauth;

/// Removes leftovers of the former temporary sign-in folders.
pub fn cleanup_abandoned_logins() -> Result<()> {
    profile_oauth::cleanup_abandoned_logins()
}

/// `cedar_ember=1` asks the endpoint to include banked usage-limit resets,
/// the same query Claude Code's `/limit-reset` flow sends. `skip_spend=1`
/// drops the spend block, which nothing here reads.
const OAUTH_USAGE_URL: &str =
    "https://api.anthropic.com/api/oauth/usage?cedar_ember=1&skip_spend=1";
const OAUTH_PROFILE_URL: &str = "https://api.anthropic.com/api/oauth/profile";
const OAUTH_BETA: &str = "oauth-2025-04-20";
const WEB_ORGANIZATIONS_URL: &str = "https://claude.ai/api/organizations";
const WEB_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36";
const ADMIN_COST_REPORT_URL: &str = "https://api.anthropic.com/v1/organizations/cost_report";
const ADMIN_API_VERSION: &str = "2023-06-01";
const MANUAL_SECRET_PREFIX: &str = "claude-profile-";
const MANUAL_CREDENTIAL_HINT: &str = "Update this instance's credential in Settings > Providers.";
const FOLDER_SIGN_IN_HINT: &str = "Use Sign in for this instance in Settings > Providers.";
/// Shown wherever an extra account would otherwise fall back to the app's CLI.
pub const OTHER_ACCOUNT_NEEDS_CLI: &str = "claude-other-account-needs-cli";
/// How long a login whose renewal failed transiently waits before retrying.
const REFRESH_RETRY_INTERVAL: Duration = Duration::from_secs(5 * 60);
/// Claude Code's own OAuth client and token endpoint.
const OAUTH_TOKEN_URL: &str = "https://platform.claude.com/v1/oauth/token";
const OAUTH_CLIENT_ID: &str = "9d1c250a-e61b-44d9-88ed-5944d1962f5e";
const FALLBACK_CLAUDE_CODE_VERSION: &str = "2.1.280";
const PROFILE_REFRESH_INTERVAL: Duration = Duration::from_secs(30 * 60);
pub const ACTIVATION_MODEL: &str = "haiku";
pub const ACTIVATION_PROMPT: &str = "reply with letter a";

/// Resolves a Claude Code launcher without spawning it. An explicit folder is
/// searched first; legacy explicit file paths remain supported for upgrades.
pub fn first_available(explicit: Option<&Path>) -> Option<PathBuf> {
    desktop::bundled_cli().or_else(|| cli_available(explicit))
}

/// The Claude Code allowed to run for an account. Another account's folder
/// only ever gets the standalone CLI: the desktop app's bundled copy is a
/// different version that belongs to the app's own login.
pub fn executable_for(explicit: Option<&Path>, folder: Option<&Path>) -> Option<PathBuf> {
    if folder.is_some() {
        cli_available(explicit)
    } else {
        first_available(explicit)
    }
}

/// Finds only a standalone Claude Code CLI, excluding the launcher bundled by
/// Claude Desktop. Used by the UI to report both installations clearly.
pub fn cli_available(explicit: Option<&Path>) -> Option<PathBuf> {
    let search = crate::providers::support::CliSearch {
        names: if cfg!(windows) {
            &["claude.exe", "claude.cmd", "claude.ps1", "claude.bat"]
        } else {
            &["claude"]
        },
        known: Vec::new(),
        user_bins: true,
    };
    crate::providers::support::find_cli(explicit, &search)
        .into_iter()
        .find(|path| !is_bundled_launcher(path))
}

fn is_bundled_launcher(path: &Path) -> bool {
    let path = crate::providers::support::path_identity(path);
    path.file_name().is_some_and(|name| name == "claude.exe")
        && path.ancestors().skip(1).take(2).any(|folder| {
            folder
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|version| semver::Version::parse(version).is_ok())
                && folder
                    .parent()
                    .and_then(Path::file_name)
                    .is_some_and(|name| name == "claude-code")
        })
}

#[derive(Default)]
struct ClaudeWorkerActivator {
    app_path: Option<PathBuf>,
    binary_path: Option<PathBuf>,
    config_folder: Option<PathBuf>,
}

impl ClaudeWorkerActivator {
    // Desktop replaces versioned directories while the worker stays alive.
    fn executable(&self) -> Option<PathBuf> {
        if self.config_folder.is_some() {
            cli_available(self.binary_path.as_deref())
        } else {
            desktop::bundled_cli_at(self.app_path.as_deref())
                .or_else(|| cli_available(self.binary_path.as_deref()))
        }
    }
}

impl Activator for ClaudeWorkerActivator {
    fn activate(&mut self) -> Result<()> {
        let executable = self.executable().with_context(|| {
            if self.config_folder.is_some() {
                crate::i18n::english(OTHER_ACCOUNT_NEEDS_CLI).to_string()
            } else {
                "Claude activation requires the Claude Code CLI".to_owned()
            }
        })?;
        ClaudeActivator::new(Some(executable))
            .with_config_folder(self.config_folder.clone())
            .activate_minimal()
    }
}

/// Starts Claude Code's five-hour window with the smallest supported prompt.
pub struct ClaudeActivator {
    timeout: Duration,
    executable: Option<PathBuf>,
    /// The instance's `CLAUDE_CONFIG_DIR`; `None` uses this PC's login.
    config_folder: Option<PathBuf>,
}

impl ClaudeActivator {
    pub fn new(executable: Option<PathBuf>) -> Self {
        Self {
            timeout: Duration::from_secs(120),
            executable,
            config_folder: None,
        }
    }

    pub fn with_config_folder(mut self, folder: Option<PathBuf>) -> Self {
        self.config_folder = folder;
        self
    }

    pub fn activate_minimal(&self) -> Result<()> {
        let folder = self.config_folder.as_deref();
        let program = match self.executable.clone() {
            Some(executable) => executable,
            None if folder.is_some() => bail!(crate::i18n::english(OTHER_ACCOUNT_NEEDS_CLI)),
            None => {
                first_available(None).context("Claude activation requires the Claude Code CLI")?
            }
        };
        let mut command = activation_command_for(&program);
        scope_command(&mut command, folder);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = crate::providers::support::spawn_command(command)
            .inspect_err(|error| {
                crate::platform::logger::info(format!(
                    "Claude activation could not launch {}: {error}",
                    program.display()
                ));
            })
            .context("launch Claude activation through `claude`")?;
        let status = crate::providers::support::wait_with_timeout(&mut child, self.timeout)
            .context("wait for Claude activation")?
            .with_context(|| format!("Claude activation timed out after {:?}", self.timeout))?;
        anyhow::ensure!(status.success(), "Claude activation exited with {status}");
        Ok(())
    }
}

impl Default for ClaudeActivator {
    fn default() -> Self {
        Self::new(None)
    }
}

impl Activator for ClaudeActivator {
    fn activate(&mut self) -> Result<()> {
        self.activate_minimal()
    }
}

fn activation_command_for(program: &Path) -> Command {
    crate::providers::support::cli_command(
        program,
        [
            "-p",
            ACTIVATION_PROMPT,
            "--model",
            ACTIVATION_MODEL,
            "--effort=low",
        ],
    )
}

pub(crate) static DRIVER: Driver = Driver {
    start: start_worker,
    detect,
    sources: Sources::APP_AND_CLI,
    copy: settings_copy,
    forget_secrets: Some(forget_secrets),
    consume_reset: Some(consume_reset),
};

fn start_worker(instance: &ProviderInstance, options: WorkerOptions) -> Result<WorkerHandle> {
    let activator = ClaudeWorkerActivator {
        app_path: instance.app_path.clone(),
        binary_path: instance.binary_path.clone(),
        config_folder: instance.config_folder(),
    };
    let executable = activator.executable();
    crate::platform::logger::info(format!(
        "{} executable: {}",
        instance.provider_id().display_name(),
        executable
            .as_deref()
            .map_or("none".into(), |path| path.display().to_string())
    ));
    let client = ClaudeClient::for_instance(instance);
    Ok(crate::providers::worker::start_worker(
        client.clone(),
        client,
        Some(Box::new(activator)),
        options,
    ))
}

/// The desktop app counts too: it ships its own Claude Code and never writes
/// a credentials file. A signed-in folder alone is enough to read limits,
/// for portable/npm installs whose launcher is not on this process's PATH.
fn detect(instance: &ProviderInstance) -> InstallStatus {
    if instance.uses_manual_credential() {
        let saved = secrets::has_value(&manual_secret_name(&instance.id));
        return InstallStatus {
            app: saved.then(|| crate::i18n::tr("saved-credential").into()),
            used: saved.then_some(InstallSource::App),
            ..InstallStatus::none(instance)
        };
    }
    let folder = instance.config_folder();
    let app = desktop::installation_path(instance.app_path.as_deref());
    let cli = cli_available(instance.binary_path.as_deref());
    // Another account's folder never runs the app's bundled copy.
    let used = if app.is_some() && folder.is_none() {
        Some(InstallSource::App)
    } else {
        cli.as_ref().map(|_| InstallSource::Cli)
    };
    let credentials = match folder {
        Some(folder) => Some(folder.join(".credentials.json")),
        None => credentials_path(),
    };
    InstallStatus {
        app: app.as_deref().map(display_path),
        cli: cli.as_deref().map(display_path),
        used,
        signed_in: credentials.is_some_and(|path| path.is_file()),
        ..InstallStatus::none(instance)
    }
}

fn settings_copy() -> SettingsCopy {
    SettingsCopy {
        app: crate::i18n::tr("claude-desktop-app"),
        cli: crate::i18n::tr("claude-code-cli"),
        folders: vec![FolderField::binary(
            crate::i18n::tr("claude-code-cli-folder"),
            crate::i18n::tr(if cfg!(windows) {
                "folder-with-claude-exe-claude-cmd-or-claude-ps1-leave-empty-to-fi"
            } else {
                "linux-claude-folder-hint"
            }),
            if cfg!(windows) {
                r"C:\Users\you\AppData\Roaming\npm"
            } else {
                "/home/you/.local/bin"
            },
        )],
        config_env: "CLAUDE_CONFIG_DIR",
        manual_credential: true,
        config_folder_app_note: Some(crate::i18n::tr("claude-other-account-needs-cli")),
        ..SettingsCopy::new(crate::i18n::tr("reads-your-existing-claude-code-login"))
    }
}

fn forget_secrets(instance: &ProviderInstance) -> Result<()> {
    save_manual_credential(&instance.id, None)
}

fn consume_reset(instance: &ProviderInstance, grant: Option<&str>) -> ResetResult {
    let mut client = ClaudeClient::for_instance(instance);
    let outcome = client.consume_reset(grant)?;
    Ok((outcome, client.read_rate_limits()))
}

/// The grant to redeem from a freshly read inventory. A requested grant must
/// still be listed as available; otherwise nothing is spent, so a stale choice
/// can never fall through to a different grant. Without a request the server's
/// `next_grant_id` is used. Empty means no credit.
fn redeemable_grant(
    summary: Option<crate::quota::limits::RateLimitResetCreditsSummary>,
    requested: Option<&str>,
) -> String {
    let Some(summary) = summary else {
        return String::new();
    };
    match requested {
        Some(requested)
            if summary.credits.iter().any(|credit| {
                credit.status == "available" && credit.description.as_deref() == Some(requested)
            }) =>
        {
            requested.to_owned()
        }
        Some(_) => String::new(),
        None => summary.next_credit_id.unwrap_or_default(),
    }
}

/// The `reset_rate_limits` endpoint's outcomes.
fn reset_outcome(value: &str) -> Result<Outcome> {
    Ok(match value {
        "reset" => Outcome::Reset,
        "not_limited" => Outcome::NothingToReset,
        "ineligible" => Outcome::NoCredit,
        "already_used" => Outcome::AlreadyRedeemed,
        _ => return Err(crate::quota::banked_reset::unconfirmed()),
    })
}

pub fn save_manual_credential(instance_id: &str, value: Option<&str>) -> Result<()> {
    secrets::save(&manual_secret_name(instance_id), value)
}

pub(crate) fn load_manual_credential(instance_id: &str) -> Result<Option<String>> {
    secrets::load(&manual_secret_name(instance_id))
}

/// Saved accounts used this slot before instances; the name is unchanged so
/// migrated manual credentials keep working.
pub(crate) fn manual_secret_name(instance_id: &str) -> String {
    format!("{MANUAL_SECRET_PREFIX}{instance_id}")
}

/// Pasted credentials accepted by an instance whose Source is Manual. Admin
/// API keys are read for compatibility but not offered for new credentials.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ProfileCredentialMethod {
    #[default]
    BrowserSession,
    OAuthToken,
}

impl ProfileCredentialMethod {
    pub(crate) fn validate(self, raw: &str) -> Result<()> {
        match (self, Credential::parse(raw)?) {
            (Self::BrowserSession, Credential::Cookie(cookie)) => {
                anyhow::ensure!(
                    cookie.split(';').any(|part| part
                        .trim()
                        .strip_prefix("sessionKey=")
                        .is_some_and(|value| !value.trim().is_empty())),
                    "Paste the sessionKey value or a Cookie header containing sessionKey."
                );
                Ok(())
            }
            (Self::OAuthToken, Credential::OAuth(_)) => Ok(()),
            (_, Credential::AdminKey(_)) => bail!(
                "Admin API keys report API organization spending, not Claude subscription limits. Use a browser session or an OAuth token."
            ),
            (Self::BrowserSession, _) => {
                bail!("This is an OAuth token. Select the OAuth token tab.")
            }
            (Self::OAuthToken, _) => bail!(
                "Paste an OAuth access token starting with sk-ant-oat. For a sessionKey, select Browser session."
            ),
        }
    }
}

/// Checks a pasted credential with one live read before it is saved.
pub fn verify_credential(credential: &str) -> Result<()> {
    let mut client = ClaudeClient::new();
    let agent = client.agent();
    client.read_credential(&agent, credential).map(drop)
}

/// How a pasted credential is used. Like CodexBar, the kind is inferred from
/// the value's shape instead of asking the user to pick one.
#[derive(Debug, PartialEq, Eq)]
enum Credential {
    /// `sk-ant-admin…`: organization spend from the Admin API.
    AdminKey(String),
    /// `sk-ant-oat…`: the same OAuth usage endpoint as a signed-in folder.
    OAuth(String),
    /// A claude.ai `Cookie` header; a bare value is taken as the `sessionKey`.
    Cookie(String),
}

impl Credential {
    fn parse_saved(credential: &str) -> Result<Self> {
        // A sign-in session kept here by an interrupted migration still has
        // a usable access token until it expires.
        if credential.trim_start().starts_with('{') {
            let session: Value = serde_json::from_str(credential)
                .map_err(|_| anyhow::anyhow!("Saved Claude login is unreadable."))?;
            let token = session["accessToken"]
                .as_str()
                .context("Saved Claude login has no access token.")?
                .to_owned();
            return Ok(Self::OAuth(token));
        }
        Self::parse(credential)
    }
    fn parse(raw: &str) -> Result<Self> {
        let value = raw.trim();
        let lower = value.to_ascii_lowercase();
        if lower.starts_with("cookie:") {
            return Ok(Self::Cookie(value["cookie:".len()..].trim().to_owned()));
        }
        if value.contains('=') {
            return Ok(Self::Cookie(value.to_owned()));
        }
        let token = if lower.starts_with("bearer ") {
            value["bearer ".len()..].trim()
        } else {
            value
        };
        let lower = token.to_ascii_lowercase();
        if lower.starts_with("sk-ant-admin") {
            Ok(Self::AdminKey(token.to_owned()))
        } else if lower.starts_with("sk-ant-oat") {
            Ok(Self::OAuth(token.to_owned()))
        } else if lower.starts_with("sk-ant-api") {
            bail!(
                "Standard API keys cannot report Claude subscription limits. Paste a sessionKey or an OAuth access token."
            )
        } else if token.is_empty() {
            bail!("Paste a credential first.")
        } else {
            Ok(Self::Cookie(format!("sessionKey={token}")))
        }
    }
}

/// Where one Claude instance reads its login.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClaudeLogin {
    /// This PC's standard login: Claude Desktop's session or `~/.claude`.
    Ambient,
    /// An instance's own `CLAUDE_CONFIG_DIR`.
    Folder(PathBuf),
    /// A pasted credential in protected storage, keyed by instance id.
    Manual(String),
}

impl ClaudeLogin {
    pub fn for_instance(instance: &ProviderInstance) -> Self {
        if instance.uses_manual_credential() {
            return Self::Manual(instance.id.clone());
        }
        instance.config_folder().map_or(Self::Ambient, Self::Folder)
    }

    fn folder(&self) -> Option<&Path> {
        match self {
            Self::Folder(folder) => Some(folder),
            _ => None,
        }
    }
}

/// Reads one Claude instance's usage from Claude's OAuth usage endpoint, the
/// same one CodexBar queries. Folder logins stay in Claude's own
/// `.credentials.json`; Minibar only writes back a login it renewed itself.
#[derive(Clone)]
pub struct ClaudeClient {
    timeout: Duration,
    provider: ProviderId,
    login: ClaudeLogin,
    account_cache: ClaudeAccountCache,
    last_refresh: Option<RefreshAttempt>,
    rate_limited: bool,
    /// Reused across polls so each one does not build a new Schannel
    /// credential and TLS handshake.
    agent: OnceLock<ureq::Agent>,
}

/// The last renewal tried for one refresh token. A new token (another
/// renewal or a fresh sign-in) is always tried right away.
#[derive(Clone)]
struct RefreshAttempt {
    refresh_token: String,
    at: Instant,
    rejected: bool,
}

#[derive(Clone, Default)]
struct ClaudeAccountCache {
    credential_digest: Option<[u8; 32]>,
    account_name: Option<String>,
    plan_type: Option<String>,
    checked_at: Option<Instant>,
    reset_schedule: Vec<(String, Option<DateTime<Utc>>)>,
}

impl ClaudeAccountCache {
    /// Keep only a digest in memory; never persist or log the credential.
    fn select_credential(&mut self, access_token: &str) {
        let digest: [u8; 32] = Sha256::digest(access_token.as_bytes()).into();
        if self.credential_digest != Some(digest) {
            *self = Self {
                credential_digest: Some(digest),
                ..Self::default()
            };
        }
    }

    fn needs_refresh(&self, reset_schedule: &[(String, Option<DateTime<Utc>>)]) -> bool {
        self.checked_at
            .is_none_or(|checked_at| checked_at.elapsed() >= PROFILE_REFRESH_INTERVAL)
            || self.reset_schedule != reset_schedule
    }

    fn record(
        &mut self,
        account_name: Option<String>,
        plan_type: Option<String>,
        reset_schedule: Vec<(String, Option<DateTime<Utc>>)>,
    ) {
        self.account_name = account_name;
        self.plan_type = plan_type;
        self.checked_at = Some(Instant::now());
        self.reset_schedule = reset_schedule;
    }
}

impl ClaudeClient {
    pub fn new() -> Self {
        Self {
            timeout: Duration::from_secs(15),
            provider: ProviderId::primary(crate::providers::registry::ProviderKind::Claude),
            login: ClaudeLogin::Ambient,
            account_cache: ClaudeAccountCache::default(),
            last_refresh: None,
            rate_limited: false,
            agent: OnceLock::new(),
        }
    }

    pub fn for_instance(instance: &ProviderInstance) -> Self {
        Self {
            provider: instance.provider_id(),
            login: ClaudeLogin::for_instance(instance),
            ..Self::new()
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self.agent = OnceLock::new();
        self
    }

    pub(crate) fn consume_reset(&mut self, requested: Option<&str>) -> Result<Outcome> {
        let agent = self.agent();
        // Redeem with the very login whose quota the popup shows, so a reset
        // is never spent on behalf of a different account.
        let (scope, access_token, sign_in_hint, organization) = match self.login.clone() {
            ClaudeLogin::Folder(folder) => {
                let file = folder.join(".credentials.json");
                let credentials =
                    self.with_refresh(&agent, Some(&folder), || load_cli_credentials_at(&file))?;
                let organization = fs::read(folder.join(".claude.json"))
                    .ok()
                    .and_then(|config| serde_json::from_slice::<Value>(&config).ok())
                    .and_then(|config| {
                        config
                            .pointer("/oauthAccount/organizationUuid")
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                    });
                (
                    folder,
                    credentials.access_token,
                    FOLDER_SIGN_IN_HINT,
                    organization,
                )
            }
            // Claude Desktop's session when present, otherwise the CLI's: the
            // same choice `read_rate_limits` makes for this login.
            ClaudeLogin::Ambient => {
                let credentials = self.with_refresh(&agent, None, load_credentials)?;
                let hint = credentials.source.sign_in_hint();
                (
                    PathBuf::from("ambient"),
                    credentials.access_token,
                    hint,
                    None,
                )
            }
            ClaudeLogin::Manual(instance_id) => {
                let token = load_manual_credential(&instance_id)?
                    .as_deref()
                    .and_then(manual_oauth_token)
                    .with_context(|| crate::i18n::tr("reset-cli-login-required"))?;
                (
                    PathBuf::from("manual").join(&instance_id),
                    token,
                    MANUAL_CREDENTIAL_HINT,
                    None,
                )
            }
        };
        // Only CLI folders record the organization locally; every OAuth login
        // can look it up from its profile.
        let organization = match organization {
            Some(organization) => organization,
            None => fetch_profile(&agent, &access_token)?
                .organization_uuid
                .context("Claude account has no organization UUID")?,
        };
        anyhow::ensure!(
            !organization.is_empty()
                && organization
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-'),
            "Claude account has no organization UUID"
        );
        let limits = Self::oauth_usage(&agent, &access_token, sign_in_hint)?;
        let grant = redeemable_grant(limits.reset_credits, requested);
        let account = crate::quota::banked_reset::account_key("claude", &scope, &organization);
        crate::quota::banked_reset::redeem(account, grant, |key, grant| {
            if grant.is_empty() {
                return Ok(Outcome::NoCredit);
            }
            if grant.len() > 40
                || !grant
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
            {
                return Err(crate::quota::banked_reset::settled("reset-invalid-grant"));
            }
            claim_reset(
                agent.post(&format!(
                    "https://api.anthropic.com/api/organizations/{organization}/reset_rate_limits"
                )),
                &access_token,
                grant,
                key,
            )
        })
    }

    pub fn read_rate_limits(&mut self) -> Result<RateLimits> {
        self.read_current_limits().inspect_err(|error| {
            self.rate_limited |= crate::platform::net::is_rate_limited_error(error);
        })
    }

    fn read_current_limits(&mut self) -> Result<RateLimits> {
        let agent = self.agent();
        match self.login.clone() {
            ClaudeLogin::Ambient => {
                let credentials = self.with_refresh(&agent, None, load_credentials)?;
                let hint = credentials.source.sign_in_hint();
                // Both credential files record the plan next to the token, so
                // the common case needs no request at all to label it.
                let plan = plan_type_from_account_fields(
                    credentials.subscription_type,
                    credentials.rate_limit_tier,
                );
                // This account may be the desktop app's, which keeps itself
                // signed in, so it gets no expiry warning for now.
                self.read_oauth(&agent, &credentials.access_token, hint, plan)
            }
            ClaudeLogin::Folder(folder) => {
                let file = folder.join(".credentials.json");
                let credentials =
                    self.with_refresh(&agent, Some(&folder), || load_cli_credentials_at(&file))?;
                let plan = plan_type_from_account_fields(
                    credentials.subscription_type,
                    credentials.rate_limit_tier,
                );
                let mut limits =
                    self.read_oauth(&agent, &credentials.access_token, FOLDER_SIGN_IN_HINT, plan)?;
                limits.login_expires_at = credentials.login_expires_at;
                Ok(limits)
            }
            ClaudeLogin::Manual(instance_id) => {
                let credential = load_manual_credential(&instance_id)?.with_context(|| {
                    format!(
                        "This Claude instance has no saved credential. {MANUAL_CREDENTIAL_HINT}"
                    )
                })?;
                self.read_credential(&agent, &credential)
            }
        }
    }

    /// Reads a login; when it has expired, renews it with its refresh token
    /// the way Claude Code does, then reads it again. Renewing never contacts
    /// a model, so it can never start a session window.
    fn with_refresh(
        &mut self,
        agent: &ureq::Agent,
        folder: Option<&Path>,
        load: impl Fn() -> Result<Credentials>,
    ) -> Result<Credentials> {
        let credentials = load()?;
        if !credentials.is_expired() {
            return Ok(credentials);
        }
        let hint = if folder.is_some() {
            FOLDER_SIGN_IN_HINT
        } else {
            credentials.source.sign_in_hint()
        };
        let Some(refresh) = credentials.refresh else {
            bail!("Claude login has expired. {hint}")
        };
        if let Some(last) = self
            .last_refresh
            .as_ref()
            .filter(|last| last.refresh_token == refresh.refresh_token)
        {
            if last.rejected {
                bail!("Claude no longer accepts this login. {hint}")
            }
            if last.at.elapsed() < REFRESH_RETRY_INTERVAL {
                bail!("Claude login has expired and could not be renewed yet. {hint}")
            }
        }
        let outcome = refresh_cli_login(agent, &refresh);
        self.last_refresh = Some(RefreshAttempt {
            refresh_token: refresh.refresh_token,
            at: Instant::now(),
            rejected: matches!(outcome, Ok(Renewal::Rejected)),
        });
        match outcome {
            Ok(Renewal::Renewed) => {
                let refreshed = load()?;
                if !refreshed.is_expired() {
                    return Ok(refreshed);
                }
                bail!("Claude login has expired. {hint}")
            }
            Ok(Renewal::Rejected) => bail!("Claude no longer accepts this login. {hint}"),
            Err(error) => Err(error.context(format!("Claude login has expired. {hint}"))),
        }
    }

    fn read_credential(&mut self, agent: &ureq::Agent, credential: &str) -> Result<RateLimits> {
        match Credential::parse_saved(credential)? {
            Credential::OAuth(token) => {
                self.read_oauth(agent, &token, MANUAL_CREDENTIAL_HINT, None)
            }
            // Cloudflare challenges the Schannel handshake of the shared
            // agent, so claude.ai is read through ureq's default TLS backend.
            Credential::Cookie(cookie) => read_web_usage(
                &ureq::AgentBuilder::new().timeout(self.timeout).build(),
                &cookie,
            ),
            Credential::AdminKey(key) => read_admin_spending(agent, &key),
        }
    }

    fn agent(&self) -> ureq::Agent {
        self.agent
            .get_or_init(|| {
                crate::platform::net::native_tls_agent()
                    .timeout(self.timeout)
                    .build()
            })
            .clone()
    }

    fn oauth_usage(
        agent: &ureq::Agent,
        access_token: &str,
        sign_in_hint: &str,
    ) -> Result<RateLimits> {
        let body = send(
            agent
                .get(OAUTH_USAGE_URL)
                .set("Authorization", &format!("Bearer {access_token}"))
                .set("Accept", "application/json")
                .set("Content-Type", "application/json")
                .set("anthropic-beta", OAUTH_BETA)
                // Banked resets are only reported to the CLI surface; any other
                // User-Agent gets `cedar_ember.ineligible_reason = "surface"`.
                .set("User-Agent", &cli_user_agent()),
            "Claude OAuth usage request",
            sign_in_hint,
        )?;
        parse_usage_response(&body, Utc::now())
    }

    fn read_oauth(
        &mut self,
        agent: &ureq::Agent,
        access_token: &str,
        sign_in_hint: &str,
        local_plan_type: Option<String>,
    ) -> Result<RateLimits> {
        // Drop the old identity even when the new account's request fails.
        self.account_cache.select_credential(access_token);
        let mut limits = Self::oauth_usage(agent, access_token, sign_in_hint)?;
        let reset_schedule = reset_schedule(&limits);
        let cache = &mut self.account_cache;
        if cache.needs_refresh(&reset_schedule) {
            // Account metadata stays separate from quota reads. Cache it for
            // 30 minutes and refresh immediately when any reset changes. One
            // profile request covers both the name and the plan fallback.
            let profile = match fetch_profile(agent, access_token) {
                Ok(profile) => Some(profile),
                Err(error) if crate::platform::net::is_rate_limited_error(&error) => {
                    return Err(error);
                }
                Err(_) => None,
            };
            cache.record(
                profile
                    .as_ref()
                    .and_then(|profile| profile.account_name.clone()),
                profile.and_then(|profile| profile.plan_type),
                reset_schedule,
            );
        }
        // Newer usage responses omit organization_name, but older responses
        // still expose it. The cached profile is authoritative whenever it
        // provides an identity value.
        if let Some(account_name) = cache.account_name.clone() {
            limits.account_name = Some(account_name);
        }
        limits.plan_type = local_plan_type.or_else(|| cache.plan_type.clone());
        Ok(limits)
    }
}

/// Environment variables that would make Claude Code ignore the config
/// folder's login.
pub(crate) const AUTH_OVERRIDES: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_PROFILE",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN_FILE_DESCRIPTOR",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
    "CLAUDECODE",
];

/// Points a Claude Code command at one instance's login.
pub(crate) fn scope_command(command: &mut Command, folder: Option<&Path>) {
    if let Some(folder) = folder {
        command.env("CLAUDE_CONFIG_DIR", folder);
    } else {
        command.env_remove("CLAUDE_CONFIG_DIR");
    }
    for key in AUTH_OVERRIDES {
        command.env_remove(key);
    }
}

enum Renewal {
    /// The file now holds a live login, renewed here or by someone else.
    Renewed,
    /// Claude refused the refresh token; only a new sign-in helps.
    Rejected,
}

/// Every reader renews under this lock, so two instances sharing a file
/// never spend the same single-use refresh token twice.
static RENEWAL_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn oauth_refresh_token(file: &Value) -> Option<&str> {
    file["claudeAiOauth"]["refreshToken"]
        .as_str()
        .map(str::trim)
        .filter(|token| !token.is_empty())
}

fn read_credential_file(path: &Path) -> Result<Value> {
    let contents = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    serde_json::from_slice(&contents).with_context(|| format!("parse {}", path.display()))
}

fn renewal_expiry(now: i64, seconds: i64) -> Result<i64> {
    let expires_at = seconds
        .checked_mul(1000)
        .and_then(|millis| now.checked_add(millis))
        .filter(|_| seconds > 0)
        .filter(|millis| DateTime::<Utc>::from_timestamp_millis(*millis).is_some())
        .context("Claude login renewal returned an out-of-range expiry")?;
    Ok(expires_at)
}

/// `None` denotes a definitively rejected refresh token.
fn read_renewal_response(
    response: std::result::Result<ureq::Response, ureq::Error>,
) -> Result<Option<String>> {
    match response {
        Ok(response) => response
            .into_string()
            .context("read Claude login renewal response")
            .map(Some),
        Err(ureq::Error::Status(status @ (400 | 401), response)) => {
            let body = response.into_string().unwrap_or_default();
            if oauth_error_code(&body).as_deref() == Some("invalid_grant") {
                crate::platform::logger::info("Claude rejected a login renewal (invalid_grant)");
                return Ok(None);
            }
            bail!("Claude login renewal failed with HTTP {status}")
        }
        Err(ureq::Error::Status(429, _)) => Err(crate::platform::net::rate_limit_error(
            "Claude login renewal is rate limited; it will be retried",
        )),
        Err(ureq::Error::Status(status, _)) => {
            bail!("Claude login renewal failed with HTTP {status}")
        }
        Err(error) => Err(error).context("renew Claude login"),
    }
}

/// Renews a CLI login with its refresh token, exactly as Claude Code does,
/// and writes the new tokens back into the same file. Only an expired login
/// is renewed, and a running Claude Code renews ahead of expiry, so this
/// covers the gaps when Claude Code is not running.
///
/// Refresh tokens are single-use. The file is re-read before the request and
/// again before the write, so a renewal that Claude Code finished meanwhile
/// is kept rather than overwritten. Nothing is written on failure.
fn refresh_cli_login(agent: &ureq::Agent, refresh: &FileRefresh) -> Result<Renewal> {
    let _guard = RENEWAL_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let file = read_credential_file(&refresh.path)?;
    if oauth_refresh_token(&file) != Some(refresh.refresh_token.as_str()) {
        return Ok(Renewal::Renewed);
    }
    let scopes = file["claudeAiOauth"]["scopes"]
        .as_array()
        .map(|scopes| {
            scopes
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    let mut body = serde_json::json!({
        "grant_type": "refresh_token",
        "refresh_token": refresh.refresh_token,
        "client_id": OAUTH_CLIENT_ID,
    });
    if !scopes.is_empty() {
        body["scope"] = Value::String(scopes);
    }
    let Some(response) = read_renewal_response(
        agent
            .post(OAUTH_TOKEN_URL)
            .set("Content-Type", "application/json")
            .set("Accept", "application/json")
            .send_string(&body.to_string()),
    )?
    else {
        return Ok(Renewal::Rejected);
    };
    let renewed: TokenResponse =
        serde_json::from_str(&response).context("parse Claude login renewal response")?;
    anyhow::ensure!(
        !renewed.access_token.trim().is_empty(),
        "Claude login renewal returned no access token"
    );
    let now = Utc::now().timestamp_millis();
    let expires_at = renewal_expiry(now, renewed.expires_in)?;
    // The refresh-token deadline is optional metadata: an unusable value must
    // not discard an otherwise valid renewal.
    let refresh_expires_at = renewed
        .refresh_token_expires_in
        .and_then(|seconds| renewal_expiry(now, seconds).ok());
    let mut oauth = serde_json::Map::new();
    oauth.insert("accessToken".into(), renewed.access_token.into());
    if let Some(token) = renewed
        .refresh_token
        .filter(|token| !token.trim().is_empty())
    {
        oauth.insert("refreshToken".into(), token.into());
    }
    oauth.insert("expiresAt".into(), expires_at.into());
    if let Some(expires_at) = refresh_expires_at {
        oauth.insert("refreshTokenExpiresAt".into(), expires_at.into());
    }
    if let Some(scope) = renewed.scope.filter(|scope| !scope.trim().is_empty()) {
        oauth.insert(
            "scopes".into(),
            scope.split_whitespace().map(Value::from).collect(),
        );
    }
    write_credential_file(refresh, &oauth, |temp, path| {
        temp.persist(path).map(drop).map_err(|error| error.error)
    })?;
    Ok(Renewal::Renewed)
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: i64,
    refresh_token_expires_in: Option<i64>,
    scope: Option<String>,
}

/// OAuth errors are `{"error":"invalid_grant"}`; Anthropic's own errors nest
/// a `type` instead.
fn oauth_error_code(body: &str) -> Option<String> {
    let value: Value = serde_json::from_str(body).ok()?;
    let error = &value["error"];
    error
        .as_str()
        .or_else(|| error["type"].as_str())
        .map(str::to_ascii_lowercase)
}

/// Replaces the file in one step, so Claude Code never reads half a login.
/// A reader holding the file open can briefly block the swap on Windows.
fn write_credential_file(
    refresh: &FileRefresh,
    updates: &serde_json::Map<String, Value>,
    mut persist: impl FnMut(tempfile::NamedTempFile, &Path) -> std::io::Result<()>,
) -> Result<()> {
    let path = &refresh.path;
    use std::io::Write;
    let directory = path
        .parent()
        .context("Claude credentials have no parent folder")?;
    let mut last_error = None;
    for attempt in 0..5 {
        if attempt != 0 {
            thread::sleep(Duration::from_millis(100));
        }
        let mut file = read_credential_file(path)?;
        if oauth_refresh_token(&file) != Some(refresh.refresh_token.as_str()) {
            crate::platform::logger::info(
                "Claude Code renewed the login first; keeping its tokens",
            );
            return Ok(());
        }
        file["claudeAiOauth"]
            .as_object_mut()
            .context("Claude credentials lost their OAuth session")?
            .extend(updates.clone());
        let mut temp = tempfile::NamedTempFile::new_in(directory)
            .context("create temporary Claude credentials")?;
        temp.write_all(&serde_json::to_vec(&file)?)?;
        temp.as_file().sync_all()?;
        match persist(temp, path) {
            Ok(_) => return Ok(()),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.expect("at least one attempt"))
        .with_context(|| format!("write {}", path.display()))
}

/// Sends a Claude request and maps the failures every endpoint shares.
fn send(request: ureq::Request, what: &str, sign_in_hint: &str) -> Result<String> {
    match request.call() {
        Ok(response) => response.into_string().with_context(|| what.to_owned()),
        // claude.ai answers an expired session with 403, the API with 401.
        Err(ureq::Error::Status(401 | 403, _)) => {
            bail!("{what} was unauthorized. {sign_in_hint}")
        }
        Err(ureq::Error::Status(429, _)) => Err(crate::platform::net::rate_limit_error(
            "Claude usage endpoint is rate limited. Try again in a few minutes.",
        )),
        Err(ureq::Error::Status(status, _)) => bail!("{what} failed with HTTP {status}"),
        Err(error) => Err(error).with_context(|| what.to_owned()),
    }
}

#[derive(Deserialize)]
struct WebOrganization {
    uuid: String,
    name: Option<String>,
    #[serde(default)]
    capabilities: Vec<String>,
    rate_limit_tier: Option<String>,
    billing_type: Option<String>,
}

impl WebOrganization {
    /// The tier names Max and Team plans. A Pro plan only shows up as a
    /// capability or, like CodexBar infers it, as a Stripe-billed Claude tier.
    fn plan_type(&self) -> Option<String> {
        let tier = self.rate_limit_tier.clone().unwrap_or_default();
        let stripe_billed = self
            .billing_type
            .as_deref()
            .is_some_and(|billing| billing.contains("stripe"));
        plan_type_from_tier(Some(tier.clone()))
            .or_else(|| {
                self.capabilities
                    .iter()
                    .find_map(|capability| plan_type_from_tier(Some(capability.clone())))
            })
            .or_else(|| (stripe_billed && tier.contains("claude")).then(|| "pro".to_owned()))
    }
}

/// Reads subscription limits with a claude.ai session cookie. The web usage
/// endpoint returns the same window shape as the OAuth one.
fn read_web_usage(agent: &ureq::Agent, cookie: &str) -> Result<RateLimits> {
    let get = |url: &str| {
        send(
            agent
                .get(url)
                .set("Cookie", cookie)
                .set("Accept", "application/json")
                // Cloudflare challenges obvious non-browser clients before
                // they ever reach the API.
                .set("User-Agent", WEB_USER_AGENT),
            "Claude web usage request",
            MANUAL_CREDENTIAL_HINT,
        )
    };
    let organization = pick_organization(&get(WEB_ORGANIZATIONS_URL)?)?;
    let body = get(&format!(
        "{WEB_ORGANIZATIONS_URL}/{}/usage?cedar_ember=1",
        organization.uuid
    ))?;
    let mut limits = parse_usage_response(&body, Utc::now())?;
    limits.plan_type = organization.plan_type();
    limits.account_name = non_empty(organization.name);
    Ok(limits)
}

/// A login can belong to several organizations; subscription limits live on
/// the one with chat access, not on an API-only organization.
fn pick_organization(response: &str) -> Result<WebOrganization> {
    let mut organizations: Vec<WebOrganization> =
        serde_json::from_str(response).context("parse Claude organizations")?;
    anyhow::ensure!(
        !organizations.is_empty(),
        "Claude session has no organization"
    );
    let index = organizations
        .iter()
        .position(|organization| organization.capabilities.iter().any(|name| name == "chat"))
        .unwrap_or(0);
    Ok(organizations.swap_remove(index))
}

#[derive(Deserialize)]
struct CostReport {
    data: Vec<CostBucket>,
}

#[derive(Deserialize)]
struct CostBucket {
    results: Vec<CostResult>,
}

#[derive(Deserialize)]
struct CostResult {
    amount: String,
}

/// Admin API keys belong to an API organization, which has spend rather than
/// subscription windows. Reports the last 30 days of cost.
fn read_admin_spending(agent: &ureq::Agent, api_key: &str) -> Result<RateLimits> {
    let now = Utc::now();
    let starting_at = (now - chrono::Duration::days(30)).format("%Y-%m-%dT00:00:00Z");
    let body = send(
        agent
            .get(ADMIN_COST_REPORT_URL)
            .query("starting_at", &starting_at.to_string())
            .query("bucket_width", "1d")
            .query("limit", "31")
            .set("x-api-key", api_key)
            .set("anthropic-version", ADMIN_API_VERSION),
        "Claude Admin API cost report",
        MANUAL_CREDENTIAL_HINT,
    )?;
    parse_cost_report(&body, now)
}

fn parse_cost_report(response: &str, sampled_at: DateTime<Utc>) -> Result<RateLimits> {
    let report: CostReport =
        serde_json::from_str(response).context("parse Claude Admin API cost report")?;
    // `amount` is a decimal string in cents.
    let cents = report
        .data
        .iter()
        .flat_map(|bucket| &bucket.results)
        .filter_map(|result| result.amount.parse::<f64>().ok())
        .sum::<f64>();
    Ok(RateLimits {
        sampled_at,
        spending: Some(SpendingSummary {
            used_microusd: (cents * 10_000.0).round() as u64,
            ..SpendingSummary::default()
        }),
        ..RateLimits::default()
    })
}

impl Default for ClaudeClient {
    fn default() -> Self {
        Self::new()
    }
}

impl LimitProvider for ClaudeClient {
    fn take_rate_limit_response(&mut self) -> bool {
        std::mem::take(&mut self.rate_limited)
    }
    fn read_limits(&mut self) -> Result<RateLimits> {
        self.read_rate_limits()
    }
}

/// Claude Code's own User-Agent, versioned after the CLI bundled with Claude
/// Desktop when present so the server sees a current client.
fn cli_user_agent() -> String {
    cli_user_agent_for(desktop::bundled_cli().as_deref())
}

fn cli_user_agent_for(executable: Option<&Path>) -> String {
    // Desktop may nest the executable under a build hash, below the version.
    let version = executable
        .and_then(|path| {
            path.ancestors().skip(1).take(2).find_map(|parent| {
                parent
                    .file_name()?
                    .to_str()
                    .and_then(|name| semver::Version::parse(name).ok())
            })
        })
        .map(|version| version.to_string())
        .unwrap_or_else(|| FALLBACK_CLAUDE_CODE_VERSION.to_owned());
    format!("claude-cli/{version} (external, cli)")
}

fn reset_schedule(limits: &RateLimits) -> Vec<(String, Option<DateTime<Utc>>)> {
    let mut schedule = vec![
        ("primary".into(), limits.primary.resets_at),
        ("secondary".into(), limits.secondary.resets_at),
    ];
    schedule.extend(
        limits
            .additional_limits
            .iter()
            .map(|limit| (limit.id.clone(), limit.window.resets_at)),
    );
    schedule
}

impl UsageProvider for ClaudeClient {
    fn load_cached_usage_statistics(
        &mut self,
        history_days: u16,
    ) -> Result<usage::UsageStatistics> {
        usage::load_cached_claude_usage_statistics(self.provider, history_days)
    }

    fn refresh_usage_statistics(&mut self, history_days: u16) -> Result<usage::UsageStatistics> {
        if matches!(self.login, ClaudeLogin::Manual(_)) {
            return usage::load_cached_claude_usage_statistics(self.provider, history_days);
        }
        usage::refresh_claude_usage_statistics(self.provider, self.login.folder(), history_days)
    }
}

#[derive(Deserialize)]
struct CredentialFile {
    #[serde(rename = "claudeAiOauth")]
    oauth: Option<OAuthCredentials>,
}

#[derive(Deserialize)]
struct OAuthCredentials {
    #[serde(rename = "accessToken", default)]
    access_token: String,
    #[serde(rename = "refreshToken", default)]
    refresh_token: String,
    #[serde(rename = "expiresAt")]
    expires_at_millis: Option<i64>,
    #[serde(rename = "refreshTokenExpiresAt")]
    refresh_expires_at_millis: Option<i64>,
    #[serde(rename = "subscriptionType")]
    subscription_type: Option<String>,
    #[serde(rename = "rateLimitTier")]
    rate_limit_tier: Option<String>,
}

struct Credentials {
    access_token: String,
    expires_at: Option<DateTime<Utc>>,
    /// Both the CLI credentials file and the desktop token cache record the
    /// plan next to the token, so neither path needs a request to label it.
    subscription_type: Option<String>,
    rate_limit_tier: Option<String>,
    source: CredentialSource,
    /// The CLI file and refresh token that can renew this login directly.
    refresh: Option<FileRefresh>,
    /// When renewing stops working and a new sign-in is needed.
    login_expires_at: Option<DateTime<Utc>>,
}

struct FileRefresh {
    path: PathBuf,
    refresh_token: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CredentialSource {
    Cli,
    Desktop,
}

impl CredentialSource {
    /// How to get a fresh session back for this source.
    fn sign_in_hint(self) -> &'static str {
        match self {
            Self::Cli => "Run `claude` to sign in again.",
            Self::Desktop => "Open the Claude desktop app to sign in again.",
        }
    }
}

impl Credentials {
    /// Claude Code can leave an empty access token next to a live refresh
    /// token; that login needs a refresh just like an expired one.
    fn is_expired(&self) -> bool {
        self.access_token.is_empty()
            || self
                .expires_at
                .is_some_and(|expires_at| expires_at <= Utc::now())
    }
}

fn credentials_path() -> Option<PathBuf> {
    BaseDirs::new().map(|directories| {
        directories
            .home_dir()
            .join(".claude")
            .join(".credentials.json")
    })
}

/// Collects every local Claude session and prefers a live one. Both sources
/// yield byte-identical usage data, so ordering only decides whose expiry we
/// follow: the desktop app refreshes its token whenever it is open, while the
/// CLI refreshes only when `claude` runs, so the desktop session goes stale
/// less often. A stale session on either side never masks a live one.
///
/// When every session has expired the CLI one is returned, because only it
/// can be refreshed without opening an app; the caller reports expiry.
fn load_credentials() -> Result<Credentials> {
    let attempts = [load_desktop_credentials, load_cli_credentials];
    let mut errors = Vec::new();
    let mut expired = None;
    for attempt in attempts {
        match attempt() {
            Ok(credentials) if !credentials.is_expired() => return Ok(credentials),
            Ok(credentials) => expired = Some(credentials),
            Err(error) => errors.push(format!("{error:#}")),
        }
    }
    if let Some(credentials) = expired {
        return Ok(credentials);
    }
    bail!(
        "no Claude login found. Install Claude Code or the Claude desktop app and sign in first ({})",
        errors.join("; ")
    )
}

fn load_cli_credentials() -> Result<Credentials> {
    let path = credentials_path()
        .context("could not resolve the home directory for Claude credentials")?;
    load_cli_credentials_at(&path)
}

fn load_cli_credentials_at(path: &Path) -> Result<Credentials> {
    let path = path.to_path_buf();
    let contents = fs::read(&path).with_context(|| {
        format!(
            "read {} (install Claude Code and sign in first)",
            path.display()
        )
    })?;
    let file: CredentialFile =
        serde_json::from_slice(&contents).with_context(|| format!("parse {}", path.display()))?;
    let oauth = file.oauth.context(
        "Claude credentials do not contain a Claude OAuth session; run `claude` to sign in",
    )?;
    let access_token = oauth.access_token.trim().to_owned();
    let refresh_token = oauth.refresh_token.trim().to_owned();
    // An empty access token next to a refresh token is renewable.
    anyhow::ensure!(
        !access_token.is_empty() || !refresh_token.is_empty(),
        "Claude OAuth access token is empty"
    );
    let expires_at = oauth
        .expires_at_millis
        .and_then(DateTime::from_timestamp_millis);
    // Claude Code's own rule: an access token that outlives the refresh
    // token by more than three days means the deadline does not apply.
    let login_expires_at = oauth
        .refresh_expires_at_millis
        .and_then(DateTime::from_timestamp_millis)
        .filter(|login| {
            expires_at.is_none_or(|access| {
                access.signed_duration_since(*login) <= chrono::Duration::days(3)
            })
        });
    Ok(Credentials {
        access_token,
        expires_at,
        subscription_type: oauth.subscription_type,
        rate_limit_tier: oauth.rate_limit_tier,
        source: CredentialSource::Cli,
        refresh: (!refresh_token.is_empty()).then_some(FileRefresh {
            path,
            refresh_token,
        }),
        login_expires_at,
    })
}

/// The OAuth access token in a pasted credential, read the way
/// `read_credential` reads it. Cookies and Admin API keys have none.
fn manual_oauth_token(credential: &str) -> Option<String> {
    match Credential::parse_saved(credential).ok()? {
        Credential::OAuth(token) => Some(token),
        Credential::Cookie(_) | Credential::AdminKey(_) => None,
    }
}

fn load_desktop_credentials() -> Result<Credentials> {
    let session = desktop::load_session()?;
    Ok(Credentials {
        access_token: session.access_token,
        expires_at: session.expires_at,
        subscription_type: session.subscription_type,
        rate_limit_tier: session.rate_limit_tier,
        source: CredentialSource::Desktop,
        refresh: None,
        login_expires_at: None,
    })
}

#[derive(Deserialize)]
struct OAuthUsageResponse {
    five_hour: Option<OAuthUsageWindow>,
    seven_day: Option<OAuthUsageWindow>,
    organization_name: Option<String>,
    #[serde(default)]
    limits: Vec<OAuthLimitEntry>,
    /// Banked usage-limit resets. Kept out of `additional_windows` because it
    /// is not a quota window.
    cedar_ember: Option<OAuthBankedResets>,
    /// Claude regularly adds model- and feature-specific quota windows (for
    /// example `seven_day_fable`). Keep every window-shaped field instead of
    /// silently throwing newer limits away.
    #[serde(flatten)]
    additional_windows: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
struct OAuthProfileResponse {
    account: Option<OAuthProfileAccount>,
    organization: Option<OAuthProfileOrganization>,
}

#[derive(Deserialize)]
struct OAuthProfileAccount {
    full_name: Option<String>,
    display_name: Option<String>,
    email: Option<String>,
    has_claude_max: Option<bool>,
    has_claude_pro: Option<bool>,
}

#[derive(Deserialize)]
struct OAuthProfileOrganization {
    uuid: Option<String>,
    name: Option<String>,
    organization_type: Option<String>,
    seat_tier: Option<String>,
    rate_limit_tier: Option<String>,
}

#[derive(Deserialize)]
struct OAuthLimitEntry {
    kind: Option<String>,
    group: Option<String>,
    percent: Option<f64>,
    resets_at: Option<String>,
    scope: Option<OAuthLimitScope>,
}

#[derive(Deserialize)]
struct OAuthLimitScope {
    model: Option<OAuthLimitScopeModel>,
}

#[derive(Deserialize)]
struct OAuthLimitScopeModel {
    id: Option<String>,
    display_name: Option<String>,
}

fn is_final_client_error(status: u16) -> bool {
    (400..500).contains(&status) && status != 408
}

/// Kept separate so request headers, payload and outcome handling can be
/// checked against an isolated local HTTP peer without spending credits.
fn claim_reset(
    request: ureq::Request,
    access_token: &str,
    grant: &str,
    key: &str,
) -> Result<Outcome> {
    let response = request
        .set("Authorization", &format!("Bearer {}", access_token))
        .set("anthropic-beta", OAUTH_BETA)
        .set("User-Agent", &cli_user_agent())
        .set("Content-Type", "application/json")
        .send_string(
            &serde_json::json!({"program":"cedar_ember", "grant_id":grant, "request_id":key})
                .to_string(),
        );
    let response = match response {
        Err(ureq::Error::Status(401 | 403, _)) => {
            return Err(crate::quota::banked_reset::settled("reset-sign-in-again"));
        }
        Err(ureq::Error::Status(429, _)) => {
            return Err(crate::quota::banked_reset::settled("reset-rate-limited"));
        }
        // Definitive client rejections: the grant is dead, so retrying the same
        // key forever would trap the button. 408 and 5xx stay pending because
        // the server may still have applied the reset (idempotent retry).
        Err(ureq::Error::Status(status, _)) if is_final_client_error(status) => {
            return Err(crate::quota::banked_reset::settled("reset-invalid-grant"));
        }
        result => result.context(crate::i18n::tr("reset-unconfirmed"))?,
    };
    let value: Value = serde_json::from_str(&response.into_string()?)?;
    let outcome = value["result"].as_str().unwrap_or("");
    if outcome == "cooldown" {
        return Err(crate::quota::banked_reset::settled("reset-cooldown"));
    }
    reset_outcome(outcome)
}

#[derive(Deserialize)]
struct OAuthBankedResets {
    next_grant_id: Option<String>,
    #[serde(default)]
    eligible: bool,
    #[serde(default)]
    grants: Vec<OAuthResetGrant>,
}

#[derive(Deserialize)]
struct OAuthResetGrant {
    id: Option<String>,
    label: Option<String>,
    #[serde(default)]
    resets_left: u32,
    starts_at: Option<String>,
    ends_at: Option<String>,
    #[serde(default)]
    clears: Vec<String>,
    #[serde(default)]
    paused: bool,
    #[serde(default)]
    usable_now: bool,
}

#[derive(Clone, Deserialize)]
struct OAuthUsageWindow {
    utilization: Option<f64>,
    resets_at: Option<String>,
    #[serde(default, alias = "windowDurationMins", alias = "window_duration_mins")]
    duration_minutes: Option<u32>,
}

pub fn parse_usage_response(response: &str, sampled_at: DateTime<Utc>) -> Result<RateLimits> {
    let response: OAuthUsageResponse =
        serde_json::from_str(response).context("parse Claude OAuth usage")?;
    let primary = parse_window(response.five_hour, Some(5 * 60));
    let secondary = parse_window(response.seven_day, Some(7 * 24 * 60));
    let cloud_session_credits = response
        .additional_windows
        .get(crate::providers::registry::CLAUDE_CLOUD_SESSION_CREDITS_LIMIT_ID)
        .and_then(parse_cloud_session_credits);
    let mut additional_limits = response
        .additional_windows
        .into_iter()
        .filter_map(|(id, value)| {
            let window = serde_json::from_value::<OAuthUsageWindow>(value).ok()?;
            let mut window = parse_window(Some(window), inferred_duration_minutes(&id));
            if id == crate::providers::registry::CLAUDE_CLOUD_SESSION_CREDITS_LIMIT_ID
                && let Some(credits) = &cloud_session_credits
            {
                window.used_percent = Some(credits.used_percent());
                // Promotional credits expire; there is no recurring pace.
                window.duration_minutes = None;
            }
            (!window.is_empty()).then(|| AdditionalLimit {
                title: additional_limit_title(&id),
                id,
                window,
            })
        })
        .collect::<Vec<_>>();
    additional_limits.extend(scoped_weekly_limits(response.limits));
    additional_limits.sort_by(|left, right| left.id.cmp(&right.id));
    additional_limits.dedup_by(|left, right| left.id == right.id);
    anyhow::ensure!(
        !primary.is_empty() || !secondary.is_empty() || !additional_limits.is_empty(),
        "Claude OAuth response does not contain usage windows"
    );
    Ok(RateLimits {
        primary,
        secondary,
        additional_limits,
        cloud_session_credits,
        sampled_at,
        account_name: non_empty(response.organization_name),
        reset_credits: response
            .cedar_ember
            .and_then(|banked| banked_resets(banked, sampled_at)),
        // The OAuth usage payload does not contain a subscription tier. Do
        // not present the provider name as if it were a plan.
        plan_type: None,
        ..RateLimits::default()
    }
    .normalized(sampled_at))
}

/// Maps Claude's reset grants onto the shared banked-reset summary. Each grant
/// becomes one credit row; the count is the resets still left across grants
/// that have not expired. Paused grants still count, as they stay banked.
fn banked_resets(
    banked: OAuthBankedResets,
    now: DateTime<Utc>,
) -> Option<RateLimitResetCreditsSummary> {
    if !banked.eligible {
        return None;
    }
    let next_grant_id = banked.next_grant_id;
    let credits = banked
        .grants
        .into_iter()
        .filter(|grant| grant.resets_left > 0)
        .filter_map(|grant| {
            let expires_at = parse_timestamp(grant.ends_at.as_deref());
            if grant.ends_at.is_some() && expires_at.is_none() {
                return None;
            }
            if expires_at.is_some_and(|expires_at| expires_at <= now) {
                return None;
            }
            Some((
                grant.resets_left,
                RateLimitResetCredit {
                    reset_type: (!grant.clears.is_empty()).then(|| grant.clears.join(",")),
                    status: if grant.paused
                        || !grant.usable_now
                        || parse_timestamp(grant.starts_at.as_deref()).is_some_and(|at| at > now)
                    {
                        "paused"
                    } else {
                        "available"
                    }
                    .to_owned(),
                    granted_at: parse_timestamp(grant.starts_at.as_deref()),
                    expires_at,
                    title: non_empty(grant.label),
                    description: non_empty(grant.id),
                },
            ))
        })
        .collect::<Vec<_>>();
    Some(RateLimitResetCreditsSummary {
        next_credit_id: next_grant_id.filter(|id| {
            credits.iter().any(|(_, credit)| {
                credit.status == "available" && credit.description.as_ref() == Some(id)
            })
        }),
        available_count: credits.iter().map(|(count, _)| count).sum(),
        credits: credits.into_iter().map(|(_, credit)| credit).collect(),
    })
}

fn parse_timestamp(value: Option<&str>) -> Option<DateTime<Utc>> {
    value
        .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
        .map(|value| value.with_timezone(&Utc))
}

fn parse_cloud_session_credits(value: &Value) -> Option<crate::quota::limits::CloudSessionCredits> {
    let limit = value.get("limit_dollars")?.as_f64()?;
    if !limit.is_finite() || limit <= 0.0 {
        return None;
    }
    let amount = |key| -> Option<f64> {
        let amount = value.get(key)?.as_f64()?;
        (amount.is_finite() && (0.0..=limit).contains(&amount)).then_some(amount)
    };
    // Do not estimate dollars from rounded utilization or the subscription tier.
    let remaining =
        amount("remaining_dollars").or_else(|| amount("used_dollars").map(|used| limit - used))?;
    Some(crate::quota::limits::CloudSessionCredits {
        limit_dollars: limit,
        used_dollars: limit - remaining,
        remaining_dollars: remaining,
        locked: value
            .get("locked_reason")
            .and_then(Value::as_str)
            .is_some_and(|reason| !reason.trim().is_empty()),
    })
}

/// Identity and plan both come from the profile endpoint. The former
/// `account/settings` endpoint no longer reports `subscriptionType` or
/// `rateLimitTier` at all, so it is not consulted.
struct AccountProfile {
    account_name: Option<String>,
    plan_type: Option<String>,
    /// Needed to redeem banked resets for logins without a CLI `.claude.json`.
    organization_uuid: Option<String>,
}

fn fetch_profile(agent: &ureq::Agent, access_token: &str) -> Result<AccountProfile> {
    let response = agent
        .get(OAUTH_PROFILE_URL)
        .set("Authorization", &format!("Bearer {access_token}"))
        .set("Accept", "application/json")
        .set("anthropic-beta", OAUTH_BETA)
        .set(
            "User-Agent",
            &format!("claude-code/{FALLBACK_CLAUDE_CODE_VERSION}"),
        )
        .call()
        .context("request Claude OAuth profile")?;
    let body = response
        .into_string()
        .context("read Claude OAuth profile response")?;
    parse_profile(&body)
}

fn parse_profile(response: &str) -> Result<AccountProfile> {
    let profile: OAuthProfileResponse =
        serde_json::from_str(response).context("parse Claude OAuth profile")?;
    let (person_name, email, has_max, has_pro) =
        profile
            .account
            .map_or((None, None, false, false), |account| {
                (
                    non_empty(account.full_name).or_else(|| non_empty(account.display_name)),
                    non_empty(account.email),
                    account.has_claude_max.unwrap_or_default(),
                    account.has_claude_pro.unwrap_or_default(),
                )
            });
    let organization_uuid = profile
        .organization
        .as_ref()
        .and_then(|organization| non_empty(organization.uuid.clone()));
    let (organization_name, plan_type) =
        profile.organization.map_or((None, None), |organization| {
            (
                non_empty(organization.name),
                // A seat or organization type names the plan directly; the
                // rate-limit tier is the weakest signal and usually opaque
                // (`default_raven`), so it only fills a gap or adds the Max
                // multiplier to a matching plan.
                plan_type_from_account_fields(
                    plan_type_from_tier(organization.seat_tier)
                        .or_else(|| plan_type_from_tier(organization.organization_type)),
                    organization.rate_limit_tier,
                ),
            )
        });
    Ok(AccountProfile {
        account_name: person_name.or(organization_name).or(email),
        organization_uuid,
        plan_type: plan_type.or_else(|| {
            // Personal entitlement flags only matter when no organization
            // named a plan, so a team seat is not relabelled by them.
            has_max
                .then(|| "max".to_owned())
                .or_else(|| has_pro.then(|| "pro".to_owned()))
        }),
    })
}

/// Shared by both credential files, which report the same two fields.
fn plan_type_from_account_fields(
    subscription_type: Option<String>,
    rate_limit_tier: Option<String>,
) -> Option<String> {
    let from_tier = plan_type_from_tier(rate_limit_tier);
    match (non_empty(subscription_type), from_tier) {
        // The tier agrees with the subscription and adds the Max multiplier.
        (Some(subscription), Some(tier)) if tier.starts_with(&subscription) => Some(tier),
        (subscription, tier) => subscription.or(tier),
    }
}

/// Infers a visible subscription tier from an internal tier identifier such as
/// `team_standard` or `claude_team`. Only unambiguous identifiers count;
/// generic values like `default_raven` stay intentionally absent from the UI.
fn plan_type_from_tier(tier: Option<String>) -> Option<String> {
    non_empty(tier).and_then(|tier| {
        let tier = tier.to_ascii_lowercase();
        let parts = tier
            .split(|character: char| !character.is_alphanumeric())
            .collect::<Vec<_>>();
        let plan = ["enterprise", "team", "max", "pro"]
            .into_iter()
            .find(|plan| parts.contains(plan))?;
        // Max tiers carry their usage multiplier: `default_claude_max_20x`.
        let multiplier = parts
            .iter()
            .find(|part| plan == "max" && matches!(**part, "5x" | "20x"));
        Some(match multiplier {
            Some(multiplier) => format!("{plan} {multiplier}"),
            None => plan.to_owned(),
        })
    })
}

/// The OAuth endpoint's current shape puts promotional/model-only weekly
/// quotas in `limits[]`. A Fable limit, for example, is a `weekly_scoped`
/// entry with its visible name at `scope.model.display_name`.
fn scoped_weekly_limits(limits: Vec<OAuthLimitEntry>) -> Vec<AdditionalLimit> {
    limits
        .into_iter()
        .filter_map(|limit| {
            if limit.kind.as_deref() != Some("weekly_scoped")
                || limit.group.as_deref() != Some("weekly")
            {
                return None;
            }
            let model = limit.scope?.model?;
            let title = non_empty(model.display_name)?;
            if title.eq_ignore_ascii_case("all models") {
                return None;
            }
            let identity = non_empty(model.id).unwrap_or_else(|| title.clone());
            let identity_slug = limit_slug(&identity);
            if identity_slug == "all-models" || identity_slug.ends_with("-all-models") {
                return None;
            }
            if identity_slug.is_empty() {
                return None;
            }
            let id = format!("claude-weekly-scoped-{identity_slug}");
            let window = parse_window(
                Some(OAuthUsageWindow {
                    utilization: limit.percent,
                    resets_at: limit.resets_at,
                    duration_minutes: None,
                }),
                Some(7 * 24 * 60),
            );
            (!window.is_empty()).then(|| AdditionalLimit {
                id,
                title: format!("{title} only"),
                window,
            })
        })
        .collect()
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.and_then(|value| {
        let value = value.trim();
        (!value.is_empty()).then(|| value.to_owned())
    })
}

fn limit_slug(value: &str) -> String {
    let mut slug = String::new();
    let mut last_was_dash = false;
    for character in value.chars() {
        if character.is_alphanumeric() {
            slug.extend(character.to_lowercase());
            last_was_dash = false;
        } else if !last_was_dash {
            slug.push('-');
            last_was_dash = true;
        }
    }
    slug.trim_matches('-').to_owned()
}

fn parse_window(window: Option<OAuthUsageWindow>, duration_minutes: Option<u32>) -> LimitWindow {
    let Some(window) = window else {
        return LimitWindow::default();
    };
    LimitWindow {
        used_percent: window
            .utilization
            .filter(|value| value.is_finite())
            .map(|value| value.round().clamp(0.0, 100.0) as u8),
        resets_at: parse_timestamp(window.resets_at.as_deref()),
        duration_minutes: window.duration_minutes.or(duration_minutes),
    }
}

fn inferred_duration_minutes(id: &str) -> Option<u32> {
    match id {
        name if name.starts_with("five_hour") => Some(5 * 60),
        name if name.starts_with("seven_day") => Some(7 * 24 * 60),
        name if name.starts_with("monthly") => Some(30 * 24 * 60),
        _ => None,
    }
}

fn additional_limit_title(id: &str) -> String {
    if id == crate::providers::registry::CLAUDE_CLOUD_SESSION_CREDITS_LIMIT_ID {
        return "Cloud session credits".into();
    }
    let name = id
        .strip_prefix("seven_day_")
        .or_else(|| id.strip_prefix("five_hour_"))
        .or_else(|| id.strip_prefix("monthly_"))
        .unwrap_or(id);
    name.split('_')
        .filter(|part| !part.is_empty())
        .map(crate::format::sentence_case)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn unusable_unix_launchers_do_not_shadow_working_claude_installations() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let root = tempfile::tempdir().unwrap();
        let bad = root.path().join("bad");
        let good = root.path().join("good");
        let alias = root.path().join("alias");
        for directory in [&bad, &good, &alias] {
            fs::create_dir(directory).unwrap();
        }
        fs::write(bad.join("claude"), b"unfinished download").unwrap();
        let executable = good.join("claude");
        fs::write(&executable, b"fixture").unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
        let search = crate::providers::support::CliSearch {
            names: &["claude"],
            known: Vec::new(),
            user_bins: true,
        };
        let find_cli = |explicit: Option<&Path>, path: &[PathBuf], user: &[PathBuf]| {
            crate::providers::support::search_launchers(explicit, &search, path, user)
                .into_iter()
                .next()
        };
        let dirs = [bad.clone(), good.clone()];
        assert_eq!(find_cli(None, &dirs, &[]), Some(executable.clone()));
        assert_eq!(
            find_cli(Some(&bad), &[], std::slice::from_ref(&good)),
            Some(executable.clone())
        );
        assert_eq!(
            find_cli(Some(&bad.join("claude")), &dirs, &[]),
            Some(executable.clone())
        );
        symlink(&executable, alias.join("claude")).unwrap();
        assert_eq!(
            find_cli(Some(&alias), &dirs, &[]),
            Some(alias.join("claude"))
        );
    }

    #[test]
    fn reset_outcomes_are_distinct_and_unknown_is_not_success() {
        for (value, outcome) in [
            ("reset", Outcome::Reset),
            ("not_limited", Outcome::NothingToReset),
            ("ineligible", Outcome::NoCredit),
            ("already_used", Outcome::AlreadyRedeemed),
        ] {
            assert_eq!(reset_outcome(value).unwrap(), outcome);
        }
        assert!(reset_outcome("unavailable").is_err());
        assert!(reset_outcome("").is_err());
    }

    #[test]
    fn parses_oauth_session_and_weekly_windows() {
        let sampled_at = Utc.with_ymd_and_hms(2026, 7, 15, 12, 0, 0).unwrap();
        let limits = parse_usage_response(
            r#"{"five_hour":{"utilization":12.5,"resets_at":"2026-07-15T15:00:00.000Z"},"seven_day":{"utilization":30,"resets_at":"2026-07-21T00:00:00.000Z"}}"#,
            sampled_at,
        )
        .unwrap();
        assert_eq!(limits.primary.used_percent, Some(13));
        assert_eq!(limits.primary.duration_minutes, Some(300));
        assert_eq!(limits.secondary.used_percent, Some(30));
        assert_eq!(limits.secondary.duration_minutes, Some(10_080));
    }

    #[test]
    fn accepts_a_weekly_only_oauth_response() {
        let limits =
            parse_usage_response(r#"{"seven_day":{"utilization":42}}"#, Utc::now()).unwrap();
        assert!(limits.primary.is_empty());
        assert_eq!(limits.secondary.used_percent, Some(42));
    }

    #[test]
    fn profile_name_falls_back_to_organization_then_email() {
        let name = parse_profile(
            r#"{"account":{"full_name":"Ada Lovelace","email":"ada@example.com"},"organization":{"name":"Example Studio"}}"#,
        )
        .unwrap();
        assert_eq!(name.account_name.as_deref(), Some("Ada Lovelace"));

        let organization_name = parse_profile(
            r#"{"account":{"full_name":" ","email":"ada@example.com"},"organization":{"name":"Example Studio"}}"#,
        )
        .unwrap();
        assert_eq!(
            organization_name.account_name.as_deref(),
            Some("Example Studio")
        );

        let email =
            parse_profile(r#"{"account":{"email":"ada@example.com"},"organization":{}}"#).unwrap();
        assert_eq!(email.account_name.as_deref(), Some("ada@example.com"));
    }

    #[test]
    fn profile_plan_prefers_the_seat_tier_over_personal_entitlements() {
        // Shape observed live: a team seat whose rate-limit tier is opaque.
        let team = parse_profile(
            r#"{"account":{"full_name":"Ada","has_claude_max":false,"has_claude_pro":false},"organization":{"name":"Example","organization_type":"claude_team","seat_tier":"team_standard","rate_limit_tier":"default_raven"}}"#,
        )
        .unwrap();
        assert_eq!(team.plan_type.as_deref(), Some("team"));

        // A team seat is not relabelled by a personal Max entitlement.
        let both = parse_profile(
            r#"{"account":{"has_claude_max":true},"organization":{"seat_tier":"team_standard"}}"#,
        )
        .unwrap();
        assert_eq!(both.plan_type.as_deref(), Some("team"));

        let personal = parse_profile(
            r#"{"account":{"has_claude_max":true,"has_claude_pro":false},"organization":{"rate_limit_tier":"default_raven"}}"#,
        )
        .unwrap();
        assert_eq!(personal.plan_type.as_deref(), Some("max"));

        let pro =
            parse_profile(r#"{"account":{"has_claude_pro":true},"organization":{}}"#).unwrap();
        assert_eq!(pro.plan_type.as_deref(), Some("pro"));

        let unknown =
            parse_profile(r#"{"account":{},"organization":{"rate_limit_tier":"default"}}"#)
                .unwrap();
        assert_eq!(unknown.plan_type, None);
    }

    #[test]
    fn credential_files_prefer_the_explicit_subscription_type() {
        assert_eq!(
            plan_type_from_account_fields(
                Some("pro".into()),
                Some("default_claude_max_20x".into())
            )
            .as_deref(),
            Some("pro")
        );
        assert_eq!(
            plan_type_from_account_fields(None, Some("default_claude_max_20x".into())).as_deref(),
            Some("max 20x")
        );
        // A matching tier adds the multiplier to the explicit subscription.
        assert_eq!(
            plan_type_from_account_fields(Some("max".into()), Some("default_claude_max_5x".into()))
                .as_deref(),
            Some("max 5x")
        );
        assert_eq!(
            plan_type_from_account_fields(None, Some("default".into())),
            None
        );
        // The live value on a team account carries no usable tier keyword.
        assert_eq!(
            plan_type_from_account_fields(None, Some("default_raven".into())),
            None
        );
    }

    #[test]
    fn cli_credentials_carry_the_plan_alongside_the_token() {
        let file: CredentialFile = serde_json::from_str(
            r#"{"claudeAiOauth":{"accessToken":"token","expiresAt":1785183619245,"subscriptionType":"team","rateLimitTier":"default_raven"}}"#,
        )
        .unwrap();
        let oauth = file.oauth.unwrap();
        assert_eq!(oauth.subscription_type.as_deref(), Some("team"));
        assert_eq!(oauth.rate_limit_tier.as_deref(), Some("default_raven"));
    }

    #[test]
    fn empty_access_token_with_a_refresh_token_is_renewable() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(".credentials.json");
        fs::write(
            &path,
            r#"{"claudeAiOauth":{"accessToken":"","refreshToken":"r","expiresAt":4102444800000}}"#,
        )
        .unwrap();
        let credentials = load_cli_credentials_at(&path).unwrap();
        assert!(credentials.is_expired());
        assert_eq!(credentials.refresh.unwrap().refresh_token, "r");

        fs::write(
            &path,
            r#"{"claudeAiOauth":{"accessToken":"","refreshToken":""}}"#,
        )
        .unwrap();
        assert!(load_cli_credentials_at(&path).is_err());
    }

    #[test]
    fn renewal_rejects_unrepresentable_expiry() {
        for seconds in [i64::MAX, i64::MAX / 1000, -1, 0] {
            let response: TokenResponse = serde_json::from_value(serde_json::json!({
                "access_token": "token", "expires_in": seconds
            }))
            .unwrap();
            assert!(renewal_expiry(Utc::now().timestamp_millis(), response.expires_in).is_err());
        }
        assert_eq!(renewal_expiry(1000, 60).unwrap(), 61000);
    }

    #[test]
    fn cli_credentials_accept_refresh_deadline_near_datetime_maximum() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(".credentials.json");
        let max = DateTime::<Utc>::MAX_UTC.timestamp_millis();
        fs::write(
            &path,
            serde_json::json!({"claudeAiOauth": {
                "accessToken": "a", "expiresAt": max, "refreshTokenExpiresAt": max
            }})
            .to_string(),
        )
        .unwrap();
        assert!(
            load_cli_credentials_at(&path)
                .unwrap()
                .login_expires_at
                .is_some()
        );
    }

    #[test]
    fn login_deadline_follows_claude_codes_rule() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(".credentials.json");
        let day = 86_400_000_i64;
        let write = |access: i64, refresh: i64| {
            fs::write(
                &path,
                format!(
                    r#"{{"claudeAiOauth":{{"accessToken":"a","refreshToken":"r","expiresAt":{access},"refreshTokenExpiresAt":{refresh}}}}}"#
                ),
            )
            .unwrap();
        };
        let now = Utc::now().timestamp_millis();
        write(now + day / 3, now + 2 * day);
        assert_eq!(
            load_cli_credentials_at(&path).unwrap().login_expires_at,
            DateTime::from_timestamp_millis(now + 2 * day)
        );
        // An access token outliving the refresh token by over three days
        // means the deadline does not apply.
        write(now + 10 * day, now + 2 * day);
        assert_eq!(
            load_cli_credentials_at(&path).unwrap().login_expires_at,
            None
        );
    }

    #[test]
    fn renewal_errors_are_read_from_both_error_shapes() {
        assert_eq!(
            oauth_error_code(r#"{"error":"invalid_grant","error_description":"x"}"#).as_deref(),
            Some("invalid_grant")
        );
        assert_eq!(
            oauth_error_code(r#"{"error":{"type":"rate_limit_error"}}"#).as_deref(),
            Some("rate_limit_error")
        );
        assert_eq!(oauth_error_code("not json"), None);
    }

    #[test]
    fn credential_write_replaces_the_file_and_keeps_other_fields() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(".credentials.json");
        fs::write(
            &path,
            r#"{"other":1,"claudeAiOauth":{"accessToken":"old","refreshToken":"original"}}"#,
        )
        .unwrap();
        let refresh = FileRefresh {
            path: path.clone(),
            refresh_token: "original".into(),
        };
        let updates = serde_json::Map::from_iter([("accessToken".into(), "new".into())]);
        write_credential_file(&refresh, &updates, |temp, path| {
            temp.persist(path).map(drop).map_err(|error| error.error)
        })
        .unwrap();
        let written = read_credential_file(&path).unwrap();
        assert_eq!(written["claudeAiOauth"]["accessToken"], "new");
        assert_eq!(written["other"], 1);
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }
    #[test]
    fn credential_retry_does_not_overwrite_an_external_login() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("credentials.json");
        fs::write(&path, r#"{"claudeAiOauth":{"refreshToken":"original"}}"#).unwrap();
        let refresh = FileRefresh {
            path: path.clone(),
            refresh_token: "original".into(),
        };
        let mut attempts = 0;
        write_credential_file(&refresh, &serde_json::Map::new(), |_, path| {
            attempts += 1;
            fs::write(path, r#"{"claudeAiOauth":{"refreshToken":"external"}}"#)?;
            Err(std::io::ErrorKind::PermissionDenied.into())
        })
        .unwrap();
        assert_eq!(attempts, 1);
        assert_eq!(
            oauth_refresh_token(&read_credential_file(&path).unwrap()),
            Some("external")
        );
    }

    #[test]
    fn ambient_activation_clears_auth_and_profile_overrides() {
        let mut command = Command::new("claude");
        command.env("CLAUDE_CONFIG_DIR", "other");
        for key in AUTH_OVERRIDES {
            command.env(key, "other");
        }
        scope_command(&mut command, None);
        assert!(command.get_envs().all(|(_, value)| value.is_none()));
    }

    #[test]
    fn empty_weekly_entry_does_not_hide_its_populated_duplicate() {
        let raw = r#"{"limits":[
          {"kind":"weekly_scoped","group":"weekly","scope":{"model":{"id":"m","display_name":"Model"}}},
          {"kind":"weekly_scoped","group":"weekly","percent":42,"scope":{"model":{"id":"m","display_name":"Model"}}}
        ]}"#;
        let limits = parse_usage_response(raw, Utc::now()).unwrap();
        assert_eq!(limits.additional_limits[0].window.used_percent, Some(42));
    }

    #[test]
    fn activation_follows_desktop_updates_without_restarting_worker() {
        let root = tempfile::tempdir().unwrap();
        let activator = ClaudeWorkerActivator {
            app_path: Some(root.path().to_owned()),
            ..Default::default()
        };
        for version in ["99999.0.1", "99999.0.2"] {
            let exe = root
                .path()
                .join("claude-code")
                .join(version)
                .join("build/claude.exe");
            fs::create_dir_all(exe.parent().unwrap()).unwrap();
            fs::write(&exe, []).unwrap();
            assert_eq!(activator.executable().as_deref(), Some(exe.as_path()));
            assert!(is_bundled_launcher(&exe));
            fs::remove_file(exe).unwrap();
        }
    }

    #[test]
    fn other_accounts_never_resolve_the_desktop_bundled_cli() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(
            executable_for(None, Some(folder.path())),
            cli_available(None)
        );
    }

    #[test]
    fn account_cache_discards_identity_when_credentials_change() {
        let schedule = vec![("primary".into(), None)];
        let mut cache = ClaudeAccountCache::default();
        cache.select_credential("account-a-token");
        cache.record(
            Some("Account A".into()),
            Some("pro".into()),
            schedule.clone(),
        );
        cache.select_credential("account-a-token");
        assert!(!cache.needs_refresh(&schedule));
        assert_eq!(cache.account_name.as_deref(), Some("Account A"));

        cache.select_credential("account-b-token");
        assert!(cache.needs_refresh(&schedule));
        assert!(cache.account_name.is_none());
        assert!(cache.plan_type.is_none());
        cache.record(
            Some("Account B".into()),
            Some("max".into()),
            schedule.clone(),
        );
        assert!(!cache.needs_refresh(&schedule));
        assert_eq!(cache.account_name.as_deref(), Some("Account B"));
    }

    #[test]
    fn renewal_throttling_keeps_the_shared_worker_pause_signal() {
        let response = ureq::Response::new(429, "Too Many Requests", "").unwrap();
        let error = read_renewal_response(Err(ureq::Error::Status(429, response)))
            .unwrap_err()
            .context("Claude login has expired");
        assert!(crate::platform::net::is_rate_limited_error(&error));
    }

    #[test]
    fn account_cache_refreshes_after_30_minutes_or_a_reset_change() {
        let schedule = vec![("primary".into(), None), ("secondary".into(), None)];
        let mut cache = ClaudeAccountCache::default();
        assert!(cache.needs_refresh(&schedule));

        cache.record(
            Some("Ada Lovelace".into()),
            Some("pro".into()),
            schedule.clone(),
        );
        assert!(!cache.needs_refresh(&schedule));
        assert_eq!(cache.plan_type.as_deref(), Some("pro"));

        let changed_schedule = vec![
            ("primary".into(), None),
            ("secondary".into(), Some(Utc::now())),
        ];
        assert!(cache.needs_refresh(&changed_schedule));

        // Instant::now() - 30min panics on Windows when uptime is shorter
        // (GitHub Actions runners). Skip the elapsed path in that case; the
        // reset-schedule change above already covers needs_refresh == true.
        if let Some(stale) = Instant::now().checked_sub(PROFILE_REFRESH_INTERVAL) {
            cache.checked_at = Some(stale);
            assert!(cache.needs_refresh(&schedule));
        }
    }

    #[test]
    fn preserves_every_additional_claude_limit_including_fable() {
        let limits = parse_usage_response(
            r#"{"five_hour":{"utilization":12},"seven_day":{"utilization":30},"seven_day_opus":{"utilization":7},"limits":[{"kind":"weekly_scoped","group":"weekly","percent":42,"resets_at":"2026-07-21T00:00:00.000Z","scope":{"model":{"id":"claude/fable.5:promo","display_name":"Fable"}}},{"kind":"weekly_scoped","group":"weekly","percent":30,"scope":{"model":{"display_name":"All models"}}}],"organization_name":"example"}"#,
            Utc::now(),
        )
        .unwrap();

        assert_eq!(limits.additional_limits.len(), 2);
        assert_eq!(
            limits.additional_limits[0].id,
            "claude-weekly-scoped-claude-fable-5-promo"
        );
        assert_eq!(limits.additional_limits[0].title, "Fable only");
        assert_eq!(limits.additional_limits[0].window.used_percent, Some(42));
        assert_eq!(
            limits.additional_limits[0].window.duration_minutes,
            Some(10_080)
        );
        assert_eq!(limits.additional_limits[1].title, "Opus");
        assert_eq!(limits.account_name.as_deref(), Some("example"));
        assert_eq!(limits.plan_type, None);
    }

    #[test]
    fn parses_banked_resets_from_cedar_ember() {
        let sampled_at = Utc.with_ymd_and_hms(2026, 9, 22, 18, 0, 0).unwrap();
        let limits = parse_usage_response(
            r#"{"five_hour":{"utilization":1},"seven_day":{"utilization":60},"cedar_ember":{"eligible":true,"ineligible_reason":null,"at_limit":false,"exhausted":[],"grants":[{"id":"opus55-launch-team-20260921","label":"Claude Opus 5.5 launch: one usage-limit reset for Team members","resets_total":1,"resets_left":1,"starts_at":"2026-09-22T16:00:00+00:00","ends_at":"2026-10-22T16:00:00+00:00","clears":["five_hour","seven_day","seven_day_overage_included"],"paused":false,"usable_now":true,"use_requires_limit":false,"percent_used":{"five_hour":1,"seven_day":60},"blocking":[],"arm":null},{"id":"spent","resets_left":0,"ends_at":"2026-10-01T00:00:00Z"},{"id":"expired","resets_left":2,"ends_at":"2026-09-01T00:00:00Z"}],"next_grant_id":"opus55-launch-team-20260921","weekly_resets_at":"2026-09-25T14:00:00+00:00","cooldown_until":null}}"#,
            sampled_at,
        )
        .unwrap();

        assert!(limits.additional_limits.is_empty());
        assert_eq!(limits.available_reset_count(), 1);
        assert_eq!(
            limits.next_reset_credit_expiration(),
            Some(Utc.with_ymd_and_hms(2026, 10, 22, 16, 0, 0).unwrap())
        );
        let credit = &limits.reset_credits.as_ref().unwrap().credits[0];
        assert_eq!(
            credit.title.as_deref(),
            Some("Claude Opus 5.5 launch: one usage-limit reset for Team members")
        );
    }

    #[test]
    fn ineligible_surface_reports_no_banked_resets() {
        let limits = parse_usage_response(
            r#"{"five_hour":{"utilization":1},"cedar_ember":{"eligible":false,"ineligible_reason":"surface","grants":[]}}"#,
            Utc::now(),
        )
        .unwrap();
        assert!(limits.reset_credits.is_none());
        assert_eq!(limits.available_reset_count(), 0);
    }

    #[test]
    fn requested_reset_grant_must_still_be_available() {
        let now = Utc.with_ymd_and_hms(2026, 10, 10, 12, 0, 0).unwrap();
        let response = serde_json::json!({"five_hour":{"utilization":0},"cedar_ember":{"eligible":true,"next_grant_id":"full","grants":[
            {"id":"full","resets_left":1,"usable_now":true},
            {"id":"fable","resets_left":1,"usable_now":true,"clears":["seven_day_fable"]},
            {"id":"paused","resets_left":1,"paused":true,"usable_now":true}
        ]}});
        let limits = parse_usage_response(&response.to_string(), now).unwrap();
        for (requested, grant) in [
            (None, "full"),
            (Some("fable"), "fable"),
            (Some("full"), "full"),
            (Some("paused"), ""),
            (Some("gone"), ""),
        ] {
            assert_eq!(
                redeemable_grant(limits.reset_credits.clone(), requested),
                grant,
                "{requested:?}"
            );
        }
    }

    #[test]
    fn reset_redemption_uses_only_server_selected_usable_grant() {
        let now = Utc.with_ymd_and_hms(2026, 10, 10, 12, 0, 0).unwrap();
        for (next, selected) in [
            ("ready", Some("ready")),
            ("paused", None),
            ("unusable", None),
            ("expired", None),
            ("invalid-date", None),
            ("future", None),
            ("spent", None),
            ("missing", None),
        ] {
            let response = serde_json::json!({"five_hour":{"utilization":0},"cedar_ember":{"eligible":true,"next_grant_id":next,"grants":[
                {"id":"ready","resets_left":2,"usable_now":true},
                {"id":"paused","resets_left":1,"paused":true,"usable_now":true},
                {"id":"unusable","resets_left":1,"usable_now":false},
                {"id":"expired","resets_left":1,"usable_now":true,"ends_at":"2026-10-09T00:00:00Z"},
                {"id":"invalid-date","resets_left":1,"usable_now":true,"ends_at":"2026-02-30T00:00:00Z"},
                {"id":"future","resets_left":1,"usable_now":true,"starts_at":"2026-10-11T00:00:00Z"},
                {"id":"spent","resets_left":0,"usable_now":true}
            ]}});
            let limits = parse_usage_response(&response.to_string(), now).unwrap();
            assert_eq!(
                limits.reset_credits.unwrap().next_credit_id.as_deref(),
                selected,
                "{next}"
            );
        }
    }

    #[test]
    fn reset_claim_sends_cli_headers_and_idempotent_payload() {
        let (base, peer) =
            crate::providers::support::mock_api(vec![(200, serde_json::json!({"result":"reset"}))]);
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(5))
            .build();
        let result = claim_reset(
            agent.post(&format!(
                "{base}/api/organizations/test-org/reset_rate_limits"
            )),
            "fake-token",
            "test-grant",
            "stable-request",
        )
        .unwrap();
        assert_eq!(result, Outcome::Reset);
        let (headers, body) = peer.join().unwrap().pop().unwrap();
        let headers = headers.to_ascii_lowercase();
        assert!(headers.starts_with("post /api/organizations/test-org/reset_rate_limits "));
        assert!(headers.contains("authorization: bearer fake-token"));
        assert!(headers.contains("anthropic-beta: oauth-2025-04-20"));
        assert!(headers.contains("user-agent: claude-cli/"));
        assert_eq!(
            body,
            serde_json::json!({"program":"cedar_ember","grant_id":"test-grant","request_id":"stable-request"})
        );
    }

    #[test]
    fn reset_client_errors_are_final_but_timeouts_and_server_errors_stay_pending() {
        for status in [400, 404, 409, 410, 422] {
            assert!(is_final_client_error(status), "{status}");
        }
        for status in [200, 408, 500, 502, 503] {
            assert!(!is_final_client_error(status), "{status}");
        }
    }

    #[test]
    fn reset_inventory_user_agent_uses_version_not_desktop_build_hash() {
        for path in [
            "Claude/claude-code/2.1.286/claude.exe",
            "Claude/claude-code/2.1.286/635c1867224a/claude.exe",
        ] {
            assert_eq!(
                cli_user_agent_for(Some(Path::new(path))),
                "claude-cli/2.1.286 (external, cli)"
            );
        }
        assert_eq!(
            cli_user_agent_for(None),
            format!("claude-cli/{FALLBACK_CLAUDE_CODE_VERSION} (external, cli)")
        );
    }

    #[test]
    fn cloud_credits_preserve_exact_dollars_and_override_rounded_percentage() {
        let limits = parse_usage_response(r#"{"five_hour":{"utilization":100},"iguana_necktie":{"utilization":0,"limit_dollars":100,"used_dollars":0,"remaining_dollars":99,"resets_at":"2026-11-05T07:59:00Z"}}"#, Utc::now()).unwrap();
        let credits = limits.cloud_session_credits.unwrap();
        assert_eq!(credits.remaining_dollars, 99.0);
        assert_eq!(credits.used_dollars, 1.0);
        assert_eq!(limits.additional_limits[0].title, "Cloud session credits");
        assert_eq!(limits.additional_limits[0].window.used_percent, Some(1));
        assert_eq!(limits.additional_limits[0].window.duration_minutes, None);
        let restored: RateLimits = serde_json::from_str(
            &serde_json::to_string(&RateLimits {
                cloud_session_credits: Some(credits.clone()),
                ..Default::default()
            })
            .unwrap(),
        )
        .unwrap();
        assert_eq!(restored.cloud_session_credits, Some(credits));
    }

    #[test]
    fn cloud_credit_dollars_are_not_invented_from_utilization() {
        let limits = parse_usage_response(r#"{"five_hour":{"utilization":12},"iguana_necktie":{"utilization":25,"resets_at":"2026-11-05T07:59:00Z"}}"#, Utc::now()).unwrap();
        assert!(limits.cloud_session_credits.is_none());
        assert_eq!(limits.additional_limits[0].window.used_percent, Some(25));
        assert!(
            parse_cloud_session_credits(
                &serde_json::json!({"limit_dollars":100,"remaining_dollars":101})
            )
            .is_none()
        );
        let derived = parse_cloud_session_credits(
            &serde_json::json!({"limit_dollars":100,"used_dollars":25,"locked_reason":"locked"}),
        )
        .unwrap();
        assert_eq!(derived.remaining_dollars, 75.0);
        assert!(derived.locked);
    }

    #[test]
    fn activation_uses_the_minimal_haiku_command() {
        let command = activation_command_for(Path::new("claude"));
        assert_eq!(command.get_program().to_string_lossy(), "claude");
        assert_eq!(
            command
                .get_args()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            [
                "-p",
                "reply with letter a",
                "--model",
                "haiku",
                "--effort=low",
            ]
        );
    }

    #[test]
    fn pasted_credentials_are_routed_by_their_shape() {
        let parse = |raw| Credential::parse(raw).unwrap();
        assert_eq!(
            parse(" Bearer sk-ant-admin01-x "),
            Credential::AdminKey("sk-ant-admin01-x".into())
        );
        assert_eq!(
            parse("sk-ant-oat01-x"),
            Credential::OAuth("sk-ant-oat01-x".into())
        );
        // A bare value is a sessionKey; anything cookie-shaped is sent as is.
        assert_eq!(
            parse("sk-ant-sid01-x"),
            Credential::Cookie("sessionKey=sk-ant-sid01-x".into())
        );
        assert_eq!(
            parse("Cookie: sessionKey=abc; other=1"),
            Credential::Cookie("sessionKey=abc; other=1".into())
        );
        // A standard API key would otherwise be sent to claude.ai as a cookie.
        assert!(Credential::parse("sk-ant-api03-x").is_err());
        assert!(Credential::parse("  ").is_err());
    }

    #[test]
    fn subscription_setup_validates_the_selected_method_before_fetching() {
        use ProfileCredentialMethod::{BrowserSession, OAuthToken};
        assert!(BrowserSession.validate("sk-ant-sid01-fixture").is_ok());
        assert!(
            BrowserSession
                .validate("Cookie: other=1; sessionKey=fixture")
                .is_ok()
        );
        assert!(OAuthToken.validate("Bearer sk-ant-oat01-fixture").is_ok());
        assert!(BrowserSession.validate("sk-ant-oat01-fixture").is_err());
        assert!(OAuthToken.validate("sessionKey=fixture").is_err());
        assert!(BrowserSession.validate("other=1").is_err());
        assert!(BrowserSession.validate("sessionKey=").is_err());
        for method in [BrowserSession, OAuthToken] {
            assert!(method.validate("sk-ant-admin01-fixture").is_err());
            assert!(method.validate("sk-ant-api03-fixture").is_err());
            assert!(method.validate(" ").is_err());
        }
    }

    #[test]
    fn web_usage_reads_the_organization_with_chat_access() {
        let organization = pick_organization(
            r#"[{"uuid":"api","name":"API","capabilities":["api"]},{"uuid":"chat","name":"Team","capabilities":["chat","claude_max"]}]"#,
        )
        .unwrap();
        assert_eq!(organization.uuid, "chat");
        assert!(pick_organization("[]").is_err());

        let plan = |json: &str| pick_organization(json).unwrap().plan_type();
        assert_eq!(
            plan(r#"[{"uuid":"a","rate_limit_tier":"default_claude_max_5x"}]"#).as_deref(),
            Some("max 5x")
        );
        assert_eq!(
            plan(r#"[{"uuid":"a","rate_limit_tier":"default_claude_ai","capabilities":["chat","claude_pro"]}]"#)
                .as_deref(),
            Some("pro")
        );
        assert_eq!(
            plan(r#"[{"uuid":"a","rate_limit_tier":"default_claude_ai","billing_type":"stripe_subscription"}]"#)
                .as_deref(),
            Some("pro")
        );
        assert_eq!(
            plan(r#"[{"uuid":"a","rate_limit_tier":"default_claude_ai"}]"#),
            None
        );
    }

    #[test]
    fn admin_cost_report_sums_cents_into_spending() {
        let limits = parse_cost_report(
            r#"{"data":[{"results":[{"amount":"123.45"},{"amount":"0.55"}]},{"results":[{"amount":"76"}]}],"has_more":false}"#,
            Utc::now(),
        )
        .unwrap();
        assert_eq!(limits.spending.unwrap().used_microusd, 2_000_000);
    }

    #[test]
    fn oauth_future_windows_preserve_offsets_without_inventing_missing_usage() {
        let limits = parse_usage_response(
            r#"{
            "five_hour": null,
            "seven_day": {"utilization": 120.4, "resets_at": "2026-11-01T01:30:00-04:00"},
            "seven_day_future_model": {"utilization": 12.6, "resets_at": "invalid"},
            "future_metadata": {"status": "unknown"},
            "future_null": null
        }"#,
            Utc::now(),
        )
        .unwrap();
        assert_eq!(limits.primary, LimitWindow::default());
        assert_eq!(limits.secondary.used_percent, Some(100));
        assert_eq!(
            limits.secondary.resets_at,
            Some("2026-11-01T05:30:00Z".parse().unwrap())
        );
        assert_eq!(limits.additional_limits.len(), 1);
        assert_eq!(limits.additional_limits[0].id, "seven_day_future_model");
        assert_eq!(limits.additional_limits[0].window.used_percent, Some(13));
        assert_eq!(limits.additional_limits[0].window.resets_at, None);
        for raw in [
            r#"{}"#,
            r#"{"five_hour":null,"seven_day":null}"#,
            r#"{"five_hour":{"utilization":"unknown"}}"#,
        ] {
            assert!(parse_usage_response(raw, Utc::now()).is_err(), "{raw}");
        }
    }
}
