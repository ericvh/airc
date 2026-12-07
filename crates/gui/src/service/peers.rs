//! Exchanging peer addresses for direct sync on a LAN or VPN.

use airc_daemon::{api, text};
use airc_net::iroh::PeerAddr;
use egui::{CollapsingHeader, Id, TextEdit, Ui};

use crate::theme::{self, caption};

use super::{DaemonPane, Failure, PaneAction, RelayChoice, Tab};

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
        CollapsingHeader::new("Direct peers on LAN or VPN")
            .id_salt("direct-peers")
            .show(ui, |ui| {
                ui.label(caption(
                    "Copy this daemon's direct address to the other machine, or add the other daemon's address here. For direct-only sync, disable relays on both daemons.",
                ));
                ui.horizontal(|ui| {
                    let own = status.and_then(|status| direct_address(&status.addr));
                    if ui
                        .add_enabled(own.is_some(), egui::Button::new("Copy direct address"))
                        .on_disabled_hover_text("This daemon has not published a direct address.")
                        .clicked()
                        && let Some(address) = own
                    {
                        ui.ctx().copy_text(text::peer_addr(&address));
                        self.notice = Some("Direct address copied.".into());
                        self.error = None;
                    }
                    if self.remote.is_none() && ui.button("Direct-only settings…").clicked() {
                        self.network.relays = RelayChoice::None;
                        self.network.direct = true;
                        self.tab = Tab::Network;
                        self.notice = Some(if self.network == self.saved {
                            "Direct-only settings are saved. Restart the daemon if needed.".into()
                        } else {
                            "Review and save these settings, then restart the daemon.".into()
                        });
                        self.error = None;
                    }
                });
                ui.add_enabled_ui(status.is_some(), |ui| {
                    let field = ui.add(
                        TextEdit::singleline(&mut self.peer_address)
                            .id(Id::unique("direct-peer-address"))
                            .hint_text("Other daemon's peer address")
                            .desired_width(f32::INFINITY),
                    );
                    let add = ui.add_enabled(
                        !self.peer_address.trim().is_empty(),
                        theme::primary("Add direct peer"),
                    );
                    let enter = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                    if add.clicked() || add.enabled() && enter {
                        return self.peer_request(status);
                    }
                    None
                }).inner
            })
            .body_returned
            .flatten()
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
