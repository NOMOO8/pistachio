//! SSH hosts: opening conversations on them, connecting, their models, and managing them.

use super::*;

impl MainWindow {
    /// Opens a session on an SSH host: right away when the host is ready, else through the
    /// connect dialog (trust prompt, password, pi install), which opens it once connected.
    pub(super) fn open_remote(
        &mut self,
        target: RemoteTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ready = crate::hosts::hosts(cx)
            .read(cx)
            .status(&target.host)
            .is_ready();
        if ready {
            self.open_remote_now(target, window, cx);
            return;
        }
        let host = target.host.clone();
        self.pending_remote = Some((target, false));
        self.open_connect_dialog(host, true, window, cx);
    }

    pub(super) fn open_remote_now(
        &mut self,
        target: RemoteTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let RemoteTarget { host, folder, file } = target;
        match file {
            Some(file) => {
                let summary = crate::hosts::hosts(cx)
                    .read(cx)
                    .sessions(&host)
                    .iter()
                    .find(|session| session.path == file)
                    .cloned()
                    .unwrap_or_else(|| SessionSummary {
                        path: file,
                        id: String::new(),
                        cwd: folder,
                        name: None,
                        first_prompt: None,
                        side_chat_of: None,
                        inherited_prompts: None,
                        modified: std::time::SystemTime::UNIX_EPOCH,
                    });
                drop(self.open_session(Some(host), &summary, window, cx));
            }
            None => {
                let folder = folder.to_string_lossy().into_owned();
                self.new_remote_chat(host, folder, window, cx);
            }
        }
        let after = std::mem::take(&mut self.after_remote);
        if !after.is_empty() {
            self.open_panels(&after, window, cx);
        }
    }

    /// Opens the session restored at startup once its host connected quietly and listed its
    /// sessions, if the session still exists there (dropped if the host cannot be used without
    /// asking, or the session is gone).
    pub(super) fn check_pending_remote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((target, true)) = self.pending_remote.clone() else {
            return;
        };
        let (status, loaded, exists) = {
            let hosts = crate::hosts::hosts(cx);
            let hosts = hosts.read(cx);
            let exists = hosts
                .sessions(&target.host)
                .iter()
                .any(|session| Some(&session.path) == target.file.as_ref());
            (
                hosts.status(&target.host),
                hosts.sessions_loaded(&target.host),
                exists,
            )
        };
        if status.is_ready() && loaded {
            self.pending_remote = None;
            // Only if the user has not started something else meanwhile.
            let chat = self.chat.read(cx);
            if exists
                && chat.session().read(cx).is_empty()
                && !chat.composer().read(cx).has_draft(cx)
            {
                self.open_remote_now(target, window, cx);
            }
        } else if !status.is_ready()
            && !status.is_busy()
            && status != crate::hosts::HostStatus::Idle
        {
            self.pending_remote = None;
        }
    }

    /// Connects to the visible session's host again and resumes the session.
    pub(super) fn reconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (host, folder, file) = {
            let session = self.chat.read(cx).session().read(cx);
            match session.host().cloned() {
                Some(host) => {
                    let file = session.session_file().filter(|_| !session.is_new());
                    (host, session.cwd().to_path_buf(), file)
                }
                None => {
                    // A local pi: start it again on the same session file.
                    self.reload_models(None, ReloadReason::Models, window, cx);
                    return;
                }
            }
        };
        self.pending_remote = Some((
            RemoteTarget {
                host: host.clone(),
                folder,
                file,
            },
            false,
        ));
        self.open_connect_dialog(host, true, window, cx);
    }

    /// "Add SSH connection": on success continues straight to connecting.
    pub(super) fn open_add_host(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.moving = None;
        let add = cx.new(AddHost::new);
        self.dialog_subscription =
            Some(
                cx.subscribe_in(&add, window, |this, _, event: &AddHostEvent, window, cx| {
                    let AddHostEvent::Added(host) = event;
                    window.close_dialog(cx);
                    let moving = this.moving;
                    this.open_connect_flow(host.clone(), window, cx);
                    this.moving = moving;
                }),
            );
        open_form_dialog(None, window, cx, move |dialog, _, _| {
            dialog
                .title(widgets::i18n::t("Add SSH connection"))
                .w(px(480.))
                .child(add.clone())
        });
    }

    /// Connects to `host` (trust prompt, password, pi install) and lets the user pick a
    /// folder there.
    pub(super) fn open_connect_flow(
        &mut self,
        host: HostId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_remote = None;
        self.open_connect_dialog(host, false, window, cx);
    }

    /// The connect dialog; with `auto_open` it closes itself once the host is ready and
    /// opens [`Self::pending_remote`].
    pub(super) fn open_connect_dialog(
        &mut self,
        host: HostId,
        auto_open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.moving = None;
        let label = crate::hosts::hosts(cx).read(cx).label(&host);
        let title = if auto_open {
            widgets::i18n::tf("Connecting to {}", &[&label])
        } else {
            widgets::i18n::tf("Open a folder on {}", &[&label])
        };
        let flow = cx.new(|cx| ConnectFlow::new(host, auto_open, window, cx));
        self.dialog_subscription = Some(cx.subscribe_in(
            &flow,
            window,
            |this, _, event: &ConnectFlowEvent, window, cx| match event {
                ConnectFlowEvent::Open { host, folder } => {
                    window.close_dialog(cx);
                    let moving = this.moving.take();
                    let draft = this.take_moving_draft(moving, window, cx);
                    this.show_new_remote(host.clone(), folder.clone(), draft, window, cx);
                }
                ConnectFlowEvent::OpenTerminal { host } => {
                    window.close_dialog(cx);
                    this.open_remote_terminal(host.clone(), PathBuf::from("~"), window, cx);
                }
                ConnectFlowEvent::Ready { host } => {
                    window.close_dialog(cx);
                    if let Some((target, _)) = this.pending_remote.take()
                        && target.host == *host
                    {
                        this.open_remote_now(target, window, cx);
                    }
                }
            },
        ));
        open_form_dialog(None, window, cx, move |dialog, _, _| {
            dialog.title(title.clone()).w(px(520.)).child(flow.clone())
        });
    }

    /// The SSH host whose own models the visible session's pi uses; `None` when they are this
    /// computer's.
    pub(super) fn models_host(&self, cx: &App) -> Option<HostId> {
        self.host(cx)
            .filter(|host| !crate::hosts::hosts(cx).read(cx).uses_local_models(host))
    }

    /// The Models dialog, for this computer's models or those of `host`. After saving, pi restarts
    /// on the same session to load the file.
    pub(super) fn open_models_dialog(
        &mut self,
        open: ModelsOpen,
        host: Option<HostId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::models::dialog::{ModelsDialog, ModelsDialogEvent};
        let title = match &host {
            Some(host) => widgets::i18n::tf(
                "Models on {}",
                &[&crate::hosts::hosts(cx).read(cx).label(host)],
            ),
            None => widgets::i18n::t("Models"),
        };
        // The visible session's pi reads this file.
        let visible = !self.welcome && self.models_host(cx) == host;
        let mut available = HashMap::new();
        if visible {
            for model in self.chat.read(cx).session().read(cx).models() {
                *available.entry(model.provider.clone()).or_insert(0) += 1;
            }
        }
        let can_sign_in = visible && self.folder_tools(cx);
        let dialog = cx.new(|cx| ModelsDialog::new(host, open, available, can_sign_in, window, cx));
        self.dialog_subscription = Some(cx.subscribe_in(
            &dialog,
            window,
            move |this, _, event: &ModelsDialogEvent, window, cx| {
                if !matches!(event, ModelsDialogEvent::Changed { .. }) {
                    window.close_dialog(cx);
                }
                match event {
                    ModelsDialogEvent::Changed { select } => {
                        if let Some((settings, _)) = &this.settings {
                            settings.update(cx, SettingsView::models_changed);
                        }
                        if visible {
                            this.reload_models(select.clone(), ReloadReason::Models, window, cx);
                        }
                    }
                    ModelsDialogEvent::Saved { select, note } => {
                        if let Some(note) = note {
                            window.push_notification(note.clone(), cx);
                        }
                        if let Some((settings, _)) = &this.settings {
                            settings.update(cx, SettingsView::models_changed);
                        }
                        if visible {
                            this.reload_models(select.clone(), ReloadReason::Models, window, cx);
                        }
                    }
                    ModelsDialogEvent::SignIn(provider) => {
                        this.close_settings(cx);
                        let login = OpenLogin {
                            logout: false,
                            provider: Some(provider.clone()),
                        };
                        this.open_login(&login, window, cx);
                    }
                }
            },
        ));
        open_form_dialog(None, window, cx, move |dialog_view, _, _| {
            dialog_view
                .title(title.clone())
                .w(px(600.))
                .child(dialog.clone())
        });
    }

    /// pi reads models.json only when it starts: restart the visible session's pi (resuming
    /// its session file) and select `select`. A working agent is not interrupted; the
    /// restart waits until it settles.
    pub(super) fn reload_models(
        &mut self,
        select: Option<(String, String)>,
        reason: ReloadReason,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Anything in flight (a run, a prompt being sent or waiting) must not be cut off.
        if self.chat.read(cx).session().read(cx).is_busy() {
            let chat = self.chat.entity_id();
            self.models_reload.retain(|pending| pending.chat != chat);
            self.models_reload.push(PendingReload { chat, select });
            let message = match reason {
                ReloadReason::Models => widgets::i18n::t(
                    "Saved models.json. pi reloads it when the current turn finishes.",
                ),
                ReloadReason::Skills => widgets::i18n::t(
                    "Saved. pi reloads its skills when the current turn finishes.",
                ),
                ReloadReason::Asked => {
                    widgets::i18n::t("pi restarts when the current turn finishes.")
                }
            };
            window.push_notification(message, cx);
            return;
        }
        let chat_id = self.chat.entity_id();
        self.models_reload.retain(|pending| pending.chat != chat_id);
        // Starting pi would connect again to a host that was turned off; Reconnect starts it
        // anew anyway.
        let off = self
            .host(cx)
            .is_some_and(|host| crate::hosts::hosts(cx).read(cx).is_turned_off(&host));
        if off {
            return;
        }
        let (cwd, file, host) = {
            let session = self.chat.read(cx).session().read(cx);
            (
                session.cwd().to_path_buf(),
                // pi has not written a new session's file: there is nothing to resume.
                session.session_file().filter(|_| !session.is_new()),
                session.host().cloned(),
            )
        };
        let chat = cx.new(|cx| ChatView::new(cwd, file, host, window, cx));
        let draft = take_draft(&self.chat, window, cx);
        set_draft(&chat, draft, window, cx);
        if let Some((provider, id)) = select {
            let session = chat.read(cx).session().clone();
            session.update(cx, |session, cx| {
                session.select_model_when_ready(provider, id, cx);
            });
        }
        // The old pi is idle; let it go rather than keep it in the background.
        let previous = self.chat.clone();
        self.keep_skills = self.skills_open;
        self.show_chat(chat, window, cx);
        self.keep_skills = false;
        self.background
            .retain(|(chat, _)| chat.entity_id() != previous.entity_id());
    }

    pub(super) fn on_saved_host_action(
        &mut self,
        action: &SavedHostAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::hosts::HostStatus;
        match action {
            SavedHostAction::Add => self.open_add_host(window, cx),
            SavedHostAction::Open(host) => self.open_host_view(host, window, cx),
            SavedHostAction::FileSharing(host) => {
                self.open_file_server_view(host.clone(), window, cx);
            }
            SavedHostAction::Connect(host) => {
                let hosts = crate::hosts::hosts(cx);
                let asks = matches!(
                    hosts.read(cx).status(host),
                    HostStatus::NeedsTrust { .. } | HostStatus::KeyChanged
                );
                if asks {
                    // The dialog shows the host key to confirm, then closes itself.
                    self.pending_remote = None;
                    self.open_connect_dialog(host.clone(), true, window, cx);
                } else {
                    hosts.update(cx, |hosts, cx| hosts.connect(host, false, cx));
                }
            }
            SavedHostAction::Disconnect(host) => self.disconnect_host(host, window, cx),
            SavedHostAction::Rename(host) => {
                crate::hosts::ui::open_rename_host(host, window, cx);
            }
            SavedHostAction::Change(host) => self.open_edit_host(host, window, cx),
            SavedHostAction::Remove(host) => {
                crate::hosts::ui::confirm_remove_host(host, window, cx);
            }
        }
    }

    /// File sharing on a saved connection, from its card in Settings → Projects & file
    /// sharing, as its picked design (C) draws it. Opening it connects (quietly: no prompts), and the light shows how that goes;
    /// when it can't, a red box says so, with a way to SSH connections. Below, file sharing
    /// there in a card: whether it runs and its version, a Manage menu (pause or resume it,
    /// start with the device, remove it from the device), the folder, and a row per project
    /// one shares from it (people, files, a button that removes it).
    pub(super) fn open_file_server_view(
        &mut self,
        host: HostId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_kit::component::button::Button;
        use gpui_kit::component::checkbox::Checkbox;
        use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
        use gpui_kit::component::{
            ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _, h_flex, v_flex,
        };
        use remote::fileshare::FileshareAction;

        use crate::hosts::HostStatus;
        use crate::projects::file_servers::{FileServers, Look, shared_from, summary};
        use widgets::QuietButton as _;

        let hosts = crate::hosts::hosts(cx);
        let status = hosts.read(cx).status(&host);
        if !status.is_connected() && !status.is_busy() {
            hosts.update(cx, |hosts, cx| hosts.connect_quietly(&host, cx));
        }
        let this = cx.weak_entity();
        open_form_dialog(None, window, cx, move |dialog, _, cx| {
            let hosts = crate::hosts::hosts(cx);
            let Some(saved) = hosts.read(cx).get(&host).cloned() else {
                return dialog.title(widgets::i18n::t("Connection removed"));
            };
            let status = hosts.read(cx).status(&host);
            let connected = status.is_connected();
            let failed = matches!(
                status,
                HostStatus::Failed(_) | HostStatus::NeedsTrust { .. } | HostStatus::KeyChanged
            );
            let place = Some(host.clone());
            let look = FileServers::look(cx, &place);
            if connected && look.is_none() {
                let place = place.clone();
                cx.defer(move |cx| FileServers::ask(cx, place, false));
            }
            let projects = shared_from(cx, &place);
            let theme = cx.theme();
            let (muted, foreground, border) =
                (theme.muted_foreground, theme.foreground, theme.border);
            let palette = widgets::theme::palette(cx);
            let dot = |color: Hsla| div().flex_none().size(px(8.)).rounded_full().bg(color);

            // The header: no buttons (the dialog's ✕ is at its right).
            let address = saved.target.display();
            let line = if failed {
                widgets::i18n::tf("Can't connect · {}", &[&address.to_string()])
            } else {
                format!("{} · {address}", crate::hosts::ui::status_text(&status))
            };
            let header = h_flex()
                .pr(px(28.))
                .gap_2p5()
                .child(Icon::from(AppIcon::Server).size(px(22.)).text_color(muted))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_base()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(foreground)
                                .truncate()
                                .child(saved.label.clone()),
                        )
                        .child(
                            h_flex()
                                .gap_1p5()
                                .text_xs()
                                .text_color(muted)
                                .child(if failed {
                                    dot(palette.error)
                                } else {
                                    crate::hosts::ui::status_dot(Some(&status), cx)
                                })
                                .child(div().truncate().child(line)),
                        ),
                );

            // Can't connect: where to see why.
            let note = failed.then(|| {
                let this = this.clone();
                h_flex()
                    .mt_2p5()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .justify_between()
                    .rounded(px(8.))
                    .bg(palette.error.opacity(0.12))
                    .text_xs()
                    .child(
                        div()
                            .text_color(palette.error)
                            .child(widgets::i18n::t(
                                "Pistachio couldn't reach this device.",
                            )),
                    )
                    .child(
                        div()
                            .id("host-view-open-ssh")
                            .flex_none()
                            .cursor_pointer()
                            .text_color(palette.info)
                            .hover(|style| style.underline())
                            .child(widgets::i18n::t("Open SSH connections"))
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                let _ = this.update(cx, |this, cx| {
                                    this.close_settings(cx);
                                    this.open_settings(&OpenSettings, window, cx);
                                    if let Some(settings) =
                                        this.settings.as_ref().map(|s| s.0.clone())
                                    {
                                        settings.update(cx, |settings, _| settings.start_on_ssh());
                                    }
                                });
                            }),
                    )
            });

            // The file sharing card.
            let found = match &look {
                Some(Look::Found(Some(found))) => Some(found.clone()),
                _ => None,
            };
            let manage = found.as_ref().map(|found| {
                let running = found.running;
                let (place, name, this) = (place.clone(), saved.label.clone(), this.clone());
                let host = host.clone();
                Button::new("host-view-manage")
                    .form_other(cx)
                    .small()
                    .label(widgets::i18n::t("Manage"))
                    .dropdown_caret(true)
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, cx| {
                        let handle = window.window_handle();
                        let run = {
                            let place = place.clone();
                            move |action: FileshareAction, cx: &mut App| {
                                crate::projects::file_servers::control(
                                    cx,
                                    place.clone(),
                                    action,
                                    move |result, cx| {
                                        if let Err(error) = result {
                                            let _ = handle.update(cx, |_, window, cx| {
                                                window.push_notification(
                                                    Notification::error(widgets::i18n::tf(
                                                        "Couldn't do that: {}",
                                                        &[&error.to_string()],
                                                    )),
                                                    cx,
                                                );
                                            });
                                        }
                                    },
                                );
                            }
                        };
                        let pause = run.clone();
                        let red = widgets::theme::palette(cx).error;
                        let (this, host, name) = (this.clone(), host.clone(), name.clone());
                        menu.item(
                            PopupMenuItem::new(if running {
                                widgets::i18n::t("Pause file sharing")
                            } else {
                                widgets::i18n::t("Resume file sharing")
                            })
                            .icon(if running {
                                Icon::new(IconName::Pause)
                            } else {
                                Icon::from(AppIcon::Play)
                            })
                            .on_click(move |_, _, cx| {
                                pause(
                                    if running {
                                        FileshareAction::Stop
                                    } else {
                                        FileshareAction::Start
                                    },
                                    cx,
                                );
                            }),
                        )
                        .separator()
                        .item(
                            PopupMenuItem::element(move |_, _| {
                                div()
                                    .text_color(red)
                                    .child(widgets::i18n::t(
                                        "Remove file sharing from device…",
                                    ))
                            })
                            .icon(Icon::from(AppIcon::Trash).text_color(red))
                            .on_click(move |_, window, cx| {
                                let (host, name) = (host.clone(), name.clone());
                                let _ = this.update(cx, |this, cx| {
                                    this.confirm_remove_file_sharing(Some(host), name, window, cx);
                                });
                            }),
                        )
                    })
            });
            // Below the card: whether it starts again with the device.
            let autostart =
                found.as_ref().map(|found| {
                    let place = place.clone();
                    v_flex()
                        .mt_3p5()
                        .gap_0p5()
                        .child(
                            Checkbox::new("host-view-autostart")
                                .checked(found.autostart)
                                .label(widgets::i18n::t(
                                    "Start file sharing upon device start",
                                ))
                                .on_click(move |checked: &bool, window, cx| {
                                    let handle = window.window_handle();
                                    crate::projects::file_servers::control(
                                        cx,
                                        place.clone(),
                                        FileshareAction::Autostart(*checked),
                                        move |result, cx| {
                                            if let Err(error) = result {
                                                let _ = handle.update(cx, |_, window, cx| {
                                                    window.push_notification(
                                                        Notification::error(format!(
                                                            "Couldn't do that: {error}"
                                                        )),
                                                        cx,
                                                    );
                                                });
                                            }
                                        },
                                    );
                                }),
                        )
                        .child(div().pl(px(25.)).text_xs().text_color(muted).child(
                            widgets::i18n::t(
                                "So the people in its projects can sync after the device restarts.",
                            ),
                        ))
                });
            let top = match &found {
                Some(found) => h_flex()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .text_sm()
                            .text_color(foreground)
                            .child(dot(if found.running {
                                palette.success
                            } else {
                                muted
                            }))
                            .child(if found.running {
                                widgets::i18n::t("Running")
                            } else {
                                widgets::i18n::t("Paused")
                            })
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(format!("· v{}", found.version)),
                            ),
                    )
                    .children(manage),
                None => h_flex().text_sm().text_color(muted).child(summary(
                    look.as_ref(),
                    connected,
                    projects.len(),
                )),
            };
            let folder = found
                .as_ref()
                .filter(|found| !found.folder.is_empty())
                .map(|found| {
                    div()
                        .mt_1p5()
                        .mb_1()
                        .text_xs()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_color(muted)
                        .child(found.folder.clone())
                });
            let rows: Vec<AnyElement> = projects
                .iter()
                .map(|project| {
                    let people = match project.people {
                        1 => widgets::i18n::t("1 person"),
                        n => widgets::i18n::tf("{} people", &[&n.to_string()]),
                    };
                    let files = match project.files {
                        1 => widgets::i18n::t("1 file"),
                        n => widgets::i18n::tf("{} files", &[&n.to_string()]),
                    };
                    let remove = {
                        let (this, id) = (this.clone(), project.id.clone());
                        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                            let id = id.clone();
                            let _ = this.update(cx, |this, cx| {
                                this.confirm_leave_shared_project(id, window, cx);
                            });
                        }
                    };
                    let label = widgets::i18n::tf("Remove {}", &[&project.name]);
                    h_flex()
                        .gap_2p5()
                        .py_2()
                        .border_t_1()
                        .border_color(border)
                        .child(Icon::from(AppIcon::Package).small().text_color(muted))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .text_color(foreground)
                                .truncate()
                                .child(project.name.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_xs()
                                .text_color(muted)
                                .child(format!("{people} · {files}")),
                        )
                        .child(
                            Button::new(SharedString::from(format!(
                                "host-view-remove:{}",
                                project.id
                            )))
                            .quiet(cx)
                            .xsmall()
                            .icon(Icon::from(AppIcon::Trash).text_color(muted))
                            .accessibility_label(label.clone())
                            .tooltip(label)
                            .on_click(remove),
                        )
                        .into_any_element()
                })
                .collect();
            let card = v_flex()
                .px_3p5()
                .pt_3()
                .pb_1()
                .rounded(px(10.))
                .border_1()
                .border_color(border)
                .child(div().pb_2().child(top))
                .children(folder)
                .children(rows);
            dialog.w(px(520.)).child(
                v_flex()
                    .child(header)
                    .children(note)
                    .child(
                        div()
                            .mt_4()
                            .mb_2()
                            .text_sm()
                            .text_color(muted)
                            .child(widgets::i18n::t("File sharing")),
                    )
                    .child(card)
                    .children(autostart),
            )
        });
    }

    /// A saved connection's own view, from its card in Settings → SSH connections: its
    /// settings, each changed in place, pi's version there, Remove connection and Open in
    /// Terminal.
    pub(super) fn open_host_view(
        &mut self,
        host: &HostId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::hosts::ui::{HostView, HostViewEvent};

        let Some(view) = HostView::new(host, window, cx) else {
            return;
        };
        self.dialog_subscription = Some(cx.subscribe_in(
            &view,
            window,
            |this, _, event: &HostViewEvent, window, cx| match event {
                HostViewEvent::Save(edit) => {
                    let edit = edit.clone();
                    if edit.reconnects(cx) {
                        let host = edit.host.clone();
                        this.with_connection_closed(
                            &host,
                            "Reconnect",
                            move |cx| edit.apply(cx),
                            window,
                            cx,
                        );
                    } else {
                        edit.apply(cx);
                    }
                }
                HostViewEvent::Remove(host) => {
                    window.close_dialog(cx);
                    this.on_saved_host_action(&SavedHostAction::Remove(host.clone()), window, cx);
                }
                HostViewEvent::OpenTerminal(host) => {
                    window.close_dialog(cx);
                    this.close_settings(cx);
                    this.open_remote_terminal(host.clone(), PathBuf::from("~"), window, cx);
                }
            },
        ));
        open_form_dialog(None, window, cx, move |dialog, _, _| {
            dialog.w(px(520.)).child(view.clone())
        });
    }

    /// Asks, then removes file sharing from `place` (`None`: this computer), called `name`:
    /// the server is stopped and deleted there, and the projects one shared from it stay here
    /// as local projects.
    pub(super) fn confirm_remove_file_sharing(
        &mut self,
        place: crate::projects::file_servers::Place,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_kit::component::WindowExt as _;
        use gpui_kit::component::button::ButtonVariant;

        let projects = crate::projects::file_servers::projects_at(cx, &place);
        let shared = match projects.len() {
            0 => String::new(),
            1 => widgets::i18n::tf(
                " “{}” stays on this computer as a local project, and the people in it lose \
                 access.",
                &[&projects[0]],
            ),
            _ => {
                let names = projects
                    .iter()
                    .map(|name| format!("“{name}”"))
                    .collect::<Vec<_>>()
                    .join(", ");
                widgets::i18n::tf(
                    " {} stay on this computer as local projects, and the people in them lose \
                     access.",
                    &[&names],
                )
            }
        };
        let description = widgets::i18n::tf(
            "File sharing is stopped and deleted from {}, with the files it keeps there.{}",
            &[&name, &shared],
        );
        window.open_alert_dialog(cx, move |alert, _, _| {
            let place = place.clone();
            alert
                .title(widgets::i18n::tf(
                    "Remove file sharing from {}?",
                    &[&name],
                ))
                .description(description.clone())
                .confirm()
                .ok_text(widgets::i18n::t("Remove"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let handle = window.window_handle();
                    crate::projects::file_servers::control(
                        cx,
                        place.clone(),
                        remote::fileshare::FileshareAction::Remove,
                        move |result, cx| {
                            let notification = match result {
                                Ok(None) => {
                                    Notification::success(widgets::i18n::t("File sharing removed"))
                                }
                                Ok(Some(kept)) => Notification::success(widgets::i18n::tf(
                                    "File sharing removed. Its files are still in {}.",
                                    &[&kept],
                                )),
                                Err(error) => Notification::error(widgets::i18n::tf(
                                    "Couldn't remove file sharing: {}",
                                    &[&error.to_string()],
                                )),
                            };
                            let _ = handle.update(cx, |_, window, cx| {
                                window.push_notification(notification, cx);
                            });
                        },
                    );
                    true
                })
        });
    }

    /// "Change…" of a saved connection: the form its settings are edited in.
    pub(super) fn open_edit_host(
        &mut self,
        host: &HostId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = EditHost::new(host, window, cx) else {
            return;
        };
        let label = crate::hosts::hosts(cx).read(cx).label(host);
        self.dialog_subscription = Some(cx.subscribe_in(
            &edit,
            window,
            |this, _, event: &EditHostEvent, window, cx| {
                window.close_dialog(cx);
                let EditHostEvent::Save(edit) = event;
                let edit = edit.clone();
                if edit.reconnects(cx) {
                    let host = edit.host.clone();
                    this.with_connection_closed(
                        &host,
                        "Reconnect",
                        move |cx| edit.apply(cx),
                        window,
                        cx,
                    );
                } else {
                    edit.apply(cx);
                }
            },
        ));
        open_form_dialog(None, window, cx, move |dialog, _, _| {
            dialog
                .title(widgets::i18n::tf("Change {}", &[&label]))
                .w(px(480.))
                .child(edit.clone())
        });
    }

    /// Turns `host`'s connection off, asking first when pi is working there.
    pub(super) fn disconnect_host(
        &mut self,
        host: &HostId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = host.clone();
        self.with_connection_closed(
            host,
            "Disconnect",
            move |cx| {
                crate::hosts::hosts(cx).update(cx, |hosts, cx| hosts.disconnect(&id, cx));
            },
            window,
            cx,
        );
    }

    /// Does `then`, which closes `host`'s connection, after asking ("Disconnect" or
    /// "Reconnect") when pi is working there.
    pub(super) fn with_connection_closed(
        &mut self,
        host: &HostId,
        verb: &'static str,
        then: impl Fn(&mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let working = std::iter::once(&self.chat)
            .chain(self.background.iter().map(|(chat, _)| chat))
            .filter(|chat| {
                chat.read(cx).session().read(cx).host() == Some(host) && keeps_working(chat, cx)
            })
            .count();
        if working == 0 {
            then(cx);
            return;
        }
        let label = crate::hosts::hosts(cx).read(cx).label(host);
        let title = if verb == "Disconnect" {
            widgets::i18n::tf("Disconnect from {}?", &[&label])
        } else {
            widgets::i18n::tf("Reconnect to {}?", &[&label])
        };
        let description = if working == 1 {
            widgets::i18n::t(
                "pi is working in a session there and stops. You can resume the session later.",
            )
        } else {
            widgets::i18n::tf(
                "pi is working in {} sessions there and stops. You can resume them later.",
                &[&working.to_string()],
            )
        };
        let then = std::rc::Rc::new(then);
        window.open_alert_dialog(cx, move |alert, _, _| {
            let then = then.clone();
            alert
                .title(title.clone())
                .description(description.clone())
                .confirm()
                .ok_text(widgets::i18n::t(&(verb)))
                .ok_variant(component::button::ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    then(cx);
                    true
                })
        });
    }

    /// "Manage SSH connections".
    pub(super) fn open_manage_hosts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let manage = cx.new(|cx| ManageHosts::new(window, cx));
        self.dialog_subscription = Some(cx.subscribe_in(
            &manage,
            window,
            |this, _, event: &ManageHostsEvent, window, cx| match event {
                ManageHostsEvent::Add => {
                    window.close_dialog(cx);
                    this.open_add_host(window, cx);
                }
            },
        ));
        open_form_dialog(None, window, cx, move |dialog, _, _| {
            dialog
                .title(widgets::i18n::t("SSH connections"))
                .w(px(560.))
                .child(manage.clone())
        });
    }

    pub(super) fn new_remote_chat(
        &mut self,
        host: HostId,
        folder: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_new_remote(host, folder, None, window, cx);
    }

    pub(super) fn show_new_remote(
        &mut self,
        host: HostId,
        folder: String,
        draft: Option<Draft>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        crate::hosts::hosts(cx).update(cx, |hosts, cx| hosts.touch_folder(&host, &folder, cx));
        self.show_new(Some(host), PathBuf::from(folder), draft, window, cx);
    }
}
