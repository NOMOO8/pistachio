//! The pi sessions stored on a host: listing them again and trashing them.

use super::*;

impl Hosts {
    // ---- sessions ------------------------------------------------------------

    /// Re-lists the host's sessions in the background (only changed files are read).
    pub fn refresh_sessions(&mut self, id: &HostId, cx: &mut Context<Self>) {
        if !self.status(id).is_connected() || self.refreshing.contains(id) {
            return;
        }
        let (Some(ssh), Some(dir)) = (
            self.ssh_mut(id),
            self.probe(id).map(|probe| probe.sessions_dir.clone()),
        ) else {
            return;
        };
        let index = self.sessions.entry(id.clone()).or_default().index.clone();
        self.refreshing.insert(id.clone());
        let id = id.clone();
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut index = index
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    index.refresh(&ssh, &dir)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.refreshing.remove(&id);
                let connected = this.status(&id).is_connected();
                let entry = this.sessions.entry(id.clone()).or_default();
                match result {
                    Ok(list) => {
                        let changed = !entry.loaded || entry.list != list;
                        entry.list = list;
                        entry.loaded = true;
                        entry.error = None;
                        if changed {
                            cx.emit(HostsEvent::SessionsChanged(id.clone()));
                            cx.notify();
                        }
                    }
                    // Turned off (or lost) while listing: keep what is known.
                    Err(_) if !connected => {}
                    Err(error) => {
                        log::debug!("could not list sessions on {}: {error}", id.0);
                        entry.error = Some(error.to_string().into());
                        cx.emit(HostsEvent::SessionsChanged(id.clone()));
                        cx.notify();
                    }
                }
            });
        });
        self._tasks.retain(|task| !task.is_ready());
        self._tasks.push(task);
    }

    /// Moves a session file on the host to its trash, then refreshes the list.
    pub fn trash_session(
        &mut self,
        id: &HostId,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), String>> {
        self.trash_sessions(id, vec![path], cx)
    }

    /// Moves session files on the host to its trash (one round trip each, in the
    /// background), then refreshes the list. Reports the first failure.
    pub fn trash_sessions(
        &mut self,
        id: &HostId,
        paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), String>> {
        let Some(ssh) = self.ssh_mut(id) else {
            return Task::ready(Err(widgets::i18n::t("Unknown host")));
        };
        let texts: Vec<String> = paths
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        if let Some(sessions) = self.sessions.get_mut(id) {
            sessions
                .list
                .retain(|session| !paths.contains(&session.path));
            if let Ok(mut index) = sessions.index.lock() {
                for text in &texts {
                    index.forget(text);
                }
            }
        }
        cx.emit(HostsEvent::SessionsChanged(id.clone()));
        let id = id.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut first_error = None;
                    for text in &texts {
                        if let Err(error) = ssh.trash(text) {
                            first_error.get_or_insert(error.to_string());
                        }
                    }
                    first_error.map_or(Ok(()), Err)
                })
                .await;
            let _ = this.update(cx, |this, cx| this.refresh_sessions(&id, cx));
            result
        })
    }
}
