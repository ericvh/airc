//! Local sources and forwarded originals.

use std::collections::HashMap;

use airc_api::api::{self, ChannelKind};
use airc_api::client::Error;

use crate::daemon::{Query, Target, Watch};
use crate::forward;
use crate::panels;
use crate::reference::local;
use crate::theme::short;

use super::Chat;

impl Chat {
    pub(super) fn receive_sources(
        &mut self,
        generation: u64,
        keys: local::Keys,
        answer: Result<local::Answers, Error>,
    ) {
        if generation == local::generation(&self.ctx)
            && self.source_poll.declared.as_ref() == Some(&Watch::Sources(generation, keys))
        {
            self.source_poll.busy = false;
            local::store(&self.ctx, answer.unwrap_or_default());
        }
    }

    pub(super) fn loaded_source(&mut self, generation: u64, key: local::Key, success: bool) {
        if generation != local::generation(&self.ctx) {
            return;
        }
        local::fetched(&self.ctx, key, success);
        self.source_poll.invalidate();
    }

    pub(super) fn receive_original(
        &mut self,
        serial: u64,
        key: forward::Key,
        result: Result<Box<api::Message>, Error>,
    ) {
        if crate::forward::get(&self.ctx, &key) != Some(crate::forward::Original::Loading(serial)) {
            return;
        }
        let original = match result {
            Ok(message) if !message.text.is_empty() || message.forwarded.is_some() => {
                let location = self
                    .app
                    .dm_labels
                    .get(&key.0)
                    .cloned()
                    .or_else(|| {
                        self.app.workspace.as_ref().and_then(|workspace| {
                            workspace
                                .channels
                                .iter()
                                .find(|channel| channel.channel == key.0)
                                .map(|channel| {
                                    if channel.kind == ChannelKind::Group {
                                        format!("#{}", panels::title(channel))
                                    } else {
                                        panels::title(channel)
                                    }
                                })
                        })
                    })
                    .unwrap_or_else(|| short(&key.0).to_owned());
                crate::forward::Original::Held {
                    author: self
                        .app
                        .names
                        .get(&message.author)
                        .cloned()
                        .unwrap_or_else(|| short(&message.author).to_owned()),
                    location,
                    timestamp_ms: message.timestamp_ms,
                    text: message.text,
                }
            }
            _ => crate::forward::Original::Unreadable,
        };
        self.app
            .mark_timeline_layout(crate::message::LayoutUpdate::Original(&key));
        crate::forward::store(&self.ctx, key, original);
    }

    pub(super) fn open_original(&mut self, channel: String, message: String) {
        self.jump(Target {
            channel,
            message,
            fetch: false,
            activity: None,
        });
    }

    /// A source can close while the destination page and thread stay unchanged.
    pub(super) fn refresh_forward_sources(&mut self, previous: &[airc_api::api::Channel]) {
        fn boundaries(channels: &[airc_api::api::Channel]) -> HashMap<&str, &Option<String>> {
            channels
                .iter()
                .map(|held| (held.channel.as_str(), &held.archive_proof))
                .collect()
        }
        let old = boundaries(previous);
        let current = boundaries(self.app.channels());
        if old != current
            && crate::forward::forget_sources(&self.ctx, |source| {
                old.get(source) != current.get(source)
            })
        {
            self.reload_forwards();
        }
    }

    pub(super) fn forget_deleted_forwards(&mut self) {
        if crate::forward::forget_sources(&self.ctx, |source| self.channel_deleted(source)) {
            self.reload_forwards();
        }
    }

    fn reload_forwards(&mut self) {
        // Discard rendered quotes too, including rows outside the viewport.
        self.app.timeline.invalidate_layout();
        if let Some(thread) = &mut self.app.thread {
            thread.timeline.invalidate_layout();
        }
        self.request_originals();
    }

    pub(super) fn request_originals(&mut self) {
        let pages = self.app.timeline.page.iter().chain(
            self.app
                .thread
                .iter()
                .filter_map(|thread| thread.timeline.page.as_ref()),
        );
        self.lookup_serial += 1;
        for key in crate::forward::unknown(
            &self.ctx,
            pages.flat_map(|page| &page.items),
            self.lookup_serial,
        ) {
            if !self.channel_deleted(&key.0)
                && self.app.channels().iter().any(|held| held.channel == key.0)
            {
                self.lookup(Query::Original(self.lookup_serial, key));
            } else {
                crate::forward::store(&self.ctx, key, crate::forward::Original::Unreadable);
            }
        }
    }
}
