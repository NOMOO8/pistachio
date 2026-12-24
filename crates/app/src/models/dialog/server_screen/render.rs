//! How a model server's screen looks: its state, models, options and the fields of each model.

use super::*;

impl ModelsDialog {
    pub(in crate::models::dialog) fn render_server(
        &self,
        screen: &ServerScreen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let status = render_state(screen, cx);
        let deploy = screen
            .device
            .clone()
            .filter(|device| device.host.is_some())
            .map(|device| {
                let accent = widgets::theme::palette(cx).accent_icon;
                div().debug_selector(|| "deploy-on-device".into()).child(
                    Button::new("deploy-on-device")
                        .quiet(cx)
                        .small()
                        .icon(Icon::from(AppIcon::Download).text_color(accent))
                        .label(widgets::i18n::t("Deploy new model"))
                        .tooltip(widgets::i18n::tf(
                            "Suggests models for {} and runs one there",
                            &[&device.label.as_str()],
                        ))
                        .disabled(self.saving)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_device(device.clone(), true, window, cx);
                        })),
                )
            });
        let needs_key = matches!(screen.state, State::NeedsKey { .. });
        let problem = match &screen.state {
            State::NeedsKey { refused: false } => {
                Some(widgets::i18n::t("This server wants an API key.").into())
            }
            State::NeedsKey { refused: true } => {
                Some(widgets::i18n::t("The server did not accept this key.").into())
            }
            State::NoList(message) => Some(SharedString::from(format!(
                "It does not say which models it has. {message} If they are there all the same, \
                 add them by their ID."
            ))),
            // On a device that answers, each model's light tells which of its servers runs.
            State::Offline(_) if screen.on_host() => None,
            State::Offline(message) => Some(message.clone()),
            State::NoAddress | State::Connecting | State::Online | State::Elsewhere => None,
        };
        let problem = match &screen.reach {
            Some(Err(error)) => Some(error.clone()),
            _ => problem,
        };
        let warning = widgets::theme::palette(cx).warning;
        let muted = cx.theme().muted_foreground;
        let can_retry = matches!(screen.state, State::Offline(_) | State::NoList(_));
        let problem = problem.map(|problem| {
            h_flex()
                .gap_2()
                .items_start()
                .text_xs()
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .small()
                        .text_color(warning),
                )
                .child(div().flex_1().min_w_0().child(problem))
                .when(can_retry, |this| {
                    this.child(
                        div().debug_selector(|| "retry".into()).child(
                            Button::new("retry")
                                .quiet(cx)
                                .xsmall()
                                .icon(IconName::RefreshCw)
                                .label(widgets::i18n::t("Try again"))
                                .on_click(cx.listener(|this, _, _, cx| this.connect_again(cx))),
                        ),
                    )
                })
        });
        let (added, removed) = screen.changes();
        let any = screen.rows.iter().any(|row| row.ticked);
        let action = if self.checking_thinking {
            widgets::i18n::t("Checking thinking…")
        } else if self.saving {
            widgets::i18n::t("Saving…")
        } else if screen.existing.is_some() && (added == 0 || removed > 0) {
            widgets::i18n::t("Save")
        } else if added == 0 {
            widgets::i18n::t("Add models")
        } else {
            widgets::i18n::tf("Add {}", &[&count(added,  "model").as_str()])
        };
        let running = screen.rows.iter().any(|row| row.trial == Trial::Running);
        let can_try = any && !matches!(screen.state, State::NoAddress | State::Connecting);
        v_flex()
            .gap_3()
            .child(Self::render_top(screen.title(cx), Some(status), cx))
            .children(problem)
            .when(needs_key, |this| {
                this.child(
                    h_flex()
                        .gap_2()
                        .child(Input::new(&screen.key).mask_toggle().aria_label("API key"))
                        .when_some(screen.service, |this, service| {
                            let url = service.keys_url;
                            this.child(
                                div().flex_none().child(
                                    Button::new("get-key")
                                        .quiet(cx)
                                        .icon(IconName::ExternalLink)
                                        .label(widgets::i18n::t("Get a key"))
                                        .tooltip(url)
                                        .on_click(move |_, _, cx| cx.open_url(url)),
                                ),
                            )
                        })
                        .child(
                            div().flex_none().debug_selector(|| "use-key".into()).child(
                                Button::new("use-key")
                                    .label(widgets::i18n::t("Connect"))
                                    .on_click(cx.listener(|this, _, _, cx| this.connect_again(cx))),
                            ),
                        ),
                )
            })
            .child(self.render_models(screen, cx))
            .when(screen.options, |this| {
                this.child(self.render_options(screen, !needs_key, cx))
            })
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        div().debug_selector(|| "connection-options".into()).child(
                            Button::new("connection-options")
                                .quiet(cx)
                                .small()
                                .icon(
                                    Icon::new(if screen.options {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronRight
                                    })
                                    .text_color(muted),
                                )
                                .label(widgets::i18n::t("Connection"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Screen::Server(screen) = &mut this.screen {
                                        screen.options = !screen.options;
                                        screen.removing = false;
                                        cx.notify();
                                    }
                                })),
                        ),
                    )
                    .children(deploy)
                    .child(
                        bottom(screen.error.as_ref(), cx)
                            .when(can_try, |this| {
                                this.child(
                                    div().debug_selector(|| "try-models".into()).child(
                                        Button::new("try-models")
                                            .label(if running {
                                                widgets::i18n::t("Testing…")
                                            } else {
                                                widgets::i18n::t("Test")
                                            })
                                            .disabled(running)
                                            .tooltip(widgets::i18n::t(
                                                "Has the ticked models answer a short message",
                                            ))
                                            .on_click(
                                                cx.listener(|this, _, _, cx| this.try_models(cx)),
                                            ),
                                    ),
                                )
                            })
                            .child(
                                div().debug_selector(|| "save-server".into()).child(
                                    Button::new("save-server")
                                        .primary()
                                        .label(action)
                                        .disabled(
                                            self.saving || (screen.existing.is_none() && !any),
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.save_server(cx)),
                                        ),
                                ),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_models(&self, screen: &ServerScreen, cx: &mut Context<Self>) -> Div {
        let search = text(&screen.search, cx);
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let matching: Vec<usize> = (0..screen.rows.len())
            .filter(|ix| screen.rows[*ix].matches(&search))
            .collect();
        let more = matching.len().saturating_sub(MOST_ROWS);
        let limited = lists_none_for_key(
            &screen.state,
            &screen.rows,
            &text(&screen.key, cx),
            &text(&screen.base_url, cx),
        );
        let none = match screen.state {
            State::Connecting => widgets::i18n::t("Asking the server for its models…"),
            _ if !search.is_empty() => widgets::i18n::t("No model has that in its name."),
            _ if limited => widgets::i18n::t(&(LIMITED_KEY)),
            State::Online => widgets::i18n::t("The server has no models yet."),
            _ => widgets::i18n::t("No models yet."),
        };
        let note = match screen.kind {
            _ if limited && !matching.is_empty() => Some(widgets::i18n::t(&(LIMITED_KEY))),
            Kind::Ollama => Some(widgets::i18n::t(
                "Ollama may use less: the context length in its own settings decides.",
            )),
            _ => None,
        };
        v_flex()
            .gap_2()
            .when(screen.rows.len() > 8, |this| {
                this.child(
                    Input::new(&screen.search)
                        .small()
                        .prefix(Icon::new(IconName::Search).small().text_color(muted))
                        .cleanable(true)
                        .aria_label("Search models"),
                )
            })
            .child(
                div()
                    .id("server-models")
                    .max_h(px(if screen.options { 200. } else { 290. }))
                    .overflow_y_scroll()
                    .border_1()
                    .border_color(border)
                    .rounded_md()
                    .when(matching.is_empty(), |this| {
                        this.child(div().p_3().child(label(none, cx)))
                    })
                    .children(
                        matching
                            .iter()
                            .take(MOST_ROWS)
                            .enumerate()
                            .map(|(nth, ix)| {
                                div()
                                    .when(nth > 0, |this| this.border_t_1().border_color(border))
                                    .child(render_row(*ix, screen, cx))
                            }),
                    )
                    .when(more > 0, |this| {
                        this.child(
                            div()
                                .p_3()
                                .child(label(
                                    widgets::i18n::tf(
                                        "{} more. Search to find them.",
                                        &[&more.to_string().as_str()],
                                    ),
                                    cx,
                                )),
                        )
                    }),
            )
            .children(note.map(|note| label(note, cx)))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Input::new(&screen.by_id)
                            .small()
                            .aria_label("Add a model by its ID"),
                    )
                    .child(
                        div()
                            .flex_none()
                            .debug_selector(|| "add-by-id".into())
                            .child(
                                Button::new("add-by-id")
                                    .small()
                                    .label(widgets::i18n::t("Add by ID"))
                                    .tooltip(widgets::i18n::t(
                                        "For a model that is not in the list",
                                    ))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.add_by_id(window, cx);
                                    })),
                            ),
                    ),
            )
    }

    /// How pi connects to the server.
    fn render_options(&self, screen: &ServerScreen, with_key: bool, cx: &mut Context<Self>) -> Div {
        let weak = cx.weak_entity();
        let current = screen.api.clone();
        let api_label = pi_config::APIS
            .iter()
            .find(|(api, _)| *api == screen.api)
            .map_or_else(
                || {
                    if screen.api.is_empty() {
                        widgets::i18n::t("pi's own")
                    } else {
                        screen.api.clone()
                    }
                },
                |(_, name)| (*name).to_owned(),
            );
        let api = Button::new("api-choice")
            .label(api_label)
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                pi_config::APIS.iter().fold(menu, |menu, (api, name)| {
                    let weak = weak.clone();
                    menu.item(
                        described_item(format!("api:{api}"), *name, *api)
                            .checked(*api == current)
                            .on_click(move |_, _, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    if let Screen::Server(screen) = &mut this.screen {
                                        (*api).clone_into(&mut screen.api);
                                        cx.notify();
                                    }
                                });
                            }),
                    )
                })
            });
        let id = match &screen.existing {
            // pi's sessions know it by its ID.
            Some(existing) => v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(label("ID", cx))
                .child(
                    h_flex()
                        .h(px(32.))
                        .text_sm()
                        .child(FadingText::new(existing.id.clone())),
                ),
            None => field("ID", &screen.id, cx),
        };
        let remove = screen.existing.as_ref().map(|existing| {
            let models = existing.models.len();
            h_flex()
                .gap_2()
                .when(screen.removing, |this| {
                    this.child(div().text_xs().child(widgets::i18n::tf(
                        "Remove {} and {} from pi?",
                        &[&existing.label(), &count(models,  "model").as_str()],
                    )))
                })
                .child(
                    div().debug_selector(|| "remove-server".into()).child(
                        Button::new("remove-server")
                            .form_danger(cx)
                            .label(if screen.removing {
                                widgets::i18n::t("Remove")
                            } else {
                                widgets::i18n::t("Remove connection…")
                            })
                            .disabled(self.saving)
                            .on_click(cx.listener(|this, _, _, cx| this.remove_server(cx))),
                    ),
                )
                .when(screen.removing, |this| {
                    this.child(
                        Button::new("keep-server")
                            .form_other(cx)
                            .label(widgets::i18n::t("Keep"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Screen::Server(screen) = &mut this.screen {
                                    screen.removing = false;
                                    cx.notify();
                                }
                            })),
                    )
                })
        });
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .items_end()
                    .child(field("Address", &screen.base_url, cx))
                    .child(
                        v_flex()
                            .flex_none()
                            .gap_1()
                            .child(label("API", cx))
                            .child(api),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(field("Name", &screen.name, cx))
                    .child(id),
            )
            .when(with_key, |this| {
                this.child(
                    v_flex()
                        .gap_1()
                        .child(label(widgets::i18n::t("API key"), cx))
                        .child(Input::new(&screen.key).mask_toggle().aria_label("API key")),
                )
            })
            .children(remove)
    }
}

/// How the connection is, for the top of the screen.
fn render_state(screen: &ServerScreen, cx: &App) -> AnyElement {
    let palette = widgets::theme::palette(cx);
    let muted = cx.theme().muted_foreground;
    let device = screen
        .device
        .as_ref()
        .filter(|device| device.host.is_some());
    let (color, text): (Hsla, SharedString) = match (&screen.reach, &screen.state) {
        // A device one deploys on is as its SSH connection is; each model has its own light.
        (None, _) if device.is_some() => (muted, widgets::i18n::t("Checking the device…").into()),
        (Some(Ok(())), _) => (palette.success, widgets::i18n::t("Device online").into()),
        (Some(Err(_)), _) => (palette.error, widgets::i18n::t("Device offline").into()),
        (None, state) => match state {
            State::NoAddress => return div().into_any_element(),
            State::Connecting => (muted, widgets::i18n::t("Connecting…").into()),
            State::Online => (
                palette.success,
                match screen.kind.label() {
                    Some(kind) => widgets::i18n::tf("Connected · {}", &[&kind]).into(),
                    None => widgets::i18n::t("Connected").into(),
                },
            ),
            State::Elsewhere => (palette.success, widgets::i18n::t("Connected").into()),
            State::NeedsKey { .. } => (palette.warning, widgets::i18n::t("Needs a key").into()),
            State::NoList(_) => (palette.warning, widgets::i18n::t("Answers").into()),
            State::Offline(_) => (palette.error, widgets::i18n::t("Offline").into()),
        },
    };
    h_flex()
        .flex_none()
        .gap_1p5()
        .text_xs()
        .text_color(muted)
        .child(light(color))
        .child(text)
        .into_any_element()
}

fn render_row(ix: usize, screen: &ServerScreen, cx: &mut Context<ModelsDialog>) -> Div {
    let row = &screen.rows[ix];
    let palette = widgets::theme::palette(cx);
    let muted = cx.theme().muted_foreground;
    let mut facts: Vec<String> = Vec::new();
    if !row.spec.name.is_empty() {
        facts.push(row.spec.id.clone());
    }
    if let Some(context) = row.spec.context_window {
        facts.push(widgets::i18n::tf("{} context", &[&grouped(context).as_str()]));
    }
    if row.not_chat {
        facts.push(widgets::i18n::t("not for conversations"));
    }
    if let Some(url) = &row.base_url {
        facts.push(server::short_address(url).to_owned());
    } else if row.saved && !row.offered && matches!(screen.state, State::Online) {
        facts.push(widgets::i18n::t("the server does not list it"));
    }
    let badge = |text: &'static str| {
        div()
            .flex_none()
            .px_1p5()
            .rounded_sm()
            .bg(cx.theme().muted)
            .text_xs()
            .text_color(muted)
            .child(text)
    };
    let change = if row.ticked == row.saved {
        None
    } else if row.ticked {
        Some((widgets::i18n::t("New"), palette.success))
    } else {
        Some((widgets::i18n::t("Will be removed"), palette.error))
    };
    let trial = match &row.trial {
        Trial::None => None,
        Trial::Running => Some((
            muted,
            SharedString::from(widgets::i18n::t("Waiting for an answer…")),
        )),
        Trial::Worked(time) => Some((
            palette.success,
            format!("Works: it answered in {:.1} s", time.as_secs_f32()).into(),
        )),
        Trial::Failed(error) => Some((palette.error, error.clone())),
    };
    let id = row.spec.id.clone();
    let ticked = row.ticked;
    // Deployed on the device by Pistachio, so it can be deleted there.
    let delete = screen
        .deployed
        .as_ref()
        .filter(|_| row.saved)
        .and_then(|(models, _)| {
            let models = models.read(cx);
            models
                .deployed_at(&screen.url_of(row, cx))
                .then(|| models.label().to_owned())
        })
        .map(|place| {
            let deleting = screen
                .deleting
                .as_ref()
                .filter(|(model, _)| *model == row.spec.id)
                .map(|(_, busy)| *busy);
            (place, deleting)
        });
    let server_light = screen.lights(cx).then(|| {
        let (color, tip) = match screen.answering.get(&screen.url_of(row, cx)) {
            Some(true) => (palette.success, widgets::i18n::t("Its server answers")),
            Some(false) => (
                palette.error,
                widgets::i18n::t("Its server does not answer"),
            ),
            None => (muted, widgets::i18n::t("Asking its server…")),
        };
        div()
            .id(("model-light", ix))
            .flex_none()
            .debug_selector(move || format!("light:{ix}"))
            .child(light(color))
            .tooltip(move |window, cx| component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
    });
    let title = h_flex()
        .id(("model-row", ix))
        .flex_1()
        .min_w_0()
        .gap_2()
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.set_row(ix, |row| row.ticked = !ticked, cx);
        }))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_sm()
                        .when(row.not_chat, |this| this.text_color(muted))
                        .child(FadingText::new(row.label().to_owned())),
                )
                .when(!facts.is_empty(), |this| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(FadingText::new(facts.join(" · "))),
                    )
                })
                .children(trial.map(|(color, text)| div().text_xs().text_color(color).child(text))),
        )
        .children(
            change.map(|(text, color)| div().flex_none().text_xs().text_color(color).child(text)),
        )
        .when(row.spec.reasoning, |this| this.child(badge("Thinking")))
        .when(row.spec.images, |this| this.child(badge("Pictures")));
    v_flex()
        .child(
            h_flex()
                .px_2p5()
                .py_1p5()
                .gap_2p5()
                .child(
                    div().debug_selector(|| format!("tick:{id}")).child(
                        Checkbox::new(SharedString::from(format!("tick:{id}")))
                            .checked(ticked)
                            .accessibility_label(id.clone())
                            .on_click(cx.listener(move |this, ticked: &bool, _, cx| {
                                let ticked = *ticked;
                                this.set_row(ix, |row| row.ticked = ticked, cx);
                            })),
                    ),
                )
                .children(server_light)
                .child(title)
                .child(
                    div()
                        .flex_none()
                        .debug_selector(|| format!("details:{id}"))
                        .child(
                            Button::new(SharedString::from(format!("details:{id}")))
                                .quiet(cx)
                                .xsmall()
                                .icon(
                                    Icon::new(if row.open {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronRight
                                    })
                                    .text_color(muted),
                                )
                                .accessibility_label(format!("Details of {id}"))
                                .tooltip(widgets::i18n::t(
                                    "Name, context and what it can do",
                                ))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.toggle_open(ix, window, cx);
                                })),
                        ),
                ),
        )
        .children(
            row.fields
                .as_ref()
                .filter(|_| row.open)
                .map(|fields| render_fields(ix, row, fields, delete, cx)),
        )
}

/// Deleting a model deployed on `place`: `deleting` is `Some` once asked, `Some(true)` while it
/// is being deleted.
fn render_delete(
    ix: usize,
    place: &str,
    deleting: Option<bool>,
    cx: &mut Context<ModelsDialog>,
) -> Div {
    let (asked, busy) = (deleting.is_some(), deleting == Some(true));
    let action: SharedString = if busy {
        widgets::i18n::t("Deleting…").into()
    } else if asked {
        widgets::i18n::t("Delete").into()
    } else {
        widgets::i18n::tf("Delete from {}…", &[&place]).into()
    };
    h_flex()
        .w_full()
        .pt_1()
        .gap_2()
        .justify_center()
        .when(asked, |this| {
            this.child(div().min_w_0().text_xs().child(widgets::i18n::tf(
                "Stop it, delete its files on {} and remove it here?",
                &[&place],
            )))
        })
        .child(
            div()
                .debug_selector(move || format!("delete-deployed:{ix}"))
                .child(
                    Button::new(("delete-deployed", ix))
                        .form_danger(cx)
                        .label(action)
                        .disabled(busy)
                        .tooltip(widgets::i18n::tf(
                            "Stops it and deletes its model and engine on {}",
                            &[&place],
                        ))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.delete_deployed(ix, window, cx);
                        })),
                ),
        )
        .when(asked && !busy, |this| {
            this.child(
                Button::new(("keep-deployed", ix))
                    .form_other(cx)
                    .label(widgets::i18n::t("Keep"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Screen::Server(screen) = &mut this.screen {
                            screen.deleting = None;
                            cx.notify();
                        }
                    })),
            )
        })
}

fn render_fields(
    ix: usize,
    row: &Row,
    fields: &Fields,
    delete: Option<(String, Option<bool>)>,
    cx: &mut Context<ModelsDialog>,
) -> Div {
    let palette = widgets::theme::palette(cx);
    let size = tokens(&fields.context_window, "", cx)
        .ok()
        .flatten()
        .and_then(ContextSize::of)
        .map(|size| {
            let color = match size {
                ContextSize::TooSmall => palette.error,
                ContextSize::Small => palette.warning,
            };
            (size, color)
        });
    let context = Input::new(&fields.context_window).aria_label("Context, in tokens");
    v_flex()
        .pl_9()
        .pr_2p5()
        .pb_2p5()
        .gap_2()
        .child(field("Name in the model menu", &fields.name, cx))
        .child(
            h_flex()
                .gap_2()
                .child(labeled(
                    "Context, in tokens",
                    match size {
                        Some((_, color)) => context.border_color(color),
                        None => context,
                    },
                    cx,
                ))
                .child(field("Longest answer, in tokens", &fields.max_tokens, cx)),
        )
        .when_some(size, |this, (size, color)| {
            this.child(
                h_flex()
                    .gap_1()
                    .items_start()
                    .text_xs()
                    .text_color(color)
                    .child(Icon::new(IconName::TriangleAlert).small().text_color(color))
                    .child(div().flex_1().min_w_0().child(size.message())),
            )
        })
        .child(
            h_flex()
                .gap_4()
                .child(
                    Checkbox::new(("thinks", ix))
                        .small()
                        .checked(row.spec.reasoning)
                        .label(widgets::i18n::t("Thinks before it answers"))
                        .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                            let checked = *checked;
                            this.set_row(ix, |row| row.spec.reasoning = checked, cx);
                        })),
                )
                .child(
                    Checkbox::new(("pictures", ix))
                        .small()
                        .checked(row.spec.images)
                        .label(widgets::i18n::t("Sees pictures"))
                        .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                            let checked = *checked;
                            this.set_row(ix, |row| row.spec.images = checked, cx);
                        })),
                ),
        )
        .when_some(delete, |this, (place, deleting)| {
            this.child(render_delete(ix, &place, deleting, cx))
        })
}
