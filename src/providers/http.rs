//! JSON requests and parsing helpers shared by provider drivers.

use std::time::Duration;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde_json::Value;

pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

pub(crate) fn agent() -> ureq::Agent {
    crate::platform::net::native_tls_agent()
        .timeout(REQUEST_TIMEOUT)
        .build()
}

/// What a 401 or 403 means for this provider, e.g. "the API key was rejected".
pub(crate) struct Request<'a> {
    pub(crate) provider: &'a str,
    pub(crate) unauthorized: &'a str,
}

impl Request<'_> {
    /// GETs `url` with `headers` and parses the JSON body. Default `Accept`
    /// and `User-Agent` headers are set before caller `headers` so a driver
    /// can override them when an endpoint expects a specific client string.
    pub(crate) fn get_json(
        &self,
        agent: &ureq::Agent,
        url: &str,
        headers: &[(&str, &str)],
    ) -> Result<Value> {
        let mut request = agent
            .get(url)
            .set("Accept", "application/json")
            .set("User-Agent", "Codex Minibar");
        for (name, value) in headers {
            request = request.set(name, value);
        }
        let subject = format!("{} quota", self.provider);
        let response =
            crate::platform::net::provider_response(request.call(), &subject, self.unauthorized)?;
        let body = response
            .into_string()
            .with_context(|| format!("read {} quota response", self.provider))?;
        serde_json::from_str(&body)
            .with_context(|| format!("{} returned an unexpected quota response", self.provider))
    }
}

/// A number that providers send as a JSON number or a numeric string.
pub(crate) fn number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
    .filter(|value: &f64| value.is_finite())
}

/// A whole percentage from a used share, clamped to 0–100.
pub(crate) fn percent(used: f64, limit: f64) -> Option<u8> {
    (limit > 0.0).then(|| (used / limit * 100.0).clamp(0.0, 100.0).round() as u8)
}

/// An RFC 3339 timestamp or epoch seconds/milliseconds.
pub(crate) fn timestamp(value: Option<&Value>) -> Option<DateTime<Utc>> {
    match value? {
        Value::String(text) => {
            let text = text.trim();
            DateTime::parse_from_rfc3339(text)
                .ok()
                .map(|parsed| parsed.with_timezone(&Utc))
                .or_else(|| text.parse::<i64>().ok().and_then(epoch))
        }
        Value::Number(number) => number.as_i64().and_then(epoch),
        _ => None,
    }
}

fn epoch(value: i64) -> Option<DateTime<Utc>> {
    if value <= 0 {
        return None;
    }
    if value > 100_000_000_000 {
        DateTime::from_timestamp_millis(value)
    } else {
        DateTime::from_timestamp(value, 0)
    }
}

/// Formats identifiers like `zed_pro` or `individual_pro` as `Zed Pro` or
/// `Individual Pro`.
pub(crate) fn title_case(raw: &str) -> String {
    raw.split(['_', ' '])
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut characters = word.chars();
            characters.next().map_or_else(String::new, |first| {
                first.to_uppercase().collect::<String>() + &characters.as_str().to_lowercase()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn numbers_and_timestamps_accept_both_encodings() {
        assert_eq!(number(Some(&json!(12.5))), Some(12.5));
        assert_eq!(number(Some(&json!(" 7 "))), Some(7.0));
        assert_eq!(number(Some(&json!("x"))), None);
        assert_eq!(number(None), None);
        assert_eq!(percent(30.0, 120.0), Some(25));
        assert_eq!(percent(500.0, 100.0), Some(100));
        assert_eq!(percent(1.0, 0.0), None);

        let expected = DateTime::parse_from_rfc3339("2026-11-02T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(
            timestamp(Some(&json!("2026-11-02T10:00:00Z"))),
            Some(expected)
        );
        assert_eq!(
            timestamp(Some(&json!(expected.timestamp()))),
            Some(expected)
        );
        assert_eq!(
            timestamp(Some(&json!(expected.timestamp_millis()))),
            Some(expected)
        );
        assert_eq!(timestamp(Some(&json!(0))), None);
    }

    #[test]
    fn title_case_formats_underscore_identifiers() {
        assert_eq!(title_case("zed_pro"), "Zed Pro");
        assert_eq!(title_case("individual_pro"), "Individual Pro");
        assert_eq!(title_case("  free  "), "Free");
        assert_eq!(title_case(""), "");
    }
}
