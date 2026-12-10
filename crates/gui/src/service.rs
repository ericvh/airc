//! The daemon window: which daemon the application is attached to, that
//! daemon's state and login service, its peers, its network settings, and
//! the first setup of a state directory without an identity.
//!
//! The service and the setup are the `airc` command's own verbs, run as a
//! child process. An application bundle holds the command only to install
//! it: before a service is started the command is copied to a fixed place,
//! which the service then names wherever the application moves.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use airc_api::api;
use airc_state::Paths;
use airc_state::settings::{Daemon, SettingsFile};
use egui::{Context, Frame, Id, Margin, Modal, RichText, ScrollArea, Ui};

use crate::daemon_label::Presence;
use crate::theme::{self, BORDER, MUTED, accent};
use crate::widgets;

mod command;
mod connections;
mod job;
mod look;
mod network;
mod peers;
mod status;

pub(crate) use connections::Choices;
#[cfg(test)]
pub(crate) use connections::PICKER;

use command::tool;
pub(crate) use command::{answer, install_at_launch, update_command};
use job::{Failure, Job, Keys, Outcome, Service, Suite};
use network::{Network, Overrides};

const WIDTH: f32 = 760.0;
const HEIGHT: f32 = 600.0;
const WINDOW_MARGIN: f32 = 18.0;
const TABS: f32 = 30.0;
/// Height of the bar of buttons under each section.
const FOOTER: f32 = 50.0;
/// Width of a sheet over the window.
const SHEET: f32 = 440.0;

/// Whether the daemon can be run as a service of the login session.
const SERVICE: bool = cfg!(target_os = "macos");

/// What the window asks of the application.
#[derive(Clone)]
pub(crate) enum PaneAction {
    Close,
    /// Ask the daemon for the workspace again now.
    Reconnect,
    /// Attach the workspace to another local daemon.
    Switch(PathBuf),
    /// Establish an SSH connection before replacing the current workspace.
    ConnectSsh(crate::RemoteDaemon),
    /// Save a direct peer address through the selected daemon's local API.
    AddDirectPeer(String),
    /// Add a saved peer's address again, so that the daemon tries it anew.
    RetryPeer(String),
}

/// An action that leaves the daemon's settings: closing the window or
/// attaching to another daemon. Unsaved settings are kept or dropped first.
#[derive(Clone)]
enum Leave {
    Close,
    Act(PaneAction),
}

impl Leave {
    fn action(&self) -> Option<PaneAction> {
        Some(match self {
            Self::Close => PaneAction::Close,
            Self::Act(action) => action.clone(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Tab {
    Status,
    Peers,
    Network,
}

/// A sheet over the window.
enum Sheet {
    /// Confirm stopping the daemon. The flag also stops the service from
    /// starting it at login.
    Stop {
        at_login: bool,
    },
    /// Attach to the daemon of a state directory.
    Folder(connections::FolderSheet),
    Ssh(connections::SshSheet),
    /// Keep or drop unsaved settings before leaving.
    Unsaved(Leave),
}

/// The outcome of a sheet after a frame: the decision `decided` holds, a
/// cancel when the sheet was dismissed without one, or `None` while it stays
/// open.
fn settle<D>(decided: Option<Option<D>>, modal: &egui::ModalResponse<()>) -> Option<Option<D>> {
    decided.or_else(|| modal.should_close().then_some(None))
}

/// The daemon window.
pub(crate) struct DaemonPane {
    paths: Paths,
    /// The launcher's own state directory.
    home: PathBuf,
    /// The `airc` command, when one was found.
    tool: Option<PathBuf>,
    tab: Tab,
    peer_address: String,
    adding_peer: bool,
    peers: peers::Inventory,
    remote: Option<crate::RemoteDaemon>,
    sheet: Option<Sheet>,
    discovery: connections::Discovery,
    service: Option<Service>,
    /// Settings that the service's launch options replace.
    overrides: Overrides,
    /// `daemon.yaml` as last read or written.
    saved: Network,
    network: Network,
    /// Settings were saved while the daemon ran and it has not started
    /// since.
    restart_pending: bool,
    suite: Suite,
    keys: Keys,
    busy: Option<&'static str>,
    error: Option<Failure>,
    notice: Option<String>,
    send: Sender<Outcome>,
    outcomes: Receiver<Outcome>,
}

impl DaemonPane {
    pub fn new(
        ctx: &Context,
        paths: &Paths,
        home: &Path,
        remote: Option<&crate::RemoteDaemon>,
    ) -> Self {
        let (send, outcomes) = mpsc::channel();
        let loaded = if remote.is_some() {
            Ok(Daemon::default())
        } else {
            Daemon::load(paths)
        };
        let (saved, error) = match loaded {
            Ok(daemon) => (Network::of(&daemon), None),
            Err(error) => (
                Network::of(&Daemon::default()),
                Some(Failure::new(
                    "The settings could not be read",
                    &error.to_string(),
                )),
            ),
        };
        let mut pane = Self {
            paths: paths.clone(),
            home: home.to_owned(),
            tool: remote.is_none().then(tool).flatten(),
            tab: Tab::Status,
            peer_address: String::new(),
            adding_peer: false,
            peers: peers::Inventory::default(),
            remote: remote.cloned(),
            sheet: None,
            discovery: connections::Discovery::new(ctx),
            service: None,
            overrides: Overrides::default(),
            network: saved.clone(),
            saved,
            restart_pending: false,
            suite: Suite::Classic,
            keys: Keys::File,
            busy: None,
            error,
            notice: None,
            send,
            outcomes,
        };
        pane.submit(ctx, Job::Inspect);
        pane
    }

    pub fn connection_error(&mut self, reason: &str) {
        self.error = Some(Failure::new("Could not switch daemons", reason));
    }

    /// Whether local daemons are still being listed.
    #[cfg(test)]
    pub(crate) fn listing(&self) -> bool {
        self.discovery.listing()
    }

    /// Opens directly to the peer inventory for a compatibility notice.
    pub fn show_peers(&mut self) {
        self.tab = Tab::Peers;
        self.adding_peer = false;
    }

    /// The action of `leave`, or none while unsaved settings are asked
    /// about first.
    fn leave(&mut self, leave: Leave) -> Option<PaneAction> {
        if self.remote.is_none() && self.network != self.saved {
            self.tab = Tab::Network;
            self.sheet = Some(Sheet::Unsaved(leave));
            None
        } else {
            leave.action()
        }
    }

    pub fn show(
        &mut self,
        ctx: &Context,
        status: Option<&api::Status>,
        online: bool,
        choices: Choices<'_>,
    ) -> Option<PaneAction> {
        let mut action = self.collect().then_some(PaneAction::Reconnect);
        let status = status.filter(|_| online);
        if status.is_some() {
            self.peers.refresh(ctx, &choices.target);
        } else {
            self.peers = peers::Inventory::default();
        }
        let busy = self.busy.is_some();
        let size = (ctx.content_rect().size() - egui::Vec2::splat(2.0 * WINDOW_MARGIN))
            .min(egui::vec2(WIDTH, HEIGHT))
            .max(egui::Vec2::splat(1.0));
        let id = Id::unique("daemon-window");
        let modal = Modal::new(id)
            .area(Modal::default_area(id).default_size(size))
            .frame(
                Frame::popup(&ctx.global_style())
                    .inner_margin(Margin::same(0))
                    .corner_radius(14),
            );
        let mut leave = None;
        let result = modal.show(ctx, |ui| {
            // Size the content before allocating any scroll area. The previous tab's
            // measured height may still be in the Area state during a tab switch.
            ui.set_min_size(size);
            ui.set_max_size(size);
            ui.spacing_mut().item_spacing.y = 0.0;
            if let Some(chosen) = self.header(ui, status, &choices) {
                leave = Some(Leave::Act(chosen));
            }
            self.tabs(ui);
            let body = (ui.available_height() - FOOTER).max(1.0);
            let width = ui.available_width();
            ui.allocate_ui_with_layout(
                egui::vec2(width, body),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_height(body);
                    Frame::new()
                        .inner_margin(Margin::symmetric(20, 14))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ScrollArea::vertical()
                                .id_salt(("daemon-body", self.tab, self.adding_peer))
                                .max_height(ui.available_height())
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 10.0;
                                    if let Some(section) = self.body(ui, status, &choices) {
                                        action = Some(section);
                                    }
                                });
                        });
                },
            );
            if let Some(footer) = self.footer(ui, status, &choices) {
                match footer {
                    Leave::Act(next) => action = Some(next),
                    Leave::Close => leave = Some(Leave::Close),
                }
            }
        });
        if let Some(sheet) = self.sheets(ctx, status, &choices) {
            leave = Some(sheet);
        }
        let close = !busy
            && self.sheet.is_none()
            && result.is_top_modal
            && !result.any_popup_open
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if close || result.backdrop_response.clicked() && !busy && self.sheet.is_none() {
            leave = Some(Leave::Close);
        }
        if let Some(leave) = leave {
            action = self.leave(leave).or(action);
        }
        action
    }

    /// The daemon menu and the state of the daemon. Returns the daemon
    /// chosen in the menu.
    fn header(
        &mut self,
        ui: &mut Ui,
        status: Option<&api::Status>,
        choices: &Choices<'_>,
    ) -> Option<PaneAction> {
        Frame::new()
            .fill(theme::TOOLBAR)
            .corner_radius(egui::CornerRadius {
                nw: 14,
                ne: 14,
                sw: 0,
                se: 0,
            })
            .inner_margin(Margin {
                left: 18,
                right: 18,
                top: 12,
                bottom: 8,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let chosen = self.picker(ui, status, choices);
                    ui.add_space(6.0);
                    let state = self.state_line(status, choices);
                    ui.add(egui::Label::new(RichText::new(state).color(MUTED)).truncate());
                    chosen
                })
                .inner
            })
            .inner
    }

    /// The state of the daemon in a few words.
    fn state_line(&self, status: Option<&api::Status>, choices: &Choices<'_>) -> String {
        let presence = Presence::of(status.is_some(), self.remote.is_some(), choices.connecting);
        let Some(status) = status else {
            return if presence == Presence::Stopped && !self.paths.keys().is_file() {
                "No identity yet".to_owned()
            } else {
                presence.word().to_owned()
            };
        };
        if self.restart_required(Some(status)) {
            return "Running · restart required".to_owned();
        }
        format!("Running · {}", self.peer_count(status))
    }

    /// How many peers are connected, of how many saved when that is known.
    fn peer_count(&self, status: &api::Status) -> String {
        match self.peers.saved() {
            Some(saved) => format!(
                "{} of {saved} {} connected",
                status.connected,
                if saved == 1 { "peer" } else { "peers" }
            ),
            None => format!(
                "{} {} connected",
                status.connected,
                if status.connected == 1 {
                    "peer"
                } else {
                    "peers"
                }
            ),
        }
    }

    fn tabs(&mut self, ui: &mut Ui) {
        Frame::new()
            .fill(theme::TOOLBAR)
            .inner_margin(Margin {
                left: 18,
                right: 18,
                top: 2,
                bottom: 12,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let before = self.tab;
                crate::widgets::segments_sized(
                    ui,
                    TABS,
                    &mut self.tab,
                    &[
                        (Tab::Status, "Status", ""),
                        (Tab::Peers, "Peers", ""),
                        (Tab::Network, "Network", ""),
                    ],
                );
                if self.tab != before {
                    self.adding_peer = false;
                    if self.busy.is_none() {
                        self.notice = None;
                        self.error = None;
                    }
                }
            });
        let rect = ui.min_rect();
        ui.painter().hline(
            rect.x_range(),
            ui.cursor().top(),
            egui::Stroke::new(1.0_f32, BORDER),
        );
    }

    fn body(
        &mut self,
        ui: &mut Ui,
        status: Option<&api::Status>,
        choices: &Choices<'_>,
    ) -> Option<PaneAction> {
        if let Some(error) = &self.error {
            widgets::failure(ui, &error.title, &error.detail);
        } else if let Some(notice) = self.busy.or(self.notice.as_deref()) {
            ui.label(RichText::new(notice).color(accent()));
        }
        match self.tab {
            Tab::Status => self.status(ui, status),
            Tab::Peers => self.peer_connections(ui, status, choices),
            Tab::Network => {
                self.network(ui, status);
                None
            }
        }
    }

    /// The bar of buttons under the section.
    fn footer(
        &mut self,
        ui: &mut Ui,
        status: Option<&api::Status>,
        choices: &Choices<'_>,
    ) -> Option<Leave> {
        let rect = ui.available_rect_before_wrap();
        ui.painter().hline(
            rect.x_range(),
            rect.top(),
            egui::Stroke::new(1.0_f32, BORDER),
        );
        Frame::new()
            .inner_margin(Margin::symmetric(18, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| match self.tab {
                    Tab::Network => self.network_footer(ui, status),
                    Tab::Peers if self.adding_peer => {
                        self.pairing_footer(ui, status, choices).map(Leave::Act)
                    }
                    _ => widgets::done(ui, self.busy.is_some()).then_some(Leave::Close),
                })
                .inner
            })
            .inner
    }

    /// The sheet over the window, if any. Returns what leaves the window.
    fn sheets(
        &mut self,
        ctx: &Context,
        status: Option<&api::Status>,
        choices: &Choices<'_>,
    ) -> Option<Leave> {
        let sheet = self.sheet.take()?;
        let (next, leave) = match sheet {
            Sheet::Stop { at_login } => self.stop_sheet(ctx, status, at_login),
            Sheet::Folder(form) => self.folder_sheet(ctx, form),
            Sheet::Ssh(form) => self.ssh_sheet(ctx, form, choices),
            Sheet::Unsaved(leave) => match self.unsaved(ctx, &leave, status) {
                None => (Some(Sheet::Unsaved(leave)), None),
                Some(None) => (None, None),
                Some(Some(PaneAction::Close)) => (None, Some(Leave::Close)),
                Some(Some(action)) => (None, Some(Leave::Act(action))),
            },
        };
        if self.sheet.is_none() {
            self.sheet = next;
        }
        leave
    }
}
