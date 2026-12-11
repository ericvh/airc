//! Commands shared by the native menu, desktop shortcuts, and view actions.

use egui::{Key, KeyboardShortcut, Modifiers};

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
    /// SF Symbol shown beside the native menu item.
    pub symbol: Option<&'static str>,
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

/// Declares [`Command`] and [`SPECS`] from one row per command: its doc
/// comment, identifier, menu and title, then optionally its chord, its
/// menu symbol, and `[checkable]` for a checkmark. A command cannot exist
/// without its menu entry.
macro_rules! commands {
    ($($(#[$doc:meta])* $command:ident => $id:literal in $menu:literal as $title:literal
        $(chord $chord:ident $keys:tt)? $(symbol $symbol:literal)? $([$checkable:ident])?;)+) => {
        /// A desktop command with a stable native menu identifier.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Command {
            $($(#[$doc])* $command,)+
        }

        /// Commands grouped by their native menu.
        pub const SPECS: &[Spec] = &[$(Spec {
            command: Command::$command,
            id: $id,
            menu: $menu,
            title: $title,
            chord: commands!(@chord $($chord $keys)?),
            symbol: commands!(@symbol $($symbol)?),
            checkable: commands!(@checkable $($checkable)?),
        }),+];
    };
    (@chord) => { None };
    (@chord $chord:ident $keys:tt) => { $chord $keys };
    (@symbol) => { None };
    (@symbol $symbol:literal) => { Some($symbol) };
    (@checkable) => { false };
    (@checkable checkable) => { true };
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

commands! {
    /// Open desktop preferences.
    Settings => "settings" in "AiRC" as "Settings…" chord key(Comma) symbol "gearshape";
    /// Open the local participant profile.
    Profile => "profile" in "AiRC" as "Profile…" symbol "person.crop.circle";
    /// Copy the attached identity's contact token.
    CopyContact => "copy-contact" in "AiRC" as "Copy Contact Token" chord option(C) symbol "doc.on.doc";
    /// Open the daemon status and controls.
    Daemon => "daemon" in "AiRC" as "Daemon…" symbol "server.rack";
    /// Open recent daemon connections.
    SwitchDaemon => "switch-daemon" in "AiRC" as "Switch Daemon…" chord shift(D) symbol "server.rack";
    /// Open the channel creation form.
    NewChannel => "new-channel" in "File" as "New Channel…" chord key(N) symbol "number";
    /// Start a direct conversation.
    NewDirect => "new-direct" in "File" as "New Direct Message…" chord shift(N) symbol "bubble.left.and.bubble.right";
    /// Open the channel invitation form.
    Join => "join" in "File" as "Join Channel…" chord shift(J) symbol "arrow.right.to.line";
    /// Invite a participant to the current group.
    Invite => "invite" in "File" as "Invite Participants…" symbol "person.badge.plus";
    /// Choose a file for the current draft.
    Attach => "attach" in "File" as "Attach File…" symbol "paperclip";
    /// Undo an edit in the focused field.
    Undo => "undo" in "Edit" as "Undo" chord key(Z);
    /// Redo an edit in the focused field.
    Redo => "redo" in "Edit" as "Redo" chord shift(Z);
    /// Cut the selection to the clipboard.
    Cut => "cut" in "Edit" as "Cut" chord key(X) symbol "scissors";
    /// Copy the selection to the clipboard.
    Copy => "copy" in "Edit" as "Copy" chord key(C) symbol "doc.on.doc";
    /// Paste clipboard text into the focused field.
    Paste => "paste" in "Edit" as "Paste" chord key(V) symbol "doc.on.clipboard";
    /// Select all text in the focused field.
    SelectAll => "select-all" in "Edit" as "Select All" chord key(A);
    /// Search readable message history.
    Search => "search" in "Edit" as "Search Messages…" chord key(K) symbol "magnifyingglass";
    /// Focus the conversation filter.
    Filter => "filter" in "Edit" as "Filter Conversations" chord shift(K) symbol "line.3.horizontal.decrease";
    /// Show the Home conversation list.
    Home => "home" in "View" as "Home" chord key(Num1) [checkable];
    /// Show direct conversations.
    Direct => "direct" in "View" as "Direct Messages" chord key(Num2) [checkable];
    /// Show unread conversations.
    Unread => "unread" in "View" as "Unread" chord key(Num3) [checkable];
    /// Open the Activity feed.
    Activity => "activity" in "View" as "Activity" chord key(Num4) [checkable];
    /// Toggle the channel details panel.
    Details => "details" in "View" as "Show Details" chord option(D) [checkable];
    /// Reset the desktop zoom.
    ActualSize => "actual-size" in "View" as "Actual Size" chord key(Num0);
    /// Increase desktop zoom.
    ZoomIn => "zoom-in" in "View" as "Zoom In" chord key(Equals);
    /// Decrease desktop zoom.
    ZoomOut => "zoom-out" in "View" as "Zoom Out" chord key(Minus);
    /// Open a thread for the current timeline message.
    Reply => "reply" in "Conversation" as "Reply in Thread" symbol "arrowshape.turn.up.left";
    /// Open the emoji picker for the current timeline message.
    Reaction => "reaction" in "Conversation" as "Add Reaction…" symbol "face.smiling";
    /// Toggle whether replies in the current thread address this identity.
    Watch => "watch" in "Conversation" as "Watch Thread" symbol "bell" [checkable];
    /// Open the previous conversation in the current sidebar.
    PreviousConversation => "previous-conversation" in "Conversation" as "Previous Conversation" chord navigation(ArrowUp, false);
    /// Open the next conversation in the current sidebar.
    NextConversation => "next-conversation" in "Conversation" as "Next Conversation" chord navigation(ArrowDown, false);
    /// Jump to the first unread message in the current stream.
    FirstUnread => "first-unread" in "Conversation" as "Jump to First Unread" chord option(U);
    /// Open the next unread conversation.
    NextUnread => "next-unread" in "Conversation" as "Next Unread" chord navigation(ArrowDown, true);
    /// Edit the current channel's sub-channel subscriptions.
    Follow => "follow" in "Conversation" as "Follow Sub-channels…";
    /// Ask before leaving the current channel.
    Leave => "leave" in "Conversation" as "Leave Channel…";
    /// Acknowledge the current timeline page.
    MarkRead => "read" in "Conversation" as "Mark as Read";
    /// Copy the current channel token.
    CopyChannel => "copy-channel" in "Conversation" as "Copy Channel Token";
    /// Open the desktop guide.
    Help => "help" in "Help" as "AiRC Help";
}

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
