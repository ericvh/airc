//! Ignored chat: the ignore list, its owners, and showing ignored messages.

use airc_api::api::{self, Operation};
use airc_api::client::Error;

use crate::daemon::Query;
use crate::reference::local;
use crate::settings_window::IgnoreListError;

use super::{Chat, error_text};

impl Chat {
    pub(super) fn receive_ignores(&mut self, result: Result<api::Ignores, Error>) {
        if self.app.ignores.is_some() {
            local::clear(&self.ctx);
        }
        if let (Some(Ok(previous)), Ok(incoming)) = (&self.app.ignores, &result)
            && previous != incoming
        {
            self.refresh_history_filters();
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

    pub(super) fn refresh_history_filters(&mut self) {
        self.lookup_serial += 1;
        if !self.app.include_ignored {
            let browsing = self.app.timeline.history.browsing;
            self.app.timeline.reset(!browsing);
            self.app.timeline.history.browsing = browsing;
            if let Some(thread) = &mut self.app.thread {
                let browsing = thread.timeline.history.browsing;
                thread.timeline.reset(!browsing);
                thread.timeline.history.browsing = browsing;
            }
        }
        self.app.pending_jump = None;
        self.app.timeline.history.cancel(self.lookup_serial);
        if let Some(thread) = &mut self.app.thread {
            thread.timeline.history.cancel(self.lookup_serial);
        }
        self.page_poll.invalidate();
        self.thread_poll.invalidate();
    }

    pub(super) fn receive_ignore_owners(&mut self, result: Result<Vec<api::OwnerHistory>, Error>) {
        self.app.ignore_owners = Some(result.map_err(|error| error_text(&error)));
    }

    pub(super) fn read_ignores(&mut self) {
        self.app.ignore_owners = None;
        self.ignores_poll.invalidate();
        if !self.lookup(Query::IgnoreOwners) {
            self.app.ignore_owners = Some(Err("The daemon is unavailable.".into()));
        }
    }

    pub(super) fn toggle_ignored(&mut self) {
        self.app.include_ignored = !self.app.include_ignored;
        self.lookup_serial += 1;
        self.app.timeline.history.cancel(self.lookup_serial);
        if !self.app.include_ignored {
            self.app.pending_jump = None;
            self.app.timeline.hide_ignored();
            self.app.finder.hide_ignored();
        }
        if let Some(thread) = &mut self.app.thread {
            thread.timeline.history.cancel(self.lookup_serial);
            thread.key.include_ignored = self.app.include_ignored;
            if !self.app.include_ignored {
                thread.timeline.hide_ignored();
            }
        }
        self.page_poll.invalidate();
        self.thread_poll.invalidate();
    }
}
