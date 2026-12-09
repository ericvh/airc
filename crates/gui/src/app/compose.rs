//! Composer submissions: a draft sent as a message, with the members it
//! mentions, or as an image attachment, and images staged from the file
//! chooser.

use airc_api::api::Request;

use crate::attachment::{self, Destination};
use crate::composer;
use crate::daemon::Query;
use crate::picker::Pending;

use super::writes::PendingWrite;
use super::{Chat, Picked};

impl Chat {
    pub(super) fn compose(&mut self, destination: Destination, action: composer::Action) {
        if !self.app.can_write() || self.app.pending_write.is_some() {
            return;
        }
        let people = self.app.people();
        let Some(draft) = self.app.drafts.get_mut(&destination) else {
            return;
        };
        if draft.loading_image {
            return;
        }
        match action {
            composer::Action::PickImage => {
                draft.focus = true;
                if self.picking.is_none()
                    && let Some(pending) = Pending::image(&self.ctx)
                {
                    draft.loading_image = true;
                    self.picking = Some((Picked::Attachment(destination), pending));
                }
            }
            composer::Action::Send => {
                draft.error = None;
                let query = if let Some(staged) = &mut draft.image {
                    staged.retry.key(draft.text.clone()).map(|idem| {
                        Query::Upload(attachment::Upload {
                            destination: destination.clone(),
                            image: staged.image.clone(),
                            text: draft.text.clone(),
                            idem,
                        })
                    })
                } else if !draft.text.trim().is_empty() {
                    draft
                        .retry
                        .prepare(Request::MessageSend {
                            channel: destination.stream.channel.clone(),
                            sub: destination.stream.sub.clone(),
                            text: draft.text.clone(),
                            mentions: crate::mention::mentioned(&draft.text, &people),
                            reply_to: destination.reply_to.clone(),
                            idem: None,
                        })
                        .map(Query::Write)
                } else {
                    return;
                };
                match query {
                    Ok(query) => self.begin_operation(query, PendingWrite::Send(destination)),
                    Err(error) => draft.error = Some(error),
                }
            }
        }
    }

    /// Acts on the open file chooser's choice once it closes.
    pub(super) fn poll_picker(&mut self) {
        let Some(choice) = self
            .picking
            .as_ref()
            .and_then(|(_, pending)| pending.poll())
        else {
            return;
        };
        let Some((picked, _)) = self.picking.take() else {
            return;
        };
        match (picked, choice) {
            (Picked::Attachment(destination), Some(path)) => self.stage_image(destination, path),
            (Picked::Attachment(destination), None) => {
                if let Some(draft) = self.app.drafts.get_mut(&destination) {
                    draft.loading_image = false;
                    draft.focus = true;
                }
            }
            (Picked::Picture, path) => {
                let queued = path.is_some_and(|path| self.lookup(Query::PrepareAvatar(path)));
                if let Some(pane) = &mut self.app.profile {
                    pane.preparing = queued;
                }
            }
        }
    }

    pub(super) fn stage_image(&mut self, destination: Destination, path: std::path::PathBuf) {
        let queued = self.lookup(Query::LoadAttachment(destination.clone(), path));
        if let Some(draft) = self.app.drafts.get_mut(&destination) {
            draft.loading_image = queued;
            draft.error = (!queued).then(|| "Could not load the image.".to_owned());
            draft.focus = true;
        }
    }
}
