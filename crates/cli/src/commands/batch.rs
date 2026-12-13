//! Shared input and reporting for line-oriented writes.

use std::io::{BufRead, BufReader, IsTerminal, Write};
use std::process::ExitCode;

use airc_api::api::{self, Request};
use airc_api::client::Client;
use serde_json::{Map, Value};

use super::Session;
use crate::output::{CommandOutput, Failure, Mode, failure, json_result, usage};

pub(super) enum BatchCommand {
    Send { sub: Option<String> },
    TaskRequest,
    TaskProgress,
    TaskResult,
}

impl BatchCommand {
    fn fixed_fields(self, channel: String) -> Map<String, Value> {
        let (operation, sub) = match self {
            Self::Send { sub } => (api::Operation::MessageSend, sub),
            Self::TaskRequest => (api::Operation::TaskRequest, None),
            Self::TaskProgress => (api::Operation::TaskProgress, None),
            Self::TaskResult => (api::Operation::TaskResult, None),
        };
        let mut fields = Map::from_iter([
            ("op".to_owned(), operation.as_str().into()),
            ("channel".to_owned(), channel.into()),
        ]);
        if let Some(sub) = sub {
            fields.insert("sub".to_owned(), sub.into());
        }
        fields
    }
}

pub(super) fn run(
    command: BatchCommand,
    channel: String,
    session: &Session,
    mode: Mode,
) -> Result<CommandOutput, Failure> {
    let mut client = session.connect()?;
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return Err(usage(
            "--batch reads records from stdin, which is a terminal; pipe them in",
        ));
    }
    if matches!(command, BatchCommand::Send { sub: None }) {
        return run_grouped(&mut client, &channel, mode);
    }
    let fixed = command.fixed_fields(channel);
    let mut out = std::io::stdout().lock();
    let mut failed = false;
    for (index, line) in stdin.lock().lines().enumerate() {
        let line = line.map_err(|error| failure("invalid_argument", format!("stdin: {error}")))?;
        if line.trim().is_empty() {
            continue;
        }
        let outcome = send_record(&mut client, &line, &fixed);
        if let Err(error) = &outcome {
            failed = true;
            if mode != Mode::Json {
                eprintln!("airc: record {}: {}", index + 1, error.message);
            }
        }
        let printed = match (&outcome, mode) {
            (_, Mode::Json) => json_result(outcome.as_ref()).to_string(),
            (Ok(value), Mode::Plain) => value["id"].as_str().unwrap_or_default().to_owned(),
            (Ok(value), Mode::Text) => {
                format!("Wrote {}", value["id"].as_str().unwrap_or_default())
            }
            // A failed plain record keeps its line.
            (Err(_), Mode::Plain) => "-".to_owned(),
            _ => String::new(),
        };
        if !printed.is_empty() && writeln!(out, "{printed}").is_err() {
            // The reader is gone. Records already sent stay written.
            break;
        }
    }
    Ok(CommandOutput::Streamed(ExitCode::from(u8::from(failed))))
}

/// Sends main-stream messages in groups: a record, and the records stdin
/// already holds after it, up to [`api::op::MAX_BATCH_MESSAGES`], in one
/// request, which signs them once (ADR 0090). A record that arrives alone
/// is sent at once. Records sent together succeed or fail together.
fn run_grouped(client: &mut Client, channel: &str, mode: Mode) -> Result<CommandOutput, Failure> {
    let mut reader = BufReader::with_capacity(1 << 16, std::io::stdin());
    let mut out = std::io::stdout().lock();
    let mut failed = false;
    let mut number = 0;
    loop {
        let mut lines = Vec::new();
        loop {
            let mut line = String::new();
            let read = reader
                .read_line(&mut line)
                .map_err(|error| failure("invalid_argument", format!("stdin: {error}")))?;
            if read == 0 {
                break;
            }
            number += 1;
            if !line.trim().is_empty() {
                lines.push((number, line));
            }
            // Only what stdin already holds joins the group.
            if lines.len() == api::op::MAX_BATCH_MESSAGES || !reader.buffer().contains(&b'\n') {
                break;
            }
        }
        if lines.is_empty() {
            if reader.buffer().is_empty() && reader.fill_buf().map_or(true, <[u8]>::is_empty) {
                break;
            }
            continue;
        }
        let parsed: Vec<Result<api::op::BatchMessage, api::Error>> = lines
            .iter()
            .map(|(_, line)| {
                serde_json::from_str(line).map_err(|_| {
                    api::Error::new("invalid_argument", "not a record of this command")
                })
            })
            .collect();
        let messages: Vec<_> = parsed
            .iter()
            .filter_map(|record| record.clone().ok())
            .collect();
        let sent = if messages.is_empty() {
            Ok(Vec::new())
        } else {
            client
                .call(&Request::MessageSendBatch(api::op::MessageSendBatch {
                    channel: channel.to_owned(),
                    messages,
                }))
                .map_err(|error| Failure::from(error).error)
                .map(|value| value["written"].as_array().cloned().unwrap_or_default())
        };
        let mut written = sent.as_ref().map(|written| written.iter());
        for ((number, _), record) in lines.iter().zip(&parsed) {
            let outcome = match (record, &mut written) {
                (Err(error), _) => Err(error.clone()),
                (Ok(_), Ok(written)) => written.next().cloned().ok_or_else(|| {
                    api::Error::new("internal", "the daemon wrote fewer messages than sent")
                }),
                (Ok(_), Err(error)) => Err(error.clone()),
            };
            if let Err(error) = &outcome {
                failed = true;
                if mode != Mode::Json {
                    eprintln!("airc: record {number}: {}", error.message);
                }
            }
            let printed = match (&outcome, mode) {
                (_, Mode::Json) => json_result(outcome.as_ref()).to_string(),
                (Ok(value), Mode::Plain) => value["id"].as_str().unwrap_or_default().to_owned(),
                (Ok(value), Mode::Text) => {
                    format!("Wrote {}", value["id"].as_str().unwrap_or_default())
                }
                (Err(_), Mode::Plain) => "-".to_owned(),
                _ => String::new(),
            };
            if !printed.is_empty() && writeln!(out, "{printed}").is_err() {
                return Ok(CommandOutput::Streamed(ExitCode::from(u8::from(failed))));
            }
        }
    }
    Ok(CommandOutput::Streamed(ExitCode::from(u8::from(failed))))
}

fn send_record(
    client: &mut Client,
    line: &str,
    fixed: &Map<String, Value>,
) -> Result<Value, api::Error> {
    let invalid = |_| api::Error::new("invalid_argument", "not a record of this command");
    let mut fields: Map<String, Value> = serde_json::from_str(line).map_err(invalid)?;
    fields.extend(
        fixed
            .iter()
            .map(|(key, value)| (key.clone(), value.clone())),
    );
    let request: Request = serde_json::from_value(Value::Object(fields)).map_err(invalid)?;
    // `call` on a connected client never reports a stopped daemon.
    client
        .call(&request)
        .map_err(|error| Failure::from(error).error)
}
