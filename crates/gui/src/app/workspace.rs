//! Conversation selection and the state shared by workspace panels.

use std::collections::HashMap;

use airc_api::api::{self, Request, Role};
use airc_state::settings::SettingsFile;

use crate::daemon::{Anchor, Query, Stream, Target};
use crate::dialog::{Content, Dialog};
use crate::message;
use crate::panels;
use crate::participant::{self, ParticipantView};
use crate::people::{self, People};
use crate::preferences::Preferences;
use crate::settings_window::Pane;
use crate::theme::{literal, short};
use crate::thread::Thread;

use super::{App, Chat, JumpSource, PendingJump, actions::Action, writes::PendingWrite};

impl Chat {
    pub(super) fn select(&mut self, stream: Stream) {
        self.set_stream(Some(stream));
    }

    pub(super) fn set_stream(&mut self, stream: Option<Stream>) {
        if self.app.stream == stream {
            return;
        }
        crate::reference::local::clear(&self.ctx);
        self.source_poll.invalidate();
        let same_group = stream
            .as_ref()
            .is_some_and(|stream| self.app.in_channel(&stream.channel));
        self.app.pending_jump = None;
        self.app.held_unread = None;
        self.app.stream = stream;
        self.app.thread = None;
        self.app.anchor = Anchor::Latest;
        self.app.page_error = None;
        self.app.note = None;
        self.app.timeline.reset(true);
        self.page_poll.invalidate();
        if !same_group {
            if self
                .app
                .channel_window
                .as_ref()
                .is_some_and(|window| !window.keeps_lifecycle_receipt())
            {
                self.app.channel_window = None;
            }
            self.app.inspector.reveal_task(None);
            self.app.group = None;
            self.app.group_error = None;
            self.app.details = None;
            self.app.detail_error = None;
            self.app.names.clear();
            self.app.references = None;
            self.app.reference_names.clear();
            if !self.app.is_group() {
                self.app.names = self.app.direct_names();
            }
            self.app.refresh_inspector();
            self.group_poll.invalidate();
            self.detail_poll.invalidate();
        }
        if !self.app.is_group() {
            self.app.details_open = false;
        }
        self.app.rebuild_sidebar();
    }

    pub(super) fn history(&mut self, anchor: Anchor) {
        self.app.pending_jump = None;
        self.app
            .timeline
            .reset(matches!(anchor, Anchor::Latest | Anchor::Before(_)));
        self.app.timeline.history.browsing = anchor != Anchor::Latest;
        self.app.anchor = anchor;
        self.app.note = None;
        self.app.page_error = None;
        self.page_poll.invalidate();
    }

    pub(super) fn jump(&mut self, target: Target) {
        self.lookup_serial += 1;
        let source = if target.activity.is_some() {
            JumpSource::Activity
        } else if self.app.finder.open {
            JumpSource::Search
        } else {
            JumpSource::Conversation
        };
        if self.lookup(Query::Jump(
            self.lookup_serial,
            target,
            self.app.include_ignored,
        )) {
            self.app.pending_jump = Some(PendingJump {
                serial: self.lookup_serial,
                source,
            });
            match source {
                JumpSource::Activity => self.app.activity.jump_error = None,
                JumpSource::Search => self.app.finder.jump_error = None,
                JumpSource::Conversation => {}
            }
        }
    }

    /// Shows the direct channel with `identity`, opening it when the daemon
    /// does not track it yet. `name` is what the click showed; without it
    /// the name the open channel knows the identity by is used.
    pub(super) fn direct(&mut self, identity: String, name: Option<String>) {
        let Some(workspace) = &self.app.workspace else {
            return;
        };
        if workspace.identity.identity == identity {
            return;
        }
        let label = name
            .or_else(|| self.app.names.get(&identity).cloned())
            .or_else(|| self.app.known.get(&identity).cloned())
            .unwrap_or_else(|| literal(short(&identity), false));
        let held = workspace
            .channels
            .iter()
            .find(|channel| channel.peer.as_deref() == Some(identity.as_str()))
            .map(|channel| channel.channel.clone());
        match held {
            Some(channel) => {
                self.app.dm_labels.insert(channel.clone(), label);
                self.select(Stream::main(channel));
            }
            None => self.begin_write(
                Request::ChannelDirect(api::op::ChannelDirect { identity }),
                PendingWrite::Direct(label),
            ),
        }
    }

    pub(super) fn open_thread(&mut self, message: String, focus: bool, activity: Option<String>) {
        if let Some(stream) = self.app.stream.clone() {
            self.act(Action::CloseActivity);
            self.app.participant = None;
            let mut thread = Thread::new(stream, message, focus, activity);
            thread.key.include_ignored = self.app.include_ignored;
            self.app.thread = Some(thread);
            self.thread_poll.invalidate();
        }
    }

    /// Opens the participant pane of `identity`, or the settings window for this
    /// identity's own.
    pub(super) fn open_participant(&mut self, identity: String) {
        let Some(workspace) = &self.app.workspace else {
            return;
        };
        if workspace.identity.identity == identity {
            self.open_settings(Pane::Profile);
            return;
        }
        self.act(Action::CloseActivity);
        if self.app.participant.as_ref().map(|view| &view.identity) != Some(&identity) {
            self.app.participant = Some(ParticipantView::new(identity));
        }
        self.participant_poll.invalidate();
    }

    /// Asks for the picture of the participant whose profile is open.
    pub(super) fn request_participant_face(&mut self) {
        if !self.preferences.pictures {
            return;
        }
        let Some((profile, channel)) = self.app.participant.as_ref().and_then(|view| {
            let profile = view.profile.as_ref()?;
            Some((profile, profile.card_channel.clone()?))
        }) else {
            return;
        };
        let Some(token) = profile
            .card
            .as_ref()
            .and_then(|card| card.avatar.as_ref())
            .map(|avatar| avatar.token.clone())
        else {
            return;
        };
        let identity = profile.identity.clone();
        self.request_face(crate::daemon::AvatarRequest {
            channel,
            identity,
            token,
        });
    }

    /// Decodes the profile's own avatar when it changes.
    pub(super) fn refresh_own_face(&mut self) {
        let hex = self
            .app
            .workspace
            .as_ref()
            .and_then(|workspace| workspace.profile.card.as_ref())
            .and_then(|card| card.avatar.clone());
        if self.app.own_face.as_ref().map(|(old, _)| old) == hex.as_ref() {
            return;
        }
        self.app.own_face = hex.and_then(|hex| {
            let face =
                airc_api::text::unhex(&hex).and_then(|bytes| people::texture(&self.ctx, &bytes))?;
            Some((hex, face))
        });
        self.refresh_people();
    }

    /// Asks for the avatars of the channel in view that are not loaded.
    pub(super) fn request_faces(&mut self) {
        let Some(group) = &self.app.group else {
            return;
        };
        let Some(stream) = &self.app.stream else {
            return;
        };
        let wanted: Vec<_> = group
            .cards
            .iter()
            .filter(|card| self.preferences.pictures || card.me)
            .filter_map(|card| Some((card.identity.clone(), card.avatar.as_ref()?.token.clone())))
            .filter(|(_, token)| !self.app.faces.contains_key(token))
            .collect();
        let channel = stream.channel.clone();
        for (identity, token) in wanted {
            self.request_face(crate::daemon::AvatarRequest {
                channel: channel.clone(),
                identity,
                token,
            });
        }
    }

    pub(super) fn request_face(&mut self, request: crate::daemon::AvatarRequest) {
        let now = self.now;
        self.app
            .face_requests
            .retain(|_, retry| retry.is_none_or(|retry| now < retry));
        if !self.app.faces.contains_key(&request.token)
            && !self.app.face_requests.contains_key(&request)
            && self.lookup(Query::Avatar(request.clone()))
        {
            self.app.face_requests.insert(request, None);
        }
    }

    /// Publishes pictures and statuses of the channel in view, and of the
    /// local identity, to the views painted from now on.
    pub(super) fn refresh_people(&self) {
        let mut people = People {
            names: self.app.known.clone(),
            ..People::default()
        };
        if let Some(group) = &self.app.group {
            for card in &group.cards {
                if let Some(face) = card
                    .avatar
                    .as_ref()
                    .filter(|_| self.preferences.pictures || card.me)
                    .and_then(|avatar| self.app.faces.get(&avatar.token))
                {
                    people.faces.insert(card.identity.clone(), face.clone());
                }
            }
            people.group = self.app.stream.as_ref().map(|s| s.channel.clone());
            people.subchannels = group
                .subchannels
                .iter()
                .filter_map(|s| Some((s.path.clone()?, s.id.clone())))
                .collect();
            people.paths = group
                .subchannels
                .iter()
                .map(|s| (s.id.clone(), s.path.as_ref().unwrap_or(&s.name).clone()))
                .collect();
            people.roles = group
                .members
                .iter()
                .map(|m| (m.identity.clone(), crate::theme::role(m.role)))
                .collect();
            people.glances = participant::glances(&group.cards);
            for member in &group.members {
                if member.identity != member.owner {
                    let glance = people.glances.entry(member.identity.clone()).or_default();
                    glance.owner.get_or_insert_with(|| member.owner.clone());
                }
            }
            for status in &group.statuses {
                people
                    .statuses
                    .insert(status.identity.clone(), status.status.clone());
            }
        }
        if let Some(workspace) = &self.app.workspace {
            people.channels = workspace
                .channels
                .iter()
                .map(|c| (c.channel.clone(), crate::panels::title(c)))
                .collect();
            let me = &workspace.identity.identity;
            people.me = Some(me.clone());
            if let Some((_, face)) = &self.app.own_face {
                people
                    .faces
                    .entry(me.clone())
                    .or_insert_with(|| face.clone());
            }
            match &workspace.profile.status {
                Some(status) => {
                    people.statuses.insert(me.clone(), status.clone());
                }
                None => {
                    people.statuses.remove(me);
                }
            }
        }
        people.store(&self.ctx);
    }

    pub(super) fn set_preferences(&mut self, preferences: Preferences) {
        let before = std::mem::replace(&mut self.preferences, preferences.clone());
        preferences.clone().store(&self.ctx);
        let saved = crate::settings::Settings::update(&self.paths, |settings| {
            settings.preferences = preferences.clone();
        });
        if let Err(error) = saved
            && let Some(window) = &mut self.app.settings
        {
            window.preferences_error(format!("Could not save preferences: {error}"));
        }
        if before.clock != preferences.clock {
            self.app
                .mark_timeline_layout(crate::message::LayoutUpdate::Clock);
        }
        if before.pictures != preferences.pictures {
            self.request_faces();
            self.refresh_people();
        }
        if before.update_check != preferences.update_check {
            self.updates.asking = false;
            self.updates
                .check_if_due(&self.ctx, preferences.update_check);
        }
    }
}

impl App {
    /// Applies the forge settings of the listed channels and of the open
    /// group's sub-channels, laying messages out again when they changed.
    pub(super) fn refresh_forge(&mut self, ctx: &egui::Context) {
        let channels = self.channels();
        let group = self
            .stream
            .as_ref()
            .zip(self.group.as_ref())
            .map(|(stream, group)| (stream.channel.as_str(), group.subchannels.as_slice()));
        if crate::forge::Links::new(channels, group).store(ctx) {
            crate::forge::preview::github::invalidate(ctx);
            self.mark_timeline_layout(crate::message::LayoutUpdate::Forge);
        }
    }

    pub(super) fn mark_timeline_layout(&mut self, update: crate::message::LayoutUpdate<'_>) {
        self.timeline.mark_layout(update);
        if let Some(thread) = &mut self.thread {
            thread.timeline.mark_layout(update);
        }
    }

    pub(super) fn open(&mut self, content: Content) {
        if self.pending_write.is_none() {
            self.modal = Some(Dialog::new(content));
        }
    }

    pub(super) fn in_channel(&self, channel: &str) -> bool {
        self.stream.as_ref().is_some_and(|s| s.channel == channel)
    }

    pub(super) fn cancel_jump(&mut self, source: JumpSource) {
        if self.jumping(source) {
            self.pending_jump = None;
        }
    }

    pub(super) fn jumping(&self, source: JumpSource) -> bool {
        self.pending_jump.is_some_and(|jump| jump.source == source)
    }

    pub(super) fn channel(&self) -> Option<&api::Channel> {
        let current = &self.stream.as_ref()?.channel;
        self.channels().iter().find(|c| &c.channel == current)
    }

    /// The listed channels; none before the workspace loads.
    pub(super) fn channels(&self) -> &[api::Channel] {
        self.workspace
            .as_ref()
            .map_or(&[][..], |workspace| workspace.channels.as_slice())
    }

    /// The message `id` as the timeline or the open thread holds it.
    pub(super) fn item(&self, id: &str) -> Option<&api::Message> {
        self.timeline
            .item(id)
            .or_else(|| self.thread.as_ref()?.timeline.item(id))
    }

    pub(super) fn is_group(&self) -> bool {
        self.channel().map_or_else(
            || {
                self.stream.as_ref().is_some_and(|s| {
                    airc_api::text::parse_channel(&s.channel).is_some_and(|id| !id.is_direct())
                })
            },
            |channel| channel.kind == api::ChannelKind::Group,
        )
    }

    pub(super) fn can_watch_timeline(&self) -> bool {
        self.online && self.is_group() && !matches!(self.anchor, Anchor::Detached(_))
    }

    /// The boundary bar of the open channel, if it has one.
    pub(super) fn boundary(&self) -> Option<crate::succession::Boundary> {
        let channels = self.channels();
        crate::succession::Boundary::of(self.channel()?, channels)
    }

    /// Where the composer's message goes: the open channel, or the
    /// successor of an open source channel. `None` when it can go nowhere.
    pub(super) fn send_channel(&self, channel: &str) -> Option<String> {
        let channels = self.channels();
        crate::succession::destination(channels, channel)
    }

    pub(super) fn archived(&self) -> bool {
        self.channel()
            .is_some_and(|channel| channel.archive_proof.is_some())
    }

    pub(super) fn can_write(&self) -> bool {
        self.online
            && self.stream.as_ref().is_some_and(|stream| {
                let sub = self.subchannel();
                self.send_channel(&stream.channel).is_some()
                    && (stream.sub.is_none() || sub.is_some_and(|sub| !sub.archived))
                    && (!self.is_group()
                        || self.group.as_ref().is_some_and(|group| {
                            group
                                .members
                                .iter()
                                .any(|member| member.me && member.role != Role::Reader)
                        }))
            })
    }

    /// Whether the reader may edit its chat messages here, and whether it
    /// may retract other members' as a moderator: [`message::Revising::of`].
    pub(super) fn revise_permissions(&self) -> message::Revising {
        if self.archived() {
            return message::Revising::default();
        }
        let group = self.group.as_ref();
        message::Revising::of(
            self.is_group(),
            self.revisions,
            group.and_then(|group| group.policy.as_ref()),
            group.and_then(|group| {
                group
                    .members
                    .iter()
                    .find(|member| member.me)
                    .map(|member| member.role)
            }),
        )
    }

    pub(super) fn channel_title(&self) -> String {
        self.stream
            .as_ref()
            .and_then(|s| self.dm_labels.get(&s.channel))
            .cloned()
            .or_else(|| self.channel().map(panels::title))
            .unwrap_or_else(|| "Conversation".to_owned())
    }

    pub(super) fn subchannel(&self) -> Option<&api::Subchannel> {
        let id = self.stream.as_ref()?.sub.as_ref()?;
        self.group
            .as_ref()?
            .subchannels
            .iter()
            .find(|sub| &sub.id == id)
    }

    /// The other members of the open channel that have a display name, by
    /// name: those a message can address with `@`.
    pub(super) fn people(&self) -> Vec<(String, String)> {
        let me = self
            .workspace
            .as_ref()
            .map(|w| w.identity.identity.as_str());
        let mut people: Vec<_> = self
            .names
            .iter()
            .filter(|(identity, _)| Some(identity.as_str()) != me)
            .map(|(identity, name)| (identity.clone(), name.clone()))
            .collect();
        people.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
        people
    }

    /// Task recipients can be selected by key even before they publish a name.
    pub(super) fn task_people(&self) -> Vec<(String, String)> {
        let mut people = self.people();
        if let Some(group) = &self.group {
            for member in &group.members {
                if !member.me && !self.names.contains_key(&member.identity) {
                    people.push((member.identity.clone(), String::new()));
                }
            }
        }
        people
    }

    /// The names a direct channel shows its members by: those read from
    /// group channels, and this identity's own.
    pub(super) fn direct_names(&self) -> HashMap<String, String> {
        let mut names = self.known.clone();
        names.extend(self.reference_names.clone());
        if let Some(workspace) = &self.workspace
            && let Some(card) = &workspace.profile.card
            && !card.display_name.trim().is_empty()
        {
            names.insert(
                workspace.identity.identity.clone(),
                literal(&card.display_name, false),
            );
        }
        names
    }

    /// Every name this desktop holds for a participant: those of direct
    /// channels and of every group read so far, with the open channel's
    /// own cards taking precedence. Introductions use it, since either
    /// participant may belong to any channel.
    pub(super) fn participant_names(&self) -> HashMap<String, String> {
        let mut names = self.direct_names();
        names.extend(self.names.clone());
        names
    }

    /// The listed stream that stands for the open one: the open stream, or
    /// the main stream of the successor that lists an open source channel.
    pub(super) fn listed_stream(&self) -> Option<Stream> {
        let stream = self.stream.as_ref()?;
        let channels = self.channels();
        let conversation = crate::succession::conversation(channels, &stream.channel);
        Some(if conversation == stream.channel {
            stream.clone()
        } else {
            Stream::main(conversation)
        })
    }

    pub(super) fn rebuild_sidebar(&mut self) {
        // A direct channel is listed under the known name of its other
        // member.
        if let Some(workspace) = &self.workspace {
            for channel in &workspace.channels {
                if let Some(name) = channel.peer.as_ref().and_then(|peer| self.known.get(peer)) {
                    self.dm_labels.insert(channel.channel.clone(), name.clone());
                }
            }
        }
        let channels = self.channels();
        // A source channel with a tracked successor is listed under it, and
        // the successor's row is selected while the source is open.
        let hidden = crate::succession::listed_under_successor(channels);
        let listed: Vec<api::Channel> = channels
            .iter()
            .filter(|channel| !hidden.contains(&channel.channel))
            .cloned()
            .collect();
        let selected = self.listed_stream();
        self.sidebar.rebuild(
            &listed,
            selected.as_ref(),
            self.group.as_ref(),
            &self.filter,
            &self.dm_labels,
            self.scope,
        );
        self.sidebar.mark_muted(&self.muted);
    }

    pub(super) fn refresh_inspector(&mut self) {
        if !self.details_open {
            return;
        }
        self.inspector
            .refresh(self.group.as_ref(), self.details.as_ref(), &self.names);
    }
}
