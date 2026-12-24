//! Rendering of transcript rows: user prompts, assistant blocks (thinking, text,
//! tool calls), notices, and per-turn "Worked for" summaries.

mod actions;
mod assistant;
mod error;
mod tool_output;
mod tools;
mod working;

use std::fmt::Write as _;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use transcript::explore::{Group, RowRole};
use transcript::search::Field;
use transcript::tool::{self, DiffKind, PathContext, ToolKind};
use transcript::{
    AssistantItem, BashItem, BashStatus, BlockKind, CheckItem, ItemId, ItemKind, NestedEntry,
    NoticeKind, RunStatus, Standing, StepItem, TextBlock, ThinkingBlock, ToolBlock, ToolStatus,
    TranscriptItem, UserItem, WakeItem, format_duration,
};

use super::{files, images};
use crate::app::config::AppConfig;
use crate::chat::{BlockKey, CONTENT_MAX_WIDTH, ChatView, markdown_view};
use crate::pi::session::{AfterFork, PiSession};
use crate::ui::code_highlight::{self, LineStyles, Side};
use widgets::theme::{Palette, palette};
use widgets::{AppIcon, CopyButton, QuietButton as _};

pub(crate) use actions::turn_end;
use actions::{turn_actions, turn_check, user_actions};
use assistant::render_assistant;
use error::render_error;
use tool_output::output_box;
use tools::render_group;
use working::{render_step, render_working, working_style};

/// Text size of tool calls, thinking and "Explored" rows: a step below the model's prose,
/// so its answers read as the main voice.
const ACTIVITY_TEXT: Rems = rems(0.8125);
/// How far a run of activity sits right of its rail line.
const RAIL_INDENT: Pixels = px(14.);
/// Extra space where the model's text meets a run of activity (rows inside a run sit
/// close together).
const SECTION_GAP: Pixels = px(8.);

/// Collapsed tool output shows at most this many lines.
const PREVIEW_LINES: usize = 3;
/// Expanded tool output is capped to keep rows cheap (at `search::MAX_OUTPUT_LINES`, which is
/// what find searches); the rest is summarized.
use transcript::search::{self, MAX_OUTPUT_LINES};

/// Everything a row needs besides the item itself.
struct RowContext<'a> {
    chat: &'a ChatView,
    items: &'a [TranscriptItem],
    session: Entity<PiSession>,
    /// Nothing is in flight, so the conversation can be branched.
    idle: bool,
    weak: WeakEntity<ChatView>,
    row: usize,
    palette: Palette,
    paths: PathContext<'a>,
    foreground: Hsla,
    muted: Hsla,
    border: Hsla,
    mono: SharedString,
    /// Syntax colors (the user's Code colors) for edits and files shown in tool rows.
    highlight: Arc<HighlightTheme>,
    app: &'a App,
}

pub fn render_row(
    weak: &WeakEntity<ChatView>,
    row: usize,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Some(chat) = weak.upgrade() else {
        return div().into_any_element();
    };
    let chat = chat.read(cx);
    let session = chat.session.read(cx);
    let config = cx.global::<AppConfig>();
    let theme = cx.theme();
    let items = session.transcript().items();
    let context = RowContext {
        chat,
        items,
        session: chat.session.clone(),
        idle: !session.is_busy(),
        weak: weak.clone(),
        row,
        palette: palette(cx),
        paths: PathContext {
            cwd: Some(session.cwd()),
            home: config.home.as_deref(),
        },
        foreground: theme.foreground,
        muted: theme.muted_foreground,
        border: theme.border,
        mono: theme.mono_font_family.clone(),
        highlight: theme.highlight_theme.clone(),
        app: cx,
    };

    let folded = chat.folded_rows();
    let content = match (items.get(row), chat.role(row)) {
        // A side chat's history, folded into one card on its first row.
        (Some(_), _) if row == 0 && folded > 0 => render_inherited(&items[..folded], &context),
        (Some(_), _) if row < folded => return div().into_any_element(),
        // Folded into the "Explored" group of an earlier row.
        (Some(_), Some(RowRole::Hidden)) => return div().into_any_element(),
        // On the row that ends its turn.
        (Some(item), _)
            if matches!(item.kind, ItemKind::Check(_)) && turn_end(items, row).is_some() =>
        {
            return div().into_any_element();
        }
        (Some(_), Some(RowRole::Group(group))) => render_group(group, &context),
        (Some(item), _) if row == 0 && chat.inherited_rows() > 0 => v_flex()
            .w_full()
            .gap_3()
            .child(render_fold_bar(&context))
            .child(render_item(item, &context, theme.muted, cx))
            .into_any_element(),
        (Some(item), _) => render_item(item, &context, theme.muted, cx),
        (None, _) => render_working(&session.working_status(), session.web_progress(), &context),
    };
    // Rows of only activity (and "Explored" groups) sit on one continuous rail; text gets more
    // room where it meets them.
    let activity = |row: usize| match (items.get(row), chat.role(row)) {
        (Some(_), Some(RowRole::Group(_))) => true,
        (Some(item), _) => is_activity(item),
        (None, _) => false,
    };
    let on_rail = activity(row);
    // The row above that shows something (folded rows render nothing).
    let previous = (0..row)
        .rev()
        .find(|ix| !matches!(chat.role(*ix), Some(RowRole::Hidden)) && (*ix == 0 || *ix >= folded));
    let section_change = previous.is_some_and(|previous| {
        activity(previous) != on_rail
            && matches!(
                items.get(previous).map(|item| &item.kind),
                Some(ItemKind::Assistant(_) | ItemKind::Step(_))
            )
    });
    // Tight spacing inside a turn, more air around prompts and turn ends.
    let is_user = matches!(
        items.get(row).map(|item| &item.kind),
        Some(ItemKind::User(_))
    );
    let after_summary = row > 0
        && matches!(
            items.get(row - 1).map(|item| &item.kind),
            Some(ItemKind::TurnSummary(_))
        );
    let (top, bottom) = match (row, is_user) {
        (0, _) => (px(24.), px(8.)),
        (_, true) if after_summary => (px(20.), px(8.)),
        (_, true) => (px(12.), px(8.)),
        _ => (px(6.), px(6.)),
    };

    // Each row reports the pointer to the chat, so a turn's hover actions (on its "Worked
    // for" row) show while the pointer is anywhere in its answer: rows are separate list
    // items, which a GPUI hover group cannot span. The row is keyed by its item, so a
    // replaced transcript starts with fresh hover state. Rows sit flush (their spacing is
    // padding inside this element), so moving between rows of a turn never leaves it.
    let hover_id = items.get(row).map_or(u64::MAX, |item| item.id.0);
    let hover_chat = weak.clone();
    h_flex()
        .id(("transcript-row", hover_id))
        .on_hover(move |hovered, _, cx| {
            let _ = hover_chat.update(cx, |chat, cx| chat.set_row_hovered(row, *hovered, cx));
        })
        .w_full()
        .justify_center()
        .px_4()
        .child(
            div()
                .w_full()
                .max_w(CONTENT_MAX_WIDTH)
                .when(section_change, |this| this.mt(SECTION_GAP))
                .pt(top)
                .pb(bottom)
                // The rail's line spans the row's padding, so consecutive rows join up.
                .when(on_rail, |this| {
                    this.pl(RAIL_INDENT)
                        .border_l_1()
                        .border_color(context.palette.subtle.opacity(0.35))
                })
                .child(content),
        )
        .into_any_element()
}

/// A side chat's history from its conversation, folded: its first prompt, how much there is,
/// and a click to show it all.
fn render_inherited(items: &[TranscriptItem], cx: &RowContext<'_>) -> AnyElement {
    let mut prompts = items.iter().filter_map(|item| match &item.kind {
        ItemKind::User(user) => Some(user),
        _ => None,
    });
    let first = prompts
        .next()
        .and_then(|user| user.title())
        .map_or_else(|| widgets::i18n::t("The conversation"), str::to_owned);
    let more = prompts.count();
    let replies = items
        .iter()
        .filter(|item| matches!(item.kind, ItemKind::Assistant(_)))
        .count();
    let mut summary = if replies == 1 {
        widgets::i18n::tf("{} reply", &[&replies.to_string()])
    } else {
        widgets::i18n::tf("{} replies", &[&replies.to_string()])
    };
    if more > 0 {
        summary = if more == 1 {
            widgets::i18n::tf("{} more prompt · {}", &[&more.to_string(), &summary])
        } else {
            widgets::i18n::tf("{} more prompts · {}", &[&more.to_string(), &summary])
        };
    }
    let theme = cx.app.theme();
    let (hover, muted, foreground, accent) = (
        theme.secondary_hover,
        cx.muted,
        cx.foreground,
        cx.palette.accent,
    );
    let weak = cx.weak.clone();
    v_flex()
        .id("side-chat-history")
        .role(Role::Button)
        .aria_label(format!(
            "Show the conversation this side chat continues: {first}"
        ))
        .w_full()
        .gap_1()
        .px_3()
        .py_2p5()
        .rounded_lg()
        .border_1()
        .border_color(cx.border)
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .on_click(move |_, _, cx| {
            let _ = weak.update(cx, |chat, cx| chat.toggle_inherited(cx));
        })
        .child(
            h_flex()
                .gap_1p5()
                .text_xs()
                .text_color(muted)
                .child(Icon::from(AppIcon::GitBranch).xsmall().text_color(accent))
                .child(widgets::i18n::t("Continues the conversation")),
        )
        .child(
            div()
                .text_sm()
                .text_color(foreground)
                .truncate()
                .child(first),
        )
        .child(
            h_flex()
                .gap_1()
                .text_xs()
                .text_color(muted)
                .child(SharedString::from(summary))
                .child(widgets::i18n::t("· Show"))
                .child(Icon::new(IconName::ChevronDown).xsmall()),
        )
        .into_any_element()
}

/// Above a side chat's history once it is shown: folds it again.
fn render_fold_bar(cx: &RowContext<'_>) -> AnyElement {
    let weak = cx.weak.clone();
    let (hover, muted) = (cx.app.theme().foreground, cx.muted);
    h_flex()
        .id("side-chat-history-fold")
        .role(Role::Button)
        .gap_1()
        .text_xs()
        .text_color(muted)
        .cursor_pointer()
        .hover(move |style| style.text_color(hover))
        .on_click(move |_, _, cx| {
            let _ = weak.update(cx, |chat, cx| chat.toggle_inherited(cx));
        })
        .child(Icon::new(IconName::ChevronUp).xsmall())
        .child(widgets::i18n::t(
            "Hide the conversation this side chat continues",
        ))
        .into_any_element()
}

fn render_item(item: &TranscriptItem, cx: &RowContext<'_>, bubble: Hsla, app: &App) -> AnyElement {
    match &item.kind {
        ItemKind::User(user) => v_flex()
            .w_full()
            .items_end()
            .gap_1()
            .group("user-message")
            // Attached files and pictures, above the bubble; pictures open in the viewer.
            .when(!user.files.is_empty() || !user.images.is_empty(), |this| {
                this.child(
                    h_flex()
                        .max_w(relative(0.85))
                        .flex_wrap()
                        .justify_end()
                        .items_end()
                        .gap_1()
                        .children(files::pages(item.id.0, &user.files, app))
                        .children(images::thumbnails(
                            ("prompt-images", item.id.0),
                            &user.images,
                            images::PROMPT_THUMBNAILS,
                            size(px(72.), px(54.)),
                            true,
                            app,
                        )),
                )
            })
            // Only files or pictures: there is nothing to say below them.
            .when(
                !user.typed().is_empty() || (user.files.is_empty() && user.images.is_empty()),
                |this| {
                    this.child(
                        v_flex()
                            .min_w_0()
                            .max_w(relative(0.85))
                            .px_4()
                            .py_2p5()
                            .rounded_xl()
                            .bg(bubble)
                            .text_color(cx.foreground)
                            .gap_1()
                            .child(
                                match cx.chat.markdown(BlockKey {
                                    item: item.id,
                                    block: 0,
                                }) {
                                    Some(state) => markdown_view(state).into_any_element(),
                                    None => div().child(user.typed().to_owned()).into_any_element(),
                                },
                            ),
                    )
                },
            )
            .child(user_actions(item.id.0, user, cx, app))
            .into_any_element(),
        ItemKind::Assistant(assistant) => render_assistant(item, assistant, cx),
        ItemKind::Step(step) => render_step(item.id, step, cx),
        ItemKind::Check(check) => h_flex()
            .child(super::report::symbol(item.id.0, check, app))
            .into_any_element(),
        ItemKind::Bash(bash) => render_bash(item.id, bash, cx),
        ItemKind::Wake(wake) => render_wake(wake, cx),
        ItemKind::Notice(notice) if notice.kind == NoticeKind::Error => {
            render_error(item.id, &notice.text, cx)
        }
        ItemKind::Notice(notice) => {
            let (icon, color): (Icon, Hsla) = match notice.kind {
                NoticeKind::Error => (IconName::CircleX.into(), cx.palette.error),
                NoticeKind::Warning => (IconName::TriangleAlert.into(), cx.palette.warning),
                NoticeKind::Compaction => (IconName::Info.into(), cx.muted),
                NoticeKind::BranchSummary => (AppIcon::GitBranch.into(), cx.muted),
                NoticeKind::Info => (IconName::Info.into(), cx.muted),
            };
            h_flex()
                .items_start()
                .gap_2()
                .text_sm()
                .text_color(color)
                .child(div().mt(px(2.)).child(icon.small()))
                .child(div().flex_1().min_w_0().child(notice.text.clone()))
                .into_any_element()
        }
        ItemKind::TurnSummary(summary) => {
            let label = if summary.aborted {
                widgets::i18n::tf(
                    "Interrupted after {}",
                    &[&format_duration(summary.duration)],
                )
            } else {
                widgets::i18n::tf("Worked for {}", &[&format_duration(summary.duration)])
            };
            h_flex()
                .w_full()
                .justify_between()
                .group("turn-end")
                .child(
                    h_flex()
                        .gap_1p5()
                        .text_xs()
                        .text_color(cx.palette.subtle)
                        .child(widgets::spinner::resting_pi(px(11.), cx.palette.accent))
                        .child(label)
                        .children(
                            turn_check(cx.items, cx.row)
                                .map(|check| super::report::symbol(item.id.0, check, app)),
                        ),
                )
                .child(turn_actions(item.id.0, cx, app))
                .into_any_element()
        }
    }
}

/// A watcher of the `monitor` tool woke the agent: a line across the chat that says what woke
/// it, then the output that did.
fn render_wake(wake: &WakeItem, cx: &RowContext<'_>) -> AnyElement {
    let rule = || div().flex_1().min_w(px(16.)).h(px(1.)).bg(cx.border);
    v_flex()
        .w_full()
        .gap_1p5()
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .text_xs()
                .text_color(cx.palette.warning)
                .child(rule())
                .child(
                    h_flex()
                        .flex_none()
                        .max_w(relative(0.85))
                        .gap_1()
                        .child(Icon::from(AppIcon::Zap).xsmall())
                        .child(div().min_w_0().truncate().child(wake.title.clone())),
                )
                .child(rule()),
        )
        .when(!wake.lines.is_empty(), |this| {
            this.child(
                v_flex()
                    .w_full()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.border)
                    .font_family(cx.mono.clone())
                    .text_xs()
                    .text_color(cx.muted)
                    .children(
                        wake.lines
                            .iter()
                            .map(|line| div().min_w_0().truncate().child(line.clone())),
                    ),
            )
        })
        .into_any_element()
}

/// A shell command the user ran: the command, its output, and while it runs how long it has
/// been running.
fn render_bash(id: ItemId, bash: &BashItem, cx: &RowContext<'_>) -> AnyElement {
    let error = cx.palette.error;
    let ended = match bash.status {
        BashStatus::Running { .. }
        | BashStatus::Done {
            exit_code: None | Some(0),
        } => None,
        BashStatus::Done {
            exit_code: Some(code),
        } => Some((error, format!("exit {code}"))),
        BashStatus::Cancelled => Some((cx.muted, widgets::i18n::t("Cancelled"))),
        BashStatus::Failed => Some((error, widgets::i18n::t("Failed"))),
    };
    let output = bash.shown_output();
    v_flex()
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .font_family(cx.mono.clone())
                .text_sm()
                .child(div().text_color(cx.palette.accent).child("$"))
                .child(div().text_color(cx.foreground).child(bash.command.clone()))
                .when_some(ended, |this, (color, label)| {
                    this.child(div().flex_none().text_color(color).child(label))
                }),
        )
        .when(!output.trim().is_empty(), |this| {
            this.child(output_box(
                ("bash-out", id.0),
                output,
                None,
                BlockKey { item: id, block: 0 },
                cx,
            ))
        })
        .when_some(bash.full_output.clone(), |this, path| {
            this.child(
                div()
                    .text_xs()
                    .text_color(cx.muted)
                    .child(widgets::i18n::tf(
                        "Only the end is shown. All of it: {}",
                        &[&path.to_string()],
                    )),
            )
        })
        .when_some(
            match bash.status {
                BashStatus::Running { since } => Some(since),
                _ => None,
            },
            |this, since| this.child(render_bash_running(since, cx)),
        )
        .into_any_element()
}

/// The line under a running command. Esc stops the agent (or a compaction) first, so it is
/// only offered while that rests.
fn render_bash_running(since: Instant, cx: &RowContext<'_>) -> impl IntoElement {
    let style = working_style(cx);
    let elapsed = format_duration(since.elapsed());
    let hint = if cx.session.read(cx.app).shows_working() {
        elapsed
    } else {
        widgets::i18n::tf("{} · esc to stop", &[&elapsed])
    };
    h_flex()
        .items_center()
        .gap_1p5()
        .text_xs()
        .child(widgets::spinner::working_indicator(
            style,
            px(11.),
            cx.palette.accent,
        ))
        .child(widgets::spinner::working_label(
            style,
            widgets::i18n::t("Running…").into(),
            cx.palette.accent,
        ))
        .child(div().text_color(cx.muted).child(hint))
}

/// Puts a run of activity (tool calls, thinking) behind a thin line on its left, indented, so
/// it reads as one unit apart from the model's text.
fn rail(content: impl IntoElement, cx: &RowContext<'_>) -> Div {
    div()
        .w_full()
        .pl(RAIL_INDENT)
        .border_l_1()
        .border_color(cx.palette.subtle.opacity(0.35))
        .child(content)
}

/// Whether a transcript item shows only activity: an assistant message with tool calls, thinking
/// or drafts but no answer (and no error), or an extension's step. Such rows join one continuous
/// rail.
fn is_activity(item: &TranscriptItem) -> bool {
    match &item.kind {
        ItemKind::Assistant(assistant) => {
            assistant.error.is_none()
                && !assistant.blocks.is_empty()
                && assistant.blocks.iter().all(|block| match &block.kind {
                    BlockKind::Text(text) => {
                        text.text.trim().is_empty() || !assistant.standing.is_shown()
                    }
                    BlockKind::Thinking(_) | BlockKind::Tool(_) => true,
                })
        }
        ItemKind::Step(_) => true,
        _ => false,
    }
}

fn element_id(prefix: &'static str, key: BlockKey) -> ElementId {
    // Wrapping: a whole group's key uses `block: usize::MAX`.
    ElementId::NamedInteger(
        prefix.into(),
        key.item
            .0
            .wrapping_mul(1_000)
            .wrapping_add(key.block as u64),
    )
}

fn toggle_handler(
    cx: &RowContext<'_>,
    key: BlockKey,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let (weak, row) = (cx.weak.clone(), cx.row);
    move |_, _, app| {
        let _ = weak.update(app, |chat, cx| chat.toggle_block(key, row, cx));
    }
}

fn chevron(expanded: bool) -> Icon {
    Icon::new(if expanded {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    })
    .xsmall()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{BlockKey, element_id, turn_end};
    use transcript::{ItemId, ItemKind, Notice, NoticeKind, TranscriptItem, TurnSummary, UserItem};

    fn item(id: u64, kind: ItemKind) -> TranscriptItem {
        TranscriptItem {
            id: ItemId(id),
            version: 0,
            kind,
        }
    }

    fn prompt(id: u64) -> TranscriptItem {
        item(
            id,
            ItemKind::User(UserItem::new("hi".to_owned(), Vec::new())),
        )
    }

    /// Stands in for any answer row (thinking, tool calls, text).
    fn answer(id: u64) -> TranscriptItem {
        item(
            id,
            ItemKind::Notice(Notice {
                kind: NoticeKind::Info,
                text: "step".to_owned(),
            }),
        )
    }

    fn summary(id: u64) -> TranscriptItem {
        item(
            id,
            ItemKind::TurnSummary(TurnSummary {
                duration: Duration::from_secs(17),
                aborted: false,
            }),
        )
    }

    #[test]
    fn every_row_of_an_answer_belongs_to_its_turn() {
        let items = [
            prompt(0),
            answer(1),
            answer(2),
            summary(3),
            prompt(4),
            answer(5),
            summary(6),
        ];
        let turns: Vec<_> = (0..=items.len()).map(|row| turn_end(&items, row)).collect();
        assert_eq!(
            turns,
            [
                None,
                Some(3),
                Some(3),
                Some(3),
                None,
                Some(6),
                Some(6),
                // The trailing "Working…" row.
                None,
            ]
        );
    }

    #[test]
    fn a_running_turn_and_rows_between_turns_belong_to_none() {
        // A notice after a turn ended, then a turn still running (no summary yet).
        let items = [prompt(0), summary(1), answer(2), prompt(3), answer(4)];
        let turns: Vec<_> = (0..items.len()).map(|row| turn_end(&items, row)).collect();
        assert_eq!(turns, [None, Some(1), None, None, None]);
    }

    #[test]
    fn rows_before_a_steering_prompt_belong_to_no_turn() {
        // "Copy reply" copies only the answer after the turn's last prompt.
        let items = [prompt(0), answer(1), prompt(2), answer(3), summary(4)];
        let turns: Vec<_> = (0..items.len()).map(|row| turn_end(&items, row)).collect();
        assert_eq!(turns, [None, None, None, Some(4), Some(4)]);
    }

    #[test]
    fn a_whole_group_has_an_element_id() {
        let key = |block| BlockKey {
            item: ItemId(7),
            block,
        };
        assert_ne!(
            element_id("explored", key(usize::MAX)),
            element_id("explored", key(0))
        );
    }
}
