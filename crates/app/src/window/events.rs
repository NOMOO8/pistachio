//! What the window does when the sidebar or a chat reports something, and reloading a
//! conversation's session.

use super::*;

impl MainWindow {
    pub(super) fn on_sidebar_event(
        &mut self,
        _: &Entity<Sidebar>,
        event: &SidebarEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            // Clicking a conversation shows it, even the one already behind the Skills or
            // Settings page (opening it is a no-op then, so close the page here).
            SidebarEvent::Open(None, summary) => {
                self.close_pages(cx);
                drop(self.open_session(None, summary, window, cx));
            }
            SidebarEvent::Open(Some(host), summary) => {
                self.close_pages(cx);
                let target = RemoteTarget {
                    host: host.clone(),
                    folder: summary.cwd.clone(),
                    file: Some(summary.path.clone()),
                };
                self.open_remote(target, window, cx);
            }
            SidebarEvent::NewChat => self.new_chat(&NewChat, window, cx),
            SidebarEvent::NewInFolder(None, folder) => self.new_chat_in(folder.clone(), window, cx),
            SidebarEvent::NewInFolder(Some(host), folder) => {
                let target = RemoteTarget {
                    host: host.clone(),
                    folder: folder.clone(),
                    file: None,
                };
                self.open_remote(target, window, cx);
            }
            SidebarEvent::ModeChanged(mode) => self.switch_to_mode(*mode, window, cx),
            SidebarEvent::Collapse => self.toggle_sidebar(&ToggleSidebar, window, cx),
            SidebarEvent::Delete(host, summary) => {
                self.confirm_delete(host.clone(), summary.clone(), window, cx);
            }
            SidebarEvent::Rename(host, summary) => {
                self.prompt_rename(host.clone(), summary.clone(), window, cx);
            }
            SidebarEvent::ConnectHost(host) => self.open_connect_flow(host.clone(), window, cx),
            SidebarEvent::ShowSkills => self.toggle_skills(window, cx),
            SidebarEvent::ShowSettings => self.toggle_settings(window, cx),
            SidebarEvent::DeleteFolder(host, folder) => {
                self.confirm_delete_folder(host.clone(), folder.clone(), window, cx);
            }
            SidebarEvent::NewProject => self.prompt_new_project(window, cx),
            SidebarEvent::NewInProject(id, mode) => {
                self.new_in_project(id.clone(), *mode, window, cx);
            }
            SidebarEvent::InviteToProject(id) => self.prompt_invite(id.clone(), window, cx),
            SidebarEvent::RenameProject(id) => {
                self.prompt_rename_project(id.clone(), window, cx);
            }
            SidebarEvent::ProjectSettings(id) => {
                self.open_project_settings(id.clone(), window, cx);
            }
            SidebarEvent::DeleteProject(id) => {
                self.confirm_delete_project(id.clone(), window, cx);
            }
            SidebarEvent::LeaveSharedProject(id) => {
                self.confirm_leave_shared_project(id.clone(), window, cx);
            }
            SidebarEvent::ShowArtifacts(id) => self.show_artifacts(id, cx),
            SidebarEvent::OpenTheirs(project, file, author) => {
                self.close_pages(cx);
                self.open_theirs(project.clone(), file.clone(), author.clone(), window, cx);
            }
            SidebarEvent::RemoveProjectFile(id, name) => {
                self.confirm_remove_project_file(id.clone(), name.clone(), window, cx);
            }
            SidebarEvent::OpenArtifact(id, path) => {
                self.open_artifact(id, path.clone(), window, cx);
            }
            SidebarEvent::MoveToProject(session, id) => {
                self.move_to_project(session, id.as_deref(), cx);
            }
        }
    }

    pub(super) fn on_chat_event(
        &mut self,
        _: &Entity<ChatView>,
        event: &ChatEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ChatEvent::SessionChanged | ChatEvent::BusyChanged
                if self.run_pending_reload(window, cx) => {}
            ChatEvent::SessionChanged => {
                let session_file = self.chat.read(cx).session().read(cx).session_file();
                let host = self.host(cx);
                remember(&self.chat, cx);
                self.sidebar.update(cx, |sidebar, cx| {
                    sidebar.set_active(session_file, host.clone(), cx);
                    sidebar.refresh(cx);
                });
                self.update_activity(cx);
                if let Some(host) = host {
                    crate::hosts::hosts(cx)
                        .update(cx, |hosts, cx| hosts.refresh_sessions(&host, cx));
                }
                self.right_panel.update(cx, |panel, cx| panel.refresh(cx));
                cx.notify();
            }
            ChatEvent::Reconnect => self.reconnect(window, cx),
            ChatEvent::BusyChanged | ChatEvent::NeedsAttention | ChatEvent::Stopped => {
                self.update_activity(cx);
            }
            ChatEvent::WatchersChanged => self.sync_watchers(cx),
            ChatEvent::Composer(event) => match event {
                // A new session moves: what is typed in it comes along.
                ComposerEvent::ChangeFolder(folder) => {
                    let moving = Some(self.chat.entity_id());
                    // A new session of a project stays in it.
                    let project = self
                        .chat
                        .read(cx)
                        .session()
                        .read(cx)
                        .project()
                        .map(str::to_owned);
                    let draft = self.take_moving_draft(moving, window, cx);
                    crate::projects::Projects::set_next(cx, project);
                    self.show_new(None, folder.clone(), draft, window, cx);
                    crate::projects::Projects::set_next(cx, None);
                }
                ComposerEvent::ChooseHost(None) => {
                    if self.chat.read(cx).session().read(cx).host().is_some() {
                        // Which folder here is asked, never guessed.
                        let moving = Some(self.chat.entity_id());
                        self.choose_folder(moving, window, cx);
                    }
                }
                ComposerEvent::ChooseHost(Some(host)) | ComposerEvent::BrowseRemote(host) => {
                    self.open_connect_flow(host.clone(), window, cx);
                    self.moving = Some(self.chat.entity_id());
                }
                ComposerEvent::AddHost => {
                    self.open_add_host(window, cx);
                    self.moving = Some(self.chat.entity_id());
                }
                ComposerEvent::ManageHosts => self.open_manage_hosts(window, cx),
                ComposerEvent::Models => {
                    let host = self.models_host(cx);
                    self.open_models_dialog(ModelsOpen::Start, host, window, cx);
                }
            },
        }
    }

    /// `/reload`: restarts the visible session's pi, which reads sign-ins, extensions, skills
    /// and settings when it starts.
    pub(super) fn reload_session(
        &mut self,
        _: &ReloadSession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let off = self
            .host(cx)
            .is_some_and(|host| crate::hosts::hosts(cx).read(cx).is_turned_off(&host));
        if off {
            window.push_notification(
                widgets::i18n::t("This session's SSH connection is turned off."),
                cx,
            );
            return;
        }
        let busy = self.chat.read(cx).session().read(cx).is_busy();
        self.reload_models(None, ReloadReason::Asked, window, cx);
        if !busy {
            window.push_notification(widgets::i18n::t("Restarted pi."), cx);
        }
    }
}
