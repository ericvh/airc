//! Local daemon selection and unsent drafts scoped to an authenticated account.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use airc_state::Paths;
use airc_state::settings::SettingsFile;

use crate::attachment::Destination;
use crate::settings::{DaemonLocation, Settings};
use crate::theme::literal;
use airc_api::ssh::{RemoteDaemon, Tunnel};

use super::{Chat, Draft};

const RECENT: usize = 8;

pub(super) struct Connections {
    home: Paths,
    recent: Vec<PathBuf>,
    pub(super) ssh: Vec<RemoteDaemon>,
    pub(super) connecting: Option<Receiver<Result<Tunnel, String>>>,
    drafts: HashMap<(DaemonLocation, String), HashMap<Destination, Draft>>,
}

impl Connections {
    /// The launcher's own state directory.
    pub(super) fn home(&self) -> &Path {
        &self.home.dir
    }

    pub(super) fn new(home: Paths, settings: &Settings) -> Self {
        Self {
            home,
            recent: settings.daemon_directories.clone(),
            ssh: settings.ssh_connections.clone(),
            connecting: None,
            drafts: HashMap::new(),
        }
    }

    pub(super) fn alternatives(&self, active: Option<&Paths>) -> Vec<PathBuf> {
        let mut paths = vec![self.home.dir.clone()];
        for path in self.recent.iter().take(RECENT) {
            if !paths.contains(path) {
                paths.push(path.clone());
            }
        }
        if let Some(active) = active {
            paths.retain(|path| *path != active.dir);
        }
        paths
    }

    fn paths(&self, chosen: &Path) -> Result<Paths, String> {
        let dir = std::path::absolute(chosen)
            .map_err(|error| format!("Could not resolve the state directory: {error}"))?;
        if directory(&dir) == directory(&self.home.dir) {
            return Ok(self.home.clone());
        }
        let paths = Paths::at(dir);
        if !paths.keys().is_file() {
            return Err("Choose an AiRC state directory that holds an identity.".into());
        }
        Ok(paths)
    }

    fn remember(
        &mut self,
        path: &Paths,
        remote: Option<&RemoteDaemon>,
    ) -> Result<(), airc_state::Error> {
        if let Some(profile) = remote {
            self.ssh.retain(|entry| entry.name != profile.name);
            self.ssh.insert(0, profile.clone());
            return Settings::update(&self.home, |settings| {
                settings
                    .ssh_connections
                    .retain(|entry| entry.name != profile.name);
                settings.ssh_connections.insert(0, profile.clone());
                self.ssh.clone_from(&settings.ssh_connections);
            });
        }
        if directory(&path.dir) == directory(&self.home.dir) {
            return Ok(());
        }
        remember(&mut self.recent, &path.dir);
        Settings::update(&self.home, |settings| {
            remember(&mut settings.daemon_directories, &path.dir);
            self.recent.clone_from(&settings.daemon_directories);
        })
    }
}

fn directory(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn remember(recent: &mut Vec<PathBuf>, dir: &Path) {
    let canonical = directory(dir);
    recent.retain(|path| directory(path) != canonical);
    recent.insert(0, dir.to_path_buf());
    recent.truncate(RECENT);
}

impl Chat {
    pub(super) fn switch_daemon(&mut self, directory_choice: &Path) -> Result<(), String> {
        if self.app.pending_write.is_some() {
            return Err("Wait for the current action to finish before switching.".into());
        }
        let paths = self.connections.paths(directory_choice)?;
        if self.remote.is_none() && directory(&self.paths.dir) == directory(&paths.dir) {
            return Ok(());
        }
        let settings = Settings::open(&paths).map_err(|error| error.to_string())?;
        self.change_connection(paths, &settings, None);
        Ok(())
    }

    pub(super) fn connect_ssh(&mut self, profile: RemoteDaemon) -> Result<(), String> {
        if self.app.pending_write.is_some() || self.connections.connecting.is_some() {
            return Err("Wait for the current action to finish before switching.".into());
        }
        let profile = profile.checked()?;
        let (send, result) = mpsc::channel();
        let ctx = self.ctx.clone();
        std::thread::Builder::new()
            .name("airc-ssh".into())
            .spawn(move || {
                let _ = send.send(Tunnel::open(profile));
                ctx.request_repaint();
            })
            .map_err(|error| error.to_string())?;
        self.connections.connecting = Some(result);
        Ok(())
    }

    pub(super) fn poll_ssh_connection(&mut self) {
        let Some(result) = &self.connections.connecting else {
            return;
        };
        let result = match result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("The SSH connection worker ended.".into()),
        };
        self.connections.connecting = None;
        let result = result.and_then(|remote| {
            if self.app.pending_write.is_some() {
                return Err("Wait for the current action to finish before switching.".into());
            }
            let paths = self.connections.home.clone();
            let settings = Settings::load(&paths).map_err(|error| error.to_string())?;
            self.change_connection(paths, &settings, Some(remote));
            Ok(())
        });
        if let Err(error) = result {
            self.report_connection_error(&error);
        }
    }

    pub(super) fn report_connection_error(&mut self, error: &str) {
        if let Some(window) = &mut self.app.settings {
            window.daemon().connection_error(error);
        } else {
            self.app.note = Some((literal(error, false), true));
        }
    }

    fn change_connection(&mut self, paths: Paths, settings: &Settings, remote: Option<Tunnel>) {
        self.stash_drafts();
        self.clear_connection_caches();

        let mut next = Self::session(&self.ctx, paths, settings, remote);
        std::mem::swap(&mut next.connections, &mut self.connections);
        next.set_visible(self.visible);
        let profile = next.remote.as_ref().map(|tunnel| &tunnel.profile);
        if let Err(error) = next.connections.remember(&next.paths, profile) {
            next.app.note = Some((literal(&error.to_string(), false), true));
        }
        *self = next;
        self.ctx.request_repaint();
    }

    pub(super) fn location(&self) -> DaemonLocation {
        match &self.remote {
            Some(tunnel) => DaemonLocation::Ssh {
                host: tunnel.profile.host.clone(),
                socket: tunnel.profile.socket.clone(),
            },
            None => DaemonLocation::Local {
                directory: directory(&self.paths.dir),
            },
        }
    }

    pub(super) fn stash_drafts(&mut self) {
        let Some(workspace) = &self.app.workspace else {
            return;
        };
        let account = (self.location(), workspace.identity.identity.clone());
        let mut drafts = std::mem::take(&mut self.app.drafts);
        drafts.retain(|_, draft| !draft.text.is_empty() || draft.image.is_some());
        for draft in drafts.values_mut() {
            draft.loading_image = false;
            draft.focus = false;
        }
        if !drafts.is_empty() {
            self.connections.drafts.insert(account, drafts);
        }
    }

    pub(super) fn restore_drafts(&mut self, identity: &str) {
        let account = (self.location(), identity.to_owned());
        self.app.drafts = self.connections.drafts.remove(&account).unwrap_or_default();
    }

    pub(super) fn clear_connection_caches(&self) {
        crate::forward::clear(&self.ctx);
        crate::reference::local::clear(&self.ctx);
        crate::forge::preview::clear(&self.ctx);
        crate::forge::preview::github::invalidate(&self.ctx);
        crate::later::Saved::clear(&self.ctx);
        crate::people::People::default().store(&self.ctx);
        self.ctx.memory_mut(|memory| {
            memory.stop_text_input();
            memory
                .data
                .remove_by_type::<egui::text_edit::TextEditState>();
        });
        self.ctx
            .plugin::<egui::text_selection::LabelSelectionState>()
            .lock()
            .clear_selection();
    }
}
