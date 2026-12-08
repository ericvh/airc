//! Desktop notifications, Do Not Disturb, and muted conversations.

use airc_daemon::api::ActivityPage;
use egui::ViewportCommand;

use crate::daemon::Stream;
use crate::notify::Scene;
use crate::theme::literal;

use super::Chat;

impl Chat {
    /// Raises the notifications of the new rows of `page`.
    pub(super) fn notify(&mut self, page: &ActivityPage) {
        let channels = self
            .app
            .workspace
            .as_ref()
            .map_or(&[][..], |workspace| workspace.channels.as_slice());
        let scene = Scene {
            do_not_disturb: self.preferences.do_not_disturb,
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
