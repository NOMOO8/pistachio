//! Syncing shared projects with Google Drive: each project's folder, the files and conversations
//! that changed, and the problems a sync ran into.

use super::join::{friendly, notify};
use super::membership::{members, set_members};
use super::*;

/// Drive as the [`Remote`] a sync round works with.
struct DriveRemote(Drive);

impl Remote for DriveRemote {
    fn list(&self, folder: &str) -> anyhow::Result<Vec<RemoteEntry>> {
        Ok(self
            .0
            .list_children(folder)?
            .into_iter()
            .map(entry)
            .collect())
    }

    fn create_folder(&self, name: &str, parent: &str) -> anyhow::Result<RemoteEntry> {
        self.0.create_folder(name, Some(parent), &[]).map(entry)
    }

    fn upload(&self, name: &str, parent: &str, path: &Path) -> anyhow::Result<RemoteEntry> {
        self.0
            .upload_file(name, parent, mime(path), path)
            .map(entry)
    }

    fn update(&self, id: &str, path: &Path) -> anyhow::Result<RemoteEntry> {
        self.0.update_file(id, mime(path), path).map(entry)
    }

    fn download(&self, id: &str, dest: &Path) -> anyhow::Result<()> {
        self.0.download_to(id, dest)
    }

    fn trash(&self, id: &str) -> anyhow::Result<()> {
        self.0.trash(id).map(drop)
    }
}

fn entry(file: google::drive::File) -> RemoteEntry {
    RemoteEntry {
        folder: file.is_folder(),
        md5: file.md5_checksum,
        id: file.id,
        name: file.name,
    }
}

/// The type Drive is told a file has, so that its previews work.
pub(super) fn mime(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map_or_default(str::to_ascii_lowercase);
    match ext.as_str() {
        "txt" | "log" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "json" => "application/json",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

/// One shared project's part in a sync round.
struct Job {
    id: String,
    shared: Shared,
    artifacts: std::path::PathBuf,
    state: std::path::PathBuf,
    /// The project's folder here.
    folder: std::path::PathBuf,
    /// Its conversations, when this member shares them.
    conversations: Option<Vec<std::path::PathBuf>>,
}

/// Starts a sync round of every shared project (or asks for another after the one under way):
/// those in Drive when signed in to Google, and those on devices of one's own.
pub fn sync_all(cx: &mut App) {
    let google = cx.global::<Google>();
    let drive = google.drive().zip(google.account().cloned());
    let fileshare = cx
        .try_global::<crate::projects::hosted::Fileshare>()
        .cloned()
        .unwrap_or_default();
    let who = crate::projects::hosted::my_name(cx);
    let projects = cx.global::<Projects>();
    let jobs: Vec<Job> = projects
        .list()
        .iter()
        .filter_map(|project| {
            let shared = project.shared.clone()?;
            if shared.hosted.is_none() {
                // Another account's projects wait until it signs in again.
                let (_, me) = drive.as_ref()?;
                if !shared.belongs_to(&me.email) {
                    return None;
                }
            }
            let folder = projects.folder(&project.id)?;
            Some(Job {
                artifacts: projects.artifacts(&project.id)?,
                state: folder.join(shared::SYNC_STATE),
                folder,
                conversations: project.shared_conversations(),
                id: project.id.clone(),
                shared,
            })
        })
        .collect();
    if jobs.is_empty() {
        return;
    }
    let this = cx.default_global::<SharedProjects>();
    if this.syncing {
        this.again = true;
        return;
    }
    this.syncing = true;
    cx.spawn(async move |cx| {
        let results = cx
            .background_spawn(async move {
                jobs.into_iter()
                    .map(|job| {
                        let result = if job.shared.hosted.is_some() {
                            crate::projects::hosted::sync_one(
                                &fileshare,
                                &crate::projects::hosted::Job {
                                    shared: &job.shared,
                                    artifacts: &job.artifacts,
                                    state: &job.state,
                                    folder: &job.folder,
                                    conversations: job.conversations.as_deref(),
                                    who: &who,
                                },
                            )
                            .map_err(Failure::Hosted)
                        } else {
                            let (drive, me) = drive.as_ref().expect("Drive projects need it");
                            sync_one(drive, &job, me).map_err(Failure::Drive)
                        };
                        (job.id, result)
                    })
                    .collect::<Vec<_>>()
            })
            .await;
        cx.update(|cx| synced(results, cx));
    })
    .detach();
}

/// Why a project's part of a round failed: from Drive, or from a device of one's own.
enum Failure {
    Drive(anyhow::Error),
    Hosted(anyhow::Error),
}

fn sync_one(drive: &Drive, job: &Job, me: &Account) -> anyhow::Result<(Round, Vec<Member>)> {
    if job.shared.artifacts_id.is_empty() {
        anyhow::bail!("its folder in Google Drive is incomplete");
    }
    let remote = DriveRemote(drive.clone());
    let round = run_round(
        &remote,
        &job.artifacts,
        &job.shared.artifacts_id,
        &job.state,
        // Who only reads gets the files; what they change here isn't shared.
        if job.shared.can_write(&me.email) {
            Direction::Both
        } else {
            Direction::Down
        },
        me.label(),
    )?;
    let can_write = job.shared.can_write(&me.email);
    let talks = projects::conversations::sync(
        &remote,
        &job.folder,
        &job.shared.folder_id,
        &me.email,
        job.conversations.as_deref(),
        can_write,
        me.label(),
    )
    .map_err(|error| error.context("sharing conversations"))?;
    if talks.changed() {
        log::info!(
            "synced project {}'s conversations: {} up, {} down",
            job.id,
            talks.uploaded,
            talks.downloaded
        );
    }
    if round.changed() {
        log::info!(
            "synced project {}: {} up, {} down, {} deleted, {} conflicts",
            job.id,
            round.uploaded,
            round.downloaded,
            round.deleted,
            round.conflicts
        );
    }
    let members = members(drive, &job.shared)?;
    Ok((round, members))
}

/// A project's id, and how its part of a round went.
type Outcome = (String, Result<(Round, Vec<Member>), Failure>);

fn synced(results: Vec<Outcome>, cx: &mut App) {
    for (id, result) in results {
        match result {
            Ok((round, members)) => {
                cx.default_global::<SharedProjects>().errors.remove(&id);
                if let Some(error) = round.errors.first() {
                    cx.default_global::<SharedProjects>()
                        .errors
                        .insert(id.clone(), error.clone());
                }
                set_members(cx, &id, members);
            }
            Err(failure) => {
                let problem = match failure {
                    Failure::Drive(error) => {
                        log::warn!("syncing project {id}: {error:#}");
                        Google::check_signed_out(&error, cx);
                        sync_problem(&error)
                    }
                    Failure::Hosted(error) => {
                        log::warn!("syncing project {id}: {error:#}");
                        crate::projects::hosted::sync_problem(&error)
                    }
                };
                let new = cx
                    .default_global::<SharedProjects>()
                    .errors
                    .insert(id.clone(), problem.clone())
                    .is_none();
                // Said once, when the project starts failing; the sidebar shows it until a
                // round succeeds.
                if new && let Some(project) = cx.global::<Projects>().get(&id) {
                    let text = widgets::i18n::tf(
                        "Couldn't sync \"{}\": {}",
                        &[&project.name.as_str(), &problem.as_str()],
                    );
                    notify(cx, Notification::warning(text));
                }
            }
        }
    }
    let this = cx.default_global::<SharedProjects>();
    this.syncing = false;
    if std::mem::take(&mut this.again) {
        sync_all(cx);
    }
    cx.refresh_windows();
}

/// Why a sync round failed, said plainly.
pub(super) fn sync_problem(error: &anyhow::Error) -> String {
    if google::is_signed_out(error) {
        widgets::i18n::t("Google signed you out. Sign in again to sync.")
    } else if google::is_unreachable(error) {
        widgets::i18n::t("Can't reach Google Drive. Pistachio keeps trying.")
    } else {
        friendly(error)
    }
}

/// Syncs every shared project now ("Try again").
pub fn sync_now(cx: &mut App) {
    sync_all(cx);
}
