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
        let retry = self.peer_inventory(ui, status, editable);
        ui.label(caption(
            "Peers stay saved while offline. Sync resumes when both daemons are reachable.",
        ));
        retry
    }

    /// The list of peers. Returns a peer to try again.
    fn peer_inventory(
        &self,
        ui: &mut Ui,
        status: Option<&api::Status>,
        editable: bool,
    ) -> Option<PaneAction> {
        let Some(status) = status else {
            ui.label(caption("Start or reach the daemon to see its peers."));
            return None;
        };
        let Some(Ok(rows)) = &self.peers.result else {
            if let Some(Err(error)) = &self.peers.result {
                ui.label(caption("Could not read the peer list."))
                    .on_hover_text(literal(error, false));
            } else {
                ui.label(caption("Loading peers…"));
            }
            return None;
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
                    state: None,
                    added_ms: None,
                    connected_ms: None,
                    failing_since_ms: None,
                    failure: None,
                }),
            }
        }
        if peers.is_empty() {
            look::card(ui, |ui| {
                ui.label(caption(
                    "No peers yet. Add the pairing address of another daemon to start syncing.",
                ));
            });
            return None;
        }
        // Update warnings first, then what needs attention, then the rest.
        peers.sort_by(|left, right| {
            left.version_notices
                .is_empty()
                .cmp(&right.version_notices.is_empty())
                .then_with(|| order(left).cmp(&order(right)))
                .then_with(|| left.peer.cmp(&right.peer))
        });
        let now = now_ms();
        look::card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let mut retry = None;
            for (index, peer) in peers.iter().enumerate() {
                if index > 0 {
                    ui.separator();
                }
                if let Some(addr) = peer_row(ui, peer, now, editable) {
                    retry = Some(PaneAction::RetryPeer(addr));
                }
            }
            retry
        })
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

    /// Shows whether the daemon took a saved peer's address again.
    pub(crate) fn peer_retried(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.peers.next = None;
                self.error = None;
                self.notice = Some("Trying the peer again.".into());
            }
            Err(error) => {
                self.notice = None;
                self.error = Some(Failure::new("Could not retry the peer", &error));
            }
        }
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

/// How a peer stands, as the list shows it: the state a daemon reports,
/// or for one that reports none, whether it is connected.
fn state(peer: &api::Peer) -> api::PeerState {
    peer.state.unwrap_or(if peer.connected {
        api::PeerState::Connected
    } else {
        api::PeerState::Offline
    })
}

/// The place of a peer's state in the list: what needs attention first.
fn order(peer: &api::Peer) -> u8 {
    match state(peer) {
        api::PeerState::Unreachable => 0,
        api::PeerState::Waiting => 1,
        api::PeerState::Connected => 2,
        api::PeerState::Offline => 3,
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

/// How long ago `ms` was, in the largest whole unit.
fn ago(ms: u64, now: u64) -> String {
    let minutes = now.saturating_sub(ms) / 60_000;
    let (count, unit) = match minutes {
        0 => return "just now".to_owned(),
        1..60 => (minutes, "min"),
        60..1440 => (minutes / 60, "hour"),
        _ => (minutes / 1440, "day"),
    };
    let plural = if count == 1 || unit == "min" { "" } else { "s" };
    format!("{count} {unit}{plural} ago")
}

/// How long attempts have failed, in whole minutes.
fn failing_for(since: u64, now: u64) -> String {
    let minutes = (now.saturating_sub(since) / 60_000).max(1);
    if minutes < 60 {
        format!("{minutes} min")
    } else if minutes < 1440 {
        let hours = minutes / 60;
        format!("{hours} hour{}", if hours == 1 { "" } else { "s" })
    } else {
        let days = minutes / 1440;
        format!("{days} day{}", if days == 1 { "" } else { "s" })
    }
}

/// What the row says under a peer's ID about its state.
fn state_line(peer: &api::Peer, now: u64) -> String {
    match state(peer) {
        api::PeerState::Connected => match peer
            .addr
            .as_deref()
            .and_then(text::parse_peer_addr)
            .and_then(|addr| addr.direct.first().copied())
        {
            Some(route) => format!("Connected · saved direct address {route}"),
            None => "Connected".to_owned(),
        },
        api::PeerState::Waiting => match peer.added_ms {
            Some(added) => format!(
                "Added {} · waiting for the first connection",
                ago(added, now)
            ),
            None => "Waiting for the first connection".to_owned(),
        },
        api::PeerState::Unreachable => match peer.failing_since_ms {
            Some(since) => format!(
                "No relay or direct route answered for {}",
                failing_for(since, now)
            ),
            None => "No relay or direct route answers".to_owned(),
        },
        api::PeerState::Offline => match peer.connected_ms {
            Some(seen) => format!("Last connected {}", ago(seen, now)),
            None => "Not connected".to_owned(),
        },
    }
}

/// A peer of the list. Returns its address when Retry was clicked.
fn peer_row(ui: &mut Ui, peer: &api::Peer, now: u64, editable: bool) -> Option<String> {
    let state = state(peer);
    let mut retry = None;
    ui.horizontal(|ui| {
        let (health, word) = match state {
            api::PeerState::Connected => (Health::Good, "Connected"),
            api::PeerState::Waiting => (Health::Waiting, "Waiting"),
            api::PeerState::Unreachable => (Health::Failed, "Unreachable"),
            api::PeerState::Offline => (Health::Off, "Offline"),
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
            look::tag(ui, word, health);
            if state == api::PeerState::Unreachable
                && let Some(addr) = &peer.addr
                && ui
                    .add_enabled(editable, egui::Button::new("Retry"))
                    .on_hover_text("Try this peer's saved address again now.")
                    .clicked()
            {
                retry = Some(addr.clone());
            }
        });
    });
    ui.horizontal(|ui| {
        ui.add_space(17.0);
        let line = ui.label(caption(state_line(peer, now)));
        if let Some(failure) = peer
            .failure
            .as_deref()
            .filter(|_| state != api::PeerState::Connected)
        {
            line.on_hover_text(literal(failure, true));
        }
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
    retry
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(state: api::PeerState) -> api::Peer {
        api::Peer {
            peer: "ab".into(),
            addr: None,
            connected: state == api::PeerState::Connected,
            key_exchange: None,
            release: None,
            observed_sync: None,
            version_notices: Vec::new(),
            state: Some(state),
            added_ms: None,
            connected_ms: None,
            failing_since_ms: None,
            failure: None,
        }
    }

    #[test]
    fn each_state_says_since_when_in_words() {
        let now = 10 * 86_400_000;
        let waiting = api::Peer {
            added_ms: Some(now - 2 * 60_000),
            ..peer(api::PeerState::Waiting)
        };
        assert_eq!(
            state_line(&waiting, now),
            "Added 2 min ago · waiting for the first connection"
        );
        let unreachable = api::Peer {
            failing_since_ms: Some(now - 6 * 60_000),
            ..peer(api::PeerState::Unreachable)
        };
        assert_eq!(
            state_line(&unreachable, now),
            "No relay or direct route answered for 6 min"
        );
        let offline = api::Peer {
            connected_ms: Some(now - 3 * 86_400_000),
            ..peer(api::PeerState::Offline)
        };
        assert_eq!(state_line(&offline, now), "Last connected 3 days ago");
        assert_eq!(ago(now - 3_600_000, now), "1 hour ago");
        assert_eq!(ago(now, now), "just now");

        // A daemon that reports no state is read by its connection alone.
        let older = api::Peer {
            state: None,
            ..peer(api::PeerState::Offline)
        };
        assert_eq!(state(&older), api::PeerState::Offline);
        assert!(order(&unreachable) < order(&waiting) && order(&waiting) < order(&offline));
    }
}
