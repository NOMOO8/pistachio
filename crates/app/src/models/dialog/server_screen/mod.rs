//! A model server: what it offers, which of its models pi uses, and how pi connects to it.

mod connect;
mod render;
mod save;
mod trial;

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_config::providers::{self, Service};
use pi_config::server::{self, Kind, Offer, OfferedModel};
use pi_config::services;
use pi_config::{ModelSpec, ModelsFile, ProviderInfo, ProviderSpec, SavedModel};

use super::probe::{self, Connection};
use super::{
    ModelsDialog, ModelsDialogEvent, Screen, bottom, count, field, grouped, label, labeled,
};
use crate::hosts::devices::{self, Device};
use crate::models::device::{self as device_models, DeviceModels};
use widgets::{AppIcon, FadingText, QuietButton as _, described_item, light};

/// The tokens of a model's context pi always keeps free: with no more than these, there is no
/// room for an answer.
const PI_KEEPS_FREE: u64 = 4_096;

/// Below this context, answers may be cut short.
const SMALL_CONTEXT: u64 = 8_192;

/// What is wrong with a context of `tokens`, if anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContextSize {
    /// No room for an answer: it can't be saved.
    TooSmall,
    /// Answers may be cut short.
    Small,
}

impl ContextSize {
    fn of(tokens: u64) -> Option<Self> {
        if tokens <= PI_KEEPS_FREE {
            Some(Self::TooSmall)
        } else if tokens < SMALL_CONTEXT {
            Some(Self::Small)
        } else {
            None
        }
    }

    fn message(self) -> String {
        match self {
            Self::TooSmall => widgets::i18n::tf(
                "The context must be above {} tokens: pi keeps that many free, so there is no \
                 room for an answer.",
                &[&grouped(PI_KEEPS_FREE).as_str()],
            ),
            Self::Small => widgets::i18n::t("With a context this small, answers may be cut short."),
        }
    }
}

/// The most rows drawn at once; searching finds the others.
const MOST_ROWS: usize = 150;

/// The key of a server that has none: pi only offers models of providers with one.
const NO_KEY: &str = "none";

/// What to tell when an online server lists no models for a key: a key can be limited to some
/// models, even ones the server no longer has, and then the server refuses every other one.
const LIMITED_KEY: &str = "It lists no models for this key. A key can be limited to some models: \
     check the key's settings where you got it.";

/// Whether an online server answered with no models for the key it was asked with.
fn lists_none_for_key(state: &State, rows: &[Row], key: &str, base_url: &str) -> bool {
    let key = key.trim();
    matches!(state, State::Online)
        && !rows.iter().any(|row| row.offered)
        && !key.is_empty()
        && key != NO_KEY
        && server::location(base_url) == server::Location::Online
}

pub(super) struct ServerScreen {
    /// The provider in the file, when it is not a new one.
    existing: Option<ProviderInfo>,
    /// The online service it is, when it is one Pistachio knows.
    service: Option<&'static Service>,
    /// The addresses to try, the likeliest first.
    urls: Vec<String>,
    pub(super) base_url: Entity<InputState>,
    pub(super) key: Entity<InputState>,
    pub(super) name: Entity<InputState>,
    id: Entity<InputState>,
    search: Entity<InputState>,
    pub(super) by_id: Entity<InputState>,
    api: String,
    kind: Kind,
    state: State,
    pub(super) rows: Vec<Row>,
    /// The connection options show.
    options: bool,
    /// "Remove" was pressed once.
    removing: bool,
    pub(super) error: Option<SharedString>,
    /// The other device its servers run on, once known.
    pub(super) device: Option<Device>,
    /// Whether that device answers over SSH, once known (when it is a saved host).
    reach: Option<Result<(), SharedString>>,
    /// Whether each of its servers answers, by address, once known.
    answering: HashMap<String, bool>,
    /// What Pistachio deployed on that device, when it is a saved host.
    deployed: Option<(Entity<DeviceModels>, Subscription)>,
    /// The model whose "Delete" was pressed once, and whether it is being deleted.
    deleting: Option<(String, bool)>,
    /// Save once the server answers: a model just deployed on a device.
    pub(super) save_when_connected: bool,
    _subscriptions: Vec<Subscription>,
}

enum State {
    /// There is no address to connect to: one of pi's own providers.
    NoAddress,
    Connecting,
    Online,
    /// Only models with an address of their own are there.
    Elsewhere,
    /// Whether it got a key, which it did not take.
    NeedsKey {
        refused: bool,
    },
    NoList(SharedString),
    Offline(SharedString),
}

#[allow(clippy::struct_excessive_bools)] // independent flags
pub(super) struct Row {
    pub(super) spec: ModelSpec,
    /// It is in the file.
    saved: bool,
    ticked: bool,
    /// The server lists it.
    offered: bool,
    not_chat: bool,
    /// Its own address, when it is not the provider's.
    base_url: Option<String>,
    open: bool,
    pub(super) fields: Option<Fields>,
    trial: Trial,
    /// It is in the file as a thinking model.
    saved_reasoning: bool,
    /// Its server's thinking was checked ([`probe::check_thinking`]), and what was found, if
    /// anything could be.
    thinking_checked: bool,
    thinking: Option<probe::ThinkingCheck>,
}

#[cfg(test)]
impl Row {
    pub(super) fn worked(&self) -> bool {
        matches!(self.trial, Trial::Worked(_))
    }

    pub(super) fn trial_text(&self) -> String {
        format!("{:?}", self.trial)
    }
}

/// The fields of a row that was opened.
pub(super) struct Fields {
    name: Entity<InputState>,
    pub(super) context_window: Entity<InputState>,
    pub(super) max_tokens: Entity<InputState>,
    _enter: Vec<Subscription>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Trial {
    None,
    Running,
    Worked(Duration),
    Failed(SharedString),
}

impl Row {
    fn new(spec: ModelSpec) -> Self {
        Self {
            spec,
            saved: false,
            ticked: false,
            offered: false,
            not_chat: false,
            base_url: None,
            open: false,
            fields: None,
            trial: Trial::None,
            saved_reasoning: false,
            thinking_checked: false,
            thinking: None,
        }
    }

    fn saved(model: &SavedModel) -> Self {
        Self {
            saved: true,
            ticked: true,
            saved_reasoning: model.spec.reasoning,
            base_url: model.base_url.clone(),
            ..Self::new(model.spec.clone())
        }
    }

    fn offered(model: OfferedModel) -> Self {
        let max_tokens = model
            .max_tokens
            .or_else(|| server::fitting_max_tokens(model.context_window?));
        Self {
            offered: true,
            not_chat: model.not_chat,
            ..Self::new(ModelSpec {
                id: model.id,
                name: model.name.unwrap_or_default(),
                context_window: model.context_window,
                max_tokens,
                reasoning: model.reasoning.unwrap_or(false),
                images: model.images.unwrap_or(false),
            })
        }
    }

    /// What to call it.
    fn label(&self) -> &str {
        if self.spec.name.is_empty() {
            &self.spec.id
        } else {
            &self.spec.name
        }
    }

    fn matches(&self, search: &str) -> bool {
        search.split_whitespace().all(|word| {
            let word = word.to_lowercase();
            self.spec.id.to_lowercase().contains(&word)
                || self.spec.name.to_lowercase().contains(&word)
        })
    }

    /// What the form says about the model.
    fn spec(&self, cx: &App) -> Result<ModelSpec, String> {
        let mut spec = self.spec.clone();
        if let Some(fields) = &self.fields {
            spec.name = text(&fields.name, cx);
            spec.context_window = tokens(&fields.context_window, &widgets::i18n::t("The context window"), cx)
                .map_err(|error| format!("{}: {error}", spec.id))?;
            spec.max_tokens = tokens(&fields.max_tokens, &widgets::i18n::t("The longest answer"), cx)
                .map_err(|error| format!("{}: {error}", spec.id))?;
        }
        // A context the server gave is checked too, though nobody typed it.
        if spec.context_window.and_then(ContextSize::of) == Some(ContextSize::TooSmall) {
            return Err(widgets::i18n::tf(
                "{}: the context must be above {} tokens.",
                &[&spec.id.as_str(), &grouped(PI_KEEPS_FREE).as_str()],
            ));
        }
        Ok(spec)
    }
}

/// What the catalog knows of the model a server Pistachio runs here offers: its name, whether it
/// thinks here and the context it was started with, which the server may not say.
fn local_facts(base_url: &str, offer: &mut Offer, cx: &App) {
    let Some((model, engine, context)) = chosen_at(base_url, cx) else {
        return;
    };
    for offered in offer
        .models
        .iter_mut()
        .filter(|offered| offered.id == model.id)
    {
        // The catalog's id is not a name: "ternary-bonsai-2-27b" is Ternary Bonsai 2.5 27B.
        offered.name = Some(model.name.clone());
        offered.reasoning = Some(local_models::thinking::thinks(model, engine));
        offered.context_window = offered.context_window.or(Some(context));
    }
}

/// The catalog id of the model a server Pistachio runs at `base_url` offers, and what pi's
/// models.json needs for its thinking (`None` when it does not think there).
fn local_thinking(
    base_url: &str,
    cx: &App,
) -> Option<(String, Option<local_models::thinking::PiThinking>)> {
    let (model, engine, _) = chosen_at(base_url, cx)?;
    Some((
        model.id.clone(),
        local_models::thinking::pi_thinking(model, engine),
    ))
}

/// The model, its context and the engine of a server Pistachio runs at `base_url`: on this
/// computer, or deployed on another device.
fn chosen_at(
    base_url: &str,
    cx: &App,
) -> Option<(
    &'static local_models::catalog::Model,
    &'static local_models::catalog::Engine,
    u64,
)> {
    crate::models::local::local_models(cx)
        .and_then(|models| models.read(cx).chosen_at(base_url))
        .or_else(|| device_models::chosen_at(base_url, cx))
}

/// The models in the file, then the others the server offers: those for conversations first.
fn merge(rows: &mut Vec<Row>, offer: Offer) {
    for row in rows.iter_mut() {
        row.offered = false;
    }
    let mut new = Vec::new();
    for model in offer.models {
        match rows.iter_mut().find(|row| row.spec.id == model.id) {
            Some(row) => row.offered = true,
            None => new.push(Row::offered(model)),
        }
    }
    // What another address offered and nobody wants goes.
    rows.retain(|row| row.saved || row.offered || row.ticked);
    new.sort_by_key(|row| row.not_chat);
    rows.extend(new);
}

/// The address pi is given for what was typed, as saving writes it; as typed when it can't be
/// read, for the request to say what is wrong.
fn pi_base_url(typed: &str, api: &str) -> String {
    server::api_base_url(typed, api).unwrap_or_else(|_| typed.to_owned())
}

fn text(input: &Entity<InputState>, cx: &App) -> String {
    input.read(cx).value().trim().to_owned()
}

fn tokens(input: &Entity<InputState>, what: &str, cx: &App) -> Result<Option<u64>, String> {
    let text = text(input, cx).replace(['_', ',', ' ', '.'], "");
    if text.is_empty() {
        return Ok(None);
    }
    text.parse::<u64>()
        .ok()
        .filter(|number| *number > 0)
        .map(Some)
        .ok_or_else(|| widgets::i18n::tf("{} must be a number of tokens.", &[&what]))
}

/// models.json as the provider that shows would save it.
struct ServerText {
    text: String,
    /// The first model added: `(provider, model id)`.
    select: Option<(String, String)>,
    /// What thinking checks found: `(provider, model id, whether off still thinks)`.
    notes: Vec<(String, String, bool)>,
    /// The provider's ID.
    id: String,
}

impl ServerScreen {
    fn new(window: &mut Window, cx: &mut Context<ModelsDialog>) -> Self {
        let input = |placeholder: &str, window: &mut Window, cx: &mut App| {
            let placeholder = placeholder.to_owned();
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
        };
        let base_url = input("http://192.168.1.20:8000/v1", window, cx);
        let key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(widgets::i18n::t("Paste the key, or $NAME or !command"))
        });
        let search = input(&widgets::i18n::t("Search models"), window, cx);
        let by_id = input(&widgets::i18n::t("Model ID, as the server names it"), window, cx);
        let mut subscriptions = Vec::new();
        for input in [&base_url, &key] {
            subscriptions.push(cx.subscribe_in(
                input,
                window,
                |this, _, event: &InputEvent, _, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.connect_again(cx);
                    }
                },
            ));
        }
        subscriptions.push(cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                cx.notify();
            }
        }));
        subscriptions.push(cx.subscribe_in(
            &by_id,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.add_by_id(window, cx);
                }
            },
        ));
        Self {
            existing: None,
            service: None,
            urls: Vec::new(),
            base_url,
            key,
            name: input(&widgets::i18n::t("How it is called (optional)"), window, cx),
            id: input("ollama", window, cx),
            search,
            by_id,
            api: "openai-completions".to_owned(),
            kind: Kind::Other,
            state: State::NoAddress,
            rows: Vec::new(),
            options: false,
            removing: false,
            error: None,
            device: None,
            reach: None,
            answering: HashMap::new(),
            deployed: None,
            deleting: None,
            save_when_connected: false,
            _subscriptions: subscriptions,
        }
    }

    fn title(&self, cx: &App) -> SharedString {
        if let Some(existing) = &self.existing {
            return existing.label().to_owned().into();
        }
        if let Some(service) = self.service {
            return service.label.into();
        }
        let url = text(&self.base_url, cx);
        server::short_address(&url).to_owned().into()
    }

    /// Whether each model shows whether its server answers: servers on one's own devices.
    fn lights(&self, cx: &App) -> bool {
        self.existing.is_some()
            && server::location(&text(&self.base_url, cx)) != server::Location::Online
    }

    /// The address of a row's server.
    fn url_of(&self, row: &Row, cx: &App) -> String {
        row.base_url
            .clone()
            .unwrap_or_else(|| pi_base_url(&text(&self.base_url, cx), &self.api))
    }

    /// The device is a saved SSH host: it is checked, and models can be deployed on it.
    fn on_host(&self) -> bool {
        self.device
            .as_ref()
            .is_some_and(|device| device.host.is_some())
    }

    /// How many models would be added and removed.
    fn changes(&self) -> (usize, usize) {
        let count = |f: fn(&Row) -> bool| self.rows.iter().filter(|row| f(row)).count();
        (
            count(|row| row.ticked && !row.saved),
            count(|row| !row.ticked && row.saved),
        )
    }
}

impl ModelsDialog {}

fn set(input: &Entity<InputState>, text: &str, window: &mut Window, cx: &mut App) {
    let text = text.to_owned();
    input.update(cx, |input, cx| input.set_value(text, window, cx));
}

#[cfg(test)]
mod tests {
    use super::{ModelSpec, NO_KEY, Row, State, lists_none_for_key};

    #[test]
    fn tells_when_a_key_gets_no_models() {
        let online = "https://api.tokenrouter.com/v1";
        let unlisted = [Row::new(ModelSpec {
            id: "m".into(),
            ..ModelSpec::default()
        })];
        let mut listed = Row::new(ModelSpec::default());
        listed.offered = true;
        let says = |state: &State, rows: &[Row], key: &str, base_url: &str| {
            lists_none_for_key(state, rows, key, base_url)
        };
        assert!(says(&State::Online, &[], "sk-1", online));
        assert!(says(&State::Online, &unlisted, "sk-1", online));
        assert!(!says(&State::Online, &[listed], "sk-1", online));
        assert!(!says(&State::Connecting, &[], "sk-1", online));
        for key in ["", " ", NO_KEY] {
            assert!(!says(&State::Online, &[], key, online));
        }
        // A server of one's own just has none loaded.
        assert!(!says(
            &State::Online,
            &[],
            "sk-1",
            "http://localhost:1234/v1"
        ));
        assert!(!says(
            &State::Online,
            &[],
            "sk-1",
            "http://192.168.1.9:8000/v1"
        ));
    }
}
