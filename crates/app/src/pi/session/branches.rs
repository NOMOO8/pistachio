//! Forks, clones, side chats, exports and shares, and reloading.

use super::*;

impl PiSession {
    /// Branches the conversation at a user message: pi continues in a new session file that
    /// holds everything before that message (the original stays as it was). `from_end` counts
    /// the transcript's user messages from the last one (0); `text` is that message, to check
    /// the match. Then `after` decides what happens with the message.
    pub fn fork_at(
        &mut self,
        from_end: usize,
        text: String,
        after: AfterFork,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client.clone() else {
            return;
        };
        if self.is_busy() {
            self.push_notice(
                NoticeKind::Info,
                "Wait for the current response to finish before branching.",
                cx,
            );
            return;
        }
        cx.spawn(async move |this, cx| {
            let result = async {
                let messages = client.get_fork_messages().await?;
                let Some(entry_id) = fork_entry(&messages, from_end, &text) else {
                    return Ok(None);
                };
                // The transcript keeps only an image count; Edit and Retry need the images.
                let images = if after == AfterFork::Keep {
                    Vec::new()
                } else {
                    client
                        .get_messages()
                        .await
                        .map_or_default(|messages| user_images(&messages, from_end, &text))
                };
                Ok(client.fork(entry_id).await?.map(|text| (text, images)))
            }
            .await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(Some((text, images))) => this.reload(Some((text, images, after)), cx),
                Ok(None) => this.push_notice(
                    NoticeKind::Warning,
                    "pi could not branch from this message (it may be before a compaction).",
                    cx,
                ),
                Err(error) => this.report(&error, cx),
            });
        })
        .detach();
    }

    /// pi's user messages that a branch can start from, oldest first (for `/fork`).
    pub fn fork_messages(
        &self,
        cx: &mut Context<Self>,
    ) -> Task<Result<Vec<pi_rpc::protocol::ForkMessage>, RpcError>> {
        let client = self.client.clone();
        cx.background_executor().spawn(async move {
            match client {
                Some(client) => client.get_fork_messages().await,
                None => Err(RpcError::Disconnected),
            }
        })
    }

    /// Branches at pi's fork entry `entry_id` (from [`Self::fork_messages`]).
    pub fn fork_entry_id(&mut self, entry_id: String, after: AfterFork, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = client.fork(entry_id).await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(Some(text)) => this.reload(Some((text, Vec::new(), after)), cx),
                Ok(None) => {}
                Err(error) => this.report(&error, cx),
            });
        })
        .detach();
    }

    /// Continues in a copy of the whole conversation (a new session file).
    pub fn clone_session(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        // Replacing the transcript mid-run would lose track of the run still streaming.
        if self.is_busy() {
            self.push_notice(
                NoticeKind::Info,
                "Wait for the current response to finish before cloning.",
                cx,
            );
            return;
        }
        cx.spawn(async move |this, cx| {
            let result = client.clone_session().await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(true) => this.reload(None, cx),
                Ok(false) => {}
                Err(error) => this.report(&error, cx),
            });
        })
        .detach();
    }

    /// Writes the file of a side chat of this conversation: everything it holds right now,
    /// also what a run that is still going has not saved yet (see
    /// [`pi_sessions::side_chat`]). This conversation goes on undisturbed.
    pub fn side_chat(&self, cx: &mut Context<Self>) -> Task<Result<SideChatStart, String>> {
        if self.is_empty() && self.in_flight.is_empty() {
            return Task::ready(Err(
                "There is nothing in this conversation to take into a side chat yet.".to_owned(),
            ));
        }
        let Some(parent) = self.session_file() else {
            return Task::ready(Err(
                "This conversation has no session file to start a side chat from.".to_owned(),
            ));
        };
        let Some(place) = crate::pi::place::PiPlace::for_host(self.host.as_ref(), cx) else {
            return Task::ready(Err(
                "The side chat cannot be written until the connection is ready.".to_owned(),
            ));
        };
        let state = self.state.as_ref();
        let model = state.and_then(|state| state.model.as_ref());
        let now = std::time::SystemTime::now();
        let now_ms = now
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|since| i64::try_from(since.as_millis()).ok())
            .unwrap_or_default();
        // The moment that counts: what was on the screen when it was asked for.
        let tail = self
            .in_flight
            .messages(model.map(|model| model.api.as_str()), now_ms);
        let start = SideChatStart {
            cwd: self.cwd.clone(),
            file: PathBuf::new(),
            host: self.host.clone(),
            model: model.map(|model| (model.provider.clone(), model.id.clone())),
            thinking_level: state.map(|state| state.thinking_level),
            inherited_prompts: 0,
        };
        let client = self.client.clone();
        cx.background_executor().spawn(async move {
            let parent_text = parent.to_string_lossy().into_owned();
            let text = place.read(&parent_text)?;
            let messages;
            let source = match &text {
                Some(text) => pi_sessions::side_chat::Source::File(text),
                // pi writes the file with the first reply; until then it has the messages.
                None => {
                    let client = client.ok_or("pi is not running in this conversation.")?;
                    messages = client
                        .get_messages_raw()
                        .await
                        .map_err(|error| error.to_string())?;
                    pi_sessions::side_chat::Source::Messages(&messages)
                }
            };
            let file = pi_sessions::side_chat::build(source, &parent, &start.cwd, &tail, now)?;
            let path = pi_sessions::side_chat::path_beside(&parent, &file.file_name);
            place.write(&path.to_string_lossy(), &file.text, false)?;
            Ok(SideChatStart {
                file: path,
                inherited_prompts: file.prompts,
                ..start
            })
        })
    }

    /// Takes over the model and thinking level of the conversation this side chat came from,
    /// once pi has started (pi restores them from the file; this covers what it cannot).
    pub fn inherit(
        &mut self,
        model: Option<(String, String)>,
        thinking_level: Option<ThinkingLevel>,
        cx: &mut Context<Self>,
    ) {
        self.inherited = Some((model, thinking_level));
        if self.lifecycle == Lifecycle::Ready {
            self.apply_inherited(cx);
        }
    }

    pub(super) fn apply_inherited(&mut self, cx: &mut Context<Self>) {
        let (Some((model, level)), Some(client)) = (self.inherited.take(), self.client.clone())
        else {
            return;
        };
        let current = self.state.as_ref().and_then(|state| state.model.as_ref());
        let model = model
            .filter(|(provider, id)| {
                current.is_none_or(|current| current.provider != *provider || current.id != *id)
            })
            .and_then(|(provider, id)| {
                self.models
                    .iter()
                    .any(|model| model.provider == provider && model.id == id)
                    .then_some((provider, id))
            });
        let level = level.filter(|level| self.thinking_level() != Some(*level));
        if model.is_none() && level.is_none() {
            return;
        }
        cx.spawn(async move |this, cx| {
            if let Some((provider, id)) = model
                && let Err(error) = client.set_model(provider, id).await
            {
                log::warn!("side chat: could not take over the model: {error}");
            }
            if let Some(level) = level
                && let Err(error) = client.set_thinking_level(level).await
            {
                log::warn!("side chat: could not take over the thinking level: {error}");
            }
            let levels = client.get_available_thinking_levels().await;
            let state = client.get_state().await;
            let _ = this.update(cx, |this, cx| {
                if let Ok(levels) = levels {
                    this.thinking_levels = levels;
                }
                if let Ok(state) = state {
                    this.state = Some(state);
                }
                this.remember(false, cx);
                cx.emit(SessionEvent::MetaChanged);
                cx.notify();
            });
        })
        .detach();
    }

    /// Exports the conversation as HTML (to `path`, or next to the session) and opens it. A
    /// chat's folder is the app's own, so its export goes to Downloads, named after the chat.
    pub fn export_html(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let home = cx.global::<AppConfig>().home.clone();
        let path = path.or_else(|| {
            let downloads = home.as_ref()?.join("Downloads");
            (self.mode == Mode::Chat && self.host.is_none() && downloads.is_dir()).then(|| {
                let name = export_name(self.title().as_deref());
                free_name(&downloads, &name).to_string_lossy().into_owned()
            })
        });
        // pi answers with the path as it wrote it: relative to its folder, unless given whole.
        let cwd = self.cwd().to_path_buf();
        cx.spawn(async move |this, cx| {
            let result = client.export_html(path).await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(path) => {
                    let path = cwd.join(path);
                    let shown = widgets::short_path(&path, home.as_deref());
                    this.push_notice(NoticeKind::Info, format!("Exported to {shown}"), cx);
                    if this.host.is_none() {
                        cx.open_with_system(&path);
                    }
                }
                Err(error) => this.report(&error, cx),
            });
        })
        .detach();
    }

    /// Uploads the conversation (as HTML) to a secret GitHub gist with `gh`, like pi's
    /// terminal `/share`, and copies the viewer link.
    pub fn share(&mut self, cx: &mut Context<Self>) {
        if self.host.is_some() {
            self.push_notice(
                NoticeKind::Info,
                "Sharing works for sessions on this computer; use /export on the host instead.",
                cx,
            );
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        let env = cx.global::<AppConfig>().child_env.clone();
        let dir = std::env::temp_dir().join(format!("pistachio-share-{}", std::process::id()));
        let file = dir.join("session.html");
        self.push_notice(NoticeKind::Info, "Creating a secret gist…", cx);
        cx.spawn(async move |this, cx| {
            let _ = std::fs::create_dir_all(&dir);
            let result = match client
                .export_html(Some(file.to_string_lossy().into_owned()))
                .await
            {
                Ok(path) => {
                    cx.background_executor()
                        .spawn(async move { create_gist(&path, &env) })
                        .await
                }
                Err(error) => Err(error.to_string()),
            };
            let _ = std::fs::remove_dir_all(&dir);
            let _ = this.update(cx, |this, cx| match result {
                Ok((viewer, gist)) => {
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(viewer.clone()));
                    this.push_notice(
                        NoticeKind::Info,
                        format!("Shared (link copied): {viewer}\nGist: {gist}"),
                        cx,
                    );
                }
                Err(error) => this.push_notice(NoticeKind::Error, error, cx),
            });
        })
        .detach();
    }

    /// Reads the state and history again after pi switched session files in this process,
    /// then handles the message a fork started from.
    pub(super) fn reload(
        &mut self,
        forked: Option<(String, Vec<ImageContent>, AfterFork)>,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let state = client.get_state().await;
            let messages = client.get_messages().await;
            let stats = client.get_session_stats().await.ok();
            let _ = this.update(cx, |this, cx| {
                if let Ok(state) = state {
                    this.state = Some(state);
                }
                match messages {
                    Ok(messages) => {
                        this.transcript = Transcript::from_messages(&messages);
                        let name = this.state.as_ref().and_then(|s| s.session_name.clone());
                        this.transcript.set_session_name(name);
                    }
                    Err(error) => this.report(&error, cx),
                }
                this.stats = stats;
                // Another session in pi: the old one's queue and compaction are over.
                this.outgoing.forget_queue();
                this.compaction.running = false;
                cx.emit(SessionEvent::Reloaded);
                cx.emit(SessionEvent::SessionFileChanged);
                cx.emit(SessionEvent::MetaChanged);
                match forked {
                    Some((text, images, AfterFork::Edit)) => {
                        cx.emit(SessionEvent::RestoreToEditor {
                            text,
                            images,
                            replace: true,
                        });
                    }
                    Some((text, images, AfterFork::Resend)) => {
                        // pi adds its notes on the pictures again.
                        this.submit(prompt::split(&text).as_typed(), images, false, cx);
                    }
                    Some((_, _, AfterFork::Keep)) | None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// The images of the user message `from_end` messages before the last one (0 is the
/// newest), if its text is `text`; empty when it cannot be matched.
fn user_images(messages: &[AgentMessage], from_end: usize, text: &str) -> Vec<ImageContent> {
    let user = messages
        .iter()
        .rev()
        .filter_map(|message| match message {
            AgentMessage::User(user) => Some(user),
            _ => None,
        })
        .nth(from_end);
    match user {
        Some(user) if user.content.text().trim() == text.trim() => match &user.content {
            MessageContent::Blocks(blocks) => blocks
                .iter()
                .filter_map(|block| match block {
                    ContentBlock::Image(image) => Some(image.clone()),
                    _ => None,
                })
                .collect(),
            MessageContent::Text(_) => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// pi's fork entry for the user message `from_end` places before the last one, if its text
/// matches. Counting from the end keeps the match right when pi's list holds more messages
/// than the transcript (history before a compaction).
pub(super) fn fork_entry(
    messages: &[pi_rpc::protocol::ForkMessage],
    from_end: usize,
    text: &str,
) -> Option<String> {
    let index = messages.len().checked_sub(from_end + 1)?;
    let message = &messages[index];
    (message.text.trim() == text.trim()).then(|| message.entry_id.clone())
}

/// Runs `gh gist create` (secret) for `path`; returns pi's viewer link and the gist URL.
fn create_gist(path: &str, env: &ChildEnv) -> Result<(String, String), String> {
    let output = ::platform::command("gh")
        .args(["gist", "create", "--public=false", path])
        .envs(env.vars().iter().cloned())
        .output()
        .map_err(|_| {
            "Sharing needs the GitHub CLI (gh): https://cli.github.com, then `gh auth login`."
                .to_owned()
        })?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(format!("gh could not create the gist: {}", error.trim()));
    }
    let gist = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let id = gist.rsplit('/').next().unwrap_or_default();
    if id.is_empty() {
        return Err(format!("Unexpected answer from gh: {gist}"));
    }
    let base = env
        .var("PI_SHARE_VIEWER_URL")
        .and_then(|url| url.into_string().ok())
        .unwrap_or_else(|| "https://pi.dev/session/".to_owned());
    Ok((format!("{base}#{id}"), gist))
}

/// A file name for a chat's export: its name, with only characters any file system takes.
pub(super) fn export_name(title: Option<&str>) -> String {
    let name: String = title
        .unwrap_or_default()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .take(80)
        .collect();
    let name = name.trim_matches(|c: char| c == '.' || c == '-' || c.is_whitespace());
    if name.is_empty() {
        "Chat".to_owned()
    } else {
        name.to_owned()
    }
}

/// `<dir>/<name>.html`, or `<name> 2.html` and on when that is taken.
pub(super) fn free_name(dir: &Path, name: &str) -> PathBuf {
    (1..1000)
        .map(|n: u32| {
            dir.join(if n == 1 {
                format!("{name}.html")
            } else {
                format!("{name} {n}.html")
            })
        })
        .find(|path| !path.exists())
        .unwrap_or_else(|| dir.join(format!("{name}.html")))
}
