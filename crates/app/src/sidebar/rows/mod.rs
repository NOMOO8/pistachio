//! Sidebar rows: one-line session rows, collapsible Code folder and project headers, and a
//! project's files.

mod files;
mod hosts;
mod project;
mod session;

use std::path::Path;
use std::time::SystemTime;

use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_sessions::side_chat::Nested;

use remote::HostId;

use super::sessions::FolderLabel;
use super::{Activity, RowTitle, Sidebar, SidebarEvent};
use crate::app::config::AppConfig;
use widgets::QuietButton as _;
use widgets::{AppIcon, relative_time};

pub(super) use files::{FileStatus, all_files_row, artifact_row};
pub(super) use hosts::{account_row, host_row};
pub(super) use project::{
    files_row, members_row, project_profile_row, project_row, sync_problem_row, their_session_row,
};
pub(super) use session::{folder_row, session_row};

/// How much further each level of side chats starts its text.
const SIDE_STEP: f32 = 22.;
/// Where a side chat's line comes down: this far into its conversation's text.
const LINE_X: f32 = 4.;
/// Where a side chat's row (its highlight) starts, from where its line comes down.
const ROW_X: f32 = 10.;
/// A side chat's text, from the start of its row.
const SIDE_PAD: f32 = 8.;
/// The rows' height; the line turns into a side chat at its middle.
const ROW_HEIGHT: f32 = 30.;

/// Where the text of a row at `depth` starts (`base` at depth 0).
#[allow(clippy::cast_precision_loss)] // a handful of levels
fn text_start(depth: usize, base: f32) -> f32 {
    base + SIDE_STEP * depth as f32
}

/// Where the row (and its highlight) of a side chat at `depth` starts; 0 for a conversation.
fn row_start(depth: usize, base: f32) -> f32 {
    if depth == 0 {
        0.
    } else {
        text_start(depth, base) - SIDE_PAD
    }
}

/// A row with an icon and a label that sends `event` (New chat, Skills, Settings). The top
/// rows center it with `.justify_center()`.
pub(in crate::sidebar) fn action_row(
    id: &'static str,
    icon: Icon,
    label: &'static str,
    selected: bool,
    event: SidebarEvent,
    cx: &mut Context<Sidebar>,
) -> Stateful<Div> {
    let theme = cx.theme();
    let (hover_bg, active_bg) = (theme.secondary_hover, theme.accent);
    h_flex()
        .id(id)
        .role(Role::Button)
        .aria_label(widgets::i18n::t(&(label)))
        .aria_selected(selected)
        .w_full()
        .h(px(30.))
        .gap_2()
        .pl_2()
        .pr_2()
        .rounded_md()
        .cursor_pointer()
        .text_sm()
        .text_color(theme.foreground)
        .when(selected, |this| this.bg(active_bg))
        .hover(|style| style.bg(hover_bg))
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(event.clone())))
        .child(icon.small().text_color(theme.muted_foreground))
        .child(widgets::i18n::t(&(label)))
}
