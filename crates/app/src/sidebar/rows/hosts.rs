//! An SSH host's header in Code, and the account row.

use super::project::face_hue;
use super::*;

/// A full-width action at the top of the sidebar ("Skills", "New chat"): icon and label
/// aligned with the session rows below.
/// The Google account at the bottom of the sidebar, centered: its face and name (its address
/// as the tooltip), and Log out while hovered, which hides its shared projects until it signs
/// in again. Signed out (`None`), a Sign in with Google button.
pub(in crate::sidebar) fn account_row(
    account: Option<&google::Account>,
    signing_in: bool,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let theme = cx.theme();
    let (muted, hover_bg, dark) = (
        theme.muted_foreground,
        theme.secondary_hover,
        theme.mode.is_dark(),
    );
    let Some(account) = account else {
        // Signed out: a button to sign in (or to stop waiting for the browser).
        let (label, tip) = if signing_in {
            (
                widgets::i18n::t("Signing in\u{2026}"),
                widgets::i18n::t("Cancel sign-in"),
            )
        } else {
            (
                widgets::i18n::t("Sign in with Google"),
                widgets::i18n::t("Share projects with others through your Google Drive"),
            )
        };
        return Button::new("account-sign-in")
            .quiet_outline(AppIcon::GoogleG, cx)
            .icon(Icon::from(AppIcon::GoogleG).text_color(muted))
            .w_full()
            .h(px(30.))
            .mb_1()
            .label(label)
            .tooltip(tip)
            .on_click(move |_, _, cx| {
                if signing_in {
                    crate::projects::google::Google::cancel_sign_in(cx);
                } else {
                    crate::projects::google::Google::sign_in(cx);
                }
            })
            .into_any_element();
    };
    let name = account.label().to_owned();
    let initial: String = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect());
    // Colored like the account's face under a shared project.
    let hue = face_hue(&account.email.to_lowercase());
    let email = SharedString::from(account.email.clone());
    h_flex()
        .id("account")
        .group("account")
        .relative()
        .w_full()
        .h(px(30.))
        .px_8()
        .gap_2()
        .justify_center()
        .rounded_md()
        .hover(move |style| style.bg(hover_bg))
        .tooltip(move |window, cx| {
            component::tooltip::Tooltip::new(email.clone()).build(window, cx)
        })
        .child(
            div()
                .flex_none()
                .size(px(21.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.))
                .line_height(px(21.))
                .font_weight(FontWeight::SEMIBOLD)
                .bg(hsla(hue, 0.55, if dark { 0.35 } else { 0.85 }, 1.))
                .text_color(hsla(hue, 0.6, if dark { 0.88 } else { 0.28 }, 1.))
                .child(initial),
        )
        .child(
            div()
                .min_w_0()
                .text_sm()
                .text_color(muted)
                .truncate()
                .child(name),
        )
        .child(
            // Only shown while the row is hovered (transparent, so it can still be pressed by
            // screen readers and Voice Control).
            h_flex()
                .absolute()
                .top_0()
                .bottom_0()
                .right_1()
                .items_center()
                .opacity(0.)
                .group_hover("account", |style| style.opacity(1.))
                .child(
                    Button::new("log-out")
                        .quiet(cx)
                        .xsmall()
                        .icon(Icon::from(AppIcon::LogOut))
                        .accessibility_label(widgets::i18n::t("Log out"))
                        .tooltip(widgets::i18n::t("Log out"))
                        .on_click(|_, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            crate::projects::google::Google::sign_out(cx);
                        }),
                ),
        )
        .into_any_element()
}

/// An SSH host's header in Code mode: chevron, status dot, name, session count; on hover
/// "+" (new session on the host) and refresh, or "Connect" when it is not connected.
pub(in crate::sidebar) fn host_row(
    host: &HostId,
    label: String,
    status: &crate::hosts::HostStatus,
    count: usize,
    open: bool,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (foreground, muted, hover_bg) = (
        theme.foreground,
        theme.muted_foreground,
        theme.secondary_hover,
    );
    let key = host.0.clone();
    let tooltip: SharedString =
        format!("{label}: {}", crate::hosts::ui::status_text(status)).into();
    let (toggle, new_on, refresh) = (host.clone(), host.clone(), host.clone());
    let connected = status.is_connected();
    h_flex()
        .id(ElementId::Name(format!("host:{key}").into()))
        .role(Role::Button)
        .aria_label(tooltip.clone())
        .aria_expanded(open)
        .group("host-row")
        .relative()
        .w_full()
        .h(px(30.))
        .mt_2()
        .gap_1p5()
        .px_2()
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(hover_bg))
        .tooltip(move |window, cx| {
            component::tooltip::Tooltip::new(tooltip.clone()).build(window, cx)
        })
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_host(&toggle, cx)))
        .child(
            Icon::new(if open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .xsmall()
            .text_color(muted),
        )
        .child(Icon::new(IconName::Globe).small().text_color(muted))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(foreground)
                .child(label),
        )
        .child(crate::hosts::ui::status_dot(Some(status), cx))
        .child(div().flex_1())
        .child(
            div()
                .flex_none()
                .text_xs()
                .text_color(muted)
                .child(count.to_string()),
        )
        .child(
            h_flex()
                .absolute()
                .top_0()
                .bottom_0()
                .right_1()
                .items_center()
                .pl_2()
                .bg(hover_bg)
                .opacity(0.)
                .group_hover("host-row", |style| style.opacity(1.))
                .when(connected, |this| {
                    this.child(
                        Button::new(ElementId::Name(format!("refresh-host:{key}").into()))
                            .quiet(cx)
                            .xsmall()
                            .icon(IconName::RefreshCw)
                            .accessibility_label(widgets::i18n::t("Refresh sessions"))
                            .tooltip(widgets::i18n::t("Refresh sessions"))
                            .on_click(cx.listener(move |_, _, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                                let host = refresh.clone();
                                crate::hosts::hosts(cx)
                                    .update(cx, |hosts, cx| hosts.refresh_sessions(&host, cx));
                            })),
                    )
                })
                .child(
                    Button::new(ElementId::Name(format!("new-on:{key}").into()))
                        .quiet(cx)
                        .xsmall()
                        .icon(if connected {
                            IconName::Plus
                        } else {
                            IconName::Globe
                        })
                        .accessibility_label(if connected {
                            widgets::i18n::t("New session on this host")
                        } else {
                            widgets::i18n::t("Connect")
                        })
                        .tooltip(if connected {
                            widgets::i18n::t("New session on this host")
                        } else {
                            widgets::i18n::t("Connect")
                        })
                        .on_click(cx.listener(move |_, _, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            cx.emit(SidebarEvent::ConnectHost(new_on.clone()));
                        })),
                ),
        )
}
