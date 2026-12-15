//! The chat column: the conversation, the composer, extensions' questions and file viewers.
//!
//! The conversation is above ([`conversation`]), the composer below ([`composer`]); what extensions
//! ask is in [`extension_ui`] and the file viewers in [`viewers`]. The pi process behind it is a
//! [`crate::pi::session::PiSession`].

pub mod composer;
pub mod conversation;
pub mod extension_ui;
mod markdown;
mod render;
mod sync;
pub mod viewers;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::text::{TextView, TextViewState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use transcript::{BlockKind, ItemId, ItemKind};

use crate::pi::session::{PiSession, SessionEvent};
use composer::Composer;
pub use composer::{ComposerEvent, Draft};

use widgets::theme::palette;
use widgets::{MessageScroller, MessageScrollerState};

pub(crate) use markdown::markdown_view;

actions!(chat, [ToggleThinking, ToggleToolOutput]);

const CHAT_CONTEXT: &str = "Chat";
/// Answers up to this size are searched for file names right away; more (a long session
/// opening) in the background.
const PARSE_INLINE_BYTES: usize = 64 * 1024;
/// Readable line length, like other agent UIs.
pub const CONTENT_MAX_WIDTH: Pixels = px(780.);

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-t", ToggleThinking, Some(CHAT_CONTEXT)),
        KeyBinding::new("ctrl-o", ToggleToolOutput, Some(CHAT_CONTEXT)),
    ]);
    composer::init(cx);
    conversation::find::init(cx);
}

/// Identifies one block of one transcript item, for expansion and markdown state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockKey {
    pub item: ItemId,
    pub block: usize,
}

/// Retained markdown state for one streamed text block.
struct Markdown {
    state: Entity<TextViewState>,
    source_len: usize,
    /// What may name a file in this text (parsed once it is finished).
    file_candidates: Option<Vec<conversation::file_links::Candidate>>,
    /// The file links drawn now (their URLs), so a block is only re-parsed for display when
    /// they change.
    file_links: Vec<String>,
    /// Remeasures the block's row when a parse lands (see [`ChatView::new_markdown`]).
    _parsed: Subscription,
}

#[derive(Debug, Clone)]
pub enum ChatEvent {
    /// The session's file, title or state changed; the sidebar may need a refresh.
    SessionChanged,
    /// Folder / device choices from the composer, handled by the window.
    Composer(ComposerEvent),
    /// pi ended (crashed, or the SSH connection dropped): start it again (connecting first
    /// for a remote session) and resume the session.
    Reconnect,
    /// The session started or stopped having work in flight ([`PiSession::is_busy`]).
    BusyChanged,
    /// An extension asked something while this chat was in the background; the question
    /// waits until the chat is shown ([`ChatView::needs_attention`]).
    NeedsAttention,
    /// pi stopped (crashed or disconnected) while this chat was in the background.
    Stopped,
    /// The `monitor` tool's watchers changed ([`PiSession::watchers`]).
    WatchersChanged,
}

#[allow(clippy::struct_excessive_bools)] // independent view flags
pub struct ChatView {
    session: Entity<PiSession>,
    composer: Entity<Composer>,
    scroller: Entity<MessageScrollerState>,
    /// The dots at the left edge, one per prompt.
    turn_rail: Entity<conversation::turn_rail::TurnRail>,
    /// Item version last synced into the scroller, per row.
    row_versions: Vec<u64>,
    /// Whether the trailing "Working…" row is present.
    working_row: bool,
    markdown: HashMap<BlockKey, Markdown>,
    /// Blocks the user toggled away from the default (collapsed) state.
    toggled: HashSet<BlockKey>,
    expand_thinking: bool,
    expand_tools: bool,
    focus_handle: FocusHandle,
    ticker: Option<Task<()>>,
    /// The tokens-per-second pill at the top.
    rate_pill: conversation::token_rate::Pill,
    /// The host was re-checked after this remote session ended.
    checked_host: bool,
    /// Shown in the window (false while it works in the background).
    visible: bool,
    /// How each transcript item is shown: on its own, as an "Explored" group, or folded
    /// into one.
    roles: Vec<transcript::explore::RowRole>,
    /// Each item's exploration calls, by item version (classifying bash commands is not
    /// repeated for unchanged items).
    exploration: Vec<(ItemId, u64, Option<Vec<usize>>)>,
    /// Extension questions asked while in the background, opened when the chat is shown so
    /// they are never answered for the wrong chat.
    /// Questions asked while hidden, with when they arrived.
    held_dialogs: Vec<(pi_rpc::protocol::ExtensionUiRequest, std::time::Instant)>,
    /// Questions with a few answers (the sandbox gate's "Allow / Don't allow"), docked above the
    /// composer in the order they came; the first is shown.
    questions: Vec<extension_ui::question::Docked>,
    /// pi stopped while the chat was hidden; shown so the user sees why (and any prompts
    /// returned to the composer) before the chat is let go.
    stopped_unseen: bool,
    /// The π field behind a new, empty conversation; it fades out when the first message is
    /// sent and is then dropped.
    pi_field: Option<Entity<widgets::PiField>>,
    /// Syntax colors of edit diffs and read files in tool rows, so re-rendering (scrolling,
    /// streaming) never parses the same code twice. Filled while rendering, hence the cell.
    highlights: std::cell::RefCell<crate::ui::code_highlight::HighlightCache>,
    /// The find bar (⌘F), while open.
    find: Option<conversation::find::Find>,
    /// The transcript row under the pointer.
    hovered_row: Option<usize>,
    /// The "Worked for" item of the turn the pointer is in: its hover actions show while the
    /// pointer is anywhere in that turn's answer, not only over the "Worked for" row.
    hovered_turn: Option<ItemId>,
    /// The session folder's files, to link the files answers mention (see [`file_links`]).
    files: conversation::file_links::FileIndex,
    /// Answer blocks whose file links are not drawn yet (they still stream, or changed).
    unlinked: HashSet<BlockKey>,
    /// A side chat's history taken over from its conversation: how many prompts, and whether
    /// it is shown in full. Folded, it is one card (see [`Self::folded_rows`]).
    inherited: Option<Inherited>,
    /// The rows of that history (up to the side chat's own first prompt).
    inherited_rows: usize,
    /// Parses a long session's answers for file names in the background.
    _parse_files: Task<()>,
    _subscriptions: Vec<Subscription>,
}

/// Opens a file of the session's folder in the Files tab, at a line (a file link in an
/// answer, or a tool row's file).
#[derive(Action, Clone, PartialEq)]
#[action(namespace = chat, no_json)]
pub struct OpenFileLink {
    /// Relative to the session's folder, or absolute.
    pub path: String,
    pub line: Option<u32>,
}

/// Adds a file named in an answer to the conversation's project (sharing it, in a shared one).
#[derive(Action, Clone, PartialEq)]
#[action(namespace = chat, no_json)]
pub struct ShareFile {
    /// Relative to the session's folder, or absolute.
    pub path: String,
}

/// Continues a teammate's conversation in a copy of one's own.
#[derive(Action, Clone, PartialEq, Default)]
#[action(namespace = chat, no_json)]
pub struct CopyToContinue;

/// Adds every file of the conversation's folder to its project (asks first).
#[derive(Action, Clone, PartialEq, Default)]
#[action(namespace = chat, no_json)]
pub struct ShareAllFiles;

impl EventEmitter<ChatEvent> for ChatView {}

/// A side chat's history from its conversation (see [`ChatView::set_inherited_prompts`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Inherited {
    pub prompts: usize,
    pub expanded: bool,
}

impl ChatView {
    pub fn new(
        cwd: PathBuf,
        session_file: Option<PathBuf>,
        host: Option<remote::HostId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Only a brand-new conversation gets the π field: a resumed one is briefly empty
        // while its history loads, and the field would flash.
        let new = session_file.is_none();
        let session = cx.new(|cx| PiSession::new(cwd, session_file, host, cx));
        let mut this = Self::with_session(session, window, cx);
        if new {
            this.pi_field = Some(cx.new(|_| widgets::PiField::new()));
        }
        this
    }

    /// A teammate's conversation, read only (see [`PiSession::theirs`]).
    pub fn theirs(
        file: PathBuf,
        project: String,
        author: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let session = cx.new(|cx| PiSession::theirs(file, project, author, cx));
        Self::with_session(session, window, cx)
    }

    /// A placeholder with no pi process behind the welcome screen (see
    /// [`PiSession::idle`]).
    pub fn idle(
        cwd: PathBuf,
        mode: pi_sessions::Mode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let session = cx.new(|_| PiSession::idle(cwd, mode));
        Self::with_session(session, window, cx)
    }

    fn with_session(
        session: Entity<PiSession>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let composer = cx.new(|cx| Composer::new(session.clone(), window, cx));
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx));
        let turn_rail = {
            let (chat, session, scroller) = (cx.weak_entity(), session.clone(), scroller.clone());
            cx.new(|cx| conversation::turn_rail::TurnRail::new(chat, session, scroller, cx))
        };

        let subscriptions = vec![
            // The speech model download banner.
            cx.observe(&crate::stt::models::models(cx), |_, _, cx| cx.notify()),
            // The reconnect banner shows the host's live status.
            cx.observe(&crate::hosts::hosts(cx), |this, _, cx| {
                if this.session.read(cx).host().is_some() {
                    cx.notify();
                }
            }),
            cx.subscribe_in(&session, window, Self::on_session_event),
            cx.subscribe(&composer, |_, _, event: &ComposerEvent, cx| {
                cx.emit(ChatEvent::Composer(event.clone()));
            }),
            cx.observe(&session, |this, _, cx| {
                this.fade_pi_field_once_started(cx);
                cx.notify();
            }),
            // The folder's file list (the attach picker's index): link the files answers name.
            cx.observe(&composer.read(cx).file_picker(), |this, picker, cx| {
                let files = picker.read(cx).delegate().files();
                if !this.files.is_for(&files) {
                    this.files = conversation::file_links::FileIndex::new(files);
                    this.link_files(true, cx);
                }
            }),
        ];

        let mut this = Self {
            session,
            composer,
            scroller,
            turn_rail,
            row_versions: Vec::new(),
            working_row: false,
            markdown: HashMap::new(),
            toggled: HashSet::new(),
            expand_thinking: false,
            expand_tools: false,
            focus_handle: cx.focus_handle(),
            ticker: None,
            rate_pill: conversation::token_rate::Pill::default(),
            checked_host: false,
            visible: true,
            roles: Vec::new(),
            exploration: Vec::new(),
            held_dialogs: Vec::new(),
            questions: Vec::new(),
            stopped_unseen: false,
            pi_field: None,
            highlights: std::cell::RefCell::default(),
            find: None,
            hovered_row: None,
            hovered_turn: None,
            files: conversation::file_links::FileIndex::default(),
            unlinked: HashSet::new(),
            inherited: None,
            inherited_rows: 0,
            _parse_files: Task::ready(()),
            _subscriptions: subscriptions,
        };
        this.sync(cx);
        this
    }

    pub fn session(&self) -> &Entity<PiSession> {
        &self.session
    }

    /// Shows the first `prompts` prompts and everything with them (what a side chat took over)
    /// folded into one card, until it is opened.
    pub fn set_inherited_prompts(&mut self, prompts: usize, cx: &mut Context<Self>) {
        if prompts == 0 {
            return;
        }
        self.inherited = Some(Inherited {
            prompts,
            expanded: false,
        });
        self.sync(cx);
        self.scroller
            .update(cx, |scroller, cx| scroller.remeasure(cx));
        cx.notify();
    }

    pub fn inherited(&self) -> Option<Inherited> {
        self.inherited
    }

    /// Opens or folds the history a side chat took over.
    pub(crate) fn toggle_inherited(&mut self, cx: &mut Context<Self>) {
        if let Some(inherited) = &mut self.inherited {
            inherited.expanded = !inherited.expanded;
            self.scroller
                .update(cx, |scroller, cx| scroller.remeasure(cx));
            self.turn_rail
                .update(cx, |rail, cx| rail.folding_changed(cx));
            cx.notify();
        }
    }

    /// How many rows the taken-over history spans, while it is folded (else 0).
    pub(crate) fn folded_rows(&self) -> usize {
        match self.inherited {
            Some(inherited) if !inherited.expanded => self.inherited_rows,
            _ => 0,
        }
    }

    /// The rows the taken-over history spans, whether folded or not.
    pub(crate) fn inherited_rows(&self) -> usize {
        self.inherited.map_or(0, |_| self.inherited_rows)
    }

    /// Starts fading the π field as soon as the conversation starts: a message was sent (it
    /// may still be on its way to pi) or the transcript has something in it.
    fn fade_pi_field_once_started(&mut self, cx: &mut Context<Self>) {
        let Some(field) = &self.pi_field else { return };
        let session = self.session.read(cx);
        if session.is_busy() || !session.is_empty() {
            field.update(cx, |field, cx| field.fade_out(cx));
        }
    }

    /// Docks `request` above the composer; it takes the keyboard once it is the one shown.
    pub(crate) fn ask(
        &mut self,
        request: &pi_rpc::protocol::ExtensionUiRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.weak_entity();
        let on_answer: extension_ui::question::OnAnswer = Rc::new(move |id, answer, window, cx| {
            let _ = weak.update(cx, |this, cx| this.answer(id, answer, window, cx));
        });
        let question = extension_ui::question::Docked::new(request, on_answer, cx);
        // pi stops waiting after its timeout: the question goes then too.
        if let Some(at) = question.expires {
            let id = request.id.clone();
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(at.saturating_duration_since(std::time::Instant::now()))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.questions.retain(|question| question.id != id);
                    cx.notify();
                });
            })
            .detach();
        }
        self.questions.push(question);
        if self.visible {
            if self.questions.len() == 1 {
                self.focus_question(window, cx);
            }
        } else {
            cx.emit(ChatEvent::NeedsAttention);
        }
        cx.notify();
    }

    /// Opens the details of the request for help shown (`PISTACHIO_OPEN=help-request-open`).
    pub(crate) fn expand_help(&mut self, cx: &mut Context<Self>) {
        if let Some(extension_ui::question::Card::Help(card)) =
            self.questions.first().map(|question| &question.card)
        {
            card.update(cx, |card, cx| card.set_expanded(true, cx));
        }
    }

    /// Sends the answer to the question `id` and shows the next one, or gives the keyboard back
    /// to the composer.
    fn answer(
        &mut self,
        id: &str,
        answer: &pi_rpc::protocol::ExtensionUiAnswer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.questions.iter().position(|question| question.id == id) else {
            return;
        };
        self.questions.remove(index);
        self.session
            .update(cx, |session, _| session.answer_dialog(id, answer));
        if self.questions.is_empty() {
            let focus = self.composer_focus(cx);
            window.focus(&focus, cx);
        } else {
            self.focus_question(window, cx);
        }
        cx.notify();
    }

    fn focus_question(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(question) = self.questions.first() {
            window.focus(&question.focus, cx);
        }
    }

    /// Whether an extension question is waiting for this chat to be shown.
    pub fn needs_attention(&self) -> bool {
        !self.held_dialogs.is_empty()
            || (!self.visible && !self.questions.is_empty())
            || self.stopped_unseen
    }

    /// Marks the chat shown or in the background; showing it opens the questions it held.
    pub fn set_visible(&mut self, visible: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.visible = visible;
        if visible {
            self.stopped_unseen = false;
            // pi gives up on a question after its timeout, and a stopped pi takes no answers.
            let stopped = matches!(
                self.session.read(cx).lifecycle(),
                crate::pi::session::Lifecycle::Exited { .. }
            );
            for (request, asked) in std::mem::take(&mut self.held_dialogs) {
                let expired = request
                    .timeout_ms()
                    .is_some_and(|ms| asked.elapsed().as_millis() >= u128::from(ms));
                if !stopped && !expired {
                    extension_ui::dialogs::open(request, self.session.clone(), window, cx);
                }
            }
            self.questions
                .retain(|question| !stopped && !question.expired());
            self.focus_question(window, cx);
        }
    }

    /// Opens the picture viewer on the conversation's pictures, at `start`
    /// (`PISTACHIO_OPEN=image-viewer:<n>`, for layout checks).
    /// Returns whether there were pictures to show.
    pub fn open_images(
        chat: &Entity<Self>,
        start: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let session = chat.read(cx).session.clone();
        let all = conversation::images::all_images(session.read(cx).transcript().items());
        if all.is_empty() {
            return false;
        }
        let start = start.min(all.len() - 1);
        conversation::images::open_viewer(all.into(), start, window, cx);
        true
    }

    /// Opens how the last report was checked (`PISTACHIO_OPEN=report-check`, for layout checks).
    /// Returns whether there was one.
    pub fn open_report_check(chat: &Entity<Self>, window: &mut Window, cx: &mut App) -> bool {
        let session = chat.read(cx).session.clone();
        let items = session.read(cx).transcript().items();
        let check = items.iter().rev().find_map(|item| match &item.kind {
            ItemKind::Check(check) => Some(check.clone()),
            _ => None,
        });
        match check {
            Some(check) => {
                conversation::report::open(check, window, cx);
                true
            }
            None => false,
        }
    }

    /// The composer, e.g. to insert an `@path` mention from the Files tab.
    pub fn composer(&self) -> &Entity<Composer> {
        &self.composer
    }

    /// The handle that focuses the composer input.
    pub fn composer_focus(&self, cx: &App) -> FocusHandle {
        self.composer.read(cx).focus_handle(cx)
    }

    /// The "Worked for" item of the turn under the pointer (see [`Self::set_row_hovered`]).
    pub(crate) fn hovered_turn(&self) -> Option<ItemId> {
        self.hovered_turn
    }

    /// The pointer entered (or left) transcript row `row`. Rows report enter and leave in
    /// either order when the pointer crosses between them, so a leave only counts for the
    /// row last entered.
    pub(crate) fn set_row_hovered(&mut self, row: usize, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            self.hovered_row = Some(row);
        } else if self.hovered_row == Some(row) {
            self.hovered_row = None;
        } else {
            return;
        }
        self.update_hovered_turn(cx);
    }

    /// Recomputes the turn under the pointer, re-rendering only when it changed (not as the
    /// pointer crosses rows of the same turn).
    fn update_hovered_turn(&mut self, cx: &mut Context<Self>) {
        let items = self.session.read(cx).transcript().items();
        let turn = self
            .hovered_row
            .and_then(|row| conversation::rows::turn_end(items, row))
            .map(|end| items[end].id);
        if turn != self.hovered_turn {
            self.hovered_turn = turn;
            cx.notify();
        }
    }

    pub(crate) fn is_expanded(&self, key: BlockKey, is_thinking: bool) -> bool {
        let default = if is_thinking {
            self.expand_thinking
        } else {
            self.expand_tools
        };
        default != self.toggled.contains(&key)
    }

    /// Whether the user opened `key`, which starts closed whatever Ctrl+O says.
    pub(crate) fn is_toggled(&self, key: BlockKey) -> bool {
        self.toggled.contains(&key)
    }

    pub(crate) fn toggle_block(&mut self, key: BlockKey, row: usize, cx: &mut Context<Self>) {
        if !self.toggled.remove(&key) {
            self.toggled.insert(key);
        }
        self.scroller.update(cx, |scroller, cx| {
            scroller.remeasure_items(row..row + 1, cx);
        });
        cx.notify();
    }

    fn toggle_all_thinking(&mut self, _: &ToggleThinking, _: &mut Window, cx: &mut Context<Self>) {
        self.expand_thinking = !self.expand_thinking;
        self.toggled.clear();
        self.scroller
            .update(cx, |scroller, cx| scroller.remeasure(cx));
    }

    fn toggle_all_tools(&mut self, _: &ToggleToolOutput, _: &mut Window, cx: &mut Context<Self>) {
        self.set_expand_tools(!self.expand_tools, cx);
    }

    /// Expands (or collapses) every tool call's output, like Ctrl+O.
    pub fn set_expand_tools(&mut self, expand: bool, cx: &mut Context<Self>) {
        self.expand_tools = expand;
        self.toggled.clear();
        self.scroller
            .update(cx, |scroller, cx| scroller.remeasure(cx));
    }

    pub(crate) fn role(&self, row: usize) -> Option<&transcript::explore::RowRole> {
        self.roles.get(row)
    }

    pub(crate) fn markdown(&self, key: BlockKey) -> Option<&Entity<TextViewState>> {
        self.markdown.get(&key).map(|markdown| &markdown.state)
    }
}

impl Focusable for ChatView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
