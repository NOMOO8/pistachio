//! Tool calls: a run of them as a group, one call's row with its output or diff, the sandbox's
//! footer and the notes on cut output.

use super::assistant::render_assistant;
use super::tool_output::{
    diff_box, diff_styles, file_styles, output_box, plural, preview, tool_language,
};
use super::*;

/// A run of exploration calls as one row: "Explored · 5 steps" and a line per call;
/// expanded, every thought and call of the run as usual.
pub(super) fn render_group(group: &Group, cx: &RowContext<'_>) -> AnyElement {
    let first = &cx.items[cx.row];
    let key = BlockKey {
        item: first.id,
        block: usize::MAX,
    };
    let expanded = cx.chat.is_expanded(key, false);
    let tools: Vec<&ToolBlock> = group
        .tools
        .iter()
        .filter_map(|&(item, block)| match &cx.items[item].kind {
            ItemKind::Assistant(assistant) => match &assistant.blocks.get(block)?.kind {
                BlockKind::Tool(tool) => Some(tool),
                _ => None,
            },
            _ => None,
        })
        .collect();
    let active = tools.iter().any(|tool| tool.status.is_active());
    let failed = tools
        .iter()
        .filter(|tool| tool.status == ToolStatus::Failed)
        .count();
    let marker_status = if active {
        ToolStatus::Running
    } else if failed > 0 {
        ToolStatus::Failed
    } else {
        ToolStatus::Done
    };
    let mut detail = plural(tools.len(), "step");
    if failed > 0 {
        let _ = write!(detail, "{}", widgets::i18n::tf(", {} failed", &[&failed.to_string()]));
    }

    let header = h_flex()
        .id(element_id("explored", key))
        .role(Role::Button)
        .aria_label(SharedString::from(format!("Explored, {detail}")))
        .aria_expanded(expanded)
        .items_start()
        .gap_2()
        .cursor_pointer()
        .on_click(toggle_handler(cx, key))
        .child(tool_marker(ToolKind::Search, marker_status, px(13.), cx).mt(px(2.)))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_1p5()
                .text_size(ACTIVITY_TEXT)
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(cx.muted)
                        .child(if active {
                            widgets::i18n::t("Exploring")
                        } else {
                            widgets::i18n::t("Explored")
                        }),
                )
                .child(div().text_color(cx.muted).child(detail))
                .child(chevron(expanded).text_color(cx.muted)),
        );

    let body = if expanded {
        let rows = (cx.row..=group.last).filter_map(|index| {
            let item = &cx.items[index];
            match &item.kind {
                ItemKind::Assistant(assistant) => Some(render_assistant(item, assistant, cx)),
                _ => None,
            }
        });
        v_flex()
            .pl(px(15.))
            .gap_3()
            .children(rows)
            .into_any_element()
    } else {
        let lines = tools.iter().enumerate().map(|(index, tool)| {
            let header = tool::header(tool, cx.paths);
            let color = match tool.status {
                ToolStatus::Failed => cx.palette.error,
                _ => cx.muted,
            };
            h_flex()
                .gap_2()
                .text_size(ACTIVITY_TEXT)
                .child(
                    div()
                        .flex_none()
                        .w(px(10.))
                        .text_color(cx.palette.subtle)
                        .child(if index == 0 { "⎿" } else { "" }),
                )
                .child(div().flex_none().text_color(color).child(header.title))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(cx.mono.clone())
                        .text_xs()
                        .text_color(color)
                        .child(header.detail),
                )
        });
        v_flex()
            .pl(px(15.))
            .gap_0p5()
            .children(lines)
            .into_any_element()
    };
    // Collapsed, the group shows the pictures its calls returned next to its lines; expanded,
    // each call shows its own.
    let pictures: Vec<transcript::Image> = if expanded {
        Vec::new()
    } else {
        tools
            .iter()
            .flat_map(|tool| tool.images.iter().cloned())
            .collect()
    };
    let thumbs = images::thumbnails(
        element_id("explored-images", key),
        &pictures,
        images::TOOL_THUMBNAILS,
        size(px(48.), px(34.)),
        false,
        cx.app,
    );
    h_flex()
        .w_full()
        .items_start()
        .gap_3()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(header)
                .child(body),
        )
        .children(thumbs)
        .into_any_element()
}

pub(super) fn render_tool(key: BlockKey, tool: &ToolBlock, cx: &RowContext<'_>) -> AnyElement {
    if tool.name == image_gen::TOOL {
        return crate::chat::conversation::image_card::render(
            tool,
            &crate::chat::conversation::image_card::CardContext {
                id: element_id("image-card", key),
                session: cx.session.clone(),
                expanded: cx.chat.is_expanded(key, false),
                toggle: Rc::new(toggle_handler(cx, key)),
                palette: cx.palette,
                muted: cx.muted,
                border: cx.border,
                app: cx.app,
            },
        );
    }
    let expanded = cx.chat.is_expanded(key, false);
    // What the sandbox's note tells the model is shown as the row's footer instead.
    let output = sandbox::note::without_note(&tool.output);
    let header = tool::header(tool, cx.paths);
    let file_link = cx
        .session
        .read(cx.app)
        .has_folder_tools()
        .then(|| tool::file_target(tool))
        .flatten()
        .filter(|_| tool.status != ToolStatus::Failed)
        .map(|(path, line)| crate::chat::OpenFileLink {
            path: path.to_owned(),
            line,
        });
    // A labelled bash call shows its command when expanded.
    let labelled = tool.name == "bash" && header.title != "Bash";
    let diff = tool::diff_lines(tool);

    let nested_steps = tool
        .nested
        .iter()
        .filter(|entry| matches!(entry, NestedEntry::Tool(_)))
        .count();
    // The latest step inside a running call (a subagent's or code mode's own tools).
    let live_step = tool.nested.iter().rev().find_map(|entry| match entry {
        NestedEntry::Tool(inner) => {
            let header = tool::header(inner, cx.paths);
            Some(
                format!("{} {}", header.title, header.detail)
                    .trim()
                    .to_owned(),
            )
        }
        NestedEntry::Text(_) => None,
    });
    // The collapsed preview of a file the tool read is colored like the expanded output.
    let preview_language = tool_language(tool).filter(|_| tool.name == "read");
    let summary: Option<SharedString> = match tool.status {
        ToolStatus::Streaming | ToolStatus::Pending => Some(widgets::i18n::t("Preparing…").into()),
        ToolStatus::Running if !expanded && live_step.is_some() => Some(
            format!(
                "{} · {}",
                plural(nested_steps, "step"),
                live_step.unwrap_or_default()
            )
            .into(),
        ),
        ToolStatus::Running if output.is_empty() => Some(widgets::i18n::t("Running…").into()),
        ToolStatus::Cancelled => Some(widgets::i18n::t("Interrupted").into()),
        _ if expanded => None,
        // A labelled call reads as what it did; its output shows only when expanded.
        _ if labelled => None,
        _ if nested_steps > 0 => Some(plural(nested_steps, "step").into()),
        _ => tool::result_summary(tool).map(Into::into).or_else(|| {
            (!output.trim().is_empty() && diff.is_none()).then(|| preview(output).into())
        }),
    };

    // Pictures the call returned (`read` on a screenshot), to the right of its lines.
    let thumbs = images::thumbnails(
        element_id("tool-images", key),
        &tool.images,
        images::TOOL_THUMBNAILS,
        size(px(48.), px(34.)),
        false,
        cx.app,
    );
    let top = v_flex()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(
            h_flex()
                .id(element_id("tool", key))
                .role(Role::Button)
                .aria_label(SharedString::from(
                    format!("{} {}", header.title, header.detail)
                        .trim()
                        .to_owned(),
                ))
                .aria_expanded(expanded)
                .items_start()
                .gap_2()
                .cursor_pointer()
                .on_click(toggle_handler(cx, key))
                .child(tool_marker(tool::kind(tool), tool.status, px(13.), cx).mt(px(2.)))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1p5()
                        .text_size(ACTIVITY_TEXT)
                        .items_start()
                        // Quieter than the model's text: activity is context, prose is the
                        // answer.
                        .child(
                            div()
                                .flex_none()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(cx.muted)
                                .child(header.title),
                        )
                        .child(
                            div()
                                .id(element_id("tool-path", key))
                                .min_w_0()
                                .truncate()
                                .font_family(cx.mono.clone())
                                .text_color(cx.palette.subtle)
                                .child(header.detail)
                                // The file a read, edit or write was about opens in the Files
                                // tab.
                                .when_some(file_link, |this, link| {
                                    let foreground = cx.foreground;
                                    this.cursor_pointer()
                                        .hover(move |style| {
                                            style.text_color(foreground).underline()
                                        })
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            window.dispatch_action(Box::new(link.clone()), cx);
                                        })
                                }),
                        )
                        .when(labelled, |this| {
                            this.child(
                                div()
                                    .flex_none()
                                    .mt(px(3.))
                                    .text_color(cx.palette.subtle)
                                    .child(chevron(expanded)),
                            )
                        }),
                )
                .when_some(tool.duration_ms.filter(|ms| *ms >= 1_000), |this, ms| {
                    this.child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(cx.palette.subtle)
                            .child(format_duration(std::time::Duration::from_millis(ms))),
                    )
                }),
        )
        .when_some(summary, |this, summary| {
            let color = if tool.status == ToolStatus::Failed {
                cx.palette.error
            } else {
                cx.muted
            };
            this.child(
                h_flex()
                    .items_start()
                    .pl(px(15.))
                    .gap_2()
                    .text_sm()
                    .text_color(color)
                    .child(div().text_color(cx.palette.subtle).child("⎿"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(cx.mono.clone())
                            .text_xs()
                            .child(match preview_language {
                                Some(language) if summary.as_ref() == preview(output) => {
                                    let styles = file_styles(language, output, cx);
                                    let highlights =
                                        code_highlight::join_lines(&styles, output, PREVIEW_LINES);
                                    StyledText::new(summary)
                                        .with_highlights(highlights)
                                        .into_any_element()
                                }
                                _ => summary.into_any_element(),
                            }),
                    ),
            )
        });
    v_flex()
        .gap_1()
        .child(
            h_flex()
                .w_full()
                .items_start()
                .gap_3()
                .child(top)
                .children(thumbs),
        )
        .children(sandbox_footer(tool, cx))
        .when(expanded, |this| {
            let command = (tool.name == "bash")
                .then(|| tool.args.get("command").and_then(serde_json::Value::as_str))
                .flatten()
                .filter(|_| labelled);
            let this = this.when_some(command, |this, command| {
                this.child(
                    div()
                        .pl(px(15.))
                        .font_family(cx.mono.clone())
                        .text_xs()
                        .text_color(cx.muted)
                        .child(format!("$ {}", command.trim())),
                )
            });
            // The python tool's code, above what it gave; as it is written, while the call
            // streams.
            let code = (tool.name == "python")
                .then(|| tool::string_arg(tool, "code"))
                .flatten();
            let this = this.when_some(code, |this, code| {
                this.child(
                    div()
                        .pl(px(15.))
                        .font_family(cx.mono.clone())
                        .text_xs()
                        .text_color(cx.muted)
                        .whitespace_normal()
                        .children(code.trim().lines().map(|line| div().child(line.to_owned()))),
                )
            });
            let language = tool_language(tool);
            let body = match &diff {
                Some(lines) => diff_box(
                    ("tool-diff", key.item.0 * 1_000 + key.block as u64),
                    lines,
                    language.map(|language| diff_styles(language, lines, cx)),
                    key,
                    cx,
                ),
                None if !output.trim().is_empty() => output_box(
                    ("tool-out", key.item.0 * 1_000 + key.block as u64),
                    output,
                    language
                        .filter(|_| tool.name == "read")
                        .map(|language| file_styles(language, output, cx)),
                    key,
                    cx,
                ),
                // Nothing to say before it has run.
                None if matches!(tool.status, ToolStatus::Streaming | ToolStatus::Pending) => {
                    div().into_any_element()
                }
                None => div()
                    .pl(px(15.))
                    .text_xs()
                    .text_color(cx.muted)
                    .child(widgets::i18n::t("(no output)"))
                    .into_any_element(),
            };
            this.when(!tool.nested.is_empty(), |this| {
                this.child(render_nested(&tool.nested, cx))
            })
            .child(div().pl(px(15.)).child(body))
        })
        .into_any_element()
}

/// Under a reply that ran out of room (its stop reason is `length`): its text stops mid-way, or
/// pi did not run the tool call it was writing. Says so, and offers the model's settings, where
/// its longest answer can be raised; a provider pi knows has no such field, so there the note
/// suggests asking for less at a time.
pub(super) fn output_limit_note(model_id: &str, cx: &RowContext<'_>) -> AnyElement {
    // The model that wrote the reply: the session's, unless another was picked since.
    let session = cx.session.read(cx.app);
    let model = session
        .model()
        .filter(|model| model.id == model_id || model_id.is_empty())
        .or_else(|| session.models().iter().find(|model| model.id == model_id))
        .cloned();
    let limit = model
        .as_ref()
        .map(|model| model.max_tokens)
        .filter(|tokens| *tokens > 0)
        .map_or_default(|tokens| format!(" ({} tokens)", crate::models::dialog::grouped(tokens)));
    let model = model.filter(|model| pi_config::providers::built_in(&model.provider).is_none());
    let text = if model.is_some() {
        widgets::i18n::tf(
            "The model ran out of room for its answer: it hit its longest answer{}. Raise it in \
             the model's settings, then ask again.",
            &[&limit],
        )
    } else {
        widgets::i18n::tf(
            "The model ran out of room for its answer: it hit its longest answer{}. Ask for \
             less at a time, or lower the thinking level.",
            &[&limit],
        )
    };
    let button = model.map(|model| {
        Button::new(SharedString::from(format!("output-limit-{}", cx.row)))
            .label(widgets::i18n::t("Raise the longest answer…"))
            .xsmall()
            .outline()
            .on_click(move |_, window, cx| {
                window.dispatch_action(
                    Box::new(crate::app::actions::OpenModelLimits {
                        provider: model.provider.clone(),
                        model: model.id.clone(),
                    }),
                    cx,
                );
            })
    });
    h_flex()
        .gap_2()
        .flex_wrap()
        .text_sm()
        .text_color(cx.palette.warning)
        .child(
            h_flex()
                .gap_1p5()
                .child(Icon::new(IconName::TriangleAlert).small())
                .child(text),
        )
        .children(button)
        .into_any_element()
}

/// Below a call the sandbox blocked: that it was, the folders it could be allowed to read or
/// change, and Settings → Sandboxing & Security.
fn sandbox_footer(tool: &ToolBlock, cx: &RowContext<'_>) -> Option<AnyElement> {
    if tool.status != ToolStatus::Failed || !sandbox::note::is_blocked(&tool.output) {
        return None;
    }
    let mut paths = sandbox::note::blocked_paths(&tool.output);
    // A file tool's refusal: the path it was given.
    if matches!(
        tool.name.as_str(),
        "read" | "write" | "edit" | "grep" | "find" | "ls"
    ) && let Some(path) = tool.args.get("path").and_then(serde_json::Value::as_str)
    {
        let home = sandbox::paths::home();
        paths.push(sandbox::paths::expand(
            path.trim().trim_start_matches('@'),
            home.as_deref(),
        ));
    }
    let project = cx.session.read(cx.app).cwd().to_path_buf();
    let folders = crate::pi::security::existing(cx.app).map_or_default(|security| {
        let settings = &security.read(cx.app).settings;
        crate::pi::security::folders_to_allow(settings, &project, &paths)
    });
    let allow = folders.into_iter().enumerate().map(|(index, offer)| {
        let label = if offer.write {
            widgets::i18n::tf("Allow changes in {}", &[&offer.path])
        } else {
            widgets::i18n::tf("Allow reading {}", &[&offer.path])
        };
        Button::new(SharedString::from(format!(
            "sandbox-allow-{}-{index}",
            tool.call_id
        )))
        .label(label)
        .xsmall()
        .outline()
        .on_click(move |_, _, cx| {
            let offer = offer.clone();
            crate::pi::security::security(cx).update(cx, |security, cx| {
                security.update(cx, |settings| crate::pi::security::allow(settings, offer));
            });
        })
    });
    Some(
        h_flex()
            .pl(px(15.))
            .gap_2()
            .flex_wrap()
            .text_xs()
            .text_color(cx.muted)
            .child(
                h_flex()
                    .gap_1()
                    .child(Icon::from(AppIcon::ShieldCheck).xsmall())
                    .child(widgets::i18n::t("Blocked by the sandbox")),
            )
            .children(allow)
            .child(
                Button::new(SharedString::from(format!(
                    "sandbox-settings-{}",
                    tool.call_id
                )))
                .label(widgets::i18n::t("Sandboxing & Security settings…"))
                .xsmall()
                .ghost()
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(crate::app::actions::OpenSecuritySettings), cx);
                }),
            )
            .into_any_element(),
    )
}

/// The icon at the start of a tool row: what kind of step it is (a document for a read, a
/// pencil for a change, a terminal for a command…), coloured only when that means something:
/// muted when done, red when it failed, the accent and breathing while it runs, faded when it
/// was interrupted. (Green is left for "connected" and "running".)
pub(super) fn tool_marker(
    kind: ToolKind,
    status: ToolStatus,
    size: Pixels,
    cx: &RowContext<'_>,
) -> Div {
    let icon: Icon = match kind {
        ToolKind::Read => IconName::FileText.into(),
        ToolKind::Write => AppIcon::Pencil.into(),
        ToolKind::List => IconName::Folder.into(),
        ToolKind::Search => IconName::Search.into(),
        ToolKind::Web => AppIcon::Globe.into(),
        ToolKind::Install => AppIcon::Package.into(),
        ToolKind::Git => AppIcon::GitBranch.into(),
        ToolKind::Shell => IconName::SquareTerminal.into(),
        ToolKind::Other => AppIcon::Wrench.into(),
    };
    let color = match status {
        ToolStatus::Done => cx.muted,
        ToolStatus::Failed => cx.palette.error,
        ToolStatus::Cancelled => cx.palette.subtle.opacity(0.5),
        ToolStatus::Streaming | ToolStatus::Pending | ToolStatus::Running => cx
            .palette
            .accent
            .opacity(widgets::spinner::running_opacity()),
    };
    div()
        .flex_none()
        .size(size)
        .child(icon.size(size).text_color(color))
}

/// The steps inside an expanded tool call: each nested call as a compact row, and what a
/// nested assistant replied.
fn render_nested(nested: &[NestedEntry], cx: &RowContext<'_>) -> AnyElement {
    let rows = nested.iter().map(|entry| match entry {
        NestedEntry::Tool(inner) => {
            let header = tool::header(inner, cx.paths);
            h_flex()
                .gap_1p5()
                .items_center()
                .text_xs()
                .child(tool_marker(tool::kind(inner), inner.status, px(11.), cx))
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(cx.foreground)
                        .child(header.title),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(cx.mono.clone())
                        .text_color(cx.muted)
                        .child(header.detail),
                )
                .into_any_element()
        }
        NestedEntry::Text(text) => div()
            .text_xs()
            .text_color(cx.muted)
            .child(text.clone())
            .into_any_element(),
    });
    v_flex()
        .pl(px(15.))
        .ml(px(3.))
        .border_l_1()
        .border_color(cx.palette.subtle.opacity(0.4))
        .gap_1()
        .child(v_flex().pl_2().gap_1().children(rows))
        .into_any_element()
}
