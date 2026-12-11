//! Choose and write a private backup through the local airc command.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use egui::{Context, Ui};

use super::{DaemonPane, Failure, command};
use crate::picker::Pending;
use crate::settings_window::rows::{group, wide_row};
use crate::theme::literal;

pub(super) enum Backup {
    Picking(Pending),
    Running(Receiver<Result<PathBuf, Failure>>),
}

impl DaemonPane {
    pub(super) fn backup_row(&mut self, ui: &mut Ui) {
        if self.tool.is_none() || !cfg!(feature = "native") {
            return;
        }
        group(ui, |ui| {
            wide_row(
                ui,
                "Backup",
                "Write a private copy to an empty folder.",
                108.0,
                |ui| {
                    if ui
                        .add_enabled(
                            self.busy.is_none() && self.backup.is_none(),
                            egui::Button::new("Back up…"),
                        )
                        .clicked()
                    {
                        self.backup = Pending::folder(ui.ctx()).map(Backup::Picking);
                    }
                },
            );
        });
    }

    pub(super) fn poll_backup(&mut self, ctx: &Context) {
        match &self.backup {
            Some(Backup::Picking(picker)) => {
                let Some(choice) = picker.poll() else { return };
                self.backup = None;
                if let Some(path) = choice
                    && let Some(tool) = self.tool.clone()
                {
                    let state = command::explicit(&self.paths);
                    let ctx = ctx.clone();
                    let (send, receive) = mpsc::channel();
                    self.busy = Some("Writing backup…");
                    self.error = None;
                    self.notice = None;
                    self.backup = Some(Backup::Running(receive));
                    std::thread::spawn(move || {
                        let result = command::backup(&tool, state.as_deref(), &path)
                            .map(|()| path)
                            .map_err(|reason| {
                                Failure::new(
                                    "Backup did not finish",
                                    &format!(
                                        "{reason}. The destination may contain a partial copy"
                                    ),
                                )
                            });
                        let _ = send.send(result);
                        ctx.request_repaint();
                    });
                }
            }
            Some(Backup::Running(receiver)) => {
                let result = match receiver.try_recv() {
                    Ok(result) => result,
                    Err(TryRecvError::Empty) => return,
                    Err(TryRecvError::Disconnected) => Err(Failure::new(
                        "Backup did not finish",
                        "The backup worker ended. The destination may contain a partial copy",
                    )),
                };
                self.backup = None;
                self.busy = None;
                match result {
                    Ok(path) => {
                        self.notice = Some(format!(
                            "Backed up to {}",
                            literal(&path.display().to_string(), false)
                        ))
                    }
                    Err(error) => self.error = Some(error),
                }
            }
            None => {}
        }
    }
}
