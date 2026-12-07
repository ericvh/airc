//! Local discovery, recent directories, and named SSH connections.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use airc_daemon::api;
use airc_daemon::discovery::{self, LocalDaemon};
use egui::{
    Align, Context, FontId, Frame, Id, Layout, Margin, RichText, ScrollArea, Sense, TextEdit, Ui,
    pos2, vec2,
};

use crate::SshProfile;
use crate::icons::Icon;
use crate::profile::label;
use crate::theme::{self, BORDER, HOVER, MUTED, SURFACE, TEXT, caption, literal};

use super::{DaemonPane, PaneAction};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum ConnectionTab {
    Local,
    Ssh,
    Peers,
}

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
    pub(super) fn connection_header(&mut self, ui: &mut Ui, status: Option<&api::Status>) {
        Frame::new()
            .inner_margin(Margin {
                left: 20,
                right: 20,
                top: 8,
                bottom: 8,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 8.0;
                self.current_daemon(ui, status);
                ui.horizontal(|ui| {
                    let before = self.connection_tab;
                    ui.selectable_value(
                        &mut self.connection_tab,
                        ConnectionTab::Local,
                        "Local daemons",
                    );
                    if cfg!(unix) {
                        ui.selectable_value(&mut self.connection_tab, ConnectionTab::Ssh, "SSH");
                    }
                    ui.selectable_value(
                        &mut self.connection_tab,
                        ConnectionTab::Peers,
                        "Direct peers",
                    );
                    if self.connection_tab != before && self.busy.is_none() {
                        self.error = None;
                        self.notice = None;
                    }
                });
            });
        let rect = ui.min_rect();
        ui.painter().hline(
            rect.x_range(),
            ui.cursor().top(),
            egui::Stroke::new(1.0, BORDER),
        );
    }

    fn current_daemon(&self, ui: &mut Ui, status: Option<&api::Status>) {
        Frame::new()
            .fill(SURFACE)
            .corner_radius(6)
            .inner_margin(Margin::symmetric(9, 2))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let target = self
                    .remote
                    .clone()
                    .unwrap_or_else(|| self.paths.dir.display().to_string());
                let target_label = literal(&target, false);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.remote.is_none()
                            && Icon::Copy
                                .button(
                                    ui,
                                    Id::unique("copy-current-directory"),
                                    "Copy active directory",
                                    true,
                                    false,
                                )
                                .clicked()
                        {
                            ui.ctx().copy_text(target);
                        }
                        if let Some(status) = status {
                            ui.label(
                                RichText::new(theme::short(&status.identity))
                                    .small()
                                    .monospace(),
                            )
                            .on_hover_text(&status.identity);
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.label(RichText::new("Current").small().color(MUTED));
                            ui.add(
                                egui::Label::new(RichText::new(&target_label).small()).truncate(),
                            )
                            .on_hover_text(target_label);
                        });
                    });
                });
            });
    }

    pub(super) fn connections(
        &mut self,
        ui: &mut Ui,
        status: Option<&api::Status>,
        choices: &Choices<'_>,
        bottom: f32,
    ) -> Option<PaneAction> {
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
            |ui| match self.connection_tab {
                ConnectionTab::Local => self
                    .choose_directory(ui)
                    .or_else(|| self.local_choices(ui, choices.alternatives, bottom)),
                ConnectionTab::Ssh => self.ssh_choices(ui, choices.ssh, bottom),
                ConnectionTab::Peers => self.direct_peers(ui, status),
            },
        )
        .inner
    }

    fn local_choices(
        &mut self,
        ui: &mut Ui,
        alternatives: &[PathBuf],
        bottom: f32,
    ) -> Option<PaneAction> {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            label(ui, "Local daemon targets");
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
        running.sort_by_key(|daemon| {
            alternatives
                .iter()
                .position(|path| *path == daemon.directory)
                .unwrap_or(usize::MAX)
        });
        let mut targets: Vec<_> = running
            .iter()
            .map(|daemon| (&daemon.directory, theme::short(&daemon.identity)))
            .collect();
        let recent = alternatives.iter().filter(|path| {
            !self
                .discovery
                .running
                .iter()
                .any(|daemon| daemon.directory == **path)
        });
        targets.extend(recent.map(|directory| (directory, "Recent")));
        if targets.is_empty() {
            ui.label(caption(if self.discovery.waiting.is_some() {
                "Checking local daemons…"
            } else {
                "No other registered daemon is running."
            }));
            return None;
        }
        let rows: Vec<_> = targets
            .iter()
            .map(|(directory, detail)| {
                (
                    literal(&directory.to_string_lossy(), false),
                    literal(detail, false),
                )
            })
            .collect();
        target_table(
            ui,
            "local-targets",
            ["State directory", "Identity / status"],
            &rows,
            bottom,
        )
        .map(|index| PaneAction::Switch(targets[index].0.clone()))
    }

    fn choose_directory(&mut self, ui: &mut Ui) -> Option<PaneAction> {
        let chosen = ui
            .horizontal(|ui| {
                label(ui, "State directory");
                #[cfg(feature = "native")]
                if ui.button("Choose folder…").clicked() {
                    return rfd::FileDialog::new().pick_folder().map(PaneAction::Switch);
                }
                None
            })
            .inner;
        chosen.or_else(|| {
            ui.horizontal(|ui| {
                let input_width = (ui.available_width() - 96.0).max(72.0);
                let field = ui.add(
                    TextEdit::singleline(&mut self.directory)
                        .id(Id::unique("daemon-state-directory"))
                        .desired_width(input_width)
                        .hint_text("Path to an AiRC state directory"),
                );
                let enter =
                    field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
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
                None
            })
            .inner
        })
    }

    fn ssh_choices(
        &mut self,
        ui: &mut Ui,
        profiles: &[SshProfile],
        bottom: f32,
    ) -> Option<PaneAction> {
        if self.ssh_form.is_none() {
            ui.horizontal(|ui| {
                label(ui, "Saved SSH connections");
                if ui.button("Add SSH connection…").clicked() {
                    self.ssh_form = Some(SshProfile::default());
                }
            });
        }
        if let Some(form) = &mut self.ssh_form {
            label(ui, "SSH connection");
            ui.columns(2, |columns| {
                ssh_field(&mut columns[0], "Connection name", &mut form.name);
                ssh_field(
                    &mut columns[1],
                    "SSH host alias or user@host",
                    &mut form.host,
                );
            });
            ui.columns(2, |columns| {
                ssh_field(&mut columns[0], "Remote daemon socket", &mut form.socket);
                ssh_field(
                    &mut columns[1],
                    "Expected AiRC identity key",
                    &mut form.identity,
                );
            });
            let connect = ui
                .horizontal(|ui| {
                    let connect = ui.add(theme::primary("Connect over SSH")).clicked();
                    if ui.button("Cancel").clicked() {
                        self.ssh_form = None;
                    }
                    connect
                })
                .inner;
            return if connect {
                self.ssh_form.clone().map(PaneAction::ConnectSsh)
            } else {
                None
            };
        }
        if profiles.is_empty() {
            ui.label(caption("Add a remote daemon using a trusted SSH host."));
            return None;
        }
        let rows: Vec<_> = profiles
            .iter()
            .map(|profile| (literal(&profile.name, false), literal(&profile.host, false)))
            .collect();
        target_table(ui, "ssh-targets", ["Connection", "Host"], &rows, bottom)
            .map(|index| PaneAction::ConnectSsh(profiles[index].clone()))
    }
}

fn ssh_field(ui: &mut Ui, title: &str, value: &mut String) {
    label(ui, title);
    ui.add(TextEdit::singleline(value).desired_width(ui.available_width()));
}

fn target_table(
    ui: &mut Ui,
    id: &str,
    headers: [&str; 2],
    rows: &[(String, String)],
    bottom: f32,
) -> Option<usize> {
    let width = ui.available_width() - 10.0;
    let font = egui::TextStyle::Body.resolve(ui.style());
    let row_height = (font.size + 13.0).max(28.0);
    table_row(ui, headers, width, row_height, &font, false);
    let height = (bottom - ui.cursor().top()).max(row_height);
    ui.style_mut().spacing.scroll = egui::style::ScrollStyle {
        dormant_handle_opacity: 0.55,
        ..egui::style::ScrollStyle::solid()
    };
    ScrollArea::vertical()
        .id_salt(id)
        .max_height(height)
        .auto_shrink([false, true])
        .show_rows(ui, row_height, rows.len(), |ui, visible| {
            let mut picked = None;
            for index in visible {
                let (title, detail) = &rows[index];
                if table_row(ui, [title, detail], width, row_height, &font, true) {
                    picked = Some(index);
                }
            }
            picked
        })
        .inner
}

fn table_row(
    ui: &mut Ui,
    [title, detail]: [&str; 2],
    width: f32,
    height: f32,
    font: &FontId,
    selectable: bool,
) -> bool {
    let leading = width * 0.72;
    let sense = if selectable {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
    let color = if selectable { TEXT } else { MUTED };
    if selectable && (response.hovered() || response.has_focus()) {
        ui.painter().rect_filled(rect, 5.0, HOVER);
    }
    for (text, x, width) in [
        (title, rect.left() + 8.0, leading - 16.0),
        (detail, rect.left() + leading, width - leading - 8.0),
    ] {
        let galley = theme::single_line(ui, text, font.clone(), color, width.max(0.0));
        let position = pos2(x, rect.center().y - galley.size().y * 0.5);
        ui.painter().galley(position, galley, color);
    }
    if selectable {
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), title));
        response
            .on_hover_text(format!("{title} · {detail}"))
            .clicked()
    } else {
        ui.painter().hline(
            rect.x_range(),
            rect.bottom(),
            egui::Stroke::new(1.0, BORDER),
        );
        false
    }
}
