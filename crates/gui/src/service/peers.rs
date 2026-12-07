//! Live peer connections and address exchange for pairing.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use airc_daemon::{api, settings::Daemon, text};
use airc_net::iroh::PeerAddr;
use egui::{Context, Frame, Id, Margin, RichText, ScrollArea, TextEdit, Ui};
use serde::Deserialize;

use crate::daemon::Endpoint;
use crate::icons::Icon;
use crate::profile::label;
use crate::theme::{self, caption, literal};

use super::{Choices, DaemonPane, Failure, Network, PaneAction, RelayChoice};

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
    fn refresh(&mut self, ctx: &Context, endpoint: &Endpoint) {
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
}

fn direct_address(token: &str) -> Option<PeerAddr> {
    let mut address = text::parse_peer_addr(token.trim())?;
    if address.direct.is_empty() {
        return None;
    }
    address.relays.clear();
    Some(address)
}

impl DaemonPane {
    pub(super) fn peer_connections(
        &mut self,
        ui: &mut Ui,
        status: Option<&api::Status>,
        choices: &Choices<'_>,
    ) -> Option<PaneAction> {
        let editable = !choices.pending_write && !choices.connecting && self.busy.is_none();
        if self.pairing_peer {
            if ui
                .add_enabled(editable, egui::Button::new("Back to peers"))
                .clicked()
            {
                self.pairing_peer = false;
                self.notice = None;
                self.error = None;
                return None;
            }
            return ui
                .add_enabled_ui(editable, |ui| self.direct_pairing(ui, status))
                .inner;
        }
        if status.is_some() {
            self.peers.refresh(ui.ctx(), &choices.endpoint);
        } else {
            self.peers = Inventory::default();
        }
        ui.horizontal(|ui| {
            label(ui, "Peer connections");
            if let Some(Ok(list)) = &self.peers.result {
                let count = list.peers.iter().filter(|peer| peer.connected).count();
                ui.label(caption(format!("{count} connected")));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(editable && status.is_some(), theme::primary("Add peer…"))
                    .clicked()
                {
                    self.pairing_peer = true;
                    self.notice = None;
                    self.error = None;
                }
            });
        });
        if status.is_some_and(|status| status.release.is_none()) {
            ui.label(caption(
                "Update the selected daemon for build and protocol reporting.",
            ));
        }
        ScrollArea::vertical()
            .id_salt("peer-connections")
            .max_height(ui.available_height())
            .auto_shrink([false, true])
            .show(ui, |ui| self.peer_inventory(ui, status));
        None
    }

    fn peer_inventory(&self, ui: &mut Ui, status: Option<&api::Status>) {
        let Some(status) = status else {
            ui.label(caption("Connect to a daemon to see its peers."));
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
            ui.label(caption("No peers yet."));
            return;
        }
        peers.sort_by(|left, right| {
            left.version_notices
                .is_empty()
                .cmp(&right.version_notices.is_empty())
                .then_with(|| right.connected.cmp(&left.connected))
                .then_with(|| left.peer.cmp(&right.peer))
        });
        Frame::new()
            .fill(theme::TOOLBAR)
            .stroke(egui::Stroke::new(1.0, theme::BORDER))
            .corner_radius(8)
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                for (index, peer) in peers.iter().enumerate() {
                    if index > 0 {
                        ui.separator();
                    }
                    peer_row(ui, peer);
                }
            });
    }

    fn direct_pairing(&mut self, ui: &mut Ui, status: Option<&api::Status>) -> Option<PaneAction> {
        label(ui, "Pair over LAN or VPN");
        ui.label(caption(
            "On either daemon, add the other’s address to start syncing.",
        ));
        Frame::new()
            .fill(theme::TOOLBAR)
            .stroke(egui::Stroke::new(1.0, theme::BORDER))
            .corner_radius(8)
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                ui.columns(2, |columns| {
                    self.share_address(&mut columns[0], status);
                    self.add_peer(&mut columns[1], status)
                })
            })
            .inner
    }

    fn share_address(&mut self, ui: &mut Ui, status: Option<&api::Status>) {
        label(ui, "This daemon’s address");
        let own = status.and_then(|status| direct_address(&status.addr));
        ui.horizontal(|ui| {
            if ui
                .add_enabled(own.is_some(), egui::Button::new("Copy address"))
                .on_disabled_hover_text("This daemon has not published a direct address.")
                .clicked()
                && let Some(address) = own
            {
                ui.ctx().copy_text(text::peer_addr(&address));
                self.notice = Some("Direct address copied.".into());
                self.error = None;
            }
        });
    }

    fn add_peer(&mut self, ui: &mut Ui, status: Option<&api::Status>) -> Option<PaneAction> {
        ui.add_enabled_ui(status.is_some(), |ui| {
            let address_label = ui.label(RichText::new("Other daemon’s address").strong());
            ui.horizontal(|ui| {
                let field = ui
                    .add(
                        TextEdit::singleline(&mut self.peer_address)
                            .id(Id::unique("direct-peer-address"))
                            .hint_text("Paste peer address")
                            .desired_width((ui.available_width() - 100.0).max(72.0)),
                    )
                    .labelled_by(address_label.id);
                let has_address = !self.peer_address.trim().is_empty();
                let add = if has_address {
                    theme::primary("Add peer")
                } else {
                    egui::Button::new("Add peer")
                };
                let add = ui.add_enabled(has_address, add);
                let enter =
                    field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                if add.clicked() || add.enabled() && enter {
                    return self.peer_request(status);
                }
                None
            })
            .inner
        })
        .inner
    }

    pub(super) fn relay_policy(&mut self, ui: &mut Ui) {
        if self.remote.is_some() {
            ui.label(caption("Change relay settings on the remote host."));
            return;
        }
        let direct_only = self.saved.relays == RelayChoice::None;
        let mode = if direct_only {
            "Direct only"
        } else if self.saved.direct {
            "Direct paths and relays"
        } else {
            "Relays only"
        };
        ui.horizontal(|ui| {
            ui.label(caption("Saved mode"));
            ui.label(RichText::new(mode).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !direct_only && ui.button("Save direct-only mode").clicked() {
                    self.save_direct_only();
                }
            });
        });
    }

    fn save_direct_only(&mut self) {
        match Daemon::save_direct_only(&self.paths) {
            Ok(daemon) => {
                let saved = Network::of(&daemon);
                if self.network.discover_lan == self.saved.discover_lan {
                    self.network.discover_lan = saved.discover_lan;
                }
                if self.network.share_known_peers == self.saved.share_known_peers {
                    self.network.share_known_peers = saved.share_known_peers;
                }
                if self.network.dns_discovery == self.saved.dns_discovery {
                    self.network.dns_discovery.clone_from(&saved.dns_discovery);
                }
                self.network.relays = saved.relays;
                self.network.custom.clear();
                self.network.direct = saved.direct;
                self.saved = saved;
                self.error = None;
                self.notice =
                    Some("Direct-only mode saved. Restart the daemon to apply it.".into());
            }
            Err(error) => {
                self.notice = None;
                self.error = Some(Failure::new(
                    "Could not save direct-only mode",
                    &error.to_string(),
                ));
            }
        }
    }

    fn peer_request(&mut self, status: Option<&api::Status>) -> Option<PaneAction> {
        let Some(address) = direct_address(&self.peer_address) else {
            self.peer_added(Err(
                "Paste a peer address that includes a direct route.".into()
            ));
            return None;
        };
        if status.is_some_and(|status| text::peer(&address.peer) == status.endpoint) {
            self.peer_added(Err("Paste the other daemon's address.".into()));
            return None;
        }
        self.error = None;
        self.notice = None;
        Some(PaneAction::AddDirectPeer(text::peer_addr(&address)))
    }

    /// Shows whether the connected daemon saved the peer address.
    pub(crate) fn peer_added(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.peers.next = None;
                self.peer_address.clear();
                self.pairing_peer = false;
                self.error = None;
                self.notice = Some("Direct peer added.".into());
            }
            Err(error) => {
                self.notice = None;
                self.error = Some(Failure::new("Could not add direct peer", &error));
            }
        }
    }
}

fn peer_row(ui: &mut Ui, peer: &api::Peer) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(theme::short(&peer.peer)).strong().monospace())
            .on_hover_text(literal(&peer.peer, false));
        if Icon::Copy
            .button(
                ui,
                Id::unique(("copy-peer", &peer.peer)),
                "Copy endpoint ID",
                true,
                false,
            )
            .clicked()
        {
            ui.ctx().copy_text(peer.peer.clone());
        }
        if let Some(addr) = peer.addr.as_deref().and_then(text::parse_peer_addr)
            && let Some(route) = addr.direct.first()
        {
            ui.label(caption(route.to_string()))
                .on_hover_text("Saved direct address");
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (state, color) = if peer.connected {
                ("Connected", theme::ACCENT)
            } else {
                ("Offline", theme::MUTED)
            };
            ui.label(RichText::new(state).small().color(color));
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
    ui.label(caption(version));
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
        ui.label(RichText::new(action).strong().color(theme::WARNING));
        ui.label(caption(format!(
            "{layer} {} on peer · {} supported here",
            notice.version, notice.supported
        )));
    }
}
