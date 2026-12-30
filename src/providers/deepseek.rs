//! DeepSeek API balance with an API key.
//!
//! DeepSeek bills prepaid API credit and has no quota window, so the balance
//! is shown as credits.

use anyhow::{Result, bail};
use chrono::Utc;
use serde_json::Value;

use crate::{
    providers::drivers::{Driver, InstallStatus, SettingsCopy, Sources},
    providers::http::{self, Request},
    providers::instances::{ProviderId, ProviderInstance},
    providers::keys,
    providers::worker::{LimitProvider, UsageProvider, WorkerHandle, WorkerOptions, start_worker},
    quota::limits::{Credits, RateLimits},
    usage::UsageStatistics,
};

const BALANCE_URL: &str = "https://api.deepseek.com/user/balance";

pub(crate) static DRIVER: Driver = Driver {
    start: start_deepseek_worker,
    detect,
    sources: Sources::APP,
    copy: settings_copy,
    forget_secrets: Some(keys::forget_secrets),
    consume_reset: None,
};

fn start_deepseek_worker(
    instance: &ProviderInstance,
    options: WorkerOptions,
) -> Result<WorkerHandle> {
    let client = DeepSeekClient::new(instance.provider_id());
    Ok(start_worker(client.clone(), client, None, options))
}

fn detect(instance: &ProviderInstance) -> InstallStatus {
    keys::detect_api_key_provider(instance, None)
}

fn settings_copy() -> SettingsCopy {
    SettingsCopy::api_key(crate::i18n::tr("deepseek-provider-description"))
}

#[derive(Clone)]
struct DeepSeekClient {
    agent: ureq::Agent,
    provider: ProviderId,
}

impl DeepSeekClient {
    fn new(provider: ProviderId) -> Self {
        Self {
            agent: http::agent(),
            provider,
        }
    }
}

impl LimitProvider for DeepSeekClient {
    fn read_limits(&mut self) -> Result<RateLimits> {
        let key = keys::require(self.provider)?;
        let body = Request {
            provider: "DeepSeek",
            unauthorized: "DeepSeek rejected the API key; replace it in Settings → Providers",
        }
        .get_json(
            &self.agent,
            BALANCE_URL,
            &[("Authorization", &format!("Bearer {key}"))],
        )?;
        parse_balance(&body)
    }
}

impl UsageProvider for DeepSeekClient {
    fn load_cached_usage_statistics(&mut self, _history_days: u16) -> Result<UsageStatistics> {
        Ok(UsageStatistics::default())
    }

    fn refresh_usage_statistics(&mut self, _history_days: u16) -> Result<UsageStatistics> {
        Ok(UsageStatistics::default())
    }
}

/// `{"is_available":true,"balance_infos":[{"currency":"CNY","total_balance":"110.00",…}]}`
fn parse_balance(body: &Value) -> Result<RateLimits> {
    let Some(infos) = body.get("balance_infos").and_then(Value::as_array) else {
        bail!("DeepSeek returned an unexpected balance response")
    };
    let parsed: Vec<(f64, &str)> = infos
        .iter()
        .filter_map(|info| {
            let total = http::number(info.get("total_balance"))?;
            let currency = info.get("currency").and_then(Value::as_str).unwrap_or("");
            Some((total, currency))
        })
        .collect();
    if !infos.is_empty() && parsed.is_empty() {
        bail!("DeepSeek returned no valid balance amounts")
    }
    let has_positive = parsed.iter().any(|(total, _)| *total > 0.0);
    let balances: Vec<String> = parsed
        .into_iter()
        .filter(|(total, _)| !has_positive || *total > 0.0)
        .map(|(total, currency)| format_amount(total, currency))
        .collect();
    let available = body
        .get("is_available")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let balance = if balances.is_empty() {
        format_amount(0.0, "USD")
    } else {
        balances.join(" + ")
    };
    Ok(RateLimits {
        sampled_at: Utc::now(),
        limit_name: Some("DeepSeek".into()),
        plan_type: (!available).then(|| "Out of balance".into()),
        credits: Credits {
            has_credits: true,
            unlimited: false,
            balance: Some(balance),
        },
        ..RateLimits::default()
    })
}

fn format_amount(amount: f64, currency: &str) -> String {
    match currency {
        "CNY" => format!("¥{amount:.2}"),
        "USD" | "" => format!("${amount:.2}"),
        other => format!("{amount:.2} {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn invalid_balance_is_not_zero() {
        assert!(
            parse_balance(&json!({"balance_infos":[{"currency":"CNY","total_balance":"N/A"}]}))
                .is_err()
        );
    }

    #[test]
    fn balances_become_credits_and_hide_empty_currency_beside_funded_one() {
        let limits = parse_balance(&json!({
            "is_available": true,
            "balance_infos": [
                {"currency": "CNY", "total_balance": "110.00", "granted_balance": "10.00", "topped_up_balance": "100.00"},
                {"currency": "USD", "total_balance": 2.5, "granted_balance": "0", "topped_up_balance": "2.5"}
            ]
        }))
        .unwrap();
        assert!(limits.credits.has_credits);
        assert_eq!(limits.credits.balance.as_deref(), Some("¥110.00 + $2.50"));
        assert_eq!(limits.plan_type, None);

        let cny_only = parse_balance(&json!({
            "is_available": true,
            "balance_infos": [
                {"currency": "USD", "total_balance": "0.00"},
                {"currency": "CNY", "total_balance": "45.60"}
            ]
        }))
        .unwrap();
        assert_eq!(cny_only.credits.balance.as_deref(), Some("¥45.60"));
    }

    #[test]
    fn an_empty_account_reports_zero_and_unavailable() {
        let limits = parse_balance(&json!({"is_available": false, "balance_infos": []})).unwrap();
        assert_eq!(limits.credits.balance.as_deref(), Some("$0.00"));
        assert_eq!(limits.plan_type.as_deref(), Some("Out of balance"));
        assert!(parse_balance(&json!({"error": "x"})).is_err());
    }
}
