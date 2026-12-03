//! Read the credentials written by agy ACP into an isolated GEMINI_HOME.

use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
    time::Instant,
};

use anyhow::{Context, Result, bail, ensure};
use chrono::{Duration, Utc};
use serde::Deserialize;

use crate::quota::limits::RateLimits;

use super::{AntigravitySession, cli_usage, parse_credential_blob, renew, session_is_stale};

/// How long a profile whose sign-in agy could not renew waits before the
/// next attempt, so a signed-out account does not start agy on every poll.
const RENEW_RETRY: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// Shown while a profile's sign-in is expired and agy could not renew it.
const RENEWAL_FAILED: &str = "antigravity-renewal-failed";

pub(super) struct Profile {
    home: PathBuf,
    cached: Option<(AcpCredential, AntigravitySession)>,
    /// When agy last failed to renew this profile's CLI sign-in.
    renew_failed_at: Option<Instant>,
    /// Renews the profile's CLI sign-in; tests replace agy.
    renew: Renew,
    /// Turns true when the worker reading this profile is shut down.
    retired: Arc<AtomicBool>,
}

/// Renews the sign-in at a profile with the CLI in a folder, given a check of
/// whether its token is current and the worker's retired flag.
type Renew = fn(&Path, Option<&Path>, &dyn Fn() -> bool, &AtomicBool) -> Result<()>;

#[derive(Deserialize, PartialEq, Eq)]
struct AcpCredential {
    client_id: String,
    client_secret: String,
    refresh_token: String,
    project_id: Option<String>,
}

impl AcpCredential {
    fn parse(contents: &[u8]) -> Result<Self> {
        let credential: Self = serde_json::from_slice(contents)
            .ok()
            .context("Invalid Antigravity ACP sign-in")?;
        ensure!(
            [
                &credential.client_id,
                &credential.client_secret,
                &credential.refresh_token
            ]
            .into_iter()
            .all(|value| !value.trim().is_empty()),
            "Incomplete Antigravity ACP sign-in"
        );
        Ok(credential)
    }

    fn refresh(&self, agent: &ureq::Agent) -> Result<AntigravitySession> {
        #[derive(Deserialize)]
        struct Grant {
            access_token: String,
            expires_in: i64,
        }

        let response = crate::platform::net::provider_response(
            agent
                .post("https://oauth2.googleapis.com/token")
                .send_form(&[
                    ("grant_type", "refresh_token"),
                    ("client_id", &self.client_id),
                    ("client_secret", &self.client_secret),
                    ("refresh_token", &self.refresh_token),
                ]),
            "Antigravity ACP sign-in",
            "Antigravity ACP sign-in was rejected; sign in again with this profile",
        )?;
        let text = response
            .into_string()
            .context("Read Antigravity OAuth response")?;
        let grant: Grant = serde_json::from_str(&text)
            .ok()
            .context("Invalid Antigravity OAuth response")?;
        let expires_at = Duration::try_seconds(grant.expires_in)
            .and_then(|duration| Utc::now().checked_add_signed(duration));
        ensure!(
            !grant.access_token.trim().is_empty() && !session_is_stale(expires_at),
            "Antigravity OAuth returned no usable access token"
        );
        Ok(AntigravitySession {
            access_token: grant.access_token,
            expires_at,
            // The older ACP sign-in file does not name its account.
            email: None,
        })
    }
}

enum Credential {
    Cli(AntigravitySession),
    Acp(AcpCredential),
}

impl Profile {
    pub(super) fn new(home: PathBuf) -> Self {
        Self {
            home,
            cached: None,
            renew_failed_at: None,
            renew: renew::renew,
            retired: Arc::default(),
        }
    }

    /// The flag that turns true when the worker reading this profile is
    /// shut down; a renewal still waiting for its turn then starts no agy.
    pub(super) fn set_retired_flag(&mut self, retired: Arc<AtomicBool>) {
        self.retired = retired;
    }

    fn credential(&self) -> Result<Credential> {
        ensure!(
            self.home.is_absolute(),
            "Choose an absolute Antigravity profile folder"
        );
        let directory = self.home.join("antigravity-acp");
        // agy 1.5 stores its sign-in separately from older ACP releases.
        // If both exist, the CLI login wins over a leftover ACP token.
        match fs::read(directory.join("antigravity-oauth-token")) {
            Ok(contents) => return Ok(Credential::Cli(parse_credential_blob(&contents)?)),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("Read Antigravity CLI profile sign-in"),
        }
        match fs::read(directory.join("acp_token.json")) {
            Ok(contents) => Ok(Credential::Acp(AcpCredential::parse(&contents)?)),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                bail!(
                    "Antigravity profile has no sign-in; use agy acp --login with this GEMINI_HOME or select a signed-in T3 Code profile"
                )
            }
            Err(error) => Err(error).context("Read Antigravity ACP profile sign-in"),
        }
    }

    pub(super) fn signed_in(&self) -> bool {
        self.credential().is_ok()
    }

    /// A current session for this profile. An expired CLI sign-in is renewed
    /// by agy (found through `cli_folder` or T3 Code) before giving up.
    pub(super) fn session(
        &mut self,
        agent: &ureq::Agent,
        cli_folder: Option<&Path>,
    ) -> Result<(AntigravitySession, Option<&str>)> {
        match self.credential() {
            Ok(Credential::Acp(credential)) => {
                if self.cached.as_ref().is_none_or(|(cached, session)| {
                    *cached != credential || session_is_stale(session.expires_at)
                }) {
                    self.cached = None;
                    let session = credential.refresh(agent)?;
                    self.cached = Some((credential, session));
                }
                let (credential, session) = self
                    .cached
                    .as_ref()
                    .context("Missing Antigravity session")?;
                Ok((
                    session.clone(),
                    credential.project_id.as_deref().filter(|id| !id.is_empty()),
                ))
            }
            Ok(Credential::Cli(session)) => {
                self.cached = None;
                if !session_is_stale(session.expires_at) {
                    return Ok((session, None));
                }
                Ok((self.renew_cli_session(cli_folder)?, None))
            }
            Err(error) => {
                self.cached = None;
                Err(error)
            }
        }
    }

    /// The quota through `agy usage`, run by the agy that would renew this
    /// profile. `None` when there is no CLI sign-in or no agy: agy reads only
    /// the CLI token, and renews it in its copy, so no renewal is needed here.
    pub(super) fn read_cli_usage(&self, cli_folder: Option<&Path>) -> Option<Result<RateLimits>> {
        let Ok(Credential::Cli(session)) = self.credential() else {
            return None;
        };
        let program = renew::candidates(cli_folder).into_iter().next()?;
        Some(
            cli_usage::read_profile(&program, &self.home)
                .map(|limits| super::signed_in_as(limits, session.email)),
        )
    }

    /// The profile's CLI sign-in, if its token is current.
    fn current_cli_session(&self) -> Option<AntigravitySession> {
        match self.credential() {
            Ok(Credential::Cli(session)) if !session_is_stale(session.expires_at) => Some(session),
            _ => None,
        }
    }

    /// agy renews the access token from the refresh token it keeps in the
    /// profile; the renewed file is read back like any other sign-in.
    fn renew_cli_session(&mut self, cli_folder: Option<&Path>) -> Result<AntigravitySession> {
        if self
            .renew_failed_at
            .is_some_and(|failed| failed.elapsed() < RENEW_RETRY)
        {
            bail!(crate::i18n::english(RENEWAL_FAILED));
        }
        let outcome = (self.renew)(
            &self.home,
            cli_folder,
            &|| self.current_cli_session().is_some(),
            &self.retired,
        );
        // The token file decides: agy can renew it and still report an error.
        let renewed = match (self.current_cli_session(), outcome) {
            (Some(session), _) => Ok(session),
            (None, Ok(())) => Err(anyhow::anyhow!(
                "agy left the profile without a current sign-in"
            )),
            (None, Err(error)) => Err(error),
        };
        match renewed {
            Ok(session) => {
                self.renew_failed_at = None;
                crate::platform::logger::info("Antigravity profile sign-in renewed through agy");
                Ok(session)
            }
            Err(error) => {
                self.renew_failed_at = Some(Instant::now());
                crate::platform::logger::info(format!(
                    "Antigravity profile sign-in renewal failed: {error:#}"
                ));
                bail!(crate::i18n::english(RENEWAL_FAILED))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn write_token(profile: &Path, token: &str, expiry: i64) {
        let directory = profile.join("antigravity-acp");
        fs::create_dir_all(&directory).unwrap();
        fs::write(
            directory.join("antigravity-oauth-token"),
            json!({"token": {"access_token": token, "refresh_token": "kept", "expiry": expiry}})
                .to_string(),
        )
        .unwrap();
    }

    fn refused(_: &Path, _: Option<&Path>, _: &dyn Fn() -> bool, _: &AtomicBool) -> Result<()> {
        bail!("agy refused authenticate: No browser is available here")
    }

    #[test]
    fn an_expired_cli_sign_in_is_renewed_by_agy() {
        fn renewed(
            profile: &Path,
            cli_folder: Option<&Path>,
            _: &dyn Fn() -> bool,
            _: &AtomicBool,
        ) -> Result<()> {
            assert_eq!(cli_folder, Some(Path::new("agy-folder")));
            write_token(
                profile,
                "renewed-token",
                (Utc::now() + Duration::hours(1)).timestamp(),
            );
            Ok(())
        }
        let temp = tempfile::tempdir().unwrap();
        write_token(temp.path(), "expired-token", 1);
        let mut profile = Profile::new(temp.path().to_path_buf());
        profile.renew = renewed;
        let (session, project) = profile
            .session(&ureq::Agent::new(), Some(Path::new("agy-folder")))
            .unwrap();
        assert_eq!(session.access_token, "renewed-token");
        assert_eq!(project, None);
    }

    #[test]
    fn a_renewed_token_counts_even_when_agy_reports_an_error() {
        fn renewed_then_failed(
            profile: &Path,
            _: Option<&Path>,
            _: &dyn Fn() -> bool,
            _: &AtomicBool,
        ) -> Result<()> {
            write_token(
                profile,
                "renewed-token",
                (Utc::now() + Duration::hours(1)).timestamp(),
            );
            bail!("agy stopped before answering authenticate")
        }
        let temp = tempfile::tempdir().unwrap();
        write_token(temp.path(), "expired-token", 1);
        let mut profile = Profile::new(temp.path().to_path_buf());
        profile.renew = renewed_then_failed;
        let (session, _) = profile.session(&ureq::Agent::new(), None).unwrap();
        assert_eq!(session.access_token, "renewed-token");
    }

    #[test]
    fn the_renewer_is_told_whether_the_token_is_current() {
        fn checks(
            profile: &Path,
            _: Option<&Path>,
            current: &dyn Fn() -> bool,
            _: &AtomicBool,
        ) -> Result<()> {
            assert!(!current());
            write_token(
                profile,
                "renewed-token",
                (Utc::now() + Duration::hours(1)).timestamp(),
            );
            assert!(current());
            Ok(())
        }
        let temp = tempfile::tempdir().unwrap();
        write_token(temp.path(), "expired-token", 1);
        let mut profile = Profile::new(temp.path().to_path_buf());
        profile.renew = checks;
        assert!(profile.session(&ureq::Agent::new(), None).is_ok());
    }

    #[test]
    fn the_renewer_is_given_the_workers_retired_flag() {
        static RETIRED_SEEN: AtomicUsize = AtomicUsize::new(0);
        fn sees(
            _: &Path,
            _: Option<&Path>,
            _: &dyn Fn() -> bool,
            retired: &AtomicBool,
        ) -> Result<()> {
            if retired.load(Ordering::Acquire) {
                RETIRED_SEEN.fetch_add(1, Ordering::SeqCst);
            }
            bail!("the instance stopped before the renewal finished")
        }
        let temp = tempfile::tempdir().unwrap();
        write_token(temp.path(), "expired-token", 1);
        let mut profile = Profile::new(temp.path().to_path_buf());
        profile.renew = sees;
        let retired = Arc::new(AtomicBool::new(false));
        profile.set_retired_flag(Arc::clone(&retired));
        retired.store(true, Ordering::Release);
        assert!(profile.session(&ureq::Agent::new(), None).is_err());
        assert_eq!(RETIRED_SEEN.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_renewal_that_leaves_the_token_expired_fails() {
        fn did_nothing(
            _: &Path,
            _: Option<&Path>,
            _: &dyn Fn() -> bool,
            _: &AtomicBool,
        ) -> Result<()> {
            Ok(())
        }
        let temp = tempfile::tempdir().unwrap();
        write_token(temp.path(), "expired-token", 1);
        let mut profile = Profile::new(temp.path().to_path_buf());
        profile.renew = did_nothing;
        let error = profile
            .session(&ureq::Agent::new(), None)
            .err()
            .expect("the token is still expired");
        assert!(error.to_string().contains("could not renew"), "{error}");
    }

    #[test]
    fn a_failed_renewal_is_not_retried_on_every_poll() {
        static ATTEMPTS: AtomicUsize = AtomicUsize::new(0);
        fn counted(_: &Path, _: Option<&Path>, _: &dyn Fn() -> bool, _: &AtomicBool) -> Result<()> {
            ATTEMPTS.fetch_add(1, Ordering::SeqCst);
            bail!("signed out")
        }
        let temp = tempfile::tempdir().unwrap();
        write_token(temp.path(), "expired-token", 1);
        let mut profile = Profile::new(temp.path().to_path_buf());
        profile.renew = counted;
        let agent = ureq::Agent::new();
        assert!(profile.session(&agent, None).is_err());
        assert!(profile.session(&agent, None).is_err());
        assert_eq!(ATTEMPTS.load(Ordering::SeqCst), 1);
        // Signing in again elsewhere (T3 Code) is picked up at once.
        write_token(
            temp.path(),
            "fresh-token",
            (Utc::now() + Duration::hours(1)).timestamp(),
        );
        assert_eq!(
            profile.session(&agent, None).unwrap().0.access_token,
            "fresh-token"
        );
    }

    #[test]
    fn cli_login_overrides_old_acp_credentials_and_stays_in_its_profile() {
        let temp = tempfile::tempdir().unwrap();
        let work = temp.path().join("work");
        let personal = temp.path().join("personal");
        let work_acp = work.join("antigravity-acp");
        let personal_acp = personal.join("antigravity-acp");
        fs::create_dir_all(&work_acp).unwrap();
        fs::create_dir_all(&personal_acp).unwrap();
        fs::write(
            work_acp.join("acp_token.json"),
            r#"{"client_id":"client","client_secret":"secret","refresh_token":"old-login"}"#,
        )
        .unwrap();
        let mut work = Profile::new(work);
        work.renew = refused;
        let mut personal = Profile::new(personal);
        assert!(matches!(work.credential(), Ok(Credential::Acp(_))));
        assert!(!personal.signed_in());

        let token_file = |directory: &std::path::Path, token: &str, expiry| {
            fs::write(
                directory.join("antigravity-oauth-token"),
                json!({"token": {"access_token": token, "expiry": expiry}}).to_string(),
            )
            .unwrap();
        };
        let expiry = (Utc::now() + Duration::hours(1)).timestamp();
        token_file(&work_acp, "work-token", expiry);
        token_file(&personal_acp, "personal-token", expiry);
        let agent = ureq::Agent::new();
        assert_eq!(
            work.session(&agent, None).unwrap().0.access_token,
            "work-token"
        );
        assert_eq!(
            personal.session(&agent, None).unwrap().0.access_token,
            "personal-token"
        );
        token_file(&work_acp, "expired-token", 1);
        assert!(
            work.session(&agent, None)
                .err()
                .unwrap()
                .to_string()
                .contains("profile session expired")
        );
    }
}
