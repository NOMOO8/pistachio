//! What pi says: the early guesses, the preview, start-up and events.

use super::web::web_status;
use super::*;

/// Extension statuses the composer shows, remembered with the conversation (see
/// [`crate::pi::recall`]).
const RECALLED_STATUS: [&str; 2] = [deepsearch::STATUS_KEY, deepsearch::EFFORT_KEY];

/// Session files up to this size are read as the conversation opens (a few milliseconds),
/// longer ones in the background.
const SYNC_PREVIEW_BYTES: u64 = 4 * 1024 * 1024;

impl PiSession {
    /// Shows what pi said about this conversation's composer last time (its model, thinking
    /// level, context usage, web search mode, its folder's commands) until pi answers again.
    pub(super) fn recall_early(&mut self, cx: &mut Context<Self>) {
        if self.host.is_some() {
            return;
        }
        let Some(early) = cx
            .try_global::<Recall>()
            .and_then(|recall| recall.early(&self.cwd, self.resumed_from.as_deref()))
        else {
            return;
        };
        self.models = early.models;
        self.commands = early.commands;
        // A conversation pi never answered for here: its folder's defaults until the preview
        // has read what the conversation itself selected (see `guess_early`).
        let exact = early.snapshot.is_some();
        let Some(snapshot) = early.snapshot.or(early.defaults) else {
            return;
        };
        self.thinking_levels = snapshot.thinking_levels;
        self.stats = snapshot.stats.filter(|_| exact);
        self.extension_status = snapshot.status;
        self.early.shown = Some((
            snapshot
                .model
                .filter(|_| exact || self.resumed_from.is_none()),
            snapshot.thinking_level,
        ));
        self.early.exact = exact;
    }

    /// For a resumed conversation pi never answered for here: the model, thinking level and
    /// web search mode its file selected, as pi restores them (a model only when pi listed
    /// it before, so it is known to be usable).
    pub(super) fn guess_early(&mut self, selection: &pi_sessions::branch::Selection) {
        if self.early.exact || self.state.is_some() {
            return;
        }
        if self.mode == Mode::Chat && !self.early.web_reported {
            self.extension_status = web_status(&selection.custom, &self.extension_status);
        }
        let model = selection.model.as_ref().and_then(|(provider, id)| {
            self.models
                .iter()
                .find(|model| model.provider == *provider && model.id == *id)
                .cloned()
        });
        let Some(model) = model else {
            return;
        };
        let defaults = self.early.shown.as_ref().and_then(|(_, level)| *level);
        let level = selection
            .thinking_level
            .as_deref()
            .and_then(|level| serde_json::from_value(serde_json::json!(level)).ok())
            .or(defaults)
            .map(|level| {
                if model.reasoning {
                    level
                } else {
                    ThinkingLevel::Off
                }
            });
        self.early.shown = Some((Some(model), level));
    }

    /// Remembers what pi says about this conversation's composer, to show it at once when
    /// the conversation (or, when `new`, a new one in this folder) is opened again.
    pub(super) fn remember(&self, new: bool, cx: &mut Context<Self>) {
        let (None, Some(state)) = (&self.host, &self.state) else {
            return;
        };
        let snapshot = Snapshot {
            model: state.model.clone(),
            thinking_level: Some(state.thinking_level),
            thinking_levels: self.thinking_levels.clone(),
            stats: self.stats.clone(),
            status: self
                .extension_status
                .iter()
                .filter(|(key, _)| RECALLED_STATUS.contains(&key.as_str()))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        };
        // A new conversation's file has nothing in it until the first message.
        let file = self.session_file().filter(|_| !self.is_new());
        Recall::update(cx, |recall| {
            recall.remember(
                &self.cwd,
                file.as_deref(),
                new,
                &self.models,
                &self.commands,
                snapshot,
            )
        });
    }

    /// Shows a resumed local session's history right away, read from its file on the
    /// background executor, instead of waiting a second or so for pi to start and send it.
    /// pi's history replaces the preview when it arrives, unless they are the same.
    pub(super) fn show_preview(&mut self, cx: &mut Context<Self>) {
        let (None, Some(file)) = (&self.host, self.resumed_from.clone()) else {
            return;
        };
        // Read right away when it takes a few milliseconds, so the conversation's first
        // frame already shows its history: read later, that frame would be empty.
        let small = std::fs::metadata(&file).is_ok_and(|meta| meta.len() <= SYNC_PREVIEW_BYTES);
        if small {
            let (messages, selection) = read_preview(&file);
            self.apply_preview(messages, selection, cx);
            return;
        }
        self.preview = Preview::Reading;
        self._preview_task = cx.spawn(async move |this, cx| {
            let (messages, selection) = cx
                .background_executor()
                .spawn(async move { read_preview(&file) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.preview == Preview::Reading {
                    this.preview = Preview::None;
                }
                this.apply_preview(messages, selection, cx);
                cx.emit(SessionEvent::MetaChanged);
                cx.emit(SessionEvent::Reloaded);
                cx.notify();
            });
        });
    }

    pub(super) fn apply_preview(
        &mut self,
        messages: Option<Vec<AgentMessage>>,
        selection: Option<pi_sessions::branch::Selection>,
        cx: &mut Context<Self>,
    ) {
        if let Some(selection) = selection {
            self.guess_early(&selection);
        }
        let Some(messages) = messages else {
            return;
        };
        if self.preview != Preview::None {
            return;
        }
        let notices = self.notices();
        self.transcript = Transcript::from_messages(&messages);
        for notice in notices {
            self.transcript.push_notice(notice.kind, notice.text);
        }
        self.preview = Preview::Shown;
        cx.notify();
    }

    /// Whether this is a resumed conversation whose history has not arrived yet (it shows
    /// nothing rather than a new conversation's greeting).
    pub fn loads_history(&self) -> bool {
        self.resumed_from.is_some()
            && self.transcript.items().is_empty()
            && matches!(self.lifecycle, Lifecycle::Starting)
    }

    /// Notices in the transcript (e.g. an extension that failed to load while pi started).
    pub(super) fn notices(&self) -> Vec<transcript::Notice> {
        self.transcript
            .items()
            .iter()
            .filter_map(|item| match &item.kind {
                transcript::ItemKind::Notice(notice) => Some(notice.clone()),
                _ => None,
            })
            .collect()
    }

    /// Without the models that a host's pi lists and this computer does not have.
    pub(super) fn usable(&self, mut models: Vec<Model>, cx: &gpui_kit::App) -> Vec<Model> {
        let hosts = cx.try_global::<crate::hosts::HostsHandle>();
        if let (Some(id), Some(hosts)) = (&self.host, hosts)
            && let Some(served) = hosts.0.read(cx).served_models(id)
        {
            models.retain(|model| served.usable(&model.provider, &model.id));
        }
        models
    }

    pub(super) fn initialize(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let resumed = self.resumed_from.is_some();
        cx.spawn(async move |this, cx| {
            let state = client.get_state().await;
            let models = client.get_available_models().await.unwrap_or_default();
            let levels = client
                .get_available_thinking_levels()
                .await
                .unwrap_or_default();
            let messages = if resumed {
                client.get_messages().await.ok()
            } else {
                None
            };
            let stats = client.get_session_stats().await.ok();
            let commands = client.get_commands().await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                match state {
                    Ok(state) => {
                        this.state = Some(state);
                        this.lifecycle = Lifecycle::Ready;
                    }
                    Err(error) => {
                        // Unless its disconnect said so already.
                        if !matches!(this.lifecycle, Lifecycle::Exited { .. }) {
                            log::warn!("pi did not answer when starting: {error}");
                            this.log_exit();
                        }
                        this.lifecycle = Lifecycle::Exited {
                            message: this.exit_message(&error),
                        };
                        this.return_outbox(cx);
                    }
                }
                this.models = this.usable(models, cx);
                this.thinking_levels = levels;
                this.stats = stats;
                this.commands = commands;
                let mut replaced = false;
                if let Some(messages) = messages {
                    let name = this.transcript.session_name().map(str::to_owned);
                    // Notices pi sent while starting (e.g. an extension that failed to load)
                    // stay visible after the history.
                    let notices = this.notices();
                    let mut fresh = Transcript::from_messages(&messages);
                    for notice in notices {
                        fresh.push_notice(notice.kind, notice.text);
                    }
                    // The preview from the file is usually exactly this: keep it, so the rows
                    // (and the scroll position) stay as they are.
                    let same =
                        this.preview == Preview::Shown && fresh.items() == this.transcript.items();
                    if !same {
                        this.transcript = fresh;
                        replaced = true;
                    }
                    this.preview = Preview::Superseded;
                    this.transcript.set_session_name(
                        name.or_else(|| this.state.as_ref().and_then(|s| s.session_name.clone())),
                    );
                }
                this.early.shown = None;
                this.remember(!resumed, cx);
                this.flush_outbox(cx);
                this.report_busy(cx);
                if this.lifecycle == Lifecycle::Ready {
                    this.apply_pending_model(cx);
                    this.apply_inherited(cx);
                }
                // A replaced transcript restarts item ids: rebuild every row.
                cx.emit(if replaced {
                    SessionEvent::Reloaded
                } else {
                    SessionEvent::TranscriptChanged
                });
                cx.emit(SessionEvent::MetaChanged);
                cx.notify();
            });
        })
        .detach();
    }

    /// `pi (pid 12) on this computer in ~/code`, or `on host spark in …`, for the log.
    pub(super) fn pi_label(&self, pid: u32) -> String {
        match &self.host {
            Some(host) => format!(
                "pi (pid {pid}) on host {} in {}",
                host.0,
                self.cwd.display()
            ),
            None => format!("pi (pid {pid}) on this computer in {}", self.cwd.display()),
        }
    }

    /// Logs that pi stopped without being asked to, and why as far as it can be told.
    pub(super) fn log_exit(&self) {
        if let Some(process) = &self.process {
            process.log_exit(self.pi_label(process.pid()));
        }
    }

    pub(super) fn exit_message(&self, error: &RpcError) -> String {
        let tail = self.process.as_ref().map_or_default(PiProcess::stderr_tail);
        let detail = tail
            .iter()
            .rev()
            .take(6)
            .rev()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        if detail.is_empty() {
            format!("pi stopped: {error}")
        } else {
            format!("pi stopped: {error}\n{detail}")
        }
    }

    pub(super) fn refresh_stats(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let stats = client.get_session_stats().await;
            let state = client.get_state().await;
            let _ = this.update(cx, |this, cx| {
                let old_file = this.session_file();
                if let Ok(stats) = stats {
                    this.stats = Some(stats);
                }
                if let Ok(state) = state {
                    this.state = Some(state);
                }
                this.remember(false, cx);
                if this.session_file() != old_file {
                    cx.emit(SessionEvent::SessionFileChanged);
                }
                cx.emit(SessionEvent::MetaChanged);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn handle(&mut self, event: ClientEvent, cx: &mut Context<Self>) {
        match event {
            ClientEvent::Event(event) => {
                let now = Instant::now();
                self.transcript.apply(&event, now);
                self.in_flight.apply(&event);
                if cx.has_global::<crate::pi::token_rates::TokenRates>() {
                    let rates = &mut cx.global_mut::<crate::pi::token_rates::TokenRates>().0;
                    if self.rate.apply(&event, now, rates) {
                        crate::pi::token_rates::TokenRates::save(cx);
                    }
                }
                self.made.apply(&event, &self.cwd);
                match *event {
                    pi_rpc::protocol::Event::AgentStart => {
                        self.runs_started += 1;
                        self.awaiting_start = false;
                        self.compaction.running = false;
                    }
                    pi_rpc::protocol::Event::QueueUpdate {
                        steering,
                        follow_up,
                    } => self.outgoing.queue_updated(&steering, &follow_up),
                    pi_rpc::protocol::Event::AgentSettled { .. } => {
                        self.awaiting_start = false;
                        self.outgoing.settled(self.transcript.queue().is_empty());
                        self.refresh_stats(cx);
                        // The files the run made join its project, if they do by themselves.
                        if let (Some(project), None) = (&self.project, &self.host) {
                            let made = std::mem::take(&mut self.made);
                            crate::projects::files::add_made(cx, project, &self.cwd, made);
                        }
                        cx.emit(SessionEvent::Settled);
                    }
                    pi_rpc::protocol::Event::CompactionStart {
                        reason: CompactionReason::Manual,
                    } => self.compaction.running = true,
                    pi_rpc::protocol::Event::CompactionEnd {
                        reason: CompactionReason::Manual,
                        ..
                    } => {
                        self.compaction.running = false;
                        self.compaction.ended += 1;
                        self.flush_outbox(cx);
                        self.refresh_stats(cx);
                    }
                    pi_rpc::protocol::Event::TurnEnd { .. }
                    | pi_rpc::protocol::Event::CompactionEnd { .. } => self.refresh_stats(cx),
                    pi_rpc::protocol::Event::SessionInfoChanged { .. } => {
                        cx.emit(SessionEvent::SessionFileChanged);
                        cx.emit(SessionEvent::MetaChanged);
                    }
                    _ => {}
                }
            }
            ClientEvent::ExtensionUi(request) => self.handle_extension_ui(request, cx),
            ClientEvent::ProtocolError { line, error } => {
                // The record itself stays out of the log file (debug isn't kept): it can hold
                // the conversation.
                log::warn!("undecodable pi record ({error}), {} bytes", line.len());
                log::debug!("undecodable pi record: {line}");
            }
            ClientEvent::Disconnected => {
                if matches!(self.lifecycle, Lifecycle::Starting | Lifecycle::Ready) {
                    self.log_exit();
                }
                let message = self.exit_message(&RpcError::Disconnected);
                self.transcript.force_settle(Instant::now());
                self.in_flight = InFlight::default();
                self.rate = RateMeter::default();
                if self.lifecycle == Lifecycle::Ready {
                    self.transcript
                        .push_notice(NoticeKind::Error, message.clone());
                }
                self.lifecycle = Lifecycle::Exited { message };
                self.client = None;
                // The watchers ended with pi.
                if self.watchers.take().is_some() {
                    cx.emit(SessionEvent::WatchersChanged);
                }
                self.outgoing.stopped(self.runs_started);
                self.awaiting_start = false;
                self.compaction.sent = false;
                self.compaction.running = false;
                self.return_outbox(cx);
                cx.emit(SessionEvent::MetaChanged);
            }
        }
    }

    pub(super) fn handle_extension_ui(
        &mut self,
        request: ExtensionUiRequest,
        cx: &mut Context<Self>,
    ) {
        match &request.method {
            ExtensionUiMethod::Notify {
                message,
                notify_type,
            } => {
                cx.emit(SessionEvent::Notify {
                    kind: *notify_type,
                    message: message.clone(),
                });
            }
            ExtensionUiMethod::SetStatus {
                status_key,
                status_text,
            } => {
                match status_text {
                    Some(text) => drop(
                        self.extension_status
                            .insert(status_key.clone(), text.clone()),
                    ),
                    None => drop(self.extension_status.remove(status_key)),
                }
                if RECALLED_STATUS.contains(&status_key.as_str()) {
                    self.early.web_reported = true;
                    if self.state.is_some() {
                        self.remember(false, cx);
                    }
                }
            }
            ExtensionUiMethod::SetWidget {
                widget_key,
                widget_lines,
                ..
            } if widget_key == sandbox::monitor::KEY => {
                self.watchers = widget_lines
                    .as_deref()
                    .and_then(sandbox::monitor::State::parse);
                cx.emit(SessionEvent::WatchersChanged);
            }
            ExtensionUiMethod::SetWidget {
                widget_key,
                widget_lines,
                ..
            } => match widget_lines {
                Some(lines) => drop(self.widgets.insert(widget_key.clone(), lines.clone())),
                None => drop(self.widgets.remove(widget_key)),
            },
            ExtensionUiMethod::SetEditorText { text } => {
                cx.emit(SessionEvent::SetEditorText(text.clone()));
            }
            ExtensionUiMethod::SetTitle { .. } | ExtensionUiMethod::Unknown => {}
            ExtensionUiMethod::Select { .. }
            | ExtensionUiMethod::Confirm { .. }
            | ExtensionUiMethod::Input { .. }
            | ExtensionUiMethod::Editor { .. } => cx.emit(SessionEvent::Dialog(request)),
        }
        cx.emit(SessionEvent::MetaChanged);
    }
}

/// The active branch's messages from a session file, or `None` when pi has to rebuild them
/// (see [`pi_sessions::branch`]), and what the branch selected; both `None` when the file
/// can't be read.
pub(super) fn read_preview(
    file: &Path,
) -> (
    Option<Vec<AgentMessage>>,
    Option<pi_sessions::branch::Selection>,
) {
    let Some(branch) = std::fs::read_to_string(file)
        .ok()
        .and_then(|text| pi_sessions::branch::Branch::parse(&text))
    else {
        return (None, None);
    };
    let messages = branch.messages().and_then(|messages| {
        messages
            .into_iter()
            .map(|message| serde_json::from_value(message).ok())
            .collect()
    });
    let mut selection = branch.selection(deepsearch::STATUS_KEY);
    // Without a level of its own, pi resumes a conversation at its settings' default.
    if selection.thinking_level.is_none() {
        let default = pi_sessions::agent_dir()
            .and_then(|dir| std::fs::read_to_string(dir.join("settings.json")).ok())
            .and_then(|text| pi_config::settings::startup_defaults(&text).ok())
            .and_then(|defaults| defaults.thinking_level);
        selection.thinking_level = Some(default.unwrap_or_else(|| "medium".to_owned()));
    }
    (messages, Some(selection))
}
