//! Navigation icons for the settings and channel windows.
use super::{Duotone, mesh};
use egui::{Painter, Pos2};

/// A destination of the settings navigation.
#[derive(Clone, Copy, PartialEq, Hash)]
pub(crate) enum Glyph {
    Profile,
    Status,
    Identity,
    IgnoredChat,
    Appearance,
    Messages,
    Notifications,
    Privacy,
    Keyboard,
    Daemon,
    DaemonActivity,
    Peers,
    Mailboxes,
    Network,
    Daemons,
    Following,
    Invitations,
    Grant,
    Helpers,
    Guide,
    Policy,
    SubChannels,
    Forge,
    Archive,
}

impl Glyph {
    /// Every glyph, with its label, in the order of the navigation.
    #[cfg(test)]
    pub(crate) const SHEET: [(Self, &'static str); 24] = [
        (Self::Profile, "Profile"),
        (Self::Status, "Status"),
        (Self::Identity, "Identity"),
        (Self::IgnoredChat, "Ignored chat"),
        (Self::Appearance, "Appearance"),
        (Self::Messages, "Messages"),
        (Self::Notifications, "Notifications"),
        (Self::Privacy, "Privacy"),
        (Self::Keyboard, "Keyboard"),
        (Self::Daemon, "Daemon"),
        (Self::DaemonActivity, "Daemon activity"),
        (Self::Peers, "Peers"),
        (Self::Mailboxes, "Mailboxes"),
        (Self::Network, "Network"),
        (Self::Daemons, "Other daemons"),
        (Self::Following, "Following"),
        (Self::Invitations, "Invitations"),
        (Self::Grant, "Grant access"),
        (Self::Helpers, "Helpers"),
        (Self::Guide, "Guide"),
        (Self::Policy, "Policy"),
        (Self::SubChannels, "Sub-channels"),
        (Self::Forge, "Forge"),
        (Self::Archive, "Archive & delete"),
    ];

    /// Draw this destination with the navigation row's outline, fill and background.
    pub(crate) fn paint(self, painter: &Painter, center: Pos2, size: f32, tones: Duotone) {
        mesh::paint(
            painter,
            mesh::Design::Destination(self),
            center,
            size,
            tones,
        );
    }
}
