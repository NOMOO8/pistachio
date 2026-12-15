//! Trying a server's models: opening a model's row, asking whether it answers, and how it
//! takes thinking levels.

use super::*;

impl ModelsDialog {
    /// Opens the fields of a model on the server screen and puts the cursor in its longest
    /// answer.
    pub(in crate::models::dialog) fn open_model(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Screen::Server(screen) = &self.screen else {
            return;
        };
        let Some(ix) = screen.rows.iter().position(|row| row.spec.id == id) else {
            return;
        };
        if !screen.rows[ix].open {
            self.toggle_open(ix, window, cx);
        }
        if let Screen::Server(screen) = &self.screen
            && let Some(fields) = &screen.rows[ix].fields
        {
            fields
                .max_tokens
                .update(cx, |input, cx| input.focus(window, cx));
        }
    }

    /// Shows or hides the fields of a model.
    pub(super) fn toggle_open(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Screen::Server(screen) = &mut self.screen else {
            return;
        };
        let Some(row) = screen.rows.get_mut(ix) else {
            return;
        };
        row.open = !row.open;
        if row.fields.is_none() {
            let number = |value: Option<u64>| value.map_or_default(grouped);
            let input = |placeholder: &str, value: String, window: &mut Window, cx: &mut App| {
                let placeholder = placeholder.to_owned();
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(placeholder)
                        .default_value(value)
                })
            };
            let fields = [
                input(&row.spec.id, row.spec.name.clone(), window, cx),
                input("128,000", number(row.spec.context_window), window, cx),
                input("16,384", number(row.spec.max_tokens), window, cx),
            ];
            let enter = fields
                .iter()
                .map(|input| {
                    cx.subscribe(input, |this, _, event: &InputEvent, cx| match event {
                        InputEvent::PressEnter { .. } => this.save_server(cx),
                        // What is said under the fields follows what is typed.
                        InputEvent::Change => cx.notify(),
                        _ => {}
                    })
                })
                .collect();
            let [name, context_window, max_tokens] = fields;
            row.fields = Some(Fields {
                name,
                context_window,
                max_tokens,
                _enter: enter,
            });
        }
        cx.notify();
    }

    pub(super) fn set_row(
        &mut self,
        ix: usize,
        change: impl FnOnce(&mut Row),
        cx: &mut Context<Self>,
    ) {
        if let Screen::Server(screen) = &mut self.screen
            && let Some(row) = screen.rows.get_mut(ix)
        {
            change(row);
            screen.error = None;
            cx.notify();
        }
    }

    /// Has the ticked models say something, one after the other.
    pub(super) fn try_models(&mut self, cx: &mut Context<Self>) {
        let (Some(place), Screen::Server(screen)) = (self.place.clone(), &mut self.screen) else {
            return;
        };
        let api = if screen.api.is_empty() {
            "openai-completions".to_owned()
        } else {
            screen.api.clone()
        };
        let base_url = pi_base_url(&text(&screen.base_url, cx), &api);
        let key = place.key(screen.key.read(cx).value().as_ref());
        let models: Vec<(String, String)> = screen
            .rows
            .iter_mut()
            .filter(|row| row.ticked)
            .map(|row| {
                row.trial = Trial::Running;
                let url = row.base_url.clone().unwrap_or_else(|| base_url.clone());
                (row.spec.id.clone(), url)
            })
            .collect();
        cx.notify();
        self.asked += 1;
        let asked = self.asked;
        self.task = Some(cx.spawn(async move |this, cx| {
            for (id, url) in models {
                let (pi, api, key, model) =
                    (place.pi.clone(), api.clone(), key.clone(), id.clone());
                let result = cx
                    .background_executor()
                    .spawn(async move { probe::try_model(&pi, &api, &url, key.as_deref(), &model) })
                    .await;
                let going_on = this.update(cx, |this, cx| {
                    let Screen::Server(screen) = &mut this.screen else {
                        return false;
                    };
                    if this.asked != asked {
                        return false;
                    }
                    if let Some(row) = screen.rows.iter_mut().find(|row| row.spec.id == id) {
                        row.trial = match result {
                            Ok(tried) => {
                                // A model whose reply thought is a thinking model, whatever
                                // its server's list says.
                                if tried.thought && !row.spec.reasoning {
                                    row.spec.reasoning = true;
                                }
                                Trial::Worked(tried.time)
                            }
                            Err(error) => Trial::Failed(error.into()),
                        };
                    }
                    cx.notify();
                    true
                });
                if !matches!(going_on, Ok(true)) {
                    return;
                }
            }
        }));
    }

    /// Checks how the servers of the thinking models being added take thinking levels, then
    /// saves. Returns false when there is nothing to check.
    pub(super) fn check_thinking_first(&mut self, cx: &mut Context<Self>) -> bool {
        let (Some(place), Screen::Server(screen)) = (self.place.clone(), &mut self.screen) else {
            return false;
        };
        let api = if screen.api.is_empty() {
            "openai-completions".to_owned()
        } else {
            screen.api.clone()
        };
        let base_url = text(&screen.base_url, cx);
        let key = place.key(screen.key.read(cx).value().as_ref());
        let kind = screen.kind;
        // Online services take pi's levels as they are: the check is for the servers people run
        // themselves, and would spend tokens there.
        let jobs: Vec<(String, String)> = screen
            .rows
            .iter()
            .filter(|row| {
                row.ticked
                    && row.spec.reasoning
                    && !row.thinking_checked
                    && !(row.saved && row.saved_reasoning)
                    // A model Pistachio runs gets the thinking its catalog entry says.
                    && local_thinking(row.base_url.as_deref().unwrap_or(&base_url), cx)
                        .is_none_or(|(id, _)| id != row.spec.id)
            })
            .map(|row| {
                let url = row.base_url.clone().unwrap_or_else(|| base_url.clone());
                (row.spec.id.clone(), url)
            })
            .filter(|(_, url)| server::location(url) != server::Location::Online)
            .collect();
        if jobs.is_empty() {
            return false;
        }
        self.saving = true;
        self.checking_thinking = true;
        cx.notify();
        self.task = Some(cx.spawn(async move |this, cx| {
            for (id, url) in jobs {
                let (pi, api, key, model) =
                    (place.pi.clone(), api.clone(), key.clone(), id.clone());
                let check = cx
                    .background_executor()
                    .spawn(async move {
                        probe::check_thinking(&pi, kind, &api, &url, key.as_deref(), &model)
                    })
                    .await;
                let going_on = this.update(cx, |this, _| {
                    let Screen::Server(screen) = &mut this.screen else {
                        return false;
                    };
                    if let Some(row) = screen.rows.iter_mut().find(|row| row.spec.id == id) {
                        row.thinking_checked = true;
                        row.thinking = check;
                    }
                    true
                });
                if !matches!(going_on, Ok(true)) {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                this.checking_thinking = false;
                this.save_server(cx);
            });
        }));
        true
    }

    pub(super) fn note_thinking(notes: Vec<(String, String, bool)>, cx: &mut Context<Self>) {
        for (provider, model, off_thinks) in notes {
            crate::models::thinking_notes::ThinkingNotes::set(cx, &provider, &model, off_thinks);
        }
    }
}
