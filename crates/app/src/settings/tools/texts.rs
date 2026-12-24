//! The texts the model reads about a tool, and the editor for Pistachio's own.

use super::catalog::{Listing, mode_id, tool_catalog};
use super::*;

/// A button inside the quote of what the model is told: transparent, with a hover tint of the
/// text color, which shows on the quote's fill (the theme's own hover nearly matches it).
trait OnQuote {
    fn on_quote(self, cx: &App) -> Self;
}

impl OnQuote for Button {
    fn on_quote(self, cx: &App) -> Self {
        let theme = cx.theme();
        self.custom(
            ButtonCustomVariant::new(cx)
                .color(transparent_black())
                .foreground(theme.foreground)
                .hover(theme.foreground.opacity(0.1))
                .active(theme.foreground.opacity(0.16)),
        )
    }
}

/// The frame of what the model is told: a quote, set off by the accent at its left.
fn quote(cx: &App) -> Div {
    let theme = cx.theme();
    v_flex()
        .mt_1p5()
        .w_full()
        .px_3()
        .py_2p5()
        .rounded_md()
        .border_l_2()
        .border_color(palette(cx).accent.opacity(0.7))
        .bg(theme.muted)
}

fn quote_label(text: &'static str, first: bool, cx: &App) -> Div {
    div()
        .when(!first, |this| this.pt_2())
        .pb_0p5()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

/// A line of what the model is told: monospace, small, word for word.
fn quoted(content: String, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .w_full()
        .font_family(theme.mono_font_family.clone())
        .text_xs()
        .line_height(relative(1.55))
        .text_color(theme.foreground.opacity(0.88))
        .whitespace_normal()
        .child(content)
}

/// A parameter as the model reads it: name, type, whether required, and its description.
fn parameter_line(parameter: &pi_config::tools::Parameter) -> String {
    let mut head = parameter.name.clone();
    if !parameter.kind.is_empty() {
        head = format!("{head}: {}", parameter.kind);
    }
    if parameter.required {
        head.push_str(" (required)");
    }
    if parameter.description.is_empty() {
        head
    } else {
        format!("{head} — {}", parameter.description)
    }
}

/// Exactly what the model is told about `tool`, word for word: its description, the guidelines
/// added to the system prompt, and its parameters. With `edit_in` (one of Pistachio's tools,
/// in that mode) an Edit button opens it in fields.
pub(super) fn model_text(tool: &Tool, edit_in: Option<Mode>, cx: &App) -> AnyElement {
    let edit = edit_in.map(|mode| {
        let name = tool.name.clone();
        Button::new(SharedString::from(format!(
            "tool-edit-{}-{}",
            mode_id(mode),
            tool.name
        )))
        .icon(Icon::from(AppIcon::Pencil))
        .label(widgets::i18n::t("Edit"))
        .xsmall()
        .on_quote(cx)
        .accessibility_label(format!("Edit what the model reads about {}", tool.name))
        .on_click(move |_, window, cx| {
            let name = name.clone();
            tool_catalog(cx).update(cx, |catalog, cx| {
                let tool = [&catalog.chat, &catalog.code]
                    .into_iter()
                    .find_map(|listing| match listing {
                        Listing::Listed(tools) => tools.iter().find(|tool| tool.name == name),
                        _ => None,
                    })
                    .cloned();
                if let Some(tool) = tool {
                    catalog.start_editing(&tool, window, cx);
                }
            });
        })
    });
    quote(cx)
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .items_start()
                .child(quote_label("Description", true, cx))
                .children(edit),
        )
        .child(quoted(tool.description.clone(), cx))
        .when(!tool.guidelines.is_empty(), |this| {
            this.child(quote_label("Guidelines in the system prompt", false, cx))
                .children(
                    tool.guidelines
                        .iter()
                        .map(|line| quoted(format!("- {line}"), cx)),
                )
        })
        .when(!tool.parameters.is_empty(), |this| {
            this.child(quote_label("Parameters", false, cx)).children(
                tool.parameters
                    .iter()
                    .map(|parameter| quoted(parameter_line(parameter), cx)),
            )
        })
        .into_any_element()
}

/// [`model_text`] for one of Pistachio's tools: the description and guidelines in fields to
/// edit (saved as typed), the parameters as they are, and a way back to the tool's own text.
pub(super) fn editable_text(
    mode: Mode,
    tool: &Tool,
    edit: Edit,
    changed: bool,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let field = |state: &Entity<TextareaState>| {
        div()
            .w_full()
            .font_family(theme.mono_font_family.clone())
            .text_xs()
            .child(Textarea::new(state).small().text_xs())
    };
    let name = tool.name.clone();
    let reset = Button::new(SharedString::from(format!("tool-reset-{}", tool.name)))
        .label(widgets::i18n::t("Use the original text"))
        .xsmall()
        .on_quote(cx)
        .disabled(!changed)
        .on_click(move |_, _, cx| {
            let name = name.clone();
            tool_catalog(cx).update(cx, |catalog, cx| catalog.reset(mode, &name, cx));
        });
    let done = {
        let name = tool.name.clone();
        Button::new(SharedString::from(format!("tool-done-{}", tool.name)))
            .label(widgets::i18n::t("Done"))
            .xsmall()
            .on_quote(cx)
            .border_1()
            .border_color(cx.theme().border)
            .on_click(move |_, _, cx| {
                let name = name.clone();
                tool_catalog(cx).update(cx, |catalog, cx| catalog.stop_editing(&name, cx));
            })
    };
    quote(cx)
        .gap_0p5()
        .child(quote_label("Description", true, cx))
        .child(field(&edit.description))
        .child(quote_label(
            "Guidelines in the system prompt, one per line",
            false,
            cx,
        ))
        .child(field(&edit.guidelines))
        .when(!tool.parameters.is_empty(), |this| {
            this.child(quote_label("Parameters", false, cx)).children(
                tool.parameters
                    .iter()
                    .map(|parameter| quoted(parameter_line(parameter), cx)),
            )
        })
        .child(
            h_flex()
                .w_full()
                .pt_2()
                .justify_between()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(widgets::i18n::t(
                            "Saved as you type; used by conversations started afterwards.",
                        )),
                )
                .child(h_flex().gap_1().child(reset).child(done)),
        )
        .into_any_element()
}
