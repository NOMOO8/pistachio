//! Shared projects in the app: making one (its folder in the owner's Google Drive), inviting
//! people, joining from an invitation, and keeping every shared project's artifacts the same as
//! Drive's, in the background (see `projects::shared` and `projects::remote`).

mod join;
mod membership;
mod sync;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use google::gmail::{Email, Inline};
use google::oauth::{self, Cancelled, SignIn};
use google::{Account, Drive, Gmail, Session};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, AppContext as _, Global};
use projects::invitation::{self, LOGO_ID, LOGO_PNG};
use projects::remote::{Remote, RemoteEntry, Round, run_round};
use projects::shared::{self, DRIVE_MARK, MEMBERS, Member, MemberFile, Shared};
use projects::sync::Direction;

use crate::projects::Projects;
use crate::projects::google::Google;

use join::join;

pub(crate) use join::{notify, open_url};
pub(crate) use membership::{can_write, invite, is_hosted, remove_member, set_access, set_members};
pub(crate) use sync::{sync_all, sync_now};

/// How often shared projects sync while Pistachio is open.
const SYNC_EVERY: Duration = Duration::from_secs(30);

/// How long Google's page asking to send invitations from Gmail may take; after that, Google
/// Drive sends them.
const GMAIL_CONSENT_TIMEOUT: Duration = Duration::from_mins(3);

#[derive(Default)]
pub struct SharedProjects {
    /// A round is under way (one at a time).
    syncing: bool,
    /// Another round was asked for while one ran.
    again: bool,
    /// Why the last round of a project (by id) failed.
    errors: HashMap<String, String>,
    /// An invitation opened while signed out: joined once signed in.
    pending_join: Option<String>,
    /// The account the errors are about (another one starts afresh).
    account: Option<String>,
}

/// What stops a shared project from syncing, and what the user can do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub text: String,
    pub fix: Fix,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fix {
    /// Sign in to Google (in Settings, where Google's button is).
    SignIn,
    /// Sync again now.
    TryAgain,
}

/// Why shared project `project` isn't syncing, if it isn't: signed out (in a build that can
/// sign in), or its last round failed.
pub fn problem(project: &projects::Project, cx: &App) -> Option<Problem> {
    let shared = project.shared.as_ref()?;
    let google = cx.try_global::<Google>()?;
    if shared.hosted.is_none() && google.available() && google.account().is_none() {
        if google.signing_in() {
            return None;
        }
        // After a failed sign-in, or when Google signed the account out, why.
        let text = google.error().map_or_else(
            || widgets::i18n::t("Sign in with Google to sync this project."),
            |error| {
                let mut chars = error.chars();
                chars
                    .next()
                    .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
            },
        );
        return Some(Problem {
            text,
            fix: Fix::SignIn,
        });
    }
    let text = cx.try_global::<SharedProjects>()?.error(&project.id)?;
    Some(Problem {
        text: text.to_owned(),
        fix: Fix::TryAgain,
    })
}

impl Global for SharedProjects {}

impl SharedProjects {
    /// Why project `id`'s last sync failed, if it did, said plainly.
    pub fn error(&self, id: &str) -> Option<&str> {
        self.errors.get(id).map(String::as_str)
    }
}

pub fn init(cx: &mut App) {
    cx.set_global(Google::load());
    cx.set_global(SharedProjects::default());
    if cfg!(test) {
        return;
    }
    crate::projects::hosted::init(cx);
    // Signing in finishes an invitation opened while signed out. Another account starts
    // afresh: the last one's problems are no longer about it, and it syncs at once.
    cx.observe_global::<Google>(|cx| {
        let email = cx
            .global::<Google>()
            .account()
            .map(|account| account.email.clone());
        let this = cx.default_global::<SharedProjects>();
        if this.account == email {
            return;
        }
        this.account.clone_from(&email);
        this.errors.clear();
        if email.is_some() {
            if let Some(folder) = cx.default_global::<SharedProjects>().pending_join.take() {
                join(cx, &folder);
            }
            sync_all(cx);
        }
    })
    .detach();
    cx.spawn(async move |cx| {
        loop {
            cx.update(sync_all);
            cx.background_executor().timer(SYNC_EVERY).await;
        }
    })
    .detach();
}

/// Pistachio's folder in the user's My Drive, made the first time.
fn pistachio_folder(drive: &Drive) -> anyhow::Result<String> {
    let query = format!(
        "'root' in parents and trashed = false and mimeType = '{}' and \
         appProperties has {{ key='{DRIVE_MARK}' and value='root' }}",
        google::drive::FOLDER_MIME
    );
    if let Some(folder) = drive.search(&query)?.into_iter().next() {
        return Ok(folder.id);
    }
    Ok(drive
        .create_folder("Pistachio", None, &[(DRIVE_MARK, "root")])?
        .id)
}

/// Writes `me`'s file in the project's `members` folder, if it isn't there.
fn add_member_file(drive: &Drive, members_id: &str, me: &Account) -> anyhow::Result<()> {
    let name = format!("{}.json", me.email.to_lowercase());
    if drive
        .list_children(members_id)?
        .iter()
        .any(|file| file.name == name)
    {
        return Ok(());
    }
    let file = MemberFile {
        email: me.email.to_lowercase(),
        name: me.name.clone(),
        joined: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs()),
    };
    let bytes = serde_json::to_vec_pretty(&file)?;
    drive.upload(&name, members_id, "application/json", &bytes, &[])?;
    Ok(())
}

/// Makes the project's folders in Drive.
fn make_folders(drive: &Drive, name: &str, me: &Account) -> anyhow::Result<Shared> {
    let root = pistachio_folder(drive)?;
    let folder = drive.create_folder(name, Some(&root), &[(DRIVE_MARK, "project")])?;
    let artifacts = drive.create_folder(
        projects::ARTIFACTS,
        Some(&folder.id),
        &[(DRIVE_MARK, "artifacts")],
    )?;
    let members = drive.create_folder(MEMBERS, Some(&folder.id), &[(DRIVE_MARK, "members")])?;
    add_member_file(drive, &members.id, me)?;
    Ok(Shared {
        folder_id: folder.id,
        owner: me.email.to_lowercase(),
        artifacts_id: artifacts.id,
        members_id: members.id,
        members: vec![Member {
            email: me.email.to_lowercase(),
            name: me.name.clone(),
            joined: true,
            owner: true,
            reader: false,
            ..Member::default()
        }],
        account: me.email.to_lowercase(),
        hosted: None,
    })
}

/// Makes a shared project named `name`: here first, then its folder in Drive. `made` hears
/// its id and name as soon as it is made here; `done` hears the id once it is shared, or why
/// it couldn't be (then it stays a local project, or isn't made at all when `made` wasn't
/// called).
pub fn create(
    cx: &mut App,
    name: &str,
    made: impl FnOnce(String, String, &mut App),
    done: impl FnOnce(Result<String, String>, &mut App) + 'static,
) {
    let google = cx.global::<Google>();
    let (Some(drive), Some(me)) = (google.drive(), google.account().cloned()) else {
        done(Err(widgets::i18n::t("Sign in with Google first.")), cx);
        return;
    };
    let project = match Projects::create(cx, name) {
        Ok(project) => project,
        Err(error) => return done(Err(error), cx),
    };
    let (id, name) = (project.id.clone(), project.name.clone());
    made(id.clone(), name.clone(), cx);
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move { make_folders(&drive, &name, &me) })
            .await;
        cx.update(|cx| match result {
            Ok(shared) => {
                Projects::set_shared(cx, &id, Some(shared));
                sync_all(cx);
                done(Ok(id), cx);
            }
            Err(error) => {
                Google::check_signed_out(&error, cx);
                done(Err(format!("{error:#}")), cx);
            }
        });
    })
    .detach();
}

/// Whether `project` is listed: a shared one only with the Google account it belongs to, and
/// none after signing out, until someone signs in. When Google signed the account out, they
/// stay, with Sign in.
pub fn shown(project: &projects::Project, cx: &App) -> bool {
    let (Some(shared), Some(google)) = (&project.shared, cx.try_global::<Google>()) else {
        return true;
    };
    if shared.hosted.is_some() {
        return true;
    }
    match google.account() {
        Some(me) => shared.belongs_to(&me.email),
        None => !google.logged_out(),
    }
}

/// How conversation `session` (on this computer) is shared, when it is in a shared project
/// this account may write to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionShare {
    pub project: String,
    pub project_name: String,
    pub shared: bool,
    /// The project shares every conversation (Everything): this one can't be shared alone.
    pub everything: bool,
}

pub fn session_share(session: &Path, cx: &App) -> Option<SessionShare> {
    let project = cx.try_global::<Projects>()?.of(session, None)?;
    if project.shared.is_none()
        || !project.contains(session)
        || !shown(project, cx)
        || !can_write(project, cx)
    {
        return None;
    }
    Some(SessionShare {
        project: project.id.clone(),
        project_name: project.name.clone(),
        shared: project.shares(session),
        everything: project.sharing.conversations(),
    })
}

/// Shares conversation `session` of project `id` with its members (or stops), and syncs.
pub fn share_session(cx: &mut App, id: &str, session: &Path, shared: bool) {
    Projects::set_session_shared(cx, id, session, shared);
    sync_all(cx);
    cx.refresh_windows();
}
