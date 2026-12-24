//! Settings → Tools: the tools the model gets in chats and in Code sessions on this computer,
//! as pi describes them to it, how much of the model's context they take, switches for the
//! optional ones, and the text of Pistachio's own tools to edit. pi is asked when the page is
//! first shown after Settings opens (see [`pi_config::tools`]): a pi that keeps no session,
//! launched like a conversation of each mode, reports them and quits.

mod catalog;
mod context_meter;
#[cfg(test)]
mod tests;
mod texts;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::setting::{SettingGroup, SettingItem, SettingPage};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_config::tools::{CHARS_PER_TOKEN, OPTIONAL_CODE_TOOLS, Text, Texts, Tool, parse};
use pi_rpc::ClientEvent;
use pi_rpc::protocol::ExtensionUiMethod;
use pi_sessions::Mode;

use crate::app::config::AppConfig;
use crate::app::settings::AppSettings;
use widgets::AppIcon;
use widgets::theme::palette;

pub(super) use catalog::tool_catalog;
use catalog::{
    Listing, Offer, Switches, list, mode_id, offer, order, origin, ours, sandbox_on, summary,
    tokens,
};
use context_meter::{dot, meter, shades};
use texts::{editable_text, model_text};

pub(super) fn page() -> SettingPage {
    SettingPage::new(widgets::i18n::t("Tools"))
        .icon(AppIcon::Wrench)
        .topics([
            "function",
            "capability",
            "ability",
            "plugin",
            "addon",
            "extension",
            "MCP",
            "tokens",
            "cost",
            "MCP server",
            "plugins",
            "browser",
            "integrations",
            "overhead",
            "add a tool",
            "remove a tool",
            "descriptions",
        ])
        .description(widgets::i18n::t(
            "What the model can use in each mode, and how much of its context that takes: every \
             tool's description goes along with each message. Changes apply to conversations \
             started afterwards.",
        ))
        .group(
            SettingGroup::new()
                .title(widgets::i18n::t("Chat"))
                .topics([
                    "web search",
                    "calculator",
                    "image",
                    "function",
                    "enable",
                    "disable",
                    "browse",
                    "internet",
                    "switch off",
                    "remove",
                    "disable Python",
                ])
                .description(widgets::i18n::t(
                    "No file or shell tools: chats cannot touch your computer.",
                ))
                .item(
                    SettingItem::render(|_, window, cx| section(Mode::Chat, window, cx)).keywords(
                        [
                            "python",
                            "generate_image",
                            "web_search",
                            "web_fetch",
                            "chat",
                            "tokens",
                            "context",
                        ],
                    ),
                ),
        )
        .group(
            SettingGroup::new()
                .title(widgets::i18n::t("Code"))
                .topics([
                    "shell",
                    "terminal",
                    "console",
                    "command line",
                    "file",
                    "programming",
                    "plugin",
                    "addon",
                    "extension",
                    "MCP",
                    "enable",
                    "disable",
                    "commands",
                    "files",
                    "search files",
                    "switch off",
                    "remove",
                    "create files",
                    "run commands",
                ])
                .description(widgets::i18n::t(
                    "pi's tools and your extensions', in sessions on this computer. The optional \
                     ones are off until you turn them on; the sandbox checks them like read. \
                     request_user_help is offered only while the sandbox is on, and \
                     generate_image needs a model from Settings → Image generation.",
                ))
                .item(
                    SettingItem::render(|_, window, cx| section(Mode::Code, window, cx)).keywords(
                        [
                            "read",
                            "bash",
                            "edit",
                            "write",
                            "grep",
                            "find",
                            "ls",
                            "codemode",
                            "request_user_help",
                            "help",
                            "generate_image",
                            "image",
                            "sandbox",
                            "extension",
                            "code",
                            "tokens",
                            "context",
                        ],
                    ),
                ),
        )
}

/// A mode's tools: the context meter, a row per tool, then the ones pi has but leaves out.
fn section(mode: Mode, window: &mut Window, cx: &mut App) -> AnyElement {
    let catalog = tool_catalog(cx);
    catalog.update(cx, |catalog, cx| catalog.ask(cx));
    let code_tools = crate::pi::session::code_tools(cx);
    let switches = Switches {
        python: python_tool::enabled(&cx.global::<AppConfig>().python_dir),
        code_tools: &code_tools,
        help: crate::pi::session::help_tool(cx),
        sandbox: sandbox_on(cx),
        images: image_gen::chat_enabled(&cx.global::<AppConfig>().images_dir),
    };
    let app_dir = pi_sessions::app_dir();
    let listing = match mode {
        Mode::Chat => catalog.read(cx).chat.clone(),
        Mode::Code => catalog.read(cx).code.clone(),
    };
    let note = |text: String, color: Hsla| {
        div()
            .py_2()
            .text_xs()
            .text_color(color)
            .child(text)
            .into_any_element()
    };
    let tools = match listing {
        Listing::Asking => return note(widgets::i18n::t("Asking pi…"), cx.theme().muted_foreground),
        Listing::Failed(error) => return note(error, palette(cx).warning),
        Listing::Listed(tools) => tools,
    };
    let mut shown: Vec<(&Tool, Offer)> = Vec::new();
    let mut left_out = Vec::new();
    for tool in &tools {
        match offer(mode, tool, &switches) {
            Some(offer) => shown.push((tool, offer)),
            None => left_out.push(tool.name.as_str()),
        }
    }
    shown.sort_by_key(|(tool, offer)| order(tool, *offer));
    let colors = shades(&shown, cx);
    // The fields of the tools being edited.
    let editing = catalog.read(cx).editing.clone();
    let editors: HashMap<String, (Entity<TextareaState>, Entity<TextareaState>)> = shown
        .iter()
        .filter(|(tool, _)| editing.contains(&tool.name))
        .map(|(tool, _)| {
            catalog.update(cx, |catalog, cx| {
                let editor = catalog.editor(tool, window, cx);
                (
                    tool.name.clone(),
                    (editor.description.clone(), editor.guidelines.clone()),
                )
            })
        })
        .collect();
    let catalog = catalog.read(cx);
    let theme = cx.theme();
    v_flex()
        .w_full()
        .gap_2()
        .child(meter(mode, &shown, &colors, cx))
        .child(
            v_flex()
                .w_full()
                .when(shown.is_empty(), |this| {
                    this.child(note(
                        widgets::i18n::t("No tools: the model can only answer."),
                        theme.muted_foreground,
                    ))
                })
                .children(shown.iter().zip(&colors).enumerate().map(
                    |(index, ((tool, offer), color))| {
                        let expanded = catalog.open.contains(&(mode, tool.name.clone()));
                        let edit = editors
                            .get(&tool.name)
                            .map(|(description, guidelines)| Edit {
                                description: description.clone(),
                                guidelines: guidelines.clone(),
                            });
                        row(
                            &RowInfo {
                                mode,
                                index,
                                offer: *offer,
                                color: *color,
                                expanded,
                                origin: origin(tool, app_dir.as_deref()),
                                editable: ours(tool, app_dir.as_deref()),
                                changed: catalog.texts.contains_key(&tool.name),
                            },
                            tool,
                            edit,
                            cx,
                        )
                    },
                )),
        )
        .when(!left_out.is_empty() && mode == Mode::Code, |this| {
            this.child(note(
                widgets::i18n::tf(
                    "pi also has {}, which Code sessions don't offer.",
                    &[&list(&left_out).as_str()],
                ),
                theme.muted_foreground,
            ))
        })
        .into_any_element()
}

/// What a row shows besides its tool.
struct RowInfo {
    mode: Mode,
    index: usize,
    offer: Offer,
    color: Hsla,
    expanded: bool,
    origin: String,
    /// One of Pistachio's tools: its text can be edited.
    editable: bool,
    /// Its text was edited: it differs from the tool's own.
    changed: bool,
}

/// The fields of a Pistachio tool's text, while it is edited.
struct Edit {
    description: Entity<TextareaState>,
    guidelines: Entity<TextareaState>,
}

/// A tool: its name, where it comes from, its share of the context and its switch; our
/// summary; and, opened, exactly what the model is told (to edit, for Pistachio's tools).
fn row(info: &RowInfo, tool: &Tool, edit: Option<Edit>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (muted, mono) = (theme.muted_foreground, theme.mono_font_family.clone());
    let off = info.offer.off();
    let tag = |text: String, color: Hsla| {
        div()
            .flex_none()
            .px_1p5()
            .rounded_sm()
            .border_1()
            .border_color(theme.border)
            .text_xs()
            .text_color(color)
            .child(text)
    };
    let mode = info.mode;
    let name = tool.name.clone();
    let disclosure = h_flex()
        .id(SharedString::from(format!(
            "tool-text-{}-{}",
            mode_id(mode),
            tool.name
        )))
        .gap_1()
        .text_xs()
        .text_color(muted)
        .cursor_pointer()
        .hover(|style| style.text_color(theme.foreground))
        .child(
            Icon::new(if info.expanded {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .xsmall(),
        )
        .child(widgets::i18n::t("What the model sees"))
        .on_click({
            let name = name.clone();
            move |_, _, cx| {
                tool_catalog(cx).update(cx, |catalog, cx| catalog.toggle_open(mode, &name, cx));
            }
        });
    let switch = info.offer.switch().map(|on| {
        widgets::hover_switch(
            SharedString::from(format!("tool-switch-{}-{}", mode_id(mode), tool.name)),
            on,
            {
                let name = name.clone();
                move |on, window, cx| switch_tool(mode, &name, on, window, cx)
            },
            Some(widgets::i18n::tf("Offer {} to the model", &[&tool.name.as_str()]).into()),
            cx,
        )
    });
    let size = if off {
        widgets::i18n::t("off")
    } else {
        widgets::i18n::tf("≈ {} tokens", &[&tokens(tool.context_chars()).as_str()])
    };
    let dimmed = |color: Hsla| if off { color.opacity(0.55) } else { color };
    v_flex()
        .w_full()
        .gap_1()
        .py_3()
        .when(info.index > 0, |this| {
            this.border_t_1().border_color(theme.border)
        })
        .debug_selector({
            let name = tool.name.clone();
            move || format!("tool-{name}")
        })
        .child(
            h_flex()
                .w_full()
                .items_start()
                .gap_3()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(
                            h_flex()
                                .gap_2()
                                .child(dot(info.color, info.offer, cx))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_family(mono)
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(dimmed(theme.foreground))
                                        .child(tool.name.clone()),
                                )
                                .child(tag(info.origin.clone(), muted))
                                .when(info.offer == Offer::WithWebSearch, |this| {
                                    this.child(tag(
                                        widgets::i18n::t("While web search is on"),
                                        palette(cx).accent,
                                    ))
                                })
                                .when(matches!(info.offer, Offer::WithSandbox { .. }), |this| {
                                    this.child(tag(
                                        widgets::i18n::t("While the sandbox is on"),
                                        palette(cx).accent,
                                    ))
                                })
                                .when(info.changed, |this| {
                                    this.child(tag(widgets::i18n::t("Edited"), palette(cx).warning))
                                }),
                        )
                        .child(
                            div()
                                .pl(px(16.))
                                .text_sm()
                                .text_color(dimmed(theme.foreground))
                                .child(summary(tool)),
                        )
                        .child(div().pl(px(16.)).pt_0p5().child(disclosure)),
                )
                // The size, and under it the switch.
                .child(
                    v_flex()
                        .flex_none()
                        .items_end()
                        .gap_1p5()
                        .child(div().text_xs().text_color(muted).child(size))
                        .children(switch),
                ),
        )
        .when(info.expanded, |this| {
            let text = match edit {
                Some(edit) => editable_text(mode, tool, edit, info.changed, cx),
                None => model_text(tool, info.editable.then_some(mode), cx),
            };
            this.child(div().pl(px(16.)).child(text))
        })
        .into_any_element()
}

/// Turns Python or `generate_image` (chats), an optional Code tool or `request_user_help` on or
/// off. `generate_image` turned on without a model offers one.
fn switch_tool(mode: Mode, name: &str, on: bool, window: &mut Window, cx: &mut App) {
    match mode {
        Mode::Chat if name == image_gen::TOOL => {
            let dir = cx.global::<AppConfig>().images_dir.clone();
            if let Err(error) = image_gen::set_chat_enabled(&dir, on) {
                log::warn!(
                    "could not save the image tool setting in {}: {error}",
                    dir.display()
                );
            }
            tool_catalog(cx).update(cx, |_, cx| cx.notify());
        }
        Mode::Chat => {
            let dir = cx.global::<AppConfig>().python_dir.clone();
            if let Err(error) = python_tool::set_enabled(&dir, on) {
                log::warn!(
                    "could not save the Python setting in {}: {error}",
                    dir.display()
                );
            }
            tool_catalog(cx).update(cx, |_, cx| cx.notify());
        }
        Mode::Code if name == sandbox::help::TOOL => {
            AppSettings::update(cx, |settings| settings.help_tool = on);
            tool_catalog(cx).update(cx, |_, cx| cx.notify());
        }
        Mode::Code => {
            tool_catalog(cx).update(cx, |catalog, cx| catalog.set_code_tool(name, on, cx));
        }
    }
    if name == image_gen::TOOL
        && let Some(imaging) = crate::imaging::try_imaging(cx)
    {
        imaging.update(cx, |imaging, cx| imaging.ensure_server(cx));
        if on && !imaging.read(cx).any_ready(cx) {
            crate::imaging::ui::offer_models(window, cx);
        }
    }
}
