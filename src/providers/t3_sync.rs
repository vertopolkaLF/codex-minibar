//! Reconcile T3 Code logins with local providers on the background worker.
//! The local provider ID owns history, widget references and enablement.

use std::{
    collections::HashMap,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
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

#[derive(Clone)]
enum FolderSlot {
    Unresolved,
    None,
    Folder(Rc<str>),
}

/// Pass-local lazy cache for folder resolution and path normalization during a
/// single `reconcile` call. Dropped when `reconcile` returns so external
/// filesystem changes are always observed on the next pass.
struct FolderNormalizer {
    /// Raw `OsString` -> normalized path string. Keyed by raw `OsStr` rather
    /// than `PathBuf` because `Path::eq`/`Hash` normalizes components such as
    /// `//` and `.`, which would wrongly alias missing paths where
    /// `canonicalize` falls back to the raw path.
    paths: HashMap<OsString, Rc<str>>,
    default_folders: HashMap<ProviderKind, Option<PathBuf>>,
    instance_folders: Vec<FolderSlot>,
    account_folders: Vec<Option<Rc<str>>>,
}

impl FolderNormalizer {
    fn new(instance_count: usize, account_count: usize) -> Self {
        Self {
            paths: HashMap::new(),
            default_folders: HashMap::new(),
            instance_folders: vec![FolderSlot::Unresolved; instance_count],
            account_folders: vec![None; account_count],
        }
    }

    fn push_instance(&mut self) {
        self.instance_folders.push(FolderSlot::Unresolved);
    }

    fn default_folder(&mut self, driver: ProviderKind) -> Option<PathBuf> {
        self.default_folders
            .entry(driver)
            .or_insert_with(|| super::instances::default_folder(driver))
            .clone()
    }

    fn instance_raw_folder(&mut self, instance: &ProviderInstance) -> Option<PathBuf> {
        instance
            .config_folder()
            .or_else(|| self.default_folder(instance.driver))
    }

    fn normalize(&mut self, path: &Path) -> Rc<str> {
        if let Some(normalized) = self.paths.get(path.as_os_str()) {
            return Rc::clone(normalized);
        }
        let normalized: Rc<str> = Rc::from(normalize_folder(path));
        self.paths
            .insert(path.as_os_str().to_os_string(), Rc::clone(&normalized));
        normalized
    }

    fn same_login(
        &mut self,
        instance_index: usize,
        instance: &ProviderInstance,
        account_index: usize,
        account: &Account,
    ) -> bool {
        if instance.driver != account.driver || instance.uses_manual_credential() {
            return false;
        }
        let Some(account_path) = account.folder.as_deref() else {
            return match &self.instance_folders[instance_index] {
                FolderSlot::Folder(_) => false,
                FolderSlot::None => instance.driver == ProviderKind::Cursor,
                FolderSlot::Unresolved => {
                    if self.instance_raw_folder(instance).is_some() {
                        false
                    } else {
                        self.instance_folders[instance_index] = FolderSlot::None;
                        instance.driver == ProviderKind::Cursor
                    }
                }
            };
        };

        if matches!(
            self.instance_folders[instance_index],
            FolderSlot::Unresolved
        ) {
            let slot = match self.instance_raw_folder(instance) {
                Some(path) => FolderSlot::Folder(self.normalize(&path)),
                None => FolderSlot::None,
            };
            self.instance_folders[instance_index] = slot;
        }
        if matches!(self.instance_folders[instance_index], FolderSlot::None) {
            return false;
        }
        if self.account_folders[account_index].is_none() {
            let normalized = self.normalize(account_path);
            self.account_folders[account_index] = Some(normalized);
        }
        match (
            &self.instance_folders[instance_index],
            &self.account_folders[account_index],
        ) {
            (FolderSlot::Folder(left), Some(right)) => Rc::ptr_eq(left, right) || *left == *right,
            _ => false,
        }
    }
}

fn reconcile(settings: &mut Settings, accounts: &[Account]) {
    let mut links = vec![None; settings.instances.len()];
    let mut pending = Vec::new();
    let mut normalizer = FolderNormalizer::new(settings.instances.len(), accounts.len());
    // Reserve exact profiles first. Login labels can be duplicated or renamed.
    for (account_index, account) in accounts.iter().enumerate() {
        if let Some(index) =
            settings
                .instances
                .iter()
                .enumerate()
                .position(|(instance_index, instance)| {
                    normalizer.same_login(instance_index, instance, account_index, account)
                })
        {
            links[index].get_or_insert(account);
        } else {
            pending.push((account_index, account));
        }
    }
    for (account_index, account) in pending {
        if settings
            .instances
            .iter()
            .enumerate()
            .any(|(instance_index, instance)| {
                normalizer.same_login(instance_index, instance, account_index, account)
            })
        {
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
        normalizer.push_instance();
    }
    // Unlisted logins become ordinary local providers again, retaining history.
    for (instance, link) in settings.instances.iter_mut().zip(links) {
        instance.t3_id = link.map(|account| account.id.clone());
        instance.t3_accent = link.and_then(|account| account.accent);
    }
}

/// Separators and case are folded on Windows only: elsewhere `\` is a file
/// name character and names are case-sensitive.
fn normalize_folder(path: &Path) -> String {
    #[cfg(test)]
    tests::record_canonicalize_call();
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    normalize_resolved_path(&path, cfg!(windows))
}

fn normalize_resolved_path(path: &Path, fold_windows: bool) -> String {
    let text = path.to_string_lossy();
    if fold_windows {
        text.replace('\\', "/").trim_end_matches('/').to_lowercase()
    } else {
        text.trim_end_matches('/').to_owned()
    }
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
    use std::cell::Cell;
    use std::time::Instant;

    use super::*;

    thread_local! {
        static CANONICALIZE_CALLS: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn record_canonicalize_call() {
        CANONICALIZE_CALLS.with(|calls| calls.set(calls.get() + 1));
    }

    fn reset_canonicalize_calls() {
        CANONICALIZE_CALLS.with(|calls| calls.set(0));
    }

    fn canonicalize_calls() -> usize {
        CANONICALIZE_CALLS.with(Cell::get)
    }

    fn measure_canonicalize_calls<T>(f: impl FnOnce() -> T) -> (T, usize) {
        reset_canonicalize_calls();
        let result = f();
        (result, canonicalize_calls())
    }

    fn same_folder(left: &Path, right: &Path) -> bool {
        normalize_folder(left) == normalize_folder(right)
    }

    fn codex_account(id: &str, name: &str, folder: Option<PathBuf>) -> Account {
        Account {
            id: id.into(),
            driver: ProviderKind::Codex,
            name: name.into(),
            folder,
            accent: None,
            enabled: true,
        }
    }

    fn create_dir_symlink(link: &Path, target: &Path) -> std::io::Result<()> {
        #[cfg(windows)]
        {
            std::os::windows::fs::symlink_dir(target, link)
        }
        #[cfg(not(windows))]
        {
            std::os::unix::fs::symlink(target, link)
        }
    }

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

    #[test]
    fn normalize_resolved_path_respects_windows_and_linux_rules() {
        assert_eq!(
            normalize_resolved_path(Path::new(r"C:\Users\Dev\Profile\"), true),
            "c:/users/dev/profile"
        );
        assert_eq!(
            normalize_resolved_path(Path::new("C:/Users/Dev/profile///"), true),
            "c:/users/dev/profile"
        );
        assert_eq!(
            normalize_resolved_path(Path::new("/t3/a\\b/"), false),
            "/t3/a\\b"
        );
        assert_eq!(
            normalize_resolved_path(Path::new("/t3/a/b/"), false),
            "/t3/a/b"
        );
        assert_ne!(
            normalize_resolved_path(Path::new("/t3/a\\b"), false),
            normalize_resolved_path(Path::new("/t3/a/b"), false)
        );
        assert_ne!(
            normalize_resolved_path(Path::new("/t3/Profile"), false),
            normalize_resolved_path(Path::new("/t3/profile"), false)
        );
    }

    #[test]
    fn reconcile_reuses_path_normalization_lazily_within_pass() {
        let tmp = tempfile::tempdir().unwrap();
        let dirs: Vec<PathBuf> = (0..128)
            .map(|idx| {
                let dir = tmp.path().join(format!("codex-{idx:03}"));
                fs::create_dir_all(&dir).unwrap();
                dir
            })
            .collect();

        // Exact same raw paths: each unique path is canonicalized once instead of 16,512 times.
        let mut settings = Settings::default();
        settings.instances.clear();
        let mut same_accounts = Vec::with_capacity(dirs.len());
        for (idx, dir) in dirs.iter().enumerate() {
            let mut instance = ProviderInstance::new(ProviderKind::Codex, format!("Codex {idx}"));
            instance.source = InstanceSource::ConfigFolder {
                path: Some(dir.clone()),
            };
            settings.instances.push(instance);
            same_accounts.push(codex_account(
                &format!("codex_{idx}"),
                &format!("Codex {idx}"),
                Some(dir.clone()),
            ));
        }

        let ((), same_calls) =
            measure_canonicalize_calls(|| reconcile(&mut settings, &same_accounts));
        assert_eq!(same_calls, 128);
        assert_eq!(settings.instances.len(), 128);
        for (idx, instance) in settings.instances.iter().enumerate() {
            assert_eq!(
                instance.t3_id.as_deref(),
                Some(format!("codex_{idx}").as_str())
            );
        }

        // Alias paths (`dir/../name`): each distinct raw path is canonicalized once (256 total).
        let alias_accounts: Vec<Account> = dirs
            .iter()
            .enumerate()
            .map(|(idx, dir)| {
                let name = dir.file_name().unwrap();
                codex_account(
                    &format!("codex_alias_{idx}"),
                    &format!("Codex {idx}"),
                    Some(dir.join("..").join(name)),
                )
            })
            .collect();
        let ((), alias_calls) =
            measure_canonicalize_calls(|| reconcile(&mut settings, &alias_accounts));
        assert_eq!(alias_calls, 256);
        assert_eq!(settings.instances.len(), 128);
        for (idx, instance) in settings.instances.iter().enumerate() {
            assert_eq!(
                instance.t3_id.as_deref(),
                Some(format!("codex_alias_{idx}").as_str())
            );
        }

        // Laziness: empty accounts, mismatched drivers, manual credentials, and
        // folderless instances trigger zero canonicalize calls.
        let ((), empty_calls) = measure_canonicalize_calls(|| reconcile(&mut settings, &[]));
        assert_eq!(empty_calls, 0);

        let mut lazy_settings = Settings {
            instances: vec![
                {
                    let mut manual = ProviderInstance::primary(ProviderKind::Claude);
                    manual.source = InstanceSource::Manual;
                    manual
                },
                ProviderInstance::primary(ProviderKind::Cursor),
                ProviderInstance::primary(ProviderKind::Antigravity),
            ],
            ..Default::default()
        };
        let lazy_accounts = vec![
            codex_account("codex_new", "Codex", Some(dirs[0].clone())),
            Account {
                id: "cursor_1".into(),
                driver: ProviderKind::Cursor,
                name: "Cursor".into(),
                folder: None,
                accent: None,
                enabled: true,
            },
            Account {
                id: "agy_1".into(),
                driver: ProviderKind::Antigravity,
                name: "Agy".into(),
                folder: Some(dirs[1].clone()),
                accent: None,
                enabled: true,
            },
        ];
        let ((), lazy_calls) =
            measure_canonicalize_calls(|| reconcile(&mut lazy_settings, &lazy_accounts));
        assert_eq!(lazy_calls, 0);
        assert_eq!(lazy_settings.instances.len(), 5);
        assert_eq!(
            lazy_settings.instances[1].t3_id.as_deref(),
            Some("cursor_1")
        );
    }

    #[test]
    fn reconcile_keeps_missing_path_semantics_and_has_no_cross_pass_cache() {
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join("does-not-exist");
        let missing_slash = PathBuf::from(format!("{}/", missing.to_string_lossy()));
        let missing_dot = tmp.path().join(".").join("does-not-exist");
        let missing_double_sep =
            PathBuf::from(format!("{}//does-not-exist", tmp.path().to_string_lossy()));
        let missing_dotdot = tmp.path().join("other").join("..").join("does-not-exist");

        // Trailing slash still matches missing paths, while `./`, `//`, and `..`
        // do NOT collapse when canonicalize fails (OsString key prevents PathBuf aliasing).
        let mut instance = ProviderInstance::new(ProviderKind::Codex, "Missing");
        instance.source = InstanceSource::ConfigFolder {
            path: Some(missing.clone()),
        };
        let mut settings = Settings {
            instances: vec![instance],
            ..Default::default()
        };
        let list = vec![
            codex_account("slash", "Slash", Some(missing_slash)),
            codex_account("dot", "Dot", Some(missing_dot)),
            codex_account("double_sep", "DoubleSep", Some(missing_double_sep)),
            codex_account("dotdot", "DotDot", Some(missing_dotdot.clone())),
        ];
        reconcile(&mut settings, &list);
        assert_eq!(settings.instances.len(), 4);
        assert_eq!(settings.instances[0].t3_id.as_deref(), Some("slash"));
        assert_eq!(settings.instances[1].t3_id.as_deref(), Some("dot"));
        assert_eq!(settings.instances[2].t3_id.as_deref(), Some("double_sep"));
        assert_eq!(settings.instances[3].t3_id.as_deref(), Some("dotdot"));

        // Creating the real folders between passes must be observed immediately
        // on the next reconcile pass (no cross-pass cache).
        fs::create_dir_all(&missing).unwrap();
        fs::create_dir_all(tmp.path().join("other")).unwrap();
        let mut fresh_instance = ProviderInstance::new(ProviderKind::Codex, "NowReal");
        fresh_instance.source = InstanceSource::ConfigFolder {
            path: Some(missing),
        };
        let mut fresh_settings = Settings {
            instances: vec![fresh_instance],
            ..Default::default()
        };
        reconcile(
            &mut fresh_settings,
            &[codex_account(
                "real_dotdot",
                "RealDotDot",
                Some(missing_dotdot),
            )],
        );
        assert_eq!(fresh_settings.instances.len(), 1);
        assert_eq!(
            fresh_settings.instances[0].t3_id.as_deref(),
            Some("real_dotdot")
        );
    }

    #[test]
    fn reconcile_preserves_aliases_order_reservation_and_pending_dedup() {
        let tmp = tempfile::tempdir().unwrap();
        let dir_a = tmp.path().join("alpha");
        let dir_b = tmp.path().join("beta");
        fs::create_dir_all(&dir_a).unwrap();
        fs::create_dir_all(&dir_b).unwrap();

        let alias_a = dir_a.join("..").join("alpha");
        let alias_b_1 = PathBuf::from(format!("{}/", dir_b.to_string_lossy()));
        let alias_b_2 = dir_b.join("..").join("beta");

        // Two existing instances pointing to aliases of dir_a: first instance wins.
        let mut first = ProviderInstance::new(ProviderKind::Codex, "First");
        first.source = InstanceSource::ConfigFolder {
            path: Some(dir_a.clone()),
        };
        let mut second = ProviderInstance::new(ProviderKind::Codex, "Second");
        second.source = InstanceSource::ConfigFolder {
            path: Some(alias_a.clone()),
        };
        let mut settings = Settings {
            instances: vec![first, second],
            ..Default::default()
        };

        let mut acc_a1 = codex_account("a_first", "A1", Some(alias_a));
        acc_a1.accent = Some(0x112233);
        let mut acc_a2 = codex_account("a_second", "A2", Some(dir_a));
        acc_a2.accent = Some(0x445566);

        // Two pending accounts pointing to aliases of dir_b: only one new instance is created.
        let mut acc_b1 = codex_account("b_first", "B1", Some(alias_b_1));
        acc_b1.accent = Some(0x778899);
        let mut acc_b2 = codex_account("b_second", "B2", Some(alias_b_2));
        acc_b2.accent = Some(0xaabbcc);

        reconcile(&mut settings, &[acc_a1, acc_a2, acc_b1, acc_b2]);
        assert_eq!(settings.instances.len(), 3);
        assert_eq!(settings.instances[0].t3_id.as_deref(), Some("a_first"));
        assert_eq!(settings.instances[0].t3_accent, Some(0x112233));
        assert_eq!(settings.instances[1].t3_id, None);
        assert_eq!(settings.instances[2].t3_id.as_deref(), Some("b_first"));
        assert_eq!(settings.instances[2].t3_accent, Some(0x778899));
    }

    #[test]
    fn reconcile_skips_manual_credentials_and_matches_default_folder() {
        let Some(default_codex) = super::super::instances::default_folder(ProviderKind::Codex)
        else {
            return;
        };
        let default_alias = PathBuf::from(format!("{}/", default_codex.to_string_lossy()));

        // Manual Claude instance must never match even when account points at default folder.
        let mut manual_claude = ProviderInstance::primary(ProviderKind::Claude);
        manual_claude.source = InstanceSource::Manual;
        let primary_codex = ProviderInstance::primary(ProviderKind::Codex);
        let mut settings = Settings {
            instances: vec![manual_claude, primary_codex],
            ..Default::default()
        };

        let claude_default = super::super::instances::default_folder(ProviderKind::Claude);
        let list = vec![
            Account {
                id: "claude_default".into(),
                driver: ProviderKind::Claude,
                name: "Claude".into(),
                folder: claude_default,
                accent: None,
                enabled: true,
            },
            codex_account("codex_default", "Codex", Some(default_alias)),
        ];

        let ((), calls) = measure_canonicalize_calls(|| reconcile(&mut settings, &list));
        // Only the Codex pair (`default_codex` and `default_alias`) should be canonicalized.
        assert_eq!(calls, 2);
        assert_eq!(settings.instances.len(), 3);
        assert_eq!(settings.instances[0].t3_id, None);
        assert_eq!(
            settings.instances[1].t3_id.as_deref(),
            Some("codex_default")
        );
        assert_eq!(
            settings.instances[2].t3_id.as_deref(),
            Some("claude_default")
        );
    }

    #[test]
    fn reconcile_reserves_exact_antigravity_before_email_fallback() {
        let tmp = tempfile::tempdir().unwrap();
        let exact_dir = profile(tmp.path(), "antigravity_exact", true);
        let other_dir = profile(tmp.path(), "antigravity_other", true);
        for folder in [&exact_dir, &other_dir] {
            fs::write(
                folder.join("antigravity-acp/antigravity-oauth-token"),
                r#"{"token":{"access_token":"test","expiry":"2099-01-01T00:00:00Z"},"id_token_email":"shared@example.org"}"#,
            )
            .unwrap();
        }

        let mut existing = ProviderInstance::primary(ProviderKind::Antigravity);
        existing.source = InstanceSource::ConfigFolder {
            path: Some(exact_dir.clone()),
        };
        let mut settings = Settings {
            instances: vec![existing],
            ..Default::default()
        };

        // `other` appears BEFORE `exact` in the account list, yet `exact` must
        // reserve `settings.instances[0]` in phase 1 so `other` creates a new instance.
        let list = vec![
            Account {
                id: "agy_other".into(),
                driver: ProviderKind::Antigravity,
                name: "Other".into(),
                folder: Some(other_dir),
                accent: None,
                enabled: true,
            },
            Account {
                id: "agy_exact".into(),
                driver: ProviderKind::Antigravity,
                name: "Exact".into(),
                folder: Some(exact_dir),
                accent: None,
                enabled: true,
            },
        ];

        reconcile(&mut settings, &list);
        assert_eq!(settings.instances.len(), 2);
        assert_eq!(settings.instances[0].t3_id.as_deref(), Some("agy_exact"));
        assert_eq!(settings.instances[1].t3_id.as_deref(), Some("agy_other"));
    }

    #[test]
    fn reconcile_preserves_symlink_and_retarget_semantics() {
        let tmp = tempfile::tempdir().unwrap();
        let nested = tmp.path().join("nested");
        let target_a = nested.join("target-a");
        let target_b = nested.join("target-b");
        fs::create_dir_all(&target_a).unwrap();
        fs::create_dir_all(&target_b).unwrap();

        let link = tmp.path().join("profile-link");
        if let Err(err) = create_dir_symlink(&link, &target_a) {
            if err.kind() == std::io::ErrorKind::PermissionDenied
                || err.raw_os_error() == Some(1314)
            {
                return;
            }
            panic!("failed to create test symlink: {err}");
        }

        let mut instance = ProviderInstance::new(ProviderKind::Codex, "Linked");
        instance.source = InstanceSource::ConfigFolder {
            path: Some(target_a.clone()),
        };
        let mut settings = Settings {
            instances: vec![instance],
            ..Default::default()
        };

        // Pass 1: symlink resolves to target_a and matches the existing instance.
        reconcile(
            &mut settings,
            &[codex_account("via_link", "Linked", Some(link.clone()))],
        );
        assert_eq!(settings.instances.len(), 1);
        assert_eq!(settings.instances[0].t3_id.as_deref(), Some("via_link"));

        // `link/..` must match the exact same path as direct `same_folder` (OS canonicalize semantics).
        let link_parent = link.join("..");
        let expected_matches_nested = same_folder(&link_parent, &nested);
        let mut parent_instance = ProviderInstance::new(ProviderKind::Codex, "Nested");
        parent_instance.source = InstanceSource::ConfigFolder {
            path: Some(nested.clone()),
        };
        let mut parent_settings = Settings {
            instances: vec![parent_instance],
            ..Default::default()
        };
        reconcile(
            &mut parent_settings,
            &[codex_account("parent_probe", "Probe", Some(link_parent))],
        );
        assert_eq!(
            parent_settings.instances[0].t3_id.is_some(),
            expected_matches_nested
        );

        // Pass 2: retarget symlink from target_a to target_b; no cross-pass cache means
        // the next reconcile sees the new target immediately.
        #[cfg(windows)]
        fs::remove_dir(&link).unwrap();
        #[cfg(not(windows))]
        fs::remove_file(&link).unwrap();
        create_dir_symlink(&link, &target_b).unwrap();

        reconcile(
            &mut settings,
            &[codex_account("via_link", "Linked", Some(link))],
        );
        assert_eq!(settings.instances.len(), 2);
        assert_eq!(settings.instances[0].t3_id, None);
        assert_eq!(settings.instances[1].t3_id.as_deref(), Some("via_link"));
    }

    /// Reproducible benchmark for `reconcile` path normalization overhead.
    /// Run with:
    /// `.\cargo-worktree.ps1 test --locked --lib providers::t3_sync::tests::bench_reconcile_codex_profiles '--' --ignored --nocapture`
    /// (add `--release` for optimized timings).
    #[test]
    #[ignore]
    fn bench_reconcile_codex_profiles() {
        let counts = [1usize, 4, 16, 32, 64, 128];
        let tmp = tempfile::tempdir().unwrap();
        let dirs: Vec<PathBuf> = (0..128)
            .map(|idx| {
                let dir = tmp.path().join(format!("codex-profile-{idx:03}"));
                fs::create_dir_all(&dir).unwrap();
                dir
            })
            .collect();

        let make_fixture = |count: usize, use_alias: bool| {
            let mut settings = Settings::default();
            settings.instances.clear();
            let mut list = Vec::with_capacity(count);
            for (idx, dir) in dirs.iter().take(count).enumerate() {
                let mut instance =
                    ProviderInstance::new(ProviderKind::Codex, format!("Codex {idx}"));
                instance.source = InstanceSource::ConfigFolder {
                    path: Some(dir.clone()),
                };
                settings.instances.push(instance);

                let account_folder = if use_alias {
                    let name = dir.file_name().unwrap();
                    dir.join("..").join(name)
                } else {
                    dir.clone()
                };
                list.push(Account {
                    id: format!("codex_{idx}"),
                    driver: ProviderKind::Codex,
                    name: format!("Codex {idx}"),
                    folder: Some(account_folder),
                    accent: None,
                    enabled: true,
                });
            }
            (settings, list)
        };

        for (label, use_alias) in [
            ("matching-same-path", false),
            ("matching-dotdot-alias", true),
        ] {
            println!("=== scenario: {label} ===");
            for count in counts {
                let iterations = if count <= 16 { 5 } else { 3 };
                let (mut warmup_settings, warmup_accounts) = make_fixture(count, use_alias);
                reconcile(&mut warmup_settings, &warmup_accounts);
                assert_eq!(warmup_settings.instances.len(), count);
                assert!(warmup_settings.instances.iter().all(|i| i.t3_id.is_some()));

                let mut samples_ms = Vec::with_capacity(iterations);
                let mut calls = 0;
                for _ in 0..iterations {
                    let (mut settings, list) = make_fixture(count, use_alias);
                    let start = Instant::now();
                    let ((), pass_calls) =
                        measure_canonicalize_calls(|| reconcile(&mut settings, &list));
                    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
                    assert_eq!(settings.instances.len(), count);
                    assert!(settings.instances.iter().all(|i| i.t3_id.is_some()));
                    calls = pass_calls;
                    samples_ms.push(elapsed_ms);
                }
                samples_ms.sort_by(f64::total_cmp);
                let median_ms = samples_ms[samples_ms.len() / 2];
                let min_ms = samples_ms[0];
                let max_ms = *samples_ms.last().unwrap();
                println!(
                    "n={count:>3} median={median_ms:>9.3} ms (min={min_ms:.3}, max={max_ms:.3}) canonicalize_calls={calls}"
                );
            }
        }
    }
}
