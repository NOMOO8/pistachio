//! The start screens: the welcome screen of Chat and Code, and a project's.

use super::*;

impl MainWindow {
    /// The start screen: logo and a button that starts a session (Code: in a recent folder,
    /// a chosen folder or on an SSH host; Chat: a new chat).
    pub(super) fn render_welcome(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mode = self.sidebar.read(cx).mode();
        let theme = cx.theme();
        let (muted, foreground) = (theme.muted_foreground, theme.foreground);
        let accent = widgets::theme::palette(cx).accent;
        let (headline, detail, label) = match mode {
            Mode::Code => (
                "Start a coding session",
                "Open a folder on this computer or an SSH host, or pick up a session from the \
                 sidebar.",
                "New session",
            ),
            Mode::Chat => (
                "Start a chat",
                "A plain conversation, without access to your files.",
                "New chat",
            ),
        };
        let weak = cx.weak_entity();
        let button = Button::new("welcome-new")
            .quiet_outline(AppIcon::SquarePen, cx)
            .label(widgets::i18n::t(&(label)));
        let button = match mode {
            Mode::Chat => button
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(crate::app::actions::NEW_CHAT_KEYS),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.new_in_default_folder(Mode::Chat, window, cx);
                }))
                .into_any_element(),
            Mode::Code => button
                .child(
                    component::Icon::new(IconName::ChevronDown)
                        .small()
                        .text_color(muted),
                )
                .dropdown_menu_with_anchor(Anchor::TopCenter, move |menu, _, cx| {
                    welcome_menu(menu, weak.clone(), None, cx)
                })
                .into_any_element(),
        };
        let content = v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .px_6()
            .child(
                component::Icon::from(AppIcon::PiSerif)
                    .size_12()
                    .text_color(accent),
            )
            .child(div().text_xl().text_color(foreground).child(widgets::i18n::t(&(headline))))
            .child(
                div()
                    .max_w(px(420.))
                    .text_sm()
                    .text_center()
                    .text_color(muted)
                    .child(widgets::i18n::t(&(detail))),
            )
            .child(
                div()
                    .pt_2()
                    .child(widgets::marks::mark("welcome-new", button)),
            );
        let content = match self
            .welcome_project
            .clone()
            .filter(|id| cx.global::<crate::projects::Projects>().get(id).is_some())
        {
            Some(project) => self.render_project_welcome(project, cx),
            None => content.into_any_element(),
        };
        // The field is its own cached view: its frames re-render only it, and nothing runs
        // while it is still.
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .child(self.pi_field.clone().cached(full())),
            )
            .child(content)
    }
}

impl MainWindow {
    /// A just-made project's start screen: one π over two columns, a coding session (in a
    /// recent folder or a chosen one) and a chat, each in the project.
    fn render_project_welcome(&self, project: String, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, foreground, border) = (theme.muted_foreground, theme.foreground, theme.border);
        let accent = widgets::theme::palette(cx).accent;
        let column = |key: &'static str,
                      headline: &'static str,
                      detail: &'static str,
                      button: AnyElement| {
            v_flex()
                .debug_selector(move || format!("welcome-project:{key}"))
                .w(px(240.))
                .items_center()
                .gap_3()
                .child(div().text_xl().text_color(foreground).child(widgets::i18n::t(&(headline))))
                .child(
                    div()
                        .min_h(px(40.))
                        .text_sm()
                        .text_center()
                        .text_color(muted)
                        .child(widgets::i18n::t(&(detail))),
                )
                .child(div().pt_2().child(button))
        };
        let weak = cx.weak_entity();
        let session = {
            let project = project.clone();
            Button::new("welcome-project-session")
                .quiet_outline(AppIcon::SquarePen, cx)
                .label(widgets::i18n::t("New session"))
                .child(
                    component::Icon::new(IconName::ChevronDown)
                        .small()
                        .text_color(muted),
                )
                .dropdown_menu_with_anchor(Anchor::TopCenter, move |menu, _, cx| {
                    welcome_menu(menu, weak.clone(), Some(project.clone()), cx)
                })
                .into_any_element()
        };
        let chat = Button::new("welcome-project-chat")
            .quiet_outline(AppIcon::SquarePen, cx)
            .label(widgets::i18n::t("New chat"))
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(crate::app::actions::NEW_CHAT_KEYS),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.new_in_project(project.clone(), Mode::Chat, window, cx);
            }))
            .into_any_element();
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_8()
            .px_6()
            .child(
                component::Icon::from(AppIcon::PiSerif)
                    .size_16()
                    .text_color(accent),
            )
            .child(
                h_flex()
                    .items_stretch()
                    .gap(px(40.))
                    .child(column(
                        "session",
                        "Start a coding session",
                        "Works in a folder on this computer.",
                        session,
                    ))
                    .child(div().flex_none().w(px(1.)).bg(border))
                    .child(column(
                        "chat",
                        "Start a chat",
                        "A conversation; what it makes goes to Files.",
                        chat,
                    )),
            )
            .into_any_element()
    }
}

/// The welcome screen's "New session" menu: recent folders (checked now, not at startup),
/// "Choose a folder…", and SSH hosts. For `project`, the session is in it, and SSH hosts
/// aren't offered (sessions there are in no project).
fn welcome_menu(
    mut menu: component::menu::PopupMenu,
    window_view: WeakEntity<MainWindow>,
    project: Option<String>,
    cx: &mut Context<component::menu::PopupMenu>,
) -> component::menu::PopupMenu {
    let home = cx.global::<AppConfig>().home.clone();
    let recent: Vec<PathBuf> = cx
        .try_global::<crate::app::config::RecentFolders>()
        .map_or_default(|recent| recent.0.clone())
        .into_iter()
        .filter(|folder| folder.is_dir())
        .take(crate::app::config::RECENT_FOLDERS)
        .collect();
    menu = menu.min_w(px(300.)).max_w(px(460.));
    if !recent.is_empty() {
        menu = menu.label(widgets::i18n::t("Recent folders"));
        for folder in recent {
            // Name, then its folder in muted text, cut with an ellipsis: long paths must not
            // stretch the menu.
            let (name, parent) = crate::chat::composer::folder_label(&folder, home.as_deref());
            let view = window_view.clone();
            menu = menu.item(
                component::menu::PopupMenuItem::element(move |_, cx| {
                    let muted = cx.theme().muted_foreground;
                    h_flex()
                        .w_full()
                        .max_w(px(400.))
                        .min_w_0()
                        .gap_2()
                        .child(
                            component::Icon::new(IconName::Folder)
                                .small()
                                .text_color(muted),
                        )
                        .child(
                            div()
                                .flex_none()
                                .max_w(px(180.))
                                .truncate()
                                .child(name.clone()),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(muted)
                                .child(parent.clone()),
                        )
                })
                .on_click({
                    let project = project.clone();
                    move |_, window, cx| {
                        let folder = folder.clone();
                        let _ = view.update(cx, |this, cx| match &project {
                            Some(id) => this.start_in_project(id.clone(), folder, window, cx),
                            None => this.new_chat_in(folder, window, cx),
                        });
                    }
                }),
            );
        }
        menu = menu.separator();
    }
    let view = window_view.clone();
    menu = menu.item(
        component::menu::PopupMenuItem::new(widgets::i18n::t("Choose a folder…"))
            .icon(IconName::FolderOpen)
            .on_click({
                let project = project.clone();
                move |_, window, cx| {
                    let _ = view.update(cx, |this, cx| match &project {
                        Some(id) => this.choose_folder_for_project(id.clone(), window, cx),
                        None => this.choose_folder(None, window, cx),
                    });
                }
            }),
    );
    if project.is_some() {
        return menu;
    }
    let hosts: Vec<(HostId, String, crate::hosts::HostStatus)> = {
        let hosts = crate::hosts::hosts(cx);
        let hosts = hosts.read(cx);
        hosts
            .hosts()
            .iter()
            .map(|host| (host.id.clone(), host.label.clone(), hosts.status(&host.id)))
            .collect()
    };
    menu = menu.separator().label(widgets::i18n::t("On an SSH host"));
    for (id, label, status) in hosts {
        let view = window_view.clone();
        menu = menu.item(
            component::menu::PopupMenuItem::element(move |_, cx| {
                h_flex()
                    .gap_2()
                    .child(crate::hosts::ui::status_dot(Some(&status), cx))
                    .child(label.clone())
            })
            .on_click(move |_, window, cx| {
                let id = id.clone();
                let _ = view.update(cx, |this, cx| this.open_connect_flow(id, window, cx));
            }),
        );
    }
    let view = window_view;
    menu.item(
        component::menu::PopupMenuItem::new(widgets::i18n::t("Add SSH connection…"))
            .icon(IconName::Plus)
            .on_click(move |_, window, cx| {
                let _ = view.update(cx, |this, cx| this.open_add_host(window, cx));
            }),
    )
}
