//! Settings → General: theme, text size, Code colors, notifications, updates and the log file.

use super::*;

impl SettingsView {
    pub(super) fn general_page(&self, weak: &WeakEntity<Self>) -> SettingPage {
        let weak = weak.clone();
        SettingPage::new("General")
            .icon(IconName::Settings)
            .topics(["preferences", "options"])
            .default_open(true)
            .group(
                SettingGroup::new()
                    .title("Appearance")
                    .topics(["look", "design", "style", "display", "screen"])
                    .item(
                        SettingItem::new(
                            "Theme",
                            if widgets::marks::enabled() {
                                demo_theme_field()
                            } else {
                                SettingField::dropdown(
                                    options(&[
                                        ("system", "Follow system"),
                                        ("light", "Light"),
                                        ("dark", "Dark"),
                                    ]),
                                    |cx| {
                                        match cx.global::<AppSettings>().theme {
                                            ThemeChoice::System => "system",
                                            ThemeChoice::Light => "light",
                                            ThemeChoice::Dark => "dark",
                                        }
                                        .into()
                                    },
                                    |value, cx| {
                                        let theme = match value.as_ref() {
                                            "light" => ThemeChoice::Light,
                                            "dark" => ThemeChoice::Dark,
                                            _ => ThemeChoice::System,
                                        };
                                        AppSettings::update(cx, |s| s.theme = theme);
                                    },
                                )
                            },
                        )
                        .keywords(["dark mode", "light mode", "follow system"])
                        .topics([
                            "night",
                            "black",
                            "white",
                            "brightness",
                            "contrast",
                            "color scheme",
                            "eyes",
                            "night mode",
                            "bright",
                            "background",
                            "colors",
                            "appearance",
                            "system theme",
                            "glare",
                        ]),
                    )
                    .item(
                        SettingItem::new("Code colors", code_colors_field(weak.clone()))
                            .description(
                                "Syntax colors for code in chat, skills and models.json. \
                             Each has a light and a dark variant.",
                            )
                            .topics([
                                "syntax highlighting",
                                "palette",
                                "programming",
                                "theme",
                                "syntax",
                                "colour scheme",
                                "Monokai",
                                "Solarized",
                                "Dracula",
                                "editor theme",
                            ]),
                    )
                    .item(SettingItem::render({
                        let weak = weak.clone();
                        move |_, _, cx| {
                            let hovered = weak
                                .upgrade()
                                .and_then(|view| view.read(cx).code_colors_hover);
                            let chosen = cx.global::<AppSettings>().code_colors;
                            code_colors_preview(hovered.unwrap_or(chosen), cx)
                        }
                    }))
                    .item(
                        SettingItem::new("Working indicator", indicator_field(weak.clone()))
                            .description(
                                "How a working agent is shown in the chat and the sidebar.",
                            )
                            .topics([
                                "spinner",
                                "loading",
                                "animation",
                                "busy",
                                "progress",
                                "thinking",
                                "dots",
                                "throbber",
                                "moving",
                                "waiting",
                                "effect",
                            ]),
                    )
                    .item(SettingItem::render({
                        let weak = weak.clone();
                        move |_, _, cx| indicator_preview(&weak, cx)
                    }))
                    .item(
                        SettingItem::new(
                            "Text size",
                            SettingField::dropdown(
                                options(&TextSize::ALL.map(|size| (size.id(), size.label()))),
                                |cx| cx.global::<AppSettings>().text_size.id().into(),
                                |value, cx| {
                                    let size = TextSize::ALL
                                        .into_iter()
                                        .find(|size| size.id() == value.as_ref())
                                        .unwrap_or_default();
                                    AppSettings::update(cx, |s| s.text_size = size);
                                },
                            ),
                        )
                        .description("Scales the whole interface.")
                        .topics([
                            "font size",
                            "zoom",
                            "bigger",
                            "larger",
                            "smaller",
                            "readability",
                            "eyesight",
                            "accessibility",
                            "magnify",
                            "scale",
                            "scaling",
                            "letters",
                            "tiny",
                            "enlarge",
                            "shrink",
                            "glasses",
                            "typeface",
                            "size of text",
                        ]),
                    ),
            )
            .group(
                SettingGroup::new().title("Start").item(
                    SettingItem::new(
                        "Reopen the last session",
                        hover_switch(
                            "settings-switch-1",
                            "Reopen the last session",
                            |cx| cx.global::<AppSettings>().reopen_last_session,
                            |on, cx| AppSettings::update(cx, |s| s.reopen_last_session = on),
                        ),
                    )
                    .description("Instead of the welcome screen, also for sessions on SSH hosts.")
                    .topics([
                        "startup",
                        "launch",
                        "boot",
                        "resume",
                        "restore",
                        "continue",
                        "previous",
                        "left off",
                        "yesterday",
                        "remember",
                        "restore tabs",
                        "welcome",
                        "last chat",
                        "recent",
                    ]),
                ),
            )
            .group(
                SettingGroup::new().title("Chat mode").item(
                    SettingItem::new(
                        "Compute with Python",
                        hover_switch(
                            "settings-switch-python",
                            "Compute with Python",
                            |cx| python_tool::enabled(&cx.global::<AppConfig>().python_dir),
                            |on, cx| {
                                let dir = cx.global::<AppConfig>().python_dir.clone();
                                if let Err(error) = python_tool::set_enabled(&dir, on) {
                                    log::warn!(
                                        "could not save the Python setting in {}: {error}",
                                        dir.display()
                                    );
                                }
                            },
                        ),
                    )
                    .description(
                        "The model works numbers out in Python instead of estimating them, and \
                             uses it for other small jobs like counting or reformatting text. The \
                             code runs in Monty, a sealed interpreter: no files, network or \
                             programs. Applies from the next message, also in open chats.",
                    )
                    .topics([
                        "calculator",
                        "arithmetic",
                        "statistics",
                        "equations",
                        "programming",
                        "script",
                        "maths",
                        "sums",
                        "algebra",
                        "percentages",
                        "counting",
                        "formula",
                        "numbers",
                        "square root",
                        "plot",
                    ])
                    .keywords(["python", "monty", "calculate", "math", "code"]),
                ),
            )
            .group(
                SettingGroup::new()
                    .title("Background chats")
                    .item(
                        SettingItem::new(
                            "Notifications",
                            hover_switch(
                                "settings-switch-2",
                                "Notifications",
                                |cx| cx.global::<AppSettings>().background_notifications,
                                |on, cx| {
                                    AppSettings::update(cx, |s| s.background_notifications = on);
                                },
                            ),
                        )
                        .description(
                            "When a chat working in the background finishes or asks something.",
                        )
                        .topics([
                            "alert",
                            "sound",
                            "popup",
                            "banner",
                            "reminder",
                            "message",
                            "done",
                            "ping",
                            "ring",
                            "disturb",
                            "beep",
                            "ding",
                            "toast",
                            "mute",
                            "silence",
                            "silent",
                            "quiet",
                            "finished",
                            "inform",
                            "interrupt",
                            "notify",
                        ]),
                    )
                    .item(
                        SettingItem::new(
                            if cfg!(target_os = "macos") {
                                "Bounce the Dock icon"
                            } else {
                                "Flash the window"
                            },
                            hover_switch(
                                "settings-switch-3",
                                if cfg!(target_os = "macos") {
                                    "Bounce the Dock icon"
                                } else {
                                    "Flash the window"
                                },
                                |cx| cx.global::<AppSettings>().request_attention,
                                |on, cx| AppSettings::update(cx, |s| s.request_attention = on),
                            ),
                        )
                        .description("When that happens while Pistachio is not in front.")
                        .topics([
                            "alert",
                            "attention",
                            "notification",
                            "flash",
                            "icon",
                            "bounce",
                            "jump",
                            "taskbar",
                            "notify",
                        ]),
                    ),
            )
            .group(
                SettingGroup::new()
                    .title("Updates")
                    .item(
                        SettingItem::new(
                            "Check for updates when Pistachio opens",
                            hover_switch(
                                "settings-switch-4",
                                "Check for updates when Pistachio opens",
                                |cx| cx.global::<AppSettings>().check_for_updates,
                                |on, cx| AppSettings::update(cx, |s| s.check_for_updates = on),
                            ),
                        )
                        .description(
                            "Asks GitHub for the latest release (no personal data is sent). \
                             You are asked before anything is downloaded.",
                        )
                        .topics([
                            "upgrade",
                            "new version",
                            "install",
                            "patch",
                            "privacy",
                            "latest",
                            "release",
                            "outdated",
                            "update",
                            "updater",
                            "changelog",
                            "newest",
                            "old version",
                            "GitHub release",
                        ]),
                    )
                    .item(SettingItem::render(move |_, _, cx| {
                        let weak = weak.clone();
                        h_flex()
                            .w_full()
                            .justify_between()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("Pistachio {}", updates::CURRENT_VERSION)),
                            )
                            .child(
                                Button::new("check-updates-now")
                                    .small()
                                    .label("Check now")
                                    .on_click(move |_, _, cx| {
                                        let _ = weak.update(cx, |_, cx| {
                                            cx.emit(SettingsEvent::CheckForUpdates);
                                        });
                                    }),
                            )
                    })),
            )
            .group(
                SettingGroup::new()
                    .title("Log file")
                    .item(
                        SettingItem::new(
                            "Keep a log file",
                            hover_switch(
                                "settings-switch-log",
                                "Keep a log file",
                                |cx| cx.global::<AppSettings>().keep_log,
                                |on, cx| {
                                    AppSettings::update(cx, |s| s.keep_log = on);
                                    crate::app::logfile::set_enabled(on);
                                },
                            ),
                        )
                        .description(
                            "Notes errors and events, like pi stopping or an SSH connection \
                             dropping, to help find out what went wrong. Never your messages, \
                             files or passwords. It stays on this computer: Pistachio sends it \
                             nowhere. Turning it off deletes it.",
                        )
                        .topics([
                            "debug",
                            "crash",
                            "bug",
                            "problem",
                            "failure",
                            "diagnostics",
                            "troubleshoot",
                            "support",
                            "privacy",
                            "freeze",
                            "broken",
                            "hang",
                            "logs",
                            "logging",
                            "telemetry",
                            "errors",
                            "error report",
                            "feedback",
                            "report a problem",
                            "diagnose",
                            "stack trace",
                            "trace",
                            "not working",
                        ]),
                    )
                    .item(SettingItem::render(|_, _, cx| {
                        let shown = crate::app::logfile::path().map_or_else(String::new, |path| {
                            crate::app::logfile::shown_path(&path)
                        });
                        h_flex()
                            .w_full()
                            .gap_2()
                            .justify_between()
                            .child(
                                div()
                                    .min_w_0()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(shown),
                            )
                            .child(
                                Button::new("show-log-file")
                                    .small()
                                    .label(crate::app::logfile::SHOW_LABEL)
                                    .disabled(!cx.global::<AppSettings>().keep_log)
                                    .on_click(|_, _, cx| crate::app::logfile::reveal(cx)),
                            )
                    })),
            )
    }
}
