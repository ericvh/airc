//! Task state derived from the readable entries in a channel.

use airc_node::Item;
use airc_proto::{Body, ChannelId};

use super::{Core, Shared, api, message_out, text};

impl Shared {
    /// The tasks of a channel, oldest first.
    ///
    /// A task ends with the earliest of its results and its requester's
    /// cancellation, by the time each entry states and then by entry ID.
    /// The order entries arrived in does not matter, so every node that
    /// holds the same entries shows the same state.
    pub(super) fn tasks(
        &self,
        core: &mut Core,
        id: &ChannelId,
    ) -> Result<Vec<api::Task>, api::Error> {
        let items = core.node.read(&self.me, id, 0, usize::MAX)?;
        let mut tasks: Vec<api::Task> = Vec::new();
        let mut index: std::collections::BTreeMap<airc_proto::MsgId, usize> = Default::default();
        for item in &items {
            if let Body::Request { deadline_ms, .. } = &item.body {
                index.insert(item.id.clone(), tasks.len());
                tasks.push(api::Task {
                    task: text::message(&item.id),
                    channel: text::channel(id),
                    state: api::TaskState::Open,
                    request: message_out(item),
                    deadline_ms: *deadline_ms,
                    progress: 0,
                    latest_progress: None,
                    ended_by: None,
                });
            }
        }
        let when = |item: &Item| (item.envelope.timestamp_ms, item.id.clone());
        // The entry that ends each task. An event for a request this
        // identity cannot read changes nothing.
        let mut ends: std::collections::BTreeMap<usize, &Item> = Default::default();
        for item in &items {
            let Some(at) = item.body.task().and_then(|task| index.get(task)) else {
                continue;
            };
            let ending = match &item.body {
                Body::Result { .. } => true,
                // Only the requester withdraws its request.
                Body::Cancel { .. } => {
                    text::identity(&item.envelope.author) == tasks[*at].request.author
                }
                _ => false,
            };
            if ending && ends.get(at).is_none_or(|held| when(item) < when(held)) {
                ends.insert(*at, item);
            }
        }
        for item in &items {
            let Body::Progress { task, .. } = &item.body else {
                continue;
            };
            let Some(at) = index.get(task) else {
                continue;
            };
            // A report after the end of its task changes nothing.
            if ends.get(at).is_some_and(|end| when(end) < when(item)) {
                continue;
            }
            let held = &mut tasks[*at];
            held.progress += 1;
            let later = held.latest_progress.as_ref().is_none_or(|latest| {
                (latest.timestamp_ms, &latest.id)
                    < (item.envelope.timestamp_ms, &text::message(&item.id))
            });
            if later {
                held.latest_progress = Some(message_out(item));
            }
        }
        for (at, end) in ends {
            tasks[at].state = match &end.body {
                Body::Result {
                    outcome: airc_proto::Outcome::Success,
                    ..
                } => api::TaskState::Succeeded,
                Body::Result { .. } => api::TaskState::Failed,
                _ => api::TaskState::Cancelled,
            };
            tasks[at].ended_by = Some(message_out(end));
        }
        Ok(tasks)
    }
}
