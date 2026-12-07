//! Local daemon selection and unsent drafts scoped to an authenticated account.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use airc_daemon::state::Paths;

use crate::attachment::Destination;
use crate::settings::Settings;
use crate::theme::literal;

use super::{Chat, Draft};

const RECENT: usize = 8;

pub(super) struct Connections {
    home: Paths,
    recent: Vec<PathBuf>,
    drafts: HashMap<(PathBuf, String), HashMap<Destination, Draft>>,
}

impl Connections {
    pub(super) fn new(home: Paths, recent: Vec<PathBuf>) -> Self {
        Self {
            home,
            recent,
            drafts: HashMap::new(),
        }
    }

    pub(super) fn alternatives(&self, active: &Paths) -> Vec<PathBuf> {
        let mut paths = vec![self.home.dir.clone()];
        for path in self.recent.iter().take(RECENT) {
            if !paths.contains(path) {
                paths.push(path.clone());
            }
        }
        paths.retain(|path| *path != active.dir);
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

    fn remember(&mut self, path: &Paths) -> Result<(), airc_daemon::state::Error> {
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
        if directory(&self.paths.dir) == directory(&paths.dir) {
            return Ok(());
        }
        let settings = Settings::open(&paths).map_err(|error| error.to_string())?;
        self.stash_drafts();
        self.clear_connection_caches();

        let mut next = Self::connect_with_settings(&self.ctx, paths, &settings);
        std::mem::swap(&mut next.connections, &mut self.connections);
        next.set_visible(self.visible);
        if let Err(error) = next.connections.remember(&next.paths) {
            next.app.note = Some((literal(&error.to_string(), false), true));
        }
        *self = next;
        self.ctx.request_repaint();
        Ok(())
    }

    pub(super) fn stash_drafts(&mut self) {
        let Some(workspace) = &self.app.workspace else {
            return;
        };
        let account = (
            directory(&self.paths.dir),
            workspace.identity.identity.clone(),
        );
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
        let account = (directory(&self.paths.dir), identity.to_owned());
        self.app.drafts = self.connections.drafts.remove(&account).unwrap_or_default();
    }

    pub(super) fn clear_connection_caches(&self) {
        crate::forward::clear(&self.ctx);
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
