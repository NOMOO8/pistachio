//! SSH UI: the device status dot, the add-host dialog, the connect / folder-browser dialog,
//! the host manager, the saved connections in Settings and ssh's password / passphrase prompts.
//! The connection logic itself lives in [`crate::hosts`] and the `remote` crate.

mod add_host;
mod connect;
mod edit_host;
mod host_form;
mod host_view;
mod manage;
mod prompt;
mod saved_hosts;

pub use add_host::{AddHost, AddHostEvent};
pub use connect::{ConnectFlow, ConnectFlowEvent};
pub use edit_host::{EditHost, EditHostEvent};
pub use host_view::{HostView, HostViewEvent};
pub use manage::{ManageHosts, ManageHostsEvent};
pub use prompt::open_prompt;
pub use saved_hosts::{SavedHostAction, confirm_remove_host, open_rename_host, saved_hosts};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;

use crate::hosts::HostStatus;
use widgets::theme::palette;

/// The small status light: green connected, amber connecting / needs attention, red failed,
/// grey not connected.
pub fn status_dot(status: Option<&HostStatus>, cx: &App) -> Div {
    let colors = palette(cx);
    let color = match status {
        // `None` is "This computer": always available.
        None | Some(HostStatus::Connected) => colors.success,
        Some(
            HostStatus::Connecting
            | HostStatus::Installing { .. }
            | HostStatus::NeedsTrust { .. }
            | HostStatus::KeyChanged
            | HostStatus::MissingPi { .. },
        ) => colors.warning,
        Some(HostStatus::Failed(_)) => colors.error,
        Some(HostStatus::Idle) => cx.theme().muted_foreground.opacity(0.5),
    };
    widgets::light(color)
}

/// macOS' Local Network settings, where Pistachio is allowed to reach devices nearby.
const LOCAL_NETWORK_SETTINGS: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_LocalNetwork";

/// Why connecting to `label` failed (`message`), laid out: what happened, what to do, and a
/// "Connect again" button that runs `retry`. When the host can't be reached, ssh's reason in
/// plain words, with its own message behind "Details". When macOS blocks the local network,
/// the way to allow Pistachio, with a button to its settings.
pub fn failure_notice(
    id: impl Into<SharedString>,
    label: &str,
    message: &str,
    retry: impl Fn(&mut Window, &mut App) + 'static,
) -> widgets::Notice {
    use gpui_kit::component::Sizable as _;
    use gpui_kit::component::button::Button;
    let id: SharedString = id.into();
    let again = Button::new(SharedString::from(format!("{id}-again")))
        .small()
        .outline()
        .icon(widgets::AppIcon::RotateCcw)
        .label(widgets::i18n::t("Connect again"))
        .on_click(move |_, window, cx| retry(window, cx));
    if let Some(detail) = remote::local_network_detail(message) {
        return widgets::Notice::warning(widgets::i18n::t("macOS may be blocking the local network"))
            .icon(widgets::AppIcon::WifiOff)
            .body(widgets::i18n::tf(
                "Pistachio couldn't reach {} ({}). If it is on, allow Pistachio to \
                 find devices on your local network, then connect again.",
                &[&label, &detail],
            ))
            .path([
                widgets::i18n::t("System Settings"),
                widgets::i18n::t("Privacy & Security"),
                widgets::i18n::t("Local Network"),
                widgets::i18n::t("Pistachio on"),
            ])
            .action(
                Button::new(SharedString::from(format!("{id}-settings")))
                    .small()
                    .outline()
                    .icon(widgets::AppIcon::ExternalLink)
                    .label(widgets::i18n::t("Open Local Network settings"))
                    .on_click(|_, _, cx| cx.open_url(LOCAL_NETWORK_SETTINGS)),
            )
            .action(again);
    }
    let notice = match remote::unreachable_detail(message) {
        Some(detail) => {
            let (title, body) = unreachable_words(label, &remote::why_unreachable(detail));
            widgets::Notice::error(title).body(body).details(
                SharedString::from(format!("{id}-details")),
                detail.to_owned(),
            )
        }
        None => {
            widgets::Notice::error(widgets::i18n::tf("Couldn't connect to {}", &[&label]))
                .body(message.to_owned())
        }
    };
    notice.action(again).center_actions()
}

/// What to say when `label` can't be reached, and why: a title and what to do.
fn unreachable_words(label: &str, why: &remote::Unreachable) -> (String, String) {
    use remote::Unreachable as Why;
    let name = |host: &Option<String>| host.clone().unwrap_or_else(|| label.to_owned());
    match why {
        Why::NotFound { host } => (
            widgets::i18n::tf("Can't find {}", &[&name(host).as_str()]),
            widgets::i18n::t(
                "Your Mac can't look up this address. If the device is on a VPN or another \
                 network, connect to it first.",
            ),
        ),
        Why::NoAnswer { host } => (
            widgets::i18n::tf("{} didn't answer", &[&name(host).as_str()]),
            widgets::i18n::t(
                "It may be off, asleep, or on another network. Check that it's on, and that \
                 you're on its network or VPN.",
            ),
        ),
        Why::Refused { host } => (
            widgets::i18n::tf("SSH isn't open on {}", &[&name(host).as_str()]),
            widgets::i18n::t(
                "The device answered, but nothing on it takes SSH connections. Check that \
                 SSH (Remote Login on a Mac) is turned on.",
            ),
        ),
        Why::NoRoute { host } => (
            widgets::i18n::tf("No way to reach {}", &[&name(host).as_str()]),
            widgets::i18n::t(
                "Your Mac has no network path to it. Check your connection, or connect to \
                 its network or VPN first.",
            ),
        ),
        Why::Closed { host } => (
            widgets::i18n::tf("{} closed the connection", &[&name(host).as_str()]),
            widgets::i18n::t(
                "It hung up before SSH could start. It may be busy or turning connections \
                 away; try again in a moment.",
            ),
        ),
        Why::Other => (
            widgets::i18n::tf("Couldn't connect to {}", &[&label]),
            widgets::i18n::t("Pistachio couldn't reach it."),
        ),
    }
}

/// A one-line explanation of a status, for tooltips.
pub fn status_text(status: &HostStatus) -> SharedString {
    match status {
        HostStatus::Idle => widgets::i18n::t("Not connected").into(),
        HostStatus::Connecting => widgets::i18n::t("Connecting…").into(),
        HostStatus::Connected => widgets::i18n::t("Connected").into(),
        HostStatus::NeedsTrust { .. } => {
            widgets::i18n::t("Unknown host key: confirm it to connect").into()
        }
        HostStatus::Installing { step } => {
            widgets::i18n::tf("Setting up pi: {}…", &[&step.to_string().as_str()]).into()
        }
        HostStatus::KeyChanged => widgets::i18n::t("The host key has changed: check it to connect").into(),
        HostStatus::MissingPi { error: None } => {
            widgets::i18n::t("Connected; pi will be installed when you use it").into()
        }
        HostStatus::MissingPi { error: Some(error) } => error.clone(),
        HostStatus::Failed(message) => message.clone(),
    }
}

#[cfg(test)]
mod tests {
    use remote::Unreachable;

    #[test]
    fn says_why_a_host_could_not_be_reached() {
        let host = Some("dgx.example.com".to_owned());
        let (title, body) =
            super::unreachable_words("spark", &Unreachable::NotFound { host: host.clone() });
        assert_eq!(title, "Can't find dgx.example.com");
        assert!(body.contains("VPN"), "{body}");
        let (title, _) = super::unreachable_words("spark", &Unreachable::NoAnswer { host: None });
        assert_eq!(title, "spark didn't answer");
        let (title, _) = super::unreachable_words("spark", &Unreachable::Refused { host });
        assert_eq!(title, "SSH isn't open on dgx.example.com");
    }
}
