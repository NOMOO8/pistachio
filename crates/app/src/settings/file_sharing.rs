//! Settings → File sharing: the Google account shared projects in Drive sync through, and every
//! place file sharing is set up on one's own devices (this computer and the saved SSH hosts),
//! each with whether it runs, where its files are kept and the projects one shares from it.

use gpui_kit::component::button::Button;
use gpui_kit::component::setting::{SettingGroup, SettingItem, SettingPage};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::*;

use super::view::{SettingsEvent, SettingsView};
use crate::hosts::ui::SavedHostAction;
use crate::projects::file_servers::{FileServers, Look, Place, projects_at, summary};
use widgets::{AppIcon, FadingText, QuietButton as _};

pub(super) fn page(weak: &WeakEntity<SettingsView>) -> SettingPage {
    let weak = weak.clone();
    SettingPage::new(widgets::i18n::t("Projects & file sharing"))
        .icon(AppIcon::Share)
        .topics([
            "collaborate",
            "collaboration",
            "team",
            "colleagues",
            "coworkers",
            "friends",
            "people",
            "invite",
            "members",
            "sync",
            "cloud",
            "folder",
            "family",
            "partner",
            "boss",
            "share",
            "classmates",
            "roommate",
            "students",
            "group",
            "shared",
            "sharing",
            "together",
            "coauthor",
            "partners",
            "guest",
            "workspace",
            "teammate",
            "access",
            "OneDrive",
            "Dropbox",
        ])
        .description(widgets::i18n::t(
            "Shared projects keep their files on a device of yours, or in your Google Drive.",
        ))
        .group(
            SettingGroup::new()
                .title(widgets::i18n::t("On your devices"))
                .about("This computer and your saved SSH connections, with file sharing on or off.")
                .topics([
                    "ssh",
                    "remote",
                    "server",
                    "host",
                    "machine",
                    "laptop",
                    "NAS",
                    "storage",
                    "disk",
                    "sync",
                    "home",
                    "Synology",
                    "home server",
                    "hosting",
                    "host files",
                    "Mac mini",
                    "always on",
                    "peer",
                ])
                .item(SettingItem::render(move |_, _, cx| servers(&weak, cx))),
        )
        .group(
            SettingGroup::new()
                .title(widgets::i18n::t("Google Drive"))
                .search_title("Google account")
                .about(super::view::GOOGLE_ACCOUNT_ABOUT)
                .keywords([
                    "google", "sign in", "sign out", "log out", "account", "drive",
                ])
                .topics([
                    "login",
                    "password",
                    "credentials",
                    "cloud",
                    "backup",
                    "Dropbox",
                    "email",
                    "Gmail",
                    "storage",
                    "log in",
                    "gdrive",
                    "OneDrive",
                    "iCloud",
                    "Google login",
                    "Workspace",
                ])
                .item(SettingItem::render(|_, window, cx| {
                    super::view::google_account(window, cx)
                })),
        )
}

/// This computer and every saved SSH host, a card each (drawn like the connected models): a
/// host's opens its view; this computer's opens the folder its shared files are kept in.
fn servers(weak: &WeakEntity<SettingsView>, cx: &mut App) -> AnyElement {
    // Asked once the page shows (and again on Refresh).
    cx.defer(|cx| FileServers::ask_all(cx, false));
    let hosts = crate::hosts::hosts(cx);
    let places: Vec<(Place, String, bool)> =
        std::iter::once((None, widgets::i18n::t("This computer"), true))
            .chain(hosts.read(cx).hosts().iter().map(|host| {
                let connected = hosts.read(cx).status(&host.id).is_connected();
                (Some(host.id.clone()), host.label.clone(), connected)
            }))
            .collect();
    let looking = places
        .iter()
        .any(|(place, ..)| matches!(FileServers::look(cx, place), Some(Look::Looking)));
    let rows: Vec<AnyElement> = places
        .into_iter()
        .map(|(place, label, connected)| server_row(place, &label, connected, weak, cx))
        .collect();
    let accent = widgets::theme::palette(cx).accent_icon;
    v_flex()
        .w_full()
        .gap_2()
        .children(rows)
        .child(
            widgets::buttons().child(
                Button::new("file-sharing-refresh")
                    .form_other(cx)
                    .icon(Icon::from(IconName::Redo).text_color(accent))
                    .label(if looking {
                        widgets::i18n::t("Looking…")
                    } else {
                        widgets::i18n::t("Refresh")
                    })
                    .on_click(|_, _, cx| FileServers::ask_all(cx, true)),
            ),
        )
        .into_any_element()
}

fn server_row(
    place: Place,
    label: &str,
    connected: bool,
    weak: &WeakEntity<SettingsView>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let palette = widgets::theme::palette(cx);
    let look = FileServers::look(cx, &place);
    let projects = projects_at(cx, &place);
    let line = summary(look.as_ref(), connected, projects.len());
    let (light, state) = match &look {
        Some(Look::Found(Some(found))) if found.running => {
            (Some(palette.success), widgets::i18n::t("Running"))
        }
        Some(Look::Found(Some(_))) => (Some(muted), widgets::i18n::t("Paused")),
        Some(Look::Found(None)) => (None, String::new()),
        Some(Look::Failed(_)) => (Some(palette.error), widgets::i18n::t("Unreachable")),
        Some(Look::Looking) | None => (None, String::new()),
    };
    let folder = match &look {
        Some(Look::Found(Some(found))) if place.is_none() => Some(found.folder.clone()),
        _ => None,
    };
    let icon = if place.is_none() {
        Icon::from(AppIcon::Laptop)
    } else {
        Icon::from(AppIcon::Server)
    };
    let key = place
        .as_ref()
        .map_or_else(|| "this-computer".to_owned(), |host| host.0.clone());
    let detail = if projects.is_empty() {
        line
    } else {
        format!("{line}: {}", projects.join(", "))
    };
    let open = {
        let weak = weak.clone();
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| match (&place, &folder) {
            (Some(host), _) => {
                let host = host.clone();
                let _ = weak.update(cx, |_, cx| {
                    cx.emit(SettingsEvent::Host(SavedHostAction::FileSharing(host)));
                });
            }
            (None, Some(folder)) => {
                let path = crate::projects::hosted::expand_home(folder);
                cx.reveal_path(&path);
            }
            (None, None) => {}
        }
    };
    Button::new(SharedString::from(format!("file-server:{key}")))
        .choice_card(false, cx)
        .accessibility_label(format!("{label}, {detail}"))
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .gap_2p5()
                .child(icon.text_color(muted))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .items_start()
                        .child(FadingText::new(label.to_owned()))
                        .child(
                            div()
                                .w_full()
                                .text_xs()
                                .font_weight(FontWeight::NORMAL)
                                .text_color(muted)
                                .child(FadingText::new(detail)),
                        ),
                )
                .children(light.map(|color| {
                    h_flex()
                        .flex_none()
                        .gap_1p5()
                        .text_xs()
                        .text_color(muted)
                        .child(div().size(px(7.)).rounded_full().bg(color))
                        .child(state)
                }))
                .child(Icon::new(IconName::ChevronRight).text_color(muted).small()),
        )
        .on_click(open)
        .into_any_element()
}
