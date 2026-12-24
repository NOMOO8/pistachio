//! A folder's own pi files: the saved trust decisions.

use super::*;

/// The saved trust decisions, each with Remove.
pub(super) fn trusted(cx: &mut App) -> AnyElement {
    let (rows, error) = read(cx, |s| (s.trusted.clone(), s.error.clone()));
    let theme = cx.theme();
    let warning = palette(cx).warning;
    let list = rows
        .into_iter()
        .enumerate()
        .map(|(index, (folder, trusted))| {
            let forget = folder.clone();
            h_flex()
                .w_full()
                .gap_2()
                .py_0p5()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_family(theme.mono_font_family.clone())
                        .child(tilde(Path::new(&folder))),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(if trusted {
                    widgets::i18n::t("Trusted")
                } else {
                    widgets::i18n::t("Not trusted")
                }),
                )
                .child(
                    Button::new(SharedString::from(format!("trust-forget-{index}")))
                        .label(widgets::i18n::t("Remove"))
                        .accessibility_label(format!("Remove the decision for {folder}"))
                        .xsmall()
                        .ghost()
                        .on_click(move |_, _, cx| {
                            let folder = forget.clone();
                            security(cx).update(cx, |s, cx| s.forget_trust(&folder, cx));
                        }),
                )
        });
    let list: Vec<_> = list.collect();
    v_flex()
        .w_full()
        .gap_1()
        .py_1()
        .debug_selector(|| "trust-decisions".into())
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .child(widgets::i18n::t("Decisions")),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(widgets::i18n::t(
                "Saved in pi's trust.json; a decision covers the folder's subfolders.",
            )),
        )
        .when(list.is_empty(), |this| {
            this.child(
                div()
                    .text_xs()
                    .italic()
                    .text_color(theme.muted_foreground)
                    .child(widgets::i18n::t("None yet.")),
            )
        })
        .children(list)
        .when_some(error, |this, error| {
            this.child(div().text_xs().text_color(warning).child(error))
        })
        .into_any_element()
}
