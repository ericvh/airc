//! Jobs the daemon window runs through the `airc` command, and what it
//! reads of the login service.

use std::path::{Path, PathBuf};

use egui::Context;
use serde::Deserialize;

use super::command::{explicit, invoke, perform, prepare};
use super::network::Overrides;
use super::{DaemonPane, SERVICE};

/// The service of a state directory as `airc service info` reports it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub(super) struct Service {
    /// A definition is loaded at each login.
    pub(super) registered: bool,
    pub(super) running: bool,
    pub(super) last_exit: Option<i32>,
    pub(super) plist: Option<PathBuf>,
    pub(super) log: Option<PathBuf>,
}

impl Service {
    pub(super) fn arguments(&self) -> Vec<String> {
        self.plist
            .as_deref()
            .and_then(|path| std::fs::read(path).ok())
            .map(|bytes| arguments(&bytes))
            .unwrap_or_default()
    }

    /// Whether the definition names a program that no longer exists, as
    /// after the application was moved.
    pub(super) fn stale(&self) -> bool {
        self.arguments()
            .first()
            .is_some_and(|program| !Path::new(program).is_file())
    }
}

/// The arguments a launchd definition runs, the program first. Empty when
/// `plist` is not a property list or its `ProgramArguments` is not an array
/// of strings.
pub(super) fn arguments(plist: &[u8]) -> Vec<String> {
    plist::from_bytes::<plist::Value>(plist)
        .ok()
        .and_then(plist::Value::into_dictionary)
        .and_then(|mut definition| definition.remove("ProgramArguments"))
        .and_then(plist::Value::into_array)
        .and_then(|arguments| {
            arguments
                .into_iter()
                .map(plist::Value::into_string)
                .collect::<Option<Vec<_>>>()
        })
        .unwrap_or_default()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Suite {
    Classic,
    PostQuantum,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Keys {
    File,
    CredentialStore,
}

#[derive(Clone, Copy)]
pub(super) enum Job {
    Inspect,
    /// Create the identity, then start the service where there is one.
    Setup(Suite, Keys),
    Start,
    Restart,
    /// Stop a daemon that runs outside the service and start the service.
    Adopt,
    /// Register the service again, with the command this window runs.
    Reinstall,
    /// Stop the daemon and unregister its service.
    Stop,
    /// Stop the daemon and leave its service, if any, registered.
    StopDaemon,
}

impl Job {
    pub(super) fn progress(self) -> &'static str {
        match self {
            Self::Inspect => "",
            Self::Setup(..) => "Creating the identity…",
            Self::Start | Self::Reinstall => "Starting the daemon…",
            Self::Restart | Self::Adopt => "Restarting the daemon…",
            Self::Stop | Self::StopDaemon => "Stopping the daemon…",
        }
    }

    /// Whether the daemon reads its settings again when the job succeeds.
    pub(super) fn starts(self) -> bool {
        matches!(
            self,
            Self::Setup(..) | Self::Start | Self::Restart | Self::Adopt | Self::Reinstall
        )
    }
}

/// A failed job: what did not happen, and the command's reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Failure {
    pub(super) title: String,
    pub(super) detail: String,
}

impl Failure {
    pub(super) fn new(title: &str, reason: &str) -> Self {
        Self {
            title: title.to_owned(),
            detail: sentences(reason),
        }
    }
}

/// A message of the command as sentences: without the prefixes it carries
/// in a terminal, each clause capitalized and closed.
pub(super) fn sentences(message: &str) -> String {
    let message = message.trim();
    let message = message
        .strip_prefix("the daemon did not start: ")
        .unwrap_or(message);
    let message = message.strip_prefix("airc: ").unwrap_or(message);
    message
        .split("; ")
        .map(str::trim)
        .filter(|clause| !clause.is_empty())
        .map(|clause| {
            let mut chars = clause.chars();
            let first = chars.next().map(char::to_uppercase);
            let mut sentence: String = first.into_iter().flatten().chain(chars).collect();
            if !sentence.ends_with(['.', '!', '?']) {
                sentence.push('.');
            }
            sentence
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) struct Outcome {
    pub(super) job: Job,
    /// What the job did, or why it failed.
    pub(super) result: Result<&'static str, Failure>,
    pub(super) service: Option<Service>,
    /// The command after the job, which may have installed it.
    pub(super) tool: PathBuf,
}

impl DaemonPane {
    pub(super) fn submit(&mut self, ctx: &Context, job: Job) {
        let Some(tool) = self.tool.clone() else {
            return;
        };
        if !matches!(job, Job::Inspect) {
            self.busy = Some(job.progress());
            self.error = None;
            self.notice = None;
        }
        let (ctx, send, state) = (ctx.clone(), self.send.clone(), explicit(&self.paths));
        std::thread::spawn(move || {
            let (tool, result) = match prepare(tool, job) {
                Ok(tool) => {
                    let result = perform(&tool, state.as_deref(), job);
                    (tool, result)
                }
                Err((tool, error)) => (
                    tool,
                    Err(Failure::new("airc could not be installed", &error)),
                ),
            };
            let service = SERVICE
                .then(|| invoke(&tool, state.as_deref(), &["service", "info"]).ok())
                .flatten()
                .and_then(|value| serde_json::from_value(value).ok());
            // The window may have closed meanwhile.
            let _ = send.send(Outcome {
                job,
                result,
                service,
                tool,
            });
            ctx.request_repaint();
        });
    }

    /// Takes the results of finished jobs. True when one may have changed
    /// whether the daemon answers.
    pub(super) fn collect(&mut self) -> bool {
        let mut changed = false;
        while let Ok(outcome) = self.outcomes.try_recv() {
            self.overrides = outcome
                .service
                .as_ref()
                .filter(|service| service.registered)
                .map(|service| Overrides::of(&service.arguments()))
                .unwrap_or_default();
            self.service = outcome.service;
            self.tool = Some(outcome.tool);
            match outcome.result {
                Ok("") => {}
                Ok(notice) => {
                    if outcome.job.starts() {
                        self.restart_pending = false;
                    }
                    self.busy = None;
                    self.notice = Some(notice.to_owned());
                    changed = true;
                }
                Err(error) => {
                    self.busy = None;
                    self.error = Some(error);
                    changed = true;
                }
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    pub(super) fn a_message_of_the_command_reads_as_sentences() {
        assert_eq!(
            sentences(
                "the daemon did not start: airc: /s/journal.db has format version 17; this \
                 version reads 18; see /s/daemon.log"
            ),
            "/s/journal.db has format version 17. This version reads 18. See /s/daemon.log."
        );
        assert_eq!(
            sentences("the keys are protected."),
            "The keys are protected."
        );
        assert_eq!(sentences(""), "");
    }

    #[test]
    pub(super) fn a_definition_names_its_arguments_and_a_moved_one_is_stale() {
        let plist = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
            <plist version=\"1.0\"><dict><key>Label</key><string>airc.daemon.0</string>\
            <key>ProgramArguments</key><array><string>/Apps/a &amp; &quot;b&quot;/airc</string>\
            <string>--state-dir</string><string>/s</string><string>daemon</string>\
            <string>run</string><string>--no-relay</string></array>\
            <key>StandardErrorPath</key><string>/s/daemon.log</string></dict></plist>";
        assert_eq!(
            arguments(plist.as_bytes()),
            [
                "/Apps/a & \"b\"/airc",
                "--state-dir",
                "/s",
                "daemon",
                "run",
                "--no-relay"
            ]
        );
        assert!(arguments(b"<plist version=\"1.0\"><dict/></plist>").is_empty());
        assert!(arguments(b"<dict><key>ProgramArguments</key>").is_empty());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("service.plist");
        std::fs::write(&path, plist).unwrap();
        let service = Service {
            plist: Some(path),
            ..Service::default()
        };
        assert!(service.stale());
        assert!(!Service::default().stale());
        assert_eq!(
            Overrides::of(&service.arguments()).relays,
            Some(airc_net::iroh::Relays::Disabled)
        );
    }
}
