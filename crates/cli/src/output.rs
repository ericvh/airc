//! Failures, results, and how they are printed.

use std::io::{IsTerminal, Read, Write};
use std::process::ExitCode;

use airc_api::api;
use airc_api::client;
use airc_api::text::acts;
pub(crate) use airc_api::text::{now_ms, short};
use airc_daemon::state;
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
            client::Error::Api(error) => error.into(),
            client::Error::NotRunning(_) => Self {
                exit: 3,
                error: api::Error::new(
                    "daemon_not_running",
                    format!("{message}; start one with 'airc daemon run'"),
                ),
            },
            client::Error::Io(_) | client::Error::Protocol => failure("connection_failed", message),
            client::Error::Version { .. } => failure(
                "api_version",
                format!("{message}; restart the daemon with this build"),
            ),
        }
    }
}

impl From<api::Error> for Failure {
    fn from(error: api::Error) -> Self {
        Self { exit: 1, error }
    }
}

impl From<airc_daemon::Error> for Failure {
    fn from(error: airc_daemon::Error) -> Self {
        error.api().into()
    }
}

impl From<state::Error> for Failure {
    fn from(error: state::Error) -> Self {
        failure(error.code(), error.to_string())
    }
}

/// A failure with exit status 1.
pub(crate) fn failure(code: &str, message: impl Into<String>) -> Failure {
    api::Error::new(code, message).into()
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

/// Reads one bounded token through explicit standard input.
pub(crate) fn token_from_stdin(limit: usize) -> Result<String, Failure> {
    if std::io::stdin().is_terminal() {
        return Err(usage("pipe the token through stdin"));
    }
    let mut token = String::new();
    std::io::stdin()
        .take((limit + 3) as u64)
        .read_to_string(&mut token)
        .map_err(|_| usage("stdin must contain one token within the size limit"))?;
    if token.len() > limit + 2 || token.trim().is_empty() || token.trim().len() > limit {
        return Err(usage("stdin must contain one token within the size limit"));
    }
    Ok(token.trim().to_owned())
}

/// The result of a command: JSON for `--json`, text otherwise.
pub(crate) struct Output {
    pub(crate) value: Value,
    pub(crate) text: String,
    /// Stable projection for `--plain`: tab-separated records or a bare
    /// value. The text when absent.
    pub(crate) plain: Option<String>,
}

impl Output {
    /// A result whose `--plain` form is the one value `plain`.
    pub(crate) fn single(value: Value, plain: String, text: String) -> Self {
        Self {
            plain: Some(plain),
            text,
            value,
        }
    }

    /// A list result: a `--plain` record and a text line for each item.
    /// The text is `empty`, when given, if there are no items.
    pub(crate) fn listing<T>(
        value: Value,
        items: &[T],
        record: impl FnMut(&T) -> Vec<String>,
        line: impl FnMut(&T) -> String,
        empty: Option<&str>,
    ) -> Self {
        let text = match empty {
            Some(empty) if items.is_empty() => empty.to_owned(),
            _ => items.iter().map(line).collect::<Vec<_>>().join("\n"),
        };
        Self {
            plain: records(items.iter().map(record)),
            text,
            value,
        }
    }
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

/// A number field, `-` when absent.
pub(crate) fn optional_num(value: Option<u64>) -> String {
    value.map_or_else(|| "-".to_owned(), |number| number.to_string())
}

pub(crate) fn yes(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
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

    /// Characters that `airc_proto::text::acts` lists, plus tab, newline,
    /// and escape. `any::<String>()` uses `\PC*` and never emits them.
    const ACTING: &[char] = &[
        '\t', '\n', '\u{1b}', '\r', '\u{00ad}', '\u{061c}', '\u{200b}', '\u{200e}', '\u{200f}',
        '\u{2028}', '\u{2029}', '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}',
        '\u{2060}', '\u{2061}', '\u{2062}', '\u{2063}', '\u{2064}', '\u{2066}', '\u{2067}',
        '\u{2068}', '\u{2069}', '\u{206a}', '\u{206b}', '\u{206c}', '\u{206d}', '\u{206e}',
        '\u{206f}', '\u{feff}',
    ];

    /// Every Unicode scalar, including control and format characters.
    fn unicode_scalar() -> impl Strategy<Value = char> {
        prop_oneof![0u32..0xD800, 0xE000u32..=0x10FFFF]
            .prop_map(|n| char::from_u32(n).expect("scalar value"))
    }

    /// Text that always holds one listed acting character, with other
    /// scalars around it.
    fn participant_text() -> impl Strategy<Value = String> {
        (
            prop::collection::vec(unicode_scalar(), 0..8),
            prop::sample::select(ACTING),
            prop::collection::vec(unicode_scalar(), 0..8),
        )
            .prop_map(|(before, acting, after)| {
                before
                    .into_iter()
                    .chain(std::iter::once(acting))
                    .chain(after)
                    .collect()
            })
    }

    #[test]
    fn listed_acting_characters_are_escaped() {
        for &c in ACTING {
            let text = format!("a{c}b");
            let escaped = field(&text);
            assert!(!escaped.chars().any(acts), "{c:?} -> {escaped:?}");
            assert_eq!(unfield(&escaped), text);
            assert!(
                !printable(&text).chars().any(|ch| ch != '\n' && acts(ch)),
                "{c:?}"
            );
            assert!(!label(&text).chars().any(acts), "{c:?}");
        }
    }

    proptest! {
        /// A field is one line without a tab or anything a terminal acts
        /// on, and the text can be recovered from it.
        #[test]
        fn a_field_is_inert_and_reversible(text in participant_text()) {
            let escaped = field(&text);
            prop_assert!(!escaped.chars().any(acts));
            prop_assert_eq!(unfield(&escaped), text);
        }

        /// Text output holds nothing a terminal acts on but the newlines
        /// it marks.
        #[test]
        fn printable_text_is_inert(text in participant_text()) {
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
