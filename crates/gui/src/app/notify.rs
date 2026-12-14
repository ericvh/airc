//! Desktop notifications, Do Not Disturb, and muted conversations.

use airc_api::api::ActivityPage;
use airc_state::settings::SettingsFile;
use egui::ViewportCommand;

use crate::daemon::Stream;
use crate::notify::Scene;
use crate::settings::{Settings, includes_deleted_channel};
use crate::theme::literal;

use super::Chat;

impl Chat {
    /// Raises the notifications of the new rows of `page`.
    pub(super) fn notify(&mut self, page: &ActivityPage) {
        let channels = self.app.channels();
        let scene = Scene {
            do_not_disturb: self.preferences.do_not_disturb,
            content: self.preferences.notification_content,
            muted: &self.app.muted,
            watching: self
                .app
                .stream
                .as_ref()
                .filter(|_| self.visible && self.focused),
            channels,
            dms: &self.app.dm_labels,
            names: &self.app.known,
        };
        self.alerts.receive(page, &scene);
    }

    /// Apply tombstones learned by another window, even while disconnected.
    pub(super) fn refresh_deleted_countdowns(&mut self) {
        if let Ok(settings) = Settings::load(&self.paths) {
            self.apply_desktop_deletions(&settings);
        }
    }

    pub(super) fn channel_deleted(&self, channel: &str) -> bool {
        includes_deleted_channel(&self.deleted_channels, channel)
    }

    pub(super) fn remember_deleted_channel(&mut self, channel: String) {
        let channel = airc_api::text::parse_channel(&channel)
            .map_or(channel, |id| airc_api::text::channel(&id));
        if self.remote.is_some() {
            self.remote_deletion(channel);
            return;
        }
        if self.deleted_channels.insert(channel) {
            self.forget_deleted_forwards();
        }
        self.forget_deleted_countdowns();
    }

    pub(super) fn forget_deleted_countdowns(&mut self) {
        self.countdowns
            .forget_channels(|channel| includes_deleted_channel(&self.deleted_channels, channel));
        if let Some(crate::dialog::Content::Countdowns(list)) =
            self.app.modal.as_mut().map(|dialog| &mut dialog.content)
        {
            list.forget_channels(|channel| {
                includes_deleted_channel(&self.deleted_channels, channel)
            });
        }
    }

    fn apply_desktop_deletions(&mut self, settings: &Settings) {
        let remote = self.remote.as_ref().map(|tunnel| &tunnel.profile);
        if let Some(deleted) = settings.deletions_for(remote) {
            let before = self.deleted_channels.len();
            self.deleted_channels.extend(deleted.iter().cloned());
            if self.deleted_channels.len() != before {
                self.forget_deleted_forwards();
            }
            self.forget_deleted_countdowns();
            self.reload_legacy_mutes(settings);
        }
    }

    /// Counts a countdown started here and keeps it in `gui.yaml`. The
    /// error is the reason it was not kept, and so does not run.
    pub(super) fn keep_countdown(
        &mut self,
        countdown: crate::countdown::Countdown,
    ) -> Result<(), String> {
        self.countdowns.start(countdown.clone());
        let kept = self.write_countdowns();
        if kept.is_err() {
            self.countdowns.cancel(&countdown);
        }
        kept.map_err(|error| literal(&format!("Could not keep the countdown: {error}"), false))?;
        if countdown
            .channel
            .as_deref()
            .is_some_and(|channel| self.channel_deleted(channel))
        {
            return Err("The countdown's channel has been deleted.".to_owned());
        }
        Ok(())
    }

    fn write_countdowns(&mut self) -> Result<(), airc_state::Error> {
        self.forget_deleted_countdowns();
        let kept = self.countdowns.to_keep();
        let remote = self.remote.as_ref().map(|tunnel| &tunnel.profile);
        let mut updated = None;
        Settings::update(&self.paths, |settings| {
            settings.set_countdowns(remote, kept);
            if settings.deletions_for(remote).is_some() {
                updated = Some(settings.clone());
            }
        })?;
        if let Some(settings) = updated {
            self.apply_desktop_deletions(&settings);
        }
        Ok(())
    }

    /// Writes the countdowns started here to `gui.yaml`.
    pub(super) fn save_countdowns(&mut self) {
        if let Err(error) = self.write_countdowns() {
            self.app.note = Some((
                literal(&format!("Could not save the countdowns: {error}"), false),
                true,
            ));
        }
    }

    /// Opens the list of running countdowns.
    pub(super) fn list_countdowns(&mut self) {
        let channels = self.app.channels();
        let list = crate::countdown::List::new(self.countdowns.running(), |channel| {
            crate::finder::location(channels, &self.app.dm_labels, channel, None)
        });
        self.app.modal = None;
        self.app.open(crate::dialog::Content::Countdowns(list));
    }

    /// Takes the countdowns that ended. One without a message is notified
    /// of. The message of one that has a message is read again first: a
    /// retracted message ends its countdown without a notification. One
    /// that ended while the client did not run is handled now.
    pub(super) fn end_countdowns(&mut self) {
        let now_ms = airc_api::text::now_ms();
        if self.countdowns.next_ms().is_some_and(|at| at <= now_ms) {
            self.refresh_deleted_countdowns();
        }
        let (ended, read) = self.countdowns.take_ended(now_ms);
        if let Some(next_ms) = self.countdowns.next_ms() {
            self.ctx
                .request_repaint_after(std::time::Duration::from_millis(
                    next_ms.saturating_sub(now_ms),
                ));
        }
        let mut ended = ended;
        for (channel, message) in read {
            // Without a daemon to ask, the countdown ends as it was kept.
            if !self.lookup(crate::daemon::Query::Countdown(
                channel.clone(),
                message.clone(),
            )) {
                ended.extend(self.countdowns.ended(&channel, &message, None, now_ms));
            }
        }
        if !ended.is_empty() {
            self.notify_ended(&ended);
            self.save_countdowns();
        }
    }

    /// Notifies of countdowns that ended, in the window and through the
    /// system.
    pub(super) fn notify_ended(&mut self, ended: &[crate::countdown::Countdown]) {
        let Some(last) = ended.last() else {
            return;
        };
        let channels = self.app.channels();
        let scene = Scene {
            do_not_disturb: self.preferences.do_not_disturb,
            content: self.preferences.notification_content,
            muted: &self.app.muted,
            watching: None,
            channels,
            dms: &self.app.dm_labels,
            names: &self.app.known,
        };
        for countdown in ended {
            let target = countdown
                .channel
                .clone()
                .zip(countdown.message.clone())
                .map(|(channel, message)| crate::daemon::Target {
                    channel,
                    message,
                    fetch: true,
                    activity: None,
                });
            self.alerts.countdown_ended(&countdown.text, target, &scene);
        }
        let text = literal(last.text.trim(), false);
        self.app.note = Some((
            if text.is_empty() {
                "Countdown ended.".to_owned()
            } else {
                format!("Countdown ended: {text}")
            },
            false,
        ));
    }

    /// Brings the window forward for a clicked notification and opens what
    /// the latest click names.
    pub(super) fn notification_clicks(&mut self) {
        let (clicked, targets) = self.alerts.clicked();
        if !clicked {
            return;
        }
        self.ctx
            .send_viewport_cmd(ViewportCommand::Minimized(false));
        self.ctx.send_viewport_cmd(ViewportCommand::Focus);
        if let Some(target) = targets.into_iter().last()
            && self.app.online
        {
            self.jump(target);
        }
    }

    /// Whether `stream` raises no notification, itself or through its
    /// channel.
    pub(super) fn muted(&self, stream: &Stream) -> bool {
        self.app.muted.mutes(stream)
    }
}
