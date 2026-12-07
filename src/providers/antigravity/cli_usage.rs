//! Subscription quota through `agy usage --json`, agy's own quota check.
//!
//! agy renews its sign-in itself and reports every group the installed
//! release knows about, so this needs neither Minibar's token renewal nor a
//! client identity. agy reads only the sign-in under its home folder, so a
//! profile is read the way T3 Code reads it: from a separate home that holds
//! a copy of the profile's token.

use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{providers::support, quota::limits::RateLimits};

/// `agy usage` starts agy's language server before it asks for the quota,
/// which takes a few seconds on a cold start.
const TIMEOUT: Duration = Duration::from_secs(45);

/// The home T3 Code keeps inside each of its profiles for the same read.
const T3_CODE_USAGE_HOME: &str = "usage-home";

/// Reads the default sign-in, with agy's usual home and keyring.
pub(super) fn read_default(program: &Path) -> Result<RateLimits> {
    run(support::cli_command(program, ["usage", "--json"]))
}

/// Reads the CLI sign-in stored in `profile`, named after the account in
/// the same token snapshot agy reads.
pub(super) fn read_profile(program: &Path, profile: &Path) -> Result<RateLimits> {
    let home = usage_home(profile)?;
    // A retired worker can still be reading the profile its successor reads;
    // the token copy must stay the one this read names until agy has read it.
    let lock = home_lock(&home);
    let _reading = lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let email = || -> Result<Option<String>> {
        let token = fs::read(profile.join("antigravity-acp/antigravity-oauth-token"))
            .context("read the Antigravity profile sign-in")?;
        Ok(super::parse_credential_blob(&token)?.email)
    };
    let token = fs::read(profile.join("antigravity-acp/antigravity-oauth-token"))
        .context("read the Antigravity profile sign-in")?;
    let account = super::parse_credential_blob(&token)?.email;
    copy_token(&token, &home)?;
    let mut command = support::cli_command(program, ["usage", "--json"]);
    for key in super::renew::CLEARED_ENVIRONMENT {
        command.env_remove(key);
    }
    // In "SSH mode" agy reads and renews the token file under its home
    // instead of the one keyring entry every profile shares.
    command
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("SSH_CONNECTION", "127.0.0.1 0 127.0.0.1 0")
        .env("AGY_ACP_FORCE_FILE_STORAGE", "1")
        .current_dir(&home);
    if let Some(bundle) = ca_bundle() {
        command.env("SSL_CERT_FILE", bundle);
    }
    let limits = run(command)?;
    // T3 Code copies into a shared usage home without this lock, so a switch
    // of account during the read could leave agy reading the new account.
    // Such a reading is dropped rather than named after the old account.
    ensure!(
        email()? == account,
        "the Antigravity profile changed accounts during the quota read"
    );
    Ok(super::signed_in_as(limits, account))
}

/// One lock per usage home, so Minibar's reads and activations of a profile take turns.
pub(super) fn home_lock(home: &Path) -> Arc<Mutex<()>> {
    static LOCKS: Mutex<BTreeMap<PathBuf, Arc<Mutex<()>>>> = Mutex::new(BTreeMap::new());
    LOCKS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .entry(home.to_path_buf())
        .or_default()
        .clone()
}

/// T3 Code's usage home for the profile when it has made one, so the two
/// apps share one copy of agy's state, and otherwise Minibar's own.
pub(super) fn usage_home(profile: &Path) -> Result<PathBuf> {
    let t3_code = profile.join(T3_CODE_USAGE_HOME);
    if t3_code.is_dir() {
        return Ok(t3_code);
    }
    let digest = Sha256::digest(profile.as_os_str().as_encoded_bytes());
    let name = digest
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    Ok(crate::platform::paths::antigravity_usage_homes()?.join(name))
}

/// Copies the profile's token before each read, so the read follows the
/// profile's current account. The copy replaces the old one in one rename:
/// T3 Code may be reading the same file, and a retired worker may still be
/// copying, so each copy is staged under a name of its own.
pub(super) fn copy_token(token: &[u8], home: &Path) -> Result<()> {
    static STAGED: AtomicU64 = AtomicU64::new(0);
    let folder = home.join(".gemini/antigravity-cli");
    fs::create_dir_all(&folder).context("create the Antigravity usage home")?;
    let target = folder.join("antigravity-oauth-token");
    let staged = folder.join(format!(
        "antigravity-oauth-token.minibar-{}-{}",
        std::process::id(),
        STAGED.fetch_add(1, Ordering::Relaxed)
    ));
    let copied = write_private(&staged, token)
        .context("copy the Antigravity profile sign-in")
        .and_then(|()| {
            fs::rename(&staged, &target).context("replace the Antigravity usage sign-in")
        });
    if copied.is_err() {
        let _ = fs::remove_file(&staged);
    }
    copied
}

/// Creates the file readable by its owner alone before any token byte is in
/// it.
fn write_private(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(contents)?;
    file.sync_all()
}

/// Moving `HOME` can hide the system certificates from agy on Linux; T3 Code
/// names the bundle explicitly unless the user already did.
pub(super) fn ca_bundle() -> Option<PathBuf> {
    if !cfg!(target_os = "linux")
        || std::env::var_os("SSL_CERT_FILE").is_some()
        || std::env::var_os("SSL_CERT_DIR").is_some()
    {
        return None;
    }
    std::env::var_os("NIX_SSL_CERT_FILE")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .into_iter()
        .chain(
            [
                "/etc/ssl/certs/ca-bundle.crt",
                "/etc/ssl/certs/ca-certificates.crt",
                "/etc/pki/tls/certs/ca-bundle.crt",
                "/etc/ssl/cert.pem",
            ]
            .map(PathBuf::from),
        )
        .find(|path| path.is_file())
}

fn run(command: Command) -> Result<RateLimits> {
    let output =
        support::command_stdout(command, TIMEOUT).context("`agy usage --json` did not complete")?;
    parse(&output)
}

/// `agy usage --json` prints the quota summary's groups under
/// `command.data`, with snake_case fields.
fn parse(output: &str) -> Result<RateLimits> {
    let value: Value =
        serde_json::from_str(output.trim()).context("parse `agy usage --json` output")?;
    if let Some(status) = value.get("status").and_then(Value::as_str) {
        ensure!(status == "SUCCESS", "`agy usage` reported {status}");
    }
    let data = value
        .pointer("/command/data")
        .context("`agy usage --json` reported no quota")?;
    // agy does not report the plan, so none is shown rather than a guess.
    super::limits_from_summary(data, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::registry::{
        ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID, ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID,
    };
    use crate::quota::limits::LimitWindow;

    fn weekly<'a>(limits: &'a RateLimits, id: &str) -> &'a LimitWindow {
        &limits
            .additional_limits
            .iter()
            .find(|limit| limit.id == id)
            .unwrap()
            .window
    }

    fn at(value: &str) -> Option<chrono::DateTime<chrono::Utc>> {
        super::super::parse_timestamp(value)
    }

    #[test]
    fn reads_agy_usage_json() {
        // Printed by `agy usage --json` (agy 1.5.23), descriptions trimmed.
        let output = r#"{"conversation_id":"","status":"SUCCESS","response":"","command":{"name":"usage","data":{"description":"","groups":[
            {"name":"Gemini Models","description":"","buckets":[
                {"id":"gemini-weekly","name":"Weekly Limit Remaining","window":"weekly","remaining_fraction":0.604118287563324,"reset_time":"2026-12-08T09:55:44Z"},
                {"id":"gemini-5h","name":"Five Hour Limit Remaining","window":"5h","remaining_fraction":1,"reset_time":"2026-12-03T12:46:22Z"}]},
            {"name":"Claude and GPT models","description":"","buckets":[
                {"id":"3p-weekly","name":"Weekly Limit Remaining","window":"weekly","remaining_fraction":0.9519414305686951,"reset_time":"2026-12-03T22:49:46Z"},
                {"id":"3p-5h","name":"Five Hour Limit Remaining","window":"5h","remaining_fraction":1,"reset_time":"1970-01-01T00:00:00Z"}]}]}}}"#;
        let limits = parse(output).unwrap();
        assert_eq!(limits.plan_type, None);
        assert_eq!(limits.primary.used_percent, Some(0));
        assert_eq!(limits.primary.duration_minutes, Some(300));
        assert_eq!(limits.primary.resets_at, at("2026-12-03T12:46:22Z"));
        // An unused 5h bucket resets at the Unix epoch, which means none.
        assert_eq!(limits.secondary.used_percent, Some(0));
        assert_eq!(limits.secondary.resets_at, None);
        let gemini = weekly(&limits, ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID);
        assert_eq!(gemini.used_percent, Some(40));
        assert_eq!(gemini.duration_minutes, Some(super::super::WEEKLY_MINUTES));
        let third_party = weekly(&limits, ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID);
        assert_eq!(third_party.used_percent, Some(5));
        assert_eq!(third_party.resets_at, at("2026-12-03T22:49:46Z"));
    }

    #[test]
    fn agy_usage_failures_are_errors() {
        for output in [
            "Error: Please sign in",
            r#"{"status":"ERROR","command":{"data":{"groups":[]}}}"#,
            r#"{"status":"SUCCESS","command":{"name":"usage"}}"#,
            r#"{"status":"SUCCESS","command":{"data":{"groups":[]}}}"#,
        ] {
            assert!(parse(output).is_err(), "{output}");
        }
    }

    #[test]
    fn prefers_t3_codes_usage_home_and_replaces_the_token_copy() {
        let profile = tempfile::tempdir().unwrap();
        let t3_code = profile.path().join(T3_CODE_USAGE_HOME);
        fs::create_dir_all(&t3_code).unwrap();
        assert_eq!(usage_home(profile.path()).unwrap(), t3_code);

        let copy = t3_code.join(".gemini/antigravity-cli/antigravity-oauth-token");
        for token in ["first", "second"] {
            copy_token(token.as_bytes(), &t3_code).unwrap();
            assert_eq!(fs::read_to_string(&copy).unwrap(), token);
        }
        assert_eq!(fs::read_dir(copy.parent().unwrap()).unwrap().count(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&copy).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn a_profile_without_t3_codes_home_gets_its_own() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let home = usage_home(first.path()).unwrap();
        assert!(!home.starts_with(first.path()));
        assert_eq!(home, usage_home(first.path()).unwrap());
        assert_ne!(home, usage_home(second.path()).unwrap());
    }
}
