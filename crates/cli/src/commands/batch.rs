//! Shared input and reporting for line-oriented writes.

use std::io::{BufRead, IsTerminal, Write};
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
    let fixed = command.fixed_fields(channel);
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return Err(usage(
            "--batch reads records from stdin, which is a terminal; pipe them in",
        ));
    }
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
