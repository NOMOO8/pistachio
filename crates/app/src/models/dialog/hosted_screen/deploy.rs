//! Deploying a new model on a device: the suggestions that fit it, choosing one, and the steps
//! of downloading and starting it.

use super::*;

impl ModelsDialog {
    /// Models are suggested where pi runs on this computer: they run here.
    pub(in crate::models::dialog) fn suggests_models(&self) -> bool {
        matches!(
            self.place.as_ref().map(|place| &place.pi),
            Some(PiPlace::Local { .. })
        )
    }

    /// Scans the hardware when asked, shows what it found, and then suggests models for it.
    pub(super) fn render_deploy(&self, models: &Models, cx: &mut Context<Self>) -> AnyElement {
        let place = models.place(cx);
        let here = matches!(models, Models::Here(_));
        // What the app scanned before shows only once asked for here.
        let asked = self.deploy != DeployStep::Start;
        let (scanning, facts) = match models.scan(cx) {
            Machine::Scanning { since, found } if asked => (Some((*since, *found)), None),
            Machine::Done { hardware, .. } if asked => (None, Some(hardware.facts())),
            Machine::NotYet | Machine::Scanning { .. } | Machine::Done { .. } => (None, None),
        };
        let accent = widgets::theme::palette(cx).accent_icon;
        let scan_button = div()
            .flex_none()
            .debug_selector(|| "scan-hardware".into())
            .relative()
            .children(widgets::marks::probe("scan-hardware"))
            .child(
                Button::new("scan-hardware")
                    .icon(Icon::new(IconName::Cpu).text_color(accent))
                    .label(match (facts.is_some(), here) {
                        (true, _) => widgets::i18n::t("Scan again"),
                        (false, true) => widgets::i18n::t("Scan local hardware"),
                        (false, false) => widgets::i18n::t("Scan its hardware"),
                    })
                    .when(facts.is_some(), |button| button.outline().xsmall())
                    .when(facts.is_none(), |button| button.form_other(cx))
                    .disabled(scanning.is_some())
                    .on_click(cx.listener({
                        let models = models.clone();
                        move |this, _, _, cx| this.scan_hardware(&models, cx)
                    })),
            );
        let error = models
            .error(cx)
            .map(|error| problem_notice(&error, models.error_log(cx)));
        let graphics = models.graphics_note(cx).map(|note| {
            if note.fixable {
                Notice::warning(note.title).icon(AppIcon::Gpu)
            } else {
                Notice::info(note.title).icon(AppIcon::Gpu)
            }
            .body(note.body)
        });
        let facts_found = facts.is_some();
        let hardware: AnyElement = match (scanning, facts) {
            (Some((since, found)), _) => crate::ui::hardware::render_scanning(since, found, cx),
            (None, None) => v_flex()
                .gap_3()
                .child(label(
                    if here {
                        widgets::i18n::t(
                            "Pistachio looks at this device's processor, memory, graphics and free \
                             disk to suggest models that run well here. Nothing leaves this device.",
                        )
                    } else {
                        widgets::i18n::tf(
                            "Pistachio looks at {}'s processor, memory, graphics and free \
                             disk over SSH to suggest models that run well there. The model you \
                             pick is downloaded and run on {}, and pi reaches it over your \
                             network.",
                            &[&place.as_str(), &place.as_str()],
                        )
                    },
                    cx,
                ))
                .child(h_flex().w_full().justify_center().child(scan_button))
                .children(error)
                .into_any_element(),
            (None, Some(facts)) => v_flex()
                .gap_1p5()
                .child(
                    h_flex()
                        .justify_between()
                        .child(label(widgets::i18n::tf("Found on {}", &[&place]), cx))
                        .child(scan_button),
                )
                .child(crate::ui::hardware::render_facts(&facts, cx))
                .children(graphics.map(|notice| div().pt_1().child(notice)))
                .into_any_element(),
        };
        let suggest = facts_found.then(|| -> AnyElement {
            if self.deploy == DeployStep::Suggestions {
                self.render_suggestions(models, &place, cx)
            } else {
                h_flex()
                    .w_full()
                    .justify_center()
                    .child(
                        div()
                            .debug_selector(|| "suggest-models".into())
                            .relative()
                            .children(widgets::marks::probe("suggest-models"))
                            .child(
                                Button::new("suggest-models")
                                    .form_other(cx)
                                    .icon(Icon::from(AppIcon::Sparkles).text_color(accent))
                                    .label(widgets::i18n::t("Suggest models"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.deploy = DeployStep::Suggestions;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .into_any_element()
            }
        });
        v_flex()
            .gap_4()
            .child(hardware)
            .children(suggest)
            .into_any_element()
    }

    /// Four models for this computer (tiny, fast, balanced, most capable), each with the engine
    /// that runs it best here and, where one is faster, a specialized engine.
    fn render_suggestions(
        &self,
        models: &Models,
        place: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let fewer = match models.scan(cx) {
            Machine::Done {
                hardware,
                suggestions,
                ..
            } => local_models::recommend::fewer_note(hardware, suggestions),
            Machine::NotYet | Machine::Scanning { .. } => None,
        };
        let (picks, busy, error) = {
            let picks: Vec<_> = match models.scan(cx) {
                Machine::NotYet | Machine::Scanning { .. } => Vec::new(),
                Machine::Done { suggestions, .. } => suggestions
                    .iter()
                    .map(|suggestion| {
                        let status = |choice: &Option<Choice>| {
                            choice.as_ref().map(|choice| models.status(choice, cx))
                        };
                        (
                            suggestion.clone(),
                            status(&suggestion.default),
                            status(&suggestion.specialized),
                        )
                    })
                    .collect(),
            };
            (picks, models.is_busy(cx), models.error(cx))
        };
        crate::app::online::refresh(cx);
        let body = if picks.is_empty() {
            label(
                widgets::i18n::tf(
                    "No model Pistachio knows runs well enough on {}.",
                    &[&place],
                ),
                cx,
            )
            .into_any_element()
        } else {
            v_flex()
                .gap_2()
                .children(picks.into_iter().map(|(suggestion, default, special)| {
                    self.render_suggestion(models, &suggestion, default, special, busy, cx)
                }))
                .into_any_element()
        };
        let log = models.error_log(cx);
        v_flex()
            .gap_1p5()
            .child(label(widgets::i18n::tf("Suggested for {}", &[&place]), cx))
            .children(fewer.map(|(title, text)| Notice::info(title).body(text)))
            .child(body)
            .children(error.map(|error| div().pt_1().child(problem_notice(&error, log))))
            .into_any_element()
    }

    fn render_suggestion(
        &self,
        models: &Models,
        suggestion: &Suggestion,
        default: Option<Status>,
        special: Option<Status>,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = cx.theme();
        let (border, muted) = (theme.border, theme.muted_foreground);
        let accent = widgets::theme::palette(cx).accent;
        let tier = suggestion.tier.label();
        let expanded = self.expanded.contains(&tier);
        let toggle = div()
            .w_full()
            .debug_selector(move || format!("expand:{tier}"))
            .relative()
            .children(widgets::marks::probe(format!("expand:{tier}")))
            .child(
                Button::new(SharedString::from(format!("expand:{tier}")))
                    .quiet(cx)
                    .w_full()
                    .h(px(24.))
                    .rounded_none()
                    .rounded_b_lg()
                    .border_t_1()
                    .border_color(border)
                    .icon(
                        Icon::new(if expanded {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronDown
                        })
                        .text_color(muted),
                    )
                    .accessibility_label(if expanded {
                        format!("Hide how {} runs", suggestion.model.name)
                    } else {
                        format!("Show how {} runs", suggestion.model.name)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(ix) = this.expanded.iter().position(|open| *open == tier) {
                            this.expanded.remove(ix);
                        } else {
                            this.expanded.push(tier);
                        }
                        cx.notify();
                    })),
            );
        let rows = [
            (suggestion.default.as_ref(), default, false),
            (suggestion.specialized.as_ref(), special, true),
        ];
        // The way it runs by default (else the specialized one) is downloaded and run from the
        // top of the card, also while it is closed.
        let main = rows
            .iter()
            .position(|(choice, status, _)| choice.is_some() && status.is_some());
        let main_action = main.and_then(|ix| {
            let (choice, status, specialized) = &rows[ix];
            let role = if *specialized {
                "specialized"
            } else {
                "default"
            };
            let id = format!("local-{tier}-{role}");
            let installing = matches!(status, Some(Status::Installing(_)));
            let action = self.choice_action(models, &id, (*choice)?, status.clone()?, busy, cx);
            Some(
                h_flex().w_full().justify_center().child(
                    div()
                        .when(installing, |this| this.w_full())
                        .debug_selector(move || id)
                        .child(action),
                ),
            )
        });
        let details = v_flex()
            .gap_1p5()
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(suggestion.model.why.clone()),
            )
            .children(rows.into_iter().enumerate().filter_map(
                |(ix, (choice, status, specialized))| {
                    Some(self.render_choice(
                        models,
                        tier,
                        choice?,
                        status?,
                        specialized,
                        Some(ix) != main,
                        busy,
                        cx,
                    ))
                },
            ));
        v_flex()
            .debug_selector(move || format!("suggestion:{tier}"))
            .w_full()
            .rounded_lg()
            .border_1()
            .border_color(border)
            .child(
                v_flex()
                    .w_full()
                    .gap_2()
                    .px_3()
                    .pt_2()
                    .pb_2()
                    .child(
                        h_flex()
                            .w_full()
                            .justify_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(accent)
                                    .child(tier),
                            )
                            .child(div().text_sm().child(suggestion.model.name.clone()))
                            .child(
                                div()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(suggestion.model.params.clone()),
                            ),
                    )
                    .children(main_action)
                    .when(expanded, |this| this.child(details)),
            )
            .child(toggle)
    }

    /// A way to run a suggested model: the engine, the checkpoint, the memory it takes and its
    /// speed here, and what to do with it.
    #[allow(clippy::too_many_arguments, clippy::cast_precision_loss)]
    fn render_choice(
        &self,
        models: &Models,
        tier: &'static str,
        choice: &Choice,
        status: Status,
        specialized: bool,
        with_action: bool,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let muted = cx.theme().muted_foreground;
        let role = if specialized {
            "specialized"
        } else {
            "default"
        };
        let id = format!("local-{tier}-{role}");
        let speed = if choice.measured.is_some() {
            "measured"
        } else {
            "estimated"
        };
        let mut notes = Vec::new();
        if choice.streams {
            notes.push(widgets::i18n::t(
                "Reads the model from the disk as it goes",
            ));
        }
        if choice.moe_cache.is_some() {
            notes.push(widgets::i18n::t(
                "Its experts stay in the system's memory; the card keeps the ones in use",
            ));
        } else if choice.offloaded > 0 {
            notes.push(widgets::i18n::t(
                "Part of it stays in the system's memory, which is slower",
            ));
        }
        if choice.first_reply() >= 30. {
            notes.push(widgets::i18n::tf(
                "Takes about {} to read an agent's first message; later ones are quicker",
                &[&duration(choice.first_reply()).as_str()],
            ));
        }
        if specialized {
            notes.push(if choice.missing_tools.is_empty() {
                widgets::i18n::t("Faster engine, built on this computer")
            } else {
                widgets::i18n::tf(
                    "Faster engine, built on this computer; needs {}",
                    &[&choice.missing_tools.join(" and ").as_str()],
                )
            });
        }
        let engine = match choice.engine.home_page() {
            Some(url) => web_link(format!("{id}-engine"), choice.engine.name.clone(), url, cx)
                .into_any_element(),
            None => FadingText::new(choice.engine.name.clone()).into_any_element(),
        };
        let checkpoint = web_link(
            format!("{id}-checkpoint"),
            choice.build.repo.clone(),
            choice.build.page(),
            cx,
        )
        .debug_selector({
            let id = id.clone();
            move || format!("{id}-checkpoint")
        })
        .into_any_element();
        let quant = format!("{} {}", choice.build.quant, choice.build.format_label());
        let gb = |bytes: u64| bytes as f64 / 1e9;
        let memory = match choice.accel {
            _ if choice.offloaded > 0 => format!(
                "~{:.1} GB on the graphics card, ~{:.1} GB of RAM",
                gb(choice.memory.saturating_sub(choice.offloaded)),
                gb(choice.offloaded)
            ),
            Accel::Cuda | Accel::Vulkan => {
                format!("~{:.1} GB of graphics memory", gb(choice.memory))
            }
            Accel::Metal | Accel::Cpu => format!("~{:.1} GB of RAM", gb(choice.memory)),
        };
        let tps = format!("~{:.0} tokens/s ({speed})", choice.tps);
        let tokens = |n: u64| format!("{}K", n / 1024);
        let context = if choice.context < choice.model.context {
            format!(
                "{} tokens (the model takes up to {})",
                tokens(choice.context),
                tokens(choice.model.context)
            )
        } else {
            format!("{} tokens", tokens(choice.context))
        };
        let images = if choice.model.vision {
            widgets::i18n::t("Yes")
        } else {
            widgets::i18n::t("No, text only")
        };
        let mut levels = local_models::thinking::levels(choice.model, choice.engine);
        if local_models::thinking::off_thinks(choice.model)
            && let Some(off) = levels.iter_mut().find(|level| **level == "off")
        {
            // As the thinking picker calls it.
            *off = "lowest";
        }
        let thinking = match choice.model.reasoning {
            Some(true) if levels.is_empty() => {
                widgets::i18n::tf("Not with {}", &[&choice.engine.name.as_str()])
            }
            Some(true) if levels == ["off", "high"] => widgets::i18n::t("Yes · on or off"),
            Some(true) => widgets::i18n::tf("Yes · {}", &[&levels.join(",  ").as_str()]),
            Some(false) => widgets::i18n::t("No"),
            None => widgets::i18n::t("Unknown"),
        };
        let fact = |icon: Icon, name: &'static str, value: AnyElement| {
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .child(icon.small().text_color(muted))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_xs().text_color(muted).child(name))
                        .child(div().text_xs().min_w_0().truncate().child(value)),
                )
        };
        let text = |value: String| FadingText::new(value).into_any_element();
        h_flex()
            .w_full()
            .gap_3()
            .pt_1p5()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(fact(AppIcon::Server.into(), "Inference engine", engine))
                            .child(fact(AppIcon::Package.into(), "Quantization", text(quant))),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(fact(AppIcon::MemoryStick.into(), "Memory", text(memory)))
                            .child(fact(AppIcon::Gauge.into(), "Speed here", text(tps))),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(fact(AppIcon::ScrollText.into(), "Context", text(context)))
                            .child(fact(AppIcon::Image.into(), "Image input", text(images))),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(fact(AppIcon::Brain.into(), "Thinking", text(thinking)))
                            .child(fact(AppIcon::Link.into(), "Checkpoint", checkpoint)),
                    )
                    .children((!notes.is_empty()).then(|| label(notes.join(" · "), cx))),
            )
            .when(with_action, |this| {
                let installing = matches!(status, Status::Installing(_));
                let action = self.choice_action(models, &id, choice, status, busy, cx);
                this.child(
                    div()
                        .flex_none()
                        .when(installing, |this| this.w(px(220.)))
                        .debug_selector(move || id)
                        .child(action),
                )
            })
    }

    /// What can be done with `choice` as it stands: download and run it, run it, connect to it.
    #[allow(clippy::too_many_arguments)]
    fn choice_action(
        &self,
        models: &Models,
        id: &str,
        choice: &Choice,
        status: Status,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = id.to_owned();
        match status {
            Status::Missing(size) => {
                let (models, choice) = (models.clone(), choice.clone());
                let name = choice.model.name.clone();
                let button = if size > 0 {
                    download_and_run_button(id.clone(), &name, size, cx)
                } else {
                    Button::new(SharedString::from(id.clone()))
                        .label(widgets::i18n::t("Set up"))
                        .outline()
                        .xsmall()
                };
                button
                    .disabled(busy)
                    .on_click(move |_, window, cx| {
                        models.ask_and_set_up(&choice, window, cx);
                    })
                    .into_any_element()
            }
            Status::Installing(progress) => {
                let models = models.clone();
                let (stage, done, total) = match &progress {
                    None => (widgets::i18n::t("Starting the download…"), 0, 0),
                    Some(progress) => (progress.stage.label(), progress.done, progress.total),
                };
                crate::ui::download::transfer(
                    &format!("local-{id}"),
                    stage,
                    done,
                    total,
                    Some(Rc::new(move |_, cx| {
                        models.cancel(cx);
                    })),
                    cx,
                )
                .into_any_element()
            }
            Status::Installed => {
                let (models, choice) = (models.clone(), choice.clone());
                Button::new(SharedString::from(id.clone()))
                    .label(widgets::i18n::t("Run"))
                    .outline()
                    .xsmall()
                    .on_click(move |_, _, cx| models.run(&choice, cx))
                    .into_any_element()
            }
            Status::Starting => label(widgets::i18n::t("Starting…"), cx).into_any_element(),
            Status::Running => {
                let url = models.url(choice, cx).unwrap_or_default();
                let here = matches!(models, Models::Here(_));
                Button::new(SharedString::from(id.clone()))
                    .label(widgets::i18n::t("Connect"))
                    .outline()
                    .xsmall()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if here {
                            this.back_to = Back::Hosted;
                            this.open_new_server(vec![url.clone()], window, cx);
                        } else {
                            this.connect_deployed(url.clone(), window, cx);
                        }
                    }))
                    .into_any_element()
            }
        }
    }
}

/// `72` → "about a minute", for how long something takes.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn duration(seconds: f64) -> String {
    if seconds < 50. {
        widgets::i18n::tf(
            "{} seconds",
            &[&((seconds / 10.).round() as u64 * 10).to_string().as_str()],
        )
    } else if seconds < 90. {
        widgets::i18n::t("a minute")
    } else {
        widgets::i18n::tf(
            "{} minutes",
            &[&((seconds / 60.).round() as u64).to_string().as_str()],
        )
    }
}

/// `error` (`what failed: why`) as a notice: what failed as its title, why below it, and a
/// button that copies the engine's `log` when there is one.
fn problem_notice(error: &str, log: Option<String>) -> Notice {
    let (title, why) = match error.split_once(": ") {
        Some((title, why)) if !why.trim().is_empty() => (title, Some(why.trim())),
        _ => (error, None),
    };
    let notice = Notice::error(title.to_owned()).when_some(why, |notice, why| {
        let mut chars = why.chars();
        let why: String = chars
            .next()
            .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect());
        notice.body(if why.ends_with('.') {
            why
        } else {
            format!("{why}.")
        })
    });
    match log {
        Some(log) => notice.action(
            Button::new("copy-engine-log")
                .small()
                .outline()
                .icon(IconName::Copy)
                .label(widgets::i18n::t("Copy engine log"))
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(log.clone()));
                }),
        ),
        None => notice,
    }
}
