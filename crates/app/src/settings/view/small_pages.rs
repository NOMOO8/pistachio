//! The shorter pages: SSH connections, Speech to text, Conversation names, and the Google
//! account File sharing syncs as.

use super::*;

impl SettingsView {
    pub(super) fn ssh_page(&self, weak: &WeakEntity<Self>) -> SettingPage {
        let weak = weak.clone();
        SettingPage::new(widgets::i18n::t("SSH connections"))
            .icon(IconName::Network)
            .topics([
                "remote",
                "server",
                "host",
                "device",
                "machine",
                "computer",
                "laptop",
                "login",
                "password",
                "key",
                "terminal",
                "network",
                "cluster",
                "Linux",
                "VPN",
                "workstation",
                "Raspberry Pi",
                "tunnel",
                "VPS",
                "Tailscale",
                "WireGuard",
                "AWS",
                "cloud machine",
                "virtual machine",
                "hostname",
                "passphrase",
                "port",
                "jump host",
                "bastion",
                "SFTP",
                "Ubuntu",
                "Debian",
                "data center",
                "sign in",
            ])
            .description(widgets::i18n::t("Run pi on other machines."))
            .group(
                SettingGroup::new().item(
                    SettingItem::new(
                        widgets::i18n::t("Connect saved connections at start"),
                        hover_switch(
                            "settings-switch-hosts",
                            "Connect saved connections at start",
                            |cx| cx.global::<AppSettings>().connect_hosts_at_start,
                            |on, cx| AppSettings::update(cx, |s| s.connect_hosts_at_start = on),
                        ),
                    )
                    .description(widgets::i18n::t(
                        "Connects quietly in the background (no password prompts), so status and \
                         sessions are ready. Takes effect the next time Pistachio opens.",
                    ))
                    .topics([
                        "startup",
                        "launch",
                        "automatic",
                        "boot",
                        "reconnect",
                        "connect automatically",
                        "reconnecting",
                        "login",
                        "background",
                    ]),
                ),
            )
            .group(
                SettingGroup::new()
                    .title(widgets::i18n::t("Saved connections"))
                    .about("The machines Pistachio reaches over SSH.")
                    .topics([
                        "remote",
                        "server",
                        "host",
                        "device",
                        "machine",
                        "computer",
                        "add",
                        "rename",
                        "remove",
                        "manage",
                        "username",
                        "address",
                        "file sharing",
                        "VPS",
                        "hostname",
                        "port",
                        "jump host",
                        "passphrase",
                        "Synology",
                        "delete",
                        "edit",
                    ])
                    .item(SettingItem::render(move |_, _, cx| {
                        // Whether file sharing runs on the connected hosts, for their cards.
                        cx.defer(|cx| {
                            crate::projects::file_servers::FileServers::ask_all(cx, false);
                        });
                        let weak = weak.clone();
                        crate::hosts::ui::saved_hosts(
                            move |action, _, cx| {
                                let _ = weak.update(cx, |_, cx| {
                                    cx.emit(SettingsEvent::Host(action));
                                });
                            },
                            cx,
                        )
                    })),
            )
    }

    pub(super) fn speech_page(&self) -> SettingPage {
        use crate::stt::{AutoStop, catalog};
        SettingPage::new(widgets::i18n::t("Speech to text"))
            .icon(IconName::Mic).topics(["voice", "speak", "speech", "talk", "audio", "microphone", "record", "transcribe", "transcription", "dictation", "headset", "headphones", "mic", "narrate", "hands free", "speaking", "spoken", "subtitles", "captions", "voice typing", "voice memo"])
            .description(widgets::i18n::t(
                "Dictate messages with the microphone button. Speech is transcribed by a model \
                 that runs on this computer; nothing is sent anywhere.",
            ))
            .group(
                SettingGroup::new()
                    .title(widgets::i18n::t("Models")).about("The speech models that run on this computer: download, choose or remove one.").keywords(["Whisper", "Parakeet", "Moonshine"]).topics(["voice", "transcription", "offline", "accuracy", "recognition", "speech model", "voice model", "Nvidia", "download", "speed"])
                    .item(SettingItem::render(|_, _, cx| {
                        crate::app::online::refresh(cx);
                        crate::stt::ui::settings_model_rows(cx)
                    })),
            )
            .group(
                SettingGroup::new()
                    .title(widgets::i18n::t("Dictation"))
                    .item(
                        SettingItem::new(
                            widgets::i18n::t("Stop listening"),
                            SettingField::dropdown(
                                AutoStop::ALL
                                    .into_iter()
                                    .map(|stop| (stop.id().into(), stop.label().into()))
                                    .collect(),
                                |cx| cx.global::<AppSettings>().speech_auto_stop.id().into(),
                                |value, cx| {
                                    let stop = AutoStop::from_id(value.as_ref());
                                    AppSettings::update(cx, |s| s.speech_auto_stop = stop);
                                },
                            ),
                        )
                        .description(widgets::i18n::t(
                            "Dictation ends by itself after this much silence. Enter or the stop \
                             button end it at any time; Esc discards it.",
                        )).topics(["pause", "quiet", "microphone", "recording", "timeout", "automatic", "silence", "stop", "seconds", "cut off", "end", "wait", "listening", "delay"]),
                    )
                    .item(
                        SettingItem::new(
                            widgets::i18n::t("Language (Whisper)"),
                            SettingField::dropdown(
                                catalog::LANGUAGES
                                    .iter()
                                    .map(|(code, label)| ((*code).into(), (*label).into()))
                                    .collect(),
                                |cx| cx.global::<AppSettings>().speech_language.clone().into(),
                                |value, cx| {
                                    let language = value.to_string();
                                    AppSettings::update(cx, |s| s.speech_language = language);
                                },
                            ),
                        )
                        .description(widgets::i18n::t(
                            "Whisper is more accurate when told the language. Parakeet detects \
                             it by itself; Moonshine understands English only.",
                        )).topics(["English", "Danish", "German", "French", "Spanish", "translate", "accent", "foreign", "Swedish", "Norwegian", "Dutch", "Italian", "Portuguese", "Polish", "Japanese", "Chinese", "multilingual", "bilingual", "speak", "spoken", "dialect"]),
                    ),
            )
    }
}

/// Settings → Conversation names: automatic names, what makes them, and the local models.
pub(super) fn naming_page(cx: &App) -> SettingPage {
    use crate::naming::Namer;
    let settings = cx.global::<AppSettings>();
    let (enabled, namer) = (settings.auto_names, settings.namer);
    let local_missing = namer == Namer::Local && crate::naming::active_model(cx).is_none();
    SettingPage::new(widgets::i18n::t("Conversation names"))
        .icon(AppIcon::Sparkles)
        .topics([
            "title",
            "rename",
            "label",
            "history",
            "session",
            "heading",
            "name",
            "naming",
            "chat titles",
            "renaming",
            "sidebar",
            "summary",
        ])
        .description(widgets::i18n::t(
            "Give each new conversation a short name made from its first message, instead of \
             the message's first line. The name is saved in the session, so the terminal pi \
             shows it too. Names you give a conversation yourself (Rename, or /name) are never \
             changed.",
        ))
        .group(
            SettingGroup::new()
                .title(widgets::i18n::t("Automatic names"))
                .item(
                    SettingItem::new(
                        widgets::i18n::t("Name new conversations"),
                        hover_switch(
                            "auto-names",
                            "Name new conversations",
                            |cx| cx.global::<AppSettings>().auto_names,
                            |on, cx| AppSettings::update(cx, |s| s.auto_names = on),
                        ),
                    )
                    .description(widgets::i18n::t(
                        "The first message is sent right away; its name arrives a moment later \
                         and is typed out in the sidebar. Very short messages are their own \
                         name.",
                    ))
                    .topics([
                        "title",
                        "rename",
                        "automatic",
                        "label",
                        "heading",
                        "naming",
                        "auto title",
                        "chat name",
                        "generate names",
                        "rename automatically",
                    ]),
                )
                .item(
                    SettingItem::new(
                        widgets::i18n::t("Made by"),
                        SettingField::dropdown(
                            Namer::ALL
                                .into_iter()
                                .map(|namer| (namer.id().into(), namer.label().into()))
                                .collect(),
                            |cx| cx.global::<AppSettings>().namer.id().into(),
                            |value, cx| {
                                let namer = Namer::from_id(value.as_ref());
                                AppSettings::update(cx, |s| s.namer = namer);
                            },
                        ),
                    )
                    .disabled(!enabled)
                    .description(if local_missing {
                        widgets::i18n::t(
                            "Download one of the models below first; until then new conversations \
                             keep their first line.",
                        )
                    } else {
                        match namer {
                            Namer::Conversation => widgets::i18n::t(
                                "One short extra request to the conversation's model, made by a \
                                 separate pi that keeps no session: the conversation, its \
                                 history and the model's context stay exactly as in the \
                                 terminal. On an SSH host it runs on the host.",
                            ),
                            Namer::Local => widgets::i18n::t(
                                "A small model on this computer names conversations: nothing is \
                                 sent anywhere, and it is loaded only for the second or so it \
                                 takes.",
                            ),
                        }
                    })
                    .topics([
                        "model",
                        "title",
                        "privacy",
                        "cost",
                        "generator",
                        "which model names chats",
                        "naming model",
                    ]),
                ),
        )
        .group(
            SettingGroup::new()
                .title(widgets::i18n::t("Models on this computer"))
                .description(widgets::i18n::t(
                    "Used when names are made by a small model on this computer. Downloaded \
                     once from Hugging Face; nothing ships with the app.",
                ))
                .topics([
                    "title",
                    "offline",
                    "privacy",
                    "small model",
                    "naming model",
                    "local",
                    "download",
                    "tiny model",
                ])
                .item(SettingItem::render(|_, _, cx| {
                    crate::app::online::refresh(cx);
                    crate::naming::ui::settings_model_rows(cx)
                })),
        )
}

/// The Google account shared projects use, centered under the section's title: what it is for
/// and Google's button when signed out; who is signed in, with Use another account and Sign out;
/// Cancel while the browser's sign-in page is open.
pub(in crate::settings) fn google_account(window: &mut Window, cx: &mut App) -> AnyElement {
    use crate::projects::google::Google;
    let theme = cx.theme();
    let (muted, danger) = (theme.muted_foreground, theme.danger);
    let accent = widgets::theme::palette(cx).accent_icon;
    let centered = || v_flex().w_full().items_center().text_center();
    let Some(google) = cx.try_global::<Google>() else {
        return div().into_any_element();
    };
    if !google.available() {
        return centered()
            .text_sm()
            .text_color(muted)
            .child(widgets::i18n::t(
                "This copy of Pistachio was built without Google sign-in.",
            ))
            .into_any_element();
    }
    if let Some(account) = google.account() {
        let has_name = !account.name.trim().is_empty();
        return centered()
            .child(
                div()
                    .size(px(32.))
                    .mb_1p5()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(accent.opacity(0.2))
                    .text_color(accent)
                    .text_sm()
                    .child(initials(account.label())),
            )
            .child(div().text_sm().child(account.label().to_owned()))
            .when(has_name, |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(account.email.clone()),
                )
            })
            .child(
                h_flex()
                    .mt_2p5()
                    .gap_2()
                    .child(
                        Button::new("google-use-another-account")
                            .small()
                            .label(widgets::i18n::t("Use another account"))
                            .on_click(|_, _, cx| Google::use_another_account(cx)),
                    )
                    .child(
                        Button::new("google-sign-out")
                            .small()
                            .label(widgets::i18n::t("Sign out"))
                            .on_click(|_, _, cx| Google::sign_out(cx)),
                    ),
            )
            .into_any_element();
    }
    if google.signing_in() {
        return centered()
            .gap_2()
            .text_sm()
            .text_color(muted)
            .child(widgets::i18n::t("Finish signing in in your browser…"))
            .child(
                Button::new("google-cancel-sign-in")
                    .small()
                    .label(widgets::i18n::t("Cancel"))
                    .on_click(|_, _, cx| Google::cancel_sign_in(cx)),
            )
            .into_any_element();
    }
    let error = google.error().map(str::to_owned);
    centered()
        .child(
            div()
                .max_w(px(420.))
                .mb_3p5()
                .text_sm()
                .text_color(muted)
                .child(GOOGLE_ACCOUNT_ABOUT),
        )
        .child(
            widgets::google_button::sign_in_with_google("settings-google-sign-in", window, cx)
                .on_click(|_, _, cx| Google::sign_in(cx)),
        )
        .children(error.map(|error| {
            div()
                .mt_1()
                .max_w(px(320.))
                .text_xs()
                .text_color(danger)
                .child(error)
        }))
        .into_any_element()
}

/// What the Google account is for, over the sign-in button.
pub(in crate::settings) const GOOGLE_ACCOUNT_ABOUT: &str = "Shared projects in Drive sync \
    through your Google account. Another account sees only the projects it was invited to.";

/// Up to two letters for a name ("Sam Morgan": "SM"), or an email's first letter.
fn initials(label: &str) -> String {
    let words = if label.contains('@') {
        vec![label]
    } else {
        label.split_whitespace().collect()
    };
    let first = |word: &&str| word.chars().next().map(|c| c.to_uppercase().to_string());
    match words.as_slice() {
        [] => String::new(),
        [one] => first(one).unwrap_or_default(),
        [one, .., last] => first(one).unwrap_or_default() + &first(last).unwrap_or_default(),
    }
}

#[cfg(test)]
mod initials_tests {
    use super::initials;

    #[test]
    fn initials_of_a_name_or_an_email() {
        assert_eq!(initials("Sam Morgan"), "SM");
        assert_eq!(initials("Ana María de la Cruz"), "AC");
        assert_eq!(initials("sam"), "S");
        assert_eq!(initials("sam@example.com"), "S");
    }
}
