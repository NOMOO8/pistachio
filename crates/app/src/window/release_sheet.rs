//! The parts of the update and "What's new" cards: a header with the logo and a link to the
//! release notes, the changes by section, a footer bar, and its tinted green button.

use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::{self, ActiveTheme as _, Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use updates::notes::{Kind, Section};
use widgets::AppIcon;

/// The card's text size.
const TEXT: Pixels = px(13.);

/// The logo, the title and what it is about, and a link to the release notes at `page`, if any.
pub(super) fn header(
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    page: Option<String>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let palette = widgets::theme::palette(cx);
    h_flex()
        .px_5()
        .pt_5()
        .pb_1()
        .gap(px(14.))
        .items_center()
        .child(
            div()
                .flex_none()
                .size(px(44.))
                .rounded(px(11.))
                .bg(palette.accent.alpha(0.14))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::from(AppIcon::PiSerif)
                        .size_6()
                        .text_color(palette.accent_icon),
                ),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(17.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_size(TEXT)
                        .text_color(theme.muted_foreground)
                        .child(detail.into()),
                ),
        )
        .children(page.map(|page| {
            div()
                .id("release-notes")
                .debug_selector(|| "release-notes".into())
                .flex_none()
                .text_xs()
                .text_color(palette.info)
                .cursor_pointer()
                .hover(|style| style.underline())
                .child(widgets::i18n::t("Release notes ↗"))
                .on_click(move |_, _, cx| cx.open_url(&page))
        }))
}

/// The changes, section by section, in a list that scrolls past `max_height`.
pub(super) fn sections(
    id: &'static str,
    sections: &[Section],
    max_height: Pixels,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    let (foreground, muted, border) = (theme.foreground, theme.muted_foreground, theme.border);
    let palette = widgets::theme::palette(cx);
    let mut list = v_flex()
        .id(id)
        .max_h(max_height)
        .overflow_y_scroll()
        .px_5()
        .pb(px(14.))
        .text_size(TEXT);
    for (section_ix, section) in sections.iter().enumerate() {
        let (icon, color): (Icon, Hsla) = match section.kind {
            Kind::New => (AppIcon::Sparkles.into(), palette.success),
            Kind::Fixed => (AppIcon::Wrench.into(), palette.info),
            Kind::Changed => (IconName::RefreshCw.into(), palette.warning),
            Kind::Security => (AppIcon::ShieldCheck.into(), palette.git),
            Kind::Other(_) => (IconName::Info.into(), muted),
        };
        list = list.child(
            h_flex()
                .mt(px(14.))
                .mb_1()
                .gap(px(6.))
                .items_center()
                .child(icon.size(px(14.)).text_color(color))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(muted)
                        .child(section.label()),
                ),
        );
        for (ix, entry) in section.entries.iter().enumerate() {
            let text: SharedString = entry.text.clone().into();
            list = list.child(
                v_flex()
                    .py_2()
                    .when(ix > 0, |this| this.border_t_1().border_color(border))
                    .children(entry.title.clone().map(|title| {
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(foreground)
                            .child(title)
                    }))
                    .when(!text.is_empty(), |this| {
                        this.child(div().text_color(muted).child(
                            component::text::TextView::markdown(
                                SharedString::from(format!("release-entry-{section_ix}-{ix}")),
                                text,
                            ),
                        ))
                    }),
            );
        }
    }
    list
}

/// The bar along the card's bottom, a shade darker than the card.
pub(super) fn footer(cx: &App) -> Div {
    let theme = cx.theme();
    let shade = if theme.mode.is_dark() {
        theme.background.blend(black().opacity(0.08))
    } else {
        theme.muted
    };
    h_flex()
        .w_full()
        .px_5()
        .py_3()
        .gap_2()
        .items_center()
        .border_t_1()
        .border_color(theme.border)
        .bg(shade)
}

/// The card's main button: tinted green, with a green outline and label.
pub(super) fn tinted(button: Button, cx: &App) -> Button {
    let palette = widgets::theme::palette(cx);
    let (fill, text) = (palette.accent, palette.accent_icon);
    button
        .custom(
            ButtonCustomVariant::new(cx)
                .color(fill.alpha(0.15))
                .foreground(text)
                .hover(fill.alpha(0.22))
                .active(fill.alpha(0.3)),
        )
        .h(px(30.))
        .border_1()
        .border_color(text.alpha(0.45))
}
