//! Another device: adding one, scanning it for model servers, connecting to what runs there or
//! at an address, and how those look.

use super::*;
use crate::models::dialog::Screen;

impl ModelsDialog {
    /// Saves another device as an SSH host, then opens it.
    fn add_device(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let add = cx.new(AddHost::new);
        let added = cx.subscribe_in(&add, window, |this, _, event: &AddHostEvent, window, cx| {
            let AddHostEvent::Added(host) = event;
            this.device_added(host.clone(), window, cx);
        });
        self.screen = Screen::AddDevice(add, added);
        cx.notify();
    }

    /// Back on one's devices, with `host` among them, and opens it.
    fn device_added(&mut self, host: HostId, window: &mut Window, cx: &mut Context<Self>) {
        self.screen = Screen::Hosted;
        self.device = Some(Device::Other);
        self.known = None;
        cx.notify();
        let hosts = crate::hosts::hosts(cx).read(cx).hosts().to_vec();
        let providers = self.providers.clone();
        let task = cx.spawn_in(window, async move |this, cx| {
            let known = cx
                .background_spawn(async move { devices::known(&hosts, &providers) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                let added = known
                    .iter()
                    .find(|device| device.host.as_ref() == Some(&host))
                    .cloned();
                this.known = Some(known);
                if let Some(device) = added
                    && matches!(this.screen, Screen::Hosted)
                {
                    this.open_device(device, false, window, cx);
                }
                cx.notify();
            });
        });
        self._tasks.push(task);
    }

    /// Opens another device: the servers of the provider that runs there, else the device's
    /// page; with `deploying`, deploying a new model there.
    pub(in crate::models::dialog) fn open_device(
        &mut self,
        device: devices::Device,
        deploying: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = device.host.clone() else {
            if let Some(provider) = &device.provider {
                self.back_to = Back::Hosted;
                self.open_provider(provider, window, cx);
            }
            return;
        };
        if !deploying && let Some(provider) = &device.provider {
            self.back_to = Back::Hosted;
            self.open_provider(provider, window, cx);
            return;
        }
        let models = crate::models::device::for_host(&host, &device.label, &device.address, cx);
        let subscriptions = vec![
            cx.observe(&models, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &models,
                window,
                |this, _, event: &DeviceModelsEvent, window, cx| {
                    let DeviceModelsEvent::Ready { url } = event;
                    if matches!(this.screen, Screen::Device(_)) {
                        this.connect_deployed(url.clone(), window, cx);
                    }
                },
            ),
        ];
        self.stop_asking();
        self.deploy = DeployStep::Start;
        self.expanded.clear();
        self.address_error = None;
        if !deploying {
            self.scan(Device::Other, device.address.clone(), cx);
        }
        // Whether it answers over SSH.
        let ssh = crate::hosts::hosts(cx).read(cx).ssh(&host);
        if let Some(ssh) = ssh {
            let task = cx.spawn(async move |this, cx| {
                let reach = cx
                    .background_spawn(async move { devices::reach(&ssh) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if let Screen::Device(screen) = &mut this.screen
                        && screen.device.host.as_ref() == Some(&host)
                    {
                        screen.reach = Some(reach.map_err(SharedString::from));
                        cx.notify();
                    }
                });
            });
            self._tasks.push(task);
        }
        self.screen = Screen::Device(Box::new(DeviceScreen {
            device,
            deploying,
            models,
            reach: None,
            _subscriptions: subscriptions,
        }));
        cx.notify();
    }

    /// Connects pi to the model that runs at `url` on the device that shows: as one more
    /// model of the provider that runs there, else as a new server named after the device.
    pub(super) fn connect_deployed(
        &mut self,
        url: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Screen::Device(screen) = &self.screen else {
            return;
        };
        let (provider, label) = (screen.device.provider.clone(), screen.device.label.clone());
        match provider {
            Some(provider) => {
                self.open_provider(&provider, window, cx);
                self.add_models_at(url, window, cx);
            }
            None => {
                self.back_to = Back::Hosted;
                self.open_new_server(vec![url], window, cx);
                if let Screen::Server(server) = &mut self.screen {
                    // Added as soon as it answers.
                    server.save_when_connected = true;
                    let name = server.name.clone();
                    name.update(cx, |input, cx| input.set_value(label, window, cx));
                }
            }
        }
    }

    /// Repaints every [`FRAME`] while something on the page moves, and not otherwise. Driven by
    /// the clock rather than GPUI's animations, which stand still with reduced motion: these
    /// are waits the user follows.
    pub(in crate::models::dialog) fn keep_moving(&mut self, cx: &mut Context<Self>) {
        if self.ticking.is_some() || !self.moving(cx) {
            return;
        }
        self.ticking = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(FRAME).await;
                let moving = this.update(cx, |this, cx| {
                    let moving = this.moving(cx);
                    if moving {
                        cx.notify();
                    } else {
                        this.ticking = None;
                    }
                    moving
                });
                if !moving.unwrap_or(false) {
                    break;
                }
            }
        }));
    }

    fn scan_of(&mut self, device: Device) -> &mut Option<Scan> {
        match device {
            Device::This => &mut self.this_device,
            Device::Other => &mut self.other_device,
        }
    }

    /// Looks for the known servers on `host`, each on its usual port.
    pub(super) fn scan(&mut self, device: Device, host: String, cx: &mut Context<Self>) {
        let Some(place) = self.place.clone() else {
            return;
        };
        let slot = self.scan_of(device);
        let hint = slot
            .take()
            .filter(|scan| scan.host == host)
            .and_then(|scan| scan.hint);
        *slot = Some(Scan {
            host: host.clone(),
            servers: KNOWN_SERVERS
                .iter()
                .map(|server| (*server, Found::Checking))
                .collect(),
            hint,
        });
        // An SSH server allows only so many commands at once (usually 10).
        let at_once = match place.pi {
            PiPlace::Local { .. } => KNOWN_SERVERS.len(),
            PiPlace::Remote { .. } => 4,
        };
        for first in 0..at_once {
            let (pi, host) = (place.pi.clone(), host.clone());
            let task = cx.spawn(async move |this, cx| {
                for (ix, server) in KNOWN_SERVERS
                    .iter()
                    .enumerate()
                    .skip(first)
                    .step_by(at_once)
                {
                    let found = cx
                        .background_executor()
                        .spawn({
                            let (pi, host) = (pi.clone(), host.clone());
                            async move { probe::find(&pi, server, &host) }
                        })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        // Another device may have been asked for since.
                        if let Some(scan) = this.scan_of(device).as_mut()
                            && scan.host == host
                        {
                            scan.servers[ix].1 = match found {
                                Some((kind, models)) => Found::Running { kind, models },
                                None => Found::Missing,
                            };
                            cx.notify();
                        }
                    });
                }
            });
            self._tasks.push(task);
        }
    }

    /// Connects to what is typed for another device: looks around on a device, or asks a server.
    pub(in crate::models::dialog) fn connect_to_address(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let address = self.address.read(cx).value().trim().to_owned();
        match server::lookup(&address) {
            Ok(Lookup::Device(host)) => {
                self.scan(Device::Other, host, cx);
                cx.notify();
            }
            Ok(Lookup::Address(urls)) => {
                self.back_to = Back::Hosted;
                self.open_new_server(urls, window, cx);
            }
            Err(error) => {
                self.address_error = Some(error.to_string().into());
                cx.notify();
            }
        }
    }

    /// Connects to a server on another port of this device.
    pub(in crate::models::dialog) fn connect_to_port(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let port = self
            .port
            .read(cx)
            .value()
            .trim()
            .trim_start_matches(':')
            .to_owned();
        match port.parse::<u16>() {
            Ok(port) if port > 0 => {
                if let Ok(urls) = server::base_urls(&format!("{THIS_DEVICE}:{port}")) {
                    self.back_to = Back::Hosted;
                    self.open_new_server(urls, window, cx);
                }
            }
            _ => {
                self.address_error =
                    Some(widgets::i18n::t("Enter the port the server listens on, like 8000.").into());
                cx.notify();
            }
        }
    }

    fn open_found(
        &mut self,
        device: Device,
        server: KnownServer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(scan) = self.scan_of(device).as_mut() else {
            return;
        };
        let found = scan
            .servers
            .iter()
            .find(|(known, _)| *known == server)
            .map(|(_, found)| *found);
        match found {
            Some(Found::Running { .. }) => {
                scan.hint = None;
                let url = server.base_url(&scan.host);
                self.back_to = Back::Hosted;
                self.open_new_server(vec![url], window, cx);
            }
            Some(Found::Checking) | None => {}
            Some(Found::Missing) => {
                // It may run by now.
                scan.hint = server.help.map(|help| match device {
                    Device::This => help.start.into(),
                    Device::Other => format!("{} {}", help.start, help.share).into(),
                });
                let host = scan.host.clone();
                self.scan(device, host, cx);
                cx.notify();
            }
        }
    }

    pub(super) fn render_other_device(&self, cx: &mut Context<Self>) -> AnyElement {
        let address = v_flex()
            .gap_1p5()
            .child(or_by_address(cx))
            .child(
                h_flex()
                    .gap_2()
                    .child(Input::new(&self.address).aria_label("Address"))
                    .child(connect_button(
                        "connect",
                        cx.listener(|this, _, window, cx| this.connect_to_address(window, cx)),
                    )),
            )
            .child(self.address_help(
                "Without a port, Ollama, LM Studio, llama.cpp, MLX, vLLM and others are looked for \
                 on their usual ports. With one, any server that speaks OpenAI's, Anthropic's or \
                 Gemini's API.",
                cx,
            ));
        v_flex()
            .gap_4()
            .child(self.render_known(cx))
            .child(address)
            .children(
                self.other_device
                    .as_ref()
                    .map(|scan| self.render_scan(Device::Other, scan, cx)),
            )
            .into_any_element()
    }

    /// One's other devices, to open: saved SSH hosts and where servers in the file run, in one
    /// list that ends with adding another.
    fn render_known(&self, cx: &mut Context<Self>) -> Div {
        let this = cx.entity().downgrade();
        let open: crate::ui::devices::OnDevice<devices::Device> =
            Rc::new(move |device, window, cx| {
                let _ = this.update(cx, |this, cx| this.open_device(device, false, window, cx));
            });
        let this = cx.entity().downgrade();
        let add = Rc::new(move |window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| this.add_device(window, cx));
        });
        crate::ui::devices::device_list(
            self.known.as_deref(),
            |device| device.label.clone(),
            |device| devices::host_detail(device).into(),
            open,
            add,
            cx,
        )
    }

    /// A saved SSH host with no provider of its own: the servers on it, and deploying a model
    /// there.
    pub(in crate::models::dialog) fn render_device(
        &self,
        screen: &DeviceScreen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = widgets::theme::palette(cx);
        let muted = cx.theme().muted_foreground;
        let (color, state): (Hsla, SharedString) = match &screen.reach {
            None => (muted, widgets::i18n::t("Checking the device…").into()),
            Some(Ok(())) => (palette.success, widgets::i18n::t("Device online").into()),
            Some(Err(_)) => (palette.error, widgets::i18n::t("Device offline").into()),
        };
        let status = h_flex()
            .flex_none()
            .gap_1p5()
            .text_xs()
            .text_color(muted)
            .child(widgets::light(color))
            .child(state)
            .into_any_element();
        let title = if screen.deploying {
            widgets::i18n::tf("Deploy new model on {}", &[&screen.device.label.as_str()])
        } else {
            screen.device.label.clone()
        };
        let problem = match &screen.reach {
            Some(Err(error)) => Some(
                div()
                    .text_xs()
                    .text_color(palette.error)
                    .child(error.clone()),
            ),
            _ => None,
        };
        let body = if screen.deploying {
            self.render_deploy(&Models::There(screen.models.clone()), cx)
        } else {
            let device = screen.device.clone();
            let accent = palette.accent_icon;
            v_flex()
                .gap_4()
                .children(
                    self.other_device
                        .as_ref()
                        .filter(|scan| scan.host == screen.device.address)
                        .map(|scan| self.render_scan(Device::Other, scan, cx)),
                )
                .child(
                    h_flex().w_full().justify_center().child(
                        div().debug_selector(|| "deploy-on-device".into()).child(
                            Button::new("deploy-on-device")
                                .form_other(cx)
                                .icon(Icon::from(AppIcon::Download).text_color(accent))
                                .label(widgets::i18n::t("Deploy new model"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_device(device.clone(), true, window, cx);
                                })),
                        ),
                    ),
                )
                .into_any_element()
        };
        v_flex()
            .gap_3()
            .child(Self::render_top(title, Some(status), cx))
            .children(problem)
            .child(body)
            .into_any_element()
    }

    /// What went wrong with what was typed, else how it works.
    pub(super) fn address_help(&self, help: &'static str, cx: &App) -> Div {
        match &self.address_error {
            Some(error) => div()
                .text_xs()
                .text_color(widgets::theme::palette(cx).error)
                .child(error.clone()),
            None => label(help, cx),
        }
    }

    /// The known servers on a device: the common ones always, the others when they answer.
    pub(super) fn render_scan(&self, device: Device, scan: &Scan, cx: &mut Context<Self>) -> Div {
        let prefix = match device {
            Device::This => "local",
            Device::Other => "other",
        };
        let cards: Vec<Div> = scan
            .servers
            .iter()
            .filter(|(server, found)| {
                server.help.is_some() || matches!(found, Found::Running { .. })
            })
            .map(|(server, found)| {
                let server = *server;
                let (name, end): (SharedString, _) = match *found {
                    Found::Running { kind, models } => (
                        kind.label().map_or_else(
                            || {
                                widgets::i18n::tf(
                                    "Server on port {}",
                                    &[&server.port.to_string().as_str()],
                                )
                                .into()
                            },
                            Into::into,
                        ),
                        available(models, cx),
                    ),
                    Found::Checking => (
                        server.label.into(),
                        label(widgets::i18n::t("Looking…"), cx).flex_none().into_any_element(),
                    ),
                    Found::Missing => (
                        server.label.into(),
                        label(widgets::i18n::t("Not running"), cx).flex_none().into_any_element(),
                    ),
                };
                let selector = format!("{prefix}:{}", server.label);
                div()
                    .debug_selector(|| selector.clone())
                    .w(relative(0.49))
                    .child(
                        card(
                            selector.clone(),
                            IconName::Cpu,
                            name,
                            SharedString::default(),
                            Some(end),
                            false,
                            cx,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.open_found(device, server, window, cx);
                            },
                        )),
                    )
            })
            .collect();
        let title = match device {
            Device::This => widgets::i18n::t("On this device"),
            Device::Other => widgets::i18n::tf("On {}", &[&scan.host.as_str()]),
        };
        v_flex()
            .gap_1p5()
            .child(label(title, cx))
            .child(grid(cards))
            .children(scan.hint.clone().map(|hint| label(hint, cx)))
            .when(device == Device::Other && scan.nothing(), |this| {
                this.child(label(
                    widgets::i18n::tf(
                        "Nothing answers on the usual ports. If the server listens on another \
                         one, enter it too, like {}:8888.",
                        &[&scan.host.as_str()],
                    ),
                    cx,
                ))
            })
    }
}

/// A Connect button next to a field.
pub(super) fn connect_button(
    id: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    div()
        .flex_none()
        .debug_selector(|| id.into())
        .child(Button::new(id).label(widgets::i18n::t("Connect")).on_click(on_click))
}

/// The line between one's devices and an address: "or by address", between two rules.
fn or_by_address(cx: &App) -> Div {
    let theme = cx.theme();
    let rule = || div().flex_1().h(px(1.)).bg(theme.border);
    h_flex()
        .gap_2()
        .text_xs()
        .text_color(theme.muted_foreground)
        .child(rule())
        .child(widgets::i18n::t("or by address"))
        .child(rule())
}
