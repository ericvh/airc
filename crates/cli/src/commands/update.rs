//! `airc update check`: the latest release, whether it is newer than this
//! build, and how to install it. See ADR 0033.

use std::cmp::Ordering;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use airc_api::release;
use serde_json::json;

use crate::args::UpdateCommand;
use crate::output::{Failure, Output, failure, label, optional, records, yes};

/// Longest time for the request, in seconds.
const REQUEST_SECONDS: &str = "20";

/// How this copy of `airc` was installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Installation {
    /// The formula `airc`: the command is under Homebrew's `Cellar`.
    HomebrewFormula,
    /// The cask `airc`: the command is in an application bundle and
    /// Homebrew records the cask.
    HomebrewCask,
    /// Any other way, such as the disk image or `cargo install`.
    Other,
}

impl Installation {
    /// The name in the JSON result.
    fn name(self) -> &'static str {
        match self {
            Self::HomebrewFormula => "homebrew_formula",
            Self::HomebrewCask => "homebrew_cask",
            Self::Other => "other",
        }
    }

    /// The name in text output.
    fn title(self) -> &'static str {
        match self {
            Self::HomebrewFormula => "Homebrew formula",
            Self::HomebrewCask => "Homebrew cask",
            Self::Other => "another method",
        }
    }

    /// The command that installs a newer release, when a package manager
    /// does.
    fn command(self) -> Option<&'static str> {
        match self {
            Self::HomebrewFormula => Some("brew upgrade airc"),
            Self::HomebrewCask => Some("brew upgrade --cask airc"),
            Self::Other => None,
        }
    }
}

pub(crate) fn execute(command: UpdateCommand) -> Result<Output, Failure> {
    match command {
        UpdateCommand::Check => check(),
    }
}

fn check() -> Result<Output, Failure> {
    let (url, protocols) = latest();
    let location = location(&curl()?, &url, protocols)?;
    let tag = release::location_tag(&location).ok_or_else(|| {
        failure(
            "update_check",
            format!("the redirect names no release tag: {}", label(&location)),
        )
    })?;
    let latest = release::tag_version(&tag).expect("a release tag names a version");
    let running = airc_proto::BUILD_VERSION;
    let newer = release::compare(&latest, running) == Some(Ordering::Greater);
    let installation = std::env::current_exe()
        .and_then(|program| program.canonicalize())
        .map_or(Installation::Other, |program| {
            installation(&program, cask_commands().as_deref())
        });
    let page = release::page(&tag);
    let install = installation.command();
    let mut text = format!(
        "Running:      {running}\nLatest:       {latest} ({})\nInstalled by: {}",
        if newer { "newer" } else { "not newer" },
        installation.title()
    );
    if newer {
        text.push_str(&format!(
            "\nInstall:      {}",
            install.unwrap_or("download it from the release page")
        ));
    }
    text.push_str(&format!("\nRelease page: {page}"));
    Ok(Output {
        plain: records([vec![
            latest.clone(),
            yes(newer).to_owned(),
            installation.name().to_owned(),
            optional(install),
            page.clone(),
        ]]),
        text,
        value: json!({
            "running": running,
            "latest": latest,
            "tag": tag,
            "newer": newer,
            "installation": installation.name(),
            "install": install,
            "release_page": page,
        }),
    })
}

/// The address that redirects to the latest release, and the protocols
/// curl may use for it. Test builds take another address from
/// `AIRC_TEST_UPDATE_URL`, for a local server.
fn latest() -> (String, &'static str) {
    #[cfg(debug_assertions)]
    if let Some(url) = std::env::var("AIRC_TEST_UPDATE_URL")
        .ok()
        .filter(|url| !url.is_empty())
    {
        return (url, "=http,https");
    }
    (format!("{}/latest", release::RELEASES), "=https")
}

/// The curl that makes the request: the system's on macOS, else the first
/// on `PATH`.
fn curl() -> Result<PathBuf, Failure> {
    if cfg!(target_os = "macos") {
        return Ok(PathBuf::from("/usr/bin/curl"));
    }
    let name = if cfg!(windows) { "curl.exe" } else { "curl" };
    std::env::var_os("PATH")
        .iter()
        .flat_map(std::env::split_paths)
        // A relative entry would name a file in the working directory.
        .filter(|directory| directory.is_absolute())
        .map(|directory| directory.join(name))
        .find(|path| path.is_file())
        .ok_or_else(|| {
            failure(
                "update_check",
                "curl is not on PATH; install it to check for releases",
            )
        })
}

/// Requests `url` with `curl` without following a redirect and returns the
/// `Location` header of the answer.
fn location(curl: &Path, url: &str, protocols: &str) -> Result<String, Failure> {
    let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let output = Command::new(curl)
        // `--disable` comes first: no curlrc adds options such as following
        // redirects.
        .args([
            "--disable",
            "--silent",
            // A proxy's reply to CONNECT is not the answer.
            "--suppress-connect-headers",
            "--show-error",
            "--proto",
            protocols,
            "--max-time",
            REQUEST_SECONDS,
            "--output",
            null,
            "--dump-header",
            "-",
            "--",
            url,
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| failure("update_check", format!("{}: {e}", curl.display())))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let reason = stderr
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("no reason given");
        return Err(failure(
            "update_check",
            format!("the request to {url} failed: {}", label(reason.trim())),
        ));
    }
    let headers = String::from_utf8_lossy(&output.stdout);
    let headers = last_answer(&headers);
    let status = headers
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("none");
    header(headers, "location").ok_or_else(|| {
        failure(
            "update_check",
            format!(
                "the answer from {url} has status {} and no Location header",
                label(status)
            ),
        )
    })
}

/// The last block of response headers that `--dump-header` wrote, from
/// its status line: the answer of the server after any interim one.
fn last_answer(headers: &str) -> &str {
    headers
        .match_indices("HTTP/")
        .map(|(start, _)| start)
        .filter(|&start| start == 0 || headers[..start].ends_with('\n'))
        .last()
        .map_or(headers, |start| &headers[start..])
}

/// The value of the header `name` in a block of HTTP response headers,
/// matched without regard to case.
fn header(headers: &str, name: &str) -> Option<String> {
    headers.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim()
            .eq_ignore_ascii_case(name)
            .then(|| value.trim().to_owned())
            .filter(|value| !value.is_empty())
    })
}

/// How the command at `program`, with its symbolic links resolved, was
/// installed. `cask` is `None` when Homebrew records no cask `airc`, else
/// the commands of the bundles the cask may have installed. A command
/// outside a bundle with the bytes of one of them, such as the copy the
/// desktop client installs at `~/.local/bin/airc`, counts as the cask's.
fn installation(program: &Path, cask: Option<&[PathBuf]>) -> Installation {
    let parts: Vec<&OsStr> = program
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part),
            _ => None,
        })
        .collect();
    if parts
        .windows(2)
        .any(|pair| pair[0] == "Cellar" && pair[1] == "airc")
    {
        return Installation::HomebrewFormula;
    }
    let Some(commands) = cask else {
        return Installation::Other;
    };
    let bundled = match parts.as_slice() {
        [.., bundle, contents, macos, _] => {
            *contents == "Contents"
                && *macos == "MacOS"
                && Path::new(bundle).extension() == Some(OsStr::new("app"))
        }
        _ => false,
    };
    if bundled || commands.iter().any(|command| same_bytes(program, command)) {
        Installation::HomebrewCask
    } else {
        Installation::Other
    }
}

/// Whether the files at `a` and `b` hold the same bytes.
fn same_bytes(a: &Path, b: &Path) -> bool {
    let length = |path: &Path| std::fs::metadata(path).map(|metadata| metadata.len()).ok();
    length(a).is_some_and(|size| length(b) == Some(size))
        && matches!((std::fs::read(a), std::fs::read(b)), (Ok(a), Ok(b)) if a == b)
}

/// The commands of the bundles the cask `airc` may have installed, when a
/// Homebrew prefix records the cask: `$HOMEBREW_PREFIX`, `/opt/homebrew`,
/// or `/usr/local`. The bundles are those in the cask's record and
/// `AiRC.app` in `/Applications` and `~/Applications`.
fn cask_commands() -> Option<Vec<PathBuf>> {
    let records: Vec<PathBuf> = std::env::var_os("HOMEBREW_PREFIX")
        .map(PathBuf::from)
        .into_iter()
        .chain(["/opt/homebrew", "/usr/local"].map(PathBuf::from))
        .map(|prefix| prefix.join("Caskroom/airc"))
        .filter(|record| record.is_dir())
        .collect();
    if records.is_empty() {
        return None;
    }
    let recorded = records
        .iter()
        .filter_map(|record| std::fs::read_dir(record).ok())
        .flatten()
        .filter_map(|version| std::fs::read_dir(version.ok()?.path()).ok())
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|bundle| bundle.extension() == Some(OsStr::new("app")));
    let applications = [
        Some(PathBuf::from("/Applications")),
        std::env::home_dir().map(|home| home.join("Applications")),
    ]
    .into_iter()
    .flatten()
    .map(|directory| directory.join("AiRC.app"));
    Some(
        recorded
            .chain(applications)
            .map(|bundle| bundle.join("Contents/MacOS/airc"))
            .filter(|command| command.is_file())
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_installation_follows_the_path_of_the_command() {
        for cask in [None, Some(&[][..])] {
            assert_eq!(
                installation(Path::new("/opt/homebrew/Cellar/airc/0.2.0/bin/airc"), cask),
                Installation::HomebrewFormula
            );
            assert_eq!(
                installation(Path::new("/usr/local/Cellar/airc/0.1.0_1/bin/airc"), cask),
                Installation::HomebrewFormula
            );
        }
        let bundled = Path::new("/Applications/AiRC.app/Contents/MacOS/airc");
        assert_eq!(installation(bundled, Some(&[])), Installation::HomebrewCask);
        assert_eq!(installation(bundled, None), Installation::Other);
        for other in [
            "/Users/a/.local/bin/airc",
            "/Users/a/.cargo/bin/airc",
            "/opt/homebrew/Cellar/other/1.0/bin/airc",
            "/Applications/AiRC/Contents/MacOS/airc",
            "/Applications/AiRC.app/Contents/Resources/airc",
            "airc",
        ] {
            assert_eq!(
                installation(Path::new(other), Some(&[])),
                Installation::Other,
                "{other}"
            );
        }
        assert_eq!(
            Installation::HomebrewFormula.command(),
            Some("brew upgrade airc")
        );
        assert_eq!(
            Installation::HomebrewCask.command(),
            Some("brew upgrade --cask airc")
        );
        assert_eq!(Installation::Other.command(), None);
    }

    #[test]
    fn a_copy_of_the_cask_command_counts_as_the_cask() {
        let root = tempfile::tempdir().unwrap();
        let macos = root.path().join("Applications/AiRC.app/Contents/MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        let command = macos.join("airc");
        std::fs::write(&command, b"the bundled command").unwrap();
        let bin = root.path().join("home/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let copy = bin.join("airc");
        std::fs::write(&copy, b"the bundled command").unwrap();
        let commands = [command];
        assert_eq!(
            installation(&copy, Some(&commands)),
            Installation::HomebrewCask
        );
        assert_eq!(installation(&copy, None), Installation::Other);
        std::fs::write(&copy, b"another build").unwrap();
        assert_eq!(installation(&copy, Some(&commands)), Installation::Other);
        std::fs::write(&copy, b"the bundled commanD").unwrap();
        assert_eq!(installation(&copy, Some(&commands)), Installation::Other);
    }

    #[test]
    fn the_answer_after_a_proxy_reply_counts() {
        let dumped = "HTTP/1.1 200 Connection established\r\n\r\nHTTP/2 302 \r\nlocation: https://github.com/o/n/releases/tag/v0.2.0\r\n\r\n";
        assert!(last_answer(dumped).starts_with("HTTP/2 302"));
        let plain = "HTTP/1.1 200 OK\r\nx-note: HTTP/9\r\n\r\n";
        assert_eq!(last_answer(plain), plain);
    }

    #[test]
    fn the_location_header_is_found_in_any_case() {
        let headers = "HTTP/2 302 \r\ndate: x\r\nLOCATION: https://github.com/o/n/releases/tag/v0.2.0\r\n\r\n";
        assert_eq!(
            header(headers, "location").as_deref(),
            Some("https://github.com/o/n/releases/tag/v0.2.0")
        );
        assert_eq!(header("HTTP/1.1 200 OK\r\nlocation:\r\n", "location"), None);
        assert_eq!(header("HTTP/1.1 200 OK\r\n\r\n", "location"), None);
    }
}
