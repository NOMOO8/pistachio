//! Joining a shared project from an invitation link: asking, joining, and showing it.

use super::membership::members;
use super::sync::sync_all;
use super::*;

/// A Drive error said plainly where it can be.
pub(super) fn friendly(error: &anyhow::Error) -> String {
    let api = error
        .chain()
        .find_map(|cause| cause.downcast_ref::<google::ApiError>());
    match api {
        Some(api) if api.status == 404 => widgets::i18n::t(
            "Google Drive can't find this project. Ask its owner to invite this Google account.",
        ),
        Some(api) if api.status == 403 => {
            widgets::i18n::tf("Google Drive didn't allow it: {}", &[&api.message.as_str()])
        }
        _ => format!("{error:#}"),
    }
}

/// Joins the shared project whose Drive folder is `folder_id` (from an invitation's link).
pub fn join(cx: &mut App, folder_id: &str) {
    if !shared::is_drive_id(folder_id) {
        return;
    }
    show_projects(cx);
    let google = cx.global::<Google>();
    if !google.available() {
        notify(
            cx,
            Notification::error(widgets::i18n::t(
                "This version of Pistachio can't join shared projects.",
            )),
        );
        return;
    }
    let (Some(drive), Some(me)) = (google.drive(), google.account().cloned()) else {
        cx.default_global::<SharedProjects>().pending_join = Some(folder_id.to_owned());
        notify(
            cx,
            Notification::info(widgets::i18n::t(
                "Sign in with Google in your browser to join the project.",
            )),
        );
        Google::sign_in(cx);
        return;
    };
    // Already in with this account. Another account on this computer joins on its own (the
    // link doesn't say who opened it, so say how).
    if let Some(project) = cx
        .global::<Projects>()
        .by_drive_folder(folder_id, &me.email)
    {
        notify(
            cx,
            Notification::info(widgets::i18n::tf(
                "{} is already in \"{}\". To join with another Google account, log out (by \
                 your name at the bottom of the sidebar) and open the invitation again.",
                &[&me.email.as_str(), &project.name.as_str()],
            )),
        );
        return;
    }
    // Asked first: any page or message can open a join link, and joining downloads the
    // project's files (and shares what is added to it).
    let folder_id = folder_id.to_owned();
    cx.spawn(async move |cx| {
        let looked_up = {
            let (drive, folder_id) = (drive.clone(), folder_id.clone());
            cx.background_spawn(async move { invitation_of(&drive, &folder_id) })
                .await
        };
        cx.update(|cx| match looked_up {
            Ok((name, owner)) => ask_to_join(cx, name, owner, drive, folder_id, me),
            Err(error) => {
                Google::check_signed_out(&error, cx);
                notify(
                    cx,
                    Notification::error(widgets::i18n::tf(
                        "Couldn't join the project. {}",
                        &[&friendly(&error).as_str()],
                    )),
                );
            }
        });
    })
    .detach();
}

/// The name of the Drive folder `folder_id` and its owner's address, if Drive tells.
fn invitation_of(drive: &Drive, folder_id: &str) -> anyhow::Result<(String, Option<String>)> {
    let folder = drive.get(folder_id)?;
    let owner = drive
        .permissions(folder_id)
        .ok()
        .and_then(|permissions| {
            permissions
                .into_iter()
                .find(|permission| permission.role == "owner")
        })
        .and_then(|permission| permission.email_address);
    Ok((folder.name, owner))
}

/// Asks whether to join the project `name` (shared by `owner`), and joins it on yes.
fn ask_to_join(
    cx: &mut App,
    name: String,
    owner: Option<String>,
    drive: Drive,
    folder_id: String,
    me: Account,
) {
    let Some(handle) = cx
        .active_window()
        .or_else(|| cx.windows().into_iter().next())
    else {
        return;
    };
    let description = widgets::i18n::tf(
        "{} shared it with you. Its files download to this computer, and what you add to it \
         is shared with its members.",
        &[&owner.as_deref().unwrap_or("Someone")],
    );
    let _ = handle.update(cx, move |_, window, cx| {
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (drive, folder_id, me) = (drive.clone(), folder_id.clone(), me.clone());
            alert
                .title(widgets::i18n::tf("Join \u{201c}{}\u{201d}?", &[&name.as_str()]))
                .description(description.clone())
                .confirm()
                .ok_text(widgets::i18n::t("Join"))
                .on_ok(move |_, _, cx| {
                    join_now(cx, drive.clone(), folder_id.clone(), me.clone());
                    true
                })
        });
    });
}

/// Adds `me` to the project in `folder_id` and makes it here.
fn join_now(cx: &mut App, drive: Drive, folder_id: String, me: Account) {
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move { joined_folders(&drive, &folder_id, &me) })
            .await;
        cx.update(|cx| match result {
            Ok((name, shared)) => match Projects::create(cx, &name) {
                Ok(project) => {
                    Projects::set_shared(cx, &project.id, Some(shared));
                    sync_all(cx);
                    notify(
                        cx,
                        Notification::info(widgets::i18n::tf(
                            "You joined \"{}\".",
                            &[&name.as_str()],
                        )),
                    );
                }
                Err(error) => notify(cx, Notification::error(error)),
            },
            Err(error) => {
                Google::check_signed_out(&error, cx);
                notify(
                    cx,
                    Notification::error(widgets::i18n::tf(
                        "Couldn't join the project. {}",
                        &[&friendly(&error).as_str()],
                    )),
                );
            }
        });
    })
    .detach();
}

/// The shared project in the Drive folder `folder_id`: its name and folders, with `me` added
/// to its members.
fn joined_folders(
    drive: &Drive,
    folder_id: &str,
    me: &Account,
) -> anyhow::Result<(String, Shared)> {
    let folder = drive.get(folder_id)?;
    let children = drive.list_children(folder_id)?;
    let find = |name: &str| {
        children
            .iter()
            .find(|file| file.is_folder() && file.name == name)
            .map(|file| file.id.clone())
    };
    let (Some(artifacts_id), Some(members_id)) = (find(projects::ARTIFACTS), find(MEMBERS)) else {
        anyhow::bail!("\"{}\" isn't a Pistachio project", folder.name);
    };
    add_member_file(drive, &members_id, me)?;
    let mut shared = Shared {
        folder_id: folder_id.to_owned(),
        owner: String::new(),
        artifacts_id,
        members_id,
        members: Vec::new(),
        account: me.email.to_lowercase(),
        hosted: None,
    };
    shared.members = members(drive, &shared)?;
    shared.owner = shared
        .members
        .iter()
        .find(|member| member.owner)
        .map_or_default(|member| member.email.clone());
    Ok((folder.name, shared))
}

/// Shows `notification` in the window in front.
pub(crate) fn notify(cx: &mut App, notification: Notification) {
    let Some(handle) = cx
        .active_window()
        .or_else(|| cx.windows().into_iter().next())
    else {
        return;
    };
    let _ = handle.update(cx, |_, window, cx| {
        window.push_notification(notification, cx);
    });
}

/// Shows the sidebar's Projects tab.
fn show_projects(cx: &mut App) {
    if let Some(handle) = cx
        .active_window()
        .or_else(|| cx.windows().into_iter().next())
    {
        // After the next frame: a link that started Pistachio comes before its window is drawn.
        let _ = handle.update(cx, |_, window, _| {
            window.on_next_frame(|window, cx| {
                window.dispatch_action(Box::new(crate::app::actions::ShowProjects), cx);
            });
            window.refresh();
        });
    }
}

/// Handles an address Pistachio was asked to open (`pistachio://join?project=...`).
pub fn open_url(cx: &mut App, url: &str) {
    if let Some(link) = fileshare::invite::parse(url) {
        show_projects(cx);
        crate::projects::hosted::join(cx, link);
        return;
    }
    match shared::join_target(url) {
        Some(folder) => join(cx, &folder),
        None => log::info!("ignoring the address {url}"),
    }
}
