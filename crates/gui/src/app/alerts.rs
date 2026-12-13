//! Alerts, countdowns, and channels deleted while a countdown ran.

use airc_api::api::{self, Request};
use airc_api::client::Error;

use crate::countdown::Countdown;
use crate::daemon::Target;
use crate::dialog::Content;

use super::Chat;
use super::writes::PendingWrite;

impl Chat {
    pub(super) fn receive_alerts(
        &mut self,
        identity: String,
        result: Result<api::ActivityPage, Error>,
    ) {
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

    pub(super) fn countdown_deleted(&mut self, channel: String) {
        self.remember_deleted_channel(channel);
        if self.remote.is_none() {
            self.save_countdowns();
        }
    }

    pub(super) fn receive_countdown(
        &mut self,
        channel: String,
        message: String,
        read: Option<Box<api::Message>>,
    ) {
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

    pub(super) fn cancel_countdown(&mut self, countdown: Countdown) {
        self.countdowns.cancel(&countdown);
        self.save_countdowns();
        self.list_countdowns();
    }

    pub(super) fn mute_countdown(&mut self, countdown: Countdown) {
        if let Some((channel, message)) = countdown.channel.clone().zip(countdown.message.clone()) {
            self.begin_write(
                Request::IgnoreSet(api::op::IgnoreSet {
                    scope: airc_api::api::IgnoreScope::Message { channel, message },
                    active: true,
                }),
                PendingWrite::Ignore(Some(countdown)),
            );
        }
    }

    pub(super) fn retract_countdown(&mut self, channel: String, message: String) {
        self.app.modal = None;
        self.app
            .open(Content::Retract(crate::dialog::RetractForm::new(
                channel, message, false,
            )));
    }

    pub(super) fn open_countdown(&mut self, channel: String, message: String) {
        self.app.modal = None;
        self.jump(Target {
            channel,
            message,
            fetch: true,
            activity: None,
        });
    }
}
