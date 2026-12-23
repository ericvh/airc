//! Groups, their details and guides, participant panes, and the names
//! of members.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use airc_api::api::{self, ChannelKind, Member, Role};
use airc_api::client::Error;

use crate::daemon::{Detail, Details, Group, References};
use crate::dialog::{Content, LeaseRelease, RoleForm, TaskOperation, Vote};
use crate::message;
use crate::panels::InfoAction;
use crate::participant::Participant;
use crate::theme::literal;

use super::actions::Action;
use super::{App, Chat, error_text};

impl Chat {
    pub(super) fn receive_guide(&mut self, serial: u64, result: Result<api::ChannelGuide, Error>) {
        if self.guide_identity().is_some()
            && let Some(window) = &mut self.app.channel_window
        {
            let result = result.map_err(|error| match &error {
                airc_api::client::Error::Api(error)
                    if error.code == airc_api::api::code::INVALID_REQUEST =>
                {
                    "The connected daemon does not support channel guides.".to_owned()
                }
                _ => error_text(&error),
            });
            if let Some(after) = window.read_guide(serial, result, self.now) {
                self.ctx.request_repaint_after(after);
            }
        }
    }

    pub(super) fn receive_group(&mut self, channel: String, result: Result<Group, Error>) {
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
                        .map(|card| (card.identity.clone(), literal(&card.display_name, false)))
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

    pub(super) fn receive_detail(
        &mut self,
        channel: String,
        tab: Detail,
        result: Result<Details, Error>,
    ) {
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

    pub(super) fn receive_participant(
        &mut self,
        identity: String,
        result: Result<Box<Participant>, Error>,
    ) {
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

    pub(super) fn receive_revocation_plan(
        &mut self,
        identity: String,
        result: Result<api::MembershipRevocationPlan, Error>,
    ) {
        if let Some(view) = self
            .app
            .participant
            .as_mut()
            .filter(|view| view.identity == identity)
        {
            match result {
                Ok(plan) => self
                    .app
                    .open(crate::dialog::Content::MembershipRevocationPlan { identity, plan }),
                Err(error) => view.error = Some(error_text(&error)),
            }
        }
    }

    pub(super) fn receive_references(
        &mut self,
        keys: Arc<References>,
        result: Result<BTreeMap<String, String>, Error>,
    ) {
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

    pub(super) fn receive_group_names(&mut self, cards: Vec<api::Card>, failed: Vec<String>) {
        for group in &failed {
            self.app.groups_asked.remove(group);
        }
        let mut added = false;
        for card in cards {
            if card.display_name.trim().is_empty() {
                continue;
            }
            if let std::collections::hash_map::Entry::Vacant(entry) =
                self.app.known.entry(card.identity)
            {
                entry.insert(literal(&card.display_name, false));
                added = true;
            }
        }
        if added {
            self.app.rebuild_sidebar();
            if !self.app.is_group() {
                self.app.refresh_dm_names();
            }
        }
    }

    pub(super) fn receive_direct_names(
        &mut self,
        peers: Vec<String>,
        result: Result<Vec<api::Card>, Error>,
    ) {
        match result {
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
        }
    }

    pub(super) fn toggle_details(&mut self) {
        let was_showing =
            self.app.details_open && self.app.participant.is_none() && !self.app.activity.open;
        self.act(Action::CloseActivity);
        self.app.participant = None;
        self.app.details_open = !was_showing;
        self.app.refresh_inspector();
        self.detail_poll.invalidate();
    }

    pub(super) fn show_detail_tab(&mut self, tab: Detail) {
        self.app.inspector.tab = tab;
        self.app.inspector.reveal_task(None);
        self.app.details = None;
        self.app.detail_error = None;
        self.app.refresh_inspector();
        self.detail_poll.invalidate();
    }

    pub(super) fn confirm_removal(&mut self, identity: String, name: String) {
        if let Some(stream) = &self.app.stream {
            self.app.open(Content::Revoke {
                channel: stream.channel.clone(),
                identity,
                name,
            });
        }
    }

    pub(super) fn change_role(&mut self, member: Member, actor: Role, name: String) {
        if let Some(stream) = &self.app.stream {
            self.app.open(Content::ChangeRole(RoleForm::for_member(
                stream.channel.clone(),
                actor,
                member,
                name,
            )));
        }
    }

    pub(super) fn task_dialog(&mut self, operation: TaskOperation) {
        if let Some(stream) = &self.app.stream {
            self.app.open(Content::Task(crate::dialog::TaskForm::new(
                stream.channel.clone(),
                operation,
                self.app.task_people(),
            )));
        }
    }

    pub(super) fn promote_to_task(&mut self, id: String) {
        if self.app.can_write()
            && self.app.is_group()
            && let Some(stream) = &self.app.stream
            && let Some(channel) = self.app.send_channel(&stream.channel)
            && let Some(item) = self.app.item(&id)
            && message::can_promote(item)
        {
            let place =
                crate::finder::location(self.app.channels(), &self.app.dm_labels, &channel, None);
            let form =
                crate::dialog::TaskForm::from_message(channel, place, self.app.task_people(), item);
            self.app.open(Content::Task(form));
        }
    }

    pub(super) fn show_task(&mut self, task: String) {
        self.act(Action::CloseActivity);
        self.app.participant = None;
        self.app.thread = None;
        self.app.details_open = true;
        self.act(Action::Info(InfoAction::Tab(crate::daemon::Detail::Tasks)));
        self.app.inspector.reveal_task(Some(task));
    }

    pub(super) fn release_lease(&mut self, lease: LeaseRelease) {
        if let Some(stream) = &self.app.stream {
            self.app.open(Content::ReleaseLease {
                channel: stream.channel.clone(),
                lease,
            });
        }
    }

    pub(super) fn review_vote(&mut self, vote: Vote, detail: String) {
        if let Some(stream) = &self.app.stream {
            self.app.open(Content::Vote(crate::dialog::VoteForm::new(
                stream.channel.clone(),
                vote,
                detail,
            )));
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
}
