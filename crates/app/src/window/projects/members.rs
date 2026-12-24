//! Who a shared project is shared with: the invite dialog (addresses as chips, the access they
//! get beside them, the members below) and the members list it shares with the project
//! settings.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Side, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use projects::shared::{Access, Member};

use crate::projects::Projects;
use crate::projects::shared;
use crate::window::MainWindow;
use widgets::QuietButton as _;
use widgets::dialog::open_form_dialog;

/// What the invite dialog holds while it is open.
#[derive(Default)]
struct Invite {
    /// The addresses taken so far.
    chips: Vec<String>,
    access: Access,
    problem: Option<String>,
}

/// What access is called.
pub(super) fn access_label(access: Access) -> &'static str {
    match access {
        Access::Read => "Can view",
        Access::Write => "Can edit",
    }
}

const ACCESS: [(Access, &str); 2] = [
    (Access::Write, "Adds and changes files too"),
    (Access::Read, "Gets the files; shares nothing"),
];

/// A menu item's label and what it does.
pub(super) type MenuAction = (&'static str, Rc<dyn Fn(&mut Window, &mut App)>);

/// How [`access_menu`]'s button looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MenuLook {
    /// An outline as tall as a text field, beside one.
    Outline,
    /// Its text and a caret only, at the end of a member's row.
    Plain,
}

/// A button showing `access` that opens a menu of the others; `pick` hears the one chosen.
/// With `remove` (its label and what it does), the menu ends with it.
/// The icon of an access: a pencil for editing, an eye for viewing.
fn access_icon(access: Access) -> Icon {
    Icon::from(match access {
        Access::Write => widgets::AppIcon::Pencil,
        Access::Read => widgets::AppIcon::Eye,
    })
}

pub(super) fn access_menu(
    id: impl Into<ElementId>,
    access: Access,
    look: MenuLook,
    pick: impl Fn(Access, &mut Window, &mut App) + 'static,
    remove: Option<MenuAction>,
    cx: &App,
) -> AnyElement {
    let pick = Rc::new(pick);
    let button = Button::new(id)
        .icon(access_icon(access))
        .label(widgets::i18n::t(&(access_label(access))))
        .dropdown_caret(true);
    let button = match look {
        MenuLook::Outline => button.outline(),
        MenuLook::Plain => button
            .quiet(cx)
            .small()
            .text_color(cx.theme().muted_foreground),
    };
    button
        .dropdown_menu(move |menu, _, _| {
            // The check at the right, so each choice keeps its icon.
            let menu = menu.check_side(Side::Right);
            let menu = ACCESS.iter().fold(menu, |menu, (choice, _)| {
                let pick = pick.clone();
                let choice = *choice;
                menu.item(
                    PopupMenuItem::new(widgets::i18n::t(&(access_label(choice))))
                        .icon(access_icon(choice))
                        .checked(choice == access)
                        .on_click(move |_, window, cx| pick(choice, window, cx)),
                )
            });
            match remove.clone() {
                Some((label, remove)) => menu.separator().item(
                    PopupMenuItem::new(widgets::i18n::t(&(label)))
                        .on_click(move |_, window, cx| remove(window, cx)),
                ),
                None => menu,
            }
        })
        .into_any_element()
}

/// Project `id`'s members, one row each between lines: their initial in a circle, their name
/// with "Owner", when they joined or how long their invitation works below it, and their
/// access. Its owner can change a member's access and remove them (from the access menu), and
/// copy a waiting invitation's link again or cancel it.
pub(super) fn member_list(id: &str, window: &Window, cx: &App) -> AnyElement {
    let Some(project) = cx.global::<Projects>().get(id) else {
        return div().into_any_element();
    };
    let Some(shared) = &project.shared else {
        return div().into_any_element();
    };
    // On a device of one's own, people are their Pistachio's key, and one's own is `account`.
    let hosted = shared.hosted.is_some();
    let me = if hosted {
        Some(shared.account.clone())
    } else {
        cx.try_global::<crate::projects::google::Google>()
            .and_then(|google| google.account())
            .map(|account| account.email.to_lowercase())
    };
    let owner = if hosted {
        shared.is_mine()
    } else {
        me.as_deref() == Some(shared.owner.to_lowercase().as_str())
    };
    let now = fileshare::now();
    let theme = cx.theme();
    let (foreground, muted, border) = (theme.foreground, theme.muted_foreground, theme.border);
    let blue = widgets::theme::palette(cx).info;
    let handle = window.window_handle();
    let mut list = v_flex();
    for member in &shared.members {
        let you = me.as_deref() == Some(member.email.as_str());
        let name = if you {
            widgets::i18n::tf("{} (you)", &[&member.label()])
        } else {
            member.label().to_owned()
        };
        let access = if member.reader {
            Access::Read
        } else {
            Access::Write
        };
        let waiting = !member.joined && (hosted || !member.owner);
        let role: Option<AnyElement> = if member.owner {
            None
        } else if owner {
            let (id, email) = (id.to_owned(), member.email.clone());
            let remove = {
                let (id, email) = (id.clone(), email.clone());
                let done = if waiting {
                    "Invitation cancelled"
                } else {
                    "Removed from the project"
                };
                Rc::new(move |_: &mut Window, cx: &mut App| {
                    shared::remove_member(cx, &id, email.clone(), move |result, cx| {
                        report(handle, result, done, cx);
                    });
                }) as Rc<dyn Fn(&mut Window, &mut App)>
            };
            if waiting && hosted {
                let link = crate::projects::hosted::saved_link(cx, &id, &email);
                let cancel = remove.clone();
                Some(
                    h_flex()
                        .gap_3()
                        .children(link.map(|link| {
                            widgets::CopyButton::new(
                                SharedString::from(format!("copy:{email}")),
                                link,
                            )
                            .tooltip(widgets::i18n::t("Copy the invite link"))
                        }))
                        .child(
                            div()
                                .id(SharedString::from(format!("cancel:{email}")))
                                .cursor_pointer()
                                .text_sm()
                                .text_color(blue)
                                .hover(|style| style.underline())
                                .child(widgets::i18n::t("Cancel"))
                                .on_click(move |_, window, cx| cancel(window, cx)),
                        )
                        .into_any_element(),
                )
            } else {
                Some(access_menu(
                    SharedString::from(format!("access:{email}")),
                    access,
                    MenuLook::Plain,
                    move |access, _, cx| {
                        shared::set_access(cx, &id, email.clone(), access, move |r, cx| {
                            report(handle, r, "Access changed", cx);
                        });
                    },
                    Some((
                        if waiting {
                            "Cancel the invitation"
                        } else {
                            "Remove from the project"
                        },
                        remove,
                    )),
                    cx,
                ))
            }
        } else {
            let text = if member.joined {
                access_label(access)
            } else {
                "Invited"
            };
            Some(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(widgets::i18n::t(&(text)))
                    .into_any_element(),
            )
        };
        let subtitle = if member.owner {
            Some(widgets::i18n::t("Owner"))
        } else {
            subtitle(member, hosted, now)
        };
        list = list.child(
            h_flex()
                .gap_3()
                .py_2()
                .border_t_1()
                .border_color(border)
                .child(initial(member, waiting, blue, border, muted))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .text_color(foreground)
                                .truncate()
                                .child(name),
                        )
                        .children(subtitle.map(|subtitle| {
                            div().text_xs().text_color(muted).truncate().child(subtitle)
                        })),
                )
                .children(role),
        );
    }
    list.into_any_element()
}

/// What a member's row says below their name: their address (in Drive), or when they joined
/// or how long their invitation still works (on a device of one's own, where the key would
/// say nothing).
fn subtitle(member: &Member, hosted: bool, now: u64) -> Option<String> {
    const DAY: u64 = 24 * 60 * 60;
    if !hosted {
        return (!member.name.trim().is_empty()).then(|| member.email.clone());
    }
    if !member.joined {
        let days = member.expires.saturating_sub(now).div_ceil(DAY);
        return Some(match days {
            0 => widgets::i18n::t("Invitation expired"),
            1 => widgets::i18n::t("Invited · 1 day left"),
            days => widgets::i18n::tf("Invited · {} days left", &[&days.to_string()]),
        });
    }
    if member.since == 0 {
        return None;
    }
    Some(match now.saturating_sub(member.since) / DAY {
        0 => widgets::i18n::t("Joined today"),
        1 => widgets::i18n::t("Joined yesterday"),
        days => widgets::i18n::tf("Joined {} days ago", &[&days.to_string()]),
    })
}

/// A member's initial in a circle: tinted blue once they joined, an outline while invited.
fn initial(
    member: &Member,
    waiting: bool,
    blue: Hsla,
    edge: Hsla,
    muted: Hsla,
) -> impl IntoElement {
    div()
        .flex_none()
        .size(px(32.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .text_sm()
        .line_height(px(32.))
        .when(waiting, |this| {
            this.border_1().border_color(edge).text_color(muted)
        })
        .when(!waiting, |this| {
            this.bg(blue.opacity(0.16)).text_color(blue)
        })
        .child(member.initial())
}

/// A notification in the window `handle` saying how a change to a member went.
fn report(handle: AnyWindowHandle, result: Result<(), String>, done: &'static str, cx: &mut App) {
    let notification = match result {
        Ok(()) => Notification::success(widgets::i18n::t(&(done))),
        Err(error) => Notification::error(widgets::i18n::tf(
            "Couldn't change that: {}",
            &[&error.to_string()],
        )),
    };
    let _ = handle.update(cx, |_, window, cx| {
        window.push_notification(notification, cx);
    });
}

/// Takes the finished addresses typed in `text` (all of it when `all`, else those followed by a
/// comma or space) into `invite`; returns what is left to type.
fn take_addresses(invite: &mut Invite, text: &str, all: bool) -> String {
    let (done, rest) = if all {
        (text, "")
    } else {
        match text.rfind([',', ' ', ';', '\n']) {
            Some(at) => (&text[..at], &text[at + 1..]),
            None => return text.to_owned(),
        }
    };
    // Every word is an address here (no names around them).
    let mut invalid = Vec::new();
    for word in done.split(|c: char| matches!(c, ',' | ';') || c.is_whitespace()) {
        let word = word.trim_matches(|c: char| matches!(c, '<' | '>' | '"' | '\'' | '(' | ')'));
        if word.is_empty() {
            continue;
        }
        match projects::shared::email_key(word).filter(|email| email.contains('@')) {
            Some(email) if !invite.chips.contains(&email) => invite.chips.push(email),
            Some(_) => {}
            None => invalid.push(word.to_owned()),
        }
    }
    invite.problem = invalid
        .first()
        .map(|word| widgets::i18n::tf("“{}” isn't an email address.", &[&word]));
    match invalid.first() {
        // The wrong one stays to be fixed.
        Some(word) if !all || rest.is_empty() => format!("{word}{rest}"),
        _ => rest.to_owned(),
    }
}

impl MainWindow {
    /// The invite dialog of shared project `id`: addresses become chips as they are typed,
    /// the access they get is beside them, and the members are below.
    pub(in crate::window) fn prompt_invite(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if shared::is_hosted(cx, &id) {
            self.prompt_link_invite(id, window, cx);
            return;
        }
        let Some(name) = cx
            .global::<Projects>()
            .get(&id)
            .map(|project| project.name.clone())
        else {
            return;
        };
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(widgets::i18n::t(
                "Add people by email: ann@gmail.com",
            ))
        });
        let invite: Rc<RefCell<Invite>> = Rc::default();
        let send: widgets::dialog::Submit = {
            let (invite, input, id) = (invite.clone(), input.clone(), id.clone());
            Rc::new(move |window, cx| {
                let text = input.read(cx).value().to_string();
                let left = take_addresses(&mut invite.borrow_mut(), &text, true);
                input.update(cx, |input, cx| input.set_value(left, window, cx));
                let (emails, access) = {
                    let invite = invite.borrow();
                    if invite.problem.is_some() {
                        window.refresh();
                        return;
                    }
                    (invite.chips.clone(), invite.access)
                };
                if emails.is_empty() {
                    invite.borrow_mut().problem =
                        Some(widgets::i18n::t("Enter an email address."));
                    window.refresh();
                    return;
                }
                window.close_dialog(cx);
                let handle = window.window_handle();
                shared::invite(cx, &id, emails, access, move |result, cx| {
                    let notification = match result {
                        Ok(1) => Notification::success(widgets::i18n::t("Invitation sent")),
                        Ok(count) => Notification::success(widgets::i18n::tf(
                            "{} invitations sent",
                            &[&count.to_string()],
                        )),
                        Err(error) => Notification::error(widgets::i18n::tf(
                            "Couldn't invite: {}",
                            &[&error.to_string()],
                        )),
                    };
                    let _ = handle.update(cx, |_, window, cx| {
                        window.push_notification(notification, cx);
                    });
                });
            })
        };
        // Typing a comma or space after an address makes it a chip; Enter sends.
        window
            .subscribe(&input, cx, {
                let (invite, send) = (invite.clone(), send.clone());
                move |input, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        let text = input.read(cx).value().to_string();
                        let left = take_addresses(&mut invite.borrow_mut(), &text, false);
                        if left != text {
                            input.update(cx, |input, cx| input.set_value(left, window, cx));
                        }
                        window.refresh();
                    }
                    InputEvent::PressEnter { .. } => send(window, cx),
                    _ => {}
                }
            })
            .detach();
        let focus = input.focus_handle(cx);
        open_form_dialog(Some(focus), window, cx, move |dialog, window, cx| {
            let (theme, accent) = (cx.theme(), widgets::theme::palette(cx).accent);
            let (muted, danger, border, chip_bg, foreground) = (
                theme.muted_foreground,
                theme.danger,
                theme.border,
                theme.secondary,
                theme.foreground,
            );
            let (chips, access, problem) = {
                let invite = invite.borrow();
                (invite.chips.clone(), invite.access, invite.problem.clone())
            };
            let count = chips.len();
            let mut field = h_flex().flex_wrap().flex_1().min_w_0().gap_1();
            for email in chips {
                let invite = invite.clone();
                field = field.child(
                    h_flex()
                        .gap_0p5()
                        .pl_2()
                        .pr_0p5()
                        .rounded_full()
                        .bg(chip_bg)
                        .text_xs()
                        .text_color(foreground)
                        .child(email.clone())
                        .child(
                            Button::new(SharedString::from(format!("chip:{email}")))
                                .quiet(cx)
                                .xsmall()
                                .icon(Icon::new(IconName::Close).xsmall())
                                .accessibility_label(widgets::i18n::tf(
                                    "Don't invite {}",
                                    &[&email],
                                ))
                                .on_click(move |_, window, _| {
                                    invite.borrow_mut().chips.retain(|chip| chip != &email);
                                    window.refresh();
                                }),
                        ),
                );
            }
            field = field.child(
                div()
                    .flex_1()
                    .min_w(px(140.))
                    .child(Input::new(&input).appearance(false)),
            );
            let picker = {
                let invite = invite.clone();
                access_menu(
                    "invite-access",
                    access,
                    MenuLook::Plain,
                    move |access, window, _| {
                        invite.borrow_mut().access = access;
                        window.refresh();
                    },
                    None,
                    cx,
                )
            };
            let hint = ACCESS
                .iter()
                .find(|(choice, _)| *choice == access)
                .map_or("", |(_, hint)| *hint);
            let send = send.clone();
            dialog
                .title(widgets::i18n::tf("Invite to “{}”", &[&name]))
                .w(px(480.))
                .child(
                    v_flex()
                        .gap_2()
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .px_2()
                                .py_1()
                                .rounded_lg()
                                .border_1()
                                .border_color(if problem.is_some() { danger } else { accent })
                                .child(field)
                                .child(div().flex_none().child(picker)),
                        )
                        .child(div().text_xs().text_color(muted).child(widgets::i18n::tf(
                            "{}. Google emails them a link that opens Pistachio.",
                            &[&widgets::i18n::t(&(hint))],
                        )))
                        .children(
                            problem
                                .map(|problem| div().text_xs().text_color(danger).child(problem)),
                        )
                        .child(
                            div()
                                .pt_2()
                                .mt_1()
                                .border_t_1()
                                .border_color(border)
                                .text_xs()
                                .text_color(muted)
                                .child(widgets::i18n::t("People with access")),
                        )
                        .child(member_list(&id, window, cx)),
                )
                .footer(
                    h_flex()
                        .w_full()
                        .justify_center()
                        .gap_2()
                        .child(
                            Button::new("invite-cancel")
                                .label(widgets::i18n::t("Cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("invite-ok")
                                .primary()
                                .label(if count > 1 {
                                    widgets::i18n::tf("Send {} invites", &[&count.to_string()])
                                } else {
                                    widgets::i18n::t("Send invite")
                                })
                                .on_click(move |_, window, cx| send(window, cx)),
                        ),
                )
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Invite, subtitle, take_addresses};
    use projects::shared::Member;

    #[test]
    fn a_row_says_when_someone_joined_or_how_long_an_invitation_works() {
        let day = 24 * 60 * 60;
        let now = 100 * day;
        let joined = Member {
            email: "ab".repeat(32),
            name: "Jonas".into(),
            joined: true,
            since: now - 2 * day - 5,
            ..Member::default()
        };
        assert_eq!(
            subtitle(&joined, true, now).as_deref(),
            Some("Joined 2 days ago")
        );
        let invited = Member {
            email: "invite:1".into(),
            name: "Maria".into(),
            expires: now + 7 * day,
            ..Member::default()
        };
        assert_eq!(
            subtitle(&invited, true, now).as_deref(),
            Some("Invited · 7 days left")
        );
        assert_eq!(
            subtitle(&invited, true, now + 8 * day).as_deref(),
            Some("Invitation expired")
        );
        // In Drive, the address.
        let drive = Member {
            email: "ann@x.dk".into(),
            name: "Ann".into(),
            ..Member::default()
        };
        assert_eq!(subtitle(&drive, false, now).as_deref(), Some("ann@x.dk"));
    }

    #[test]
    fn typed_addresses_become_chips() {
        let mut invite = Invite::default();
        assert_eq!(take_addresses(&mut invite, "ann@x.dk", false), "ann@x.dk");
        assert_eq!(take_addresses(&mut invite, "ann@x.dk, bo", false), "bo");
        assert_eq!(invite.chips, ["ann@x.dk"]);
        assert_eq!(take_addresses(&mut invite, "nope,", false), "nope");
        assert!(invite.problem.is_some());
        assert_eq!(take_addresses(&mut invite, "Bo@x.dk", true), "");
        assert_eq!(invite.chips, ["ann@x.dk", "bo@x.dk"]);
        assert_eq!(invite.problem, None);
    }
}
