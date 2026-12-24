//! Shared projects on a device of one's own ([`fileshare`]) instead of Google Drive: syncing
//! with the file server, making a project there, invitation links, joining from one, and the
//! members. [`super::shared`] calls in here for projects whose [`Shared::hosted`] is set.
//!
//! This Pistachio has one key for every server (`<app dir>/fileshare/key`): that key is who it
//! is to them, so no account is needed.

// The New project page and the invite dialog call these; they are being designed.
#![allow(dead_code, reason = "the screens that use it are being designed")]

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use fileshare::invite::Link;
use fileshare::{Access, Client, ErrorCode, Request, Response, ServerError};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, AppContext as _, Global};
use projects::remote::{Remote, RemoteEntry, Round, run_round};
use projects::shared::{self, Hosted, Member, Shared};
use projects::sync::Direction;

use crate::projects::Projects;
use crate::projects::shared::notify;

/// This Pistachio's file-sharing client, started the first time it is needed (from a background
/// thread: starting binds the network).
#[derive(Clone, Default)]
pub struct Fileshare {
    cell: Arc<OnceLock<Result<Arc<Client>, String>>>,
    /// Where the key is kept; `None`: nowhere (pi's folder is unknown).
    key: Option<PathBuf>,
}

impl Global for Fileshare {}

impl Fileshare {
    pub fn load() -> Self {
        Self {
            cell: Arc::default(),
            key: pi_sessions::app_dir().map(|dir| dir.join("fileshare").join("key")),
        }
    }

    /// One with `client` already started: for tests.
    #[cfg(test)]
    pub fn with_client(client: Arc<Client>) -> Self {
        let cell = OnceLock::new();
        let _ = cell.set(Ok(client));
        Self {
            cell: Arc::new(cell),
            key: None,
        }
    }

    /// The client (blocking the first time, while it starts).
    pub fn client(&self) -> anyhow::Result<Arc<Client>> {
        self.cell
            .get_or_init(|| {
                let key = self
                    .key
                    .as_deref()
                    .ok_or_else(|| "pi's settings folder is unknown".to_owned())?;
                let key = fileshare::client::load_or_create_key(key)
                    .map_err(|error| format!("this computer's key: {error}"))?;
                Client::start(key)
                    .map(Arc::new)
                    .map_err(|error| format!("starting file sharing: {error:#}"))
            })
            .clone()
            .map_err(|error| anyhow::anyhow!(error))
    }

    /// This Pistachio's key, without starting anything: what members know it by.
    pub fn key(&self) -> Option<String> {
        if let Some(Ok(client)) = self.cell.get() {
            return Some(client.key());
        }
        let key = fileshare::client::load_or_create_key(self.key.as_deref()?).ok()?;
        Some(fileshare::client::public_key(&key))
    }
}

pub fn init(cx: &mut App) {
    if !cx.has_global::<Fileshare>() {
        cx.set_global(Fileshare::load());
    }
}

fn fileshare(cx: &App) -> Fileshare {
    cx.try_global::<Fileshare>().cloned().unwrap_or_default()
}

/// The name this computer's member goes by: the Google account's name, else the user's.
pub fn my_name(cx: &App) -> String {
    if let Some(account) = cx
        .try_global::<crate::projects::google::Google>()
        .and_then(|google| google.account())
    {
        return account.label().to_owned();
    }
    ["USER", "USERNAME"]
        .iter()
        .find_map(|name| {
            std::env::var(name)
                .ok()
                .filter(|value| !value.trim().is_empty())
        })
        .unwrap_or_else(|| widgets::i18n::t("Someone"))
}

/// A project on a file server as the [`Remote`] a sync round works with: ids are paths.
pub struct HostedRemote {
    pub client: Arc<Client>,
    pub host: String,
    pub project: String,
}

impl HostedRemote {
    fn call(&self, request: &Request) -> anyhow::Result<Response> {
        self.client.call(&self.host, request)
    }
}

fn path_in(parent: &str, name: &str) -> String {
    fileshare::names::join(parent, name)
}

impl Remote for HostedRemote {
    fn list(&self, folder: &str) -> anyhow::Result<Vec<RemoteEntry>> {
        let request = Request::List {
            project: self.project.clone(),
            path: folder.to_owned(),
        };
        let entries = match self.call(&request) {
            Ok(Response::Entries { entries }) => entries,
            Ok(other) => anyhow::bail!("the server answered something else: {other:?}"),
            // A folder not made yet is empty.
            Err(error) if code(&error) == Some(ErrorCode::NotFound) => Vec::new(),
            Err(error) => return Err(error),
        };
        Ok(entries
            .into_iter()
            .map(|entry| RemoteEntry {
                id: path_in(folder, &entry.name),
                name: entry.name,
                folder: entry.folder,
                md5: entry.md5,
            })
            .collect())
    }

    fn create_folder(&self, name: &str, parent: &str) -> anyhow::Result<RemoteEntry> {
        let path = path_in(parent, name);
        self.call(&Request::MakeFolder {
            project: self.project.clone(),
            path: path.clone(),
        })?;
        Ok(RemoteEntry {
            id: path,
            name: name.to_owned(),
            folder: true,
            md5: None,
        })
    }

    fn upload(&self, name: &str, parent: &str, path: &Path) -> anyhow::Result<RemoteEntry> {
        self.update(&path_in(parent, name), path)
    }

    fn update(&self, id: &str, path: &Path) -> anyhow::Result<RemoteEntry> {
        let entry = self.client.put(&self.host, &self.project, id, path)?;
        Ok(RemoteEntry {
            id: id.to_owned(),
            name: entry.name,
            folder: false,
            md5: entry.md5,
        })
    }

    fn download(&self, id: &str, dest: &Path) -> anyhow::Result<()> {
        self.client.get(&self.host, &self.project, id, dest)
    }

    fn trash(&self, id: &str) -> anyhow::Result<()> {
        match self.call(&Request::Trash {
            project: self.project.clone(),
            path: id.to_owned(),
        }) {
            Err(error) if code(&error) == Some(ErrorCode::NotFound) => Ok(()),
            other => other.map(drop),
        }
    }
}

/// The server's refusal in `error`, if it is one.
pub fn code(error: &anyhow::Error) -> Option<ErrorCode> {
    error
        .chain()
        .find_map(|cause| cause.downcast_ref::<ServerError>())
        .map(|error| error.code)
}

/// What a sync round needs of one project on a server.
pub struct Job<'a> {
    pub shared: &'a Shared,
    pub artifacts: &'a Path,
    pub state: &'a Path,
    pub folder: &'a Path,
    pub conversations: Option<&'a [PathBuf]>,
    pub who: &'a str,
}

/// One project's part of a sync round: its artifacts, its conversations, and its members.
pub fn sync_one(fileshare: &Fileshare, job: &Job<'_>) -> anyhow::Result<(Round, Vec<Member>)> {
    let hosted = job
        .shared
        .hosted
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("not on a device of one's own"))?;
    let remote = HostedRemote {
        client: fileshare.client()?,
        host: hosted.host.clone(),
        project: hosted.project.clone(),
    };
    let me = job.shared.account.as_str();
    let can_write = job.shared.can_write(me);
    let round = run_round(
        &remote,
        job.artifacts,
        &job.shared.artifacts_id,
        job.state,
        if can_write {
            Direction::Both
        } else {
            Direction::Down
        },
        job.who,
    )?;
    projects::conversations::sync(
        &remote,
        job.folder,
        "",
        me,
        job.conversations,
        can_write,
        job.who,
    )
    .map_err(|error| error.context("sharing conversations"))?;
    let members = members(&remote)?;
    Ok((round, members))
}

/// The members, and the invitations not used yet (as members who haven't joined, whose
/// `email` is `invite:<id>`), as [`shared::Member`]s.
fn members(remote: &HostedRemote) -> anyhow::Result<Vec<Member>> {
    let Response::Members { members, invites } = remote.call(&Request::Members {
        project: remote.project.clone(),
    })?
    else {
        anyhow::bail!("the server didn't list the members");
    };
    let mut out: Vec<Member> = members
        .into_iter()
        .map(|member| Member {
            email: member.key,
            name: member.name,
            joined: true,
            owner: member.owner,
            reader: member.access == Access::Read,
            since: member.joined,
            expires: 0,
        })
        .collect();
    out.extend(invites.into_iter().map(|invite| Member {
        email: format!("{INVITE}{}", invite.id),
        name: invite.name,
        joined: false,
        owner: false,
        reader: invite.access == Access::Read,
        since: 0,
        expires: invite.expires,
    }));
    Ok(out)
}

/// How an invitation waiting is told apart among the members.
pub const INVITE: &str = "invite:";

/// A file server to make a project on: its key, and where it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub host: String,
    /// What the device is called (an SSH host's name, or "This device").
    pub device: String,
    /// The saved SSH connection it was installed with.
    pub ssh: Option<String>,
}

/// Installs the file server on the saved SSH host `host` (called `label`) and starts it, with
/// this Pistachio as the device's owner. `on_step` hears progress; `done` hears the server to
/// make projects on, once it answers. A build that isn't released sends the server named by
/// `PISTACHIO_FILESHARE_BIN` instead of downloading the release's.
pub fn install_on(
    cx: &mut App,
    host: remote::HostId,
    label: String,
    settings: remote::fileshare::FileshareSettings,
    on_step: impl Fn(String, &mut App) + 'static,
    done: impl FnOnce(Result<Server, String>, &mut App) + 'static,
) {
    let ssh = ssh_for(cx, &host);
    let fileshare = fileshare(cx);
    let (steps_tx, steps_rx) = async_channel::unbounded::<String>();
    cx.spawn(async move |cx| {
        while let Ok(step) = steps_rx.recv().await {
            cx.update(|cx| on_step(step, cx));
        }
    })
    .detach();
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move {
                let client = fileshare.client()?;
                let binary = std::env::var_os("PISTACHIO_FILESHARE_BIN")
                    .map(std::fs::read)
                    .transpose()?;
                let installed = ssh
                    .install_fileshare(
                        fileshare::VERSION,
                        &client.key(),
                        &settings,
                        binary,
                        |step| {
                            let _ = steps_tx.try_send(step.to_owned());
                        },
                    )
                    .map_err(|error| anyhow::anyhow!("{error}"))?;
                let _ = steps_tx.try_send(widgets::i18n::t("Reaching file sharing"));
                drop(steps_tx);
                wait_for(&client, &installed.id)?;
                Ok::<_, anyhow::Error>(installed)
            })
            .await;
        cx.update(|cx| {
            done(
                result
                    .map(|installed| Server {
                        host: installed.id,
                        device: label,
                        ssh: Some(host.0),
                    })
                    .map_err(|error| friendly(&error)),
                cx,
            );
        });
    })
    .detach();
}

/// Sets the file server up on this device as `settings` say (the app runs it, apart from
/// itself) with this Pistachio as its owner, and starts it. `done` hears the server to make
/// projects on, once it answers.
pub fn install_here(
    cx: &mut App,
    settings: remote::fileshare::FileshareSettings,
    done: impl FnOnce(Result<Server, String>, &mut App) + 'static,
) {
    let fileshare = fileshare(cx);
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move {
                let client = fileshare.client()?;
                let program = fileshare::local::Program::this_app()?;
                let base = fileshare::local::base_dir()
                    .ok_or_else(|| anyhow::anyhow!("there is no home folder"))?;
                let setup = fileshare::local::Setup {
                    folder: expand_home(&settings.folder),
                    autostart: Some(settings.autostart),
                    max_file: settings.max_file,
                    trash_days: settings.trash_days,
                };
                let id = fileshare::local::install(&program, &base, &client.key(), &setup)?;
                wait_for(&client, &id)?;
                Ok::<_, anyhow::Error>(id)
            })
            .await;
        cx.update(|cx| {
            done(
                result
                    .map(|id| Server {
                        host: id,
                        device: widgets::i18n::t("This device"),
                        ssh: None,
                    })
                    .map_err(|error| friendly(&error)),
                cx,
            );
        });
    })
    .detach();
}

/// How file sharing is set up on this device (`None`: not yet), in the form a host's is told.
pub fn look_here(
    cx: &mut App,
    done: impl FnOnce(Result<Option<remote::fileshare::FileshareStatus>, String>, &mut App) + 'static,
) {
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move {
                let program = fileshare::local::Program::this_app()?;
                let Some(base) = fileshare::local::base_dir() else {
                    return Ok(None);
                };
                let status = fileshare::local::status(&program, &base)?;
                Ok::<_, anyhow::Error>(status.map(|status| remote::fileshare::FileshareStatus {
                    id: status.id,
                    running: status.running,
                    version: fileshare::VERSION.to_owned(),
                    max_file: Some(status.max_file),
                    trash_days: Some(status.trash_days),
                    folder: tilde(&status.folder),
                    autostart: status.autostart,
                }))
            })
            .await;
        cx.update(|cx| done(result.map_err(|error| format!("{error:#}")), cx));
    })
    .detach();
}

/// `~/x` and `~` as this computer's home folder.
pub fn expand_home(folder: &str) -> PathBuf {
    let home = sandbox::paths::home();
    match (folder.strip_prefix('~'), home) {
        (Some(""), Some(home)) => home,
        (Some(rest), Some(home)) if rest.starts_with(['/', '\\']) => {
            home.join(rest.trim_start_matches(['/', '\\']))
        }
        _ => PathBuf::from(folder),
    }
}

/// `folder` with this computer's home folder as `~`.
fn tilde(folder: &Path) -> String {
    let home = sandbox::paths::home().and_then(|home| home.canonicalize().ok());
    match home.and_then(|home| folder.strip_prefix(home).ok().map(Path::to_path_buf)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => folder.display().to_string(),
    }
}

/// Whether the saved SSH host `host` answers, and how file sharing is set up there (`None`:
/// not yet). `done` hears it.
pub fn look_at(
    cx: &mut App,
    host: &remote::HostId,
    done: impl FnOnce(Result<Option<remote::fileshare::FileshareStatus>, String>, &mut App) + 'static,
) {
    let ssh = ssh_for(cx, host);
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(
                async move { ssh.fileshare_status().map_err(|error| error.to_string()) },
            )
            .await;
        cx.update(|cx| done(result, cx));
    })
    .detach();
}

/// The connection to the saved SSH host `host`.
pub fn ssh_for(cx: &App, host: &remote::HostId) -> Arc<remote::Ssh> {
    crate::hosts::hosts(cx)
        .read(cx)
        .ssh(host)
        .unwrap_or_else(|| {
            Arc::new(remote::Ssh::new(remote::Target::Alias {
                alias: host.0.clone(),
            }))
        })
}

/// Waits until the server `host` answers (a new one takes a moment to be found), up to a
/// minute.
fn wait_for(client: &Client, host: &str) -> anyhow::Result<()> {
    let mut last = None;
    for _ in 0..4 {
        match client.call(host, &Request::Hello) {
            Ok(_) => return Ok(()),
            Err(error) => last = Some(error),
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("the server didn't answer")))
}

/// Makes project `name` on `server`, the way [`crate::projects::shared::create`] does in Drive:
/// here first (`made` hears its id and name), then there; `done` hears the id, or why it
/// couldn't be shared.
pub fn create(
    cx: &mut App,
    name: &str,
    server: Server,
    made: impl FnOnce(String, String, &mut App),
    done: impl FnOnce(Result<String, String>, &mut App) + 'static,
) {
    let project = match Projects::create(cx, name) {
        Ok(project) => project,
        Err(error) => return done(Err(error), cx),
    };
    let (id, name) = (project.id.clone(), project.name.clone());
    made(id.clone(), name.clone(), cx);
    let (fileshare, owner_name) = (fileshare(cx), my_name(cx));
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move { create_there(&fileshare, &name, &owner_name, server) })
            .await;
        cx.update(|cx| match result {
            Ok(shared) => {
                Projects::set_shared(cx, &id, Some(shared));
                crate::projects::shared::sync_all(cx);
                done(Ok(id), cx);
            }
            Err(error) => done(Err(friendly(&error)), cx),
        });
    })
    .detach();
}

fn create_there(
    fileshare: &Fileshare,
    name: &str,
    owner_name: &str,
    server: Server,
) -> anyhow::Result<Shared> {
    let client = fileshare.client()?;
    let Response::Project(info) = client.call(
        &server.host,
        &Request::CreateProject {
            name: name.to_owned(),
            owner_name: owner_name.to_owned(),
        },
    )?
    else {
        anyhow::bail!("the server didn't make the project");
    };
    client.call(
        &server.host,
        &Request::MakeFolder {
            project: info.id.clone(),
            path: projects::ARTIFACTS.to_owned(),
        },
    )?;
    let me = client.key();
    Ok(Shared {
        folder_id: String::new(),
        owner: me.clone(),
        artifacts_id: projects::ARTIFACTS.to_owned(),
        members_id: String::new(),
        members: vec![Member {
            email: me.clone(),
            name: owner_name.to_owned(),
            joined: true,
            owner: true,
            reader: false,
            since: fileshare::now(),
            expires: 0,
        }],
        account: me,
        hosted: Some(Hosted {
            host: server.host,
            project: info.id,
            device: server.device,
            ssh: server.ssh,
            links: std::collections::BTreeMap::new(),
        }),
    })
}

/// Runs `call` with the client in the background, then `done` with its result said plainly,
/// after reading project `id`'s members again.
fn change(
    cx: &mut App,
    id: &str,
    call: impl FnOnce(&HostedRemote) -> anyhow::Result<Response> + Send + 'static,
    done: impl FnOnce(Result<Response, String>, &mut App) + 'static,
) {
    let Some(hosted) = cx
        .global::<Projects>()
        .get(id)
        .and_then(|project| project.shared.as_ref())
        .and_then(|shared| shared.hosted.clone())
    else {
        return done(
            Err(widgets::i18n::t("This project isn't on a device of yours.")),
            cx,
        );
    };
    let fileshare = fileshare(cx);
    let id = id.to_owned();
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move {
                let remote = HostedRemote {
                    client: fileshare.client()?,
                    host: hosted.host,
                    project: hosted.project,
                };
                let response = call(&remote)?;
                Ok::<_, anyhow::Error>((response, members(&remote).ok()))
            })
            .await;
        cx.update(|cx| match result {
            Ok((response, members)) => {
                if let Some(members) = members {
                    crate::projects::shared::set_members(cx, &id, members);
                }
                done(Ok(response), cx);
            }
            Err(error) => done(Err(friendly(&error)), cx),
        });
    })
    .detach();
}

/// A new invitation to project `id` for `name`, with `access`: `done` hears its link.
pub fn invite_link(
    cx: &mut App,
    id: &str,
    name: String,
    access: shared::Access,
    done: impl FnOnce(Result<String, String>, &mut App) + 'static,
) {
    let access = match access {
        shared::Access::Read => Access::Read,
        shared::Access::Write => Access::Write,
    };
    let host = cx
        .global::<Projects>()
        .get(id)
        .and_then(|project| project.shared.as_ref())
        .and_then(|shared| shared.hosted.as_ref())
        .map_or_default(|hosted| hosted.host.clone());
    change(
        cx,
        id,
        move |remote| {
            remote.call(&Request::Invite {
                project: remote.project.clone(),
                name,
                access,
            })
        },
        {
            let id = id.to_owned();
            move |result, cx| {
                let result = result.and_then(|response| match response {
                    Response::Invited { invite, secret } => Ok((invite.id, link(&host, &secret))),
                    _ => Err(widgets::i18n::t("The device didn't make the invitation.")),
                });
                if let Ok((invite, link)) = &result {
                    keep_link(cx, &id, invite, link);
                }
                done(result.map(|(_, link)| link), cx);
            }
        },
    );
}

/// Keeps the link of invitation `invite` to project `id`, to copy again, and forgets those of
/// invitations no longer waiting.
fn keep_link(cx: &mut App, id: &str, invite: &str, link: &str) {
    let Some(mut shared) = cx
        .global::<Projects>()
        .get(id)
        .and_then(|project| project.shared.clone())
    else {
        return;
    };
    let waiting: Vec<String> = shared
        .members
        .iter()
        .filter_map(|member| member.email.strip_prefix(INVITE).map(str::to_owned))
        .collect();
    let Some(hosted) = &mut shared.hosted else {
        return;
    };
    hosted.links.retain(|id, _| waiting.contains(id));
    hosted.links.insert(invite.to_owned(), link.to_owned());
    Projects::set_shared(cx, id, Some(shared));
}

/// The link of invitation `invite:<id>` (a member's `email`) to project `id`, if this
/// computer made it.
pub fn saved_link(cx: &App, id: &str, member: &str) -> Option<String> {
    let invite = member.strip_prefix(INVITE)?;
    cx.global::<Projects>()
        .get(id)?
        .shared
        .as_ref()?
        .hosted
        .as_ref()?
        .links
        .get(invite)
        .cloned()
}

/// The link of an invitation whose secret is `secret` to a project on server `host`.
pub fn link(host: &str, secret: &str) -> String {
    Link {
        host: host.to_owned(),
        secret: secret.to_owned(),
    }
    .url()
}

/// Gives member `key` (or a waiting invitation, `invite:<id>`) of project `id` `access`.
pub fn set_access(
    cx: &mut App,
    id: &str,
    key: String,
    access: shared::Access,
    done: impl FnOnce(Result<(), String>, &mut App) + 'static,
) {
    let access = match access {
        shared::Access::Read => Access::Read,
        shared::Access::Write => Access::Write,
    };
    change(
        cx,
        id,
        move |remote| {
            remote.call(&Request::SetAccess {
                project: remote.project.clone(),
                member: key,
                access,
            })
        },
        |result, cx| done(result.map(drop), cx),
    );
}

/// Takes member `key` out of project `id`, or cancels invitation `invite:<id>`.
pub fn remove(
    cx: &mut App,
    id: &str,
    key: String,
    done: impl FnOnce(Result<(), String>, &mut App) + 'static,
) {
    change(
        cx,
        id,
        move |remote| {
            let project = remote.project.clone();
            remote.call(&match key.strip_prefix(INVITE) {
                Some(invite) => Request::CancelInvite {
                    project,
                    invite: invite.to_owned(),
                },
                None => Request::Remove {
                    project,
                    member: key,
                },
            })
        },
        |result, cx| done(result.map(drop), cx),
    );
}

/// Leaves project `id` (a member), or deletes it on its device (its owner); `done` hears how
/// it went.
pub fn leave_or_delete(
    cx: &mut App,
    id: &str,
    done: impl FnOnce(Result<(), String>, &mut App) + 'static,
) {
    let mine = cx
        .global::<Projects>()
        .get(id)
        .and_then(|project| project.shared.as_ref())
        .is_some_and(Shared::is_mine);
    change(
        cx,
        id,
        move |remote| {
            let project = remote.project.clone();
            match remote.call(&if mine {
                Request::DeleteProject { project }
            } else {
                Request::Leave { project }
            }) {
                // Already out, or gone.
                Err(error) if code(&error) == Some(ErrorCode::Forbidden) => Ok(Response::Done),
                other => other,
            }
        },
        |result, cx| done(result.map(drop), cx),
    );
}

/// Opens invitation `link`: asks whether to join, and joins on yes.
pub fn join(cx: &mut App, link: Link) {
    let fileshare = fileshare(cx);
    cx.spawn(async move |cx| {
        let peeked = {
            let (fileshare, link) = (fileshare.clone(), link.clone());
            cx.background_spawn(async move {
                fileshare.client()?.call(
                    &link.host,
                    &Request::Peek {
                        secret: link.secret.clone(),
                    },
                )
            })
            .await
        };
        cx.update(|cx| match peeked {
            Ok(Response::Invitation {
                project,
                project_name,
                owner_name,
                ..
            }) => {
                if let Some(existing) = cx.global::<Projects>().by_hosted(&link.host, &project) {
                    let name = existing.name.clone();
                    notify(
                        cx,
                        Notification::info(widgets::i18n::tf(
                            "You are already in \u{201c}{}\u{201d}.",
                            &[&name.as_str()],
                        )),
                    );
                    return;
                }
                ask_to_join(cx, fileshare, link, project_name, owner_name);
            }
            Ok(_) => notify(cx, Notification::error(widgets::i18n::t("That isn't an invitation."))),
            Err(error) => notify(
                cx,
                Notification::error(widgets::i18n::tf(
                    "Couldn't join the project. {}",
                    &[&friendly(&error).as_str()],
                )),
            ),
        });
    })
    .detach();
}

fn ask_to_join(
    cx: &mut App,
    fileshare: Fileshare,
    link: Link,
    project_name: String,
    owner_name: String,
) {
    let Some(handle) = cx
        .active_window()
        .or_else(|| cx.windows().into_iter().next())
    else {
        return;
    };
    let owner = if owner_name.trim().is_empty() {
        widgets::i18n::t("Someone")
    } else {
        owner_name
    };
    let description = widgets::i18n::tf(
        "{} invited you. Its files are on {}'s device and download to this computer, \
         and what you add to it is shared with its members.",
        &[&owner.as_str(), &owner.as_str()],
    );
    let _ = handle.update(cx, move |_, window, cx| {
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (fileshare, link, name) = (fileshare.clone(), link.clone(), project_name.clone());
            alert
                .title(widgets::i18n::tf(
                    "Join \u{201c}{}\u{201d}?",
                    &[&project_name.as_str()],
                ))
                .description(description.clone())
                .confirm()
                .ok_text(widgets::i18n::t("Join"))
                .on_ok(move |_, _, cx| {
                    join_now(cx, fileshare.clone(), link.clone(), name.clone());
                    true
                })
        });
    });
}

fn join_now(cx: &mut App, fileshare: Fileshare, link: Link, name: String) {
    let my_name = my_name(cx);
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move { redeem(&fileshare, &link, &my_name) })
            .await;
        cx.update(|cx| match result {
            Ok(shared) => match Projects::create(cx, &name) {
                Ok(project) => {
                    Projects::set_shared(cx, &project.id, Some(shared));
                    crate::projects::shared::sync_all(cx);
                    notify(
                        cx,
                        Notification::info(widgets::i18n::tf("You joined \"{}\".", &[&name.as_str()])),
                    );
                }
                Err(error) => notify(cx, Notification::error(error)),
            },
            Err(error) => notify(
                cx,
                Notification::error(widgets::i18n::tf(
                    "Couldn't join the project. {}",
                    &[&friendly(&error).as_str()],
                )),
            ),
        });
    })
    .detach();
}

/// Uses invitation `link`, as `name`: the project as this computer keeps it.
fn redeem(fileshare: &Fileshare, link: &Link, name: &str) -> anyhow::Result<Shared> {
    let client = fileshare.client()?;
    let Response::Project(info) = client.call(
        &link.host,
        &Request::Redeem {
            secret: link.secret.clone(),
            name: name.to_owned(),
        },
    )?
    else {
        anyhow::bail!("the device didn't let this computer in");
    };
    let remote = HostedRemote {
        client: client.clone(),
        host: link.host.clone(),
        project: info.id.clone(),
    };
    let members = members(&remote)?;
    let owner = members
        .iter()
        .find(|member| member.owner)
        .map_or_default(|member| member.email.clone());
    Ok(Shared {
        folder_id: String::new(),
        owner,
        artifacts_id: projects::ARTIFACTS.to_owned(),
        members_id: String::new(),
        members,
        account: client.key(),
        hosted: Some(Hosted {
            host: link.host.clone(),
            project: info.id,
            device: String::new(),
            ssh: None,
            links: std::collections::BTreeMap::new(),
        }),
    })
}

/// Why a call to a file server failed, said plainly.
pub fn friendly(error: &anyhow::Error) -> String {
    if fileshare::client::is_unreachable(error) {
        return widgets::i18n::t(
            "The device with the project can't be reached. Is it on, and is its file \
             sharing running?",
        );
    }
    match error
        .chain()
        .find_map(|cause| cause.downcast_ref::<ServerError>())
    {
        Some(refusal) => refusal.message.clone(),
        None => format!("{error:#}"),
    }
}

/// Why a sync round of a project on a device of one's own failed, said plainly.
pub fn sync_problem(error: &anyhow::Error) -> String {
    if fileshare::client::is_unreachable(error) {
        return widgets::i18n::t("Can't reach the device with this project. Pistachio keeps trying.");
    }
    if code(error) == Some(ErrorCode::Forbidden) {
        return widgets::i18n::t("You are no longer in this project, or it was deleted.");
    }
    friendly(error)
}

#[cfg(test)]
mod tests;
