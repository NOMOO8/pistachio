//! The bar above the chat: its title, folder, host and buttons.

use super::*;

impl MainWindow {
    /// `controls` is the room to keep free at the right end for the window's buttons, when the
    /// chat column is the rightmost one.
    pub(super) fn render_chat_header(
        &self,
        controls: Pixels,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let session = self.chat.read(cx).session().read(cx);
        let title = if self.settings.is_some() {
            widgets::i18n::t("Settings")
        } else if self.new_project.is_some() {
            widgets::i18n::t("New project")
        } else if self.skills_open {
            widgets::i18n::t("Skills")
        } else if self.welcome {
            String::new()
        } else {
            session.display_title().unwrap_or_else(|| {
                widgets::i18n::t(&(match session.mode() {
                    Mode::Chat => "New chat",
                    Mode::Code => "New session",
                }))
            })
        };
        let home = cx.global::<AppConfig>().home.clone();
        let folder = widgets::short_path(session.cwd(), home.as_deref());
        // Code sessions (here or on an SSH host) have folder tools (terminal, diff, files);
        // chats have no folder, and remote folders are shown as `host:path`.
        let code = session.has_folder_tools() && !self.page_open() && !self.welcome;
        let folder = match session.host() {
            Some(host) => {
                let label = crate::hosts::hosts(cx)
                    .read(cx)
                    .get(host)
                    .map_or_else(|| host.0.clone(), |h| h.label.clone());
                format!("{label}:{}", session.cwd().display())
            }
            None => folder,
        };
        let show_folder = session.mode() == Mode::Code && !self.welcome;
        let tab = self.right_panel.read(cx).tab();
        // While the agent watches commands: how many, which opens the Watchers tab.
        let watching = self
            .watchers_session(cx)
            .read(cx)
            .watchers()
            .map_or(0, |state| state.running().count());
        // A conversation of a shared project: Share, or Shared.
        let share = (!self.page_open() && !self.welcome && session.host().is_none())
            .then(|| session.session_file())
            .flatten()
            .and_then(|file| {
                crate::projects::shared::session_share(&file, cx).map(|share| (file, share))
            });
        let theme = cx.theme();

        self.drag.apply(
            h_flex()
                .id("chat-top-bar")
                .h(TOP_BAR_HEIGHT)
                .flex_none()
                .w_full()
                .pr(px(8.) + controls)
                .gap_2()
                .border_b_1()
                .border_color(theme.border)
                .map(|this| {
                    if self.sidebar_open {
                        this.pl_4()
                    } else {
                        this.pl(TRAFFIC_LIGHT_INSET)
                    }
                })
                .when(!self.sidebar_open, |this| {
                    this.child(
                        Button::new("open-sidebar")
                            .quiet(cx)
                            .compact()
                            .child(widgets::top_bar_icon(IconName::PanelLeftOpen))
                            .accessibility_label(widgets::i18n::t("Show sidebar (⌘B)"))
                            .tooltip(widgets::i18n::t("Show sidebar (⌘B)"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_sidebar(&ToggleSidebar, window, cx);
                            })),
                    )
                    .child(
                        Button::new("header-new-chat")
                            .quiet(cx)
                            .compact()
                            .child(widgets::top_bar_icon(component::Icon::from(
                                AppIcon::SquarePen,
                            )))
                            .accessibility_label(widgets::i18n::t("New chat (⌘N)"))
                            .tooltip(widgets::i18n::t("New chat (⌘N)"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.new_chat(&NewChat, window, cx);
                            })),
                    )
                })
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                // The title keeps its width (up to a cap) while there is room;
                                // in a narrow column it truncates too, never running under the
                                // buttons on the right.
                                .min_w_0()
                                .max_w(px(360.))
                                .truncate()
                                .text_color(theme.foreground)
                                .child(title),
                        )
                        .when(show_folder, |this| {
                            this.child(
                                div()
                                    .text_xs()
                                    // No width of its own (flex basis 0): only the room the
                                    // title leaves, so the folder truncates (and goes) first.
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(theme.muted_foreground)
                                    .child(folder),
                            )
                        }),
                )
                .when(self.settings.is_some(), |this| {
                    this.child(
                        Button::new("close-settings")
                            .quiet(cx)
                            .small()
                            .icon(IconName::ArrowLeft)
                            .label(widgets::i18n::t("Back"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_settings(window, cx);
                            })),
                    )
                })
                .when(self.new_project.is_some(), |this| {
                    this.child(
                        Button::new("close-new-project")
                            .quiet(cx)
                            .small()
                            .icon(IconName::ArrowLeft)
                            .label(widgets::i18n::t("Back"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_new_project(cx);
                                focus_chat(&this.chat, window, cx);
                                cx.notify();
                            })),
                    )
                })
                .when(self.skills_open, |this| {
                    this.child(
                        Button::new("close-skills")
                            .quiet(cx)
                            .small()
                            .icon(IconName::ArrowLeft)
                            .label(widgets::i18n::t("Back to the session"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_skills(window, cx);
                            })),
                    )
                })
                .when_some(share, |this, (file, share)| {
                    this.child(share_header_button(file, share, cx))
                })
                .child(
                    h_flex()
                        .flex_none()
                        .gap_0p5()
                        .when(!code, |this| this.hidden())
                        .when(watching > 0, |this| {
                            let label =
                                widgets::i18n::tf("{} watching", &[&watching.to_string()]);
                            this.child(
                                Button::new("show-watchers")
                                    .quiet(cx)
                                    .compact()
                                    .small()
                                    .icon(component::Icon::from(AppIcon::Radar))
                                    .label(label.clone())
                                    .selected(self.right_open && tab == RightTab::Watchers)
                                    .accessibility_label(widgets::i18n::tf(
                                        "Watchers: {}",
                                        &[&label],
                                    ))
                                    .tooltip(widgets::i18n::t(
                                        "Watchers: commands the agent watches",
                                    ))
                                    .on_click(cx.listener(|this, _, _, cx| this.show_watchers(cx))),
                            )
                        })
                        .child(
                            Button::new("toggle-terminal")
                                .quiet(cx)
                                .compact()
                                .child(widgets::top_bar_icon(IconName::SquareTerminal))
                                .selected(self.terminal_open)
                                .accessibility_label(widgets::i18n::t("Terminal (ctrl+`)"))
                                .tooltip(widgets::i18n::t("Terminal (ctrl+`)"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.toggle_terminal(&ToggleTerminal, window, cx);
                                })),
                        )
                        .child(widgets::marks::mark(
                            "show-diff",
                            Button::new("show-diff")
                                .quiet(cx)
                                .compact()
                                .child(widgets::top_bar_icon(component::Icon::from(
                                    AppIcon::GitCompare,
                                )))
                                .selected(self.right_open && tab == RightTab::Diff)
                                .accessibility_label(widgets::i18n::t("Changes (⌘⇧D)"))
                                .tooltip(widgets::i18n::t("Changes (⌘⇧D)"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.show_diff(&ShowDiff, window, cx);
                                })),
                        ))
                        .child(
                            Button::new("show-files")
                                .quiet(cx)
                                .compact()
                                .child(widgets::top_bar_icon(component::Icon::from(AppIcon::Files)))
                                .selected(self.right_open && tab == RightTab::Files)
                                .accessibility_label(widgets::i18n::t("Files (⌘⇧E)"))
                                .tooltip(widgets::i18n::t("Files (⌘⇧E)"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.show_files(&ShowFiles, window, cx);
                                })),
                        )
                        .child(
                            Button::new("toggle-right")
                                .quiet(cx)
                                .compact()
                                .child(widgets::top_bar_icon(if self.right_open {
                                    IconName::PanelRightClose
                                } else {
                                    IconName::PanelRightOpen
                                }))
                                .accessibility_label(widgets::i18n::t("Toggle side panel (⌘⌥B)"))
                                .tooltip(widgets::i18n::t("Toggle side panel (⌘⌥B)"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.toggle_right_panel(&ToggleRightPanel, window, cx);
                                })),
                        ),
                ),
        )
    }
}

/// The top bar's Share button for conversation `file` of a shared project, or, once shared,
/// Shared (its menu stops sharing; with Everything, all are shared and it only says so).
fn share_header_button(
    file: PathBuf,
    share: crate::projects::shared::SessionShare,
    cx: &mut Context<MainWindow>,
) -> AnyElement {
    let accent = widgets::theme::palette(cx).accent;
    if !share.shared {
        let tip = widgets::i18n::tf("Share with {}", &[&share.project_name]);
        return Button::new("share-conversation")
            .quiet_outline(AppIcon::Share, cx)
            .small()
            .label(widgets::i18n::t("Share"))
            .accessibility_label(tip.clone())
            .tooltip(tip)
            .on_click(move |_, _, cx| {
                crate::projects::shared::share_session(cx, &share.project, &file, true);
            })
            .into_any_element();
    }
    let shared = Button::new("share-conversation")
        .tinted(accent, cx)
        .small()
        .icon(component::Icon::from(AppIcon::Users))
        .label(widgets::i18n::t("Shared"));
    if share.everything {
        return shared
            .tooltip(widgets::i18n::tf(
                "Every conversation in {} is shared; change it in the project's settings",
                &[&share.project_name],
            ))
            .into_any_element();
    }
    shared
        .tooltip(widgets::i18n::tf("Shared with {}", &[&share.project_name]))
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            let (project, file) = (share.project.clone(), file.clone());
            menu.item(
                component::menu::PopupMenuItem::new(widgets::i18n::t("Stop sharing"))
                    .on_click(move |_, _, cx| {
                        crate::projects::shared::share_session(cx, &project, &file, false);
                    }),
            )
        })
        .into_any_element()
}
