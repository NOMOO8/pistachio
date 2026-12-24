//! Connecting to a host: turning it on and off, the attempts and their status, installing pi
//! there, and trusting a changed host key.

use super::*;

impl Hosts {
    /// Connects (shared master connection), checks for pi and installs it when missing, in
    /// the background. With `trust_host_key`, an unknown host key is accepted (only after the
    /// user confirmed it). Asks for passwords / passphrases in the app when keys alone fail.
    pub fn connect(&mut self, id: &HostId, trust_host_key: bool, cx: &mut Context<Self>) {
        let mode = if trust_host_key {
            ConnectMode::Trust
        } else {
            ConnectMode::Interactive
        };
        self.connect_with(id, mode, cx);
    }

    /// Turns the host's connection off, with everything running over it (also one still being
    /// made), until [`Self::connect`] turns it on again. Its known sessions stay listed.
    pub fn disconnect(&mut self, id: &HostId, cx: &mut Context<Self>) {
        let Some(ssh) = self.ssh_mut(id) else { return };
        ssh.close();
        self.next_attempt(id);
        // The port forward goes with the connection.
        if let Some(LinkState::Linked(link)) = self.links.get_mut(id) {
            link.master_pid = None;
        }
        cx.background_executor()
            .spawn(async move { ssh.disconnect_closed() })
            .detach();
        self.set_status(id, HostStatus::Idle, cx);
    }

    /// The user turned the host's connection off (it was not lost).
    pub fn is_turned_off(&self, id: &HostId) -> bool {
        self.ssh.get(id).is_some_and(|ssh| ssh.is_closed())
    }

    pub(super) fn attempt(&self, id: &HostId) -> u64 {
        self.attempts.get(id).copied().unwrap_or_default()
    }

    pub(super) fn next_attempt(&mut self, id: &HostId) -> u64 {
        let attempt = self.attempts.entry(id.clone()).or_default();
        *attempt += 1;
        *attempt
    }

    /// Sets the status as part of connection attempt `attempt`, unless a newer one (or a
    /// disconnect) overtook it. Returns whether it did.
    pub(super) fn set_attempt_status(
        &mut self,
        id: &HostId,
        attempt: u64,
        status: HostStatus,
        cx: &mut Context<Self>,
    ) -> bool {
        let current = self.attempt(id) == attempt;
        if current {
            self.set_status(id, status, cx);
        }
        current
    }

    /// Checks right away whether the host's shared connection is still up (e.g. after a
    /// remote pi ended), so its dot and the session's banner tell the truth.
    pub fn check_connection(&mut self, id: &HostId, cx: &mut Context<Self>) {
        let Some(ssh) = self.ssh_mut(id) else { return };
        if !self.status(id).is_connected() {
            return;
        }
        let id = id.clone();
        let task = cx.spawn(async move |this, cx| {
            let alive = cx
                .background_executor()
                .spawn(async move { ssh.is_connected() })
                .await;
            if !alive {
                let _ = this.update(cx, |this, cx| {
                    if this.status(&id).is_connected() {
                        log::warn!("host {}: the connection is gone", id.0);
                        this.set_status(&id, HostStatus::Idle, cx);
                    }
                });
            }
        });
        self._tasks.retain(|task| !task.is_ready());
        self._tasks.push(task);
    }

    /// Installs pi on a connected host (again), e.g. after a failed attempt.
    pub fn install(&mut self, id: &HostId, cx: &mut Context<Self>) {
        let Some(ssh) = self.ssh_mut(id) else { return };
        if self.status(id).is_busy() {
            return;
        }
        let id = id.clone();
        let attempt = self.attempt(&id);
        let task = cx.spawn(async move |this, cx| {
            if Self::install_and_probe(this.clone(), id.clone(), attempt, ssh, cx).await {
                Self::link_then_ready(this, id, attempt, cx).await;
            }
        });
        self._tasks.push(task);
    }

    pub(super) fn connect_with(&mut self, id: &HostId, mode: ConnectMode, cx: &mut Context<Self>) {
        let Some(host) = self.store.get(id).cloned() else {
            return;
        };
        let Some(ssh) = self.ssh_mut(id) else { return };
        if self.status(id).is_busy() {
            return;
        }
        ssh.reopen();
        let attempt = self.next_attempt(id);
        self.set_status(id, HostStatus::Connecting, cx);
        if matches!(self.links.get(id), Some(LinkState::Failed { .. })) {
            self.links.remove(id);
        }
        let askpass_env = match (&self.askpass, std::env::current_exe()) {
            (Some(server), Ok(exe)) if mode != ConnectMode::Quiet => Some(server.env(&exe)),
            _ => None,
        };
        let id = id.clone();
        let task = cx.spawn(async move |this, cx| {
            let pi = host.pi_command().to_owned();
            let probe_pi = pi.clone();
            let worker = ssh.clone();
            let result =
                cx.background_executor()
                    .spawn(async move {
                        let trust = mode == ConnectMode::Trust;
                        let connected = match worker.connect(trust) {
                            Err(RemoteError::AuthFailed(_)) if askpass_env.is_some() => worker
                                .connect_interactive(askpass_env.as_deref().unwrap_or(&[]), trust),
                            other => other,
                        };
                        match connected {
                            Ok(()) => worker.probe(&probe_pi).map(Connected::Probe),
                            // Only a key that was actually fetched can be confirmed.
                            Err(RemoteError::HostKeyUnknown) => {
                                worker.host_key_fingerprint().map(Connected::Untrusted)
                            }
                            Err(RemoteError::HostKeyChanged) => Ok(Connected::KeyChanged),
                            Err(error) => Err(error),
                        }
                    })
                    .await;
            let (install, link) = this
                .update(cx, |this, cx| {
                    if this.attempt(&id) != attempt {
                        return (false, false);
                    }
                    let (status, install) = match result {
                        Ok(Connected::Probe(probe)) => {
                            let found = probe.pi_path.is_some();
                            this.probes.insert(id.clone(), probe);
                            if found {
                                (HostStatus::Connected, false)
                            } else if host.pi_command.is_some() {
                                (
                                    HostStatus::MissingPi {
                                        error: Some(
                                            widgets::i18n::tf(
                                                "`{}` was not found on {}.",
                                                &[&pi.as_str(), &host.label.as_str()],
                                            )
                                            .into(),
                                        ),
                                    },
                                    false,
                                )
                            } else {
                                // Like an editor's remote server: install pi when it is used.
                                (
                                    HostStatus::MissingPi { error: None },
                                    mode != ConnectMode::Quiet,
                                )
                            }
                        }
                        Ok(Connected::Untrusted(fingerprint)) => (
                            HostStatus::NeedsTrust {
                                fingerprint: fingerprint.into(),
                            },
                            false,
                        ),
                        Ok(Connected::KeyChanged) => (HostStatus::KeyChanged, false),
                        Err(error) => (HostStatus::Failed(error.to_string().into()), false),
                    };
                    // Ready once pi there can use this computer's models.
                    let link = status.is_ready();
                    if !link {
                        this.set_status(&id, status, cx);
                    }
                    (install, link)
                })
                .unwrap_or((false, false));
            if link
                || (install
                    && Self::install_and_probe(this.clone(), id.clone(), attempt, ssh, cx).await)
            {
                Self::link_then_ready(this, id, attempt, cx).await;
            }
        });
        self._tasks.retain(|task| !task.is_ready());
        self._tasks.push(task);
    }

    /// Installs pi into `~/.pistachio/server` on the host, showing progress in the status, then
    /// probes again. Returns whether pi is now available; the caller then makes the host
    /// ready with [`Self::link_then_ready`].
    async fn install_and_probe(
        this: WeakEntity<Self>,
        id: HostId,
        attempt: u64,
        ssh: Arc<Ssh>,
        cx: &mut AsyncApp,
    ) -> bool {
        let starting = HostStatus::Installing {
            step: widgets::i18n::t("Preparing").into(),
        };
        let current = this.update(cx, |this, cx| {
            this.set_attempt_status(&id, attempt, starting, cx)
        });
        if !current.unwrap_or(false) {
            return false;
        }
        let (steps, step_receiver) = async_channel::unbounded::<String>();
        let progress = {
            let (this, id) = (this.clone(), id.clone());
            cx.spawn(async move |cx| {
                while let Ok(step) = step_receiver.recv().await {
                    let status = HostStatus::Installing { step: step.into() };
                    let current = this.update(cx, |this, cx| {
                        this.set_attempt_status(&id, attempt, status, cx)
                    });
                    if !current.unwrap_or(false) {
                        break;
                    }
                }
            })
        };
        let pi = this
            .read_with(cx, |this, _| {
                this.get(&id).map(|host| host.pi_command().to_owned())
            })
            .ok()
            .flatten()
            .unwrap_or_else(|| "pi".to_owned());
        let result = cx
            .background_executor()
            .spawn(async move {
                ssh.install_pi(|step| {
                    let _ = steps.send_blocking(step.to_owned());
                })?;
                ssh.probe(&pi)
            })
            .await;
        drop(progress);
        this.update(cx, |this, cx| {
            if this.attempt(&id) != attempt {
                return false;
            }
            let status = match result {
                Ok(probe) if probe.pi_path.is_some() => {
                    this.probes.insert(id.clone(), probe);
                    HostStatus::Connected
                }
                Ok(probe) => {
                    this.probes.insert(id.clone(), probe);
                    HostStatus::MissingPi {
                        error: Some(widgets::i18n::t("pi was installed but could not be started.").into()),
                    }
                }
                Err(error) => HostStatus::MissingPi {
                    error: Some(
                        widgets::i18n::tf("Installing pi failed: {}", &[&error.to_string()])
                            .into(),
                    ),
                },
            };
            let ready = status.is_ready();
            if !ready {
                this.set_status(&id, status, cx);
            }
            ready
        })
        .unwrap_or(false)
    }

    /// Points pi on the connected host at this computer's models, then marks it ready and
    /// lists its sessions. If that fails, pi there uses the host's own models.
    async fn link_then_ready(this: WeakEntity<Self>, id: HostId, attempt: u64, cx: &mut AsyncApp) {
        let step = HostStatus::Installing {
            step: widgets::i18n::t("Setting up this computer's models").into(),
        };
        let Ok(Some(link)) = this.update(cx, |this, cx| {
            this.set_attempt_status(&id, attempt, step, cx)
                .then(|| this.link_models(&id, cx))
        }) else {
            return;
        };
        link.await;
        let _ = this.update(cx, |this, cx| {
            if this.set_attempt_status(&id, attempt, HostStatus::Connected, cx) {
                this.refresh_sessions(&id, cx);
            }
        });
    }

    /// Removes the old key of a host whose key changed (after the user confirmed the change
    /// is expected), then connects again, which asks to trust the new key.
    pub fn replace_host_key(&mut self, id: &HostId, cx: &mut Context<Self>) {
        let Some(ssh) = self.ssh_mut(id) else { return };
        self.set_status(id, HostStatus::Connecting, cx);
        let id = id.clone();
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { ssh.remove_known_host() })
                .await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(removed) => {
                    log::info!("removed the old host key of {removed}");
                    this.status.remove(&id);
                    this.connect(&id, false, cx);
                }
                Err(error) => this.set_status(
                    &id,
                    HostStatus::Failed(
                        widgets::i18n::tf("Could not remove the old key: {}", &[&error.to_string()])
                            .into(),
                    ),
                    cx,
                ),
            });
        });
        self._tasks.push(task);
    }
}

/// How a connection attempt may interact with the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ConnectMode {
    /// Background (startup): no prompts, no install.
    Quiet,
    /// The user asked: password prompts and automatic install allowed.
    Interactive,
    /// Like `Interactive`, accepting an unknown host key the user confirmed.
    Trust,
}

enum Connected {
    Probe(Probe),
    Untrusted(String),
    KeyChanged,
}
