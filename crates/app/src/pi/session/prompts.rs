//! Sending prompts, naming the conversation, and the queue.

use super::*;

impl PiSession {
    /// Submits the composer text. While the agent works, Enter steers and
    /// Alt+Enter queues a follow-up — exactly like pi's terminal.
    pub fn submit(
        &mut self,
        text: String,
        images: Vec<ImageContent>,
        follow_up: bool,
        cx: &mut Context<Self>,
    ) {
        // Only a visible run can be steered; anything sent before it shows (typed while pi
        // starts, or right after another message) waits its turn as a follow-up.
        let follow_up = follow_up || !self.is_running();
        self.outgoing.push(PendingPrompt {
            text,
            images,
            follow_up,
        });
        self.flush_outbox(cx);
        self.report_busy(cx);
        cx.notify();
    }

    /// Whether nothing was said in this conversation yet: a new session, no prompt shown.
    pub(super) fn is_first_prompt(&self) -> bool {
        self.resumed_from.is_none()
            && !self
                .transcript
                .items()
                .iter()
                .any(|item| matches!(item.kind, transcript::ItemKind::User(_)))
    }

    /// Names the conversation after the prompt pi just accepted, if it is the first one.
    /// Later prompts never do.
    pub(super) fn consider_naming(&mut self, sent: &Sending, cx: &mut Context<Self>) {
        if sent.first {
            self.join_project(cx);
        }
        if self.naming == Naming::NotYet {
            self.naming = Naming::Considered;
            if sent.first {
                self.start_naming(&about(&sent.prompt.text), cx);
            }
        }
    }

    /// Starts naming the conversation after its first `message`, if the user turned automatic
    /// names on (see [`crate::naming`]). Naming runs beside the conversation, so a slow namer
    /// never holds it up.
    pub(super) fn start_naming(&mut self, message: &str, cx: &mut Context<Self>) {
        let Some(settings) = cx.try_global::<crate::app::settings::AppSettings>() else {
            return;
        };
        if !settings.auto_names || self.title().is_some() || !titles::worth_naming(message) {
            return;
        }
        let namer = settings.namer;
        if let Some(title) = titles::as_is(message) {
            // Already what the row shows: saved, but not typed out again.
            self.apply_name(title, false, cx);
            return;
        }
        match namer {
            crate::naming::Namer::Local => match crate::naming::local_job(message, cx) {
                Some(job) => self.run_naming(job, cx),
                None => log::info!("no local naming model is installed; not naming"),
            },
            crate::naming::Namer::Conversation => {
                if let Some(job) = self.pi_naming_job(message.to_owned(), cx) {
                    self.run_naming(job, cx);
                }
            }
        }
    }

    /// Naming with the conversation's model, through a separate `pi --print` started the
    /// way this conversation's pi was (on its SSH host for a remote conversation).
    pub(super) fn pi_naming_job(
        &self,
        message: String,
        cx: &gpui_kit::App,
    ) -> Option<crate::naming::Job> {
        let model = self.model()?;
        let host = saved_host(self.host.as_ref(), cx);
        if self.host.is_some() && host.is_none() {
            return None;
        }
        let config = cx.try_global::<AppConfig>()?;
        Some(crate::naming::Job::Pi {
            launch: Box::new(crate::naming::PiLaunch::new(config, self.cwd.clone(), host)),
            provider: model.provider.clone(),
            model: model.id.clone(),
            message,
        })
    }

    pub(super) fn run_naming(&mut self, job: crate::naming::Job, cx: &mut Context<Self>) {
        self._naming_task = cx.spawn(async move |this, cx| {
            if let Some(title) = crate::naming::run(job).await {
                let _ = this.update(cx, |this, cx| this.apply_name(title, true, cx));
            }
        });
    }

    /// Saves an automatic name through pi, unless the conversation got a name meanwhile
    /// (Rename, `/name`): those are never replaced. `announce` has the sidebar type it out.
    pub(super) fn apply_name(&mut self, title: String, announce: bool, cx: &mut Context<Self>) {
        if self.title().is_some() || self.client.is_none() {
            return;
        }
        self.rename(title.clone(), cx);
        if announce {
            crate::naming::announce(self.host.clone(), self.session_file(), title, cx);
        }
    }

    /// Whether prompts wait for a compaction between runs to end: pi refuses them while it
    /// lasts, and one sent just before it would run into it.
    pub(super) fn holds_prompts(&self) -> bool {
        self.compaction.sent || self.compaction.running
    }

    /// Whether prompts wait for the session's local model to start.
    pub fn starts_local_model(&self) -> bool {
        self.local_model == Some(true)
    }

    /// Whether prompts wait because the session's model is a suggested local model that is
    /// starting; starts it when it does not run, and sends them once it answers.
    pub(super) fn waits_for_local_model(&mut self, cx: &mut Context<Self>) -> bool {
        match self.local_model {
            Some(true) => return true,
            Some(false) => return false,
            None => {}
        }
        let Some(provider) = self.model().map(|model| model.provider.clone()) else {
            return false;
        };
        let Some(started) = crate::models::local::ensure_running(&provider, cx) else {
            return false;
        };
        self.local_model = Some(true);
        cx.spawn(async move |this, cx| {
            let ok = started.await;
            let _ = this.update(cx, |this, cx| {
                // Once it runs, later prompts check again (it may stop); after a failure the
                // waiting prompts go to pi, which reports the unreachable server.
                this.local_model = (!ok).then_some(false);
                this.flush_outbox(cx);
                this.local_model = None;
            });
        })
        .detach();
        true
    }

    /// Sends the next waiting prompt once pi is ready and has answered the previous one.
    pub(super) fn flush_outbox(&mut self, cx: &mut Context<Self>) {
        if self.outgoing.is_sending() || self.lifecycle != Lifecycle::Ready || self.holds_prompts()
        {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        if !self.outgoing.has_waiting() || self.waits_for_local_model(cx) {
            return;
        }
        let first = self.is_first_prompt();
        let Some(prompt) = self.outgoing.send_next(self.runs_started, first) else {
            return;
        };
        let (text, images) = (prompt.text.clone(), prompt.images.clone());
        // pi ignores the behaviour while idle and queues the prompt while a run is active.
        let behavior = Some(if prompt.follow_up {
            StreamingBehavior::FollowUp
        } else {
            StreamingBehavior::Steer
        });
        if self.mode == Mode::Chat && self.web_mode() != WebMode::Off {
            crate::pi::search_server::start_if_used(cx);
        }
        cx.spawn(async move |this, cx| {
            let result = client.prompt(text, images, behavior).await;
            if matches!(result, Err(RpcError::Disconnected)) {
                // Events pi sent before it stopped may still wait to be handled, and they say
                // whether the prompt's run started. The disconnect comes after them and gives
                // the prompt back; this is for when it doesn't come.
                cx.background_executor().timer(EVENT_GRACE).await;
            }
            let _ = this.update(cx, |this, cx| this.prompt_answered(result, cx));
        })
        .detach();
    }

    /// pi accepted or refused the prompt being sent.
    pub(super) fn prompt_answered(
        &mut self,
        result: Result<Disposition, RpcError>,
        cx: &mut Context<Self>,
    ) {
        // pi stopped, and the prompt was given back already.
        let Some(sent) = self
            .outgoing
            .answered(matches!(result, Ok(Disposition::Queued)))
        else {
            return;
        };
        match result {
            Ok(Disposition::Started) => {
                // Unless its run already showed up: then the transcript tracks it.
                self.awaiting_start = self.runs_started == sent.runs_before;
                self.consider_naming(&sent, cx);
            }
            // Joins the active run, which the transcript tracks.
            Ok(Disposition::Queued) => {
                self.consider_naming(&sent, cx);
            }
            // A command: nothing was said.
            Ok(Disposition::Handled) => {}
            // pi took the prompt, but its answer could not be read.
            Err(error @ RpcError::Decode { .. }) => self.report(&error, cx),
            Err(error) => {
                // The ones behind it go back too: sent now, they would be refused as well, or
                // be answered without it.
                self.outgoing.put_back(sent.prompt);
                self.return_outbox(cx);
                self.report(&error, cx);
            }
        }
        self.flush_outbox(cx);
        self.report_busy(cx);
        cx.notify();
    }

    /// Emits [`SessionEvent::BusyChanged`] when [`Self::is_busy`] changed since last time.
    pub(super) fn report_busy(&mut self, cx: &mut Context<Self>) {
        let busy = self.is_busy();
        if busy != self.reported_busy {
            self.reported_busy = busy;
            cx.emit(SessionEvent::BusyChanged);
        }
    }

    /// Removes the prompts waiting to be sent, returning their texts and images.
    pub(super) fn take_outbox(
        &mut self,
        cx: &mut Context<Self>,
    ) -> (Vec<String>, Vec<ImageContent>) {
        let Some((texts, images)) = self.outgoing.take_waiting() else {
            return (Vec::new(), Vec::new());
        };
        self.report_busy(cx);
        cx.notify();
        (texts, images)
    }

    /// Gives prompts that can no longer be sent (pi exited, or refused one), or should not be
    /// (Esc), back to the composer.
    pub(super) fn return_outbox(&mut self, cx: &mut Context<Self>) {
        let (texts, images) = self.take_outbox(cx);
        restore(&texts, images, cx);
    }

    /// Prompts typed but not sent to pi yet (pi is starting, or busy with the previous one).
    pub fn pending_prompts(&self) -> impl Iterator<Item = (&str, usize, bool)> {
        self.outgoing
            .waiting()
            .map(|prompt| (prompt.text.as_str(), prompt.images.len(), prompt.follow_up))
    }

    /// Cancels the `index`th prompt waiting to be sent and returns it to the composer.
    pub fn cancel_pending(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(prompt) = self.outgoing.remove_waiting(index) {
            cx.emit(SessionEvent::RestoreToEditor {
                text: prompt.text,
                images: prompt.images,
                replace: false,
            });
            self.report_busy(cx);
            cx.notify();
        }
    }

    /// Esc: restore queued messages (pi's queue and prompts not sent yet) to the editor,
    /// then abort the run. While the agent rests, stop the shell commands instead (pi's
    /// terminal has the same order).
    pub fn interrupt(&mut self, cx: &mut Context<Self>) {
        if !self.agent_busy() && self.is_bash_running() {
            self.run(cx, async move |client| client.abort_bash().await);
            return;
        }
        // Prompts still waiting here would otherwise be sent right after the abort. They are
        // back in the editor before anything can let this chat go (it may not be busy now);
        // pi's queue goes before them.
        self.return_outbox(cx);
        let Some(client) = self.client.clone() else {
            return;
        };
        let queue = self.take_queue(client.clone(), cx);
        cx.spawn(async move |this, cx| {
            let (texts, images) = queue.await;
            let _ = this.update(cx, |_, cx| restore(&texts, images, cx));
            if let Err(error) = client.abort().await {
                let _ = this.update(cx, |this, cx| this.report(&error, cx));
            }
        })
        .detach();
    }

    /// Alt+Up: move queued messages back into the editor without aborting.
    pub fn dequeue(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let queue = self.take_queue(client, cx);
        cx.spawn(async move |this, cx| {
            let (texts, images) = queue.await;
            let _ = this.update(cx, |_, cx| restore(&texts, images, cx));
        })
        .detach();
    }

    /// Takes the messages out of pi's queue: their texts and images.
    pub(super) fn take_queue(
        &mut self,
        client: PiClient,
        cx: &mut Context<Self>,
    ) -> Task<(Vec<String>, Vec<ImageContent>)> {
        self.outgoing.clearing();
        cx.spawn(async move |this, cx| {
            let cleared = client.clear_queue().await;
            this.update(cx, |this, _| {
                let images = this.outgoing.cleared(
                    cleared
                        .as_ref()
                        .ok()
                        .map(|cleared| (&cleared.steering[..], &cleared.follow_up[..])),
                );
                let Ok(cleared) = cleared else {
                    return (Vec::new(), Vec::new());
                };
                let texts = cleared.steering.into_iter().chain(cleared.follow_up);
                // One with only images has no text.
                (texts.filter(|text| !text.is_empty()).collect(), images)
            })
            .unwrap_or_default()
        })
    }
}

/// What a namer reads of the prompt `text`: the message, and the names of the files.
pub(super) fn about(text: &str) -> String {
    let prompt = prompt::split(text);
    if prompt.files.is_empty() {
        return prompt.text.to_owned();
    }
    let names: Vec<_> = prompt.files.iter().map(|(f, _)| f.name.as_str()).collect();
    format!("{}\n\n(Attached: {})", prompt.text, names.join(", "))
        .trim()
        .to_owned()
}

/// Gives messages back to the composer, if there are any.
fn restore(texts: &[String], images: Vec<ImageContent>, cx: &mut Context<PiSession>) {
    if !texts.is_empty() || !images.is_empty() {
        cx.emit(SessionEvent::RestoreToEditor {
            text: prompt::merge(texts),
            images,
            replace: false,
        });
    }
}
