//! The sidebar, the right panel (diff, files, watchers) and the terminal.

use super::render::TerminalEdge;
use super::*;

impl MainWindow {
    pub(super) fn toggle_sidebar(
        &mut self,
        _: &ToggleSidebar,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sidebar_open = !self.sidebar_open;
        cx.notify();
    }

    pub(super) fn toggle_right_panel(
        &mut self,
        _: &ToggleRightPanel,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.folder_tools(cx) {
            return;
        }
        self.set_right_open(!self.right_open, cx);
    }

    /// Opens or closes the right panel; a hidden panel stops watching the folder.
    pub(super) fn set_right_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.right_open = open;
        self.right_panel
            .update(cx, |panel, cx| panel.set_visible(open, cx));
        cx.notify();
    }

    pub(super) fn show_tab(&mut self, tab: RightTab, cx: &mut Context<Self>) {
        if !self.folder_tools(cx) {
            return;
        }
        let current = self.right_panel.read(cx).tab();
        if self.right_open && current == tab {
            self.set_right_open(false, cx);
        } else {
            self.right_panel
                .update(cx, |panel, cx| panel.set_tab(tab, cx));
            self.set_right_open(true, cx);
        }
    }

    /// Shows the visible chat's watchers in the side panel. The Watchers tab opens by itself
    /// for a session's first watcher; after that it stays as the user leaves it.
    pub(super) fn sync_watchers(&mut self, cx: &mut Context<Self>) {
        let session = self.watchers_session(cx);
        let watchers = session.read(cx).watchers().cloned();
        self.right_panel
            .update(cx, |panel, cx| panel.set_watchers(watchers, cx));
        if self.folder_tools(cx)
            && self.settings.is_none()
            && session.update(cx, |session, _| session.take_watchers_opening())
        {
            self.right_panel
                .update(cx, |panel, cx| panel.set_tab(RightTab::Watchers, cx));
            self.set_right_open(true, cx);
        }
        cx.notify();
    }

    /// The session whose watchers the side panel shows: the main column's, or the side chat's
    /// while only that one has watchers.
    pub(super) fn watchers_session(&self, cx: &App) -> Entity<PiSession> {
        let main = self.chat.read(cx).session().clone();
        if main.read(cx).watchers().is_some() {
            return main;
        }
        self.side_chat()
            .map(|side| side.read(cx).session().clone())
            .filter(|side| side.read(cx).watchers().is_some())
            .unwrap_or(main)
    }

    pub(super) fn show_watchers(&mut self, cx: &mut Context<Self>) {
        self.show_tab(RightTab::Watchers, cx);
    }

    pub(super) fn show_diff(&mut self, _: &ShowDiff, _: &mut Window, cx: &mut Context<Self>) {
        self.show_tab(RightTab::Diff, cx);
    }

    pub(super) fn show_files(&mut self, _: &ShowFiles, _: &mut Window, cx: &mut Context<Self>) {
        self.show_tab(RightTab::Files, cx);
    }

    pub(super) fn toggle_terminal(
        &mut self,
        _: &ToggleTerminal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.folder_tools(cx) {
            return;
        }
        if self.terminal_open {
            self.terminal_open = false;
            self.save_terminal_height(cx);
            focus_chat(&self.chat, window, cx);
            cx.notify();
            return;
        }
        let cwd = self.cwd(cx);
        match self.host(cx) {
            Some(host) => self.open_remote_terminal(host, cwd, window, cx),
            None => {
                let reuse = self.terminal.as_ref().is_some_and(|terminal| {
                    terminal.read(cx).cwd() == cwd && terminal.read(cx).host().is_none()
                });
                if !reuse && !self.unpark_terminal(&cwd, None, cx) {
                    let terminal = cx.new(|cx| TerminalPanel::new(cwd, window, cx));
                    self.set_terminal(terminal, window, cx);
                }
                self.show_terminal(window, cx);
            }
        }
    }

    /// Shows a terminal on `host` in `cwd` there (reusing an open one for the same place).
    pub(super) fn open_remote_terminal(
        &mut self,
        host: HostId,
        cwd: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reuse = self.terminal.as_ref().is_some_and(|terminal| {
            terminal.read(cx).cwd() == cwd && terminal.read(cx).host() == Some(&host)
        });
        if !reuse && !self.unpark_terminal(&cwd, Some(&host), cx) {
            let (label, ssh) = {
                let hosts = crate::hosts::hosts(cx);
                let hosts = hosts.read(cx);
                (hosts.label(&host), hosts.ssh(&host))
            };
            let Some(ssh) = ssh else { return };
            let terminal =
                cx.new(|cx| TerminalPanel::remote(host, label, &ssh, cwd, None, window, cx));
            self.set_terminal(terminal, window, cx);
        }
        self.show_terminal(window, cx);
    }

    /// `/login` and `/logout`: runs pi's own sign-in in a new terminal, so nothing is typed into
    /// a program running in the user's (kept in the background until this one closes).
    pub(super) fn open_login(
        &mut self,
        login: &OpenLogin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.folder_tools(cx) {
            return;
        }
        let session = self.chat.read(cx).session().clone();
        // pi on a host that uses this computer's models uses its sign-ins too: they are here.
        let hosts = crate::hosts::hosts(cx);
        let host = self
            .host(cx)
            .filter(|host| !hosts.read(cx).uses_local_models(host));
        let terminal = match host {
            Some(host) => {
                let hosts = hosts.read(cx);
                let off = hosts.is_turned_off(&host);
                let (Some(ssh), Some(pi), false) = (hosts.ssh(&host), hosts.pi_command(&host), off)
                else {
                    window.push_notification(
                        widgets::i18n::t("This session's SSH connection is turned off."),
                        cx,
                    );
                    return;
                };
                let label = hosts.label(&host);
                let command = login.remote_command(&pi);
                let cwd = self.cwd(cx);
                cx.new(|cx| {
                    TerminalPanel::remote(host, label, &ssh, cwd, Some(&command), window, cx)
                })
            }
            None => {
                let config = cx.global::<AppConfig>();
                let home = config.home.clone().unwrap_or_else(std::env::temp_dir);
                let pi = config.pi_program.to_string_lossy().into_owned();
                let cwd = if self.local_code(cx) {
                    self.cwd(cx)
                } else {
                    home
                };
                let command = std::iter::once(pi).chain(login.pi_args()).collect();
                cx.new(|cx| TerminalPanel::running(cwd, command, window, cx))
            }
        };
        self.set_terminal(terminal, window, cx);
        self.show_terminal(window, cx);
        let text = login.notice();
        session.update(cx, |session, cx| {
            session.push_notice(transcript::NoticeKind::Info, text, cx);
        });
    }

    pub(super) fn set_terminal(
        &mut self,
        terminal: Entity<TerminalPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self._subscriptions.push(cx.subscribe_in(
            &terminal,
            window,
            |this, terminal, event, window, cx| match event {
                TerminalPanelEvent::Closed => {
                    // A parked terminal's shell exited: let it go.
                    this.parked_terminals.retain(|parked| parked != terminal);
                    if this.terminal.as_ref() == Some(terminal) {
                        this.terminal_open = false;
                        this.terminal = None;
                        focus_chat(&this.chat, window, cx);
                        cx.notify();
                    }
                }
            },
        ));
        if let Some(previous) = self.terminal.replace(terminal) {
            self.parked_terminals.push(previous);
        }
    }

    /// Makes the parked terminal for `cwd` on `host` the current one (parking the current
    /// one). Returns whether there was one.
    pub(super) fn unpark_terminal(
        &mut self,
        cwd: &std::path::Path,
        host: Option<&HostId>,
        cx: &App,
    ) -> bool {
        let Some(index) = self.parked_terminals.iter().position(|terminal| {
            let terminal = terminal.read(cx);
            terminal.cwd() == cwd && terminal.host() == host
        }) else {
            return false;
        };
        let terminal = self.parked_terminals.remove(index);
        if let Some(previous) = self.terminal.replace(terminal) {
            self.parked_terminals.push(previous);
        }
        true
    }

    pub(super) fn show_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.terminal_open = true;
        if let Some(terminal) = &self.terminal {
            let focus = terminal.read(cx).focus_handle(cx);
            focus.focus(window, cx);
        }
        cx.notify();
    }

    /// `/resume`: pick an earlier session of this chat's mode and folder.
    pub(super) fn resume_session(
        &mut self,
        _: &ResumeSession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (folder, current, remote) = {
            let session = self.chat.read(cx).session().read(cx);
            (
                session.cwd().to_path_buf(),
                session.session_file(),
                session.host().is_some(),
            )
        };
        if remote {
            window.push_notification(
                Notification::info(widgets::i18n::t(
                    "Open this host's other sessions from the sidebar.",
                )),
                cx,
            );
            return;
        }
        let sessions: Vec<SessionSummary> = self
            .sidebar
            .read(cx)
            .sessions_in(&folder)
            .into_iter()
            .filter(|session| Some(&session.path) != current.as_ref())
            .take(50)
            .collect();
        if sessions.is_empty() {
            window.push_notification(
                Notification::info(widgets::i18n::t("No earlier sessions here.")),
                cx,
            );
            return;
        }
        let now = std::time::SystemTime::now();
        let items = sessions
            .iter()
            .map(|session| crate::chat::extension_ui::dialogs::PickerItem {
                label: session.title().to_owned(),
                detail: Some(widgets::relative_time(session.modified, now)),
            })
            .collect();
        let view = cx.weak_entity();
        crate::chat::extension_ui::dialogs::open_picker(
            &widgets::i18n::t("Open an earlier session"),
            items,
            move |index, window, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.open_session(None, &sessions[index], window, cx);
                });
            },
            window,
            cx,
        );
    }

    /// Dragging the terminal's top edge: the terminal takes what is below the pointer, and
    /// the chat keeps at least [`MIN_CHAT_HEIGHT`].
    pub(super) fn drag_terminal_edge(
        &mut self,
        event: &DragMoveEvent<TerminalEdge>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let most = (event.bounds.size.height - MIN_CHAT_HEIGHT).max(MIN_TERMINAL_HEIGHT);
        let height =
            (event.bounds.bottom() - event.event.position.y).clamp(MIN_TERMINAL_HEIGHT, most);
        if height != self.terminal_height {
            self.terminal_height = height;
            cx.notify();
        }
    }

    pub(super) fn save_terminal_height(&mut self, cx: &mut Context<Self>) {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let height = f32::from(self.terminal_height).round().clamp(0., 10_000.) as u16;
        UiState::update(cx, |state| state.terminal_height = Some(height));
    }
}
