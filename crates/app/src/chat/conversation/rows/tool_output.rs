//! What a tool call returned, as a box: a few lines of preview, all of its output, or a diff with
//! the colors of the file's language.

use super::*;

/// First lines of `output` plus a "+N lines" note.
pub(super) fn preview(output: &str) -> String {
    let lines: Vec<&str> = output.trim_end().lines().collect();
    let shown = lines
        .iter()
        .take(PREVIEW_LINES)
        .copied()
        .collect::<Vec<_>>()
        .join("\n");
    if lines.len() > PREVIEW_LINES {
        format!(
            "{shown}\n… +{} lines (ctrl+o to expand)",
            lines.len() - PREVIEW_LINES
        )
    } else {
        shown
    }
}

/// The highlighter language of the file a tool call works on, from its path argument.
pub(super) fn tool_language(tool: &ToolBlock) -> Option<&'static str> {
    let path = ["path", "file_path"]
        .iter()
        .find_map(|key| tool.args.get(*key).and_then(serde_json::Value::as_str))?;
    code_highlight::language_for_path(std::path::Path::new(path))
}

/// Syntax colors for each line of an edit's diff, from its rebuilt old and new text.
pub(super) fn diff_styles(
    language: &'static str,
    lines: &[tool::DiffLine],
    cx: &RowContext<'_>,
) -> Rc<Vec<LineStyles>> {
    let side = |kind: DiffKind| match kind {
        DiffKind::Added => Side::New,
        DiffKind::Removed => Side::Old,
        DiffKind::Context => Side::Both,
        DiffKind::Gap => Side::Neither,
    };
    let key = (
        "diff",
        language,
        lines
            .iter()
            .map(|line| (line.kind as u8, line.text.as_str()))
            .collect::<Vec<_>>(),
    );
    cx.chat
        .highlights
        .borrow_mut()
        .get_or_insert(&cx.highlight, key, |theme| {
            code_highlight::highlight_diff(
                language,
                lines
                    .iter()
                    .map(|line| (side(line.kind), line.text.as_str())),
                theme,
            )
        })
}

/// Syntax colors for each line of a file the agent read.
pub(super) fn file_styles(
    language: &'static str,
    text: &str,
    cx: &RowContext<'_>,
) -> Rc<Vec<LineStyles>> {
    cx.chat.highlights.borrow_mut().get_or_insert(
        &cx.highlight,
        ("file", language, text),
        |theme| code_highlight::highlight_lines(language, text, theme),
    )
}

pub(super) fn plural(count: usize, noun: &str) -> String {
    let noun = widgets::i18n::t(&(noun));
    if count == 1 {
        widgets::i18n::tf("1 {}", &[&noun])
    } else {
        widgets::i18n::tf("{} {}s", &[&count.to_string(), &noun])
    }
}

/// Tool or shell output in a scrolling box, with syntax colors for a file that was read
/// and find highlights. It shows [`search::shown_output`], the text find searches.
pub(super) fn output_box(
    id: impl Into<ElementId>,
    output: &str,
    styles: Option<Rc<Vec<LineStyles>>>,
    key: BlockKey,
    cx: &RowContext<'_>,
) -> AnyElement {
    let shown = search::shown_output(output);
    let total = output.trim_end().lines().count();
    let syntax = styles
        .map_or_default(|styles| code_highlight::join_lines(&styles, output, MAX_OUTPUT_LINES));
    let find = cx.chat.find_highlights(key, Field::Output, cx.app);
    let highlights = code_highlight::overlay(&syntax, &find);
    let mut text = shown.into_owned();
    if total > MAX_OUTPUT_LINES {
        let _ = write!(text, "\n… {} more lines", total - MAX_OUTPUT_LINES);
    }
    // With the current find match inside, the box shows everything so the match is visible.
    let full = cx.chat.find_current_in(key);
    div()
        .id(id)
        .w_full()
        .when(!full, |this| this.max_h(px(320.)).overflow_y_scroll())
        .p_2()
        .rounded_md()
        .bg(cx.palette.code_bg)
        .border_1()
        .border_color(cx.border)
        .font_family(cx.mono.clone())
        .text_xs()
        .text_color(cx.foreground)
        .child(StyledText::new(text).with_highlights(highlights))
        .into_any_element()
}

pub(super) fn diff_box(
    id: impl Into<ElementId>,
    lines: &[tool::DiffLine],
    styles: Option<Rc<Vec<LineStyles>>>,
    key: BlockKey,
    cx: &RowContext<'_>,
) -> AnyElement {
    let full = cx.chat.find_current_in(key);
    let gutter = lines
        .iter()
        .filter_map(|line| line.line_number)
        .max()
        .unwrap_or(0)
        .to_string()
        .len();
    let rows = lines
        .iter()
        .enumerate()
        .take(MAX_OUTPUT_LINES)
        .map(|(ix, line)| {
            let syntax = styles
                .as_ref()
                .and_then(|styles| styles.get(ix))
                .map_or_default(Vec::as_slice);
            let find = cx.chat.find_highlights(key, Field::DiffLine(ix), cx.app);
            let line_styles = (!syntax.is_empty() || !find.is_empty())
                .then(|| code_highlight::overlay(syntax, &find));
            let (sign, fg, bg) = match line.kind {
                DiffKind::Added => ("+", cx.palette.added, Some(cx.palette.added_bg)),
                DiffKind::Removed => ("-", cx.palette.removed, Some(cx.palette.removed_bg)),
                DiffKind::Context => (" ", cx.foreground, None),
                DiffKind::Gap => ("", cx.palette.subtle, None),
            };
            let number = line.line_number.map_or_else(String::new, |n| n.to_string());
            h_flex()
                .w_full()
                .px_2()
                .when_some(bg, |this, bg| this.bg(bg))
                .child(
                    div()
                        .w(px(8.
                            * f32::from(u16::try_from(gutter).unwrap_or(u16::MAX))
                            + 8.))
                        .flex_none()
                        .text_color(cx.palette.subtle)
                        .child(format!("{number:>gutter$}")),
                )
                .child(div().w(px(14.)).flex_none().text_color(fg).child(sign))
                .child(match line_styles {
                    // Code colors on top of the added/removed background; the sign keeps
                    // the red/green.
                    Some(line_styles) if line.kind != DiffKind::Gap => div()
                        .flex_1()
                        .min_w_0()
                        .text_color(cx.foreground)
                        .child(StyledText::new(line.text.clone()).with_highlights(line_styles)),
                    _ => div().flex_1().min_w_0().text_color(fg).child(
                        if line.kind == DiffKind::Gap {
                            "⋯".to_owned()
                        } else {
                            line.text.clone()
                        },
                    ),
                })
        });
    div()
        .id(id)
        .w_full()
        .when(!full, |this| this.max_h(px(360.)).overflow_y_scroll())
        .py_1()
        .rounded_md()
        .bg(cx.palette.code_bg)
        .border_1()
        .border_color(cx.border)
        .font_family(cx.mono.clone())
        .text_xs()
        .children(rows)
        .into_any_element()
}
