//! Locally hosted models: on this device or on another one. Nothing is assumed to run anywhere:
//! once a device is chosen, Ollama, LM Studio and the other known servers are looked for on their
//! usual ports there, and any server can also be connected by its address or port.

mod deploy;
mod other_device;

use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_config::server::{self, KNOWN_SERVERS, Kind, KnownServer, Lookup, THIS_DEVICE};

use super::start_screen::{Back, available, grid};
use super::{ModelsDialog, card, label, probe};
use crate::hosts::devices;
use crate::hosts::ui::{AddHost, AddHostEvent};
use crate::models::device::{DeviceModels, DeviceModelsEvent};
use crate::models::local::{LocalModels, Scan as Machine, Status};
use crate::pi::place::PiPlace;
use crate::ui::download::download_and_run_button;
use local_models::hardware::Accel;
use local_models::{Choice, Suggestion};
use remote::HostId;
use widgets::spinner::FRAME;
use widgets::{AppIcon, FadingText, Notice, QuietButton as _, web_link};

use other_device::connect_button;

/// How far deploying a new model on this device got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DeployStep {
    Start,
    /// The hardware scan was asked for, so what it found shows.
    Hardware,
    /// Models are suggested for the hardware found.
    Suggestions,
}

/// Where the server runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Device {
    This,
    Other,
}

/// Another device that is a saved SSH host: the servers on it, or deploying a model there.
pub(super) struct DeviceScreen {
    pub device: devices::Device,
    /// Deploying a new model, rather than its servers.
    pub deploying: bool,
    models: Entity<DeviceModels>,
    /// Whether it answers over SSH, once known.
    reach: Option<Result<(), SharedString>>,
    _subscriptions: Vec<Subscription>,
}

/// Where a new model is deployed: this computer, or another device over SSH.
#[derive(Clone)]
pub(super) enum Models {
    Here(Entity<LocalModels>),
    There(Entity<DeviceModels>),
}

impl Models {
    fn scan<'a>(&self, cx: &'a App) -> &'a Machine {
        match self {
            Self::Here(models) => models.read(cx).scan(),
            Self::There(models) => models.read(cx).scan(),
        }
    }

    fn status(&self, choice: &Choice, cx: &App) -> Status {
        match self {
            Self::Here(models) => models.read(cx).status(choice),
            Self::There(models) => models.read(cx).status(choice),
        }
    }

    fn is_busy(&self, cx: &App) -> bool {
        match self {
            Self::Here(models) => models.read(cx).is_busy(),
            Self::There(models) => models.read(cx).is_busy(),
        }
    }

    fn error(&self, cx: &App) -> Option<String> {
        match self {
            Self::Here(models) => models.read(cx).error().map(str::to_owned),
            Self::There(models) => models.read(cx).error().map(str::to_owned),
        }
    }

    /// The end of the engine's log that goes with [`Self::error`].
    fn error_log(&self, cx: &App) -> Option<String> {
        match self {
            Self::Here(_) => None,
            Self::There(models) => models.read(cx).error_log().map(str::to_owned),
        }
    }

    /// Why the scanned device's graphics aren't used.
    fn graphics_note(&self, cx: &App) -> Option<local_models::device::GraphicsNote> {
        match self {
            Self::Here(_) => None,
            Self::There(models) => models.read(cx).graphics_note().cloned(),
        }
    }

    fn url(&self, choice: &Choice, cx: &App) -> Option<String> {
        match self {
            Self::Here(models) => models.read(cx).url(choice),
            Self::There(models) => models.read(cx).url(choice),
        }
    }

    fn scan_now(&self, cx: &mut App) {
        match self {
            Self::Here(models) => models.update(cx, LocalModels::scan_now),
            Self::There(models) => models.update(cx, DeviceModels::scan_now),
        }
    }

    fn ask_and_set_up(&self, choice: &Choice, window: &mut Window, cx: &mut App) {
        match self {
            Self::Here(models) => LocalModels::ask_and_set_up(models, choice, window, cx),
            Self::There(models) => DeviceModels::ask_and_set_up(models, choice, window, cx),
        }
    }

    fn cancel(&self, cx: &mut App) {
        match self {
            Self::Here(models) => models.update(cx, LocalModels::cancel),
            Self::There(models) => models.update(cx, DeviceModels::cancel),
        }
    }

    fn run(&self, choice: &Choice, cx: &mut App) {
        match self {
            Self::Here(models) => models.update(cx, |models, cx| models.run(choice, cx)),
            Self::There(models) => models.update(cx, |models, cx| models.run(choice, cx)),
        }
    }

    /// "this device", or the device's name.
    fn place(&self, cx: &App) -> String {
        match self {
            Self::Here(_) => widgets::i18n::t("this device"),
            Self::There(models) => models.read(cx).label().to_owned(),
        }
    }
}

/// What to do on this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Way {
    /// Connect to a server that runs here already.
    Attach,
    /// Download a model suggested for this device's hardware, and run it.
    Deploy,
}

/// Whether a known server answers on its usual port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Found {
    Checking,
    Missing,
    /// `models` is `None` when it wants a key first.
    Running {
        kind: Kind,
        models: Option<usize>,
    },
}

/// The known servers on a device, as far as they answer.
pub(super) struct Scan {
    pub host: String,
    pub servers: Vec<(KnownServer, Found)>,
    /// How to start the server last clicked that does not answer.
    pub hint: Option<SharedString>,
}

impl Scan {
    fn nothing(&self) -> bool {
        self.servers
            .iter()
            .all(|(_, found)| *found == Found::Missing)
    }
}

impl ModelsDialog {
    pub(super) fn choose_device(&mut self, device: Device, cx: &mut Context<Self>) {
        self.device = Some(device);
        self.address_error = None;
        if device == Device::Other {
            self.load_known(cx);
        }
        if device == Device::This {
            self.this_way = None;
            // Nothing to deploy where pi does not run on this computer.
            if !self.suggests_models() {
                self.choose_way(Way::Attach, cx);
            }
        }
        cx.notify();
    }

    fn choose_way(&mut self, way: Way, cx: &mut Context<Self>) {
        self.this_way = Some(way);
        self.address_error = None;
        if way == Way::Attach && self.this_device.is_none() {
            self.scan(Device::This, THIS_DEVICE.to_owned(), cx);
        }
        cx.notify();
    }

    /// Looks at the hardware (again); models are suggested once asked for.
    fn scan_hardware(&mut self, models: &Models, cx: &mut Context<Self>) {
        self.deploy = DeployStep::Hardware;
        self.scans += 1;
        models.scan_now(cx);
        cx.notify();
    }

    /// Where the page that shows deploys a new model.
    fn deploying_with(&self, cx: &App) -> Option<Models> {
        match &self.screen {
            super::Screen::Hosted
                if self.device == Some(Device::This) && self.this_way == Some(Way::Deploy) =>
            {
                crate::models::local::local_models(cx).map(Models::Here)
            }
            super::Screen::Device(screen) if screen.deploying => {
                Some(Models::There(screen.models.clone()))
            }
            _ => None,
        }
    }

    /// Whether something on the page moves: the hardware scan, or a suggestion downloading.
    fn moving(&self, cx: &App) -> bool {
        let Some(models) = self.deploying_with(cx) else {
            return false;
        };
        let scanning =
            self.deploy != DeployStep::Start && matches!(models.scan(cx), Machine::Scanning { .. });
        scanning || models.is_busy(cx)
    }

    /// Finds one's other devices: saved SSH hosts, and where servers in the file run.
    pub(super) fn load_known(&mut self, cx: &mut Context<Self>) {
        let hosts = crate::hosts::hosts(cx).read(cx).hosts().to_vec();
        let providers = self.providers.clone();
        let task = cx.spawn(async move |this, cx| {
            let known = cx
                .background_spawn(async move { devices::known(&hosts, &providers) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.known = Some(known);
                cx.notify();
            });
        });
        self._tasks.push(task);
    }

    pub(super) fn render_hosted(&self, cx: &mut Context<Self>) -> AnyElement {
        let this_detail: SharedString = match self.place.as_ref().map(|place| &place.pi) {
            Some(PiPlace::Remote { label, .. }) => format!("{label}, where pi runs").into(),
            _ => widgets::i18n::t("Where Pistachio runs").into(),
        };
        let device_card = |device: Device, icon: AppIcon, title, detail: SharedString| {
            let selector = match device {
                Device::This => "device:this",
                Device::Other => "device:other",
            };
            div()
                .debug_selector(|| selector.into())
                .relative()
                .children(widgets::marks::probe(selector))
                .w(relative(0.49))
                .child(
                    card(
                        selector.to_owned(),
                        icon,
                        title,
                        detail,
                        None,
                        self.device == Some(device),
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_device(device, cx))),
                )
        };
        let devices = h_flex()
            .justify_between()
            .child(device_card(
                Device::This,
                AppIcon::Server,
                widgets::i18n::t("This device"),
                this_detail,
            ))
            .child(device_card(
                Device::Other,
                AppIcon::Globe,
                widgets::i18n::t("Another device"),
                widgets::i18n::t("Your devices, or by address").into(),
            ));
        // Each choice opens a page of its own; Back goes to the one before.
        let (title, body) = match (self.device, self.this_way) {
            (None, _) => (
                widgets::i18n::t("Locally hosted model"),
                v_flex()
                    .gap_3()
                    .child(devices)
                    .child(label(
                        widgets::i18n::t(
                            "Ollama, LM Studio, llama.cpp, MLX, vLLM, Jan, Docker Model Runner, or \
                             any server that speaks OpenAI's, Anthropic's or Gemini's API.",
                        ),
                        cx,
                    ))
                    .into_any_element(),
            ),
            (Some(Device::Other), _) => (
                widgets::i18n::t("Another device"),
                self.render_other_device(cx),
            ),
            (Some(Device::This), None) => (
                widgets::i18n::t("This device"),
                self.render_ways(cx).into_any_element(),
            ),
            (Some(Device::This), Some(Way::Attach)) if !self.suggests_models() => {
                (widgets::i18n::t("This device"), self.render_attach(cx))
            }
            (Some(Device::This), Some(Way::Attach)) => {
                (widgets::i18n::t("Attach to existing model"), self.render_attach(cx))
            }
            (Some(Device::This), Some(Way::Deploy)) => (
                widgets::i18n::t("Deploy new model"),
                match crate::models::local::local_models(cx) {
                    Some(models) => self.render_deploy(&Models::Here(models), cx),
                    None => div().into_any_element(),
                },
            ),
        };
        v_flex()
            .gap_3()
            .child(Self::render_top(title, None, cx))
            .child(body)
            .into_any_element()
    }

    /// Attach to a server that runs here, or deploy a new model.
    fn render_ways(&self, cx: &mut Context<Self>) -> Div {
        let way_card = |way: Way, icon: AppIcon, title| {
            let selector = match way {
                Way::Attach => "way:attach",
                Way::Deploy => "way:deploy",
            };
            div()
                .debug_selector(|| selector.into())
                .relative()
                .children(widgets::marks::probe(selector))
                .w(relative(0.49))
                .child(
                    card(
                        selector.to_owned(),
                        icon,
                        title,
                        SharedString::default(),
                        None,
                        false,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_way(way, cx))),
                )
        };
        v_flex()
            .gap_1p5()
            .child(
                h_flex()
                    .justify_between()
                    .child(way_card(
                        Way::Attach,
                        AppIcon::Plug,
                        widgets::i18n::t("Attach to existing model"),
                    ))
                    .child(way_card(
                        Way::Deploy,
                        AppIcon::Download,
                        widgets::i18n::t("Deploy new model"),
                    )),
            )
            .child(label(
                widgets::i18n::t(
                    "Attach connects to a server that already runs here, like Ollama or LM Studio. \
                     Deploy looks at this device's hardware, suggests models that run well on it, \
                     and downloads and runs the one you pick.",
                ),
                cx,
            ))
    }

    /// The known servers on this device, and a server on another port.
    fn render_attach(&self, cx: &mut Context<Self>) -> AnyElement {
        let port = v_flex()
            .gap_1p5()
            .child(label(widgets::i18n::t("Another server on this device"), cx))
            .child(
                h_flex()
                    .gap_2()
                    .child(Input::new(&self.port).aria_label("Port"))
                    .child(connect_button(
                        "connect-port",
                        cx.listener(|this, _, window, cx| this.connect_to_port(window, cx)),
                    )),
            )
            .child(self.address_help(
                "Any server that speaks OpenAI's, Anthropic's or Gemini's API, by its port.",
                cx,
            ));
        v_flex()
            .gap_4()
            .children(
                self.this_device
                    .as_ref()
                    .map(|scan| self.render_scan(Device::This, scan, cx)),
            )
            .child(port)
            .into_any_element()
    }
}
