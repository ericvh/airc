//! The Peers pane: the selected daemon's saved and connected peers, and
//! the exchange of pairing addresses.

use airc_api::text::{ago, now_ms, span};
use airc_api::{api, client, text};
use airc_net::PeerAddr;
use egui::{Id, RichText, TextEdit, Ui};
use serde::Deserialize;

use crate::icons::Icon;
use crate::theme::{self, ERROR, MUTED, TEXT, caption, literal};

use super::{Choices, DaemonPane, Failure, PaneAction};
use crate::settings_window::rows::{group, rule};
use crate::widgets::{self, Health};

pub(super) fn list(client: &mut client::Client) -> Result<Vec<api::Peer>, String> {
    #[derive(Deserialize)]
    struct Peers {
        peers: Vec<api::Peer>,
    }
    client
        .call_as::<Peers>(&api::Request::PeerList)
        .map(|list| list.peers)
        .map_err(|error| error.to_string())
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
                    if let Some(Ok(peers)) = self.peers.result() {
                        let connected = peers.iter().filter(|peer| peer.connected).count();
                        ui.label(caption(format!(
                            "{} listed · {connected} connected",
                            peers.len()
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
        let Some(Ok(rows)) = self.peers.result() else {
            if let Some(Err(error)) = self.peers.result() {
                ui.label(caption("Could not read the peer list."))
                    .on_hover_text(literal(error, false));
            } else {
                ui.label(caption("Loading peers…"));
            }
            return None;
        };
        // Older daemons publish update warnings only in status.
        let mut peers = rows.clone();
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
                let row = ui.vertical(|ui| peer_row(ui, peer, now, editable));
                if let Some(addr) = row.inner {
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
                self.peers.invalidate();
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
                self.peers.invalidate();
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

/// The connection detail beyond the state badge, when known.
fn state_detail(peer: &api::Peer, now: u64) -> Option<String> {
    match state(peer) {
        api::PeerState::Connected => peer
            .addr
            .as_deref()
            .and_then(text::parse_peer_addr)
            .and_then(|addr| addr.direct.first().copied())
            .map(|route| format!("Saved direct address {route}")),
        api::PeerState::Waiting => Some(match peer.added_ms {
            Some(added) => format!(
                "Added {} · waiting for the first connection",
                ago(added, now)
            ),
            None => "Waiting for the first connection".to_owned(),
        }),
        api::PeerState::Unreachable => Some(match peer.failing_since_ms {
            Some(since) => format!(
                "No relay or direct route answered for {}",
                failing_for(since, now)
            ),
            None => "No relay or direct route answers".to_owned(),
        }),
        api::PeerState::Offline => peer
            .connected_ms
            .map(|seen| format!("Last connected {}", ago(seen, now))),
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

/// Keep names and version details together when a row needs to wrap.
fn inline_caption(ui: &mut Ui, text: String) -> Option<egui::Response> {
    let font = egui::TextStyle::Small.resolve(ui.style());
    let line = ui.painter().layout_no_wrap(text, font, MUTED);
    (line.size().x <= ui.available_width()).then(|| ui.label(line))
}

fn peer_details(ui: &mut Ui, peer: &api::Peer, now: u64) {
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
    let line = match state_detail(peer, now) {
        Some(detail) => {
            inline_caption(ui, format!("{detail}  ·  {version}")).unwrap_or_else(|| {
                let line = ui.label(caption(detail));
                ui.label(caption(version));
                line
            })
        }
        None => ui.label(caption(version)),
    };
    if let Some(failure) = &peer.failure
        && state(peer) != api::PeerState::Connected
    {
        line.on_hover_text(literal(failure, true));
    }
}

/// A peer of the list. Returns its address when Retry was clicked.
fn peer_row(ui: &mut Ui, peer: &api::Peer, now: u64, editable: bool) -> Option<String> {
    let state = state(peer);
    let mut retry = None;
    ui.spacing_mut().item_spacing.y = 2.0;
    let mut name = peer.name.as_ref();
    let header = ui.horizontal(|ui| {
        let (health, word) = match state {
            api::PeerState::Connected => (Health::Good, "Connected"),
            api::PeerState::Waiting => (Health::Waiting, "Waiting"),
            api::PeerState::Unreachable => (Health::Failed, "Unreachable"),
            api::PeerState::Offline => (Health::Off, "Offline"),
        };
        widgets::dot(ui, health);
        ui.add_space(4.0);
        let id_left = ui.next_widget_position().x;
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
            if let Some(candidate) = name {
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    if let Some(label) = inline_caption(ui, name_label(candidate)) {
                        label.on_hover_text(name_hover(candidate));
                        name = None;
                    }
                });
            }
        });
        id_left
    });
    // Align the text with the ID and let captions use their own line height.
    let mut details = ui.available_rect_before_wrap();
    details.min.x = header.inner;
    ui.scope_builder(egui::UiBuilder::new().max_rect(details), |ui| {
        if let Some(name) = name {
            ui.label(caption(name_label(name)))
                .on_hover_text(name_hover(name));
        }
        peer_details(ui, peer, now);
        ui.spacing_mut().interact_size.y = 0.0;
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
                ui.label(RichText::new(action).strong().color(theme::WARNING));
                ui.add(
                    egui::Label::new(caption(format!(
                        "{layer} {} on peer · {} supported here",
                        notice.version, notice.supported
                    )))
                    .wrap(),
                );
            });
        }
    });
    retry
}

impl DaemonPane {
    /// Shows `mailboxes`, and no peers, as a daemon that answered would,
    /// without asking a daemon again: for the settings inspector.
    #[cfg(test)]
    pub(crate) fn show_sample(&mut self, mailboxes: Vec<api::MailboxRegistration>) {
        self.peers = super::inventory::Inventory::ready(Vec::new());
        self.mailboxes = super::inventory::Inventory::ready(mailboxes);
    }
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
            state_detail(&waiting, now).as_deref(),
            Some("Added 2 min ago · waiting for the first connection")
        );
        let unreachable = api::Peer {
            failing_since_ms: Some(now - 6 * 60_000),
            ..peer(api::PeerState::Unreachable)
        };
        assert_eq!(
            state_detail(&unreachable, now).as_deref(),
            Some("No relay or direct route answered for 6 min")
        );
        let offline = api::Peer {
            connected_ms: Some(now - 3 * 86_400_000),
            ..peer(api::PeerState::Offline)
        };
        assert_eq!(
            state_detail(&offline, now).as_deref(),
            Some("Last connected 3 days ago")
        );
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

    #[test]
    fn connected_rows_only_add_a_detail_for_a_saved_direct_route() {
        let mut connected = peer(api::PeerState::Connected);
        assert_eq!(state_detail(&connected, 0), None);
        let mut address = PeerAddr {
            peer: airc_net::PeerId(vec![1; 32]),
            relays: vec!["https://relay.example/".into()],
            direct: Vec::new(),
        };
        connected.addr = Some(text::peer_addr(&address));
        assert_eq!(state_detail(&connected, 0), None);
        address.direct.push("192.0.2.1:51768".parse().unwrap());
        connected.addr = Some(text::peer_addr(&address));
        assert_eq!(
            state_detail(&connected, 0).as_deref(),
            Some("Saved direct address 192.0.2.1:51768")
        );
    }

    fn saved_address() -> String {
        text::peer_addr(&PeerAddr {
            peer: airc_net::PeerId(vec![0xab; 32]),
            relays: vec![],
            direct: vec!["192.0.2.230:51768".parse().unwrap()],
        })
    }

    #[test]
    fn narrow_peer_row_keeps_the_advertised_name_below_retry() {
        let mut row = peer(api::PeerState::Unreachable);
        row.peer = "ab".repeat(32);
        row.addr = Some(saved_address());
        row.name = Some(api::PeerName {
            identity: "0001:aa".into(),
            name: "Ada Lovelace at the Analytical Engine".into(),
            name_source: api::NameSource::Advertised,
        });
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(360., 200.));
        let input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            peer_row(ui, &row, 0, true);
        });
        output.textures_delta.clear();
        let visible = |label: &str| {
            let mut matches = output.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    let rect = text.galley.rect.translate(text.pos.to_vec2());
                    assert!(shape.clip_rect.contains_rect(rect));
                    Some(rect)
                }
                _ => None,
            });
            let rect = matches.next().unwrap_or_else(|| panic!("Missing {label}"));
            assert!(matches.next().is_none(), "Duplicate {label}");
            rect
        };
        let retry = visible("Retry");
        let name = visible("Ada Lovelace at the Analytical Engine · advertised, unverified");
        assert!(name.top() >= retry.bottom());
    }

    #[test]
    fn saved_address_shares_the_version_line_when_it_fits() {
        let mut row = peer(api::PeerState::Connected);
        row.peer = "ab".repeat(32);
        row.release = Some(api::PeerRelease {
            version: "0.3.0".into(),
            sync: 10,
            envelope: 21,
        });
        let address = saved_address();
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let mut height = |width, addr| {
                row.addr = addr;
                ui.vertical(|ui| {
                    ui.set_width(width);
                    peer_row(ui, &row, 0, true)
                })
                .response
                .rect
                .height()
            };
            let compact = height(530., None);
            assert_eq!(height(530., Some(address.clone())), compact);
            assert!(height(360., Some(address.clone())) > compact);
        });
        output.textures_delta.clear();
    }
}
