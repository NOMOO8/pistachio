//! A project's settings (the gear on its row): its name, what joins it by itself, its members
//! and access (shared), and deleting it.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use projects::Sharing;

use super::members::member_list;
use crate::projects::Projects;
use crate::window::MainWindow;
use widgets::dialog::{on_submit, open_form_dialog};

/// The ways a project can take files and conversations in by itself, as the segments show them:
/// a shared project's are the names the card after making one uses.
fn segment_label(sharing: Sharing, shared: bool) -> &'static str {
    match (sharing, shared) {
        (Sharing::Everything, _) => "Everything",
        (Sharing::Files, true) => "Files only",
        (Sharing::Files, false) => "Agent's files",
        (Sharing::Manual, true) => "Only what I share",
        (Sharing::Manual, false) => "Only what I add",
    }
}

impl MainWindow {
    /// The settings dialog of project `id`.
    pub(in crate::window) fn open_project_settings(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = cx
            .global::<Projects>()
            .get(&id)
            .map(|project| project.name.clone())
        else {
            return;
        };
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(widgets::i18n::t("Project name"))
                .default_value(current)
        });
        let submit = on_submit(&input, window, cx, {
            let id = id.clone();
            move |name, window, cx| {
                if projects::clean_name(&name).is_none() {
                    return;
                }
                window.close_dialog(cx);
                let unchanged = cx
                    .global::<Projects>()
                    .get(&id)
                    .is_some_and(|project| project.name == name.trim());
                if !unchanged {
                    Projects::rename(cx, &id, &name);
                }
            }
        });
        let this = cx.weak_entity();
        open_form_dialog(None, window, cx, move |dialog, window, cx| {
            let Some(project) = cx.global::<Projects>().get(&id).cloned() else {
                return dialog.title(widgets::i18n::t("Project settings"));
            };
            let shared = project.shared.is_some();
            let theme = cx.theme();
            let (muted, border, foreground, selected, danger) = (
                theme.muted_foreground,
                theme.border,
                theme.foreground,
                theme.secondary_active,
                theme.danger,
            );
            let section = |text: &'static str| {
                div()
                    .pt_3()
                    .pb_1()
                    .text_xs()
                    .text_color(muted)
                    .child(widgets::i18n::t(&(text)))
            };
            // Conversations are only shared: a local project has no Everything.
            let mut segments = h_flex()
                .rounded_lg()
                .border_1()
                .border_color(border)
                .overflow_hidden();
            for (index, sharing) in [Sharing::Everything, Sharing::Files, Sharing::Manual]
                .into_iter()
                .filter(|sharing| shared || *sharing != Sharing::Everything)
                .enumerate()
            {
                let label = segment_label(sharing, shared);
                let picked = project.sharing == sharing;
                let id = id.clone();
                segments = segments.child(
                    div()
                        .id(SharedString::from(format!("project-sharing-{label}")))
                        .role(Role::Button)
                        .aria_selected(picked)
                        .flex_1()
                        .py_1()
                        .text_center()
                        .text_sm()
                        .cursor_pointer()
                        .when(index > 0, |this| this.border_l_1().border_color(border))
                        .map(|this| {
                            if picked {
                                this.bg(selected)
                                    .text_color(foreground)
                                    .font_weight(FontWeight::MEDIUM)
                            } else {
                                this.text_color(muted)
                                    .hover(move |style| style.text_color(foreground))
                            }
                        })
                        .on_click(move |_, window, cx| {
                            Projects::set_sharing(cx, &id, sharing);
                            window.refresh();
                        })
                        .child(widgets::i18n::t(&(label))),
                );
            }
            let explained = match (project.sharing, shared) {
                (Sharing::Everything, _) => {
                    "Your conversations and the files they make are shared. Members read your \
                     conversations; Copy to continue makes their own."
                }
                (Sharing::Files, true) => {
                    "Files the agent writes, and documents its commands make, are shared as they \
                     change. Your conversations stay yours."
                }
                (Sharing::Files, false) => {
                    "Files the agent writes, and documents its commands make, join the project as \
                     they change."
                }
                (Sharing::Manual, true) => {
                    "Nothing is shared until you share a file or a conversation yourself."
                }
                (Sharing::Manual, false) => "Files join when you add them yourself.",
            };
            let invite = {
                let (this, id) = (this.clone(), id.clone());
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    window.close_dialog(cx);
                    let id = id.clone();
                    let _ = this.update(cx, |this, cx| {
                        this.prompt_invite(id, window, cx);
                    });
                }
            };
            let delete = {
                let (this, id) = (this.clone(), id.clone());
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    window.close_dialog(cx);
                    let id = id.clone();
                    let _ = this.update(cx, |this, cx| {
                        this.confirm_delete_project(id, window, cx);
                    });
                }
            };
            let submit = submit.clone();
            dialog
                .title(widgets::i18n::tf("“{}” settings", &[&project.name]))
                .w(px(460.))
                .child(
                    v_flex()
                        .child(section("Name").pt_0())
                        .child(Input::new(&input))
                        .child(section(if shared {
                            "What it shares by itself"
                        } else {
                            "What joins it by itself"
                        }))
                        .child(segments)
                        .child(div().pt_1().text_xs().text_color(muted).child(widgets::i18n::t(&(explained))))
                        .when(shared, |this| {
                            this.child(
                                h_flex()
                                    .justify_between()
                                    .items_end()
                                    .child(section("Members"))
                                    .child(
                                        Button::new("project-settings-invite")
                                            .ghost()
                                            .xsmall()
                                            .label(widgets::i18n::t("Invite people"))
                                            .on_click(invite),
                                    ),
                            )
                            .child(member_list(&id, window, cx))
                        })
                        .child(
                            div().pt_4().child(
                                Button::new("project-settings-delete")
                                    .ghost()
                                    .small()
                                    .text_color(danger)
                                    .label(widgets::i18n::t("Delete project…"))
                                    .on_click(delete),
                            ),
                        ),
                )
                .footer(
                    h_flex().w_full().justify_center().child(
                        Button::new("project-settings-done")
                            .primary()
                            .label(widgets::i18n::t("Done"))
                            .on_click(move |_, window, cx| submit(window, cx)),
                    ),
                )
        });
    }
}
