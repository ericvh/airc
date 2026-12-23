//! Daemon watches and completed queries for the desktop workspace.

use std::time::Duration;

use airc_api::api::ChannelKind;

use crate::daemon::{Anchor, Detail, Event, PageKey, Query, Slot, Watch};

use super::{App, Chat};
use crate::reference::local;

// Watches are read again when the daemon reports a change; these
// intervals catch what changes with time alone, such as an expired status
// or a peer that connected.
const PAGE_REFRESH: Duration = Duration::from_secs(30);
pub(super) const WORKSPACE_REFRESH: Duration = Duration::from_secs(15);
const GROUP_REFRESH: Duration = Duration::from_secs(30);
const DETAIL_REFRESH: Duration = Duration::from_secs(30);
const ACTIVITY_REFRESH: Duration = Duration::from_secs(30);

/// One view the worker keeps fresh. The worker re-reads the watch on its
/// own and wakes the window only when the answer changes.
#[derive(Default)]
pub(super) struct Poll {
    /// The watch the worker holds for this view.
    pub(super) declared: Option<Watch>,
    /// Waiting for the first answer since the watch was declared or
    /// refreshed.
    pub(super) busy: bool,
    /// A refresh is wanted at the end of this frame.
    stale: bool,
}

impl Poll {
    pub(super) fn invalidate(&mut self) {
        self.stale = true;
    }

    /// Declares the watch the view wants now. Sends nothing when it is the
    /// one declared already and no refresh is wanted.
    fn watch(
        &mut self,
        sender: &std::sync::mpsc::Sender<Query>,
        slot: Slot,
        wanted: Option<Watch>,
        every: Duration,
    ) {
        if wanted != self.declared {
            self.stale = false;
            if sender
                .send(Query::Watch(
                    slot,
                    wanted.clone().map(|watch| (watch, every)),
                ))
                .is_ok()
            {
                self.busy = wanted.is_some();
                self.declared = wanted;
            }
        } else if std::mem::take(&mut self.stale)
            && self.declared.is_some()
            && sender.send(Query::Refresh(slot)).is_ok()
        {
            self.busy = true;
        }
    }
}

impl Chat {
    /// Declares what the worker keeps fresh for the current view.
    pub(super) fn poll(&mut self) {
        self.poll_guide();
        self.check_remote_deletions();
        let Some(worker) = &self.worker else {
            return;
        };
        let online = self.app.online;
        let stream = self.app.stream.clone().filter(|_| online);
        // A direct channel is read too, for the cards published in it.
        let group = stream.as_ref().map(|stream| stream.channel.clone());
        self.workspace_poll.watch(
            &worker.commands,
            Slot::Workspace,
            Some(Watch::Workspace(self.app.introductions.after.clone())),
            WORKSPACE_REFRESH,
        );
        self.ignores_poll.watch(
            &worker.commands,
            Slot::Ignores,
            online.then_some(Watch::Ignores),
            WORKSPACE_REFRESH,
        );
        self.activity_poll.watch(
            &worker.lookups,
            Slot::Activity,
            online.then(|| Watch::Activity(self.app.activity.watch())),
            ACTIVITY_REFRESH,
        );
        self.alerts_poll.watch(
            &worker.lookups,
            Slot::Alerts,
            self.app
                .workspace
                .as_ref()
                .filter(|_| online)
                .map(|workspace| Watch::Alerts(workspace.identity.identity.clone())),
            ACTIVITY_REFRESH,
        );
        self.later_poll.watch(
            &worker.lookups,
            Slot::Later,
            online.then_some(Watch::Later),
            ACTIVITY_REFRESH,
        );
        self.page_poll.watch(
            &worker.commands,
            Slot::Page,
            self.app.page_key().map(Watch::Page),
            PAGE_REFRESH,
        );
        self.thread_poll.watch(
            &worker.commands,
            Slot::Thread,
            self.app
                .thread
                .as_ref()
                .filter(|_| online)
                .map(|thread| Watch::Thread(thread.key.clone())),
            PAGE_REFRESH,
        );
        self.retained_conversation.watch(
            &worker.lookups,
            Slot::RetainedConversation,
            self.app.retained_key(false).map(Watch::RetainedHistory),
            Duration::from_secs(3),
        );
        self.retained_thread.watch(
            &worker.lookups,
            Slot::RetainedThread,
            self.app.retained_key(true).map(Watch::RetainedHistory),
            Duration::from_secs(3),
        );
        let generation = local::generation(&self.ctx);
        let (wanted, load) = local::poll(&self.ctx);
        if let Some(key) = load
            && (!online
                || worker
                    .lookups
                    .send(Query::LoadSource(generation, key.clone()))
                    .is_err())
        {
            local::fetched(&self.ctx, key, false);
        }
        self.source_poll.watch(
            &worker.lookups,
            Slot::Sources,
            (online && !wanted.is_empty()).then_some(Watch::Sources(generation, wanted)),
            PAGE_REFRESH,
        );
        self.reference_poll.watch(
            &worker.lookups,
            Slot::References,
            self.app
                .references
                .clone()
                .filter(|_| online)
                .map(Watch::References),
            GROUP_REFRESH,
        );
        self.group_poll.watch(
            &worker.commands,
            Slot::Group,
            group.clone().map(Watch::Group),
            GROUP_REFRESH,
        );
        self.participant_poll.watch(
            &worker.lookups,
            Slot::Participant,
            self.app
                .participant
                .as_ref()
                .filter(|_| online)
                .map(|view| Watch::Participant(view.identity.clone())),
            GROUP_REFRESH,
        );
        let tab = self.app.inspector.tab;
        self.detail_poll.watch(
            &worker.commands,
            Slot::Detail,
            group
                .filter(|_| self.app.details_open && tab != Detail::Members)
                .map(|channel| Watch::Detail(channel, tab)),
            DETAIL_REFRESH,
        );
    }

    /// Uses the workspace's acting member, while its membership is resolved.
    pub(super) fn guide_identity(&self) -> Option<&str> {
        let window = self.app.channel_window.as_ref()?;
        if !self.app.online
            || self.app.group_error.is_some()
            || self.app.stream.as_ref() != Some(window.stream())
            || self
                .app
                .channel()
                .is_none_or(|channel| channel.kind != ChannelKind::Group || !channel.member)
        {
            return None;
        }
        let identity = &self.app.workspace.as_ref()?.identity.identity;
        self.app
            .group
            .as_ref()?
            .members
            .iter()
            .any(|member| member.me && &member.identity == identity)
            .then_some(identity)
    }

    fn poll_guide(&mut self) {
        let Some(identity) = self.guide_identity().map(str::to_owned) else {
            if let Some(window) = &mut self.app.channel_window {
                window.reset_guide();
            }
            return;
        };
        let Some(window) = self
            .app
            .channel_window
            .as_ref()
            .filter(|window| window.needs_guide(self.now))
        else {
            return;
        };
        self.lookup_serial += 1;
        let serial = self.lookup_serial;
        if self.enqueue(Query::ChannelGuide(
            serial,
            window.stream().channel.clone(),
            identity,
        )) && let Some(window) = &mut self.app.channel_window
        {
            window.reading_guide(serial);
        }
    }

    pub(super) fn enqueue(&self, query: Query) -> bool {
        self.worker
            .as_ref()
            .is_some_and(|w| w.commands.send(query).is_ok())
    }

    pub(super) fn lookup(&self, query: Query) -> bool {
        self.worker
            .as_ref()
            .is_some_and(|worker| worker.lookups.send(query).is_ok())
    }
    pub(super) fn handle(&mut self, event: Event) {
        match event {
            Event::DaemonConnectionChanged => self.connection_changed(),
            Event::Preview(key, result) => self.app.previews.complete(key, result),
            Event::ChannelGuide(serial, result) => self.receive_guide(serial, result),
            Event::ChannelLifecycle(serial, result) => self.finish_lifecycle(serial, result),
            Event::Workspace(result) => self.receive_workspace(result),
            Event::Page(key, result) => self.receive_page(key, result),
            Event::Thread(key, result) => self.receive_thread(key, result),
            Event::RetainedHistory(key, result) => self.receive_retained(key, result),
            Event::History(serial, edge, position, follow, thread, result) => {
                self.receive_history(
                    serial,
                    edge,
                    position,
                    follow,
                    thread,
                    result.map(|page| *page),
                );
            }
            Event::Group(channel, result) => self.receive_group(channel, result),
            Event::Detail(channel, tab, result) => self.receive_detail(channel, tab, result),
            Event::Participant(identity, result) => self.receive_participant(identity, result),
            Event::MembershipRevocationPlan(identity, result) => {
                self.receive_revocation_plan(identity, result)
            }
            Event::Write(result) => self.finish_write(result),
            Event::References(keys, result) => self.receive_references(keys, result),
            Event::DirectNames(peers, result) => self.receive_direct_names(peers, result),
            Event::GroupNames(cards, failed) => self.receive_group_names(cards, failed),
            Event::Avatar(request, face) => self.receive_avatar(request, face),
            Event::AvatarPrepared(result) => self.avatar_prepared(result),
            Event::AttachmentSaved(result) => self.attachment_saved(result),
            Event::AttachmentLoaded(destination, result) => {
                self.attachment_loaded(destination, result)
            }
            Event::Ack(stream, result) => self.receive_ack(stream, result),
            Event::Search(serial, result) => self.receive_search(serial, result),
            Event::Ignores(result) => self.receive_ignores(result),
            Event::IgnoreOwners(result) => self.receive_ignore_owners(result),
            Event::Alerts(identity, result) => self.receive_alerts(identity, result),
            Event::MutesChanged(serial, target, result) => {
                self.finish_mutes(serial, &target, result)
            }
            Event::Activity(filter, result) => self.receive_activity(filter, result),
            Event::Later(result) => self.receive_later(result),
            Event::Deletions(target, deleted) => self.finish_remote_deletions(target, deleted),
            Event::CountdownDeleted(channel) => self.countdown_deleted(channel),
            Event::Countdown(channel, message, read) => {
                self.receive_countdown(channel, message, read)
            }
            Event::Sources(generation, keys, answer) => {
                self.receive_sources(generation, keys, answer)
            }
            Event::LoadedSource(generation, key, success) => {
                self.loaded_source(generation, key, success)
            }
            Event::Original(serial, key, result) => self.receive_original(serial, key, result),
            Event::Revisions(key, result) => self.receive_revisions(key, result),
            Event::ActivityRead(event, result) => self.activity_read(event, result),
            Event::Patch(serial, result) => self.receive_patch(serial, result),
            Event::TimelineAnchor(serial, stream, result, empty) => {
                self.receive_anchor(serial, stream, result, empty)
            }
            Event::Jump(serial, target, result) => self.receive_jump(serial, target, result),
        }
    }

    pub(super) fn clear_closed_history(&mut self) {
        self.app.thread = None;
        self.app.patch = None;
        self.app.reaction_menu = None;
        self.app.modal = None;
        self.app.previews = Default::default();
        crate::forward::clear(&self.ctx);
        local::clear(&self.ctx);
        self.source_poll.invalidate();
        self.history(Anchor::Latest);
    }
}

impl App {
    pub(super) fn retained_key(&self, in_thread: bool) -> Option<crate::daemon::RetainedHistory> {
        use crate::daemon::{HistoryRequest, RetainedHistory};
        if !self.online {
            return None;
        }
        let (timeline, request) = if in_thread {
            let thread = self.thread.as_ref()?;
            let mut key = thread.key.clone();
            key.message.clone_from(thread.root.as_ref()?);
            (&thread.timeline, HistoryRequest::Thread(key))
        } else {
            let mut key = self.page_key()?;
            key.anchor = Anchor::Latest;
            (&self.timeline, HistoryRequest::Conversation(key))
        };
        let (generation, ranges) = timeline.history.retained()?;
        Some(RetainedHistory {
            request,
            generation,
            ranges,
        })
    }

    pub(super) fn page_key(&self) -> Option<PageKey> {
        Some(PageKey {
            archive_proof: self.channel().and_then(|held| held.archive_proof.clone()),
            stream: self.stream.as_ref().filter(|_| self.online)?.clone(),
            anchor: self.anchor.clone(),
            include_ignored: self.include_ignored,
        })
    }
}
