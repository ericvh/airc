//! Presentation of an identity's active participant ignore rules.

use airc_api::api::{IgnoreScope, Ignores};
use egui::Ui;

use crate::icons::Icon;
use crate::settings_window::IgnoreListError;

/// The last list the attached daemon returned successfully.
pub(crate) fn known(list: &Option<Result<Ignores, IgnoreListError>>) -> Option<&Ignores> {
    list.as_ref()?.as_ref().ok()
}

/// The ignore rules in the context of one group channel or DM.
#[derive(Clone, Copy, Debug)]
pub(crate) struct InChannel<'a> {
    pub list: &'a Ignores,
    pub channel: &'a str,
}

#[derive(Default)]
pub(crate) struct Participant {
    local: bool,
    everywhere: bool,
}

impl InChannel<'_> {
    pub fn participant(self, peer: &str) -> Participant {
        let mut ignored = Participant::default();
        for rule in &self.list.items {
            if let IgnoreScope::Identity { identity, channel } = rule
                && identity == peer
            {
                match channel.as_deref() {
                    None => ignored.everywhere = true,
                    Some(channel) if channel == self.channel => ignored.local = true,
                    Some(_) => {}
                }
            }
        }
        ignored
    }
}

/// The participant named by a context menu.
pub(crate) enum Subject<'a> {
    DmPeer(&'a str),
    Author(&'a str),
}

impl Participant {
    /// Whether an identity rule covers this conversation.
    pub fn here(&self) -> bool {
        self.local || self.everywhere
    }

    /// The rules behind the DM's eye-off badge.
    pub fn dm_hint(&self) -> Option<&'static str> {
        match (self.local, self.everywhere) {
            (true, true) => Some("Ignored in this DM and in all channels"),
            (true, false) => Some("Ignored in this DM"),
            (false, true) => Some("Ignored in all channels"),
            (false, false) => None,
        }
    }

    /// Offer removal only for scopes with an explicit participant rule.
    pub fn menu(
        &self,
        ui: &mut Ui,
        subject: Subject<'_>,
        channel: &str,
    ) -> Option<(IgnoreScope, bool)> {
        let (peer, name, here) = match subject {
            Subject::DmPeer(peer) => (peer, "participant", "this DM"),
            Subject::Author(peer) => (peer, "author", "this channel"),
        };
        for (scope, place, active) in [
            (Some(channel), here, self.local),
            (None, "all channels", self.everywhere),
        ] {
            let (icon, verb) = if active {
                (Icon::Eye, "Unignore")
            } else {
                (Icon::EyeOff, "Ignore")
            };
            let label = format!("{verb} {name} in {place}");
            let inherited = scope.is_some() && !active && self.everywhere;
            let response = ui
                .add_enabled_ui(!inherited, |ui| icon.menu_item(ui, &label))
                .inner;
            #[cfg(test)]
            ui.ctx()
                .data_mut(|data| data.insert_temp(action_probe(&label), response.id));
            if response.clicked() {
                return Some((
                    IgnoreScope::Identity {
                        identity: peer.to_owned(),
                        channel: scope.map(str::to_owned),
                    },
                    !active,
                ));
            }
            if inherited {
                response.on_disabled_hover_text(
                    "The all-channels rule already covers this conversation.",
                );
            } else if self.local && self.everywhere {
                response.on_hover_text(if scope.is_some() {
                    "The all-channels rule will still apply."
                } else {
                    "The rule for this conversation will still apply."
                });
            }
        }
        None
    }
}

#[cfg(test)]
pub(crate) fn action_probe(label: &str) -> egui::Id {
    egui::Id::unique(("ignore-action", label))
}
