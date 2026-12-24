//! How much of the model's context the tools take: the meter and its shades.

use super::catalog::{Offer, mode_id, thousands, tokens};
use super::*;

/// Each tool's color in the meter: shades of the accent, the largest the strongest; tools
/// offered only sometimes faint, and those switched off without color.
pub(super) fn shades(tools: &[(&Tool, Offer)], cx: &App) -> Vec<Hsla> {
    const STRENGTH: [f32; 6] = [1.0, 0.64, 0.42, 0.28, 0.2, 0.15];
    let accent = palette(cx).accent;
    let mut steady = 0;
    tools
        .iter()
        .map(|(_, offer)| {
            if offer.sometimes() {
                accent.opacity(0.12)
            } else if offer.off() {
                cx.theme().muted_foreground.opacity(0.35)
            } else {
                let color = accent.opacity(STRENGTH[steady.min(STRENGTH.len() - 1)]);
                steady += 1;
                color
            }
        })
        .collect()
}

/// How much of the model's context the tools take: a total, a bar split by tool and a legend.
/// Tools switched off are left out; chats' web search tools are counted apart.
pub(super) fn meter(mode: Mode, tools: &[(&Tool, Offer)], colors: &[Hsla], cx: &App) -> AnyElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let in_bar: Vec<(&Tool, Offer, Hsla)> = tools
        .iter()
        .zip(colors)
        .filter(|((_, offer), _)| !offer.off())
        .map(|((tool, offer), color)| (*tool, *offer, *color))
        .collect();
    let sum = |sometimes: bool| -> usize {
        in_bar
            .iter()
            .filter(|(_, offer, _)| offer.sometimes() == sometimes)
            .map(|(tool, ..)| tool.context_chars())
            .sum()
    };
    let (always, sometimes) = (sum(false), sum(true));
    let all = (always + sometimes).max(1);
    #[allow(clippy::cast_precision_loss)]
    let share = |chars: usize| chars as f32 / all as f32;
    let bar = h_flex()
        .w_full()
        .h(px(10.))
        .gap(px(2.))
        .rounded_full()
        .overflow_hidden()
        .bg(theme.border)
        .children(in_bar.iter().map(|(tool, _, color)| {
            div()
                .h_full()
                .w(relative(share(tool.context_chars())))
                .bg(*color)
        }));
    let legend = h_flex()
        .w_full()
        .flex_wrap()
        .gap_x_4()
        .gap_y_1()
        .children(in_bar.iter().map(|(tool, offer, color)| {
            h_flex()
                .gap_1p5()
                .text_xs()
                .child(dot(*color, *offer, cx))
                .child(
                    div()
                        .font_family(theme.mono_font_family.clone())
                        .text_color(theme.foreground)
                        .child(tool.name.clone()),
                )
                .child(div().text_color(muted).child(tokens(tool.context_chars())))
        }));
    let headline = h_flex()
        .items_baseline()
        .gap_2()
        .child(
            div()
                .text_2xl()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(widgets::i18n::tf("≈ {}", &[&tokens(always).as_str()])),
        )
        .child(
            div()
                .text_sm()
                .text_color(muted)
                .child(widgets::i18n::t("tokens with every message")),
        );
    let detail = if sometimes > 0 && mode == Mode::Chat {
        widgets::i18n::tf("≈ {} with web search on", &[&tokens(always + sometimes).as_str()])
    } else if sometimes > 0 {
        widgets::i18n::tf("≈ {} with the sandbox on", &[&tokens(always + sometimes).as_str()])
    } else {
        widgets::i18n::tf("{} characters", &[&thousands(always).as_str()])
    };
    v_flex()
        .w_full()
        .gap_3()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .bg(theme.muted.opacity(0.5))
        .debug_selector(move || format!("tools-meter-{}", mode_id(mode)))
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .items_end()
                .gap_3()
                .child(headline)
                .child(div().text_xs().text_color(muted).child(detail)),
        )
        .child(bar)
        .child(legend)
        .child(div().text_xs().text_color(muted).child(widgets::i18n::tf(
            "Counted from the text pi sends for each tool (description, parameters and \
             guidelines), at about {} characters a token.",
            &[&CHARS_PER_TOKEN.to_string().as_str()],
        )))
        .into_any_element()
}

/// A tool's color as a dot: outlined for one offered only sometimes (its color is faint), and
/// hollow for one switched off.
pub(super) fn dot(color: Hsla, offer: Offer, cx: &App) -> Div {
    let dot = div().flex_none().size(px(8.)).rounded_full();
    if offer.sometimes() {
        dot.bg(color)
            .border_1()
            .border_color(palette(cx).accent.opacity(0.6))
    } else if offer.off() {
        dot.border_1().border_color(color)
    } else {
        dot.bg(color)
    }
}
