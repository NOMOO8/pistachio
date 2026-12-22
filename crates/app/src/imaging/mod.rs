//! Image generation: its models, its engine's server, and its settings.
//!
//! This keeps the downloaded models and engine, which one fits this computer, and the engine's
//! server, kept running while the `generate_image` tool is on and a model is there (see
//! [`image_gen`]).
//!
//! Downloads go through [`crate::models::store`]: models to `images/models/<id>/`, the engine's
//! archives to `images/engines/<id>/`, each file pinned and checked. A model's download also
//! fetches the engine when it is missing; both run at once.

pub mod ui;

use std::path::PathBuf;
use std::time::Instant;

use gpui_kit::{App, AppContext as _, Context, Entity, Global, Subscription, Task};
use image_gen::catalog::{ImageModel, MODELS};
use image_gen::engine::{BUILDS, EngineBuild};
use image_gen::fit::{Fit, fit, suggested};
use image_gen::server::Server;
use local_models::hardware::Hardware;

use crate::app::config::AppConfig;
use crate::app::settings::AppSettings;
use crate::models::store::{Downloadable, Fetch, ModelStore, StoreEvent};

impl Downloadable for ImageModel {
    fn id(&self) -> &'static str {
        self.id
    }

    fn fetches(&self) -> Vec<Fetch> {
        self.files
            .iter()
            .map(|file| Fetch {
                name: file.name,
                size: file.size,
                sha256: file.sha256,
                url: file.url(),
            })
            .collect()
    }

    fn revision(&self) -> &'static str {
        self.files[0].revision
    }
}

impl Downloadable for EngineBuild {
    fn id(&self) -> &'static str {
        self.id
    }

    fn fetches(&self) -> Vec<Fetch> {
        self.archives
            .iter()
            .map(|archive| Fetch {
                name: archive.name,
                size: archive.size,
                sha256: archive.sha256,
                url: archive.url(),
            })
            .collect()
    }

    fn revision(&self) -> &'static str {
        image_gen::engine::COMMIT
    }
}

pub type ImageModels = ModelStore<ImageModel>;
pub type Engines = ModelStore<EngineBuild>;

/// This computer, once looked at.
#[derive(Debug, Clone)]
pub enum Computer {
    Scanning,
    Known {
        hardware: Box<Hardware>,
        /// The engine build for it, or why there is none.
        engine: Result<&'static EngineBuild, String>,
    },
}

/// The scan the user asked for on Settings → Image generation, as the page shows it. The app
/// looks at this computer by itself at startup (for the engine); the page shows what it found,
/// and how each model fits, once asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// Not asked for in this run (it may have been in an earlier one, see
    /// [`crate::app::ui_state::UiState::image_scan_shown`]).
    NotYet,
    /// Since when; `found` once the scan ended, which still shows until
    /// [`crate::ui::hardware::SCAN_TIME`] passed.
    Scanning {
        since: Instant,
        found: bool,
    },
    Done,
}

/// The engine's server.
#[derive(Debug)]
pub enum Engine {
    /// Not needed: the tool is off, or no model is there.
    Off,
    Starting(&'static str),
    Running(Server),
    Failed(&'static str, String),
}

pub struct Imaging {
    pub dir: PathBuf,
    pub models: Entity<ImageModels>,
    pub engines: Entity<Engines>,
    pub computer: Computer,
    pub look: Look,
    pub engine: Engine,
    /// What the server was last asked to be (a model id), to start again when it changes.
    wanted: Option<&'static str>,
    /// The engine build fetched along with the model download, counted in its progress.
    engine_download: Option<&'static EngineBuild>,
    _start: Option<Task<()>>,
    /// Repaints while the scan's bar fills.
    _ticking: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
    _quit: Subscription,
}

struct ImagingHandle(Entity<Imaging>);

impl Global for ImagingHandle {}

pub fn init(cx: &mut App) {
    let dir = cx.try_global::<AppConfig>().map_or_else(
        || image_gen::default_dir(pi_sessions::app_dir()),
        |config| config.images_dir.clone(),
    );
    let imaging = cx.new(|cx| Imaging::new(dir, cx));
    cx.set_global(ImagingHandle(imaging.clone()));
    imaging.update(cx, |imaging, cx| imaging.scan(cx).detach());
}

pub fn imaging(cx: &App) -> Entity<Imaging> {
    cx.global::<ImagingHandle>().0.clone()
}

/// `None` before [`init`] (in tests that don't need it).
pub fn try_imaging(cx: &App) -> Option<Entity<Imaging>> {
    cx.try_global::<ImagingHandle>()
        .map(|handle| handle.0.clone())
}

impl Imaging {
    fn new(dir: PathBuf, cx: &mut Context<Self>) -> Self {
        if !cfg!(test) {
            // A server an earlier run left (the app crashed) holds memory for nothing.
            local_models::stop_orphans(&dir);
            image_gen::server::forget_leftover(&dir);
        }
        let models = cx.new(|_| ImageModels::new(Some(dir.join("models")), MODELS));
        let engines = cx.new(|_| Engines::new(Some(dir.join("engines")), BUILDS));
        let subscriptions = vec![
            cx.subscribe(&models, |this, _, event: &StoreEvent, cx| {
                this.on_store(event, cx);
            }),
            cx.subscribe(&engines, |this, _, event: &StoreEvent, cx| {
                this.on_store(event, cx);
            }),
            cx.observe(&models, |_, _, cx| cx.notify()),
            cx.observe(&engines, |_, _, cx| cx.notify()),
            // The chosen model, and the Code sessions' tool switch.
            cx.observe_global::<AppSettings>(|this, cx| this.ensure_server(cx)),
        ];
        let quit = cx.on_app_quit(|this, _| {
            this.engine = Engine::Off;
            async {}
        });
        Self {
            dir,
            models,
            engines,
            computer: Computer::Scanning,
            look: Look::NotYet,
            engine: Engine::Off,
            wanted: None,
            engine_download: None,
            _start: None,
            _ticking: None,
            _subscriptions: subscriptions,
            _quit: quit,
        }
    }

    fn on_store(&mut self, event: &StoreEvent, cx: &mut Context<Self>) {
        if matches!(event, StoreEvent::Installed(_)) {
            self.ensure_server(cx);
        }
        cx.notify();
    }

    /// Looks at this computer in the background: which engine build and models fit.
    fn scan(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let root = self.dir.clone();
        let env = cx
            .try_global::<AppConfig>()
            .map(|config| config.child_env.clone());
        cx.spawn(async move |this, cx| {
            let computer = cx
                .background_spawn(async move {
                    let path = env.and_then(|env| {
                        env.vars()
                            .iter()
                            .find(|(name, _)| name == "PATH")
                            .map(|(_, value)| value.clone())
                    });
                    let hardware = local_models::hardware::scan(&root, path.as_deref());
                    let engine = image_gen::engine::for_hardware(
                        &hardware,
                        image_gen::engine::glibc_version(),
                    );
                    Computer::Known {
                        hardware: Box::new(hardware),
                        engine,
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.computer = computer;
                this.ensure_server(cx);
                cx.notify();
            });
        })
    }

    /// Scans this computer (again) because the user asked, on Settings → Image generation, and
    /// remembers that they did.
    pub fn look_now(&mut self, cx: &mut Context<Self>) {
        if matches!(self.look, Look::Scanning { .. }) {
            return;
        }
        self.look = Look::Scanning {
            since: Instant::now(),
            found: false,
        };
        crate::app::ui_state::UiState::update(cx, |state| state.image_scan_shown = true);
        let scanned = self.scan(cx);
        // Long enough to see that it looked; a scan is often quicker.
        let shown = cx
            .background_executor()
            .timer(crate::ui::hardware::SCAN_TIME);
        cx.spawn(async move |this, cx| {
            scanned.await;
            let _ = this.update(cx, |this, cx| {
                if let Look::Scanning { found, .. } = &mut this.look {
                    *found = true;
                    cx.notify();
                }
            });
            shown.await;
            let _ = this.update(cx, |this, cx| {
                this.look = Look::Done;
                this._ticking = None;
                cx.notify();
            });
        })
        .detach();
        // The bar fills by the clock: repaint while it does.
        self._ticking = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(widgets::spinner::FRAME)
                    .await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        }));
        cx.notify();
    }

    /// Whether the page shows what the scan found and how each model fits: once asked for,
    /// in this run or an earlier one, and not while it scans.
    pub fn shows_fit(&self, cx: &App) -> bool {
        match self.look {
            Look::Done => true,
            Look::Scanning { .. } => false,
            Look::NotYet => cx
                .try_global::<crate::app::ui_state::UiState>()
                .is_some_and(|state| state.image_scan_shown),
        }
    }

    pub fn hardware(&self) -> Option<&Hardware> {
        match &self.computer {
            Computer::Known { hardware, .. } => Some(hardware),
            Computer::Scanning => None,
        }
    }

    /// The engine build for this computer (`None` while looking, or when there is none).
    pub fn build(&self) -> Option<&'static EngineBuild> {
        match &self.computer {
            Computer::Known {
                engine: Ok(build), ..
            } => Some(build),
            _ => None,
        }
    }

    /// Why this computer can't make pictures, if it can't.
    pub fn unavailable(&self) -> Option<&str> {
        match &self.computer {
            Computer::Known {
                engine: Err(why), ..
            } => Some(why),
            _ => None,
        }
    }

    pub fn fit(&self, model: &ImageModel) -> Option<Fit> {
        self.hardware().map(|hardware| fit(model, hardware))
    }

    pub fn suggested(&self) -> &'static ImageModel {
        self.hardware().map_or(&MODELS[0], suggested)
    }

    pub fn engine_installed(&self, cx: &App) -> bool {
        self.build()
            .is_some_and(|build| self.engines.read(cx).is_installed(build.id))
    }

    pub fn model_installed(&self, model: &ImageModel, cx: &App) -> bool {
        self.models.read(cx).is_installed(model.id)
    }

    /// A model is ready when it and the engine are both downloaded.
    pub fn any_ready(&self, cx: &App) -> bool {
        self.engine_installed(cx) && MODELS.iter().any(|model| self.model_installed(model, cx))
    }

    /// The model pictures are made with: the chosen one if downloaded, else any downloaded one.
    pub fn active_model(&self, cx: &App) -> Option<&'static ImageModel> {
        let chosen = cx
            .try_global::<AppSettings>()
            .map_or_default(|settings| settings.image_model.clone());
        image_gen::catalog::model(&chosen)
            .filter(|model| self.model_installed(model, cx))
            .or_else(|| {
                MODELS
                    .iter()
                    .rev()
                    .find(|model| self.model_installed(model, cx))
            })
    }

    /// Downloads `model`, and the engine if it is missing, and makes it the one in use.
    pub fn download(&mut self, model: &'static ImageModel, cx: &mut Context<Self>) {
        self.fetch(model, cx);
        AppSettings::update(cx, |settings| {
            model.id.clone_into(&mut settings.image_model);
        });
    }

    /// Downloads `model`, and the engine if it is missing.
    pub fn fetch(&mut self, model: &'static ImageModel, cx: &mut Context<Self>) {
        self.engine_download = None;
        if let Some(build) = self.build()
            && !self.engines.read(cx).is_installed(build.id)
        {
            if self.engines.read(cx).download().is_none() {
                self.engines
                    .update(cx, |engines, cx| engines.start_download(build, cx));
            }
            self.engine_download = Some(build);
        }
        self.models
            .update(cx, |models, cx| models.start_download(model, cx));
    }

    /// Stops the downloads of `model` and of the engine.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.models.update(cx, |models, _| models.cancel_download());
        self.engines
            .update(cx, |engines, _| engines.cancel_download());
    }

    pub fn remove(&mut self, model: &'static ImageModel, cx: &mut Context<Self>) {
        if self.wanted == Some(model.id) {
            self.wanted = None;
            self.engine = Engine::Off;
        }
        self.models
            .update(cx, |models, cx| models.remove(model.id, cx));
        self.ensure_server(cx);
    }

    /// Bytes downloaded of `model` so far, and in all, with the engine's when it comes along.
    pub fn progress(&self, model: &ImageModel, cx: &App) -> Option<(u64, u64)> {
        let models = self.models.read(cx);
        let download = models
            .download()
            .filter(|download| download.model.id == model.id)?;
        let (mut done, mut total) = (download.done, download.total);
        // The engine counts until both are there, also once it is done first.
        if let Some(build) = self.engine_download {
            let engines = self.engines.read(cx);
            total += build.size();
            done += match engines.download() {
                Some(engine) if engine.model.id == build.id => engine.done,
                _ if engines.is_installed(build.id) => build.size(),
                _ => 0,
            };
        }
        Some((done, total))
    }

    /// Whether the tool is on in chats or Code sessions.
    pub fn tool_on(&self, cx: &App) -> bool {
        image_gen::chat_enabled(&self.dir)
            || cx.try_global::<AppSettings>().is_some_and(|settings| {
                settings
                    .code_tools
                    .iter()
                    .any(|tool| tool == image_gen::TOOL)
            })
    }

    /// Starts, restarts or stops the server as the tool, the downloads and the chosen model say.
    pub fn ensure_server(&mut self, cx: &mut Context<Self>) {
        let wanted = self
            .tool_on(cx)
            .then(|| self.active_model(cx))
            .flatten()
            .filter(|_| self.engine_installed(cx));
        if let Engine::Running(server) = &mut self.engine
            && !server.is_running()
        {
            // It stopped by itself: start it again.
            self.engine = Engine::Off;
            self.wanted = None;
        }
        if wanted.map(|model| model.id) == self.wanted {
            return;
        }
        self.wanted = wanted.map(|model| model.id);
        // Stops the one running for another model first.
        self.engine = Engine::Off;
        let (Some(model), Some(build)) = (wanted, self.build()) else {
            self._start = None;
            cx.notify();
            return;
        };
        self.engine = Engine::Starting(model.id);
        let engine_dir = self.dir.join("engines").join(build.id);
        let model_dir = self.dir.join("models").join(model.id);
        let images = self.dir.clone();
        self._start = Some(cx.spawn(async move |this, cx| {
            let started = cx
                .background_spawn(async move {
                    let bin = image_gen::engine::unpack(&engine_dir, build)
                        .map_err(|error| format!("unpacking the engine: {error}"))?;
                    Server::start(&bin, model, &model_dir, &images)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.wanted != Some(model.id) {
                    return;
                }
                this.engine = match started {
                    Ok(server) => Engine::Running(server),
                    Err(error) => {
                        log::warn!("the image engine did not start: {error}");
                        Engine::Failed(model.id, error)
                    }
                };
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Starts the server again after it failed.
    pub fn retry(&mut self, cx: &mut Context<Self>) {
        self.wanted = None;
        self.engine = Engine::Off;
        self.ensure_server(cx);
    }
}
