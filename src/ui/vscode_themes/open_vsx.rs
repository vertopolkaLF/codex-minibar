//! Open VSX (open-vsx.org) theme search and install.

use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::Duration,
};

use anyhow::{Context, Result};
use serde::Deserialize;

use super::ThemeSource;

const API: &str = "https://open-vsx.org/api";
/// Results shown per search.
const PAGE_SIZE: usize = 30;
/// Hits requested per search: filtering out non-color-theme packages
/// (icon packs especially) drops some.
const SEARCH_SIZE: u32 = 50;
const MANIFEST_WORKERS: usize = 16;
const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
/// Theme packages are small; this only stops a runaway download.
const MAX_VSIX_BYTES: u64 = 100 * 1024 * 1024;
/// Extension icons are 128-256 px images.
const MAX_ICON_BYTES: u64 = 2 * 1024 * 1024;

/// One search hit from the registry's Themes category.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extension {
    pub namespace: String,
    pub name: String,
    pub version: String,
    pub display_name: String,
    pub description: String,
    pub download_count: u64,
    pub verified: bool,
    /// Extension logo, when the package ships one.
    pub icon_url: Option<String>,
    download_url: String,
    pub(crate) theme_count: Option<usize>,
}

impl Extension {
    pub(crate) fn version_key(&self) -> String {
        format!("{}@{}", self.key(), self.version)
    }

    /// `namespace.name`, the prefix of every theme id it installs.
    pub fn key(&self) -> String {
        format!("{}.{}", self.namespace, self.name).to_lowercase()
    }
}

#[derive(Deserialize)]
struct SearchResponse {
    #[serde(default)]
    extensions: Vec<RawExtension>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawExtension {
    namespace: String,
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    download_count: u64,
    #[serde(default)]
    verified: bool,
    #[serde(default)]
    deprecated: bool,
    #[serde(default)]
    files: Files,
}

#[derive(Deserialize)]
struct Manifest {
    #[serde(default)]
    contributes: Contributes,
}

#[derive(Default, Deserialize)]
struct Contributes {
    /// Color themes; icon packs use `iconThemes` / `productIconThemes`.
    #[serde(default)]
    themes: Vec<serde_json::Value>,
    #[serde(default)]
    languages: Vec<serde_json::Value>,
    #[serde(default)]
    debuggers: Vec<serde_json::Value>,
}

impl Contributes {
    /// A color theme package, not a language tool that bundles a theme.
    fn is_color_theme(&self) -> bool {
        !self.themes.is_empty() && self.languages.is_empty() && self.debuggers.is_empty()
    }
}

#[derive(Default, Deserialize)]
struct Files {
    #[serde(default)]
    download: Option<String>,
    #[serde(default)]
    icon: Option<String>,
}

/// Shared so its connection pool keeps TLS sessions to the registry warm
/// across the many small manifest and icon requests.
fn agent() -> ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(build_agent).clone()
}

fn build_agent() -> ureq::Agent {
    crate::platform::net::native_tls_agent()
        .max_idle_connections_per_host(MANIFEST_WORKERS)
        .timeout_connect(Duration::from_secs(10))
        .timeout(Duration::from_secs(60))
        .user_agent(concat!("codex-minibar/", env!("CARGO_PKG_VERSION")))
        .build()
}

/// A short reason for a failed request. ureq's own message leads with the
/// full request URL, which is noise in a settings row.
fn describe(error: ureq::Error) -> anyhow::Error {
    match error {
        ureq::Error::Status(code, _) => anyhow::anyhow!("Open VSX answered with HTTP {code}"),
        ureq::Error::Transport(transport) => {
            let detail = transport
                .message()
                .map(str::to_owned)
                .or_else(|| std::error::Error::source(&transport).map(ToString::to_string));
            match detail {
                Some(detail) => anyhow::anyhow!("{}: {detail}", transport.kind()),
                None => anyhow::anyhow!("{}", transport.kind()),
            }
        }
    }
}

/// Color theme extensions matching `query`; the most downloaded first when
/// the query is empty.
pub fn search(query: &str) -> Result<Vec<Extension>> {
    let query = query.trim();
    let size = SEARCH_SIZE.to_string();
    let mut request = agent()
        .get(&format!("{API}/-/search"))
        .query("category", "Themes")
        .query("size", &size)
        .query("includeAllVersions", "false");
    request = if query.is_empty() {
        request
            .query("sortBy", "downloadCount")
            .query("sortOrder", "desc")
    } else {
        request.query("query", query).query("sortBy", "relevance")
    };
    let body = request
        .call()
        .map_err(describe)?
        .into_string()
        .context("the Open VSX response was interrupted")?;
    let response: SearchResponse =
        serde_json::from_str(&body).context("Open VSX returned an unexpected response")?;
    let extensions = response
        .extensions
        .into_iter()
        .filter(|raw| !raw.deprecated)
        .filter_map(|raw| {
            let download_url = raw
                .files
                .download
                .filter(|url| url.starts_with("https://"))?;
            Some(Extension {
                display_name: raw
                    .display_name
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or_else(|| raw.name.clone()),
                description: raw.description.unwrap_or_default(),
                namespace: raw.namespace,
                name: raw.name,
                version: raw.version,
                download_count: raw.download_count,
                verified: raw.verified,
                icon_url: raw.files.icon.filter(|url| url.starts_with("https://")),
                download_url,
                theme_count: None,
            })
        })
        .collect::<Vec<_>>();
    Ok(color_theme_extensions(extensions))
}

/// The Themes category also lists icon packs, product icon themes and the
/// odd extension that bundles a theme as an extra (PowerShell); keep only
/// packages whose manifest contributes color themes. Manifests are fetched
/// in parallel; one that cannot be read falls back to the extension's name.
fn color_theme_extensions(extensions: Vec<Extension>) -> Vec<Extension> {
    let verdicts = std::thread::scope(|scope| {
        let workers = extensions
            .chunks(extensions.len().div_ceil(MANIFEST_WORKERS).max(1))
            .map(|chunk| {
                scope.spawn(move || {
                    chunk
                        .iter()
                        .map(contributes_color_themes)
                        .collect::<Vec<_>>()
                })
            })
            .collect::<Vec<_>>();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap_or_default())
            .collect::<Vec<_>>()
    });
    extensions
        .into_iter()
        .zip(verdicts.into_iter().chain(std::iter::repeat((true, None))))
        .filter_map(|(mut extension, (keep, count))| {
            extension.theme_count = count;
            keep.then_some(extension)
        })
        .take(PAGE_SIZE)
        .collect()
}

/// Verdicts per package version; manifests never change once published.
type ManifestVerdicts = Mutex<HashMap<String, (bool, Option<usize>)>>;
fn manifest_verdicts() -> &'static ManifestVerdicts {
    static VERDICTS: OnceLock<ManifestVerdicts> = OnceLock::new();
    VERDICTS.get_or_init(Default::default)
}

fn contributes_color_themes(extension: &Extension) -> (bool, Option<usize>) {
    let key = extension.version_key();
    let known = manifest_verdicts()
        .lock()
        .ok()
        .and_then(|verdicts| verdicts.get(&key).copied());
    if let Some(known) = known {
        return known;
    }
    // The manifest sits beside the package: `.../<version>/file/package.json`.
    let Some((base, _)) = extension.download_url.rsplit_once('/') else {
        return (true, None);
    };
    let url = format!("{base}/package.json");
    // One retry: a flaky connection drops the odd request out of the burst.
    let verdict = (0..2).find_map(|_| fetch_manifest(&url)).map(|manifest| {
        (
            manifest.contributes.is_color_theme(),
            Some(manifest.contributes.themes.len()),
        )
    });
    match verdict {
        Some(verdict) => {
            if let Ok(mut verdicts) = manifest_verdicts().lock() {
                verdicts.insert(key, verdict);
            }
            verdict
        }
        None => (!looks_like_icon_pack(extension), None),
    }
}

fn fetch_manifest(url: &str) -> Option<Manifest> {
    let response = agent().get(url).call().ok()?;
    let body = crate::platform::net::read_limited(response, MAX_MANIFEST_BYTES).ok()??;
    serde_json::from_slice(&body).ok()
}

/// Best guess when the manifest is unreachable: icon packs name themselves
/// after their icons ("Material Product Icons", "vscode-icons").
fn looks_like_icon_pack(extension: &Extension) -> bool {
    [&extension.name, &extension.display_name]
        .iter()
        .any(|name| name.to_lowercase().contains("icon"))
}

/// Download `extension` and install every color theme it contributes.
pub fn install(extension: &Extension) -> Result<Vec<String>> {
    super::install(download(extension)?)
}

/// The color themes `extension` contributes, parsed in memory without
/// touching the library, for previews.
pub fn download(extension: &Extension) -> Result<Vec<super::VsCodeTheme>> {
    let response = agent()
        .get(&extension.download_url)
        .call()
        .map_err(describe)
        .with_context(|| format!("could not download {}", extension.display_name))?;
    let bytes = crate::platform::net::read_limited(response, MAX_VSIX_BYTES)
        .context("the download was interrupted")?
        .with_context(|| {
            format!(
                "{} is too large to be a theme package",
                extension.display_name
            )
        })?;
    super::themes_from_vsix(
        &bytes,
        ThemeSource::OpenVsx {
            namespace: extension.namespace.clone(),
            name: extension.name.clone(),
            version: extension.version.clone(),
        },
    )
}

/// The raw bytes of an extension icon.
pub fn fetch_icon(url: &str) -> Result<Vec<u8>> {
    let response = agent().get(url).call().map_err(describe)?;
    crate::platform::net::read_limited(response, MAX_ICON_BYTES)
        .context("the icon download was interrupted")?
        .context("the icon is too large")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_identity_changes_when_the_package_is_updated() {
        let mut extension = Extension {
            namespace: "Publisher".into(),
            name: "Example".into(),
            version: "1".into(),
            display_name: "Example".into(),
            description: String::new(),
            download_count: 0,
            verified: false,
            icon_url: None,
            download_url: String::new(),
            theme_count: Some(2),
        };
        let v1 = extension.version_key();
        extension.version = "2".into();
        assert_eq!(extension.key(), "publisher.example");
        assert_ne!(extension.version_key(), v1);
    }

    /// Live registry round trip without touching the installed library:
    /// `cargo test --lib open_vsx -- --ignored`.
    #[test]
    #[ignore = "needs network access to open-vsx.org"]
    fn searches_and_parses_a_live_theme_package() {
        let results = search("one dark pro").unwrap();
        let extension = results
            .iter()
            .find(|extension| extension.key() == "zhuangtongfa.material-theme")
            .expect("One Dark Pro is listed");
        let themes = download(extension).unwrap();
        assert!(themes.len() >= 3);
        assert!(themes.iter().all(|theme| theme.kind.is_dark()));
        assert!(themes[0].color("editor.background").is_some());
        let icon = fetch_icon(extension.icon_url.as_deref().expect("has an icon")).unwrap();
        assert!(icon.starts_with(b"\x89PNG"));
        let popular = search("").unwrap();
        assert!(!popular.is_empty());
        for gone in ["pkief.material-icon-theme", "ms-vscode.powershell"] {
            assert!(
                popular.iter().all(|extension| extension.key() != gone),
                "{gone}"
            );
        }
        assert!(
            popular
                .iter()
                .any(|extension| extension.key() == "zhuangtongfa.material-theme")
        );
    }
}
