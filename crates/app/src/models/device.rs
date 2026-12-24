//! A model deployed on another device over its SSH connection (the scripts of
//! [`local_models::device`]): scanning the device, downloading a suggestion there and starting it
//! there, where it keeps running on its own. pi reaches it at the device's address.
//!
//! One [`DeviceModels`] per saved host, kept while the app runs, so a download goes on when the
//! Models dialog closes.

use std::collections::HashMap;
use std::io::{BufRead as _, BufReader};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use gpui_kit::{App, AppContext as _, Context, Entity, EventEmitter, Global, Task, Window};
use local_models::device::{self, Line, State, Stopped};
use local_models::install::Stage;
use local_models::{Choice, Progress, Setup, catalog};
use pi_config::server;
use remote::{HostId, Ssh};

use crate::models::local::{Scan, Status};
use crate::ui::download::{Details, Part as DownloadPart, ask_to_download_and_run};
use crate::ui::hardware::SCAN_TIME;
use widgets::AppIcon;

#[derive(Debug, Clone)]
pub enum DeviceModelsEvent {
    /// A model runs on the device and answers at `url`; connect pi to it.
    Ready { url: String },
}

/// A script running on the device, which [`Job::stop`] ends.
#[derive(Clone, Default)]
struct Running(Arc<Mutex<Option<Child>>>);

impl Running {
    fn stop(&self) {
        if let Some(mut child) = self.0.lock().unwrap_or_else(PoisonError::into_inner).take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// The download running on the device; one at a time.
struct Job {
    key: String,
    progress: Option<Progress>,
    running: Running,
    _task: Task<()>,
}

pub struct DeviceModels {
    ssh: Arc<Ssh>,
    /// What the device is called.
    label: String,
    /// The host in the addresses pi reaches it at.
    address: String,
    scan: Scan,
    state: State,
    job: Option<Job>,
    /// Setups being started (by key).
    starting: Vec<String>,
    error: Option<String>,
    /// The end of the engine's log, when it stopped before it answered.
    error_log: Option<String>,
    /// Why the device's graphics aren't used, from the last scan.
    graphics_note: Option<device::GraphicsNote>,
}

impl EventEmitter<DeviceModelsEvent> for DeviceModels {}

#[derive(Default)]
struct Registry(HashMap<HostId, Entity<DeviceModels>>);

impl Global for Registry {}

/// The models of the saved host `host`, called `label` and reached at `address`.
pub fn for_host(host: &HostId, label: &str, address: &str, cx: &mut App) -> Entity<DeviceModels> {
    let existing = cx
        .try_global::<Registry>()
        .and_then(|registry| registry.0.get(host).cloned());
    if let Some(models) = existing {
        models.update(cx, |models, _| {
            label.clone_into(&mut models.label);
            address.clone_into(&mut models.address);
        });
        return models;
    }
    let ssh = crate::hosts::hosts(cx)
        .read(cx)
        .ssh(host)
        .unwrap_or_else(|| {
            Arc::new(Ssh::new(remote::Target::Alias {
                alias: host.0.clone(),
            }))
        });
    let models = cx.new(|_| DeviceModels {
        ssh,
        label: label.to_owned(),
        address: address.to_owned(),
        scan: Scan::NotYet,
        state: State::default(),
        job: None,
        starting: Vec::new(),
        error: None,
        error_log: None,
        graphics_note: None,
    });
    cx.default_global::<Registry>()
        .0
        .insert(host.clone(), models.clone());
    models
}

/// The model, its context and the engine deployed at `base_url` on a device, if one is.
pub fn chosen_at(
    base_url: &str,
    cx: &App,
) -> Option<(&'static catalog::Model, &'static catalog::Engine, u64)> {
    let registry = cx.try_global::<Registry>()?;
    registry.0.values().find_map(|models| {
        let models = models.read(cx);
        let setup = models.setup_at(base_url)?;
        let catalog = catalog();
        Some((
            catalog.model(&setup.model)?,
            catalog.engine(&setup.engine)?,
            setup.context,
        ))
    })
}

/// Runs `script` on the device, handing each line it prints to `line` as it comes. `Err` holds
/// what went wrong: the script's `error` line, else ssh's or the script's last words.
fn run_script(
    ssh: &Ssh,
    script: &str,
    running: &Running,
    line: &mut dyn FnMut(Line),
) -> Result<(), String> {
    let mut command = ssh.script_command(script).map_err(|e| e.to_string())?;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    let stdout = child.stdout.take().expect("stdout is piped");
    let stderr = child.stderr.take().expect("stderr is piped");
    *running.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(child);
    let errors = std::thread::spawn(move || {
        BufReader::new(stderr)
            .lines()
            .map_while(Result::ok)
            .filter(|line| !line.trim().is_empty())
            .last()
    });
    let mut error = None;
    for text in BufReader::new(stdout).lines().map_while(Result::ok) {
        match device::parse_line(&text) {
            Some(Line::Error(message)) => error = Some(message),
            Some(parsed) => line(parsed),
            None => {}
        }
    }
    let status = running
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .map(|mut child| child.wait());
    let last = errors.join().ok().flatten();
    match (error, status) {
        (Some(error), _) => Err(error),
        (None, Some(Ok(status))) if status.success() => Ok(()),
        (None, Some(Ok(status))) if status.code() == Some(255) => {
            Err(remote::classify(last.as_deref().unwrap_or_default()).to_string())
        }
        (None, Some(_)) => Err(last.unwrap_or_else(|| "it stopped".to_owned())),
        // Stopped from here.
        (None, None) => Err(String::new()),
    }
}

impl DeviceModels {
    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn scan(&self) -> &Scan {
        &self.scan
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn graphics_note(&self) -> Option<&device::GraphicsNote> {
        self.graphics_note.as_ref()
    }

    /// The end of the engine's log that goes with [`Self::error`], if it stopped.
    pub fn error_log(&self) -> Option<&str> {
        self.error_log.as_deref()
    }

    pub fn is_busy(&self) -> bool {
        self.job.is_some()
    }

    /// `http://<address>:<port>/v1`.
    fn base_url(&self, port: u16) -> String {
        if self.address.contains(':') {
            format!("http://[{}]:{port}/v1", self.address)
        } else {
            format!("http://{}:{port}/v1", self.address)
        }
    }

    fn setup_at(&self, base_url: &str) -> Option<&Setup> {
        let host = server::host_of(base_url);
        if !host.eq_ignore_ascii_case(&self.address) {
            return None;
        }
        self.state
            .setups
            .iter()
            .find(|setup| self.base_url(setup.port) == base_url.trim_end_matches('/'))
    }

    /// Looks at the device (again), over its connection, and makes the suggestions.
    pub fn scan_now(&mut self, cx: &mut Context<Self>) {
        if matches!(self.scan, Scan::Scanning { .. }) {
            return;
        }
        self.scan = Scan::Scanning {
            since: Instant::now(),
            found: false,
        };
        self.error = None;
        let ssh = self.ssh.clone();
        let shown = cx.background_executor().timer(SCAN_TIME);
        cx.spawn(async move |this, cx| {
            let scanned = cx
                .background_spawn(async move {
                    let text = ssh
                        .exec(&device::scan_script())
                        .map_err(|error| error.to_string())?;
                    device::parse_scan(&text)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Scan::Scanning { found, .. } = &mut this.scan {
                    *found = true;
                    cx.notify();
                }
            });
            shown.await;
            let _ = this.update(cx, |this, cx| {
                if !matches!(this.scan, Scan::Scanning { .. }) {
                    return;
                }
                match scanned {
                    Ok(scan) => {
                        let suggestions = device::suggest(&scan.hardware, catalog());
                        if !scan.missing_tools.is_empty() {
                            this.error = Some(format!(
                                "{} needs {} to download models.",
                                this.label,
                                scan.missing_tools.join(" and ")
                            ));
                        }
                        this.state = scan.state;
                        this.graphics_note = scan.graphics_note;
                        this.scan = Scan::Done {
                            hardware: scan.hardware,
                            suggestions,
                        };
                    }
                    Err(error) => {
                        this.scan = Scan::NotYet;
                        this.error = Some(format!("Could not look at {}: {error}", this.label));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// How `choice` stands on the device.
    pub fn status(&self, choice: &Choice) -> Status {
        let key = choice.key();
        if let Some(job) = self.job.as_ref().filter(|job| job.key == key) {
            return Status::Installing(job.progress.clone());
        }
        if self.starting.contains(&key) {
            return Status::Starting;
        }
        let missing = self.state.missing(choice);
        match self.state.setup(&key) {
            Some(setup) => match self.state.runs(setup.port) {
                Some(true) => Status::Running,
                Some(false) => Status::Starting,
                None if missing == 0 => Status::Installed,
                None => Status::Missing(missing),
            },
            None => Status::Missing(missing),
        }
    }

    /// The address of `choice`'s setup.
    pub fn url(&self, choice: &Choice) -> Option<String> {
        self.state
            .setup(&choice.key())
            .map(|setup| self.base_url(setup.port))
    }

    /// Asks whether to download what `choice` needs on the device, showing exactly what that is,
    /// and on a yes downloads it there and starts it. Starts it right away when nothing is
    /// missing.
    pub fn ask_and_set_up(this: &Entity<Self>, choice: &Choice, window: &mut Window, cx: &mut App) {
        let models = this.read(cx);
        let parts = parts(&models.state, choice);
        if parts.is_empty() {
            this.update(cx, |this, cx| this.set_up(choice.clone(), cx));
            return;
        }
        let details = details(&models.label, &models.address, choice, parts);
        let name = format!(
            "{} with {} on {}",
            choice.model.name, choice.engine.name, models.label
        );
        let (this, choice) = (this.downgrade(), choice.clone());
        ask_to_download_and_run(
            &name,
            details,
            move |cx| {
                let _ = this.update(cx, |this, cx| this.set_up(choice.clone(), cx));
            },
            window,
            cx,
        );
    }

    /// Downloads what `choice` needs on the device, records it as set up there, and starts it.
    fn set_up(&mut self, choice: Choice, cx: &mut Context<Self>) {
        if self.job.is_some() {
            return;
        }
        self.error = None;
        let script = match device::install_script(&choice) {
            Ok(script) => script,
            Err(error) => {
                return self.fail(
                    format!("{} could not be set up: {error}", choice.model.name),
                    cx,
                );
            }
        };
        let total = self.state.missing(&choice);
        let (tx, rx) = async_channel::unbounded();
        let running = Running::default();
        let (ssh, thread_running) = (self.ssh.clone(), running.clone());
        let spawned = std::thread::Builder::new()
            .name("device-model-install".into())
            .spawn(move || {
                let result = run_script(&ssh, &script, &thread_running, &mut |line| {
                    if let Line::Progress { model, bytes } = line {
                        let _ = tx.send_blocking(Ok(Progress {
                            stage: if model { Stage::Model } else { Stage::Engine },
                            done: bytes,
                            total,
                        }));
                    }
                });
                let _ = tx.send_blocking(Err(result));
            });
        if let Err(error) = spawned {
            return self.fail(
                format!("{} could not be downloaded: {error}", choice.model.name),
                cx,
            );
        }
        let key = choice.key();
        let task = cx.spawn(async move |this, cx| {
            while let Ok(message) = rx.recv().await {
                let _ = this.update(cx, |this, cx| match message {
                    Ok(progress) => {
                        if let Some(job) = &mut this.job {
                            job.progress = Some(progress);
                        }
                        cx.notify();
                    }
                    Err(result) => this.installed(&choice, result, cx),
                });
            }
        });
        self.job = Some(Job {
            key,
            progress: None,
            running,
            _task: task,
        });
        cx.notify();
    }

    fn installed(&mut self, choice: &Choice, result: Result<(), String>, cx: &mut Context<Self>) {
        if self.job.take().is_none() {
            // Cancelled.
            return;
        }
        match result {
            Ok(()) => self.record(choice, cx),
            Err(error) => self.fail(
                format!("{} could not be set up: {error}", choice.model.name),
                cx,
            ),
        }
        cx.notify();
    }

    /// Records `choice` as set up on the device, with a port of its own, then starts it.
    fn record(&mut self, choice: &Choice, cx: &mut Context<Self>) {
        let key = choice.key();
        let (ssh, mut setups) = (self.ssh.clone(), self.state.setups.clone());
        let new = self.state.setup(&key).is_none();
        let choice = choice.clone();
        self.starting.push(key.clone());
        cx.spawn(async move |this, cx| {
            let saved = cx
                .background_spawn(async move {
                    // What a download added.
                    let state = device::parse_status(
                        &ssh.exec(&device::status_script())
                            .map_err(|error| error.to_string())?,
                    );
                    if new {
                        let port = free_port(&ssh, &state.taken_ports())?;
                        setups.clone_from(&state.setups);
                        setups.push(Setup::of(&choice, port));
                        ssh.exec(&device::save_setups_script(&setups)?)
                            .map_err(|error| error.to_string())?;
                    }
                    Ok::<_, String>(State {
                        setups: if new { setups } else { state.setups.clone() },
                        ..state
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.starting.retain(|starting| *starting != key);
                match saved {
                    Ok(state) => {
                        this.state = state;
                        this.start(&key, cx);
                    }
                    Err(error) => this.fail(format!("The model could not be set up: {error}"), cx),
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Stops the download at once; it goes on where it stopped when asked for again.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = self.job.take() {
            job.running.stop();
            cx.notify();
        }
    }

    /// Starts `choice`'s setup on the device; announces it (to connect pi) once it answers.
    pub fn run(&mut self, choice: &Choice, cx: &mut Context<Self>) {
        self.start(&choice.key(), cx);
    }

    fn start(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.starting.iter().any(|starting| starting == key) {
            return;
        }
        let Some(setup) = self.state.setup(key).cloned() else {
            return;
        };
        let script = match device::run_script(catalog(), &setup) {
            Ok(script) => script,
            Err(error) => return self.fail(format!("The model could not start: {error}"), cx),
        };
        self.error = None;
        self.error_log = None;
        self.starting.push(key.to_owned());
        cx.notify();
        let ssh = self.ssh.clone();
        let key = key.to_owned();
        let setups = self.state.setups.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { start_on_device(&ssh, script, setup, setups) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.starting.retain(|starting| *starting != key);
                match result {
                    Ok((setup, setups)) => {
                        if let Some(setups) = setups {
                            this.state.setups = setups;
                        }
                        this.state.running.retain(|(port, _)| *port != setup.port);
                        this.state.running.push((setup.port, true));
                        cx.emit(DeviceModelsEvent::Ready {
                            url: this.base_url(setup.port),
                        });
                    }
                    Err(failure) => {
                        let label = this.label.clone();
                        let why = match failure.stopped {
                            Some(Stopped::PortTaken) => format!(
                                "the ports Pistachio tried there are taken by other programs \
                                 ({})",
                                failure.ports
                            ),
                            Some(Stopped::OutOfMemory) => format!(
                                "it ran out of memory. Close other programs on {label}, or \
                                 pick a smaller model"
                            ),
                            Some(Stopped::Said(said)) => said,
                            None => failure.message,
                        };
                        this.fail(format!("The model could not start on {label}: {why}"), cx);
                        this.error_log = failure.log;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Whether Pistachio deployed the model that answers at `base_url` here.
    pub fn deployed_at(&self, base_url: &str) -> bool {
        self.setup_at(base_url).is_some()
    }

    /// Reads again what is set up on the device and what runs there.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let ssh = self.ssh.clone();
        cx.spawn(async move |this, cx| {
            let state = cx
                .background_spawn(async move {
                    ssh.exec(&device::status_script())
                        .map(|text| device::parse_status(&text))
                })
                .await;
            match state {
                Ok(state) => {
                    let _ = this.update(cx, |this, cx| {
                        this.state = state;
                        cx.notify();
                    });
                }
                Err(error) => log::info!("reading what runs on a device: {error}"),
            }
        })
        .detach();
    }

    /// Stops the model deployed at `base_url`, forgets it and deletes its model and engine on
    /// the device (unless another setup there uses them). `None` when none is deployed there.
    pub fn remove(
        &mut self,
        base_url: &str,
        cx: &mut Context<Self>,
    ) -> Option<Task<Result<(), String>>> {
        let setup = self.setup_at(base_url)?.clone();
        let others: Vec<Setup> = self
            .state
            .setups
            .iter()
            .filter(|other| other.port != setup.port)
            .cloned()
            .collect();
        let script = match device::remove_script(catalog(), &setup, &others) {
            Ok(script) => script,
            Err(error) => return Some(Task::ready(Err(error))),
        };
        let (ssh, label) = (self.ssh.clone(), self.label.clone());
        Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    run_script(&ssh, &script, &Running::default(), &mut |_| {})
                })
                .await
                .map_err(|error| format!("Could not delete it on {label}: {error}"));
            if result.is_ok() {
                let _ = this.update(cx, |this, cx| {
                    this.state.setups.retain(|other| other.port != setup.port);
                    this.state.running.retain(|(port, _)| *port != setup.port);
                    cx.notify();
                    this.refresh(cx);
                });
            }
            result
        }))
    }

    fn fail(&mut self, error: String, cx: &mut Context<Self>) {
        log::warn!("{error}");
        self.error = Some(error);
        self.error_log = None;
        cx.notify();
    }
}

/// A port on the device that nothing listens on and no setup has (`taken`).
fn free_port(ssh: &Ssh, taken: &[u16]) -> Result<u16, String> {
    let text = ssh
        .exec(&device::port_script(taken))
        .map_err(|error| error.to_string())?;
    text.lines()
        .find_map(|line| match device::parse_line(line) {
            Some(Line::Port(port)) => Some(port),
            _ => None,
        })
        .ok_or_else(|| widgets::i18n::t("no free port on the device"))
}

/// Why starting a model on the device failed.
#[derive(Debug, Default)]
struct StartFailure {
    /// Read from the engine's log, when the engine stopped.
    stopped: Option<Stopped>,
    /// The end of that log.
    log: Option<String>,
    /// Otherwise, what went wrong.
    message: String,
    /// The ports tried, for [`Stopped::PortTaken`] (`39280 and 39281`).
    ports: String,
}

/// Runs `script` ([`device::run_script`] for `setup`). When the engine finds its port taken,
/// `setup` moves to a free port (saved in the device's `setups`) and starts there once more.
/// Returns the setup that runs, with the device's setups when they changed.
fn start_on_device(
    ssh: &Ssh,
    script: String,
    mut setup: Setup,
    mut setups: Vec<Setup>,
) -> Result<(Setup, Option<Vec<Setup>>), StartFailure> {
    let once = |script: &str| -> Result<(), StartFailure> {
        let (mut log, mut exited) = (Vec::new(), false);
        let result = run_script(ssh, script, &Running::default(), &mut |line| match line {
            Line::Log(text) => log.push(text),
            Line::Exited => exited = true,
            _ => {}
        });
        result.map_err(|message| {
            if exited {
                StartFailure {
                    stopped: Some(device::why_stopped(&log)),
                    log: Some(log.join("\n")),
                    ..StartFailure::default()
                }
            } else {
                StartFailure {
                    message,
                    ..StartFailure::default()
                }
            }
        })
    };
    match once(&script) {
        Err(failure) if failure.stopped == Some(Stopped::PortTaken) => {
            let first = setup.port;
            let other = |message: String| StartFailure {
                message,
                ..StartFailure::default()
            };
            let taken: Vec<u16> = setups.iter().map(|s| s.port).chain([first]).collect();
            let port = free_port(ssh, &taken).map_err(other)?;
            log::info!("port {first} is taken on the device; starting on {port}");
            let key = setup.key();
            for saved in setups.iter_mut().filter(|saved| saved.key() == key) {
                saved.port = port;
            }
            ssh.exec(&device::save_setups_script(&setups).map_err(other)?)
                .map_err(|error| other(error.to_string()))?;
            setup.port = port;
            let script = device::run_script(catalog(), &setup).map_err(other)?;
            once(&script)
                .map_err(|failure| StartFailure {
                    ports: format!("{first} and {port}"),
                    ..failure
                })
                .map(|()| (setup, Some(setups)))
        }
        result => result.map(|()| (setup, None)),
    }
}

/// What `choice` still needs on the device.
fn parts(state: &State, choice: &Choice) -> Vec<DownloadPart> {
    let mut parts = Vec::new();
    let engine = choice.engine;
    if !state.engine_installed(engine) {
        let note = match &engine.install {
            catalog::Install::Archive { assets, .. } => assets
                .get(&choice.platform)
                .map_or_else(String::new, |asset| format!("{}, from GitHub", asset.name)),
            _ => String::new(),
        };
        parts.push(DownloadPart {
            icon: AppIcon::Server.into(),
            name: format!("{} {}", engine.name, engine.version()),
            note,
            size: local_models::recommend::engine_download(engine, &choice.platform),
            link: engine.home_page(),
        });
    }
    if !state.model_installed(choice.model, choice.build) {
        let build = choice.build;
        let note = match (&build.note, build.files.len()) {
            (Some(note), _) => note.clone(),
            (None, 1) => format!(
                "{}, from Hugging Face ({})",
                build.files[0].name, build.repo
            ),
            (None, n) => format!("{n} files from Hugging Face ({})", build.repo),
        };
        parts.push(DownloadPart {
            icon: AppIcon::Brain.into(),
            name: format!("{} · {}", choice.model.name, build.quant),
            note,
            size: build.size,
            link: Some(build.page()),
        });
    }
    parts
}

/// What the download dialog says about `choice` on the device `label`.
#[allow(clippy::cast_precision_loss)]
fn details(label: &str, address: &str, choice: &Choice, parts: Vec<DownloadPart>) -> Details {
    let size: u64 = parts.iter().map(|part| part.size).sum();
    let speed = match choice.measured {
        Some(speed) => format!(
            "about {:.0} tokens a second (measured on {})",
            choice.tps, speed.hardware
        ),
        None => format!("about {:.0} tokens a second there (estimated)", choice.tps),
    };
    let mut intro = format!(
        "{} ({} {}) run by {} on {label}: {speed}, using about {:.1} GB of memory. It is \
         downloaded on {label} and runs there until {label} restarts; pi reaches it at {address}, \
         as can anyone on your network.",
        choice.model.name,
        choice.build.quant,
        choice.build.format_label(),
        choice.engine.name,
        choice.memory as f64 / 1e9,
    );
    if choice.streams {
        intro.push_str(
            " The model is larger than the memory: the engine reads parts of it from the disk as \
             it goes.",
        );
    }
    Details {
        intro,
        parts,
        size,
        disk_size: size,
        note: format!(
            "Into ~/{} on {label}. License: {} for the model, {} for {}.",
            device::ROOT,
            choice.model.license,
            choice.engine.license,
            choice.engine.name
        ),
        on: Some(label.to_owned()),
    }
}
