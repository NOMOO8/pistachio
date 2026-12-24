//! The Skills page, and the skills that come with the app.
//!
//! The page (Code mode) shows the skills pi loaded for the visible session, project skills it
//! skipped because the folder is not trusted, a form for new skills, and an editor for `SKILL.md`
//! files.
//!
//! The list comes from pi itself (`get_commands` reports each skill's file and scope), so it is
//! exactly what pi sees, here or on an SSH host. Until pi runs, the skills that come with the app
//! are listed (it will load them). pi reads skills only when it starts, so every
//! change asks the window to restart pi on the same session ([`SkillsEvent::Changed`]).

pub mod builtin;
mod look;
mod render;
mod scan;
#[cfg(test)]
mod tests;

use std::collections::HashSet;

use gpui_kit::base::spring;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Editor, EditorState, Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_config::skills::{self, FrontMatter};
use pi_config::trust::{self, Trust};

use crate::app::config::{AppConfig, RecentFolders};
use crate::pi::place::PiPlace;
use crate::pi::session::{Lifecycle, PiSession};
use scan::{Found, ProjectScan, find_skills, name_of, only_on_request, scan_project, write_trust};
use widgets::{AppIcon, PiField, QuietButton as _, buttons};

/// How wide the list is beside an open skill.
const LIST_WIDTH: Pixels = px(288.);

/// What the instructions of a new skill start with.
const TEMPLATE: &str = "\
# What this skill does

One or two sentences on the goal, and what a good result looks like.

## When to use it

- Requests that should use this skill.
- Requests that look similar but should not.

## Steps

1. What to do first, with the exact command or file.
2. What to do next.
3. How to check that it worked.

## Good to know

- Paths, commands and conventions pi would not know by itself.
- Mistakes to avoid, and why.

## Example

Show a short example of the output, if its format matters.
";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillsEvent {
    /// Skills or trust changed: restart pi so it loads them.
    Changed,
}

/// Where a skill lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Scope {
    Project,
    Personal,
    Other,
    BuiltIn,
}

/// Where the page shows a skill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Library {
    BuiltIn,
    Own,
    Project,
}

impl Library {
    const ALL: [Self; 3] = [Self::BuiltIn, Self::Own, Self::Project];

    fn of(scope: Scope) -> Self {
        match scope {
            Scope::BuiltIn => Self::BuiltIn,
            Scope::Personal | Scope::Other => Self::Own,
            Scope::Project => Self::Project,
        }
    }
}

/// One row of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    name: String,
    description: String,
    path: String,
    scope: Scope,
    /// The project it is only for.
    project: Option<String>,
    /// pi loaded it or will (else: it skipped the skill, such as a project's that is not
    /// trusted).
    loaded: bool,
    /// Part of a pi package: edit it where the package comes from.
    from_package: bool,
    /// pi does not load it by itself, only when the user calls it.
    on_request: bool,
}

impl Entry {
    /// Comes with Pistachio, which rewrites it whenever a session starts.
    fn builtin(&self) -> bool {
        self.scope == Scope::BuiltIn
    }

    fn is_read_only(&self) -> bool {
        self.from_package || self.builtin()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Selection {
    None,
    New,
    Skill(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NewScope {
    Personal,
    Project,
}

#[allow(clippy::struct_excessive_bools)] // independent UI flags
pub struct SkillsView {
    session: Entity<PiSession>,
    place: Option<PiPlace>,
    scan: Option<Result<ProjectScan, SharedString>>,
    /// The skills in the user's own library and the projects', whether or not pi runs.
    found: Vec<Found>,
    /// Counts the scans, so that an overtaken one is dropped.
    scans: usize,
    /// The skills pi reported that are only loaded on request (pi does not say), and the files
    /// looked at for that.
    on_request: HashSet<String>,
    looked_at: Vec<String>,
    selection: Selection,
    // New skill form.
    name: Entity<InputState>,
    description: Entity<InputState>,
    instructions: Entity<EditorState>,
    new_scope: NewScope,
    /// The project chosen for a new skill (else the session's).
    project: Option<String>,
    only_on_request: bool,
    trust_too: bool,
    form_error: Option<SharedString>,
    // The open skill.
    editor: Entity<EditorState>,
    loaded_text: Option<Result<String, SharedString>>,
    detail_error: Option<SharedString>,
    /// What is being written to the open skill.
    writing: Option<String>,
    confirm_trash: bool,
    busy: bool,
    notice: Option<SharedString>,
    /// A skill was created: the form starts empty again.
    reset_form: bool,
    window: AnyWindowHandle,
    /// Behind the libraries.
    pi_field: Entity<PiField>,
    _session_subscription: Subscription,
    _editor_subscription: Subscription,
    _recent_subscription: Subscription,
    _tasks: Vec<Task<()>>,
}

impl EventEmitter<SkillsEvent> for SkillsView {}

impl SkillsView {
    pub fn new(session: Entity<PiSession>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let host = session.read(cx).host().cloned();
        let subscription = cx.observe(&session, Self::session_changed);
        let editor = cx.new(|cx| EditorState::new(window, cx).language("markdown"));
        // Save depends on whether something was changed.
        let editor_subscription = cx.subscribe(&editor, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let mut this = Self {
            place: PiPlace::for_host(host.as_ref(), cx),
            session,
            scan: None,
            found: Vec::new(),
            scans: 0,
            on_request: HashSet::new(),
            looked_at: Vec::new(),
            selection: Selection::None,
            name: cx
                .new(|cx| InputState::new(window, cx).placeholder(widgets::i18n::t("e.g. release-notes"))),
            description: cx.new(|cx| {
                InputState::new(window, cx).placeholder(widgets::i18n::t(
                    "What it does and when to use it, e.g. \"Write release notes from git \
                     history. Use when preparing a release.\"",
                ))
            }),
            instructions: cx.new(|cx| EditorState::new(window, cx).language("markdown")),
            new_scope: NewScope::Personal,
            project: None,
            only_on_request: false,
            trust_too: true,
            form_error: None,
            editor,
            loaded_text: None,
            detail_error: None,
            writing: None,
            confirm_trash: false,
            busy: false,
            notice: None,
            reset_form: false,
            window: window.window_handle(),
            pi_field: cx.new(|_| PiField::plain()),
            _session_subscription: subscription,
            _editor_subscription: editor_subscription,
            // The projects are known a moment after the app opened.
            _recent_subscription: cx.observe_global::<RecentFolders>(Self::scan_libraries),
            _tasks: Vec::new(),
        };
        this.rescan(cx);
        this
    }

    /// Follows the session after pi restarted (same folder and host).
    pub fn set_session(&mut self, session: Entity<PiSession>, cx: &mut Context<Self>) {
        self._session_subscription = cx.observe(&session, Self::session_changed);
        self.session = session;
        self.rescan(cx);
        cx.notify();
    }

    /// Opens the skill at `path` (its `SKILL.md`).
    pub fn open_skill(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.select(Selection::Skill(path), window, cx);
    }

    /// Opens the new-skill form.
    pub fn start_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.select(Selection::New, window, cx);
    }

    /// The session the page shows skills for.
    pub fn session_entity(&self) -> &Entity<PiSession> {
        &self.session
    }

    fn cwd(&self, cx: &App) -> String {
        self.session.read(cx).cwd().to_string_lossy().into_owned()
    }

    fn session_changed(&mut self, _: Entity<PiSession>, cx: &mut Context<Self>) {
        self.look_at_skills(cx);
        cx.notify();
    }

    /// Reads, in the background, whether the skills pi reported are only loaded on request,
    /// once for each set of skills.
    fn look_at_skills(&mut self, cx: &mut Context<Self>) {
        let paths: Vec<String> = (self.session.read(cx).commands().iter())
            .filter(|command| command.source == "skill")
            .filter_map(|command| Some(command.source_info.clone()?.path))
            .collect();
        if paths == self.looked_at {
            return;
        }
        let Some(place) = self.place.clone() else {
            return;
        };
        self.looked_at.clone_from(&paths);
        let task = cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { only_on_request(&place, paths) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match found {
                    Ok(found) => this.on_request = found,
                    Err(error) => log::info!("could not read the skills: {error}"),
                }
                cx.notify();
            });
        });
        self._tasks.retain(|task| !task.is_ready());
        self._tasks.push(task);
    }

    /// The session's own folder.
    fn session_project(&self, cx: &App) -> Option<String> {
        if self.session.read(cx).is_idle() {
            return None;
        }
        match &self.scan {
            Some(Ok(scan)) if !scan.cwd.is_empty() => Some(scan.cwd.clone()),
            _ => Some(self.cwd(cx)),
        }
    }

    /// The project a new skill is for, when it is for one.
    fn chosen_project(&self, cx: &App) -> Option<String> {
        self.project.clone().or_else(|| self.session_project(cx))
    }

    /// Whether pi is known to trust the project (only the session's was looked up).
    fn is_trusted(&self, project: &str) -> bool {
        matches!(&self.scan, Some(Ok(scan))
            if scan.cwd == project && scan.trust.as_ref().is_some_and(Trust::is_trusted))
    }

    /// A folder for display: `~/…`, also on a host.
    fn describe(&self, folder: &str, cx: &App) -> String {
        let home = match &self.place {
            Some(place) => Some(std::path::PathBuf::from(place.home())),
            None => cx.global::<AppConfig>().home.clone(),
        };
        widgets::short_path(std::path::Path::new(folder), home.as_deref())
    }

    /// The projects to choose from: the session's, then the ones used lately, there.
    fn projects(&self, cx: &App) -> Vec<String> {
        let mut projects: Vec<String> = (self.chosen_project(cx).into_iter())
            .chain(self.session_project(cx))
            .collect();
        match self.session.read(cx).host() {
            Some(host) => {
                let hosts = crate::hosts::hosts(cx);
                let hosts = hosts.read(cx);
                projects.extend(
                    hosts
                        .get(host)
                        .map_or_default(|host| host.recent_folders.clone()),
                );
                // The folders sessions ran in there.
                projects.extend(
                    (hosts.sessions(host).iter())
                        .map(|session| session.cwd.to_string_lossy().into_owned()),
                );
            }
            None => projects.extend(
                (cx.try_global::<RecentFolders>()
                    .into_iter()
                    .flat_map(|recent| &recent.0))
                .map(|folder| folder.to_string_lossy().into_owned()),
            ),
        }
        let mut seen = HashSet::new();
        projects.retain(|project| seen.insert(project.clone()));
        projects
    }

    fn choose_project(&mut self, project: String, cx: &mut Context<Self>) {
        self.project = Some(project);
        self.new_scope = NewScope::Project;
        self.form_error = None;
        cx.notify();
    }

    /// Asks for a project's folder on this computer.
    fn pick_project(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(widgets::i18n::t("Choose folder").into()),
        });
        let task = cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = paths.await
                && let Some(folder) = paths.pop()
            {
                let _ = this.update(cx, |this, cx| {
                    this.choose_project(folder.to_string_lossy().into_owned(), cx);
                    this.scan_libraries(cx);
                });
            }
        });
        self._tasks.push(task);
    }

    /// Scans the folder for project skills and reads the trust store, in the background.
    fn rescan(&mut self, cx: &mut Context<Self>) {
        self.looked_at.clear();
        self.look_at_skills(cx);
        self.scan_libraries(cx);
        if self.session.read(cx).is_idle() {
            // No session folder yet: nothing to scan.
            self.scan = Some(Ok(ProjectScan::default()));
            return;
        }
        let Some(place) = self.place.clone() else {
            self.scan = Some(Err(
                widgets::i18n::t("Connect to the host first: pi's folders there are not known yet.")
                    .into(),
            ));
            return;
        };
        let cwd = self.cwd(cx);
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { scan_project(&place, &cwd) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.scan = Some(result.map_err(SharedString::from));
                cx.notify();
            });
        });
        self._tasks.retain(|task| !task.is_ready());
        self._tasks.push(task);
    }

    /// Finds the skills in the user's own library and in the projects, in the background.
    fn scan_libraries(&mut self, cx: &mut Context<Self>) {
        let Some(place) = self.place.clone() else {
            return;
        };
        let home = match &place {
            PiPlace::Local { .. } => (cx.global::<AppConfig>().home.as_ref())
                .map(|home| home.to_string_lossy().into_owned()),
            PiPlace::Remote { home, .. } => Some(home.clone()),
        };
        let projects = self.projects(cx);
        self.scans += 1;
        let scan = self.scans;
        let task = cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { find_skills(&place, home.as_deref(), &projects) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.scans != scan {
                    return;
                }
                match found {
                    Ok(found) => this.found = found,
                    Err(error) => log::info!("could not look for skills: {error}"),
                }
                cx.notify();
            });
        });
        self._tasks.retain(|task| !task.is_ready());
        self._tasks.push(task);
    }

    /// Every skill: what pi loaded, the ones that come with the app, project skills pi skipped,
    /// then the rest of the libraries.
    fn entries(&self, cx: &App) -> Vec<Entry> {
        let builtin_dir = &cx.global::<AppConfig>().builtin_skills_dir;
        let session = self.session.read(cx);
        let here = self.session_project(cx);
        let mut entries: Vec<Entry> = session
            .commands()
            .iter()
            .filter(|command| command.source == "skill")
            .map(|command| {
                let info = command.source_info.clone().unwrap_or_default();
                let builtin = builtin::is_builtin(builtin_dir, &info.path);
                let scope = match info.scope.as_str() {
                    _ if builtin => Scope::BuiltIn,
                    "project" => Scope::Project,
                    "user" => Scope::Personal,
                    _ => Scope::Other,
                };
                Entry {
                    name: command
                        .name
                        .strip_prefix("skill:")
                        .unwrap_or(&command.name)
                        .to_owned(),
                    description: command.description.clone().unwrap_or_default(),
                    project: (scope == Scope::Project).then(|| here.clone()).flatten(),
                    scope,
                    from_package: info.origin == "package" || info.path.contains("/node_modules/"),
                    on_request: self.on_request.contains(&info.path),
                    path: info.path,
                    loaded: true,
                }
            })
            .collect();
        // pi on a host does not get them; what a running pi here says about them counts.
        if session.host().is_none() && session.lifecycle() != &Lifecycle::Ready {
            for (name, path, text) in builtin::all(builtin_dir) {
                let path = path.to_string_lossy().into_owned();
                if entries.iter().any(|entry| entry.path == path) {
                    continue;
                }
                let front = skills::parse_front_matter(text);
                entries.push(Entry {
                    name: name.to_owned(),
                    description: front.description.unwrap_or_default(),
                    on_request: front.only_on_request,
                    path,
                    scope: Scope::BuiltIn,
                    project: None,
                    loaded: true,
                    from_package: false,
                });
            }
        }
        if let Some(Ok(scan)) = &self.scan {
            for (path, front) in &scan.skills {
                if entries.iter().any(|entry| &entry.path == path) {
                    continue;
                }
                entries.push(Entry {
                    name: name_of(path, front),
                    description: front.description.clone().unwrap_or_default(),
                    path: path.clone(),
                    scope: Scope::Project,
                    project: here.clone(),
                    loaded: false,
                    from_package: false,
                    on_request: front.only_on_request,
                });
            }
        }
        let ready = session.lifecycle() == &Lifecycle::Ready;
        for found in &self.found {
            let name = found.name();
            let known = entries.iter().any(|entry| {
                // A host's own library has another path in the folder pi runs with there.
                entry.path == found.path
                    || (found.project.is_none()
                        && entry.scope == Scope::Personal
                        && entry.name == name)
            });
            if known {
                continue;
            }
            entries.push(Entry {
                name,
                description: found.front.description.clone().unwrap_or_default(),
                path: found.path.clone(),
                scope: if found.project.is_some() {
                    Scope::Project
                } else {
                    Scope::Personal
                },
                project: found.project.clone(),
                // A running pi would have reported the user's own.
                loaded: found.project.is_some() || !ready,
                from_package: false,
                on_request: found.front.only_on_request,
            });
        }
        // The session's project first.
        let order = |entry: &Entry| {
            (
                entry.scope,
                entry.project != here,
                entry.project.clone(),
                entry.name.clone(),
            )
        };
        entries.sort_by_cached_key(order);
        entries
    }

    /// Whether the open skill's text was changed and not saved.
    fn is_changed(&self, cx: &App) -> bool {
        let (Some(Ok(text)), Selection::Skill(path)) = (&self.loaded_text, &self.selection) else {
            return false;
        };
        let entries = self.entries(cx);
        let entry = entries.iter().find(|entry| &entry.path == path);
        let saved = self.writing.as_deref().unwrap_or(text);
        !entry.is_some_and(Entry::is_read_only)
            && self.editor.read(cx).value().replace("\r\n", "\n") != saved.replace("\r\n", "\n")
    }

    /// Puts the open skill's text back as it was.
    fn discard_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Ok(text)) = &self.loaded_text {
            let text = text.clone();
            self.editor
                .update(cx, |editor, cx| editor.set_value(text, window, cx));
        }
        self.detail_error = None;
        cx.notify();
    }

    /// The form of a new skill, with a template for the instructions.
    fn prepare_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form_error = None;
        if std::mem::take(&mut self.reset_form) {
            for input in [&self.name, &self.description] {
                input.update(cx, |input, cx| input.set_value("", window, cx));
            }
            self.only_on_request = false;
            self.instructions
                .update(cx, |editor, cx| editor.set_value("", window, cx));
        }
        if self.instructions.read(cx).value().trim().is_empty() {
            self.instructions
                .update(cx, |editor, cx| editor.set_value(TEMPLATE, window, cx));
        }
        self.name.update(cx, |input, cx| input.focus(window, cx));
    }

    fn select(&mut self, selection: Selection, window: &mut Window, cx: &mut Context<Self>) {
        if selection == self.selection && selection != Selection::None {
            return;
        }
        if self.is_changed(cx) {
            self.detail_error = Some(widgets::i18n::t("Save or discard your changes first.").into());
            cx.notify();
            return;
        }
        self.detail_error = None;
        self.confirm_trash = false;
        self.notice = None;
        if let Selection::Skill(path) = &selection {
            self.load_skill(path.clone(), cx);
        }
        if selection == Selection::New {
            self.prepare_form(window, cx);
        }
        self.selection = selection;
        cx.notify();
    }

    fn load_skill(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(place) = self.place.clone() else {
            return;
        };
        self.loaded_text = None;
        self.writing = None;
        // One that comes with the app is written when a session starts, which may be later.
        let dir = cx.global::<AppConfig>().builtin_skills_dir.clone();
        let missing = matches!(place, PiPlace::Local { .. })
            && builtin::is_builtin(&dir, &path)
            && self.session.read(cx).lifecycle() != &Lifecycle::Ready;
        let wanted = Selection::Skill(path.clone());
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if missing && let Err(error) = builtin::install(&dir) {
                        return Err(format!("Could not write {path}: {error}"));
                    }
                    place
                        .read(&path)
                        .and_then(|text| text.ok_or_else(|| format!("{path} no longer exists.")))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // Another skill was opened meanwhile.
                if this.selection != wanted {
                    return;
                }
                if let Ok(text) = &result {
                    let (editor, text) = (this.editor.clone(), text.clone());
                    // The page's own window, which may not be the active one.
                    let window = this.window;
                    cx.defer(move |cx| {
                        let _ = window.update(cx, |_, window, cx| {
                            editor.update(cx, |editor, cx| editor.set_value(text, window, cx));
                        });
                    });
                }
                this.loaded_text = Some(result.map_err(SharedString::from));
                cx.notify();
            });
        });
        self._tasks.push(task);
    }

    /// Runs `work` in the background, then reports success (rescanning and asking for a pi
    /// restart) or shows the error with `on_error`.
    fn run(
        &mut self,
        work: impl FnOnce(&PiPlace) -> Result<Option<Selection>, String> + Send + 'static,
        on_error: fn(&mut Self, SharedString),
        cx: &mut Context<Self>,
    ) {
        let Some(place) = self.place.clone() else {
            return;
        };
        self.busy = true;
        cx.notify();
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { work(&place) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(selection) => {
                        if let Some(text) = this.writing.take() {
                            this.loaded_text = Some(Ok(text));
                        }
                        if let Some(selection) = selection {
                            this.reset_form |= this.selection == Selection::New;
                            this.selection = selection.clone();
                            if let Selection::Skill(path) = &selection {
                                this.load_skill(path.clone(), cx);
                            }
                        }
                        this.confirm_trash = false;
                        this.rescan(cx);
                        cx.emit(SkillsEvent::Changed);
                    }
                    Err(error) => {
                        this.writing = None;
                        on_error(this, error.into());
                    }
                }
                cx.notify();
            });
        });
        self._tasks.push(task);
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        let description = self.description.read(cx).value().trim().to_owned();
        let body = self.instructions.read(cx).value().to_string();
        if let Err(error) =
            skills::validate_name(&name).and_then(|()| skills::validate_description(&description))
        {
            self.form_error = Some(error.to_string().into());
            cx.notify();
            return;
        }
        if body.trim() == TEMPLATE.trim() {
            self.form_error = Some(
                widgets::i18n::t("The instructions are still the template: write what pi should do.")
                    .into(),
            );
            cx.notify();
            return;
        }
        let Some(place) = &self.place else { return };
        let (path, trust_folder) = match self.new_scope {
            NewScope::Personal => (place.agent_path(&format!("skills/{name}/SKILL.md")), None),
            NewScope::Project => {
                let Some(project) = self.chosen_project(cx) else {
                    self.form_error = Some(widgets::i18n::t("Choose the folder first.").into());
                    cx.notify();
                    return;
                };
                let trust =
                    (!self.is_trusted(&project) && self.trust_too).then_some(project.clone());
                (format!("{project}/.pi/skills/{name}/SKILL.md"), trust)
            }
        };
        // The list only has what the session's pi loads.
        self.notice = match (self.new_scope, self.chosen_project(cx)) {
            (NewScope::Project, Some(project))
                if Some(&project) != self.session_project(cx).as_ref() =>
            {
                Some(
                    widgets::i18n::tf(
                        "Created. pi loads it in sessions in {}.",
                        &[&self.describe(&project, &cx)],
                    )
                    .into(),
                )
            }
            _ => None,
        };
        let text = skills::render_skill(&name, &description, self.only_on_request, &body);
        self.form_error = None;
        self.run(
            move |place| {
                if place.read(&path)?.is_some() {
                    return Err(widgets::i18n::tf(
                        "A skill named {} already exists there.",
                        &[&name],
                    ));
                }
                place.write(&path, &text, false)?;
                if let Some(folder) = trust_folder {
                    // pi knows folders by their real path.
                    let real = match place {
                        PiPlace::Local { .. } => std::fs::canonicalize(&folder).ok(),
                        PiPlace::Remote { .. } => None,
                    };
                    let folder = real.map_or(folder, |real| real.to_string_lossy().into_owned());
                    write_trust(place, &folder, Some(true))?;
                }
                Ok(Some(Selection::Skill(path)))
            },
            |this, error| {
                this.notice = None;
                this.form_error = Some(error);
            },
            cx,
        );
    }

    fn save_skill(&mut self, path: String, cx: &mut Context<Self>) {
        let text = self.editor.read(cx).value().to_string();
        if let Err(error) = skills::validate_skill_file(&text) {
            self.detail_error = Some(error.to_string().into());
            cx.notify();
            return;
        }
        self.detail_error = None;
        self.notice = Some(widgets::i18n::t("Saved. pi restarts to load the change.").into());
        self.writing = Some(text.clone());
        self.run(
            move |place| place.write(&path, &text, false).map(|()| None),
            |this, error| {
                this.notice = None;
                this.detail_error = Some(error);
            },
            cx,
        );
    }

    fn set_only_on_request(
        &mut self,
        path: String,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = skills::set_only_on_request(&self.editor.read(cx).value(), on);
        let shown = text.clone();
        self.writing = Some(text.clone());
        self.editor
            .update(cx, |editor, cx| editor.set_value(shown, window, cx));
        self.run(
            move |place| place.write(&path, &text, false).map(|()| None),
            |this, error| this.detail_error = Some(error),
            cx,
        );
    }

    fn trash_skill(&mut self, path: String, cx: &mut Context<Self>) {
        // A skill is its folder; a loose markdown skill is just the file.
        let target = path
            .strip_suffix("/SKILL.md")
            .map_or_else(|| path.clone(), str::to_owned);
        self.run(
            move |place| place.trash(&target).map(|()| Some(Selection::None)),
            |this, error| this.detail_error = Some(error),
            cx,
        );
    }

    fn set_trust(&mut self, trusted: bool, cx: &mut Context<Self>) {
        let Some(Ok(scan)) = &self.scan else { return };
        let folder = scan.cwd.clone();
        self.run(
            move |place| write_trust(place, &folder, Some(trusted)).map(|()| None),
            |this, error| this.notice = Some(error),
            cx,
        );
    }
}
