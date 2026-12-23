//! API keys Minibar keeps for providers that read quota with one.
//!
//! OpenCode keeps its historical secret slots (`crate::providers::opencode`);
//! the other keyed providers store theirs as `<driver>.api-key`, plus the
//! instance id for additional instances. Every key is sealed by
//! `crate::platform::secrets` and never written to settings.

use anyhow::{Context, Result};

use crate::{
    platform::secrets,
    providers::drivers::{InstallSource, InstallStatus},
    providers::instances::{ProviderId, ProviderInstance},
    providers::registry::ProviderKind,
};

/// Whether Settings offers a single API key (or multi-key list for OpenCode Go)
/// for this driver.
pub fn uses_api_key(driver: ProviderKind) -> bool {
    matches!(
        driver,
        ProviderKind::OpenCodeZen
            | ProviderKind::OpenCodeGo
            | ProviderKind::Copilot
            | ProviderKind::Zai
            | ProviderKind::Kimi
            | ProviderKind::DeepSeek
            | ProviderKind::Groq
    )
}

/// Whether the provider cannot read anything without an API key or a CLI
/// fallback configured through the same key flow.
pub fn requires_api_key(driver: ProviderKind) -> bool {
    matches!(
        driver,
        ProviderKind::Zai | ProviderKind::Kimi | ProviderKind::DeepSeek | ProviderKind::Groq
    )
}

/// Environment variables read when no key is saved in Minibar, in order.
pub fn environment_names(driver: ProviderKind) -> &'static [&'static str] {
    match driver {
        ProviderKind::Zai => &[
            "Z_AI_API_KEY",
            "ZAI_API_KEY",
            "BIGMODEL_API_KEY",
            "ZHIPU_API_KEY",
            "ZHIPUAI_API_KEY",
            "GLM_API_KEY",
        ],
        ProviderKind::Kimi => &["KIMI_CODE_API_KEY", "KIMI_API_KEY"],
        ProviderKind::DeepSeek => &["DEEPSEEK_API_KEY", "DEEPSEEK_KEY"],
        ProviderKind::Groq => &["GROQ_API_KEY"],
        _ => &[],
    }
}

fn is_opencode(driver: ProviderKind) -> bool {
    matches!(driver, ProviderKind::OpenCodeZen | ProviderKind::OpenCodeGo)
}

fn secret_name(provider: ProviderId) -> Result<String> {
    let driver = provider.kind();
    anyhow::ensure!(
        uses_api_key(driver) && !is_opencode(driver),
        "{} does not use an API key",
        driver.display_name()
    );
    Ok(if provider.is_primary() {
        format!("{}.api-key", driver.id())
    } else {
        format!("{}.api-key.{}", driver.id(), provider.id())
    })
}

/// The key saved in Minibar for this instance.
pub fn manual_key(provider: ProviderId) -> Result<Option<String>> {
    if is_opencode(provider.kind()) {
        return crate::providers::opencode::manual_key(provider);
    }
    if !uses_api_key(provider.kind()) {
        return Ok(None);
    }
    secrets::load(&secret_name(provider)?)
}

/// Whether this instance has a non-empty saved key.
pub fn has_saved_key(provider: ProviderId) -> bool {
    manual_key(provider)
        .ok()
        .flatten()
        .is_some_and(|key| !key.trim().is_empty())
}

pub fn save_manual_key(provider: ProviderId, value: Option<&str>) -> Result<()> {
    if is_opencode(provider.kind()) {
        return crate::providers::opencode::save_manual_key(provider, value);
    }
    secrets::save(&secret_name(provider)?, value)
}

/// Replaces the key and captures the previous ciphertext, so a failed
/// settings commit can put it back.
pub(crate) fn apply_manual_key(
    provider: ProviderId,
    value: Option<&str>,
) -> Result<secrets::EncodedRollback> {
    if is_opencode(provider.kind()) {
        return crate::providers::opencode::apply_key(
            provider,
            crate::settings::OpenCodeKeys::LEGACY_KEY_ID,
            value,
        );
    }
    secrets::apply_with_rollback(&[(secret_name(provider)?, value.map(str::to_owned))])
}

/// Deletes the saved secret for a removed keyed-provider instance.
pub(crate) fn forget_secrets(instance: &ProviderInstance) -> Result<()> {
    save_manual_key(instance.provider_id(), None)
}

/// Returns the first non-empty environment variable name and value for `driver`.
pub fn resolve_env(driver: ProviderKind) -> Option<(&'static str, String)> {
    environment_names(driver).iter().find_map(|name| {
        let value = std::env::var(name).ok()?;
        let trimmed = value.trim().to_owned();
        (!trimmed.is_empty()).then_some((*name, trimmed))
    })
}

/// The saved key, else the primary instance's environment variable. Extra
/// instances never fall back to the environment, which would make them read
/// the primary account a second time.
pub fn resolve(provider: ProviderId) -> Result<Option<String>> {
    if let Some(key) = manual_key(provider)?
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
    {
        return Ok(Some(key));
    }
    if !provider.is_primary() {
        return Ok(None);
    }
    Ok(resolve_env(provider.kind()).map(|(_, value)| value))
}

/// Like [`resolve`], failing with a message that says where to add the key.
pub fn require(provider: ProviderId) -> Result<String> {
    resolve(provider)?.with_context(|| {
        format!(
            "{} needs an API key; add it in Settings → Providers",
            provider.kind().display_name()
        )
    })
}

/// Shared installation status check for keyed providers.
pub(crate) fn detect_api_key_provider(
    instance: &ProviderInstance,
    fallback_detail: Option<&'static str>,
) -> InstallStatus {
    let provider = instance.provider_id();
    let detail = if has_saved_key(provider) {
        Some(crate::i18n::tr("saved-api-key"))
    } else if provider.is_primary() && resolve_env(instance.driver).is_some() {
        Some(crate::i18n::tr("api-key-from-the-environment"))
    } else if provider.is_primary() {
        fallback_detail
    } else {
        None
    };
    InstallStatus {
        app: detail.map(Into::into),
        used: detail.map(|_| InstallSource::App),
        ..InstallStatus::none(instance)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyed_drivers_get_their_own_secret_slots() {
        let zai = ProviderId::primary(ProviderKind::Zai);
        assert_eq!(secret_name(zai).unwrap(), "zai.api-key");
        let work = ProviderId::new(ProviderKind::DeepSeek, "deepseek-work");
        assert_eq!(secret_name(work).unwrap(), "deepseek.api-key.deepseek-work");
        let groq = ProviderId::primary(ProviderKind::Groq);
        assert_eq!(secret_name(groq).unwrap(), "groq.api-key");
        assert!(secret_name(ProviderId::primary(ProviderKind::Zed)).is_err());
        assert!(secret_name(ProviderId::primary(ProviderKind::OpenCodeZen)).is_err());
    }

    #[test]
    fn key_requirements_match_the_drivers() {
        for driver in ProviderKind::ALL {
            if requires_api_key(driver) {
                assert!(uses_api_key(driver), "{driver:?}");
                assert!(!environment_names(driver).is_empty(), "{driver:?}");
            }
        }
        assert!(uses_api_key(ProviderKind::Copilot));
        assert!(!requires_api_key(ProviderKind::Copilot));
        assert!(uses_api_key(ProviderKind::Groq));
        assert!(requires_api_key(ProviderKind::Groq));
        assert!(!uses_api_key(ProviderKind::Zed));
    }
}
