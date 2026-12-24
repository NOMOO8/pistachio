//! The Google account shared projects use (see the `google` crate), kept as a global: signed
//! in once, it stays signed in (its refresh token in `<app dir>/google/account.json`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use google::oauth::{Cancelled, SignIn};
use google::{Account, AccountFile, Client, Drive, Session};
use gpui_kit::{App, AppContext as _, BorrowAppContext as _, Global};

/// How long the browser's sign-in page may take.
const SIGN_IN_TIMEOUT: Duration = Duration::from_mins(10);

#[derive(Default)]
pub struct Google {
    /// `None` in a build without Pistachio's OAuth client: sharing is unavailable.
    client: Option<Client>,
    /// `None` when pi's settings folder is unknown (nowhere to keep the account).
    file: Option<AccountFile>,
    session: Option<Arc<Session>>,
    /// Set while the browser's sign-in page is open; setting it cancels.
    signing_in: Option<Arc<AtomicBool>>,
    /// Why the last sign-in failed.
    error: Option<String>,
    /// Set from signing out until signing in again: shared projects are hidden meanwhile.
    logged_out: bool,
}

/// Kept while signed out (`<app dir>/google/signed-out`), so shared projects stay hidden after a
/// restart.
fn logged_out_marker(file: &AccountFile) -> Option<std::path::PathBuf> {
    Some(file.path().parent()?.join("signed-out"))
}

impl Global for Google {}

impl Google {
    pub fn load() -> Self {
        if cfg!(test) {
            return Self::default();
        }
        let client = Client::configured();
        let file = pi_sessions::app_dir().map(|dir| AccountFile::in_app_dir(&dir));
        let session = client
            .clone()
            .zip(file.as_ref().and_then(AccountFile::load))
            .map(|(client, account)| Arc::new(Session::new(client, account)));
        let logged_out = file
            .as_ref()
            .and_then(logged_out_marker)
            .is_some_and(|marker| marker.exists());
        Self {
            client,
            file,
            session,
            signing_in: None,
            error: None,
            logged_out,
        }
    }

    /// Signed in as `account`, keeping it in `dir`: for tests.
    #[cfg(test)]
    pub fn signed_in_for_test(account: Account, dir: &std::path::Path) -> Self {
        let client = Client {
            id: "test".into(),
            secret: "test".into(),
        };
        Self {
            session: Some(Arc::new(Session::new(client.clone(), account))),
            client: Some(client),
            file: Some(AccountFile::in_app_dir(dir)),
            ..Self::default()
        }
    }

    /// Whether this build can sign in to Google at all.
    pub fn available(&self) -> bool {
        self.client.is_some() && self.file.is_some()
    }

    pub fn account(&self) -> Option<&Account> {
        self.session.as_deref().map(Session::account)
    }

    /// The signed-in account's session.
    pub fn session(&self) -> Option<Arc<Session>> {
        self.session.clone()
    }

    pub fn client(&self) -> Option<Client> {
        self.client.clone()
    }

    /// Takes `session` (the same account, now allowing more) in place of the current one, if
    /// that account is still the one signed in.
    pub fn update_session(session: Arc<Session>, cx: &mut App) {
        let this = cx.default_global::<Self>();
        if this.account().map(|account| &account.email) != Some(&session.account().email) {
            return;
        }
        if let Some(file) = &this.file
            && let Err(error) = file.save(session.account())
        {
            log::warn!("could not save the Google account: {error}");
        }
        this.session = Some(session);
    }

    /// They said no to sending invitations from Gmail: remember it, so Google Drive sends
    /// them from now on without asking.
    pub fn decline_gmail(cx: &mut App) {
        let this = cx.default_global::<Self>();
        let (Some(session), Some(client)) = (&this.session, &this.client) else {
            return;
        };
        let account = Account {
            gmail_declined: true,
            ..session.account().clone()
        };
        Self::update_session(Arc::new(Session::new(client.clone(), account)), cx);
    }

    /// Drive, as the signed-in account.
    pub fn drive(&self) -> Option<Drive> {
        let session: Arc<dyn google::TokenSource> = self.session.clone()?;
        Some(Drive::new(session))
    }

    pub fn signing_in(&self) -> bool {
        self.signing_in.is_some()
    }

    /// Whether the account was signed out here (not by Google), and no one signed in since.
    pub fn logged_out(&self) -> bool {
        self.logged_out
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Opens Google's sign-in page in the browser and waits (in the background) for it.
    pub fn sign_in(cx: &mut App) {
        let this = cx.default_global::<Self>();
        if this.signing_in.is_some() {
            return;
        }
        let Some(client) = this.client.clone() else {
            return;
        };
        let hint = this.account().map(|account| account.email.clone());
        let sign_in = match SignIn::start(&client, hint.as_deref()) {
            Ok(sign_in) => sign_in,
            Err(error) => {
                this.error = Some(format!("{error:#}"));
                cx.refresh_windows();
                return;
            }
        };
        let cancel = Arc::new(AtomicBool::new(false));
        this.signing_in = Some(cancel.clone());
        this.error = None;
        cx.open_url(sign_in.url());
        cx.refresh_windows();
        cx.spawn(async move |cx| {
            let result = cx
                .background_spawn(async move {
                    Session::sign_in(client, sign_in, SIGN_IN_TIMEOUT, || {
                        cancel.load(Ordering::Relaxed)
                    })
                })
                .await;
            cx.update(|cx| Self::signed_in(result, cx));
        })
        .detach();
    }

    fn signed_in(result: anyhow::Result<Session>, cx: &mut App) {
        cx.update_global::<Self, _>(|this, _| {
            this.signing_in = None;
            match result {
                Ok(session) => {
                    if let Some(file) = &this.file
                        && let Err(error) = file.save(session.account())
                    {
                        log::warn!("could not save the Google account: {error}");
                    }
                    log::info!("signed in to Google");
                    this.session = Some(Arc::new(session));
                    this.logged_out = false;
                    if let Some(marker) = this.file.as_ref().and_then(logged_out_marker) {
                        let _ = std::fs::remove_file(marker);
                    }
                }
                Err(error) if error.is::<Cancelled>() => {}
                Err(error) => {
                    log::warn!("Google sign-in: {error:#}");
                    this.error = Some(format!("{error:#}"));
                }
            }
        });
        cx.refresh_windows();
    }

    /// Stops waiting for the browser.
    pub fn cancel_sign_in(cx: &mut App) {
        if let Some(cancel) = cx.default_global::<Self>().signing_in.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        cx.refresh_windows();
    }

    /// Forgets the account here, and tells Google to forget Pistachio's tokens.
    pub fn sign_out(cx: &mut App) {
        log::info!("signed out of Google");
        let this = cx.default_global::<Self>();
        let session = this.session.take();
        this.logged_out = true;
        if let Some(file) = &this.file {
            if let Err(error) = file.remove() {
                log::warn!("could not remove the Google account: {error}");
            }
            if let Some(marker) = logged_out_marker(file)
                && let Some(dir) = marker.parent()
            {
                let _ = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(marker, ""));
            }
        }
        if let Some(session) = session
            && !cfg!(test)
        {
            cx.background_spawn(async move {
                if let Ok(session) = Arc::try_unwrap(session) {
                    session.sign_out();
                }
            })
            .detach();
        }
        cx.refresh_windows();
    }

    /// Signs out, then opens Google's sign-in page, which asks which account to use.
    pub fn use_another_account(cx: &mut App) {
        Self::sign_out(cx);
        cx.default_global::<Self>().error = None;
        Self::sign_in(cx);
    }

    /// After a call failed: when Google signed the account out, forget it too.
    pub fn check_signed_out(error: &anyhow::Error, cx: &mut App) {
        if google::is_signed_out(error) {
            log::warn!("Google signed the account out: {error:#}");
            let this = cx.default_global::<Self>();
            this.session = None;
            this.error = Some(widgets::i18n::t(
                "Google signed you out. Sign in again to keep sharing.",
            ));
            if let Some(file) = &this.file {
                let _ = file.remove();
            }
            cx.refresh_windows();
        }
    }
}
