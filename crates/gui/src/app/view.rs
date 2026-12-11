//! Workspace layout and panel rendering.

use airc_api::api::Role;
use egui::{Align, Context, Id, Layout, Panel, RichText, Ui};

use crate::attachment::Destination;
use crate::composer;
use crate::daemon::{Anchor, Detail, Stream};
use crate::dialog::{Content, GrantForm, InviteForm, SubEdit};
use crate::icons::Icon;
use crate::identifiers;
use crate::message;
use crate::panels::{self, NavAction};
use crate::participant;
use crate::previews;
use crate::service::{Choices, PaneAction};
use crate::settings_window::{Shown, WindowAction};
use crate::theme::{
    self, BACKGROUND, BORDER, RAIL, SIDEBAR, TOOLBAR, WARNING, accent, caption, literal,
};
use airc_api::connection::Target;

use super::{Chat, JumpSource, actions::Action};

pub(super) fn compact_activity(width: f32) -> bool {
    width < 910.0
}

pub(super) fn activity_fills_workspace(width: f32) -> bool {
    width < 600.0
}

impl Chat {
    pub(super) fn paint_workspace(&mut self, ui: &mut Ui, ctx: &Context) -> Vec<Action> {
        let mut actions = Vec::new();
        self.top_bar(ui, &mut actions);
        let width = ctx.content_rect().width();
        self.left_navigation(ui, width, &mut actions);
        let activity = self.app.activity.open;
        let wide_inspector = width >= 1020.0;
        if activity {
            self.activity_pane(ui, width, &mut actions);
        }
        let participant = self.app.participant.is_some();
        if !activity && participant && width >= 900.0 {
            // Earlier name kept: egui stores the panel's width under this ID.
            Panel::right("person")
                .exact_size(300.0)
                .resizable(false)
                .frame(theme::panel(SIDEBAR, 13, 12))
                .show(ui, |ui| self.participant_pane(ui, &mut actions));
        }
        // The participant pane takes the place of the thread and the details
        // while it is open.
        if !activity && !participant && self.app.thread.is_some() && width >= 900.0 {
            Panel::right("conversation-thread")
                .default_size((width * 0.32).clamp(320.0, 410.0))
                .size_range(300.0..=width * 0.5)
                .frame(theme::panel(BACKGROUND, 10, 8))
                .show(ui, |ui| self.thread_panel(ui, &mut actions));
        }
        if !activity
            && !participant
            && self.app.thread.is_none()
            && self.app.details_open
            && wide_inspector
        {
            Panel::right("details")
                .exact_size(275.0)
                .resizable(false)
                .frame(theme::panel(SIDEBAR, 13, 12))
                .show(ui, |ui| self.inspector(ui, &mut actions));
        }
        if !activity || !activity_fills_workspace(width) {
            egui::CentralPanel::default()
                .frame(theme::panel(BACKGROUND, 0, 0))
                .show(ui, |ui| self.conversation(ui, &mut actions));
        }
        if !activity && participant && width < 900.0 {
            egui::Window::new("Participant")
                .id(Id::unique("floating-person"))
                .title_bar(false)
                .default_width(300.0)
                .default_height((ctx.content_rect().height() - 96.0).max(360.0))
                .anchor(egui::Align2::RIGHT_TOP, [-12.0, 50.0])
                .show(ctx, |ui| self.participant_pane(ui, &mut actions));
        }
        if !activity && !participant && self.app.thread.is_some() && width < 900.0 {
            egui::Window::new("Thread")
                .id(Id::unique("floating-thread"))
                .title_bar(false)
                .default_width((width - 90.0).clamp(285.0, 425.0))
                .default_height((ctx.content_rect().height() - 96.0).max(360.0))
                .anchor(egui::Align2::RIGHT_TOP, [-12.0, 50.0])
                .show(ctx, |ui| self.thread_panel(ui, &mut actions));
        }
        if !activity
            && !participant
            && self.app.thread.is_none()
            && self.app.details_open
            && !wide_inspector
        {
            egui::Window::new("Channel details")
                .id(Id::unique("floating-inspector"))
                .title_bar(false)
                .default_width(292.0)
                .default_height(420.0)
                .anchor(egui::Align2::RIGHT_TOP, [-12.0, 61.0])
                .show(ctx, |ui| self.inspector(ui, &mut actions));
        }

        let pending = self.app.pending_write.is_some();
        if let Some(dialog) = &mut self.app.modal
            && let Some(action) = dialog.show(ctx, pending)
        {
            actions.push(Action::DialogAction(action));
        }
        if let Some(window) = &mut self.app.settings {
            let local = self.remote.is_none().then_some(&self.paths);
            let alternatives = self.connections.alternatives(local);
            let choices = Choices {
                target: self.remote.as_ref().map_or_else(
                    || Target::local(self.paths.clone()),
                    |tunnel| tunnel.target.clone(),
                ),
                home: self.connections.home(),
                alternatives: &alternatives,
                ssh: &self.connections.ssh,
                pending_write: pending,
                connecting: self.connections.connecting.is_some(),
            };
            let shown = Shown {
                workspace: self.app.workspace.as_ref(),
                face: self.app.own_face.as_ref().map(|(_, face)| face),
                preferences: &self.preferences,
                pending,
                online: self.app.online,
                ignores: self.app.ignores.as_ref(),
                ignore_owners: self.app.ignore_owners.as_ref(),
                known_names: &self.app.known,
                choices,
            };
            for action in window.show(ctx, &shown) {
                actions.push(match action {
                    WindowAction::Close | WindowAction::Daemon(PaneAction::Close) => {
                        Action::CloseSettings
                    }
                    WindowAction::Profile(action) => Action::Profile(action),
                    WindowAction::ReadIgnores => Action::ReadIgnores,
                    WindowAction::SetIgnore(scope, active) => Action::SetIgnore(scope, active),
                    WindowAction::IssueContact => Action::Dialog(Content::IssueContact),
                    WindowAction::Daemon(PaneAction::Reconnect) => Action::Reconnect,
                    WindowAction::Daemon(PaneAction::Switch(path)) => Action::SwitchDaemon(path),
                    WindowAction::Daemon(PaneAction::ConnectSsh(profile)) => {
                        Action::ConnectSsh(profile)
                    }
                    WindowAction::Daemon(PaneAction::AddDirectPeer(address)) => {
                        Action::AddDirectPeer(address, false)
                    }
                    WindowAction::Daemon(PaneAction::RetryPeer(address)) => {
                        Action::AddDirectPeer(address, true)
                    }
                    WindowAction::Daemon(PaneAction::RevokeMailbox(mailbox)) => {
                        Action::Dialog(crate::dialog::Content::RevokeMailbox(mailbox))
                    }
                    WindowAction::Daemon(PaneAction::EditMailbox(mailbox)) => {
                        let address = mailbox.addr.clone();
                        let key = mailbox.key.clone().unwrap_or_default();
                        Action::Dialog(crate::dialog::Content::EditMailbox {
                            mailbox,
                            address,
                            key,
                        })
                    }
                    WindowAction::Daemon(PaneAction::WithdrawMailbox(mailbox)) => {
                        Action::Dialog(crate::dialog::Content::WithdrawMailbox(mailbox))
                    }
                    WindowAction::Daemon(PaneAction::RetryMailbox(mailbox)) => {
                        Action::RetryMailbox {
                            channel: mailbox.channel,
                            addr: mailbox.addr,
                        }
                    }
                });
            }
        }
        if self.app.modal.is_none()
            && self.app.settings.is_none()
            && let Some(action) = self
                .app
                .finder
                .show(ctx, self.app.jumping(JumpSource::Search))
        {
            actions.push(Action::Finder(action));
        }
        if let Some(patch) = &mut self.app.patch
            && patch.show(ctx)
        {
            self.app.patch = None;
        }
        if let Some((message, opening)) = &mut self.app.reaction_menu {
            let choice = egui::Modal::new(Id::unique("menu-reaction")).show(ctx, |ui| {
                crate::emoji::picker::contents(
                    ui,
                    Id::unique("menu-emoji"),
                    std::mem::take(opening),
                )
            });
            if let Some(emoji) = choice.inner {
                actions.push(Action::Message(message::Action::React {
                    id: message.clone(),
                    emoji,
                    active: true,
                }));
                self.app.reaction_menu = None;
            } else if choice.should_close() {
                self.app.reaction_menu = None;
            }
        }
        for request in self.app.activity.take_faces() {
            self.request_face(request);
        }
        actions
    }

    fn activity_pane(&mut self, ui: &mut Ui, width: f32, actions: &mut Vec<Action>) {
        let left_width = panels::RAIL_WIDTH + if compact_activity(width) { 0.0 } else { 237.0 };
        let panel = Panel::right("activity-pane");
        let panel = if activity_fills_workspace(width) {
            panel.exact_size((width - left_width - 4.0).max(110.0))
        } else {
            let max = (width - left_width - 280.0).clamp(290.0, 490.0);
            panel
                .default_size((width * 0.36).clamp(290.0, max))
                .size_range(290.0..=max)
        };
        panel.frame(theme::panel(SIDEBAR, 11, 10)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Activity").strong().size(18.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if Icon::Close
                        .button(
                            ui,
                            Id::unique("close-activity"),
                            "Close Activity",
                            true,
                            false,
                        )
                        .clicked()
                    {
                        actions.push(Action::CloseActivity);
                    }
                });
            });
            if !self.app.online {
                ui.label(caption("Connect to the daemon to view Activity."));
                return;
            }
            if let Some(selection) = self.app.activity.show(
                ui,
                self.app.jumping(JumpSource::Activity),
                &self.app.known,
                self.preferences.pictures.then_some(&self.app.faces),
            ) {
                use crate::activity::Selection;
                actions.push(match selection {
                    Selection::Open(target) => Action::OpenActivity(target),
                    Selection::MarkRead(event) => Action::MarkActivityRead(event),
                });
            }
        });
    }

    fn left_navigation(&mut self, ui: &mut Ui, width: f32, actions: &mut Vec<Action>) {
        Panel::left("workspace-rail")
            .exact_size(panels::RAIL_WIDTH)
            .resizable(false)
            .frame(theme::panel(RAIL, 6, 9))
            .show(ui, |ui| {
                if let Some(action) = panels::rail(
                    ui,
                    (!self.app.later.open && !self.app.activity.open).then_some(self.app.scope),
                    self.app.sidebar.unread(),
                    (self.app.activity.open, self.app.activity.unread()),
                    (self.app.later.open, self.app.later.due()),
                    self.app.online,
                    self.app.workspace.as_ref().map(|workspace| {
                        (
                            workspace.identity.identity.as_str(),
                            workspace
                                .profile
                                .card
                                .as_ref()
                                .map(|card| card.display_name.as_str()),
                        )
                    }),
                ) {
                    actions.push(Action::Rail(action));
                }
            });
        if self.app.activity.open && compact_activity(width) {
            return;
        }
        Panel::left("channels")
            .exact_size(if width < 860.0 { 186.0 } else { 237.0 })
            .resizable(false)
            .frame(theme::panel(SIDEBAR, 10, 13))
            .show(ui, |ui| {
                if self.app.later.open {
                    ui.label(RichText::new("Later").strong().size(18.0));
                    ui.add_space(10.0);
                    let labels = crate::later::Labels {
                        channels: self.app.channels(),
                        dms: &self.app.dm_labels,
                        names: &self.app.names,
                    };
                    if let Some(action) = self.app.later.show(ui, &labels) {
                        actions.push(Action::Later(action));
                    }
                    return;
                }
                panels::sidebar_title(ui, self.app.scope);
                if panels::filter_field(
                    ui,
                    &mut self.app.filter,
                    self.app.modal.is_none() && !self.app.finder.open,
                ) {
                    self.app.rebuild_sidebar();
                }
                ui.add_space(11.0);
                let listed = self.app.listed_stream();
                let can_ignore = self.app.online && self.app.pending_write.is_none();
                if let Some(action) = self.app.sidebar.show(
                    ui,
                    listed.as_ref(),
                    self.app.online,
                    can_ignore,
                    crate::ignores::known(&self.app.ignores),
                ) {
                    actions.push(Action::Navigation(action));
                }
            });
    }

    fn participant_pane(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let Some(view) = &self.app.participant else {
            return;
        };
        let face = view
            .profile
            .as_ref()
            .and_then(|profile| profile.card.as_ref())
            .and_then(|card| card.avatar.as_ref())
            .filter(|_| self.preferences.pictures)
            .and_then(|avatar| self.app.faces.get(&avatar.token));
        if self.app.online
            && let Some(group) = &self.app.group
            && let Some(actor) = group.members.iter().find(|member| member.me)
            && let Some(member) = group
                .members
                .iter()
                .find(|member| member.identity == view.identity)
            && panels::may_change_role(actor, member)
            && ui.button("Change role…").clicked()
        {
            let name = self
                .app
                .known
                .get(&view.identity)
                .cloned()
                .unwrap_or_else(|| crate::theme::short(&view.identity).to_owned());
            actions.push(Action::Info(panels::InfoAction::ChangeRole {
                member: member.clone(),
                actor: actor.role,
                name,
            }));
        }
        if let Some(action) = participant::pane(ui, view, face) {
            actions.push(Action::Participant(action));
        }
    }

    fn thread_panel(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let can_write = self.app.can_write();
        let people = self.app.people();
        let revise = self.app.revise_permissions();
        if let Some(thread) = &mut self.app.thread {
            thread.revise = revise;
            let draft = thread.root.as_ref().map(|root| {
                self.app
                    .drafts
                    .entry(Destination {
                        stream: thread.key.stream.clone(),
                        reply_to: Some(root.clone()),
                    })
                    .or_default()
            });
            let ignores = crate::ignores::known(&self.app.ignores)
                .filter(|_| self.app.online && self.app.pending_write.is_none());
            if let Some(action) = thread.show(
                ui,
                &self.app.names,
                &people,
                draft,
                can_write,
                self.app.pending_write.is_some(),
                ignores,
                &mut self.app.previews,
            ) {
                actions.push(Action::Thread(action));
            }
        }
    }

    fn top_bar(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        // On macOS the window has no title bar: its controls sit at the
        // toolbar's left edge.
        let margin = if cfg!(target_os = "macos") { 4 } else { 7 };
        Panel::top("toolbar")
            .frame(theme::panel(TOOLBAR, 14, margin))
            .show(ui, |ui| {
                let bar = ui.max_rect().expand2(egui::vec2(14.0, f32::from(margin)));
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 26.0),
                    egui::Sense::hover(),
                );
                // Empty toolbar moves and zooms the window, as a title bar
                // would. Controls added after it take their own clicks.
                let sense = if cfg!(target_os = "macos") {
                    egui::Sense::click_and_drag()
                } else {
                    egui::Sense::hover()
                };
                let handle = ui.interact(bar, Id::unique("toolbar-drag"), sense);
                if handle.drag_started_by(egui::PointerButton::Primary) {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if handle.double_clicked() {
                    let zoomed = ui.input(|input| input.viewport().maximized == Some(true));
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Maximized(!zoomed));
                }
                if crate::finder::search_button(ui, rect) {
                    actions.push(Action::OpenSearch);
                }
                // The status button ends short of the window's edge.
                let status = rect.with_max_x(rect.max.x - 6.0);
                let chip = match &self.remote {
                    Some(tunnel) => panels::Chip {
                        name: tunnel.profile.name.clone(),
                        location: crate::daemon_label::SSH,
                        detail: tunnel.profile.host.clone(),
                    },
                    None => panels::Chip {
                        name: crate::daemon_label::local_name(
                            &self.paths.dir,
                            self.connections.home(),
                        ),
                        location: crate::daemon_label::THIS_COMPUTER,
                        detail: self.paths.dir.to_string_lossy().into_owned(),
                    },
                };
                let presence = crate::daemon_label::Presence::of(
                    self.app.online,
                    self.remote.is_some(),
                    self.connections.connecting.is_some(),
                );
                let status = panels::status(ui, status, presence, &chip);
                if status.clicked() {
                    actions.push(Action::Daemon);
                }
                if self.command_enabled(crate::commands::Command::SwitchDaemon) {
                    self.daemon_switcher(&status, actions);
                }
                let chip = status.rect;
                // The notices button sits before the status button.
                let status = self
                    .app
                    .workspace
                    .as_ref()
                    .filter(|_| self.app.online)
                    .map(|workspace| &workspace.identity);
                let release = crate::update_check::Release::newer(ui.ctx());
                let pending = self
                    .app
                    .notices
                    .pending(crate::notices::current(status, release.as_deref()));
                let button = egui::Rect::from_center_size(
                    egui::pos2(chip.left() - 6.0 - 14.0, rect.center().y),
                    egui::vec2(28.0, 22.0),
                );
                match self.app.notices.show(ui, button, &pending) {
                    Some(crate::notices::Open::Peers) => actions.push(Action::PeerVersions),
                    Some(crate::notices::Open::Daemon) => actions.push(Action::Daemon),
                    None => {}
                }
            });
    }

    fn daemon_switcher(&self, status: &egui::Response, actions: &mut Vec<Action>) {
        let open = status
            .secondary_clicked()
            .then_some(egui::SetOpenCommand::Toggle);
        egui::Popup::menu(status).open_memory(open).show(|ui| {
            let active = self.remote.is_none().then_some(&self.paths);
            for path in self.connections.alternatives(active) {
                let label = crate::daemon_label::local_name(&path, self.connections.home());
                if ui
                    .button(format!("{} · This computer", literal(&label, false)))
                    .on_hover_text(literal(&path.display().to_string(), false))
                    .clicked()
                {
                    actions.push(Action::SwitchDaemon(path));
                    ui.close();
                }
            }
            for remote in self.connections.ssh.iter().take(8) {
                let attached = self
                    .remote
                    .as_ref()
                    .is_some_and(|tunnel| tunnel.profile.name == remote.name);
                if ui
                    .add_enabled(
                        !attached,
                        egui::Button::new(format!("{} · SSH", literal(&remote.name, false))),
                    )
                    .on_hover_text(literal(&remote.host, false))
                    .clicked()
                {
                    actions.push(Action::ConnectSsh(remote.clone()));
                    ui.close();
                }
            }
            ui.separator();
            if ui.button("Other daemons…").clicked() {
                actions.push(Action::OtherDaemons);
                ui.close();
            }
        });
    }

    fn inspector(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let (loading, error) = match self.app.inspector.tab {
            Detail::Members => (self.group_poll.busy, self.app.group_error.as_deref()),
            _ => (
                self.detail_poll.busy || self.app.details.is_none(),
                self.app.detail_error.as_deref(),
            ),
        };
        if let Some(action) = self.app.inspector.show(ui, loading, error, self.app.online) {
            actions.push(Action::Info(action));
        }
    }

    fn conversation(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let Some(stream) = self.app.stream.clone() else {
            if self.app.connection_error.is_some() {
                let reason = if self.remote.is_some() {
                    "Check the remote daemon or reconnect from Connections."
                } else {
                    "Start the daemon to open your workspace."
                };
                panels::empty(ui, "The daemon is offline", reason);
                ui.add_space(10.0);
                ui.vertical_centered(|ui| {
                    if ui.button("Show daemon").clicked() {
                        actions.push(Action::Daemon);
                    }
                });
            } else if self.app.online {
                panels::empty(
                    ui,
                    "Open a conversation",
                    "Create a channel or join with an invitation.",
                );
                ui.add_space(14.0);
                let (create, join) =
                    panels::centered_actions(ui, "Create channel", "Join a channel");
                if create {
                    actions.push(Action::Navigation(NavAction::Create));
                }
                if join {
                    actions.push(Action::Navigation(NavAction::Join));
                }
                if let Some((note, error)) = &self.app.note {
                    ui.add_space(10.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(note).color(if *error {
                            WARNING
                        } else {
                            accent()
                        }));
                    });
                }
            } else {
                panels::empty(
                    ui,
                    "Connecting to the daemon",
                    "Opening the local workspace…",
                );
            }
            return;
        };

        let sub = self.app.subchannel();
        let archived = sub.is_some_and(|sub| sub.archived);
        let people = self.app.people();
        let member = self
            .app
            .group
            .as_ref()
            .and_then(|group| group.members.iter().find(|m| m.me));
        let role = member.map(|member| member.role);
        let group = self.app.is_group();
        let can_write = self.app.can_write();
        let channel_title = self.app.channel_title();
        let heading = sub.map_or_else(
            || channel_title.clone(),
            |sub| {
                format!(
                    "{channel_title}  /  {}",
                    panels::sub_title(sub).replace('.', "  /  ")
                )
            },
        );
        let destination = sub.map_or(channel_title.as_str(), |sub| {
            sub.path.as_deref().unwrap_or(sub.name.as_str())
        });
        let destination = literal(destination, false);
        let hint = if group {
            format!("Message #{destination}")
        } else {
            format!("Message {destination}")
        };
        self.header(ui, &stream, &heading, role, actions);

        Panel::bottom("compose")
            .show_separator_line(false)
            .frame(theme::panel(BACKGROUND, composer::PANE_INSET, 12))
            .show(ui, |ui| {
                let reply_disabled = if !self.app.online {
                    "Connect to the daemon to send messages."
                } else if archived {
                    "This sub-channel is archived."
                } else if role == Some(Role::Reader) {
                    "You have read-only access."
                } else if group && member.is_none() {
                    "Posting is available after your membership syncs."
                } else {
                    "This conversation is read only."
                };
                let destination = Destination {
                    stream: stream.clone(),
                    reply_to: None,
                };
                let draft = self.app.drafts.entry(destination.clone()).or_default();
                let enabled = can_write && self.app.pending_write.is_none();
                let focus = std::mem::take(&mut self.app.focus_composer);
                if let Some(action) = composer::show(
                    ui,
                    draft,
                    &people,
                    enabled,
                    can_write,
                    &hint,
                    reply_disabled,
                    focus,
                    Id::unique("send-message"),
                ) {
                    actions.push(Action::Composer(destination, action));
                }
            });

        // Offline, every request fails for the one reason the banner gives.
        if !self.app.online && self.app.connection_error.is_some() {
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(19, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(
                                "The daemon is offline. Nothing is sent or received until \
                                 it runs.",
                            )
                            .color(WARNING),
                        );
                        if ui.button("Show daemon").clicked() {
                            actions.push(Action::Daemon);
                        }
                    });
                });
        }
        if self.app.online
            && let Some(channel) = self.app.channel()
            && let Some(stage) = channel.join_stage
        {
            ui.label(caption(stage.message()));
        }
        self.boundary_bar(ui, actions);
        if matches!(self.app.anchor, Anchor::Detached(_)) {
            ui.label(caption(
                "Surrounding history is unavailable on this device.",
            ));
        }
        if let Some(error) = self.app.page_error.as_ref().filter(|_| self.app.online) {
            ui.label(RichText::new(error).color(WARNING));
        }
        if let Some((note, error)) = &self.app.note
            && ui
                .horizontal(|ui| {
                    ui.label(RichText::new(note).color(if *error { WARNING } else { accent() }));
                    ui.button("Dismiss").clicked()
                })
                .inner
        {
            self.app.note = None;
        }

        if self
            .app
            .timeline
            .page
            .as_ref()
            .is_none_or(|page| page.items.is_empty())
        {
            let (title, description) = if self.app.page_error.is_some() {
                ("History unavailable", "The view will retry automatically.")
            } else if self.app.timeline.page.is_none() {
                ("Loading conversation", "Waiting for the daemon…")
            } else if self.app.anchor != Anchor::Latest {
                (
                    "No messages on this page",
                    "Use Back to latest to return to the conversation.",
                )
            } else {
                (
                    "No messages yet",
                    "Messages in this conversation appear here.",
                )
            };
            panels::empty(ui, title, description);
            return;
        }
        let can = message::Permissions {
            write: can_write,
            watch: self.app.can_watch_timeline(),
            unread: self.app.online,
            revising: self.app.revise_permissions(),
            ignores: crate::ignores::known(&self.app.ignores)
                .filter(|_| self.app.online && self.app.pending_write.is_none())
                .map(|list| crate::ignores::InChannel {
                    list,
                    channel: &stream.channel,
                }),
        };
        let previews = previews::View {
            cache: &mut self.app.previews,
            channel: &stream.channel,
        };
        let pane = ui.available_rect_before_wrap();
        if let Some(action) = self.app.timeline.show(
            ui,
            &self.app.names,
            can,
            composer::PANE_INSET,
            Some(previews),
        ) {
            actions.push(Action::Message(action));
        }
        if self.app.anchor == Anchor::Latest
            && self.app.timeline.below
            && crate::timeline::latest_button(ui, pane).clicked()
        {
            actions.push(Action::Latest);
        }
        self.app.timeline.watched = self.app.online
            && self.app.anchor == Anchor::Latest
            && self.app.held_unread.is_none()
            && self.app.pending_jump.is_none()
            && self.app.timeline.at_end
            && self.app.modal.is_none()
            && !self.app.finder.open
            && ui.input(|input| input.focused);
        if self.app.timeline.watched
            && let Some(page) = &self.app.timeline.page
            && let Some(last) = page.items.last()
            && last.position > page.cursor
        {
            actions.push(Action::Ack(last.position));
        }
    }

    /// The certified boundary of the open channel: where its conversation
    /// continues or came from, a dispute, keys not yet received, and this
    /// identity's messages that arrived after the boundary.
    fn boundary_bar(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let Some(boundary) = self.app.boundary() else {
            return;
        };
        let color = if boundary.accepts_messages() {
            accent()
        } else {
            WARNING
        };
        let pending = self
            .app
            .group
            .as_ref()
            .and_then(|group| group.pending.clone())
            .filter(|(_, items)| !items.is_empty());
        let can_resend = self.app.online
            && self.app.pending_write.is_none()
            && !matches!(boundary, crate::succession::Boundary::Disputed);
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(19, 6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(boundary.text()).color(color));
                    if let Some((label, channel)) = boundary.link()
                        && ui.link(label).clicked()
                    {
                        actions.push(Action::Navigation(NavAction::Select(Stream::main(
                            channel.to_owned(),
                        ))));
                    }
                });
                if let Some((source, items)) = pending {
                    ui.label(caption(format!(
                        "{} of your messages arrived after the boundary and were not \
                         accepted.",
                        items.len()
                    )));
                    for item in items {
                        ui.horizontal(|ui| {
                            let text = item.text.as_str();
                            ui.label(literal(&short_text(text), false));
                            if ui
                                .add_enabled(can_resend, egui::Button::new("Resend"))
                                .on_hover_text("Write this message again after the boundary")
                                .clicked()
                            {
                                actions.push(Action::Resend(source.clone(), item.id.clone()));
                            }
                        });
                    }
                }
            });
    }

    fn header(
        &self,
        ui: &mut egui::Ui,
        stream: &Stream,
        heading: &str,
        role: Option<Role>,
        actions: &mut Vec<Action>,
    ) {
        let is_group = self.app.is_group();
        let sub = self.app.subchannel();
        let online = self.app.online;
        let ignored = online
            .then(|| {
                self.app
                    .timeline
                    .ignored_chat_control(self.app.include_ignored)
            })
            .flatten();
        theme::panel(BACKGROUND, 19, 10).show(ui, |ui| {
            let width = ui.available_width();
            ui.allocate_ui_with_layout(
                egui::vec2(width, 36.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    let icon = if sub.is_some() {
                        Icon::Branch
                    } else if is_group {
                        Icon::Channel
                    } else {
                        Icon::Direct
                    };
                    let (bounds, _) =
                        ui.allocate_exact_size(egui::vec2(24.0, 30.0), egui::Sense::hover());
                    icon.paint(ui.painter(), bounds.center(), 20.0, theme::MUTED);
                    let controls =
                        u8::from(is_group) + u8::from(online) + u8::from(ignored.is_some());
                    let controls_width = f32::from(controls) * (30.0 + ui.spacing().item_spacing.x);
                    ui.allocate_ui_with_layout(
                        egui::vec2((ui.available_width() - controls_width).max(40.0), 30.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.add(
                                egui::Label::new(identifiers::styled(
                                    heading,
                                    egui::FontId::new(20.0, theme::bold_family()),
                                    theme::TEXT,
                                ))
                                .truncate(),
                            )
                            .on_hover_ui(|ui| {
                                ui.label(identifiers::label(heading, 12.0, theme::TEXT));
                            })
                        },
                    );
                    if controls != 0 {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let label = if self.app.details_open {
                                "Hide channel details"
                            } else {
                                "Show channel details"
                            };
                            if is_group
                                && Icon::Details
                                    .button(
                                        ui,
                                        Id::unique("conversation-details"),
                                        label,
                                        true,
                                        self.app.details_open,
                                    )
                                    .clicked()
                            {
                                actions.push(Action::Details);
                            }
                            if online {
                                Icon::More.menu(
                                    ui,
                                    Id::unique("conversation-options"),
                                    if is_group {
                                        "Channel actions"
                                    } else {
                                        "Conversation actions"
                                    },
                                    // Always shown: a control that waits
                                    // for the pointer takes no press from
                                    // an accessibility client.
                                    true,
                                    |ui| {
                                        // What this identity reads, then who
                                        // takes part, then the sub-channels,
                                        // then the channel's own settings.
                                        let channel = is_group && role.is_some();
                                        if Icon::Unread
                                            .menu_item(ui, "Jump to first unread")
                                            .clicked()
                                        {
                                            actions.push(Action::FirstUnread);
                                            ui.close();
                                        }
                                        let muted = self.muted(stream);
                                        if channel
                                            && panels::mute_notifications_item(
                                                ui,
                                                muted,
                                                self.app.muted.lists(stream),
                                            )
                                        {
                                            actions.push(Action::Navigation(NavAction::Mute(
                                                stream.clone(),
                                                !muted,
                                            )));
                                            ui.close();
                                        }
                                        if Icon::EyeOff.menu_item(ui, "Ignored chat…").clicked() {
                                            actions.push(Action::OpenIgnores);
                                            ui.close();
                                        }
                                        if !channel {
                                            return;
                                        }
                                        let manager = role.filter(|role| role.manages_channel());
                                        let actor = self.app.group.as_ref().and_then(|group| {
                                            group
                                                .members
                                                .iter()
                                                .find(|member| member.me)
                                                .map(|actor| (group, actor))
                                        });
                                        ui.separator();
                                        if let Some(role) = manager {
                                            if Icon::PersonAdd
                                                .menu_item(ui, "Invite participants…")
                                                .clicked()
                                            {
                                                actions.push(Action::Dialog(Content::Invite(
                                                    InviteForm::new(
                                                        stream.channel.clone(),
                                                        role == Role::Admin,
                                                    ),
                                                )));
                                                ui.close();
                                            }
                                            if Icon::ShieldCheck
                                                .menu_item(ui, "Grant access…")
                                                .clicked()
                                            {
                                                actions.push(Action::Dialog(Content::Grant(
                                                    GrantForm::new(stream.channel.clone(), role),
                                                )));
                                                ui.close();
                                            }
                                        }
                                        if let Some((group, actor)) = actor
                                            && actor.issuer.is_none()
                                            && Icon::Person.menu_item(ui, "Helpers…").clicked()
                                        {
                                            actions.push(Action::Dialog(Content::Helpers(
                                                crate::dialog::Helpers::new(
                                                    stream.channel.clone(),
                                                    actor,
                                                    &group.members,
                                                    group.renewable_helpers.clone(),
                                                ),
                                            )));
                                            ui.close();
                                        }
                                        if Icon::Key
                                            .menu_item(ui, "Request channel keys…")
                                            .clicked()
                                        {
                                            actions.push(Action::Dialog(Content::RequestKeys {
                                                channel: stream.channel.clone(),
                                            }));
                                            ui.close();
                                        }
                                        ui.separator();
                                        if manager.is_some()
                                            && Icon::Branch
                                                .menu_item(ui, "Create sub-channel here…")
                                                .clicked()
                                        {
                                            actions.push(Action::Dialog(Content::CreateSub {
                                                stream: stream.clone(),
                                                name: String::new(),
                                                description: String::new(),
                                            }));
                                            ui.close();
                                        }
                                        if Icon::Feed
                                            .menu_item(ui, "Follow sub-channels…")
                                            .clicked()
                                            && let Some(form) = self.app.subscriptions()
                                        {
                                            actions
                                                .push(Action::Dialog(Content::Subscriptions(form)));
                                            ui.close();
                                        }
                                        if manager.is_some()
                                            && let Some(sub) = sub
                                        {
                                            for (icon, label, edit) in [
                                                (
                                                    Icon::Pencil,
                                                    "Rename sub-channel…",
                                                    SubEdit::Name(sub.name.clone()),
                                                ),
                                                (
                                                    Icon::Pencil,
                                                    "Edit description…",
                                                    SubEdit::Description(sub.description.clone()),
                                                ),
                                                (
                                                    if sub.archived {
                                                        Icon::RestoreArchive
                                                    } else {
                                                        Icon::Archive
                                                    },
                                                    if sub.archived {
                                                        "Reopen…"
                                                    } else {
                                                        "Archive…"
                                                    },
                                                    SubEdit::Archive(!sub.archived),
                                                ),
                                            ] {
                                                if icon.menu_item(ui, label).clicked() {
                                                    actions.push(Action::Dialog(
                                                        Content::edit_sub(
                                                            stream.channel.clone(),
                                                            sub,
                                                            edit,
                                                        ),
                                                    ));
                                                    ui.close();
                                                }
                                            }
                                        }
                                        if let Some((group, actor)) = actor
                                            && actor.role == Role::Admin
                                        {
                                            ui.separator();
                                            if Icon::Gear
                                                .menu_item(ui, "Channel settings…")
                                                .clicked()
                                            {
                                                let forge = match sub {
                                                    Some(sub) => sub.forge.clone(),
                                                    None => self
                                                        .app
                                                        .channel()
                                                        .and_then(|channel| channel.forge.clone()),
                                                };
                                                actions.push(Action::Dialog(
                                                    Content::ChannelSettings(
                                                        crate::dialog::ChannelSettings::new(
                                                            stream.clone(),
                                                            heading.to_owned(),
                                                            group.policy.clone(),
                                                            forge,
                                                        ),
                                                    ),
                                                ));
                                                ui.close();
                                            }
                                        }
                                    },
                                );
                            }
                            if let Some((icon, label)) = &ignored
                                && icon
                                    .button(
                                        ui,
                                        Id::unique("conversation-ignored"),
                                        label,
                                        true,
                                        self.app.include_ignored,
                                    )
                                    .clicked()
                            {
                                actions.push(Action::ShowIgnored);
                            }
                        });
                    }
                },
            );
            if let Some(sub) = sub
                && (sub.archived || !sub.description.is_empty())
            {
                ui.horizontal(|ui| {
                    if sub.archived {
                        ui.label(caption("Archived"));
                    }
                    if !sub.description.is_empty() {
                        ui.add(
                            egui::Label::new(caption(literal(&sub.description, false))).truncate(),
                        )
                        .on_hover_text(literal(&sub.description, true));
                    }
                });
            }
            let older = self
                .app
                .timeline
                .page
                .as_ref()
                .is_some_and(|page| page.older);
            if older || self.app.anchor != Anchor::Latest {
                ui.horizontal(|ui| {
                    if older && ui.button("Load earlier messages").clicked() {
                        actions.push(Action::Earlier);
                    }
                    if self.app.anchor != Anchor::Latest {
                        if self.app.newer && ui.button("Newer").clicked() {
                            actions.push(Action::Newer);
                        }
                        if ui.button("Back to latest").clicked() {
                            actions.push(Action::Latest);
                        }
                    }
                });
            }
        });
        let (line, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
        ui.painter().rect_filled(line, 0.0, BORDER);
    }
}

/// The first line of a pending message, at most 80 characters.
fn short_text(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    match line.char_indices().nth(80) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line.to_owned(),
    }
}
