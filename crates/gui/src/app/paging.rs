//! Pages of the open conversation and its thread, and jumps to a message.

use airc_api::api::{self, Request};
use airc_api::client::Error;

use crate::attachment::Destination;
use crate::composer;
use crate::daemon::{Anchor, Page, PageKey, Query, Stream, Target, ThreadKey};
use crate::panels::Scope;
use crate::theme::{literal, short};

use super::writes::PendingWrite;
use super::{Chat, error_text};

impl Chat {
    pub(super) fn receive_page(&mut self, key: PageKey, result: Result<Page, Error>) {
        if self.app.page_key().as_ref() != Some(&key) {
            return;
        }
        self.page_poll.busy = false;
        match result {
            Ok(page) => {
                self.app.page_error = None;
                if let Anchor::Detached(target) = &self.app.anchor {
                    let target = target.clone();
                    if let Some(root) = page
                        .activity
                        .iter()
                        .find(|activity| activity.message == target)
                        .and_then(|activity| activity.root.clone())
                    {
                        self.history(Anchor::Around(root.clone()));
                        self.app.timeline.jump_to(root);
                        self.open_thread(target, false, None);
                        return;
                    }
                    self.history(Anchor::Around(target.clone()));
                    self.app.timeline.jump_to(target);
                }
                self.app.timeline.newer = self.app.anchor != Anchor::Latest && page.newer;
                let activity = page.activity;
                let page = page.history;
                if key.anchor == Anchor::Latest && self.app.timeline.advances(page.items.last()) {
                    crate::forge::preview::github::activity(&self.ctx, &key.stream);
                }
                if self.countdowns.follow(&page.items) {
                    self.save_countdowns();
                }
                if !self.app.is_group()
                    && let Some(identity) =
                        self.app.workspace.as_ref().map(|w| &w.identity.identity)
                    && let Some(other) = page.items.iter().find(|item| &item.author != identity)
                {
                    let label = literal(short(&other.author), false);
                    if let std::collections::hash_map::Entry::Vacant(entry) =
                        self.app.dm_labels.entry(key.stream.channel)
                    {
                        entry.insert(label);
                        self.app.rebuild_sidebar();
                    }
                }
                self.app.timeline.accept_with_activity(page, activity);
                self.watch_references();
                self.request_originals();
            }
            Err(airc_api::client::Error::Api(error))
                if matches!(key.anchor, Anchor::Detached(_))
                    && error.code == airc_api::api::code::NOT_FOUND => {}
            Err(airc_api::client::Error::Api(error))
                if error.code == airc_api::api::code::DELETED_CHANNEL =>
            {
                let channel = key.stream.channel;
                self.remember_deleted_channel(channel.clone());
                if let Some(workspace) = &mut self.app.workspace {
                    workspace.channels.retain(|held| held.channel != channel);
                }
                self.clear_closed_history();
                self.set_stream(None);
                self.workspace_poll.invalidate();
            }
            Err(airc_api::client::Error::Api(error))
                if error.code == airc_api::api::code::NOT_FOUND
                    && key.archive_proof.is_some()
                    && key.stream.sub.is_some()
                    && matches!(
                        key.anchor,
                        Anchor::Latest | Anchor::Before(_) | Anchor::After(_)
                    ) =>
            {
                self.select(Stream::main(key.stream.channel));
            }
            Err(error) => {
                if matches!(key.anchor, Anchor::Around(_))
                    || (key.stream.sub.is_some()
                        && matches!(&error, airc_api::client::Error::Api(error) if error.code == airc_api::api::code::NOT_FOUND))
                {
                    self.app.timeline.reset(false);
                }
                self.app.page_error = Some(error_text(&error));
            }
        }
    }

    pub(super) fn receive_thread(
        &mut self,
        key: ThreadKey,
        result: Result<Box<api::ThreadPage>, Error>,
    ) {
        self.thread_poll.busy = false;
        let Some(thread) = self.app.thread.as_mut().filter(|thread| thread.key == key) else {
            return;
        };
        match result {
            Ok(page) if page.sub == key.stream.sub => {
                thread.accept(&self.ctx, *page);
                let notice = thread.activity.take();
                self.watch_references();
                self.request_originals();
                if let Some(notice) = notice {
                    self.lookup(Query::ActivityRead(notice));
                }
            }
            Ok(_) => thread.error = Some("This message belongs to another stream.".into()),
            Err(error) => {
                thread.timeline.reset(false);
                thread.error = Some(error_text(&error));
            }
        }
    }

    pub(super) fn receive_anchor(
        &mut self,
        serial: u64,
        stream: Stream,
        result: Result<Option<String>, Error>,
        empty: Option<&'static str>,
    ) {
        if self
            .app
            .pending_jump
            .is_none_or(|jump| jump.serial != serial)
        {
            return;
        }
        self.app.pending_jump = None;
        if self.app.stream.as_ref() != Some(&stream) {
            return;
        }
        match (result, empty) {
            (Ok(Some(message)), _) => {
                self.history(Anchor::Around(message.clone()));
                self.app.timeline.jump_to(message);
            }
            (Ok(None), Some(note)) => self.app.note = Some((note.into(), false)),
            (Ok(None), None) => {}
            (Err(error), _) => self.app.note = Some((error_text(&error), true)),
        }
    }

    pub(super) fn receive_jump(
        &mut self,
        serial: u64,
        target: Target,
        result: Result<api::MessageContext, Error>,
    ) {
        if self
            .app
            .pending_jump
            .is_none_or(|jump| jump.serial != serial)
        {
            return;
        }
        self.app.pending_jump = None;
        let from_activity = target.activity.is_some();
        let result = result.and_then(|context| {
            if context
                .page
                .items
                .iter()
                .any(|item| item.id == target.message && crate::timeline::has_row(item))
            {
                Ok(context)
            } else {
                Err(airc_api::client::Error::Api(airc_api::api::Error::new(
                    airc_api::api::code::NOT_FOUND,
                    "Message is unavailable in this view.",
                )))
            }
        });
        match result {
            Ok(context) => {
                if !from_activity {
                    self.app.finder.open = false;
                } else if super::view::activity_fills_workspace(self.ctx.content_rect().width()) {
                    self.app.activity.open = false;
                }
                self.app.scope = Scope::Home;
                self.app.filter.clear();
                self.select(Stream {
                    channel: target.channel.clone(),
                    sub: context.sub,
                });
                self.app.rebuild_sidebar();
                let detached = context
                    .page
                    .items
                    .first()
                    .is_some_and(|item| item.position == 0);
                let root = context
                    .activity
                    .iter()
                    .find(|activity| activity.message == target.message)
                    .and_then(|activity| activity.root.clone());
                if let Some(root) = root {
                    self.app.activity.open = false;
                    self.history(Anchor::Around(root.clone()));
                    self.app.timeline.jump_to(root);
                    self.open_thread(target.message, false, target.activity);
                } else {
                    self.app.thread = None;
                    self.history(if detached {
                        Anchor::Detached(target.message.clone())
                    } else {
                        Anchor::Around(target.message.clone())
                    });
                    self.app.timeline.newer = context.newer;
                    self.app
                        .timeline
                        .accept_with_activity(context.page, context.activity);
                    self.watch_references();
                    self.app.timeline.jump_to(target.message);
                    if let Some(notice) = target.activity {
                        self.lookup(Query::ActivityRead(notice));
                    }
                }
            }
            Err(error) => {
                let note = error_text(&error);
                if from_activity {
                    self.app.activity.jump_error = Some(note);
                } else if self.app.finder.open {
                    self.app.finder.jump_error = Some(note);
                } else {
                    self.app.note = Some((note, true));
                }
            }
        }
    }

    pub(super) fn select_stream(&mut self, stream: Stream) {
        self.app.pending_jump = None;
        if self.app.stream.as_ref() == Some(&stream) && self.app.anchor != Anchor::Latest {
            self.history(Anchor::Latest);
        }
        self.select(stream);
    }

    pub(super) fn first_unread(&mut self) {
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

    pub(super) fn show_latest(&mut self) {
        self.app.pending_jump = None;
        if self.app.anchor != Anchor::Latest {
            self.history(Anchor::Latest);
        } else {
            self.app.timeline.jump_latest();
        }
    }

    pub(super) fn jump_date(&mut self, at_ms: Option<u64>) {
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

    pub(super) fn close_thread(&mut self) {
        self.app.thread = None;
        self.watch_references();
    }

    pub(super) fn watch_thread(&mut self, watch: bool) {
        if let Some(thread) = &self.app.thread {
            self.begin_write(
                Request::MessageWatch(api::op::MessageWatch {
                    channel: thread.key.stream.channel.clone(),
                    message: thread.key.message.clone(),
                    watch: Some(watch),
                }),
                PendingWrite::Watch,
            );
        }
    }

    pub(super) fn page_thread(&mut self, before: Option<u64>, after: Option<u64>) {
        if let Some(thread) = &mut self.app.thread {
            thread.key.before = before;
            thread.key.after = after;
            thread.timeline.reset(after.is_none());
            self.thread_poll.invalidate();
        }
    }

    pub(super) fn thread_latest(&mut self) {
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

    pub(super) fn compose_reply(&mut self, action: composer::Action) {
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

    pub(super) fn open_reference(&mut self, id: String) {
        if let Some(stream) = &self.app.stream {
            self.jump(Target {
                channel: stream.channel.clone(),
                message: id,
                fetch: true,
                activity: None,
            });
        }
    }
}
