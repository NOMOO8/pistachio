//! Dictation: the microphone button, the shortcut, and what was heard.

use super::*;

impl Composer {
    /// The microphone button: starts or stops dictation; the first time, offers to
    /// download a model.
    pub fn toggle_dictation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.speech.read(cx).status().is_active() || self.dictation_ready(window, cx) {
            self.speech.update(cx, |speech, cx| speech.toggle(cx));
        }
    }

    /// Whether a speech model is installed. If not, says why dictation cannot start: the
    /// download in progress, or the dialog that offers one (the button and the shortcut
    /// behave the same).
    pub(super) fn dictation_ready(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if crate::stt::session_config(cx).is_some() {
            return true;
        }
        if let Some(download) = crate::stt::models::models(cx).read(cx).download() {
            use gpui_kit::component::notification::Notification;
            let message = format!(
                "{} is still downloading ({:.0}%). You can keep typing meanwhile.",
                download.model.name,
                download.fraction() * 100.
            );
            window.push_notification(Notification::info(message), cx);
        } else {
            crate::stt::ui::open_download_dialog(window, cx);
        }
        false
    }

    /// The dictation shortcut went down (or repeats while held).
    pub(super) fn on_dictation_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !is_dictation_shortcut(&event.keystroke) {
            return;
        }
        // The input must not see it (Shift+Space would type a space).
        cx.stop_propagation();
        use crate::stt::shortcut::Command;
        let active = self.speech.read(cx).status().is_active();
        match self
            .push_to_talk
            .key_down(Instant::now(), event.is_held, active)
        {
            Command::Start => {
                if self.dictation_ready(window, cx) {
                    self.speech.update(cx, |speech, cx| speech.start(cx));
                } else {
                    self.push_to_talk.reset();
                }
            }
            Command::Stop => self.speech.update(cx, |speech, cx| speech.stop(cx)),
            Command::Nothing => {}
        }
    }

    /// The shortcut was released: after a hold, this ends dictation and keeps the text.
    ///
    /// Releasing Space or one of the shortcut's modifiers both count, whichever comes first:
    /// macOS does not deliver the key-up of Space while ⌘ is still down.
    pub(super) fn on_dictation_release(&mut self, cx: &mut Context<Self>) {
        use crate::stt::shortcut::Command;
        let active = self.speech.read(cx).status().is_active();
        if self.push_to_talk.key_up(Instant::now(), active) == Command::Stop {
            self.speech.update(cx, |speech, cx| speech.stop(cx));
        }
    }

    pub(super) fn on_speech(
        &mut self,
        event: &SpeechEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SpeechEvent::Started => {
                self.mention = None;
                self.dictation = Some(Dictation {
                    draft: self.input.read(cx).value().to_string(),
                    transcript: SharedString::default(),
                });
                self.dictation_focus.focus(window, cx);
            }
            SpeechEvent::Partial(text) => {
                if let Some(dictation) = self.dictation.as_mut() {
                    dictation.transcript = text.clone();
                }
            }
            SpeechEvent::Final(text) => {
                if let Some(dictation) = self.dictation.take() {
                    let text = append_dictation(&dictation.draft, text);
                    self.set_text(&text, window, cx);
                }
            }
            SpeechEvent::Cancelled => {
                if self.dictation.take().is_some() {
                    self.focus_handle(cx).focus(window, cx);
                }
            }
            SpeechEvent::Error(error) => {
                use gpui_kit::component::notification::Notification;
                if self.dictation.take().is_some() {
                    self.focus_handle(cx).focus(window, cx);
                }
                window.push_notification(
                    Notification::error(format!("Dictation stopped: {error}")),
                    cx,
                );
            }
        }
        cx.notify();
    }

    /// The microphone (or stop) button at the right of the input.
    pub(super) fn render_mic(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let status = self.speech.read(cx).status();
        let active = status.is_active();
        let downloading = crate::stt::models::models(cx).read(cx).download().is_some()
            && crate::stt::session_config(cx).is_none();
        let tooltip: String = match status {
            SpeechStatus::Connecting => widgets::i18n::t("Loading the speech model…"),
            _ if active => widgets::i18n::t("Stop dictation (Enter)"),
            _ if downloading => widgets::i18n::t("Speech model is downloading…"),
            _ => widgets::i18n::tf(
                "Dictate (hold {} to talk, tap to toggle)",
                &[&crate::stt::shortcut::LABEL],
            ),
        };
        Button::new("dictate")
            .icon(if active {
                IconName::Square
            } else {
                IconName::Mic
            })
            .small()
            .when(active, |button| button.primary())
            // The toolbar's quiet style: a visible hover and press on the composer surface.
            .when(!active, |button| button.quiet(cx))
            .loading(status == SpeechStatus::Connecting)
            .accessibility_label(tooltip.clone())
            .tooltip(tooltip)
            .on_click(cx.listener(|this, _, window, cx| this.toggle_dictation(window, cx)))
    }

    /// While dictating: the draft as it was, then the live transcript greyed out.
    pub(super) fn render_dictation(
        &self,
        dictation: &Dictation,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let status = self.speech.read(cx).status();
        let separator = if dictation.draft.is_empty()
            || dictation.draft.ends_with(char::is_whitespace)
            || dictation.transcript.is_empty()
        {
            ""
        } else {
            " "
        };
        let placeholder = match status {
            SpeechStatus::Connecting => crate::stt::models::active_model(cx)
                .map_or_default(|model| widgets::i18n::tf("Loading {}…", &[&model.name])),
            SpeechStatus::Stopping => widgets::i18n::t("Finishing…"),
            _ => widgets::i18n::t("Listening… speak now"),
        };
        let shown_transcript = if dictation.transcript.is_empty() {
            placeholder
        } else {
            dictation.transcript.to_string()
        };
        let text = format!("{}{separator}{shown_transcript}", dictation.draft);
        let grey = dictation.draft.len() + separator.len()..text.len();
        let italic = dictation.transcript.is_empty();
        v_flex()
            .id("dictation")
            .track_focus(&self.dictation_focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "enter" => this.speech.update(cx, |speech, cx| speech.stop(cx)),
                    "escape" => this.speech.update(cx, |speech, cx| speech.cancel(cx)),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .w_full()
            .min_h(px(24.))
            // The textarea's own padding (medium size), so the text does not move when the
            // transcript becomes the draft.
            .px(px(10.))
            .py(px(8.))
            .gap_1()
            .child(
                div()
                    .w_full()
                    .child(StyledText::new(text).with_highlights([(
                        grey,
                        HighlightStyle {
                            color: Some(muted),
                            font_style: italic.then_some(FontStyle::Italic),
                            ..Default::default()
                        },
                    )])),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(SpeechWaveform::new(&self.speech).w(px(96.)).h(px(16.)))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(widgets::i18n::t("Enter to finish · Esc to discard")),
                    ),
            )
            .into_any_element()
    }
}

/// The parsed dictation shortcut.
pub(super) fn dictation_shortcut() -> &'static Keystroke {
    static SHORTCUT: std::sync::OnceLock<Keystroke> = std::sync::OnceLock::new();
    SHORTCUT.get_or_init(|| {
        Keystroke::parse(crate::stt::shortcut::KEYS).expect("the dictation shortcut parses")
    })
}

/// `keystroke` is the dictation shortcut (exactly its modifiers, so ⌘⌥⇧Space is not).
pub(super) fn is_dictation_shortcut(keystroke: &Keystroke) -> bool {
    let shortcut = dictation_shortcut();
    keystroke.key == shortcut.key && keystroke.modifiers == shortcut.modifiers
}

/// All of the shortcut's modifiers are still down.
pub(super) fn dictation_modifiers_held(modifiers: Modifiers) -> bool {
    let wanted = dictation_shortcut().modifiers;
    (!wanted.platform || modifiers.platform)
        && (!wanted.control || modifiers.control)
        && (!wanted.shift || modifiers.shift)
        && (!wanted.alt || modifiers.alt)
}

/// The composer text after dictating `spoken` into a composer holding `draft`.
pub(super) fn append_dictation(draft: &str, spoken: &str) -> String {
    let spoken = spoken.trim();
    if spoken.is_empty() {
        draft.to_owned()
    } else if draft.is_empty() || draft.ends_with(char::is_whitespace) {
        format!("{draft}{spoken}")
    } else {
        format!("{draft} {spoken}")
    }
}
