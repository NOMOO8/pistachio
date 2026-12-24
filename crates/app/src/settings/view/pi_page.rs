//! Settings → pi & models: pi's program and version, the startup model and thinking level, and
//! the connected providers.

use super::*;

impl SettingsView {
    /// Asks the configured `pi` for its version in the background.
    pub(super) fn probe_pi_version(&mut self, cx: &mut Context<Self>) {
        let (program, env) = {
            let config = cx.global::<AppConfig>();
            (config.pi_program.clone(), config.child_env.clone())
        };
        cx.spawn(async move |this, cx| {
            let version = cx
                .background_executor()
                .spawn(async move {
                    ::platform::command(&program)
                        .arg("--version")
                        .envs(env.vars().iter().cloned())
                        .stdin(std::process::Stdio::null())
                        .output()
                        .ok()
                        .filter(|output| output.status.success())
                        .and_then(|output| {
                            String::from_utf8_lossy(&output.stdout)
                                .lines()
                                .last()
                                .map(|line| line.trim().to_owned())
                        })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.pi_version = Some(version.unwrap_or_else(|| widgets::i18n::t("not found")));
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn pi_page(&self, weak: &WeakEntity<Self>, cx: &App) -> SettingPage {
        let now = match &self.pi_version {
            Some(version) => version.clone(),
            None => widgets::i18n::t("checking…"),
        };
        let pi_description = if std::env::var_os("PISTACHIO_PI_BIN").is_some() {
            widgets::i18n::t("Set by PISTACHIO_PI_BIN, which takes precedence.")
        } else {
            widgets::i18n::tf(
                "Leave empty to find pi on PATH. Version: {}. Used by new sessions.",
                &[&now.as_str()],
            )
        };
        let mut model_options: Vec<(SharedString, SharedString)> =
            vec![("".into(), widgets::i18n::t("Let pi choose").into())];
        model_options.extend(self.models.iter().cloned());
        // A model set earlier that pi does not have now still shows.
        let current = startup_model(cx);
        if !current.is_empty() && !model_options.iter().any(|(value, _)| *value == current) {
            model_options.push((current.clone().into(), current.into()));
        }
        let thinking_options: Vec<(SharedString, SharedString)> =
            std::iter::once((SharedString::from(""), SharedString::from(widgets::i18n::t(
                "Let pi choose",
            ))))
                .chain(
                    THINKING_LEVELS
                        .iter()
                        .map(|level| (SharedString::from(*level), SharedString::from(*level))),
                )
                .collect();
        let models_hint = if self.models.is_empty() {
            widgets::i18n::t("Connect models below to choose one.")
        } else {
            widgets::i18n::t("The model new sessions start with.")
        };
        let weak_models = weak.clone();
        SettingPage::new(widgets::i18n::t("pi & models"))
            .icon(AppIcon::PiLogo)
            .topics([
                "AI",
                "LLM",
                "agent",
                "assistant",
                "provider",
                "ChatGPT",
                "Claude",
                "Gemini",
                "OpenAI",
                "Anthropic",
                "Mistral",
                "Llama",
                "Qwen",
                "Grok",
                "DeepSeek",
                "Kimi",
                "GLM",
                "OpenRouter",
                "Copilot",
                "subscription",
                "API",
            ])
            .group(
                SettingGroup::new().title("pi").item(
                    SettingItem::new(
                        widgets::i18n::t("pi program"),
                        SettingField::input(
                            |cx| {
                                cx.global::<AppSettings>()
                                    .pi_program
                                    .clone()
                                    .unwrap_or_default()
                                    .into()
                            },
                            |value, cx| {
                                let path = value.trim().to_owned();
                                AppSettings::update(cx, |s| {
                                    s.pi_program = Some(path).filter(|p| !p.is_empty());
                                });
                            },
                        ),
                    )
                    .description(pi_description)
                    .topics([
                        "binary",
                        "executable",
                        "path",
                        "install",
                        "version",
                        "command",
                        "npm",
                        "reinstall",
                        "node",
                        "location",
                    ]),
                ),
            )
            .group(
                SettingGroup::new()
                    .title(widgets::i18n::t("Startup model"))
                    .description(widgets::i18n::t(
                        "Saved in pi's settings.json, like pi's /settings in the terminal.",
                    ))
                    .item(
                        SettingItem::new(
                            widgets::i18n::t("Model"),
                            SettingField::scrollable_dropdown(
                                model_options,
                                |cx| startup_model(cx).into(),
                                |value, cx| {
                                    let (provider, model) = match value.split_once('/') {
                                        Some((provider, model)) => {
                                            (Some(provider.to_owned()), Some(model.to_owned()))
                                        }
                                        None => (None, None),
                                    };
                                    update_pi_startup(cx, |defaults| {
                                        defaults.provider = provider;
                                        defaults.model = model;
                                    });
                                },
                            ),
                        )
                        .description(models_hint)
                        .topics([
                            "default",
                            "LLM",
                            "AI",
                            "GPT",
                            "Claude",
                            "Gemini",
                            "smart",
                            "choose a model",
                            "switch model",
                            "preferred",
                            "favourite",
                            "start",
                        ]),
                    )
                    .item(
                        SettingItem::new(
                            widgets::i18n::t("Thinking level"),
                            SettingField::dropdown(
                                thinking_options,
                                |cx| {
                                    cx.global::<PiStartupState>()
                                        .defaults
                                        .thinking_level
                                        .clone()
                                        .unwrap_or_default()
                                        .into()
                                },
                                |value, cx| {
                                    let level = Some(value.to_string()).filter(|v| !v.is_empty());
                                    update_pi_startup(cx, |defaults| {
                                        defaults.thinking_level = level;
                                    });
                                },
                            ),
                        )
                        .topics([
                            "reasoning",
                            "effort",
                            "intelligence",
                            "smart",
                            "slow",
                            "quality",
                            "think",
                            "deeper",
                            "faster",
                            "smarter",
                            "reason",
                            "harder",
                            "careful",
                        ]),
                    )
                    .item(SettingItem::render(move |_, _, cx| {
                        div().when_some(
                            cx.global::<PiStartupState>().error.clone(),
                            |this, error| this.text_sm().text_color(cx.theme().danger).child(error),
                        )
                    })),
            )
            .group(
                SettingGroup::new()
                    .title(widgets::i18n::t("Connected models"))
                    .about("Also the models that run on your saved SSH hosts.")
                    .topics([
                        "ssh",
                        "remote",
                        "host",
                        "device",
                        "login",
                        "password",
                        "token",
                        "credentials",
                        "vLLM",
                        "llama.cpp",
                        "LM Studio",
                        "local model",
                        "deploy",
                        "download",
                        "OpenAI",
                        "Anthropic",
                        "OpenRouter",
                        "billing",
                        "DeepSeek",
                        "Mistral",
                        "Gemini",
                        "self hosted",
                        "offline",
                        "endpoint",
                        "base URL",
                        "connect",
                        "add a model",
                        "MLX",
                        "LiteLLM",
                        "API token",
                        "local LLM",
                        "inference",
                    ])
                    .description(widgets::i18n::t(
                        "The servers and API keys in models.json on this computer. Sign-ins with \
                         /login are not listed here.",
                    ))
                    .item(
                        SettingItem::render(move |_, _, cx| {
                            crate::settings::models::rows(&weak_models, cx)
                        })
                        .keywords([
                            "API key",
                            "provider",
                            "server",
                            "Ollama",
                            "models.json",
                        ]),
                    ),
            )
    }
}
