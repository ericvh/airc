//! Non-interactive GitHub CLI reads. Only fixed commands and validated arguments
//! cross this boundary. Neither diagnostic output nor credentials enter the UI.

use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub(super) fn discover() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let known = [
        Some(PathBuf::from("/opt/homebrew/bin")),
        Some(PathBuf::from("/usr/local/bin")),
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/bin")),
        std::env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join("GitHub CLI")),
    ];
    std::env::split_paths(&path)
        .chain(known.into_iter().flatten())
        .map(|dir| dir.join(if cfg!(windows) { "gh.exe" } else { "gh" }))
        .find(|path| executable(path))
}

pub(super) fn executable(path: &Path) -> bool {
    if !path.is_absolute() || !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(windows)]
    {
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    }
    #[cfg(not(any(unix, windows)))]
    {
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Error {
    Missing,
    Offline,
    Denied,
    Unavailable,
    Limit,
    Invalid,
    Rate,
    Unchanged,
    Cancelled,
}

impl Error {
    pub(super) fn message(self) -> &'static str {
        match self {
            Self::Missing => "Choose the gh executable in Settings → Integrations.",
            Self::Offline => "GitHub did not respond. Check the connection and gh login.",
            Self::Denied => "Check your gh login and access to this repository.",
            Self::Unavailable => "Reference unavailable on GitHub for this account.",
            Self::Limit => "GitHub response is too large to preview.",
            Self::Invalid => "GitHub did not return the requested reference.",
            Self::Rate => "GitHub rate limit reached. Try again later.",
            Self::Unchanged | Self::Cancelled => "Preview unavailable.",
        }
    }
}

pub(super) type Result<T> = std::result::Result<T, Error>;

pub(super) struct Client<'a> {
    program: &'a Path,
    cancelled: &'a AtomicBool,
    deadline: Instant,
}

pub(super) struct Response {
    pub tag: Option<String>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn json(&self) -> Result<Value> {
        serde_json::from_slice(&self.body).map_err(|_| Error::Invalid)
    }
}

const MAX: u64 = 4 << 20;

impl<'a> Client<'a> {
    pub(super) fn new(program: &'a Path, cancelled: &'a AtomicBool) -> Self {
        Self {
            program,
            cancelled,
            deadline: Instant::now() + Duration::from_secs(20),
        }
    }

    pub(super) fn get(&self, endpoint: &str, tag: Option<&str>) -> Result<Response> {
        let mut args = vec!["--method", "GET", endpoint];
        let header;
        if let Some(tag) = tag {
            header = format!("If-None-Match: {tag}");
            args.extend(["-H", &header]);
        }
        if endpoint.contains("/git/blobs/") {
            args.extend(["-H", "Accept: application/vnd.github.raw+json"]);
        }
        self.run(&args)
    }

    pub(super) fn run(&self, args: &[&str]) -> Result<Response> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        if !executable(self.program) {
            return Err(Error::Missing);
        }
        let left = self
            .deadline
            .checked_duration_since(Instant::now())
            .ok_or(Error::Offline)?;
        let child = Command::new(self.program)
            .args(["api", "--hostname", "github.com", "--include"])
            .args(args)
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .env("GH_NO_EXTENSION_UPDATE_NOTIFIER", "1")
            .env("GH_HOST", "github.com")
            .env_remove("GH_DEBUG")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| Error::Missing)?;
        let out = airc_api::process::collect_cancellable(
            child,
            Some(left.min(Duration::from_secs(9))),
            MAX + 1,
            || self.cancelled.load(Ordering::Acquire),
        )
        .map_err(|_| Error::Offline)?
        .ok_or(Error::Offline)?;
        // gh exits with 4 when authentication is required, even without HTTP headers.
        if out.status.code() == Some(4) {
            return Err(Error::Denied);
        }
        if out.stdout.len() as u64 > MAX {
            return Err(Error::Limit);
        }
        parse(
            out.stdout,
            out.status.success(),
            args.first() == Some(&"graphql"),
        )
    }
}

fn parse(bytes: Vec<u8>, ok: bool, graphql: bool) -> Result<Response> {
    let (end, offset) = bytes
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| (i, 4))
        .or_else(|| bytes.windows(2).position(|w| w == b"\n\n").map(|i| (i, 2)))
        .ok_or(if ok { Error::Invalid } else { Error::Offline })?;
    let header = std::str::from_utf8(&bytes[..end]).map_err(|_| Error::Invalid)?;
    let mut lines = header.lines();
    let status = lines
        .next()
        .and_then(|s| s.strip_prefix("HTTP/"))
        .and_then(|s| s.split_whitespace().nth(1));
    let field = |name: &str| {
        lines
            .clone()
            .filter_map(|line| line.split_once(':'))
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.trim())
    };
    match status {
        Some("304") => return Err(Error::Unchanged),
        Some("429") => return Err(Error::Rate),
        Some("403")
            if field("x-ratelimit-remaining") == Some("0") || field("retry-after").is_some() =>
        {
            return Err(Error::Rate);
        }
        Some("401" | "403") => return Err(Error::Denied),
        Some("404" | "409" | "422") => return Err(Error::Unavailable),
        // gh may exit unsuccessfully for a GraphQL error even on HTTP 200.
        Some("200") if graphql => {
            let body: Value =
                serde_json::from_slice(&bytes[end + offset..]).map_err(|_| Error::Invalid)?;
            if body["errors"]
                .as_array()
                .is_some_and(|errors| errors.iter().any(|error| error["type"] == "RATE_LIMITED"))
            {
                return Err(Error::Rate);
            }
            if !ok {
                return Err(Error::Invalid);
            }
        }
        Some("200") if ok => {}
        Some(s) if s.starts_with('5') => return Err(Error::Offline),
        _ => return Err(Error::Invalid),
    }
    let tag = field("etag")
        .filter(|s| s.len() <= 256 && s.bytes().all(|b| b.is_ascii_graphic()))
        .map(str::to_owned);
    Ok(Response {
        tag,
        body: bytes[end + offset..].to_owned(),
    })
}
