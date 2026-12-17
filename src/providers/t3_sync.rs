//! Reconcile T3 Code logins with local providers on the background worker.
//! The local provider ID owns history, widget references and enablement.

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

/// Poll for external edits even when Minibar settings have not changed.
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

#[derive(Debug)]
struct Account {
    id: String,
    driver: ProviderKind,
    name: String,
    folder: Option<PathBuf>,
    accent: Option<u32>,
    enabled: bool,
}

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
        if let Err(error) = sync_accounts() {
            crate::platform::logger::info(format!("could not read T3 Code accounts: {error:#}"));
        }
    }
}

fn sync_accounts() -> Result<()> {
    let Some(home) = super::antigravity::t3_code_home() else {
        return Ok(());
    };
    let userdata = home.join("userdata");
    let data = match fs::read(userdata.join("settings.json")) {
        Ok(data) => data,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let root: Value = serde_json::from_slice(&data).context("parse T3 Code settings.json")?;
    let accounts = accounts(&userdata, &root);
    let mut snapshot = crate::settings::store::read();
    let before = snapshot.instances.clone();
    reconcile(&mut snapshot, &accounts);
    if before != snapshot.instances {
        // A concurrent edit schedules another pass. Never overwrite that edit.
        crate::settings::store::queue(move |settings| {
            if settings.instances == before {
                settings.instances = snapshot.instances;
            }
        });
    }
    Ok(())
}

fn accounts(userdata: &Path, root: &Value) -> Vec<Account> {
    root["providerInstances"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(id, entry)| {
            let driver = match entry["driver"].as_str()? {
                "codex" => ProviderKind::Codex,
                "claudeAgent" => ProviderKind::Claude,
                "cursor" => ProviderKind::Cursor,
                "antigravity" => ProviderKind::Antigravity,
                _ => return None,
            };
            let config = &entry["config"];
            let folder = match driver {
                ProviderKind::Antigravity => {
                    Some(userdata.join("providers/antigravity").join(profile_key(id)))
                }
                ProviderKind::Cursor => None,
                ProviderKind::Codex
                    if config["setupMode"] == "managed"
                        && id != "codex"
                        && config["shadowHomePath"]
                            .as_str()
                            .is_none_or(|p| p.trim().is_empty()) =>
                {
                    if Path::new(id).file_name()?.to_str()? != id {
                        return None;
                    }
                    Some(userdata.join("providers/codex").join(id).join("shadow"))
                }
                _ => {
                    let path = ["shadowHomePath", "homePath"]
                        .into_iter()
                        .filter_map(|key| config[key].as_str().map(str::trim))
                        .find(|s| !s.is_empty());
                    match path {
                        Some(path) => {
                            let path = Path::new(path);
                            let path = if let Ok(rest) = path.strip_prefix("~") {
                                directories::BaseDirs::new()?.home_dir().join(rest)
                            } else {
                                path.to_owned()
                            };
                            if !path.is_absolute() {
                                return None;
                            }
                            Some(path)
                        }
                        None => super::instances::default_folder(driver),
                    }
                }
            };
            let display = entry["displayName"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let name = if driver == ProviderKind::Antigravity {
                account_name(display, id)
            } else {
                display.unwrap_or(driver.display_name()).to_owned()
            };
            let enabled = entry["enabled"] != false
                && config["enabled"] != false
                && (driver != ProviderKind::Antigravity
                    || folder.as_deref().is_some_and(signed_in));
            let accent = entry["accentColor"]
                .as_str()
                .and_then(|color| color.trim().strip_prefix('#'))
                .filter(|hex| hex.len() == 6 && hex.bytes().all(|c| c.is_ascii_hexdigit()))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok());
            Some(Account {
                accent,
                id: id.clone(),
                driver,
                name,
                folder,
                enabled,
            })
        })
        .collect()
}

fn same_login(instance: &ProviderInstance, account: &Account) -> bool {
    if instance.driver != account.driver || instance.uses_manual_credential() {
        return false;
    }
    let folder = instance
        .config_folder()
        .or_else(|| super::instances::default_folder(instance.driver));
    match (folder.as_deref(), account.folder.as_deref()) {
        (Some(a), Some(b)) => same_folder(a, b),
        (None, None) => instance.driver == ProviderKind::Cursor,
        _ => false,
    }
}

fn reconcile(settings: &mut Settings, accounts: &[Account]) {
    let mut links = vec![None; settings.instances.len()];
    let mut pending = Vec::new();
    // Reserve exact profiles first. Login labels can be duplicated or renamed.
    for account in accounts {
        if let Some(index) = settings
            .instances
            .iter()
            .position(|i| same_login(i, account))
        {
            links[index].get_or_insert(account);
        } else {
            pending.push(account);
        }
    }
    for account in pending {
        if settings.instances.iter().any(|i| same_login(i, account)) {
            continue;
        }
        // A separately configured agy login may be the same Google account.
        if account.driver == ProviderKind::Antigravity
            && settings
                .instances
                .iter()
                .enumerate()
                .any(|(idx, i)| i.driver == account.driver && links[idx].is_none())
            && let Some(email) = super::antigravity::profile_email(account.folder.as_deref())
            && let Some(index) = settings.instances.iter().enumerate().position(|(n, i)| {
                links[n].is_none()
                    && i.driver == account.driver
                    && super::antigravity::profile_email(i.config_folder().as_deref())
                        .is_some_and(|other| other.eq_ignore_ascii_case(&email))
            })
        {
            links[index] = Some(account);
            continue;
        }
        let mut instance = settings.new_instance(account.driver, &account.name);
        instance.enabled = account.enabled;
        instance.source = InstanceSource::ConfigFolder {
            path: account.folder.clone(),
        };
        settings.instances.push(instance);
        links.push(Some(account));
    }
    // Unlisted logins become ordinary local providers again, retaining history.
    for (instance, link) in settings.instances.iter_mut().zip(links) {
        instance.t3_id = link.map(|account| account.id.clone());
        instance.t3_accent = link.and_then(|account| account.accent);
    }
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
    fn all_three_profiles_survive_legacy_exclusions_and_local_disable() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let s = profile(root, "antigravity", true);
        let m = profile(root, "antigravity_2", true);
        profile(root, "antigravity_emilio", true);
        let list = accounts(
            root,
            &serde_json::json!({"providerInstances":{
                "antigravity":{"driver":"antigravity","displayName":"S","enabled":true},
                "antigravity_2":{"driver":"antigravity","displayName":"M","enabled":true},
                "antigravity_emilio":{"driver":"antigravity","displayName":"E","enabled":true}
            }}),
        );
        let mut settings = Settings::default();
        settings.instances.clear();
        let mut existing = ProviderInstance::new(ProviderKind::Antigravity, "My M");
        existing.source = InstanceSource::ConfigFolder { path: Some(m) };
        let id = settings.add_instance(existing);
        let path = root.join("settings.toml");
        settings.save(&path).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        fs::write(
            &path,
            format!(
                "follow_t3_code_accounts = false\nexcluded_t3_code_profiles = ['{}']\n{raw}",
                s.display()
            ),
        )
        .unwrap();
        let mut settings = Settings::read(&path).unwrap();
        reconcile(&mut settings, &list);
        assert_eq!(settings.instances.len(), 3);
        assert_eq!(settings.instance(id).unwrap().name, "My M");
        assert!(
            settings
                .instances
                .iter()
                .any(|i| i.name == "S" && i.enabled)
        );
        assert!(settings.instances.iter().all(|i| i.t3_id.is_some()));
        assert!(settings.remove_instance(id).is_none());
        settings.instance_mut(id).unwrap().enabled = false;
        settings.save(&path).unwrap();
        let mut saved = Settings::read(&path).unwrap();
        reconcile(&mut saved, &list);
        assert_eq!(settings.instances, saved.instances);
        reconcile(&mut saved, &[]);
        assert!(saved.remove_instance(id).is_some());
    }

    #[test]
    fn match_by_driver_and_home_not_label() {
        let tmp = tempfile::tempdir().unwrap();
        let list = accounts(
            tmp.path(),
            &serde_json::json!({"providerInstances":{
                "claudeAgent":{"driver":"claudeAgent","displayName":"A"},
                "claudeAgent_two":{"driver":"claudeAgent","displayName":"A","enabled":false,"config":{"homePath":tmp.path()}},
                "codex":{"driver":"codex","config":{"shadowHomePath":tmp.path()}},
                "cursor":{"driver":"cursor","displayName":"Custom"},
                "unknown":{"driver":"unrelated"}
            }}),
        );
        let mut settings = Settings {
            instances: vec![
                ProviderInstance::primary(ProviderKind::Claude),
                ProviderInstance::primary(ProviderKind::Cursor),
            ],
            ..Default::default()
        };
        reconcile(&mut settings, &list);
        reconcile(&mut settings, &list);
        assert_eq!(settings.instances.len(), 4);
        assert!(settings.instances.iter().all(|i| i.t3_id.is_some()));
        assert!(
            !settings
                .instances
                .iter()
                .find(|i| i.t3_id.as_deref() == Some("claudeAgent_two"))
                .unwrap()
                .enabled
        );
    }

    #[test]
    fn google_email_matches_a_separate_profile() {
        let tmp = tempfile::tempdir().unwrap();
        let local = profile(tmp.path(), "local", true);
        let external = profile(tmp.path(), "antigravity", true);
        for folder in [&local, &external] {
            fs::write(folder.join("antigravity-acp/antigravity-oauth-token"),r#"{"token":{"access_token":"test","expiry":"2099-01-01T00:00:00Z"},"id_token_email":"user@example.org"}"#).unwrap();
        }
        let mut instance = ProviderInstance::primary(ProviderKind::Antigravity);
        instance.source = InstanceSource::ConfigFolder { path: Some(local) };
        let mut settings = Settings {
            instances: vec![instance],
            ..Default::default()
        };
        let list = accounts(
            tmp.path(),
            &serde_json::json!({"providerInstances":{"antigravity":{"driver":"antigravity"}}}),
        );
        reconcile(&mut settings, &list);
        assert_eq!(settings.instances.len(), 1);
        assert_eq!(settings.instances[0].t3_id.as_deref(), Some("antigravity"));
    }

    #[test]
    fn managed_codex_uses_its_own_login() {
        let tmp = tempfile::tempdir().unwrap();
        let list = accounts(
            tmp.path(),
            &serde_json::json!({"providerInstances":{
                "codex":{"driver":"codex"},
                "codex_work":{"driver":"codex","config":{"setupMode":"managed"}}
            }}),
        );
        let mut settings = Settings {
            instances: vec![ProviderInstance::primary(ProviderKind::Codex)],
            ..Default::default()
        };
        reconcile(&mut settings, &list);
        assert_eq!(settings.instances.len(), 2);
        assert_eq!(
            settings.instances[1].config_folder(),
            Some(tmp.path().join("providers/codex/codex_work/shadow"))
        );
    }

    #[test]
    fn external_accent_tracks_changes_only_in_auto() {
        use crate::providers::instances::BadgeColor;
        let mut settings = Settings {
            instances: vec![ProviderInstance::primary(ProviderKind::Cursor)],
            ..Default::default()
        };
        let update = |settings: &mut Settings, color: &str| {
            let list = accounts(
                Path::new("."),
                &serde_json::json!({"providerInstances":{
                    "cursor":{"driver":"cursor","accentColor":color}
                }}),
            );
            reconcile(settings, &list);
            settings.instances[0].badge().color
        };
        assert_eq!(
            update(&mut settings, " #8D4ec5 "),
            BadgeColor::Custom(0x8d4ec5)
        );
        settings.instances[0].badge_color = BadgeColor::Green;
        assert_eq!(update(&mut settings, "#be2a2a"), BadgeColor::Green);
        settings.instances[0].badge_color = BadgeColor::Auto;
        assert_eq!(
            settings.instances[0].badge().color,
            BadgeColor::Custom(0xbe2a2a)
        );
        assert_eq!(update(&mut settings, "#abc"), BadgeColor::Auto);
        update(&mut settings, "#000000");
        reconcile(&mut settings, &[]);
        assert_eq!(settings.instances[0].badge().color, BadgeColor::Auto);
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
