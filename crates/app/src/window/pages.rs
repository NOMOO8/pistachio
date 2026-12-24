//! The pages that cover the chat (Skills, Settings), and checking for updates.

use super::*;

impl MainWindow {
    /// Shows (or hides) the Skills page for the visible Code session.
    pub(super) fn toggle_skills(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.skills_open {
            self.close_skills(cx);
            focus_chat(&self.chat, window, cx);
            cx.notify();
            return;
        }
        if self.mode(cx) != Mode::Code {
            return;
        }
        self.close_settings(cx);
        self.close_new_project(cx);
        let session = self.chat.read(cx).session().clone();
        let reuse = self.skills.as_ref().is_some_and(|(skills, _)| {
            let current = skills.read(cx).session_entity();
            let (a, b) = (current.read(cx), session.read(cx));
            a.cwd() == b.cwd() && a.host() == b.host()
        });
        if reuse {
            if let Some((skills, _)) = &self.skills {
                skills.update(cx, |skills, cx| skills.set_session(session, cx));
            }
        } else {
            let skills = cx.new(|cx| crate::skills::SkillsView::new(session, window, cx));
            let subscription = cx.subscribe_in(
                &skills,
                window,
                |this, _, event: &crate::skills::SkillsEvent, window, cx| match event {
                    // pi reads skills (and project trust) only when it starts.
                    crate::skills::SkillsEvent::Changed => {
                        this.reload_models(None, ReloadReason::Skills, window, cx);
                    }
                },
            );
            self.skills = Some((skills, subscription));
        }
        self.skills_open = true;
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.set_skills_active(true, cx));
        cx.notify();
    }

    pub(super) fn close_skills(&mut self, cx: &mut Context<Self>) {
        self.skills_open = false;
        // The page holds its chat's pi session; keeping it would keep that pi running.
        self.skills = None;
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.set_skills_active(false, cx));
    }

    /// Opens the last session of the start mode on this computer ("Reopen the last session";
    /// one on an SSH host is restored once the host connects).
    pub(super) fn reopen_last_local_session(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = self.sidebar.read(cx).mode();
        let Some(last) = cx
            .default_global::<UiState>()
            .last_sessions
            .get(&mode)
            .filter(|last| last.host.is_none())
            .cloned()
        else {
            return;
        };
        let Some(dir) = cx.global::<AppConfig>().sessions_dir.clone() else {
            return;
        };
        if let Some(summary) = pi_sessions::scan(&dir)
            .into_iter()
            .find(|summary| summary.path == last.file)
        {
            drop(self.open_session(None, &summary, window, cx));
        }
    }

    /// Whether the chat column shows a page (Skills or Settings) instead of the chat.
    pub(super) fn page_open(&self) -> bool {
        self.skills_open || self.settings.is_some() || self.new_project.is_some()
    }

    /// Back from the Skills, Settings or New project page to the chat behind it.
    pub(super) fn close_pages(&mut self, cx: &mut Context<Self>) {
        if self.page_open() {
            self.close_skills(cx);
            self.close_settings(cx);
            self.close_new_project(cx);
            cx.notify();
        }
    }

    /// Shows (or hides) the Settings page.
    pub(super) fn toggle_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            self.close_settings(cx);
            focus_chat(&self.chat, window, cx);
            cx.notify();
            return;
        }
        if self.skills_open {
            self.close_skills(cx);
        }
        self.close_new_project(cx);
        // The page is about this computer's models.
        let models = if self.models_host(cx).is_none() {
            self.chat
                .read(cx)
                .session()
                .read(cx)
                .models()
                .iter()
                .map(|model| (model.provider.clone(), model.id.clone(), model.name.clone()))
                .collect()
        } else {
            Vec::new()
        };
        let view = cx.new(|cx| SettingsView::new(models, window, cx));
        let subscription = cx.subscribe_in(&view, window, Self::on_settings_event);
        self.settings = Some((view, subscription));
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.set_settings_active(true, cx));
        cx.notify();
    }

    pub(super) fn close_settings(&mut self, cx: &mut Context<Self>) {
        if self.settings.take().is_some() {
            self.sidebar
                .update(cx, |sidebar, cx| sidebar.set_settings_active(false, cx));
        }
    }

    /// Esc with the focus outside the message box (in the conversation, after a dialog closed):
    /// stops the visible chat's agent while it works, in Chat and Code alike.
    pub(super) fn interrupt_agent(
        &mut self,
        _: &crate::app::actions::InterruptAgent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The side chat's agent when the focus is in the side chat.
        let chat = self
            .side_chat()
            .filter(|side| side.focus_handle(cx).contains_focused(window, cx))
            .unwrap_or(&self.chat);
        let session = chat.read(cx).session().clone();
        if session.read(cx).is_busy() {
            session.update(cx, |session, cx| session.interrupt(cx));
        } else {
            cx.propagate();
        }
    }

    pub(super) fn open_settings(
        &mut self,
        _: &OpenSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.is_none() {
            self.toggle_settings(window, cx);
        }
    }

    /// The Models dialog at the model a reply ran out of room with, where pi of the visible
    /// session reads models.json.
    pub(super) fn open_model_limits(
        &mut self,
        open: &crate::app::actions::OpenModelLimits,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = ModelsOpen::Model {
            provider: open.provider.clone(),
            model: open.model.clone(),
        };
        let host = self.models_host(cx);
        self.open_models_dialog(open, host, window, cx);
    }

    /// Settings → Sandboxing & Security (from a session's sandbox badge).
    pub(super) fn open_security_settings(
        &mut self,
        _: &crate::app::actions::OpenSecuritySettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.is_none() {
            self.toggle_settings(window, cx);
            if let Some(settings) = self.settings.as_ref().map(|s| s.0.clone()) {
                settings.update(cx, |settings, _| settings.start_on_security());
            }
        }
    }

    pub(super) fn on_settings_event(
        &mut self,
        _: &Entity<SettingsView>,
        event: &SettingsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SettingsEvent::Models(open) => self.open_models_dialog(open.clone(), None, window, cx),
            SettingsEvent::ModelsRemoved(note) => {
                window.push_notification(note.clone(), cx);
                // The visible session's pi reads this computer's models.json.
                if !self.welcome && self.models_host(cx).is_none() {
                    self.reload_models(None, ReloadReason::Models, window, cx);
                }
            }
            SettingsEvent::Host(action) => self.on_saved_host_action(action, window, cx),
            SettingsEvent::CheckForUpdates => self.check_for_updates(true, window, cx),
        }
    }

    /// Looks for a newer release in the background. `manual` (the menu or Settings) also says
    /// when there is none or the check failed; at start a skipped version is not offered.
    pub(super) fn check_for_updates(
        &mut self,
        manual: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if manual {
            Self::show_update_check(window, cx);
        }
        let task = cx
            .background_executor()
            .spawn(async { updates::fetch_latest() });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.update_check_done(manual, result, window, cx);
            });
        })
        .detach();
    }

    /// Says that updates are looked for, until [`Self::update_check_done`].
    pub(super) fn show_update_check(window: &mut Window, cx: &mut App) {
        let checking = Notification::new()
            .message(widgets::i18n::t("Checking for updates…"))
            .id::<UpdateCheck>()
            .autohide(false);
        window.push_notification(checking, cx);
    }

    pub(super) fn update_check_done(
        &mut self,
        manual: bool,
        result: Result<Option<updates::Release>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = updates::compared_version();
        match result {
            Ok(Some(release)) if updates::is_newer(&release.version, &current) => {
                if manual {
                    window.remove_notification::<UpdateCheck>(cx);
                }
                let skipped = cx.global::<AppSettings>().skipped_version.as_deref()
                    == Some(release.version.as_str());
                // At start, never over the card that says what the last update changed.
                if manual || (!skipped && self.update_prompt.is_none()) {
                    self.offer_update(release, window, cx);
                }
            }
            Ok(_) if manual => window.push_notification(
                Notification::success(widgets::i18n::tf(
                    "You have the latest version (Pistachio {}).",
                    &[&current],
                ))
                .id::<UpdateCheck>(),
                cx,
            ),
            Err(error) if manual => window.push_notification(
                Notification::error(widgets::i18n::tf(
                    "Could not check for updates: {}",
                    &[&error],
                ))
                .id::<UpdateCheck>(),
                cx,
            ),
            Ok(_) => {}
            Err(error) => log::info!("update check failed: {error}"),
        }
    }
}
