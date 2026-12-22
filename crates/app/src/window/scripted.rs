//! The panels and dialogs `PISTACHIO_OPEN` names, opened at launch for scripted screenshots and
//! checks (see CONTRIBUTING.md).

use super::*;

impl MainWindow {
    /// Opens panels and dialogs named in `PISTACHIO_OPEN` (scripted screenshots and checks).
    pub(super) fn open_panels(
        &mut self,
        panels: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (index, panel) in panels.iter().enumerate() {
            // Panels need a session: scripted runs open one in the launch folder.
            if self.welcome
                && matches!(
                    panel.as_str(),
                    "terminal"
                        | "diff"
                        | "diff-expand-all"
                        | "files"
                        | "attach"
                        | "context"
                        | "question"
                        | "question-plain"
                        | "question-web"
                )
                && let Ok(folder) = std::env::current_dir()
            {
                self.new_chat_in(folder, window, cx);
            }
            match panel.as_str() {
                "terminal" => self.toggle_terminal(&ToggleTerminal, window, cx),
                "diff" => self.show_diff(&ShowDiff, window, cx),
                "diff-expand-all" => {
                    self.right_panel
                        .update(cx, |panel, cx| panel.expand_all_diffs(cx));
                    self.show_diff(&ShowDiff, window, cx);
                }
                "expand-tools" => {
                    let chat = self.chat.clone();
                    chat.update(cx, |chat, cx| chat.set_expand_tools(true, cx));
                }
                "files" => self.show_files(&ShowFiles, window, cx),
                "no-sidebar" => self.toggle_sidebar(&ToggleSidebar, window, cx),
                "chat" => self.switch_to_mode(Mode::Chat, window, cx),
                // Once the restored conversation has loaded.
                "side-chat" => cx
                    .spawn_in(window, async move |this, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_secs(2))
                            .await;
                        let _ = this.update_in(cx, |this, window, cx| {
                            this.open_side_chat(&crate::app::actions::OpenSideChat, window, cx);
                        });
                    })
                    .detach(),
                "add-host" => self.open_add_host(window, cx),
                "pi-missing" => self.show_pi_missing(window, cx),
                "crash" => crate::app::crash::crash_on_purpose(),
                "crash-report" => self.show_crash_report_if_any(window, cx),
                "replace-models" => self.show_replacements_if_any(window, cx),
                "manage-hosts" => self.open_manage_hosts(window, cx),
                "skills" => self.toggle_skills(window, cx),
                "settings" => self.open_settings(&OpenSettings, window, cx),
                "settings-models" => {
                    self.open_settings(&OpenSettings, window, cx);
                    if let Some(settings) = self.settings.as_ref().map(|s| s.0.clone()) {
                        settings.update(cx, |settings, _| settings.start_on_models());
                    }
                }
                "settings-web" => {
                    self.open_settings(&OpenSettings, window, cx);
                    if let Some(settings) = self.settings.as_ref().map(|s| s.0.clone()) {
                        settings.update(cx, |settings, _| settings.start_on_web_search());
                    }
                }
                "web-advanced" => {
                    if let Some(settings) = self.settings.as_ref().map(|s| s.0.clone()) {
                        settings.update(cx, |settings, _| settings.open_advanced());
                    }
                }
                "searxng-setup" => crate::settings::open_searxng_setup(window, cx),
                "searxng-get" => crate::settings::use_local_searxng(cx),
                "settings-ssh" => {
                    self.open_settings(&OpenSettings, window, cx);
                    if let Some(settings) = self.settings.as_ref().map(|s| s.0.clone()) {
                        settings.update(cx, |settings, _| settings.start_on_ssh());
                    }
                }
                // The New project page on Shared.
                "new-project-shared" => {
                    self.prompt_new_project(window, cx);
                    if let Some(page) = self.new_project.as_ref().map(|p| p.0.clone()) {
                        page.update(cx, |page, cx| page.set_shared(true, window, cx));
                    }
                }
                // `invite:<project id>`: its invite dialog.
                other if other.starts_with("invite:") => {
                    self.prompt_invite(other["invite:".len()..].to_owned(), window, cx);
                }
                // `host-view:<host id>`: a saved connection's own view.
                other if other.starts_with("host-view:") => {
                    let host = HostId(other["host-view:".len()..].to_owned());
                    self.open_host_view(&host, window, cx);
                }
                // `file-server:<host id>`: file sharing on a saved connection.
                other if other.starts_with("file-server:") => {
                    let host = HostId(other["file-server:".len()..].to_owned());
                    self.open_file_server_view(host, window, cx);
                }
                // `project-start:<project id>`: its start screen, on the Projects tab.
                other if other.starts_with("project-start:") => {
                    let id = other["project-start:".len()..].to_owned();
                    let mode = self.mode(cx);
                    self.show_welcome(mode, window, cx);
                    self.welcome_project = Some(id.clone());
                    self.sidebar.update(cx, |sidebar, cx| {
                        sidebar.set_projects_tab(true, window, cx);
                        sidebar.set_welcome_project(Some(id), cx);
                    });
                }
                "settings-file-sharing" => {
                    self.open_settings(&OpenSettings, window, cx);
                    if let Some(settings) = self.settings.as_ref().map(|s| s.0.clone()) {
                        settings.update(cx, |settings, _| settings.start_on_file_sharing());
                    }
                }
                "settings-speech" => {
                    self.open_settings(&OpenSettings, window, cx);
                    if let Some(settings) = self.settings.as_ref().map(|s| s.0.clone()) {
                        settings.update(cx, |settings, _| settings.start_on_speech());
                    }
                }
                "settings-names" => {
                    self.open_settings(&OpenSettings, window, cx);
                    if let Some(settings) = self.settings.as_ref().map(|s| s.0.clone()) {
                        settings.update(cx, |settings, _| settings.start_on_names());
                    }
                }
                "settings-documents" => {
                    self.open_settings(&OpenSettings, window, cx);
                    if let Some(settings) = self.settings.as_ref().map(|s| s.0.clone()) {
                        settings.update(cx, |settings, _| settings.start_on_documents());
                    }
                }
                "settings-security" => {
                    self.open_settings(&OpenSettings, window, cx);
                    if let Some(settings) = self.settings.as_ref().map(|s| s.0.clone()) {
                        settings.update(cx, |settings, _| settings.start_on_security());
                    }
                }
                "settings-tools" => {
                    self.open_settings(&OpenSettings, window, cx);
                    if let Some(settings) = self.settings.as_ref().map(|s| s.0.clone()) {
                        settings.update(cx, |settings, _| settings.start_on_tools());
                    }
                }
                // The sandbox gate's question, docked above the composer: with a warning (open
                // at first) or without (one line).
                "question" | "question-plain" | "question-web" => {
                    let warning = if panel == "question" {
                        "\n⚠ main is the remote's default branch"
                    } else {
                        ""
                    };
                    let request = pi_rpc::protocol::ExtensionUiRequest {
                        id: "layout-check".into(),
                        method: pi_rpc::protocol::ExtensionUiMethod::Select {
                            title: if panel == "question-web" {
                                "pistachio-gate:web\nLet commands reach pypi.org\n\
                                 · For this conversation: downloads, installs and requests to \
                                 this site.\n· Other sites are asked about separately."
                                    .to_owned()
                            } else {
                                format!(
                                    "pistachio-gate:push\n\
                                     Push 1 commit on feature to github.com/acme/fibonacci as ana\n\
                                     · 1e6145f Initial commit: Fibonacci sequence printer{warning}"
                                )
                            },
                            options: ["Allow", "Always for this folder", "Don't allow"]
                                .map(str::to_owned)
                                .to_vec(),
                            timeout: None,
                        },
                    };
                    self.chat
                        .update(cx, |chat, cx| chat.ask(&request, window, cx));
                }
                // A `request_user_help` pill, folded (`help-request`) or open (`help-request-open`).
                "help-request" | "help-request-open" => {
                    let title = format!(
                        "{}{}",
                        sandbox::help::MARK,
                        serde_json::json!({
                            "title": "Install the Xcode command line tools",
                            "reason": "Building needs clang, and installing the command line tools changes \
                                       /Library, which the sandbox doesn't let commands write.",
                            "suggested_command": "xcode-select --install",
                            "blocked": {
                                "command": "xcode-select --install",
                                "cwd": "/Users/ana/code/fibonacci",
                                "error": "xcode-select: error: Operation not permitted",
                            },
                        })
                    );
                    let request = pi_rpc::protocol::ExtensionUiRequest {
                        id: "layout-check-help".into(),
                        method: pi_rpc::protocol::ExtensionUiMethod::Select {
                            title,
                            options: [sandbox::help::DONE, sandbox::help::DISMISS]
                                .map(str::to_owned)
                                .to_vec(),
                            timeout: None,
                        },
                    };
                    self.chat.update(cx, |chat, cx| {
                        chat.ask(&request, window, cx);
                        if panel == "help-request-open" {
                            chat.expand_help(cx);
                        }
                    });
                }
                "settings-git" => {
                    self.open_settings(&OpenSettings, window, cx);
                    if let Some(settings) = self.settings.as_ref().map(|s| s.0.clone()) {
                        settings.update(cx, |settings, _| settings.start_on_git());
                    }
                }
                // `settings-at:<page>:<section>`: Settings on that page (0 is General), scrolled
                // to that section (for the documentation's screenshots).
                other if other.starts_with("settings-at:") => {
                    let mut numbers = other["settings-at:".len()..]
                        .split(':')
                        .map(|number| number.parse::<usize>().ok());
                    let page = numbers.next().flatten().unwrap_or(0);
                    let group = numbers.next().flatten();
                    self.open_settings(&OpenSettings, window, cx);
                    if let Some(settings) = self.settings.as_ref().map(|s| s.0.clone()) {
                        settings.update(cx, |settings, _| settings.start_on(page, group));
                    }
                }
                // `settings-later:<page>:<section>`: like `settings-at`, once what the pages ask
                // for (pi's tools) has arrived, so the section is where the scroll ends.
                other if other.starts_with("settings-later:") => {
                    let at = format!("settings-at:{}", &other["settings-later:".len()..]);
                    cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_secs(8))
                            .await;
                        let _ = this.update_in(cx, |this, window, cx| {
                            if this.settings.is_some() {
                                this.close_settings(cx);
                            }
                            this.open_panels(&[at], window, cx);
                        });
                    })
                    .detach();
                }
                // `image:<path>`: the picture viewer on that file.
                other if other.starts_with("image:") => {
                    let path = PathBuf::from(&other["image:".len()..]);
                    crate::chat::conversation::image_card::open(&path, window, cx);
                }
                "speech-download" => crate::stt::ui::open_download_dialog(window, cx),
                "dictate" => {
                    let composer = self.chat.read(cx).composer().clone();
                    composer.update(cx, |composer, cx| composer.toggle_dictation(window, cx));
                }
                other if other.starts_with("speech-get:") => {
                    if let Some(model) = crate::stt::catalog::model(&other["speech-get:".len()..]) {
                        crate::stt::ui::start_download(model, cx);
                    }
                }
                // `download-ask:<id>`: asks whether to download that model or parser.
                other if other.starts_with("download-ask:") => {
                    let id = &other["download-ask:".len()..];
                    if let Some(model) = crate::stt::catalog::model(id) {
                        crate::stt::ui::ask_to_download(model, window, cx);
                    } else if let Some(model) = crate::naming::catalog::model(id) {
                        crate::naming::ui::ask_to_download(model, window, cx);
                    } else if let Some(parser) = documents::Parser::from_id(id) {
                        crate::settings::ask_to_download_parser(parser, window, cx);
                    }
                }
                // `view-file:<path>`: the Files tab's viewer on that file (relative to the folder).
                other if other.starts_with("view-file:") => {
                    let path = PathBuf::from(&other["view-file:".len()..]);
                    if self.folder_tools(cx) {
                        self.open_in_files(path, None, window, cx);
                    }
                }
                other if other == "report-check" || other.starts_with("image-viewer:") => {
                    let start = other
                        .strip_prefix("image-viewer:")
                        .map(|start| start.parse().unwrap_or(0));
                    // The session loads in the background; a scripted check waits (up to a few
                    // seconds) for its pictures or report.
                    cx.spawn_in(window, async move |this, cx| {
                        for _ in 0..50 {
                            let opened = this
                                .update_in(cx, |this, window, cx| {
                                    let chat = this.chat.clone();
                                    match start {
                                        Some(start) => {
                                            ChatView::open_images(&chat, start, window, cx)
                                        }
                                        None => ChatView::open_report_check(&chat, window, cx),
                                    }
                                })
                                .unwrap_or(true);
                            if opened {
                                break;
                            }
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(100))
                                .await;
                        }
                    })
                    .detach();
                }
                // Plays the sidebar's typing animation for the open session's row, as if an
                // automatic name arrived 2.5 s after start (the name is not saved).
                other if other.starts_with("type-name:") => {
                    let title = other["type-name:".len()..].to_owned();
                    let key = session_key(&self.chat, cx);
                    cx.spawn(async move |_, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(2500))
                            .await;
                        if let Some((host, path)) = key {
                            cx.update(|cx| crate::naming::announce(host, Some(path), title, cx));
                        }
                    })
                    .detach();
                }
                other if other.starts_with("send:") => {
                    let text = other["send:".len()..].to_owned();
                    let composer = self.chat.read(cx).composer().clone();
                    composer.update(cx, |composer, cx| composer.send_text(&text, window, cx));
                }
                other if other.starts_with("attach:") => {
                    let path = other["attach:".len()..].into();
                    let composer = self.chat.read(cx).composer().clone();
                    composer.update(cx, |composer, cx| composer.attach_paths(vec![path], cx));
                }
                other if other.starts_with("view-text:") => {
                    let path = other["view-text:".len()..].into();
                    crate::chat::viewers::text::open(path, window, cx);
                }
                // `open-artifact:<project id>:<path>`: that project file in Pistachio's viewer.
                other if other.starts_with("open-artifact:") => {
                    if let Some((id, path)) = other["open-artifact:".len()..].split_once(':') {
                        self.open_artifact(id, path.into(), window, cx);
                    }
                }
                other if other.starts_with("view-pdf:") => {
                    let path = other["view-pdf:".len()..].into();
                    crate::chat::viewers::pdf::open(path, window, cx);
                }
                other if other.starts_with("find:") => {
                    let chat = self.chat.clone();
                    let text = other["find:".len()..].to_owned();
                    chat.update(cx, |chat, cx| chat.find_text(&text, window, cx));
                }
                other if other.starts_with("open-skill:") => {
                    let path = other.trim_start_matches("open-skill:").to_owned();
                    self.toggle_skills(window, cx);
                    if let Some((skills, _)) = &self.skills {
                        skills.update(cx, |skills, cx| skills.open_skill(path, window, cx));
                    }
                }
                "new-skill" => {
                    self.toggle_skills(window, cx);
                    if let Some((skills, _)) = &self.skills {
                        skills.update(cx, |skills, cx| skills.start_new(window, cx));
                    }
                }
                "models" => self.open_models_dialog(ModelsOpen::Start, None, window, cx),
                "edit-models" => self.open_models_dialog(ModelsOpen::Json, None, window, cx),
                other if other.starts_with("models-provider:") => {
                    let open = ModelsOpen::Provider(other["models-provider:".len()..].to_owned());
                    self.open_models_dialog(open, None, window, cx);
                }
                // `models-model:<provider>/<model>`: that model's fields.
                other if other.starts_with("models-model:") => {
                    let rest = &other["models-model:".len()..];
                    if let Some((provider, model)) = rest.split_once('/') {
                        let open = ModelsOpen::Model {
                            provider: provider.to_owned(),
                            model: model.to_owned(),
                        };
                        self.open_models_dialog(open, None, window, cx);
                    }
                }
                other if other.starts_with("models-server:") => {
                    let open = ModelsOpen::Server(other["models-server:".len()..].to_owned());
                    self.open_models_dialog(open, None, window, cx);
                }
                other if other.starts_with("ssh:") => {
                    let alias = other.trim_start_matches("ssh:").to_owned();
                    let host = add_alias_host(alias, cx);
                    self.open_connect_flow(host, window, cx);
                }
                // `remote:<ssh alias>:<folder>`: a new session there once connected.
                // `remote:<ssh alias>:<folder>`: a new session there once connected; the
                // panels after it apply to that session.
                other if other.starts_with("remote:") => {
                    let rest = other.trim_start_matches("remote:");
                    if let Some((alias, folder)) = rest.split_once(':') {
                        let host = add_alias_host(alias.to_owned(), cx);
                        let target = RemoteTarget {
                            host,
                            folder: PathBuf::from(folder),
                            file: None,
                        };
                        self.after_remote = panels[index + 1..].to_vec();
                        self.open_remote(target, window, cx);
                        return;
                    }
                }
                // `remote-latest:<ssh alias>`: the newest session on that host, once listed.
                other if other.starts_with("remote-latest:") => {
                    let alias = other.trim_start_matches("remote-latest:").to_owned();
                    let host = add_alias_host(alias, cx);
                    crate::hosts::hosts(cx).update(cx, |hosts, cx| hosts.connect(&host, false, cx));
                    self.after_remote = panels[index + 1..].to_vec();
                    self.pending_latest = Some(host);
                    return;
                }
                "code" => self.switch_to_mode(Mode::Code, window, cx),
                "new-chat" => self.new_chat(&NewChat, window, cx),
                "latest" => {
                    let dir = cx.global::<AppConfig>().sessions_dir.clone();
                    if let Some(latest) =
                        dir.and_then(|dir| pi_sessions::scan(&dir).into_iter().next())
                    {
                        drop(self.open_session(None, &latest, window, cx));
                    }
                }
                "context" => {
                    let composer = self.chat.read(cx).composer().clone();
                    composer.update(cx, |composer, cx| composer.open_context_breakdown(cx));
                }
                "attach" => {
                    let composer = self.chat.read(cx).composer().clone();
                    composer.update(cx, |composer, cx| composer.open_attach_picker(window, cx));
                }
                "bench" => self.bench = Some(bench::start(window, cx)),
                other => log::warn!("PISTACHIO_OPEN: unknown panel {other:?}"),
            }
        }
    }
}
