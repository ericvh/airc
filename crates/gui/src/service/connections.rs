//! Picking the local daemon served by an AiRC state directory.

use std::path::{Path, PathBuf};

use airc_daemon::api;
use egui::{Id, TextEdit, Ui};

use crate::profile::label;
use crate::theme::{self, caption, literal};

use super::{DaemonPane, PaneAction, fact, path};

impl DaemonPane {
    pub(super) fn connections(
        &mut self,
        ui: &mut Ui,
        status: Option<&api::Status>,
        alternatives: &[PathBuf],
        pending_write: bool,
    ) -> Option<PaneAction> {
        path(ui, "Active directory", &self.paths.dir);
        if let Some(status) = status {
            fact(ui, "Active identity", theme::short(&status.identity));
        }
        if pending_write {
            ui.label(caption(
                "Wait for the current action to finish before switching.",
            ));
        }
        ui.add_enabled_ui(!pending_write && self.busy.is_none(), |ui| {
            egui::ScrollArea::vertical()
                .max_height(150.0)
                .show(ui, |ui| {
                    for directory in alternatives {
                        let name = literal(&directory.to_string_lossy(), false);
                        if ui.button(&name).on_hover_text(name.clone()).clicked() {
                            return Some(PaneAction::Switch(directory.clone()));
                        }
                    }
                    None
                })
                .inner
                .or_else(|| {
                    label(ui, "State directory");
                    let field = ui.add(
                        TextEdit::singleline(&mut self.directory)
                            .id(Id::unique("daemon-state-directory"))
                            .desired_width(f32::INFINITY)
                            .hint_text("Path to an AiRC state directory"),
                    );
                    let enter =
                        field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                    ui.horizontal(|ui| {
                        let connect = ui.add_enabled(
                            !self.directory.trim().is_empty(),
                            theme::primary("Connect"),
                        );
                        if connect.clicked() || connect.enabled() && enter {
                            let text = self.directory.trim();
                            let path = Path::new(text);
                            let expanded = path.strip_prefix("~").ok().and_then(|suffix| {
                                std::env::home_dir().map(|home| home.join(suffix))
                            });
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
                })
        })
        .inner
    }
}
