//! An error in a chat: what went wrong in a few words, the server's own message, and the raw
//! text behind Details, with a button to copy it.

use super::*;

/// The block key of an error's details: no block of the item uses it.
const DETAILS: usize = usize::MAX - 1;

/// The most of the raw text shown; Copy copies all of it.
const LONGEST_RAW: usize = 4_000;

pub(super) fn render_error(item: ItemId, text: &str, cx: &RowContext<'_>) -> AnyElement {
    let error = transcript::error::describe(text);
    let key = BlockKey {
        item,
        block: DETAILS,
    };
    let more = error.says_more();
    let open = more && cx.chat.is_toggled(key);
    let theme = cx.app.theme();
    let quiet = ButtonCustomVariant::new(cx.app)
        .foreground(cx.muted)
        .hover(theme.secondary_hover)
        .active(theme.secondary_active);
    let details = more.then(|| {
        Button::new(element_id("error-details", key))
            .custom(quiet)
            .xsmall()
            .icon(chevron(open))
            .label(widgets::i18n::t("Details"))
            .on_click(toggle_handler(cx, key))
    });
    let raw = match error.raw.char_indices().nth(LONGEST_RAW) {
        Some((cut, _)) => format!("{}…", &error.raw[..cut]),
        None => error.raw.clone(),
    };
    h_flex()
        .w_full()
        .items_start()
        .gap_2()
        .text_sm()
        .child(
            div().mt(px(2.)).child(
                Icon::new(IconName::CircleX)
                    .small()
                    .text_color(cx.palette.error),
            ),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(cx.palette.error)
                        .child(error.title.clone()),
                )
                .children(
                    error
                        .message
                        .clone()
                        .map(|message| div().text_color(cx.foreground).child(message)),
                )
                .child(
                    h_flex().mt_1().ml(px(-6.)).gap_1().children(details).child(
                        CopyButton::new(element_id("error-copy", key), error.raw.clone())
                            .label(widgets::i18n::t("Copy"), cx.muted)
                            .tooltip(widgets::i18n::t("Copy the error")),
                    ),
                )
                .when(open, |this| {
                    this.child(
                        div()
                            .mt_1p5()
                            .px_2p5()
                            .py_2()
                            .rounded_md()
                            .bg(cx.palette.code_bg)
                            .border_1()
                            .border_color(cx.border)
                            .font_family(cx.mono.clone())
                            .text_xs()
                            .text_color(cx.muted)
                            .child(raw),
                    )
                }),
        )
        .into_any_element()
}
