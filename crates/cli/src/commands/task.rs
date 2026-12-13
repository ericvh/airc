//! Task requests, progress reports, results, and listings.

use airc_api::api::{self, Request};

use super::Session;
use super::batch::{self, BatchCommand};
use crate::args::{Batch, TaskCommand, TaskStateArg};
use crate::output::{
    CommandOutput, Failure, Mode, Output, field, list, now_ms, optional, printable, records, short,
    text_argument, utc, written,
};

pub(super) fn execute(
    command: TaskCommand,
    session: &Session,
    mode: Mode,
) -> Result<CommandOutput, Failure> {
    let output = match command {
        TaskCommand::Request {
            channel,
            batch: Batch { batch: true },
            ..
        } => return batch::run(BatchCommand::TaskRequest, channel, session, mode),
        TaskCommand::Progress {
            channel,
            batch: Batch { batch: true },
            ..
        } => return batch::run(BatchCommand::TaskProgress, channel, session, mode),
        TaskCommand::Result {
            channel,
            batch: Batch { batch: true },
            ..
        } => return batch::run(BatchCommand::TaskResult, channel, session, mode),
        TaskCommand::Request {
            channel,
            text,
            mention,
            deadline_in,
            idem,
            ..
        } => written(
            "Requested task",
            session.call(Request::TaskRequest(api::op::TaskRequest {
                channel,
                text: text_argument(text.unwrap_or_default())?,
                mentions: mention,
                deadline_ms: deadline_in
                    .map(|seconds| now_ms().saturating_add(seconds.saturating_mul(1000))),
                idem: idem.idem,
            }))?,
        ),
        TaskCommand::Progress {
            channel,
            task,
            text,
            mention,
            idem,
            ..
        } => written(
            "Reported progress with",
            session.call(Request::TaskProgress(api::op::TaskProgress {
                channel,
                task: task.unwrap_or_default(),
                text: text_argument(text.unwrap_or_default())?,
                mentions: mention,
                idem: idem.idem,
            }))?,
        ),
        TaskCommand::Result {
            channel,
            task,
            text,
            failed,
            mention,
            idem,
            ..
        } => written(
            "Reported the result with",
            session.call(Request::TaskResult(api::op::TaskResult {
                channel,
                task: task.unwrap_or_default(),
                success: !failed,
                text: text_argument(text.unwrap_or_default())?,
                mentions: mention,
                idem: idem.idem,
            }))?,
        ),
        TaskCommand::Cancel {
            channel,
            task,
            idem,
        } => written(
            "Cancelled with",
            session.call(Request::TaskCancel(api::op::TaskCancel {
                channel,
                task,
                idem: idem.idem,
            }))?,
        ),
        TaskCommand::List { channel, state } => {
            let value = session.call(Request::TaskList(api::op::TaskList {
                channel,
                state: state.map(|state| match state {
                    TaskStateArg::Open => api::TaskState::Open,
                    TaskStateArg::Succeeded => api::TaskState::Succeeded,
                    TaskStateArg::Failed => api::TaskState::Failed,
                    TaskStateArg::Cancelled => api::TaskState::Cancelled,
                }),
            }))?;
            let tasks: Vec<api::Task> = list(&value, "tasks")?;
            let state = |task: &api::Task| api::name(&task.state);
            let lines: Vec<String> = tasks
                .iter()
                .map(|task| {
                    format!(
                        "{:<9}  {}  {}  {}\n           {}",
                        state(task),
                        utc(task.request.timestamp_ms),
                        short(&task.request.author),
                        printable(&task.request.text),
                        task.task
                    )
                })
                .collect();
            Ok(Output {
                plain: records(tasks.iter().map(|task| {
                    vec![
                        task.task.clone(),
                        state(task),
                        task.request.author.clone(),
                        task.request.owner_key().to_owned(),
                        optional(
                            task.request
                                .author_kind
                                .map(airc_api::api::AssertedKind::as_str),
                        ),
                        task.deadline_ms
                            .map_or_else(|| "-".to_owned(), |ms| ms.to_string()),
                        task.progress.to_string(),
                        optional(task.ended_by.as_ref().map(|m| m.id.as_str())),
                        field(&task.request.text),
                        optional(task.ended_by.as_ref().map(|m| m.author.as_str())),
                    ]
                })),
                text: lines.join("\n"),
                value,
            })
        }
    }?;
    Ok(CommandOutput::Buffered(output))
}
