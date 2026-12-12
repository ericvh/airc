//! Workspace layout and panel rendering.

use airc_api::api::Role;
use egui::{Align, Context, Id, Layout, Panel, RichText, Ui};

use crate::attachment::Destination;
use crate::channel_window::Pane as ChannelPane;
use crate::composer;
use crate::daemon::{Anchor, Detail, Stream};
use crate::dialog::Content;
use crate::icons::Icon;
use crate::message;
use crate::panels::{self, NavAction};
use crate::participant;
use crate::previews;
use crate::service::{Choices, PaneAction};
use crate::settings_window::{Shown, WindowAction};
use crate::theme::{self, BACKGROUND, RAIL, SIDEBAR, TOOLBAR, WARNING, accent, caption, literal};
use crate::widgets::{ConversationHeader, HeaderAction};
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
        self.app.timeline.watched = false;
        if let Some(thread) = &mut self.app.thread {
            thread.timeline.watched = false;
        }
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
                .show(ui, |ui| self.thread_panel(ui, &mut actions, true));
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
                .show(ctx, |ui| self.thread_panel(ui, &mut actions, false));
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

        if self.app.introductions.open
            && let Some(workspace) = &self.app.workspace
        {
            self.app.introductions.show(
                ctx,
                workspace,
                &self.app.names,
                self.app.online && self.app.pending_write.is_none(),
                &mut actions,
            );
        }
        // Wide and narrow layouts paint the two timelines in opposite orders.
        if self.app.timeline.watched
            && let Some(page) = &self.app.timeline.page
            && let Some(last) = page.items.last()
            && let Some(stream) = &self.app.stream
        {
            let mut position = last.position.max(page.cursor);
            if let Some(thread) = &self.app.thread
                && thread.key.stream == *stream
            {
                position = thread.read_through(position);
            }
            if position > page.cursor {
                actions.push(Action::Ack(stream.clone(), position));
            }
        }

        let pending = self.app.pending_write.is_some();
        let forge = self.forge_in_effect();
        let can_read_guide = self.guide_identity().is_some();
        let archived = self.app.archived();
        if let Some(window) = &mut self.app.channel_window {
            let stream = window.stream().clone();
            let shown = crate::channel_window::Shown {
                group: self.app.group.as_ref().filter(|_| {
                    self.app.stream.as_ref() == Some(&stream)
                        && (!window.shows_guide() || can_read_guide)
                }),
                forge: forge.as_ref(),
                muted: self.app.muted.mutes(&stream),
                mute_listed: self.app.muted.lists(&stream),
                pending: pending || window.lifecycle_pending(),
                archived: archived && self.app.stream.as_ref() == Some(&stream),
            };
            for action in window.show(ctx, &shown) {
                actions.push(Action::Channel(action));
            }
        }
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
                mute_import: self.mutes.import_view(),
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
                    WindowAction::ImportMutes => Action::ImportMutes,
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
                if let Some(page) = self
                    .app
                    .workspace
                    .as_ref()
                    .and_then(|w| w.introductions.as_ref())
                    && (self.app.scope == super::Scope::Direct
                        || !page.requests.is_empty()
                        || !page.outgoing.is_empty()
                        || !page.handoffs.is_empty()
                        || !page.outcomes.is_empty()
                        || page.next.is_some())
                {
                    self.app.introductions.sidebar(ui, page);
                }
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

    fn thread_panel(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>, docked: bool) {
        let can_write = self.app.can_write();
        let people = self.app.people();
        let revise = self.app.revise_permissions();
        if let Some(thread) = &mut self.app.thread {
            thread.timeline.set_docked_thread(docked);
            thread.revise = revise;
            if let Some(page) = &mut thread.timeline.page
                && let Some(main) = &self.app.timeline.page
            {
                page.cursor = main.cursor;
            }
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
                self.app.channel_window.is_some() || self.app.settings.is_some(),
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
        let group_archived = self.app.archived();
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

        let direct_peer = self.app.channel().and_then(|ch| ch.peer.clone());
        Panel::bottom("compose")
            .show_separator_line(false)
            .frame(theme::panel(BACKGROUND, composer::PANE_INSET, 12))
            .show(ui, |ui| {
                if self.app.online
                    && let Some(page) = self
                        .app
                        .workspace
                        .as_ref()
                        .and_then(|w| w.introductions.as_ref())
                    && let Some(pair) = &page.suggestion
                    && direct_peer.as_ref() == Some(&pair[1])
                {
                    super::introductions::suggest(ui, &self.app.names, pair, actions);
                }
                let reply_disabled = if !self.app.online {
                    "Connect to the daemon to send messages."
                } else if group_archived {
                    "This channel is archived."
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
                    can_write && group && stream.sub.is_none(),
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
            && (channel.join_stage.is_some() || channel.can_cancel_join)
        {
            ui.horizontal_wrapped(|ui| {
                if let Some(stage) = channel.join_stage {
                    ui.label(caption(stage.message()));
                }
                if channel.can_cancel_join
                    && ui
                        .add_enabled(
                            self.app.pending_write.is_none(),
                            egui::Button::new("Cancel join"),
                        )
                        .clicked()
                {
                    actions.push(Action::CancelJoin(channel.channel.clone()));
                }
            });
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
            toolbar_blocked: self.app.channel_window.is_some() || self.app.settings.is_some(),
            write: can_write,
            request_task: can_write && group && self.app.pending_write.is_none(),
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
            && !self.app.archived()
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
        let icon = if sub.is_some() {
            Icon::Branch
        } else if is_group {
            Icon::Channel
        } else {
            Icon::Direct
        };
        let showing = self.app.include_ignored;
        let header = ConversationHeader {
            title: heading,
            icon,
            details_open: is_group.then_some(self.app.details_open),
            online: self.app.online,
            ignored: self
                .app
                .timeline
                .ignored_chat_control(showing)
                .map(|(icon, label)| (icon, label, showing)),
        };
        match header.show(ui, |ui| self.conversation_menu(ui, stream, role, actions)) {
            Some(HeaderAction::Details) => actions.push(Action::Details),
            Some(HeaderAction::ShowIgnored) => actions.push(Action::ShowIgnored),
            None => {}
        }

        let info = sub.filter(|sub| sub.archived || !sub.description.is_empty());
        let older = self
            .app
            .timeline
            .page
            .as_ref()
            .is_some_and(|page| page.older);
        let history = older || self.app.anchor != Anchor::Latest;
        if info.is_none() && !history {
            return;
        }
        theme::panel(BACKGROUND, 19, 3).show(ui, |ui| {
            if let Some(sub) = info {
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
            if history {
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
    }

    fn conversation_menu(
        &self,
        ui: &mut Ui,
        stream: &Stream,
        role: Option<Role>,
        actions: &mut Vec<Action>,
    ) {
        // What this identity reads, then who
        // takes part, then the sub-channels,
        // then the channel's own settings.
        let channel = self.app.is_group() && role.is_some();
        if Icon::Unread.menu_item(ui, "Jump to first unread").clicked() {
            actions.push(Action::FirstUnread);
            ui.close();
        }
        let muted = self.muted(stream);
        if channel && panels::mute_notifications_item(ui, muted, self.app.muted.lists(stream)) {
            actions.push(Action::Navigation(NavAction::Mute(stream.clone(), !muted)));
            ui.close();
        }
        if Icon::EyeOff.menu_item(ui, "Ignored chat…").clicked() {
            actions.push(Action::OpenIgnores);
            ui.close();
        }
        if !channel {
            return;
        }
        ui.separator();
        if !self.app.archived()
            && role.is_some_and(|role| role.manages_channel())
            && Icon::PersonAdd
                .menu_item(ui, "Invite participants…")
                .clicked()
        {
            actions.push(Action::OpenChannel(ChannelPane::Invitations));
            ui.close();
        }
        if Icon::Feed.menu_item(ui, "Follow sub-channels…").clicked() {
            actions.push(Action::OpenChannel(ChannelPane::Following));
            ui.close();
        }
        if Icon::Info.menu_item(ui, "Channel guide…").clicked() {
            actions.push(Action::OpenChannel(ChannelPane::Guide));
            ui.close();
        }
        ui.separator();
        if Icon::Archive.menu_item(ui, "Archive & delete…").clicked() {
            actions.push(Action::OpenChannel(ChannelPane::Lifecycle));
            ui.close();
        }
        if Icon::Gear.menu_item(ui, "Channel settings…").clicked() {
            actions.push(Action::OpenChannel(ChannelPane::Notifications));
            ui.close();
        }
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
