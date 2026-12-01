//! Follows the Antigravity accounts signed in to T3 Code: each one T3 Code
//! lists that Minibar does not read yet becomes an Antigravity instance on
//! that profile, named as in T3 Code.
//!
//! T3 Code keeps each account in `<T3CODE_HOME>/userdata/providers/
//! antigravity/<sha256 of its instance id>` and lists the instances, with
//! their names, in `<T3CODE_HOME>/userdata/settings.json`. Only accounts that
//! are enabled there and signed in are added. Minibar never removes or renames
//! an instance on its own: its history stays until the user deletes it.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Condvar, LazyLock, Mutex},
    thread,
    time::Duration,
};

use anyhow::{Context, Result};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{
    providers::instances::{InstanceSource, ProviderInstance},
    providers::registry::ProviderKind,
    settings::Settings,
};

/// How often T3 Code is checked for new accounts while following is on.
const INTERVAL: Duration = Duration::from_secs(60);

/// T3 Code's instance id for its first Antigravity account.
const T3_DEFAULT_ID: &str = "antigravity";

#[derive(Default)]
struct State {
    enabled: bool,
    started: bool,
    /// A check is due now rather than at the next interval.
    due: bool,
}

static STATE: LazyLock<(Mutex<State>, Condvar)> =
    LazyLock::new(|| (Mutex::new(State::default()), Condvar::new()));

/// One Antigravity account signed in to T3 Code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct T3Account {
    /// The name T3 Code shows, without its leading "Antigravity".
    pub(crate) name: String,
    /// The account's GEMINI_HOME.
    pub(crate) folder: PathBuf,
}

impl T3Account {
    fn instance(&self) -> ProviderInstance {
        ProviderInstance {
            source: InstanceSource::ConfigFolder {
                path: Some(self.folder.clone()),
            },
            ..ProviderInstance::new(ProviderKind::Antigravity, self.name.clone())
        }
    }
}

/// Applies the "follow T3 Code accounts" setting: turning it on checks at
/// once and then every [`INTERVAL`]; every settings commit checks again.
pub fn apply(enabled: bool) {
    let (state, signal) = &*STATE;
    let mut state = state.lock().unwrap_or_else(|error| error.into_inner());
    state.enabled = enabled;
    if !enabled {
        return;
    }
    state.due = true;
    if !state.started {
        state.started = true;
        let spawned = thread::Builder::new()
            .name("t3-code-accounts".into())
            .spawn(follow);
        if let Err(error) = spawned {
            state.started = false;
            crate::platform::logger::info(format!(
                "could not start following T3 Code accounts: {error}"
            ));
        }
    }
    signal.notify_one();
}

fn follow() {
    let (state, signal) = &*STATE;
    loop {
        {
            let mut guard = state.lock().unwrap_or_else(|error| error.into_inner());
            while !guard.due {
                let (next, timeout) = signal
                    .wait_timeout(guard, INTERVAL)
                    .unwrap_or_else(|error| error.into_inner());
                guard = next;
                if timeout.timed_out() {
                    guard.due = guard.enabled;
                }
            }
            guard.due = false;
            if !guard.enabled {
                continue;
            }
        }
        if let Err(error) = add_new_accounts() {
            crate::platform::logger::info(format!("could not read T3 Code accounts: {error:#}"));
        }
    }
}

fn add_new_accounts() -> Result<()> {
    let Some(home) = super::t3_code_home() else {
        return Ok(());
    };
    let accounts = signed_in_accounts(&home.join("userdata"))?;
    let settings = crate::settings::store::read();
    if new_accounts(&settings, &accounts).is_empty() {
        return Ok(());
    }
    crate::settings::store::queue(move |settings| {
        if !settings.follow_t3_code_accounts {
            return;
        }
        for account in new_accounts(settings, &accounts) {
            crate::platform::logger::info(format!(
                "Antigravity: added the T3 Code account {}",
                account.name
            ));
            settings.instances.push(account.instance());
        }
    });
    Ok(())
}

/// The accounts T3 Code runs now, for onboarding to offer following them.
/// Empty when T3 Code is not installed or cannot be read.
pub(crate) fn current_accounts() -> Vec<T3Account> {
    super::t3_code_home()
        .and_then(|home| signed_in_accounts(&home.join("userdata")).ok())
        .unwrap_or_default()
}

/// Whether `instance` reads one of T3 Code's Antigravity profiles.
pub(crate) fn reads_t3_profile(instance: &ProviderInstance) -> bool {
    let Some(home) = super::t3_code_home() else {
        return false;
    };
    let profiles = home.join("userdata").join("providers").join("antigravity");
    instance.driver == ProviderKind::Antigravity
        && instance
            .config_folder()
            .and_then(|folder| folder.parent().map(Path::to_path_buf))
            .is_some_and(|parent| same_folder(&parent, &profiles))
}

/// Remember an explicit deletion in the same settings transaction so
/// discovery cannot re-add the account while that deletion is committing.
pub(crate) fn exclude_removed_profile(settings: &mut Settings, instance: &ProviderInstance) {
    if instance.driver == ProviderKind::Antigravity
        && let Some(folder) = instance
            .config_folder()
            .filter(|folder| folder.is_absolute())
        && !is_excluded(settings, &folder)
    {
        settings.excluded_t3_code_profiles.push(folder);
    }
}

fn is_excluded(settings: &Settings, folder: &Path) -> bool {
    settings
        .excluded_t3_code_profiles
        .iter()
        .any(|excluded| same_folder(excluded, folder))
}

/// Accounts that Minibar neither reads nor has been asked to leave out.
fn new_accounts(settings: &Settings, accounts: &[T3Account]) -> Vec<T3Account> {
    accounts
        .iter()
        .filter(|account| {
            !is_excluded(settings, &account.folder)
                && !settings.instances.iter().any(|instance| {
                    instance.driver == ProviderKind::Antigravity
                        && instance
                            .config_folder()
                            .is_some_and(|folder| same_folder(&folder, &account.folder))
                })
        })
        .cloned()
        .collect()
}

/// Separators and case are folded on Windows only: elsewhere `\` is a file
/// name character and names are case-sensitive.
fn same_folder(left: &Path, right: &Path) -> bool {
    let normalize = |path: &Path| {
        let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let text = path.to_string_lossy();
        if cfg!(windows) {
            text.replace('\\', "/").trim_end_matches('/').to_lowercase()
        } else {
            text.trim_end_matches('/').to_owned()
        }
    };
    normalize(left) == normalize(right)
}

/// The Antigravity accounts T3 Code lists in `userdata` and runs, in its
/// order, that have a sign-in in their profile.
///
/// An instance T3 Code does not list is off there: it runs unlisted default
/// instances only for Codex and Claude (`isUnconfiguredDefaultInstanceEnabled`).
/// So the default `antigravity` profile counts only once it is listed and
/// enabled; a sign-in left in its folder alone is not an account in use.
pub(crate) fn signed_in_accounts(userdata: &Path) -> Result<Vec<T3Account>> {
    let settings = match fs::read(userdata.join("settings.json")) {
        Ok(contents) => {
            serde_json::from_slice::<Value>(&contents).context("parse T3 Code settings.json")?
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Value::Null,
        Err(error) => return Err(error).context("read T3 Code settings.json"),
    };
    let profiles = userdata.join("providers").join("antigravity");
    Ok(settings
        .get("providerInstances")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(_, entry)| {
            entry.get("driver").and_then(Value::as_str) == Some("antigravity")
                && runs_in_t3_code(entry)
        })
        .map(|(id, entry)| T3Account {
            name: account_name(entry.get("displayName").and_then(Value::as_str), id),
            folder: profiles.join(profile_key(id)),
        })
        .filter(|account| signed_in(&account.folder))
        .collect())
}

/// T3 Code's `resolveProviderInstanceEnabled`: an explicit `false` in
/// `enabled` or `config.enabled` wins, then either flag, and otherwise the
/// driver's default, which for Antigravity is off.
fn runs_in_t3_code(entry: &Value) -> bool {
    let enabled = entry.get("enabled").and_then(Value::as_bool);
    let config_enabled = entry
        .get("config")
        .and_then(|config| config.get("enabled"))
        .and_then(Value::as_bool);
    if enabled == Some(false) || config_enabled == Some(false) {
        return false;
    }
    enabled.or(config_enabled).unwrap_or(false)
}

/// T3 Code names each profile folder by the SHA-256 of the instance id, so
/// ids differing only in case stay apart on case-insensitive disks.
fn profile_key(id: &str) -> String {
    use std::fmt::Write as _;
    let mut key = String::with_capacity(64);
    for byte in Sha256::digest(id.as_bytes()) {
        let _ = write!(key, "{byte:02x}");
    }
    key
}

fn signed_in(folder: &Path) -> bool {
    let acp = folder.join("antigravity-acp");
    acp.join("antigravity-oauth-token").is_file() || acp.join("acp_token.json").is_file()
}

/// `Antigravity work` becomes `work`; T3 Code's own default name, or no
/// name at all, keeps the driver's name.
fn account_name(display_name: Option<&str>, id: &str) -> String {
    let driver = ProviderKind::Antigravity.display_name();
    let name = display_name.map(str::trim).unwrap_or_default();
    let rest = name
        .get(..driver.len())
        .filter(|prefix| prefix.eq_ignore_ascii_case(driver))
        .map_or(name, |_| {
            name[driver.len()..].trim_start_matches([' ', '-', '·', ':'])
        })
        .trim();
    if !rest.is_empty() {
        rest.to_owned()
    } else if !name.is_empty() {
        name.to_owned()
    } else if id == T3_DEFAULT_ID {
        driver.to_owned()
    } else {
        id.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(userdata: &Path, id: &str, signed_in: bool) -> PathBuf {
        let folder = userdata
            .join("providers")
            .join("antigravity")
            .join(profile_key(id));
        fs::create_dir_all(folder.join("antigravity-acp")).unwrap();
        if signed_in {
            fs::write(
                folder
                    .join("antigravity-acp")
                    .join("antigravity-oauth-token"),
                "{}",
            )
            .unwrap();
        }
        folder
    }

    #[test]
    fn profile_folders_are_the_sha256_of_the_instance_id() {
        // T3 Code's own folder for its default account on a real install.
        assert_eq!(
            profile_key("antigravity"),
            "ac0a3dfd6dddb20962cecff6ee5fe65e19d3923be20e52c5ab52ff877f7e4c32"
        );
    }

    #[test]
    fn lists_enabled_signed_in_accounts_with_their_names() {
        let temp = tempfile::tempdir().unwrap();
        let userdata = temp.path();
        fs::write(
            userdata.join("settings.json"),
            r#"{"providerInstances":{
                "antigravity":{"driver":"antigravity","displayName":"Antigravity main","enabled":true},
                "opencode":{"driver":"opencode","enabled":true},
                "antigravity_personal":{"driver":"antigravity","displayName":"Antigravity personal","enabled":true},
                "antigravity_off":{"driver":"antigravity","displayName":"Off","enabled":false},
                "antigravity_signed_out":{"driver":"antigravity","displayName":"Signed out","enabled":true},
                "antigravity_work":{"driver":"antigravity","displayName":"Work account","config":{"enabled":true}}
            }}"#,
        )
        .unwrap();
        let primary = profile(userdata, "antigravity", true);
        let personal = profile(userdata, "antigravity_personal", true);
        profile(userdata, "antigravity_off", true);
        profile(userdata, "antigravity_signed_out", false);
        let work = profile(userdata, "antigravity_work", true);
        let accounts = signed_in_accounts(userdata).unwrap();
        assert_eq!(
            accounts,
            vec![
                T3Account {
                    name: "main".into(),
                    folder: primary
                },
                T3Account {
                    name: "personal".into(),
                    folder: personal
                },
                T3Account {
                    name: "Work account".into(),
                    folder: work
                },
            ]
        );
    }

    #[test]
    fn accounts_follow_t3_codes_enabled_rules() {
        let runs = |entry: &str| runs_in_t3_code(&serde_json::from_str(entry).unwrap());
        assert!(runs(r#"{"enabled":true}"#));
        assert!(runs(r#"{"config":{"enabled":true}}"#));
        // Antigravity is off unless something turns it on.
        assert!(!runs(r#"{}"#));
        assert!(!runs(r#"{"config":{}}"#));
        // An explicit false in either place wins.
        assert!(!runs(r#"{"enabled":false,"config":{"enabled":true}}"#));
        assert!(!runs(r#"{"enabled":true,"config":{"enabled":false}}"#));
        assert!(!runs(r#"{"enabled":"yes","config":["enabled"]}"#));
    }

    #[test]
    fn the_default_profile_counts_only_once_t3_code_lists_it() {
        let temp = tempfile::tempdir().unwrap();
        let folder = profile(temp.path(), "antigravity", true);
        assert!(signed_in_accounts(temp.path()).unwrap().is_empty());
        fs::write(
            temp.path().join("settings.json"),
            r#"{"providerInstances":{"antigravity":{"driver":"antigravity","enabled":true}}}"#,
        )
        .unwrap();
        assert_eq!(
            signed_in_accounts(temp.path()).unwrap(),
            vec![T3Account {
                name: "Antigravity".into(),
                folder
            }]
        );
        assert!(
            signed_in_accounts(&temp.path().join("missing"))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn folders_fold_separators_and_case_only_on_windows() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("Profile");
        fs::create_dir_all(&folder).unwrap();
        let text = folder.to_string_lossy().into_owned();
        assert!(same_folder(&folder, Path::new(&format!("{text}/"))));
        if cfg!(windows) {
            assert!(same_folder(&folder, Path::new(&text.replace('\\', "/"))));
            assert!(same_folder(&folder, Path::new(&text.to_uppercase())));
        } else {
            assert!(!same_folder(Path::new("/t3/a\\b"), Path::new("/t3/a/b")));
            assert!(!same_folder(
                Path::new("/t3/Profile"),
                Path::new("/t3/profile")
            ));
        }
    }

    #[test]
    fn only_accounts_no_instance_reads_are_new() {
        let temp = tempfile::tempdir().unwrap();
        let read = T3Account {
            name: "work".into(),
            folder: profile(temp.path(), "antigravity", true),
        };
        let unread = T3Account {
            name: "personal".into(),
            folder: profile(temp.path(), "antigravity_personal", true),
        };
        let mut existing = ProviderInstance::primary(ProviderKind::Antigravity);
        existing.source = InstanceSource::ConfigFolder {
            // Same folder, spelled differently.
            path: Some(PathBuf::from(
                read.folder.to_string_lossy().replace('\\', "/") + "/",
            )),
        };
        let mut codex = ProviderInstance::primary(ProviderKind::Codex);
        codex.source = InstanceSource::ConfigFolder {
            path: Some(unread.folder.clone()),
        };
        let accounts = [read, unread.clone()];
        let settings = Settings {
            instances: vec![existing, codex],
            ..Settings::default()
        };
        assert_eq!(new_accounts(&settings, &accounts), vec![unread.clone()]);
        let added = unread.instance();
        assert_eq!(added.driver, ProviderKind::Antigravity);
        assert!(added.enabled);
        assert_eq!(added.name, "personal");
        assert_eq!(added.config_folder(), Some(unread.folder));
    }

    #[test]
    fn an_explicitly_removed_profile_stays_excluded_after_reload() {
        let temp = tempfile::tempdir().unwrap();
        let removed = T3Account {
            name: "removed".into(),
            folder: profile(temp.path(), "antigravity_removed", true),
        };
        let other = T3Account {
            name: "other".into(),
            folder: profile(temp.path(), "antigravity_other", true),
        };
        let mut settings = Settings {
            follow_t3_code_accounts: true,
            ..Settings::default()
        };
        let instance = removed.instance();
        let provider = instance.provider_id();
        settings.instances.push(instance);
        let instance = settings.remove_instance(provider).unwrap();
        exclude_removed_profile(&mut settings, &instance);
        let path = temp.path().join("minibar.toml");
        settings.save(&path).unwrap();

        let reloaded = Settings::read(&path).unwrap();
        assert!(reloaded.follow_t3_code_accounts);
        assert_eq!(
            new_accounts(&reloaded, &[removed, other.clone()]),
            vec![other]
        );
    }

    #[test]
    fn names_drop_the_driver_prefix() {
        assert_eq!(account_name(Some("Antigravity work"), "x"), "work");
        assert_eq!(account_name(Some("antigravity - team"), "x"), "team");
        assert_eq!(account_name(Some("Antigravity"), "x"), "Antigravity");
        assert_eq!(account_name(Some("Personal"), "x"), "Personal");
        assert_eq!(account_name(None, "antigravity"), "Antigravity");
        assert_eq!(account_name(None, "antigravity_work"), "antigravity_work");
    }
}
