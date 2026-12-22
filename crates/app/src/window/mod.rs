//! The main window, which puts everything together, and what drives it whole (demo, benchmark).
//!
//! Its layout: sidebar | chat (+ terminal below) | right panel.

mod bench;
mod chats;
mod demo_runner;
mod drafts;
mod events;
mod files;
mod header;
mod hosts;
mod modes;
mod pages;
mod panels;
mod pi_setup;
mod projects;
mod release_sheet;
mod render;
pub mod replace_models;
mod scripted;
mod sessions;
mod side;
#[cfg(test)]
mod tests;
mod update_prompt;
mod welcome;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::{
    ActiveTheme as _, IconName, Selectable as _, Sizable as _, TitleBar, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_sessions::SessionSummary;

use pi_sessions::Mode;

use crate::app::actions::{
    CheckForUpdates, FindInChat, FocusComposer, NewChat, OpenLogin, OpenSettings, ReloadSession,
    ResumeSession, ShowChatMode, ShowCodeMode, ShowDiff, ShowFiles, ShowProjects, ToggleRightPanel,
    ToggleSidebar, ToggleTerminal, WINDOW_CONTEXT,
};
use crate::app::config::AppConfig;
use crate::app::settings::AppSettings;
use crate::app::ui_state::{LastSession, UiState};
use crate::chat::{ChatEvent, ChatView, ComposerEvent, Draft};
use crate::hosts::HostsEvent;
use crate::hosts::ui::{
    AddHost, AddHostEvent, ConnectFlow, ConnectFlowEvent, EditHost, EditHostEvent, ManageHosts,
    ManageHostsEvent, SavedHostAction,
};
use crate::models::dialog::Open as ModelsOpen;
use crate::panels::{RightPanel, RightPanelEvent, RightTab, TerminalPanel, TerminalPanelEvent};
use crate::pi::session::PiSession;
use crate::settings::view::{SettingsEvent, SettingsView};
use crate::sidebar::{Activity, Sidebar, SidebarEvent};
use remote::HostId;
use widgets::QuietButton as _;
use widgets::dialog::{on_submit, open_form_dialog};
use widgets::{AppIcon, TOP_BAR_HEIGHT, TRAFFIC_LIGHT_INSET, WindowDrag};

use drafts::{DraftKey, Drafts};

/// Identifies the notification of "Check for updates", so that the result takes its place.
struct UpdateCheck;

/// Registers the window's key bindings and global models, once per process.
pub fn init(cx: &mut App) {
    crate::chat::init(cx);
    crate::panels::terminal_panel::init(cx);
    crate::hosts::init(cx);
}

/// Brings the main window back (Dock icon clicked, or a closed window on macOS), opening a
/// new one only if none exists.
pub fn reopen(cx: &mut App) {
    let windows = cx.windows();
    if windows.is_empty() {
        open_main_window(cx);
    } else {
        for handle in windows {
            let _ = handle.update(cx, |_, window, _| window.activate_window());
        }
    }
    cx.activate(true);
}

/// Hides the app instead of closing its window (macOS): chats that are still working keep
/// running, and clicking the Dock icon brings everything back as it was.
fn keep_alive_on_close(window: &mut Window, cx: &mut App) {
    if cfg!(target_os = "macos") {
        window.on_window_should_close(cx, |_, cx| {
            cx.hide();
            false
        });
    }
}

pub fn open_main_window(cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(1320.), px(860.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(560.), px(420.))),
        app_id: Some("pistachio".into()),
        ..TitleBar::window_options()
    };
    // GPUI caps a window that is not focused at 30 fps, so hovering it while another app
    // is in front (a common case) answered up to 33 ms late. Frames are still drawn only
    // when something changes; 60 fps keeps hover snappy. A benchmark run, which macOS may
    // keep in the background, measures what an active window does.
    let options = WindowOptions {
        inactive_frame_interval: (!crate::app::perf::bench_requested())
            .then_some(std::time::Duration::from_micros(16_667)),
        ..options
    };
    let opened = open_window(options, cx, |window, cx| {
        crate::app::theme::sync_with_window(window, cx);
        // Shown by X11 window managers and in task lists; macOS shows the app's name itself.
        if cfg!(target_os = "linux") {
            window.set_window_title("Pistachio");
        }
        keep_alive_on_close(window, cx);
        crate::app::perf::frame("startup: first frame", window);
        window.on_next_frame(|_, cx| {
            cx.spawn(async |cx| cx.update(crate::app::actions::install_menus))
                .detach();
        });
        cx.new(|cx| MainWindow::new(window, cx))
    });
    if let Err(error) = opened {
        log::error!("failed to open the main window: {error:#}");
    }
}

/// Layout of a cached child view: views only re-render when they notify, so streaming
/// in the chat never re-renders the sidebar, panels or terminal (and vice versa).
fn full() -> StyleRefinement {
    StyleRefinement::default().size_full()
}

/// Moves keyboard focus to `chat`'s composer.
fn focus_chat(chat: &Entity<ChatView>, window: &mut Window, cx: &mut App) {
    let focus = chat.read(cx).composer_focus(cx);
    focus.focus(window, cx);
}

/// What changed on disk that pi reads only when it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReloadReason {
    Models,
    Skills,
    /// The user asked for it (`/reload`).
    Asked,
}

/// A restart of one chat's pi that waits for its agent to settle, and the model to select
/// afterwards.
#[derive(Debug, Clone)]
struct PendingReload {
    /// The [`ChatView`] to restart; other chats are never touched.
    chat: EntityId,
    select: Option<(String, String)>,
}

/// A session on an SSH host to open once the host is connected.
#[derive(Debug, Clone)]
struct RemoteTarget {
    host: HostId,
    folder: PathBuf,
    /// The session file to resume; `None` starts a new session.
    file: Option<PathBuf>,
}

/// How long pi may take to start and rename a session that is not open.
const RENAME_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

#[allow(clippy::struct_excessive_bools)] // independent layout flags
pub struct MainWindow {
    sidebar: Entity<Sidebar>,
    chat: Entity<ChatView>,
    /// Chats switched away from while busy (a run, or messages not yet started) or waiting
    /// for an answer; kept alive until they settle so work is never lost to navigation.
    background: Vec<(Entity<ChatView>, Subscription)>,
    /// What was typed but not sent in chats that were let go.
    drafts: Drafts,
    /// The new session whose composer opened the connect (or "Add SSH connection") dialog:
    /// its draft moves to the session started there.
    moving: Option<EntityId>,
    /// Renames on their way to pi.
    renames: HashMap<(Option<HostId>, PathBuf), Task<()>>,
    /// Sessions that finished in the background and have not been looked at since.
    finished: HashSet<(Option<HostId>, PathBuf)>,
    right_panel: Entity<RightPanel>,
    terminal: Option<Entity<TerminalPanel>>,
    /// Terminals of other folders or machines, kept running (a dev server, a long build)
    /// until their shell exits; shown again when their folder's terminal is opened.
    parked_terminals: Vec<Entity<TerminalPanel>>,
    /// Events of the open SSH dialog (add host / connect flow / manage hosts).
    dialog_subscription: Option<Subscription>,
    /// The remote session to open when its host is ready: from the connect dialog's
    /// "connect, then open" mode, or restored at startup (`quiet`: no dialog).
    pending_remote: Option<(RemoteTarget, bool)>,
    /// `PISTACHIO_OPEN` panels to open once a remote session is shown.
    after_remote: Vec<String>,
    /// `PISTACHIO_OPEN=remote-latest:…`: open this host's newest session once it is listed.
    pending_latest: Option<HostId>,
    /// models.json changed while the agent worked: restart pi (and select this model) once
    /// it settles.
    models_reload: Vec<PendingReload>,
    /// The Skills page, shown in the chat column instead of the chat while `skills_open`.
    skills: Option<(Entity<crate::skills::SkillsView>, Subscription)>,
    skills_open: bool,
    /// The Settings page, shown in the chat column while set.
    settings: Option<(Entity<SettingsView>, Subscription)>,
    /// The New project page, shown in the chat column while set.
    new_project: Option<(
        Entity<crate::projects::ui::new_project::NewProjectPage>,
        Subscription,
    )>,
    /// Set while pi restarts for the Skills page, so showing the new chat keeps the page.
    keep_skills: bool,
    /// The welcome screen is showing (no session open yet; `chat` is an idle placeholder).
    welcome: bool,
    /// The project the welcome screen is for (just made): it offers a coding session and a
    /// chat in it.
    welcome_project: Option<String>,
    /// The welcome screen's animated background.
    pi_field: Entity<widgets::PiField>,
    sidebar_open: bool,
    right_open: bool,
    terminal_open: bool,
    /// The terminal's height (dragged with its top edge; remembered across launches).
    terminal_height: Pixels,
    drag: WindowDrag,
    focus_handle: FocusHandle,
    chat_subscription: Subscription,
    /// The side chat next to the visible one (see [`side`]).
    side: Option<side::SideChat>,
    /// A side chat's file being written.
    side_opening: Option<Task<()>>,
    /// Demo mode: the cursor overlay and the storyboard being played.
    demo: Option<(Entity<crate::demo::DemoCursor>, Task<()>)>,
    /// `PISTACHIO_BENCH`: the navigation benchmark being run.
    bench: Option<Task<()>>,
    /// The update prompt or "What's new" card, centered on the window.
    update_prompt: Option<update_prompt::Prompt>,
    /// What is drawn behind it: the window, blurred.
    update_backdrop: update_prompt::Backdrop,
    _subscriptions: Vec<Subscription>,
}

impl MainWindow {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sidebar = cx.new(|cx| Sidebar::new(window, cx));
        // Start on the welcome screen: no pi process and no folder until the user picks one
        // (starting in the launch folder, often `~` or `/`, was surprising and made the file
        // index walk the whole home folder).
        let mode = sidebar.read(cx).mode();
        let cwd = cx
            .global::<AppConfig>()
            .home
            .clone()
            .unwrap_or_else(std::env::temp_dir);
        let chat = cx.new(|cx| ChatView::idle(cwd.clone(), mode, window, cx));
        let right_panel = cx.new(|cx| RightPanel::new(cwd, window, cx));
        let chat_subscription = cx.subscribe_in(&chat, window, Self::on_chat_event);
        let document_parsers = crate::pi::document_parsers::document_parsers(cx);
        let (image_models, image_engines) =
            crate::imaging::try_imaging(cx).map_or((None, None), |imaging| {
                let imaging = imaging.read(cx);
                (Some(imaging.models.clone()), Some(imaging.engines.clone()))
            });
        let subscriptions = vec![
            cx.subscribe_in(&sidebar, window, Self::on_sidebar_event),
            cx.subscribe_in(
                &right_panel,
                window,
                |this, _, event: &RightPanelEvent, window, cx| match event {
                    RightPanelEvent::InsertPath(path) => {
                        let mention = format!(
                            "{} ",
                            crate::chat::composer::mention::file_reference(
                                &path.display().to_string()
                            )
                        );
                        let chat = this.chat.clone();
                        chat.read(cx).composer().clone().update(cx, |composer, cx| {
                            composer.insert_text(&mention, window, cx);
                        });
                    }
                    RightPanelEvent::StopWatcher(id) => {
                        let session = this.watchers_session(cx);
                        session.update(cx, |session, cx| session.stop_watcher(id, cx));
                    }
                    RightPanelEvent::Minimize => this.set_right_open(false, cx),
                },
            ),
            cx.observe_window_appearance(window, |_, window, cx| {
                crate::app::theme::sync_with_window(window, cx);
            }),
            cx.subscribe_in(
                &crate::stt::models::models(cx),
                window,
                |_, _, event: &crate::stt::models::SpeechModelsEvent, window, cx| {
                    crate::stt::ui::notify_download(event, window, cx);
                },
            ),
            cx.observe(&crate::stt::models::models(cx), |this, _, cx| {
                this.replacements_changed(cx);
            }),
            cx.subscribe_in(
                &crate::pi::search_server::search_server(cx),
                window,
                |_, _, event: &crate::pi::search_server::SearchServerEvent, window, cx| {
                    crate::pi::search_server::notify(event, window, cx);
                },
            ),
            cx.subscribe_in(
                &document_parsers,
                window,
                |_, _, event: &crate::pi::document_parsers::DocumentParsersEvent, window, cx| {
                    crate::pi::document_parsers::notify(event, window, cx);
                },
            ),
            cx.subscribe_in(
                &crate::naming::models(cx),
                window,
                |_, _, event: &crate::naming::NamingModelsEvent, window, cx| {
                    crate::naming::ui::notify_download(event, window, cx);
                },
            ),
            cx.subscribe_in(
                &crate::hosts::hosts(cx),
                window,
                |this, hosts, event: &HostsEvent, window, cx| match event {
                    HostsEvent::Prompt => {
                        while let Some(prompt) = hosts.update(cx, |hosts, _| hosts.take_prompt()) {
                            crate::hosts::ui::open_prompt(prompt, window, cx);
                        }
                    }
                    HostsEvent::Changed => this.check_pending_remote(window, cx),
                    HostsEvent::SessionsChanged(host) => {
                        this.check_pending_remote(window, cx);
                        if this.pending_latest.as_ref() == Some(host) {
                            let latest = hosts.read(cx).sessions(host).first().cloned();
                            if let Some(latest) = latest {
                                this.pending_latest = None;
                                let target = RemoteTarget {
                                    host: host.clone(),
                                    folder: latest.cwd,
                                    file: Some(latest.path),
                                };
                                this.open_remote(target, window, cx);
                            }
                        }
                    }
                },
            ),
        ];
        // The window starts on the welcome screen, which has no message box: focus the window
        // itself, so its actions (Settings…, Check for Updates…, ⌘N…) are available in the
        // menu bar and from the keyboard right away. Whenever focus is lost later (a focused
        // control went away), it comes back here for the same reason.
        let focus_handle = cx.focus_handle();
        let mut subscriptions = subscriptions;
        if let Some(imaging) = crate::imaging::try_imaging(cx) {
            subscriptions.push(cx.observe(&imaging, |this, _, cx| this.replacements_changed(cx)));
        }
        if let Some(models) = image_models {
            subscriptions.push(cx.subscribe_in(
                &models,
                window,
                |_, _, event: &crate::models::store::StoreEvent, window, cx| {
                    crate::imaging::ui::notify_download(event, window, cx);
                },
            ));
        }
        if let Some(engines) = image_engines {
            subscriptions.push(cx.subscribe_in(
                &engines,
                window,
                |_, _, event: &crate::models::store::StoreEvent, window, cx| {
                    crate::imaging::ui::notify_engine(event, window, cx);
                },
            ));
        }
        subscriptions.push(cx.on_focus_lost(window, |this, window, cx| {
            this.focus_handle.focus(window, cx);
        }));
        let open_at_startup = cx.global::<AppConfig>().open_at_startup.clone();
        let start_focus = focus_handle.clone();
        window.defer(cx, move |window, cx| start_focus.focus(window, cx));
        let this = cx.weak_entity();
        let (reopen, check_updates) = {
            let settings = cx.default_global::<AppSettings>();
            (settings.reopen_last_session, settings.check_for_updates)
        };
        let scripted = cx.global::<AppConfig>().scripted();
        window.defer(cx, move |window, cx| {
            let _ = this.update(cx, |this, cx| {
                if reopen && !scripted {
                    this.reopen_last_local_session(window, cx);
                }
                this.open_panels(&open_at_startup, window, cx);
                if !scripted {
                    this.show_whats_new_if_updated(window, cx);
                    this.show_replacements_if_any(window, cx);
                    this.show_crash_report_if_any(window, cx);
                    this.look_for_pi(window, cx);
                    cx.background_executor()
                        .spawn(async { updates::install::clean_up() })
                        .detach();
                }
                if check_updates && !scripted {
                    this.check_for_updates(false, window, cx);
                }
            });
        });
        // With "Reopen the last session", a Code session on an SSH host comes back after a
        // restart (once the host connected quietly; nothing happens if it cannot be reached).
        let restore = {
            let state = cx.default_global::<UiState>();
            (reopen && !scripted && state.mode == Mode::Code && mode == Mode::Code)
                .then(|| state.last_sessions.get(&Mode::Code).cloned())
                .flatten()
                .and_then(|last| {
                    Some(RemoteTarget {
                        host: HostId(last.host?),
                        folder: last.folder?,
                        file: Some(last.file),
                    })
                })
                .filter(|target| crate::hosts::hosts(cx).read(cx).get(&target.host).is_some())
        };
        // Its host may not connect at start on its own (that is a separate setting).
        if let Some(target) = &restore {
            let host = target.host.clone();
            crate::hosts::hosts(cx).update(cx, |hosts, cx| hosts.connect_quietly(&host, cx));
        }
        let demo = cx.global::<AppConfig>().demo.clone().map(|storyboard| {
            let cursor = cx.new(|_| crate::demo::DemoCursor::new(point(px(0.), px(0.))));
            let task = demo_runner::start(storyboard, cursor.clone(), window, cx);
            (cursor, task)
        });
        Self {
            sidebar,
            chat,
            background: Vec::new(),
            drafts: Drafts::default(),
            moving: None,
            renames: HashMap::new(),
            right_panel,
            terminal: None,
            parked_terminals: Vec::new(),
            dialog_subscription: None,
            update_prompt: None,
            update_backdrop: update_prompt::Backdrop::None,
            pending_remote: restore.map(|target| (target, true)),
            after_remote: Vec::new(),
            pending_latest: None,
            welcome: true,
            welcome_project: None,
            finished: HashSet::new(),
            pi_field: cx.new(|_| widgets::PiField::new()),
            models_reload: Vec::new(),
            skills: None,
            skills_open: false,
            settings: None,
            new_project: None,
            keep_skills: false,
            sidebar_open: true,
            right_open: false,
            terminal_open: false,
            terminal_height: px(cx
                .default_global::<UiState>()
                .terminal_height
                .map_or(DEFAULT_TERMINAL_HEIGHT, f32::from)),
            drag: WindowDrag::default(),
            focus_handle,
            chat_subscription,
            side: None,
            side_opening: None,
            demo,
            bench: None,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn sidebar_entity(&self) -> &Entity<Sidebar> {
        &self.sidebar
    }

    /// The conversation in the chat column (demo mode drives it).
    pub(crate) fn visible_chat(&self) -> &Entity<ChatView> {
        &self.chat
    }

    /// The welcome screen is showing instead of a conversation.
    pub(crate) fn welcome_visible(&self) -> bool {
        self.welcome && !self.page_open()
    }

    fn cwd(&self, cx: &App) -> PathBuf {
        self.chat.read(cx).session().read(cx).cwd().to_owned()
    }

    /// The visible conversation is a Code session on this computer.
    fn local_code(&self, cx: &App) -> bool {
        !self.welcome && self.chat.read(cx).session().read(cx).is_local_code()
    }

    fn folder_tools(&self, cx: &App) -> bool {
        !self.welcome && self.chat.read(cx).session().read(cx).has_folder_tools()
    }

    /// The SSH host of the visible conversation.
    fn host(&self, cx: &App) -> Option<HostId> {
        self.chat.read(cx).session().read(cx).host().cloned()
    }

    /// The mode of the visible conversation.
    fn mode(&self, cx: &App) -> Mode {
        self.chat.read(cx).session().read(cx).mode()
    }

    // ---- rendering -----------------------------------------------------------
}

const DEFAULT_TERMINAL_HEIGHT: f32 = 240.;
const MIN_TERMINAL_HEIGHT: Pixels = px(100.);
const MIN_CHAT_HEIGHT: Pixels = px(160.);
/// The chat column is never squeezed narrower than this by the side panels: room for the
/// header's buttons and the message box's model picker, thinking level and send button.
const MIN_CHAT_WIDTH: Pixels = px(400.);

/// A chat with work in flight or a question waiting: switching away must not drop it.
/// Whether background chats show toasts, and ask for attention (Dock bounce) — Settings.
fn notify_settings(cx: &App) -> (bool, bool) {
    let settings = cx.try_global::<AppSettings>().cloned().unwrap_or_default();
    (
        settings.background_notifications,
        settings.request_attention,
    )
}

/// Whether `chat` must stay alive when it is not shown: it works, asks something, or the
/// agent watches a command (whose wake-up would otherwise be lost).
fn keeps_working(chat: &Entity<ChatView>, cx: &App) -> bool {
    works(chat, cx) || chat.read(cx).session().read(cx).is_watching()
}

/// Whether `chat` works or asks something.
fn works(chat: &Entity<ChatView>, cx: &App) -> bool {
    let chat = chat.read(cx);
    chat.needs_attention() || chat.session().read(cx).is_busy()
}

/// The session a chat shows, as the sidebar identifies it: its host and file.
fn session_key(chat: &Entity<ChatView>, cx: &App) -> Option<(Option<HostId>, PathBuf)> {
    let session = chat.read(cx).session().read(cx);
    Some((session.host().cloned(), session.session_file()?))
}

/// Empties `chat`'s composer (see [`crate::chat::composer::Composer::take_draft`]).
fn take_draft(chat: &Entity<ChatView>, window: &mut Window, cx: &mut App) -> Draft {
    let composer = chat.read(cx).composer().clone();
    composer.update(cx, |composer, cx| composer.take_draft(window, cx))
}

fn set_draft(chat: &Entity<ChatView>, draft: Draft, window: &mut Window, cx: &mut App) {
    let composer = chat.read(cx).composer().clone();
    composer.update(cx, |composer, cx| composer.set_draft(draft, window, cx));
}

/// Saves `chat`'s session as the one to come back to in its mode (also across restarts).
fn remember(chat: &Entity<ChatView>, cx: &mut App) {
    let (mode, last) = {
        let session = chat.read(cx).session().read(cx);
        let Some(file) = session.session_file() else {
            return;
        };
        (
            session.mode(),
            LastSession {
                file,
                host: session.host().map(|host| host.0.clone()),
                folder: session.host().map(|_| session.cwd().to_path_buf()),
            },
        )
    };
    UiState::update(cx, |state| {
        state.last_sessions.insert(mode, last);
    });
}

/// Saves (or finds) the host for an ssh config alias.
fn add_alias_host(alias: String, cx: &mut App) -> HostId {
    let target = remote::Target::Alias {
        alias: alias.clone(),
    };
    crate::hosts::hosts(cx).update(cx, |hosts, cx| hosts.add(alias, target, cx))
}

impl Focusable for MainWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// The most files "Share all files" adds at once.
const SHARE_ALL_LIMIT: usize = 2_000;
