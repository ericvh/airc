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
/// is sent at once. A request that fails writes nothing, and its records
/// are then sent one at a time, so that each has its own outcome. A record
/// with a field the batch does not take, as `sub`, is sent alone, as
/// before.
fn run_grouped(client: &mut Client, channel: &str, mode: Mode) -> Result<CommandOutput, Failure> {
    let mut reader = BufReader::with_capacity(1 << 16, std::io::stdin());
    let mut out = std::io::stdout().lock();
    let fixed = BatchCommand::Send { sub: None }.fixed_fields(channel.to_owned());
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
        let mut outcomes = Vec::with_capacity(lines.len());
        let mut batch: Vec<api::op::BatchMessage> = Vec::new();
        for (_, line) in &lines {
            match batch_record(line) {
                Some(Ok(message)) => {
                    batch.push(message);
                    continue;
                }
                record => {
                    outcomes.extend(send_batch(client, channel, std::mem::take(&mut batch)));
                    outcomes.push(match record {
                        Some(Err(error)) => Err(error),
                        _ => send_record(client, line, &fixed),
                    });
                }
            }
        }
        outcomes.extend(send_batch(client, channel, batch));
        for ((number, _), outcome) in lines.iter().zip(outcomes) {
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

/// The fields a record of a batch may hold.
const BATCH_FIELDS: [&str; 4] = ["text", "mentions", "reply_to", "idem"];

/// A record as a message of a batch; `None` for one with another field,
/// which is sent alone; an error for one that is no record.
fn batch_record(line: &str) -> Option<Result<api::op::BatchMessage, api::Error>> {
    let invalid = || api::Error::new("invalid_argument", "not a record of this command");
    let Ok(fields) = serde_json::from_str::<Map<String, Value>>(line) else {
        return Some(Err(invalid()));
    };
    if fields
        .keys()
        .any(|key| !BATCH_FIELDS.contains(&key.as_str()))
    {
        return None;
    }
    Some(serde_json::from_value(Value::Object(fields)).map_err(|_| invalid()))
}

/// Writes `messages` in one request: their results in order. A request of
/// more than one message that fails wrote nothing; its messages are then
/// sent one at a time.
fn send_batch(
    client: &mut Client,
    channel: &str,
    messages: Vec<api::op::BatchMessage>,
) -> Vec<Result<Value, api::Error>> {
    if messages.is_empty() {
        return Vec::new();
    }
    let count = messages.len();
    let request = Request::MessageSendBatch(api::op::MessageSendBatch {
        channel: channel.to_owned(),
        messages: messages.clone(),
    });
    let sent = client
        .call(&request)
        .map_err(|error| Failure::from(error).error)
        .map(|value| value["written"].as_array().cloned().unwrap_or_default());
    match sent {
        Ok(written) if written.len() == count => written.into_iter().map(Ok).collect(),
        Ok(_) => {
            let error = api::Error::new("internal", "the daemon wrote another number of messages");
            vec![Err(error); count]
        }
        Err(error) if count == 1 => vec![Err(error)],
        Err(_) => messages
            .into_iter()
            .map(|message| {
                client
                    .call(&Request::MessageSend(api::op::MessageSend {
                        channel: channel.to_owned(),
                        sub: None,
                        text: message.text,
                        mentions: message.mentions,
                        reply_to: message.reply_to,
                        idem: message.idem,
                    }))
                    .map_err(|error| Failure::from(error).error)
            })
            .collect(),
    }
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
