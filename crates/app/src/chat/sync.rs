//! Keeping the chat in step with its session: what pi's events change, and turning the
//! transcript into rows.

use super::markdown::literal_markdown;
use super::*;

impl ChatView {
    /// Rebuilds every row: the transcript was replaced (a fork or clone), not appended to.
    fn reset_rows(&mut self, cx: &mut Context<Self>) {
        self.markdown.clear();
        self.unlinked.clear();
        self.roles.clear();
        self.exploration.clear();
        self.toggled.clear();
        self.row_versions.clear();
        self.working_row = false;
        // Row numbers now point at other items; the row under the pointer reports itself again.
        self.hovered_row = None;
        self.scroller
            .update(cx, |scroller, cx| scroller.reset(0, cx));
        self.sync(cx);
    }
    pub(super) fn on_session_event(
        &mut self,
        _: &Entity<PiSession>,
        event: &SessionEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SessionEvent::TranscriptChanged => self.sync(cx),
            SessionEvent::MetaChanged => {
                let stopped = matches!(
                    self.session.read(cx).lifecycle(),
                    crate::pi::session::Lifecycle::Exited { .. }
                );
                // A stopped pi takes no answers.
                if stopped {
                    self.questions.clear();
                }
                if stopped && !self.visible && !self.stopped_unseen {
                    self.stopped_unseen = true;
                    cx.emit(ChatEvent::Stopped);
                }
                let session = self.session.read(cx);
                if let (Some(host), crate::pi::session::Lifecycle::Exited { .. }) =
                    (session.host().cloned(), session.lifecycle())
                    && !self.checked_host
                {
                    self.checked_host = true;
                    crate::hosts::hosts(cx)
                        .update(cx, |hosts, cx| hosts.check_connection(&host, cx));
                }
                cx.notify();
            }
            SessionEvent::SessionFileChanged | SessionEvent::Settled => {
                self.sync(cx);
                cx.emit(ChatEvent::SessionChanged);
            }
            SessionEvent::Dialog(request) if extension_ui::question::Question::fits(request) => {
                self.ask(request, window, cx);
            }
            SessionEvent::Dialog(request) => {
                if self.visible {
                    extension_ui::dialogs::open(request.clone(), self.session.clone(), window, cx);
                } else {
                    self.held_dialogs
                        .push((request.clone(), std::time::Instant::now()));
                    cx.emit(ChatEvent::NeedsAttention);
                }
            }
            SessionEvent::BusyChanged => {
                // A request for help waits on a tool call: once the agent stopped (Esc), no one
                // takes its answer.
                if !self.session.read(cx).is_busy()
                    && self
                        .questions
                        .iter()
                        .any(extension_ui::question::Docked::is_help)
                {
                    let had_focus = self
                        .questions
                        .first()
                        .is_some_and(|question| question.focus.contains_focused(window, cx));
                    self.questions.retain(|question| !question.is_help());
                    if had_focus && self.questions.is_empty() {
                        let focus = self.composer_focus(cx);
                        window.focus(&focus, cx);
                    } else if had_focus {
                        self.focus_question(window, cx);
                    }
                    cx.notify();
                }
                cx.emit(ChatEvent::BusyChanged);
            }
            SessionEvent::WatchersChanged => cx.emit(ChatEvent::WatchersChanged),
            SessionEvent::Reloaded => self.reset_rows(cx),
            SessionEvent::SetEditorText(text) => {
                let text = text.clone();
                self.composer
                    .update(cx, |composer, cx| composer.set_text(&text, window, cx));
            }
            SessionEvent::RestoreToEditor {
                text,
                images,
                replace,
            } => {
                let (text, images, replace) = (text.clone(), images.clone(), *replace);
                self.composer.update(cx, |composer, cx| {
                    composer.restore(&text, images, replace, window, cx);
                });
            }
            SessionEvent::Notify { kind, message } => {
                use gpui_kit::component::notification::Notification;
                // From a chat in the background: say which one.
                let message = if self.visible {
                    message.clone()
                } else {
                    let title = self
                        .session
                        .read(cx)
                        .display_title()
                        .unwrap_or_else(|| widgets::i18n::t("A background chat"));
                    widgets::i18n::tf("{}: {}", &[&title, &message])
                };
                let notification = match kind {
                    pi_rpc::protocol::NotifyKind::Info => Notification::info(message),
                    pi_rpc::protocol::NotifyKind::Warning => Notification::warning(message),
                    pi_rpc::protocol::NotifyKind::Error => Notification::error(message),
                };
                window.push_notification(notification, cx);
            }
        }
    }

    /// Brings markdown states and the virtual list in line with the transcript.
    pub(super) fn sync(&mut self, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        let transcript = session.transcript();
        let working = session.shows_working();
        let ticking = session.can_stop();
        let items = transcript.items();

        // 1. Collect changed rows and the markdown sources inside them.
        let mut changed_rows = Vec::new();
        // Only the new suffix of a streamed block is copied (a full copy per delta would make
        // long answers quadratic); `None` source_len means a full (re)load.
        let mut sources: Vec<(BlockKey, Option<usize>, String)> = Vec::new();
        // User messages: shown as typed, but through a text view so they can be selected.
        let mut user_texts: Vec<(BlockKey, String)> = Vec::new();
        for (index, item) in items.iter().enumerate() {
            if self.row_versions.get(index) == Some(&item.version) {
                continue;
            }
            changed_rows.push(index);
            if let ItemKind::User(user) = &item.kind {
                let key = BlockKey {
                    item: item.id,
                    block: 0,
                };
                if self.markdown.get(&key).map(|markdown| markdown.source_len)
                    != Some(user.typed().len())
                {
                    user_texts.push((key, user.typed().to_owned()));
                }
            }
            if let ItemKind::Assistant(assistant) = &item.kind {
                for (block_index, block) in assistant.blocks.iter().enumerate() {
                    if let BlockKind::Text(text) = &block.kind {
                        let key = BlockKey {
                            item: item.id,
                            block: block_index,
                        };
                        let text = text.text.as_str();
                        match self.markdown.get(&key).map(|markdown| markdown.source_len) {
                            Some(len) if len == text.len() => {}
                            Some(len) if len < text.len() && text.is_char_boundary(len) => {
                                sources.push((key, Some(len), text[len..].to_owned()));
                            }
                            _ => sources.push((key, None, text.to_owned())),
                        }
                    }
                }
            }
        }
        let new_versions: Vec<u64> = items.iter().map(|item| item.version).collect();

        // 1b. Fold runs of exploration calls into groups. A row whose role changed, or a group
        //    that one of its folded items changed, is measured again.
        self.exploration.truncate(items.len());
        for (index, item) in items.iter().enumerate() {
            let fresh = || {
                (
                    item.id,
                    item.version,
                    transcript::explore::exploration_tools(item),
                )
            };
            match self.exploration.get_mut(index) {
                Some((id, version, _)) if *id == item.id && *version == item.version => {}
                Some(entry) => *entry = fresh(),
                None => self.exploration.push(fresh()),
            }
        }
        let members: Vec<Option<Vec<usize>>> = self
            .exploration
            .iter()
            .map(|(_, _, tools)| tools.clone())
            .collect();
        let roles = transcript::explore::group_rows(&members);
        for (index, role) in roles.iter().enumerate() {
            let regrouped = self.roles.get(index) != Some(role);
            let member_changed = match role {
                transcript::explore::RowRole::Group(group) => changed_rows
                    .iter()
                    .any(|row| (index + 1..=group.last).contains(row)),
                _ => false,
            };
            if (regrouped || member_changed) && !changed_rows.contains(&index) {
                changed_rows.push(index);
            }
        }
        self.roles = roles;

        // 1c. A side chat's taken-over history ends at its own first prompt.
        if let Some(inherited) = self.inherited {
            let end = items
                .iter()
                .enumerate()
                .filter(|(_, item)| matches!(item.kind, ItemKind::User(_)))
                .nth(inherited.prompts)
                .map_or(items.len(), |(index, _)| index);
            if end != self.inherited_rows {
                for index in 0..end.max(self.inherited_rows).min(items.len()) {
                    if !changed_rows.contains(&index) {
                        changed_rows.push(index);
                    }
                }
                self.inherited_rows = end;
            }
        }

        // 2. Update retained markdown, streaming appends incrementally.
        for (key, appended_at, text) in sources {
            self.unlinked.insert(key);
            match (self.markdown.get_mut(&key), appended_at) {
                (Some(markdown), Some(len)) => {
                    markdown
                        .state
                        .update(cx, |state, cx| state.push_str(&text, cx));
                    markdown.source_len = len + text.len();
                    markdown.file_candidates = None;
                }
                (Some(markdown), None) => {
                    markdown
                        .state
                        .update(cx, |state, cx| state.set_text(&text, cx));
                    markdown.source_len = text.len();
                    markdown.file_candidates = None;
                    markdown.file_links.clear();
                }
                (None, _) => {
                    let markdown = Self::new_markdown(key, &text, text.len(), cx);
                    self.markdown.insert(key, markdown);
                }
            }
        }

        for (key, text) in user_texts {
            let source = literal_markdown(&text);
            match self.markdown.get_mut(&key) {
                Some(markdown) => {
                    markdown
                        .state
                        .update(cx, |state, cx| state.set_text(&source, cx));
                    markdown.source_len = text.len();
                }
                None => {
                    let markdown = Self::new_markdown(key, &source, text.len(), cx);
                    self.markdown.insert(key, markdown);
                }
            }
        }

        // 2b. Link the files finished answers mention. When a turn ends, list the folder again
        //     first: it may have made the files it talks about.
        if self.working_row && !working {
            self.composer
                .update(cx, |composer, cx| composer.refresh_file_index(cx));
        }
        self.link_files(false, cx);

        // 3. Splice the virtual list: new items go before the trailing working row.
        let old_items = self.row_versions.len();
        let old_rows = old_items + usize::from(self.working_row);
        let new_items = new_versions.len();
        let new_rows = new_items + usize::from(working);
        self.scroller.update(cx, |scroller, cx| {
            if new_items < old_items {
                // A reset (history reload): rebuild the list.
                scroller.reset(new_rows, cx);
                return;
            }
            let inserted = new_rows - old_items;
            scroller.splice(old_items..old_rows, inserted, cx);
            for index in changed_rows
                .iter()
                .copied()
                .filter(|index| *index < old_items)
            {
                scroller.remeasure_items(index..index + 1, cx);
            }
        });
        if new_items < old_items {
            self.hovered_row = None;
        }
        self.row_versions = new_versions;
        self.working_row = working;
        // A turn under the pointer may just have ended (or the transcript was replaced).
        self.update_hovered_turn(cx);

        // 4. While working, repaint at the working π's frame rate so it pulses smoothly and
        //    the timers advance; nothing ticks while idle.
        if ticking && self.ticker.is_none() {
            self.ticker = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(widgets::spinner::FRAME)
                        .await;
                    let keep = this
                        .update(cx, |this, cx| {
                            let ticking = this.session.read(cx).can_stop();
                            if ticking {
                                cx.notify();
                            } else {
                                this.ticker = None;
                            }
                            ticking
                        })
                        .unwrap_or(false);
                    if !keep {
                        break;
                    }
                }
            }));
        }
        // Matches move with the transcript (new text, a reload).
        self.refresh_find(cx);
        cx.notify();
    }

    /// Measures the row of transcript item `item` again (its height changed).
    pub(super) fn remeasure_item(&mut self, item: ItemId, cx: &mut Context<Self>) {
        let row = self
            .session
            .read(cx)
            .transcript()
            .items()
            .iter()
            .position(|candidate| candidate.id == item);
        if let Some(row) = row {
            self.scroller.update(cx, |scroller, cx| {
                scroller.remeasure_items(row..row + 1, cx);
            });
        }
    }
}
