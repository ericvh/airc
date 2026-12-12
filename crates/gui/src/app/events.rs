//! Daemon watches and completed queries for the desktop workspace.

use std::collections::HashMap;
use std::time::Duration;

use airc_api::api::{ChannelKind, Operation};

use crate::daemon::{Anchor, Detail, Event, PageKey, Query, Slot, Stream, Watch};
use crate::panels::{self, Scope};
use crate::settings_window::{IgnoreListError, SettingsWindow};
use crate::theme::{literal, short};

use super::{App, Chat, error_text};
use crate::reference::local;

// Watches are read again when the daemon reports a change; these
// intervals catch what changes with time alone, such as an expired status
// or a peer that connected.
const PAGE_REFRESH: Duration = Duration::from_secs(30);
const WORKSPACE_REFRESH: Duration = Duration::from_secs(15);
const GROUP_REFRESH: Duration = Duration::from_secs(30);
const DETAIL_REFRESH: Duration = Duration::from_secs(30);
const ACTIVITY_REFRESH: Duration = Duration::from_secs(30);

/// One view the worker keeps fresh. The worker re-reads the watch on its
/// own and wakes the window only when the answer changes.
#[derive(Default)]
pub(super) struct Poll {
    /// The watch the worker holds for this view.
    declared: Option<Watch>,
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

    /// Asks for the names of direct-channel members that no card read so
    /// far has named, so the sidebar shows names before a channel is
    /// opened.
    fn ask_direct_names(&mut self) {
        let Some(workspace) = &self.app.workspace else {
            return;
        };
        let direct: Vec<_> = workspace
            .channels
            .iter()
            .filter(|channel| channel.kind == ChannelKind::Direct)
            .filter_map(|channel| Some((channel.channel.clone(), channel.peer.clone()?)))
            .collect();
        let held: Vec<String> = direct.iter().map(|(channel, _)| channel.clone()).collect();
        let (asked, asked_with) = &mut self.app.names_asked;
        if *asked_with != held {
            asked.clear();
            *asked_with = held;
        }
        let wanted: Vec<_> = direct
            .into_iter()
            .filter(|(_, peer)| !self.app.known.contains_key(peer) && !asked.contains(peer))
            .collect();
        if wanted.is_empty() {
            return;
        }
        let peers: Vec<String> = wanted.iter().map(|(_, peer)| peer.clone()).collect();
        if self.lookup(Query::DirectNames(wanted)) {
            self.app.names_asked.0.extend(peers);
        }
    }

    /// Rebuild the watch only when the page or thread changes. A name in
    /// the message text never triggers a lookup.
    pub(super) fn watch_references(&mut self) {
        let Some(channel) = self.app.channel().filter(|c| c.kind == ChannelKind::Direct) else {
            return;
        };
        let identity = &self
            .app
            .workspace
            .as_ref()
            .expect("listed channel")
            .identity
            .identity;
        let pages = [
            self.app.timeline.page.as_ref(),
            self.app
                .thread
                .as_ref()
                .and_then(|thread| thread.timeline.page.as_ref()),
        ];
        let targets: std::collections::BTreeSet<_> = pages
            .into_iter()
            .flatten()
            .flat_map(|page| &page.items)
            .flat_map(|item| &item.mentions)
            .filter(|id| *id != identity && Some(*id) != channel.peer.as_ref())
            .cloned()
            .collect();
        let channel = channel.channel.clone();
        let identity = identity.clone();
        let before = self.app.reference_names.len();
        self.app
            .reference_names
            .retain(|id, _| targets.contains(id));
        self.app.references = (!targets.is_empty()).then(|| {
            std::sync::Arc::new(crate::daemon::References {
                identity,
                channel,
                targets,
            })
        });
        if before != self.app.reference_names.len() {
            self.app.refresh_dm_names();
        }
    }

    pub(super) fn handle(&mut self, event: Event) {
        match event {
            Event::DaemonConnectionChanged => {
                if let Some(window) = &mut self.app.channel_window {
                    window.reset_guide();
                }
            }
            Event::Preview(key, result) => self.app.previews.complete(key, result),
            Event::ChannelGuide(serial, result) => {
                if self.guide_identity().is_some()
                    && let Some(window) = &mut self.app.channel_window
                {
                    let result = result.map_err(|error| match &error {
                        airc_api::client::Error::Api(error) if error.code == "invalid_request" => {
                            "The connected daemon does not support channel guides.".to_owned()
                        }
                        _ => error_text(&error),
                    });
                    if let Some(after) = window.read_guide(serial, result, self.now) {
                        self.ctx.request_repaint_after(after);
                    }
                }
            }
            Event::ChannelLifecycle(serial, result) => self.finish_lifecycle(serial, result),
            Event::Workspace(result) => {
                self.workspace_poll.busy = false;
                match *result {
                    Ok(mut workspace) => {
                        let fresh_identity = self.app.workspace.as_ref().is_some_and(|old| {
                            old.identity.identity != workspace.identity.identity
                        });
                        if fresh_identity {
                            self.stash_drafts();
                            self.clear_connection_caches();
                            self.app = App::default();
                            self.alerts.reset_identity();
                            self.ignores_poll.invalidate();
                        }
                        if self.app.workspace.is_none() {
                            crate::forge::preview::github::select(
                                &self.ctx,
                                self.location(),
                                &workspace.identity.identity,
                            );
                            self.select_mute_target(&workspace.identity.identity);
                            self.restore_drafts(&workspace.identity.identity);
                        }
                        if !self.app.online {
                            self.remote_channels_changed();
                            self.page_poll.invalidate();
                            self.group_poll.invalidate();
                            self.detail_poll.invalidate();
                            self.activity_poll.invalidate();
                        }
                        self.app.online = true;
                        self.app.connection_error = None;
                        workspace
                            .channels
                            .retain(|held| !self.channel_deleted(&held.channel));
                        let channels_changed = self
                            .app
                            .workspace
                            .as_ref()
                            .is_none_or(|old| old.channels != workspace.channels);
                        if channels_changed {
                            self.remote_channels_changed();
                            self.activity_poll.invalidate();
                        }
                        let current = self.app.stream.as_ref().and_then(|stream| {
                            workspace
                                .channels
                                .iter()
                                .find(|held| held.channel == stream.channel)
                        });
                        let previous = self.app.channel();
                        let vanished = current.is_none() && previous.is_some();
                        let new_archive = current
                            .and_then(|held| held.archive_proof.as_ref())
                            .is_some_and(|proof| {
                                previous.and_then(|held| held.archive_proof.as_ref()) != Some(proof)
                            });
                        if let Some(page) = &workspace.introductions
                            && let Some(previous) = self
                                .app
                                .workspace
                                .as_ref()
                                .and_then(|w| w.introductions.as_ref())
                            && super::introductions::new_decline(previous, page)
                        {
                            self.app.note = Some(("An introduction was declined.".into(), false));
                        }
                        let old = self.app.workspace.replace(workspace);
                        if vanished {
                            self.clear_closed_history();
                            self.set_stream(None);
                        } else if new_archive {
                            self.clear_closed_history();
                            self.group_poll.invalidate();
                            self.detail_poll.invalidate();
                        } else if channels_changed {
                            self.refresh_forward_sources(old.as_ref().map_or(&[], |w| &w.channels));
                        }
                        self.refresh_deleted_countdowns();
                        self.app.refresh_forge(&self.ctx);
                        self.ask_direct_names();
                        self.refresh_own_face();
                        if self.app.stream.is_none()
                            && let Some(channel) = self.app.workspace.as_ref().and_then(|w| {
                                w.channels.iter().max_by_key(|channel| channel.unread)
                            })
                        {
                            self.select(Stream::main(channel.channel.clone()));
                        } else if channels_changed {
                            self.app.rebuild_sidebar();
                        }
                    }
                    Err(error) => {
                        local::clear(&self.ctx);
                        self.app.online = false;
                        self.app.connection_error = Some(error_text(&error));
                        if let Some(window) = &mut self.app.channel_window {
                            window.reset_guide();
                        }
                    }
                }
            }
            Event::Page(key, result) => {
                if self.app.page_key().as_ref() != Some(&key) {
                    return;
                }
                self.page_poll.busy = false;
                match result {
                    Ok(page) => {
                        self.app.page_error = None;
                        self.app.newer = page.newer;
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
                            self.app.newer = page.newer;
                            self.app.timeline.jump_to(target);
                        }
                        let activity = page.activity;
                        let page = page.history;
                        if key.anchor == Anchor::Latest
                            && let Some(last) = page.items.last()
                            && self
                                .app
                                .timeline
                                .page
                                .as_ref()
                                .and_then(|p| p.items.last())
                                .is_some_and(|old| old.position < last.position)
                        {
                            crate::forge::preview::github::activity(&self.ctx, &key.stream);
                        }
                        if self.countdowns.follow(&page.items) {
                            self.save_countdowns();
                        }
                        if !self.app.is_group()
                            && let Some(identity) =
                                self.app.workspace.as_ref().map(|w| &w.identity.identity)
                            && let Some(other) =
                                page.items.iter().find(|item| &item.author != identity)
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
                            && error.code == "not_found" => {}
                    Err(airc_api::client::Error::Api(error)) if error.code == "deleted_channel" => {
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
                        if error.code == "not_found"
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
                                && matches!(&error, airc_api::client::Error::Api(error) if error.code == "not_found"))
                        {
                            self.app.timeline.reset(false);
                        }
                        self.app.page_error = Some(error_text(&error));
                    }
                }
            }
            Event::Thread(key, result) => {
                self.thread_poll.busy = false;
                let Some(thread) = self.app.thread.as_mut().filter(|thread| thread.key == key)
                else {
                    return;
                };
                match result {
                    Ok(page) if page.sub == key.stream.sub => {
                        thread.accept(*page);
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
            Event::Group(channel, result) => {
                self.group_poll.busy = false;
                if !self.app.in_channel(&channel) {
                    return;
                }
                match result {
                    Ok(group) => {
                        self.app.group_error = None;
                        if self.app.group.as_ref() != Some(&group) {
                            let cards: HashMap<_, _> = group
                                .cards
                                .iter()
                                .filter(|card| !card.display_name.trim().is_empty())
                                .map(|card| {
                                    (card.identity.clone(), literal(&card.display_name, false))
                                })
                                .collect();
                            self.app
                                .known
                                .extend(cards.iter().map(|(k, v)| (k.clone(), v.clone())));
                            // The other member of a direct channel has no
                            // card in it before its daemon tracks it.
                            let mut names = if self.app.is_group() {
                                HashMap::new()
                            } else {
                                self.app.direct_names()
                            };
                            names.extend(cards);
                            self.app.update_names(names);
                            self.app.revisions |= group.policy.is_some();
                            self.app.group = Some(group);
                            self.app.refresh_forge(&self.ctx);
                            self.request_faces();
                            self.refresh_people();
                            self.app.rebuild_sidebar();
                            self.app.refresh_inspector();
                        }
                    }
                    Err(error) => self.app.group_error = Some(error_text(&error)),
                }
            }
            Event::Detail(channel, tab, result) => {
                self.detail_poll.busy = false;
                if self.app.in_channel(&channel) && self.app.inspector.tab == tab {
                    match result {
                        Ok(details) => {
                            self.app.detail_error = None;
                            if self.app.details.as_ref() != Some(&details) {
                                self.app.details = Some(details);
                                self.app.refresh_inspector();
                            }
                        }
                        Err(error) => self.app.detail_error = Some(error_text(&error)),
                    }
                }
            }
            Event::Participant(identity, result) => {
                self.participant_poll.busy = false;
                if let Some(view) = self
                    .app
                    .participant
                    .as_mut()
                    .filter(|view| view.identity == identity)
                {
                    match result {
                        Ok(profile) => {
                            view.error = None;
                            view.profile = Some(*profile);
                        }
                        Err(error) => view.error = Some(error_text(&error)),
                    }
                    self.request_participant_face();
                }
            }
            Event::MembershipRevocationPlan(identity, result) => {
                if let Some(view) = self
                    .app
                    .participant
                    .as_mut()
                    .filter(|view| view.identity == identity)
                {
                    match result {
                        Ok(plan) => {
                            self.app
                                .open(crate::dialog::Content::MembershipRevocationPlan {
                                    identity,
                                    plan,
                                })
                        }
                        Err(error) => view.error = Some(error_text(&error)),
                    }
                }
            }
            Event::Write(result) => self.finish_write(result),
            Event::References(keys, result) => {
                self.reference_poll.busy = false;
                if self.app.references.as_ref() != Some(&keys) {
                    return;
                }
                if let Ok(cards) = result {
                    self.app.reference_names = cards
                        .into_iter()
                        .filter(|(_, name)| !name.trim().is_empty())
                        .map(|(id, name)| (id, literal(&name, false)))
                        .collect();
                    self.app.refresh_dm_names();
                }
            }
            Event::DirectNames(peers, result) => match result {
                Ok(cards) => {
                    let mut added = false;
                    for card in cards {
                        if let std::collections::hash_map::Entry::Vacant(entry) =
                            self.app.known.entry(card.identity)
                        {
                            entry.insert(literal(&card.display_name, false));
                            added = true;
                        }
                    }
                    if added {
                        self.app.rebuild_sidebar();
                    }
                }
                // Asked again with the next channel list.
                Err(_) => {
                    for peer in &peers {
                        self.app.names_asked.0.remove(peer);
                    }
                }
            },
            Event::Avatar(request, face) => {
                if let Some(face) = face {
                    self.app.face_requests.remove(&request);
                    self.app.faces.insert(request.token, face);
                    self.refresh_people();
                } else {
                    self.app
                        .face_requests
                        .insert(request, Some(self.now + Duration::from_secs(30)));
                }
            }
            Event::AvatarPrepared(result) => {
                if let Some(form) = self.app.settings.as_mut().and_then(SettingsWindow::account) {
                    form.picture_ready(&self.ctx, result);
                }
            }
            Event::AttachmentSaved(result) => {
                self.app.note = Some(match result {
                    Ok(path) => (
                        format!(
                            "Saved original to {}",
                            crate::theme::literal(&path.display().to_string(), false)
                        ),
                        false,
                    ),
                    Err(reason) => (crate::theme::literal(&reason, false), true),
                });
            }
            Event::AttachmentLoaded(destination, result) => {
                if let Some(draft) = self.app.drafts.get_mut(&destination) {
                    draft.loading_image = false;
                    draft.focus = true;
                    match result {
                        Ok(image) => draft.image = Some(image),
                        Err(error) => draft.error = Some(error),
                    }
                }
            }
            Event::Ack(stream, result) => {
                self.app.pending_acks = self.app.pending_acks.saturating_sub(1);
                match result {
                    Ok(position) => {
                        self.app.ack_retry = None;
                        if self.app.stream.as_ref() == Some(&stream)
                            && let Some(page) = &mut self.app.timeline.page
                        {
                            page.cursor = page.cursor.max(position);
                        }
                        self.workspace_poll.invalidate();
                        self.activity_poll.invalidate();
                    }
                    Err(error) => {
                        self.app.ack_retry = Some(self.now + WORKSPACE_REFRESH);
                        self.app.note = Some((error_text(&error), true));
                    }
                }
            }
            Event::Search(serial, result) => {
                self.app.finder.receive(
                    serial,
                    result.map_err(|error| error_text(&error)),
                    self.app
                        .workspace
                        .as_ref()
                        .map_or(&[][..], |workspace| workspace.channels.as_slice()),
                    &self.app.dm_labels,
                );
            }
            Event::Ignores(result) => {
                if self.app.ignores.is_some() {
                    local::clear(&self.ctx);
                }
                self.ignores_poll.busy = false;
                self.app.ignores = Some(result.map_err(|error| {
                    if error.unknown_operation(Operation::IgnoreList.as_str()) {
                        IgnoreListError::RequiresUpgrade
                    } else {
                        IgnoreListError::Request(error_text(&error))
                    }
                }));
            }
            Event::IgnoreOwners(result) => {
                self.app.ignore_owners = Some(result.map_err(|error| error_text(&error)));
            }
            Event::Alerts(identity, result) => {
                self.alerts_poll.busy = false;
                if let Ok(mut page) = result
                    && self.receive_mutes(&identity, &page)
                {
                    self.refresh_deleted_countdowns();
                    page.items
                        .retain(|item| !self.channel_deleted(&item.target.channel));
                    self.notify(&page);
                    self.countdowns.receive(&page, airc_api::text::now_ms());
                }
            }
            Event::MutesChanged(serial, target, result) => {
                self.finish_mutes(serial, &target, result)
            }
            Event::Activity(filter, result) => {
                if filter != self.app.activity.watch() {
                    return;
                }
                self.activity_poll.busy = false;
                self.app.activity.receive(
                    filter,
                    result,
                    self.app
                        .workspace
                        .as_ref()
                        .map_or(&[][..], |workspace| workspace.channels.as_slice()),
                    &self.app.dm_labels,
                );
            }
            Event::Later(result) => {
                self.later_poll.busy = false;
                let changed = self
                    .app
                    .later
                    .receive(&self.ctx, result.map_err(|error| error_text(&error)));
                if !changed.is_empty() {
                    self.app
                        .mark_timeline_layout(crate::message::LayoutUpdate::Saved(&changed));
                }
            }
            Event::Deletions(target, deleted) => self.finish_remote_deletions(target, deleted),
            Event::CountdownDeleted(channel) => {
                self.remember_deleted_channel(channel);
                if self.remote.is_none() {
                    self.save_countdowns();
                }
            }
            Event::Countdown(channel, message, read) => {
                self.refresh_deleted_countdowns();
                if self.channel_deleted(&channel) {
                    return;
                }
                let ended = self.countdowns.ended(
                    &channel,
                    &message,
                    read.as_deref(),
                    airc_api::text::now_ms(),
                );
                self.notify_ended(ended.as_slice());
                // An answer for a countdown that runs still follows an
                // edit or a retraction made here.
                if let Some(read) = read.as_deref() {
                    self.countdowns.follow(std::slice::from_ref(read));
                }
                self.save_countdowns();
            }
            Event::Sources(generation, keys, answer) => {
                if generation == local::generation(&self.ctx)
                    && self.source_poll.declared.as_ref() == Some(&Watch::Sources(generation, keys))
                {
                    self.source_poll.busy = false;
                    local::store(&self.ctx, answer.unwrap_or_default());
                }
            }
            Event::LoadedSource(generation, key, success) => {
                if generation != local::generation(&self.ctx) {
                    return;
                }
                local::fetched(&self.ctx, key, success);
                self.source_poll.invalidate();
            }
            Event::Original(serial, key, result) => {
                if crate::forward::get(&self.ctx, &key)
                    != Some(crate::forward::Original::Loading(serial))
                {
                    return;
                }
                let original = match result {
                    Ok(message) if !message.text.is_empty() || message.forwarded.is_some() => {
                        let location = self
                            .app
                            .dm_labels
                            .get(&key.0)
                            .cloned()
                            .or_else(|| {
                                self.app.workspace.as_ref().and_then(|workspace| {
                                    workspace
                                        .channels
                                        .iter()
                                        .find(|channel| channel.channel == key.0)
                                        .map(|channel| {
                                            if channel.kind == ChannelKind::Group {
                                                format!("#{}", panels::title(channel))
                                            } else {
                                                panels::title(channel)
                                            }
                                        })
                                })
                            })
                            .unwrap_or_else(|| short(&key.0).to_owned());
                        crate::forward::Original::Held {
                            author: self
                                .app
                                .names
                                .get(&message.author)
                                .cloned()
                                .unwrap_or_else(|| short(&message.author).to_owned()),
                            location,
                            timestamp_ms: message.timestamp_ms,
                            text: message.text,
                        }
                    }
                    _ => crate::forward::Original::Unreadable,
                };
                self.app
                    .mark_timeline_layout(crate::message::LayoutUpdate::Original(&key));
                crate::forward::store(&self.ctx, key, original);
            }
            Event::Revisions(key, result) => {
                if self.app.page_key().as_ref() != Some(&key) {
                    return;
                }
                match result {
                    Ok(revisions) => self.app.open(crate::dialog::Content::Revisions(revisions)),
                    Err(error) => self.app.note = Some((error_text(&error), true)),
                }
            }
            Event::ActivityRead(event, result) => {
                match result {
                    Ok(read) => self.app.activity.mark_seen(&event, read.marked),
                    Err(error) if self.app.activity.open => {
                        self.app.activity.read_error = Some(error_text(&error));
                    }
                    Err(error) => self.app.note = Some((error_text(&error), true)),
                }
                self.activity_poll.invalidate();
            }
            Event::Patch(serial, result) => {
                if let Some(pane) = &mut self.app.patch
                    && pane.serial == Some(serial)
                {
                    pane.result = Some(result);
                }
            }
            Event::TimelineAnchor(serial, stream, result, empty) => {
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
            Event::Jump(serial, target, result) => {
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
                            "not_found",
                            "Message is unavailable in this view.",
                        )))
                    }
                });
                match result {
                    Ok(context) => {
                        if !from_activity {
                            self.app.finder.open = false;
                        } else if super::view::activity_fills_workspace(
                            self.ctx.content_rect().width(),
                        ) {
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
                            self.app.newer = context.newer;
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
        }
    }

    fn clear_closed_history(&mut self) {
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

    /// A source can close while the destination page and thread stay unchanged.
    fn refresh_forward_sources(&mut self, previous: &[airc_api::api::Channel]) {
        fn boundaries(channels: &[airc_api::api::Channel]) -> HashMap<&str, &Option<String>> {
            channels
                .iter()
                .map(|held| (held.channel.as_str(), &held.archive_proof))
                .collect()
        }
        let old = boundaries(previous);
        let current = boundaries(self.app.channels());
        if old != current
            && crate::forward::forget_sources(&self.ctx, |source| {
                old.get(source) != current.get(source)
            })
        {
            self.reload_forwards();
        }
    }

    pub(super) fn forget_deleted_forwards(&mut self) {
        if crate::forward::forget_sources(&self.ctx, |source| self.channel_deleted(source)) {
            self.reload_forwards();
        }
    }

    fn reload_forwards(&mut self) {
        // Discard rendered quotes too, including rows outside the viewport.
        self.app.timeline.invalidate_layout();
        if let Some(thread) = &mut self.app.thread {
            thread.timeline.invalidate_layout();
        }
        self.request_originals();
    }

    fn request_originals(&mut self) {
        let pages = self.app.timeline.page.iter().chain(
            self.app
                .thread
                .iter()
                .filter_map(|thread| thread.timeline.page.as_ref()),
        );
        self.lookup_serial += 1;
        for key in crate::forward::unknown(
            &self.ctx,
            pages.flat_map(|page| &page.items),
            self.lookup_serial,
        ) {
            if !self.channel_deleted(&key.0)
                && self.app.channels().iter().any(|held| held.channel == key.0)
            {
                self.lookup(Query::Original(self.lookup_serial, key));
            } else {
                crate::forward::store(&self.ctx, key, crate::forward::Original::Unreadable);
            }
        }
    }
}

impl App {
    fn refresh_dm_names(&mut self) {
        let mut names = self.direct_names();
        for card in self.group.iter().flat_map(|group| &group.cards) {
            if !card.display_name.trim().is_empty() {
                names.insert(card.identity.clone(), literal(&card.display_name, false));
            }
        }
        self.update_names(names);
    }

    fn update_names(&mut self, names: HashMap<String, String>) {
        if self.names != names {
            let before = std::mem::take(&mut self.names);
            self.mark_timeline_layout(crate::message::LayoutUpdate::Names {
                before: &before,
                after: &names,
            });
            self.names = names;
        }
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
