//! `PiSession`: one pi process and the live state derived from it.
//!
//! This entity is the only place the GUI talks to pi. It spawns `pi --mode rpc`,
//! pumps its events into the [`Transcript`] reducer, and exposes pi's commands as
//! methods. Views observe it and render; they never hold protocol state.

mod branches;
mod commands;
mod events;
#[cfg(all(test, unix))]
mod fake_pi_tests;
mod prompts;
mod spawn;
#[cfg(test)]
mod tests;
mod web;

pub use deepsearch::config::Mode as WebMode;
use deepsearch::effort::Effort;
use pi_sessions::Mode;
use remote::HostId;
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui_kit::{Context, EventEmitter, Task};
use pi_rpc::protocol::{
    AgentMessage, CompactionReason, ContentBlock, Disposition, ExtensionUiAnswer,
    ExtensionUiMethod, ExtensionUiRequest, ImageContent, MessageContent, Model, NotifyKind,
    SessionState, SessionStats, SlashCommand, StreamingBehavior, ThinkingLevel,
};
use pi_rpc::{ClientEvent, PiClient, PiProcess, RpcError, SpawnOptions};
use pi_sessions::prompt;
use transcript::rate::{RateMeter, RateView};
use transcript::{BashStatus, InFlight, NoticeKind, RunStatus, Transcript};

use crate::app::config::AppConfig;
use crate::pi::queued::QueuedPrompts;
use crate::pi::recall::{Recall, Snapshot};
use shell_env::ChildEnv;

#[allow(clippy::wildcard_imports)]
pub(crate) use spawn::*;

/// Where the pi process is in its life.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lifecycle {
    /// A placeholder with no pi process (the welcome screen before any session is open).
    Idle,
    Starting,
    Ready,
    Exited {
        message: String,
    },
}

/// A teammate's conversation, shown read only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theirs {
    /// The project it is in.
    pub project: String,
    /// Who had it (their name, else their email).
    pub author: String,
}

/// What a view may want to react to.
#[derive(Debug, Clone)]
pub enum SessionEvent {
    /// Transcript items were appended or changed.
    TranscriptChanged,
    /// Model, thinking level, stats, title or lifecycle changed.
    MetaChanged,
    /// pi reported (or changed) the session file; the sidebar should refresh.
    SessionFileChanged,
    /// The agent finished all automatic work.
    Settled,
    /// An extension asks the user something; answer with [`PiSession::answer_dialog`].
    Dialog(ExtensionUiRequest),
    /// Replace the composer's text (an extension's `set_editor_text`).
    SetEditorText(String),
    /// Give messages back to the composer: queued ones restored by Esc / Alt+Up, prompts
    /// that could not be sent, or a message to edit. `replace` swaps out the draft;
    /// otherwise the restored text goes before it, so nothing typed is lost.
    RestoreToEditor {
        text: String,
        images: Vec<ImageContent>,
        replace: bool,
    },
    Notify {
        kind: NotifyKind,
        message: String,
    },
    /// [`PiSession::is_busy`] changed.
    BusyChanged,
    /// The `monitor` tool's watchers changed (see [`PiSession::watchers`]).
    WatchersChanged,
    /// pi switched to another session file in the same process (fork, clone): the transcript
    /// was replaced, not appended to.
    Reloaded,
}

/// What to do with the message a branch starts from (see [`PiSession::fork_at`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterFork {
    /// Put it in the composer to edit and send.
    Edit,
    /// Send it again as it was (retry).
    Resend,
    /// Leave it out: the branch ends before it.
    Keep,
}

/// How long events pi sent before an answer (or before it stopped) may take to be handled after
/// it.
const EVENT_GRACE: Duration = Duration::from_secs(1);

/// A prompt waiting to be sent to pi.
struct PendingPrompt {
    text: String,
    images: Vec<ImageContent>,
    /// Queue it behind the current run (Alt+Enter) instead of steering it (Enter).
    follow_up: bool,
}

/// The prompt pi has not answered yet. It is kept to give it back if pi refuses it.
struct Sending {
    prompt: PendingPrompt,
    /// [`PiSession::runs_started`] when it was sent.
    runs_before: u64,
    /// Nothing was said in the conversation before it: it names it once pi accepts it.
    first: bool,
}

/// Compaction outside a run.
#[derive(Default)]
struct Compaction {
    /// `/compact` was sent and pi has not answered yet.
    sent: bool,
    /// pi compacts (`/compact`, or an extension asked for it) and refuses prompts meanwhile.
    running: bool,
    /// How many ended so far.
    ended: u64,
}

pub struct PiSession {
    /// The SSH host pi runs on, or `None` for this computer.
    host: Option<HostId>,
    mode: Mode,
    cwd: PathBuf,
    resumed_from: Option<PathBuf>,
    /// The project this conversation is part of (see [`crate::projects`]): local sessions only.
    project: Option<String>,
    /// What the agent wrote in the run under way, for a project whose files join by themselves.
    made: crate::projects::files::Made,
    /// A teammate's conversation in a shared project: shown, never run.
    theirs: Option<Theirs>,
    process: Option<PiProcess>,
    client: Option<PiClient>,
    lifecycle: Lifecycle,
    transcript: Transcript,
    /// The run's reply and tools that pi has not saved yet, for a side chat.
    in_flight: InFlight,
    /// How fast the model writes, for the tokens-per-second pill.
    rate: RateMeter,
    state: Option<SessionState>,
    models: Vec<Model>,
    /// All levels pi offers for the model; see [`Self::thinking_levels`].
    thinking_levels: Vec<ThinkingLevel>,
    stats: Option<SessionStats>,
    commands: Vec<SlashCommand>,
    /// `setStatus` entries from extensions, shown in the status line.
    extension_status: BTreeMap<String, String>,
    /// `setWidget` blocks from extensions, shown above the composer.
    widgets: BTreeMap<String, Vec<String>>,
    /// The `monitor` tool's watchers, from its own widget (see [`sandbox::monitor`]).
    watchers: Option<sandbox::monitor::State>,
    /// The Watchers tab opened by itself for this session's first watcher.
    watchers_opened: bool,
    /// Prompts not yet sent: pi gets one at a time, each after the previous was accepted, so a
    /// second message never arrives while pi still thinks it is idle (it would start a second
    /// run or be refused as busy).
    outbox: VecDeque<PendingPrompt>,
    /// A suggested local model is starting, so prompts wait for it (see [`crate::models::local`]).
    /// `Some(false)` once it could not start: then they go to pi, which says what is wrong.
    local_model: Option<bool>,
    /// The prompt that was sent and that pi has not answered yet.
    sending: Option<Sending>,
    /// The prompts in pi's queue, for their images.
    queued: QueuedPrompts,
    /// `clear_queue` commands pi has not answered yet. The queue updates they cause don't
    /// mean that messages were delivered.
    clearing_queue: usize,
    /// pi said it started a run whose first event has not arrived yet (until then,
    /// `transcript.is_running()` is still false). Responses and events travel separately, so
    /// the run may also have started (and even ended) before the response is handled: see
    /// `runs_started`.
    awaiting_start: bool,
    /// `agent_start` events seen so far.
    runs_started: u64,
    compaction: Compaction,
    /// [`Self::is_busy`] as last reported with [`SessionEvent::BusyChanged`].
    reported_busy: bool,
    /// `(provider, model id)` to switch to once pi has started (after adding a model).
    pending_model: Option<(String, String)>,
    /// The model and thinking level of the conversation a side chat came from, set once pi
    /// has started where they differ from what pi restored.
    inherited: Option<Inherited>,
    _event_pump: Task<()>,
    /// The resumed session's history as read from its file, shown until pi answers.
    preview: Preview,
    /// What the composer shows before pi answers (see [`crate::pi::recall`]).
    early: Early,
    _preview_task: Task<()>,
    /// Where automatic naming is (see [`crate::naming`]).
    naming: Naming,
    _naming_task: Task<()>,
    /// Starts pi once the login shell's environment is known and, on a host, its settings for
    /// this computer's models are written.
    _start_task: Task<()>,
}

/// What the composer shows before pi has answered.
#[derive(Default)]
struct Early {
    /// The model and thinking level pi had for this conversation last time, or that its file
    /// selected.
    shown: Option<(Option<Model>, Option<ThinkingLevel>)>,
    /// `shown` is what pi said about this very conversation.
    exact: bool,
    /// pi reported the web search statuses itself.
    web_reported: bool,
}

/// The model (`provider`, `id`) and thinking level a side chat takes over.
type Inherited = (Option<(String, String)>, Option<ThinkingLevel>);

/// A side chat's file, written and ready to open ([`PiSession::side_chat`]).
#[derive(Debug, Clone)]
pub struct SideChatStart {
    pub cwd: PathBuf,
    /// The new session file (on `host` for a remote session).
    pub file: PathBuf,
    pub host: Option<HostId>,
    /// The original's model (`provider`, `id`) and thinking level, to take over.
    pub model: Option<(String, String)>,
    pub thinking_level: Option<ThinkingLevel>,
    /// The prompts it took over (shown folded).
    pub inherited_prompts: usize,
}

/// Automatic naming looks at the first prompt only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Naming {
    /// pi accepted no prompt yet.
    NotYet,
    /// Started, skipped or not wanted; later prompts never name the conversation.
    Considered,
}

/// Whether the transcript shows a preview read from the session file (see
/// [`pi_sessions::branch`]) and whether pi's own history has arrived since.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Preview {
    #[default]
    None,
    /// Being read in the background (a long file).
    Reading,
    Shown,
    /// pi's history arrived: a late preview must not replace it.
    Superseded,
}

impl EventEmitter<SessionEvent> for PiSession {}

impl PiSession {
    /// Starts pi in `cwd`, resuming `session_file` when given; on `host` (a saved SSH host)
    /// pi runs on that machine and `cwd` / `session_file` are paths there.
    pub fn new(
        cwd: PathBuf,
        session_file: Option<PathBuf>,
        host: Option<HostId>,
        cx: &mut Context<Self>,
    ) -> Self {
        let config = cx.global::<AppConfig>().clone();
        let saved = saved_host(host.as_ref(), cx);
        // pi on a host uses this computer's models once the host's settings for them are
        // written; when they must be written first, pi starts after that.
        let hosts = cx
            .try_global::<crate::hosts::HostsHandle>()
            .map(|hosts| hosts.0.clone());
        let remote_env = match (&host, hosts) {
            (Some(id), Some(hosts)) => hosts.update(cx, |hosts, cx| hosts.session_env(id, cx)),
            _ => Ok(Vec::new()),
        };
        // Remote sessions are always Code (see `spawn_options`).
        let mode = match saved {
            Some(_) => Mode::Code,
            None => config.mode_of(&cwd),
        };
        if mode == Mode::Chat
            && let Err(error) = std::fs::create_dir_all(&cwd)
        {
            log::warn!(
                "could not create the chat folder {}: {error}",
                cwd.display()
            );
        }

        // A resumed conversation is in the project that lists it; a new one in the project the
        // window started it for.
        let project = match (&host, &session_file) {
            (Some(_), _) => None,
            (None, Some(file)) => cx
                .try_global::<crate::projects::Projects>()
                .and_then(|projects| projects.of(file, None).map(|project| project.id.clone())),
            (None, None) => crate::projects::Projects::take_next(cx),
        };
        let mut this = Self {
            host,
            resumed_from: session_file,
            project,
            ..Self::blank(cwd, mode, Lifecycle::Starting)
        };
        this.recall_early(cx);
        this.show_preview(cx);
        match remote_env {
            Ok(env) if config.child_env.ready().is_some() => this.start(&env, cx),
            remote_env => {
                this._start_task = cx.spawn(async move |this, cx| {
                    let env = match remote_env {
                        Ok(env) => env,
                        Err(link) => link.await,
                    };
                    config.child_env.wait().await;
                    let _ = this.update(cx, |this, cx| {
                        this.start(&env, cx);
                        cx.emit(SessionEvent::MetaChanged);
                    });
                });
            }
        }
        this
    }

    /// Starts pi (on a host with `remote_env`) with the login shell's environment, which must
    /// be ready.
    fn start(&mut self, remote_env: &[(String, String)], cx: &mut Context<Self>) {
        let config = cx.global::<AppConfig>().clone();
        let saved = saved_host(self.host.as_ref(), cx);
        let (mut options, _) = session_options(
            &config,
            &self.cwd,
            self.resumed_from.as_deref(),
            saved.as_ref(),
            remote_env,
            &ToolSwitches::current(cx),
        );
        if let Some(project) = &self.project {
            crate::projects::spawn_args(cx, project, &mut options);
        }
        self.start_process(&options, cx);
    }

    /// Starts pi with `options` and follows its events.
    fn start_process(&mut self, options: &SpawnOptions, cx: &mut Context<Self>) {
        let this = self;
        match PiProcess::spawn(options) {
            Ok((process, events)) => {
                log::info!("started {}", this.pi_label(process.pid()));
                this.client = Some(process.client().clone());
                this.process = Some(process);
                this._event_pump = cx.spawn(async move |this, cx| {
                    while let Ok(first) = events.recv().await {
                        // Drain what is already buffered so a burst of deltas costs one update.
                        let mut batch = vec![first];
                        while batch.len() < 512 {
                            match events.try_recv() {
                                Ok(event) => batch.push(event),
                                Err(_) => break,
                            }
                        }
                        let alive = this.update(cx, |this, cx| {
                            for event in batch {
                                this.handle(event, cx);
                            }
                            this.report_busy(cx);
                            cx.emit(SessionEvent::TranscriptChanged);
                            cx.notify();
                        });
                        if alive.is_err() {
                            break;
                        }
                    }
                });
                this.initialize(cx);
            }
            Err(error) => {
                let message = start_error(options, &error);
                // An empty chat shows the message itself; a preview shown meanwhile hides it.
                this._preview_task = Task::ready(());
                if !this.transcript.items().is_empty() {
                    this.push_notice(NoticeKind::Error, message.clone(), cx);
                }
                this.lifecycle = Lifecycle::Exited { message };
                this.return_outbox(cx);
                cx.notify();
            }
        }
    }

    /// A placeholder without a pi process: nothing runs, nothing is read from disk. Shown
    /// (behind the welcome screen) until the user opens or starts a session.
    pub fn idle(cwd: PathBuf, mode: Mode) -> Self {
        Self::blank(cwd, mode, Lifecycle::Idle)
    }

    /// A session in `cwd` that has nothing yet: the starting state of every one.
    fn blank(cwd: PathBuf, mode: Mode, lifecycle: Lifecycle) -> Self {
        Self {
            host: None,
            mode,
            cwd,
            resumed_from: None,
            project: None,
            made: crate::projects::files::Made::default(),
            theirs: None,
            process: None,
            client: None,
            lifecycle,
            transcript: Transcript::new(),
            in_flight: InFlight::default(),
            rate: RateMeter::default(),
            state: None,
            models: Vec::new(),
            thinking_levels: Vec::new(),
            stats: None,
            commands: Vec::new(),
            extension_status: BTreeMap::new(),
            widgets: BTreeMap::new(),
            watchers: None,
            watchers_opened: false,
            outbox: VecDeque::new(),
            local_model: None,
            sending: None,
            queued: QueuedPrompts::default(),
            clearing_queue: 0,
            awaiting_start: false,
            runs_started: 0,
            compaction: Compaction::default(),
            reported_busy: false,
            pending_model: None,
            inherited: None,
            _event_pump: Task::ready(()),
            preview: Preview::None,
            early: Early::default(),
            _preview_task: Task::ready(()),
            naming: Naming::NotYet,
            _naming_task: Task::ready(()),
            _start_task: Task::ready(()),
        }
    }

    /// A placeholder of a session on `host`.
    #[cfg(test)]
    pub fn idle_on_host(host: HostId) -> Self {
        Self {
            host: Some(host),
            ..Self::idle(PathBuf::from("/srv"), Mode::Code)
        }
    }

    pub fn is_idle(&self) -> bool {
        self.lifecycle == Lifecycle::Idle
    }

    /// A teammate's conversation (`file`, of project `project`, by `author`): its history is
    /// shown; pi never runs it.
    pub fn theirs(file: PathBuf, project: String, author: String, cx: &mut Context<Self>) -> Self {
        let cwd = file
            .parent()
            .map_or_else(std::env::temp_dir, Path::to_path_buf);
        let mut this = Self::idle(cwd, Mode::Chat);
        this.resumed_from = Some(file);
        this.theirs = Some(Theirs { project, author });
        this.show_preview(cx);
        this
    }

    /// Whose conversation this is, when it is a teammate's.
    pub fn their(&self) -> Option<&Theirs> {
        self.theirs.as_ref()
    }

    // ---- reads ---------------------------------------------------------------

    pub fn cwd(&self) -> &Path {
        &self.cwd
    }

    /// The SSH host this session runs on (`None`: this computer).
    pub fn host(&self) -> Option<&HostId> {
        self.host.as_ref()
    }

    /// A Code session on this computer (its folder is a local path).
    pub fn is_local_code(&self) -> bool {
        self.host.is_none() && self.mode == Mode::Code
    }

    /// A Code session, here or on an SSH host: it has a project folder, so the terminal,
    /// diff and files panels and the file picker apply.
    pub fn has_folder_tools(&self) -> bool {
        self.mode == Mode::Code
    }

    /// Chat sessions have no tools and no project folder.
    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn lifecycle(&self) -> &Lifecycle {
        &self.lifecycle
    }

    pub fn transcript(&self) -> &Transcript {
        &self.transcript
    }

    /// The tokens-per-second pill's content at `now`.
    pub fn token_rate(&self, now: Instant, cx: &gpui_kit::App) -> Option<RateView> {
        let rates = cx.try_global::<crate::pi::token_rates::TokenRates>()?;
        self.rate.view(now, &rates.0)
    }

    pub fn is_running(&self) -> bool {
        self.transcript.is_running()
    }

    /// Whether a shell command (`!cmd`) is running.
    pub fn is_bash_running(&self) -> bool {
        self.transcript.is_bash_running()
    }

    /// Whether the conversation is being compacted, in a run or between runs.
    pub fn is_compacting(&self) -> bool {
        self.holds_prompts() || *self.transcript.status() == RunStatus::Compacting
    }

    /// Whether the transcript ends with the working row.
    pub fn shows_working(&self) -> bool {
        self.is_running() || self.is_compacting()
    }

    /// What the working row says.
    pub fn working_status(&self) -> RunStatus {
        if self.is_compacting() {
            RunStatus::Compacting
        } else {
            self.transcript.status().clone()
        }
    }

    /// Whether something visible goes on that Esc and the stop button end.
    pub fn can_stop(&self) -> bool {
        self.shows_working() || self.is_bash_running()
    }

    /// Whether this session has work in flight: a run, a shell command, compaction, prompts
    /// waiting to be sent, or a prompt pi accepted but has not started showing yet. A busy chat
    /// must stay alive when the user switches away, or its messages are lost.
    pub fn is_busy(&self) -> bool {
        matches!(self.lifecycle, Lifecycle::Starting | Lifecycle::Ready)
            && (self.agent_busy() || self.is_bash_running())
    }

    /// [`Self::is_busy`] without shell commands.
    fn agent_busy(&self) -> bool {
        self.shows_working()
            || self.sending.is_some()
            || self.awaiting_start
            || !self.outbox.is_empty()
    }

    pub fn model(&self) -> Option<&Model> {
        match (&self.state, &self.early.shown) {
            (Some(state), _) => state.model.as_ref(),
            (None, Some((model, _))) => model.as_ref(),
            (None, None) => None,
        }
    }

    pub fn models(&self) -> &[Model] {
        &self.models
    }

    /// The thinking level, as the one of [`Self::thinking_levels`] that does the same.
    pub fn thinking_level(&self) -> Option<ThinkingLevel> {
        let level = self
            .transcript
            .thinking_level()
            .or_else(|| self.state.as_ref().map(|state| state.thinking_level))
            .or_else(|| self.early.shown.as_ref().and_then(|(_, level)| *level))?;
        Some(self.shown_thinking_level(level))
    }

    /// The one of [`Self::thinking_levels`] that does the same as `level`.
    pub fn shown_thinking_level(&self, level: ThinkingLevel) -> ThinkingLevel {
        match self.model() {
            Some(model) => model.shown_thinking_level(level, &self.thinking_levels),
            None => level,
        }
    }

    /// The thinking levels that differ on the model.
    pub fn thinking_levels(&self) -> Vec<ThinkingLevel> {
        match self.model() {
            Some(model) => model.distinct_thinking_levels(&self.thinking_levels),
            None => self.thinking_levels.clone(),
        }
    }

    /// All levels pi accepts, also those that do the same as another on the model.
    pub fn accepted_thinking_levels(&self) -> &[ThinkingLevel] {
        &self.thinking_levels
    }

    pub fn commands(&self) -> &[SlashCommand] {
        &self.commands
    }

    pub fn widgets(&self) -> &BTreeMap<String, Vec<String>> {
        &self.widgets
    }

    /// The `monitor` tool's watchers, running and recently ended; `None` before the first.
    pub fn watchers(&self) -> Option<&sandbox::monitor::State> {
        self.watchers.as_ref()
    }

    /// Whether a watcher runs or a wake-up waits: pi must stay alive for it, also in the
    /// background.
    pub fn is_watching(&self) -> bool {
        matches!(self.lifecycle, Lifecycle::Starting | Lifecycle::Ready)
            && self
                .watchers
                .as_ref()
                .is_some_and(sandbox::monitor::State::is_active)
    }

    /// True once, when this session's first watcher started: the Watchers tab opens by itself
    /// then, and stays as the user leaves it afterwards.
    pub fn take_watchers_opening(&mut self) -> bool {
        let first = !self.watchers_opened && self.is_watching();
        self.watchers_opened |= first;
        first
    }

    /// Stops watcher `id` through the extension's command, which runs even mid-turn.
    pub fn stop_watcher(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let command = sandbox::monitor::stop_command(id);
        cx.spawn(async move |this, cx| {
            let result = client
                .prompt(command, Vec::new(), Some(StreamingBehavior::FollowUp))
                .await;
            if let Err(error) = result {
                let _ = this.update(cx, |this, cx| this.report(&error, cx));
            }
        })
        .detach();
    }

    pub fn extension_status(&self) -> &BTreeMap<String, String> {
        &self.extension_status
    }

    /// The project this conversation is part of, by its id.
    pub fn project(&self) -> Option<&str> {
        self.project.as_deref()
    }

    /// Lists a new conversation in its project, once pi has its file (after its first
    /// message).
    fn join_project(&self, cx: &mut Context<Self>) {
        if let (Some(project), Some(file)) = (&self.project, self.session_file()) {
            crate::projects::Projects::add_session(cx, project, &file);
        }
    }

    pub fn session_file(&self) -> Option<PathBuf> {
        self.state
            .as_ref()
            .and_then(|state| state.session_file.as_ref().map(PathBuf::from))
            .or_else(|| self.resumed_from.clone())
    }

    pub fn title(&self) -> Option<String> {
        self.transcript
            .session_name()
            .map(str::to_owned)
            .or_else(|| {
                self.state
                    .as_ref()
                    .and_then(|state| state.session_name.clone())
            })
            .filter(|name| !name.is_empty() && name != "New thread")
    }

    /// The name to show: pi's session name, else the first prompt's first line.
    pub fn display_title(&self) -> Option<String> {
        self.title().or_else(|| {
            self.transcript
                .items()
                .iter()
                .find_map(|item| match &item.kind {
                    transcript::ItemKind::User(user) => {
                        user.title().map(|line| line.chars().take(80).collect())
                    }
                    _ => None,
                })
        })
    }

    pub fn is_empty(&self) -> bool {
        self.transcript.items().is_empty() && self.outbox.is_empty()
    }

    /// Whether nothing was sent in this conversation yet. pi writes a session's file with its
    /// first message, so a new one is not in the sidebar and has no file to resume.
    pub fn is_new(&self) -> bool {
        // A branch that starts before the first message is new too, unlike what it came from.
        let resumed = self.resumed_from.is_some() && self.session_file() == self.resumed_from;
        !resumed
            && !self.is_idle()
            && !self.is_busy()
            && self.outbox.is_empty()
            && self.transcript.items().iter().all(|item| {
                use transcript::ItemKind::{Bash, Notice};
                matches!(item.kind, Bash { .. } | Notice(_))
            })
    }

    /// Context-window usage as `(used tokens, window)`, live while streaming.
    pub fn context_usage(&self) -> Option<(u64, u64)> {
        let window = self
            .stats
            .as_ref()
            .and_then(|stats| stats.context_usage.as_ref())
            .map(|usage| usage.context_window)
            .filter(|window| *window > 0)
            .or_else(|| self.model().map(|model| model.context_window))?;
        let live = self
            .is_running()
            .then(|| self.transcript.last_usage())
            .flatten();
        let used = match live {
            Some(usage) => usage.total_tokens,
            None => self
                .stats
                .as_ref()
                .and_then(|stats| stats.context_usage.as_ref())
                .and_then(|usage| usage.tokens)
                .unwrap_or(0),
        };
        Some((used, window))
    }

    pub fn stats(&self) -> Option<&SessionStats> {
        self.stats.as_ref()
    }

    pub fn total_cost(&self) -> Option<f64> {
        self.stats.as_ref().map(|stats| stats.cost)
    }

    // ---- internals -----------------------------------------------------------

    /// Runs a command, surfacing failures in the transcript.
    fn run<F>(&mut self, cx: &mut Context<Self>, command: F)
    where
        F: AsyncFnOnce(PiClient) -> Result<(), RpcError> + 'static,
    {
        let Some(client) = self.client.clone() else {
            self.push_notice(NoticeKind::Error, "pi is not running.", cx);
            return;
        };
        cx.spawn(async move |this, cx| {
            if let Err(error) = command(client).await {
                let _ = this.update(cx, |this, cx| this.report(&error, cx));
            }
        })
        .detach();
    }

    fn report(&mut self, error: &RpcError, cx: &mut Context<Self>) {
        log::warn!("pi command failed: {error}");
        let text = match error {
            RpcError::Rejected { message, .. } => message.clone(),
            other => other.to_string(),
        };
        self.push_notice(NoticeKind::Error, text, cx);
    }
}

/// Why pi didn't start. A folder that is gone fails like a missing program (both are "No such
/// file or directory"), so it is looked at first: a session whose folder was moved or deleted
/// shouldn't send the user looking for pi.
fn start_error(options: &SpawnOptions, error: &std::io::Error) -> String {
    if !options.cwd.is_dir() {
        return format!(
            "This session's folder, {}, no longer exists: it was moved or deleted. Start a new \
             session in another folder, or put the folder back and restart pi.",
            options.cwd.display()
        );
    }
    format!(
        "Could not start `{}`: {error}. Is pi installed and on your PATH? \
         (Set PISTACHIO_PI_BIN to override.)",
        options.program.display()
    )
}

/// The saved SSH host `host` with the `pi` to run there.
fn saved_host(host: Option<&HostId>, cx: &gpui_kit::App) -> Option<remote::SavedHost> {
    let id = host?;
    let hosts = cx.try_global::<crate::hosts::HostsHandle>()?.0.read(cx);
    let mut saved = hosts.get(id).cloned()?;
    // Prefer the exact path the probe found (conda / nvm installs may only be on an
    // interactive shell's PATH; pistachio's own install is not on PATH at all).
    saved.pi_command = hosts.pi_command(id);
    Some(saved)
}
