//! Task state derived from the readable entries in a channel.

use airc_node::Item;
use airc_proto::{Body, ChannelId, MsgId};

use serde_json::{Value, json};

use super::{Core, Request, Shared, api, channel, content, idem, message, message_out, now, text};

impl Shared {
    pub(super) fn handle_task(&self, request: Request) -> Result<Value, api::Error> {
        let me = &self.me;
        match request {
            Request::TaskRequest {
                channel: token,
                text: body,
                mentions,
                deadline_ms,
                idem: key,
            } => {
                let id = channel(&token)?;
                let body = Body::Request {
                    content: content(body, &mentions)?,
                    deadline_ms,
                };
                self.author(&id, body, key.as_deref())
            }
            Request::TaskProgress {
                channel: token,
                task,
                text: body,
                mentions,
                idem: key,
            } => {
                let id = channel(&token)?;
                let body = Body::Progress {
                    task: message(&task)?,
                    content: content(body, &mentions)?,
                };
                self.author(&id, body, key.as_deref())
            }
            Request::TaskResult {
                channel: token,
                task,
                success,
                text: body,
                mentions,
                idem: key,
            } => {
                let id = channel(&token)?;
                let body = Body::Result {
                    task: message(&task)?,
                    outcome: if success {
                        airc_proto::Outcome::Success
                    } else {
                        airc_proto::Outcome::Failure
                    },
                    content: content(body, &mentions)?,
                };
                self.author(&id, body, key.as_deref())
            }
            Request::TaskCancel {
                channel: token,
                task,
                idem: key,
            } => {
                let id = channel(&token)?;
                let task = message(&task)?;
                let mut core = self.core();
                let mine = self
                    .find_task(&mut core, &id, &task)?
                    .is_some_and(|held| held.request.author == text::identity(me));
                if !mine {
                    return Err(api::Error::new(
                        "not_found",
                        "no task of this identity with that token in the channel",
                    ));
                }
                let key = idem(key.as_deref())?;
                let written = core
                    .node
                    .author(me, &id, Body::Cancel { task }, Some(key), now())
                    .map_err(super::node_error)?;
                Self::written(&written, &id)
            }
            Request::TaskList {
                channel: token,
                state,
            } => {
                let id = channel(&token)?;
                let mut core = self.core();
                let mut tasks = self.tasks(&mut core, &id)?;
                tasks.retain(|task| state.is_none_or(|wanted| task.state == wanted));
                Ok(json!({ "tasks": tasks }))
            }
            _ => unreachable!("request belongs to the task dispatcher"),
        }
    }

    /// The task of the channel whose request is `task`, if this identity
    /// can read it.
    pub(super) fn find_task(
        &self,
        core: &mut Core,
        id: &ChannelId,
        task: &MsgId,
    ) -> Result<Option<api::Task>, api::Error> {
        let token = text::message(task);
        Ok(self
            .tasks(core, id)?
            .into_iter()
            .find(|held| held.task == token))
    }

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
        let items = core
            .node
            .read(&self.me, id, 0, usize::MAX)
            .map_err(super::node_error)?;
        let mut tasks: Vec<api::Task> = Vec::new();
        let mut index: std::collections::BTreeMap<airc_proto::MsgId, usize> = Default::default();
        for item in &items {
            if let Body::Request { deadline_ms, .. } = &item.body {
                index.insert(item.id.clone(), tasks.len());
                tasks.push(api::Task {
                    task: text::message(&item.id),
                    channel: text::channel(id),
                    state: api::TaskState::Open,
                    request: message_out(&mut core.node, &self.me, item),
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
                held.latest_progress = Some(message_out(&mut core.node, &self.me, item));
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
            tasks[at].ended_by = Some(message_out(&mut core.node, &self.me, end));
        }
        Ok(tasks)
    }
}
