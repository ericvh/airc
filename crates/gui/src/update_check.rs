//! The desktop client's part of the update check (ADR 0033): the question
//! asked once, the daily `airc update check` off the UI thread, and the
//! notice the daemon window shows. At launch it also installs the bundled
//! command for a service that names it (ADR 0032).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use airc_state::Paths;
use egui::{Context, Id};
use serde::Deserialize;

/// The question asked once, before any check runs.
pub(crate) const QUESTION: &str = "Check for new AiRC releases once a day? AiRC asks github.com \
     for the latest release; GitHub sees this computer's address. Nothing is downloaded.";

/// The shortest time between two checks: 24 hours.
pub(crate) const PERIOD_MS: u64 = 24 * 60 * 60 * 1000;

/// How long after a failed check the next one runs: one hour.
const RETRY_MS: u64 = 60 * 60 * 1000;

/// Longest run of the command: its request is limited to 20 s.
const LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

/// What `airc update check` reports, as far as the client uses it.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub(crate) struct Release {
    /// The latest version.
    pub latest: String,
    /// Whether it is newer than the command that checked.
    pub newer: bool,
    /// The command that installs it; absent when it is installed from the
    /// release page.
    #[serde(default)]
    pub install: Option<String>,
    /// The page of the release on GitHub.
    pub release_page: String,
}

impl Release {
    fn id() -> Id {
        Id::unique("update-check-release")
    }

    /// The newer release the daemon window shows, if a check found one.
    pub(crate) fn newer(ctx: &Context) -> Option<Arc<Self>> {
        ctx.data(|data| data.get_temp::<Option<Arc<Self>>>(Self::id()))
            .flatten()
    }

    /// Makes this the release the daemon window shows when it is newer.
    pub(crate) fn store(self, ctx: &Context) {
        let newer = self.newer.then(|| Arc::new(self));
        ctx.data_mut(|data| data.insert_temp(Self::id(), newer));
    }
}

/// Whether a check is due at `now_ms`: checking is on and the last check
/// answered at least [`PERIOD_MS`] ago, never, or at a time still to come,
/// as after the clock was set back.
pub(crate) fn due(answer: Option<bool>, checked_ms: Option<u64>, now_ms: u64) -> bool {
    answer == Some(true) && checked_ms.is_none_or(|at| at > now_ms || now_ms - at >= PERIOD_MS)
}

/// What a background job ended with.
enum Done {
    Installed(Result<Option<PathBuf>, String>),
    Checked(Result<Release, String>),
}

/// The question, the checks, and the launch install of one client.
pub(crate) struct Updates {
    /// Whether commands may run. Tests run none.
    run: bool,
    /// Whether the question is shown.
    pub(crate) asking: bool,
    /// When the last check answered, Unix milliseconds.
    checked_ms: Option<u64>,
    /// A check is running.
    checking: bool,
    send: mpsc::Sender<Done>,
    done: Receiver<Done>,
}

impl Updates {
    /// Starts the launch install for a local daemon, and a check when one is
    /// due. Asks the question when it was never answered.
    pub(crate) fn start(
        ctx: &Context,
        paths: &Paths,
        answer: Option<bool>,
        checked_ms: Option<u64>,
        local: bool,
    ) -> Self {
        let (send, done) = mpsc::channel();
        let run = !cfg!(test);
        let mut updates = Self {
            run,
            asking: run && answer.is_none(),
            checked_ms,
            checking: false,
            send,
            done,
        };
        if run && local {
            let send = updates.send.clone();
            let paths = paths.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = send.send(Done::Installed(crate::service::install_at_launch(&paths)));
                ctx.request_repaint();
            });
        }
        updates.check_if_due(ctx, answer);
        updates
    }

    /// Runs a check off the UI thread when one is due and none runs.
    pub(crate) fn check_if_due(&mut self, ctx: &Context, answer: Option<bool>) {
        if !self.run || self.checking || !due(answer, self.checked_ms, airc_api::text::now_ms()) {
            return;
        }
        let Some(command) = crate::service::update_command() else {
            return;
        };
        self.checking = true;
        let send = self.send.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = send.send(Done::Checked(check(&command)));
            ctx.request_repaint();
        });
    }

    /// Applies finished jobs. Returns the time of a check that answered,
    /// to be saved in `gui.yaml`.
    pub(crate) fn poll(&mut self, ctx: &Context) -> Option<u64> {
        let mut answered = None;
        loop {
            match self.done.try_recv() {
                Ok(Done::Installed(Ok(_))) => {}
                Ok(Done::Installed(Err(error))) => eprintln!("airc-gui: {error}"),
                Ok(Done::Checked(result)) => {
                    self.checking = false;
                    match result {
                        Ok(release) => {
                            release.store(ctx);
                            let now = airc_api::text::now_ms();
                            self.checked_ms = Some(now);
                            answered = Some(now);
                        }
                        Err(error) => {
                            eprintln!("airc-gui: update check: {error}");
                            // Counted as a check an hour short of the period.
                            let now = airc_api::text::now_ms();
                            self.checked_ms = Some(now.saturating_sub(PERIOD_MS - RETRY_MS));
                        }
                    }
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return answered,
            }
        }
    }
}

/// Runs `airc --json update check` with `command`.
fn check(command: &std::path::Path) -> Result<Release, String> {
    let output = crate::service::output_within(
        std::process::Command::new(command).args(["--json", "--no-input", "update", "check"]),
        LIMIT,
    )
    .map_err(|error| format!("{} {error}", command.display()))?;
    parse(&output.stdout)
}

/// The release of a JSON answer of `airc update check`, or its error
/// message.
fn parse(stdout: &[u8]) -> Result<Release, String> {
    let answer: serde_json::Value =
        serde_json::from_slice(stdout).map_err(|_| "no JSON answer".to_owned())?;
    if answer["ok"] == true {
        let release: Release =
            serde_json::from_value(answer["result"].clone()).map_err(|error| error.to_string())?;
        // The page is opened from the window: only a release page counts.
        if !release_page(&release.release_page) {
            return Err("the release page is not on GitHub".to_owned());
        }
        Ok(release)
    } else {
        Err(answer["error"]["message"]
            .as_str()
            .unwrap_or("the check failed")
            .to_owned())
    }
}

/// Whether `page` is the page of a release tag under
/// [`airc_api::release::RELEASES`]: HTTPS on the same host, with no port,
/// user, query, or fragment, and a tag that names a version.
fn release_page(page: &str) -> bool {
    let (Ok(page), Ok(releases)) = (
        url::Url::parse(page),
        url::Url::parse(airc_api::release::RELEASES),
    ) else {
        return false;
    };
    fn segments(url: &url::Url) -> Vec<&str> {
        url.path_segments().map_or_else(Vec::new, Iterator::collect)
    }
    let (path, base) = (segments(&page), segments(&releases));
    page.scheme() == "https"
        && page.host_str() == releases.host_str()
        && page.port().is_none()
        && page.username().is_empty()
        && page.password().is_none()
        && page.query().is_none()
        && page.fragment().is_none()
        && path.len() == base.len() + 2
        && path[..base.len()] == base[..]
        && path[base.len()] == "tag"
        && airc_api::release::tag_version(path[base.len() + 1]).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_is_due_once_a_day_and_only_when_on() {
        let now = 10 * PERIOD_MS;
        assert!(!due(None, None, now));
        assert!(!due(Some(false), None, now));
        assert!(due(Some(true), None, now));
        assert!(!due(Some(true), Some(now - PERIOD_MS + 1), now));
        assert!(due(Some(true), Some(now - PERIOD_MS), now));
        // A time still to come, as after the clock was set back, is due.
        assert!(due(Some(true), Some(now + 5), now));
    }

    #[test]
    fn answers_of_the_command_give_the_release_or_the_reason() {
        let newer = br#"{"ok":true,"result":{"running":"0.1.0","latest":"0.2.0","tag":"v0.2.0","newer":true,"installation":"homebrew_cask","install":"brew upgrade --cask airc","release_page":"https://github.com/hugoferreira/airc/releases/tag/v0.2.0"}}"#;
        assert_eq!(
            parse(newer).unwrap(),
            Release {
                latest: "0.2.0".into(),
                newer: true,
                install: Some("brew upgrade --cask airc".into()),
                release_page: "https://github.com/hugoferreira/airc/releases/tag/v0.2.0".into(),
            }
        );
        let other = br#"{"ok":true,"result":{"running":"0.2.0","latest":"0.2.0","tag":"0.2.0","newer":false,"installation":"other","install":null,"release_page":"https://github.com/hugoferreira/airc/releases/tag/0.2.0"}}"#;
        let release = parse(other).unwrap();
        assert!(!release.newer);
        assert_eq!(release.install, None);
        let failed =
            br#"{"ok":false,"error":{"code":"update_check","message":"no tag","retryable":true}}"#;
        assert_eq!(parse(failed).unwrap_err(), "no tag");
        assert!(parse(b"panicked").is_err());
        let elsewhere = br#"{"ok":true,"result":{"latest":"0.2.0","newer":true,"install":null,"release_page":"https://example.org/0.2.0"}}"#;
        assert!(parse(elsewhere).is_err());
        let base = airc_api::release::RELEASES;
        assert!(release_page(&format!("{base}/tag/v0.2.0")));
        for page in [
            format!("{base}/tag/latest"),
            format!("{base}/tag/v0.2.0/../../../../evil"),
            format!("{base}/tag/v0.2.0?x=1"),
            format!("{base}/download/v0.2.0"),
            base.replace("https://", "http://") + "/tag/v0.2.0",
            base.replace("github.com", "github.com:8443") + "/tag/v0.2.0",
            base.replace("github.com", "user@github.com") + "/tag/v0.2.0",
            base.replace("github.com", "github.com.evil.org") + "/tag/v0.2.0",
            base.replace("hugoferreira", "someone") + "/tag/v0.2.0",
        ] {
            assert!(!release_page(&page), "{page}");
        }
    }

    #[test]
    fn only_a_newer_release_is_shown() {
        let ctx = Context::default();
        let release = |newer| Release {
            latest: "0.2.0".into(),
            newer,
            install: None,
            release_page: "https://github.com/hugoferreira/airc/releases/tag/0.2.0".into(),
        };
        assert!(Release::newer(&ctx).is_none());
        release(true).store(&ctx);
        assert_eq!(Release::newer(&ctx).unwrap().latest, "0.2.0");
        release(false).store(&ctx);
        assert!(Release::newer(&ctx).is_none());
    }

    #[test]
    fn a_finished_check_is_recorded_and_a_failed_one_retried_within_the_hour() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut updates = Updates::start(&ctx, &Paths::at(dir.path()), Some(true), None, false);
        // Tests run no command: no check started by itself.
        assert!(!updates.checking);
        let release = Release {
            latest: "0.2.0".into(),
            newer: true,
            install: None,
            release_page: format!("{}/tag/0.2.0", airc_api::release::RELEASES),
        };

        updates.checking = true;
        let before = airc_api::text::now_ms();
        updates
            .send
            .send(Done::Checked(Err("no answer".into())))
            .unwrap();
        assert_eq!(updates.poll(&ctx), None);
        assert!(!updates.checking);
        let retried = updates.checked_ms.unwrap();
        let after = airc_api::text::now_ms();
        // Counted as a check an hour short of the period: due in an hour.
        assert!(retried >= before - (PERIOD_MS - RETRY_MS));
        assert!(retried <= after - (PERIOD_MS - RETRY_MS));
        assert!(!due(Some(true), Some(retried), after));
        assert!(due(Some(true), Some(retried), after + RETRY_MS));
        assert!(Release::newer(&ctx).is_none());

        updates.checking = true;
        let before = airc_api::text::now_ms();
        updates.send.send(Done::Checked(Ok(release))).unwrap();
        let answered = updates.poll(&ctx).unwrap();
        assert!(answered >= before && answered <= airc_api::text::now_ms());
        assert_eq!(updates.checked_ms, Some(answered));
        assert!(!updates.checking);
        assert_eq!(Release::newer(&ctx).unwrap().latest, "0.2.0");
        // Nothing more arrived.
        assert_eq!(updates.poll(&ctx), None);
    }
}
