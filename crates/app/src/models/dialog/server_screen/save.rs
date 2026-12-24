//! Saving the server in pi's models.json (here or on the SSH host), the text it is saved as,
//! and removing it or a deployed model.

use super::*;

impl ModelsDialog {
    pub(super) fn save_server(&mut self, cx: &mut Context<Self>) {
        if self.saving || self.check_thinking_first(cx) {
            return;
        }
        match self.server_text(cx) {
            Ok(saved) => {
                Self::note_thinking(saved.notes, cx);
                self.save(saved.text, saved.select, None, cx);
            }
            Err(error) => {
                self.set_error(Some(error.into()));
                cx.notify();
            }
        }
    }

    /// Saves the provider that shows and stays on it: a model deployed on its device is
    /// added as soon as it answers.
    pub(super) fn save_server_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        match self.server_text(cx) {
            Ok(saved) => {
                Self::note_thinking(saved.notes, cx);
                self.save_here(saved.text, saved.select, saved.id, window, cx);
            }
            Err(error) => {
                self.set_error(Some(error.into()));
                cx.notify();
            }
        }
    }

    /// Writes `text` as models.json without closing, then shows provider `id` as saved.
    fn save_here(
        &mut self,
        text: String,
        select: Option<(String, String)>,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(place) = self.place.clone() else {
            return;
        };
        self.saving = true;
        self.set_error(None);
        cx.notify();
        let task = cx.spawn_in(window, async move |this, cx| {
            let written = cx
                .background_executor()
                .spawn({
                    let text = text.clone();
                    async move { place.write(&text) }
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving = false;
                if let Err(error) = written {
                    this.set_error(Some(error.into()));
                    cx.notify();
                    return;
                }
                cx.emit(ModelsDialogEvent::Changed { select });
                this.editor
                    .update(cx, |editor, cx| editor.set_value(text.clone(), window, cx));
                if let Ok(file) = ModelsFile::parse(&text) {
                    this.providers = file.providers();
                    this.loaded = Some(Ok(file));
                }
                if let Some(saved) = this.providers.iter().find(|p| p.id == id).cloned() {
                    this.open_saved_server(saved, window, cx);
                }
                cx.notify();
            });
        });
        self._tasks.push(task);
    }

    /// models.json with the provider that shows as it is on the screen.
    fn server_text(&self, cx: &App) -> Result<ServerText, String> {
        let (Some(Ok(file)), Screen::Server(screen)) = (&self.loaded, &self.screen) else {
            return Err(widgets::i18n::t("models.json is not read yet."));
        };
        let mut file = file.clone();
        let typed = text(&screen.base_url, cx);
        let base_url = if typed.is_empty() {
            typed
        } else {
            server::api_base_url(&typed, &screen.api).map_err(|error| error.to_string())?
        };
        let mut spec = ProviderSpec {
            name: text(&screen.name, cx),
            base_url,
            api: screen.api.clone(),
            api_key: text(&screen.key, cx),
        };
        let had_key = screen
            .existing
            .as_ref()
            .is_none_or(|existing| existing.api_key.is_some());
        if spec.api_key.is_empty() && had_key && !spec.base_url.is_empty() {
            NO_KEY.clone_into(&mut spec.api_key);
        }
        let id = if let Some(existing) = &screen.existing {
            file.set_provider(&existing.id, &spec)
                .map_err(|error| error.to_string())?;
            existing.id.clone()
        } else {
            let id = text(&screen.id, cx);
            if !screen.rows.iter().any(|row| row.ticked) {
                return Err(widgets::i18n::t("Tick the models to add."));
            }
            file.add_provider(&id, &spec)
                .map_err(|error| error.to_string())?;
            id
        };
        let mut added = None;
        let mut notes = Vec::new();
        for row in &screen.rows {
            if row.ticked {
                let model = row.spec(cx)?;
                file.set_model(&id, &model)
                    .map_err(|error| error.to_string())?;
                // A model with a server of its own (deployed on the provider's device).
                if let Some(url) = row.base_url.as_ref().filter(|_| !row.saved) {
                    file.set_model_field(&id, &model.id, "baseUrl", Some(url.clone().into()))
                        .map_err(|error| error.to_string())?;
                }
                let local = local_thinking(row.base_url.as_deref().unwrap_or(&spec.base_url), cx);
                // A model Pistachio runs here gets the thinking its template takes.
                if let Some((catalog_id, thinking)) = &local
                    && *catalog_id == model.id
                {
                    let thinking = thinking.as_ref().filter(|_| model.reasoning);
                    for (key, value) in [
                        ("compat", thinking.map(|t| t.compat.clone())),
                        ("thinkingLevelMap", thinking.map(|t| t.level_map.clone())),
                    ] {
                        file.set_model_field(&id, &model.id, key, value)
                            .map_err(|error| error.to_string())?;
                    }
                    let off_thinks = thinking.is_some_and(|t| t.off_thinks);
                    notes.push((id.clone(), model.id.clone(), off_thinks));
                } else if let Some(check) = row.thinking.as_ref().filter(|_| model.reasoning) {
                    // What the check found its server takes.
                    if let Some(compat) = check.setup.compat.as_object() {
                        file.merge_model_field(&id, &model.id, "compat", compat)
                            .map_err(|error| error.to_string())?;
                    }
                    file.set_model_field(
                        &id,
                        &model.id,
                        "thinkingLevelMap",
                        Some(check.setup.level_map.clone()),
                    )
                    .map_err(|error| error.to_string())?;
                    notes.push((id.clone(), model.id.clone(), check.off_thinks == Some(true)));
                } else if let Some((compat, level_map)) = screen
                    .service
                    .and_then(|service| services::thinking(service.id, &model.id, model.reasoning))
                {
                    // How the service is known to take the model's thinking.
                    for (key, value) in [("compat", compat), ("thinkingLevelMap", level_map)] {
                        file.set_model_field(&id, &model.id, key, value)
                            .map_err(|error| error.to_string())?;
                    }
                }
                if !row.saved && added.is_none() {
                    added = Some((id.clone(), row.spec.id.clone()));
                }
            } else if row.saved {
                file.remove_model(&id, &row.spec.id);
            }
        }
        Ok(ServerText {
            text: file.to_text(),
            select: added,
            notes,
            id,
        })
    }

    /// Stops the model of row `ix`, which Pistachio deployed on the provider's device, deletes
    /// it there and removes it from the provider (and the provider, when it was its last
    /// model); asks first.
    pub(super) fn delete_deployed(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Screen::Server(screen) = &mut self.screen else {
            return;
        };
        let Some(row) = screen.rows.get(ix) else {
            return;
        };
        let (model, url) = (row.spec.id.clone(), screen.url_of(row, cx));
        match &screen.deleting {
            Some((_, true)) => return,
            Some((asked, false)) if *asked == model => {}
            _ => {
                screen.deleting = Some((model, false));
                cx.notify();
                return;
            }
        }
        let (Some((models, _)), Some(provider)) = (&screen.deployed, &screen.existing) else {
            return;
        };
        let (models, provider) = (models.clone(), provider.clone());
        let place = models.read(cx).label().to_owned();
        let Some(deleting) = models.update(cx, |models, cx| models.remove(&url, cx)) else {
            screen.deleting = None;
            screen.error = Some(
                widgets::i18n::tf(
                    "{} is no longer set up on {}.",
                    &[&model.as_str(), &place.as_str()],
                )
                .into(),
            );
            cx.notify();
            return;
        };
        screen.deleting = Some((model.clone(), true));
        screen.error = None;
        cx.notify();
        let task = cx.spawn_in(window, async move |this, cx| {
            let deleted = deleting.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Screen::Server(screen) = &mut this.screen {
                    screen.deleting = None;
                }
                if let Err(error) = deleted {
                    this.set_error(Some(error.into()));
                    cx.notify();
                    return;
                }
                let Some(Ok(file)) = &this.loaded else {
                    return;
                };
                let mut file = file.clone();
                file.remove_model(&provider.id, &model);
                let last = file
                    .providers()
                    .iter()
                    .find(|saved| saved.id == provider.id)
                    .is_none_or(|saved| saved.models.is_empty());
                if last {
                    file.remove_provider(&provider.id);
                    let note = widgets::i18n::tf(
                        "Deleted {} on {} and removed {}.",
                        &[&model.as_str(), &place.as_str(), &provider.label()],
                    );
                    this.save(file.to_text(), None, Some(note.into()), cx);
                } else {
                    this.save_here(file.to_text(), None, provider.id.clone(), window, cx);
                }
                cx.notify();
            });
        });
        self._tasks.push(task);
    }

    /// Removes the provider and its models; asks first.
    pub(super) fn remove_server(&mut self, cx: &mut Context<Self>) {
        let (Some(Ok(file)), Screen::Server(screen)) = (&self.loaded, &mut self.screen) else {
            return;
        };
        let Some(existing) = &screen.existing else {
            return;
        };
        if !screen.removing {
            screen.removing = true;
            cx.notify();
            return;
        }
        let mut file = file.clone();
        file.remove_provider(&existing.id);
        let note = widgets::i18n::tf("Removed {}.", &[&existing.label()]);
        self.save(file.to_text(), None, Some(note.into()), cx);
    }
}
