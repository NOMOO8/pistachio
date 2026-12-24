//! How the composer looks: the message box with its toolbar, the status line, and the prompts
//! waiting in pi's queue.

use super::dictation::dictation_modifiers_held;
use super::*;

impl Composer {
    fn render_status(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        // Deep search's status drives its toolbar button and the "Working…" line instead.
        let statuses = self
            .session
            .read(cx)
            .extension_status()
            .iter()
            .filter(|(key, _)| {
                ![
                    deepsearch::STATUS_KEY,
                    deepsearch::EFFORT_KEY,
                    deepsearch::PROGRESS_KEY,
                ]
                .contains(&key.as_str())
            })
            .map(|(_, text)| text.clone())
            .collect::<Vec<_>>();
        if statuses.is_empty() {
            return None;
        }
        let text = statuses.join("  ·  ");
        Some(
            div()
                .px_3()
                .pb_1()
                .truncate()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(text),
        )
    }

    fn render_queue(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let session = self.session.read(cx);
        let queue = session.transcript().queue();
        let widgets = session.widgets();
        let pending: Vec<(String, usize)> = session
            .pending_prompts()
            .map(|(text, images, _)| (text.to_owned(), images))
            .collect();
        if queue.is_empty() && widgets.is_empty() && pending.is_empty() {
            return None;
        }
        let muted = cx.theme().muted_foreground;
        // Typed but not handed to pi yet (it is starting, or busy with the last one); a local
        // model can take a while to load, so that is said.
        let waiting: SharedString = if session.starts_local_model() {
            widgets::i18n::tf(
                "↳ Starting {} on this computer:",
                &[&session
                    .model()
                    .map_or("the model", &pi_rpc::protocol::Model::display_name)],
            )
            .into()
        } else {
            widgets::i18n::t("↳ Waiting to send:").into()
        };
        let pending_lines = pending
            .into_iter()
            .enumerate()
            .map(|(index, (text, images))| {
                let text = waiting_line(&text, images);
                h_flex()
                    .gap_2()
                    .text_xs()
                    .child(div().flex_none().text_color(muted).child(waiting.clone()))
                    .child(div().flex_1().min_w_0().truncate().child(text))
                    .child(
                        Button::new(("cancel-pending", index))
                            .icon(IconName::Close)
                            .xsmall()
                            .ghost()
                            .tooltip(widgets::i18n::t("Cancel (back to the message box)"))
                            .accessibility_label("Cancel waiting message")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.session
                                    .update(cx, |session, cx| session.cancel_pending(index, cx));
                            })),
                    )
            });
        let lines = queue
            .steering
            .iter()
            .map(|text| ("Steering", text.clone()))
            .chain(
                queue
                    .follow_up
                    .iter()
                    .map(|text| ("Follow-up", text.clone())),
            )
            .map(move |(kind, text)| {
                h_flex()
                    .gap_2()
                    .text_xs()
                    .child(div().text_color(muted).child(format!("↳ {}:", widgets::i18n::t(&(kind)))))
                    .child(div().truncate().child(waiting_line(&text, 0)))
            });
        let widget_lines = widgets
            .values()
            .flatten()
            .cloned()
            .map(move |line| div().text_xs().text_color(muted).child(line));
        Some(
            v_flex()
                .px_3()
                .pt_2()
                .gap_0p5()
                .children(widget_lines)
                .children(pending_lines)
                .children(lines)
                .when(!queue.is_empty(), |this| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(widgets::i18n::t("alt+↑ to edit queued messages")),
                    )
                }),
        )
    }
}

impl Render for Composer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _timer = crate::app::perf::render("composer");
        self.check_model_light(cx);
        let colors = palette(cx);
        let queue = self.render_queue(cx);
        let suggestions = self.render_suggestions(cx);
        let mention = self.render_mention(cx);
        let status = self.render_status(cx);
        let has_attachments = !self.attachments.is_empty() || self.is_reading();
        v_flex()
            .key_context(COMPOSER_CONTEXT)
            .on_action(cx.listener(Self::send_follow_up))
            .on_action(cx.listener(Self::interrupt))
            .on_action(cx.listener(Self::dequeue))
            .on_action(cx.listener(Self::cycle_thinking))
            .on_action(cx.listener(Self::complete))
            .capture_key_down(cx.listener(Self::on_dictation_key_down))
            .on_key_up(cx.listener(|this, event: &KeyUpEvent, _, cx| {
                if event.keystroke.key == "space" {
                    this.on_dictation_release(cx);
                }
            }))
            .on_modifiers_changed(cx.listener(|this, event: &ModifiersChangedEvent, _, cx| {
                if !dictation_modifiers_held(event.modifiers) {
                    this.on_dictation_release(cx);
                }
            }))
            .capture_action(cx.listener(Self::on_move_up))
            .capture_action(cx.listener(Self::on_move_down))
            // The input binds Tab and Esc itself; with the `@` or `/` list open they act on it.
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                if this.complete_selected(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                if this.mention.take().is_some() {
                    cx.notify();
                    cx.stop_propagation();
                } else if this.close_suggestions(cx) {
                    cx.stop_propagation();
                }
            }))
            // Esc with the focus on one of the composer's buttons.
            .capture_action(cx.listener(|this, _: &Interrupt, _, cx| {
                if this.close_suggestions(cx) {
                    cx.stop_propagation();
                }
            }))
            // The input binds Esc to its own `Escape` action, so the `escape` → `Interrupt`
            // binding never matches while typing. What the input lets bubble up (it had no
            // selection or completion to dismiss) interrupts the agent.
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                this.interrupt(&Interrupt, window, cx);
            }))
            .w_full()
            .rounded_xl()
            .border_1()
            .border_color(cx.theme().input)
            .bg(colors.surface)
            .shadow_sm()
            .children(suggestions)
            .children(mention)
            .children(queue)
            .when(has_attachments, |this| {
                this.child(self.render_attachments(cx))
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.attach_paths(paths.paths().to_vec(), cx);
            }))
            .child(
                div()
                    .relative()
                    .px_3()
                    .pt_3()
                    .pb_1()
                    .child(
                        h_flex()
                            .w_full()
                            .items_start()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(match self.dictation.as_ref() {
                                        Some(dictation) => self.render_dictation(dictation, cx),
                                        None => {
                                            let weak = cx.weak_entity();
                                            Textarea::new(&self.input)
                                                .aria_label("Message")
                                                .appearance(false)
                                                .on_paste(move |item, _, cx| {
                                                    weak.update(cx, |this, cx| this.paste(item, cx))
                                                        .unwrap_or(false)
                                                })
                                                .into_any_element()
                                        }
                                    }),
                            )
                            .child(self.render_mic(cx)),
                    )
                    .children(widgets::marks::probe("composer-input")),
            )
            .child(self.render_toolbar(cx))
            .children(status)
    }
}

/// The composer text after restoring `restored` into a composer holding `draft`.
/// A message that waits to be sent, in one line.
pub(super) fn waiting_line(text: &str, images: usize) -> String {
    let prompt = prompt::split(text);
    let files = prompt.files.len();
    let with: Vec<_> = [(files, "file(s)"), (images, "image(s)")]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{n} {what}"))
        .collect();
    match (prompt.text, with.join(", ")) {
        (text, with) if with.is_empty() => text.to_owned(),
        ("", with) => format!("[{with}]"),
        (text, with) => format!("{text} [+{with}]"),
    }
}
