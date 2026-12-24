//! Internet: which websites commands may reach.

use super::lists::{add_button, list_card, remove_button};
use super::*;

/// A choice that is on or off: an icon and a word, green while on.
fn chip(id: SharedString, icon: Icon, label: &'static str, on: bool, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let (green, muted, hover) = (
        palette(cx).accent,
        theme.muted_foreground,
        theme.secondary_hover,
    );
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded_md()
        .border_1()
        .text_xs()
        .cursor_pointer()
        .map(|this| {
            if on {
                this.bg(green.opacity(0.16))
                    .border_color(green.opacity(0.55))
                    .text_color(green)
            } else {
                this.border_color(transparent_black())
                    .text_color(muted)
                    .hover(move |style| style.bg(hover))
            }
        })
        .child(icon.xsmall())
        .child(label)
}

/// None, All or Custom, side by side.
pub(super) fn network_choice(cx: &mut App) -> AnyElement {
    let (network, blockable) = read(cx, |s| {
        (
            s.settings.network,
            s.status.as_ref().is_none_or(|status| status.network),
        )
    });
    let theme = cx.theme();
    let warning = palette(cx).warning;
    let option = |value: Network, icon: Icon, label: &'static str| {
        chip(
            SharedString::from(format!("network-{label}")),
            icon,
            label,
            network == value,
            cx,
        )
        .px_2p5()
        .py_1()
        .text_sm()
        .on_click(move |_, _, cx| change(cx, |settings| settings.network = value))
    };
    let description = match network {
        Network::Off => widgets::i18n::t(
            "Commands reach a website only once you allow it: the first time one is used, you're \
             asked in the conversation. Tools that don't use a proxy get none (most do: curl, git, \
             npm, pip, cargo).",
        ),
        Network::On => widgets::i18n::t("Commands can reach every website."),
        Network::Custom => widgets::i18n::t(
            "Commands reach the websites below without asking; for others you're asked in the \
             conversation. Tools that don't use a proxy get none (most do: curl, git, npm, pip, \
             cargo).",
        ),
    };
    v_flex()
        .w_full()
        .gap_1p5()
        .py_1()
        .child(
            h_flex()
                .w_full()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .child(widgets::i18n::t("Allowed websites")),
                )
                .child(
                    h_flex()
                        .flex_none()
                        .gap_1()
                        .child(option(Network::Off, Icon::from(AppIcon::GlobeOff), "None"))
                        .child(option(Network::On, Icon::from(AppIcon::Globe), "All"))
                        .child(option(
                            Network::Custom,
                            Icon::from(AppIcon::GlobeLock),
                            "Custom",
                        )),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(description),
        )
        .when(network != Network::On && !blockable, |this| {
            this.child(div().text_xs().text_color(warning).child(if cfg!(windows) {
                widgets::i18n::t(
                    "Windows can't limit the network for the sandbox: commands can reach any site.",
                )
            } else {
                widgets::i18n::t("This system can't limit the network (Landlock needs Linux 6.7).")
            }))
        })
        .into_any_element()
}

/// With a limited network: the allowed sites, and a field that checks an address as it is typed.
pub(super) fn sites(input: &Entity<InputState>, window: &mut Window, cx: &mut App) -> AnyElement {
    let (network, sites, check) = read(cx, |s| {
        (
            s.settings.network,
            s.settings.sites.clone(),
            s.site_check.clone(),
        )
    });
    if network != Network::Custom {
        return div().into_any_element();
    }
    let theme = cx.theme();
    let (muted, mono, border) = (
        theme.muted_foreground,
        theme.mono_font_family.clone(),
        theme.border,
    );
    let (success, warning, error) = (palette(cx).success, palette(cx).warning, palette(cx).error);
    let rows = sites
        .iter()
        .enumerate()
        .map(|(index, label)| {
            let (host, subdomains) = match label.strip_suffix("/*") {
                Some(host) => (host.to_owned(), true),
                None => (label.clone(), false),
            };
            h_flex()
                .w_full()
                .gap_2()
                .child(Icon::new(IconName::Globe).small().text_color(muted))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_family(mono.clone())
                        .child(host),
                )
                .when(subdomains, |this| {
                    this.child(
                        div()
                            .flex_none()
                            .px_1p5()
                            .rounded_md()
                            .border_1()
                            .border_color(border)
                            .text_xs()
                            .text_color(muted)
                            .child(widgets::i18n::t("and subdomains")),
                    )
                })
                .child(div().flex_1())
                .child(
                    remove_button(
                        SharedString::from(format!("site-remove-{index}")),
                        label.clone(),
                        cx,
                    )
                    .on_click(move |_, _, cx| {
                        change(cx, |settings| {
                            if index < settings.sites.len() {
                                settings.sites.remove(index);
                            }
                        });
                    }),
                )
                .into_any_element()
        })
        .collect();

    // What the field holds, checked as it is typed.
    let text = input.read(cx).value().to_string();
    let parsed = (!text.trim().is_empty()).then(|| sandbox::sites::parse(&text));
    let verdict: Option<(IconName, Hsla, String)> = match &parsed {
        None => None,
        Some(Err(why)) => Some((IconName::CircleX, error, why.clone())),
        Some(Ok(parsed)) => {
            let allows = if parsed.site.subdomains {
                widgets::i18n::tf(
                    "Allows {} and its subdomains",
                    &[&parsed.site.host.as_str()],
                )
            } else {
                widgets::i18n::tf("Allows {}", &[&parsed.site.host.as_str()])
            };
            let found = check
                .as_ref()
                .filter(|check| check.host == parsed.site.host)
                .and_then(|check| check.found);
            Some(match (found, &parsed.note) {
                (Some(false), _) => (
                    IconName::TriangleAlert,
                    warning,
                    format!("No site by that name answers (typo?). {allows}."),
                ),
                (_, Some(note)) => (IconName::Info, warning, format!("{note}.")),
                (None, None) => (
                    IconName::LoaderCircle,
                    muted,
                    format!("{allows} · checking…"),
                ),
                (Some(true), None) => (IconName::CircleCheck, success, format!("{allows}.")),
            })
        }
    };
    let valid = matches!(parsed, Some(Ok(_)));
    let field = input.clone();
    let add = add_button("site-add", "Add the site")
        .disabled(!valid)
        .on_click(move |_, window, cx| add_site(&field, window, cx));
    let _ = window;
    let footer = v_flex()
        .w_full()
        .gap_1p5()
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .child(div().flex_1().child(Input::new(input).small()))
                .child(add),
        )
        .when_some(verdict, |this, (icon, color, text)| {
            this.child(
                h_flex()
                    .gap_1p5()
                    .text_xs()
                    .text_color(color)
                    .debug_selector(|| "site-verdict".into())
                    .child(Icon::new(icon).xsmall())
                    .child(text),
            )
        })
        .into_any_element();
    list_card(
        "sandbox-sites",
        "Websites",
        "A website is allowed as a whole: pages can't be told apart over HTTPS. Add /* for its \
         subdomains too, like github.com/* for api.github.com.",
        rows,
        "No websites yet: commands reach none",
        footer,
        cx,
    )
}

/// Adds what the allowlist's field holds and empties it.
pub(in crate::settings) fn add_site(input: &Entity<InputState>, window: &mut Window, cx: &mut App) {
    let text = input.read(cx).value().to_string();
    let added = security(cx).update(cx, |s, cx| s.add_site(&text, cx));
    if added.is_ok() {
        input.update(cx, |input, cx| input.set_value("", window, cx));
    }
}
