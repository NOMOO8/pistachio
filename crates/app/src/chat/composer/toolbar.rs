//! The toolbar under the message box: folder, web search, sandbox, model, thinking, context.

use super::*;

impl Composer {
    pub(super) fn render_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let session = self.session.read(cx);
        let folder = session.cwd().file_name().map_or_else(
            || session.cwd().display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let folder_locked = !session.is_empty();
        let cwd = session.cwd().to_path_buf();

        if session.mode() == Mode::Chat {
            let web_mode = session.web_search_available().then(|| session.web_mode());
            // No project folder: attach straight from the system dialog, no folder picker.
            let left = h_flex()
                .gap_1()
                .child(
                    Button::new("attach")
                        .quiet(cx)
                        .small()
                        .icon(Icon::from(AppIcon::Paperclip))
                        .accessibility_label("Attach files or images")
                        .tooltip(widgets::i18n::t("Attach files or images"))
                        .on_click(cx.listener(|this, _, _, cx| this.pick_attachments(cx))),
                )
                .when_some(web_mode, |left, mode| {
                    left.child(self.render_web_mode(mode, cx))
                        .when(mode == WebMode::Deep, |left| {
                            left.child(self.render_effort(cx))
                        })
                });
            return self.toolbar_layout(left, cx).into_any_element();
        }

        if let Some(host) = session.host().cloned() {
            // pi runs on another machine: the picker lists files there (referenced as
            // `@path`), "Browse other files…" pastes local ones in, and the folder button
            // browses folders on that machine.
            let left = h_flex()
                .gap_1()
                .child(self.render_attach_popover(cx))
                .child(self.render_device(Some(&host), cx))
                .child(shrinking(
                    "composer-folder",
                    FOLDER_SHRINK,
                    Button::new("remote-folder")
                        .quiet(cx)
                        .small()
                        .icon(IconName::Folder)
                        .child(FadingText::new(folder.clone()))
                        .accessibility_label(folder)
                        .tooltip(widgets::i18n::tf(
                            "{} (choosing another starts a new session)",
                            &[&cwd.display().to_string()],
                        ))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(ComposerEvent::BrowseRemote(host.clone()));
                        })),
                ));
            return self.toolbar_layout(left, cx).into_any_element();
        }

        let left = h_flex()
            .gap_1()
            .child(self.render_attach_popover(cx))
            .child(self.render_device(None, cx))
            .child(shrinking(
                "composer-folder",
                FOLDER_SHRINK,
                Button::new(menu_id(
                    "folder",
                    &(&cwd, cx.try_global::<RecentFolders>().map(|r| r.0.clone())),
                ))
                .quiet(cx)
                .small()
                .icon(IconName::Folder)
                .child(FadingText::new(folder.clone()))
                .accessibility_label(folder)
                .tooltip(if folder_locked {
                    widgets::i18n::tf(
                        "{} (choosing another starts a new chat)",
                        &[&cwd.display().to_string()],
                    )
                } else {
                    widgets::i18n::tf(
                        "{} (choose another working folder)",
                        &[&cwd.display().to_string()],
                    )
                })
                .dropdown_menu_with_anchor(
                    Anchor::BottomLeft,
                    folder_menu(cx.weak_entity(), cwd.clone()),
                ),
            ))
            .when(sandbox::SUPPORTED, |left| {
                left.child(self.render_sandbox(&cwd, cx))
            });

        self.toolbar_layout(left, cx).into_any_element()
    }

    /// The globe (chats only): a menu to choose how the model uses the web; labelled and
    /// highlighted while search or deep search is on.
    pub(super) fn render_web_mode(
        &self,
        current: WebMode,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let button = Button::new(menu_id("web-mode", &current.as_str()))
            .small()
            .accessibility_label("Web search")
            .icon(Icon::from(AppIcon::Globe))
            .toggled(current != WebMode::Off);
        let button = match current {
            WebMode::Off => button
                .quiet(cx)
                .tooltip(widgets::i18n::t(
                    "Web: off. Choose Search for quick lookups, Deep search for research",
                )),
            WebMode::Search => button
                .label(widgets::i18n::t(&(web_mode_label(current))))
                .tooltip(widgets::i18n::t(
                    "Search: the model looks things up on the web when needed",
                )),
            WebMode::Deep => button
                .label(widgets::i18n::t(&(web_mode_label(current))))
                .tooltip(widgets::i18n::t(
                    "Deep search: the model researches thoroughly on the web before reporting back",
                )),
        };
        let handle = self.session.clone();
        widgets::marks::mark(
            "web-mode",
            button.dropdown_menu_with_anchor(Anchor::BottomLeft, move |mut menu, _, _| {
                for mode in [WebMode::Off, WebMode::Search, WebMode::Deep] {
                    let handle = handle.clone();
                    menu = menu.item(
                        widgets::marks::menu_item(
                            widgets::i18n::t(&(web_mode_label(mode))),
                            format!("web:{}", mode.as_str()),
                        )
                        .checked(current == mode)
                        .on_click(move |_, _, cx| {
                            handle.update(cx, |session, cx| session.set_web_mode(mode, cx));
                        }),
                    );
                }
                menu
            }),
        )
    }

    pub(super) fn on_effort(
        &mut self,
        _: Entity<SliderState>,
        event: &SliderEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            SliderEvent::Change(_) => self.effort_moving = true,
            SliderEvent::Release(value) => {
                self.effort_moving = false;
                let effort = effort_at(value.end());
                self.session
                    .update(cx, |session, cx| session.set_web_effort(effort, cx));
            }
        }
        cx.notify();
    }

    /// Deep search's effort: a slider with the name of the level it is at.
    pub(super) fn render_effort(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let effort = effort_at(self.effort.read(cx).value().end());
        // The slider gives its first and last stop half as much room as those between: the rest
        // of theirs is beside it.
        let beside = |id: &'static str, end: Effort, cx: &mut Context<Self>| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .flex_none()
                .w(px(EFFORT_STOP / 2.))
                .h_6()
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.effort.update(cx, |effort, cx| {
                        effort.set_value(effort_value(end), window, cx);
                    });
                    this.session
                        .update(cx, |session, cx| session.set_web_effort(end, cx));
                }))
        };
        let before = beside("web-effort-first", Effort::Light, cx);
        let after = beside("web-effort-last", Effort::Max, cx);
        h_flex()
            .id("web-effort")
            .debug_selector(|| "web-effort".into())
            .flex_none()
            .tooltip(move |window, cx| {
                let text = format!("Effort: {}. {}", effort.label(), effort.summary());
                Tooltip::new(text).build(window, cx)
            })
            .child(before)
            .child(
                div()
                    .debug_selector(|| "web-effort-track".into())
                    .relative()
                    .flex_none()
                    .w(px(EFFORT_STOP * effort_value(Effort::Max)))
                    .child(effort_stops(effort, cx))
                    .child(
                        // Only its knob: the stops are the track.
                        widgets::knob::outlined(
                            Slider::new(&self.effort)
                                .bg(transparent_black())
                                .accessibility_label(format!(
                                    "Deep search effort: {}",
                                    effort.label()
                                )),
                            &self.effort,
                            cx,
                        ),
                    ),
            )
            .child(after)
            .child(
                // As wide as the longest name, so nothing moves with the slider, and clear of the
                // knob at its end. The letters' middle, not the line's, is level with the track.
                div()
                    .relative()
                    .top(px(-1.5))
                    .w(rems(4.5))
                    .pl_2()
                    .whitespace_nowrap()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(effort.label()),
            )
    }

    /// The attach button with its searchable list of the working folder's files.
    pub(super) fn render_attach_popover(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let picker = self.picker.clone();
        let weak = cx.weak_entity();
        Popover::new("attach-popover")
            .anchor(Anchor::BottomLeft)
            .open(self.picker_open)
            .on_open_change(move |open, window, cx| {
                let _ = weak.update(cx, |this, cx| this.set_picker_open(*open, window, cx));
            })
            .trigger(
                Button::new("attach")
                    .quiet(cx)
                    .small()
                    .icon(Icon::from(AppIcon::Paperclip))
                    .accessibility_label("Attach files")
                    .tooltip(widgets::i18n::t("Attach files")),
            )
            .p_0()
            .content(move |_, _, _| List::new(&picker).w(px(460.)).h(px(320.)))
    }

    /// "This computer" / an SSH host, with its status dot; the menu switches machines.
    pub(super) fn render_device(
        &self,
        current: Option<&HostId>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let hosts = crate::hosts::hosts(cx);
        let hosts = hosts.read(cx);
        let (label, status) = match current {
            Some(id) => (
                hosts
                    .get(id)
                    .map_or_else(|| id.0.clone(), |host| host.label.clone()),
                Some(hosts.status(id)),
            ),
            None => (widgets::i18n::t("This computer"), None),
        };
        let tooltip: SharedString = match &status {
            Some(status) => format!("{label}: {}", crate::hosts::ui::status_text(status)).into(),
            None => widgets::i18n::t("Runs on this computer").into(),
        };
        // Key the menu by hosts and statuses so its dots are never stale.
        let key: Vec<(String, String)> = hosts
            .hosts()
            .iter()
            .map(|host| (host.id.0.clone(), format!("{:?}", hosts.status(&host.id))))
            .collect();
        let button = Button::new(menu_id("device", &(current.map(|id| id.0.clone()), key)))
            .quiet(cx)
            .small()
            .child(
                h_flex()
                    .gap_1p5()
                    .child(crate::hosts::ui::status_dot(status.as_ref(), cx))
                    .child(FadingText::new(label)),
            )
            .accessibility_label(tooltip.clone())
            .tooltip(tooltip)
            .dropdown_menu_with_anchor(
                Anchor::BottomLeft,
                device_menu(cx.weak_entity(), current.cloned()),
            );
        shrinking("composer-device", 1., button)
    }

    /// The sandbox badge of a local Code session: a shield while its commands are sandboxed
    /// (with "No network" when that is off), a crossed-out one with "No sandbox" when they are
    /// not; its menu turns the sandbox off or on for the project and opens Settings → Sandboxing & Security.
    pub(super) fn render_sandbox(
        &self,
        cwd: &Path,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        use crate::pi::security::{Reach, SessionSandbox};
        let security = crate::pi::security::security(cx);
        let state = security.read(cx);
        let session = state.session(cwd);
        let all_off = !state.settings.enabled;
        let (icon, label, tooltip): (AppIcon, Option<&str>, &str) = match session {
            SessionSandbox::Sandboxed {
                network: Reach::All,
            }
            | SessionSandbox::Checking => (
                AppIcon::ShieldCheck,
                None,
                "Sandboxed: commands can change only this folder and can't read your keys",
            ),
            SessionSandbox::Sandboxed {
                network: Reach::Some,
            } => (
                AppIcon::ShieldCheck,
                Some("Some sites"),
                "Sandboxed: commands can change only this folder, can't read your keys and \
                 reach the sites you listed; others are asked about",
            ),
            SessionSandbox::Sandboxed {
                network: Reach::None,
            } => (
                AppIcon::ShieldCheck,
                Some("Sites asked"),
                "Sandboxed: commands can change only this folder, can't read your keys and \
                 reach a website only once you allow it",
            ),
            SessionSandbox::Off => (
                AppIcon::ShieldOff,
                Some("No sandbox"),
                "Commands run as you, without a sandbox",
            ),
            SessionSandbox::Unavailable => (
                AppIcon::ShieldOff,
                Some("No sandbox"),
                "This computer has no sandbox the app can use (see Settings → Sandboxing & Security)",
            ),
        };
        let warning = matches!(session, SessionSandbox::Off | SessionSandbox::Unavailable);
        let color = if warning {
            palette(cx).warning
        } else {
            cx.theme().muted_foreground
        };
        let project = cwd.to_path_buf();
        let button = Button::new(menu_id("sandbox", &(format!("{session:?}"), all_off)))
            .quiet(cx)
            .small()
            .child(
                h_flex()
                    .gap_1()
                    .text_color(color)
                    .child(Icon::from(icon).small())
                    .when_some(label, |row, label| row.child(widgets::i18n::t(&(label)))),
            )
            .accessibility_label(tooltip)
            .tooltip(widgets::i18n::t(&(tooltip)))
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |mut menu, _, cx| {
                let security = crate::pi::security::security(cx);
                let toggle = match session {
                    SessionSandbox::Off if all_off => Some(("Turn the sandbox on", None)),
                    SessionSandbox::Off => Some(("Use the sandbox in this folder", Some(false))),
                    SessionSandbox::Sandboxed { .. } | SessionSandbox::Checking => {
                        Some(("Run this folder without a sandbox", Some(true)))
                    }
                    SessionSandbox::Unavailable => None,
                };
                if let Some((label, off)) = toggle {
                    let project = project.clone();
                    let security = security.clone();
                    menu = menu
                        .item(PopupMenuItem::new(widgets::i18n::t(&(label))).on_click(move |_, _, cx| {
                            let project = project.clone();
                            security.update(cx, |security, cx| match off {
                                Some(off) => security.set_project_unsandboxed(&project, off, cx),
                                None => security.update(cx, |settings| settings.enabled = true),
                            });
                        }))
                        .separator();
                }
                menu.item(
                    PopupMenuItem::new(widgets::i18n::t("Sandboxing & Security settings…")).on_click(
                        |_, window, cx| {
                            window.dispatch_action(
                                Box::new(crate::app::actions::OpenSecuritySettings),
                                cx,
                            );
                        },
                    ),
                )
            });
        // Small and always whole: the folder and device give way instead.
        shrinking("composer-sandbox", 0., button)
    }

    /// The composer's bottom bar: `left` controls, then model, thinking, context and send.
    pub(super) fn toolbar_layout(&self, left: Div, cx: &mut Context<Self>) -> Div {
        let session = self.session.read(cx);
        let running = session.is_running();
        let stop_label = session.can_stop().then(|| {
            if running {
                widgets::i18n::t("Interrupt (esc)")
            } else if session.is_compacting() {
                widgets::i18n::t("Cancel compaction (esc)")
            } else {
                widgets::i18n::t("Stop the command (esc)")
            }
        });
        let ready = matches!(session.lifecycle(), Lifecycle::Ready | Lifecycle::Starting);
        let has_input =
            !self.input.read(cx).value().trim().is_empty() || !self.attachments.is_empty();
        let reading = self.is_reading();
        let send_label = if reading {
            widgets::i18n::t("Wait until the attached files are read")
        } else if running {
            widgets::i18n::t("Steer (enter) · follow-up (alt+enter)")
        } else {
            widgets::i18n::t("Send (enter)")
        };
        let right = h_flex()
            .gap_1()
            .child(self.render_model_picker(cx))
            .child(self.render_thinking_picker(cx))
            .child(self.render_context_ring(cx))
            .child(widgets::marks::mark(
                "send",
                if let Some(label) = stop_label.filter(|_| !has_input) {
                    Button::new("stop")
                        .primary()
                        .small()
                        .icon(IconName::Square)
                        .rounded(cx.theme().radius_full())
                        .accessibility_label(label.clone())
                        .tooltip(label)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.interrupt(&Interrupt, window, cx);
                        }))
                } else {
                    Button::new("send")
                        .primary()
                        .small()
                        .icon(IconName::ArrowUp)
                        .rounded(cx.theme().radius_full())
                        .disabled(!has_input || !ready || reading)
                        .accessibility_label(send_label.clone())
                        .tooltip(send_label)
                        .on_click(cx.listener(|this, _, window, cx| this.submit(false, window, cx)))
                },
            ));

        // In a narrow column the left side gives way: the folder's name fades out, then the
        // device's, then they are clipped; the model, thinking level and send / stop always stay visible.
        h_flex()
            .w_full()
            .justify_between()
            .gap_1()
            .px_2()
            .pb_2()
            .child(
                left.debug_selector(|| "composer-left".into())
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden(),
            )
            .child(right.flex_none())
    }

    /// Asks again whether the picked model's server answers: when it changed, and now and then.
    pub(super) fn check_model_light(&mut self, cx: &mut Context<Self>) {
        const AGAIN: Duration = Duration::from_secs(30);
        let session = self.session.read(cx);
        if session.is_idle() {
            return;
        }
        let Some(current) = session.model().map(pi_rpc::protocol::Model::qualified_id) else {
            return;
        };
        let current = Some(current);
        let due = self
            .light_checked
            .as_ref()
            .is_none_or(|(model, at)| *model != current || at.elapsed() > AGAIN);
        if due {
            let host = session.host().cloned();
            self.light_checked = Some((current, Instant::now()));
            crate::models::lights::check(host, cx);
        }
    }

    pub(super) fn render_model_picker(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let session = self.session.read(cx);
        let models = session.models().to_vec();
        let current = session.model().map(pi_rpc::protocol::Model::qualified_id);
        let label = session.model().map_or_else(
            || widgets::i18n::t("Model"),
            |model| model.display_name().to_owned(),
        );
        // On a host whose pi could not use this computer's models, say why.
        let empty = session
            .host()
            .and_then(|host| {
                let error = crate::hosts::hosts(cx).read(cx).link_error(host)?;
                Some(SharedString::from(format!(
                    "No models on the host. This computer's models can't be used there: {error}"
                )))
            })
            .unwrap_or_else(|| widgets::i18n::t("No models available yet").into());
        let handle = self.session.clone();
        let composer = cx.weak_entity();
        let host = session.host().cloned();
        let (session_host, picked) = (host.clone(), current.clone());
        let picker = Button::new(menu_id("model-picker", &(&current, models.len())))
            .quiet(cx)
            .small()
            .label(label)
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |mut menu, _, cx| {
                // Opening it checks the self-hosted models' servers again.
                crate::models::lights::check(host.clone(), cx);
                let composer = composer.clone();
                let change = PopupMenuItem::new(widgets::i18n::t("Add or change models…"))
                    .icon(IconName::Plus)
                    .on_click(move |_, _, cx| {
                        let _ = composer.update(cx, |_, cx| cx.emit(ComposerEvent::Models));
                    });
                // A provider can have hundreds.
                let long = models.len() > LONG_MODEL_MENU;
                let change = if long {
                    menu = menu.scrollable(true).item(change).separator();
                    None
                } else {
                    Some(change)
                };
                if models.is_empty() {
                    menu = menu.label(empty.clone());
                }
                for model in &models {
                    let (handle, model) = (handle.clone(), model.clone());
                    let checked = current.as_deref() == Some(model.qualified_id().as_str());
                    let (host, qualified) = (host.clone(), model.qualified_id());
                    menu = menu.item(
                        lit_item(
                            format!("model:{}", model.id),
                            model.display_name().to_owned(),
                            model.provider.clone(),
                            move |cx| {
                                let light =
                                    crate::models::lights::light(host.as_ref(), &qualified, cx)?;
                                Some((light.color(cx), light.describe()))
                            },
                        )
                        .checked(checked)
                        .on_click(move |_, _, cx| {
                            handle.update(cx, |session, cx| session.set_model(&model, cx));
                        }),
                    );
                }
                match change {
                    Some(change) => menu.separator().item(change),
                    None => menu,
                }
            });
        // The picked model's connection light, when it runs on a server of one's own.
        let light = picked
            .as_deref()
            .and_then(|model| crate::models::lights::light(session_host.as_ref(), model, cx))
            .map(|light| {
                let (color, text) = (light.color(cx), light.describe());
                div()
                    .id("model-light")
                    .flex_none()
                    .p_1()
                    .child(div().size(px(7.)).rounded_full().bg(color))
                    .tooltip(move |window, cx| {
                        Tooltip::new(format!("The model's server: {text}")).build(window, cx)
                    })
            });
        h_flex()
            .items_center()
            .children(light)
            .child(widgets::marks::mark("model-picker", picker))
    }

    pub(super) fn render_thinking_picker(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let session = self.session.read(cx);
        let levels = session.thinking_levels();
        let current = session.thinking_level();
        let reasoning = session.model().is_some_and(|model| model.reasoning);
        // A model that thinks anyway: its "off" is its lowest effort, and says so.
        let off_thinks = session.model().is_some_and(|model| {
            crate::models::thinking_notes::ThinkingNotes::off_thinks(cx, &model.provider, &model.id)
        });
        let name = move |level: Option<pi_rpc::protocol::ThinkingLevel>| match level {
            None | Some(pi_rpc::protocol::ThinkingLevel::Off) if off_thinks => {
                widgets::i18n::t("lowest")
            }
            None => widgets::i18n::t("off"),
            Some(level) => level.to_string(),
        };
        let handle = self.session.clone();
        let picker = Button::new(menu_id("thinking-picker", &(&levels, current)))
            .quiet(cx)
            .small()
            .icon(Icon::from(AppIcon::Brain))
            .label(name(current))
            .tooltip(widgets::i18n::t("Thinking level (shift+tab)"))
            .disabled(!reasoning || levels.len() < 2)
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |mut menu, _, _| {
                for level in &levels {
                    let (handle, level) = (handle.clone(), *level);
                    menu = menu.item(
                        widgets::marks::menu_item(name(Some(level)), format!("thinking:{level}"))
                            .checked(current == Some(level))
                            .on_click(move |_, _, cx| {
                                handle.update(cx, |session, cx| {
                                    session.set_thinking_level(level, cx);
                                });
                            }),
                    );
                }
                menu
            });
        widgets::marks::mark("thinking-picker", picker)
    }

    pub(super) fn render_context_ring(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let session = self.session.read(cx);
        let usage = session.context_usage();
        let cost = session.total_cost();
        #[allow(clippy::cast_precision_loss)]
        let percent = usage.map_or(0.0, |(used, window)| used as f64 / window as f64 * 100.0);
        let tooltip: SharedString = match usage {
            Some((used, window)) => {
                let mut text = format!(
                    "Context: {} / {} tokens ({percent:.1}%)",
                    transcript::format_tokens(used),
                    transcript::format_tokens(window)
                );
                if let Some(cost) = cost.filter(|cost| *cost > 0.0) {
                    let _ = write!(text, " · ${cost:.3}");
                }
                text.push_str(" · click for breakdown");
                text.into()
            }
            None => widgets::i18n::t("Context usage unavailable").into(),
        };
        let colors = palette(cx);
        let color = if percent >= 90.0 {
            colors.error
        } else if percent >= 75.0 {
            colors.warning
        } else {
            colors.accent
        };
        let session = self.session.downgrade();
        let weak = cx.weak_entity();
        let popover = Popover::new("context-popover")
            .anchor(Anchor::BottomRight)
            .open(self.context_open)
            .on_open_change(move |open, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.context_open = *open;
                    cx.notify();
                });
            })
            .trigger(
                Button::new("context-ring")
                    .quiet(cx)
                    .small()
                    .compact()
                    .child(
                        #[allow(clippy::cast_possible_truncation)]
                        ProgressCircle::new("context-progress")
                            .value(percent as f32)
                            .color(color)
                            .size_4(),
                    )
                    // Instant: the numbers are the point of hovering.
                    .accessibility_label(tooltip.clone())
                    .tooltip(tooltip)
                    .tooltip_show_delay(Duration::ZERO),
            )
            .content(move |_, _, cx| match session.upgrade() {
                Some(session) => context_panel::render(session.read(cx), cx),
                None => div().into_any_element(),
            });
        widgets::marks::mark("context-ring", popover)
    }
}

/// Builds the folder menu: recent working folders (instant, no disk access) and a fallback to
/// the system folder dialog, which macOS takes a noticeable moment to open.
/// The model menu scrolls when it has more models than this.
const LONG_MODEL_MENU: usize = 15;

const FOLDER_MENU_WIDTH: f32 = 440.;

/// The device menu: this computer, saved SSH hosts (with status dots) and "Add SSH connection…".
fn device_menu(
    composer: WeakEntity<Composer>,
    current: Option<HostId>,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    move |mut menu, _, cx| {
        let hosts = crate::hosts::hosts(cx);
        let entries: Vec<(
            Option<HostId>,
            String,
            Option<crate::hosts::HostStatus>,
            String,
        )> = std::iter::once((None, widgets::i18n::t("This computer"), None, String::new()))
            .chain(hosts.read(cx).hosts().iter().map(|host| {
                let status = hosts.read(cx).status(&host.id);
                (
                    Some(host.id.clone()),
                    host.label.clone(),
                    Some(status),
                    host.target.display(),
                )
            }))
            .collect();
        menu = menu
            .min_w(px(240.))
            .max_w(px(FOLDER_MENU_WIDTH))
            .label(widgets::i18n::t("Run on"));
        for (id, label, status, detail) in entries {
            let checked = id == current;
            let composer = composer.clone();
            menu = menu.item(
                PopupMenuItem::element(move |_, cx| {
                    let muted = cx.theme().muted_foreground;
                    h_flex()
                        .min_w_0()
                        .max_w(px(FOLDER_MENU_WIDTH - 64.))
                        .gap_2()
                        .child(crate::hosts::ui::status_dot(status.as_ref(), cx))
                        .child(
                            div()
                                .flex_none()
                                .max_w(px(180.))
                                .truncate()
                                .child(label.clone()),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(muted)
                                .child(detail.clone()),
                        )
                })
                .checked(checked)
                .on_click(move |_, _, cx| {
                    let id = id.clone();
                    let _ = composer.update(cx, |_, cx| cx.emit(ComposerEvent::ChooseHost(id)));
                }),
            );
        }
        let (add, manage) = (composer.clone(), composer.clone());
        menu.separator()
            .item(
                PopupMenuItem::new(widgets::i18n::t("Add SSH connection…"))
                    .icon(IconName::Plus)
                    .on_click(move |_, _, cx| {
                        let _ = add.update(cx, |_, cx| cx.emit(ComposerEvent::AddHost));
                    }),
            )
            .item(
                PopupMenuItem::new(widgets::i18n::t("Manage SSH connections…"))
                    .icon(IconName::Settings)
                    .on_click(move |_, _, cx| {
                        let _ = manage.update(cx, |_, cx| cx.emit(ComposerEvent::ManageHosts));
                    }),
            )
    }
}

/// `(folder name, shortened parent)` for a menu row; the home folder is just `~`.
pub(crate) fn folder_label(folder: &Path, home: Option<&Path>) -> (SharedString, SharedString) {
    let short = widgets::short_path(folder, home);
    match (folder.file_name(), folder.parent()) {
        _ if short == "~" => ("~".into(), SharedString::default()),
        (Some(name), Some(parent)) => (
            name.to_string_lossy().into_owned().into(),
            widgets::short_path(parent, home).into(),
        ),
        _ => (short.into(), SharedString::default()),
    }
}

/// Element id for a dropdown whose items depend on `key`. gpui-kit keeps a built menu per
/// trigger id and only rebuilds it after certain dismissals, so a stale menu could be shown
/// (e.g. the previous model's thinking levels); a content-derived id always gets a fresh one.
/// The effort slider's track: a line with a dot per level, filled up to `effort`.
fn effort_stops(effort: Effort, cx: &App) -> Div {
    const DOT: f32 = 8.;
    const LINE: f32 = 3.;
    let colors = palette(cx);
    let rest = cx.theme().muted_foreground.opacity(0.45);
    let line =
        |width: f32, color: Hsla| div().absolute().left_0().w(px(width)).h(px(LINE)).bg(color);
    let dots = Effort::ALL.map(|level| {
        div()
            .absolute()
            .left(px(EFFORT_STOP * effort_value(level) - DOT / 2.))
            .size(px(DOT))
            .rounded_full()
            .map(|dot| {
                if level <= effort {
                    dot.bg(colors.accent)
                } else {
                    // Hollow: the line does not show through.
                    dot.bg(colors.surface).border_1().border_color(rest)
                }
            })
    });
    h_flex()
        .absolute()
        .inset_0()
        .child(line(EFFORT_STOP * effort_value(Effort::Max), rest))
        .child(line(EFFORT_STOP * effort_value(effort), colors.accent))
        .children(dots)
}

#[allow(clippy::cast_precision_loss)] // One of four.
pub(super) fn effort_value(effort: Effort) -> f32 {
    Effort::ALL
        .iter()
        .position(|other| *other == effort)
        .unwrap_or_default() as f32
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // One of four.
pub(super) fn effort_at(value: f32) -> Effort {
    Effort::ALL
        .get(value.round() as usize)
        .copied()
        .unwrap_or_default()
}

fn web_mode_label(mode: WebMode) -> &'static str {
    match mode {
        WebMode::Off => "Off",
        WebMode::Search => "Search",
        WebMode::Deep => "Deep search",
    }
}

fn menu_id(name: &'static str, key: &impl std::hash::Hash) -> ElementId {
    use std::hash::BuildHasher as _;

    ElementId::NamedInteger(
        name.into(),
        std::hash::BuildHasherDefault::<std::collections::hash_map::DefaultHasher>::default()
            .hash_one(key),
    )
}

/// How much the folder gives way in a narrow toolbar, compared with the device's 1: it shrinks
/// as far as it can first.
const FOLDER_SHRINK: f32 = 1000.;

/// A toolbar button that gives way in a narrow column.
fn shrinking(name: &'static str, shrink: f32, button: impl IntoElement) -> Div {
    div()
        .debug_selector(|| name.into())
        .flex_shrink(shrink)
        .child(button)
}

fn folder_menu(
    composer: WeakEntity<Composer>,
    cwd: PathBuf,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    move |mut menu, _, cx| {
        let home = cx.global::<AppConfig>().home.clone();
        let recent = cx
            .try_global::<RecentFolders>()
            .map_or_default(|recent| recent.0.clone());
        let mut folders = vec![cwd.clone()];
        // Folders are checked when the menu opens (not at startup): checking a folder under
        // Desktop or Documents can make macOS ask for access.
        folders.extend(
            recent
                .into_iter()
                .filter(|folder| *folder != cwd && folder.is_dir())
                .take(crate::app::config::RECENT_FOLDERS),
        );
        menu = menu
            .min_w(px(260.))
            .max_w(px(FOLDER_MENU_WIDTH))
            .label(widgets::i18n::t("Working folder"));
        for folder in folders {
            let (name, parent) = folder_label(&folder, home.as_deref());
            let checked = folder == cwd;
            let composer = composer.clone();
            menu = menu.item(
                PopupMenuItem::element(move |_, cx| {
                    let muted = cx.theme().muted_foreground;
                    // Long paths are cut with an ellipsis instead of overflowing the menu.
                    h_flex()
                        .w_full()
                        .max_w(px(FOLDER_MENU_WIDTH - 64.))
                        .min_w_0()
                        .gap_2()
                        .child(Icon::new(IconName::Folder).small().text_color(muted))
                        .child(
                            div()
                                .flex_none()
                                .max_w(px(180.))
                                .truncate()
                                .child(name.clone()),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(muted)
                                .child(parent.clone()),
                        )
                })
                .checked(checked)
                .on_click(move |_, _, cx| {
                    let folder = folder.clone();
                    let _ = composer.update(cx, |this, cx| this.change_folder(folder, cx));
                }),
            );
        }
        let composer = composer.clone();
        menu.separator()
            .item(
                PopupMenuItem::new(widgets::i18n::t("Choose another folder…")).on_click(move |_, _, cx| {
                    let _ = composer.update(cx, |this, cx| this.pick_folder(cx));
                }),
            )
    }
}
