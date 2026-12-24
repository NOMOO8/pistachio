//! A conversation's row (with its share and move buttons and its side chat's lines), and a Code
//! folder's header.

use super::*;

/// A session: title on the left, age on the right; rename / trash replace the age on hover.
/// `indent` is the nesting level (1 under a Code folder, 2 under a host's folder); `host` is
/// the SSH host the session lives on. Side chats (`row.depth` > 0) are indented further, row
/// and highlight alike, with a line coming down from their conversation's text and curving
/// into their left side.
pub(in crate::sidebar) fn session_row(
    sidebar: &Sidebar,
    row: &Nested<'_>,
    indent: u8,
    host: Option<&HostId>,
    now: SystemTime,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement + use<> {
    let session = row.session;
    let active = sidebar.is_active(host, &session.path);
    let activity = sidebar.activity(host, &session.path);
    let colors = widgets::theme::palette(cx);
    let theme = cx.theme();
    let (hover_bg, active_bg) = (theme.secondary_hover, theme.accent);
    let host = host.cloned();
    let open = SidebarEvent::Open(host.clone(), session.clone());
    let delete = SidebarEvent::Delete(host.clone(), session.clone());
    let rename = SidebarEvent::Rename(host.clone(), session.clone());
    // Side chats go where their conversation goes; sessions on SSH hosts are in no project.
    let movable = host.is_none() && row.depth == 0;
    let share = movable
        .then(|| crate::projects::shared::session_share(&session.path, cx))
        .flatten();
    let id = SharedString::from(format!(
        "{}{}",
        host.as_ref()
            .map_or_else(String::new, |host| format!("ssh://{}", host.0)),
        session.path.to_string_lossy()
    ));
    let status = match activity {
        Some(Activity::Working) => ", working",
        Some(Activity::NeedsYou) => ", needs your input",
        Some(Activity::Done) => ", finished",
        None => "",
    };
    let title = sidebar.row_title(host.as_ref(), session);
    let base = match indent {
        0 => 8.,
        1 => 30.,
        _ => 44.,
    };
    let lines = side_chat_lines(row, base, theme.muted_foreground.opacity(0.6));
    let accessible_name = SharedString::from(format!(
        "{}{status}",
        match &title {
            // The name being typed, in full: a screen reader should not read it letter by letter.
            RowTitle::Typing { .. } => sidebar
                .typed_name(host.as_ref(), &session.path)
                .unwrap_or(session.title()),
            RowTitle::Plain(text) => text,
        }
    ));
    let shown = h_flex()
        .id(ElementId::Name(id.clone()))
        .role(Role::Button)
        .aria_label(accessible_name)
        .aria_selected(active)
        .group("session-row")
        .relative()
        .w_full()
        .h(px(ROW_HEIGHT))
        .gap_2()
        .pr_2()
        .pl(px(if row.depth == 0 { base } else { SIDE_PAD }))
        .rounded_md()
        .cursor_pointer()
        .when(active, |this| this.bg(active_bg))
        .hover(|style| style.bg(hover_bg))
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(open.clone())))
        .when(host.is_none(), |this| {
            this.children(widgets::marks::probe(format!(
                "session:{}",
                session.path.display()
            )))
        })
        // In the Projects tab, chats and coding sessions are mixed: an icon tells them apart.
        .when(
            sidebar.projects_tab() && row.depth == 0 && activity != Some(Activity::Working),
            |this| {
                let icon = match cx.global::<AppConfig>().mode_of(&session.cwd) {
                    pi_sessions::Mode::Chat => AppIcon::MessageSquare,
                    pi_sessions::Mode::Code => AppIcon::CodeXml,
                };
                this.child(
                    Icon::from(icon)
                        .xsmall()
                        .flex_none()
                        .text_color(theme.muted_foreground),
                )
            },
        )
        // A working agent: its indicator, before the name.
        .when(activity == Some(Activity::Working), |this| {
            this.child(widgets::spinner::working_indicator(
                cx.global::<crate::app::settings::AppSettings>()
                    .working_indicator,
                px(9.),
                colors.accent,
            ))
        })
        .child(match title {
            RowTitle::Plain(text) => div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .truncate()
                .text_color(theme.foreground)
                .child(text)
                .into_any_element(),
            RowTitle::Typing { text, caret } => h_flex()
                .flex_1()
                .min_w_0()
                .gap(px(1.))
                .child(
                    div()
                        .min_w_0()
                        .text_sm()
                        .truncate()
                        .text_color(theme.foreground)
                        .child(text),
                )
                // The caret: a thin bar in the accent colour, kept in the layout while it
                // blinks so the text never shifts.
                .child(
                    div()
                        .flex_none()
                        .w(px(1.5))
                        .h(px(14.))
                        .rounded_full()
                        .bg(colors.accent)
                        .when(!caret, |this| this.invisible()),
                )
                .into_any_element(),
        })
        .child(match activity {
            // The age gives way while it works (the π says so on the left).
            Some(Activity::Working) => div().into_any_element(),
            other => h_flex()
                .flex_none()
                .gap_1p5()
                .when_some(other, |this, activity| {
                    let (color, tip) = match activity {
                        Activity::NeedsYou => {
                            (colors.warning, widgets::i18n::t("Waiting for your answer"))
                        }
                        _ => (colors.accent, widgets::i18n::t("Finished")),
                    };
                    this.child(
                        div()
                            .id(ElementId::Name(format!("dot:{id}").into()))
                            .size(px(7.))
                            .rounded_full()
                            .bg(color)
                            .tooltip(move |window, cx| {
                                component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                            }),
                    )
                })
                .when(share.as_ref().is_some_and(|share| share.shared), |this| {
                    this.child(
                        div()
                            .id(ElementId::Name(format!("shared:{id}").into()))
                            .child(
                                Icon::from(AppIcon::Users)
                                    .xsmall()
                                    .text_color(colors.accent),
                            )
                            .tooltip(|window, cx| {
                                component::tooltip::Tooltip::new(
                                    widgets::i18n::t("Shared with the project"),
                                )
                                .build(window, cx)
                            }),
                    )
                })
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(relative_time(session.modified, now)),
                )
                .into_any_element(),
        })
        .child(
            h_flex()
                .absolute()
                .top_0()
                .bottom_0()
                .right_1()
                .items_center()
                .pl_2()
                // Only shown while the row is hovered, and a hovered row is `hover_bg` even
                // when it is the open one. Transparent rather than hidden, so screen readers
                // and Voice Control can still press its buttons.
                .bg(hover_bg)
                .opacity(0.)
                .group_hover("session-row", |style| style.opacity(1.))
                .when_some(share.filter(|share| !share.everything), |this, share| {
                    this.child(share_button(&id, &session.path, share, cx))
                })
                .when(movable, |this| {
                    this.child(move_button(&id, &session.path, cx))
                })
                .child(
                    Button::new(ElementId::Name(format!("rename:{id}").into()))
                        .quiet(cx)
                        .xsmall()
                        .icon(Icon::from(AppIcon::SquarePen))
                        .accessibility_label(widgets::i18n::t("Rename"))
                        .tooltip(widgets::i18n::t("Rename"))
                        .on_click(cx.listener(move |_, _, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            cx.emit(rename.clone());
                        })),
                )
                .child(
                    Button::new(ElementId::Name(format!("delete:{id}").into()))
                        .quiet(cx)
                        .xsmall()
                        .icon(IconName::Delete)
                        .accessibility_label(widgets::i18n::t("Move to trash"))
                        .tooltip(widgets::i18n::t("Move to trash"))
                        .on_click(cx.listener(move |_, _, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            cx.emit(delete.clone());
                        })),
                ),
        );
    div()
        .relative()
        .w_full()
        .pl(px(row_start(row.depth, base)))
        .children(lines)
        .child(shown)
}

/// The session row's share button: shares the conversation with its project's members, or,
/// shared, stops sharing it.
fn share_button(
    id: &SharedString,
    session: &Path,
    share: crate::projects::shared::SessionShare,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement + use<> {
    let accent = widgets::theme::palette(cx).accent;
    let (tip, icon) = if share.shared {
        (widgets::i18n::t("Stop sharing"), AppIcon::Users)
    } else {
        (
            widgets::i18n::tf("Share with {}", &[&share.project_name]),
            AppIcon::Share,
        )
    };
    let session = session.to_path_buf();
    Button::new(ElementId::Name(format!("share:{id}").into()))
        .quiet(cx)
        .xsmall()
        .icon(Icon::from(icon).text_color(accent))
        .accessibility_label(tip.clone())
        .tooltip(tip)
        .on_click(cx.listener(move |_, _, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
            crate::projects::shared::share_session(cx, &share.project, &session, !share.shared);
        }))
}

/// The session row's "Move to project" button: a menu of the projects (the one it is in
/// checked), a new one, and taking it out of its project.
fn move_button(
    id: &SharedString,
    session: &Path,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement + use<> {
    let projects: Vec<(String, String)> = cx
        .try_global::<crate::projects::Projects>()
        .map_or_default(|projects| {
            projects
                .list()
                .iter()
                .map(|project| (project.id.clone(), project.name.clone()))
                .collect()
        });
    let current = cx
        .try_global::<crate::projects::Projects>()
        .and_then(|projects| projects.of(session, None))
        .map(|project| project.id.clone());
    // A built menu is kept by its button's id, so the id says what is in it.
    let names: Vec<&str> = projects.iter().map(|(_, name)| name.as_str()).collect();
    let menu_id = format!("move:{id}:{current:?}:{}", names.join("\u{1f}"));
    let sidebar = cx.weak_entity();
    let session = session.to_path_buf();
    Button::new(ElementId::Name(menu_id.into()))
        .quiet(cx)
        .xsmall()
        .icon(Icon::from(AppIcon::Package))
        .accessibility_label(widgets::i18n::t("Move to project"))
        .tooltip(widgets::i18n::t("Move to project"))
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu: PopupMenu, _, _| {
            let emit = |event: SidebarEvent| {
                let sidebar = sidebar.clone();
                move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    let _ = sidebar.update(cx, |_, cx| cx.emit(event.clone()));
                }
            };
            let mut menu = menu;
            for (project, name) in &projects {
                let checked = current.as_deref() == Some(project.as_str());
                menu = menu.item(
                    PopupMenuItem::new(name.clone())
                        .checked(checked)
                        .on_click(emit(SidebarEvent::MoveToProject(
                            session.clone(),
                            Some(project.clone()),
                        ))),
                );
            }
            if !projects.is_empty() {
                menu = menu.separator();
            }
            menu = menu.item(
                PopupMenuItem::new(widgets::i18n::t("New project…"))
                    .icon(IconName::Plus)
                    .on_click(emit(SidebarEvent::NewProject)),
            );
            if current.is_some() {
                menu = menu.item(
                    PopupMenuItem::new(widgets::i18n::t("Remove from project"))
                        .on_click(emit(SidebarEvent::MoveToProject(session.clone(), None))),
                );
            }
            menu
        })
}

/// The lines of a side chat's row: one from its conversation's text down and, with a rounded
/// corner, into its left side; and those of side chats further up that go on past it (or of
/// later side chats of the same conversation). `base` is where a conversation's text starts.
fn side_chat_lines(row: &Nested<'_>, base: f32, color: Hsla) -> Vec<Div> {
    if row.depth == 0 {
        return Vec::new();
    }
    // Rows are 2 px apart: the lines reach across the gaps.
    let gap = px(2.);
    let x = |level: usize| px(text_start(level - 1, base) + LINE_X);
    let straight = |level: usize| {
        div()
            .absolute()
            .left(x(level))
            .top(-gap)
            .bottom(-gap)
            .w(px(1.))
            .bg(color)
    };
    let mut lines: Vec<Div> = row
        .through
        .iter()
        .enumerate()
        .filter(|(_, through)| **through)
        .map(|(i, _)| straight(i + 1))
        .collect();
    if !row.last {
        lines.push(straight(row.depth));
    }
    let corner = px(ROW_X - 2.);
    lines.push(
        div()
            .absolute()
            .left(x(row.depth))
            .top(-gap)
            .h(px(ROW_HEIGHT / 2.) + gap)
            .w(corner)
            .border_l_1()
            .border_b_1()
            .border_color(color)
            .rounded_bl(corner),
    );
    lines
}

/// A Code folder header: chevron, folder name, session count, and "+" (new session here) on
/// hover. Clicking it collapses or expands the folder. `host` is the SSH host it is on
/// (indented under the host's header).
pub(in crate::sidebar) fn folder_row(
    folder: &Path,
    host: Option<&HostId>,
    label: FolderLabel,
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
    let home = cx.global::<AppConfig>().home.clone();
    let full_path: SharedString = match host {
        Some(_) => folder.display().to_string().into(),
        None => widgets::short_path(folder, home.as_deref()).into(),
    };
    let toggle = match host {
        Some(host) => crate::app::ui_state::remote_key(&host.0, Some(folder)),
        None => folder.to_path_buf(),
    };
    let new_in = SidebarEvent::NewInFolder(host.cloned(), folder.to_path_buf());
    let delete = SidebarEvent::DeleteFolder(host.cloned(), folder.to_path_buf());
    let indented = host.is_some();
    let id = SharedString::from(format!("folder:{}", toggle.display()));
    let accessible_name = SharedString::from(format!(
        "Folder {}, {count} session{}",
        label.name,
        if count == 1 { "" } else { "s" }
    ));
    h_flex()
        .id(ElementId::Name(id.clone()))
        .role(Role::Button)
        .aria_label(accessible_name)
        .aria_expanded(open)
        .group("folder-row")
        .relative()
        .w_full()
        .h(px(30.))
        .mt_1()
        .gap_1p5()
        .pr_2()
        .map(|this| {
            if indented {
                this.pl(px(22.))
            } else {
                this.pl_2()
            }
        })
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(hover_bg))
        .tooltip(move |window, cx| {
            component::tooltip::Tooltip::new(full_path.clone()).build(window, cx)
        })
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_folder(&toggle, cx)))
        .child(
            Icon::new(if open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .xsmall()
            .text_color(muted),
        )
        .child(Icon::new(IconName::Folder).small().text_color(muted))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(foreground)
                .child(label.name),
        )
        .when_some(label.hint, |this, hint| {
            this.child(
                div()
                    .flex_none()
                    .max_w(px(120.))
                    .truncate()
                    .text_xs()
                    .text_color(muted)
                    .child(hint),
            )
        })
        .child(
            div()
                .flex_none()
                .text_xs()
                .text_color(muted)
                .child(count.to_string()),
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
                .group_hover("folder-row", |style| style.opacity(1.))
                .child(
                    Button::new(ElementId::Name(format!("new-in:{id}").into()))
                        .quiet(cx)
                        .xsmall()
                        .icon(IconName::Plus)
                        .accessibility_label(widgets::i18n::t("New session in this folder"))
                        .tooltip(widgets::i18n::t("New session in this folder"))
                        .on_click(cx.listener(move |_, _, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            cx.emit(new_in.clone());
                        })),
                )
                .child(
                    Button::new(ElementId::Name(format!("delete-folder:{id}").into()))
                        .quiet(cx)
                        .xsmall()
                        .icon(IconName::Delete)
                        .accessibility_label(widgets::i18n::t(
                            "Move this folder's sessions to the trash",
                        ))
                        .tooltip(widgets::i18n::t("Move this folder's sessions to the trash"))
                        .on_click(cx.listener(move |_, _, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            cx.emit(delete.clone());
                        })),
                ),
        )
}
