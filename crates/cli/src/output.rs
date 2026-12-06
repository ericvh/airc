//! Failures, results, and how they are printed.

use std::io::{IsTerminal, Read};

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
            state::Error::Initialized(_) => "already_initialized",
            state::Error::Uninitialized(_) => "not_initialized",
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

/// Replaces control characters, which a terminal would interpret, in text
/// written by other parties.
pub(crate) fn printable(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() && c != '\n' && c != '\t' {
                '\u{fffd}'
            } else {
                c
            }
        })
        .collect()
}

/// `0001:` and the first eight digits of an identity key.
pub(crate) fn short(identity: &str) -> &str {
    identity.get(..13).unwrap_or(identity)
}

/// Unix milliseconds as UTC `YYYY-MM-DDTHH:MM:SSZ`.
pub(crate) fn utc(ms: u64) -> String {
    let secs = ms / 1000;
    let (days, rest) = ((secs / 86_400) as i64, secs % 86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

pub(crate) fn message_line(message: &api::Message) -> String {
    let marker = if message.addressed { " @you" } else { "" };
    let text = match message.kind.as_str() {
        "chat" => printable(&message.text),
        kind => format!("[{kind}] {}", printable(&message.text)),
    };
    format!(
        "{:>5}  {}  {}{marker}  {text}",
        message.position,
        utc(message.timestamp_ms),
        short(&message.author),
    )
}

pub(crate) fn channel_line(channel: &api::Channel) -> String {
    let name = match (&channel.name, channel.kind.as_str()) {
        (Some(name), _) => printable(name),
        (None, "direct") => "(direct)".to_owned(),
        (None, _) => "(not synced)".to_owned(),
    };
    let member = if channel.member { "" } else { "  not a member" };
    format!(
        "{name}  {} unread{member}  {}",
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
        return Err(failure(
            "invalid_argument",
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

/// A field of a `--plain` record. Tabs, newlines, and backslashes are
/// escaped so that a record is one line and a field holds no tab.
pub(crate) fn field(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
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
