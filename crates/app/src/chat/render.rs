//! How the chat looks: its layout, the empty and welcome states, the reconnect and restart
//! cards, and the tokens-per-second pill.

use super::*;

impl ChatView {
    fn render_empty(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let session = self.session.read(cx);
        let home = cx.global::<crate::app::config::AppConfig>().home.clone();
        let chat = session.mode() == pi_sessions::Mode::Chat;
        let (headline, subtitle) = if chat {
            (
                widgets::i18n::t("How can I help?"),
                widgets::i18n::t("Chat · no access to your files"),
            )
        } else {
            (
                widgets::i18n::t("What should we build?"),
                widgets::short_path(session.cwd(), home.as_deref()),
            )
        };
        let accent = palette(cx).accent;
        let message = match session.lifecycle() {
            crate::pi::session::Lifecycle::Exited { message } => Some(message.clone()),
            _ => None,
        };
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_3()
            .px_6()
            .child(
                component::Icon::from(widgets::AppIcon::PiLogo)
                    .size_10()
                    .text_color(accent),
            )
            .child(
                div()
                    .text_xl()
                    .text_color(cx.theme().foreground)
                    .child(headline),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(subtitle),
            )
            .when_some(message, |this, message| {
                this.child(
                    div()
                        .max_w(px(560.))
                        .mt_2()
                        .p_3()
                        .rounded_lg()
                        .border_1()
                        .border_color(palette(cx).error)
                        .text_sm()
                        .text_color(palette(cx).error)
                        .child(message),
                )
            })
    }

    /// For a session on an SSH host that ended: what happened and a Reconnect button.
    fn render_reconnect(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.session.read(cx);
        if !matches!(
            session.lifecycle(),
            crate::pi::session::Lifecycle::Exited { .. }
        ) {
            return None;
        }
        let Some(host) = session.host() else {
            return Some(self.render_restart(session.session_file().is_some(), cx));
        };
        let hosts = crate::hosts::hosts(cx);
        let hosts = hosts.read(cx);
        let label = hosts.label(host);
        let status = hosts.status(host);
        let resumable = session.session_file().is_some();
        let text = if status.is_connected() {
            widgets::i18n::tf("pi stopped on {}.", &[&label])
        } else if hosts.is_turned_off(host) {
            widgets::i18n::tf("The connection to {} is turned off.", &[&label])
        } else {
            widgets::i18n::tf("The connection to {} was lost.", &[&label])
        };
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        Some(
            h_flex()
                .w_full()
                .gap_2()
                .mb_2()
                .px_3()
                .py_2()
                .rounded_lg()
                .border_1()
                .border_color(border)
                .child(crate::hosts::ui::status_dot(Some(&status), cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(muted)
                        .child(if resumable {
                            widgets::i18n::tf("{} Reconnect to continue this session.", &[&text])
                        } else {
                            text
                        }),
                )
                .child(
                    component::button::Button::new("reconnect")
                        .small()
                        .label(if status.is_busy() {
                            widgets::i18n::t("Connecting…")
                        } else {
                            widgets::i18n::t("Reconnect")
                        })
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Reconnect))),
                )
                .into_any_element(),
        )
    }

    /// A local pi that stopped (crashed or failed to start): offer to start it again.
    fn render_restart(&self, resumable: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        h_flex()
            .w_full()
            .gap_2()
            .mb_2()
            .px_3()
            .py_2()
            .rounded_lg()
            .border_1()
            .border_color(border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .text_color(muted)
                    .child(if resumable {
                        widgets::i18n::t("pi stopped. Restart it to continue this session.")
                    } else {
                        widgets::i18n::t("pi stopped.")
                    }),
            )
            .child(
                component::button::Button::new("restart-pi")
                    .small()
                    .label(widgets::i18n::t("Restart pi"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Reconnect))),
            )
            .into_any_element()
    }

    /// The tokens-per-second pill, brought up to date (the working π's ticker repaints it while
    /// a reply streams; a timer, when it should leave after the run).
    fn render_rate_pill(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let now = std::time::Instant::now();
        let view = self.session.read(cx).token_rate(now, cx);
        if let Some(wait) = self.rate_pill.update(view, now) {
            self.rate_pill
                .wake(wait, cx, |this: &mut Self| &mut this.rate_pill);
        }
        self.rate_pill.render(cx)
    }
}

/// The bar in place of the composer under a teammate's conversation.
fn render_theirs(theirs: &crate::pi::session::Theirs, cx: &App) -> impl IntoElement + use<> {
    use component::button::ButtonVariants as _;
    let theme = cx.theme();
    h_flex()
        .w_full()
        .gap_3()
        .px_4()
        .py_2p5()
        .rounded_xl()
        .border_1()
        .border_color(theme.border)
        .bg(theme.secondary)
        .child(
            component::Icon::from(widgets::AppIcon::Users)
                .small()
                .text_color(theme.muted_foreground),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .text_color(theme.muted_foreground)
                .truncate()
                .child(widgets::i18n::tf(
                    "{}'s conversation · read only",
                    &[&theirs.author],
                )),
        )
        .child(
            component::button::Button::new("copy-to-continue")
                .primary()
                .small()
                .label(widgets::i18n::t("Copy to continue"))
                .tooltip(widgets::i18n::t(
                    "Continue it in a conversation of your own; theirs stays as it is",
                ))
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(CopyToContinue), cx);
                }),
        )
}

impl Render for ChatView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _timer = crate::app::perf::render("chat");
        let is_empty = self.session.read(cx).is_empty() && !self.session.read(cx).shows_working();
        let weak = cx.weak_entity();
        let background = cx.theme().background;
        // Once faded out, the field is let go (it costs nothing either way while still).
        if self
            .pi_field
            .as_ref()
            .is_some_and(|field| field.read(cx).is_faded())
        {
            self.pi_field = None;
        }
        let pi_field = self.pi_field.clone();

        let find_bar = self.render_find(cx);
        let rate_pill = self.render_rate_pill(cx);
        let root = self.find_actions(v_flex(), cx);
        root.relative()
            .key_context(CHAT_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::toggle_all_thinking))
            .on_action(cx.listener(Self::toggle_all_tools))
            .size_full()
            .min_h_0()
            .bg(background)
            .children(crate::stt::ui::download_banner(cx))
            // Behind everything else (painted first), across the whole chat.
            .when_some(pi_field, |this, field| {
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .child(field.cached(StyleRefinement::default().size_full())),
                )
            })
            .child(if is_empty && self.session.read(cx).loads_history() {
                // A long conversation still being read: nothing, not a new one's greeting.
                div().flex_1().into_any_element()
            } else if is_empty {
                self.render_empty(cx).into_any_element()
            } else {
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        MessageScroller::new(
                            "transcript",
                            self.scroller.clone(),
                            move |index, window, cx| {
                                let _timer = crate::app::perf::render("chat_row");
                                conversation::rows::render_row(&weak, index, window, cx)
                            },
                        )
                        // Rows own their spacing (see rows.rs); drop the default 32px gap.
                        .with_row_style(StyleRefinement::default().pb(px(0.)))
                        .with_bottom_fade(background)
                        .size_full(),
                    )
                    .child(self.turn_rail.clone())
                    .children(rate_pill)
                    .children(find_bar)
                    .into_any_element()
            })
            .child(
                h_flex().w_full().justify_center().px_4().pb_4().child(
                    div()
                        .w_full()
                        .max_w(CONTENT_MAX_WIDTH + px(32.))
                        .children(self.render_reconnect(cx))
                        // Behind the composer (painted first), its bottom tucked under it.
                        .children(self.questions.first().map(|question| question.card.view()))
                        .map(|this| match self.session.read(cx).their().cloned() {
                            // A teammate's conversation: read here, continued in a copy.
                            Some(theirs) => this.child(render_theirs(&theirs, cx)),
                            None => this.child(self.composer.clone()),
                        }),
                ),
            )
    }
}
