//! Settings → Web search: the search service, SearXNG on this computer, and the sections behind
//! Advanced.

use super::*;

impl SettingsView {
    /// The search service, and what the chosen one needs.
    fn search_service_group(&self, cx: &App) -> SettingGroup {
        let key_field = |name: &'static str, input: &Entity<InputState>| {
            let input = input.clone();
            SettingField::render(move |_, _, _| {
                div()
                    .debug_selector(|| name.into())
                    .child(Input::new(&input).mask_toggle().w(px(260.)))
            })
        };
        let key_hint = widgets::i18n::t("Stored only on this computer, readable by you alone.");
        let service = SettingItem::new(
            widgets::i18n::t("Service"),
            SettingField::dropdown(
                options(&[
                    ("duckduckgo", "DuckDuckGo (no key)"),
                    ("searxng", "SearXNG (no key)"),
                    ("brave", "Brave Search (API key)"),
                    ("tavily", "Tavily (API key)"),
                ]),
                |cx| backend_value(cx.global::<WebSearchState>().config.backend).into(),
                |value, cx| {
                    let backend = match value.as_ref() {
                        "searxng" => BackendKind::Searxng,
                        "brave" => BackendKind::Brave,
                        "tavily" => BackendKind::Tavily,
                        _ => BackendKind::Duckduckgo,
                    };
                    choose_service(backend, cx);
                },
            ),
        )
        // Found by the settings search also while another one is chosen.
        .keywords([
            "DuckDuckGo",
            "SearXNG address",
            "Brave API key",
            "Tavily API key",
        ])
        .topics([
            "search engine",
            "Google",
            "Bing",
            "provider",
            "credentials",
            "password",
            "Kagi",
            "Startpage",
            "DDG",
            "API key",
            "search provider",
            "metasearch",
        ]);
        let needs = match web_config(cx).backend {
            BackendKind::Duckduckgo => Vec::new(),
            BackendKind::Searxng => vec![local_search::item()],
            BackendKind::Brave => vec![
                SettingItem::new(widgets::i18n::t("Brave API key"), key_field("brave-key", &self.brave_key))
                    .description(key_hint.clone()),
            ],
            BackendKind::Tavily => vec![
                SettingItem::new(widgets::i18n::t("Tavily API key"), key_field("tavily-key", &self.tavily_key))
                    .description(key_hint),
            ],
        };
        SettingGroup::new()
            .title(widgets::i18n::t("Search service"))
            .item(service)
            .items(needs)
    }

    pub(super) fn web_search_page(&self, weak: &WeakEntity<Self>, cx: &App) -> SettingPage {
        let page = weak.clone();
        SettingPage::new(widgets::i18n::t("Web search"))
            .icon(AppIcon::Globe).topics(["internet", "browse", "browser", "online", "website", "Google", "news", "look up", "Wikipedia", "search", "Bing", "surf", "articles", "facts", "current events", "offline"])
            .description(widgets::i18n::t("For chats with web search on (the globe next to the paperclip)."))
            .group(self.search_service_group(cx))
            .group(
                SettingGroup::new().title(widgets::i18n::t("New chats")).item(SettingItem::new(
                    widgets::i18n::t("Web search"),
                    SettingField::dropdown(
                        options(&[("off", "Off"), ("search", "Search"), ("deep", "Deep search")]),
                        |cx| cx.global::<WebSearchState>().config.default_mode.as_str().into(),
                        |value, cx| {
                            if let Some(mode) = WebMode::parse(&value) {
                                update_web(cx, |config| config.default_mode = mode);
                            }
                        },
                    ),
                ).topics(["default", "internet", "online"]))
                .item(SettingItem::new(
                    widgets::i18n::t("Deep search effort"),
                    SettingField::dropdown(
                        Effort::ALL
                            .map(|effort| (effort.as_str().into(), effort.label().into()))
                            .into(),
                        |cx| web_config(cx).default_effort.as_str().into(),
                        |value, cx| {
                            if let Some(effort) = Effort::parse(&value) {
                                update_web(cx, |config| config.default_effort = effort);
                            }
                        },
                    ),
                ).topics(["research", "report", "thorough", "quality", "time", "cost", "investigate", "literature", "depth", "thoroughness", "study", "essay", "investigation"])),
            )
            .group(web_advanced::search_group(&self.advanced, weak))
            .group(web_advanced::deep_group(&self.advanced, weak))
            .group(
                SettingGroup::new()
                    .title(widgets::i18n::t("Network"))
                    .item(
                        SettingItem::new(
                            widgets::i18n::t("Allow local network addresses"),
                            hover_switch("settings-switch-5", "Allow local network addresses",
                                |cx| cx.global::<WebSearchState>().config.fetch.allow_private_networks,
                                |on, cx| update_web(cx, |c| c.fetch.allow_private_networks = on),
                            ),
                        )
                        .description(widgets::i18n::t(
                            "Off by default: pages the model asks for can then reach devices on your network.",
                        )).topics(["LAN", "private", "internet", "router", "wifi", "home", "firewall", "security", "localhost", "intranet", "ethernet", "IP address", "192.168", "10.0", "127.0.0.1", "printer", "NAS", "smart home", "Home Assistant", "LAN access", "local server"]),
                    )
                    .item(SettingItem::render(move |_, window, cx| {
                        let room = page
                            .upgrade()
                            .map(|view| view.read(cx).advanced.room(window));
                        div()
                            .debug_selector(|| "web-network".into())
                            .pb(room.unwrap_or_default())
                            .when_some(cx.global::<WebSearchState>().error.clone(), |this, error| {
                            this.text_sm().text_color(cx.theme().danger).child(error)
                        })
                    })),
            )
    }
}
