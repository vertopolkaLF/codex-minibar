//! The client identity Minibar sends with quota requests.
//!
//! The quota summary leaves out groups whose models the calling client
//! version cannot run, so an outdated identity silently loses a whole model
//! family (Gemini 4 hid the Gemini group from `hub/2.9.1`). Minibar names the
//! installed `agy` release instead, and never one older than a release known
//! to see every group.

use std::{
    cmp::Ordering,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use crate::providers::support;

/// An `agy` release that sees every quota group. Used when the installed
/// release cannot be read or is older than this.
const KNOWN_VERSION: &str = "1.5.18";
const VERSION_TIMEOUT: Duration = Duration::from_secs(10);

pub(super) struct ClientIdentity {
    cli_folder: Option<PathBuf>,
    probed: Option<(Stamp, String)>,
}

/// What the probe saw of the launcher; `agy` updates itself in place, so a
/// changed file is probed again.
#[derive(PartialEq)]
struct Stamp {
    path: PathBuf,
    modified: Option<SystemTime>,
    len: u64,
}

impl Stamp {
    fn of(path: PathBuf) -> Self {
        let metadata = std::fs::metadata(&path).ok();
        Self {
            modified: metadata.as_ref().and_then(|meta| meta.modified().ok()),
            len: metadata.map_or(0, |meta| meta.len()),
            path,
        }
    }
}

impl ClientIdentity {
    pub(super) fn new(cli_folder: Option<PathBuf>) -> Self {
        Self {
            cli_folder,
            probed: None,
        }
    }

    pub(super) fn user_agent(&mut self) -> String {
        let Some(path) = super::cli_available(self.cli_folder.as_deref()) else {
            self.probed = None;
            return user_agent(None);
        };
        let stamp = Stamp::of(path);
        if let Some((seen, agent)) = &self.probed
            && *seen == stamp
        {
            return agent.clone();
        }
        let installed = probe_version(&stamp.path);
        let agent = user_agent(installed.as_deref());
        crate::platform::logger::info(format!(
            "Antigravity client identity: {agent} (agy reports {})",
            installed.as_deref().unwrap_or("no version")
        ));
        self.probed = Some((stamp, agent.clone()));
        agent
    }
}

fn probe_version(program: &Path) -> Option<String> {
    support::cli_stdout(program, &["--version"], VERSION_TIMEOUT)
        .as_deref()
        .and_then(parse_version)
}

/// The first dotted number in `agy --version` output, such as `1.5.18` in
/// `1.5.18`, `agy 1.5.18` or `v1.5.18`.
fn parse_version(output: &str) -> Option<String> {
    output
        .split_whitespace()
        .map(|token| token.trim_start_matches(['v', 'V']))
        .find(|token| {
            token.contains('.')
                && token
                    .split('.')
                    .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        })
        .map(str::to_owned)
}

fn compare_versions(left: &str, right: &str) -> Ordering {
    let parts = |version: &str| {
        version
            .split('.')
            .map(|part| part.parse::<u64>().unwrap_or_default())
            .collect::<Vec<_>>()
    };
    let (left, right) = (parts(left), parts(right));
    let width = left.len().max(right.len());
    let padded = |parts: Vec<u64>| {
        let mut parts = parts;
        parts.resize(width, 0);
        parts
    };
    padded(left).cmp(&padded(right))
}

fn user_agent(installed: Option<&str>) -> String {
    let version = installed
        .filter(|version| compare_versions(version, KNOWN_VERSION) != Ordering::Less)
        .unwrap_or(KNOWN_VERSION);
    format!("antigravity/cli/{version} {}/{}", go_os(), go_arch())
}

/// `agy` is a Go binary and names its platform as Go does.
fn go_os() -> &'static str {
    match std::env::consts::OS {
        "macos" => "darwin",
        os => os,
    }
}

fn go_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "x86" => "386",
        arch => arch,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_version_from_agy_output() {
        assert_eq!(parse_version("1.5.18\n").as_deref(), Some("1.5.18"));
        assert_eq!(parse_version("agy v1.6.0 (abc)").as_deref(), Some("1.6.0"));
        assert_eq!(parse_version("agy dev build"), None);
        assert_eq!(parse_version("1."), None);
    }

    #[test]
    fn never_names_a_release_older_than_the_known_one() {
        let platform = format!("{}/{}", go_os(), go_arch());
        assert_eq!(
            user_agent(Some("1.6.2")),
            format!("antigravity/cli/1.6.2 {platform}")
        );
        assert_eq!(
            user_agent(Some("1.5.9")),
            format!("antigravity/cli/{KNOWN_VERSION} {platform}")
        );
        assert_eq!(
            user_agent(None),
            format!("antigravity/cli/{KNOWN_VERSION} {platform}")
        );
        assert_eq!(compare_versions("1.10", "1.9.9"), Ordering::Greater);
        assert_eq!(compare_versions("1.5", "1.5.0"), Ordering::Equal);
    }
}
