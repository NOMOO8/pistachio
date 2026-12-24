//! Reaching a model server: opening its screen for a new, a known or a saved server, checking
//! the device and the address, and what it offers.

use super::*;

impl ModelsDialog {
    pub(in crate::models::dialog) fn open_new_server(
        &mut self,
        urls: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(service) = urls.iter().find_map(|url| providers::service_at(url)) {
            self.open_service(service, window, cx);
            return;
        }
        let saved = urls
            .iter()
            .find_map(|url| {
                self.provider_at(url)
                    .or_else(|| self.provider_at(&format!("{url}/v1")))
            })
            .cloned();
        if let Some(saved) = saved {
            self.open_saved_server(saved, window, cx);
            return;
        }
        let screen = ServerScreen::new(window, cx);
        set(&screen.base_url, &urls[0], window, cx);
        self.screen = Screen::Server(Box::new(screen));
        self.connect_to(urls, cx);
    }

    /// Connects to an online service Pistachio knows, or opens it when it is in the file.
    pub(in crate::models::dialog) fn open_service(
        &mut self,
        service: &'static Service,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let root = service
            .base_url
            .strip_suffix("/v1")
            .unwrap_or(service.base_url);
        if let Some(saved) = self
            .provider_at(service.base_url)
            .or_else(|| self.provider_at(root))
            .cloned()
        {
            self.open_saved_server(saved, window, cx);
            return;
        }
        self.stop_asking();
        let mut screen = ServerScreen::new(window, cx);
        screen.service = Some(service);
        set(&screen.base_url, service.base_url, window, cx);
        set(&screen.name, service.label, window, cx);
        self.screen = Screen::Server(Box::new(screen));
        self.connect_to(vec![service.base_url.to_owned()], cx);
    }

    pub(in crate::models::dialog) fn open_saved_server(
        &mut self,
        saved: ProviderInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let screen = Self::saved_server(saved, window, cx);
        let url = text(&screen.base_url, cx);
        self.screen = Screen::Server(Box::new(screen));
        self.stop_asking();
        if !url.is_empty() {
            self.connect_to(vec![url], cx);
        }
        self.check_device(cx);
        self.check_servers(cx);
        cx.notify();
    }

    /// Finds the other device the servers run on and, when it is a saved host, whether it
    /// answers over SSH.
    fn check_device(&mut self, cx: &mut Context<Self>) {
        let Screen::Server(screen) = &self.screen else {
            return;
        };
        let Some(provider) = screen.existing.clone() else {
            return;
        };
        if devices::other_device_of(&provider).is_none() {
            return;
        }
        let hosts = crate::hosts::hosts(cx);
        let saved = hosts.read(cx).hosts().to_vec();
        let ssh: HashMap<_, _> = saved
            .iter()
            .filter_map(|host| Some((host.id.clone(), hosts.read(cx).ssh(&host.id)?)))
            .collect();
        let id = provider.id.clone();
        let task = cx.spawn(async move |this, cx| {
            let device = cx
                .background_spawn(async move { devices::of_provider(&saved, &provider) })
                .await;
            let ssh = device
                .as_ref()
                .and_then(|device| ssh.get(device.host.as_ref()?).cloned());
            fn same<'a>(this: &'a mut ModelsDialog, id: &str) -> Option<&'a mut ServerScreen> {
                match &mut this.screen {
                    Screen::Server(screen)
                        if screen.existing.as_ref().is_some_and(|p| p.id == id) =>
                    {
                        Some(screen)
                    }
                    _ => None,
                }
            }
            let _ = this.update(cx, |this, cx| {
                // What Pistachio deployed there, which can be deleted.
                let deployed = device.as_ref().and_then(|device| {
                    let host = device.host.as_ref()?;
                    let models = device_models::for_host(host, &device.label, &device.address, cx);
                    models.update(cx, DeviceModels::refresh);
                    let watch = cx.observe(&models, |_, _, cx| cx.notify());
                    Some((models, watch))
                });
                if let Some(screen) = same(this, &id) {
                    screen.device = device;
                    screen.deployed = deployed;
                    screen.reach = None;
                    cx.notify();
                }
            });
            let Some(ssh) = ssh else {
                return;
            };
            let reach = cx
                .background_spawn(async move { devices::reach(&ssh) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(screen) = same(this, &id) {
                    screen.reach = Some(reach.map_err(SharedString::from));
                    cx.notify();
                }
            });
        });
        self._tasks.push(task);
    }

    /// Asks each server of the provider whether it answers, for the light of each model.
    fn check_servers(&mut self, cx: &mut Context<Self>) {
        let (Some(place), Screen::Server(screen)) = (self.place.clone(), &mut self.screen) else {
            return;
        };
        if !screen.lights(cx) {
            return;
        }
        screen.answering.clear();
        let mut urls: Vec<String> = screen
            .rows
            .iter()
            .map(|row| screen.url_of(row, cx))
            .collect();
        urls.sort();
        urls.dedup();
        for url in urls {
            let place = place.clone();
            let task = cx.spawn(async move |this, cx| {
                let answers = cx
                    .background_spawn({
                        let url = url.clone();
                        async move { probe::answers(&place.pi, &url) }
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if let Screen::Server(screen) = &mut this.screen {
                        screen.answering.insert(url, answers);
                        cx.notify();
                    }
                });
            });
            self._tasks.push(task);
        }
    }

    /// Adds the models of the server at `url` (deployed on the provider's device) to the
    /// provider that shows, each with its own address, and saves it.
    pub(in crate::models::dialog) fn add_models_at(
        &mut self,
        url: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(place) = self.place.clone() else {
            return;
        };
        let task = cx.spawn_in(window, async move |this, cx| {
            let connection = cx
                .background_spawn({
                    let url = url.clone();
                    async move { probe::connect(&place.pi, &[url], None) }
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Connection::Online {
                    base_url,
                    mut offer,
                } = connection
                else {
                    this.set_error(Some(
                        widgets::i18n::tf(
                            "The new model does not answer at {} yet.",
                            &[&url.as_str()],
                        )
                        .into(),
                    ));
                    cx.notify();
                    return;
                };
                local_facts(&base_url, &mut offer, cx);
                let Screen::Server(screen) = &mut this.screen else {
                    return;
                };
                for model in offer.models.into_iter().filter(|model| !model.not_chat) {
                    match screen.rows.iter_mut().find(|row| row.spec.id == model.id) {
                        Some(row) => {
                            row.ticked = true;
                            if !row.saved {
                                row.base_url = Some(base_url.clone());
                            }
                        }
                        None => {
                            let mut row = Row::offered(model);
                            row.ticked = true;
                            row.base_url = Some(base_url.clone());
                            screen.rows.insert(0, row);
                        }
                    }
                }
                screen.answering.insert(base_url, true);
                this.save_server_here(window, cx);
                cx.notify();
            });
        });
        self._tasks.push(task);
    }

    fn saved_server(
        saved: ProviderInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ServerScreen {
        let mut screen = ServerScreen::new(window, cx);
        for (input, value) in [
            (&screen.base_url, saved.base_url.as_deref()),
            (&screen.key, saved.api_key.as_deref()),
            (&screen.name, saved.name.as_deref()),
            (&screen.id, Some(saved.id.as_str())),
        ] {
            set(input, value.unwrap_or_default(), window, cx);
        }
        screen.api = saved.api.clone().unwrap_or_default();
        screen.service = saved.base_url.as_deref().and_then(providers::service_at);
        // Saved at its host's root, where it has no API: saving puts it where it is.
        if let Some(service) = screen.service
            && saved.base_url.as_deref() != Some(service.base_url)
        {
            set(&screen.base_url, service.base_url, window, cx);
            "openai-completions".clone_into(&mut screen.api);
        }
        screen.rows = saved.models.iter().map(Row::saved).collect();
        screen.existing = Some(saved);
        screen
    }

    /// Asks the server at one of `urls` what it offers.
    fn connect_to(&mut self, urls: Vec<String>, cx: &mut Context<Self>) {
        let (Some(place), Screen::Server(screen)) = (self.place.clone(), &mut self.screen) else {
            return;
        };
        screen.state = State::Connecting;
        screen.error = None;
        screen.urls.clone_from(&urls);
        let key = place.key(screen.key.read(cx).value().as_ref());
        let mut own: Vec<String> = screen
            .rows
            .iter()
            .filter_map(|row| row.base_url.clone())
            .collect();
        own.sort();
        own.dedup();
        cx.notify();
        self.asked += 1;
        let asked = self.asked;
        let window = self.window;
        self.task = Some(cx.spawn(async move |this, cx| {
            let has_key = key.is_some();
            let connection = cx
                .background_executor()
                .spawn(async move {
                    let connection = probe::connect(&place.pi, &urls, key.as_deref());
                    // Models can have addresses of their own, and the provider's none behind it.
                    if matches!(connection, Connection::Offline(_))
                        && own.iter().any(|url| probe::answers(&place.pi, url))
                    {
                        Connection::Elsewhere
                    } else {
                        connection
                    }
                })
                .await;
            let _ = window.update(cx, |_, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    if this.asked == asked {
                        this.connected(connection, has_key, window, cx);
                    }
                });
            });
        }));
    }

    /// After the address or the key changed.
    pub(super) fn connect_again(&mut self, cx: &mut Context<Self>) {
        let Screen::Server(screen) = &mut self.screen else {
            return;
        };
        match server::base_urls(&text(&screen.base_url, cx)) {
            Ok(urls) => {
                self.connect_to(urls, cx);
                self.check_servers(cx);
            }
            Err(error) => {
                screen.error = Some(error.to_string().into());
                cx.notify();
            }
        }
    }

    fn connected(
        &mut self,
        connection: Connection,
        has_key: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The server may be in the file under the address that was found.
        if let Connection::Online { base_url, .. } = &connection
            && matches!(&self.screen, Screen::Server(screen) if screen.existing.is_none())
            && let Some(saved) = self.provider_at(base_url).cloned()
        {
            self.screen = Screen::Server(Box::new(Self::saved_server(saved, window, cx)));
        }
        let taken: Vec<&str> = self
            .providers
            .iter()
            .map(|provider| provider.id.as_str())
            .collect();
        let Screen::Server(screen) = &mut self.screen else {
            return;
        };
        let new = screen.existing.is_none();
        let set_up =
            |screen: &mut ServerScreen, base_url: &str, window: &mut Window, cx: &mut App| {
                if !new {
                    return;
                }
                // A service is where it says, whichever of its addresses answered.
                let base_url = screen.service.map_or(base_url, |service| service.base_url);
                set(&screen.base_url, base_url, window, cx);
                // A service is named after its host, whatever its list looks like.
                let kind = if screen.service.is_some() {
                    Kind::Other
                } else {
                    screen.kind
                };
                let id = server::provider_id(kind, base_url, &taken);
                set(&screen.id, &id, window, cx);
            };
        match connection {
            Connection::Online {
                base_url,
                mut offer,
            } => {
                local_facts(&base_url, &mut offer, cx);
                if let Some(service) = screen.service {
                    services::fill(service.id, &mut offer);
                }
                screen.kind = offer.kind;
                screen.state = State::Online;
                if new {
                    let api = screen.service.map_or(offer.api, |_| "openai-completions");
                    api.clone_into(&mut screen.api);
                }
                set_up(screen, &base_url, window, cx);
                merge(&mut screen.rows, offer);
                // There is nothing to choose.
                let mut chats = screen.rows.iter_mut().filter(|row| !row.not_chat);
                if let (Some(only), None, true) = (chats.next(), chats.next(), new) {
                    only.ticked = true;
                }
                // A model just deployed on a device is added as it answers.
                if std::mem::take(&mut screen.save_when_connected)
                    && screen.rows.iter().any(|row| row.ticked)
                {
                    self.save_server_here(window, cx);
                    return;
                }
            }
            Connection::Elsewhere => screen.state = State::Elsewhere,
            Connection::NeedsKey { base_url } => {
                screen.state = State::NeedsKey { refused: has_key };
                set_up(screen, &base_url, window, cx);
                screen.key.update(cx, |key, cx| key.focus(window, cx));
            }
            Connection::NoList { base_url, message } => {
                screen.state = State::NoList(message.into());
                set_up(screen, &base_url, window, cx);
            }
            Connection::Offline(message) => {
                screen.state = State::Offline(message.into());
                let url = server::attempts(&screen.urls[0])
                    .first()
                    .map_or_else(|| screen.urls[0].clone(), |first| first.base_url.clone());
                set_up(screen, &url, window, cx);
            }
        }
        cx.notify();
    }

    /// Adds a model the server does not list.
    pub(super) fn add_by_id(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Screen::Server(screen) = &mut self.screen else {
            return;
        };
        let id = text(&screen.by_id, cx);
        if id.is_empty() {
            return;
        }
        let ix = match screen.rows.iter().position(|row| row.spec.id == id) {
            Some(ix) => ix,
            None => {
                screen.rows.insert(
                    0,
                    Row::new(ModelSpec {
                        id,
                        ..ModelSpec::default()
                    }),
                );
                0
            }
        };
        screen.rows[ix].ticked = true;
        set(&screen.by_id, "", window, cx);
        set(&screen.search, "", window, cx);
        if !screen.rows[ix].open {
            self.toggle_open(ix, window, cx);
        }
        cx.notify();
    }
}
