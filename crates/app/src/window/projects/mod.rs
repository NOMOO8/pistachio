//! Projects in the window: making, renaming and trashing them, starting a conversation in one,
//! and moving conversations in and out (see [`crate::projects`]).

pub mod link_invite;
pub mod members;
pub mod settings;

use std::path::{Path, PathBuf};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{WindowExt as _, h_flex};
use gpui_kit::*;
use pi_sessions::Mode;

use super::MainWindow;
use super::focus_chat;
use crate::app::config::AppConfig;
use crate::chat::ChatView;
use crate::projects::Projects;
use crate::projects::google::Google;
use crate::projects::ui::new_project::{NewProjectEvent, NewProjectPage};
use widgets::dialog::{on_submit, open_form_dialog};

impl MainWindow {
    /// Shows the New project page in the chat column.
    /// "Host file sharing locally" on the New project page: the device the project's files are
    /// kept on. Once file sharing runs there, the page makes the project.
    fn open_fileshare_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::projects::ui::fileshare_dialog::{FileshareDialog, FileshareDialogEvent};
        let dialog = cx.new(FileshareDialog::new);
        self.dialog_subscription = Some(cx.subscribe_in(
            &dialog,
            window,
            |this, _, event: &FileshareDialogEvent, window, cx| {
                let FileshareDialogEvent::Ready(server) = event;
                window.close_dialog(cx);
                if let Some((page, _)) = &this.new_project {
                    page.clone().update(cx, |page, cx| {
                        page.create_hosted(server.clone(), window, cx);
                    });
                }
            },
        ));
        open_form_dialog(None, window, cx, move |dialog_view, _, _| {
            dialog_view
                .title(widgets::i18n::t("Host file sharing"))
                .w(px(600.))
                .child(dialog.clone())
        });
    }

    pub(super) fn prompt_new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.new_project.is_some() {
            return;
        }
        self.close_skills(cx);
        self.close_settings(cx);
        let page = cx.new(|cx| NewProjectPage::new(window, cx));
        let subscription = cx.subscribe_in(
            &page,
            window,
            |this, _, event: &NewProjectEvent, window, cx| match event {
                NewProjectEvent::Done {
                    project,
                    error,
                    shared,
                } => {
                    this.close_new_project(cx);
                    // Its start screen: a coding session or a chat in it.
                    let mode = this.mode(cx);
                    this.show_welcome(mode, window, cx);
                    this.welcome_project = Some(project.clone());
                    this.sidebar.update(cx, |sidebar, cx| {
                        sidebar.set_welcome_project(Some(project.clone()), cx);
                    });
                    // Shared: how it shares by itself.
                    if let Some((project, name)) = shared.clone() {
                        this.show_prompt(
                            super::update_prompt::Prompt::Sharing {
                                project,
                                name,
                                choice: ::projects::Sharing::default(),
                            },
                            window,
                            cx,
                        );
                    }
                    if let Some(error) = error {
                        window.push_notification(
                            Notification::error(widgets::i18n::tf(
                                "Made the project on this computer, but couldn't share it: {}",
                                &[&error.to_string()],
                            )),
                            cx,
                        );
                    }
                    focus_chat(&this.chat, window, cx);
                    cx.notify();
                }
                NewProjectEvent::HostLocally => this.open_fileshare_dialog(window, cx),
                NewProjectEvent::Join(url) => {
                    this.close_new_project(cx);
                    crate::projects::shared::open_url(cx, url);
                    cx.notify();
                }
            },
        );
        self.new_project = Some((page, subscription));
        cx.notify();
    }

    /// Closes the New project page; the browser's sign-in page is no longer waited for.
    pub(super) fn close_new_project(&mut self, cx: &mut Context<Self>) {
        if self.new_project.take().is_some() && cx.global::<Google>().signing_in() {
            Google::cancel_sign_in(cx);
        }
    }

    /// The rename dialog for project `id`.
    pub(super) fn prompt_rename_project(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = cx
            .global::<Projects>()
            .get(&id)
            .map(|project| project.name.clone())
        else {
            return;
        };
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx)
                .placeholder(widgets::i18n::t("Project name"))
                .default_value(current);
            input.select_all(window, cx);
            input
        });
        let submit = on_submit(&input, window, cx, move |name, window, cx| {
            if projects::clean_name(&name).is_none() {
                return;
            }
            window.close_dialog(cx);
            Projects::rename(cx, &id, &name);
        });
        let focus = input.focus_handle(cx);
        open_form_dialog(Some(focus), window, cx, move |dialog, _, _| {
            let submit = submit.clone();
            dialog
                .title(widgets::i18n::t("Rename project"))
                .w(px(420.))
                .child(Input::new(&input))
                .footer(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("project-name-cancel")
                                .label(widgets::i18n::t("Cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("project-name-ok")
                                .primary()
                                .label(widgets::i18n::t("Rename"))
                                .on_click(move |_, window, cx| submit(window, cx)),
                        ),
                )
        });
    }

    /// Asks, then moves project `id` and its artifacts to the trash. Its conversations stay.
    pub(super) fn confirm_delete_project(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(name) = cx
            .global::<Projects>()
            .get(&id)
            .map(|project| project.name.clone())
        else {
            return;
        };
        window.open_alert_dialog(cx, move |alert, _, _| {
            let id = id.clone();
            alert
                .title(widgets::i18n::tf("Move “{}” to the trash?", &[&name]))
                .description(widgets::i18n::t(
                    "The project and the files in its artifacts folder go to the trash. Its \
                     conversations are kept: they are listed under Chat and Code again.",
                ))
                .confirm()
                .ok_text(widgets::i18n::t("Move to trash"))
                .ok_variant(component::button::ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    if let Err(error) = Projects::trash(cx, &id) {
                        window.push_notification(
                            Notification::error(widgets::i18n::tf(
                                "Could not move the project to the trash: {}",
                                &[&error.to_string()],
                            )),
                            cx,
                        );
                    }
                    true
                })
        });
    }

    /// Asks, then leaves shared project `id` (a member: it goes to the trash here), or stops
    /// sharing it (its owner: it is deleted from its device, and stays here as a local
    /// project).
    pub(super) fn confirm_leave_shared_project(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((name, mine, device)) = cx.global::<Projects>().get(&id).and_then(|project| {
            let shared = project.shared.as_ref()?;
            let device = shared
                .hosted
                .as_ref()
                .map(|hosted| hosted.device.clone())
                .filter(|device| !device.is_empty())
                .unwrap_or_else(|| widgets::i18n::t("its device"));
            Some((project.name.clone(), shared.is_mine(), device))
        }) else {
            return;
        };
        let (title, description, ok) = if mine {
            (
                widgets::i18n::tf("Stop sharing “{}”?", &[&name]),
                widgets::i18n::tf(
                    "It is deleted from {} for everyone in it. It stays on this computer as a \
                     local project, with its files and conversations.",
                    &[&device],
                ),
                widgets::i18n::t("Stop sharing"),
            )
        } else {
            (
                widgets::i18n::tf("Leave “{}”?", &[&name]),
                widgets::i18n::t(
                    "Its files stop coming here, and the project goes to the trash on this \
                     computer. Your conversations are kept. Its owner can invite you again.",
                ),
                widgets::i18n::t("Leave"),
            )
        };
        window.open_alert_dialog(cx, move |alert, _, _| {
            let id = id.clone();
            alert
                .title(title.clone())
                .description(description.clone())
                .confirm()
                .ok_text(ok.clone())
                .ok_variant(component::button::ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let handle = window.window_handle();
                    let id = id.clone();
                    crate::projects::hosted::leave_or_delete(cx, &id.clone(), move |result, cx| {
                        let result = result.and_then(|()| {
                            if mine {
                                Projects::set_shared(cx, &id, None);
                                Ok(())
                            } else {
                                Projects::trash(cx, &id)
                            }
                        });
                        let notification = match result {
                            Ok(()) if mine => {
                                Notification::success(widgets::i18n::t("Stopped sharing the project"))
                            }
                            Ok(()) => Notification::success(widgets::i18n::t("Left the project")),
                            Err(error) => Notification::error(widgets::i18n::tf(
                                "Couldn't do that: {}",
                                &[&error.to_string()],
                            )),
                        };
                        let _ = handle.update(cx, |_, window, cx| {
                            window.push_notification(notification, cx);
                        });
                    });
                    true
                })
        });
    }

    /// Asks, then takes the file `name` out of project `id` (and, shared, out of Drive).
    pub(super) fn confirm_remove_project_file(
        &mut self,
        id: String,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(shared) = cx
            .global::<Projects>()
            .get(&id)
            .map(|project| project.shared.is_some())
        else {
            return;
        };
        let description = if shared {
            widgets::i18n::t(
                "It is no longer shared: it goes to the trash in Google Drive (kept there 30 \
                 days), also for the other members. The file on this computer stays where it is.",
            )
        } else {
            widgets::i18n::t("It leaves the project's files. The file on this computer stays where it is.")
        };
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (id, name) = (id.clone(), name.clone());
            alert
                .title(widgets::i18n::tf(
                    "Remove “{}” from the project?",
                    &[&name],
                ))
                .description(description.clone())
                .confirm()
                .ok_text(widgets::i18n::t("Remove"))
                .ok_variant(component::button::ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    crate::projects::files::remove(cx, &id, name.clone());
                    true
                })
        });
    }

    /// Opens project `id`'s files folder in the file manager.
    pub(super) fn show_artifacts(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(dir) = cx.global::<Projects>().artifacts(id) else {
            return;
        };
        if let Err(error) = std::fs::create_dir_all(&dir) {
            log::warn!("could not create {}: {error}", dir.display());
            return;
        }
        cx.open_with_system(&dir);
    }

    /// Shows `path`, a file of project `id`'s, in Pistachio's viewer. A picture opens in the
    /// picture viewer beside the project's other pictures (newest first), read in the
    /// background; other files go to [`crate::chat::conversation::files::view_document`].
    pub(super) fn open_artifact(
        &mut self,
        id: &str,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if crate::chat::conversation::files::picture_mime(&path).is_none() {
            crate::chat::conversation::files::view_document(path, window, cx);
            return;
        }
        let Some(dir) = cx.global::<Projects>().artifacts(id) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let (pictures, start) = cx
                .background_executor()
                .spawn(async move { read_pictures(&dir, &path) })
                .await;
            let _ = this.update_in(cx, |_, window, cx| {
                crate::chat::conversation::files::open_pictures(pictures, start, window, cx);
            });
        })
        .detach();
    }

    /// Shows `path`, a PDF or a picture, in Pistachio's viewer over the window.
    pub(super) fn open_viewable(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if crate::chat::conversation::files::picture_mime(&path).is_none() {
            crate::chat::conversation::files::view_document(path, window, cx);
            return;
        }
        cx.spawn_in(window, async move |_, cx| {
            let (pictures, start) = cx
                .background_executor()
                .spawn(async move { read_picture_files(std::slice::from_ref(&path), &path) })
                .await;
            let _ = cx.update(|window, cx| {
                crate::chat::conversation::files::open_pictures(pictures, start, window, cx);
            });
        })
        .detach();
    }

    /// A new conversation of `mode` in project `id`. A Code session starts in the folder of
    /// the project's latest Code session, else in the visible session's folder, else in a
    /// folder the user chooses.
    pub(super) fn new_in_project(
        &mut self,
        id: String,
        mode: Mode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = match mode {
            Mode::Chat => Some(cx.global::<AppConfig>().chat_dir.clone()),
            Mode::Code => self.project_folder(&id, cx),
        };
        match folder {
            Some(folder) => self.start_in_project(id, folder, window, cx),
            None => self.choose_folder_for_project(id, window, cx),
        }
    }

    /// Where a new Code session of project `id` starts without asking, if anywhere.
    fn project_folder(&self, id: &str, cx: &App) -> Option<PathBuf> {
        let config = cx.global::<AppConfig>();
        let project = cx.global::<Projects>().get(id)?;
        let latest = self
            .sidebar
            .read(cx)
            .listed()
            .iter()
            .find(|session| {
                project.contains(&session.path) && config.mode_of(&session.cwd) == Mode::Code
            })
            .map(|session| session.cwd.clone());
        latest.or_else(|| {
            let session = self.chat.read(cx).session().read(cx);
            (session.host().is_none() && config.mode_of(session.cwd()) == Mode::Code)
                .then(|| session.cwd().to_path_buf())
                .filter(|folder| folder.is_dir())
        })
    }

    pub(super) fn choose_folder_for_project(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = paths.await
                && let Some(folder) = paths.pop()
            {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.start_in_project(id, folder, window, cx);
                });
            }
        })
        .detach();
    }

    /// Shows a new local conversation in `folder` that joins project `id` with its first
    /// message.
    pub(super) fn start_in_project(
        &mut self,
        id: String,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        Projects::set_next(cx, Some(id));
        let chat = cx.new(|cx| ChatView::new(folder, None, None, window, cx));
        Projects::set_next(cx, None);
        self.close_pages(cx);
        self.show_chat(chat, window, cx);
    }

    /// Puts a session in project `id`, or takes it out of its project (`None`). Its pi learns
    /// of the change when the conversation is opened again.
    pub(super) fn move_to_project(&mut self, session: &Path, id: Option<&str>, cx: &mut App) {
        match id {
            Some(id) => Projects::add_session(cx, id, session),
            None => Projects::remove_sessions(cx, &[session.to_path_buf()]),
        }
    }
}

/// At most so many of a project's pictures go to the viewer at once.
const MAX_PICTURES: usize = 60;
/// Larger pictures are left out of the viewer (all of it is read into memory).
const MAX_PICTURE_BYTES: u64 = 40 * 1024 * 1024;

/// The pictures in `dir` (newest first, `clicked` always among them) with their names, and
/// where `clicked` is among them.
fn read_pictures(dir: &Path, clicked: &Path) -> (Vec<(transcript::Image, String)>, usize) {
    use crate::chat::conversation::files::picture_mime;
    let mut paths: Vec<PathBuf> = projects::recent_artifacts(dir, usize::MAX)
        .recent
        .into_iter()
        .map(|artifact| artifact.path)
        .filter(|path| picture_mime(path).is_some())
        .take(MAX_PICTURES)
        .collect();
    if !paths.iter().any(|path| path == clicked) {
        paths.insert(0, clicked.to_path_buf());
    }
    read_picture_files(&paths, clicked)
}

/// The pictures at `paths` (small enough ones), and where `clicked` is among them.
fn read_picture_files(
    paths: &[PathBuf],
    clicked: &Path,
) -> (Vec<(transcript::Image, String)>, usize) {
    use crate::chat::conversation::files::picture_mime;
    use base64::Engine as _;
    let mut pictures = Vec::new();
    let mut start = 0;
    for path in paths {
        let Some(mime) = picture_mime(path) else {
            continue;
        };
        let small = std::fs::metadata(path).is_ok_and(|meta| meta.len() <= MAX_PICTURE_BYTES);
        let Some(bytes) = small.then(|| std::fs::read(path).ok()).flatten() else {
            continue;
        };
        if path == clicked {
            start = pictures.len();
        }
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        let name = path
            .file_name()
            .map_or_default(|name| name.to_string_lossy().into_owned());
        pictures.push((transcript::Image::new(&data, mime), name));
    }
    (pictures, start)
}
