//! Z.ai / BigModel GLM Coding Plan quota with an API key.
//!
//! `GET /api/monitor/usage/quota/limit` lists the plan's token or credit
//! windows (5 hours, a week) and the monthly MCP allowance. Keys from
//! z.ai and from BigModel (open.bigmodel.cn) use the same API on different
//! hosts; a key the first host rejects is tried on the second, and the host
//! that accepted it is remembered. BigModel CN accounts without a Coding Plan
//! fall back to their prepaid account balance.

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Duration, Utc};
use serde_json::Value;

use crate::{
    providers::drivers::{Credential, Driver, InstallStatus, SettingsCopy, Sources},
    providers::http::{self, Request},
    providers::instances::{ProviderId, ProviderInstance},
    providers::keys,
    providers::registry::ProviderKind,
    providers::worker::{LimitProvider, UsageProvider, WorkerHandle, WorkerOptions, start_worker},
    quota::limits::{AdditionalLimit, Credits, LimitWindow, RateLimits},
    usage::UsageStatistics,
};

const HOSTS: [&str; 2] = ["https://api.z.ai", "https://open.bigmodel.cn"];
const QUOTA_PATH: &str = "/api/monitor/usage/quota/limit";
const BIGMODEL_BALANCE_URL: &str =
    "https://www.bigmodel.cn/api/biz/account/query-customer-account-report";
const NO_CODING_PLAN_MSG: &str = "当前用户不存在coding plan";
pub(crate) const MCP_LIMIT_ID: &str = "mcp";
const UNAUTHORIZED: &str = "Z.ai rejected the API key; replace it in Settings → Providers";
const CN_KEY_FILES: &[&str] = &[
    ".coding-relay/glm-api-key",
    ".config/bigmodel/api_key",
    ".config/zhipu/api_key",
];

pub(crate) static DRIVER: Driver = Driver {
    start: start_zai_worker,
    detect,
    sources: Sources::APP,
    copy: settings_copy,
    forget_secrets: Some(keys::forget_secrets),
    consume_reset: None,
};

fn start_zai_worker(instance: &ProviderInstance, options: WorkerOptions) -> Result<WorkerHandle> {
    let client = ZaiClient::new(instance.provider_id());
    Ok(start_worker(client.clone(), client, None, options))
}

fn detect(instance: &ProviderInstance) -> InstallStatus {
    let fallback = local_bigmodel_key()
        .is_some()
        .then_some(crate::i18n::tr("api-key-from-the-environment"));
    keys::detect_api_key_provider(instance, fallback)
}

fn settings_copy() -> SettingsCopy {
    SettingsCopy {
        found: crate::i18n::tr("found-an-api-key"),
        not_found: crate::i18n::tr("add-its-api-key-in-providers-after-setup"),
        credential: Credential::ApiKey,
        binary_source: None,
        ..SettingsCopy::new(crate::i18n::tr("zai-provider-description"))
    }
}

fn local_bigmodel_key() -> Option<String> {
    let home = directories::BaseDirs::new()?.home_dir().to_path_buf();
    CN_KEY_FILES.iter().find_map(|relative| {
        let raw = std::fs::read_to_string(home.join(relative)).ok()?;
        let line = raw.lines().next()?.trim();
        (!line.is_empty()).then(|| line.to_owned())
    })
}

/// Returns `(api_key, preferred_host_index)`. China-specific env vars and
/// local BigModel relay files start on `open.bigmodel.cn`.
fn resolve_key(provider: ProviderId) -> Result<(String, usize)> {
    if let Some(key) = keys::manual_key(provider)?
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
    {
        return Ok((key, 0));
    }
    if provider.is_primary() {
        if let Some((name, value)) = keys::resolve_env(ProviderKind::Zai) {
            let prefer_cn = matches!(
                name,
                "BIGMODEL_API_KEY" | "ZHIPU_API_KEY" | "ZHIPUAI_API_KEY" | "GLM_API_KEY"
            );
            return Ok((value, usize::from(prefer_cn)));
        }
        if let Some(value) = local_bigmodel_key() {
            return Ok((value, 1));
        }
    }
    bail!("Z.ai needs an API key; add it in Settings → Providers")
}

fn is_no_coding_plan(body: &Value) -> bool {
    body.get("success").and_then(Value::as_bool) == Some(false)
        && body.get("code").and_then(Value::as_i64) == Some(500)
        && body.get("msg").and_then(Value::as_str) == Some(NO_CODING_PLAN_MSG)
}

#[derive(Clone)]
struct ZaiClient {
    agent: ureq::Agent,
    provider: ProviderId,
    /// Index into [`HOSTS`] of the host that last accepted the key.
    host: Option<usize>,
}

impl ZaiClient {
    fn new(provider: ProviderId) -> Self {
        Self {
            agent: http::agent(),
            provider,
            host: None,
        }
    }

    fn fetch(&self, host: usize, key: &str) -> Result<Value> {
        Request {
            provider: "Z.ai",
            unauthorized: UNAUTHORIZED,
        }
        .get_json(
            &self.agent,
            &format!("{}{QUOTA_PATH}", HOSTS[host]),
            &[("Authorization", &format!("Bearer {key}"))],
        )
    }

    fn fetch_bigmodel_balance(&self, key: &str) -> Result<Option<RateLimits>> {
        let body = Request {
            provider: "Z.ai",
            unauthorized: UNAUTHORIZED,
        }
        .get_json(
            &self.agent,
            BIGMODEL_BALANCE_URL,
            &[("Authorization", &format!("Bearer {key}"))],
        )
        .context("request BigModel account balance")?;
        Ok(parse_bigmodel_balance(&body, Utc::now()))
    }
}

impl LimitProvider for ZaiClient {
    fn read_limits(&mut self) -> Result<RateLimits> {
        let (key, preferred) = resolve_key(self.provider)?;
        let first = self.host.unwrap_or(preferred);
        let second = (first + 1) % HOSTS.len();
        let (used_host, body) = match self.fetch(first, &key) {
            Ok(body) if body.get("success").and_then(Value::as_bool) == Some(true) => {
                self.host = Some(first);
                (first, body)
            }
            Ok(body) if first == 1 && is_no_coding_plan(&body) => {
                self.host = Some(first);
                (first, body)
            }
            Ok(first_body) => match self.fetch(second, &key) {
                Ok(second_body)
                    if second_body.get("success").and_then(Value::as_bool) == Some(true)
                        || (second == 1 && is_no_coding_plan(&second_body)) =>
                {
                    self.host = Some(second);
                    (second, second_body)
                }
                _ => (first, first_body),
            },
            Err(error) if error.to_string() == UNAUTHORIZED => {
                let body = self.fetch(second, &key)?;
                self.host = Some(second);
                (second, body)
            }
            Err(error) => return Err(error),
        };
        if used_host == 1
            && is_no_coding_plan(&body)
            && let Ok(Some(balance)) = self.fetch_bigmodel_balance(&key)
        {
            return Ok(balance);
        }
        parse_quota(&body, Utc::now())
    }
}

impl UsageProvider for ZaiClient {
    fn load_cached_usage_statistics(&mut self, _history_days: u16) -> Result<UsageStatistics> {
        Ok(UsageStatistics::default())
    }

    fn refresh_usage_statistics(&mut self, _history_days: u16) -> Result<UsageStatistics> {
        Ok(UsageStatistics::default())
    }
}

fn parse_bigmodel_balance(body: &Value, now: DateTime<Utc>) -> Option<RateLimits> {
    if body.get("success").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let data = body.get("data")?;
    let available =
        http::number(data.get("availableBalance")).or_else(|| http::number(data.get("balance")))?;
    Some(RateLimits {
        sampled_at: now,
        limit_name: Some("Z.ai".into()),
        credits: Credits {
            has_credits: true,
            unlimited: false,
            balance: Some(format!("¥{available:.2}")),
        },
        ..RateLimits::default()
    })
}

struct Limit {
    kind: String,
    percent: u8,
    minutes: Option<u32>,
    resets_at: Option<DateTime<Utc>>,
}

fn parse_limit(raw: &Value, now: DateTime<Utc>) -> Option<Limit> {
    let kind = raw.get("type")?.as_str()?;
    if !matches!(kind, "TOKENS_LIMIT" | "TIME_LIMIT" | "CREDIT_LIMIT") {
        return None;
    }
    let unit = raw.get("unit")?.as_i64()?;
    let number = raw.get("number")?.as_i64()?;
    let mut percent = http::number(raw.get("percentage"))?;
    let usage = http::number(raw.get("usage"));
    let current = http::number(raw.get("currentValue"));
    let remaining = http::number(raw.get("remaining"));
    // Counts are more precise than the rounded percentage when present.
    if let Some(usage) = usage.filter(|usage| *usage > 0.0) {
        let used = match (remaining, current) {
            (Some(remaining), Some(current)) => Some((usage - remaining).max(current)),
            (Some(remaining), None) => Some(usage - remaining),
            (None, Some(current)) => Some(current),
            (None, None) => None,
        };
        if let Some(used) = used {
            percent = used.clamp(0.0, usage) / usage * 100.0;
        }
    }
    let minutes = if kind == "TIME_LIMIT" && unit == 5 && number == 1 {
        // The MCP allowance is monthly; its unit fields are a marker.
        Some(30 * 24 * 60)
    } else {
        let per_unit = match unit {
            1 => Some(24 * 60),
            3 => Some(60),
            5 => Some(1),
            6 => Some(7 * 24 * 60),
            _ => None,
        };
        per_unit
            .filter(|_| number > 0)
            .and_then(|per_unit| u32::try_from(number * per_unit).ok())
    };
    let mut resets_at = http::timestamp(raw.get("nextResetTime"));
    // A five-hour reset cannot be further away than five hours; a later one
    // is a time-zone slip on the server, not a deadline to show.
    if kind != "TIME_LIMIT"
        && minutes == Some(300)
        && resets_at.is_some_and(|at| at > now + Duration::minutes(301))
    {
        resets_at = None;
    }
    Some(Limit {
        kind: kind.to_owned(),
        percent: percent.clamp(0.0, 100.0).round() as u8,
        minutes,
        resets_at,
    })
}

fn window(limit: &Limit) -> LimitWindow {
    LimitWindow {
        used_percent: Some(limit.percent),
        resets_at: limit.resets_at,
        duration_minutes: limit.minutes,
    }
}

fn parse_quota(body: &Value, now: DateTime<Utc>) -> Result<RateLimits> {
    if body.get("success").and_then(Value::as_bool) != Some(true) {
        let message = body
            .get("msg")
            .and_then(Value::as_str)
            .unwrap_or("unexpected response");
        bail!("Z.ai quota request failed: {message}")
    }
    let data = body.get("data").unwrap_or(&Value::Null);
    let Some(raw_limits) = data.get("limits").and_then(Value::as_array) else {
        bail!("Z.ai returned an unexpected quota response")
    };
    let limits = raw_limits
        .iter()
        .filter_map(|raw| parse_limit(raw, now))
        .collect::<Vec<_>>();
    let mut quotas = limits
        .iter()
        .filter(|limit| limit.kind != "TIME_LIMIT")
        .collect::<Vec<_>>();
    quotas.sort_by_key(|limit| limit.minutes.unwrap_or(u32::MAX));
    let mcp = limits.iter().rfind(|limit| limit.kind == "TIME_LIMIT");
    if quotas.is_empty() && mcp.is_none() {
        bail!("Z.ai reported no Coding Plan quota for this key")
    }
    let primary = quotas.first().copied();
    let secondary = (quotas.len() >= 2).then(|| quotas[quotas.len() - 1]);
    let plan = ["planName", "plan", "plan_type", "packageName", "level"]
        .iter()
        .find_map(|key| data.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|plan| !plan.is_empty())
        .map(str::to_owned);
    Ok(RateLimits {
        primary: primary.map(window).unwrap_or_default(),
        secondary: secondary.map(window).unwrap_or_default(),
        sampled_at: now,
        plan_type: plan,
        limit_name: Some("Z.ai".into()),
        additional_limits: mcp
            .map(|limit| AdditionalLimit {
                id: MCP_LIMIT_ID.into(),
                title: "MCP".into(),
                window: window(limit),
            })
            .into_iter()
            .collect(),
        ..RateLimits::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn now() -> DateTime<Utc> {
        chrono::DateTime::parse_from_rfc3339("2026-12-23T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn maps_session_weekly_and_mcp_windows() {
        let reset = (now() + Duration::hours(3)).timestamp_millis();
        let weekly_reset = (now() + Duration::days(4)).timestamp_millis();
        let body = json!({
            "code": 200, "success": true, "msg": "ok",
            "data": {
                "planName": "Pro",
                "limits": [
                    {"type": "TOKENS_LIMIT", "unit": 6, "number": 1, "percentage": 40,
                     "usage": 1000, "currentValue": 410, "remaining": 590, "nextResetTime": weekly_reset},
                    {"type": "TIME_LIMIT", "unit": 5, "number": 1, "percentage": 12, "usageDetails": []},
                    {"type": "CREDIT_LIMIT", "unit": 3, "number": 5, "percentage": 25, "nextResetTime": reset},
                    {"type": "SOMETHING_NEW", "unit": 1, "number": 1, "percentage": 99}
                ]
            }
        });
        let limits = parse_quota(&body, now()).unwrap();
        assert_eq!(limits.primary.used_percent, Some(25));
        assert_eq!(limits.primary.duration_minutes, Some(300));
        assert_eq!(limits.primary.resets_at.unwrap().timestamp_millis(), reset);
        // Counts win over the rounded percentage: 410 of 1000.
        assert_eq!(limits.secondary.used_percent, Some(41));
        assert_eq!(limits.secondary.duration_minutes, Some(10_080));
        assert_eq!(limits.plan_type.as_deref(), Some("Pro"));
        let mcp = &limits.additional_limits[0];
        assert_eq!(mcp.id, MCP_LIMIT_ID);
        assert_eq!(mcp.window.used_percent, Some(12));
        assert_eq!(mcp.window.duration_minutes, Some(43_200));
    }

    #[test]
    fn drops_an_implausible_five_hour_reset() {
        let late = (now() + Duration::hours(10)).timestamp_millis();
        let body = json!({"success": true, "data": {"limits": [
            {"type": "TOKENS_LIMIT", "unit": 3, "number": 5, "percentage": 5, "nextResetTime": late}
        ]}});
        let limits = parse_quota(&body, now()).unwrap();
        assert_eq!(limits.primary.resets_at, None);
        assert!(limits.secondary.is_empty());
    }

    #[test]
    fn reports_api_errors_and_missing_plans() {
        let error = parse_quota(
            &json!({"success": false, "code": 500, "msg": "no plan"}),
            now(),
        )
        .unwrap_err();
        assert!(error.to_string().contains("no plan"));
        assert!(parse_quota(&json!({"success": true, "data": {"limits": []}}), now()).is_err());
        assert!(parse_quota(&json!({"success": true, "data": {}}), now()).is_err());
    }

    #[test]
    fn falls_back_to_bigmodel_prepaid_balance_when_coding_plan_absent() {
        let no_plan = json!({"success": false, "code": 500, "msg": NO_CODING_PLAN_MSG});
        assert!(is_no_coding_plan(&no_plan));
        let balance = parse_bigmodel_balance(
            &json!({"success": true, "data": {"availableBalance": 42.5, "balance": 100.0}}),
            now(),
        )
        .unwrap();
        assert!(balance.credits.has_credits);
        assert_eq!(balance.credits.balance.as_deref(), Some("¥42.50"));
        assert!(parse_bigmodel_balance(&json!({"success": false}), now()).is_none());
        assert!(parse_bigmodel_balance(&json!({"success": true, "data": {}}), now()).is_none());
    }
}
