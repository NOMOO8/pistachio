//! Where file sharing is set up: on this computer and on each saved SSH host, as Settings shows
//! it (the File sharing page, and a connection's own view). Each place is asked once when it is
//! first shown, again on Refresh; hosts are asked only while connected (asking connects with
//! `BatchMode`, so nothing prompts).

use std::collections::HashMap;

use gpui_kit::{App, AppContext as _, Global};
use remote::HostId;
use remote::fileshare::{FileshareAction, FileshareStatus};

use crate::projects::Projects;

/// What is known of file sharing in one place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Look {
    /// Being asked.
    Looking,
    /// Set up there (`Some`), or not.
    Found(Option<FileshareStatus>),
    /// It couldn't be asked.
    Failed(String),
}

/// A place file sharing can run: this computer (`None`) or a saved SSH host.
pub type Place = Option<HostId>;

#[derive(Default)]
pub struct FileServers {
    looks: HashMap<Place, Look>,
}

impl Global for FileServers {}

impl FileServers {
    /// What is known of `place`, if it was asked.
    pub fn look(cx: &App, place: &Place) -> Option<Look> {
        cx.try_global::<Self>()?.looks.get(place).cloned()
    }

    /// Asks `place` how file sharing is set up there, unless it was asked already (or `again`).
    pub fn ask(cx: &mut App, place: Place, again: bool) {
        let asked = cx
            .try_global::<Self>()
            .is_some_and(|this| this.looks.contains_key(&place));
        if asked && !again {
            return;
        }
        let set = |place: Place, look: Look, cx: &mut App| {
            cx.default_global::<Self>().looks.insert(place, look);
            cx.refresh_windows();
        };
        set(place.clone(), Look::Looking, cx);
        let asked = place.clone();
        let heard = move |result: Result<Option<FileshareStatus>, String>, cx: &mut App| {
            let look = match result {
                Ok(status) => Look::Found(status),
                Err(error) => Look::Failed(error),
            };
            set(asked, look, cx);
        };
        match place {
            Some(host) => crate::projects::hosted::look_at(cx, &host, heard),
            None => crate::projects::hosted::look_here(cx, heard),
        }
    }

    /// Asks this computer, and every saved host that is connected (`again`: also those asked
    /// before).
    pub fn ask_all(cx: &mut App, again: bool) {
        Self::ask(cx, None, again);
        let hosts = crate::hosts::hosts(cx);
        let connected: Vec<HostId> = hosts
            .read(cx)
            .hosts()
            .iter()
            .filter(|host| hosts.read(cx).status(&host.id).is_connected())
            .map(|host| host.id.clone())
            .collect();
        for host in connected {
            Self::ask(cx, Some(host), again);
        }
    }
}

/// A project one shares from a place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedFrom {
    pub id: String,
    pub name: String,
    /// The people in it (joined), oneself included.
    pub people: usize,
    /// The files in it, as this computer has them.
    pub files: usize,
}

/// The projects one shares from `place`, by name.
pub fn shared_from(cx: &App, place: &Place) -> Vec<SharedFrom> {
    let Some(projects) = cx.try_global::<Projects>() else {
        return Vec::new();
    };
    let mut list: Vec<SharedFrom> = projects
        .list()
        .iter()
        .filter_map(|project| {
            let shared = project.shared.as_ref()?;
            let hosted = shared.hosted.as_ref()?;
            let here = hosted.ssh.as_deref() == place.as_ref().map(|host| host.0.as_str());
            (shared.is_mine() && here).then(|| SharedFrom {
                id: project.id.clone(),
                name: project.name.clone(),
                people: shared.members.iter().filter(|member| member.joined).count(),
                files: projects
                    .artifacts(&project.id)
                    .map_or(0, |dir| count_files(&dir)),
            })
        })
        .collect();
    list.sort_by_key(|project| project.name.to_lowercase());
    list
}

/// The names of the projects one shares from `place`, by name.
pub fn projects_at(cx: &App, place: &Place) -> Vec<String> {
    shared_from(cx, place)
        .into_iter()
        .map(|project| project.name)
        .collect()
}

/// The files under `dir`, hidden ones left out (up to 10 000: past that, it is "many").
fn count_files(dir: &std::path::Path) -> usize {
    let mut count = 0;
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(entry.path()),
                Ok(_) => count += 1,
                Err(_) => {}
            }
            if count >= 10_000 {
                return count;
            }
        }
    }
    count
}

/// Stops, starts or removes file sharing in `place`; `done` hears how it went (a removal: the
/// data folder it kept, if one was chosen elsewhere). Removed, the projects one shared from
/// there stay on this computer as local projects. The place is asked again afterwards.
pub fn control(
    cx: &mut App,
    place: Place,
    action: FileshareAction,
    done: impl FnOnce(Result<Option<String>, String>, &mut App) + 'static,
) {
    type Job = Box<dyn FnOnce() -> Result<Option<String>, String> + Send>;
    let job: Job = match &place {
        Some(host) => {
            let ssh = crate::projects::hosted::ssh_for(cx, host);
            Box::new(move || {
                ssh.control_fileshare(action)
                    .map_err(|error| error.to_string())
            })
        }
        None => Box::new(move || {
            use fileshare::local;
            let program = local::Program::this_app().map_err(|error| error.to_string())?;
            let base = local::base_dir().ok_or(widgets::i18n::t("there is no home folder"))?;
            match action {
                FileshareAction::Stop => {
                    local::stop_server(&base);
                    Ok(None)
                }
                FileshareAction::Start => local::start_server(&program, &base)
                    .map(|()| None)
                    .map_err(|error| format!("{error:#}")),
                FileshareAction::Autostart(on) => local::set_autostart(&program, &base, on)
                    .map(|()| None)
                    .map_err(|error| format!("{error:#}")),
                FileshareAction::Remove => local::uninstall(&program, &base)
                    .map(|kept| kept.map(|folder| folder.display().to_string()))
                    .map_err(|error| format!("{error:#}")),
            }
        }),
    };
    cx.spawn(async move |cx| {
        let result = cx.background_spawn(async move { job() }).await;
        cx.update(|cx| {
            if action == FileshareAction::Remove && result.is_ok() {
                for project in shared_from(cx, &place) {
                    Projects::set_shared(cx, &project.id, None);
                }
            }
            FileServers::ask(cx, place, true);
            done(result, cx);
        });
    })
    .detach();
}

/// One line on file sharing in a place: whether it runs, where its files are kept, and how many
/// projects one shares from there. `connected` is whether the place can be asked (this computer
/// always can).
pub fn summary(look: Option<&Look>, connected: bool, projects: usize) -> String {
    let shared = match projects {
        0 => String::new(),
        1 => widgets::i18n::t(" · 1 project"),
        n => widgets::i18n::tf(" · {} projects", &[&n.to_string().as_str()]),
    };
    match look {
        // What was found before it disconnected still holds.
        _ if !connected && !matches!(look, Some(Look::Found(_))) => {
            if projects == 0 {
                widgets::i18n::t("Connect to see whether file sharing runs here")
            } else {
                format!("{}{shared}", widgets::i18n::t("Not connected"))
            }
        }
        None | Some(Look::Looking) => widgets::i18n::t("Looking…"),
        Some(Look::Failed(error)) => widgets::i18n::tf("Couldn't ask: {}", &[&error.as_str()]),
        Some(Look::Found(None)) => widgets::i18n::t("File sharing isn't set up here"),
        Some(Look::Found(Some(status))) => {
            let state = if status.running {
                widgets::i18n::t("Running")
            } else {
                widgets::i18n::t("Paused")
            };
            let folder = if status.folder.is_empty() {
                String::new()
            } else {
                format!(" · {}", status.folder)
            };
            format!("{state}{folder}{shared}")
        }
    }
}

#[cfg(test)]
mod tests {
    use remote::fileshare::FileshareStatus;

    use super::{Look, summary};

    #[test]
    fn a_place_says_how_file_sharing_is_there() {
        let status = FileshareStatus {
            id: Some("ab".into()),
            running: true,
            version: "0.8.0".into(),
            max_file: None,
            trash_days: None,
            folder: "~/Shared files".into(),
            autostart: true,
        };
        assert_eq!(
            summary(Some(&Look::Found(Some(status.clone()))), true, 2),
            "Running · ~/Shared files · 2 projects"
        );
        let stopped = FileshareStatus {
            running: false,
            ..status
        };
        assert_eq!(
            summary(Some(&Look::Found(Some(stopped))), true, 0),
            "Paused · ~/Shared files"
        );
        assert_eq!(
            summary(Some(&Look::Found(None)), true, 0),
            "File sharing isn't set up here"
        );
        assert_eq!(summary(None, true, 0), "Looking…");
        assert_eq!(summary(None, false, 1), "Not connected · 1 project");
        assert_eq!(
            summary(None, false, 0),
            "Connect to see whether file sharing runs here"
        );
    }
}
