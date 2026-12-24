//! The card that offers to replace models a better one took the place of (see
//! [`replacements`]), after the "What's new" card.

mod replacements;

use std::rc::Rc;

use gpui_kit::component::Disableable as _;

pub use replacements::init;
pub(super) use replacements::{Replacement, closed, to_ask};

use self::replacements::Kind;
use super::update_prompt::Prompt;
use super::*;
use crate::ui::download::{offline_aware, size_label, transfer};

impl MainWindow {
    /// When a model that is here has a better one in its place and nothing else is shown: offers
    /// to replace it.
    pub(super) fn show_replacements_if_any(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.update_prompt.is_some() {
            return;
        }
        let models = to_ask(cx);
        if !models.is_empty() {
            self.show_prompt(Prompt::Replace { models }, window, cx);
        }
    }

    /// A download went on or ended: redraws the card, or closes it once all are replaced.
    pub(super) fn replacements_changed(&mut self, cx: &mut Context<Self>) {
        let Some(Prompt::Replace { models }) = &self.update_prompt else {
            return;
        };
        if models.iter().any(|model| model.is_due(cx)) {
            cx.notify();
        } else {
            self.dismiss_update_prompt(cx);
        }
    }
}

/// A row for each model still to replace, with its button or its download.
pub(super) fn render(models: &[&'static Replacement], cx: &mut Context<MainWindow>) -> AnyElement {
    crate::app::online::refresh(cx);
    let border = cx.theme().border;
    let due: Vec<_> = models.iter().filter(|model| model.is_due(cx)).collect();
    let downloading = due.iter().any(|model| model.progress(cx).is_some());
    let rows = due.iter().enumerate().map(|(ix, model)| {
        row(model, cx)
            .py_3()
            .when(ix > 0, |this| this.border_t_1().border_color(border))
    });
    let rows: Vec<_> = rows.collect();
    v_flex()
        .child(release_sheet::header(
            widgets::i18n::t("Better models are available"),
            widgets::i18n::t("Each old model is deleted once its new one is ready"),
            None,
            cx,
        ))
        .child(v_flex().px_5().py(px(6.)).text_size(px(13.)).children(rows))
        .child(
            release_sheet::footer(cx).justify_end().child(
                Button::new("replace-models-close")
                    .quiet(cx)
                    .label(if downloading {
                        widgets::i18n::t("Continue in background")
                    } else {
                        widgets::i18n::t("Not now")
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.dismiss_update_prompt(cx))),
            ),
        )
        .into_any_element()
}

fn row(model: &'static Replacement, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    let icon: component::Icon = match model.kind {
        Kind::Speech => IconName::Mic.into(),
        Kind::Image => AppIcon::Image.into(),
    };
    let row = h_flex().w_full().gap_3().items_center().child(
        icon.size(px(17.))
            .flex_none()
            .text_color(widgets::theme::palette(cx).accent_icon),
    );
    if let Some((done, total)) = model.progress(cx) {
        return row.child(div().flex_1().min_w_0().child(transfer(
            &format!("replace-{}", model.new),
            widgets::i18n::tf("Downloading {}", &[&model.new_name()]),
            done,
            total,
            Some(Rc::new(|_, cx| model.cancel(cx))),
            cx,
        )));
    }
    row.child(
        v_flex()
            .flex_1()
            .min_w_0()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .child(model.old_name())
                    .child(div().text_color(muted).child("→"))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(model.new_name()),
                    ),
            )
            .child(div().text_xs().text_color(muted).child(widgets::i18n::t(&(model.why)))),
    )
    .child(
        release_sheet::tinted(
            offline_aware(
                Button::new(SharedString::from(format!("replace-{}", model.old)))
                    .label(widgets::i18n::tf(
                        "Replace · {}",
                        &[&size_label(model.size(cx))],
                    )),
                cx,
            ),
            cx,
        )
        .flex_none()
        .px(px(12.))
        .disabled(!model.can_start(cx))
        .on_click(|_, window, cx| {
            crate::app::online::when_online(window, cx, |_, cx| model.start(cx));
        }),
    )
}
