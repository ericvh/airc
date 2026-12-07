//! Exchanging peer addresses for direct sync on a LAN or VPN.

use airc_daemon::{api, settings::Daemon, text};
use airc_net::iroh::PeerAddr;
use egui::{Frame, Id, Margin, RichText, TextEdit, Ui};

use crate::profile::label;
use crate::theme::{self, caption};

use super::{DaemonPane, Failure, Job, Network, PaneAction, RelayChoice};

fn direct_address(token: &str) -> Option<PeerAddr> {
    let mut address = text::parse_peer_addr(token.trim())?;
    if address.direct.is_empty() {
        return None;
    }
    address.relays.clear();
    Some(address)
}

impl DaemonPane {
    pub(super) fn direct_peers(
        &mut self,
        ui: &mut Ui,
        status: Option<&api::Status>,
    ) -> Option<PaneAction> {
        label(ui, "Pair over LAN or VPN");
        ui.label(caption(
            "On either daemon, add the other’s address to start syncing.",
        ));
        let action = Frame::new()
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
            .inner;

        ui.separator();
        self.relay_policy(ui);
        action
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

    fn relay_policy(&mut self, ui: &mut Ui) {
        label(ui, "Relay settings");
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
                if !direct_only {
                    if ui.button("Save direct-only mode").clicked() {
                        self.save_direct_only();
                    }
                } else if self.tool.is_some()
                    && self.service.as_ref().is_some_and(|service| service.running)
                    && theme::caution(ui, "Restart daemon").clicked()
                {
                    self.submit(ui.ctx(), Job::Restart);
                }
            });
        });
        ui.label(caption(
            "To sync without relays, save direct-only mode on both daemons and restart them.",
        ));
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
                self.peer_address.clear();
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
