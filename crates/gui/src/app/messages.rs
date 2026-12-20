//! What the message menu does to one message.

use airc_api::api::{self, Request};
use airc_api::client::Error;

use crate::daemon::{PageKey, Query};
use crate::dialog::{Content, ForwardForm};
use crate::panels;

use super::writes::PendingWrite;
use super::{Chat, error_text};

impl Chat {
    pub(super) fn receive_revisions(
        &mut self,
        key: PageKey,
        result: Result<api::Revisions, Error>,
    ) {
        if self.app.page_key().as_ref() != Some(&key) {
            return;
        }
        match result {
            Ok(revisions) => self.app.open(crate::dialog::Content::Revisions(revisions)),
            Err(error) => self.app.note = Some((error_text(&error), true)),
        }
    }

    pub(super) fn copy_reference(&mut self, message: String) {
        if let Some(stream) = &self.app.stream {
            self.ctx
                .copy_text(crate::finder::reference(&stream.channel, &message));
            self.app.note = Some(("Message reference copied.".into(), false));
        }
    }

    pub(super) fn inspect_message(&mut self, id: String) {
        let item = self.app.item(&id).cloned();
        if let Some(item) = item {
            self.app.open(Content::Message(Box::new(item)));
        }
    }

    pub(super) fn edit_message(&mut self, id: String) {
        let item = self.app.item(&id).cloned();
        if let (Some(item), Some(stream)) = (item, &self.app.stream) {
            let form = crate::dialog::EditForm {
                channel: stream.channel.clone(),
                message: id,
                text: item.text,
                people: self.app.people(),
            };
            self.app.open(Content::Edit(form));
        }
    }

    pub(super) fn retract_message(&mut self, id: String, moderation: bool) {
        if let Some(stream) = &self.app.stream {
            let form = crate::dialog::RetractForm::new(stream.channel.clone(), id, moderation);
            self.app.open(Content::Retract(form));
        }
    }

    pub(super) fn request_revisions(&mut self, id: String) {
        if let Some(key) = self.app.page_key() {
            self.lookup(Query::Revisions(key, id));
        }
    }

    pub(super) fn watch_message(&mut self, id: String, watch: bool) {
        if let Some(stream) = &self.app.stream {
            self.begin_write(
                Request::MessageWatch(api::op::MessageWatch {
                    channel: stream.channel.clone(),
                    message: id,
                    watch: Some(watch),
                }),
                PendingWrite::Watch,
            );
        }
    }

    pub(super) fn save_message(&mut self, id: String, remind_ms: Option<u64>, remove: bool) {
        if let Some(stream) = &self.app.stream {
            self.begin_write(
                Request::MessageSave(api::op::MessageSave {
                    channel: stream.channel.clone(),
                    message: id,
                    remind_ms,
                    remove,
                }),
                PendingWrite::Later,
            );
        }
    }

    pub(super) fn forward_message(&mut self, id: String) {
        if let Some(stream) = &self.app.stream {
            let choices = self
                .app
                .channels()
                .iter()
                .filter(|channel| channel.member)
                .map(|channel| {
                    let title = self
                        .app
                        .dm_labels
                        .get(&channel.channel)
                        .cloned()
                        .unwrap_or_else(|| panels::title(channel));
                    (channel.channel.clone(), title, channel.kind)
                })
                .collect();
            self.app.open(Content::Forward(ForwardForm::new(
                stream.channel.clone(),
                id,
                choices,
            )));
        }
    }

    pub(super) fn mark_unread(&mut self, id: String) {
        if let Some(stream) = &self.app.stream {
            self.app.held_unread = Some(stream.clone());
            self.begin_write(
                Request::MessageUnread(api::op::MessageUnread {
                    channel: stream.channel.clone(),
                    message: id,
                }),
                PendingWrite::Unread,
            );
        }
    }

    pub(super) fn react(&mut self, id: String, emoji: String, active: bool) {
        if let Some(stream) = &self.app.stream {
            self.begin_write(
                Request::MessageReact(api::op::MessageReact {
                    channel: stream.channel.clone(),
                    message: id,
                    emoji,
                    active,
                    idem: None,
                }),
                PendingWrite::Reaction,
            );
        }
    }
}
