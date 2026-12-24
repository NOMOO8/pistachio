//! The Settings page, shown in the chat column: General, pi & models, Web search, SSH
//! connections, File sharing, Speech to text, Conversation names, Document parsing, Sandboxing & Security and
//! Tools. Every change is saved right away.

mod general_page;
mod pi_page;
mod search_page;
mod small_pages;
#[cfg(test)]
mod tests;

use deepsearch::config::{BackendKind, Mode as WebMode};
use deepsearch::effort::Effort;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::setting::{
    SelectIndex, SettingField, SettingGroup, SettingItem, SettingPage, Settings,
};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_config::settings::THINKING_LEVELS;

use super::appearance::{
    code_colors_field, code_colors_preview, demo_theme_field, indicator_field, indicator_preview,
};
use super::web_search::{
    WebSearchState, backend_value, check_searxng, choose_service, download_cancelled, keep_service,
    load_web_search, offer_searxng, update_web, web_config,
};
use super::{local_search, web_advanced};
use crate::app::config::AppConfig;
use crate::app::settings::{AppSettings, TextSize, ThemeChoice};
use crate::hosts::ui::SavedHostAction;
use crate::models::dialog::Open as ModelsOpen;
use crate::pi::document_parsers::{DocumentParsers, document_parsers};
use crate::pi::search_server::{SearchServerEvent, search_server};
use crate::pi::startup::{PiStartupState, load_pi_startup, startup_model, update_pi_startup};
use widgets::code_colors::CodeColors;
use widgets::spinner::IndicatorStyle;
use widgets::{AppIcon, PiField};

use small_pages::naming_page;
pub(super) use small_pages::{GOOGLE_ACCOUNT_ABOUT, google_account};

/// What the window does for the page (dialogs and connections live there).
#[derive(Debug, Clone)]
pub enum SettingsEvent {
    /// Opens the dialog for this computer's models.
    Models(ModelsOpen),
    /// A provider was removed from this computer's models.json; says what was done.
    ModelsRemoved(SharedString),
    Host(SavedHostAction),
    CheckForUpdates,
}

pub struct SettingsView {
    /// Sandboxing & Security: the field of the allowed sites.
    site_input: Entity<InputState>,
    brave_key: Entity<InputState>,
    tavily_key: Entity<InputState>,
    /// `(provider/id, label)` of the models to choose the startup model from.
    models: Vec<(SharedString, SharedString)>,
    /// The models (`provider`, `id`, `name`) of the visible session, when it uses this
    /// computer's.
    session_models: Vec<(String, String, String)>,
    /// The models (`provider`, `id`) pi lists on this computer, once it has.
    listed_models: Option<Vec<(String, String)>>,
    _list_models: Task<()>,
    /// The providers in models.json on this computer.
    pub(super) connected: super::models::Connected,
    /// `pi --version` of the configured `pi`, once known.
    pi_version: Option<String>,
    /// The sections of web search that few people change.
    pub(super) advanced: web_advanced::Advanced,
    /// What the search field finds.
    search: std::rc::Rc<super::search::Search>,
    /// The page shown first (scripted runs open Speech to text directly).
    start_page: usize,
    /// The section of it scrolled to first, if any.
    start_group: Option<usize>,
    /// The Code colors palette under the pointer in the open picker; the preview shows it.
    pub(super) code_colors_hover: Option<CodeColors>,
    /// The working-indicator style under the pointer in the open picker; the preview shows it.
    pub(super) indicator_hover: Option<IndicatorStyle>,
    /// The indicator preview was drawn since the last tick; its repaint loop runs only while
    /// it keeps being drawn (the General page is open).
    pub(super) indicator_drawn: std::rc::Rc<std::cell::Cell<bool>>,
    /// The preview's repaint loop is running.
    pub(super) indicator_ticking: std::rc::Rc<std::cell::Cell<bool>>,
    /// The drifting π signs behind the pages.
    pi_field: Entity<PiField>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SettingsEvent> for SettingsView {}

impl SettingsView {
    /// `session_models` are the visible session's models (`provider`, `id`, `name`), when it
    /// uses this computer's.
    pub fn new(
        session_models: Vec<(String, String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        load_web_search(cx);
        load_pi_startup(cx);
        let (brave, tavily) = {
            let config = &cx.global::<WebSearchState>().config;
            (
                config.brave.api_key.clone().unwrap_or_default(),
                config.tavily.api_key.clone().unwrap_or_default(),
            )
        };
        let key_input = |value: String, placeholder: &str, window: &mut Window, cx: &mut App| {
            let placeholder = placeholder.to_owned();
            cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(true)
                    .placeholder(placeholder)
                    .default_value(value)
            })
        };
        let brave_key = key_input(
            brave,
            &widgets::i18n::t("From BRAVE_API_KEY if empty"),
            window,
            cx,
        );
        let site_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(widgets::i18n::t(
                "github.com, or github.com/* with its subdomains",
            ))
        });
        let tavily_key = key_input(
            tavily,
            &widgets::i18n::t("From TAVILY_API_KEY if empty"),
            window,
            cx,
        );
        let parsers = document_parsers(cx);
        parsers.update(cx, DocumentParsers::refresh);
        let imaging = crate::imaging::try_imaging(cx);
        let mut subscriptions = vec![
            // Speech to text, conversation names and document parsers: download progress and installed models.
            cx.observe(&crate::stt::models::models(cx), |_, _, cx| cx.notify()),
            cx.observe(&crate::naming::models(cx), |_, _, cx| cx.notify()),
            cx.observe(&parsers, |_, _, cx| cx.notify()),
            cx.subscribe(&brave_key, |_, input, event: &InputEvent, cx| {
                if let InputEvent::Change = event {
                    let key = input.read(cx).value().trim().to_owned();
                    update_web(cx, |config| {
                        config.brave.api_key = Some(key).filter(|k| !k.is_empty());
                    });
                }
            }),
            cx.subscribe(&tavily_key, |_, input, event: &InputEvent, cx| {
                if let InputEvent::Change = event {
                    let key = input.read(cx).value().trim().to_owned();
                    update_web(cx, |config| {
                        config.tavily.api_key = Some(key).filter(|k| !k.is_empty());
                    });
                }
            }),
            cx.observe(&crate::hosts::hosts(cx), |_, _, cx| cx.notify()),
            // The Google account row.
            cx.observe_global::<crate::projects::google::Google>(|_, cx| cx.notify()),
            // The chosen search service's field.
            cx.observe_global_in::<WebSearchState>(window, |_, window, cx| {
                check_searxng(false, cx);
                offer_searxng(window, cx);
                cx.notify();
            }),
            cx.observe_in(&search_server(cx), window, |_, _, window, cx| {
                offer_searxng(window, cx);
                cx.notify();
            }),
            cx.subscribe(&search_server(cx), |_, _, event, cx| match event {
                SearchServerEvent::Ready => keep_service(cx),
                SearchServerEvent::Cancelled => download_cancelled(cx),
                SearchServerEvent::Failed(_) => {}
            }),
        ];
        // Image generation: the downloads' progress, the engine and this computer.
        if let Some(imaging) = imaging {
            subscriptions.push(cx.observe(&imaging, |_, _, cx| cx.notify()));
        }
        check_searxng(true, cx);
        // Settings → Sandboxing & Security: read again what may have changed elsewhere (/trust, the file).
        let security = crate::pi::security::security(cx);
        security.update(cx, crate::pi::security::Security::refresh);
        // Settings → Tools asks pi again when it is next shown.
        let tools = super::tools::tool_catalog(cx);
        tools.update(cx, |tools, _| tools.mark_stale());
        let mut subscriptions = subscriptions;
        subscriptions.push(cx.observe(&security, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&tools, |_, _, cx| cx.notify()));
        // Local models start and stop from the list of connected models.
        if let Some(models) = crate::models::local::local_models(cx) {
            subscriptions.push(cx.observe(&models, |_, _, cx| cx.notify()));
        }
        // The site field is checked as it is typed; Enter adds it.
        subscriptions.push(cx.subscribe_in(
            &site_input,
            window,
            |_, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let text = input.read(cx).value().to_string();
                    crate::pi::security::security(cx).update(cx, |s, cx| s.check_site(&text, cx));
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    super::security::add_site(input, window, cx);
                }
                _ => {}
            },
        ));
        let connected =
            super::models::Connected::load(session_models.iter().map(|model| &*model.0), cx);
        let mut this = Self {
            site_input,
            brave_key,
            tavily_key,
            models: Vec::new(),
            session_models,
            listed_models: None,
            _list_models: Task::ready(()),
            connected,
            pi_version: None,
            advanced: web_advanced::Advanced::default(),
            search: super::search::Search::shared(),
            start_page: 0,
            start_group: None,
            pi_field: cx.new(|_| PiField::plain()),
            code_colors_hover: None,
            indicator_hover: None,
            indicator_drawn: std::rc::Rc::default(),
            indicator_ticking: std::rc::Rc::default(),
            _subscriptions: subscriptions,
        };
        this.probe_pi_version(cx);
        this.update_models();
        this.list_models(cx);
        this
    }

    /// models.json was saved.
    pub fn models_changed(&mut self, cx: &mut Context<Self>) {
        self.connected.reload(cx);
        self.listed_models = None;
        self.update_models();
        self.list_models(cx);
        cx.notify();
    }

    /// Sets what the startup model is chosen from.
    fn update_models(&mut self) {
        self.models = pi_config::available::choices(
            self.listed_models.as_deref(),
            self.connected.providers(),
            &self.session_models,
        )
        .into_iter()
        .map(|choice| (choice.value.into(), choice.label.into()))
        .collect();
    }

    /// Asks the configured `pi` in the background which models it has on this computer: there
    /// may be no session, or one that uses the models of its SSH host.
    fn list_models(&mut self, cx: &mut Context<Self>) {
        let (program, env) = {
            let config = cx.global::<AppConfig>();
            (config.pi_program.clone(), config.child_env.clone())
        };
        self._list_models = cx.spawn(async move |this, cx| {
            let listed = cx
                .background_executor()
                .spawn(async move {
                    let mut command = ::platform::command(&program);
                    command
                        .arg("--list-models")
                        .envs(env.vars().iter().cloned())
                        .stdin(std::process::Stdio::null());
                    // No project's settings.
                    if let Some(dir) = pi_sessions::agent_dir().filter(|dir| dir.is_dir()) {
                        command.current_dir(dir);
                    }
                    let output = command.output().ok()?;
                    let text = String::from_utf8_lossy(&output.stdout);
                    output
                        .status
                        .success()
                        .then(|| pi_config::available::parse_list(&text))?
                })
                .await;
            let Some(listed) = listed else {
                log::warn!("pi --list-models did not list the models");
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.connected
                    .set_available(listed.iter().map(|model| &*model.0));
                this.listed_models = Some(listed);
                this.update_models();
                cx.notify();
            });
        });
    }
}

impl SettingsView {
    /// The π signs, for the window to draw behind this view: drawn in it, each of their frames
    /// would render the pages again.
    pub fn pi_field(&self) -> Entity<PiField> {
        self.pi_field.clone()
    }

    /// Opens on the Web search page (before the first render).
    pub fn start_on_web_search(&mut self) {
        self.start_page = 2;
    }

    /// Opens every section of the Web search page.
    pub fn open_advanced(&mut self) {
        self.advanced.open_all();
    }

    /// Opens on the Projects & file sharing page (before the first render).
    pub fn start_on_file_sharing(&mut self) {
        self.start_page = 4;
        self.start_group = None;
    }

    /// Opens on the SSH connections page (before the first render).
    pub fn start_on_ssh(&mut self) {
        self.start_page = 3;
    }

    /// Opens on the Speech to text page (before the first render).
    pub fn start_on_speech(&mut self) {
        self.start_page = 5;
    }

    /// Opens on the Conversation names page (before the first render).
    pub fn start_on_names(&mut self) {
        self.start_page = 6;
    }

    /// Opens on the pi & models page (before the first render).
    pub fn start_on_models(&mut self) {
        self.start_page = 1;
    }

    /// Opens on the Document parsing page (before the first render).
    pub fn start_on_documents(&mut self) {
        self.start_page = 7;
    }

    /// Opens on the Security page (before the first render).
    pub fn start_on_security(&mut self) {
        self.start_page = 9;
    }

    /// Opens on the Image generation page (before the first render).
    #[allow(dead_code)] // for links to the page
    pub fn start_on_images(&mut self) {
        self.start_page = 8;
        self.start_group = None;
    }

    /// Opens on the Tools page (before the first render).
    pub fn start_on_tools(&mut self) {
        self.start_page = 10;
    }

    /// Opens on page `page`, scrolled to its section `group` (before the first render; for
    /// scripted screenshots, `PISTACHIO_OPEN=settings-at:<page>:<group>`).
    pub fn start_on(&mut self, page: usize, group: Option<usize>) {
        self.start_page = page;
        self.start_group = group;
    }

    /// Opens on the Security page's Git and GitHub section (before the first render).
    pub fn start_on_git(&mut self) {
        self.start_page = 9;
        self.start_group = Some(3);
    }
}

impl SettingsView {
    fn pages(&self, weak: &WeakEntity<Self>, cx: &App) -> Vec<SettingPage> {
        vec![
            self.general_page(weak),
            self.pi_page(weak, cx),
            self.web_search_page(weak, cx),
            self.ssh_page(weak),
            super::file_sharing::page(weak),
            self.speech_page(),
            naming_page(cx),
            super::documents::page(),
            crate::imaging::ui::page(),
            super::security::page(self.site_input.clone()),
            super::tools::page(),
        ]
    }
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _timer = crate::app::perf::render("settings");
        let weak = cx.weak_entity();
        // No background: the π signs are behind it.
        div().size_full().child(
            Settings::new("app-settings")
                .default_selected_index(SelectIndex {
                    page_ix: self.start_page,
                    group_ix: self.start_group,
                })
                .search(self.search.clone())
                .pages(self.pages(&weak, cx)),
        )
    }
}

/// An on/off setting: gpui-kit's switch with a hover ring, so it reads as clickable.
pub(super) fn hover_switch(
    id: &'static str,
    // The setting's title: what screen readers call the switch.
    label: &'static str,
    value: impl Fn(&App) -> bool + 'static,
    set_value: impl Fn(bool, &mut App) + 'static,
) -> SettingField<SharedString> {
    let set_value = std::rc::Rc::new(set_value);
    SettingField::render(move |_, _, cx| {
        let set_value = set_value.clone();
        widgets::hover_switch(
            id,
            value(cx),
            move |checked, _, cx| set_value(checked, cx),
            Some(label.into()),
            cx,
        )
    })
}

fn options(pairs: &[(&'static str, &'static str)]) -> Vec<(SharedString, SharedString)> {
    pairs
        .iter()
        .map(|(value, label)| (SharedString::from(*value), SharedString::from(*label)))
        .collect()
}
