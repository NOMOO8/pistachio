//! The left sidebar: the Chat | Code | Projects switch, new chat, and previous sessions.
//!
//! The list comes from pi's session files (read-only, via `pi-sessions`) and is refreshed by
//! a filesystem watcher, so sessions created by the terminal `pi` appear here too. Chat mode
//! lists chats by date; Code mode groups sessions under their working folder, with groups that
//! can be collapsed (remembered in [`UiState`]). Below them, Code mode lists each saved SSH
//! host's sessions (fetched over the host's shared connection by [`crate::hosts`]), grouped by
//! host and then folder, with the host's status dot on its header.
//!
//! The Projects tab lists the user's projects ([`crate::projects`]), each folding out into its
//! files (the newest few, and a button that opens the folder) and its conversations of both
//! modes. Conversations in a project are left out of the Chat and Code lists.

mod names;
mod projects_tab;
mod render;
mod rows;
mod sessions;
mod typing;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_sessions::{Mode, SessionSummary};
use remote::HostId;

use crate::app::config::{AppConfig, RECENT_FOLDERS, RecentFolders};
use crate::app::ui_state::UiState;
use widgets::QuietButton as _;
use widgets::theme::palette;
use widgets::{AppIcon, TOP_BAR_HEIGHT, TRAFFIC_LIGHT_INSET, WindowDrag};

use render::search_placeholder;

/// How many of a project's newest files its Files row lists.
const RECENT_ARTIFACTS: usize = 5;

/// Session events carry the SSH host the session lives on (`None`: this computer).
#[derive(Debug, Clone)]
pub enum SidebarEvent {
    Open(Option<HostId>, SessionSummary),
    /// A new conversation in the current mode.
    NewChat,
    /// A new Code session in this folder.
    NewInFolder(Option<HostId>, PathBuf),
    /// The user picked Chat or Code in the switch.
    ModeChanged(Mode),
    Collapse,
    Delete(Option<HostId>, SessionSummary),
    Rename(Option<HostId>, SessionSummary),
    /// Connect to a host / start a session there (its header's button).
    ConnectHost(HostId),
    /// Show the Skills page (Code mode).
    ShowSkills,
    /// Show the Settings page.
    ShowSettings,
    /// Move every session of this folder (on this host) to the trash.
    DeleteFolder(Option<HostId>, PathBuf),
    /// Make a project (asks for its name).
    NewProject,
    /// A new conversation of this mode in this project.
    NewInProject(String, Mode),
    RenameProject(String),
    /// Open this project's settings.
    ProjectSettings(String),
    /// Invite people to this shared project (asks for their addresses).
    InviteToProject(String),
    /// Move this project (and its artifacts) to the trash.
    DeleteProject(String),
    /// Show this project's artifacts folder in the file manager.
    ShowArtifacts(String),
    /// Show this file of this project's in Pistachio's viewer.
    OpenArtifact(String, PathBuf),
    /// Take this file (its name in the project) out of this project (asks first).
    RemoveProjectFile(String, String),
    /// Show a teammate's conversation of this project (its file, whose it is), read only.
    OpenTheirs(String, PathBuf, String),
    /// Put a session (on this computer) in a project, or take it out of its project (`None`).
    MoveToProject(PathBuf, Option<String>),
    /// Leave this shared project, or (its owner) stop sharing it: asks first.
    LeaveSharedProject(String),
}

/// What a session is doing, as shown next to its row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    /// The agent is working (spinner).
    Working,
    /// An extension asks something and waits for the user (amber dot).
    NeedsYou,
    /// Finished in the background and not looked at since (green dot).
    Done,
}

/// A conversation's new automatic name being typed out in its row (see [`typing`]).
#[derive(Debug, Clone)]
struct TypedName {
    title: String,
    /// What the row showed when typing started, erased first (empty for a row that was not
    /// listed before).
    from: String,
    /// When typing started; `None` until the session's row is listed.
    started: Option<Instant>,
    /// The name the session listing gave when typing started. While it still gives that
    /// (the file was not re-read yet), the row keeps showing the new name.
    listed_as: String,
    /// When the name arrived (names whose row never appears are dropped after a while).
    arrived: Instant,
}

impl TypedName {
    /// The animation has played to the end.
    fn finished(&self, now: Instant) -> bool {
        self.started
            .is_some_and(|started| now >= started + typing::duration(&self.from, &self.title))
    }
}

/// What a session row shows as its name.
pub(super) enum RowTitle {
    Plain(String),
    /// Mid-animation: the text so far, and whether the caret shows.
    Typing {
        text: String,
        caret: bool,
    },
}

#[allow(clippy::struct_excessive_bools)] // independent view flags
pub struct Sidebar {
    /// The mode of the conversation shown, and of the list unless `projects_tab`.
    mode: Mode,
    /// The Projects tab is showing.
    projects_tab: bool,
    /// Each project's newest files, by project id; read in the background.
    artifacts: HashMap<String, projects::Artifacts>,
    /// Teammates' conversations of shared projects, by project: whose (email) and the session.
    theirs: HashMap<String, Vec<(String, SessionSummary)>>,
    /// Sessions that are working, waiting for an answer or finished unseen, by host and file.
    activity: HashMap<(Option<HostId>, PathBuf), Activity>,
    spinner: Option<Task<()>>,
    /// New automatic names being typed out, by host and file.
    typed: HashMap<(Option<HostId>, PathBuf), TypedName>,
    /// The typing animation's repaint loop is running (only while a name is being typed).
    typing_ticking: bool,
    /// A shared project's file is on its way to Drive: its spinner turns.
    sharing_ticking: bool,
    sessions: Vec<SessionSummary>,
    /// Session files being moved to the trash: hidden from the list right away, also from
    /// scans that finish before the trash does.
    trashing: HashSet<PathBuf>,
    /// The open session: its host (`None`: this computer) and file.
    active: Option<(Option<HostId>, PathBuf)>,
    /// The session open in the side column, if any.
    side_active: Option<(Option<HostId>, PathBuf)>,
    /// The Skills page is showing (its button is highlighted).
    skills_active: bool,
    /// The Settings page is open (its footer row is highlighted).
    settings_active: bool,
    /// The project whose start screen shows, if any.
    welcome_project: Option<String>,
    filter: Entity<InputState>,
    loaded: bool,
    drag: WindowDrag,
    scroll: ScrollHandle,
    _watcher: Option<workspace::watch::Watcher>,
    _refresh: Task<()>,
    _artifacts_watcher: Option<workspace::watch::Watcher>,
    _artifacts_refresh: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SidebarEvent> for Sidebar {}

impl Sidebar {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Pistachio always starts in Chat, on its start screen.
        let (mode, projects_tab) = (Mode::Chat, false);
        let filter = cx.new(|cx| {
            InputState::new(window, cx).placeholder(widgets::i18n::t(&(search_placeholder(
                mode, projects_tab,
            ))))
        });
        let subscriptions = vec![
            cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            // Remote session lists and host status dots.
            cx.observe(&crate::hosts::hosts(cx), |this, _, cx| {
                this.start_typing(cx);
                cx.notify();
            }),
            cx.observe_global::<crate::projects::Projects>(|this, cx| {
                this.refresh_artifacts(cx);
                cx.notify();
            }),
            // A shared project's sync problem, and the account it syncs as.
            cx.observe_global::<crate::projects::shared::SharedProjects>(|_, cx| cx.notify()),
            cx.observe_global::<crate::projects::google::Google>(|_, cx| cx.notify()),
        ];
        let mut subscriptions = subscriptions;
        if let Some(names) = crate::naming::names(cx) {
            subscriptions.push(cx.subscribe(
                &names,
                |this, _, named: &crate::naming::Named, cx| {
                    this.type_name(named, cx);
                },
            ));
        }
        let mut this = Self {
            mode,
            projects_tab,
            artifacts: HashMap::new(),
            theirs: HashMap::new(),
            activity: HashMap::new(),
            spinner: None,
            typed: HashMap::new(),
            typing_ticking: false,
            sharing_ticking: false,
            sessions: Vec::new(),
            trashing: HashSet::new(),
            active: None,
            side_active: None,
            skills_active: false,
            settings_active: false,
            welcome_project: None,
            filter,
            loaded: false,
            drag: WindowDrag::default(),
            scroll: ScrollHandle::new(),
            _watcher: None,
            _refresh: Task::ready(()),
            _artifacts_watcher: None,
            _artifacts_refresh: Task::ready(()),
            _subscriptions: subscriptions,
        };
        this.watch(cx);
        this.refresh(cx);
        this.watch_artifacts(cx);
        this.refresh_artifacts(cx);
        // Relative times ("5m") age without any file change; the view is cached, so
        // repaint it once a minute.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(60))
                    .await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
        this
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Switches the list (and the remembered mode) without emitting an event; the window
    /// calls this when it opens a session of the other mode itself.
    pub fn set_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        UiState::update(cx, |state| state.mode = mode);
        if self.projects_tab {
            // The Projects tab stays; only the mode of what it opened changed.
            cx.notify();
            return;
        }
        self.filter.update(cx, |filter, cx| {
            filter.set_placeholder(
                widgets::i18n::t(&(search_placeholder(mode, false))),
                window,
                cx,
            );
        });
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    /// Shows the Projects tab, or leaves it for the current mode's list. The conversation shown
    /// stays.
    pub fn set_projects_tab(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.projects_tab == on {
            return;
        }
        self.projects_tab = on;
        UiState::update(cx, |state| state.projects_tab = on);
        let placeholder = widgets::i18n::t(&(search_placeholder(self.mode, on)));
        self.filter.update(cx, |filter, cx| {
            filter.set_placeholder(placeholder, window, cx);
        });
        self.scroll.set_offset(point(px(0.), px(0.)));
        if on {
            self.refresh_artifacts(cx);
        }
        cx.notify();
    }

    /// A mode's tab: its list, and its start screen in the window (also when already there).
    fn switch_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        self.set_projects_tab(false, window, cx);
        self.set_mode(mode, window, cx);
        cx.emit(SidebarEvent::ModeChanged(mode));
    }

    pub fn set_active(
        &mut self,
        path: Option<PathBuf>,
        host: Option<HostId>,
        cx: &mut Context<Self>,
    ) {
        let active = path.map(|path| (host, path));
        if self.active != active {
            self.active = active;
            cx.notify();
        }
    }

    /// The project whose start screen shows (`None`: none does).
    pub fn set_welcome_project(&mut self, project: Option<String>, cx: &mut Context<Self>) {
        if self.welcome_project != project {
            self.welcome_project = project;
            cx.notify();
        }
    }

    /// The shared project one is in (its start screen, or a conversation of it on this
    /// computer), if any.
    fn shared_project_shown<'a>(&self, cx: &'a App) -> Option<&'a ::projects::Project> {
        let projects = cx.try_global::<crate::projects::Projects>()?;
        let project = match (&self.welcome_project, &self.active) {
            (Some(id), _) => projects.get(id),
            (None, Some((None, session))) => projects.of(session, None),
            _ => None,
        }?;
        project.shared.is_some().then_some(project)
    }

    /// Marks the session open in the side column (`None`: no side chat).
    pub fn set_side_active(
        &mut self,
        side: Option<(Option<HostId>, PathBuf)>,
        cx: &mut Context<Self>,
    ) {
        if self.side_active != side {
            self.side_active = side;
            cx.notify();
        }
    }

    pub fn set_settings_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.settings_active != active {
            self.settings_active = active;
            cx.notify();
        }
    }

    pub fn set_skills_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.skills_active != active {
            self.skills_active = active;
            cx.notify();
        }
    }
}
