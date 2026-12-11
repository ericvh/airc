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
    pub everywhere: bool,
}

impl InChannel<'_> {
    pub fn participant(self, peer: &str) -> Participant {
        let mut ignored = Participant::default();
        for rule in &self.list.items {
            if let IgnoreScope::Identity { identity, channel } = rule
                && identity == peer
            {
                match channel.as_deref() {
                    None => {
                        ignored.everywhere = true;
                        break;
                    }
                    Some(channel) if channel == self.channel => ignored.local = true,
                    Some(_) => {}
                }
            }
        }
        ignored
    }
}

impl Participant {
    /// Whether an identity rule covers this conversation.
    pub fn here(&self) -> bool {
        self.local || self.everywhere
    }

    /// Provides the participant action when the selected scope still adds coverage.
    pub fn action(&self, ui: &mut Ui, label: &str, applied: &str, everywhere: bool) -> bool {
        let active = if everywhere {
            self.everywhere
        } else {
            self.here()
        };
        let shown = if active { applied } else { label };
        let response = ui
            .add_enabled_ui(!active, |ui| Icon::EyeOff.menu_item(ui, shown))
            .inner;
        #[cfg(test)]
        ui.ctx()
            .data_mut(|data| data.insert_temp(action_probe(shown), response.id));
        response.clicked()
    }
}

#[cfg(test)]
pub(crate) fn action_probe(label: &str) -> egui::Id {
    egui::Id::unique(("ignore-action", label))
}
