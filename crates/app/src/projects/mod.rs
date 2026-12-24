//! The user's projects: their files, sharing them, and their dialogs.
//!
//! They are kept as a global (see the `projects` crate): the sidebar lists them, and a session
//! started from a project or listed in one tells its agent the project's name. Its files are
//! Pistachio's to keep: the agent never hears of them.
//!
//! A new conversation joins its project once pi accepted its first message (then pi has
//! written its file). Until then the window marks the conversation it is about to start
//! ([`Projects::set_next`]), and the session takes the mark when it is made
//! ([`Projects::take_next`]).

pub mod file_servers;
pub mod files;
pub mod google;
pub mod hosted;
pub mod shared;
pub mod ui;

use std::path::{Path, PathBuf};

use gpui_kit::{App, BorrowAppContext as _, Global};
use projects::{Project, Store};

#[derive(Debug, Default)]
pub struct Projects {
    /// `None` when pi's agent dir is unknown (and in tests that don't set one).
    store: Option<Store>,
    list: Vec<Project>,
    /// The project the next new local session is started for.
    next: Option<String>,
}

impl Global for Projects {}

impl Projects {
    /// Reads the saved projects (`<agent dir>/pistachio/projects`).
    pub fn load() -> Self {
        if cfg!(test) {
            return Self::default();
        }
        let store = pi_sessions::app_dir().map(|dir| Store::in_app_dir(&dir));
        Self::with_store(store)
    }

    pub fn with_store(store: Option<Store>) -> Self {
        let list = store.as_ref().map_or_default(Store::load);
        Self {
            store,
            list,
            next: None,
        }
    }

    /// Every project, oldest first.
    pub fn list(&self) -> &[Project] {
        &self.list
    }

    pub fn get(&self, id: &str) -> Option<&Project> {
        self.list.iter().find(|project| project.id == id)
    }

    /// The project a session (on this computer) belongs to; see [`projects::project_of`].
    pub fn of(&self, session: &Path, side_chat_of: Option<&Path>) -> Option<&Project> {
        projects::project_of(&self.list, session, side_chat_of)
    }

    /// The folder of project `id`.
    pub fn folder(&self, id: &str) -> Option<PathBuf> {
        self.store.as_ref().map(|store| store.folder(id))
    }

    /// The shared project whose folder in Google Drive is `folder_id`, as the Google account
    /// `email` has it here (another account on this computer has its own).
    pub fn by_drive_folder(&self, folder_id: &str, email: &str) -> Option<&Project> {
        self.list.iter().find(|project| {
            project
                .shared
                .as_ref()
                .is_some_and(|shared| shared.folder_id == folder_id && shared.belongs_to(email))
        })
    }

    /// The project `project` on the file server whose key is `host`.
    pub fn by_hosted(&self, host: &str, project: &str) -> Option<&Project> {
        self.list.iter().find(|candidate| {
            candidate
                .shared
                .as_ref()
                .and_then(|shared| shared.hosted.as_ref())
                .is_some_and(|hosted| hosted.host == host && hosted.project == project)
        })
    }

    /// The folder that holds every project.
    pub fn dir(&self) -> Option<PathBuf> {
        self.store.as_ref().map(|store| store.dir().to_path_buf())
    }

    /// The artifacts folder of project `id`.
    pub fn artifacts(&self, id: &str) -> Option<PathBuf> {
        self.store.as_ref().map(|store| store.artifacts(id))
    }

    pub fn set_next(cx: &mut App, id: Option<String>) {
        cx.default_global::<Self>().next = id;
    }

    /// The project a new session is started for, once.
    pub fn take_next(cx: &mut App) -> Option<String> {
        cx.default_global::<Self>().next.take()
    }

    /// Makes a project; its folder is written right away.
    pub fn create(cx: &mut App, name: &str) -> Result<Project, String> {
        let store = cx
            .default_global::<Self>()
            .store
            .clone()
            .ok_or(widgets::i18n::t(
                "pi's settings folder is unknown, so projects can't be saved.",
            ))?;
        let project = store.create(name).map_err(|error| error.to_string())?;
        cx.update_global::<Self, _>(|this, _| this.list.push(project.clone()));
        Ok(project)
    }

    /// Renames project `id` (an empty name is ignored).
    pub fn rename(cx: &mut App, id: &str, name: &str) {
        let Some(name) = projects::clean_name(name) else {
            return;
        };
        Self::change(cx, id, |project| project.name = name);
    }

    /// Makes project `id` shared (or updates what is known of its sharing), or local again.
    pub fn set_shared(cx: &mut App, id: &str, shared: Option<projects::shared::Shared>) {
        Self::change(cx, id, |project| project.shared = shared);
    }

    /// Sets what joins project `id` by itself.
    #[allow(
        dead_code,
        reason = "the project settings page that sets it is being designed"
    )]
    pub fn set_sharing(cx: &mut App, id: &str, sharing: projects::Sharing) {
        Self::change(cx, id, |project| project.sharing = sharing);
    }

    /// Shares conversation `session` of project `id` with its members, or stops sharing it.
    pub fn set_session_shared(cx: &mut App, id: &str, session: &Path, shared: bool) {
        Self::change(cx, id, |project| {
            project.shared_sessions.retain(|path| path != session);
            if shared && project.contains(session) {
                project.shared_sessions.push(session.to_path_buf());
            }
        });
    }

    /// Adds `session` to project `id` (moving it out of any other project).
    pub fn add_session(cx: &mut App, id: &str, session: &Path) {
        let elsewhere: Vec<String> = cx
            .default_global::<Self>()
            .list
            .iter()
            .filter(|project| project.id != id && project.contains(session))
            .map(|project| project.id.clone())
            .collect();
        for other in elsewhere {
            Self::change(cx, &other, |project| {
                project.sessions.retain(|path| path != session);
                project.shared_sessions.retain(|path| path != session);
            });
        }
        Self::change(cx, id, |project| {
            if !project.contains(session) {
                project.sessions.push(session.to_path_buf());
            }
        });
    }

    /// Takes `sessions` out of whatever project they are in.
    pub fn remove_sessions(cx: &mut App, sessions: &[PathBuf]) {
        let ids: Vec<String> = cx
            .default_global::<Self>()
            .list
            .iter()
            .filter(|project| sessions.iter().any(|session| project.contains(session)))
            .map(|project| project.id.clone())
            .collect();
        for id in ids {
            Self::change(cx, &id, |project| {
                project.sessions.retain(|path| !sessions.contains(path));
                project
                    .shared_sessions
                    .retain(|path| !sessions.contains(path));
            });
        }
    }

    /// Moves project `id`'s folder (its artifacts with it) to the trash. Its conversations
    /// stay, listed again under Chat and Code.
    pub fn trash(cx: &mut App, id: &str) -> Result<(), String> {
        let folder = cx
            .default_global::<Self>()
            .store
            .as_ref()
            .map(|store| store.folder(id))
            .ok_or(widgets::i18n::t("pi's settings folder is unknown."))?;
        if folder.exists() {
            trash::delete(&folder).map_err(|error| error.to_string())?;
        }
        cx.update_global::<Self, _>(|this, _| this.list.retain(|project| project.id != id));
        Ok(())
    }

    /// Changes project `id` with `f` and saves it in the background if it changed.
    fn change(cx: &mut App, id: &str, f: impl FnOnce(&mut Project)) {
        let saved = cx.update_global::<Self, _>(|this, _| {
            let project = this.list.iter_mut().find(|project| project.id == id)?;
            let before = project.clone();
            f(project);
            (*project != before).then(|| (this.store.clone(), project.clone()))
        });
        let Some((Some(store), project)) = saved else {
            return;
        };
        let path = store.folder(&project.id).join(projects::FILE);
        crate::app::persist::save_in_background(cx, path, move |_| store.save(&project));
    }
}

/// pi's options for a session in project `id`: the agent is told the project's name, and
/// nothing about its files.
pub fn spawn_args(cx: &App, id: &str, options: &mut pi_rpc::SpawnOptions) {
    let Some(project) = cx
        .try_global::<Projects>()
        .and_then(|projects| projects.get(id))
    else {
        return;
    };
    options.extra_args.extend([
        "--append-system-prompt".into(),
        projects::system_prompt(&project.name).into(),
    ]);
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use gpui_kit::TestAppContext;

    use super::Projects;

    #[gpui_kit::test]
    fn sessions_join_one_project_at_a_time(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let store = projects::Store::new(dir.path());
        cx.update(|cx| {
            cx.set_global(Projects::with_store(Some(store.clone())));
            let a = Projects::create(cx, "A").unwrap();
            let b = Projects::create(cx, "B").unwrap();
            let session = Path::new("/s/1.jsonl");
            Projects::add_session(cx, &a.id, session);
            Projects::add_session(cx, &b.id, session);
            let projects = cx.global::<Projects>();
            assert_eq!(projects.of(session, None).unwrap().id, b.id);
            assert!(!projects.get(&a.id).unwrap().contains(session));
            Projects::rename(cx, &a.id, "  Trip ");
            assert_eq!(cx.global::<Projects>().get(&a.id).unwrap().name, "Trip");
            Projects::remove_sessions(cx, &[session.to_path_buf()]);
            assert!(cx.global::<Projects>().of(session, None).is_none());
        });
        cx.run_until_parked();
        let saved = store.load();
        assert_eq!(saved.len(), 2);
        assert!(saved.iter().any(|project| project.name == "Trip"));
        assert!(saved.iter().all(|project| project.sessions.is_empty()));
    }
}
