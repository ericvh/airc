//! The action switch: what each UI action does. Writes complete in
//! `writes.rs`; composer submissions are built in `compose.rs`.

use airc_api::api::Request;

use crate::attachment::Destination;
use crate::composer;
use crate::countdown::ListAction;
use crate::daemon::{Anchor, Query, Stream, Target};
use crate::dialog::{Content, DialogAction, ForwardForm, RoleForm};
use crate::finder::FinderAction;
use crate::later::LaterAction;
use crate::message;
use crate::panels::{self, InfoAction, NavAction, RailAction};
use crate::participant::PaneAction as ParticipantAction;
use crate::picker::Pending;
use crate::profile::ProfileAction;
use crate::service::DaemonPane;
use crate::settings_window::{Pane, SettingsWindow};
use crate::theme::short;
use crate::thread;

use super::writes::PendingWrite;
use super::{Chat, Picked};

pub(super) enum Action {
    Introduction(Box<Request>),
    Rail(RailAction),
    Profile(ProfileAction),
    Navigation(NavAction),
    Dialog(Content),
    DialogAction(DialogAction),
    /// Open the channel window of the open conversation at a pane.
    OpenChannel(crate::channel_window::Pane),
    /// What the channel window asks for.
    Channel(crate::channel_window::ChannelAction),
    Details,
    Info(InfoAction),
    Message(message::Action),
    Thread(thread::Action),
    Participant(ParticipantAction),
    OpenSearch,
    OpenIgnores,
    ReadIgnores,
    ShowIgnored,
    SetIgnore(airc_api::api::IgnoreScope, bool),
    ImportMutes,
    CloseActivity,
    OpenActivity(Target),
    MarkActivityRead(String),
    Finder(FinderAction),
    Later(LaterAction),
    Earlier,
    FirstUnread,
    Newer,
    Latest,
    Composer(Destination, composer::Action),
    Ack(Stream, u64),
    Reconnect,
    CancelJoin(String),
    Daemon,
    OtherDaemons,
    PeerVersions,
    SwitchDaemon(std::path::PathBuf),
    ConnectSsh(crate::RemoteDaemon),
    /// A peer address to add; true when it retries a saved peer.
    AddDirectPeer(String, bool),
    RetryMailbox {
        channel: String,
        addr: String,
    },
    /// Writes a pending entry of a source channel again in its successor:
    /// the source and the entry.
    Resend(String, String),
    CloseSettings,
}

impl Chat {
    pub(super) fn act(&mut self, action: Action) {
        match action {
            Action::Introduction(request) => self.begin_write(*request, PendingWrite::Introduction),
            Action::Participant(ParticipantAction::Introduce(first)) => {
                self.app.introductions.choose(first);
            }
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
                    self.app.activity.read_error = None;
                    self.activity_poll.invalidate();
                }
            }
            Action::CloseActivity => {
                self.app.activity.open = false;
                self.app.cancel_jump(super::JumpSource::Activity);
            }
            Action::OpenActivity(target) => self.jump(target),
            Action::CancelJoin(channel) => self.begin_write(
                Request::ChannelJoinCancel { channel },
                PendingWrite::CancelJoin,
            ),
            Action::MarkActivityRead(event) => {
                self.app.activity.read_error = (!self.lookup(Query::ActivityRead(event)))
                    .then(|| "Cannot reach the attached daemon.".into());
            }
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
            Action::Rail(RailAction::CopyContact) => {
                self.invoke_command(crate::commands::Command::CopyContact);
            }
            Action::Rail(RailAction::Identity) => {
                if let Some(workspace) = &self.app.workspace {
                    let pane = if workspace.profile.card.is_none() {
                        Pane::Profile
                    } else {
                        Pane::Status
                    };
                    self.open_settings(pane);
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
                    if let Some(form) = self.app.settings.as_mut().and_then(SettingsWindow::account)
                    {
                        form.preparing = true;
                    }
                }
            }
            Action::Profile(ProfileAction::Preferences(preferences)) => {
                self.set_preferences(preferences);
            }
            Action::Navigation(NavAction::Select(stream))
            | Action::Message(message::Action::Subchannel(stream)) => {
                self.app.pending_jump = None;
                if self.app.stream.as_ref() == Some(&stream) && self.app.anchor != Anchor::Latest {
                    self.history(Anchor::Latest);
                }
                self.select(stream);
            }
            Action::Navigation(NavAction::Mute(stream, muted)) => self.set_muted(&stream, muted),
            Action::Resend(channel, message) => self.begin_write(
                Request::MessageResend { channel, message },
                PendingWrite::Resend,
            ),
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
            Action::OpenChannel(pane) => self.open_channel(pane),
            Action::Channel(action) => self.channel_action(action),
            Action::DialogAction(DialogAction::Close) => {
                self.app.modal = None;
            }
            Action::DialogAction(DialogAction::Countdown(ListAction::Cancel(countdown))) => {
                self.countdowns.cancel(&countdown);
                self.save_countdowns();
                self.list_countdowns();
            }
            Action::DialogAction(DialogAction::Countdown(ListAction::Mute(countdown))) => {
                if let Some((channel, message)) =
                    countdown.channel.clone().zip(countdown.message.clone())
                {
                    self.begin_write(
                        Request::IgnoreSet {
                            scope: airc_api::api::IgnoreScope::Message { channel, message },
                            active: true,
                        },
                        PendingWrite::Ignore(Some(countdown)),
                    );
                }
            }
            Action::DialogAction(DialogAction::Countdown(ListAction::Retract(
                channel,
                message,
            ))) => {
                self.app.modal = None;
                self.app
                    .open(Content::Retract(crate::dialog::RetractForm::new(
                        channel, message, false,
                    )));
            }
            Action::DialogAction(DialogAction::Countdown(ListAction::Open(channel, message))) => {
                self.app.modal = None;
                self.jump(Target {
                    channel,
                    message,
                    fetch: true,
                    activity: None,
                });
            }
            Action::DialogAction(DialogAction::Submit(request)) => {
                let target = match &request {
                    Request::MessageDm { contact, .. } => PendingWrite::Direct(
                        airc_api::text::parse_contact(contact)
                            .map_or("Direct message".to_owned(), |c| {
                                short(&c.identity.to_string()).to_owned()
                            }),
                    ),
                    Request::MailboxRegister { .. } | Request::MailboxSet { .. } => {
                        PendingWrite::MailboxRegistration
                    }
                    Request::MessageEdit { .. } | Request::MessageRetract { .. } => {
                        PendingWrite::Revise
                    }
                    _ => PendingWrite::Dialog,
                };
                self.begin_write(request, target);
            }
            Action::Details => {
                let was_showing = self.app.details_open
                    && self.app.participant.is_none()
                    && !self.app.activity.open;
                self.act(Action::CloseActivity);
                self.app.participant = None;
                self.app.details_open = !was_showing;
                self.app.refresh_inspector();
                self.detail_poll.invalidate();
            }
            Action::Info(InfoAction::Close) => self.app.details_open = false,
            Action::Info(InfoAction::Tab(tab)) => {
                self.app.inspector.tab = tab;
                self.app.inspector.reveal_task(None);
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
                    self.app.open(Content::ChangeRole(RoleForm::for_member(
                        stream.channel.clone(),
                        actor,
                        member,
                        name,
                    )));
                }
            }
            Action::Info(InfoAction::Task(operation)) => {
                if let Some(stream) = &self.app.stream {
                    self.app.open(Content::Task(crate::dialog::TaskForm::new(
                        stream.channel.clone(),
                        operation,
                        self.app.task_people(),
                    )));
                }
            }
            Action::Message(message::Action::PromoteToTask(id)) => {
                if self.app.can_write()
                    && self.app.is_group()
                    && let Some(stream) = &self.app.stream
                    && let Some(channel) = self.app.send_channel(&stream.channel)
                    && let Some(item) = self.app.item(&id)
                    && message::can_promote(item)
                {
                    let place = crate::finder::location(
                        self.app.channels(),
                        &self.app.dm_labels,
                        &channel,
                        None,
                    );
                    let form = crate::dialog::TaskForm::from_message(
                        channel,
                        place,
                        self.app.task_people(),
                        item,
                    );
                    self.app.open(Content::Task(form));
                }
            }
            Action::Message(message::Action::ShowTask(task)) => {
                self.act(Action::CloseActivity);
                self.app.participant = None;
                self.app.thread = None;
                self.app.details_open = true;
                self.act(Action::Info(InfoAction::Tab(crate::daemon::Detail::Tasks)));
                self.app.inspector.reveal_task(Some(task));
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
            Action::Message(message::Action::Participant(identity))
            | Action::Info(InfoAction::Participant(identity)) => self.open_participant(identity),
            Action::Participant(ParticipantAction::Close) => {
                self.app.participant = None;
            }
            Action::Participant(ParticipantAction::Open(identity)) => {
                self.open_participant(identity)
            }
            Action::Participant(ParticipantAction::Direct(identity, name)) => {
                self.direct(identity, name)
            }
            Action::Participant(ParticipantAction::RevokeMembershipPlan(identity)) => {
                self.lookup(Query::MembershipRevocationPlan(identity));
            }
            Action::Participant(ParticipantAction::Channel(channel)) => {
                self.select(Stream::main(channel))
            }
            Action::Info(InfoAction::ReviewVote(vote, detail)) => {
                if let Some(stream) = &self.app.stream {
                    self.app.open(Content::Vote(crate::dialog::VoteForm::new(
                        stream.channel.clone(),
                        vote,
                        detail,
                    )));
                }
            }
            Action::Info(InfoAction::Inspect(title, body)) => {
                self.app.open(Content::Info { title, body })
            }
            Action::FirstUnread => {
                if let Some(stream) = self.app.stream.clone() {
                    self.lookup_serial += 1;
                    let serial = self.lookup_serial;
                    if self.lookup(Query::JumpUnread(serial, stream, self.app.include_ignored)) {
                        self.app.pending_jump = Some(super::PendingJump {
                            serial,
                            source: super::JumpSource::Conversation,
                        });
                    }
                }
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
            Action::Message(message::Action::SaveAttachment {
                message,
                attachment,
            }) => {
                if self.app.online
                    && self.picking.is_none()
                    && let Some(stream) = &self.app.stream
                    && let Some(pending) = Pending::save(&self.ctx)
                {
                    self.picking = Some((
                        Picked::SaveAttachment {
                            channel: stream.channel.clone(),
                            message,
                            attachment,
                        },
                        pending,
                    ));
                }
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
            Action::Message(message::Action::CopyReference(message)) => {
                if let Some(stream) = &self.app.stream {
                    self.ctx
                        .copy_text(crate::finder::reference(&stream.channel, &message));
                    self.app.note = Some(("Message reference copied.".into(), false));
                }
            }
            Action::Message(message::Action::Inspect(id)) => {
                let item = self.app.item(&id).cloned();
                if let Some(item) = item {
                    self.app.open(Content::Message(Box::new(item)));
                }
            }
            Action::Message(message::Action::Reply(id)) => self.open_thread(id, true, None),
            Action::OpenIgnores => self.open_settings(Pane::IgnoredChat),
            Action::ReadIgnores => {
                self.app.ignore_owners = None;
                self.ignores_poll.invalidate();
                if !self.lookup(Query::IgnoreOwners) {
                    self.app.ignore_owners = Some(Err("The daemon is unavailable.".into()));
                }
            }
            Action::ShowIgnored | Action::Thread(thread::Action::ToggleIgnored) => {
                self.app.include_ignored = !self.app.include_ignored;
                if !self.app.include_ignored {
                    self.app.pending_jump = None;
                    self.app.timeline.hide_ignored();
                    self.app.finder.hide_ignored();
                }
                if let Some(thread) = &mut self.app.thread {
                    thread.key.include_ignored = self.app.include_ignored;
                    if !self.app.include_ignored {
                        thread.timeline.hide_ignored();
                    }
                }
                self.page_poll.invalidate();
                self.thread_poll.invalidate();
            }
            Action::Navigation(NavAction::SetIgnore(scope, active))
            | Action::Message(message::Action::SetIgnore(scope, active))
            | Action::SetIgnore(scope, active) => self.begin_write(
                Request::IgnoreSet { scope, active },
                PendingWrite::Ignore(None),
            ),
            Action::ImportMutes => self.import_mutes(),
            Action::Message(message::Action::Edit(id)) => {
                let item = self.app.item(&id).cloned();
                if let (Some(item), Some(stream)) = (item, &self.app.stream) {
                    let form = crate::dialog::EditForm {
                        channel: stream.channel.clone(),
                        message: id,
                        text: item.text,
                        people: self.app.people(),
                    };
                    self.app.open(Content::Edit(form));
                }
            }
            Action::Message(message::Action::Retract { id, moderation }) => {
                if let Some(stream) = &self.app.stream {
                    let form =
                        crate::dialog::RetractForm::new(stream.channel.clone(), id, moderation);
                    self.app.open(Content::Retract(form));
                }
            }
            Action::Message(message::Action::Revisions(id)) => {
                if let Some(key) = self.app.page_key() {
                    self.lookup(Query::Revisions(key, id));
                }
            }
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
                        .channels()
                        .iter()
                        .filter(|channel| channel.member)
                        .map(|channel| {
                            let title = self
                                .app
                                .dm_labels
                                .get(&channel.channel)
                                .cloned()
                                .unwrap_or_else(|| panels::title(channel));
                            (channel.channel.clone(), title, channel.kind)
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
            Action::Thread(thread::Action::Close) => {
                self.app.thread = None;
                self.watch_references();
            }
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
            Action::Finder(FinderAction::InvalidReference) => {
                self.app.cancel_jump(super::JumpSource::Search);
                self.app.finder.jump_error = Some("Invalid message reference.".into());
            }
            Action::Finder(FinderAction::Search(query)) => {
                self.app.cancel_jump(super::JumpSource::Search);
                self.lookup_serial += 1;
                let serial = self.lookup_serial;
                let include_ignored = self.app.include_ignored;
                if self.lookup(Query::Search(serial, query.clone(), include_ignored)) {
                    self.app.finder.begin(serial, query, include_ignored);
                }
            }
            Action::Finder(FinderAction::RevealIgnored(query)) => {
                if !self.app.include_ignored {
                    self.act(Action::ShowIgnored);
                }
                self.act(Action::Finder(FinderAction::Search(query)));
            }
            Action::Composer(destination, action) => self.compose(destination, action),
            Action::Ack(stream, position) => {
                if self.app.stream.as_ref() == Some(&stream)
                    && self.app.held_unread.is_none()
                    && self.app.pending_jump.is_none()
                    && self.app.anchor == Anchor::Latest
                    && self.app.pending_acks == 0
                    && self.app.ack_retry.is_none_or(|at| at <= self.now)
                {
                    self.mark_read(stream, Some(position));
                }
            }
            Action::Reconnect => self.workspace_poll.invalidate(),
            Action::Daemon => self.open_settings(Pane::Daemon),
            Action::OtherDaemons => self.open_settings(Pane::Daemons),
            Action::PeerVersions => self.open_settings(Pane::Peers),
            Action::SwitchDaemon(directory) => {
                if let Err(error) = self.switch_daemon(&directory) {
                    self.report_connection_error(&error);
                }
            }
            Action::ConnectSsh(profile) => {
                if let Err(error) = self.connect_ssh(profile) {
                    self.report_connection_error(&error);
                }
            }
            Action::AddDirectPeer(addr, retry) => {
                self.begin_write(Request::PeerAdd { addr }, PendingWrite::DirectPeer(retry));
            }
            Action::RetryMailbox { channel, addr } => {
                self.begin_write(
                    Request::MailboxRetry { channel, addr },
                    PendingWrite::MailboxRetry,
                );
            }
            Action::CloseSettings => {
                self.app.settings = None;
                self.connections.connecting = None;
            }
        }
    }

    /// Opens the settings window at `pane`, or turns the open one to it.
    pub(super) fn open_settings(&mut self, pane: Pane) {
        if let Some(window) = &mut self.app.settings {
            window.show_pane(pane);
            return;
        }
        let remote = self.remote.as_ref().map(|tunnel| &tunnel.profile);
        let daemon = DaemonPane::new(&self.ctx, &self.paths, self.connections.home(), remote);
        self.app.settings = Some(SettingsWindow::new(
            pane,
            self.app.workspace.as_ref(),
            daemon,
        ));
        self.workspace_poll.invalidate();
    }

    /// Opens the channel window of the open conversation at `pane`, or
    /// turns the open one to it.
    pub(super) fn open_channel(&mut self, pane: crate::channel_window::Pane) {
        if let Some(window) = &mut self.app.channel_window {
            window.show_pane(pane);
            return;
        }
        let (Some(stream), Some(group)) = (self.app.stream.clone(), self.app.group.as_ref()) else {
            return;
        };
        let forge = self.forge_in_effect();
        self.app.channel_window = Some(crate::channel_window::ChannelWindow::new(
            stream,
            self.app.channel_title(),
            group,
            forge.as_ref(),
            pane,
        ));
        self.group_poll.invalidate();
    }

    /// The forge links of the open conversation: the sub-channel's own, or
    /// the channel's.
    pub(super) fn forge_in_effect(&self) -> Option<airc_api::api::Forge> {
        match self.app.subchannel() {
            Some(sub) => sub.forge.clone(),
            None => self.app.channel().and_then(|channel| channel.forge.clone()),
        }
    }

    fn channel_action(&mut self, action: crate::channel_window::ChannelAction) {
        use crate::channel_window::ChannelAction;
        match action {
            ChannelAction::Close => self.app.channel_window = None,
            ChannelAction::Lifecycle(job) => self.run_lifecycle(job),
            ChannelAction::PickLifecycle(pick) => self.choose_lifecycle_file(pick),
            ChannelAction::ReloadGuide => {
                if let Some(window) = &mut self.app.channel_window {
                    window.reset_guide();
                }
            }
            ChannelAction::Mute(muted) => {
                if let Some(stream) = self
                    .app
                    .channel_window
                    .as_ref()
                    .map(|window| window.stream().clone())
                {
                    self.set_muted(&stream, muted);
                }
            }
            ChannelAction::Dialog(content) => self.app.open(content),
            ChannelAction::Write(request, write @ crate::channel_window::Write::Guide { .. }) => {
                if let Some(identity) = self.guide_identity() {
                    self.begin_operation(
                        Query::WriteChannelGuide(request, identity.to_owned()),
                        PendingWrite::Channel(write),
                    );
                }
            }
            ChannelAction::Write(request, write) => {
                self.begin_write(request, PendingWrite::Channel(write));
            }
        }
    }

    pub(super) fn mark_read(&mut self, stream: Stream, position: Option<u64>) {
        if self.enqueue(Query::Ack(stream, position)) {
            self.app.pending_acks += 1;
            if position.is_none() {
                self.app.held_unread = None;
            }
        }
    }
}
