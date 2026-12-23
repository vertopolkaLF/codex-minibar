//! Zed edit-prediction allowance and plan from the Zed editor's sign-in.
//!
//! Zed stores its GitHub sign-in with GPUI's credential API: Windows
//! Credential Manager target `zed:url=https://zed.dev`, or a Secret Service
//! item labeled `zed-github-account` with `url = https://zed.dev` on Linux.
//! Custom HTTPS `server_url` overrides are honored only when `credentials_url`
//! matches `server_url` (same-origin guard).

use std::path::PathBuf;

use anyhow::{Result, bail};
use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::{
    providers::drivers::{Credential, Driver, InstallStatus, SettingsCopy, Sources},
    providers::http::{self, Request},
    providers::instances::ProviderInstance,
    providers::worker::{LimitProvider, UsageProvider, WorkerHandle, WorkerOptions, start_worker},
    quota::limits::{LimitWindow, RateLimits, UsageAmount},
    usage::UsageStatistics,
};

const ZED_URL: &str = "https://zed.dev";
const STAGING_ZED_URL: &str = "https://staging.zed.dev";
const USER_URL: &str = "https://cloud.zed.dev/client/users/me";

pub(crate) static DRIVER: Driver = Driver {
    start: start_zed_worker,
    detect,
    sources: Sources::NONE,
    copy: settings_copy,
    forget_secrets: None,
    consume_reset: None,
};

fn start_zed_worker(_: &ProviderInstance, options: WorkerOptions) -> Result<WorkerHandle> {
    let client = ZedClient::new();
    Ok(start_worker(client.clone(), client, None, options))
}

fn detect(instance: &ProviderInstance) -> InstallStatus {
    InstallStatus {
        signed_in: credentials(false).is_some(),
        ..InstallStatus::none(instance)
    }
}

fn settings_copy() -> SettingsCopy {
    SettingsCopy {
        found: crate::i18n::tr("found-a-zed-sign-in-on-this-pc"),
        not_found: crate::i18n::tr("not-found-sign-in-to-zed-before-enabling-it"),
        credential: Credential::Login,
        binary_source: None,
        ..SettingsCopy::new(crate::i18n::tr("zed-provider-description"))
    }
}

#[derive(Clone)]
struct ZedClient {
    agent: ureq::Agent,
}

impl ZedClient {
    fn new() -> Self {
        Self {
            agent: http::agent(),
        }
    }
}

impl LimitProvider for ZedClient {
    fn read_limits(&mut self) -> Result<RateLimits> {
        let endpoint = resolve_endpoint();
        let Some(api_url) = endpoint.api_url else {
            bail!(
                "Zed custom servers must use HTTPS and store credentials under the same server_url"
            )
        };
        let Some((user_id, token)) = credentials_for(&endpoint.service_url, true) else {
            bail!("Zed is not signed in; sign in from the Zed editor")
        };
        let body = Request {
            provider: "Zed",
            unauthorized: "Zed rejected its saved sign-in; sign in to Zed again",
        }
        .get_json(
            &self.agent,
            &api_url,
            &[("Authorization", &format!("{user_id} {token}"))],
        )?;
        parse_user(&body, Utc::now())
    }
}

impl UsageProvider for ZedClient {
    fn load_cached_usage_statistics(&mut self, _history_days: u16) -> Result<UsageStatistics> {
        Ok(UsageStatistics::default())
    }

    fn refresh_usage_statistics(&mut self, _history_days: u16) -> Result<UsageStatistics> {
        Ok(UsageStatistics::default())
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Endpoint {
    service_url: String,
    api_url: Option<String>,
}

fn settings_path() -> Option<PathBuf> {
    if cfg!(windows) {
        return std::env::var_os("APPDATA")
            .map(|dir| PathBuf::from(dir).join("Zed").join("settings.json"));
    }
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| directories::BaseDirs::new().map(|dirs| dirs.home_dir().join(".config")))
        .map(|dir| dir.join("zed").join("settings.json"))
}

fn resolve_endpoint() -> Endpoint {
    let raw = settings_path().and_then(|path| std::fs::read_to_string(path).ok());
    parse_endpoint(raw.as_deref())
}

fn strip_jsonc(input: &str) -> String {
    let mut no_comments = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    let mut in_string = false;
    let mut escaped = false;
    while let Some(ch) = chars.next() {
        if in_string {
            no_comments.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        if ch == '"' {
            in_string = true;
            no_comments.push(ch);
        } else if ch == '/' && chars.peek() == Some(&'/') {
            chars.next();
            for next in chars.by_ref() {
                if next == '\n' {
                    no_comments.push('\n');
                    break;
                }
            }
        } else if ch == '/' && chars.peek() == Some(&'*') {
            chars.next();
            let mut prev = '\0';
            for next in chars.by_ref() {
                if prev == '*' && next == '/' {
                    break;
                }
                prev = next;
            }
        } else {
            no_comments.push(ch);
        }
    }

    let mut out = String::with_capacity(no_comments.len());
    let mut chars = no_comments.chars().peekable();
    let mut in_string = false;
    let mut escaped = false;
    while let Some(ch) = chars.next() {
        if in_string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        if ch == '"' {
            in_string = true;
            out.push(ch);
        } else if ch == ',' {
            let mut lookahead = chars.clone();
            let next_sig = lookahead.find(|c| !c.is_ascii_whitespace());
            if !matches!(next_sig, Some('}' | ']')) {
                out.push(ch);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn parse_endpoint(raw: Option<&str>) -> Endpoint {
    let json = raw
        .map(strip_jsonc)
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or(Value::Null);
    let server = json
        .get("server_url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(|url| url.trim_end_matches('/'))
        .unwrap_or(ZED_URL);
    let service_url = json
        .get("credentials_url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(|url| url.trim_end_matches('/'))
        .unwrap_or(server)
        .to_owned();
    let api_url = if service_url != server {
        None
    } else if server == ZED_URL || server == STAGING_ZED_URL {
        Some(USER_URL.to_owned())
    } else if server.starts_with("https://") && server.len() > 8 {
        Some(format!("{server}/client/users/me"))
    } else {
        None
    };
    Endpoint {
        service_url,
        api_url,
    }
}

fn credentials(allow_prompt: bool) -> Option<(String, String)> {
    let endpoint = resolve_endpoint();
    endpoint.api_url.as_ref()?;
    credentials_for(&endpoint.service_url, allow_prompt)
}

#[cfg(windows)]
fn credentials_for(service_url: &str, _allow_prompt: bool) -> Option<(String, String)> {
    use std::ffi::c_void;
    use windows_sys::Win32::Security::Credentials::{
        CRED_TYPE_GENERIC, CREDENTIALW, CredFree, CredReadW,
    };

    let target = format!("zed:url={service_url}")
        .encode_utf16()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let mut credential: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: `target` is NUL-terminated and `credential` receives a buffer
    // that is released with `CredFree` below.
    let found = unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) } != 0;
    if !found || credential.is_null() {
        return None;
    }
    // SAFETY: CredReadW succeeded, so the pointer is a valid CREDENTIALW.
    let value = unsafe { &*credential };
    let user = if value.UserName.is_null() {
        String::new()
    } else {
        // SAFETY: UserName is a NUL-terminated wide string owned by the buffer.
        let length = (0..)
            .take_while(|&index| unsafe { *value.UserName.add(index) } != 0)
            .count();
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(value.UserName, length) })
    };
    let size = usize::try_from(value.CredentialBlobSize).unwrap_or_default();
    let token = if size == 0 || value.CredentialBlob.is_null() {
        String::new()
    } else {
        // SAFETY: the blob is `CredentialBlobSize` bytes owned by the buffer.
        String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(value.CredentialBlob, size) })
            .into_owned()
    };
    // SAFETY: releases the buffer CredReadW allocated.
    unsafe { CredFree(credential.cast::<c_void>()) };
    usable(user, token)
}

#[cfg(not(windows))]
fn zed_attributes(url: &str) -> Vec<(&'static str, &str)> {
    vec![("url", url)]
}

#[cfg(not(windows))]
fn credentials_for(service_url: &str, allow_prompt: bool) -> Option<(String, String)> {
    futures::executor::block_on(async {
        let keyring = oo7::Keyring::new().await.ok()?;
        if allow_prompt {
            keyring.unlock().await.ok()?;
        } else if let oo7::Keyring::DBus(collection) = &keyring
            && collection.is_locked().await.ok()?
        {
            return None;
        }
        let items = keyring
            .search_items(&zed_attributes(service_url))
            .await
            .ok()?;
        for item in items {
            if item.label().await.ok().as_deref() != Some("zed-github-account") {
                continue;
            }
            let Some(user) = item.attributes().await.ok()?.get("username").cloned() else {
                continue;
            };
            if allow_prompt {
                if item.unlock().await.is_err() {
                    continue;
                }
            } else if item.is_locked().await.ok()? {
                continue;
            }
            let Ok(secret) = item.secret().await else {
                continue;
            };
            if let Some(found) = usable(user, String::from_utf8_lossy(&secret).into_owned()) {
                return Some(found);
            }
        }
        None
    })
}

fn usable(user: String, token: String) -> Option<(String, String)> {
    let (user, token) = (user.trim().to_owned(), token.trim().to_owned());
    (!user.is_empty() && !token.is_empty()).then_some((user, token))
}

fn parse_user(body: &Value, now: DateTime<Utc>) -> Result<RateLimits> {
    let Some(plan) = body.get("plan") else {
        bail!("Zed returned an unexpected account response")
    };
    let plan_name = plan
        .get("plan_v3")
        .or_else(|| plan.get("plan"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|plan| !plan.is_empty())
        .map(http::title_case);
    let period_start = http::timestamp(plan.pointer("/subscription_period/started_at"));
    let period_end = http::timestamp(plan.pointer("/subscription_period/ended_at"));
    let predictions = plan.pointer("/usage/edit_predictions");
    let used = http::number(predictions.and_then(|value| value.get("used")));
    let limit = predictions
        .and_then(|value| value.get("limit"))
        .and_then(|limit| http::number(Some(limit)).or_else(|| http::number(limit.get("limited"))));
    let duration = match (period_start, period_end) {
        (Some(start), Some(end)) if end > start => u32::try_from((end - start).num_minutes()).ok(),
        _ => None,
    };
    let (primary, primary_usage_amount) = match (used, limit) {
        (Some(used), Some(limit)) if limit > 0.0 => (
            LimitWindow {
                used_percent: http::percent(used, limit),
                resets_at: period_end,
                duration_minutes: duration,
            },
            Some(UsageAmount { used, limit }),
        ),
        // Unlimited plans have no allowance to show.
        _ => (LimitWindow::default(), None),
    };
    let account = body
        .pointer("/user/github_login")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|login| !login.is_empty())
        .map(str::to_owned);
    if primary.is_empty() && plan_name.is_none() {
        bail!("Zed returned no plan for this account")
    }
    Ok(RateLimits {
        primary,
        primary_usage_amount,
        sampled_at: now,
        account_name: account,
        plan_type: plan_name,
        limit_name: Some("Zed".into()),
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
    fn reads_edit_predictions_for_the_billing_period() {
        let body = json!({
            "user": {"id": 42, "github_login": "octocat", "name": "Octo"},
            "plan": {
                "plan_v3": "zed_free",
                "usage": {"edit_predictions": {"used": 500, "limit": {"limited": 2000}}},
                "subscription_period": {"started_at": "2026-12-01T00:00:00Z", "ended_at": "2027-01-01T00:00:00Z"},
                "has_overdue_invoices": false
            }
        });
        let limits = parse_user(&body, now()).unwrap();
        assert_eq!(limits.primary.used_percent, Some(25));
        assert_eq!(
            limits.primary_usage_amount,
            Some(UsageAmount {
                used: 500.0,
                limit: 2000.0
            })
        );
        assert_eq!(
            limits.primary.resets_at,
            Some(Utc.with_ymd_and_hms(2027, 1, 1, 0, 0, 0).unwrap())
        );
        assert_eq!(limits.primary.duration_minutes, Some(31 * 24 * 60));
        assert_eq!(limits.plan_type.as_deref(), Some("Zed Free"));
        assert_eq!(limits.account_name.as_deref(), Some("octocat"));
    }

    #[test]
    fn unlimited_plans_show_the_plan_only() {
        let body = json!({
            "user": {"github_login": "octocat"},
            "plan": {"plan_v3": "zed_pro", "usage": {"edit_predictions": {"used": 9000, "limit": "unlimited"}}}
        });
        let limits = parse_user(&body, now()).unwrap();
        assert!(limits.primary.is_empty());
        assert_eq!(limits.primary_usage_amount, None);
        assert_eq!(limits.plan_type.as_deref(), Some("Zed Pro"));
        assert!(parse_user(&json!({"user": {}}), now()).is_err());
        assert!(parse_user(&json!({"plan": {}}), now()).is_err());
    }

    #[test]
    fn endpoint_override_guards_custom_server_origins() {
        assert_eq!(
            parse_endpoint(None),
            Endpoint {
                service_url: ZED_URL.into(),
                api_url: Some(USER_URL.into()),
            }
        );
        assert_eq!(
            parse_endpoint(Some(r#"{"server_url":"https://zed.example.com"}"#)),
            Endpoint {
                service_url: "https://zed.example.com".into(),
                api_url: Some("https://zed.example.com/client/users/me".into()),
            }
        );
        // Cross-origin credentials_url must be rejected.
        assert_eq!(
            parse_endpoint(Some(
                r#"{"server_url":"https://evil.example.com","credentials_url":"https://zed.dev"}"#
            ))
            .api_url,
            None
        );
        // Non-HTTPS custom servers must be rejected.
        assert_eq!(
            parse_endpoint(Some(r#"{"server_url":"http://zed.example.com"}"#)).api_url,
            None
        );
        // Default and staging routes must also reject mismatched credentials_url.
        assert_eq!(
            parse_endpoint(Some(r#"{"credentials_url":"https://evil.example.com"}"#)).api_url,
            None
        );
        assert_eq!(
            parse_endpoint(Some(r#"{"server_url":"https://staging.zed.dev"}"#)),
            Endpoint {
                service_url: STAGING_ZED_URL.into(),
                api_url: Some(USER_URL.into()),
            }
        );
        assert_eq!(
            parse_endpoint(Some(
                r#"{"server_url":"https://staging.zed.dev","credentials_url":"https://evil.example.com"}"#
            ))
            .api_url,
            None
        );
        // JSONC comments, URL slashes inside strings, and trailing commas are honored.
        let jsonc = r#"{
            // Zed custom endpoint
            "server_url": "https://zed.example.com", /* trailing block comment */
        }"#;
        assert_eq!(
            parse_endpoint(Some(jsonc)),
            Endpoint {
                service_url: "https://zed.example.com".into(),
                api_url: Some("https://zed.example.com/client/users/me".into()),
            }
        );
    }

    #[test]
    fn credentials_need_both_parts() {
        assert_eq!(
            usable(" 42 ".into(), "tok\n".into()),
            Some(("42".into(), "tok".into()))
        );
        assert_eq!(usable(String::new(), "tok".into()), None);
        assert_eq!(usable("42".into(), " ".into()), None);
    }
}
