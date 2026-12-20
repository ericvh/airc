//! Avatars, attachments, link previews and patches.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use airc_api::api::AttachmentRef;

use crate::attachment::{Destination, Staged};
use crate::daemon::{AvatarRequest, Query};
use crate::picker::Pending;
use crate::settings_window::SettingsWindow;

use super::{Chat, Picked};

impl Chat {
    pub(super) fn receive_avatar(
        &mut self,
        request: AvatarRequest,
        face: Option<egui::TextureHandle>,
    ) {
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

    pub(super) fn avatar_prepared(&mut self, result: Result<Vec<u8>, String>) {
        if let Some(form) = self.app.settings.as_mut().and_then(SettingsWindow::account) {
            form.picture_ready(&self.ctx, result);
        }
    }

    pub(super) fn attachment_saved(&mut self, result: Result<PathBuf, String>) {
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

    pub(super) fn attachment_loaded(
        &mut self,
        destination: Destination,
        result: Result<Staged, String>,
    ) {
        if let Some(draft) = self.app.drafts.get_mut(&destination) {
            draft.loading_image = false;
            draft.focus = true;
            match result {
                Ok(image) => draft.image = Some(image),
                Err(error) => draft.error = Some(error),
            }
        }
    }

    pub(super) fn receive_patch(
        &mut self,
        serial: u64,
        result: Result<Arc<crate::patch::Diff>, String>,
    ) {
        if let Some(pane) = &mut self.app.patch
            && pane.serial == Some(serial)
        {
            pane.result = Some(result);
        }
    }

    pub(super) fn pick_picture(&mut self) {
        if self.picking.is_none()
            && let Some(pending) = Pending::image(&self.ctx)
        {
            self.picking = Some((Picked::Picture, pending));
            if let Some(form) = self.app.settings.as_mut().and_then(SettingsWindow::account) {
                form.preparing = true;
            }
        }
    }

    pub(super) fn save_attachment(&mut self, message: String, attachment: AttachmentRef) {
        if self.app.online
            && self.picking.is_none()
            && let Some(stream) = &self.app.stream
            && let Some(pending) = Pending::save(&self.ctx)
        {
            self.picking = Some((
                Picked::SaveAttachment {
                    channel: stream.channel.clone(),
                    message,
                    attachment,
                },
                pending,
            ));
        }
    }

    pub(super) fn patch_attachment(&mut self, message: String, attachment: AttachmentRef) {
        if let Some(stream) = &self.app.stream {
            self.lookup_serial += 1;
            let serial = self.lookup_serial;
            if self.lookup(Query::Patch(
                serial,
                stream.channel.clone(),
                message,
                attachment,
            )) {
                self.app.patch = Some(crate::patch::Pane::new(Some(serial), None));
            }
        }
    }
}
