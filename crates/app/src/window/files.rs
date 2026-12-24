//! Files: links in a chat, project members' files, sharing them, and opening them in the Finder.

use super::*;

impl MainWindow {
    /// The visible conversation has a project folder (here or on an SSH host), so the
    /// terminal and the diff / files panels apply.
    /// A file an answer or a tool row names: the Files tab shows it (at its line).
    pub(super) fn open_file_link(
        &mut self,
        link: &crate::chat::OpenFileLink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.folder_tools(cx) {
            return;
        }
        // A PDF or a picture on this computer: Pistachio's viewer, over the window.
        let session = self.chat.read(cx).session().read(cx);
        if session.host().is_none() {
            let path = session.cwd().join(&link.path);
            let viewable = crate::chat::conversation::files::picture_mime(&path).is_some()
                || path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"));
            if viewable && path.is_file() {
                self.open_viewable(path, window, cx);
                return;
            }
        }
        self.open_in_files(PathBuf::from(&link.path), link.line, window, cx);
    }

    /// Shows a teammate's conversation, read only.
    pub(super) fn open_theirs(
        &mut self,
        project: String,
        file: PathBuf,
        author: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same = |chat: &Entity<ChatView>, cx: &App| {
            let session = chat.read(cx).session().read(cx);
            session.their().is_some() && session.session_file().as_ref() == Some(&file)
        };
        if same(&self.chat, cx) {
            return;
        }
        let existing = self
            .background
            .iter()
            .find(|(chat, _)| same(chat, cx))
            .map(|(chat, _)| chat.clone());
        let chat = existing.unwrap_or_else(|| {
            cx.new(|cx| ChatView::theirs(file.clone(), project, author, window, cx))
        });
        self.show_chat(chat, window, cx);
    }

    /// Continues the teammate's conversation shown in a copy of one's own, in the same project.
    pub(super) fn copy_to_continue(
        &mut self,
        _: &crate::chat::CopyToContinue,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = self.chat.read(cx).session().read(cx);
        let (Some(theirs), Some(file)) = (session.their().cloned(), session.session_file()) else {
            return;
        };
        let (Some(sessions), Some(chat_dir)) =
            (pi_sessions::sessions_dir(), pi_sessions::chat_dir())
        else {
            return;
        };
        let copied =
            pi_sessions::copy::copy_to_continue(&file, &sessions, &chat_dir).and_then(|copy| {
                pi_sessions::read_summary(&copy)?.ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::InvalidData, "not a session file")
                })
            });
        match copied {
            Ok(summary) => {
                crate::projects::Projects::add_session(cx, &theirs.project, &summary.path);
                drop(self.open_session(None, &summary, window, cx));
            }
            Err(error) => window.push_notification(
                Notification::error(widgets::i18n::tf(
                    "Couldn't copy the conversation: {}",
                    &[&error.to_string()],
                )),
                cx,
            ),
        }
    }

    /// Adds a file named in an answer to the conversation's project.
    pub(super) fn share_file(
        &mut self,
        share: &crate::chat::ShareFile,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = self.chat.read(cx).session().read(cx);
        let (Some(project), None) = (session.project().map(str::to_owned), session.host()) else {
            return;
        };
        let path = session.cwd().join(&share.path);
        crate::projects::files::add(cx, &project, vec![(path, None)]);
    }

    /// Asks, then adds every file of the conversation's folder (as git sees it: ignored files
    /// left out) to its project, each at its path in the folder.
    pub(super) fn share_all_files(
        &mut self,
        _: &crate::chat::ShareAllFiles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = self.chat.read(cx).session().read(cx);
        let (Some(project), None) = (session.project().map(str::to_owned), session.host()) else {
            return;
        };
        let Some(project_name) = cx
            .global::<crate::projects::Projects>()
            .get(&project)
            .map(|project| project.name.clone())
        else {
            return;
        };
        let label = crate::projects::files::add_label(&project, cx).unwrap_or("Add");
        let root = session.cwd().to_path_buf();
        cx.spawn_in(window, async move |_, cx| {
            let (files, cut, bytes) = cx
                .background_executor()
                .spawn({
                    let root = root.clone();
                    async move {
                        let (files, cut) = workspace::files::list_files(&root, SHARE_ALL_LIMIT);
                        let bytes: u64 = files
                            .iter()
                            .filter_map(|file| std::fs::metadata(root.join(file)).ok())
                            .map(|meta| meta.len())
                            .sum();
                        (files, cut, bytes)
                    }
                })
                .await;
            let _ = cx.update(|window, cx| {
                if files.is_empty() {
                    window.push_notification(
                        Notification::info(widgets::i18n::t("This folder has no files to add.")),
                        cx,
                    );
                    return;
                }
                let count = files.len();
                let size = crate::ui::download::size_label(bytes);
                let more = if cut {
                    widgets::i18n::tf(" (the first {}; the folder has more)", &[&count.to_string()])
                } else {
                    String::new()
                };
                let what = if label.starts_with("Share") {
                    widgets::i18n::t("shares them with its members and keeps sharing their changes")
                } else {
                    widgets::i18n::t("copies them into it and keeps their changes")
                };
                window.open_alert_dialog(cx, move |alert, _, _| {
                    let files = files.clone();
                    let (project, root) = (project.clone(), root.clone());
                    alert
                        .title(widgets::i18n::tf(
                            "Add {} files ({}) to “{}”?",
                            &[&count.to_string(), &size, &project_name],
                        ))
                        .description(widgets::i18n::tf(
                            "Every file of this folder that git doesn't ignore{}. The project {}.",
                            &[&more, &what],
                        ))
                        .confirm()
                        .ok_text(if label.starts_with("Share") {
                            widgets::i18n::t("Share all")
                        } else {
                            widgets::i18n::t("Add all")
                        })
                        .on_ok(move |_, _, cx| {
                            let paths = files
                                .iter()
                                .map(|file| (root.join(file), Some(file.clone())))
                                .collect();
                            crate::projects::files::add(cx, &project, paths);
                            true
                        })
                });
            });
        })
        .detach();
    }

    /// Shows a file in the Files tab, opening the panel or the tab if needed. (Not through
    /// [`Self::show_files`], which closes the panel when that tab is already shown.)
    pub(super) fn open_in_files(
        &mut self,
        path: PathBuf,
        line: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.right_panel
            .update(cx, |panel, cx| panel.open_file_at(path, line, window, cx));
        self.set_right_open(true, cx);
    }
}
