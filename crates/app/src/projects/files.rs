//! A project's files, kept by Pistachio (the agent never hears of them): a file added to a
//! project (see `projects::tracked`) is copied into it, and again whenever it changes; in a
//! shared project that copy is what syncs with Drive, so it is shared.
//!
//! Every few seconds each project's tracked files are looked at in the background; a change in
//! a shared project starts a sync round at once.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::App;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use projects::tracked::{self, Change};

use crate::projects::Projects;

/// How often tracked files are looked at.
const LOOK_EVERY: Duration = Duration::from_secs(3);

pub fn init(cx: &mut App) {
    if cfg!(test) {
        return;
    }
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(LOOK_EVERY).await;
            let folders = cx.update(folders);
            let changed = cx
                .background_executor()
                .spawn(async move { look(&folders) })
                .await;
            if changed {
                cx.update(crate::projects::shared::sync_all);
            }
        }
    })
    .detach();
}

/// Each project's folder, files folder and whether it is shared.
fn folders(cx: &mut App) -> Vec<(PathBuf, PathBuf, bool)> {
    let projects = cx.global::<Projects>();
    projects
        .list()
        .iter()
        .filter_map(|project| {
            Some((
                projects.folder(&project.id)?,
                projects.artifacts(&project.id)?,
                project.shared.is_some(),
            ))
        })
        .collect()
}

/// Looks at every project's tracked files; whether a shared project's changed.
fn look(folders: &[(PathBuf, PathBuf, bool)]) -> bool {
    let mut shared_changed = false;
    for (folder, files, shared) in folders {
        if !folder.join(tracked::FILE).exists() {
            continue;
        }
        match tracked::refresh(folder, files) {
            Ok(changes) => {
                for change in &changes {
                    match change {
                        Change::Copied(name) => log::info!("project file {name} changed"),
                        Change::Renamed { from, to } => {
                            log::info!("project file {from} renamed {to}");
                        }
                        Change::Dropped(name) => log::info!("project file {name} was removed"),
                    }
                }
                shared_changed |= *shared && !changes.is_empty();
            }
            Err(error) => log::warn!("looking at {}'s files: {error}", folder.display()),
        }
    }
    shared_changed
}

/// The project of the conversation each window shows, if it shows one in a project (on this
/// computer): what its share buttons add files to.
#[derive(Default)]
pub struct ShareTargets(std::collections::HashMap<gpui_kit::WindowId, String>);

impl gpui_kit::Global for ShareTargets {}

/// Sets what window `id`'s share buttons add files to.
pub fn set_share_target(id: gpui_kit::WindowId, project: Option<&str>, cx: &mut App) {
    let targets = &mut cx.default_global::<ShareTargets>().0;
    match project {
        Some(project) if targets.get(&id).map(String::as_str) != Some(project) => {
            targets.insert(id, project.to_owned());
        }
        None => {
            targets.remove(&id);
        }
        Some(_) => {}
    }
}

/// The project window `id`'s share buttons add files to.
pub fn share_target(id: gpui_kit::WindowId, cx: &App) -> Option<&str> {
    cx.try_global::<ShareTargets>()?
        .0
        .get(&id)
        .map(String::as_str)
}

/// What the agent wrote and edited in a run, and when the run started (files made by its
/// commands, a PDF from LaTeX, are found by their time).
#[derive(Debug, Default)]
pub struct Made {
    started: Option<std::time::SystemTime>,
    /// Write and edit calls under way, by call id.
    pending: std::collections::HashMap<String, PathBuf>,
    written: Vec<PathBuf>,
}

impl Made {
    /// Follows pi's events.
    pub fn apply(&mut self, event: &pi_rpc::protocol::Event, cwd: &Path) {
        use pi_rpc::protocol::Event;
        match event {
            Event::AgentStart => {
                *self = Self {
                    started: Some(std::time::SystemTime::now()),
                    ..Self::default()
                };
            }
            Event::ToolExecutionStart {
                tool_call_id,
                tool_name,
                args,
                ..
            } if matches!(tool_name.as_str(), "write" | "edit") => {
                if let Some(path) = args.get("path").and_then(|path| path.as_str()) {
                    self.pending.insert(tool_call_id.clone(), cwd.join(path));
                }
            }
            Event::ToolExecutionEnd {
                tool_call_id,
                is_error,
                ..
            } => {
                if let Some(path) = self.pending.remove(tool_call_id)
                    && !is_error
                    && !self.written.contains(&path)
                {
                    self.written.push(path);
                }
            }
            _ => {}
        }
    }
}

/// Kinds of files a command makes for the user (a PDF from LaTeX, a chart), which join a
/// project by themselves; build output and logs don't.
const DOCUMENTS: &[&str] = &[
    "pdf", "png", "jpg", "jpeg", "gif", "webp", "svg", "docx", "xlsx", "pptx", "odt", "ods", "odp",
    "rtf", "epub", "csv", "tsv", "md", "txt", "html", "htm", "mp3", "wav", "mp4", "mov",
];

/// The files a run made (`made`, in the folder `cwd`) join project `id`, when its files join
/// by themselves: what the agent wrote or edited, and documents its commands made in the folder.
pub fn add_made(cx: &mut App, id: &str, cwd: &Path, made: Made) {
    let joins = cx
        .try_global::<Projects>()
        .and_then(|projects| projects.get(id))
        .is_some_and(|project| project.sharing.files());
    let Some(started) = made.started.filter(|_| joins) else {
        return;
    };
    let (id, cwd) = (id.to_owned(), cwd.to_path_buf());
    cx.spawn(async move |cx| {
        let files = cx
            .background_executor()
            .spawn(async move { made_files(&cwd, &made.written, started) })
            .await;
        if !files.is_empty() {
            cx.update(|cx| add(cx, &id, files));
        }
    })
    .detach();
}

/// What `written` and the documents changed in `cwd` since `started` are, each with its path in
/// the folder (kept in the project) when it is in it.
fn made_files(
    cwd: &Path,
    written: &[PathBuf],
    started: std::time::SystemTime,
) -> Vec<(PathBuf, Option<String>)> {
    // A second's slack: file times are coarse on some file systems.
    let since = started - Duration::from_secs(1);
    let (listed, _) = workspace::files::list_files(cwd, 20_000);
    let documents = listed.into_iter().filter(|file| {
        let path = cwd.join(file);
        let document = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| DOCUMENTS.contains(&ext.to_ascii_lowercase().as_str()));
        document
            && std::fs::metadata(&path)
                .and_then(|meta| meta.modified())
                .is_ok_and(|modified| modified >= since)
    });
    let mut files: Vec<PathBuf> = written
        .iter()
        .filter(|path| path.is_file())
        .cloned()
        .collect();
    for file in documents {
        let path = cwd.join(file);
        if !files.contains(&path) {
            files.push(path);
        }
    }
    files
        .into_iter()
        .map(|path| {
            let name = path
                .strip_prefix(cwd)
                .ok()
                .map(|relative| relative.to_string_lossy().replace('\\', "/"));
            (path, name)
        })
        .collect()
}

/// What adding a file to project `id` is called: sharing it, in a shared project.
pub fn add_label(id: &str, cx: &App) -> Option<&'static str> {
    let project = cx.try_global::<Projects>()?.get(id)?;
    if !crate::projects::shared::can_write(project, cx) {
        return None;
    }
    Some(if project.shared.is_some() {
        "Share in the project"
    } else {
        "Add to the project"
    })
}

/// Adds the files at `paths` to project `id` (sharing them, in a shared project), in the
/// background; each by its file name, or the path in the project given with it.
pub fn add(cx: &mut App, id: &str, paths: Vec<(PathBuf, Option<String>)>) {
    let projects = cx.global::<Projects>();
    let (Some(project), Some(folder), Some(files)) = (
        projects.get(id).cloned(),
        projects.folder(id),
        projects.artifacts(id),
    ) else {
        return;
    };
    cx.spawn(async move |cx| {
        let failed = cx
            .background_executor()
            .spawn(async move {
                paths
                    .iter()
                    .filter_map(|(path, name)| {
                        tracked::add_as(&folder, &files, path, name.as_deref())
                            .err()
                            .map(|error| format!("{}: {error}", name_of(path)))
                    })
                    .collect::<Vec<_>>()
            })
            .await;
        cx.update(|cx| {
            if let Some(error) = failed.first() {
                notify(
                    cx,
                    Notification::error(widgets::i18n::tf(
                        "Couldn't add to \"{}\": {}",
                        &[&project.name.as_str(), &error.as_str()],
                    )),
                );
            }
            if project.shared.is_some() {
                crate::projects::shared::sync_all(cx);
            }
        });
    })
    .detach();
}

/// Takes the file `name` out of project `id`: its copy goes, and a shared project's sync moves
/// it to Drive's trash. Its source on this computer stays.
pub fn remove(cx: &mut App, id: &str, name: String) {
    let projects = cx.global::<Projects>();
    let (Some(project), Some(folder), Some(files)) = (
        projects.get(id).cloned(),
        projects.folder(id),
        projects.artifacts(id),
    ) else {
        return;
    };
    cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn({
                let name = name.clone();
                async move { tracked::remove(&folder, &files, &name) }
            })
            .await;
        cx.update(|cx| {
            if let Err(error) = result {
                notify(
                    cx,
                    Notification::error(widgets::i18n::tf(
                        "Couldn't remove {}: {}",
                        &[&name.as_str(), &error.to_string().as_str()],
                    )),
                );
            }
            if project.shared.is_some() {
                crate::projects::shared::sync_all(cx);
            }
        });
    })
    .detach();
}

fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Shows `notification` in the window in front.
fn notify(cx: &mut App, notification: Notification) {
    let Some(handle) = cx
        .active_window()
        .or_else(|| cx.windows().into_iter().next())
    else {
        return;
    };
    let _ = handle.update(cx, |_, window, cx| {
        window.push_notification(notification, cx);
    });
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Duration, SystemTime};

    use super::made_files;

    fn write(path: &Path, age: Duration) {
        std::fs::write(path, "x").unwrap();
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::now() - age)
            .unwrap();
    }

    #[test]
    fn a_run_makes_what_it_wrote_and_new_documents() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path();
        std::fs::create_dir_all(cwd.join("out")).unwrap();
        let started = SystemTime::now() - Duration::from_secs(30);
        write(&cwd.join("haiku.tex"), Duration::from_secs(10));
        write(&cwd.join("haiku.pdf"), Duration::from_secs(5));
        write(&cwd.join("haiku.aux"), Duration::from_secs(5));
        write(&cwd.join("out/chart.png"), Duration::from_secs(5));
        write(&cwd.join("old.pdf"), Duration::from_secs(3600));
        let mut made = made_files(cwd, &[cwd.join("haiku.tex")], started);
        made.sort();
        let names: Vec<_> = made.iter().map(|(_, name)| name.clone().unwrap()).collect();
        assert_eq!(names, ["haiku.pdf", "haiku.tex", "out/chart.png"]);
    }
}
