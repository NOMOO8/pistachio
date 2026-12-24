//! Which conversation is shown: switching, drafts, conversations in the background, new ones.

use super::*;

impl MainWindow {
    /// Replaces the visible chat, keeping the old one alive if it is still working. Otherwise
    /// only its draft is kept, until its session is shown again.
    pub(super) fn show_chat(
        &mut self,
        chat: Entity<ChatView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = std::mem::replace(&mut self.chat, chat.clone());
        self.welcome = false;
        self.welcome_project = None;
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.set_welcome_project(None, cx));
        if previous.entity_id() != chat.entity_id() {
            previous.update(cx, |previous, cx| previous.set_visible(false, window, cx));
        }
        chat.update(cx, |chat, cx| chat.set_visible(true, window, cx));
        if let Some(key) = session_key(&chat, cx) {
            self.finished.remove(&key);
        }
        remember(&previous, cx);
        remember(&chat, cx);
        self.close_settings(cx);
        self.close_new_project(cx);
        if self.skills_open {
            if self.keep_skills {
                let session = chat.read(cx).session().clone();
                if let Some((skills, _)) = &self.skills {
                    skills.update(cx, |skills, cx| skills.set_session(session, cx));
                }
            } else {
                self.close_skills(cx);
            }
        }
        // Opening a conversation of the other mode (e.g. at startup) switches the sidebar too.
        let mode = chat.read(cx).session().read(cx).mode();
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.set_mode(mode, window, cx));
        if !chat.read(cx).session().read(cx).has_folder_tools() {
            self.terminal_open = false;
            if self.right_open {
                self.set_right_open(false, cx);
            }
        }
        if previous.entity_id() != chat.entity_id() {
            if !keeps_working(&previous, cx) {
                self.keep_draft(&previous, window, cx);
            } else if !self
                .background
                .iter()
                .any(|(background, _)| background.entity_id() == previous.entity_id())
            {
                // Keep it alive until it settles, then let it (and its pi process) go.
                let subscription = cx.subscribe_in(&previous, window, Self::on_background_event);
                self.background.push((previous, subscription));
            }
        }
        self.background
            .retain(|(background, _)| background.entity_id() != chat.entity_id());
        self.let_replaced_go(&chat, window, cx);
        self.prune_background(window, cx);
        self.restore_draft(&chat, window, cx);
        self.chat_subscription = cx.subscribe_in(&chat, window, Self::on_chat_event);

        let cwd = self.cwd(cx);
        let host = self.host(cx);
        let session_file = chat.read(cx).session().read(cx).session_file();
        let location = self.location(cx);
        self.right_panel
            .update(cx, |panel, cx| panel.set_cwd(cwd.clone(), location, cx));
        self.sync_watchers(cx);
        self.sidebar.update(cx, |sidebar, cx| {
            sidebar.set_active(session_file, host.clone(), cx);
        });
        // A terminal for another folder or machine is replaced when it is next shown.
        if self.terminal_open
            && !self.terminal.as_ref().is_some_and(|terminal| {
                terminal.read(cx).cwd() == cwd && terminal.read(cx).host() == host.as_ref()
            })
        {
            self.terminal_open = false;
        }
        focus_chat(&chat, window, cx);
        // Back to a chat whose restart waited while it worked in the background.
        self.run_pending_reload(window, cx);
        cx.notify();
    }

    /// Keeps the draft of `chat`, which is let go, for its session.
    pub(super) fn keep_draft(
        &mut self,
        chat: &Entity<ChatView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if chat.read(cx).session().read(cx).is_idle() {
            return;
        }
        let key = DraftKey::of(chat.read(cx).session().read(cx));
        self.drafts.put(key, take_draft(chat, window, cx));
    }

    /// Gives `chat` the draft kept for its session, unless something is typed there already.
    pub(super) fn restore_draft(
        &mut self,
        chat: &Entity<ChatView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (session, composer) = (chat.read(cx).session(), chat.read(cx).composer());
        if session.read(cx).is_idle() || composer.read(cx).has_draft(cx) {
            return;
        }
        let key = DraftKey::of(session.read(cx));
        if let Some(draft) = self.drafts.take(&key) {
            set_draft(chat, draft, window, cx);
        }
    }

    /// The visible chat's draft, if that is the new session `moving`.
    pub(super) fn take_moving_draft(
        &self,
        moving: Option<EntityId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Draft> {
        let moves =
            moving == Some(self.chat.entity_id()) && self.chat.read(cx).session().read(cx).is_new();
        moves.then(|| take_draft(&self.chat, window, cx))
    }

    /// Lets background chats of the session `chat` shows go: it was opened anew because its
    /// pi had stopped there.
    pub(super) fn let_replaced_go(
        &mut self,
        chat: &Entity<ChatView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = session_key(chat, cx) else {
            return;
        };
        let (replaced, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.background)
            .into_iter()
            .partition(|(background, _)| session_key(background, cx).as_ref() == Some(&key));
        self.background = kept;
        for (replaced, _) in &replaced {
            self.keep_draft(replaced, window, cx);
        }
    }

    /// Where the visible conversation's folder lives.
    pub(super) fn location(&self, cx: &mut Context<Self>) -> workspace::Location {
        match self.host(cx) {
            Some(host) => crate::hosts::hosts(cx).update(cx, |hosts, _| hosts.location(&host)),
            None => workspace::Location::Local,
        }
    }

    /// Drops background chats with nothing left to do (but not what was typed in them).
    pub(super) fn prune_background(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (working, done): (Vec<_>, Vec<_>) = std::mem::take(&mut self.background)
            .into_iter()
            .partition(|(chat, _)| keeps_working(chat, cx));
        self.background = working;
        for (chat, _) in &done {
            self.keep_draft(chat, window, cx);
        }
        // A chat that was let go starts a fresh pi when opened again: nothing to restart.
        let visible = self.chat.entity_id();
        let background = &self.background;
        self.models_reload.retain(|pending| {
            pending.chat == visible
                || background
                    .iter()
                    .any(|(chat, _)| chat.entity_id() == pending.chat)
        });
        self.update_activity(cx);
    }

    /// Restarts the visible chat's pi if a restart waits for it and it has settled.
    /// Returns whether it did.
    pub(super) fn run_pending_reload(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let visible = self.chat.entity_id();
        let Some(index) = self
            .models_reload
            .iter()
            .position(|pending| pending.chat == visible)
        else {
            return false;
        };
        if self.chat.read(cx).session().read(cx).is_busy() {
            return false;
        }
        let pending = self.models_reload.remove(index);
        self.reload_models(pending.select, ReloadReason::Models, window, cx);
        true
    }

    /// A chat working in the background changed: it finished, or it asks something.
    pub(super) fn on_background_event(
        &mut self,
        chat: &Entity<ChatView>,
        event: &ChatEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = chat
            .read(cx)
            .session()
            .read(cx)
            .display_title()
            .unwrap_or_else(|| widgets::i18n::t("A chat"));
        match event {
            ChatEvent::Stopped => {
                let (notify, attention) = notify_settings(cx);
                if notify {
                    window.push_notification(
                        Notification::error(format!("{title}{}", widgets::i18n::t(": pi stopped"))),
                        cx,
                    );
                }
                if attention && !window.is_window_active() {
                    window.request_attention();
                }
                self.update_activity(cx);
            }
            // A chat kept for its watchers is let go once they ended.
            ChatEvent::WatchersChanged => self.prune_background(window, cx),
            ChatEvent::BusyChanged | ChatEvent::SessionChanged => {
                let stopped = matches!(
                    chat.read(cx).session().read(cx).lifecycle(),
                    crate::pi::session::Lifecycle::Exited { .. }
                );
                // A pi that stopped is reported by `Stopped`, not as finished work. A turn that
                // ended is finished work also while the chat's watchers keep it alive.
                if stopped || works(chat, cx) {
                    self.update_activity(cx);
                    return;
                }
                if let Some(key) = session_key(chat, cx) {
                    self.finished.insert(key);
                }
                let (notify, attention) = notify_settings(cx);
                if notify {
                    window.push_notification(
                        Notification::success(format!("{title}{}", widgets::i18n::t(": done"))),
                        cx,
                    );
                }
                if attention && !window.is_window_active() {
                    window.request_attention();
                }
                self.prune_background(window, cx);
                self.sidebar.update(cx, |sidebar, cx| sidebar.refresh(cx));
            }
            ChatEvent::NeedsAttention => {
                let (notify, attention) = notify_settings(cx);
                if notify {
                    window.push_notification(
                        Notification::warning(format!(
                            "{title}{}",
                            widgets::i18n::t(" needs your input")
                        )),
                        cx,
                    );
                }
                if attention && !window.is_window_active() {
                    window.request_attention();
                }
                self.update_activity(cx);
            }
            _ => {}
        }
    }

    /// Tells the sidebar which sessions are working, waiting for an answer, or finished
    /// unseen.
    pub(super) fn update_activity(&mut self, cx: &mut Context<Self>) {
        let mut activity = HashMap::new();
        let chats = std::iter::once(&self.chat)
            .chain(self.side_chat())
            .chain(self.background.iter().map(|(chat, _)| chat));
        for chat in chats {
            let Some(key) = session_key(chat, cx) else {
                continue;
            };
            let state = if chat.read(cx).needs_attention() {
                Activity::NeedsYou
            } else if chat.read(cx).session().read(cx).is_busy() {
                Activity::Working
            } else {
                continue;
            };
            activity.insert(key, state);
        }
        for key in &self.finished {
            activity.entry(key.clone()).or_insert(Activity::Done);
        }
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.set_activity(activity, cx));
    }

    pub(crate) fn new_chat_in(
        &mut self,
        cwd: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_new(None, cwd, None, window, cx);
    }

    /// Shows a new session in `folder` (on `host`, or this computer): with `draft`, else with
    /// the one left behind in a new session there.
    pub(super) fn show_new(
        &mut self,
        host: Option<HostId>,
        folder: PathBuf,
        draft: Option<Draft>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A new session whose pi stopped in the background has no row in the sidebar; what it
        // could not send is in its composer.
        let key = DraftKey::New {
            host: host.clone(),
            folder: folder.clone(),
        };
        let stopped = self
            .background
            .iter()
            .find(|(chat, _)| DraftKey::of(chat.read(cx).session().read(cx)) == key)
            .map(|(chat, _)| chat.clone());
        let chat =
            stopped.unwrap_or_else(|| cx.new(|cx| ChatView::new(folder, None, host, window, cx)));
        if let Some(draft) = draft {
            set_draft(&chat, draft, window, cx);
        }
        self.show_chat(chat, window, cx);
    }

    /// Opens a session (on `host`, or this computer), reusing the visible or a background
    /// chat that already has it.
    pub(super) fn open_session(
        &mut self,
        host: Option<HostId>,
        summary: &SessionSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ChatView> {
        let target = Some(summary.path.clone());
        let same = |chat: &Entity<ChatView>, cx: &App| {
            let session = chat.read(cx).session().read(cx);
            // One whose connection ended is started again (Reconnect).
            let ended = session.host().is_some()
                && matches!(
                    session.lifecycle(),
                    crate::pi::session::Lifecycle::Exited { .. }
                );
            session.session_file() == target && session.host() == host.as_ref() && !ended
        };
        if same(&self.chat, cx) {
            return self.chat.clone();
        }
        // The side chat is shown already: go there.
        if let Some(side) = self.side_chat().filter(|side| same(side, cx)).cloned() {
            self.close_pages(cx);
            focus_chat(&side, window, cx);
            return side;
        }
        let existing = self
            .background
            .iter()
            .find(|(chat, _)| same(chat, cx))
            .map(|(chat, _)| chat.clone());
        let chat = existing.unwrap_or_else(|| {
            cx.new(|cx| {
                let mut chat = ChatView::new(
                    summary.cwd.clone(),
                    Some(summary.path.clone()),
                    host.clone(),
                    window,
                    cx,
                );
                // A side chat shows what it took over folded.
                if let Some(prompts) = summary.inherited_prompts {
                    chat.set_inherited_prompts(prompts, cx);
                }
                chat
            })
        });
        self.show_chat(chat.clone(), window, cx);
        chat
    }
}
