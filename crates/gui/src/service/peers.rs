//! The Peers pane: the selected daemon's saved and connected peers, and
//! the exchange of pairing addresses.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use airc_api::text::{ago, now_ms, span};
use airc_api::{api, text};
use airc_net::PeerAddr;
use egui::{Context, Id, RichText, TextEdit, Ui};
use serde::Deserialize;

use crate::icons::Icon;
use crate::theme::{self, ERROR, MUTED, TEXT, caption, literal};
use airc_api::connection::Target;

use super::{Choices, DaemonPane, Failure, PaneAction};
use crate::settings_window::rows::{group, rule};
use crate::widgets::{self, Health};

const REFRESH: Duration = Duration::from_secs(2);

struct PeerList {
    peers: Vec<api::Peer>,
    mailboxes: Vec<api::MailboxRegistration>,
}

#[derive(Default)]
pub(super) struct Inventory {
    waiting: Option<Receiver<Result<PeerList, String>>>,
    result: Option<Result<PeerList, String>>,
    next: Option<Instant>,
}

impl Inventory {
    pub(super) fn refresh(&mut self, ctx: &Context, daemon: &Target) {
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
        let daemon = daemon.clone();
        let ctx = ctx.clone();
        self.waiting = Some(receiver);
        self.next = Some(now + REFRESH);
        std::thread::spawn(move || {
            let result = daemon
                .connect(REFRESH)
                .and_then(|mut client| {
                    #[derive(Deserialize)]
                    struct Peers {
                        peers: Vec<api::Peer>,
                    }
                    let peers: Peers = client.call_as(&api::Request::PeerList)?;
                    let mailboxes = client
                        .call_as::<api::MailboxRegistrations>(&api::Request::MailboxList)
                        .map_or_else(|_| Vec::new(), |list| list.registrations);
                    Ok(PeerList {
                        peers: peers.peers,
                        mailboxes,
                    })
                })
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
                    .add_enabled(editable && status.is_some(), egui::Button::new("Add peer…"))
                    .clicked()
                {
                    self.adding_peer = true;
                    self.notice = None;
                    self.error = None;
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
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

    /// The Mailboxes pane: the mailboxes registered in the daemon's
    /// channels, and the setup of another.
    pub(super) fn mailboxes(
        &mut self,
        ui: &mut Ui,
        status: Option<&api::Status>,
        choices: &Choices<'_>,
    ) -> Option<PaneAction> {
        let editable = !choices.pending_write && !choices.connecting && self.busy.is_none();
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if cfg!(unix)
                    && ui
                        .add_enabled(
                            editable && status.is_some(),
                            egui::Button::new("Set up mailbox…"),
                        )
                        .clicked()
                {
                    self.sheet = Some(super::Sheet::Mailbox(super::mailbox::MailboxSheet::new(
                        ui.ctx(),
                        choices.target.clone(),
                    )));
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    if let Some(Ok(list)) = &self.peers.result {
                        let connected = list
                            .mailboxes
                            .iter()
                            .filter(|mailbox| mailbox.connected)
                            .count();
                        ui.label(caption(format!(
                            "{} registered · {connected} connected",
                            list.mailboxes.len()
                        )));
                    }
                });
            });
        });
        let action = self.mailbox_inventory(ui, status, editable);
        ui.label(caption(
            "A mailbox keeps the channel's encrypted envelopes for members who are offline. \
             It holds no keys and cannot read them.",
        ));
        action
    }

    pub(super) fn refresh_mailboxes(&mut self) {
        self.peers.next = None;
    }

    fn mailbox_inventory(
        &self,
        ui: &mut Ui,
        status: Option<&api::Status>,
        editable: bool,
    ) -> Option<PaneAction> {
        if status.is_none() {
            ui.label(caption("Start or reach the daemon to see its mailboxes."));
            return None;
        }
        let Some(Ok(list)) = &self.peers.result else {
            if let Some(Err(error)) = &self.peers.result {
                ui.label(caption("Could not read the mailbox list."))
                    .on_hover_text(literal(error, false));
            } else {
                ui.label(caption("Loading mailboxes…"));
            }
            return None;
        };
        if list.mailboxes.is_empty() {
            group(ui, |ui| {
                ui.label(caption(
                    "No mailboxes yet. Set one up to keep a channel reachable while its members are offline.",
                ));
            });
            return None;
        }
        let now = now_ms();
        group(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let mut action = None;
            for (index, mailbox) in list.mailboxes.iter().enumerate() {
                if index > 0 {
                    rule(ui);
                }
                if let Some(chosen) = mailbox_row(ui, mailbox, now, editable) {
                    action = Some(chosen);
                }
            }
            action
        })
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
                    peer_auth: None,
                    peer_auth_key: None,
                    release: None,
                    observed_sync: (notice.layer == api::VersionLayer::Sync)
                        .then_some(notice.version),
                    version_notices: vec![notice.clone()],
                    state: None,
                    added_ms: None,
                    connected_ms: None,
                    failing_since_ms: None,
                    failure: None,
                    name: None,
                }),
            }
        }
        if peers.is_empty() {
            group(ui, |ui| {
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
        group(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let mut retry = None;
            for (index, peer) in peers.iter().enumerate() {
                if index > 0 {
                    rule(ui);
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
            widgets::heading(ui, "Pair over LAN or VPN");
            ui.label(caption(
                "Add the other daemon's pairing address on either daemon. Sync starts after \
                 the first connection.",
            ));
        });
        let own = status.and_then(|status| direct_address(&status.addr).ok());
        let problem = self.pairing_problem(status);
        group(ui, |ui| {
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
        group(ui, |ui| {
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

    /// The buttons under the pairing form, from the right.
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

/// How long attempts have failed since `since`, at least a minute.
fn failing_for(since: u64, now: u64) -> String {
    span((now.saturating_sub(since) / 60_000).max(1))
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

/// The name shown beside a peer's daemon ID, escaped: a card name as it
/// is, an advertised name or one from a token marked unverified, in the
/// words the participant pane uses for a self-declared kind.
pub(crate) fn name_label(name: &api::PeerName) -> String {
    match name.name_source {
        api::NameSource::Card => literal(&name.name, false),
        api::NameSource::Advertised => crate::people::unverified(&name.name, "advertised"),
        api::NameSource::Token => crate::people::unverified(&name.name, "from a token"),
    }
}

/// Whose claim a peer's name is.
fn name_hover(name: &api::PeerName) -> String {
    let identity = literal(&name.identity, false);
    match name.name_source {
        api::NameSource::Card => {
            format!("The display name of {identity}'s card in a channel you share")
        }
        api::NameSource::Advertised => {
            format!("Advertised by the daemon; claimed by {identity}; not verified")
        }
        api::NameSource::Token => {
            format!("Carried in a token; claimed by {identity}; not verified")
        }
    }
}

/// A peer of the list. Returns its address when Retry was clicked.
/// How a mailbox stands, as its row shows it.
fn mailbox_state(mailbox: &api::MailboxRegistration) -> (Health, &'static str) {
    let stalled = mailbox
        .statistics
        .as_ref()
        .is_some_and(|stats| stats.stalled);
    if !mailbox.active {
        (Health::Off, "Revoked")
    } else if stalled {
        (Health::Failed, "Storage full")
    } else if mailbox.connected {
        (Health::Good, "Connected")
    } else {
        (Health::Off, "Offline")
    }
}

/// A byte count in the largest binary unit that keeps it at or above one.
fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KiB", "MiB", "GiB", "TiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// One mailbox registration: its state, its sponsor, and the latest
/// statistics the sponsor holds. Returns the action chosen in its menu.
fn mailbox_row(
    ui: &mut Ui,
    mailbox: &api::MailboxRegistration,
    now: u64,
    editable: bool,
) -> Option<PaneAction> {
    let (health, word) = mailbox_state(mailbox);
    let mut action = None;
    ui.horizontal(|ui| {
        widgets::dot(ui, health);
        ui.add_space(4.0);
        ui.label(
            RichText::new(theme::channel_label(
                mailbox.channel_name.as_deref(),
                &mailbox.channel,
            ))
            .color(TEXT),
        );
        ui.label(
            RichText::new(theme::short(&mailbox.endpoint))
                .monospace()
                .color(MUTED),
        )
        .on_hover_text(literal(&mailbox.endpoint, false));
        if Icon::Copy
            .button(
                ui,
                Id::unique(("copy-mailbox", &mailbox.channel, &mailbox.endpoint)),
                "Copy mailbox ID",
                true,
                false,
            )
            .clicked()
        {
            ui.ctx().copy_text(mailbox.endpoint.clone());
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let revoke = mailbox.can_revoke && mailbox.active;
            if mailbox.can_manage || revoke {
                ui.add_enabled_ui(editable, |ui| {
                    let id = Id::unique(("mailbox-options", &mailbox.channel, &mailbox.endpoint));
                    Icon::More.menu(ui, id, "Mailbox actions", true, |ui| {
                        let mut choose = |ui: &mut Ui, chosen: PaneAction| {
                            action = Some(chosen);
                            ui.close();
                        };
                        if mailbox.can_manage {
                            if Icon::Refresh.menu_item(ui, "Retry sync").clicked() {
                                choose(ui, PaneAction::RetryMailbox(mailbox.clone()));
                            }
                            if Icon::Pencil.menu_item(ui, "Edit registration…").clicked() {
                                choose(ui, PaneAction::EditMailbox(mailbox.clone()));
                            }
                            if Icon::Leave.menu_item(ui, "Withdraw sponsorship…").clicked() {
                                choose(ui, PaneAction::WithdrawMailbox(mailbox.clone()));
                            }
                        }
                        if revoke && Icon::Trash.menu_item(ui, "Revoke authorization…").clicked()
                        {
                            choose(ui, PaneAction::RevokeMailbox(mailbox.clone()));
                        }
                    });
                });
            }
            widgets::tag(ui, word, health);
        });
    });
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 17,
            ..egui::Margin::ZERO
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            mailbox_details(ui, mailbox, now);
        });
    action
}

/// The lines under a mailbox: its sponsor, then what its latest report says.
fn mailbox_details(ui: &mut Ui, mailbox: &api::MailboxRegistration, now: u64) {
    ui.label(caption(format!(
        "Sponsored by {}",
        theme::display_name(mailbox.sponsor_name.as_deref(), &mailbox.sponsor)
    )));
    let Some(stats) = &mailbox.statistics else {
        if mailbox.active {
            ui.label(caption("No statistics reported yet"));
        }
        return;
    };
    ui.label(caption(format!(
        "{} envelopes  ·  {}  ·  {} received, {} offered in the last 2 min",
        stats.retained_envelopes,
        size(stats.ciphertext_bytes),
        stats.received_envelopes,
        stats.offered_envelopes
    )));
    let times = format!(
        "Reported {}  ·  Last channel sync {}",
        ago(stats.reported_ms, now),
        ago(stats.last_sync_ms, now)
    );
    if stats.stale {
        // A row of text only: no taller than the caption lines around it.
        ui.scope(|ui| {
            ui.spacing_mut().interact_size.y = 0.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(caption("Stale report").color(theme::WARNING));
                ui.label(caption(times));
            });
        });
    } else {
        ui.label(caption(times));
    }
    if stats.stalled {
        ui.label(caption(
            "The mailbox refuses new envelopes at its storage ceiling.",
        ));
    }
}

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
        widgets::dot(ui, health);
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
        if let Some(name) = &peer.name {
            ui.label(caption(name_label(name)))
                .on_hover_text(name_hover(name));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            widgets::tag(ui, word, health);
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
            peer_auth: None,
            peer_auth_key: None,
            release: None,
            observed_sync: None,
            version_notices: Vec::new(),
            state: Some(state),
            added_ms: None,
            connected_ms: None,
            failing_since_ms: None,
            failure: None,
            name: None,
        }
    }

    #[test]
    fn an_advertised_name_is_marked_unverified_and_a_card_name_is_not() {
        let name = |name_source| api::PeerName {
            identity: "0001:aa".into(),
            name: "Ada\u{202e}".into(),
            name_source,
        };
        assert_eq!(
            name_label(&name(api::NameSource::Advertised)),
            "Ada\u{fffd} · advertised, unverified"
        );
        assert_eq!(
            name_label(&name(api::NameSource::Token)),
            "Ada\u{fffd} · from a token, unverified"
        );
        assert_eq!(name_label(&name(api::NameSource::Card)), "Ada\u{fffd}");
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
