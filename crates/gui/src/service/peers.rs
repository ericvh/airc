//! The Peers section: the selected daemon's saved and connected peers, and
//! the exchange of pairing addresses.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use airc_daemon::{api, text};
use airc_net::iroh::PeerAddr;
use egui::{Context, Id, RichText, TextEdit, Ui};
use serde::Deserialize;

use crate::daemon::Endpoint;
use crate::icons::Icon;
use crate::theme::{self, ERROR, MUTED, TEXT, caption, literal};

use super::look::{self, Health};
use super::{Choices, DaemonPane, Failure, PaneAction};

const REFRESH: Duration = Duration::from_secs(2);

#[derive(Deserialize)]
struct PeerList {
    peers: Vec<api::Peer>,
}

#[derive(Default)]
pub(super) struct Inventory {
    waiting: Option<Receiver<Result<PeerList, String>>>,
    result: Option<Result<PeerList, String>>,
    next: Option<Instant>,
}

impl Inventory {
    pub(super) fn refresh(&mut self, ctx: &Context, endpoint: &Endpoint) {
        if let Some(waiting) = &self.waiting {
            match waiting.try_recv() {
                Ok(result) => self.result = Some(result),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.result = Some(Err("The peer query ended early.".into()));
                }
            }
            self.waiting = None;
        }
        let now = Instant::now();
        if let Some(next) = self.next
            && next > now
        {
            ctx.request_repaint_after(next - now);
            return;
        }
        let (sender, receiver) = mpsc::channel();
        let endpoint = endpoint.clone();
        let ctx = ctx.clone();
        self.waiting = Some(receiver);
        self.next = Some(now + REFRESH);
        std::thread::spawn(move || {
            let result = endpoint
                .connect(REFRESH)
                .and_then(|mut client| client.call_as(&api::Request::PeerList))
                .map_err(|error| error.to_string());
            let _ = sender.send(result);
            ctx.request_repaint();
        });
    }

    /// How many peers the daemon keeps, once it has said.
    pub(super) fn saved(&self) -> Option<usize> {
        match &self.result {
            Some(Ok(list)) => Some(list.peers.len()),
            _ => None,
        }
    }
}

/// A pairing address reduced to its direct routes, or why it is none.
fn direct_address(token: &str) -> Result<PeerAddr, &'static str> {
    let mut address = text::parse_peer_addr(token.trim())
        .ok_or("This is not a pairing address. Copy the address from Peers on the other daemon.")?;
    if address.direct.is_empty() {
        return Err(
            "This pairing address has no direct route. Copy it again from a daemon that \
             listens on LAN or VPN.",
        );
    }
    address.relays.clear();
    Ok(address)
}

impl DaemonPane {
    pub(super) fn peer_connections(
        &mut self,
        ui: &mut Ui,
        status: Option<&api::Status>,
        choices: &Choices<'_>,
    ) -> Option<PaneAction> {
        let editable = !choices.pending_write && !choices.connecting && self.busy.is_none();
        if self.adding_peer {
            ui.add_enabled_ui(editable, |ui| self.pairing(ui, status));
            return None;
        }
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(editable && status.is_some(), theme::primary("Add peer…"))
                    .clicked()
                {
                    self.adding_peer = true;
                    self.notice = None;
                    self.error = None;
                }
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    look::heading(ui, "Peers");
                    if let Some(Ok(list)) = &self.peers.result {
                        let connected = list.peers.iter().filter(|peer| peer.connected).count();
                        ui.label(caption(format!(
                            "{} saved · {connected} connected",
                            list.peers.len()
                        )));
                    }
                });
            });
        });
        self.peer_inventory(ui, status);
        ui.label(caption(
            "Peers stay saved while offline. Sync resumes when both daemons are reachable.",
        ));
        None
    }

    fn peer_inventory(&self, ui: &mut Ui, status: Option<&api::Status>) {
        let Some(status) = status else {
            ui.label(caption("Start or reach the daemon to see its peers."));
            return;
        };
        let Some(Ok(rows)) = &self.peers.result else {
            if let Some(Err(error)) = &self.peers.result {
                ui.label(caption("Could not read the peer list."))
                    .on_hover_text(literal(error, false));
            } else {
                ui.label(caption("Loading peers…"));
            }
            return;
        };
        // Older daemons publish update warnings only in status.
        let mut peers = rows.peers.clone();
        for notice in &status.version_notices {
            match peers.iter_mut().find(|peer| peer.peer == notice.peer) {
                Some(peer) => {
                    if !peer
                        .version_notices
                        .iter()
                        .any(|entry| entry.layer == notice.layer)
                    {
                        peer.version_notices.push(notice.clone());
                    }
                }
                None => peers.push(api::Peer {
                    peer: notice.peer.clone(),
                    addr: None,
                    connected: false,
                    key_exchange: None,
                    release: None,
                    observed_sync: (notice.layer == api::VersionLayer::Sync)
                        .then_some(notice.version),
                    version_notices: vec![notice.clone()],
                }),
            }
        }
        if peers.is_empty() {
            look::card(ui, |ui| {
                ui.label(caption(
                    "No peers yet. Add the pairing address of another daemon to start syncing.",
                ));
            });
            return;
        }
        peers.sort_by(|left, right| {
            left.version_notices
                .is_empty()
                .cmp(&right.version_notices.is_empty())
                .then_with(|| right.connected.cmp(&left.connected))
                .then_with(|| left.peer.cmp(&right.peer))
        });
        look::card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for (index, peer) in peers.iter().enumerate() {
                if index > 0 {
                    ui.separator();
                }
                peer_row(ui, peer);
            }
        });
    }

    fn pairing(&mut self, ui: &mut Ui, status: Option<&api::Status>) {
        if ui.link("‹ Peers").clicked() {
            self.close_pairing();
            return;
        }
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            look::heading(ui, "Pair over LAN or VPN");
            ui.label(caption(
                "Add the other daemon's pairing address on either daemon. Sync starts after \
                 the first connection.",
            ));
        });
        let own = status.and_then(|status| direct_address(&status.addr).ok());
        let problem = self.pairing_problem(status);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.columns(2, |columns| {
                look::card(&mut columns[0], |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    ui.label(
                        RichText::new("This daemon's pairing address")
                            .small()
                            .color(MUTED),
                    );
                    match &own {
                        Some(address) => {
                            let token = text::peer_addr(address);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(literal(&token, false))
                                        .monospace()
                                        .color(TEXT),
                                )
                                .truncate(),
                            )
                            .on_hover_text(literal(&token, false));
                        }
                        None => {
                            ui.label(caption("This daemon has not published a direct address."));
                        }
                    }
                    if ui
                        .add_enabled(own.is_some(), egui::Button::new("Copy address"))
                        .clicked()
                        && let Some(address) = &own
                    {
                        ui.ctx().copy_text(text::peer_addr(address));
                        self.notice = Some("Pairing address copied.".into());
                        self.error = None;
                    }
                });
                look::card(&mut columns[1], |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    let label = ui.label(
                        RichText::new("Other daemon's pairing address")
                            .small()
                            .color(MUTED),
                    );
                    ui.add(
                        TextEdit::singleline(&mut self.peer_address)
                            .id(Id::unique("direct-peer-address"))
                            .font(egui::TextStyle::Monospace)
                            .hint_text("Paste pairing address")
                            .desired_width(f32::INFINITY),
                    )
                    .labelled_by(label.id);
                    if let Some(problem) = problem {
                        ui.label(RichText::new(problem).small().color(ERROR));
                    }
                });
            });
        });
    }

    /// Why the pasted address cannot be added, once something is pasted.
    fn pairing_problem(&self, status: Option<&api::Status>) -> Option<&'static str> {
        if self.peer_address.trim().is_empty() {
            return None;
        }
        match direct_address(&self.peer_address) {
            Err(problem) => Some(problem),
            Ok(address)
                if status.is_some_and(|status| text::peer(&address.peer) == status.endpoint) =>
            {
                Some("This is this daemon's own address. Paste the other daemon's.")
            }
            Ok(_) => None,
        }
    }

    fn close_pairing(&mut self) {
        self.adding_peer = false;
        self.peer_address.clear();
        self.notice = None;
        self.error = None;
    }

    /// The buttons under the pairing form.
    pub(super) fn pairing_footer(
        &mut self,
        ui: &mut Ui,
        status: Option<&api::Status>,
        choices: &Choices<'_>,
    ) -> Option<PaneAction> {
        let editable = !choices.pending_write && !choices.connecting && self.busy.is_none();
        let ready = status.is_some()
            && !self.peer_address.trim().is_empty()
            && self.pairing_problem(status).is_none();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let add = if ready {
                theme::primary("Add peer")
            } else {
                egui::Button::new("Add peer")
            };
            let add = ui.add_enabled(editable && ready, add).clicked();
            let enter = ready
                && editable
                && ui.memory(|memory| memory.has_focus(Id::unique("direct-peer-address")))
                && ui.input(|input| input.key_pressed(egui::Key::Enter));
            if ui
                .add_enabled(editable, egui::Button::new("Cancel"))
                .clicked()
            {
                self.close_pairing();
                return None;
            }
            if choices.pending_write {
                ui.spinner();
            }
            (add || enter)
                .then(|| direct_address(&self.peer_address).ok())
                .flatten()
                .map(|address| {
                    self.error = None;
                    self.notice = None;
                    PaneAction::AddDirectPeer(text::peer_addr(&address))
                })
        })
        .inner
    }

    /// Shows whether the connected daemon saved the peer address.
    pub(crate) fn peer_added(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.peers.next = None;
                self.close_pairing();
                self.notice = Some("Peer added. Sync starts after the first connection.".into());
            }
            Err(error) => {
                self.notice = None;
                self.error = Some(Failure::new("Could not add the peer", &error));
            }
        }
    }
}

fn peer_row(ui: &mut Ui, peer: &api::Peer) {
    ui.horizontal(|ui| {
        let health = if peer.connected {
            Health::Good
        } else {
            Health::Off
        };
        look::dot(ui, health);
        ui.add_space(4.0);
        ui.label(
            RichText::new(theme::short(&peer.peer))
                .monospace()
                .color(TEXT),
        )
        .on_hover_text(literal(&peer.peer, false));
        if Icon::Copy
            .button(
                ui,
                Id::unique(("copy-peer", &peer.peer)),
                "Copy daemon ID",
                true,
                false,
            )
            .clicked()
        {
            ui.ctx().copy_text(peer.peer.clone());
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if peer.connected {
                look::tag(ui, "Connected", Health::Good);
            } else {
                look::tag(ui, "Offline", Health::Off);
            }
            if let Some(addr) = peer.addr.as_deref().and_then(text::parse_peer_addr)
                && let Some(route) = addr.direct.first()
            {
                ui.label(caption(route.to_string()))
                    .on_hover_text("Saved direct address");
            }
        });
    });
    let version = match &peer.release {
        Some(release) => format!(
            "AiRC {}  ·  Sync {}  ·  Max envelope {}",
            literal(&release.version, false),
            release.sync,
            release.envelope
        ),
        None => peer.observed_sync.map_or_else(
            || "AiRC release not reported".into(),
            |sync| format!("Sync {sync} observed  ·  AiRC release not reported"),
        ),
    };
    ui.horizontal(|ui| {
        ui.add_space(17.0);
        ui.label(caption(version));
    });
    for notice in &peer.version_notices {
        let action = if notice.version > notice.supported {
            "Update this daemon"
        } else {
            "Peer needs an update"
        };
        let layer = match notice.layer {
            api::VersionLayer::Sync => "Sync",
            api::VersionLayer::Envelope => "Envelope",
        };
        ui.horizontal(|ui| {
            ui.add_space(17.0);
            ui.label(RichText::new(action).strong().color(theme::WARNING));
            ui.label(caption(format!(
                "{layer} {} on peer · {} supported here",
                notice.version, notice.supported
            )));
        });
    }
}
