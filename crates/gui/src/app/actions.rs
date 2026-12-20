//! The action switch: what each UI action does. Writes complete in
//! `writes.rs`; composer submissions are built in `compose.rs`.

use airc_api::api::Request;

use crate::attachment::Destination;
use crate::composer;
use crate::countdown::ListAction;
use crate::daemon::{Query, Stream, Target};
use crate::dialog::{Content, DialogAction};
use crate::finder::FinderAction;
use crate::later::LaterAction;
use crate::message;
use crate::panels::{InfoAction, NavAction, RailAction};
use crate::participant::PaneAction as ParticipantAction;
use crate::profile::ProfileAction;
use crate::service::DaemonPane;
use crate::settings_window::{Pane, SettingsWindow};
use crate::thread;

use super::Chat;
use super::writes::PendingWrite;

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
    FirstUnread,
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
            Action::Rail(RailAction::Scope(scope)) => self.choose_scope(scope),
            Action::Rail(RailAction::Conversation(action)) => self.act(Action::Navigation(action)),
            Action::Rail(RailAction::Activity) => self.toggle_activity(),
            Action::CloseActivity => self.close_activity(),
            Action::OpenActivity(target) => self.jump(target),
            Action::CancelJoin(channel) => self.begin_write(
                Request::ChannelJoinCancel(airc_api::api::op::ChannelJoinCancel { channel }),
                PendingWrite::CancelJoin,
            ),
            Action::MarkActivityRead(event) => self.mark_activity_read(event),
            Action::Rail(RailAction::Later) => self.open_later(),
            Action::Later(LaterAction::Open(target)) => self.jump(target),
            Action::Later(LaterAction::Done(target)) => self.later_done(target),
            Action::Rail(RailAction::CopyContact) => {
                self.invoke_command(crate::commands::Command::CopyContact);
            }
            Action::Rail(RailAction::Identity) => self.open_identity(),
            Action::Profile(ProfileAction::Submit(request)) => {
                self.begin_write(request, PendingWrite::Profile);
            }
            Action::Profile(ProfileAction::PickPicture) => self.pick_picture(),
            Action::Profile(ProfileAction::Preferences(preferences)) => {
                self.set_preferences(preferences);
            }
            Action::Navigation(NavAction::Select(stream))
            | Action::Message(message::Action::Subchannel(stream)) => self.select_stream(stream),
            Action::Navigation(NavAction::Mute(stream, muted)) => self.set_muted(&stream, muted),
            Action::Resend(channel, message) => self.begin_write(
                Request::MessageResend(airc_api::api::op::MessageResend { channel, message }),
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
                self.cancel_countdown(countdown)
            }
            Action::DialogAction(DialogAction::Countdown(ListAction::Mute(countdown))) => {
                self.mute_countdown(countdown)
            }
            Action::DialogAction(DialogAction::Countdown(ListAction::Retract(
                channel,
                message,
            ))) => self.retract_countdown(channel, message),
            Action::DialogAction(DialogAction::Countdown(ListAction::Open(channel, message))) => {
                self.open_countdown(channel, message)
            }
            Action::DialogAction(DialogAction::Submit(request)) => self.submit_dialog(request),
            Action::Details => self.toggle_details(),
            Action::Info(InfoAction::Close) => self.app.details_open = false,
            Action::Info(InfoAction::Tab(tab)) => self.show_detail_tab(tab),
            Action::Info(InfoAction::Remove(identity, name)) => {
                self.confirm_removal(identity, name)
            }
            Action::Info(InfoAction::ChangeRole {
                member,
                actor,
                name,
            }) => self.change_role(member, actor, name),
            Action::Info(InfoAction::Task(operation)) => self.task_dialog(operation),
            Action::Message(message::Action::PromoteToTask(id)) => self.promote_to_task(id),
            Action::Message(message::Action::ShowTask(task)) => self.show_task(task),
            Action::Info(InfoAction::ReleaseLease(lease)) => self.release_lease(lease),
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
            Action::Info(InfoAction::ReviewVote(vote, detail)) => self.review_vote(vote, detail),
            Action::Info(InfoAction::Inspect(title, body)) => {
                self.app.open(Content::Info { title, body })
            }
            Action::FirstUnread => self.first_unread(),
            Action::Message(message::Action::Earlier(position)) => {
                self.extend_history(crate::timeline::Edge::Earlier, position, false, false);
            }
            Action::Message(message::Action::Newer(position, follow)) => {
                self.extend_history(crate::timeline::Edge::Newer, position, follow, false);
            }
            Action::Latest => self.show_latest(),
            Action::Message(message::Action::Patch(diff)) => {
                self.app.patch = Some(crate::patch::Pane::new(None, Some(Ok(diff))));
            }
            Action::Message(message::Action::SaveAttachment {
                message,
                attachment,
            }) => self.save_attachment(message, attachment),
            Action::Message(message::Action::PatchAttachment {
                message,
                attachment,
            }) => self.patch_attachment(message, attachment),
            Action::Message(message::Action::JumpDate(at_ms)) => self.jump_date(at_ms),
            Action::Message(message::Action::CopyReference(message)) => {
                self.copy_reference(message)
            }
            Action::Message(message::Action::Inspect(id)) => self.inspect_message(id),
            Action::Message(message::Action::Reply(id)) => self.open_thread(id, true, None),
            Action::OpenIgnores => self.open_settings(Pane::IgnoredChat),
            Action::ReadIgnores => self.read_ignores(),
            Action::ShowIgnored | Action::Thread(thread::Action::ToggleIgnored) => {
                self.toggle_ignored()
            }
            Action::Navigation(NavAction::SetIgnore(scope, active))
            | Action::Message(message::Action::SetIgnore(scope, active))
            | Action::SetIgnore(scope, active) => self.begin_write(
                Request::IgnoreSet(airc_api::api::op::IgnoreSet { scope, active }),
                PendingWrite::Ignore(None),
            ),
            Action::ImportMutes => self.import_mutes(),
            Action::Message(message::Action::Edit(id)) => self.edit_message(id),
            Action::Message(message::Action::Retract { id, moderation }) => {
                self.retract_message(id, moderation)
            }
            Action::Message(message::Action::Revisions(id)) => self.request_revisions(id),
            Action::Message(message::Action::Watch { id, watch }) => self.watch_message(id, watch),
            Action::Message(message::Action::Save {
                id,
                remind_ms,
                remove,
            }) => self.save_message(id, remind_ms, remove),
            Action::Message(message::Action::Original { channel, message }) => {
                self.open_original(channel, message)
            }
            Action::Message(message::Action::Forward(id)) => self.forward_message(id),
            Action::Message(message::Action::Unread(id)) => self.mark_unread(id),
            Action::Message(message::Action::React { id, emoji, active }) => {
                self.react(id, emoji, active)
            }
            Action::Thread(thread::Action::Close) => self.close_thread(),
            Action::Thread(thread::Action::Watch(watch)) => self.watch_thread(watch),
            Action::Thread(thread::Action::Message(message::Action::Earlier(position))) => {
                self.extend_history(crate::timeline::Edge::Earlier, position, false, true);
            }
            Action::Thread(thread::Action::Message(message::Action::Newer(position, follow))) => {
                self.extend_history(crate::timeline::Edge::Newer, position, follow, true);
            }
            Action::Thread(thread::Action::Message(action)) => self.act(Action::Message(action)),
            Action::Thread(thread::Action::Latest) => self.thread_latest(),
            Action::Thread(thread::Action::Composer(action)) => self.compose_reply(action),
            Action::Message(message::Action::Reference { id }) => self.open_reference(id),
            Action::OpenSearch => self.app.finder.open(),
            Action::Finder(FinderAction::Close) => self.close_finder(),
            Action::Finder(FinderAction::Open(target)) => self.jump(target),
            Action::Finder(FinderAction::InvalidReference) => self.invalid_reference(),
            Action::Finder(FinderAction::Search(query)) => self.search(query),
            Action::Finder(FinderAction::RevealIgnored(query)) => self.reveal_ignored(query),
            Action::Composer(destination, action) => self.compose(destination, action),
            Action::Ack(stream, position) => self.acknowledge(stream, position),
            Action::Reconnect => self.workspace_poll.invalidate(),
            Action::Daemon => self.open_settings(Pane::Daemon),
            Action::OtherDaemons => self.open_settings(Pane::Daemons),
            Action::PeerVersions => self.open_settings(Pane::Peers),
            Action::SwitchDaemon(directory) => self.switch_to(directory),
            Action::ConnectSsh(profile) => self.connect_profile(profile),
            Action::AddDirectPeer(addr, retry) => self.add_direct_peer(addr, retry),
            Action::RetryMailbox { channel, addr } => self.retry_mailbox(channel, addr),
            Action::CloseSettings => self.close_settings(),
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
