//! Chat, Code and Projects: switching modes, the welcome screen, new chats and choosing their
//! folder, and focusing the chat.

use super::*;

impl MainWindow {
    /// A new conversation in `mode`: a chat in the chat folder. A Code session never takes a
    /// folder by itself (that could be the home folder, where listing files makes macOS ask
    /// for Downloads, Documents and the rest): the welcome screen asks which, and when it is
    /// already shown, the system's folder dialog.
    pub(super) fn new_in_default_folder(
        &mut self,
        mode: Mode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match mode {
            Mode::Chat => {
                let folder = cx.global::<AppConfig>().chat_dir.clone();
                self.new_chat_in(folder, window, cx);
            }
            Mode::Code if self.welcome_visible() => self.choose_folder(None, window, cx),
            Mode::Code => {
                self.close_pages(cx);
                self.show_welcome(Mode::Code, window, cx);
            }
        }
    }

    /// The system folder dialog; a new Code session starts in the chosen folder, with the
    /// draft of `moving` (a new session) if that is still shown.
    pub(super) fn choose_folder(
        &mut self,
        moving: Option<EntityId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(widgets::i18n::t("Open").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = paths.await
                && let Some(folder) = paths.pop()
            {
                let _ = this.update_in(cx, |this, window, cx| {
                    let draft = this.take_moving_draft(moving, window, cx);
                    this.show_new(None, folder, draft, window, cx);
                });
            }
        })
        .detach();
    }

    /// Shows the welcome screen for `mode` (nothing running until the user starts something).
    pub(super) fn show_welcome(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        let cwd = cx
            .global::<AppConfig>()
            .home
            .clone()
            .unwrap_or_else(std::env::temp_dir);
        let chat = cx.new(|cx| ChatView::idle(cwd, mode, window, cx));
        self.show_chat(chat, window, cx);
        if !self.welcome {
            self.pi_field.update(cx, |field, cx| field.replay(cx));
        }
        self.welcome = true;
        self.terminal_open = false;
        if self.right_open {
            self.set_right_open(false, cx);
        }
        cx.notify();
    }

    /// Shows `mode`'s start screen ("Start a chat", "Start a coding session"), never an older
    /// conversation; one still working keeps working in the background. Chat has no folder, so
    /// the terminal and side panel close.
    pub(super) fn switch_to_mode(
        &mut self,
        mode: Mode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sidebar.update(cx, |sidebar, cx| {
            sidebar.set_projects_tab(false, window, cx);
            sidebar.set_mode(mode, window, cx);
        });
        if mode == Mode::Chat {
            self.terminal_open = false;
            self.set_right_open(false, cx);
            if self.skills_open {
                self.close_skills(cx);
            }
        }
        if self.welcome && self.mode(cx) == mode {
            self.close_pages(cx);
            return;
        }
        self.show_welcome(mode, window, cx);
    }

    pub(super) fn show_chat_mode(
        &mut self,
        _: &ShowChatMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch_to_mode(Mode::Chat, window, cx);
    }

    pub(super) fn show_code_mode(
        &mut self,
        _: &ShowCodeMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch_to_mode(Mode::Code, window, cx);
    }

    /// Shows the sidebar's Projects tab (and the sidebar, if it was hidden) and the New project
    /// page.
    pub(super) fn show_projects(
        &mut self,
        _: &ShowProjects,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.sidebar_open {
            self.toggle_sidebar(&ToggleSidebar, window, cx);
        }
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.set_projects_tab(true, window, cx));
        self.prompt_new_project(window, cx);
    }

    pub(super) fn new_chat(&mut self, _: &NewChat, window: &mut Window, cx: &mut Context<Self>) {
        // An untouched conversation of the sidebar's mode is already "new": just focus it.
        let mode = self.sidebar.read(cx).mode();
        if self.welcome {
            self.new_in_default_folder(mode, window, cx);
            return;
        }
        if self.mode(cx) == mode && self.chat.read(cx).session().read(cx).is_empty() {
            // The Skills or Settings page covers the chat: going back to it is the new
            // conversation (otherwise the click seems to do nothing).
            self.close_pages(cx);
            focus_chat(&self.chat, window, cx);
            return;
        }
        // On an SSH host, a new session stays on that host and folder.
        let remote = {
            let session = self.chat.read(cx).session().read(cx);
            session
                .host()
                .cloned()
                .filter(|_| mode == Mode::Code)
                .map(|host| (host, session.cwd().to_string_lossy().into_owned()))
        };
        if let Some((host, folder)) = remote {
            self.new_remote_chat(host, folder, window, cx);
            return;
        }
        self.new_in_default_folder(mode, window, cx);
    }

    /// ⌘F: the find bar of the conversation on screen.
    pub(super) fn find_in_chat(
        &mut self,
        _: &FindInChat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.welcome {
            return;
        }
        let chat = self.chat.clone();
        chat.update(cx, |chat, cx| chat.open_find(window, cx));
    }

    pub(super) fn focus_composer(
        &mut self,
        _: &FocusComposer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        focus_chat(&self.chat, window, cx);
    }
}
