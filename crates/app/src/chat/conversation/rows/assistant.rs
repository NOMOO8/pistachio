//! The model's own text in a turn: its prose, rendered as markdown.

use super::tools::{output_limit_note, render_tool};
use super::working::{render_thinking, render_working_text};
use super::*;

pub(super) fn render_assistant(
    item: &TranscriptItem,
    assistant: &AssistantItem,
    cx: &RowContext<'_>,
) -> AnyElement {
    // A row of only activity is put on the rail as a whole (see `render_row`); a row that
    // mixes text and steps puts each run of steps on its own rail here.
    let rail_here = !is_activity(item);
    let mut column = v_flex().w_full().gap_3();
    let mut run: Vec<AnyElement> = Vec::new();
    let flush = |column: Div, run: &mut Vec<AnyElement>| {
        if run.is_empty() {
            return column;
        }
        let steps = std::mem::take(run);
        if rail_here {
            column.child(rail(v_flex().w_full().gap_3().children(steps), cx))
        } else {
            column.children(steps)
        }
    };
    for (index, block) in assistant.blocks.iter().enumerate() {
        let key = BlockKey {
            item: item.id,
            block: index,
        };
        match &block.kind {
            BlockKind::Thinking(thinking) => run.push(render_thinking(key, thinking, cx)),
            BlockKind::Tool(tool) => run.push(render_tool(key, tool, cx)),
            // Work on the way to the answer, not the answer.
            BlockKind::Text(text) if !assistant.standing.is_shown() => {
                if !text.text.trim().is_empty() {
                    run.push(render_working_text(key, text, assistant, cx));
                }
            }
            BlockKind::Text(text) => {
                column = flush(column, &mut run);
                if assistant.standing == Standing::Unchecked && !text.text.trim().is_empty() {
                    column = column.child(
                        h_flex()
                            .gap_1p5()
                            .text_size(ACTIVITY_TEXT)
                            .text_color(cx.palette.warning)
                            .child(Icon::new(IconName::TriangleAlert).small())
                            .child(widgets::i18n::t("Not checked")),
                    );
                }
                column = column.child(match cx.chat.markdown(key) {
                    Some(state) => div()
                        .w_full()
                        .text_color(cx.foreground)
                        .child(markdown_view(state))
                        .into_any_element(),
                    None => div().child(text.text.clone()).into_any_element(),
                });
            }
        }
    }
    column = flush(column, &mut run);
    if assistant.stop_reason == pi_rpc::protocol::StopReason::Length {
        column = column.child(output_limit_note(&assistant.model, cx));
    }
    if let Some(error) = &assistant.error
        && assistant.stop_reason != pi_rpc::protocol::StopReason::Aborted
    {
        column = column.child(render_error(item.id, error, cx));
    }
    column.into_any_element()
}
