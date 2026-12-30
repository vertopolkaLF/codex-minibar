//! GitHub Copilot monthly quotas.
//!
//! `GET https://api.github.com/copilot_internal/user` reports the premium
//! request / completions and chat allowances of the signed-in GitHub account.
//! The token comes from Settings, an editor extension's `github-copilot/`
//! `apps.json` / `hosts.json`, or the GitHub CLI (`gh`) sign-in.

use std::path::PathBuf;

use anyhow::{Result, bail};
use chrono::{DateTime, NaiveDate, Utc};
use serde_json::Value;

use crate::{
    providers::drivers::{Credential, Driver, InstallStatus, SettingsCopy, Sources},
    providers::http::{self, Request},
    providers::instances::{ProviderId, ProviderInstance},
    providers::keys,
    providers::support::{CliSearch, cli_stdout, find_cli},
    providers::worker::{LimitProvider, UsageProvider, WorkerHandle, WorkerOptions, start_worker},
    quota::limits::{LimitWindow, RateLimits, UsageAmount},
    usage::UsageStatistics,
};

const USAGE_URL: &str = "https://api.github.com/copilot_internal/user";
const USER_URL: &str = "https://api.github.com/user";
const EDITOR_VERSION: &str = "vscode/1.96.2";
const PLUGIN_VERSION: &str = "copilot-chat/0.26.7";
const USER_AGENT: &str = "GitHubCopilotChat/0.26.7";
const API_VERSION: &str = "2025-04-01";
const REQUEST: Request<'static> = Request {
    provider: "Copilot",
    unauthorized: "GitHub rejected the Copilot token; sign in to Copilot again or replace the token",
};
const GH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
const GH_CLI_NAMES: &[&str] = if cfg!(windows) {
    &["gh.exe", "gh"]
} else {
    &["gh"]
};

pub(crate) static DRIVER: Driver = Driver {
    start: start_copilot_worker,
    detect,
    sources: Sources::APP,
    copy: settings_copy,
    forget_secrets: Some(keys::forget_secrets),
    consume_reset: None,
};

fn start_copilot_worker(
    instance: &ProviderInstance,
    options: WorkerOptions,
) -> Result<WorkerHandle> {
    let client = CopilotClient::new(instance.provider_id());
    Ok(start_worker(client.clone(), client, None, options))
}

fn detect(instance: &ProviderInstance) -> InstallStatus {
    let fallback = if has_editor_token() {
        Some(crate::i18n::tr("copilot-editor-sign-in"))
    } else if has_gh_cli_login() {
        Some(crate::i18n::tr("github-cli-sign-in"))
    } else {
        None
    };
    keys::detect_api_key_provider(instance, fallback)
}

fn settings_copy() -> SettingsCopy {
    SettingsCopy {
        found: crate::i18n::tr("found-a-copilot-sign-in-on-this-pc"),
        not_found: crate::i18n::tr(
            "not-found-sign-in-to-copilot-in-your-editor-or-add-a-token-later",
        ),
        credential: Credential::ApiKey,
        binary_source: None,
        ..SettingsCopy::new(crate::i18n::tr("copilot-provider-description"))
    }
}

#[derive(Clone)]
struct CopilotClient {
    agent: ureq::Agent,
    provider: ProviderId,
    /// Login fetched from `/user` when the token source does not include one,
    /// bound to the token it was resolved for.
    rate_limited: bool,
    cached_user: Option<(String, String)>,
}

impl CopilotClient {
    fn new(provider: ProviderId) -> Self {
        Self {
            agent: http::agent(),
            provider,
            cached_user: None,
            rate_limited: false,
        }
    }

    fn fetch_login(&mut self, token: &str) -> Option<String> {
        let agent = self.agent.clone();
        let mut limited = false;
        let login = self.fetch_login_with(token, || {
            let body = REQUEST
                .get_json(
                    &agent,
                    USER_URL,
                    &[
                        ("Authorization", &format!("token {token}")),
                        ("User-Agent", USER_AGENT),
                        ("X-Github-Api-Version", API_VERSION),
                    ],
                )
                .inspect_err(|err| limited = crate::platform::net::is_rate_limited_error(err))
                .ok()?;
            body.get("login")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|login| !login.is_empty())
                .map(str::to_owned)
        });
        self.rate_limited |= limited;
        login
    }

    fn fetch_login_with(
        &mut self,
        token: &str,
        lookup: impl FnOnce() -> Option<String>,
    ) -> Option<String> {
        if let Some((cached_token, login)) = &self.cached_user
            && cached_token == token
        {
            return Some(login.clone());
        }
        self.cached_user = None;
        let login = lookup()?;
        self.cached_user = Some((token.to_owned(), login.clone()));
        Some(login)
    }
}

/// A GitHub token and the account it belongs to, when known.
struct Token {
    value: String,
    user: Option<String>,
}

fn token(provider: ProviderId) -> Result<Token> {
    if let Some(value) = keys::manual_key(provider)?
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
    {
        return Ok(Token { value, user: None });
    }
    // Extra instances track the account of their own pasted token.
    if provider.is_primary() {
        if let Some(token) = editor_token() {
            return Ok(token);
        }
        if let Some(token) = gh_cli_token() {
            return Ok(token);
        }
    }
    bail!(
        "Copilot is not signed in; sign in to Copilot in your editor or GitHub CLI, or add a GitHub token in Settings → Providers"
    )
}

impl LimitProvider for CopilotClient {
    fn take_rate_limit_response(&mut self) -> bool {
        std::mem::take(&mut self.rate_limited)
    }

    fn read_limits(&mut self) -> Result<RateLimits> {
        let token = token(self.provider)?;
        let body = REQUEST.get_json(
            &self.agent,
            USAGE_URL,
            &[
                ("Authorization", &format!("token {}", token.value)),
                ("Editor-Version", EDITOR_VERSION),
                ("Editor-Plugin-Version", PLUGIN_VERSION),
                ("User-Agent", USER_AGENT),
                ("X-Github-Api-Version", API_VERSION),
            ],
        )?;
        let mut limits = parse_usage(&body, Utc::now())?;
        limits.account_name = token.user.or_else(|| self.fetch_login(&token.value));
        Ok(limits)
    }
}

impl UsageProvider for CopilotClient {
    fn load_cached_usage_statistics(&mut self, _history_days: u16) -> Result<UsageStatistics> {
        Ok(UsageStatistics::default())
    }

    fn refresh_usage_statistics(&mut self, _history_days: u16) -> Result<UsageStatistics> {
        Ok(UsageStatistics::default())
    }
}

/// Whether a Copilot editor sign-in is on this computer.
pub(crate) fn has_editor_token() -> bool {
    editor_token().is_some()
}

/// Whether GitHub CLI has a `github.com` sign-in configured on disk (no process spawned).
pub(crate) fn has_gh_cli_login() -> bool {
    gh_hosts_entry().is_some()
}

/// Where Copilot editor extensions keep their GitHub sign-in.
fn config_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        return std::env::var_os("LOCALAPPDATA")
            .map(|dir| PathBuf::from(dir).join("github-copilot"));
    }
    xdg_config_home().map(|dir| dir.join("github-copilot"))
}

fn xdg_config_home() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| directories::BaseDirs::new().map(|dirs| dirs.home_dir().join(".config")))
}

fn editor_token() -> Option<Token> {
    let dir = config_dir()?;
    ["apps.json", "hosts.json"].iter().find_map(|name| {
        let raw = std::fs::read_to_string(dir.join(name)).ok()?;
        parse_editor_token(&raw)
    })
}

/// `{"github.com:Iv1.…": {"user": "octocat", "oauth_token": "gho_…"}}` in
/// `apps.json`, or `{"github.com": {…}}` in the older `hosts.json`.
fn parse_editor_token(raw: &str) -> Option<Token> {
    let root: Value = serde_json::from_str(raw).ok()?;
    root.as_object()?
        .iter()
        .filter(|(host, _)| *host == "github.com" || host.starts_with("github.com:"))
        .find_map(|(_, entry)| {
            let value = entry.get("oauth_token")?.as_str()?.trim();
            (!value.is_empty()).then(|| Token {
                value: value.to_owned(),
                user: entry
                    .get("user")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|user| !user.is_empty())
                    .map(str::to_owned),
            })
        })
}

fn gh_hosts_path() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("GH_CONFIG_DIR").filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(dir).join("hosts.yml"));
    }
    if cfg!(windows) {
        return std::env::var_os("APPDATA")
            .map(|dir| PathBuf::from(dir).join("GitHub CLI").join("hosts.yml"));
    }
    xdg_config_home().map(|dir| dir.join("gh").join("hosts.yml"))
}

struct GhHostEntry {
    user: Option<String>,
    oauth_token: Option<String>,
}

fn gh_hosts_entry() -> Option<GhHostEntry> {
    let raw = std::fs::read_to_string(gh_hosts_path()?).ok()?;
    parse_gh_hosts(&raw)
}

/// Minimal parser for `hosts.yml` entries under `github.com:`.
fn parse_gh_hosts(raw: &str) -> Option<GhHostEntry> {
    let mut in_github = false;
    let mut user = None;
    let mut oauth_token = None;
    let mut host_indent = None;
    let mut in_users = false;
    let mut account = None;
    let mut tokens = std::collections::HashMap::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            if in_github {
                break;
            }
            if trimmed == "github.com:" {
                in_github = true;
            }
            continue;
        }
        if !in_github {
            continue;
        }
        let Some((key, value)) = trimmed.split_once(':') else {
            continue;
        };
        let key = key.trim().trim_matches(['"', '\'']);
        let value = value.trim().trim_matches(['"', '\'']);
        if indent == *host_indent.get_or_insert(indent) {
            in_users = key == "users" && value.is_empty();
            account = None;
            match key {
                "user" if !value.is_empty() => user = Some(value.to_owned()),
                "oauth_token" if !value.is_empty() => oauth_token = Some(value.to_owned()),
                _ => {}
            }
        } else if in_users {
            if account.is_none_or(|(depth, _)| indent <= depth) {
                account = Some((indent, key));
            } else if let Some((_, login)) = account
                && key == "oauth_token"
                && !value.is_empty()
            {
                tokens.insert(login, value);
            }
        }
    }
    let oauth_token = oauth_token.or_else(|| {
        tokens
            .get(user.as_deref()?)
            .map(|token| (*token).to_owned())
    });
    host_indent.map(|_| GhHostEntry { user, oauth_token })
}

fn gh_cli_token() -> Option<Token> {
    let entry = gh_hosts_entry()?;
    if let Some(value) = entry.oauth_token {
        return Some(Token {
            value,
            user: entry.user,
        });
    }
    let known = if cfg!(windows) {
        std::env::var_os("ProgramFiles")
            .map(|dir| PathBuf::from(dir).join("GitHub CLI").join("gh.exe"))
            .into_iter()
            .collect()
    } else {
        Vec::new()
    };
    let search = CliSearch {
        names: GH_CLI_NAMES,
        known,
        user_bins: true,
    };
    let binary = find_cli(None, &search).into_iter().next()?;
    let output = cli_stdout(
        &binary,
        &["auth", "token", "--hostname", "github.com"],
        GH_TIMEOUT,
    )?;
    let value = output.trim().to_owned();
    (!value.is_empty()).then_some(Token {
        value,
        user: entry.user,
    })
}

type ParsedWindow = (LimitWindow, Option<UsageAmount>);

/// One quota snapshot as a used-percentage window and optional count pair, or
/// `None` when it is unlimited, disabled (`has_quota: false`), a placeholder,
/// or reports contradictory zero usage alongside overage.
fn quota_window(
    snapshot: Option<&Value>,
    resets_at: Option<DateTime<Utc>>,
    token_based_billing: bool,
) -> Option<ParsedWindow> {
    let snapshot = snapshot?;
    if snapshot.get("unlimited").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    if snapshot.get("has_quota").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let entitlement = http::number(snapshot.get("entitlement"));
    let remaining = http::number(snapshot.get("remaining"));
    // Business seats with token billing report zero of zero: no quota.
    if entitlement == Some(0.0) && remaining == Some(0.0) {
        return None;
    }
    let has_overage = http::number(snapshot.get("overage_count")).is_some_and(|count| count > 0.0);
    let credits_used = http::number(snapshot.get("credits_used"));
    let raw_percent_remaining = http::number(snapshot.get("percent_remaining"));
    if token_based_billing
        && has_overage
        && credits_used == Some(0.0)
        && raw_percent_remaining == Some(100.0)
        && let Some(entitlement) = entitlement.filter(|value| *value > 0.0)
        && remaining == Some(entitlement)
    {
        return None;
    }
    let percent_remaining = raw_percent_remaining.or_else(|| {
        let entitlement = entitlement.filter(|entitlement| *entitlement > 0.0)?;
        Some(remaining? / entitlement * 100.0)
    })?;
    let amount = match (entitlement, remaining) {
        (Some(limit), Some(left)) if limit > 0.0 => Some(UsageAmount {
            used: (limit - left.max(0.0)).max(0.0),
            limit,
        }),
        _ => None,
    };
    Some((
        LimitWindow {
            used_percent: Some((100.0 - percent_remaining).clamp(0.0, 100.0).round() as u8),
            resets_at,
            duration_minutes: None,
        },
        amount,
    ))
}

/// Free plans may report `monthly_quotas` and what is left in
/// `limited_user_quotas` instead of snapshots.
fn counted_window(
    body: &Value,
    key: &str,
    resets_at: Option<DateTime<Utc>>,
) -> Option<ParsedWindow> {
    let monthly = http::number(body.pointer(&format!("/monthly_quotas/{key}")))?;
    if monthly <= 0.0 {
        return None;
    }
    let left = http::number(body.pointer(&format!("/limited_user_quotas/{key}")))?;
    let used = (monthly - left.max(0.0)).max(0.0);
    Some((
        LimitWindow {
            used_percent: http::percent(used, monthly),
            resets_at,
            duration_minutes: None,
        },
        Some(UsageAmount {
            used,
            limit: monthly,
        }),
    ))
}

fn find_snapshot(
    snapshots: Option<&serde_json::Map<String, Value>>,
    predicate: impl Fn(&str) -> bool,
    resets_at: Option<DateTime<Utc>>,
    token_based_billing: bool,
) -> Option<ParsedWindow> {
    snapshots?.iter().find_map(|(key, value)| {
        let lower = key.to_ascii_lowercase();
        if !predicate(&lower) {
            return None;
        }
        quota_window(Some(value), resets_at, token_based_billing)
    })
}

fn reset_date(body: &Value) -> Option<DateTime<Utc>> {
    [
        "quota_reset_date_utc",
        "quota_reset_date",
        "limited_user_reset_date",
    ]
    .iter()
    .find_map(|key| {
        let value = body.get(*key)?;
        let text = value.as_str()?.trim();
        if text.is_empty() {
            return None;
        }
        http::timestamp(Some(value)).or_else(|| {
            NaiveDate::parse_from_str(text, "%Y-%m-%d")
                .ok()?
                .and_hms_opt(0, 0, 0)
                .map(|at| at.and_utc())
        })
    })
}

fn plan_label(raw: Option<&str>) -> Option<String> {
    let plan = raw?.trim();
    if plan.is_empty() || plan.eq_ignore_ascii_case("unknown") {
        return None;
    }
    // Keep "free" off the bare word so RateLimits::is_free_plan() does not
    // suppress the primary completions/premium card on Copilot Free.
    if plan.eq_ignore_ascii_case("free") {
        return Some("Copilot Free".into());
    }
    Some(http::title_case(plan))
}

fn parse_usage(body: &Value, now: DateTime<Utc>) -> Result<RateLimits> {
    if body.get("access_type_sku").and_then(Value::as_str) == Some("subscription_ended") {
        bail!("The Copilot subscription of this GitHub account has ended")
    }
    let token_based_billing =
        body.get("token_based_billing").and_then(Value::as_bool) == Some(true);
    let resets_at = reset_date(body);
    let snapshots = body.get("quota_snapshots").and_then(Value::as_object);
    let premium = quota_window(
        snapshots.and_then(|map| map.get("premium_interactions")),
        resets_at,
        token_based_billing,
    )
    .or_else(|| {
        quota_window(
            snapshots.and_then(|map| map.get("completions")),
            resets_at,
            token_based_billing,
        )
    })
    .or_else(|| {
        find_snapshot(
            snapshots,
            |key| key.contains("premium") || key.contains("completion") || key.contains("code"),
            resets_at,
            token_based_billing,
        )
    })
    .or_else(|| counted_window(body, "completions", resets_at));
    let chat = quota_window(
        snapshots.and_then(|map| map.get("chat")),
        resets_at,
        token_based_billing,
    )
    .or_else(|| {
        find_snapshot(
            snapshots,
            |key| key.contains("chat"),
            resets_at,
            token_based_billing,
        )
    })
    .or_else(|| counted_window(body, "chat", resets_at));
    let plan = plan_label(body.get("copilot_plan").and_then(Value::as_str));
    let metered = premium.is_some() || chat.is_some();
    let unlimited = ["premium_interactions", "chat", "completions"]
        .iter()
        .any(|key| {
            snapshots
                .and_then(|map| map.get(*key))
                .and_then(|snapshot| snapshot.get("unlimited"))
                .and_then(Value::as_bool)
                == Some(true)
        });
    if !metered && !token_based_billing && !unlimited {
        bail!("Copilot returned no quota for this account")
    }
    let (primary, primary_usage_amount) = premium.unwrap_or_default();
    let (secondary, secondary_usage_amount) = chat.unwrap_or_default();
    Ok(RateLimits {
        primary,
        secondary,
        primary_usage_amount,
        secondary_usage_amount,
        sampled_at: now,
        plan_type: plan,
        limit_name: Some("Copilot".into()),
        ..RateLimits::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use serde_json::json;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 23, 10, 0, 0).unwrap()
    }

    #[test]
    fn reads_premium_and_chat_snapshots() {
        let body = json!({
            "copilot_plan": "individual_pro",
            "quota_reset_date_utc": "2027-01-01T00:00:00Z",
            "quota_reset_date": "2026-12-31",
            "quota_snapshots": {
                "premium_interactions": {"entitlement": 300, "remaining": 210, "percent_remaining": 70.0,
                                          "quota_id": "premium_interactions", "unlimited": false},
                "chat": {"entitlement": 0, "remaining": 0, "percent_remaining": 100.0,
                         "quota_id": "chat", "unlimited": true}
            }
        });
        let limits = parse_usage(&body, now()).unwrap();
        assert_eq!(limits.primary.used_percent, Some(30));
        assert_eq!(
            limits.primary.resets_at,
            Some(Utc.with_ymd_and_hms(2027, 1, 1, 0, 0, 0).unwrap())
        );
        assert_eq!(
            limits.primary_usage_amount,
            Some(UsageAmount {
                used: 90.0,
                limit: 300.0
            })
        );
        assert!(limits.secondary.is_empty());
        assert_eq!(limits.plan_type.as_deref(), Some("Individual Pro"));
    }

    #[test]
    fn copilot_free_skips_disabled_premium_and_reads_completions_and_chat() {
        let body = json!({
            "copilot_plan": "free",
            "quota_reset_date": "2027-01-01",
            "quota_snapshots": {
                "premium_interactions": {
                    "entitlement": 0,
                    "remaining": 0,
                    "percent_remaining": 0.0,
                    "has_quota": false
                },
                "completions": {
                    "entitlement": 2000,
                    "remaining": 1500,
                    "percent_remaining": 75.0,
                    "has_quota": true
                },
                "chat": {
                    "entitlement": 200,
                    "remaining": 140,
                    "percent_remaining": 70.0,
                    "has_quota": true
                }
            }
        });
        let limits = parse_usage(&body, now()).unwrap();
        assert!(!limits.is_free_plan());
        assert_eq!(limits.plan_type.as_deref(), Some("Copilot Free"));
        assert_eq!(limits.primary.used_percent, Some(25));
        assert_eq!(limits.secondary.used_percent, Some(30));
        assert_eq!(
            limits.primary_usage_amount,
            Some(UsageAmount {
                used: 500.0,
                limit: 2000.0
            })
        );
        assert_eq!(
            limits.secondary_usage_amount,
            Some(UsageAmount {
                used: 60.0,
                limit: 200.0
            })
        );
    }

    #[test]
    fn free_plans_use_monthly_counts_fallback() {
        let body = json!({
            "copilot_plan": "free",
            "quota_reset_date": "2026-12-30T00:00:00Z",
            "monthly_quotas": {"chat": 50, "completions": 2000},
            "limited_user_quotas": {"chat": 35, "completions": 1500}
        });
        let limits = parse_usage(&body, now()).unwrap();
        assert_eq!(limits.primary.used_percent, Some(25));
        assert_eq!(limits.secondary.used_percent, Some(30));
        assert_eq!(limits.plan_type.as_deref(), Some("Copilot Free"));
    }

    #[test]
    fn contradictory_token_billing_zero_is_dropped() {
        let body = json!({
            "copilot_plan": "business",
            "token_based_billing": true,
            "quota_snapshots": {
                "premium_interactions": {
                    "entitlement": 100,
                    "remaining": 100,
                    "percent_remaining": 100.0,
                    "credits_used": 0,
                    "overage_count": 3
                }
            }
        });
        let limits = parse_usage(&body, now()).unwrap();
        assert!(limits.primary.is_empty());
        assert!(limits.secondary.is_empty());
    }

    #[test]
    fn placeholders_ended_and_empty_accounts() {
        let token_billed = json!({
            "copilot_plan": "business", "token_based_billing": true,
            "quota_snapshots": {"premium_interactions": {"entitlement": 0, "remaining": 0, "percent_remaining": 100}}
        });
        let limits = parse_usage(&token_billed, now()).unwrap();
        assert!(limits.primary.is_empty() && limits.secondary.is_empty());
        assert!(parse_usage(&json!({"access_type_sku": "subscription_ended"}), now()).is_err());
        assert!(parse_usage(&json!({"copilot_plan": "pro"}), now()).is_err());
    }

    #[test]
    fn reads_editor_and_gh_cli_sign_ins() {
        let apps = r#"{"github.com:Iv1.b507a08c87ecfe98": {"user": "octocat", "oauth_token": "gho_abc", "githubAppId": "Iv1.b507a08c87ecfe98"}}"#;
        let token = parse_editor_token(apps).unwrap();
        assert_eq!(token.value, "gho_abc");
        assert_eq!(token.user.as_deref(), Some("octocat"));
        let hosts = r#"{"github.com": {"user": "octo", "oauth_token": "ghu_x"}}"#;
        assert_eq!(parse_editor_token(hosts).unwrap().value, "ghu_x");
        assert!(parse_editor_token(r#"{"ghe.example.com": {"oauth_token": "x"}}"#).is_none());
        assert!(parse_editor_token("not json").is_none());

        let gh_yml = "ghe.example.com:\n  user: other\ngithub.com:\n  user: octocat\n  oauth_token: gho_cli\n  git_protocol: https\n";
        let entry = parse_gh_hosts(gh_yml).unwrap();
        assert_eq!(entry.user.as_deref(), Some("octocat"));
        assert_eq!(entry.oauth_token.as_deref(), Some("gho_cli"));
        assert!(parse_gh_hosts("ghe.example.com:\n  user: other\n").is_none());
    }

    #[test]
    fn gh_nested_tokens_follow_only_the_active_login() {
        let accounts = "github.com:\n  users:\n    alice:\n      oauth_token: first\n    bob:\n      oauth_token: second\n";
        for (fields, expected) in [
            ("  user: alice\n", Some("first")),
            ("  user: alice\n  oauth_token: primary\n", Some("primary")),
            ("  user: carol\n", None),
            ("", None),
        ] {
            assert_eq!(
                parse_gh_hosts(&format!("{accounts}{fields}"))
                    .unwrap()
                    .oauth_token
                    .as_deref(),
                expected
            );
        }
        let raw = "github.com:\n  user: alice\n  oauth_token: primary\n  users:\n    bob:\n      oauth_token: second\n";
        assert_eq!(
            parse_gh_hosts(raw).unwrap().oauth_token.as_deref(),
            Some("primary")
        );
    }

    #[test]
    fn login_cache_is_bound_to_token_and_never_caches_failures() {
        let mut client = CopilotClient::new(ProviderId::primary(
            crate::providers::registry::ProviderKind::Copilot,
        ));
        assert_eq!(client.fetch_login_with("tok_a", || None), None);
        assert_eq!(client.cached_user, None);

        let mut calls = 0;
        let first = client.fetch_login_with("tok_a", || {
            calls += 1;
            Some("octocat".into())
        });
        assert_eq!(first.as_deref(), Some("octocat"));
        let second = client.fetch_login_with("tok_a", || {
            calls += 1;
            Some("wrong".into())
        });
        assert_eq!(second.as_deref(), Some("octocat"));
        assert_eq!(calls, 1);

        let switched_fail = client.fetch_login_with("tok_b", || None);
        assert_eq!(switched_fail, None);
        assert_eq!(client.cached_user, None);

        let switched_ok = client.fetch_login_with("tok_b", || Some("mona".into()));
        assert_eq!(switched_ok.as_deref(), Some("mona"));
    }
}
