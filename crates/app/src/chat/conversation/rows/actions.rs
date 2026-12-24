//! The buttons under a prompt and at the end of a turn (copy, edit, fork, retry), and which
//! rows belong to which turn.

use super::*;

/// Hover actions under a prompt: copy it, or edit it (the conversation continues in a new
/// branch from just before it).
pub(super) fn user_actions(
    id: u64,
    user: &UserItem,
    cx: &RowContext<'_>,
    app: &App,
) -> impl IntoElement {
    let from_end = users_after(cx.items, cx.row);
    let edit_text = user.text.clone();
    let typed = user.typed().to_owned();
    h_flex()
        .gap_0p5()
        // Transparent, not hidden, so screen readers and Voice Control can still press them.
        .opacity(0.)
        .group_hover("user-message", |style| style.opacity(1.))
        .when(!typed.is_empty(), |this| {
            this.child(CopyButton::new(("copy-prompt", id), typed).tooltip(widgets::i18n::t("Copy")))
        })
        .when(cx.idle, |this| {
            this.child(action_button(
                ("edit-prompt", id),
                AppIcon::SquarePen,
                "Edit (continues in a new branch)",
                &cx.session,
                move |session, cx| {
                    session.fork_at(from_end, edit_text.clone(), AfterFork::Edit, cx);
                },
                app,
            ))
        })
}

/// Hover actions after a turn: copy the reply, retry the last prompt (the newest turn), or
/// branch from here (a new session that ends with this turn).
pub(super) fn turn_actions(id: u64, cx: &RowContext<'_>, app: &App) -> impl IntoElement {
    let row = cx.row;
    let prompt = cx.items[..row]
        .iter()
        .rposition(|item| matches!(item.kind, ItemKind::User(_)));
    let next_prompt = cx.items[row + 1..]
        .iter()
        .position(|item| matches!(item.kind, ItemKind::User(_)))
        .map(|offset| row + 1 + offset);
    let reply = turn_text(&cx.items[prompt.map_or(0, |index| index + 1)..row]);
    let retry = match (prompt, next_prompt) {
        (Some(prompt), None) => match &cx.items[prompt].kind {
            ItemKind::User(user) => Some((users_after(cx.items, prompt), user.text.clone())),
            _ => None,
        },
        _ => None,
    };
    let branch = next_prompt.map(|next| match &cx.items[next].kind {
        ItemKind::User(user) => (users_after(cx.items, next), user.text.clone()),
        _ => (0, String::new()),
    });
    h_flex()
        .gap_0p5()
        // Transparent, not hidden, so screen readers and Voice Control can still press them.
        .opacity(0.)
        .group_hover("turn-end", |style| style.opacity(1.))
        // The pointer is elsewhere in this turn's answer (see `render_row`).
        .when(cx.chat.hovered_turn() == Some(ItemId(id)), |this| {
            this.opacity(1.)
        })
        .when(!reply.is_empty(), |this| {
            this.child(
                CopyButton::new(("copy-reply", id), reply).tooltip(widgets::i18n::t("Copy reply")),
            )
        })
        .when(cx.idle, |this| {
            this.when_some(retry, |this, (from_end, text)| {
                this.child(action_button(
                    ("retry", id),
                    AppIcon::RotateCcw,
                    "Retry (the new answer continues in a new branch)",
                    &cx.session,
                    move |session, cx| {
                        session.fork_at(from_end, text.clone(), AfterFork::Resend, cx);
                    },
                    app,
                ))
            })
            .child(action_button(
                ("branch", id),
                AppIcon::GitBranch,
                "Branch from here (a new session up to this point)",
                &cx.session,
                move |session, cx| match &branch {
                    Some((from_end, text)) => {
                        session.fork_at(*from_end, text.clone(), AfterFork::Keep, cx);
                    }
                    None => session.clone_session(cx),
                },
                app,
            ))
        })
}

fn action_button(
    id: impl Into<ElementId>,
    icon: AppIcon,
    tooltip: &'static str,
    session: &Entity<PiSession>,
    action: impl Fn(&mut PiSession, &mut Context<PiSession>) + 'static,
    app: &App,
) -> impl IntoElement {
    let session = session.clone();
    Button::new(id)
        .quiet(app)
        .xsmall()
        .icon(Icon::from(icon))
        .accessibility_label(tooltip)
        .tooltip(widgets::i18n::t(&(tooltip)))
        .on_click(move |_, _, cx| session.update(cx, |session, cx| action(session, cx)))
}

/// The "Worked for" row ending the turn that row `row` belongs to, if that turn has ended.
/// A turn's answer runs from just after its last prompt down to its `TurnSummary` (the same
/// stretch "Copy reply" copies); prompts, and rows after a turn ended but before the next
/// prompt, belong to no turn.
pub(crate) fn turn_end(items: &[TranscriptItem], row: usize) -> Option<usize> {
    if matches!(items.get(row)?.kind, ItemKind::User(_)) {
        return None;
    }
    items[row..]
        .iter()
        .position(|item| matches!(item.kind, ItemKind::User(_) | ItemKind::TurnSummary(_)))
        .map(|offset| row + offset)
        .filter(|end| matches!(items[*end].kind, ItemKind::TurnSummary(_)))
}

/// How the report of the turn that ends at `row` was checked.
pub(super) fn turn_check(items: &[TranscriptItem], row: usize) -> Option<&CheckItem> {
    items[..row]
        .iter()
        .rev()
        .take_while(|item| !matches!(item.kind, ItemKind::User(_)))
        .find_map(|item| match &item.kind {
            ItemKind::Check(check) => Some(check),
            _ => None,
        })
}

/// How many prompts come after `row` (0 for the last one): pi's fork list is matched from
/// its end.
fn users_after(items: &[TranscriptItem], row: usize) -> usize {
    items[row + 1..]
        .iter()
        .filter(|item| matches!(item.kind, ItemKind::User(_)))
        .count()
}

/// The answer text of a turn's assistant items.
fn turn_text(items: &[TranscriptItem]) -> String {
    items
        .iter()
        .filter_map(|item| match &item.kind {
            ItemKind::Assistant(assistant) => assistant.answer(),
            _ => None,
        })
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}
