//! A notice box: what happened, why, and what to do, in a tinted box that wraps its text.
//! Errors are red, things to fix amber, explanations neutral. It can show a path through
//! settings as chips (`System Settings › Privacy & Security › Local Network`) and buttons.

use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::QuietButton as _;
use crate::theme::palette;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Error,
    Warning,
    Info,
}

#[derive(IntoElement)]
pub struct Notice {
    kind: NoticeKind,
    icon: Option<Icon>,
    title: SharedString,
    body: Option<SharedString>,
    path: Vec<SharedString>,
    actions: Vec<AnyElement>,
    /// The buttons in a row of their own, centred under the text.
    center_actions: bool,
    /// Text behind a "Details" button (such as a program's own error message), and the id
    /// that keeps it open or closed.
    details: Option<(ElementId, SharedString)>,
}

impl Notice {
    fn new(kind: NoticeKind, title: impl Into<SharedString>) -> Self {
        Self {
            kind,
            icon: None,
            title: title.into(),
            body: None,
            path: Vec::new(),
            actions: Vec::new(),
            center_actions: false,
            details: None,
        }
    }

    pub fn error(title: impl Into<SharedString>) -> Self {
        Self::new(NoticeKind::Error, title)
    }

    pub fn warning(title: impl Into<SharedString>) -> Self {
        Self::new(NoticeKind::Warning, title)
    }

    pub fn info(title: impl Into<SharedString>) -> Self {
        Self::new(NoticeKind::Info, title)
    }

    /// In place of the kind's own icon.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    #[must_use]
    pub fn body(mut self, body: impl Into<SharedString>) -> Self {
        self.body = Some(body.into());
        self
    }

    /// Where to go, step by step (shown as chips with `›` between them).
    #[must_use]
    pub fn path(mut self, steps: impl IntoIterator<Item = impl Into<SharedString>>) -> Self {
        self.path = steps.into_iter().map(Into::into).collect();
        self
    }

    #[must_use]
    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }

    /// Puts the buttons in a row of their own, centred under the text.
    #[must_use]
    pub fn center_actions(mut self) -> Self {
        self.center_actions = true;
        self
    }

    /// `text` shown under the body on request: a "Details" button after the other buttons
    /// shows and hides it. `id` keeps it open or closed while the notice is redrawn.
    #[must_use]
    pub fn details(mut self, id: impl Into<ElementId>, text: impl Into<SharedString>) -> Self {
        self.details = Some((id.into(), text.into()));
        self
    }
}

impl RenderOnce for Notice {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let details = self.details.take().map(|(id, text)| {
            let open = window.use_keyed_state(id.clone(), cx, |_, _| false);
            (id, text, open)
        });
        let shown = details
            .as_ref()
            .filter(|(_, _, open)| *open.read(cx))
            .map(|(_, text, _)| text.clone());
        if let Some((id, _, open)) = details {
            let is_open = *open.read(cx);
            self.actions.push(
                div()
                    .debug_selector(|| "notice-details-toggle".into())
                    .child(
                        Button::new(ElementId::NamedChild(
                            std::sync::Arc::new(id),
                            "toggle".into(),
                        ))
                        .small()
                        .quiet(cx)
                        .icon(if is_open {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronDown
                        })
                        .label(crate::i18n::t("Details"))
                        .on_click(move |_, _, cx| {
                            open.update(cx, |open, cx| {
                                *open = !*open;
                                cx.notify();
                            });
                        }),
                    )
                    .into_any_element(),
            );
        }
        let colors = palette(cx);
        let theme = cx.theme();
        let (tone, icon) = match self.kind {
            NoticeKind::Error => (Some(colors.error), IconName::CircleX),
            NoticeKind::Warning => (Some(colors.warning), IconName::TriangleAlert),
            NoticeKind::Info => (None, IconName::Info),
        };
        let (background, border, icon_color) = match tone {
            Some(tone) => (tone.opacity(0.10), tone.opacity(0.35), tone),
            None => (theme.secondary, theme.border, theme.muted_foreground),
        };
        let (foreground, muted, chip) = (theme.foreground, theme.muted_foreground, theme.secondary);
        let steps = self.path.len();
        let center = self.center_actions;
        let (inline_actions, row_actions) = if center {
            (Vec::new(), self.actions)
        } else {
            (self.actions, Vec::new())
        };
        let mono = theme.mono_font_family.clone();
        let text = h_flex()
            .w_full()
            .items_start()
            .gap_2p5()
            .child(
                div().flex_none().pt(px(1.)).child(
                    self.icon
                        .unwrap_or_else(|| Icon::new(icon))
                        .size_4()
                        .text_color(icon_color),
                ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1p5()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(foreground)
                            .child(self.title),
                    )
                    .when_some(self.body, |this, body| {
                        this.child(div().text_xs().text_color(muted).child(body))
                    })
                    .when_some(shown, |this, details| {
                        this.child(
                            div()
                                .debug_selector(|| "notice-details".into())
                                // A step below the body: a monospaced font looks larger.
                                .text_size(rems(0.6875))
                                .font_family(mono)
                                .text_color(muted)
                                .child(details),
                        )
                    })
                    .when(steps > 0, |this| {
                        this.child(h_flex().flex_wrap().items_center().gap_1().children(
                            self.path.into_iter().enumerate().flat_map(|(i, step)| {
                                let chip = div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_sm()
                                    .bg(chip)
                                    .text_xs()
                                    .text_color(foreground)
                                    .child(step)
                                    .into_any_element();
                                let arrow = (i + 1 < steps).then(|| {
                                    Icon::new(IconName::ChevronRight)
                                        .size_3()
                                        .text_color(muted)
                                        .into_any_element()
                                });
                                std::iter::once(chip).chain(arrow)
                            }),
                        ))
                    })
                    .when(!inline_actions.is_empty(), |this| {
                        this.child(
                            h_flex()
                                .flex_wrap()
                                .gap_2()
                                .pt_0p5()
                                .children(inline_actions),
                        )
                    }),
            );
        v_flex()
            .w_full()
            .gap_2p5()
            .px_3()
            .py_2p5()
            .rounded_md()
            .border_1()
            .border_color(border)
            .bg(background)
            .child(text)
            .when(!row_actions.is_empty(), |this| {
                this.child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .justify_center()
                        .gap_2()
                        .children(row_actions),
                )
            })
    }
}
