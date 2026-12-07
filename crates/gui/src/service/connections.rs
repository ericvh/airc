//! Local discovery, recent directories, and named SSH connections.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use airc_daemon::api;
use airc_daemon::discovery::{self, LocalDaemon};
use egui::{Context, Id, TextEdit, Ui};

use crate::SshProfile;
use crate::profile::label;
use crate::theme::{self, caption, literal};

use super::{DaemonPane, PaneAction, fact, path};

pub(crate) struct Choices<'a> {
    pub alternatives: &'a [PathBuf],
    pub ssh: &'a [SshProfile],
    pub pending_write: bool,
    pub connecting: bool,
}

pub(super) struct Discovery {
    waiting: Option<Receiver<Result<Vec<LocalDaemon>, std::io::Error>>>,
    running: Vec<LocalDaemon>,
}

impl Discovery {
    pub(super) fn new(ctx: &Context) -> Self {
        let mut discovery = Self {
            waiting: None,
            running: Vec::new(),
        };
        discovery.refresh(ctx);
        discovery
    }

    fn refresh(&mut self, ctx: &Context) {
        if self.waiting.is_none() {
            let (send, receive) = mpsc::channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = send.send(discovery::running());
                ctx.request_repaint();
            });
            self.waiting = Some(receive);
        }
    }

    fn collect(&mut self) -> Option<std::io::Error> {
        let waiting = self.waiting.as_ref()?;
        match waiting.try_recv() {
            Ok(found) => {
                self.waiting = None;
                match found {
                    Ok(running) => {
                        self.running = running;
                        None
                    }
                    Err(error) => Some(error),
                }
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.waiting = None;
                None
            }
        }
    }
}

impl DaemonPane {
    pub(super) fn connections(
        &mut self,
        ui: &mut Ui,
        status: Option<&api::Status>,
        choices: &Choices<'_>,
    ) -> Option<PaneAction> {
        if let Some(remote) = &self.remote {
            fact(ui, "Active SSH target", &literal(remote, false));
        } else {
            path(ui, "Active directory", &self.paths.dir);
        }
        if let Some(status) = status {
            fact(ui, "Active identity", theme::short(&status.identity));
        }
        if choices.connecting {
            ui.label(caption("Connecting over SSH…"));
        } else if choices.pending_write {
            ui.label(caption(
                "Wait for the current action to finish before switching.",
            ));
        }
        if let Some(error) = self.discovery.collect() {
            self.connection_error(&format!(
                "Could not read the local daemon registry: {error}"
            ));
        }
        ui.add_enabled_ui(
            !choices.pending_write && !choices.connecting && self.busy.is_none(),
            |ui| {
                egui::ScrollArea::vertical()
                    .max_height(360.0)
                    .show(ui, |ui| {
                        self.direct_peers(ui, status)
                            .or_else(|| self.choose_directory(ui))
                            .or_else(|| self.local_choices(ui, choices.alternatives))
                            .or_else(|| self.ssh_choices(ui, choices.ssh))
                    })
                    .inner
            },
        )
        .inner
    }

    fn local_choices(&mut self, ui: &mut Ui, alternatives: &[PathBuf]) -> Option<PaneAction> {
        ui.horizontal(|ui| {
            label(ui, "Running on this machine");
            if ui
                .add_enabled(
                    self.discovery.waiting.is_none(),
                    egui::Button::new("Refresh"),
                )
                .clicked()
            {
                self.discovery.refresh(ui.ctx());
            }
        });
        let mut running: Vec<_> = self
            .discovery
            .running
            .iter()
            .filter(|daemon| self.remote.is_some() || daemon.directory != self.paths.dir)
            .collect();
        // Keep the launcher and recent local daemons at the top of the list.
        running.sort_by_key(|daemon| {
            alternatives
                .iter()
                .position(|path| *path == daemon.directory)
                .unwrap_or(usize::MAX)
        });
        if running.is_empty() {
            ui.label(caption(if self.discovery.waiting.is_some() {
                "Checking local daemons…"
            } else {
                "No other registered daemon is running."
            }));
        }
        let picked = egui::ScrollArea::vertical()
            .id_salt("running-daemons")
            .max_height(108.0)
            .show(ui, |ui| {
                for daemon in running {
                    let directory = literal(&daemon.directory.to_string_lossy(), false);
                    let name = format!("{directory} · {}", theme::short(&daemon.identity));
                    if ui.button(name).on_hover_text(&daemon.identity).clicked() {
                        return Some(PaneAction::Switch(daemon.directory.clone()));
                    }
                }
                None
            })
            .inner;
        if picked.is_some() {
            return picked;
        }
        let recent = alternatives.iter().filter(|path| {
            !self
                .discovery
                .running
                .iter()
                .any(|daemon| daemon.directory == **path)
        });
        for (index, directory) in recent.enumerate() {
            if index == 0 {
                label(ui, "Recent local directories");
            }
            if ui
                .button(literal(&directory.to_string_lossy(), false))
                .clicked()
            {
                return Some(PaneAction::Switch(directory.clone()));
            }
        }
        None
    }

    fn choose_directory(&mut self, ui: &mut Ui) -> Option<PaneAction> {
        label(ui, "State directory");
        let field = ui.add(
            TextEdit::singleline(&mut self.directory)
                .id(Id::unique("daemon-state-directory"))
                .desired_width(f32::INFINITY)
                .hint_text("Path to an AiRC state directory"),
        );
        let enter = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        ui.horizontal(|ui| {
            let connect =
                ui.add_enabled(!self.directory.trim().is_empty(), theme::primary("Connect"));
            if connect.clicked() || connect.enabled() && enter {
                let path = Path::new(self.directory.trim());
                let expanded = path
                    .strip_prefix("~")
                    .ok()
                    .and_then(|suffix| std::env::home_dir().map(|home| home.join(suffix)));
                return Some(PaneAction::Switch(
                    expanded.unwrap_or_else(|| path.to_owned()),
                ));
            }
            #[cfg(feature = "native")]
            if ui.button("Choose folder…").clicked() {
                return rfd::FileDialog::new().pick_folder().map(PaneAction::Switch);
            }
            None
        })
        .inner
    }

    fn ssh_choices(&mut self, ui: &mut Ui, profiles: &[SshProfile]) -> Option<PaneAction> {
        if !cfg!(unix) {
            return None;
        }
        label(ui, "Remote daemons");
        for profile in profiles {
            if ui
                .button(literal(&profile.name, false))
                .on_hover_text(format!(
                    "{} · {}",
                    literal(&profile.host, false),
                    theme::short(&profile.identity)
                ))
                .clicked()
            {
                return Some(PaneAction::ConnectSsh(profile.clone()));
            }
        }
        if self.ssh_form.is_none() && ui.button("Add SSH connection…").clicked() {
            self.ssh_form = Some(SshProfile::default());
        }
        let form = self.ssh_form.as_mut()?;
        for (title, value) in [
            ("Connection name", &mut form.name),
            ("SSH host alias or user@host", &mut form.host),
            ("Remote daemon.sock path", &mut form.socket),
            ("Expected AiRC identity key", &mut form.identity),
        ] {
            label(ui, title);
            ui.add(TextEdit::singleline(value).desired_width(f32::INFINITY));
        }
        ui.add(theme::primary("Connect over SSH"))
            .clicked()
            .then(|| PaneAction::ConnectSsh(form.clone()))
    }
}
