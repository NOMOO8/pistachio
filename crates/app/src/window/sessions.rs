//! Deleting and renaming conversations and folders.

use super::*;

impl MainWindow {
    pub(crate) fn confirm_delete(
        &mut self,
        host: Option<HostId>,
        summary: SessionSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.weak_entity();
        let title = summary.title().to_owned();
        let description = match &host {
            Some(host) => widgets::i18n::tf(
                "The session file is moved to the trash on {} and can be restored from there.",
                &[&crate::hosts::hosts(cx).read(cx).label(host)],
            ),
            None => widgets::i18n::t(
                "The session file is moved to the trash and can be restored from there.",
            ),
        };
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (weak, summary, host) = (weak.clone(), summary.clone(), host.clone());
            alert
                .title(widgets::i18n::tf("Move “{}” to the trash?", &[&title]))
                .description(description.clone())
                .confirm()
                .ok_text(widgets::i18n::t("Move to trash"))
                .ok_variant(component::button::ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let host = host.clone();
                    let _ = weak.update(cx, |this, cx| {
                        this.delete_session(host, &summary, window, cx);
                    });
                    true
                })
        });
    }

    /// Asks before moving every session of `folder` (on `host`) to the trash. The folder
    /// itself and its files are not touched.
    pub(super) fn confirm_delete_folder(
        &mut self,
        host: Option<HostId>,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sessions: Vec<SessionSummary> = match &host {
            None => self.sidebar.read(cx).sessions_in(&folder),
            Some(host) => crate::hosts::hosts(cx)
                .read(cx)
                .sessions(host)
                .iter()
                .filter(|session| session.cwd == folder)
                .cloned()
                .collect(),
        };
        if sessions.is_empty() {
            return;
        }
        let count = sessions.len();
        let name = folder.file_name().map_or_else(
            || folder.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let place = match &host {
            Some(host) => widgets::i18n::tf(
                " on {}",
                &[&crate::hosts::hosts(cx).read(cx).label(host)],
            ),
            None => String::new(),
        };
        let sessions_text = if count == 1 {
            widgets::i18n::t("its session")
        } else {
            widgets::i18n::tf("its {} sessions", &[&count.to_string()])
        };
        let description = widgets::i18n::tf(
            "This moves {} to the trash{}, so the folder leaves the sidebar. The folder {} and \
             its files are not touched.",
            &[&sessions_text, &place, &folder.display().to_string()],
        );
        let ok_text = if count == 1 {
            widgets::i18n::t("Move 1 session to trash")
        } else {
            widgets::i18n::tf("Move {} sessions to trash", &[&count.to_string()])
        };
        let weak = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (weak, host, folder, sessions) =
                (weak.clone(), host.clone(), folder.clone(), sessions.clone());
            alert
                .title(widgets::i18n::tf(
                    "Remove “{}” from the sidebar?",
                    &[&name],
                ))
                .description(description.clone())
                .confirm()
                .ok_text(ok_text.clone())
                .ok_variant(component::button::ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let (host, folder, sessions) = (host.clone(), folder.clone(), sessions.clone());
                    let _ = weak.update(cx, |this, cx| {
                        this.delete_folder_sessions(host, &folder, sessions, window, cx);
                    });
                    true
                })
        });
    }

    pub(super) fn delete_folder_sessions(
        &mut self,
        host: Option<HostId>,
        folder: &std::path::Path,
        sessions: Vec<SessionSummary>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths: Vec<PathBuf> = sessions.into_iter().map(|session| session.path).collect();
        let in_folder = |chat: &Entity<ChatView>, cx: &App| {
            let session = chat.read(cx).session().read(cx);
            session.host() == host.as_ref()
                && (session.cwd() == folder
                    || session
                        .session_file()
                        .is_some_and(|file| paths.contains(&file)))
        };
        if !self.welcome && in_folder(&self.chat, cx) {
            self.show_welcome(Mode::Code, window, cx);
        }
        self.background.retain(|(chat, _)| !in_folder(chat, cx));
        for path in &paths {
            self.drafts.forget(host.as_ref(), path);
            self.renames.remove(&(host.clone(), path.clone()));
        }
        match host {
            Some(host) => {
                let task = crate::hosts::hosts(cx)
                    .update(cx, |hosts, cx| hosts.trash_sessions(&host, paths, cx));
                cx.spawn_in(window, async move |_, cx| {
                    if let Err(error) = task.await {
                        let _ = cx.update(|window, cx| {
                            window.push_notification(
                                widgets::i18n::tf(
                                    "Some sessions could not be moved to the trash: {}",
                                    &[&error],
                                ),
                                cx,
                            );
                        });
                    }
                })
                .detach();
            }
            None => {
                let task = self
                    .sidebar
                    .update(cx, |sidebar, cx| sidebar.trash_sessions(paths, cx));
                let folder = folder.to_path_buf();
                cx.spawn_in(window, async move |_, cx| {
                    if let Err(error) = task.await {
                        log::warn!("could not trash sessions of {}: {error}", folder.display());
                        let _ = cx.update(|window, cx| {
                            window.push_notification(
                                widgets::i18n::tf(
                                    "Some sessions could not be moved to the trash: {}",
                                    &[&error],
                                ),
                                cx,
                            );
                        });
                    }
                })
                .detach();
            }
        }
    }

    pub(crate) fn delete_session(
        &mut self,
        host: Option<HostId>,
        summary: &SessionSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let matches = |chat: &Entity<ChatView>, cx: &App| {
            let session = chat.read(cx).session().read(cx);
            session.session_file().as_deref() == Some(summary.path.as_path())
                && session.host() == host.as_ref()
        };
        if matches(&self.chat, cx) {
            match &host {
                Some(host) => {
                    let folder = summary.cwd.to_string_lossy().into_owned();
                    self.new_remote_chat(host.clone(), folder, window, cx);
                }
                None => self.new_chat_in(summary.cwd.clone(), window, cx),
            }
        }
        if self.side_chat().is_some_and(|side| matches(side, cx)) {
            self.set_side(None, window, cx);
        }
        self.background.retain(|(chat, _)| !matches(chat, cx));
        self.drafts.forget(host.as_ref(), &summary.path);
        self.renames.remove(&(host.clone(), summary.path.clone()));
        if let Some(host) = host {
            let task = crate::hosts::hosts(cx).update(cx, |hosts, cx| {
                hosts.trash_session(&host, summary.path.clone(), cx)
            });
            cx.spawn_in(window, async move |_, cx| {
                if let Err(error) = task.await {
                    let _ = cx.update(|window, cx| {
                        window.push_notification(
                            widgets::i18n::tf(
                                "Could not move the session to the trash: {}",
                                &[&error],
                            ),
                            cx,
                        );
                    });
                }
            })
            .detach();
            return;
        }
        crate::pi::recall::Recall::update(cx, |recall| recall.forget(&summary.path));
        let path = summary.path.clone();
        let task = self.sidebar.update(cx, |sidebar, cx| {
            sidebar.trash_sessions(vec![path.clone()], cx)
        });
        cx.spawn_in(window, async move |_, cx| {
            if let Err(error) = task.await {
                log::warn!("could not trash {}: {error}", path.display());
                let _ = cx.update(|window, cx| {
                    window.push_notification(
                        widgets::i18n::tf("Could not move the session to the trash: {}", &[&error]),
                        cx,
                    );
                });
            }
        })
        .detach();
    }

    pub(super) fn prompt_rename(
        &mut self,
        host: Option<HostId>,
        summary: SessionSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).default_value(summary.title().to_owned());
            input.select_all(window, cx);
            input
        });
        let weak = cx.weak_entity();
        let submit = on_submit(&input, window, cx, move |name, window, cx| {
            window.close_dialog(cx);
            let name = name.trim().to_owned();
            if !name.is_empty() {
                let (host, summary) = (host.clone(), summary.clone());
                let _ = weak.update(cx, |this, cx| {
                    this.rename_session(host, &summary, name, window, cx);
                });
            }
        });
        let focus = input.focus_handle(cx);
        open_form_dialog(Some(focus), window, cx, move |dialog, _, _| {
            let submit = submit.clone();
            dialog
                .title(widgets::i18n::t("Rename chat"))
                .w(px(420.))
                .child(Input::new(&input))
                .footer(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("rename-cancel")
                                .label(widgets::i18n::t("Cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("rename-ok")
                                .primary()
                                .label(widgets::i18n::t("Rename"))
                                .on_click(move |_, window, cx| submit(window, cx)),
                        ),
                )
        });
    }

    /// The pi of an open (visible or background) chat showing this session, unless it ended.
    pub(super) fn open_pi(
        &self,
        key: &(Option<HostId>, PathBuf),
        cx: &App,
    ) -> Option<Entity<PiSession>> {
        use crate::pi::session::Lifecycle;
        std::iter::once(&self.chat)
            .chain(self.side_chat())
            .chain(self.background.iter().map(|(chat, _)| chat))
            .find(|chat| {
                session_key(chat, cx).as_ref() == Some(key)
                    && matches!(
                        chat.read(cx).session().read(cx).lifecycle(),
                        Lifecycle::Starting | Lifecycle::Ready
                    )
            })
            .map(|chat| chat.read(cx).session().clone())
    }

    /// Renames a session without showing it. Renames go through pi so the session file stays
    /// pi's (on the host, for remote sessions): the pi of its open chat, else one started just
    /// for this.
    pub(super) fn rename_session(
        &mut self,
        host: Option<HostId>,
        summary: &SessionSummary,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = (host, summary.path.clone());
        let session = match (self.open_pi(&key, cx), &key.0) {
            (Some(session), _) => session,
            (None, Some(host)) if !crate::hosts::hosts(cx).read(cx).status(host).is_ready() => {
                let label = crate::hosts::hosts(cx).read(cx).label(host);
                window.push_notification(
                    Notification::info(widgets::i18n::tf(
                        "Connect to {} to rename its sessions.",
                        &[&label],
                    )),
                    cx,
                );
                return;
            }
            (None, host) => {
                let (cwd, file) = (summary.cwd.clone(), summary.path.clone());
                cx.new(|cx| PiSession::new(cwd, Some(file), host.clone(), cx))
            }
        };
        let renamed = session.update(cx, |session, cx| {
            session.rename_when_ready(name.clone(), cx)
        });
        let renamed = renamed.with_timeout(RENAME_TIMEOUT, cx.background_executor());
        let running = key.clone();
        let task = cx.spawn_in(window, async move |this, cx| {
            let result = renamed
                .await
                .unwrap_or_else(|_| Err(widgets::i18n::t("pi did not answer.")));
            let _ = this.update_in(cx, |this, window, cx| {
                let open = this.open_pi(&key, cx);
                match (result, open) {
                    (Ok(()), Some(open)) if open != session => {
                        // Opened meanwhile: its pi may have read the file before.
                        open.update(cx, |open, cx| open.rename(name, cx));
                    }
                    (Ok(()), _) => {}
                    (Err(error), _) => window.push_notification(
                        Notification::error(widgets::i18n::tf(
                            "Could not rename the session: {}",
                            &[&error],
                        )),
                        cx,
                    ),
                }
                if let Some(host) = &key.0 {
                    crate::hosts::hosts(cx)
                        .update(cx, |hosts, cx| hosts.refresh_sessions(host, cx));
                }
                // Lets the pi started for this go.
                drop(session);
                this.renames.remove(&key);
            });
        });
        self.renames.insert(running, task);
    }

    // ---- actions -------------------------------------------------------------
}
