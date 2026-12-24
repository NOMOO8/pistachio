//! "Host file sharing locally": where a shared project's files are kept. This device, or
//! another device, picked from one's saved SSH hosts (or added), as when hosting a model; the
//! file server is then installed and started there (see [`crate::projects::hosted`]).

use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use remote::fileshare::{FileshareSettings, FileshareStatus};

use crate::hosts::devices::{self, Device};
use crate::hosts::ui::{AddHost, AddHostEvent};
use crate::projects::hosted::{self, Server};
use crate::ui::devices::{choice_card, device_list};
use widgets::{AppIcon, FadingText, QuietButton as _};

pub enum FileshareDialogEvent {
    /// File sharing runs on a device: make the project there.
    Ready(Server),
}

impl EventEmitter<FileshareDialogEvent> for FileshareDialog {}

enum Screen {
    /// This device or another one.
    Start,
    /// One's other devices.
    Other,
    AddDevice(Entity<AddHost>),
    /// Setting file sharing up on a device.
    Setup(Box<Setup>),
}

struct Setup {
    device: Device,
    /// Whether the device answers over SSH, and how file sharing is set up there (`None`: not
    /// yet); `None` while it is asked.
    reach: Option<Result<Option<FileshareStatus>, SharedString>>,
    folder: Entity<InputState>,
    /// The largest file, in GB.
    max_file: Entity<InputState>,
    /// How many days deleted files are kept.
    trash_days: Entity<InputState>,
    autostart: bool,
    /// What the installer is doing, while it runs.
    step: Option<SharedString>,
    error: Option<SharedString>,
}

/// Where the files are kept unless the owner says otherwise.
const DEFAULT_FOLDER: &str = "~/.pistachio/fileshare/data";

/// A gigabyte, as the page counts the largest file.
const GB: u64 = 1 << 30;

/// The limits as typed: the largest file in bytes and the days, or what is wrong with them.
fn limits(max_file: &str, trash_days: &str) -> Result<(u64, u64), &'static str> {
    let max_file = max_file
        .trim()
        .trim_end_matches(['G', 'B', 'g', 'b', ' '])
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|gb| gb.is_finite() && *gb >= 0.001 && *gb <= 1024.)
        .ok_or("Give the largest file in GB, like 4 or 0.5.")?;
    let trash_days = trash_days
        .trim()
        .trim_end_matches(|c: char| c.is_alphabetic() || c == ' ')
        .parse::<u64>()
        .ok()
        .filter(|days| (1..=3650).contains(days))
        .ok_or("Keep deleted files for 1 to 3650 days.")?;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a positive number of GB, at most 1024"
    )]
    let bytes = (max_file * GB as f64).round() as u64;
    Ok((bytes, trash_days))
}

/// `bytes` in GB as the page shows it: `4`, `0.5`.
fn in_gb(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss, reason = "shown to two decimals")]
    let gb = bytes as f64 / GB as f64;
    let text = format!("{gb:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

pub struct FileshareDialog {
    screen: Screen,
    /// One's saved SSH hosts, once looked up.
    known: Option<Vec<Device>>,
    /// Repainting every frame while something is waited on (the turning loader).
    ticking: bool,
    /// The settings page shows how file sharing is set up on its device.
    shown_status: bool,
    /// Hears that a device was added.
    _added: Option<Subscription>,
    _tasks: Vec<Task<()>>,
}

impl FileshareDialog {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            screen: Screen::Start,
            known: None,
            ticking: false,
            _added: None,
            shown_status: false,
            _tasks: Vec::new(),
        };
        this.load_known(cx);
        this
    }

    /// Finds one's saved SSH hosts (the servers of models aren't asked about).
    fn load_known(&mut self, cx: &mut Context<Self>) {
        let hosts = crate::hosts::hosts(cx).read(cx).hosts().to_vec();
        let task = cx.spawn(async move |this, cx| {
            let known = cx
                .background_spawn(async move { devices::known(&hosts, &[]) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.known = Some(
                    known
                        .into_iter()
                        .filter(|device| device.host.is_some())
                        .collect(),
                );
                cx.notify();
            });
        });
        self._tasks.push(task);
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        self.screen = match &self.screen {
            Screen::Start | Screen::Other => Screen::Start,
            Screen::AddDevice(_) => Screen::Other,
            // An installer that runs is left to finish; its result is no longer waited for.
            Screen::Setup(setup) if setup.device.host.is_none() => Screen::Start,
            Screen::Setup(_) => Screen::Other,
        };
        cx.notify();
    }

    fn add_device(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let add = cx.new(AddHost::new);
        let added = cx.subscribe_in(&add, window, |this, _, event: &AddHostEvent, window, cx| {
            let AddHostEvent::Added(host) = event;
            this.device_added(host.clone(), window, cx);
        });
        self.screen = Screen::AddDevice(add);
        self._added = Some(added);
        cx.notify();
    }

    /// Back on one's devices with `host` among them, and sets it up.
    fn device_added(&mut self, host: remote::HostId, window: &mut Window, cx: &mut Context<Self>) {
        self.screen = Screen::Other;
        self.known = None;
        cx.notify();
        let hosts = crate::hosts::hosts(cx).read(cx).hosts().to_vec();
        let task = cx.spawn_in(window, async move |this, cx| {
            let known = cx
                .background_spawn(async move { devices::known(&hosts, &[]) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                let known: Vec<Device> = known
                    .into_iter()
                    .filter(|device| device.host.is_some())
                    .collect();
                let added = known
                    .iter()
                    .find(|device| device.host.as_ref() == Some(&host))
                    .cloned();
                this.known = Some(known);
                if let Some(device) = added
                    && matches!(this.screen, Screen::Other)
                {
                    this.open(device, window, cx);
                }
                cx.notify();
            });
        });
        self._tasks.push(task);
    }

    /// The settings page of `device`, as file sharing is set up there (asked over SSH).
    fn open(&mut self, device: Device, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let host = device.host.clone();
        let heard = move |result: Result<Option<FileshareStatus>, String>, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                if let Screen::Setup(setup) = &mut this.screen
                    && setup.device.host == host
                {
                    setup.reach = Some(result.map_err(SharedString::from));
                    cx.notify();
                }
            });
        };
        match device.host.clone() {
            Some(host) => hosted::look_at(cx, &host, heard),
            None => hosted::look_here(cx, heard),
        }
        self.show_device(device, window, cx);
    }

    /// The device's page, with the settings file sharing starts with.
    fn show_device(&mut self, device: Device, window: &mut Window, cx: &mut Context<Self>) {
        let mut input = |text: &str, cx: &mut Context<Self>| {
            let text = text.to_owned();
            cx.new(|cx| InputState::new(window, cx).default_value(text))
        };
        let folder = input(DEFAULT_FOLDER, cx);
        let max_file = input(&in_gb(fileshare::store::MAX_FILE), cx);
        let trash_days = input(&fileshare::store::TRASH_DAYS.to_string(), cx);
        self.shown_status = false;
        self.screen = Screen::Setup(Box::new(Setup {
            device,
            reach: None,
            folder,
            max_file,
            trash_days,
            autostart: true,
            step: None,
            error: None,
        }));
        cx.notify();
    }

    /// The page shows how file sharing is set up on the device, once that is known.
    fn show_status(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Screen::Setup(setup) = &mut self.screen else {
            return;
        };
        let Some(Ok(Some(status))) = &setup.reach else {
            return;
        };
        let status = status.clone();
        if !status.folder.is_empty() {
            setup.folder.update(cx, |input, cx| {
                input.set_value(status.folder.clone(), window, cx);
            });
        }
        if let Some(bytes) = status.max_file {
            setup
                .max_file
                .update(cx, |input, cx| input.set_value(in_gb(bytes), window, cx));
        }
        if let Some(days) = status.trash_days {
            setup.trash_days.update(cx, |input, cx| {
                input.set_value(days.to_string(), window, cx);
            });
        }
        setup.autostart = status.autostart;
    }

    /// Installs and starts the file server on the device that shows, set up as the page says.
    fn set_up(&mut self, cx: &mut Context<Self>) {
        let Screen::Setup(setup) = &mut self.screen else {
            return;
        };
        let host = setup.device.host.clone();
        let (max_file, trash_days) = match limits(
            &setup.max_file.read(cx).value(),
            &setup.trash_days.read(cx).value(),
        ) {
            Ok(limits) => limits,
            Err(error) => {
                setup.error = Some(widgets::i18n::t(&(error)).into());
                cx.notify();
                return;
            }
        };
        let folder = setup.folder.read(cx).value().trim().to_owned();
        let settings = FileshareSettings {
            folder: if folder.is_empty() {
                DEFAULT_FOLDER.to_owned()
            } else {
                folder
            },
            autostart: setup.autostart,
            max_file: Some(max_file),
            trash_days: Some(trash_days),
        };
        setup.step = Some(
            if host.is_some() {
                widgets::i18n::t("Connecting")
            } else {
                widgets::i18n::t("Starting file sharing")
            }
            .into(),
        );
        setup.error = None;
        let label = setup.device.label.clone();
        let this = cx.entity().downgrade();
        let on_step = {
            let (this, host) = (this.clone(), host.clone());
            move |step: String, cx: &mut App| {
                let _ = this.update(cx, |this, cx| {
                    if let Screen::Setup(setup) = &mut this.screen
                        && setup.device.host == host
                        && setup.step.is_some()
                    {
                        setup.step = Some(step.into());
                        cx.notify();
                    }
                });
            }
        };
        let done = {
            let host = host.clone();
            move |result: Result<Server, String>, cx: &mut App| {
                let _ = this.update(cx, |this, cx| {
                    let Screen::Setup(setup) = &mut this.screen else {
                        return;
                    };
                    if setup.device.host != host {
                        return;
                    }
                    setup.step = None;
                    match result {
                        Ok(server) => cx.emit(FileshareDialogEvent::Ready(server)),
                        Err(error) => setup.error = Some(error.into()),
                    }
                    cx.notify();
                });
            }
        };
        match host {
            Some(host) => hosted::install_on(cx, host, label, settings, on_step, done),
            None => hosted::install_here(cx, settings, done),
        }
        self.keep_turning(cx);
        cx.notify();
    }

    fn installing(&self) -> bool {
        matches!(&self.screen, Screen::Setup(setup) if setup.step.is_some())
    }

    /// Repaints every frame (for the turning loader) while the installer runs.
    fn keep_turning(&mut self, cx: &mut Context<Self>) {
        if self.ticking {
            return;
        }
        self.ticking = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(widgets::spinner::FRAME)
                    .await;
                let waiting = this.update(cx, |this, cx| {
                    let waiting = this.installing();
                    if waiting {
                        cx.notify();
                    } else {
                        this.ticking = false;
                    }
                    waiting
                });
                if !matches!(waiting, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// The top of a screen that is not the first: back, and what it is about.
    fn render_top(title: impl Into<SharedString>, cx: &mut Context<Self>) -> Div {
        h_flex()
            .w_full()
            .gap_2()
            .child(
                Button::new("fileshare-back")
                    .quiet(cx)
                    .small()
                    .icon(IconName::ArrowLeft)
                    .accessibility_label(widgets::i18n::t("Back"))
                    .on_click(cx.listener(|this, _, _, cx| this.back(cx))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_weight(FontWeight::MEDIUM)
                    .child(FadingText::new(title.into())),
            )
    }

    fn render_start(&self, cx: &mut Context<Self>) -> AnyElement {
        let card = |id: &'static str, icon: AppIcon, title, detail: String, next| {
            div().w(relative(0.49)).child(
                choice_card(id.to_owned(), icon, title, detail.into(), None, false, cx).on_click(
                    cx.listener(move |this, _, window, cx| {
                        if next {
                            this.screen = Screen::Other;
                            cx.notify();
                        } else {
                            this.open(this_device(), window, cx);
                        }
                    }),
                ),
            )
        };
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .justify_between()
                    .child(card(
                        "fileshare-this",
                        AppIcon::Server,
                        widgets::i18n::t("This device"),
                        widgets::i18n::t("Where Pistachio runs"),
                        false,
                    ))
                    .child(card(
                        "fileshare-other",
                        AppIcon::Globe,
                        widgets::i18n::t("Another device"),
                        widgets::i18n::t("One of your devices"),
                        true,
                    )),
            )
            .child(note(
                "The project's files are kept on the device you choose, and reach the people \
                 you invite directly, encrypted. Pistachio sets up a small file server there \
                 that can only reach its own folder.",
                cx,
            ))
            .into_any_element()
    }

    fn render_other(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().downgrade();
        let open: crate::ui::devices::OnDevice<Device> = Rc::new(move |device, window, cx| {
            let _ = this.update(cx, |this, cx| this.open(device, window, cx));
        });
        let this = cx.entity().downgrade();
        let add = Rc::new(move |window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| this.add_device(window, cx));
        });
        v_flex()
            .gap_3()
            .child(Self::render_top(widgets::i18n::t("Another device"), cx))
            .child(device_list(
                self.known.as_deref(),
                |device| device.label.clone(),
                |device| devices::host_detail(device).into(),
                open,
                add,
                cx,
            ))
            .child(note(
                "A device you reach over SSH: a Linux or Mac computer, or Windows with Git Bash. \
                 It should stay on, so the people you invite can reach the files.",
                cx,
            ))
            .into_any_element()
    }

    fn render_setup(&self, setup: &Setup, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, foreground) = (theme.muted_foreground, theme.foreground);
        let palette = widgets::theme::palette(cx);
        let (light, state): (Hsla, String) = match &setup.reach {
            None => (muted, widgets::i18n::t("Checking the device…")),
            Some(Ok(Some(status))) if status.running => {
                (palette.success, widgets::i18n::t("File sharing runs"))
            }
            Some(Ok(_)) => (palette.success, widgets::i18n::t("Device online")),
            Some(Err(_)) => (palette.error, widgets::i18n::t("Device offline")),
        };
        let status = h_flex()
            .flex_none()
            .gap_1p5()
            .text_xs()
            .font_weight(FontWeight::NORMAL)
            .text_color(muted)
            .child(widgets::light(light))
            .child(state);
        let busy = setup.step.is_some();
        let field =
            |name: &'static str, input: &Entity<InputState>, suffix: Option<&'static str>| {
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(note(name, cx))
                    .child(
                        Input::new(input).aria_label(name).disabled(busy).when_some(
                            suffix,
                            |this, suffix| {
                                this.suffix(div().text_sm().text_color(muted).child(suffix))
                            },
                        ),
                    )
            };
        let folder = field("Keep the files in", &setup.folder, None);
        let limits = h_flex()
            .gap_3()
            .child(field("Largest file", &setup.max_file, Some("GB")))
            .child(field(
                "Keep deleted files for",
                &setup.trash_days,
                Some("days"),
            ));
        let autostart = h_flex()
            .justify_between()
            .text_sm()
            .text_color(foreground)
            .child(widgets::i18n::t("Start when the device starts"))
            .child(widgets::hover_switch(
                "fileshare-autostart",
                setup.autostart,
                {
                    let this = cx.entity().downgrade();
                    move |next: bool, _: &mut Window, cx: &mut App| {
                        let _ = this.update(cx, |this, cx| {
                            if let Screen::Setup(setup) = &mut this.screen {
                                setup.autostart = next;
                                cx.notify();
                            }
                        });
                    }
                },
                Some(widgets::i18n::t("Start when the device starts").into()),
                cx,
            ));
        let action = match &setup.step {
            Some(step) => h_flex()
                .gap_2()
                .h(px(32.))
                .text_sm()
                .text_color(muted)
                .child(widgets::spinner::turning_loader(muted).small())
                .child(format!("{step}…"))
                .into_any_element(),
            None => Button::new("fileshare-set-up")
                .quiet_outline(AppIcon::Server, cx)
                .label(match &setup.reach {
                    _ if setup.error.is_some() => widgets::i18n::t("Try again"),
                    Some(Ok(Some(_))) => widgets::i18n::t("Save and use this device"),
                    _ => widgets::i18n::t("Set up file sharing"),
                })
                .on_click(cx.listener(|this, _, _, cx| this.set_up(cx)))
                .into_any_element(),
        };
        let problem = setup.error.clone().or_else(|| match &setup.reach {
            Some(Err(error)) => Some(error.clone()),
            _ => None,
        });
        v_flex()
            .gap_3()
            .child(Self::render_top(setup.device.label.clone(), cx).child(status))
            .when(setup.device.host.is_none(), |this| {
                this.child(note(
                    "File sharing runs on this computer apart from Pistachio, so the files stay \
                     reachable while the computer is on, even when Pistachio is closed.",
                    cx,
                ))
            })
            .child(folder)
            .child(limits)
            .child(autostart)
            .child(h_flex().pt_1().justify_center().child(action))
            .children(
                problem.map(|problem| div().text_xs().text_color(palette.error).child(problem)),
            )
            .into_any_element()
    }
}

impl Render for FileshareDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Screen::Setup(setup) = &self.screen
            && matches!(setup.reach, Some(Ok(Some(_))))
            && !self.shown_status
        {
            self.shown_status = true;
            self.show_status(window, cx);
        }
        let body = match &self.screen {
            Screen::Start => self.render_start(cx),
            Screen::Other => self.render_other(cx),
            Screen::AddDevice(add) => v_flex()
                .gap_3()
                .child(Self::render_top(widgets::i18n::t("Add device"), cx))
                .child(add.clone())
                .into_any_element(),
            Screen::Setup(setup) => self.render_setup(setup, cx),
        };
        v_flex()
            .w_full()
            // Text painted by itself ([`FadingText`]) has no color in a dialog otherwise.
            .text_color(cx.theme().foreground)
            .child(body)
    }
}

/// This computer, as a device to keep files on.
fn this_device() -> Device {
    Device {
        label: widgets::i18n::t("This device"),
        host: None,
        host_label: None,
        address: "localhost".to_owned(),
        provider: None,
    }
}

/// A line of quiet text that explains.
fn note(text: &'static str, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::Root;
    use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};
    use remote::fileshare::FileshareStatus;

    use super::{FileshareDialog, GB, Screen, in_gb, limits, this_device};
    use widgets::dialog::testing::draw;

    fn dialog(cx: &mut TestAppContext) -> (Entity<FileshareDialog>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::component::init(cx);
            cx.set_reduce_motion(true);
            let hosts = cx.new(|_| crate::hosts::Hosts::for_tests(Vec::new()));
            cx.set_global(crate::hosts::HostsHandle(hosts));
        });
        let mut dialog = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(FileshareDialog::new);
            dialog = Some(view.clone());
            Root::new(view, window, cx)
        });
        draw(cx);
        (dialog.unwrap(), cx)
    }

    fn texts(dialog: &Entity<FileshareDialog>, cx: &mut VisualTestContext) -> [String; 3] {
        cx.read(|cx| {
            let Screen::Setup(setup) = &dialog.read(cx).screen else {
                panic!("not on a device's page");
            };
            [&setup.folder, &setup.max_file, &setup.trash_days]
                .map(|input| input.read(cx).value().to_string())
        })
    }

    #[gpui_kit::test]
    fn a_devices_page_starts_from_how_it_is_set_up_there(cx: &mut TestAppContext) {
        let (dialog, cx) = dialog(cx);
        assert!(cx.read(|cx| matches!(dialog.read(cx).screen, Screen::Start)));
        dialog.update_in(cx, |dialog, window, cx| {
            dialog.show_device(this_device(), window, cx);
        });
        draw(cx);
        assert_eq!(
            texts(&dialog, cx),
            ["~/.pistachio/fileshare/data", "4", "30"]
        );

        // Once the device says how it is set up, the page shows that.
        dialog.update(cx, |dialog, cx| {
            let Screen::Setup(setup) = &mut dialog.screen else {
                unreachable!()
            };
            setup.reach = Some(Ok(Some(FileshareStatus {
                id: Some("ab".repeat(32)),
                running: true,
                version: fileshare::VERSION.to_owned(),
                max_file: Some(GB / 2),
                trash_days: Some(7),
                folder: "~/Shared files".to_owned(),
                autostart: false,
            })));
            cx.notify();
        });
        draw(cx);
        assert_eq!(texts(&dialog, cx), ["~/Shared files", "0.5", "7"]);
        cx.read(|cx| {
            let Screen::Setup(setup) = &dialog.read(cx).screen else {
                unreachable!()
            };
            assert!(!setup.autostart);
        });

        // A device that can't be reached says why.
        dialog.update(cx, |dialog, cx| {
            if let Screen::Setup(setup) = &mut dialog.screen {
                setup.reach = Some(Err("no route to host".into()));
            }
            cx.notify();
        });
        draw(cx);
        dialog.update(cx, |dialog, cx| {
            dialog.back(cx);
        });
        draw(cx);
        assert!(cx.read(|cx| matches!(dialog.read(cx).screen, Screen::Start)));
    }

    #[test]
    fn reads_the_limits_as_typed() {
        assert_eq!(limits("4", "30"), Ok((4 * GB, 30)));
        assert_eq!(limits(" 0,5 GB", "7 days"), Ok((GB / 2, 7)));
        assert!(limits("", "30").is_err());
        assert!(limits("4", "0").is_err());
        assert!(limits("-1", "30").is_err());
        assert_eq!(in_gb(4 * GB), "4");
        assert_eq!(in_gb(GB / 2), "0.5");
    }
}
