//! Commands shared by the native menu, desktop shortcuts, and view actions.

use egui::{Key, KeyboardShortcut, Modifiers};

/// A desktop command with a stable native menu identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Open desktop preferences.
    Settings,
    /// Open the local participant profile.
    Profile,
    /// Open the daemon status and controls.
    Daemon,
    /// Open the channel creation form.
    NewChannel,
    /// Start a direct conversation.
    NewDirect,
    /// Open the channel invitation form.
    Join,
    /// Invite a participant to the current group.
    Invite,
    /// Choose an image for the current draft.
    Attach,
    /// Undo an edit in the focused field.
    Undo,
    /// Redo an edit in the focused field.
    Redo,
    /// Cut the selection to the clipboard.
    Cut,
    /// Copy the selection to the clipboard.
    Copy,
    /// Paste clipboard text into the focused field.
    Paste,
    /// Select all text in the focused field.
    SelectAll,
    /// Search readable message history.
    Search,
    /// Focus the conversation filter.
    Filter,
    /// Show the Home conversation list.
    Home,
    /// Show direct conversations.
    Direct,
    /// Show unread conversations.
    Unread,
    /// Open the Activity feed.
    Activity,
    /// Toggle the channel details panel.
    Details,
    /// Toggle full identifiers in the message inspector.
    FullIds,
    /// Reset the desktop zoom.
    ActualSize,
    /// Increase desktop zoom.
    ZoomIn,
    /// Decrease desktop zoom.
    ZoomOut,
    /// Open a thread for the current timeline message.
    Reply,
    /// Open the emoji picker for the current timeline message.
    Reaction,
    /// Toggle whether replies in the current thread address this identity.
    Watch,
    /// Open the previous conversation in the current sidebar.
    PreviousConversation,
    /// Open the next conversation in the current sidebar.
    NextConversation,
    /// Open the next unread conversation.
    NextUnread,
    /// Edit the current channel's sub-channel subscriptions.
    Follow,
    /// Ask before leaving the current channel.
    Leave,
    /// Acknowledge the current timeline page.
    MarkRead,
    /// Copy the current channel token.
    CopyChannel,
    /// Open the desktop guide.
    Help,
}

/// Menu placement and optional keyboard shortcut for a desktop command.
pub struct Spec {
    /// Command to invoke.
    pub command: Command,
    /// Stable, nonlocalized identifier.
    pub id: &'static str,
    /// Menu title.
    pub menu: &'static str,
    /// Item title.
    pub title: &'static str,
    /// Key and the Command, Shift, and Option modifiers.
    pub chord: Option<(Key, bool, bool, bool)>,
    /// Display a checkmark for the command state.
    pub checkable: bool,
}

impl Spec {
    /// Shortcut in the format used by egui.
    pub fn shortcut(&self) -> Option<KeyboardShortcut> {
        let (key, command, shift, alt) = self.chord?;
        Some(KeyboardShortcut::new(
            Modifiers {
                command,
                shift,
                alt,
                ..Modifiers::NONE
            },
            key,
        ))
    }
}

macro_rules! specs {
    ($(($cmd:ident, $id:literal, $menu:literal, $title:literal, $chord:expr, $check:expr)),* $(,)?) => {
        &[$(Spec { command: Command::$cmd, id: $id, menu: $menu, title: $title, chord: $chord, checkable: $check }),*]
    };
}

use Key::*;

const fn key(key: Key) -> Option<(Key, bool, bool, bool)> {
    Some((key, true, false, false))
}
const fn shift(key: Key) -> Option<(Key, bool, bool, bool)> {
    Some((key, true, true, false))
}
const fn option(key: Key) -> Option<(Key, bool, bool, bool)> {
    Some((key, true, false, true))
}

const fn navigation(key: Key, shift: bool) -> Option<(Key, bool, bool, bool)> {
    Some((key, false, shift, true))
}

/// Commands grouped by their native menu.
pub const SPECS: &[Spec] = specs![
    (Settings, "settings", "AiRC", "Settings…", key(Comma), false),
    (Profile, "profile", "AiRC", "Profile…", None, false),
    (Daemon, "daemon", "AiRC", "Daemon…", None, false),
    (
        NewChannel,
        "new-channel",
        "File",
        "New Channel…",
        key(N),
        false
    ),
    (
        NewDirect,
        "new-direct",
        "File",
        "New Direct Message…",
        shift(N),
        false
    ),
    (Join, "join", "File", "Join Channel…", shift(J), false),
    (
        Invite,
        "invite",
        "File",
        "Invite Participants…",
        None,
        false
    ),
    (Attach, "attach", "File", "Attach Image…", None, false),
    (Undo, "undo", "Edit", "Undo", key(Z), false),
    (Redo, "redo", "Edit", "Redo", shift(Z), false),
    (Cut, "cut", "Edit", "Cut", key(X), false),
    (Copy, "copy", "Edit", "Copy", key(C), false),
    (Paste, "paste", "Edit", "Paste", key(V), false),
    (SelectAll, "select-all", "Edit", "Select All", key(A), false),
    (Search, "search", "Edit", "Search Messages…", key(K), false),
    (
        Filter,
        "filter",
        "Edit",
        "Filter Conversations",
        shift(K),
        false
    ),
    (Home, "home", "View", "Home", key(Num1), true),
    (Direct, "direct", "View", "Direct Messages", key(Num2), true),
    (Unread, "unread", "View", "Unread", key(Num3), true),
    (Activity, "activity", "View", "Activity", key(Num4), true),
    (Details, "details", "View", "Show Details", option(D), true),
    (
        ActualSize,
        "actual-size",
        "View",
        "Actual Size",
        key(Num0),
        false
    ),
    (ZoomIn, "zoom-in", "View", "Zoom In", key(Equals), false),
    (ZoomOut, "zoom-out", "View", "Zoom Out", key(Minus), false),
    (
        Reply,
        "reply",
        "Conversation",
        "Reply in Thread",
        None,
        false
    ),
    (
        Reaction,
        "reaction",
        "Conversation",
        "Add Reaction…",
        None,
        false
    ),
    (Watch, "watch", "Conversation", "Watch Thread", None, true),
    (
        PreviousConversation,
        "previous-conversation",
        "Conversation",
        "Previous Conversation",
        navigation(ArrowUp, false),
        false
    ),
    (
        NextConversation,
        "next-conversation",
        "Conversation",
        "Next Conversation",
        navigation(ArrowDown, false),
        false
    ),
    (
        NextUnread,
        "next-unread",
        "Conversation",
        "Next Unread",
        navigation(ArrowDown, true),
        false
    ),
    (
        Follow,
        "follow",
        "Conversation",
        "Follow Sub-channels…",
        None,
        false
    ),
    (
        Leave,
        "leave",
        "Conversation",
        "Leave Channel…",
        None,
        false
    ),
    (
        MarkRead,
        "read",
        "Conversation",
        "Mark as Read",
        None,
        false
    ),
    (
        CopyChannel,
        "copy-channel",
        "Conversation",
        "Copy Channel Token",
        None,
        false
    ),
    (Help, "help", "Help", "AiRC Help", None, false),
];

impl Command {
    /// The command identified by a native menu item.
    pub fn from_id(id: &str) -> Option<Self> {
        SPECS
            .iter()
            .find(|spec| spec.id == id)
            .map(|spec| spec.command)
    }

    /// Whether this command acts on egui's focused text editor.
    pub fn is_edit(self) -> bool {
        matches!(
            self,
            Self::Undo | Self::Redo | Self::Cut | Self::Copy | Self::Paste | Self::SelectAll
        )
    }
}

pub(crate) fn full_ids(ctx: &egui::Context) -> bool {
    ctx.data(|data| {
        data.get_temp::<bool>(egui::Id::unique("show-full-ids"))
            .unwrap_or_default()
    })
}

pub(crate) fn set_full_ids(ctx: &egui::Context, show: bool) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique("show-full-ids"), show));
}

/// Focus request shared by the native command and the sidebar.
pub(crate) fn filter_focus() -> egui::Id {
    egui::Id::unique("focus-conversations")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_has_unique_commands_ids_and_shortcuts() {
        for (index, spec) in SPECS.iter().enumerate() {
            assert_eq!(Command::from_id(spec.id), Some(spec.command));
            for earlier in &SPECS[..index] {
                assert_ne!(earlier.command, spec.command);
                assert_ne!(earlier.id, spec.id);
                if let Some(chord) = spec.chord {
                    assert_ne!(earlier.chord, Some(chord));
                }
            }
        }
    }
}
