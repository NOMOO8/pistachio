//! The list of conversations in Chat and Code: which are loaded and active, refreshing and
//! trashing them, grouping by folder, by age and by SSH host.

use super::*;

impl Sidebar {
    pub(super) fn is_active(&self, host: Option<&HostId>, path: &Path) -> bool {
        if self.skills_active || self.settings_active {
            return false;
        }
        [&self.active, &self.side_active]
            .into_iter()
            .flatten()
            .any(|(active_host, active)| active_host.as_ref() == host && active == path)
    }

    /// Whether the first scan of pi's session folder has finished.
    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// Every listed local session, newest first.
    pub fn listed(&self) -> &[SessionSummary] {
        &self.sessions
    }

    /// The summary of a listed session, if known.
    pub fn summary(&self, path: &Path) -> Option<SessionSummary> {
        self.sessions
            .iter()
            .find(|session| session.path == path)
            .cloned()
    }

    /// The listed sessions whose working folder is `folder` (on this computer).
    pub fn sessions_in(&self, folder: &Path) -> Vec<SessionSummary> {
        self.sessions
            .iter()
            .filter(|session| session.cwd == folder)
            .cloned()
            .collect()
    }

    /// Rescans pi's session directory in the background.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let config = cx.global::<AppConfig>();
        let Some(dir) = config.sessions_dir.clone() else {
            self.loaded = true;
            return;
        };
        let chat_dir = config.chat_dir.clone();
        let previous = self.sessions.clone();
        self._refresh = cx.spawn(async move |this, cx| {
            let (mut sessions, folders) = cx
                .background_executor()
                .spawn(async move {
                    let sessions = pi_sessions::scan_reusing(&dir, &previous);
                    // Over-fetch so deleted folders can be dropped without shrinking the menu.
                    // Menus check that folders still exist when they open: touching folders
                    // under Desktop or Documents here would make macOS ask for access at
                    // startup.
                    let code = sessions.iter().filter(|session| session.cwd != chat_dir);
                    let folders = pi_sessions::recent_folders(
                        &code.cloned().collect::<Vec<_>>(),
                        RECENT_FOLDERS * 2,
                    );
                    (sessions, folders)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                cx.set_global(RecentFolders(folders));
                sessions.retain(|session| !this.trashing.contains(&session.path));
                this.sessions = sessions;
                if !this.loaded {
                    crate::app::perf::phase("sessions_listed");
                }
                this.loaded = true;
                this.start_typing(cx);
                cx.notify();
            });
        });
    }

    /// Moves local session files to the trash. Their rows go at once; the trash itself (a
    /// Finder request on macOS, which can take a second) runs in the background. On failure
    /// the list is scanned again, so files that are still there come back.
    pub fn trash_sessions(
        &mut self,
        paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), String>> {
        self.trashing.extend(paths.iter().cloned());
        self.sessions
            .retain(|session| !paths.contains(&session.path));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn({
                    let paths = paths.clone();
                    async move { trash::delete_all(&paths).map_err(|error| error.to_string()) }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                for path in &paths {
                    this.trashing.remove(path);
                }
                if result.is_err() {
                    this.refresh(cx);
                } else {
                    crate::projects::Projects::remove_sessions(cx, &paths);
                }
            });
            result
        })
    }

    pub(super) fn watch(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = cx.global::<AppConfig>().sessions_dir.clone() else {
            return;
        };
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let (sender, receiver) = async_channel::bounded::<()>(1);
        match workspace::watch::Watcher::new(&dir, Duration::from_millis(400), move |_| {
            let _ = sender.try_send(());
        }) {
            Ok(watcher) => self._watcher = Some(watcher),
            Err(error) => {
                log::warn!("cannot watch {}: {error}", dir.display());
                return;
            }
        }
        cx.spawn(async move |this, cx| {
            while receiver.recv().await.is_ok() {
                if this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Sessions of the current mode matching the search, newest first.
    fn visible_sessions(&self, cx: &App) -> Vec<&SessionSummary> {
        let config = cx.global::<AppConfig>();
        let query = self.filter.read(cx).value().to_lowercase();
        self.sessions
            .iter()
            .filter(|session| config.mode_of(&session.cwd) == self.mode)
            .filter(|session| {
                query.is_empty()
                    || session.title().to_lowercase().contains(&query)
                    || (self.mode == Mode::Code
                        && session
                            .cwd
                            .to_string_lossy()
                            .to_lowercase()
                            .contains(&query))
            })
            .collect()
    }

    pub(super) fn toggle_host(&mut self, host: &HostId, cx: &mut Context<Self>) {
        let key = crate::app::ui_state::remote_key(&host.0, None);
        self.toggle_folder(&key, cx);
    }

    /// The saved hosts' session groups for Code mode (hosts with nothing to show and no
    /// connection are left out), as `(host, label, status, sessions matching the search)`.
    fn remote_groups(
        &self,
        cx: &App,
    ) -> Vec<(
        HostId,
        String,
        crate::hosts::HostStatus,
        Vec<SessionSummary>,
    )> {
        let query = self.filter.read(cx).value().to_lowercase();
        let hosts = crate::hosts::hosts(cx);
        let hosts = hosts.read(cx);
        hosts
            .hosts()
            .iter()
            .filter_map(|host| {
                let status = hosts.status(&host.id);
                let all = hosts.sessions(&host.id);
                if all.is_empty() && !status.is_connected() {
                    return None;
                }
                let matching: Vec<SessionSummary> = all
                    .iter()
                    .filter(|session| {
                        query.is_empty()
                            || session.title().to_lowercase().contains(&query)
                            || session
                                .cwd
                                .to_string_lossy()
                                .to_lowercase()
                                .contains(&query)
                            || host.label.to_lowercase().contains(&query)
                    })
                    .cloned()
                    .collect();
                if !query.is_empty() && matching.is_empty() {
                    return None;
                }
                Some((host.id.clone(), host.label.clone(), status, matching))
            })
            .collect()
    }

    pub(super) fn toggle_folder(&mut self, folder: &Path, cx: &mut Context<Self>) {
        let folder = folder.to_path_buf();
        UiState::update(cx, |state| {
            if !state.collapsed.remove(&folder) {
                state.collapsed.insert(folder);
            }
        });
        cx.notify();
    }

    pub(super) fn render_list(&self, cx: &mut Context<Self>) -> Div {
        let now = SystemTime::now();
        let muted = cx.theme().muted_foreground;
        let searching = !self.filter.read(cx).value().is_empty();
        let all = self.visible_sessions(cx);
        let projects = cx
            .try_global::<crate::projects::Projects>()
            .map_or_default(|projects| projects.list().to_vec());
        let project_of = |session: &SessionSummary| {
            projects::project_of(&projects, &session.path, session.side_chat_of.as_deref())
                .map(|project| project.id.clone())
        };
        let (in_projects, sessions): (Vec<&SessionSummary>, Vec<&SessionSummary>) = all
            .into_iter()
            .partition(|session| project_of(session).is_some());
        let mut list = v_flex().w_full().gap_0p5().px_2().pb_3();
        let remote = if self.mode == Mode::Code {
            self.remote_groups(cx)
        } else {
            Vec::new()
        };

        if sessions.is_empty() && remote.is_empty() {
            if self.loaded {
                let text = match (searching, self.mode, in_projects.is_empty()) {
                    (true, _, _) => "No matches",
                    (false, Mode::Chat, true) => "No chats yet",
                    (false, Mode::Code, true) => "No coding sessions yet",
                    (false, Mode::Chat, false) => "Every chat is in a project",
                    (false, Mode::Code, false) => "Every coding session is in a project",
                };
                list = list
                    .child(div().px_2().pt_4().text_sm().text_color(muted).child(widgets::i18n::t(&(text))));
            }
            return list;
        }

        match self.mode {
            Mode::Chat => {
                let mut current = "";
                for row in pi_sessions::side_chat::nest(sessions) {
                    let session = row.session;
                    let group = bucket(session.modified, now);
                    // Side chats stay under their conversation, whatever their age.
                    if row.depth == 0 && group != current {
                        current = group;
                        list = list.child(
                            div()
                                .px_2()
                                .pt_3()
                                .pb_1()
                                .text_xs()
                                .text_color(muted)
                                .child(widgets::i18n::t(&(group))),
                        );
                    }
                    list = list.child(rows::session_row(self, &row, 0, None, now, cx));
                }
            }
            Mode::Code => {
                let collapsed = cx.default_global::<UiState>().collapsed.clone();
                let home = cx.global::<AppConfig>().home.clone();
                let groups = pi_sessions::group_by_folder(sessions);
                let labels = folder_labels(groups.iter().map(|group| group.cwd), home.as_deref());
                for (group, label) in groups.into_iter().zip(labels) {
                    // While searching, show every match regardless of collapsed folders.
                    let open = searching || !collapsed.contains(group.cwd);
                    list = list.child(rows::folder_row(
                        group.cwd,
                        None,
                        label,
                        group.sessions.len(),
                        open,
                        cx,
                    ));
                    if open {
                        for row in pi_sessions::side_chat::nest(group.sessions) {
                            list = list.child(rows::session_row(self, &row, 1, None, now, cx));
                        }
                    }
                }
                list = self.render_remote(list, remote, searching, now, cx);
            }
        }
        list
    }

    /// Appends each SSH host's header, its folders and their sessions.
    fn render_remote(
        &self,
        mut list: Div,
        remote: Vec<(
            HostId,
            String,
            crate::hosts::HostStatus,
            Vec<SessionSummary>,
        )>,
        searching: bool,
        now: SystemTime,
        cx: &mut Context<Self>,
    ) -> Div {
        let muted = cx.theme().muted_foreground;
        let collapsed = cx.default_global::<UiState>().collapsed.clone();
        for (host, label, status, sessions) in remote {
            let host_open =
                searching || !collapsed.contains(&crate::app::ui_state::remote_key(&host.0, None));
            list = list.child(rows::host_row(
                &host,
                label,
                &status,
                sessions.len(),
                host_open,
                cx,
            ));
            if !host_open {
                continue;
            }
            if sessions.is_empty() {
                let hosts = crate::hosts::hosts(cx);
                let hosts = hosts.read(cx);
                let text = match (hosts.sessions_loaded(&host), hosts.sessions_error(&host)) {
                    (_, Some(error)) => format!("Could not list sessions: {error}"),
                    (false, None) if status.is_connected() => {
                        widgets::i18n::t("Loading sessions…")
                    }
                    _ => widgets::i18n::t("No sessions on this host yet"),
                };
                list = list.child(
                    div()
                        .pl(px(30.))
                        .py_1()
                        .text_xs()
                        .text_color(muted)
                        .truncate()
                        .child(text),
                );
                continue;
            }
            let groups = pi_sessions::group_by_folder(sessions.iter());
            // Remote paths are never shortened with this computer's home folder.
            let labels = folder_labels(groups.iter().map(|group| group.cwd), None);
            for (group, folder_label) in groups.into_iter().zip(labels) {
                let key = crate::app::ui_state::remote_key(&host.0, Some(group.cwd));
                let open = searching || !collapsed.contains(&key);
                list = list.child(rows::folder_row(
                    group.cwd,
                    Some(&host),
                    folder_label,
                    group.sessions.len(),
                    open,
                    cx,
                ));
                if open {
                    for row in pi_sessions::side_chat::nest(group.sessions) {
                        list = list.child(rows::session_row(self, &row, 2, Some(&host), now, cx));
                    }
                }
            }
        }
        list
    }
}

/// A Code folder's label: its name (`~` for home), plus its shortened parent when another
/// listed folder has the same name, so `~/a/demo` and `/tmp/demo` can be told apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderLabel {
    pub name: String,
    pub hint: Option<String>,
}

fn folder_labels<'a>(
    folders: impl Iterator<Item = &'a Path>,
    home: Option<&Path>,
) -> Vec<FolderLabel> {
    let folders: Vec<&Path> = folders.collect();
    let name = |folder: &Path| {
        if home == Some(folder) {
            "~".to_owned()
        } else {
            folder.file_name().map_or_else(
                || widgets::short_path(folder, home),
                |name| name.to_string_lossy().into_owned(),
            )
        }
    };
    let names: Vec<String> = folders.iter().map(|folder| name(folder)).collect();
    folders
        .iter()
        .zip(&names)
        .map(|(folder, name)| FolderLabel {
            name: name.clone(),
            hint: (names.iter().filter(|other| *other == name).count() > 1)
                .then(|| {
                    folder
                        .parent()
                        .map(|parent| widgets::short_path(parent, home))
                })
                .flatten(),
        })
        .collect()
}

/// Buckets like other chat apps: Today, Yesterday, Previous 7 days, Older.
fn bucket(modified: SystemTime, now: SystemTime) -> &'static str {
    let age = now
        .duration_since(modified)
        .unwrap_or(Duration::ZERO)
        .as_secs();
    match age {
        0..86_400 => "Today",
        86_400..172_800 => "Yesterday",
        172_800..604_800 => "Previous 7 days",
        604_800..2_592_000 => "Previous 30 days",
        _ => "Older",
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{FolderLabel, bucket, folder_labels};

    #[test]
    fn folder_labels_disambiguate_and_name_home() {
        let home = Path::new("/home/u");
        let folders = [
            Path::new("/home/u/a/demo"),
            Path::new("/tmp/demo"),
            Path::new("/home/u"),
            Path::new("/home/u/app"),
        ];
        let label = |name: &str, hint: Option<&str>| FolderLabel {
            name: name.to_owned(),
            hint: hint.map(str::to_owned),
        };
        assert_eq!(
            folder_labels(folders.into_iter(), Some(home)),
            vec![
                label("demo", Some("~/a")),
                label("demo", Some("/tmp")),
                label("~", None),
                label("app", None)
            ]
        );
    }

    use std::time::{Duration, SystemTime};

    #[test]
    fn buckets_by_age() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_hours(2400);
        let ago = |days: u64| now - Duration::from_secs(days * 86_400 + 60);
        assert_eq!(bucket(now, now), "Today");
        assert_eq!(bucket(ago(1), now), "Yesterday");
        assert_eq!(bucket(ago(3), now), "Previous 7 days");
        assert_eq!(bucket(ago(10), now), "Previous 30 days");
        assert_eq!(bucket(ago(60), now), "Older");
    }
}
