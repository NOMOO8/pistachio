//! Who a shared project is shared with: its members and their access, removing and changing them,
//! and invitations sent by Gmail.

use super::join::{friendly, notify};
use super::*;

pub(crate) fn set_members(cx: &mut App, id: &str, members: Vec<Member>) {
    let Some(mut shared) = cx
        .global::<Projects>()
        .get(id)
        .and_then(|p| p.shared.clone())
    else {
        return;
    };
    if shared.members != members {
        shared.members = members;
        Projects::set_shared(cx, id, Some(shared));
    }
}

/// Who the project is shared with, from Drive: the folder's people, and who of them joined.
pub(super) fn members(drive: &Drive, shared: &Shared) -> anyhow::Result<Vec<Member>> {
    let joined: HashSet<String> = if shared.members_id.is_empty() {
        HashSet::new()
    } else {
        drive
            .list_children(&shared.members_id)?
            .into_iter()
            .filter_map(|file| Some(file.name.strip_suffix(".json")?.to_lowercase()))
            .collect()
    };
    let mut members: Vec<Member> = drive
        .permissions(&shared.folder_id)?
        .into_iter()
        .filter(|permission| permission.kind == "user")
        .filter_map(|permission| {
            let email = shared::email_key(permission.email_address.as_deref()?)?;
            let owner = permission.role == "owner";
            Some(Member {
                joined: owner || joined.contains(&email),
                reader: shared::Access::of_role(&permission.role) == shared::Access::Read,
                name: permission.display_name.unwrap_or_default(),
                email,
                owner,
                ..Member::default()
            })
        })
        .collect();
    members.sort_by(|a, b| (!a.owner, !a.joined, &a.email).cmp(&(!b.owner, !b.joined, &b.email)));
    Ok(members)
}

/// Whether this Google account may change shared project `id`'s files (yes for a project
/// that isn't shared).
pub fn can_write(project: &projects::Project, cx: &App) -> bool {
    let Some(shared) = &project.shared else {
        return true;
    };
    if shared.hosted.is_some() {
        return shared.can_write("");
    }
    cx.try_global::<Google>()
        .and_then(|google| google.account())
        .is_none_or(|me| shared.can_write(&me.email))
}

/// Gives member `email` of shared project `id` `access`. `done` hears how it went.
pub fn set_access(
    cx: &mut App,
    id: &str,
    email: String,
    access: shared::Access,
    done: impl FnOnce(Result<(), String>, &mut App) + 'static,
) {
    if is_hosted(cx, id) {
        return crate::projects::hosted::set_access(cx, id, email, access, done);
    }
    change_member(cx, id, email, done, move |drive, folder, permission| {
        drive.set_role(folder, permission, access.role())
    });
}

/// Takes member `email` out of shared project `id` (their access to the Drive folder ends).
/// They leave the list at once; Drive follows in the background, and they come back if it
/// refuses.
pub fn remove_member(
    cx: &mut App,
    id: &str,
    email: String,
    done: impl FnOnce(Result<(), String>, &mut App) + 'static,
) {
    let before = cx
        .global::<Projects>()
        .get(id)
        .and_then(|project| project.shared.as_ref())
        .map(|shared| shared.members.clone());
    if let Some(before) = &before {
        let rest = before
            .iter()
            .filter(|member| member.email != email)
            .cloned()
            .collect();
        set_members(cx, id, rest);
    }
    let project = id.to_owned();
    let done = move |result: Result<(), String>, cx: &mut App| {
        if result.is_err()
            && let Some(before) = before
        {
            set_members(cx, &project, before);
        }
        done(result, cx);
    };
    if is_hosted(cx, id) {
        return crate::projects::hosted::remove(cx, id, email, done);
    }
    change_member(cx, id, email, done, |drive, folder, permission| {
        drive.unshare(folder, permission)
    });
}

/// Whether project `id` is on a device of one's own.
pub fn is_hosted(cx: &App, id: &str) -> bool {
    cx.global::<Projects>()
        .get(id)
        .and_then(|project| project.shared.as_ref())
        .is_some_and(|shared| shared.hosted.is_some())
}

/// Does `change` to member `email`'s permission on project `id`'s Drive folder, then reads the
/// members again.
fn change_member(
    cx: &mut App,
    id: &str,
    email: String,
    done: impl FnOnce(Result<(), String>, &mut App) + 'static,
    change: impl FnOnce(&Drive, &str, &str) -> anyhow::Result<()> + Send + 'static,
) {
    let Some(drive) = cx.global::<Google>().drive() else {
        done(Err(widgets::i18n::t("Sign in with Google first.")), cx);
        return;
    };
    let Some(shared) = cx
        .global::<Projects>()
        .get(id)
        .and_then(|project| project.shared.clone())
    else {
        return;
    };
    let id = id.to_owned();
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move {
                let permission = drive
                    .permissions(&shared.folder_id)?
                    .into_iter()
                    .find(|permission| {
                        permission
                            .email_address
                            .as_deref()
                            .and_then(shared::email_key)
                            .as_deref()
                            == Some(email.as_str())
                    })
                    .ok_or_else(|| anyhow::anyhow!("{email} isn't in the project"))?;
                change(&drive, &shared.folder_id, &permission.id)?;
                members(&drive, &shared)
            })
            .await;
        cx.update(|cx| match result {
            Ok(members) => {
                set_members(cx, &id, members);
                done(Ok(()), cx);
            }
            Err(error) => {
                Google::check_signed_out(&error, cx);
                done(Err(friendly(&error)), cx);
            }
        });
    })
    .detach();
}

/// Shares project `id` with `emails`, with `access`, and emails them Pistachio's invitation
/// from the inviter's Gmail (the first time, Google's page asks them to allow it), else Google
/// Drive's sharing email. `done` hears how many were invited, or the first failure.
pub fn invite(
    cx: &mut App,
    id: &str,
    emails: Vec<String>,
    access: shared::Access,
    done: impl FnOnce(Result<usize, String>, &mut App) + 'static,
) {
    let google = cx.global::<Google>();
    let (Some(drive), Some(session), Some(client)) =
        (google.drive(), google.session(), google.client())
    else {
        done(Err(widgets::i18n::t("Sign in with Google first.")), cx);
        return;
    };
    let Some(project) = cx.global::<Projects>().get(id).cloned() else {
        return;
    };
    let Some(shared) = project.shared.clone() else {
        done(Err(widgets::i18n::t("This project isn't shared.")), cx);
        return;
    };
    let id = id.to_owned();
    cx.spawn(async move |cx| {
        let gmail = gmail_session(session, client, cx).await;
        let result = cx
            .background_spawn(async move {
                let sender = gmail.as_ref().map(|session| {
                    (
                        Gmail::new(session.clone()),
                        session.account().label().to_owned(),
                        session.account().email.clone(),
                    )
                });
                let mut gmail = sender.as_ref().map(|(gmail, name, from)| {
                    let letter = invitation::invitation(
                        &project.name,
                        &shared.folder_id,
                        name,
                        from,
                        access,
                    );
                    (gmail, letter)
                });
                let message = shared::invite_message(&project.name, &shared.folder_id);
                let (folder, role) = (shared.folder_id.as_str(), access.role());
                for email in &emails {
                    let Some((sender, letter)) = &gmail else {
                        drive.share(folder, email, role, Some(&message))?;
                        continue;
                    };
                    let permission = match drive.share(folder, email, role, None) {
                        Ok(permission) => permission,
                        // No Google account: only Drive's email lets them in.
                        Err(error) if google::drive::needs_email(&error) => {
                            drive.share(folder, email, role, Some(&message))?;
                            continue;
                        }
                        Err(error) => return Err(error),
                    };
                    if let Err(error) = sender.send(&invitation_email(email, letter)) {
                        log::warn!("the invitation from Gmail failed, Drive sends it: {error:#}");
                        gmail = None;
                        // Shared again with Drive's email, which only a new share sends.
                        drive.unshare(folder, &permission.id)?;
                        drive.share(folder, email, role, Some(&message))?;
                    }
                }
                Ok::<_, anyhow::Error>((emails.len(), members(&drive, &shared)?))
            })
            .await;
        cx.update(|cx| match result {
            Ok((count, members)) => {
                set_members(cx, &id, members);
                done(Ok(count), cx);
            }
            Err(error) => {
                Google::check_signed_out(&error, cx);
                done(Err(friendly(&error)), cx);
            }
        });
    })
    .detach();
}

/// The session to send invitations from Gmail with, asking the account to allow it the first
/// time (in the browser); `None` when Google Drive sends them instead.
async fn gmail_session(
    session: Arc<Session>,
    client: google::Client,
    cx: &mut gpui_kit::AsyncApp,
) -> Option<Arc<Session>> {
    if session.account().gmail_declined {
        return None;
    }
    let granted = {
        let session = session.clone();
        cx.background_spawn(async move { session.granted(oauth::GMAIL_SEND_SCOPE) })
            .await
    };
    match granted {
        Ok(true) => return Some(session),
        Ok(false) => {}
        Err(error) => {
            log::warn!("can't tell whether Pistachio may send email: {error:#}");
            return None;
        }
    }
    let sign_in = SignIn::start_gmail(&client, &session.account().email)
        .inspect_err(|error| log::warn!("asking to send email: {error:#}"))
        .ok()?;
    cx.update(|cx| {
        cx.open_url(sign_in.url());
        notify(
            cx,
            Notification::info(widgets::i18n::t(
                "To send your invitation from your Gmail, allow it on Google's page in your browser.",
            )),
        );
    });
    let allowed = cx
        .background_spawn(
            async move { session.allow_gmail(sign_in, GMAIL_CONSENT_TIMEOUT, || false) },
        )
        .await;
    match allowed {
        Ok(session) => {
            let session = Arc::new(session);
            cx.update(|cx| Google::update_session(session.clone(), cx));
            Some(session)
        }
        Err(error) if error.is::<Cancelled>() => {
            cx.update(Google::decline_gmail);
            None
        }
        Err(error) => {
            log::warn!("allowing Pistachio to send email: {error:#}");
            None
        }
    }
}

/// `letter`, to `to`, with the logo in it.
fn invitation_email(to: &str, letter: &invitation::Invitation) -> Email {
    Email {
        to: to.to_owned(),
        subject: letter.subject.clone(),
        text: letter.text.clone(),
        html: letter.html.clone(),
        inline: vec![Inline {
            id: LOGO_ID.to_owned(),
            mime: "image/png".to_owned(),
            file_name: "pistachio.png".to_owned(),
            bytes: LOGO_PNG.to_vec(),
        }],
    }
}
