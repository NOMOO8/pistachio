//! The update prompt and the "What's new" card shown after an update: a card centered on the
//! window, with the window blurred behind it.

use std::sync::Arc;
use std::time::Duration;

use super::*;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::ButtonCustomVariant;
use updates::install::{Install, Step};
use updates::{CURRENT_VERSION, Release};

const RELEASES_URL: &str = "https://github.com/seba2390/pistachio/releases";

/// What the card over the chat column shows.
pub(super) enum Prompt {
    /// A newer release, and how far installing it got.
    Update {
        release: Release,
        /// How to install it, or why this copy can't (then it is downloaded in the browser).
        install: Result<Install, SharedString>,
        state: UpdateState,
    },
    /// pi is not on this computer: install it, or point at it (see [`super::pi_setup`]).
    PiMissing { state: pi_setup::PiState },
    /// What changed since the version that ran before this one.
    WhatsNew {
        version: SharedString,
        from: SharedString,
        notes: Vec<updates::notes::Section>,
    },
    /// Models that are here and have a better one in their place (see [`super::replace_models`]).
    Replace {
        models: Vec<&'static replace_models::Replacement>,
    },
    /// A shared project was just made: how it shares by itself.
    Sharing {
        project: String,
        name: String,
        choice: ::projects::Sharing,
    },
    /// The last run crashed or froze: offer to report it (see [`crate::app::crash`]).
    Crash {
        report: crate::app::crash::Report,
        /// The version, system, how it was installed and when, in one line.
        about: String,
        /// What the issue says about the computer and pi, read in the background once the
        /// card is up.
        system: Option<crate::app::crash::SystemInfo>,
        /// The whole report is shown.
        details: bool,
    },
}

/// What is drawn behind the card.
pub(super) enum Backdrop {
    None,
    /// Waiting for a picture of the window without the card (the card shows once it is
    /// there, so it is never in the picture).
    Capturing,
    /// The window as it was, blurred.
    Blurred(Arc<RenderImage>),
    /// No picture (other systems, or capturing failed): a dense veil instead.
    Veil,
}

pub(super) enum UpdateState {
    Offer,
    Working(Step),
    Failed(SharedString),
}

impl MainWindow {
    /// Shows `release` with an Update button; nothing happens without a click.
    pub(super) fn offer_update(
        &mut self,
        release: Release,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let working = matches!(
            self.update_prompt,
            Some(Prompt::Update {
                state: UpdateState::Working(_),
                ..
            })
        );
        if working {
            return;
        }
        let install = updates::install::detect().map_err(SharedString::from);
        if let Err(reason) = &install {
            log::info!("this copy can't update itself: {reason}");
        }
        self.show_prompt(
            Prompt::Update {
                release,
                install,
                state: UpdateState::Offer,
            },
            window,
            cx,
        );
    }

    /// After an update (a newer version than the one that ran last): what changed. Records
    /// this version as the one that ran.
    pub(super) fn show_whats_new_if_updated(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let last = cx.global::<AppSettings>().last_run_version.clone();
        if last.as_deref() != Some(CURRENT_VERSION) {
            AppSettings::update(cx, |settings| {
                settings.last_run_version = Some(CURRENT_VERSION.to_owned());
            });
        }
        // The first start knows no earlier version: nothing to compare with.
        let Some(last) = last.filter(|last| updates::is_newer(CURRENT_VERSION, last)) else {
            return;
        };
        let notes = updates::whats_new::since(&last, CURRENT_VERSION);
        if notes.is_empty() {
            return;
        }
        self.show_prompt(
            Prompt::WhatsNew {
                version: CURRENT_VERSION.into(),
                from: last.into(),
                notes,
            },
            window,
            cx,
        );
    }

    /// When the last run ended in a panic and nothing else is shown: offers to report it.
    /// The report counts as answered once the card closes, however it closes.
    pub(super) fn show_crash_report_if_any(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.update_prompt.is_some() {
            return;
        }
        let Some(report) =
            crate::app::crash::dir().and_then(|dir| crate::app::crash::unreported(&dir))
        else {
            return;
        };
        let os = crate::app::crash::os_version();
        let system = match std::env::consts::OS {
            "macos" => format!("macOS {}", os.as_deref().unwrap_or_default()),
            _ => os.unwrap_or_else(|| std::env::consts::OS.to_owned()),
        };
        let when = std::time::UNIX_EPOCH + Duration::from_secs(report.time);
        let about = widgets::i18n::tf(
            "Pistachio {} · {} ({}) · {} · {} ago",
            &[
                &report.version, &system.trim(), &std::env::consts::ARCH, 
                &crate::app::crash::installed(), 
                &widgets::relative_time(when, &std::time::SystemTime::now()), 
            ],
        );
        self.show_prompt(
            Prompt::Crash {
                report,
                about,
                system: None,
                details: false,
            },
            window,
            cx,
        );
        // pi's version takes a moment (it starts Node): read it all now, before Report.
        let (program, env) = {
            let config = cx.global::<AppConfig>();
            (config.pi_program.clone(), config.child_env.clone())
        };
        cx.spawn(async move |this, cx| {
            let system = cx
                .background_executor()
                .spawn(async move {
                    let pi = ::platform::command(&program)
                        .arg("--version")
                        .envs(env.vars().iter().cloned())
                        .stdin(std::process::Stdio::null())
                        .output()
                        .ok()
                        .filter(|output| output.status.success())
                        .and_then(|output| {
                            String::from_utf8_lossy(&output.stdout)
                                .lines()
                                .last()
                                .map(|line| line.trim().to_owned())
                        });
                    crate::app::crash::SystemInfo::read(pi)
                })
                .await;
            let _ = this.update(cx, |this, _| {
                if let Some(Prompt::Crash { system: slot, .. }) = this.update_prompt.as_mut() {
                    *slot = Some(system);
                }
            });
        })
        .detach();
    }

    /// Opens a new GitHub issue with the crash report filled in, in the browser.
    fn report_crash(&mut self, cx: &mut Context<Self>) {
        let Some(Prompt::Crash { report, system, .. }) = &self.update_prompt else {
            return;
        };
        // Clicked before the details were read: all but pi's version, now.
        let system = system
            .clone()
            .unwrap_or_else(|| crate::app::crash::SystemInfo::read(None));
        let url = report.issue_url(&system);
        cx.open_url(&url);
        self.dismiss_update_prompt(cx);
    }

    /// Shows `prompt` over the window, once a blurred picture of the window is ready to go
    /// behind it.
    pub(super) fn show_prompt(
        &mut self,
        prompt: Prompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let replacing = self.update_prompt.is_some();
        self.update_prompt = Some(prompt);
        // Escape reaches the window, not a message box behind the card.
        self.focus_handle.focus(window, cx);
        cx.notify();
        // A card already up keeps its backdrop (a picture now would show that card).
        if replacing && !matches!(self.update_backdrop, Backdrop::None) {
            return;
        }
        if !cfg!(target_os = "macos") {
            self.update_backdrop = Backdrop::Veil;
            return;
        }
        self.update_backdrop = Backdrop::Capturing;
        request_capture();
        window.refresh();
        let background = cx.theme().background.to_rgb();
        let tint = [background.r, background.g, background.b];
        cx.spawn(async move |this, cx| {
            let mut frame = None;
            for _ in 0..30 {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                frame = take_capture();
                if frame.is_some() {
                    break;
                }
            }
            let blurred = match frame {
                Some(frame) => Some(
                    cx.background_executor()
                        .spawn(async move { widgets::backdrop::blur(&frame, tint, 0.35) })
                        .await,
                ),
                None => None,
            };
            let _ = this.update(cx, |this, cx| {
                if !matches!(this.update_backdrop, Backdrop::Capturing) {
                    return;
                }
                this.update_backdrop = match blurred {
                    Some(image) => Backdrop::Blurred(image),
                    None => {
                        log::info!("no picture of the window to blur; using a veil");
                        Backdrop::Veil
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// Closes the card, unless an update or pi is being installed.
    pub(super) fn dismiss_update_prompt(&mut self, cx: &mut Context<Self>) {
        let working = matches!(
            self.update_prompt,
            Some(
                Prompt::Update {
                    state: UpdateState::Working(_),
                    ..
                } | Prompt::PiMissing {
                    state: pi_setup::PiState::Working(_)
                }
            )
        );
        if working {
            return;
        }
        if let Some(Prompt::Crash { report, .. }) = &self.update_prompt {
            crate::app::crash::mark_handled(report);
        }
        if let Some(Prompt::Replace { models }) = &self.update_prompt {
            replace_models::closed(models, cx);
        }
        // What changed, then the models it replaces.
        if matches!(self.update_prompt, Some(Prompt::WhatsNew { .. })) {
            let models = replace_models::to_ask(cx);
            if !models.is_empty() {
                self.update_prompt = Some(Prompt::Replace { models });
                cx.notify();
                return;
            }
        }
        if self.update_prompt.take().is_some() {
            if let Backdrop::Blurred(image) =
                std::mem::replace(&mut self.update_backdrop, Backdrop::None)
            {
                cx.drop_image(image, None);
            }
            self.update_backdrop = Backdrop::None;
            cx.notify();
        }
    }

    pub(super) fn update_prompt_key(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.update_prompt.is_some() && event.keystroke.key == "escape" {
            cx.stop_propagation();
            self.dismiss_update_prompt(cx);
        }
    }

    /// Installs the offered release in the background, then quits and opens the new version.
    fn start_update(&mut self, cx: &mut Context<Self>) {
        let Some(Prompt::Update {
            release,
            install: Ok(install),
            state,
        }) = self.update_prompt.as_mut()
        else {
            return;
        };
        if matches!(state, UpdateState::Working(_)) {
            return;
        }
        *state = UpdateState::Working(Step::Preparing("Starting…"));
        cx.notify();
        let (release, install) = (release.clone(), install.clone());
        let (steps, progress) = async_channel::unbounded::<Step>();
        let task = cx.background_executor().spawn(async move {
            updates::install::install(&install, &release, &|step| {
                let _ = steps.send_blocking(step);
            })
        });
        cx.spawn(async move |this, cx| {
            while let Ok(step) = progress.recv().await {
                let updated = this.update(cx, |this, cx| {
                    if let Some(Prompt::Update { state, .. }) = this.update_prompt.as_mut() {
                        *state = UpdateState::Working(step);
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    return;
                }
            }
            let result = task.await.and_then(|relaunch| {
                updates::install::relaunch(&relaunch)?;
                Ok(())
            });
            let _ = this.update(cx, |this, cx| match result {
                Ok(()) => {
                    log::info!("updated; restarting");
                    crate::app::perf::phase("quit");
                    cx.quit();
                }
                Err(error) => {
                    log::warn!("update failed: {error}");
                    if let Some(Prompt::Update { state, .. }) = this.update_prompt.as_mut() {
                        *state = UpdateState::Failed(error.into());
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The blurred window behind the card; a click on it closes the card.
    pub(super) fn render_update_scrim(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.update_prompt.as_ref()?;
        let scrim = div().id("update-scrim").absolute().inset_0().occlude();
        let scrim = match &self.update_backdrop {
            Backdrop::None | Backdrop::Capturing => return None,
            Backdrop::Blurred(image) => scrim.child(
                img(image.clone())
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Fill),
            ),
            // GPUI cannot blur what is behind an element without a picture of it: a dense
            // veil of the background color hides the detail instead.
            Backdrop::Veil => scrim.bg(cx.theme().background.alpha(0.82)),
        };
        Some(
            scrim
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.dismiss_update_prompt(cx)),
                )
                .with_animation(
                    "update-scrim-in",
                    Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint()),
                    |this, delta| this.opacity(delta),
                )
                .into_any_element(),
        )
    }

    /// The card, centered on the window.
    pub(super) fn render_update_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if matches!(self.update_backdrop, Backdrop::None | Backdrop::Capturing) {
            return None;
        }
        let prompt = self.update_prompt.as_ref()?;
        // The release sheets reach the card's edges (their footer bar does).
        let sheet = matches!(
            prompt,
            Prompt::Update { .. } | Prompt::WhatsNew { .. } | Prompt::Replace { .. }
        );
        let card = match prompt {
            Prompt::Update {
                release,
                install,
                state,
            } => self.render_update_offer(release, install, state, cx),
            Prompt::PiMissing { state } => self.render_pi_missing(state, cx),
            Prompt::WhatsNew {
                version,
                from,
                notes,
            } => render_whats_new(version, from, notes, cx),
            Prompt::Replace { models } => replace_models::render(models, cx),
            Prompt::Crash {
                report,
                about,
                details,
                ..
            } => render_crash(report, about, *details, cx),
            Prompt::Sharing { name, choice, .. } => render_sharing(name, *choice, cx),
        };
        let card = v_flex()
            .id("update-card")
            .occlude()
            .w(px(if sheet { 520. } else { 540. }))
            .max_w(relative(0.92))
            .when(!sheet, |this| this.p_5().gap_4())
            .overflow_hidden()
            .rounded(px(14.))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .shadow_2xl()
            .child(card)
            .with_animation(
                "update-card-in",
                Animation::new(Duration::from_millis(260)).with_easing(ease_out_quint()),
                |this, delta| this.opacity(delta).mt(px(16. * (1. - delta))),
            );
        Some(
            v_flex()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .child(card)
                .into_any_element(),
        )
    }

    fn render_update_offer(
        &self,
        release: &Release,
        install: &Result<Install, SharedString>,
        state: &UpdateState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let palette = widgets::theme::palette(cx);
        let (accent, error) = (palette.accent, palette.error);
        let working = matches!(state, UpdateState::Working(_));
        let failed = matches!(state, UpdateState::Failed(_));
        let sections = updates::notes::of_release(&release.notes);
        let current = updates::compared_version();
        let detail = match release.published.as_deref() {
            Some(date) => widgets::i18n::tf(
                "You have {} · released {}",
                &[&current, &updates::notes::long_date(date)],
            ),
            None => widgets::i18n::tf("You have {}", &[&current]),
        };

        // How far installing got, what went wrong, or why it is downloaded instead.
        let status: Option<AnyElement> = match (state, install) {
            (UpdateState::Working(step), _) => Some(render_progress(step, accent, border, muted)),
            (UpdateState::Failed(message), _) => Some(
                div()
                    .p_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(error.alpha(0.5))
                    .bg(error.alpha(0.08))
                    .text_sm()
                    .text_color(error)
                    .child(message.clone())
                    .into_any_element(),
            ),
            (UpdateState::Offer, Ok(_)) => None,
            (UpdateState::Offer, Err(reason)) => Some(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(format!(
                        "{reason} {}",
                        widgets::i18n::t("The download opens in your browser.")
                    ))
                    .into_any_element(),
            ),
        };

        let download = release
            .download_url
            .clone()
            .unwrap_or_else(|| release.page_url.clone());
        let version = release.version.clone();
        crate::app::online::refresh(cx);
        let primary = match install {
            Ok(_) => release_sheet::tinted(
                crate::ui::download::offline_aware(
                    Button::new("update-now")
                        .icon(AppIcon::Download)
                        .label(if failed {
                            widgets::i18n::t("Try again")
                        } else {
                            widgets::i18n::tf("Update to {}", &[&version])
                        })
                        .tooltip(widgets::i18n::t(
                            "Pistachio closes, installs the update and opens again",
                        )),
                    cx,
                ),
                cx,
            )
            .loading(working)
            .disabled(working)
            .on_click(cx.listener(|_, _, window, cx| {
                let this = cx.weak_entity();
                crate::app::online::when_online(window, cx, move |_, cx| {
                    let _ = this.update(cx, |this, cx| this.start_update(cx));
                });
            })),
            Err(_) => release_sheet::tinted(
                Button::new("update-download")
                    .icon(AppIcon::Download)
                    .label(widgets::i18n::t("Download")),
                cx,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.open_url(&download);
                this.dismiss_update_prompt(cx);
            })),
        };
        let browser = failed && install.is_ok();
        let fallback = release
            .download_url
            .clone()
            .unwrap_or_else(|| release.page_url.clone());

        v_flex()
            .child(release_sheet::header(
                widgets::i18n::tf("Pistachio {} is ready", &[&version]),
                detail,
                Some(release.page_url.clone()),
                cx,
            ))
            .when(!sections.is_empty() && !working, |this| {
                this.child(release_sheet::sections(
                    "update-notes",
                    &sections,
                    px(300.),
                    cx,
                ))
            })
            .children(status.map(|status| div().px_5().pt_2().pb_4().child(status)))
            .child(
                release_sheet::footer(cx)
                    .when(!working, |this| {
                        this.child(
                            Button::new("update-skip")
                                .custom(
                                    ButtonCustomVariant::new(cx)
                                        .foreground(muted)
                                        .hover(cx.theme().secondary_hover)
                                        .active(cx.theme().secondary_active),
                                )
                                .px_1()
                                .label(widgets::i18n::t("Skip this version"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let version = version.clone();
                                    AppSettings::update(cx, |s| s.skipped_version = Some(version));
                                    this.dismiss_update_prompt(cx);
                                })),
                        )
                    })
                    .child(div().flex_1())
                    .when(browser, |this| {
                        this.child(
                            Button::new("update-browser")
                                .label(widgets::i18n::t("Download instead"))
                                .on_click(move |_, _, cx| cx.open_url(&fallback)),
                        )
                    })
                    .child(
                        Button::new("update-later")
                            .form_other(cx)
                            .bg(transparent_black())
                            .label(widgets::i18n::t("Later"))
                            .disabled(working)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.dismiss_update_prompt(cx);
                            })),
                    )
                    .child(primary),
            )
            .into_any_element()
    }
}

/// Asks for a picture of the next frame the window draws (macOS; see
/// `vendor/gpui-pre-macos`).
fn request_capture() {
    #[cfg(target_os = "macos")]
    gpui_macos::request_frame_capture();
}

fn take_capture() -> Option<image::RgbaImage> {
    #[cfg(target_os = "macos")]
    return gpui_macos::take_frame_capture();
    #[cfg(not(target_os = "macos"))]
    None
}

/// The ways a project can share by themselves, for the pop-up and the project settings.
pub(super) const SHARING_CHOICES: [(::projects::Sharing, AppIcon, &str, &str); 3] = [
    (
        ::projects::Sharing::Everything,
        AppIcon::Globe,
        "Everything",
        "Conversations and the files they make",
    ),
    (
        ::projects::Sharing::Files,
        AppIcon::Files,
        "Files only",
        "Files the agent makes; conversations stay yours",
    ),
    (
        ::projects::Sharing::Manual,
        AppIcon::Share,
        "Only what I share",
        "You share files and conversations one by one",
    ),
];

/// How a new shared project shares: one row per way, the picked one marked; Continue keeps it.
fn render_sharing(
    name: &str,
    choice: ::projects::Sharing,
    cx: &mut Context<MainWindow>,
) -> AnyElement {
    let theme = cx.theme();
    let (foreground, muted, border, hover) = (
        theme.foreground,
        theme.muted_foreground,
        theme.border,
        theme.secondary_hover,
    );
    let accent = widgets::theme::palette(cx).accent;
    let mut rows = v_flex().gap_2();
    for (sharing, icon, title, detail) in SHARING_CHOICES {
        let picked = sharing == choice;
        rows = rows.child(
            h_flex()
                .id(SharedString::from(format!("sharing-{title}")))
                .role(Role::Button)
                .aria_selected(picked)
                .aria_label(SharedString::from(widgets::i18n::t(&(title))))
                .gap_3()
                .px_3()
                .py_2p5()
                .rounded_lg()
                .border_1()
                .border_color(if picked { accent } else { border })
                .when(picked, |this| this.bg(accent.alpha(0.08)))
                .when(!picked, |this| this.hover(move |style| style.bg(hover)))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(Prompt::Sharing { choice, .. }) = this.update_prompt.as_mut() {
                        *choice = sharing;
                        cx.notify();
                    }
                }))
                .child(component::Icon::from(icon).small().text_color(if picked {
                    accent
                } else {
                    muted
                }))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(foreground)
                                .child(widgets::i18n::t(&(title))),
                        )
                        .child(div().text_xs().text_color(muted).child(widgets::i18n::t(&(detail)))),
                )
                .child(
                    div()
                        .flex_none()
                        .size(px(14.))
                        .rounded_full()
                        .border_1()
                        .border_color(if picked { accent } else { muted })
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(picked, |this| {
                            // Even, so the 12 px inside the ring leaves whole pixels around it.
                            this.child(div().size(px(6.)).rounded_full().bg(accent))
                        }),
                ),
        );
    }
    v_flex()
        .gap_4()
        .child(header(
            AppIcon::Users,
            widgets::i18n::tf("How should “{}” share?", &[&name]),
            widgets::i18n::t("You can change this later in the project's settings."),
            cx,
        ))
        .child(rows)
        .child(
            h_flex().w_full().justify_center().child(
                Button::new("sharing-continue")
                    .primary()
                    .label(widgets::i18n::t("Continue"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(Prompt::Sharing {
                            project, choice, ..
                        }) = &this.update_prompt
                        {
                            crate::projects::Projects::set_sharing(cx, &project.clone(), *choice);
                        }
                        this.dismiss_update_prompt(cx);
                    })),
            ),
        )
        .into_any_element()
}

fn render_whats_new(
    version: &SharedString,
    from: &SharedString,
    notes: &[updates::notes::Section],
    cx: &mut Context<MainWindow>,
) -> AnyElement {
    v_flex()
        .child(release_sheet::header(
            widgets::i18n::t("Pistachio is up to date"),
            widgets::i18n::tf(
                "Now {}, updated from {}",
                &[&version.to_string(), &from.to_string()],
            ),
            Some(format!("{RELEASES_URL}/tag/v{version}")),
            cx,
        ))
        .child(release_sheet::sections(
            "whats-new-notes",
            notes,
            px(420.),
            cx,
        ))
        .child(
            release_sheet::footer(cx).justify_center().child(
                release_sheet::tinted(
                    Button::new("whats-new-done").label(widgets::i18n::t("Continue")),
                    cx,
                )
                    .px(px(40.))
                    .on_click(cx.listener(|this, _, _, cx| this.dismiss_update_prompt(cx))),
            ),
        )
        .into_any_element()
}

/// The last run crashed or froze: the start of the report, the whole of it on request, and
/// Report on GitHub, which opens an issue with all of it filled in for the user to submit.
fn render_crash(
    report: &crate::app::crash::Report,
    about: &str,
    details: bool,
    cx: &mut Context<MainWindow>,
) -> AnyElement {
    let theme = cx.theme();
    let (muted, border, foreground, danger, well) = (
        theme.muted_foreground,
        theme.border,
        theme.foreground,
        theme.danger,
        theme.background,
    );
    let mono = theme.mono_font_family.clone();
    let accent = widgets::theme::palette(cx).accent;
    let (headline, lines) = report.preview();
    let shown = if details {
        div()
            .text_color(foreground)
            .whitespace_normal()
            .child(SharedString::from(report.to_text()))
    } else {
        v_flex()
            .child(div().text_color(danger).child(SharedString::from(headline)))
            .children(lines.into_iter().enumerate().map(|(at, line)| {
                div()
                    .text_color(if at == 0 { foreground } else { muted })
                    .child(SharedString::from(line))
            }))
            .child(
                div()
                    .mt_1p5()
                    .text_color(muted.opacity(0.8))
                    .child(SharedString::from(about.to_owned())),
            )
    };
    v_flex()
        .gap_4()
        .child(
            v_flex()
                .items_center()
                .gap_1p5()
                .child(
                    div()
                        .mb_1()
                        .size(px(44.))
                        .rounded_full()
                        .bg(accent.alpha(0.14))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            component::Icon::from(AppIcon::Bug)
                                .size_5()
                                .text_color(accent),
                        ),
                )
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(foreground)
                        .child(if report.hung() {
                            widgets::i18n::t("Pistachio stopped responding last time")
                        } else {
                            widgets::i18n::t("Pistachio crashed last time")
                        }),
                )
                .child(div().text_sm().text_center().text_color(muted).child(
                    widgets::i18n::t(
                        "Report on GitHub opens an issue with the whole report filled in. You \
                         only press Submit.",
                    ),
                )),
        )
        .child(
            div()
                .id("crash-report")
                .max_h(px(if details { 300. } else { 200. }))
                .overflow_y_scroll()
                .px_3p5()
                .py_3()
                .rounded_lg()
                .border_1()
                .border_color(border)
                .bg(well)
                .font_family(mono)
                .text_xs()
                .line_height(relative(1.7))
                .child(shown),
        )
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap_2()
                .child(
                    Button::new("crash-details")
                        .quiet(cx)
                        .label(if details {
                            widgets::i18n::t("Hide the full report")
                        } else {
                            widgets::i18n::t("Show the full report")
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(Prompt::Crash { details, .. }) = this.update_prompt.as_mut()
                            {
                                *details = !*details;
                                cx.notify();
                            }
                        })),
                )
                .child(div().flex_1())
                .child(
                    Button::new("crash-dismiss")
                        .quiet(cx)
                        .label(widgets::i18n::t("Not now"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.dismiss_update_prompt(cx);
                        })),
                )
                .child(
                    Button::new("crash-report-issue")
                        .light(AppIcon::Github, cx)
                        .label(widgets::i18n::t("Report on GitHub"))
                        .on_click(cx.listener(|this, _, _, cx| this.report_crash(cx))),
                ),
        )
        .into_any_element()
}

/// Icon badge, title and a muted line under it.
pub(super) fn header(
    icon: AppIcon,
    title: String,
    detail: String,
    cx: &mut Context<MainWindow>,
) -> impl IntoElement {
    let theme = cx.theme();
    let (foreground, muted) = (theme.foreground, theme.muted_foreground);
    let accent = widgets::theme::palette(cx).accent;
    h_flex()
        .gap_3()
        .child(
            div()
                .flex_none()
                .size(px(40.))
                .rounded(px(10.))
                .bg(accent.alpha(0.14))
                .flex()
                .items_center()
                .justify_center()
                .child(component::Icon::from(icon).size_5().text_color(accent)),
        )
        .child(
            v_flex()
                .min_w_0()
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(foreground)
                        .child(title),
                )
                .child(div().text_sm().text_color(muted).child(detail)),
        )
}

/// How the bar of [`render_progress`] is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Bar {
    /// Nothing measured yet: a piece moving along it.
    Moving,
    /// The share that is done.
    Filled(f32),
    /// Downloaded, not finished: full and pulsing.
    Pulsing,
}

fn progress_bar(step: &Step) -> Bar {
    match step {
        Step::Downloading { received, total } if *total > 0 => {
            #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)] // display only
            Bar::Filled((*received as f64 / *total as f64).clamp(0., 1.) as f32)
        }
        Step::Preparing(_) | Step::Downloading { .. } => Bar::Moving,
        Step::Installing(_) => Bar::Pulsing,
    }
}

/// A progress bar and what is happening.
pub(super) fn render_progress(step: &Step, accent: Hsla, track: Hsla, muted: Hsla) -> AnyElement {
    let label = match step {
        Step::Downloading { received, total } if *total > 0 => format!(
            "{}{}",
            widgets::i18n::tf(
                "Downloading… {} of {}",
                &[
                    &crate::ui::download::size_label(*received),
                    &crate::ui::download::size_label(*total),
                ],
            ),
            crate::ui::download::rate_text("app-update", *received, *total)
                .map_or_default(|rate| format!(" · {rate}"))
        ),
        Step::Downloading { received, .. } => widgets::i18n::tf(
            "Downloading… {}",
            &[&crate::ui::download::size_label(*received)],
        ),
        Step::Preparing(text) | Step::Installing(text) => widgets::i18n::t(&(text)),
    };
    let fill = div().h_full().rounded_full().bg(accent);
    let fill = match progress_bar(step) {
        Bar::Filled(fraction) => fill.w(relative(fraction)).into_any_element(),
        Bar::Moving => {
            const WIDTH: f32 = 0.3;
            fill.absolute()
                .top_0()
                .w(relative(WIDTH))
                .with_animation(
                    "update-moving",
                    Animation::new(Duration::from_millis(1400))
                        .repeat()
                        .with_easing(ease_in_out),
                    |this, delta| this.left(relative(delta * (1. + WIDTH) - WIDTH)),
                )
                .into_any_element()
        }
        Bar::Pulsing => fill
            .w_full()
            .with_animation(
                "update-pulse",
                Animation::new(Duration::from_millis(1100))
                    .repeat()
                    .with_easing(pulsating_between(0.25, 0.9)),
                |this, delta| this.opacity(delta),
            )
            .into_any_element(),
    };
    let bar = div()
        .relative()
        .w_full()
        .h(px(6.))
        .rounded_full()
        .bg(track)
        .overflow_hidden()
        .child(fill);
    v_flex()
        .gap_2()
        .child(bar)
        .child(div().text_xs().text_color(muted).child(label))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Bar, Step, progress_bar};

    #[test]
    fn the_bar_fills_as_the_download_goes_on() {
        let at = |received, total| progress_bar(&Step::Downloading { received, total });
        assert_eq!(progress_bar(&Step::Preparing("")), Bar::Moving);
        assert_eq!(at(0, 200), Bar::Filled(0.));
        assert_eq!(at(50, 200), Bar::Filled(0.25));
        assert_eq!(at(300, 200), Bar::Filled(1.));
        assert_eq!(at(50, 0), Bar::Moving, "an unknown size");
        assert_eq!(progress_bar(&Step::Installing("")), Bar::Pulsing);
    }
}
