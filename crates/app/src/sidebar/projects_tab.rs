//! The Projects tab: each project's row with its conversations and its newest files, read
//! again in the background and while a shared project's files go to Drive.

use super::*;

impl Sidebar {
    /// Reads every project's newest files again, in the background.
    pub(super) fn refresh_artifacts(&mut self, cx: &mut Context<Self>) {
        let Some(projects) = cx.try_global::<crate::projects::Projects>() else {
            return;
        };
        let folders: Vec<(String, PathBuf, PathBuf, bool)> = projects
            .list()
            .iter()
            .filter_map(|project| {
                Some((
                    project.id.clone(),
                    projects.artifacts(&project.id)?,
                    projects.folder(&project.id)?,
                    project.shared.is_some(),
                ))
            })
            .collect();
        let me = cx
            .try_global::<crate::projects::google::Google>()
            .and_then(|google| google.account())
            .map_or_else(String::new, |account| account.email.clone());
        self._artifacts_refresh = cx.spawn(async move |this, cx| {
            let (artifacts, theirs) = cx
                .background_executor()
                .spawn(async move {
                    let mut all = HashMap::new();
                    let mut theirs = HashMap::new();
                    for (id, dir, folder, shared) in folders {
                        let mut artifacts = projects::recent_artifacts(&dir, RECENT_ARTIFACTS);
                        projects::with_states(&folder, shared, &mut artifacts);
                        if shared {
                            let mut sessions: Vec<(String, SessionSummary)> =
                                projects::conversations::theirs(&folder, &me)
                                    .into_iter()
                                    .filter_map(|theirs| {
                                        let summary =
                                            pi_sessions::read_summary(&theirs.path).ok()??;
                                        Some((theirs.email, summary))
                                    })
                                    .collect();
                            sessions
                                .sort_by_key(|(_, session)| std::cmp::Reverse(session.modified));
                            if !sessions.is_empty() {
                                theirs.insert(id.clone(), sessions);
                            }
                        }
                        all.insert(id, artifacts);
                    }
                    (all, theirs)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.artifacts != artifacts || this.theirs != theirs {
                    this.artifacts = artifacts;
                    this.theirs = theirs;
                    this.tick_while_sharing(cx);
                    cx.notify();
                }
            });
        });
    }

    /// Whether a shared project's file shown in the list is on its way to Drive.
    fn sharing(&self, cx: &App) -> bool {
        let Some(projects) = cx.try_global::<crate::projects::Projects>() else {
            return false;
        };
        self.artifacts.iter().any(|(id, artifacts)| {
            projects
                .get(id)
                .is_some_and(|project| project.shared.is_some())
                && artifacts
                    .recent
                    .iter()
                    .any(|artifact| !artifact.state.synced)
        })
    }

    /// Repaints every frame while a file's spinner shows.
    fn tick_while_sharing(&mut self, cx: &mut Context<Self>) {
        if self.sharing_ticking || !self.sharing(cx) {
            return;
        }
        self.sharing_ticking = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(widgets::spinner::FRAME)
                    .await;
                let more = this.update(cx, |this, cx| {
                    let more = this.sharing(cx);
                    this.sharing_ticking = more;
                    cx.notify();
                    more
                });
                if !matches!(more, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Lists projects' files again whenever something in the projects folder changes.
    pub(super) fn watch_artifacts(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = cx
            .try_global::<crate::projects::Projects>()
            .and_then(crate::projects::Projects::dir)
        else {
            return;
        };
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let (sender, receiver) = async_channel::bounded::<()>(1);
        match workspace::watch::Watcher::new(&dir, Duration::from_millis(400), move |_| {
            let _ = sender.try_send(());
        }) {
            Ok(watcher) => self._artifacts_watcher = Some(watcher),
            Err(error) => {
                log::warn!("cannot watch {}: {error}", dir.display());
                return;
            }
        }
        cx.spawn(async move |this, cx| {
            while receiver.recv().await.is_ok() {
                if this
                    .update(cx, |this, cx| this.refresh_artifacts(cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    /// The Projects tab: each project, folding out into its files and its conversations of
    /// both modes, then "New project". While searching, only projects whose name or
    /// conversations match are shown, open.
    pub(super) fn render_projects_tab(&self, cx: &mut Context<Self>) -> Div {
        let now = SystemTime::now();
        let muted = cx.theme().muted_foreground;
        let query = self.filter.read(cx).value().to_lowercase();
        let searching = !query.is_empty();
        let projects = cx
            .try_global::<crate::projects::Projects>()
            .map_or_default(|projects| projects.list().to_vec());
        let collapsed = cx.default_global::<UiState>().collapsed.clone();
        let hint = |text: &'static str| {
            div()
                .pl(px(30.))
                .py_1()
                .text_xs()
                .text_color(muted)
                .truncate()
                .child(widgets::i18n::t(&(text)))
        };
        let mut list = v_flex().w_full().gap_0p5().px_2().pb_3();
        let mut shown = 0;
        for project in &projects {
            if !crate::projects::shared::shown(project, cx) {
                continue;
            }
            let all: Vec<&SessionSummary> = self
                .sessions
                .iter()
                .filter(|session| {
                    projects::project_of(&projects, &session.path, session.side_chat_of.as_deref())
                        .is_some_and(|of| of.id == project.id)
                })
                .collect();
            let sessions: Vec<&SessionSummary> = all
                .iter()
                .copied()
                .filter(|session| !searching || session.title().to_lowercase().contains(&query))
                .collect();
            if searching && sessions.is_empty() && !project.name.to_lowercase().contains(&query) {
                continue;
            }
            shown += 1;
            let open = searching || !collapsed.contains(&project_key(&project.id));
            list = list.child(rows::project_row(project, all.len(), open, cx));
            if !open {
                continue;
            }
            if project.shared.is_some() {
                list = list.child(rows::members_row(project, cx));
            }
            if let Some(problem) = crate::projects::shared::problem(project, cx) {
                list = list.child(rows::sync_problem_row(&project.id, problem, cx));
            }
            let artifacts = self.artifacts.get(&project.id).cloned().unwrap_or_default();
            let files_open = !collapsed.contains(&files_key(&project.id));
            list = list.child(rows::files_row(
                &project.id,
                artifacts.total,
                files_open,
                cx,
            ));
            if files_open {
                let problem = crate::projects::shared::problem(project, cx);
                let me = cx
                    .try_global::<crate::projects::google::Google>()
                    .and_then(|google| google.account())
                    .map(|account| account.email.to_lowercase());
                let owner = project
                    .shared
                    .as_ref()
                    .map(|shared| shared.owner.to_lowercase());
                for artifact in &artifacts.recent {
                    let status = match &project.shared {
                        None => rows::FileStatus::Local,
                        Some(_) if artifact.state.synced => rows::FileStatus::Shared,
                        Some(_) => match &problem {
                            Some(problem) => rows::FileStatus::Failed(problem.text.clone()),
                            None => rows::FileStatus::Sharing,
                        },
                    };
                    // A shared project's file is removed by who added it, or by the owner.
                    let removable = project.shared.is_none()
                        || (crate::projects::shared::can_write(project, cx)
                            && (artifact.state.tracked || (me.is_some() && me == owner)));
                    list = list.child(rows::artifact_row(
                        &project.id,
                        artifact,
                        status,
                        removable,
                        now,
                        cx,
                    ));
                }
                if artifacts.total > artifacts.recent.len() {
                    list = list.child(rows::all_files_row(&project.id, artifacts.total, cx));
                } else if artifacts.total == 0 {
                    list = list.child(hint("No files yet").pl(px(52.)));
                }
            }
            // Teammates' conversations, read only, under one's own.
            let theirs: Vec<&(String, SessionSummary)> = self
                .theirs
                .get(&project.id)
                .into_iter()
                .flatten()
                .filter(|(_, session)| {
                    !searching || session.title().to_lowercase().contains(&query)
                })
                .collect();
            if sessions.is_empty() && theirs.is_empty() {
                if !searching {
                    list = list.child(hint("No conversations yet"));
                }
                continue;
            }
            for row in pi_sessions::side_chat::nest(sessions) {
                list = list.child(rows::session_row(self, &row, 1, None, now, cx));
            }
            for (email, session) in theirs {
                let author = project
                    .shared
                    .as_ref()
                    .and_then(|shared| shared.members.iter().find(|member| &member.email == email))
                    .map_or_else(|| email.clone(), |member| member.label().to_owned());
                let active = self.is_active(None, &session.path);
                list = list.child(rows::their_session_row(
                    &project.id,
                    session,
                    author,
                    active,
                    now,
                    cx,
                ));
            }
        }
        if searching && shown == 0 {
            return list.child(
                div()
                    .px_2()
                    .pt_4()
                    .text_sm()
                    .text_color(muted)
                    .child(widgets::i18n::t("No matches")),
            );
        }
        if projects.is_empty() {
            list = list.child(
                div()
                    .px_2()
                    .pt_2()
                    .pb_2()
                    .text_sm()
                    .text_color(muted)
                    .child(widgets::i18n::t(
                        "Keep related chats, coding sessions and files together in a project.",
                    )),
            );
        }
        list
    }

    pub(super) fn projects_tab(&self) -> bool {
        self.projects_tab
    }

    pub(super) fn toggle_files(&mut self, id: &str, cx: &mut Context<Self>) {
        self.toggle_folder(&files_key(id), cx);
    }

    pub(super) fn toggle_project(&mut self, id: &str, cx: &mut Context<Self>) {
        self.toggle_folder(&project_key(id), cx);
    }
}

/// The key under which a project is remembered as collapsed (see [`UiState::collapsed`]):
/// `project://<id>`, which can never clash with a folder's absolute path.
fn project_key(id: &str) -> PathBuf {
    PathBuf::from(format!("project://{id}"))
}

/// The key under which a project's Files row is remembered as collapsed.
fn files_key(id: &str) -> PathBuf {
    PathBuf::from(format!("project-files://{id}"))
}
