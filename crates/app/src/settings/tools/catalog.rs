//! The tool catalog: what pi reports about its tools in each mode, the switches and texts the
//! user changed, and how each tool is offered to the model.

use super::*;

/// How long pi may take to start and report.
const TIMEOUT: Duration = Duration::from_secs(30);

/// What pi said about one mode's tools.
#[derive(Debug, Clone, Default)]
pub(super) enum Listing {
    #[default]
    Asking,
    Listed(Vec<Tool>),
    Failed(String),
}

/// The fields of a tool's text being edited.
pub(super) struct Editor {
    pub(super) description: Entity<TextareaState>,
    pub(super) guidelines: Entity<TextareaState>,
    _subscriptions: [Subscription; 2],
}

/// The tools of both modes, asked for once per opening of Settings (and again after a switch
/// that changes them). pi's last answer is kept on disk, so the page shows it at once while
/// pi, which takes a second or two to start, is asked again.
#[derive(Default)]
pub struct ToolCatalog {
    pub(super) chat: Listing,
    pub(super) code: Listing,
    /// pi was asked since Settings opened.
    asked: bool,
    /// The tools whose text for the model is shown.
    pub(super) open: HashSet<(Mode, String)>,
    /// Pistachio's tools whose text is being edited.
    pub(super) editing: HashSet<String>,
    /// The text written for the model, by tool (see [`pi_config::tools::Texts`]).
    pub(super) texts: Texts,
    texts_path: PathBuf,
    editors: HashMap<String, Editor>,
    _chat_task: Option<Task<()>>,
    _code_task: Option<Task<()>>,
}

struct ToolCatalogHandle(Entity<ToolCatalog>);

impl Global for ToolCatalogHandle {}

pub fn tool_catalog(cx: &mut App) -> Entity<ToolCatalog> {
    if let Some(handle) = cx.try_global::<ToolCatalogHandle>() {
        return handle.0.clone();
    }
    let texts_path = cx
        .global::<AppConfig>()
        .tools_dir
        .join(pi_config::tools::TEXTS_FILE);
    let tools_dir = cx.global::<AppConfig>().tools_dir.clone();
    let catalog = cx.new(|_| ToolCatalog {
        chat: kept_listing(&tools_dir, Mode::Chat),
        code: kept_listing(&tools_dir, Mode::Code),
        texts: pi_config::tools::load_texts(&texts_path),
        texts_path,
        ..ToolCatalog::default()
    });
    cx.set_global(ToolCatalogHandle(catalog.clone()));
    catalog
}

impl ToolCatalog {
    /// Settings opened: ask pi again when the page is shown (what is known stays shown).
    pub fn mark_stale(&mut self) {
        self.asked = false;
    }

    /// Asks pi, unless it was asked since Settings opened.
    pub(super) fn ask(&mut self, cx: &mut Context<Self>) {
        if self.asked {
            return;
        }
        self.asked = true;
        self.refresh(Mode::Chat, cx);
        self.refresh(Mode::Code, cx);
    }

    /// Asks pi about `mode`'s tools; what is shown stays until the answer arrives.
    fn refresh(&mut self, mode: Mode, cx: &mut Context<Self>) {
        let config = cx.global::<AppConfig>().clone();
        let switches = crate::pi::session::ToolSwitches::current(cx);
        let task = cx.spawn(async move |this, cx| {
            config.child_env.wait().await;
            let listing = match probe(&config, mode, &switches, cx).await {
                Ok((tools, report)) => {
                    let path = kept_path(&config.tools_dir, mode);
                    cx.update(|cx| {
                        crate::app::persist::save_in_background(cx, path, move |path| {
                            std::fs::write(path, report)
                        });
                    });
                    Listing::Listed(tools)
                }
                Err(error) => {
                    log::warn!("could not list pi's tools: {error}");
                    Listing::Failed(error)
                }
            };
            let _ = this.update(cx, |this, cx| {
                match mode {
                    Mode::Chat => this.chat = listing,
                    Mode::Code => this.code = listing,
                }
                cx.notify();
            });
        });
        match mode {
            Mode::Chat => self._chat_task = Some(task),
            Mode::Code => self._code_task = Some(task),
        }
    }

    /// Turns an optional Code tool on or off for sessions started from now on.
    pub(super) fn set_code_tool(&mut self, name: &str, on: bool, cx: &mut Context<Self>) {
        AppSettings::update(cx, |settings| {
            settings.code_tools.retain(|tool| tool != name);
            if on {
                settings.code_tools.push(name.to_owned());
            }
        });
        // With codemode on, the other tools' descriptions say how to call them from scripts.
        self.refresh(Mode::Code, cx);
        cx.notify();
    }

    pub(super) fn toggle_open(&mut self, mode: Mode, name: &str, cx: &mut Context<Self>) {
        let key = (mode, name.to_owned());
        if !self.open.remove(&key) {
            self.open.insert(key);
        }
        cx.notify();
    }

    /// The fields to edit `tool`'s text in, made the first time they are shown.
    pub(super) fn editor(
        &mut self,
        tool: &Tool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> &Editor {
        let name = tool.name.clone();
        if !self.editors.contains_key(&name) {
            let field = |text: String, window: &mut Window, cx: &mut Context<Self>| {
                cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .auto_grow(2, 18)
                        .default_value(text)
                })
            };
            let description = field(tool.description.clone(), window, cx);
            let guidelines = field(tool.guidelines.join("\n"), window, cx);
            let changed = |name: String| {
                move |this: &mut Self,
                      _: Entity<TextareaState>,
                      event: &InputEvent,
                      cx: &mut Context<Self>| {
                    if let InputEvent::Change = event {
                        this.edited(&name, cx);
                    }
                }
            };
            let subscriptions = [
                cx.subscribe(&description, changed(name.clone())),
                cx.subscribe(&guidelines, changed(name.clone())),
            ];
            self.editors.insert(
                name.clone(),
                Editor {
                    description,
                    guidelines,
                    _subscriptions: subscriptions,
                },
            );
        }
        &self.editors[&name]
    }

    /// Saves what the fields of `name` say, for conversations started from now on, and counts
    /// it at once.
    fn edited(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(editor) = self.editors.get(name) else {
            return;
        };
        let description = editor.description.read(cx).value().to_string();
        let guidelines = guideline_lines(&editor.guidelines.read(cx).value());
        for listing in [&mut self.chat, &mut self.code] {
            if let Listing::Listed(tools) = listing
                && let Some(tool) = tools.iter_mut().find(|tool| tool.name == name)
            {
                tool.description.clone_from(&description);
                tool.guidelines.clone_from(&guidelines);
            }
        }
        self.texts.insert(
            name.to_owned(),
            Text {
                description: Some(description),
                guidelines: Some(guidelines),
            },
        );
        self.save_texts(cx);
        cx.notify();
    }

    /// Opens the fields to edit `tool`'s text, the description focused.
    pub(super) fn start_editing(
        &mut self,
        tool: &Tool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editors.remove(&tool.name);
        let field = self.editor(tool, window, cx).description.clone();
        field.update(cx, |field, cx| field.focus(window, cx));
        self.editing.insert(tool.name.clone());
        cx.notify();
    }

    /// Back to the text as the model reads it (what was typed is saved already).
    pub(super) fn stop_editing(&mut self, name: &str, cx: &mut Context<Self>) {
        self.editing.remove(name);
        self.editors.remove(name);
        cx.notify();
    }

    /// Back to the tool's own text: pi is asked again for it.
    pub(super) fn reset(&mut self, mode: Mode, name: &str, cx: &mut Context<Self>) {
        self.texts.remove(name);
        self.editors.remove(name);
        self.editing.remove(name);
        // Written before pi is asked, so it reads the text without the change.
        let _ = pi_config::tools::save_texts(&self.texts_path, &self.texts);
        self.refresh(mode, cx);
        cx.notify();
    }

    fn save_texts(&self, cx: &App) {
        let texts = self.texts.clone();
        crate::app::persist::save_in_background(cx, self.texts_path.clone(), move |path| {
            pi_config::tools::save_texts(path, &texts)
        });
    }
}

/// The guidelines in an edited field: one per line, empty lines left out.
pub(super) fn guideline_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The file pi's last report on `mode`'s tools is kept in.
pub(super) fn kept_path(tools_dir: &Path, mode: Mode) -> PathBuf {
    tools_dir.join(format!("last-{}-tools.json", mode_id(mode)))
}

/// pi's last report on `mode`'s tools, to show until it answers again.
pub(super) fn kept_listing(tools_dir: &Path, mode: Mode) -> Listing {
    std::fs::read_to_string(kept_path(tools_dir, mode))
        .ok()
        .and_then(|report| parse(&report))
        .map_or(Listing::Asking, Listing::Listed)
}

/// Starts a pi like a conversation in `mode` with the probe extension and reads its report:
/// the tools, and the report itself, to keep. A Code one gets the optional tools that are on,
/// as sessions do.
async fn probe(
    config: &AppConfig,
    mode: Mode,
    switches: &crate::pi::session::ToolSwitches,
    cx: &mut AsyncApp,
) -> Result<(Vec<Tool>, String), String> {
    let dir = &config.tools_dir;
    let probe = pi_config::tools::install_probe(dir)
        .map_err(|error| format!("Could not write {}: {error}", dir.display()))?;
    let mut options = crate::pi::session::probe_options(config, mode);
    switches.apply(mode, &mut options);
    options
        .extra_args
        .extend(["--extension".into(), probe.into()]);
    let (process, events) = pi_rpc::PiProcess::spawn(&options)
        .map_err(|error| format!("Could not start pi: {error}"))?;
    // Dropping the process stops pi: when it answered, or when it took too long.
    let process = Arc::new(Mutex::new(Some(process)));
    let timed_out = Arc::new(AtomicBool::new(false));
    let timer = cx.background_executor().timer(TIMEOUT);
    let _watchdog = cx.background_spawn({
        let (process, timed_out) = (process.clone(), timed_out.clone());
        async move {
            timer.await;
            timed_out.store(true, Ordering::Relaxed);
            drop(
                process
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take(),
            );
        }
    });
    let found = loop {
        match events.recv().await {
            Ok(ClientEvent::ExtensionUi(request)) => {
                if let ExtensionUiMethod::SetStatus {
                    status_key,
                    status_text: Some(text),
                } = request.method
                    && status_key == pi_config::tools::STATUS_KEY
                {
                    break parse(&text)
                        .map(|tools| (tools, text))
                        .ok_or_else(|| "pi's answer could not be read.".to_owned());
                }
            }
            Ok(ClientEvent::Disconnected) | Err(_) => {
                if timed_out.load(Ordering::Relaxed) {
                    break Err("pi did not answer in time.".to_owned());
                }
                let tail = process
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .as_ref()
                    .map_or_else(Vec::new, pi_rpc::PiProcess::stderr_tail);
                let detail = tail
                    .last()
                    .map_or_else(String::new, |line| format!(": {line}"));
                break Err(format!("pi stopped before it answered{detail}"));
            }
            Ok(_) => {}
        }
    };
    drop(
        process
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take(),
    );
    found
}

/// How a tool is offered in a mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Offer {
    /// Always, while its mode is used.
    Always,
    /// Only while web search is on in a chat.
    WithWebSearch,
    /// When its switch is on (Python in chats, the optional Code tools).
    Switch(bool),
    /// When its switch is on and the sandbox too (`request_user_help`).
    WithSandbox { on: bool, sandbox: bool },
}

impl Offer {
    /// Whether it goes along with every message (and counts in the meter).
    pub(super) fn counted(self) -> bool {
        matches!(
            self,
            Self::Always
                | Self::Switch(true)
                | Self::WithSandbox {
                    on: true,
                    sandbox: true
                }
        )
    }

    /// Its switch, if it has one: whether it is on.
    pub(super) fn switch(self) -> Option<bool> {
        match self {
            Self::Switch(on) | Self::WithSandbox { on, .. } => Some(on),
            Self::Always | Self::WithWebSearch => None,
        }
    }

    /// Switched off.
    pub(super) fn off(self) -> bool {
        self.switch() == Some(false)
    }

    /// Offered only sometimes: while web search is on, or (switched on) while the sandbox is.
    pub(super) fn sometimes(self) -> bool {
        matches!(
            self,
            Self::WithWebSearch
                | Self::WithSandbox {
                    on: true,
                    sandbox: false
                }
        )
    }
}

/// The switches and the sandbox, as they stand, for [`offer`].
#[allow(clippy::struct_excessive_bools)] // independent switches
pub(super) struct Switches<'a> {
    pub(super) python: bool,
    pub(super) code_tools: &'a [String],
    pub(super) help: bool,
    pub(super) sandbox: bool,
    /// `generate_image` in chats.
    pub(super) images: bool,
}

/// How `tool` is offered in `mode`; `None` for one pi has but never offers there.
pub(super) fn offer(mode: Mode, tool: &Tool, switches: &Switches) -> Option<Offer> {
    let name = tool.name.as_str();
    match mode {
        Mode::Chat if deepsearch::TOOL_NAMES.contains(&name) => Some(Offer::WithWebSearch),
        Mode::Chat if name == python_tool::TOOL_NAME => Some(Offer::Switch(switches.python)),
        Mode::Chat if name == image_gen::TOOL => Some(Offer::Switch(switches.images)),
        Mode::Code if OPTIONAL_CODE_TOOLS.contains(&name) => Some(Offer::Switch(
            switches.code_tools.iter().any(|tool| tool == name),
        )),
        Mode::Code if name == sandbox::help::TOOL => Some(Offer::WithSandbox {
            on: switches.help,
            sandbox: switches.sandbox,
        }),
        _ => tool.active.then_some(Offer::Always),
    }
}

/// Where a tool's row goes: Pistachio's `request_user_help` then `monitor` at the top, switched on
/// or off; then the ones offered with every message, then the others; within each, the largest
/// first.
pub(super) fn order(tool: &Tool, offer: Offer) -> (u8, bool, bool, std::cmp::Reverse<usize>) {
    let pinned = match tool.name.as_str() {
        sandbox::help::TOOL => 0,
        sandbox::monitor::TOOL => 1,
        _ => 2,
    };
    (
        pinned,
        !offer.counted(),
        offer.off(),
        std::cmp::Reverse(tool.context_chars()),
    )
}

/// Whether the sandbox is on (Settings → Sandboxing & Security), for tools offered only then.
pub(super) fn sandbox_on(cx: &mut App) -> bool {
    sandbox::SUPPORTED && crate::pi::security::security(cx).read(cx).settings.enabled
}

/// Whether the tool comes with Pistachio, so its text can be edited.
pub(super) fn ours(tool: &Tool, app_dir: Option<&Path>) -> bool {
    tool.extension
        .as_ref()
        .is_some_and(|path| app_dir.is_some_and(|dir| path.starts_with(dir)))
}

/// Tokens for `chars`, for people: `640`, `1.2k`.
pub(super) fn tokens(chars: usize) -> String {
    let tokens = chars.div_ceil(CHARS_PER_TOKEN);
    if tokens < 1000 {
        tokens.to_string()
    } else {
        #[allow(clippy::cast_precision_loss)]
        let thousands = tokens as f64 / 1000.;
        format!("{thousands:.1}k")
    }
}

/// `4960` as `4,960`.
pub(super) fn thousands(number: usize) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

pub(super) fn mode_id(mode: Mode) -> &'static str {
    match mode {
        Mode::Chat => "chat",
        Mode::Code => "code",
    }
}

/// Our own short account of a tool; for one we don't know, the first sentence it gives the
/// model.
pub(super) fn summary(tool: &Tool) -> String {
    let known = match tool.name.as_str() {
        "read" => widgets::i18n::t("Reads a file, or looks at an image, in the folder."),
        "bash" => widgets::i18n::t("Runs a shell command in the folder."),
        "edit" => widgets::i18n::t("Changes part of a file by replacing exact text."),
        "write" => widgets::i18n::t("Creates a file, or replaces all of its content."),
        "grep" => widgets::i18n::t(
            "Searches the contents of files, faster and tidier than grep in bash.",
        ),
        "find" => widgets::i18n::t("Finds files by name pattern."),
        "ls" => widgets::i18n::t("Lists a folder's contents."),
        "codemode" => widgets::i18n::t(
            "Writes a short script that calls several tools at once and keeps only what matters.",
        ),
        sandbox::help::TOOL => widgets::i18n::t(
            "Asks you to do a step the sandbox blocks (it runs nothing) and tells the model your answer.",
        ),
        sandbox::monitor::TOOL => widgets::i18n::t(
            "Watches a command in the background (CI, builds, servers) and wakes the model when its output needs it.",
        ),
        image_gen::TOOL => widgets::i18n::t(
            "Makes a picture on this computer with the model from Settings → Image generation.",
        ),
        "powershell" => widgets::i18n::t("Runs a PowerShell command."),
        "web_search" => widgets::i18n::t("Searches the web: titles, links and short snippets."),
        "web_fetch" => widgets::i18n::t("Reads a web page or PDF as text."),
        "python" => widgets::i18n::t(
            "Runs short Python programs in a sealed sandbox: maths, text, dates, checks.",
        ),
        _ => String::new(),
    };
    if !known.is_empty() {
        return known;
    }
    let description = tool.description.trim();
    let first = description
        .find(". ")
        .map_or(description, |end| &description[..=end]);
    let first = first.lines().next().unwrap_or_default();
    if first.chars().count() > 140 {
        first.chars().take(139).collect::<String>() + "…"
    } else {
        first.to_owned()
    }
}

/// "a, b and c".
pub(super) fn list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Where a tool comes from: pi, Pistachio, or an extension (by its file or folder name).
pub(super) fn origin(tool: &Tool, app_dir: Option<&Path>) -> String {
    let Some(path) = &tool.extension else {
        return "pi".into();
    };
    if ours(tool, app_dir) {
        return "Pistachio".into();
    }
    // `…/name/index.ts` is named by its folder.
    let stem = path.file_stem().map(|stem| stem.to_string_lossy());
    let name = match stem.as_deref() {
        Some("index") | None => path
            .parent()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned()),
        Some(stem) => Some(stem.to_owned()),
    };
    name.unwrap_or_else(|| widgets::i18n::t("extension"))
}
