//! A project's rows: its header, sync problems, members and one's profile in it, and a member's
//! conversation.

use super::*;

/// The "Projects" label above the projects, with "+" (new project).
/// A project's header: chevron, icon, name, how many conversations it has; on hover a new
/// chat or coding session in it, rename and trash. Clicking it collapses or expands it.
pub(in crate::sidebar) fn project_row(
    project: &projects::Project,
    count: usize,
    open: bool,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (foreground, muted, hover_bg) = (
        theme.foreground,
        theme.muted_foreground,
        theme.secondary_hover,
    );
    let project_id = project.id.clone();
    let id = SharedString::from(format!("project:{project_id}"));
    let accessible_name = SharedString::from(format!(
        "Project {}, {count} conversation{}",
        project.name,
        if count == 1 { "" } else { "s" }
    ));
    let toggle = project_id.clone();
    let project_id_for_tip = project_id.clone();
    let problem = crate::projects::shared::problem(project, cx);
    let warning = widgets::theme::palette(cx).warning;
    let button = |name: &str,
                  icon: Icon,
                  label: &'static str,
                  event: SidebarEvent,
                  cx: &mut Context<Sidebar>| {
        Button::new(ElementId::Name(format!("{name}:{project_id}").into()))
            .quiet(cx)
            .xsmall()
            .icon(icon)
            .accessibility_label(widgets::i18n::t(&(label)))
            .tooltip(widgets::i18n::t(&(label)))
            .on_click(cx.listener(move |_, _, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                cx.emit(event.clone());
            }))
    };
    let buttons = h_flex()
        .absolute()
        .top_0()
        .bottom_0()
        .right_1()
        .items_center()
        .pl_2()
        .bg(hover_bg)
        .opacity(0.)
        .group_hover("project-row", |style| style.opacity(1.))
        .child(button(
            "new-chat-in-project",
            Icon::from(AppIcon::MessageSquare),
            "New chat in this project",
            SidebarEvent::NewInProject(project.id.clone(), pi_sessions::Mode::Chat),
            cx,
        ))
        .child(button(
            "new-session-in-project",
            Icon::from(AppIcon::CodeXml),
            "New coding session in this project",
            SidebarEvent::NewInProject(project.id.clone(), pi_sessions::Mode::Code),
            cx,
        ))
        .child(button(
            "rename-project",
            Icon::from(AppIcon::SquarePen),
            "Rename project",
            SidebarEvent::RenameProject(project.id.clone()),
            cx,
        ))
        .child(button(
            "project-settings",
            Icon::new(IconName::Settings),
            "Project settings",
            SidebarEvent::ProjectSettings(project.id.clone()),
            cx,
        ))
        .child(button(
            "delete-project",
            Icon::new(IconName::Delete),
            "Move project to trash",
            SidebarEvent::DeleteProject(project.id.clone()),
            cx,
        ));
    h_flex()
        .id(ElementId::Name(id))
        .role(Role::Button)
        .aria_label(accessible_name)
        .aria_expanded(open)
        .group("project-row")
        .relative()
        .w_full()
        .h(px(30.))
        .mt_1()
        .gap_1p5()
        .pl_2()
        .pr_2()
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(hover_bg))
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_project(&toggle, cx)))
        .child(
            Icon::new(if open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .xsmall()
            .text_color(muted),
        )
        .child(Icon::from(AppIcon::Package).small().text_color(muted))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(foreground)
                .child(project.name.clone()),
        )
        .when(project.shared.is_some(), |this| {
            this.child(Icon::from(AppIcon::Users).xsmall().text_color(muted))
        })
        // Not syncing: a warning, with why under the pointer (and under the header).
        .when_some(problem, |this, problem| {
            this.child(
                div()
                    .id(ElementId::Name(
                        format!("sync-problem:{project_id_for_tip}").into(),
                    ))
                    .flex_none()
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .xsmall()
                            .text_color(warning),
                    )
                    .tooltip(move |window, cx| {
                        component::tooltip::Tooltip::new(problem.text.clone()).build(window, cx)
                    }),
            )
        })
        .child(
            div()
                .flex_none()
                .text_xs()
                .text_color(muted)
                .child(count.to_string()),
        )
        .child(buttons)
}

/// Why a shared project isn't syncing, under its header, with what fixes it: Sign in (opens
/// Google's sign-in page in the browser) or Try again.
pub(in crate::sidebar) fn sync_problem_row(
    project_id: &str,
    problem: crate::projects::shared::Problem,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement + use<> {
    use crate::projects::shared::Fix;
    let warning = widgets::theme::palette(cx).warning;
    let label = match problem.fix {
        Fix::SignIn => widgets::i18n::t("Sign in"),
        Fix::TryAgain => widgets::i18n::t("Try again"),
    };
    let fix = problem.fix;
    h_flex()
        .w_full()
        .pl(px(30.))
        .pr_1()
        .py_0p5()
        .gap_1p5()
        .items_center()
        .child(
            Icon::new(IconName::TriangleAlert)
                .xsmall()
                .text_color(warning),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(warning)
                .child(problem.text),
        )
        .child(
            Button::new(ElementId::Name(format!("sync-fix:{project_id}").into()))
                .quiet(cx)
                .xsmall()
                .label(label)
                .on_click(cx.listener(move |_, _, _, cx| match fix {
                    Fix::SignIn => crate::projects::google::Google::sign_in(cx),
                    Fix::TryAgain => crate::projects::shared::sync_now(cx),
                })),
        )
}

/// A shared project's people, under its header: a face per member (their initial; outlined
/// while they are only invited), and + to invite more.
pub(in crate::sidebar) fn members_row(
    project: &projects::Project,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (foreground, muted, border, dark) = (
        theme.foreground,
        theme.muted_foreground,
        theme.border,
        theme.mode.is_dark(),
    );
    let members = project
        .shared
        .as_ref()
        .map_or_default(|shared| shared.members.clone());
    let faces = members.into_iter().enumerate().map(move |(index, member)| {
        let hue = face_hue(&member.email);
        let tip = SharedString::from(match (member.owner, member.joined) {
            (true, _) => format!("{} · {}", member.label(), widgets::i18n::t("owner")),
            (false, true) => member.label().to_owned(),
            (false, false) => format!("{} · {}", member.label(), widgets::i18n::t("invited")),
        });
        div()
            .id(ElementId::Name(
                format!("member:{index}:{}", member.email).into(),
            ))
            .role(Role::Image)
            .aria_label(tip.clone())
            // The letter's line is exactly the circle's height (not the row's). Odd, so the
            // middle is a whole pixel, like the middle of the 10 px letters (7 px tall), which
            // then sit exactly in it.
            .flex_none()
            .size(px(21.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(10.))
            .line_height(px(21.))
            .font_weight(FontWeight::SEMIBOLD)
            .map(|this| {
                if member.joined {
                    this.bg(hsla(hue, 0.55, if dark { 0.35 } else { 0.85 }, 1.))
                        .text_color(hsla(hue, 0.6, if dark { 0.88 } else { 0.28 }, 1.))
                } else {
                    this.border_1()
                        .border_dashed()
                        .border_color(border)
                        .text_color(muted)
                }
            })
            .tooltip(move |window, cx| {
                component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
            })
            .child(member.initial())
    });
    let invite = SidebarEvent::InviteToProject(project.id.clone());
    h_flex()
        .id(ElementId::Name(
            format!("project-members:{}", project.id).into(),
        ))
        .w_full()
        .h(px(ROW_HEIGHT))
        .gap_1()
        .pl(px(30.))
        .pr_2()
        .children(faces)
        .child(
            div()
                .id(ElementId::Name(format!("invite:{}", project.id).into()))
                .role(Role::Button)
                .aria_label(widgets::i18n::t("Invite people"))
                .flex_none()
                .size(px(21.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .border_1()
                .border_dashed()
                .border_color(border)
                .text_color(muted)
                .cursor_pointer()
                .hover(move |style| style.text_color(foreground).border_color(muted))
                .tooltip(|window, cx| {
                    component::tooltip::Tooltip::new(widgets::i18n::t("Invite people"))
                        .build(window, cx)
                })
                .on_click(cx.listener(move |_, _, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    cx.emit(invite.clone());
                }))
                .child(Icon::new(IconName::Plus).xsmall()),
        )
}

/// A steady hue (0–1) for `email`, so that each member keeps their color.
/// Who one is in the shared project one is in, above Settings, drawn like the Google account
/// row: one's initial and name; under the pointer, a button that leaves the project (or, its
/// owner, stops sharing it). `tip` says which project it is.
pub(in crate::sidebar) fn project_profile_row(
    project: &str,
    name: &str,
    key: &str,
    leave: &'static str,
    tip: String,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let theme = cx.theme();
    let (muted, hover_bg, dark) = (
        theme.muted_foreground,
        theme.secondary_hover,
        theme.mode.is_dark(),
    );
    let initial: String = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect());
    let hue = face_hue(key);
    let tip = SharedString::from(tip);
    let id = project.to_owned();
    h_flex()
        .id("project-profile")
        .group("project-profile")
        .relative()
        .w_full()
        .h(px(30.))
        .px_8()
        .gap_2()
        .justify_center()
        .rounded_md()
        .hover(move |style| style.bg(hover_bg))
        .tooltip(move |window, cx| component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
        .child(
            div()
                .flex_none()
                .size(px(21.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.))
                .line_height(px(21.))
                .font_weight(FontWeight::SEMIBOLD)
                .bg(hsla(hue, 0.55, if dark { 0.35 } else { 0.85 }, 1.))
                .text_color(hsla(hue, 0.6, if dark { 0.88 } else { 0.28 }, 1.))
                .child(initial),
        )
        .child(
            div()
                .min_w_0()
                .text_sm()
                .text_color(muted)
                .truncate()
                .child(name.to_owned()),
        )
        .child(
            // Only shown while the row is hovered (transparent, so it can still be pressed by
            // screen readers and Voice Control).
            h_flex()
                .absolute()
                .top_0()
                .bottom_0()
                .right_1()
                .items_center()
                .opacity(0.)
                .group_hover("project-profile", |style| style.opacity(1.))
                .child(
                    Button::new("leave-project")
                        .quiet(cx)
                        .xsmall()
                        .icon(Icon::from(AppIcon::LogOut))
                        .accessibility_label(widgets::i18n::t(&(leave)))
                        .tooltip(widgets::i18n::t(&(leave)))
                        .on_click(cx.listener(move |_, _, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            cx.emit(SidebarEvent::LeaveSharedProject(id.clone()));
                        })),
                ),
        )
        .into_any_element()
}

pub(super) fn face_hue(email: &str) -> f32 {
    let hash = email.bytes().fold(0u32, |hash, byte| {
        hash.wrapping_mul(31).wrapping_add(u32::from(byte))
    });
    f32::from(u16::try_from(hash % 360).unwrap_or_default()) / 360.
}

/// A project's Files row, under its header: chevron, folder icon, "Files", how many there are;
/// on hover a button that opens the folder in the file manager. Clicking it folds the newest
/// files in or out.
pub(in crate::sidebar) fn files_row(
    project: &str,
    total: usize,
    open: bool,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (foreground, muted, hover_bg) = (
        theme.foreground,
        theme.muted_foreground,
        theme.secondary_hover,
    );
    let toggle = project.to_owned();
    let show = SidebarEvent::ShowArtifacts(project.to_owned());
    h_flex()
        .id(ElementId::Name(format!("project-files:{project}").into()))
        .role(Role::Button)
        .aria_label(SharedString::from(format!(
            "Files, {total} file{}",
            if total == 1 { "" } else { "s" }
        )))
        .aria_expanded(open)
        .group("files-row")
        .relative()
        .w_full()
        .h(px(ROW_HEIGHT))
        .gap_1p5()
        .pl(px(30.))
        .pr_2()
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(hover_bg))
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_files(&toggle, cx)))
        .child(
            Icon::new(if open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .xsmall()
            .text_color(muted),
        )
        .child(Icon::new(IconName::Folder).xsmall().text_color(muted))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .text_color(foreground)
                .child(widgets::i18n::t("Files")),
        )
        .child(
            div()
                .flex_none()
                .text_xs()
                .text_color(muted)
                .child(total.to_string()),
        )
        .child(
            h_flex()
                .absolute()
                .top_0()
                .bottom_0()
                .right_1()
                .items_center()
                .pl_2()
                .bg(hover_bg)
                .opacity(0.)
                .group_hover("files-row", |style| style.opacity(1.))
                .child(
                    Button::new(ElementId::Name(format!("open-files:{project}").into()))
                        .quiet(cx)
                        .xsmall()
                        .icon(IconName::FolderOpen)
                        .accessibility_label(widgets::i18n::t(&(OPEN_FOLDER)))
                        .tooltip(widgets::i18n::t(&(OPEN_FOLDER)))
                        .on_click(cx.listener(move |_, _, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            cx.emit(show.clone());
                        })),
                ),
        )
}

/// What the button that opens a project's files folder says.
const OPEN_FOLDER: &str = if cfg!(target_os = "macos") {
    "Open in Finder"
} else {
    "Open folder"
};

/// A teammate's conversation in a shared project: its title, their initial and its age;
/// clicking shows it read only.
pub(in crate::sidebar) fn their_session_row(
    project: &str,
    session: &pi_sessions::SessionSummary,
    author: String,
    active: bool,
    now: SystemTime,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (foreground, muted, hover_bg, active_bg) = (
        theme.foreground,
        theme.muted_foreground,
        theme.secondary_hover,
        theme.secondary_active,
    );
    let title = session.title().to_owned();
    let open = SidebarEvent::OpenTheirs(project.to_owned(), session.path.clone(), author.clone());
    let initial: String = author
        .chars()
        .find(|c| c.is_alphanumeric())
        .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect());
    let id = session.path.to_string_lossy().into_owned();
    h_flex()
        .id(ElementId::Name(format!("theirs:{id}").into()))
        .role(Role::Button)
        .aria_label(SharedString::from(format!(
            "{title}, {author}'s, read only"
        )))
        .w_full()
        .h(px(ROW_HEIGHT))
        .gap_2()
        .pl(px(30.))
        .pr_2()
        .rounded_md()
        .cursor_pointer()
        .when(active, |this| this.bg(active_bg))
        .hover(|style| style.bg(hover_bg))
        .tooltip(move |window, cx| {
            component::tooltip::Tooltip::new(widgets::i18n::tf(
                "{}'s conversation · read only",
                &[&author],
            ))
            .build(window, cx)
        })
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(open.clone())))
        .child(
            div()
                .flex_none()
                .size(px(16.))
                .rounded_full()
                .bg(muted.opacity(0.25))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(9.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(foreground)
                .child(initial),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .text_color(foreground)
                .child(title),
        )
        .child(
            div()
                .flex_none()
                .text_xs()
                .text_color(muted)
                .child(relative_time(session.modified, now)),
        )
}
