//! Freebuff Desktop's sign-in for the production quota API.

use std::{
    collections::BTreeMap,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use directories::BaseDirs;
use serde::{Deserialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

use super::{API_ORIGIN, SignIn};

const MAX_PROFILE_BYTES: u64 = 8 * 1024 * 1024;

pub(super) fn installation(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = explicit.filter(|path| path.is_file() || path.is_dir()) {
        return Some(path.to_path_buf());
    }
    #[cfg(windows)]
    if let Some(path) = BaseDirs::new()
        .map(|dirs| {
            dirs.data_local_dir()
                .join("Programs/@codebufffreebuff-desktop/Freebuff.exe")
        })
        .filter(|path| path.is_file())
    {
        return Some(path);
    }
    let state = state_path()?;
    state
        .is_file()
        .then(|| state.parent().unwrap_or(&state).to_path_buf())
}

pub(super) fn has_sign_in() -> bool {
    let Some(path) = state_path() else {
        return false;
    };
    plaintext(&path).is_ok_and(|auth| auth.is_some())
        || (cfg!(windows) && ciphertext(&path).is_ok_and(|auth| auth.is_some()))
}

pub(super) fn read_sign_in() -> Result<Option<SignIn>> {
    let Some(path) = state_path() else {
        return Ok(None);
    };
    if let Some(auth) = plaintext(&path)? {
        return Ok(Some(auth));
    }
    let Some(envelope) = ciphertext(&path)? else {
        return Ok(None);
    };
    let raw = decrypt(&envelope).context(crate::i18n::english("freebuff-keychain-unavailable"))?;
    let auth: DesktopAuth =
        serde_json::from_slice(&raw).context("decode Freebuff Desktop sign-in")?;
    auth.into_sign_in()
        .map(Some)
        .context("Freebuff Desktop sign-in has no token")
}

fn state_path() -> Option<PathBuf> {
    std::env::var_os("FREEBUFF_DESKTOP_STATE_PATH")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            Some(
                BaseDirs::new()?
                    .home_dir()
                    .join(".config/freebuff-desktop/state.json"),
            )
        })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DesktopState {
    #[serde(default)]
    auth_sessions: BTreeMap<String, DesktopAuth>,
    auth_host: Option<String>,
    auth_token: Option<String>,
    auth_user: Option<DesktopUser>,
}

impl Drop for DesktopState {
    fn drop(&mut self) {
        self.auth_token.zeroize();
    }
}

#[derive(Deserialize)]
struct DesktopAuth {
    #[serde(default)]
    token: String,
    user: Option<DesktopUser>,
}

#[derive(Deserialize)]
struct DesktopUser {
    email: Option<String>,
    name: Option<String>,
}

impl Drop for DesktopAuth {
    fn drop(&mut self) {
        self.token.zeroize();
    }
}

impl DesktopAuth {
    fn into_sign_in(mut self) -> Option<SignIn> {
        if self.token.trim().is_empty() {
            return None;
        }
        Some(SignIn {
            token: Zeroizing::new(std::mem::take(&mut self.token)),
            account_name: self.user.take().and_then(|user| {
                user.email
                    .filter(|email| !email.trim().is_empty())
                    .or_else(|| user.name.filter(|name| !name.trim().is_empty()))
            }),
        })
    }
}

fn plaintext(state_path: &Path) -> Result<Option<SignIn>> {
    let Some(mut state) = read_json::<DesktopState>(state_path)? else {
        return Ok(None);
    };
    if let Some(auth) = state
        .auth_sessions
        .remove(API_ORIGIN)
        .and_then(DesktopAuth::into_sign_in)
    {
        return Ok(Some(auth));
    }
    // Older versions stored a single account. An omitted host implied production.
    if state
        .auth_host
        .as_deref()
        .is_some_and(|host| !host.is_empty() && host != API_ORIGIN)
    {
        return Ok(None);
    }
    Ok(DesktopAuth {
        token: state.auth_token.take().unwrap_or_default(),
        user: state.auth_user.take(),
    }
    .into_sign_in())
}

fn ciphertext(state_path: &Path) -> Result<Option<String>> {
    let mut secrets_path = state_path.as_os_str().to_os_string();
    secrets_path.push(".auth-secrets.json");
    let key = format!("auth/{:x}", Sha256::digest(API_ORIGIN));
    Ok(
        read_json::<BTreeMap<String, String>>(Path::new(&secrets_path))?
            .and_then(|mut entries| entries.remove(&key)),
    )
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    let context = || {
        format!(
            "read Freebuff Desktop {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        )
    };
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(context),
    };
    let mut raw = Zeroizing::new(Vec::new());
    file.take(MAX_PROFILE_BYTES + 1)
        .read_to_end(&mut raw)
        .with_context(context)?;
    ensure!(
        raw.len() as u64 <= MAX_PROFILE_BYTES,
        "Freebuff Desktop profile is too large"
    );
    serde_json::from_slice(&raw).map(Some).with_context(context)
}

#[cfg(windows)]
fn decrypt(envelope: &str) -> Result<Zeroizing<Vec<u8>>> {
    use crate::providers::claude::desktop::{decrypt_oscrypt_v10, master_key};

    let root = BaseDirs::new()
        .context("Freebuff Desktop user-data directory is unavailable")?
        .config_dir()
        .join("Freebuff");
    let key = Zeroizing::new(master_key(&root)?);
    decrypt_oscrypt_v10(envelope, &key).map(Zeroizing::new)
}

#[cfg(not(windows))]
fn decrypt(_: &str) -> Result<Zeroizing<Vec<u8>>> {
    anyhow::bail!("encrypted Freebuff Desktop sign-in is unsupported on Linux")
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn selects_the_production_account_in_both_desktop_stores() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state.json");
        fs::write(&state, serde_json::json!({
            "authSessions": {
                API_ORIGIN: { "token": "desktop-fixture", "user": { "email": "example@example.invalid" } },
                "https://staging.example.invalid": { "token": "staging-fixture" }
            },
            "authToken": "legacy-fixture"
        }).to_string()).unwrap();
        let auth = plaintext(&state).unwrap().unwrap();
        assert_eq!(auth.token.as_str(), "desktop-fixture");
        assert_eq!(
            auth.account_name.as_deref(),
            Some("example@example.invalid")
        );
        fs::write(
            &state,
            r#"{"authHost":"https://staging.example.invalid","authToken":"staging-fixture"}"#,
        )
        .unwrap();
        assert!(plaintext(&state).unwrap().is_none());

        fs::write(temp.path().join("state.json.auth-secrets.json"), serde_json::json!({
            "auth/405ddefe85d9d1c60f1101dac8b86ce54ece326675fc8ba4f73048fe1dc4c902": "desktop-envelope",
            "auth/staging-fixture": "staging-envelope"
        }).to_string()).unwrap();
        assert_eq!(
            ciphertext(&state).unwrap().as_deref(),
            Some("desktop-envelope")
        );
    }
}
