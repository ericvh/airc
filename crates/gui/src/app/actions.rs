//! UI actions, queued writes, and composer submissions.

use airc_daemon::api::Request;

use crate::attachment::{self, Destination};
use crate::composer;
use crate::daemon::{Anchor, Query, Stream, Target, WriteResult};
use crate::dialog::{Content, DialogAction, ForwardForm, GrantForm};
use crate::discovery::FinderAction;
use crate::later::LaterAction;
use crate::message;
use crate::panels::{self, InfoAction, NavAction, RailAction};
use crate::person::PaneAction as PersonAction;
use crate::picker::Pending;
use crate::profile::{self, ProfileAction, ProfilePane};
use crate::service::DaemonPane;
use crate::theme::short;
use crate::thread;

use super::{Chat, Picked, error_text};

pub(super) enum Action {
    Rail(RailAction),
    Profile(ProfileAction),
    Navigation(NavAction),
    Dialog(Content),
    DialogAction(DialogAction),
    Details,
    Info(InfoAction),
    Message(message::Action),
    Thread(thread::Action),
    Person(PersonAction),
    OpenSearch,
    CloseActivity,
    OpenActivity(Target),
    Finder(FinderAction),
    Later(LaterAction),
    Earlier,
    Newer,
    Latest,
    Composer(Destination, composer::Action),
    Ack(u64),
    Reconnect,
    Daemon,
    PeerVersions,
    SwitchDaemon(std::path::PathBuf),
    ConnectSsh(crate::SshProfile),
    /// A peer address to add; true when it retries a saved peer.
    AddDirectPeer(String, bool),
    CloseDaemon,
}

pub(super) enum PendingWrite {
    Send(Destination),
    Reaction,
    /// A choice to watch a thread or to stop.
    Watch,
    /// A message marked unread.
    Unread,
    /// A message saved for later, or taken off the list.
    Later,
    Dialog,
    RequestKeys,
    Subchannel(String),
    Direct(String),
    /// A peer address added; true when it retries a saved peer.
    DirectPeer(bool),
    Profile,
}

impl Chat {
    pub(super) fn act(&mut self, action: Action) {
        match action {
            Action::Rail(RailAction::Scope(scope)) => {
                self.app.later.open = false;
                self.act(Action::CloseActivity);
                if scope != self.app.scope {
                    self.app.scope = scope;
                    self.app.filter.clear();
                    self.app.rebuild_sidebar();
                }
            }
            Action::Rail(RailAction::Conversation(action)) => self.act(Action::Navigation(action)),
            Action::Rail(RailAction::Activity) => {
                if self.app.activity.open {
                    self.act(Action::CloseActivity);
                } else {
                    self.app.later.open = false;
                    self.app.activity.open = true;
                    self.app.activity.jump_error = None;
                    self.activity_poll.invalidate();
                }
            }
            Action::CloseActivity => {
                self.app.activity.open = false;
                self.app.cancel_jump(super::JumpSource::Activity);
            }
            Action::OpenActivity(target) => self.jump(target),
            Action::Rail(RailAction::Later) => {
                self.act(Action::CloseActivity);
                self.app.later.open = true;
                self.later_poll.invalidate();
            }
            Action::Later(LaterAction::Open(target)) => self.jump(target),
            Action::Later(LaterAction::Done(target)) => self.begin_write(
                Request::MessageSave {
                    channel: target.channel,
                    message: target.message,
                    remind_ms: None,
                    remove: true,
                },
                PendingWrite::Later,
            ),
            Action::Rail(RailAction::Identity) => {
                if let Some(workspace) = &self.app.workspace {
                    let tab = if workspace.profile.card.is_none() {
                        profile::Tab::Profile
                    } else {
                        profile::Tab::Status
                    };
                    self.app.profile = Some(ProfilePane::new(workspace, tab));
                }
            }
            Action::Profile(ProfileAction::Close) => {
                if self.app.pending_write.is_none() {
                    self.app.profile = None;
                }
            }
            Action::Profile(ProfileAction::Submit(request)) => {
                self.begin_write(request, PendingWrite::Profile);
            }
            Action::Profile(ProfileAction::PickPicture) => {
                if self.picking.is_none()
                    && let Some(pending) = Pending::image(&self.ctx)
                {
                    self.picking = Some((Picked::Picture, pending));
                    if let Some(pane) = &mut self.app.profile {
                        pane.preparing = true;
                    }
                }
            }
            Action::Profile(ProfileAction::Preferences(preferences)) => {
                self.set_preferences(preferences);
            }
            Action::Navigation(NavAction::Select(stream)) => {
                self.app.pending_jump = None;
                if self.app.stream.as_ref() == Some(&stream) && self.app.anchor != Anchor::Latest {
                    self.history(Anchor::Latest);
                }
                self.select(stream);
            }
            Action::Navigation(NavAction::Mute(stream, muted)) => self.set_muted(&stream, muted),
            Action::Navigation(NavAction::Create) => self.app.open(Content::Create {
                name: String::new(),
                observers: String::new(),
            }),
            Action::Navigation(NavAction::Join) => self.app.open(Content::Join {
                token: String::new(),
            }),
            Action::Navigation(NavAction::Direct) => self.app.open(Content::NewDirect {
                contact: String::new(),
                text: String::new(),
            }),
            Action::Navigation(NavAction::Filter) => {
                self.invoke_command(crate::commands::Command::Filter)
            }
            Action::Dialog(content) => self.app.open(content),
            Action::DialogAction(DialogAction::Close) => {
                self.app.modal = None;
            }
            Action::DialogAction(DialogAction::Submit(request)) => {
                let target = match &request {
                    Request::SubchannelCreate { channel, .. } => {
                        PendingWrite::Subchannel(channel.clone())
                    }
                    Request::MessageDm { contact, .. } => PendingWrite::Direct(
                        airc_daemon::text::parse_contact(contact)
                            .map_or("Direct message".to_owned(), |c| {
                                short(&c.identity.to_string()).to_owned()
                            }),
                    ),
                    Request::ChannelRequestKeys { .. } => PendingWrite::RequestKeys,
                    _ => PendingWrite::Dialog,
                };
                self.begin_write(request, target);
            }
            Action::Details => {
                let was_showing =
                    self.app.details_open && self.app.person.is_none() && !self.app.activity.open;
                self.act(Action::CloseActivity);
                self.app.person = None;
                self.app.details_open = !was_showing;
                self.app.refresh_inspector();
                self.detail_poll.invalidate();
            }
            Action::Info(InfoAction::Close) => self.app.details_open = false,
            Action::Info(InfoAction::Tab(tab)) => {
                self.app.inspector.tab = tab;
                self.app.details = None;
                self.app.detail_error = None;
                self.app.refresh_inspector();
                self.detail_poll.invalidate();
            }
            Action::Info(InfoAction::Remove(identity, name)) => {
                if let Some(stream) = &self.app.stream {
                    self.app.open(Content::Revoke {
                        channel: stream.channel.clone(),
                        identity,
                        name,
                    });
                }
            }
            Action::Info(InfoAction::ChangeRole {
                member,
                actor,
                name,
            }) => {
                if let Some(stream) = &self.app.stream {
                    self.app.open(Content::Grant(GrantForm::for_member(
                        stream.channel.clone(),
                        actor,
                        member,
                        name,
                    )));
                }
            }
            Action::Info(InfoAction::ReleaseLease(lease)) => {
                if let Some(stream) = &self.app.stream {
                    self.app.open(Content::ReleaseLease {
                        channel: stream.channel.clone(),
                        lease,
                    });
                }
            }
            Action::Info(InfoAction::Direct(identity, name)) => self.direct(identity, Some(name)),
            Action::Message(message::Action::Direct(identity)) => self.direct(identity, None),
            Action::Message(message::Action::Person(identity))
            | Action::Info(InfoAction::Person(identity)) => self.open_person(identity),
            Action::Person(PersonAction::Close) => {
                self.app.person = None;
            }
            Action::Person(PersonAction::Open(identity)) => self.open_person(identity),
            Action::Person(PersonAction::Direct(identity, name)) => self.direct(identity, name),
            Action::Person(PersonAction::Channel(channel)) => self.select(Stream::main(channel)),
            Action::Info(InfoAction::Inspect(title, body)) => {
                self.app.open(Content::Info { title, body })
            }
            Action::Earlier => {
                if let Some(position) = self
                    .app
                    .timeline
                    .page
                    .as_ref()
                    .and_then(|p| p.items.first())
                    .map(|m| m.position)
                {
                    self.history(Anchor::Before(position));
                }
            }
            Action::Newer => {
                if let Some(last) = self
                    .app
                    .timeline
                    .page
                    .as_ref()
                    .and_then(|page| page.items.last())
                {
                    self.history(Anchor::After(last.position));
                }
            }
            Action::Latest => {
                self.app.pending_jump = None;
                if self.app.anchor != Anchor::Latest {
                    self.history(Anchor::Latest);
                } else {
                    self.app.timeline.jump_latest();
                }
            }
            Action::Message(message::Action::Patch(diff)) => {
                self.app.patch = Some(crate::patch::Pane::new(None, Some(Ok(diff))));
            }
            Action::Message(message::Action::PatchAttachment {
                message,
                attachment,
            }) => {
                if let Some(stream) = &self.app.stream {
                    self.lookup_serial += 1;
                    let serial = self.lookup_serial;
                    if self.lookup(Query::Patch(
                        serial,
                        stream.channel.clone(),
                        message,
                        attachment,
                    )) {
                        self.app.patch = Some(crate::patch::Pane::new(Some(serial), None));
                    }
                }
            }
            Action::Message(message::Action::JumpDate(at_ms)) => {
                if let Some(stream) = self.app.stream.clone() {
                    self.lookup_serial += 1;
                    if self.lookup(Query::JumpDate(self.lookup_serial, stream, at_ms)) {
                        self.app.pending_jump = Some(super::PendingJump {
                            serial: self.lookup_serial,
                            source: super::JumpSource::Conversation,
                        });
                    }
                }
            }
            Action::Message(message::Action::Inspect(id)) => {
                let item = self
                    .app
                    .timeline
                    .item(&id)
                    .or_else(|| self.app.thread.as_ref()?.timeline.item(&id))
                    .cloned();
                if let Some(item) = item {
                    self.app.open(Content::Message(item));
                }
            }
            Action::Message(message::Action::Reply(id)) => self.open_thread(id, true, None),
            Action::Message(message::Action::Watch { id, watch }) => {
                if let Some(stream) = &self.app.stream {
                    self.begin_write(
                        Request::MessageWatch {
                            channel: stream.channel.clone(),
                            message: id,
                            watch: Some(watch),
                        },
                        PendingWrite::Watch,
                    );
                }
            }
            Action::Message(message::Action::Save {
                id,
                remind_ms,
                remove,
            }) => {
                if let Some(stream) = &self.app.stream {
                    self.begin_write(
                        Request::MessageSave {
                            channel: stream.channel.clone(),
                            message: id,
                            remind_ms,
                            remove,
                        },
                        PendingWrite::Later,
                    );
                }
            }
            Action::Message(message::Action::Original { channel, message }) => {
                self.jump(Target {
                    channel,
                    message,
                    fetch: false,
                    activity: None,
                });
            }
            Action::Message(message::Action::Forward(id)) => {
                if let Some(stream) = &self.app.stream {
                    let choices = self
                        .app
                        .workspace
                        .as_ref()
                        .map_or(&[][..], |workspace| workspace.channels.as_slice())
                        .iter()
                        .filter(|channel| channel.member)
                        .map(|channel| {
                            let title = self
                                .app
                                .dm_labels
                                .get(&channel.channel)
                                .cloned()
                                .unwrap_or_else(|| panels::title(channel));
                            (channel.channel.clone(), title)
                        })
                        .collect();
                    self.app.open(Content::Forward(ForwardForm::new(
                        stream.channel.clone(),
                        id,
                        choices,
                    )));
                }
            }
            Action::Message(message::Action::Unread(id)) => {
                if let Some(stream) = &self.app.stream {
                    self.app.held_unread = Some(stream.clone());
                    self.begin_write(
                        Request::MessageUnread {
                            channel: stream.channel.clone(),
                            message: id,
                        },
                        PendingWrite::Unread,
                    );
                }
            }
            Action::Message(message::Action::React { id, emoji, active }) => {
                if let Some(stream) = &self.app.stream {
                    self.begin_write(
                        Request::MessageReact {
                            channel: stream.channel.clone(),
                            message: id,
                            emoji,
                            active,
                            idem: None,
                        },
                        PendingWrite::Reaction,
                    );
                }
            }
            Action::Thread(thread::Action::Close) => self.app.thread = None,
            Action::Thread(thread::Action::Watch(watch)) => {
                if let Some(thread) = &self.app.thread {
                    self.begin_write(
                        Request::MessageWatch {
                            channel: thread.key.stream.channel.clone(),
                            message: thread.key.message.clone(),
                            watch: Some(watch),
                        },
                        PendingWrite::Watch,
                    );
                }
            }
            Action::Thread(thread::Action::Message(action)) => self.act(Action::Message(action)),
            Action::Thread(thread::Action::Page { before, after }) => {
                if let Some(thread) = &mut self.app.thread {
                    thread.key.before = before;
                    thread.key.after = after;
                    thread.timeline.reset(after.is_none());
                    self.thread_poll.invalidate();
                }
            }
            Action::Thread(thread::Action::Latest) => {
                if let Some(thread) = &mut self.app.thread {
                    if let Some(root) = &thread.root {
                        thread.key.message.clone_from(root);
                    }
                    thread.key.before = None;
                    thread.key.after = None;
                    thread.timeline.reset(true);
                    self.thread_poll.invalidate();
                }
            }
            Action::Thread(thread::Action::Composer(action)) => {
                if let Some(thread) = &self.app.thread
                    && let Some(root) = &thread.root
                {
                    self.compose(
                        Destination {
                            stream: thread.key.stream.clone(),
                            reply_to: Some(root.clone()),
                        },
                        action,
                    );
                }
            }
            Action::Message(message::Action::Reference { id }) => {
                if let Some(stream) = &self.app.stream {
                    self.jump(Target {
                        channel: stream.channel.clone(),
                        message: id,
                        fetch: true,
                        activity: None,
                    });
                }
            }
            Action::OpenSearch => self.app.finder.open(),
            Action::Finder(FinderAction::Close) => {
                self.app.cancel_jump(super::JumpSource::Search);
                self.app.finder.open = false;
            }
            Action::Finder(FinderAction::Open(target)) => self.jump(target),
            Action::Finder(FinderAction::Search(query)) => {
                self.app.cancel_jump(super::JumpSource::Search);
                self.lookup_serial += 1;
                let serial = self.lookup_serial;
                if self.lookup(Query::Search(serial, query.clone())) {
                    self.app.finder.begin(serial, query);
                }
            }
            Action::Composer(destination, action) => self.compose(destination, action),
            Action::Ack(position) => {
                if self.app.pending_jump.is_none() && self.app.anchor == Anchor::Latest {
                    self.mark_read(position);
                }
            }
            Action::Reconnect => self.workspace_poll.invalidate(),
            action @ (Action::Daemon | Action::PeerVersions) => {
                let remote = self.remote.as_ref().map(|tunnel| &tunnel.profile);
                let mut pane =
                    DaemonPane::new(&self.ctx, &self.paths, self.connections.home(), remote);
                if matches!(action, Action::PeerVersions) {
                    pane.show_peers();
                }
                self.app.daemon = Some(pane);
                self.workspace_poll.invalidate();
            }
            Action::SwitchDaemon(directory) => {
                if let Err(error) = self.switch_daemon(&directory)
                    && let Some(pane) = &mut self.app.daemon
                {
                    pane.connection_error(&error);
                }
            }
            Action::ConnectSsh(profile) => {
                if let Err(error) = self.connect_ssh(profile)
                    && let Some(pane) = &mut self.app.daemon
                {
                    pane.connection_error(&error);
                }
            }
            Action::AddDirectPeer(addr, retry) => {
                self.begin_write(Request::PeerAdd { addr }, PendingWrite::DirectPeer(retry));
            }
            Action::CloseDaemon => {
                self.app.daemon = None;
                self.connections.connecting = None;
            }
        }
    }

    pub(super) fn mark_read(&mut self, position: u64) {
        if let Some(stream) = self.app.stream.clone()
            && self.app.pending_ack.is_none()
            && self.app.ack_retry.is_none_or(|at| at <= self.now)
            && self.enqueue(Query::Ack(stream.clone(), position))
        {
            self.app.pending_ack = Some((stream, position));
        }
    }

    pub(super) fn begin_write(&mut self, request: Request, target: PendingWrite) {
        self.begin_operation(Query::Write(request), target);
    }

    fn begin_operation(&mut self, query: Query, target: PendingWrite) {
        if self.app.pending_write.is_none() && self.enqueue(query) {
            self.app.pending_write = Some(target);
        }
    }

    pub(super) fn finish_write(&mut self, result: Result<WriteResult, airc_daemon::client::Error>) {
        let Some(target) = self.app.pending_write.take() else {
            return;
        };
        if let PendingWrite::Send(destination) = target {
            match result {
                Ok(_) => self.finish_send(destination),
                Err(error) => {
                    self.app.drafts.entry(destination).or_default().error =
                        Some(error_text(&error));
                }
            }
            return;
        }
        if let PendingWrite::DirectPeer(retry) = target {
            self.workspace_poll.invalidate();
            if let Some(pane) = &mut self.app.daemon {
                let result = result.map(|_| ()).map_err(|error| error_text(&error));
                if retry {
                    pane.peer_retried(result);
                } else {
                    pane.peer_added(result);
                }
            } else if let Err(error) = result {
                self.app.note = Some((error_text(&error), true));
            }
            return;
        }
        if matches!(target, PendingWrite::Profile) {
            match result {
                Ok(WriteResult::Profile(state)) => {
                    if let Some(pane) = &mut self.app.profile {
                        pane.saved(&state);
                    }
                    if let Some(workspace) = &mut self.app.workspace {
                        workspace.profile = state;
                    }
                    self.refresh_own_face();
                    self.group_poll.invalidate();
                    self.workspace_poll.invalidate();
                }
                Ok(_) => {}
                Err(error) => {
                    if let Some(pane) = &mut self.app.profile {
                        pane.error = Some(error_text(&error));
                    }
                }
            }
            return;
        }
        if matches!(
            target,
            PendingWrite::Reaction
                | PendingWrite::Watch
                | PendingWrite::Unread
                | PendingWrite::Later
        ) {
            match result {
                Ok(_) => {
                    self.page_poll.invalidate();
                    self.thread_poll.invalidate();
                    if matches!(target, PendingWrite::Unread) {
                        self.workspace_poll.invalidate();
                    }
                    if matches!(target, PendingWrite::Later) {
                        self.later_poll.invalidate();
                    }
                }
                Err(error) => self.app.note = Some((error_text(&error), true)),
            }
            return;
        }
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                let error = error_text(&error);
                if let Some(dialog) = &mut self.app.modal {
                    dialog.error = Some(error);
                } else if matches!(target, PendingWrite::Direct(_)) {
                    self.app.note = Some((error, true));
                }
                return;
            }
        };
        self.app.modal = None;
        if matches!(target, PendingWrite::RequestKeys) {
            self.app.note = Some(("Channel key request sent.".to_owned(), false));
        }
        match result {
            WriteResult::Channel(channel) => {
                if let PendingWrite::Direct(label) = target {
                    self.app.dm_labels.insert(channel.channel.clone(), label);
                }
                let stream = Stream::main(channel.channel.clone());
                if let Some(workspace) = &mut self.app.workspace {
                    if let Some(old) = workspace
                        .channels
                        .iter_mut()
                        .find(|old| old.channel == channel.channel)
                    {
                        *old = channel;
                    } else {
                        workspace.channels.push(channel);
                    }
                }
                self.select(stream);
            }
            WriteResult::Invite(invite) => self.app.open(Content::Invitation(invite)),
            WriteResult::Written(written) => match target {
                PendingWrite::Subchannel(channel) => {
                    self.select(Stream {
                        channel,
                        sub: Some(written.id),
                    });
                }
                PendingWrite::Direct(label) => {
                    let channel = written.channel;
                    self.app.dm_labels.insert(channel.clone(), label);
                    self.select(Stream::main(channel));
                }
                _ => {}
            },
            WriteResult::Profile(_) | WriteResult::Updated => {}
        }
        self.workspace_poll.invalidate();
        self.page_poll.invalidate();
        self.group_poll.invalidate();
        self.detail_poll.invalidate();
    }

    fn compose(&mut self, destination: Destination, action: composer::Action) {
        if !self.app.can_write() || self.app.pending_write.is_some() {
            return;
        }
        let people = self.app.people();
        let Some(draft) = self.app.drafts.get_mut(&destination) else {
            return;
        };
        if draft.loading_image {
            return;
        }
        match action {
            composer::Action::PickImage => {
                draft.focus = true;
                if self.picking.is_none()
                    && let Some(pending) = Pending::image(&self.ctx)
                {
                    draft.loading_image = true;
                    self.picking = Some((Picked::Attachment(destination), pending));
                }
            }
            composer::Action::Send => {
                draft.error = None;
                let query = if let Some(staged) = &mut draft.image {
                    staged.retry.key(draft.text.clone()).map(|idem| {
                        Query::Upload(attachment::Upload {
                            destination: destination.clone(),
                            image: staged.image.clone(),
                            text: draft.text.clone(),
                            idem,
                        })
                    })
                } else if !draft.text.trim().is_empty() {
                    draft
                        .retry
                        .prepare(Request::MessageSend {
                            channel: destination.stream.channel.clone(),
                            sub: destination.stream.sub.clone(),
                            text: draft.text.clone(),
                            mentions: composer::mentioned(&draft.text, &people),
                            reply_to: destination.reply_to.clone(),
                            idem: None,
                        })
                        .map(Query::Write)
                } else {
                    return;
                };
                match query {
                    Ok(query) => self.begin_operation(query, PendingWrite::Send(destination)),
                    Err(error) => draft.error = Some(error),
                }
            }
        }
    }

    /// Acts on the open file chooser's choice once it closes.
    pub(super) fn poll_picker(&mut self) {
        let Some(choice) = self
            .picking
            .as_ref()
            .and_then(|(_, pending)| pending.poll())
        else {
            return;
        };
        let Some((picked, _)) = self.picking.take() else {
            return;
        };
        match (picked, choice) {
            (Picked::Attachment(destination), Some(path)) => self.stage_image(destination, path),
            (Picked::Attachment(destination), None) => {
                if let Some(draft) = self.app.drafts.get_mut(&destination) {
                    draft.loading_image = false;
                    draft.focus = true;
                }
            }
            (Picked::Picture, path) => {
                let queued = path.is_some_and(|path| self.lookup(Query::PrepareAvatar(path)));
                if let Some(pane) = &mut self.app.profile {
                    pane.preparing = queued;
                }
            }
        }
    }

    pub(super) fn stage_image(&mut self, destination: Destination, path: std::path::PathBuf) {
        let queued = self.lookup(Query::LoadAttachment(destination.clone(), path));
        if let Some(draft) = self.app.drafts.get_mut(&destination) {
            draft.loading_image = queued;
            draft.error = (!queued).then(|| "Could not load the image.".to_owned());
            draft.focus = true;
        }
    }

    fn finish_send(&mut self, destination: Destination) {
        self.app.drafts.remove(&destination);
        self.page_poll.invalidate();
        if let Some(root) = destination.reply_to {
            if let Some(thread) = &mut self.app.thread
                && thread.key.stream == destination.stream
                && thread.root.as_ref() == Some(&root)
            {
                thread.key.message = root;
                thread.key.before = None;
                thread.key.after = None;
                thread.focus = true;
                thread.timeline.jump_latest();
            }
            self.thread_poll.invalidate();
        } else {
            if self.app.stream.as_ref() == Some(&destination.stream) {
                if self.app.anchor != Anchor::Latest {
                    self.history(Anchor::Latest);
                }
                self.app.timeline.jump_latest();
                self.app.focus_composer = true;
            }
            self.workspace_poll.invalidate();
            self.group_poll.invalidate();
            self.detail_poll.invalidate();
        }
    }
}
