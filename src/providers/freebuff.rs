//! Read-only quota polling for Freebuff Desktop and CLI accounts.

mod desktop;

use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, Utc};
use directories::BaseDirs;
use serde::Deserialize;
use zeroize::{Zeroize, Zeroizing};

use crate::{
    platform::net,
    providers::{
        drivers::{
            Driver, FolderField, InstallSource, InstallStatus, SettingsCopy, Sources, display_path,
        },
        instances::ProviderInstance,
        support::{CliSearch, find_cli},
        worker::{
            LimitProvider, UsageProvider, WorkerHandle, WorkerOptions, start_worker as spawn_worker,
        },
    },
    quota::limits::{AdditionalLimit, Credits, LimitWindow, RateLimits, UsageAmount},
    usage::UsageStatistics,
};

// Both Freebuff clients read balances from the Codebuff backend. Admission uses
// a separate endpoint and is never needed to read a quota.
const API_ORIGIN: &str = "https://www.codebuff.com";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_RESPONSE_BYTES: u64 = 1024 * 1024;
const FREEBUCKS_PER_HOUR: f64 = 5.0;
const DAILY_MINUTES: u32 = 24 * 60;
const SECRET_SERVICE: &str = "freebuff-cli";

#[cfg(windows)]
const CLI_NAMES: &[&str] = &["freebuff.exe", "freebuff.cmd", "freebuff.ps1"];
#[cfg(not(windows))]
const CLI_NAMES: &[&str] = &["freebuff"];

pub(crate) static DRIVER: Driver = Driver {
    start: start_worker,
    detect,
    sources: Sources::APP_AND_CLI,
    copy: settings_copy,
    forget_secrets: None,
    consume_reset: None,
};

fn start_worker(_: &ProviderInstance, options: WorkerOptions) -> Result<WorkerHandle> {
    let agent = net::native_tls_agent()
        .timeout(REQUEST_TIMEOUT)
        .redirects(0)
        .user_agent("Codex Minibar")
        .build();
    let client = FreebuffClient { agent };
    Ok(spawn_worker(client.clone(), client, None, options))
}

fn detect(instance: &ProviderInstance) -> InstallStatus {
    let cli = find_cli(
        instance.binary_path.as_deref(),
        &CliSearch {
            names: CLI_NAMES,
            known: Vec::new(),
            user_bins: true,
        },
    )
    .into_iter()
    .next();
    let cli_signed_in = credentials_path()
        .and_then(|path| read_profile(&path))
        .is_ok_and(|profile| {
            profile.token_store.as_deref() == Some("keychain") || profile.has_token()
        });
    let desktop_signed_in = desktop::has_sign_in();
    let app = desktop::installation(instance.app_path.as_deref());
    InstallStatus {
        used: if desktop_signed_in {
            Some(InstallSource::App)
        } else if cli_signed_in {
            Some(InstallSource::Cli)
        } else {
            None
        },
        app: app.as_deref().map(display_path),
        cli: cli.as_deref().map(display_path),
        signed_in: desktop_signed_in || cli_signed_in,
        ..InstallStatus::none(instance)
    }
}

fn settings_copy() -> SettingsCopy {
    SettingsCopy {
        app: "Freebuff Desktop",
        cli: "Freebuff CLI",
        folders: vec![FolderField::binary(
            crate::i18n::tr("freebuff-cli-folder"),
            crate::i18n::tr("freebuff-cli-folder-description"),
            if cfg!(windows) {
                r"C:\Users\you\AppData\Roaming\npm"
            } else {
                "~/.local/bin"
            },
        )],
        found: crate::i18n::tr("freebuff-sign-in-found"),
        not_found: crate::i18n::tr("freebuff-sign-in-required"),
        ..SettingsCopy::new(crate::i18n::tr("freebuff-runtime-description"))
    }
}

#[derive(Clone)]
struct FreebuffClient {
    agent: ureq::Agent,
}

struct SignIn {
    token: Zeroizing<String>,
    account_name: Option<String>,
}

impl LimitProvider for FreebuffClient {
    fn read_limits(&mut self) -> Result<RateLimits> {
        let SignIn {
            token,
            account_name,
        } = load_sign_in()?;
        let authorization = Zeroizing::new(format!("Bearer {}", token.as_str()));
        let response = net::provider_response(
            self.agent
                .get(&format!("{API_ORIGIN}/api/v1/freebuff/session"))
                .set("Authorization", &authorization)
                .set("Accept", "application/json")
                .call(),
            "Freebuff quota",
            crate::i18n::tr("freebuff-sign-in-rejected"),
        )?;
        let body = net::read_limited(response, MAX_RESPONSE_BYTES)?
            .context("Freebuff quota response exceeds the size limit")?;
        let session: Session = serde_json::from_slice(&body).context("decode Freebuff quota")?;
        session.into_limits(account_name, Utc::now())
    }
}

fn load_sign_in() -> Result<SignIn> {
    let desktop_error = match desktop::read_sign_in() {
        Ok(Some(sign_in)) => return Ok(sign_in),
        Ok(None) => None,
        Err(error) => Some(error),
    };
    let cli = || {
        let path = credentials_path()?;
        let mut profile = read_profile(&path)?;
        Ok(SignIn {
            token: profile.take_token(&path)?,
            account_name: profile.account_name(),
        })
    };
    cli().map_err(|error| desktop_error.unwrap_or(error))
}

impl UsageProvider for FreebuffClient {
    fn load_cached_usage_statistics(&mut self, _: u16) -> Result<UsageStatistics> {
        Ok(UsageStatistics::default())
    }

    fn refresh_usage_statistics(&mut self, _: u16) -> Result<UsageStatistics> {
        Ok(UsageStatistics::default())
    }
}

#[derive(Deserialize)]
struct CredentialsFile {
    default: Option<Profile>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    name: Option<String>,
    email: Option<String>,
    auth_token: Option<String>,
    token_store: Option<String>,
}

impl Drop for Profile {
    fn drop(&mut self) {
        self.auth_token.zeroize();
    }
}

impl Profile {
    fn has_token(&self) -> bool {
        self.auth_token
            .as_deref()
            .is_some_and(|token| !token.trim().is_empty())
    }

    fn take_token(&mut self, path: &Path) -> Result<Zeroizing<String>> {
        if self.has_token()
            && let Some(token) = self.auth_token.take()
        {
            return Ok(Zeroizing::new(token));
        }
        if self.token_store.as_deref() == Some("keychain") {
            return read_keychain_token(path);
        }
        bail!("{}", crate::i18n::tr("freebuff-sign-in-required"));
    }

    fn account_name(&mut self) -> Option<String> {
        self.email
            .take()
            .filter(|email| !email.trim().is_empty())
            .or_else(|| self.name.take().filter(|name| !name.trim().is_empty()))
    }
}

fn credentials_path() -> Result<PathBuf> {
    let directory = match std::env::var_os("FREEBUFF_CONFIG_DIR").filter(|path| !path.is_empty()) {
        Some(path) => {
            let path = PathBuf::from(path);
            ensure!(
                path.is_absolute(),
                "FREEBUFF_CONFIG_DIR must be an absolute path"
            );
            path
        }
        None => BaseDirs::new()
            .context("Freebuff home directory is unavailable")?
            .home_dir()
            .join(".config/manicode"),
    };
    // Bun identifies the keychain entry by the path as built by Node's
    // path.join, using native separators and no redundant path components.
    let mut normalized = PathBuf::new();
    for component in directory.join("credentials.json").components() {
        if component == Component::ParentDir {
            normalized.pop();
        } else {
            normalized.push(component.as_os_str());
        }
    }
    Ok(normalized)
}

fn read_profile(path: &Path) -> Result<Profile> {
    let raw = match fs::read(path) {
        Ok(raw) => Zeroizing::new(raw),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            bail!("{}", crate::i18n::tr("freebuff-sign-in-required"));
        }
        Err(error) => return Err(error).context("read Freebuff CLI credentials"),
    };
    let credentials: CredentialsFile =
        serde_json::from_slice(&raw).context("decode Freebuff CLI credentials")?;
    credentials
        .default
        .with_context(|| crate::i18n::tr("freebuff-sign-in-required"))
}

#[cfg(windows)]
fn read_keychain_token(path: &Path) -> Result<Zeroizing<String>> {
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

    // Bun.secrets uses a generic credential named service/account and stores
    // the token as UTF-8 bytes in the credential blob.
    let target = format!("{SECRET_SERVICE}/{}", path.display());
    let target: Vec<u16> = std::ffi::OsStr::new(&target)
        .encode_wide()
        .chain(Some(0))
        .collect();
    let mut raw = std::ptr::null_mut();
    // SAFETY: target is NUL-terminated and raw points to writable storage.
    if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut raw) } == 0 {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_NOT_FOUND as i32) {
            bail!("{}", crate::i18n::tr("freebuff-sign-in-required"));
        }
        return Err(error).context(crate::i18n::tr("freebuff-keychain-unavailable"));
    }
    let credential = Credential(raw);
    // SAFETY: the structure and blob returned by CredReadW live until CredFree.
    let credential = unsafe { &*credential.0 };
    ensure!(
        !credential.CredentialBlob.is_null() && credential.CredentialBlobSize > 0,
        "Freebuff credential has no token"
    );
    // SAFETY: the blob is non-null and CredReadW returned this byte length.
    let blob = unsafe {
        std::slice::from_raw_parts(
            credential.CredentialBlob,
            credential.CredentialBlobSize as usize,
        )
    };
    let token = std::str::from_utf8(blob).context("decode Freebuff keychain token")?;
    Ok(Zeroizing::new(token.to_owned()))
}

#[cfg(not(windows))]
fn read_keychain_token(path: &Path) -> Result<Zeroizing<String>> {
    futures::executor::block_on(async {
        let service = oo7::dbus::Service::new().await?;
        let collection = service
            .with_alias(oo7::dbus::Service::DEFAULT_COLLECTION)
            .await?
            .context("Freebuff keychain collection is missing")?;
        let path = path
            .to_str()
            .context("Freebuff credentials path is not UTF-8")?;
        let attributes = BTreeMap::from([
            ("xdg:schema", "com.oven-sh.bun.Secret"),
            ("service", SECRET_SERVICE),
            ("account", path),
        ]);
        let items = collection.search_items(&attributes).await?;
        for item in items {
            if !item.is_locked().await? {
                let secret = item.secret().await?;
                let value =
                    std::str::from_utf8(&secret).context("decode Freebuff keychain token")?;
                return Ok(Zeroizing::new(value.to_owned()));
            }
        }
        bail!("{}", crate::i18n::tr("freebuff-sign-in-required"));
    })
    .context(crate::i18n::tr("freebuff-keychain-unavailable"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Session {
    freebucks: Option<Freebucks>,
    #[serde(default)]
    rate_limits_by_model: BTreeMap<String, SessionPool>,
}

#[derive(Deserialize)]
struct Freebucks {
    daily: DailyAllowance,
    wallet: Wallet,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DailyAllowance {
    limit: f64,
    spent: f64,
    reset_at: DateTime<Utc>,
}

#[derive(Deserialize)]
struct Wallet {
    balance: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionPool {
    pool: Option<String>,
    pool_label: Option<String>,
    limit: f64,
    recent_count: f64,
    reset_at: DateTime<Utc>,
    period: Option<String>,
}

impl Session {
    fn into_limits(
        self,
        account_name: Option<String>,
        sampled_at: DateTime<Utc>,
    ) -> Result<RateLimits> {
        let mut limits = RateLimits {
            account_name,
            sampled_at,
            ..RateLimits::default()
        };
        if let Some(balance) = self.freebucks {
            let daily = balance.daily;
            limits.primary = quota_window(
                daily.spent,
                daily.limit,
                daily.reset_at,
                Some(DAILY_MINUTES),
            );
            if daily.limit > 0.0 {
                limits.primary_usage_amount = Some(UsageAmount {
                    used: daily.spent.max(0.0) / FREEBUCKS_PER_HOUR,
                    limit: daily.limit / FREEBUCKS_PER_HOUR,
                });
            }
            limits.credits = Credits {
                has_credits: true,
                balance: Some((balance.wallet.balance.max(0.0) / FREEBUCKS_PER_HOUR).to_string()),
                ..Credits::default()
            };
        } else {
            // Legacy accounts may still get a model-to-pool map. Several
            // models can draw from the same allowance.
            let mut pools = BTreeMap::new();
            for (model, pool) in self.rate_limits_by_model {
                if pool.limit <= 0.0 {
                    continue;
                }
                let id = pool.pool.unwrap_or_else(|| model.clone());
                let title = pool.pool_label.unwrap_or(model);
                let duration = match pool.period.as_deref() {
                    Some("pacific_day") => Some(DAILY_MINUTES),
                    Some("pacific_week") => Some(7 * DAILY_MINUTES),
                    Some("pacific_month") => Some(30 * DAILY_MINUTES),
                    _ => None,
                };
                pools.entry(id.clone()).or_insert_with(|| AdditionalLimit {
                    id,
                    title,
                    window: quota_window(pool.recent_count, pool.limit, pool.reset_at, duration),
                });
            }
            limits.additional_limits = pools.into_values().collect();
            ensure!(
                !limits.additional_limits.is_empty(),
                "{}",
                crate::i18n::tr("freebuff-quota-unavailable")
            );
        }
        Ok(limits)
    }
}

fn quota_window(
    used: f64,
    limit: f64,
    reset_at: DateTime<Utc>,
    duration_minutes: Option<u32>,
) -> LimitWindow {
    LimitWindow {
        used_percent: (limit > 0.0).then(|| (used / limit * 100.0).clamp(0.0, 100.0).round() as u8),
        resets_at: Some(reset_at),
        duration_minutes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::registry::{ProviderKind, resolve_metric};

    fn parse(json: &str) -> Result<RateLimits> {
        serde_json::from_str::<Session>(json)?.into_limits(Some("Freebuff user".into()), Utc::now())
    }

    #[test]
    fn reads_daily_hours_and_separate_wallet_balance() {
        let limits = parse(
            r#"{
                "status": "none",
                "freebucks": {
                    "balance": 27,
                    "daily": {"limit": 25, "spent": 10, "remaining": 15, "resetAt": "2026-12-04T08:00:00Z"},
                    "wallet": {"balance": 12}
                }
            }"#,
        )
        .unwrap();
        assert_eq!(limits.account_name.as_deref(), Some("Freebuff user"));
        assert_eq!(limits.primary.duration_minutes, Some(1440));
        assert_eq!(
            limits.primary.resets_at,
            Some("2026-12-04T08:00:00Z".parse().unwrap())
        );
        assert_eq!(
            limits.primary_usage_amount,
            Some(UsageAmount {
                used: 2.0,
                limit: 5.0
            })
        );
        assert_eq!(limits.credits.balance.as_deref(), Some("2.4"));
        let (metric, _, window) =
            resolve_metric(ProviderKind::Freebuff, &limits, "freebuff.daily").unwrap();
        assert_eq!(metric, "freebuff.daily");
        assert_eq!(window.remaining_percent(), Some(60));
    }

    #[test]
    fn falls_back_to_distinct_legacy_pools_without_inventing_a_daily_balance() {
        let limits = parse(
            r#"{
                "freebucks": null,
                "rateLimitsByModel": {
                    "model-1": {"pool": "fast", "poolLabel": "Fast", "limit": 5, "recentCount": 1, "resetAt": "2026-12-04T08:00:00Z", "period": "pacific_day"},
                    "model-2": {"pool": "fast", "poolLabel": "Fast", "limit": 5, "recentCount": 1, "resetAt": "2026-12-04T08:00:00Z", "period": "pacific_day"}
                }
            }"#,
        )
        .unwrap();
        assert!(limits.primary.is_empty());
        assert!(!limits.credits.has_credits);
        assert_eq!(limits.additional_limits.len(), 1);
        let (metric, label, window) =
            resolve_metric(ProviderKind::Freebuff, &limits, "freebuff.daily").unwrap();
        assert_eq!(metric, "freebuff.additional.fast");
        assert_eq!(label, "Fast");
        assert_eq!(window.used_percent, Some(20));
        assert!(parse(r#"{"status": "none", "freebucks": null}"#).is_err());
    }
}
