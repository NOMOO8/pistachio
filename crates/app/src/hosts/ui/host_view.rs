//! A saved connection's own view, from its card in Settings → SSH connections: its settings
//! in a card, each row changed on its own (a pencil on hover; click, type, Enter), pi's
//! version there, and Remove connection and Open in Terminal below.

use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use remote::{HostId, Target};

use super::edit_host::{HostEdit, config_entry};
use super::host_form::{ConfigEntry, HostFields};
use crate::app::config::AppConfig;
use crate::hosts::{HostStatus, hosts};
use widgets::{AppIcon, QuietButton as _};

pub enum HostViewEvent {
    /// New settings, to save (the connection may have to reconnect).
    Save(HostEdit),
    Remove(HostId),
    OpenTerminal(HostId),
}

/// A row that can be changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Name,
    Host,
    User,
    Port,
    Key,
}

impl Field {
    fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Host => "Host",
            Self::User => "User",
            Self::Port => "Port",
            Self::Key => "Key",
        }
    }

    fn get(self, fields: &HostFields) -> &str {
        match self {
            Self::Name => &fields.name,
            Self::Host => &fields.host,
            Self::User => &fields.user,
            Self::Port => &fields.port,
            Self::Key => &fields.identity,
        }
    }

    fn set(self, fields: &mut HostFields, value: String) {
        *match self {
            Self::Name => &mut fields.name,
            Self::Host => &mut fields.host,
            Self::User => &mut fields.user,
            Self::Port => &mut fields.port,
            Self::Key => &mut fields.identity,
        } = value;
    }

    /// What an empty value means.
    fn empty(self) -> &'static str {
        match self {
            Self::Port => "22",
            _ => "default",
        }
    }
}

pub struct HostView {
    host: HostId,
    /// The ssh config's entry the host uses, once read.
    config: Option<ConfigEntry>,
    editing: Option<(Field, Entity<InputState>)>,
    error: Option<SharedString>,
    _load: Task<()>,
    _hosts: Subscription,
    _edit: Option<Subscription>,
}

impl EventEmitter<HostViewEvent> for HostView {}

impl HostView {
    /// The view of `host`; opening it connects (quietly: no prompts) when it isn't.
    pub fn new(host: &HostId, window: &mut Window, cx: &mut App) -> Option<Entity<Self>> {
        let saved = hosts(cx).read(cx).get(host)?.clone();
        let home = cx.global::<AppConfig>().home.clone();
        let status = hosts(cx).read(cx).status(host);
        if !status.is_connected() && !status.is_busy() {
            hosts(cx).update(cx, |hosts, cx| hosts.connect_quietly(&saved.id, cx));
        }
        Some(cx.new(|cx: &mut Context<Self>| {
            let target = saved.target.clone();
            let load = cx.spawn_in(window, async move |this, cx| {
                let config = cx
                    .background_executor()
                    .spawn(async move { config_entry(target, home) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.config = config;
                    cx.notify();
                });
            });
            Self {
                host: saved.id.clone(),
                config: None,
                editing: None,
                error: None,
                _load: load,
                _hosts: cx.observe(&hosts(cx), |_, _, cx| cx.notify()),
                _edit: None,
            }
        }))
    }

    fn fields(&self, cx: &App) -> Option<HostFields> {
        let saved = hosts(cx).read(cx).get(&self.host)?.clone();
        Some(HostFields::of(
            &saved.label,
            &saved.target,
            self.config.as_ref(),
        ))
    }

    fn edit(&mut self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fields) = self.fields(cx) else {
            return;
        };
        let value = field.get(&fields).to_owned();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(field.empty())
                .default_value(value)
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        self._edit = Some(cx.subscribe_in(
            &input,
            window,
            move |this, _, event: &InputEvent, _, cx| match event {
                InputEvent::PressEnter { .. } => this.save(cx),
                InputEvent::Blur => this.cancel(cx),
                _ => {}
            },
        ));
        self.editing = Some((field, input));
        self.error = None;
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.editing = None;
        self._edit = None;
        self.error = None;
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some((field, input)) = &self.editing else {
            return;
        };
        let (field, value) = (*field, input.read(cx).value().trim().to_owned());
        let Some(saved) = hosts(cx).read(cx).get(&self.host).cloned() else {
            return;
        };
        let Some(before) = self.fields(cx) else {
            return;
        };
        if field.get(&before) == value {
            return self.cancel(cx);
        }
        let mut fields = before.clone();
        field.set(&mut fields, value);
        let home = cx.global::<AppConfig>().home.clone();
        let config = self.config.as_ref();
        let checked = fields
            .target(config, home.as_deref())
            .and_then(|(label, target)| {
                // Only the name changed, or the same place said differently: keep what is saved.
                let same = before
                    .target(config, home.as_deref())
                    .is_ok_and(|(_, initial)| initial == target);
                let target: Target = if field == Field::Name || same {
                    saved.target.clone()
                } else {
                    target
                };
                match hosts(cx).read(cx).other_with_target(&saved.id, &target) {
                    Some(other) => Err(
                        widgets::i18n::tf("“{}” already connects there.", &[&other.label.as_str()])
                            .into(),
                    ),
                    None => Ok((label, target)),
                }
            });
        match checked {
            Err(error) => {
                self.error = Some(error);
                cx.notify();
            }
            Ok((label, target)) => {
                let pi_command = saved.pi_command.clone().unwrap_or_default();
                cx.emit(HostViewEvent::Save(HostEdit::new(
                    saved.id.clone(),
                    label,
                    target,
                    pi_command,
                )));
                self.cancel(cx);
            }
        }
    }
}

/// pi's version on a host from what `pi --version` printed: its version number, or all of it.
fn version(printed: &str) -> String {
    printed
        .split_whitespace()
        .rev()
        .find(|word| {
            word.trim_start_matches('v')
                .starts_with(|c: char| c.is_ascii_digit())
        })
        .map_or_else(
            || printed.trim().to_owned(),
            |word| word.trim_start_matches('v').to_owned(),
        )
}

impl Render for HostView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hosts = hosts(cx);
        let Some(saved) = hosts.read(cx).get(&self.host).cloned() else {
            return div()
                .child(widgets::i18n::t("This connection was removed."))
                .into_any_element();
        };
        let status = hosts.read(cx).status(&self.host);
        let theme = cx.theme();
        let (muted, foreground, border, hover, mono) = (
            theme.muted_foreground,
            theme.foreground,
            theme.border,
            theme.secondary,
            theme.mono_font_family.clone(),
        );
        let failed = matches!(
            status,
            HostStatus::Failed(_) | HostStatus::NeedsTrust { .. } | HostStatus::KeyChanged
        );
        let state = match &status {
            HostStatus::Idle => widgets::i18n::t("Not connected"),
            HostStatus::Connecting => widgets::i18n::t("Connecting…"),
            _ if failed => widgets::i18n::t("Can't connect"),
            _ => widgets::i18n::t("Connected"),
        };
        let pi = match &status {
            HostStatus::Connecting | HostStatus::Installing { .. } => {
                widgets::i18n::t("Connecting…")
            }
            HostStatus::MissingPi { .. } => widgets::i18n::t("Not installed"),
            HostStatus::Connected => hosts
                .read(cx)
                .probe(&self.host)
                .and_then(|probe| probe.pi_version.as_deref())
                .map_or_else(|| widgets::i18n::t("Unknown"), version),
            _ => widgets::i18n::t("Not connected"),
        };
        let fields = HostFields::of(&saved.label, &saved.target, self.config.as_ref());

        let header = h_flex()
            .pr(px(28.))
            .gap_2p5()
            .child(Icon::from(AppIcon::Server).size(px(22.)).text_color(muted))
            .child(
                v_flex()
                    .min_w_0()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(foreground)
                            .truncate()
                            .child(saved.label.clone()),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .text_xs()
                            .text_color(muted)
                            .child(super::status_dot(Some(&status), cx))
                            .child(state),
                    ),
            );

        let value = |text: String| {
            div()
                .min_w_0()
                .truncate()
                .text_xs()
                .font_family(mono.clone())
                .text_color(foreground)
                .child(text)
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        for (index, field) in [
            Field::Name,
            Field::Host,
            Field::User,
            Field::Port,
            Field::Key,
        ]
        .into_iter()
        .enumerate()
        {
            let row = h_flex()
                .justify_between()
                .gap_3()
                .min_h(px(36.))
                .px_3p5()
                .py_1p5()
                .text_sm()
                .when(index > 0, |row| row.border_t_1().border_color(border))
                .child(div().flex_none().text_color(muted).child(field.label()));
            let editing = self
                .editing
                .as_ref()
                .filter(|(editing, _)| *editing == field)
                .map(|(_, input)| input.clone());
            rows.push(match editing {
                Some(input) => row
                    .child(div().w(px(260.)).child(Input::new(&input).small()))
                    .into_any_element(),
                None => {
                    let text = field.get(&fields);
                    let text = if text.is_empty() {
                        field.empty().to_owned()
                    } else {
                        text.to_owned()
                    };
                    let group = SharedString::from(format!("host-row-{index}"));
                    row.id(SharedString::from(format!("host-view-{}", field.label())))
                        .group(group.clone())
                        .cursor_pointer()
                        .hover(|row| row.bg(hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.edit(field, window, cx);
                        }))
                        .child(
                            h_flex().min_w_0().gap_2().child(value(text)).child(
                                div()
                                    .flex_none()
                                    .opacity(0.)
                                    .group_hover(group, |icon| icon.opacity(1.))
                                    .child(Icon::from(AppIcon::Pencil).xsmall().text_color(muted)),
                            ),
                        )
                        .into_any_element()
                }
            });
        }
        rows.push(
            h_flex()
                .justify_between()
                .gap_3()
                .min_h(px(36.))
                .px_3p5()
                .py_1p5()
                .text_sm()
                .border_t_1()
                .border_color(border)
                .child(div().text_color(muted).child(widgets::i18n::t("pi version")))
                .child(value(pi))
                .into_any_element(),
        );
        let card = v_flex()
            .mt_4()
            .rounded(px(10.))
            .border_1()
            .border_color(border)
            .overflow_hidden()
            .children(rows);
        let error = self.error.clone().map(|error| {
            div()
                .mt_2()
                .text_xs()
                .text_color(widgets::theme::palette(cx).error)
                .child(error)
        });

        let host = self.host.clone();
        let remove = Button::new("host-view-remove")
            .form_danger(cx)
            .icon(Icon::from(AppIcon::Trash))
            .label(widgets::i18n::t("Remove connection…"))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(HostViewEvent::Remove(host.clone()));
            }));
        let host = self.host.clone();
        let terminal = Button::new("host-view-terminal")
            .form_other(cx)
            .icon(IconName::SquareTerminal)
            .label(widgets::i18n::t("Open in Terminal"))
            .disabled(!status.is_connected())
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(HostViewEvent::OpenTerminal(host.clone()));
            }));
        v_flex()
            .child(header)
            .child(card)
            .children(error)
            .child(
                h_flex()
                    .mt_3p5()
                    .justify_between()
                    .child(remove)
                    .child(terminal),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::version;

    #[test]
    fn the_version_is_the_number_pi_printed() {
        assert_eq!(version("0.74.1"), "0.74.1");
        assert_eq!(version("pi v0.74.1\n"), "0.74.1");
        assert_eq!(version("fakepi 1.2.3"), "1.2.3");
        assert_eq!(version("dev build"), "dev build");
    }
}
