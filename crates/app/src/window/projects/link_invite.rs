//! The invite dialog of a shared project on a device of one's own, as its picked design draws
//! it: a name and the access they get ("Can edit", "Can view") make a link (copied at once)
//! that works once, for one device, for 7 days; the people in the project and the invitations
//! waiting are below, where waiting ones can be copied again or cancelled.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, h_flex, v_flex};
use gpui_kit::*;
use projects::shared::Access;

use super::members::{MenuLook, access_menu, member_list};
use crate::projects::Projects;
use crate::window::MainWindow;
use widgets::dialog::open_form_dialog;
use widgets::{AppIcon, CopyButton, FadingText};

/// What the dialog holds while it is open.
#[derive(Default)]
struct LinkInvite {
    access: Access,
    /// The link made last, and who it is for.
    made: Option<(String, String)>,
    /// A link is being made.
    making: bool,
    problem: Option<String>,
}

/// How long a link works, as the dialog says it.
const WORKS: &str = "Works once, for 7 days.";

impl MainWindow {
    /// The invite dialog of project `id`, on a device of one's own.
    pub(super) fn prompt_link_invite(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(name) = cx
            .global::<Projects>()
            .get(&id)
            .map(|project| project.name.clone())
        else {
            return;
        };
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(widgets::i18n::t("Their name"))
        });
        let state: Rc<RefCell<LinkInvite>> = Rc::default();
        let make: widgets::dialog::Submit = {
            let (state, input, id) = (state.clone(), input.clone(), id.clone());
            Rc::new(move |window, cx| {
                if state.borrow().making {
                    return;
                }
                let who = input.read(cx).value().trim().to_owned();
                if who.is_empty() {
                    state.borrow_mut().problem = Some(widgets::i18n::t("Enter their name."));
                    window.refresh();
                    return;
                }
                let access = {
                    let mut state = state.borrow_mut();
                    state.making = true;
                    state.problem = None;
                    state.access
                };
                window.refresh();
                let handle = window.window_handle();
                let (state, input) = (state.clone(), input.clone());
                crate::projects::hosted::invite_link(
                    cx,
                    &id,
                    who.clone(),
                    access,
                    move |result, cx| {
                        {
                            let mut state = state.borrow_mut();
                            state.making = false;
                            match result {
                                Ok(link) => {
                                    cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
                                    state.made = Some((who, link));
                                }
                                Err(error) => {
                                    state.problem = Some(widgets::i18n::tf(
                                        "Couldn't make the link: {}",
                                        &[&error.to_string()],
                                    ));
                                }
                            }
                        }
                        let made = state.borrow().made.is_some();
                        let _ = handle.update(cx, |_, window, cx| {
                            if made {
                                input.update(cx, |input, cx| input.set_value("", window, cx));
                            }
                            window.refresh();
                        });
                    },
                );
            })
        };
        window
            .subscribe(&input, cx, {
                let (state, make) = (state.clone(), make.clone());
                move |_, event: &InputEvent, window, cx| match event {
                    InputEvent::Change if state.borrow().problem.is_some() => {
                        state.borrow_mut().problem = None;
                        window.refresh();
                    }
                    InputEvent::PressEnter { .. } => make(window, cx),
                    _ => {}
                }
            })
            .detach();
        let focus = input.focus_handle(cx);
        open_form_dialog(Some(focus), window, cx, move |dialog, window, cx| {
            let theme = cx.theme();
            let (muted, danger, well) = (theme.muted_foreground, theme.danger, theme.secondary);
            let (access, made, making, problem) = {
                let state = state.borrow();
                (
                    state.access,
                    state.made.clone(),
                    state.making,
                    state.problem.clone(),
                )
            };
            let picker = {
                let state = state.clone();
                access_menu(
                    "link-invite-access",
                    access,
                    MenuLook::Outline,
                    move |access, window, _| {
                        state.borrow_mut().access = access;
                        window.refresh();
                    },
                    None,
                    cx,
                )
            };
            let create = {
                let make = make.clone();
                Button::new("link-invite-create")
                    .outline()
                    .icon(Icon::from(AppIcon::Link))
                    .label(if making {
                        widgets::i18n::t("Making…")
                    } else {
                        widgets::i18n::t("Create link")
                    })
                    .disabled(making)
                    .on_click(move |_, window, cx| make(window, cx))
            };
            let link = made.map(|(who, link)| {
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .pl_3()
                            .pr_1()
                            .py_1()
                            .rounded_md()
                            .bg(well)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_sm()
                                    .text_color(muted)
                                    .child(FadingText::new(link.clone())),
                            )
                            .child(
                                CopyButton::new("link-invite-copy", link)
                                    .tooltip(widgets::i18n::t("Copy the invite link")),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(widgets::i18n::tf(
                                "For {} only. {}",
                                &[&who, &widgets::i18n::t(&(WORKS))],
                            )),
                    )
            });
            dialog
                .title(widgets::i18n::tf("Invite to {}", &[&name]))
                .w(px(520.)).child(
                v_flex()
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(Input::new(&input)))
                            .child(div().flex_none().child(picker))
                            .child(div().flex_none().child(create)),
                    )
                    .children(
                        problem.map(|problem| div().text_sm().text_color(danger).child(problem)),
                    )
                    .children(link)
                    .child(
                        v_flex()
                            .child(div().pb_2().text_sm().text_color(muted).child(widgets::i18n::t("People")))
                            .child(member_list(&id, window, cx)),
                    ),
            )
        });
    }
}
