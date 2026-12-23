//! GroqCloud API rate limits read from chat-completion response headers.
//!
//! Groq exposes no public usage-summary endpoint for standard API keys; each
//! `POST /openai/v1/chat/completions` response carries `x-ratelimit-*` headers
//! for the requested model. A minimal `max_completion_tokens: 1` probe reads
//! those headers and costs one request, so the default refresh interval is 30
//! minutes.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};

use crate::{
    providers::drivers::{Credential, Driver, InstallStatus, SettingsCopy, Sources},
    providers::http,
    providers::instances::{ProviderId, ProviderInstance},
    providers::keys,
    providers::worker::{LimitProvider, UsageProvider, WorkerHandle, WorkerOptions, start_worker},
    quota::limits::{AdditionalLimit, LimitWindow, RateLimits, UsageAmount},
    usage::UsageStatistics,
};

pub const DEFAULT_MODEL: &str = "llama-3.1-8b-instant";
const CHAT_COMPLETIONS_URL: &str = "https://api.groq.com/openai/v1/chat/completions";
const DAILY_TOKENS_LIMIT_ID: &str = "daily-tokens";
const DAY_MINUTES: u32 = 24 * 60;
const MINUTE_MINUTES: u32 = 1;

pub(crate) static DRIVER: Driver = Driver {
    start: start_groq_worker,
    detect,
    sources: Sources::APP,
    copy: settings_copy,
    forget_secrets: Some(keys::forget_secrets),
    consume_reset: None,
};

fn start_groq_worker(instance: &ProviderInstance, options: WorkerOptions) -> Result<WorkerHandle> {
    let model = instance
        .groq_model
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(DEFAULT_MODEL)
        .to_owned();
    let client = GroqClient::new(instance.provider_id(), model);
    Ok(start_worker(client.clone(), client, None, options))
}

fn detect(instance: &ProviderInstance) -> InstallStatus {
    keys::detect_api_key_provider(instance, None)
}

fn settings_copy() -> SettingsCopy {
    SettingsCopy {
        found: crate::i18n::tr("found-an-api-key"),
        not_found: crate::i18n::tr("add-its-api-key-in-providers-after-setup"),
        credential: Credential::ApiKey,
        binary_source: None,
        ..SettingsCopy::new(crate::i18n::tr("groq-provider-description"))
    }
}

#[derive(Clone)]
struct GroqClient {
    agent: ureq::Agent,
    provider: ProviderId,
    model: String,
    rate_limited: Arc<AtomicBool>,
}

impl GroqClient {
    fn new(provider: ProviderId, model: String) -> Self {
        Self {
            agent: http::agent(),
            provider,
            model,
            rate_limited: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl LimitProvider for GroqClient {
    fn read_limits(&mut self) -> Result<RateLimits> {
        let key = keys::require(self.provider)?;
        let payload = json!({
            "model": self.model,
            "messages": [{"role": "user", "content": "."}],
            "max_completion_tokens": 1,
        });
        let result = self
            .agent
            .post(CHAT_COMPLETIONS_URL)
            .set("Accept", "application/json")
            .set("Content-Type", "application/json")
            .set("User-Agent", "Codex Minibar")
            .set("Authorization", &format!("Bearer {key}"))
            .send_string(&payload.to_string());
        let now = Utc::now();
        match result {
            Ok(response) => {
                let limits = parse_response_headers(&response, &self.model, now);
                if limits.primary.is_empty()
                    && limits.secondary.is_empty()
                    && limits.additional_limits.is_empty()
                {
                    bail!("Groq returned no rate-limit headers for {}", self.model)
                }
                Ok(limits)
            }
            Err(ureq::Error::Status(401 | 403, _)) => {
                bail!("Groq rejected the API key; replace it in Settings → Providers")
            }
            Err(ureq::Error::Status(429, response)) => {
                self.rate_limited.store(true, Ordering::Relaxed);
                let limits = parse_response_headers(&response, &self.model, now);
                if !limits.primary.is_empty()
                    || !limits.secondary.is_empty()
                    || !limits.additional_limits.is_empty()
                {
                    Ok(limits)
                } else {
                    Err(crate::platform::net::rate_limit_error(
                        "Groq quota request was rate limited (HTTP 429).",
                    ))
                }
            }
            Err(ureq::Error::Status(status, response)) => {
                let body = response.into_string().unwrap_or_default();
                if let Some(message) = extract_error_message(&body) {
                    bail!("Groq request failed (HTTP {status}): {message}")
                }
                bail!("Groq request failed with HTTP {status}")
            }
            Err(error) => Err(error).context("request Groq quota"),
        }
    }

    fn take_rate_limit_response(&mut self) -> bool {
        self.rate_limited.swap(false, Ordering::Relaxed)
    }
}

impl UsageProvider for GroqClient {
    fn load_cached_usage_statistics(&mut self, _history_days: u16) -> Result<UsageStatistics> {
        Ok(UsageStatistics::default())
    }

    fn refresh_usage_statistics(&mut self, _history_days: u16) -> Result<UsageStatistics> {
        Ok(UsageStatistics::default())
    }
}

fn extract_error_message(body: &str) -> Option<String> {
    let parsed: Value = serde_json::from_str(body).ok()?;
    parsed
        .pointer("/error/message")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|message| !message.is_empty())
        .map(str::to_owned)
}

fn parse_response_headers(
    response: &ureq::Response,
    model: &str,
    now: DateTime<Utc>,
) -> RateLimits {
    parse_headers(|name| response.header(name), model, now)
}

fn parse_window<'a>(
    header: impl Fn(&str) -> Option<&'a str>,
    limit_key: &str,
    remaining_key: &str,
    reset_key: &str,
    duration_minutes: u32,
    now: DateTime<Utc>,
) -> Option<(LimitWindow, Option<UsageAmount>)> {
    let limit: f64 = header(limit_key)?.trim().parse().ok()?;
    let remaining: f64 = header(remaining_key)?.trim().parse().ok()?;
    if !limit.is_finite() || !remaining.is_finite() || limit <= 0.0 {
        return None;
    }
    let used = (limit - remaining.max(0.0)).max(0.0);
    let resets_at = header(reset_key)
        .and_then(parse_duration)
        .map(|duration| now + duration);
    Some((
        LimitWindow {
            used_percent: http::percent(used, limit),
            resets_at,
            duration_minutes: Some(duration_minutes),
        },
        Some(UsageAmount { used, limit }),
    ))
}

fn parse_headers<'a>(
    header: impl Fn(&str) -> Option<&'a str>,
    model: &str,
    now: DateTime<Utc>,
) -> RateLimits {
    let requests = parse_window(
        &header,
        "x-ratelimit-limit-requests-day",
        "x-ratelimit-remaining-requests-day",
        "x-ratelimit-reset-requests-day",
        DAY_MINUTES,
        now,
    )
    .or_else(|| {
        parse_window(
            &header,
            "x-ratelimit-limit-requests",
            "x-ratelimit-remaining-requests",
            "x-ratelimit-reset-requests",
            DAY_MINUTES,
            now,
        )
    });
    let tokens = parse_window(
        &header,
        "x-ratelimit-limit-tokens",
        "x-ratelimit-remaining-tokens",
        "x-ratelimit-reset-tokens",
        MINUTE_MINUTES,
        now,
    );
    let daily_tokens = parse_window(
        &header,
        "x-ratelimit-limit-tokens-day",
        "x-ratelimit-remaining-tokens-day",
        "x-ratelimit-reset-tokens-day",
        DAY_MINUTES,
        now,
    );
    let (primary, primary_usage_amount) = match requests {
        Some((window, amount)) => (window, amount),
        None => (LimitWindow::default(), None),
    };
    let (secondary, secondary_usage_amount) = match tokens {
        Some((window, amount)) => (window, amount),
        None => (LimitWindow::default(), None),
    };
    RateLimits {
        primary,
        secondary,
        primary_usage_amount,
        secondary_usage_amount,
        sampled_at: now,
        plan_type: Some(model.to_owned()),
        limit_name: Some("Groq".into()),
        additional_limits: daily_tokens
            .map(|(window, _)| AdditionalLimit {
                id: DAILY_TOKENS_LIMIT_ID.into(),
                title: "Daily tokens".into(),
                window,
            })
            .into_iter()
            .collect(),
        ..RateLimits::default()
    }
}

/// Parses Go-style durations (`2m59.56s`, `14h12m`, `500ms`, `1d2h`) and plain
/// seconds (`42`).
fn parse_duration(raw: &str) -> Option<Duration> {
    let text = raw.trim();
    if text.is_empty() {
        return None;
    }
    if let Ok(seconds) = text.parse::<f64>() {
        return (seconds.is_finite() && seconds >= 0.0)
            .then(|| Duration::milliseconds((seconds * 1000.0).round() as i64));
    }
    let mut total_ms = 0.0_f64;
    let mut rest = text;
    let mut matched = false;
    while !rest.is_empty() {
        let num_end = rest
            .find(|ch: char| !ch.is_ascii_digit() && ch != '.')
            .unwrap_or(rest.len());
        if num_end == 0 {
            return None;
        }
        let value: f64 = rest[..num_end].parse().ok()?;
        rest = &rest[num_end..];
        let unit_end = rest
            .find(|ch: char| ch.is_ascii_digit() || ch == '.')
            .unwrap_or(rest.len());
        let unit = &rest[..unit_end];
        rest = &rest[unit_end..];
        let multiplier_ms = match unit {
            "ms" => 1.0,
            "s" => 1_000.0,
            "m" => 60_000.0,
            "h" => 3_600_000.0,
            "d" => 86_400_000.0,
            _ => return None,
        };
        total_ms += value * multiplier_ms;
        matched = true;
    }
    (matched && total_ms.is_finite() && total_ms >= 0.0)
        .then(|| Duration::milliseconds(total_ms.round() as i64))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-23T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn parses_standard_and_day_rate_limit_headers() {
        let headers = HashMap::from([
            ("x-ratelimit-limit-requests", "14400"),
            ("x-ratelimit-remaining-requests", "10800"),
            ("x-ratelimit-reset-requests", "2m30s"),
            ("x-ratelimit-limit-tokens", "6000"),
            ("x-ratelimit-remaining-tokens", "4500"),
            ("x-ratelimit-reset-tokens", "15s"),
        ]);
        let limits = parse_headers(|name| headers.get(name).copied(), DEFAULT_MODEL, now());
        assert_eq!(limits.primary.used_percent, Some(25));
        assert_eq!(
            limits.primary.resets_at,
            Some(now() + Duration::seconds(150))
        );
        assert_eq!(
            limits.primary_usage_amount,
            Some(UsageAmount {
                used: 3600.0,
                limit: 14400.0
            })
        );
        assert_eq!(limits.secondary.used_percent, Some(25));
        assert_eq!(
            limits.secondary.resets_at,
            Some(now() + Duration::seconds(15))
        );
        assert_eq!(limits.plan_type.as_deref(), Some(DEFAULT_MODEL));
        assert!(limits.additional_limits.is_empty());

        let day_headers = HashMap::from([
            ("x-ratelimit-limit-requests", "30"),
            ("x-ratelimit-remaining-requests", "25"),
            ("x-ratelimit-limit-requests-day", "1000"),
            ("x-ratelimit-remaining-requests-day", "500"),
            ("x-ratelimit-reset-requests-day", "14h12m"),
            ("x-ratelimit-limit-tokens-day", "500000"),
            ("x-ratelimit-remaining-tokens-day", "250000"),
        ]);
        let limits = parse_headers(|name| day_headers.get(name).copied(), "llama3-70b", now());
        assert_eq!(limits.primary.used_percent, Some(50));
        assert_eq!(
            limits.primary_usage_amount,
            Some(UsageAmount {
                used: 500.0,
                limit: 1000.0
            })
        );
        assert_eq!(
            limits.primary.resets_at,
            Some(now() + Duration::minutes(14 * 60 + 12))
        );
        assert_eq!(limits.additional_limits.len(), 1);
        assert_eq!(limits.additional_limits[0].id, DAILY_TOKENS_LIMIT_ID);
        assert_eq!(limits.additional_limits[0].window.used_percent, Some(50));
    }

    #[test]
    fn parses_exhausted_headers_and_durations_and_error_messages() {
        let exhausted = HashMap::from([
            ("x-ratelimit-limit-requests", "1000"),
            ("x-ratelimit-remaining-requests", "0"),
            ("x-ratelimit-reset-requests", "2m59.56s"),
        ]);
        let limits = parse_headers(|name| exhausted.get(name).copied(), DEFAULT_MODEL, now());
        assert_eq!(limits.primary.used_percent, Some(100));
        assert_eq!(
            limits.primary.resets_at,
            Some(now() + Duration::milliseconds(179_560))
        );

        assert_eq!(parse_duration("500ms"), Some(Duration::milliseconds(500)));
        assert_eq!(parse_duration("42"), Some(Duration::seconds(42)));
        assert_eq!(parse_duration("1d2h"), Some(Duration::hours(26)));
        assert_eq!(parse_duration("bad"), None);
        assert_eq!(parse_duration(""), None);

        assert_eq!(
            extract_error_message(r#"{"error":{"message":"model not found"}}"#).as_deref(),
            Some("model not found")
        );
        assert_eq!(extract_error_message("not json"), None);
    }
}
