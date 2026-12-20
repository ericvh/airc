//! Activity, Later and search.

use airc_api::api::{self, Request};
use airc_api::client::Error;

use crate::activity::Filter;
use crate::daemon::{Query, Target};
use crate::finder::FinderAction;

use super::actions::Action;
use super::writes::PendingWrite;
use super::{Chat, error_text};

impl Chat {
    pub(super) fn receive_search(
        &mut self,
        serial: u64,
        result: Result<api::SearchResults, Error>,
    ) {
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

    pub(super) fn receive_activity(
        &mut self,
        filter: Filter,
        result: Result<api::ActivityPage, Error>,
    ) {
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

    pub(super) fn receive_later(&mut self, result: Result<api::LaterList, Error>) {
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

    pub(super) fn activity_read(
        &mut self,
        event: String,
        result: Result<api::ActivityRead, Error>,
    ) {
        match result {
            Ok(read) => self.app.activity.mark_seen(&event, read.marked),
            Err(error) if self.app.activity.open => {
                self.app.activity.read_error = Some(error_text(&error));
            }
            Err(error) => self.app.note = Some((error_text(&error), true)),
        }
        self.activity_poll.invalidate();
    }

    pub(super) fn toggle_activity(&mut self) {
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

    pub(super) fn close_activity(&mut self) {
        self.app.activity.open = false;
        self.app.cancel_jump(super::JumpSource::Activity);
    }

    pub(super) fn mark_activity_read(&mut self, event: String) {
        self.app.activity.read_error = (!self.lookup(Query::ActivityRead(event)))
            .then(|| "Cannot reach the attached daemon.".into());
    }

    pub(super) fn open_later(&mut self) {
        self.act(Action::CloseActivity);
        self.app.later.open = true;
        self.later_poll.invalidate();
    }

    pub(super) fn later_done(&mut self, target: Target) {
        self.begin_write(
            Request::MessageSave(api::op::MessageSave {
                channel: target.channel,
                message: target.message,
                remind_ms: None,
                remove: true,
            }),
            PendingWrite::Later,
        );
    }

    pub(super) fn close_finder(&mut self) {
        self.app.cancel_jump(super::JumpSource::Search);
        self.app.finder.open = false;
    }

    pub(super) fn invalid_reference(&mut self) {
        self.app.cancel_jump(super::JumpSource::Search);
        self.app.finder.jump_error = Some("Invalid message reference.".into());
    }

    pub(super) fn search(&mut self, query: String) {
        self.app.cancel_jump(super::JumpSource::Search);
        self.lookup_serial += 1;
        let serial = self.lookup_serial;
        let include_ignored = self.app.include_ignored;
        if self.lookup(Query::Search(serial, query.clone(), include_ignored)) {
            self.app.finder.begin(serial, query, include_ignored);
        }
    }

    pub(super) fn reveal_ignored(&mut self, query: String) {
        if !self.app.include_ignored {
            self.act(Action::ShowIgnored);
        }
        self.act(Action::Finder(FinderAction::Search(query)));
    }
}
