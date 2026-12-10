//! Desktop notifications, Do Not Disturb, and muted conversations.

use airc_api::api::ActivityPage;
use airc_state::settings::SettingsFile;
use egui::ViewportCommand;

use crate::daemon::Stream;
use crate::notify::Scene;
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
        kept.map_err(|error| literal(&format!("Could not keep the countdown: {error}"), false))
    }

    fn write_countdowns(&self) -> Result<(), airc_state::Error> {
        let kept = self.countdowns.to_keep();
        let remote = self.remote.as_ref().map(|tunnel| &tunnel.profile);
        crate::settings::Settings::update(&self.paths, |settings| {
            settings.set_countdowns(remote, kept);
        })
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

    /// Mutes or unmutes `stream` and keeps the choice in `gui.yaml`.
    pub(super) fn set_muted(&mut self, stream: &Stream, muted: bool) {
        self.app.muted.set(stream, muted);
        let saved = crate::settings::Settings::update(&self.paths, |settings| {
            settings.muted.set(stream, muted);
        });
        if let Err(error) = saved {
            self.app.note = Some((
                literal(&format!("Could not save the mute: {error}"), false),
                true,
            ));
        }
        self.app.rebuild_sidebar();
    }
}
