//! Messages saved for later, and their reminders. The list is local state
//! of each identity: it writes no entry.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use airc_proto::{ChannelId, MsgId};
use serde_json::Value;

use super::{Core, Shared, api, now, page_limit, result, text};
use crate::state::SavedMessage;

impl Shared {
    /// Saves `target` for later with the reminder `remind_ms`, or takes it
    /// off the list, and stores the list.
    pub(super) fn save_for_later(
        &self,
        channel: &ChannelId,
        target: &MsgId,
        remind_ms: Option<u64>,
        remove: bool,
    ) -> Result<Value, api::Error> {
        let mut core = self.core();
        if !remove
            && core
                .node
                .message_position(&self.me, channel, target)
                .map_err(super::node_error)?
                .is_none()
        {
            return Err(api::Error::new(
                api::code::NOT_FOUND,
                "message is unavailable in local history",
            ));
        }
        let identity = text::identity(&self.me);
        let (channel_token, message_token) = (text::channel(channel), text::message(target));
        let entry = core.try_update_saved(&self.paths, |saved| {
            let later = saved.later.entry(identity.clone()).or_default();
            let entry = if remove {
                if let Some(messages) = later.get_mut(&channel_token) {
                    messages.remove(&message_token);
                    if messages.is_empty() {
                        later.remove(&channel_token);
                    }
                }
                None
            } else {
                let entry = later
                    .entry(channel_token)
                    .or_default()
                    .entry(message_token.clone())
                    .or_insert(SavedMessage {
                        saved_ms: now(),
                        remind_ms: None,
                    });
                entry.remind_ms = remind_ms;
                Some(*entry)
            };
            if later.is_empty() {
                saved.later.remove(&identity);
            }
            entry
        })?;
        result(api::LaterState {
            message: message_token,
            saved: entry.is_some(),
            saved_ms: entry.map(|entry| entry.saved_ms),
            remind_ms: entry.and_then(|entry| entry.remind_ms),
        })
    }

    /// The messages saved for later, in the order of `message_later`.
    pub(super) fn later(&self, limit: Option<usize>) -> Result<Value, api::Error> {
        let limit = page_limit(limit)?;
        let mut core = self.core();
        let mut items = self.later_items(&mut core, now())?;
        let more = items.len() > limit;
        items.truncate(limit);
        result(api::LaterList { items, more })
    }

    /// The reminders that are due at `now_ms`, in the order of
    /// `message_later`.
    pub(super) fn due_reminders(
        &self,
        core: &mut Core,
        now_ms: u64,
    ) -> Result<Vec<api::LaterItem>, api::Error> {
        let mut items = self.later_items(core, now_ms)?;
        items.retain(|item| item.due);
        Ok(items)
    }

    /// When the next reminder that is not due yet falls due.
    pub(super) fn next_reminder(
        &self,
        core: &Core,
        now_ms: u64,
    ) -> Result<Option<u64>, api::Error> {
        Ok(self
            .saved_messages(core)?
            .filter_map(|(_, _, entry)| entry.remind_ms)
            .filter(|&at| at > now_ms)
            .min())
    }

    fn saved_messages<'a>(
        &self,
        core: &'a Core,
    ) -> Result<impl Iterator<Item = (&'a str, &'a str, SavedMessage)> + use<'a>, api::Error> {
        let allowed = self.channel_scope(core)?.map(text::channel);
        Ok(core
            .saved
            .later
            .get(&text::identity(&self.me))
            .into_iter()
            .flatten()
            .filter(move |(channel, _)| allowed.as_ref().is_none_or(|id| *channel == id))
            .flat_map(|(channel, messages)| {
                messages
                    .iter()
                    .map(move |(message, entry)| (channel.as_str(), message.as_str(), *entry))
            }))
    }

    fn later_items(&self, core: &mut Core, now_ms: u64) -> Result<Vec<api::LaterItem>, api::Error> {
        let saved: Vec<_> = self
            .saved_messages(core)?
            .map(|(channel, message, entry)| (channel.to_owned(), message.to_owned(), entry))
            .collect();
        let mut rules = BTreeMap::new();
        let mut items: Vec<api::LaterItem> = saved
            .into_iter()
            .filter_map(|(channel, message, entry)| {
                let held = super::channel(&channel)
                    .ok()
                    .zip(super::message(&message).ok())
                    .and_then(|(id, target)| {
                        core.node
                            .history_entry(&self.me, &id, &target, now_ms)
                            .ok()
                            .flatten()
                    });
                if held.as_ref().is_some_and(|item| {
                    let channel = &item.envelope.channel;
                    let ignores = rules
                        .entry(channel.clone())
                        .or_insert_with(|| self.channel_ignores(core, channel));
                    ignores.hides(&mut core.node, &self.me, item)
                }) {
                    return None;
                }
                Some(api::LaterItem {
                    due: entry.remind_ms.is_some_and(|at| at <= now_ms),
                    entry: held
                        .as_ref()
                        .map(|item| self.message_out(&mut core.node, item)),
                    channel,
                    message,
                    saved_ms: entry.saved_ms,
                    remind_ms: entry.remind_ms,
                })
            })
            .collect();
        // Due reminders, then reminders to come, by time; then the rest,
        // the most recently saved first.
        items.sort_by_key(|item| {
            (
                match item.remind_ms {
                    Some(at) if item.due => (0, at),
                    Some(at) => (1, at),
                    None => (2, 0),
                },
                Reverse(item.saved_ms),
                item.message.clone(),
            )
        });
        Ok(items)
    }
}
