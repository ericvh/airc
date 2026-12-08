//! Failures, results, and how they are printed.

use std::io::{IsTerminal, Read, Write};
use std::process::ExitCode;

use airc_daemon::api;
use airc_daemon::client;
use airc_daemon::identity::Identity;
use airc_daemon::state::{self, Paths};
use airc_daemon::text;
use airc_proto::ParticipantKind;
use serde_json::{Value, json};

/// A failure as reported to the caller.
pub(crate) struct Failure {
    pub(crate) exit: u8,
    pub(crate) error: api::Error,
}

impl From<client::Error> for Failure {
    fn from(error: client::Error) -> Self {
        let message = error.to_string();
        match error {
            client::Error::Api(error) => Self { exit: 1, error },
            client::Error::NotRunning(_) => Self {
                exit: 3,
                error: api::Error::new(
                    "daemon_not_running",
                    format!("{message}; start one with 'airc daemon run'"),
                ),
            },
            client::Error::Io(_) | client::Error::Protocol => Self {
                exit: 1,
                error: api::Error::new("connection_failed", message),
            },
        }
    }
}

impl From<state::Error> for Failure {
    fn from(error: state::Error) -> Self {
        let code = match error {
            state::Error::Delegation(_) => "delegation",
            state::Error::Locked(_) => "keys_locked",
            state::Error::Passphrase => "wrong_passphrase",
            state::Error::CredentialStore(_) => "keyring",
            state::Error::Initialized(_) => "already_initialized",
            state::Error::Uninitialized(_) => "not_initialized",
            state::Error::Settings { .. } => "invalid_settings",
            _ => "state_directory",
        };
        Self {
            exit: 1,
            error: api::Error::new(code, error.to_string()),
        }
    }
}

pub(crate) fn failure(code: &str, message: impl Into<String>) -> Failure {
    Failure {
        exit: 1,
        error: api::Error::new(code, message),
    }
}

/// Whether a terminal or a line-based reader would act on the character
/// instead of showing it: controls, line and paragraph separators, and the
/// characters that change the direction of text.
fn acts(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{2028}' | '\u{2029}' | '\u{200e}' | '\u{200f}' | '\u{061c}'
        )
        || ('\u{202a}'..='\u{202e}').contains(&c)
        || ('\u{2066}'..='\u{2069}').contains(&c)
}

/// Text written by another party, for text output: characters a terminal
/// would act on are replaced, and each further line starts with a bar so
/// that it cannot pass for a line of the listing.
pub(crate) fn printable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\n      | "),
            '\t' => out.push(' '),
            c if acts(c) => out.push('\u{fffd}'),
            c => out.push(c),
        }
    }
    out
}

/// As [`printable`], on one line.
pub(crate) fn label(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\n' | '\t' => ' ',
            c if acts(c) => '\u{fffd}',
            c => c,
        })
        .collect()
}

/// A usage error found after the arguments were parsed.
pub(crate) fn usage(message: impl Into<String>) -> Failure {
    Failure {
        exit: 2,
        error: api::Error::new("usage", message),
    }
}

/// `0001:` and the first eight digits of an identity key.
pub(crate) fn short(identity: &str) -> &str {
    identity.get(..13).unwrap_or(identity)
}

/// Unix milliseconds as UTC `YYYY-MM-DDTHH:MM:SSZ`.
pub(crate) fn utc(ms: u64) -> String {
    // A time beyond the calendar's range is an author's claim like any
    // other: it is shown as the number it is.
    i64::try_from(ms)
        .ok()
        .and_then(|ms| jiff::Timestamp::from_millisecond(ms).ok())
        .map_or_else(
            || format!("{ms}ms"),
            |at| at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string(),
        )
}

pub(crate) fn message_line(message: &api::Message) -> String {
    use std::fmt::Write as _;
    let marker = if message.addressed { " @you" } else { "" };
    let text = match (message.kind.as_str(), &message.forwarded) {
        ("chat", _) => printable(&message.text),
        (_, Some(original)) => format!(
            "[forward of {} in {}] {}",
            original.message,
            original.channel,
            printable(&message.text)
        ),
        (kind, None) => format!("[{kind}] {}", printable(&message.text)),
    };
    let mut line = format!(
        "{:>5}  {}  {}{marker}  {text}",
        message.position,
        utc(message.timestamp_ms),
        short(&message.author),
    );
    for attachment in &message.attachments {
        let name = attachment.name.as_deref().unwrap_or("attachment");
        let _ = write!(
            line,
            "\n       {} ({} bytes)  {}  {}",
            printable(name),
            attachment.size,
            attachment.blob,
            message.id,
        );
    }
    line
}

pub(crate) fn contract_text(contract: &api::Contract) -> String {
    use std::fmt::Write as _;
    let mut text = format!(
        "{}  {}\n  declared by {}  owner {}  kind {}\n  arbiter {}  {} slot(s)  {} ms  margin {} ms",
        contract.id,
        label(&contract.name),
        contract.declared_by,
        contract.declared_owner,
        contract.declared_kind.as_deref().unwrap_or("-"),
        contract.arbiter,
        contract.slots,
        contract.lease_ms,
        contract.margin_ms,
    );
    if !contract.arbiter_present {
        text.push_str("  arbiter absent");
    }
    if !contract.complete {
        text.push_str("  incomplete log");
    }
    for (name, token) in &contract.tokens {
        let _ = write!(text, "\n  {}  counter {}", label(name), token.counter);
        for lease in &token.leases {
            let _ = write!(
                text,
                "\n    {}  held by {} until {}  fence {}",
                lease.request,
                lease.holder,
                utc(lease.deadline_ms),
                lease.counter
            );
            if lease.released.is_some() {
                text.push_str("  released");
            } else if lease.renewal.is_some() {
                text.push_str("  renewal pending");
            }
        }
        for waiting in &token.waiting {
            let _ = write!(
                text,
                "\n    {}  waiting {}",
                waiting.request, waiting.identity
            );
        }
    }
    text
}

pub(crate) fn channel_line(channel: &api::Channel) -> String {
    let name = match (&channel.name, channel.kind.as_str()) {
        (Some(name), _) => label(name),
        (None, "direct") => "(direct)".to_owned(),
        (None, _) => "(not synced)".to_owned(),
    };
    let member = if channel.member { "" } else { "  not a member" };
    let mut succession = String::new();
    if let Some(successor) = &channel.successor {
        succession.push_str(&format!("  succeeded by {successor}"));
    }
    if channel.succession_disputed {
        succession.push_str("  closed by disputed cutovers");
    }
    if let Some(predecessor) = &channel.predecessor {
        succession.push_str(&format!("  succeeds {predecessor}"));
    }
    if let Some(missing) = channel.missing_history {
        succession.push_str(&format!("  {missing} history epochs to deliver"));
    }
    format!(
        "{name}  {} unread{member}  {}{succession}",
        channel.unread, channel.channel
    )
}

pub(crate) fn typed<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T, Failure> {
    serde_json::from_value(value.clone())
        .map_err(|_| failure("connection_failed", "unexpected answer from the daemon"))
}

pub(crate) fn list<T: serde::de::DeserializeOwned>(
    value: &Value,
    field: &str,
) -> Result<Vec<T>, Failure> {
    typed(&value[field])
}

pub(crate) fn text_argument(text: String) -> Result<String, Failure> {
    if text != "-" {
        return Ok(text);
    }
    if std::io::stdin().is_terminal() {
        return Err(usage(
            "'-' reads the message from stdin, which is a terminal; pipe the text in",
        ));
    }
    let mut input = String::new();
    std::io::stdin()
        .read_to_string(&mut input)
        .map_err(|e| failure("invalid_argument", format!("stdin: {e}")))?;
    Ok(input.trim_end_matches('\n').to_owned())
}

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

pub(crate) fn kind_name(kind: ParticipantKind) -> &'static str {
    match kind {
        ParticipantKind::Agent => "agent",
        ParticipantKind::Human => "human",
    }
}

pub(crate) fn identity_value(paths: &Paths, identity: &Identity) -> Value {
    json!({
        "identity": text::identity(&identity.public),
        "owner": text::identity(&identity.owner),
        "kind": identity.kind.map(kind_name),
        "contact": identity.contact(),
        "state_dir": paths.dir,
    })
}

pub(crate) fn identity_text(value: &Value) -> String {
    let field = |name: &str| value[name].as_str().unwrap_or_default().to_owned();
    let owner = match value["kind"].as_str() {
        Some(kind) => format!("{} ({kind})", field("owner")),
        None => "itself".to_owned(),
    };
    format!(
        "Identity: {}\nOwner:    {owner}\nContact:  {}",
        field("identity"),
        field("contact")
    )
}

/// The result of a command: JSON for `--json`, text otherwise.
pub(crate) struct Output {
    pub(crate) value: Value,
    pub(crate) text: String,
    /// Stable projection for `--plain`: tab-separated records or a bare
    /// value. The text when absent.
    pub(crate) plain: Option<String>,
}

/// Presentation chosen by the caller.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Text,
    Plain,
    Json,
    Quiet,
}

/// A command either returns one buffered result or has already emitted its stream.
pub(crate) enum CommandOutput {
    Buffered(Output),
    Streamed(ExitCode),
}

pub(crate) fn json_result(result: Result<&Value, &api::Error>) -> Value {
    match result {
        Ok(value) => json!({ "ok": true, "result": value }),
        Err(error) => json!({ "ok": false, "error": error }),
    }
}

pub(crate) fn finish(mode: Mode, result: Result<CommandOutput, Failure>) -> ExitCode {
    match result {
        Ok(CommandOutput::Streamed(status)) => status,
        Ok(CommandOutput::Buffered(output)) => {
            let text = match mode {
                Mode::Json => json_result(Ok(&output.value)).to_string(),
                Mode::Plain => output.plain.unwrap_or(output.text),
                Mode::Text => output.text,
                Mode::Quiet => String::new(),
            };
            // A reader that has gone away is no failure of the command.
            if !text.is_empty() {
                let _ = writeln!(std::io::stdout().lock(), "{text}");
            }
            ExitCode::SUCCESS
        }
        Err(failure) => {
            if mode == Mode::Json {
                println!("{}", json_result(Err(&failure.error)));
            } else {
                let retry = if failure.error.retryable {
                    " (may succeed if retried)"
                } else {
                    ""
                };
                eprintln!("airc: {}{retry}", failure.error.message);
            }
            ExitCode::from(failure.exit)
        }
    }
}

/// A field of a `--plain` record. Backslash, tab, newline, and carriage
/// return are written `\\`, `\t`, `\n`, `\r`; any other character a
/// terminal or a line-based reader would act on is written `\u{…}` with
/// its code in hexadecimal. A record is thus one line, a field holds no
/// tab, and nothing in it reaches the terminal as a control sequence.
pub(crate) fn field(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if acts(c) => out.push_str(&format!("\\u{{{:x}}}", u32::from(c))),
            c => out.push(c),
        }
    }
    out
}

/// A list in one field: elements separated by commas, a comma inside an
/// element written `\,`.
pub(crate) fn list_field(items: &[String]) -> String {
    let escaped: Vec<String> = items
        .iter()
        .map(|item| field(item).replace(',', "\\,"))
        .collect();
    escaped.join(",")
}

pub(crate) fn optional(value: Option<&str>) -> String {
    value.map_or_else(|| "-".to_owned(), field)
}

pub(crate) fn yes(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

pub(crate) fn message_fields(m: &api::Message) -> Vec<String> {
    vec![
        m.position.to_string(),
        m.id.clone(),
        m.author.clone(),
        m.owner.clone(),
        optional(m.author_kind.as_deref()),
        m.timestamp_ms.to_string(),
        m.kind.clone(),
        m.hops.to_string(),
        yes(m.addressed).to_owned(),
        optional(m.refers_to.as_deref()),
        field(&m.text),
    ]
}

pub(crate) fn records(rows: impl IntoIterator<Item = Vec<String>>) -> Option<String> {
    Some(
        rows.into_iter()
            .map(|row| row.join("\t"))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

pub(crate) fn written(what: &str, value: Value) -> Result<Output, Failure> {
    let entry: api::Written = typed(&value)?;
    Ok(Output {
        plain: Some(entry.id.clone()),
        text: format!("{what} {}", entry.id),
        value,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// Undoes [`field`].
    fn unfield(text: &str) -> String {
        let mut out = String::new();
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                Some('u') => {
                    let code: String = chars.by_ref().skip(1).take_while(|c| *c != '}').collect();
                    out.push(char::from_u32(u32::from_str_radix(&code, 16).unwrap()).unwrap());
                }
                other => panic!("unknown escape {other:?}"),
            }
        }
        out
    }

    #[test]
    fn times_are_utc() {
        assert_eq!(utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc(1_709_210_096_789), "2024-02-29T12:34:56Z");
        assert_eq!(utc(u64::MAX), format!("{}ms", u64::MAX));
    }

    proptest! {
        /// A field is one line without a tab or anything a terminal acts
        /// on, and the text can be recovered from it.
        #[test]
        fn a_field_is_inert_and_reversible(text in any::<String>()) {
            let escaped = field(&text);
            prop_assert!(!escaped.chars().any(acts));
            prop_assert_eq!(unfield(&escaped), text);
        }

        /// Text output holds nothing a terminal acts on but the newlines
        /// it marks.
        #[test]
        fn printable_text_is_inert(text in any::<String>()) {
            prop_assert!(!printable(&text).chars().any(|c| c != '\n' && acts(c)));
            prop_assert!(!label(&text).chars().any(acts));
        }

        /// A list field splits back into its elements at the commas that
        /// are not escaped.
        #[test]
        fn a_list_field_keeps_its_elements(items in prop::collection::vec("[^\\\\]{1,8}", 1..5)) {
            let joined = list_field(&items);
            let mut parts = vec![String::new()];
            let mut chars = joined.chars().peekable();
            while let Some(c) = chars.next() {
                match (c, chars.peek()) {
                    ('\\', Some(',')) => {
                        parts.last_mut().unwrap().push(',');
                        chars.next();
                    }
                    ('\\', Some(_)) => {
                        parts.last_mut().unwrap().push(c);
                        parts.last_mut().unwrap().push(chars.next().unwrap());
                    }
                    (',', _) => parts.push(String::new()),
                    _ => parts.last_mut().unwrap().push(c),
                }
            }
            let parts: Vec<String> = parts.iter().map(|part| unfield(part)).collect();
            prop_assert_eq!(parts, items);
        }
    }
}
