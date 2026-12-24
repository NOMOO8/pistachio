//! The New project page, in the chat column like the welcome screen: Local or Shared, a name,
//! and Create. A shared project's files are kept on a device of one's own ("Host file sharing
//! locally", which opens [`super::fileshare_dialog`]) or in Google Drive ("Share files with
//! Google"), which needs a Google account: signed out, the page shows Google's "Sign in with
//! Google" button, then waits for the browser (with Cancel).

use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::projects::Projects;
use crate::projects::google::Google;
use crate::projects::shared;
use widgets::google_button::sign_in_with_google;
use widgets::{AppIcon, QuietButton as _};

/// The fields' width, as on the welcome screen's controls.
const FIELD_WIDTH: Pixels = px(280.);

pub enum NewProjectEvent {
    /// Made: its start screen shows. `project` is its id; `error` says why sharing failed (the
    /// project is then made, but only on this computer). `shared`: the shared project made
    /// (id, name).
    Done {
        project: String,
        error: Option<String>,
        shared: Option<(String, String)>,
    },
    /// "Host file sharing locally", with a name: choose the device (then
    /// [`NewProjectPage::create_hosted`]).
    HostLocally,
    /// Join the project of the invite link pasted.
    Join(String),
}

impl EventEmitter<NewProjectEvent> for NewProjectPage {}

#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches: the kind, Drive, making, repainting"
)]
pub struct NewProjectPage {
    name: Entity<InputState>,
    shared: bool,
    /// Shared through Google Drive (rather than a device of one's own).
    via_google: bool,
    /// A shared project's folders are being made in Drive.
    creating: bool,
    /// Why the name can't be used, or the project couldn't be made.
    problem: Option<String>,
    /// Repainting every frame while something is waited on (the turning loader).
    ticking: bool,
    /// "Have an invite link?" was clicked: the field for it shows.
    joining: bool,
    /// The invite link pasted.
    link: Entity<InputState>,
    _subscription: Subscription,
    _link_subscription: Subscription,
}

/// What the page offers below the name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Shared: on a device of one's own, or through Google.
    Choose,
    /// A local project, or a shared one in Drive when signed in.
    Create,
    /// Shared, signed out: Google's button.
    SignIn,
    /// The browser's sign-in page is open.
    WaitingForBrowser,
    /// Drive is making the shared project's folders.
    Creating,
    /// Shared, in a build that can't sign in to Google (no OAuth client).
    Unavailable,
}

/// Where the Google account stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Account {
    /// This build has no Google OAuth client.
    Unavailable,
    SignedOut,
    SigningIn,
    SignedIn,
}

fn step(shared: bool, via_google: bool, account: Account, creating: bool) -> Step {
    match (shared, account) {
        _ if creating => Step::Creating,
        (true, _) if !via_google => Step::Choose,
        (false, _) | (true, Account::SignedIn) => Step::Create,
        (true, Account::SigningIn) => Step::WaitingForBrowser,
        (true, Account::SignedOut) => Step::SignIn,
        (true, Account::Unavailable) => Step::Unavailable,
    }
}

impl NewProjectPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(widgets::i18n::t("Project name")));
        let subscription =
            cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                InputEvent::Change if this.problem.take().is_some() => cx.notify(),
                _ => {}
            });
        name.update(cx, |input, cx| input.focus(window, cx));
        let link = cx.new(|cx| {
            InputState::new(window, cx).placeholder(widgets::i18n::t("Paste the invite link"))
        });
        let link_subscription =
            cx.subscribe_in(&link, window, |this, _, event, _, cx| match event {
                InputEvent::PressEnter { .. } => this.join(cx),
                InputEvent::Change if this.problem.take().is_some() => cx.notify(),
                _ => {}
            });
        Self {
            name,
            shared: false,
            via_google: false,
            creating: false,
            problem: None,
            ticking: false,
            joining: false,
            link,
            _subscription: subscription,
            _link_subscription: link_subscription,
        }
    }

    fn current_step(&self, cx: &App) -> Step {
        let google = cx.global::<Google>();
        let account = if !google.available() {
            Account::Unavailable
        } else if google.account().is_some() {
            Account::SignedIn
        } else if google.signing_in() {
            Account::SigningIn
        } else {
            Account::SignedOut
        };
        step(self.shared, self.via_google, account, self.creating)
    }

    /// Repaints every frame (for the turning loader) until nothing is waited on.
    fn keep_turning(&mut self, cx: &mut Context<Self>) {
        if self.ticking {
            return;
        }
        self.ticking = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(widgets::spinner::FRAME)
                    .await;
                let waiting = this.update(cx, |this, cx| {
                    let waiting = matches!(
                        this.current_step(cx),
                        Step::WaitingForBrowser | Step::Creating
                    );
                    if waiting {
                        cx.notify();
                    } else {
                        this.ticking = false;
                    }
                    waiting
                });
                if !matches!(waiting, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Enter in the name, or the page's button: makes the project, or signs in first.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.current_step(cx) {
            Step::WaitingForBrowser | Step::Creating | Step::Unavailable => {}
            Step::SignIn => Google::sign_in(cx),
            Step::Create => self.create(window, cx),
            Step::Choose => self.host_locally(window, cx),
        }
    }

    /// The name, cleaned; else the page says it's missing.
    fn checked_name(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let text = self.name.read(cx).value().to_string();
        let name = projects::clean_name(&text);
        if name.is_none() {
            self.problem = Some(widgets::i18n::t("Give the project a name."));
            self.name.update(cx, |input, cx| input.focus(window, cx));
            cx.notify();
        }
        name
    }

    /// "Host file sharing locally": the device is chosen next.
    fn host_locally(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.checked_name(window, cx).is_some() {
            self.problem = None;
            cx.emit(NewProjectEvent::HostLocally);
        }
    }

    /// "Join": the project of the invite link pasted, a link to a device of one's own or to
    /// Google Drive.
    fn join(&mut self, cx: &mut Context<Self>) {
        let url = self.link.read(cx).value().trim().to_owned();
        if url.is_empty() {
            self.problem = Some(widgets::i18n::t("Paste the invite link you were sent."));
        } else if is_invite_link(&url) {
            self.problem = None;
            cx.emit(NewProjectEvent::Join(url));
        } else {
            self.problem = Some(widgets::i18n::t("That isn't a Pistachio invite link."));
        }
        cx.notify();
    }

    /// "Have an invite link?": the field for it.
    fn show_join(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.joining = true;
        self.problem = None;
        self.link.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    /// The invite link field and its button, or the blue link that shows them.
    fn render_join(&self, cx: &mut Context<Self>) -> AnyElement {
        if !self.joining {
            let blue = widgets::theme::palette(cx).info;
            return div()
                .id("new-project-have-link")
                .debug_selector(|| "new-project-have-link".into())
                .cursor_pointer()
                .text_sm()
                .text_color(blue)
                .hover(|style| style.underline())
                .child(widgets::i18n::t("Have an invite link? Join a project"))
                .on_click(cx.listener(|this, _, window, cx| this.show_join(window, cx)))
                .into_any_element();
        }
        h_flex()
            .w(FIELD_WIDTH)
            .gap_2()
            .child(div().flex_1().min_w_0().child(Input::new(&self.link)))
            .child(
                Button::new("new-project-join")
                    .quiet_outline(AppIcon::Link, cx)
                    .label(widgets::i18n::t("Join"))
                    .on_click(cx.listener(|this, _, _, cx| this.join(cx))),
            )
            .into_any_element()
    }

    /// "Share files with Google": signs in first when signed out.
    fn via_google(&mut self, cx: &mut Context<Self>) {
        self.via_google = true;
        self.problem = None;
        let google = cx.global::<Google>();
        if google.available() && google.account().is_none() {
            Google::sign_in(cx);
        }
        cx.notify();
    }

    /// Makes the project on `server`, the device chosen for it.
    pub fn create_hosted(
        &mut self,
        server: crate::projects::hosted::Server,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(name) = self.checked_name(window, cx) else {
            return;
        };
        let made = std::cell::Cell::new(None);
        let early: std::rc::Rc<std::cell::RefCell<Option<String>>> = std::rc::Rc::default();
        let returned = std::rc::Rc::new(std::cell::Cell::new(false));
        crate::projects::hosted::create(
            cx,
            &name,
            server,
            |id, name, _| made.set(Some((id, name))),
            {
                let (early, returned) = (early.clone(), returned.clone());
                move |result, cx| {
                    let Err(error) = result else {
                        return;
                    };
                    if returned.get() {
                        shared::notify(
                            cx,
                            Notification::error(widgets::i18n::tf(
                                "Made the project on this computer, but couldn't share it: {}",
                                &[&error.as_str()],
                            )),
                        );
                    } else {
                        *early.borrow_mut() = Some(error);
                    }
                }
            },
        );
        returned.set(true);
        if let Some((id, name)) = made.take() {
            cx.emit(NewProjectEvent::Done {
                project: id.clone(),
                error: None,
                shared: Some((id, name)),
            });
        } else if let Some(error) = early.borrow_mut().take() {
            self.problem = Some(error);
        }
        cx.notify();
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.checked_name(window, cx) else {
            return;
        };
        if !self.shared {
            match Projects::create(cx, &name) {
                Ok(project) => cx.emit(NewProjectEvent::Done {
                    project: project.id,
                    error: None,
                    shared: None,
                }),
                Err(error) => {
                    self.problem = Some(widgets::i18n::tf(
                        "Couldn't make the project: {}",
                        &[&error.as_str()],
                    ));
                    cx.notify();
                }
            }
            return;
        }
        self.creating = true;
        self.problem = None;
        cx.notify();
        // Made here: the page gives way at once (the sharing card asks how it shares) while
        // its folder is made in Drive. Not made at all (signed out): the page says why.
        let made = std::cell::Cell::new(None);
        let early: std::rc::Rc<std::cell::RefCell<Option<String>>> = std::rc::Rc::default();
        let returned = std::rc::Rc::new(std::cell::Cell::new(false));
        shared::create(cx, &name, |id, name, _| made.set(Some((id, name))), {
            let (early, returned) = (early.clone(), returned.clone());
            move |result, cx| {
                let Err(error) = result else {
                    return;
                };
                if returned.get() {
                    shared::notify(
                        cx,
                        Notification::error(widgets::i18n::tf(
                            "Made the project on this computer, but couldn't share it: {}",
                            &[&error.as_str()],
                        )),
                    );
                } else {
                    *early.borrow_mut() = Some(error);
                }
            }
        });
        returned.set(true);
        self.creating = false;
        if let Some((id, name)) = made.take() {
            cx.emit(NewProjectEvent::Done {
                project: id.clone(),
                error: None,
                shared: Some((id, name)),
            });
        } else if let Some(error) = early.borrow_mut().take() {
            self.problem = Some(error);
        }
        cx.notify();
    }

    pub fn set_shared(&mut self, shared: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.creating || self.shared == shared {
            return;
        }
        self.shared = shared;
        self.via_google = false;
        self.joining = false;
        self.problem = None;
        // Back to Local: the browser's sign-in page is no longer waited for.
        if !shared && cx.global::<Google>().signing_in() {
            Google::cancel_sign_in(cx);
        }
        self.name.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    /// The button (or what stands in for it) below the name.
    fn render_action(&self, step: Step, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let waiting = |text: String| {
            h_flex()
                .gap_2()
                .h(px(36.))
                .text_sm()
                .text_color(muted)
                .child(widgets::spinner::turning_loader(muted).small())
                .child(text)
        };
        match step {
            Step::Choose => h_flex()
                .gap_2()
                .child(
                    Button::new("new-project-host-locally")
                        .light(AppIcon::Server, cx)
                        .label(widgets::i18n::t("Host file sharing locally"))
                        .on_click(cx.listener(|this, _, window, cx| this.host_locally(window, cx))),
                )
                .child(
                    Button::new("new-project-via-google")
                        .quiet_outline(AppIcon::GoogleG, cx)
                        .icon(Icon::from(AppIcon::GoogleG).text_color(cx.theme().foreground))
                        .label(widgets::i18n::t("Share files with Google"))
                        .on_click(cx.listener(|this, _, _, cx| this.via_google(cx))),
                )
                .into_any_element(),
            Step::Create => {
                let label = if self.shared {
                    widgets::i18n::t("Create shared project")
                } else {
                    widgets::i18n::t("Create project")
                };
                Button::new("new-project-create")
                    .quiet_outline(AppIcon::FolderPlus, cx)
                    .label(label)
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)))
                    .into_any_element()
            }
            Step::SignIn => sign_in_with_google("new-project-sign-in", window, cx)
                .on_click(|_, _, cx| Google::sign_in(cx))
                .into_any_element(),
            Step::WaitingForBrowser => h_flex()
                .gap_3()
                .child(waiting(widgets::i18n::t(
                    "Finish signing in in your browser…",
                )))
                .child(
                    Button::new("new-project-cancel-sign-in")
                        .quiet(cx)
                        .label(widgets::i18n::t("Cancel"))
                        .on_click(|_, _, cx| Google::cancel_sign_in(cx)),
                )
                .into_any_element(),
            Step::Creating => waiting(widgets::i18n::t(
                "Making the project in your Google Drive…",
            ))
            .into_any_element(),
            Step::Unavailable => div()
                .max_w(FIELD_WIDTH)
                .text_sm()
                .text_center()
                .text_color(muted)
                .child(widgets::i18n::t(
                    "This copy of Pistachio was built without Google sign-in, so it can't \
                     share through Google Drive. Host file sharing locally instead.",
                ))
                .into_any_element(),
        }
    }

    /// The account a shared project is made with.
    fn render_account(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let account = cx.global::<Google>().account()?;
        let theme = cx.theme();
        let initial = account
            .label()
            .chars()
            .next()
            .map_or_default(|c| c.to_uppercase().to_string());
        let accent = widgets::theme::palette(cx).accent;
        Some(
            h_flex()
                .gap_2p5()
                .child(
                    div()
                        .flex_none()
                        .size(px(28.))
                        .rounded_full()
                        .bg(accent.opacity(0.15))
                        .text_color(accent)
                        .text_sm()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(initial),
                )
                .child(
                    v_flex()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.foreground)
                                .truncate()
                                .child(account.label().to_owned()),
                        )
                        .when(!account.name.trim().is_empty(), |this| {
                            this.child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .truncate()
                                    .child(account.email.clone()),
                            )
                        }),
                ),
        )
    }
}

impl Render for NewProjectPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let step = self.current_step(cx);
        if matches!(step, Step::WaitingForBrowser | Step::Creating) {
            self.keep_turning(cx);
        }
        let google = cx.global::<Google>();
        let sign_in_error = (self.shared && step == Step::SignIn)
            .then(|| google.error().map(str::to_owned))
            .flatten();
        let theme = cx.theme();
        let (muted, foreground, danger) = (theme.muted_foreground, theme.foreground, theme.danger);
        let accent = widgets::theme::palette(cx).accent;
        let switch = TabBar::new("new-project-kind")
            .segmented()
            .w(FIELD_WIDTH)
            .selected_index(usize::from(self.shared))
            .on_click(cx.listener(|this, index: &usize, window, cx| {
                this.set_shared(*index == 1, window, cx);
            }))
            .child(kind_tab(AppIcon::Laptop, "Local"))
            .child(kind_tab(AppIcon::Users, "Shared"));
        let account = (self.shared && matches!(step, Step::Create | Step::Creating))
            .then(|| self.render_account(cx))
            .flatten();
        let problem = self.problem.clone().or(sign_in_error);
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .px_6()
            // As on the Chat and Code start screens: the π, the headline and a line below it.
            .child(Icon::from(AppIcon::PiSerif).size_12().text_color(accent))
            .child(
                div()
                    .debug_selector(|| "new-project-title".into())
                    .text_xl()
                    .text_color(foreground)
                    .child(widgets::i18n::t("New project")),
            )
            .child(
                div()
                    .max_w(px(420.))
                    .text_sm()
                    .text_center()
                    .text_color(muted)
                    .child(widgets::i18n::t(
                        "Conversations and files about one thing. Keep it on this computer, or \
                         share it with people you invite.",
                    )),
            )
            .child(
                v_flex().pt_2().gap_3().items_center().child(switch).child(
                    div()
                        .w(FIELD_WIDTH)
                        .child(Input::new(&self.name).disabled(self.creating)),
                ),
            )
            // What comes next hangs from a slot as tall as Local's one row (`pt_2` and a 36 px
            // `quiet_outline` button), so the page above stays where it is when Shared adds
            // rows: they go below.
            .child(
                div()
                    .relative()
                    .w_full()
                    .pt_2()
                    .child(div().h(px(36.)))
                    .child(
                        v_flex()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .pt_2()
                            .gap_3()
                            .items_center()
                            .children(account)
                            .child(self.render_action(step, window, cx))
                            .when(
                                self.shared
                                    && self.via_google
                                    && matches!(step, Step::SignIn | Step::Unavailable),
                                |this| {
                                    this.child(
                                        Button::new("new-project-not-google")
                                            .quiet(cx)
                                            .small()
                                            .label(widgets::i18n::t("Back"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.via_google = false;
                                                cx.notify();
                                            })),
                                    )
                                },
                            )
                            .when(self.shared && step == Step::Create, |this| {
                                this.child(
                                    Button::new("new-project-other-account")
                                        .quiet(cx)
                                        .small()
                                        .label(widgets::i18n::t("Use another account"))
                                        .on_click(|_, _, cx| Google::use_another_account(cx)),
                                )
                            })
                            .when(self.shared && step == Step::Choose, |this| {
                                this.child(self.render_join(cx))
                            })
                            .children(problem.map(|problem| {
                                div()
                                    .max_w(FIELD_WIDTH)
                                    .text_xs()
                                    .text_center()
                                    .text_color(danger)
                                    .child(problem)
                            })),
                    ),
            )
    }
}

/// Whether `url` is an invite link Pistachio opens: to a project on a device of one's own, or in
/// Google Drive.
fn is_invite_link(url: &str) -> bool {
    fileshare::invite::parse(url).is_some() || projects::shared::join_target(url).is_some()
}

/// A tab of the Local/Shared switch: its icon and name. (A tab's own `icon` shows the icon
/// alone.)
fn kind_tab(icon: AppIcon, label: &'static str) -> Tab {
    Tab::new().aria_label(label).flex_1().child(
        h_flex()
            .gap_1p5()
            .items_center()
            .child(Icon::from(icon).small())
            .child(label),
    )
}

impl Focusable for NewProjectPage {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.name.focus_handle(cx)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::Root;
    use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext};

    use super::{Account, NewProjectPage, Step, is_invite_link, step};
    use crate::projects::google::Google;

    fn draw(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
    }

    /// Choosing Shared, and opening the invite link's row, adds rows below the page: the π,
    /// title, switch and name stay where Local has them.
    #[gpui_kit::test]
    fn shared_adds_rows_below_without_moving_the_page(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::component::init(cx);
            cx.set_global(Google::load());
        });
        let mut page = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let made = cx.new(|cx| NewProjectPage::new(window, cx));
            page = Some(made.clone());
            Root::new(made, window, cx)
        });
        let page = page.expect("the page");
        draw(cx);
        let title =
            |cx: &mut VisualTestContext| cx.debug_bounds("new-project-title").expect("title");
        let local = title(cx);
        cx.update(|window, cx| page.update(cx, |page, cx| page.set_shared(true, window, cx)));
        draw(cx);
        assert_eq!(title(cx), local, "Shared");
        // The link hangs below the slot, outside its bounds: a click still reaches it.
        let link = cx
            .debug_bounds("new-project-have-link")
            .expect("the invite link's link");
        assert!(link.origin.y > local.origin.y);
        cx.simulate_click(link.center(), gpui_kit::Modifiers::none());
        draw(cx);
        assert!(page.read_with(cx, |page, _| page.joining));
        assert_eq!(title(cx), local, "Shared, joining");
    }

    #[test]
    fn knows_an_invite_link() {
        let host = "ab".repeat(32);
        let secret = "cd".repeat(16);
        assert!(is_invite_link(&format!(
            "https://seba2390.github.io/pistachio/join.html#host={host}&invite={secret}"
        )));
        assert!(is_invite_link(&format!(
            "pistachio://join?host={host}&invite={secret}"
        )));
        assert!(!is_invite_link("https://example.com/"));
        assert!(!is_invite_link("hello"));
    }

    #[test]
    fn the_page_offers_what_the_project_needs_next() {
        // Local: always Create, signed in or not.
        assert_eq!(step(false, false, Account::SignedOut, false), Step::Create);
        assert_eq!(step(false, false, Account::SignedIn, false), Step::Create);
        // Shared: on a device of one's own or through Google, signed in or not.
        assert_eq!(step(true, false, Account::SignedOut, false), Step::Choose);
        assert_eq!(step(true, false, Account::SignedIn, false), Step::Choose);
        assert_eq!(step(true, false, Account::Unavailable, false), Step::Choose);
        // Through Google: sign in first, wait for the browser, then Create.
        assert_eq!(step(true, true, Account::SignedOut, false), Step::SignIn);
        assert_eq!(
            step(true, true, Account::SigningIn, false),
            Step::WaitingForBrowser
        );
        assert_eq!(step(true, true, Account::SignedIn, false), Step::Create);
        // While the project is made, nothing else.
        assert_eq!(step(true, true, Account::SignedIn, true), Step::Creating);
        assert_eq!(step(true, false, Account::SignedIn, true), Step::Creating);
        // A build without Google's client: Local works, Drive says why it can't.
        assert_eq!(
            step(false, false, Account::Unavailable, false),
            Step::Create
        );
        assert_eq!(
            step(true, true, Account::Unavailable, false),
            Step::Unavailable
        );
    }
}
