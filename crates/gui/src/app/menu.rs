//! Dispatches menu and keyboard commands through the normal workspace actions.

use airc_api::api::Role;
use egui::Ui;

use crate::{
    attachment::Destination,
    commands::{self, Command},
    composer,
    daemon::{Anchor, Stream},
    dialog::Content,
    finder::FinderAction,
    message,
    panels::{NavAction, RailAction, Scope},
    settings_window::Pane,
    thread::Thread,
};

use super::{Chat, actions::Action};

impl Chat {
    fn has_overlay(&self) -> bool {
        self.app.modal.is_some()
            || self.app.settings.is_some()
            || self.app.patch.is_some()
            || self.app.reaction_menu.is_some()
    }

    /// Whether this composer can attach a file.
    pub(super) fn attachment_enabled(&self, destination: &Destination) -> bool {
        !self.has_overlay()
            && self.app.can_write()
            && self.app.pending_write.is_none()
            && self
                .app
                .drafts
                .get(destination)
                .is_some_and(|draft| !draft.loading_image)
    }

    /// Whether the command applies to the current workspace.
    pub fn command_enabled(&self, command: Command) -> bool {
        let overlay = self.has_overlay();
        match command {
            Command::Settings | Command::Profile => self.app.workspace.is_some() && !overlay,
            Command::CopyContact => self.app.online && self.app.workspace.is_some() && !overlay,
            Command::SwitchDaemon => {
                !overlay
                    && self.app.pending_write.is_none()
                    && self.connections.connecting.is_none()
            }
            Command::NewChannel | Command::NewDirect | Command::Join => self.app.online && !overlay,
            Command::Invite => self.app.online && !overlay && self.invite_role().is_some(),
            Command::Attach => self
                .composer_destination()
                .is_some_and(|destination| self.attachment_enabled(&destination)),
            Command::Details => self.app.is_group() && !overlay,
            Command::Reply | Command::Reaction => {
                !overlay && self.app.can_write() && self.message_target().is_some()
            }
            Command::Watch => {
                self.app.online
                    && !overlay
                    && self.app.pending_write.is_none()
                    && self.watch_target().is_some()
            }
            Command::PreviousConversation | Command::NextConversation | Command::NextUnread => {
                !overlay && self.nearby(command).is_some()
            }
            Command::Follow | Command::Leave => {
                self.app.online && !overlay && self.app.is_group() && self.app.group.is_some()
            }
            Command::FirstUnread => self.app.online && !overlay && self.app.stream.is_some(),
            Command::MarkRead => self.app.online && !overlay && self.mark_read_target().is_some(),
            Command::CopyChannel => self.app.stream.is_some() && !overlay,
            Command::Search
            | Command::Filter
            | Command::Home
            | Command::Direct
            | Command::Unread
            | Command::Activity => !overlay,
            _ => true,
        }
    }

    /// Current checked state of a native menu item.
    pub fn command_checked(&self, command: Command) -> bool {
        let browsing = !self.app.activity.open && !self.app.later.open;
        match command {
            Command::Home => browsing && self.app.scope == Scope::Home,
            Command::Direct => browsing && self.app.scope == Scope::Direct,
            Command::Unread => browsing && self.app.scope == Scope::Unread,
            Command::Activity => self.app.activity.open,
            Command::Details => self.app.details_open,
            Command::Watch => self.watch_target().is_some_and(|(_, watched)| watched),
            _ => false,
        }
    }

    /// Runs the desktop command if it applies to the current workspace.
    pub fn invoke_command(&mut self, command: Command) {
        if !self.command_enabled(command) {
            return;
        }
        let action = match command {
            Command::Settings | Command::Profile => {
                self.open_settings(if command == Command::Settings {
                    Pane::Appearance
                } else {
                    Pane::Profile
                });
                return;
            }
            Command::CopyContact => {
                if let Some(workspace) = &self.app.workspace {
                    self.ctx.copy_text(workspace.identity.contact.clone());
                    self.app.note = Some(("Contact token copied.".into(), false));
                }
                return;
            }
            Command::Daemon => Action::Daemon,
            Command::SwitchDaemon => {
                let id = egui::Id::unique(crate::panels::DAEMON_STATUS).with("popup");
                egui::Popup::toggle_id(&self.ctx, id);
                return;
            }
            Command::NewChannel => Action::Navigation(NavAction::Create),
            Command::NewDirect => Action::Navigation(NavAction::Direct),
            Command::Join => Action::Navigation(NavAction::Join),
            Command::Invite => {
                if self.app.stream.is_none() || self.invite_role().is_none() {
                    return;
                }
                Action::OpenChannel(crate::channel_window::Pane::Invitations)
            }
            Command::Attach => {
                let Some(destination) = self.composer_destination() else {
                    return;
                };
                Action::Composer(destination, composer::Action::PickFile)
            }
            Command::Search => Action::OpenSearch,
            Command::Filter => {
                self.act(Action::Finder(FinderAction::Close));
                self.app.later.open = false;
                if crate::app::view::compact_activity(self.ctx.content_rect().width()) {
                    self.act(Action::CloseActivity);
                }
                self.ctx
                    .data_mut(|data| data.insert_temp(commands::filter_focus(), true));
                return;
            }
            Command::Home | Command::Direct | Command::Unread => {
                self.act(Action::Finder(FinderAction::Close));
                let scope = match command {
                    Command::Direct => Scope::Direct,
                    Command::Unread => Scope::Unread,
                    _ => Scope::Home,
                };
                Action::Rail(RailAction::Scope(scope))
            }
            Command::Activity => Action::Rail(RailAction::Activity),
            Command::Details => Action::Details,
            Command::ActualSize | Command::ZoomIn | Command::ZoomOut => {
                let current = self.ctx.zoom_factor();
                let zoom = match command {
                    Command::ZoomIn => current * 1.1,
                    Command::ZoomOut => current / 1.1,
                    _ => 1.0,
                };
                self.ctx.set_zoom_factor(zoom.clamp(0.66, 2.0));
                return;
            }
            Command::Reply => {
                if let Some(message) = self.message_target() {
                    self.open_thread(message.to_owned(), true, None);
                }
                return;
            }
            Command::Reaction => {
                self.app.reaction_menu = self.message_target().map(|id| (id.to_owned(), true));
                return;
            }
            Command::Watch => {
                let Some((id, watched)) = self.watch_target() else {
                    return;
                };
                Action::Message(message::Action::Watch {
                    id: id.to_owned(),
                    watch: !watched,
                })
            }
            Command::PreviousConversation | Command::NextConversation | Command::NextUnread => {
                let Some(stream) = self.nearby(command) else {
                    return;
                };
                self.act(Action::Finder(FinderAction::Close));
                self.app.later.open = false;
                Action::Navigation(NavAction::Select(stream))
            }
            Command::Follow => {
                if self.app.group.is_none() {
                    return;
                }
                Action::OpenChannel(crate::channel_window::Pane::Following)
            }
            Command::Leave => {
                let Some(stream) = &self.app.stream else {
                    return;
                };
                Action::Dialog(Content::Leave {
                    channel: stream.channel.clone(),
                    title: self.app.channel_title(),
                })
            }
            Command::MarkRead => {
                if let Some((stream, position)) = self.mark_read_target() {
                    self.mark_read(stream.clone(), position);
                }
                return;
            }
            Command::FirstUnread => Action::FirstUnread,
            Command::CopyChannel => {
                if let Some(stream) = &self.app.stream {
                    self.ctx.copy_text(stream.channel.clone());
                }
                return;
            }
            Command::Help => {
                self.ctx.open_url(egui::OpenUrl::new_tab(
                    "https://github.com/hugoferreira/airc/blob/master/docs/gui.md",
                ));
                return;
            }
            Command::Undo
            | Command::Redo
            | Command::Cut
            | Command::Copy
            | Command::Paste
            | Command::SelectAll => return,
        };
        self.act(action);
    }

    pub(super) fn desktop_shortcut(&mut self, ui: &Ui) {
        for spec in commands::SPECS {
            if !spec.command.is_edit()
                && self.command_enabled(spec.command)
                && let Some(chord) = spec.shortcut()
                && ui.input_mut(|input| {
                    let index = input.events.iter().position(|event| matches!(
                        event,
                        egui::Event::Key { pressed: true, modifiers, key, .. }
                            if (modifiers.matches_exact(chord.modifiers) && *key == chord.logical_key)
                                || (spec.command == Command::ZoomIn && *key == egui::Key::Plus
                                    && (modifiers.matches_exact(egui::Modifiers::COMMAND)
                                        || modifiers.matches_exact(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT)))
                    ));
                    if let Some(index) = index {
                        input.events.remove(index);
                    }
                    index.is_some()
                })
            {
                self.invoke_command(spec.command);
                break;
            }
        }
    }

    fn invite_role(&self) -> Option<Role> {
        if self.app.archived() {
            return None;
        }
        self.app
            .group
            .as_ref()?
            .members
            .iter()
            .find(|member| member.me && member.role.manages_channel())
            .map(|member| member.role)
    }

    fn focused_thread(&self) -> Option<&Thread> {
        self.app
            .thread
            .as_ref()
            .filter(|_| composer::has_thread_focus(&self.ctx))
    }

    fn message_target(&self) -> Option<&str> {
        self.focused_thread()
            .and_then(|thread| thread.root.as_deref())
            .or_else(|| self.app.timeline.menu_target())
    }

    fn composer_destination(&self) -> Option<Destination> {
        let stream = self.app.stream.clone()?;
        let reply_to = self
            .app
            .thread
            .as_ref()
            .filter(|_| composer::has_thread_focus(&self.ctx))
            .and_then(|thread| thread.root.clone());
        Some(Destination { stream, reply_to })
    }

    fn watch_target(&self) -> Option<(&str, bool)> {
        if let Some(thread) = self.focused_thread() {
            return thread.watch_target();
        }
        if !self.app.can_watch_timeline() {
            return None;
        }
        let id = self.app.timeline.menu_target()?;
        Some((id, self.app.timeline.is_watched(id)))
    }

    fn nearby(&self, command: Command) -> Option<crate::daemon::Stream> {
        self.app.sidebar.nearby(
            self.app.stream.as_ref(),
            command == Command::PreviousConversation,
            command == Command::NextUnread,
        )
    }

    fn mark_read_target(&self) -> Option<(&Stream, Option<u64>)> {
        let stream = self.app.stream.as_ref()?;
        let page = self.app.timeline.page.as_ref()?;
        let reply = self
            .app
            .thread
            .as_ref()
            .filter(|thread| &thread.key.stream == stream)
            .and_then(|thread| thread.timeline.page.as_ref())
            .and_then(|thread| thread.items.last());
        let position = page
            .items
            .last()
            .into_iter()
            .chain(reply)
            .map(|item| item.position)
            .max();
        // The daemon can find the stream end even if filtering hid the entire latest page.
        if self.app.anchor == Anchor::Latest
            && self.app.timeline.live_end_known()
            && (position.is_some() || page.omitted > 0)
        {
            Some((stream, None))
        } else {
            Some((stream, Some(position?)))
        }
    }
}
