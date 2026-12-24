//! The composer: multi-line input plus the bottom toolbar (attachments, working
//! folder, model, thinking level, context-window wheel, send/stop).
//!
//! Key behaviour mirrors pi's terminal: Enter submits (steers while the agent
//! works), Shift+Enter inserts a newline, Alt+Enter queues a follow-up, Esc
//! interrupts, Alt+Up restores queued messages, Shift+Tab cycles thinking.

pub mod attachment_card;
mod attachments;
pub mod commands;
pub mod context_panel;
pub mod convert;
mod dictation;
pub mod document;
#[cfg(test)]
mod draft_tests;
pub mod file_picker;
#[cfg(test)]
mod inline_tests;
pub mod mention;
mod render;
#[cfg(test)]
mod suggestion_tests;
mod suggestions;
mod toolbar;
#[cfg(test)]
mod toolbar_tests;

use pi_sessions::Mode;
use remote::HostId;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use deepsearch::effort::Effort;
use documents::attached;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{
    Escape, IndentInline, InputEvent, MoveDown, MoveUp, Textarea, TextareaState,
};
use gpui_kit::component::list::{List, ListState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::speech::{SpeechEvent, SpeechState, SpeechStatus, SpeechWaveform};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, IndexPath, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_rpc::protocol::ImageContent;
use pi_sessions::prompt;

use self::attachment_card::{Card, Preview};
use self::commands::{CommandOutcome, Suggestion, SuggestionList};
use self::file_picker::{FilePicker, Pick};
use self::mention::History;
use crate::app::config::{AppConfig, RecentFolders};
use crate::chat::composer::document::{AttachedDocument, Reading, Room};
use crate::chat::conversation::images;
use crate::chat::viewers::pdf as pdf_viewer;
use crate::chat::viewers::text as text_viewer;
use crate::pi::session::{Lifecycle, PiSession, WebMode};
use gpui_kit::component::WindowExt as _;
use widgets::theme::palette;
use widgets::{AppIcon, FadingText, QuietButton as _, lit_item, spinner};

use attachments::{attachment_name, remembered_preview};
use dictation::append_dictation;
pub(crate) use toolbar::folder_label;
use toolbar::{effort_at, effort_value};

actions!(
    composer,
    [SendFollowUp, Interrupt, Dequeue, CycleThinking, Complete]
);

const COMPOSER_CONTEXT: &str = "Composer";

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("alt-enter", SendFollowUp, Some(COMPOSER_CONTEXT)),
        KeyBinding::new("escape", Interrupt, Some(COMPOSER_CONTEXT)),
        KeyBinding::new("alt-up", Dequeue, Some(COMPOSER_CONTEXT)),
        KeyBinding::new("shift-tab", CycleThinking, Some(COMPOSER_CONTEXT)),
        KeyBinding::new("tab", Complete, Some(COMPOSER_CONTEXT)),
    ]);
}

#[derive(Debug, Clone)]
pub enum ComposerEvent {
    ChangeFolder(PathBuf),
    /// Run Code sessions on this computer (`None`) or a saved SSH host.
    ChooseHost(Option<HostId>),
    /// Open the "Add SSH connection" dialog.
    AddHost,
    /// Pick another folder on this session's SSH host.
    BrowseRemote(HostId),
    /// Open "Manage SSH connections".
    ManageHosts,
    /// Open the Models dialog.
    Models,
}

/// A file attached to the next prompt.
struct Attachment {
    /// Its place among the attachments and those still being read.
    order: u64,
    path: PathBuf,
    name: SharedString,
    preview: Preview,
    /// Images are sent as image content; other files as `@path` references,
    /// which is how pi's terminal refers to files.
    image: Option<ImageContent>,
    /// In chat mode the model has no `read` tool, so the text of files and documents goes along
    /// with the prompt.
    inline: Option<InlineText>,
    /// What the app knows a file whose text goes along by ([`documents::attached`]).
    id: Option<String>,
}

/// An attachment's contents for chat mode, or why it could not be included.
enum InlineText {
    Document(AttachedDocument),
    /// The block of a message that came back, as it was sent.
    Sent(String),
    Skipped(String),
}

impl InlineText {
    fn skipped(reason: &str) -> Self {
        Self::Skipped(reason.to_owned())
    }
}

/// A local file being read to attach, which the composer may be emptied before.
struct Loading {
    order: u64,
    path: PathBuf,
    preview: Preview,
    /// Dropping it stops the reading of a document, which can take a while.
    _document: Option<Reading>,
}

/// What is typed and attached in a composer but not sent.
pub struct Draft {
    text: String,
    attachments: Vec<Attachment>,
    /// Files whose attachments were still being read.
    unread: Vec<PathBuf>,
    /// The SSH host of the session it was written in.
    host: Option<HostId>,
}

impl Draft {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.attachments.is_empty() && self.unread.is_empty()
    }

    /// Adds a later draft of the same session after this one.
    pub fn append(&mut self, later: Self) {
        self.text = merge_restored(&self.text, &later.text, false);
        self.attachments.extend(later.attachments);
        self.unread.extend(later.unread);
    }

    #[cfg(test)]
    pub fn for_tests(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            attachments: Vec::new(),
            unread: Vec::new(),
            host: None,
        }
    }

    #[cfg(test)]
    pub fn text(&self) -> &str {
        &self.text
    }
}

pub struct Composer {
    session: Entity<PiSession>,
    /// The model whose connection light was last asked for, and when (see `model_lights`).
    light_checked: Option<(Option<String>, Instant)>,
    input: Entity<TextareaState>,
    attachments: Vec<Attachment>,
    /// Attachments still being read.
    loading: Vec<Loading>,
    next_attachment: u64,
    /// Repaints the spinners while something is being read.
    spinning: Option<Task<()>>,
    /// The attach popover's file list (searchable, indexed in the background).
    picker: Entity<ListState<FilePicker>>,
    picker_open: bool,
    /// The context breakdown popover is open.
    context_open: bool,
    /// Inline `@file` completion for the mention being typed.
    mention: Option<Mention>,
    /// The `/` list: its highlighted row, and whether Esc closed it.
    suggestions: SuggestionList,
    suggestions_scroll: ScrollHandle,
    /// ↑ / ↓ through earlier prompts.
    history: History,
    /// Dictation: microphone, local recognizer and the live transcript.
    speech: Entity<SpeechState>,
    /// While dictating: the draft as it was when dictation began, and the transcript so far.
    dictation: Option<Dictation>,
    /// Focus for the dictation view (it replaces the input while dictating).
    dictation_focus: FocusHandle,
    /// The dictation shortcut between its press and release (hold to talk, tap to toggle).
    push_to_talk: crate::stt::shortcut::PushToTalk,
    /// Deep search's effort, as the index of an [`Effort`].
    effort: Entity<SliderState>,
    /// The effort is being changed: what the session says is older.
    effort_moving: bool,
    _subscriptions: Vec<Subscription>,
}

/// A dictation in progress.
struct Dictation {
    draft: String,
    transcript: SharedString,
}

/// The `@` mention at the cursor and the files that match it.
struct Mention {
    /// Byte offset of the `@` in the input.
    start: usize,
    matches: Vec<String>,
    selected: usize,
}

/// Files offered for an `@` mention at once.
const MENTION_RESULTS: usize = 8;
/// The distance between two stops of the effort slider.
const EFFORT_STOP: f32 = 28.;
/// The `/` list's height: about 8 rows, then it scrolls.
const SUGGESTIONS_HEIGHT: Rems = rems(16.5);

impl EventEmitter<ComposerEvent> for Composer {}

impl Composer {
    pub fn new(session: Entity<PiSession>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = match session.read(cx).mode() {
            Mode::Chat => widgets::i18n::t("Message pi…  (/ for commands)"),
            Mode::Code => widgets::i18n::t("Message pi…  (/ for commands, ! to run a shell command)"),
        };
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 12)
                .submit_on_enter(true)
                .placeholder(placeholder)
        });
        let speech = cx.new(|cx| {
            let state = SpeechState::new(cx)
                .recognizer(crate::stt::engine::LocalRecognizer {
                    config: Box::new(crate::stt::session_config),
                })
                // Only the local model: the system recognizers may send audio to a service.
                .system_fallback(false)
                .stop_timeout(Duration::from_secs(15));
            match crate::stt::engine::WavInput::from_env() {
                Some(input) => state.input(input),
                None => state,
            }
        });
        let mut subscriptions =
            vec![
                cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::PressEnter { shift: false, .. } => {
                            if this.mention.is_some() {
                                this.accept_mention(window, cx);
                            } else if !this.enter_suggestion(window, cx) {
                                this.submit(false, window, cx);
                            }
                        }
                        InputEvent::Change => this.on_input_changed(cx),
                        _ => {}
                    }
                }),
                cx.observe(&session, |_, _, cx| cx.notify()),
                // Repaint the device button's status dot.
                cx.observe(&crate::hosts::hosts(cx), |_, _, cx| cx.notify()),
            ];
        // Repaint the sandbox badge.
        let security = crate::pi::security::security(cx);
        subscriptions.push(cx.observe(&security, |_, _, cx| cx.notify()));
        subscriptions.push(cx.subscribe_in(
            &speech,
            window,
            |this, _, event: &SpeechEvent, window, cx| this.on_speech(event, window, cx),
        ));
        subscriptions.push(cx.observe(&speech, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&crate::stt::models::models(cx), |_, _, cx| cx.notify()));
        let effort = effort_value(session.read(cx).web_effort());
        let effort = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(effort_value(Effort::Max))
                .step(1.)
                .default_value(effort)
        });
        subscriptions.push(cx.subscribe(&effort, Self::on_effort));
        subscriptions.push(
            cx.observe_in(&session, window, |this, session, window, cx| {
                let effort = session.read(cx).web_effort();
                let value = effort_value(effort);
                if !this.effort_moving && effort_at(this.effort.read(cx).value().end()) != effort {
                    this.effort
                        .update(cx, |effort, cx| effort.set_value(value, window, cx));
                }
            }),
        );
        let weak = cx.weak_entity();
        let root = session.read(cx).cwd().to_path_buf();
        let location = match session.read(cx).host().cloned() {
            Some(host) => crate::hosts::hosts(cx).update(cx, |hosts, _| hosts.location(&host)),
            None => workspace::Location::Local,
        };
        let picker = cx.new(|cx| {
            let delegate = FilePicker::new(root, location, move |pick, window, cx| {
                let _ = weak.update(cx, |this, cx| this.on_pick(pick, window, cx));
            });
            ListState::new(delegate, window, cx).searchable(true)
        });
        // Index the folder in the background (never for the welcome screen's placeholder).
        if session.read(cx).has_folder_tools() && !session.read(cx).is_idle() {
            file_picker::refresh_index(&picker, cx);
        }
        Self {
            session,
            light_checked: None,
            input,
            attachments: Vec::new(),
            loading: Vec::new(),
            next_attachment: 0,
            spinning: None,
            picker,
            picker_open: false,
            context_open: false,
            mention: None,
            suggestions: SuggestionList::default(),
            suggestions_scroll: ScrollHandle::new(),
            history: History::default(),
            speech,
            dictation: None,
            dictation_focus: cx.focus_handle(),
            push_to_talk: crate::stt::shortcut::PushToTalk::default(),
            effort,
            effort_moving: false,
            _subscriptions: subscriptions,
        }
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }

    /// Sends `text` as if typed and sent with Enter (`PISTACHIO_OPEN=send:<text>`, for
    /// scripted end-to-end checks).
    pub fn send_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.set_text(text, window, cx);
        if self.loading.is_empty() {
            self.submit(false, window, cx);
            return;
        }
        // Once what is attached is read.
        cx.spawn_in(window, async move |this, cx| {
            let wait = Duration::from_millis(100);
            while let Ok(true) = this.read_with(cx, |this, _| !this.loading.is_empty()) {
                cx.background_executor().timer(wait).await;
            }
            let _ = this.update_in(cx, |this, window, cx| this.submit(false, window, cx));
        })
        .detach();
    }

    pub fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input
            .update(cx, |input, cx| input.set_value(text.to_owned(), window, cx));
        let focus = self.focus_handle(cx);
        focus.focus(window, cx);
    }

    /// Puts messages given back by the session into the composer: before the current draft
    /// (or instead of it with `replace`), with their files and images as attachments.
    pub fn restore(
        &mut self,
        text: &str,
        images: Vec<ImageContent>,
        replace: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let draft = self.input.read(cx).value().to_string();
        let prompt = prompt::split(text);
        let merged = merge_restored(prompt.text, &draft, replace);
        self.input
            .update(cx, |input, cx| input.set_value(merged, window, cx));
        if replace {
            self.attachments.clear();
        }
        let dir = cx.global::<AppConfig>().documents_dir.clone();
        for (file, block) in prompt.files {
            let preview = match &file.id {
                Some(id) => remembered_preview(&dir, id),
                None => Preview::None,
            };
            self.attach(Attachment {
                order: 0,
                path: PathBuf::new(),
                name: file.name.into(),
                preview,
                image: None,
                inline: Some(InlineText::Sent(block.to_owned())),
                id: file.id,
            });
        }
        for (index, image) in images.into_iter().enumerate() {
            self.attach(Attachment {
                order: 0,
                path: PathBuf::new(),
                name: format!("Image {}", index + 1).into(),
                preview: images::from_base64(&image.data, &image.mime_type)
                    .map_or(Preview::None, Preview::Image),
                image: Some(image),
                inline: None,
                id: None,
            });
        }
        let focus = self.focus_handle(cx);
        focus.focus(window, cx);
        cx.notify();
    }

    /// Whether anything is typed or attached but not sent.
    pub fn has_draft(&self, cx: &App) -> bool {
        !self.input.read(cx).value().trim().is_empty()
            || !self.attachments.is_empty()
            || !self.loading.is_empty()
            || self
                .dictation
                .as_ref()
                .is_some_and(|dictation| !dictation.transcript.trim().is_empty())
    }

    #[cfg(test)]
    pub fn text(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    /// Takes what is typed and attached but not sent, leaving the composer empty: its chat is
    /// let go, or the draft moves to another one. A dictation ends, and what it heard so far
    /// is part of the draft.
    pub fn take_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Draft {
        let mut text = self.input.read(cx).value().to_string();
        if let Some(dictation) = self.dictation.take() {
            text = append_dictation(&text, &dictation.transcript);
        }
        self.speech.update(cx, |speech, cx| speech.cancel(cx));
        let draft = Draft {
            text,
            attachments: std::mem::take(&mut self.attachments),
            unread: std::mem::take(&mut self.loading)
                .into_iter()
                .map(|loading| loading.path)
                .collect(),
            host: self.session.read(cx).host().cloned(),
        };
        self.clear(window, cx);
        draft
    }

    /// Puts a draft taken from another composer into this one, before anything typed here.
    /// Attached files are read or referenced the way this session needs them; files on the
    /// draft's SSH host cannot come along to another machine.
    pub fn set_draft(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        if draft.is_empty() {
            return;
        }
        let typed = self.input.read(cx).value().to_string();
        let text = if typed.trim().is_empty() {
            draft.text
        } else {
            merge_restored(&draft.text, &typed, false)
        };
        self.input.update(cx, |input, cx| {
            let end = text.len();
            input.set_value(text, window, cx);
            input.set_selected_range(end..end, cx);
        });
        let (inline, moved) = {
            let session = self.session.read(cx);
            (
                !session.is_local_code(),
                draft.host.as_ref() != session.host(),
            )
        };
        let mut local = draft.unread;
        let mut left_behind = Vec::new();
        for attachment in draft.attachments {
            let on_host = draft.host.is_some() && attachment.inline.is_none();
            let sent = matches!(attachment.inline, Some(InlineText::Sent(_)));
            if attachment.image.is_some() || sent {
                self.attach(attachment);
            } else if on_host && moved {
                left_behind.push(attachment.name);
            } else if on_host || attachment.inline.is_some() == inline {
                self.attach(attachment);
            } else {
                local.push(attachment.path);
            }
        }
        if !local.is_empty() {
            self.attach_paths(local, cx);
        }
        if !left_behind.is_empty() {
            window.push_notification(
                widgets::i18n::tf(
                    "Not attached here, because they are on the SSH host: {}",
                    &[&left_behind.join(", ")],
                ),
                cx,
            );
        }
        cx.notify();
    }

    /// Inserts `text` at the cursor (e.g. an `@path` mention from the Files tab) and focuses
    /// the input.
    pub fn insert_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input
            .update(cx, |input, cx| input.insert(text.to_owned(), window, cx));
        let focus = self.focus_handle(cx);
        focus.focus(window, cx);
    }

    fn submit(&mut self, follow_up: bool, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().trim().to_owned();
        if text.is_empty() && self.attachments.is_empty() {
            return;
        }

        if self.attachments.is_empty() {
            match commands::handle(&text, &self.session, window, cx) {
                CommandOutcome::Handled => {
                    self.clear(window, cx);
                    return;
                }
                CommandOutcome::Keep => return,
                CommandOutcome::NotACommand => {}
            }
        }

        // Still being read: the message waits here for it.
        if let Some(loading) = self.loading.first() {
            let name = attachment_name(&loading.path);
            window.push_notification(
                widgets::i18n::tf(
                    "Not sent yet: {} is still being read. Wait for it, or remove it.",
                    &[&name],
                ),
                cx,
            );
            return;
        }

        // pi has stopped: keep the message (and attachments) here instead of queueing it
        // where it would never be sent.
        if let Lifecycle::Exited { .. } = self.session.read(cx).lifecycle() {
            window.push_notification(
                widgets::i18n::t(
                    "pi is not running, so the message was kept. Reconnect or start a new session.",
                ),
                cx,
            );
            return;
        }

        let cwd = self.session.read(cx).cwd().to_owned();
        let mut blocks = Vec::new();
        let mut references = Vec::new();
        let mut images = Vec::new();
        let mut room = self.room(cx);
        for attachment in self.attachments.drain(..) {
            let block = |contents: &str| {
                prompt::block(&attachment.name, attachment.id.as_deref(), contents)
            };
            match (attachment.image, attachment.inline) {
                (Some(image), _) => images.push(image),
                (None, Some(InlineText::Document(document))) => {
                    let contents = document.contents(&text, &room);
                    room.take(contents.len());
                    blocks.push(block(&contents));
                }
                (None, Some(InlineText::Sent(sent))) => blocks.push(sent),
                (None, Some(InlineText::Skipped(reason))) => {
                    references.push(format!(
                        "(Attachment `{}` was not included: {reason}.)",
                        attachment.name
                    ));
                }
                (None, None) => {
                    let path = attachment
                        .path
                        .strip_prefix(&cwd)
                        .unwrap_or(&attachment.path);
                    references.push(mention::file_reference(&path.display().to_string()));
                }
            }
        }
        let message = if references.is_empty() {
            text
        } else {
            // What is said of files (chat mode) gets paragraphs; `@path`s share a line.
            let separator = if self.session.read(cx).is_local_code() {
                " "
            } else {
                "\n\n"
            };
            format!("{}\n\n{text}", references.join(separator))
                .trim()
                .to_owned()
        };

        let message = prompt::join(blocks.iter().map(String::as_str), &message);

        self.session.update(cx, |session, cx| {
            session.submit(message, images, follow_up, cx);
        });
        self.clear(window, cx);
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.attachments.clear();
        self.history.reset();
        self.mention = None;
        self.suggestions = SuggestionList::default();
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    fn send_follow_up(&mut self, _: &SendFollowUp, window: &mut Window, cx: &mut Context<Self>) {
        self.submit(true, window, cx);
    }

    fn interrupt(&mut self, _: &Interrupt, _: &mut Window, cx: &mut Context<Self>) {
        if self.mention.take().is_some() {
            cx.notify();
            return;
        }
        // Also while a prompt is on its way or waits to be sent, not only during a run.
        if self.session.read(cx).is_busy() {
            self.session.update(cx, |session, cx| session.interrupt(cx));
        } else {
            cx.propagate();
        }
    }

    fn dequeue(&mut self, _: &Dequeue, _: &mut Window, cx: &mut Context<Self>) {
        self.session.update(cx, |session, cx| session.dequeue(cx));
    }

    fn cycle_thinking(&mut self, _: &CycleThinking, _: &mut Window, cx: &mut Context<Self>) {
        self.session
            .update(cx, |session, cx| session.cycle_thinking_level(cx));
    }

    pub fn open_context_breakdown(&mut self, cx: &mut Context<Self>) {
        self.context_open = true;
        cx.notify();
    }

    pub fn close_context_breakdown(&mut self, cx: &mut Context<Self>) {
        self.context_open = false;
        cx.notify();
    }

    /// The attach picker, whose index lists the folder's files.
    pub(crate) fn file_picker(&self) -> Entity<ListState<FilePicker>> {
        self.picker.clone()
    }

    /// Lists the folder's files again (e.g. after a turn that may have made some).
    pub fn refresh_file_index(&mut self, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        if session.has_folder_tools() && !session.is_idle() {
            file_picker::refresh_index(&self.picker, cx);
        }
    }
}

fn merge_restored(restored: &str, draft: &str, replace: bool) -> String {
    let (restored, draft) = (restored.trim_end(), draft.trim());
    if replace || draft.is_empty() {
        restored.to_owned()
    } else if restored.is_empty() {
        draft.to_owned()
    } else {
        format!("{restored}\n\n{draft}")
    }
}
