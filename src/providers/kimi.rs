//! Kimi Code plan quota with a Kimi Code API key or the official CLI sign-in.
//!
//! `GET /coding/v1/usages` reports the 5-hour and weekly windows as used
//! ratios (`usages.limit_5h`, `usages.limit_7d`), older counters
//! (`limits[0]`, `usage`) and the shared monthly pool. Keys from kimi.com and
//! kimi.ai use different hosts; a key the first rejects is tried on the
//! second. Official Kimi Code CLI credentials are read-only and bound to
//! `api.kimi.com`.

use std::path::PathBuf;

use anyhow::{Result, bail};
use chrono::{DateTime, Duration, Utc};
use serde_json::Value;

use crate::{
    providers::drivers::{Credential, Driver, InstallStatus, SettingsCopy, Sources},
    providers::http::{self, Request},
    providers::instances::{ProviderId, ProviderInstance},
    providers::keys,
    providers::worker::{LimitProvider, UsageProvider, WorkerHandle, WorkerOptions, start_worker},
    quota::limits::{AdditionalLimit, LimitWindow, RateLimits},
    usage::UsageStatistics,
};

const HOSTS: [&str; 2] = ["https://api.kimi.com", "https://api.kimi.ai"];
const USAGE_PATH: &str = "/coding/v1/usages";
pub(crate) const MONTHLY_LIMIT_ID: &str = "monthly";
const SESSION_MINUTES: u32 = 5 * 60;
const WEEKLY_MINUTES: u32 = 7 * 24 * 60;
const MONTHLY_MINUTES: u32 = 30 * 24 * 60;
const CLI_EXPIRY_MARGIN_SECONDS: i64 = 60;
const UNAUTHORIZED: &str = "Kimi rejected the API key; replace it in Settings → Providers";

pub(crate) static DRIVER: Driver = Driver {
    start: start_kimi_worker,
    detect,
    sources: Sources::APP,
    copy: settings_copy,
    forget_secrets: Some(keys::forget_secrets),
    consume_reset: None,
};

fn start_kimi_worker(instance: &ProviderInstance, options: WorkerOptions) -> Result<WorkerHandle> {
    let client = KimiClient::new(instance.provider_id());
    Ok(start_worker(client.clone(), client, None, options))
}

fn detect(instance: &ProviderInstance) -> InstallStatus {
    let fallback = has_cli_credentials().then_some(crate::i18n::tr("kimi-code-cli-sign-in"));
    keys::detect_api_key_provider(instance, fallback)
}

fn settings_copy() -> SettingsCopy {
    SettingsCopy {
        found: crate::i18n::tr("found-an-api-key"),
        not_found: crate::i18n::tr("add-its-api-key-in-providers-after-setup"),
        credential: Credential::ApiKey,
        binary_source: None,
        ..SettingsCopy::new(crate::i18n::tr("kimi-provider-description"))
    }
}

/// Whether the official Kimi Code CLI has a fresh credential file on disk.
pub(crate) fn has_cli_credentials() -> bool {
    cli_access_token(Utc::now()).is_some()
}

fn cli_credentials_path() -> Option<PathBuf> {
    let home = std::env::var_os("KIMI_CODE_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| directories::BaseDirs::new().map(|dirs| dirs.home_dir().join(".kimi-code")))?;
    Some(home.join("credentials").join("kimi-code.json"))
}

fn cli_access_token(now: DateTime<Utc>) -> Option<String> {
    let raw = std::fs::read_to_string(cli_credentials_path()?).ok()?;
    parse_cli_credentials(&raw, now)
}

fn parse_cli_credentials(raw: &str, now: DateTime<Utc>) -> Option<String> {
    let root: Value = serde_json::from_str(raw).ok()?;
    let token = root.get("access_token")?.as_str()?.trim();
    if token.is_empty() {
        return None;
    }
    let expires_at = ["expires_at", "expiresAt"]
        .iter()
        .find_map(|key| http::timestamp(root.get(*key)));
    if let Some(expires_at) = expires_at
        && expires_at <= now + Duration::seconds(CLI_EXPIRY_MARGIN_SECONDS)
    {
        return None;
    }
    Some(token.to_owned())
}

#[derive(Clone)]
struct KimiClient {
    agent: ureq::Agent,
    provider: ProviderId,
    host: usize,
}

impl KimiClient {
    fn new(provider: ProviderId) -> Self {
        Self {
            agent: http::agent(),
            provider,
            host: 0,
        }
    }

    fn fetch(&self, host: usize, key: &str) -> Result<Value> {
        Request {
            provider: "Kimi",
            unauthorized: UNAUTHORIZED,
        }
        .get_json(
            &self.agent,
            &format!("{}{USAGE_PATH}", HOSTS[host]),
            &[("Authorization", &format!("Bearer {key}"))],
        )
    }
}

impl LimitProvider for KimiClient {
    fn read_limits(&mut self) -> Result<RateLimits> {
        let now = Utc::now();
        let (key, allow_international) = if let Some(key) = keys::resolve(self.provider)? {
            (key, true)
        } else if self.provider.is_primary()
            && let Some(token) = cli_access_token(now)
        {
            // Never forward a CLI credential to the international host.
            (token, false)
        } else {
            bail!("Kimi needs an API key; add it in Settings → Providers")
        };
        let body = if allow_international {
            match self.fetch(self.host, &key) {
                Err(error) if error.to_string() == UNAUTHORIZED => {
                    let other = (self.host + 1) % HOSTS.len();
                    let body = self.fetch(other, &key)?;
                    self.host = other;
                    body
                }
                result => result?,
            }
        } else {
            self.fetch(0, &key)?
        };
        parse_usage(&body, now)
    }
}

impl UsageProvider for KimiClient {
    fn load_cached_usage_statistics(&mut self, _history_days: u16) -> Result<UsageStatistics> {
        Ok(UsageStatistics::default())
    }

    fn refresh_usage_statistics(&mut self, _history_days: u16) -> Result<UsageStatistics> {
        Ok(UsageStatistics::default())
    }
}

/// `{"used_ratio": 0.42, "reset_time": "…"}`.
fn ratio_window(pool: Option<&Value>, minutes: u32) -> Option<LimitWindow> {
    let pool = pool?;
    let ratio = http::number(pool.get("used_ratio")).filter(|ratio| *ratio >= 0.0)?;
    Some(LimitWindow {
        used_percent: Some((ratio * 100.0).clamp(0.0, 100.0).round() as u8),
        resets_at: http::timestamp(pool.get("reset_time")),
        duration_minutes: Some(minutes),
    })
}

/// `{"limit": "100", "used": "20", "remaining": "80", "resetTime": "…"}`.
fn count_window(detail: Option<&Value>, minutes: u32) -> Option<LimitWindow> {
    let detail = detail?;
    let limit = http::number(detail.get("limit")).filter(|limit| *limit > 0.0)?;
    let used = http::number(detail.get("used"))
        .filter(|used| *used >= 0.0)
        .or_else(|| {
            http::number(detail.get("remaining"))
                .filter(|remaining| (0.0..=limit).contains(remaining))
                .map(|remaining| limit - remaining)
        })?;
    let reset = ["resetTime", "reset_time", "resetAt", "reset_at"]
        .iter()
        .find_map(|key| http::timestamp(detail.get(*key)));
    Some(LimitWindow {
        used_percent: http::percent(used, limit),
        resets_at: reset,
        duration_minutes: Some(minutes),
    })
}

/// The ratio pool, unless legacy counts for the same window (same duration and
/// reset within 2 seconds when both are present) report more use.
fn more_used(ratio: Option<LimitWindow>, count: Option<LimitWindow>) -> LimitWindow {
    match (ratio, count) {
        (Some(ratio), Some(count)) => {
            let same_duration = ratio.duration_minutes == count.duration_minutes;
            let same_reset = match (ratio.resets_at, count.resets_at) {
                (Some(a), Some(b)) => (a - b).num_milliseconds().abs() <= 2_000,
                _ => true,
            };
            if same_duration && same_reset && count.used_percent > ratio.used_percent {
                LimitWindow {
                    resets_at: count.resets_at.or(ratio.resets_at),
                    ..count
                }
            } else {
                ratio
            }
        }
        (Some(ratio), None) => ratio,
        (None, Some(count)) => count,
        (None, None) => LimitWindow::default(),
    }
}

fn rate_limit_minutes(limit: &Value) -> Option<u32> {
    let window = limit.get("window")?;
    let duration = u32::try_from(window.get("duration")?.as_i64()?).ok()?;
    let per_unit = match window.get("timeUnit")?.as_str()? {
        "TIME_UNIT_MINUTE" => 1,
        "TIME_UNIT_HOUR" => 60,
        "TIME_UNIT_DAY" => 24 * 60,
        _ => return None,
    };
    duration
        .checked_mul(per_unit)
        .filter(|minutes| *minutes > 0)
}

fn plan_name(level: &str) -> Option<String> {
    let level = level.trim();
    if level.is_empty() || level == "LEVEL_UNSPECIFIED" {
        return None;
    }
    Some(
        match level {
            "LEVEL_FREE" => "Adagio",
            "LEVEL_TRIAL" => "Andante",
            "LEVEL_BASIC" => "Moderato",
            "LEVEL_INTERMEDIATE" => "Allegretto",
            "LEVEL_ADVANCED" => "Allegro",
            other => other,
        }
        .to_owned(),
    )
}

fn parse_usage(body: &Value, now: DateTime<Utc>) -> Result<RateLimits> {
    let pools = body.get("usages");
    let rate_limit = body
        .get("limits")
        .and_then(Value::as_array)
        .and_then(|limits| limits.first());
    let session_minutes = rate_limit
        .and_then(rate_limit_minutes)
        .unwrap_or(SESSION_MINUTES);
    let session = more_used(
        ratio_window(
            pools.and_then(|pools| pools.get("limit_5h")),
            SESSION_MINUTES,
        ),
        count_window(
            rate_limit.and_then(|limit| limit.get("detail")),
            session_minutes,
        ),
    );
    let weekly = more_used(
        ratio_window(
            pools.and_then(|pools| pools.get("limit_7d")),
            WEEKLY_MINUTES,
        ),
        count_window(body.get("usage"), WEEKLY_MINUTES),
    );
    let monthly = ratio_window(
        pools.and_then(|pools| pools.get("limit_month_total")),
        MONTHLY_MINUTES,
    );
    if session.is_empty() && weekly.is_empty() && monthly.is_none() {
        bail!("Kimi reported no Kimi Code quota for this key")
    }
    let plan = body
        .pointer("/user/membership/level")
        .and_then(Value::as_str)
        .and_then(plan_name);
    Ok(RateLimits {
        primary: session,
        secondary: weekly,
        sampled_at: now,
        plan_type: plan,
        limit_name: Some("Kimi Code".into()),
        additional_limits: monthly
            .map(|window| AdditionalLimit {
                id: MONTHLY_LIMIT_ID.into(),
                title: "Total usage".into(),
                window,
            })
            .into_iter()
            .collect(),
        ..RateLimits::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use serde_json::json;

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-23T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn prefers_ratio_pools_and_reads_the_monthly_pool() {
        let body = json!({
            "usages": {
                "limit_5h": {"used_ratio": 0.25, "reset_time": "2026-12-23T13:00:00Z"},
                "limit_7d": {"used_ratio": 0.5, "reset_time": "2026-12-27T00:00:00Z"},
                "limit_month_total": {"used_ratio": 0.1, "reset_time": "2027-01-01T00:00:00Z"}
            },
            "usage": {"limit": "100", "used": "20", "resetTime": "2026-12-27T00:00:00Z"},
            "limits": [{"window": {"duration": 300, "timeUnit": "TIME_UNIT_MINUTE"},
                        "detail": {"limit": "50", "remaining": "40"}}],
            "user": {"membership": {"level": "LEVEL_INTERMEDIATE"}}
        });
        let limits = parse_usage(&body, now()).unwrap();
        assert_eq!(limits.primary.used_percent, Some(25));
        assert_eq!(limits.primary.duration_minutes, Some(300));
        assert_eq!(limits.secondary.used_percent, Some(50));
        assert_eq!(limits.plan_type.as_deref(), Some("Allegretto"));
        assert_eq!(limits.additional_limits[0].window.used_percent, Some(10));
    }

    #[test]
    fn counters_override_only_when_period_and_reset_agree() {
        let matching = json!({
            "usages": {"limit_7d": {"used_ratio": 0.1, "reset_time": "2026-12-27T00:00:00Z"}},
            "usage": {"limit": 200, "used": 60, "resetTime": "2026-12-27T00:00:01.500Z"},
            "limits": [{"window": {"duration": 5, "timeUnit": "TIME_UNIT_HOUR"},
                        "detail": {"limit": "100", "remaining": "70", "reset_time": "2026-12-23T12:00:00Z"}}]
        });
        let limits = parse_usage(&matching, now()).unwrap();
        assert_eq!(limits.primary.used_percent, Some(30));
        assert_eq!(limits.secondary.used_percent, Some(30));

        let mismatched = json!({
            "usages": {"limit_7d": {"used_ratio": 0.1, "reset_time": "2026-12-27T00:00:00Z"}},
            "usage": {"limit": 200, "used": 180, "resetTime": "2026-12-28T00:00:00Z"}
        });
        assert_eq!(
            parse_usage(&mismatched, now())
                .unwrap()
                .secondary
                .used_percent,
            Some(10)
        );

        let missing_count_reset = json!({
            "usages": {"limit_7d": {"used_ratio": 0.25, "reset_time": "2026-12-27T00:00:00Z"}},
            "usage": {"limit": 100, "used": 40}
        });
        let secondary = parse_usage(&missing_count_reset, now()).unwrap().secondary;
        assert_eq!(secondary.used_percent, Some(40));
        assert_eq!(
            secondary.resets_at,
            Some(Utc.with_ymd_and_hms(2026, 12, 27, 0, 0, 0).unwrap())
        );
    }

    #[test]
    fn handles_plan_levels_and_cli_credentials() {
        assert_eq!(plan_name("LEVEL_UNSPECIFIED"), None);
        assert_eq!(plan_name("LEVEL_FUTURE").as_deref(), Some("LEVEL_FUTURE"));
        assert_eq!(plan_name("LEVEL_ADVANCED").as_deref(), Some("Allegro"));

        let fresh = json!({"access_token": "tok_ok", "expires_at": (now() + Duration::minutes(5)).timestamp()}).to_string();
        assert_eq!(
            parse_cli_credentials(&fresh, now()).as_deref(),
            Some("tok_ok")
        );
        let stale = json!({"access_token": "tok_old", "expires_at": (now() + Duration::seconds(30)).timestamp()}).to_string();
        assert_eq!(parse_cli_credentials(&stale, now()), None);
        assert!(parse_usage(&json!({}), now()).is_err());
    }
}
