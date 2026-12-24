//! Git and GitHub: how the gate works, drawn, and what the user allowed without asking.

use super::lists::{list_card, remove_button};
use super::*;

/// How the gate works, drawn: the agent's `git push` in the sandbox goes to Pistachio's gate,
/// which asks the user and does it with their keys (which never leave it) at the remote.
pub(super) fn gate_diagram(cx: &mut App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let (sandbox, gate, remote) = (palette(cx).warning, palette(cx).accent, muted);
    let node = |title, about, color| diagram_node(title, about, color, muted);
    let region = |title, about, color| diagram_region(title, about, color, muted);
    let arrow = |icon: IconName| Icon::new(icon).small().text_color(muted);
    h_flex()
        .w_full()
        .justify_center()
        .items_center()
        .gap_2()
        .py_2()
        .debug_selector(|| "gate-diagram".into())
        .child(
            region("Sandbox", "The agent's commands", sandbox)
                .child(node("git push", "Handed over", sandbox))
                .child(node("No keys here", "Gets the result only", sandbox)),
        )
        .child(arrow(IconName::ArrowRight))
        .child(
            region("Pistachio", "Outside the sandbox", gate)
                .child(node("Git gate", "Checks it, asks you", gate))
                .child(arrow(IconName::ArrowUp))
                .child(node("Your keys", "Never leave here", gate)),
        )
        .child(arrow(IconName::ArrowRight))
        .child(node("github.com", "Your remote", remote))
        .into_any_element()
}

/// A box in the page's diagrams: what it is, and a few words about it.
fn diagram_node(title: &'static str, about: &'static str, color: Hsla, muted: Hsla) -> Div {
    v_flex()
        .w(px(158.))
        .flex_none()
        .items_center()
        .gap_0p5()
        .px_3()
        .py_2()
        .rounded_lg()
        .border_1()
        .border_color(color.opacity(0.55))
        .bg(color.opacity(0.1))
        .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(title))
        .child(div().text_xs().text_color(muted).child(about))
}

/// A dashed area around boxes in the page's diagrams, named at the top.
fn diagram_region(title: &'static str, about: &'static str, color: Hsla, muted: Hsla) -> Div {
    v_flex()
        .flex_none()
        .items_center()
        .gap_2()
        .p_2()
        .rounded_xl()
        .border_1()
        .border_dashed()
        .border_color(color.opacity(0.45))
        .child(
            v_flex()
                .items_center()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color)
                        .child(title),
                )
                .child(div().text_xs().text_color(muted).child(about)),
        )
}

/// What the user allowed without asking (by answering "Always for this folder"): with their keys
/// (per project and remote, the kinds: push, fetch, …), or with `web` the websites commands may
/// reach. Each can be removed.
pub(super) fn allowed_when_asked(web: bool, cx: &mut App) -> AnyElement {
    let (rules, network) = read(cx, |s| (s.settings.gate.clone(), s.settings.network));
    if web && network == Network::On {
        return div().into_any_element();
    }
    let theme = cx.theme();
    let (muted, mono) = (theme.muted_foreground, theme.mono_font_family.clone());
    let icon = if web {
        AppIcon::Globe
    } else {
        AppIcon::GitBranch
    };
    let rows = rules
        .iter()
        .enumerate()
        .filter(|(_, rule)| rule.allow.contains(&sandbox::gate::Class::Web) == web)
        .map(|(index, rule)| {
            let kinds: Vec<&str> = rule.allow.iter().map(|class| class.label()).collect();
            h_flex()
                .w_full()
                .gap_2()
                .child(Icon::from(icon).small().text_color(muted))
                .child(
                    div()
                        .flex_none()
                        .max_w(px(260.))
                        .truncate()
                        .text_sm()
                        .font_family(mono.clone())
                        .child(rule.target.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(muted)
                        .child(match &rule.account {
                            None if web => format!("in {}", rule.project),
                            Some(account) => {
                                format!("{} as {account} · in {}", kinds.join(", "), rule.project)
                            }
                            None => format!("{} · in {}", kinds.join(", "), rule.project),
                        }),
                )
                .child(
                    remove_button(
                        SharedString::from(format!("gate-remove-{index}")),
                        format!("what {} may do without asking", rule.target),
                        cx,
                    )
                    .on_click(move |_, _, cx| {
                        change(cx, |settings| {
                            if index < settings.gate.len() {
                                settings.gate.remove(index);
                            }
                        });
                    }),
                )
                .into_any_element()
        })
        .collect();
    let footer = div()
        .w_full()
        .text_xs()
        .text_color(muted)
        .child(if web {
            widgets::i18n::t(
                "Asked the first time a conversation uses a site; \u{201c}Always\u{201d} adds it \
                 here.",
            )
        } else {
            widgets::i18n::t(
                "Asked the first time; \u{201c}Always\u{201d} adds it here. Force \
                 pushes, the default branch and signing are asked about separately.",
            )
        })
        .into_any_element();
    if web {
        list_card(
            "sandbox-sites-allowed",
            "Allowed when asked",
            "Websites commands may reach without asking, per folder.",
            rows,
            "None yet: you're asked the first time a site is used",
            footer,
            cx,
        )
    } else {
        list_card(
            "sandbox-key-uses",
            "Allowed with your keys",
            "What the agent may do with your git and GitHub logins without asking, per folder \
             and remote.",
            rows,
            "Nothing yet: the agent asks the first time it needs your keys",
            footer,
            cx,
        )
    }
}
