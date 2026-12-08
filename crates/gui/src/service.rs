//! The daemon window: which daemon the application is attached to, that
//! daemon's state and login service, its peers, its network settings, and
//! the first setup of a state directory without an identity.
//!
//! The service and the setup are the `airc` command's own verbs, run as a
//! child process. An application bundle holds the command only to install
//! it: before a service is started the command is copied to a fixed place,
//! which the service then names wherever the application moves.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use airc_daemon::api;
use airc_daemon::settings::Daemon;
use airc_daemon::state::Paths;
use egui::{Context, Frame, Id, Margin, Modal, RichText, ScrollArea, Ui};
use serde::Deserialize;

use crate::theme::{self, ACCENT, BORDER, ERROR, MUTED, TEXT, WARNING, caption, literal};

mod command;
mod connections;
mod look;
mod network;
mod peers;

pub(crate) use connections::Choices;
#[cfg(test)]
pub(crate) use connections::PICKER;
pub(crate) use look::Health;

use command::{explicit, invoke, perform, prepare, tool};
use look::Tone;
use network::{Network, Overrides};

const WIDTH: f32 = 760.0;
const HEIGHT: f32 = 600.0;
const WINDOW_MARGIN: f32 = 18.0;
const TABS: f32 = 30.0;
/// Height of the bar of buttons under each section.
const FOOTER: f32 = 50.0;
/// Width of a sheet over the window.
const SHEET: f32 = 440.0;

/// Whether the daemon can be run as a service of the login session.
const SERVICE: bool = cfg!(target_os = "macos");

/// Where a daemon of this computer is, in the daemon menu and the toolbar.
pub(crate) const THIS_COMPUTER: &str = if cfg!(target_os = "macos") {
    "This Mac"
} else {
    "This computer"
};

/// Where an SSH daemon is.
pub(crate) const SSH: &str = "SSH";

/// The name of a local daemon: the launcher's own state directory is the
/// default daemon, any other is named by its folder.
pub(crate) fn local_name(directory: &Path, home: &Path) -> String {
    if directory == home {
        return "Default".to_owned();
    }
    directory
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| directory.display().to_string())
}

/// How the application stands with the daemon it is attached to, as the
/// toolbar and the window's header show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Presence {
    Connected,
    Connecting,
    /// A local daemon that does not answer.
    Stopped,
    /// An SSH daemon that does not answer.
    Unreachable,
}

impl Presence {
    pub(crate) fn of(online: bool, remote: bool, connecting: bool) -> Self {
        match (connecting, online, remote) {
            (true, ..) => Self::Connecting,
            (false, true, _) => Self::Connected,
            (false, false, true) => Self::Unreachable,
            (false, false, false) => Self::Stopped,
        }
    }

    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Connected => "Connected",
            Self::Connecting => "Connecting…",
            Self::Stopped => "Stopped",
            Self::Unreachable => "Unreachable",
        }
    }

    pub(crate) fn health(self) -> Health {
        match self {
            Self::Connected => Health::Good,
            Self::Connecting => Health::Waiting,
            Self::Stopped => Health::Off,
            Self::Unreachable => Health::Failed,
        }
    }
}

/// What the window asks of the application.
#[derive(Clone)]
pub(crate) enum PaneAction {
    Close,
    /// Ask the daemon for the workspace again now.
    Reconnect,
    /// Attach the workspace to another local daemon.
    Switch(PathBuf),
    /// Establish an SSH connection before replacing the current workspace.
    ConnectSsh(crate::SshProfile),
    /// Save a direct peer address through the selected daemon's local API.
    AddDirectPeer(String),
    /// Add a saved peer's address again, so that the daemon tries it anew.
    RetryPeer(String),
}

/// An action that leaves the daemon's settings: closing the window or
/// attaching to another daemon. Unsaved settings are kept or dropped first.
#[derive(Clone)]
enum Leave {
    Close,
    Act(PaneAction),
}

impl Leave {
    fn action(&self) -> Option<PaneAction> {
        Some(match self {
            Self::Close => PaneAction::Close,
            Self::Act(action) => action.clone(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Tab {
    Status,
    Peers,
    Network,
}

/// A sheet over the window.
enum Sheet {
    /// Confirm stopping the daemon. The flag also stops the service from
    /// starting it at login.
    Stop {
        at_login: bool,
    },
    /// Attach to the daemon of a state directory.
    Folder(String),
    Ssh(connections::SshSheet),
    /// Keep or drop unsaved settings before leaving.
    Unsaved(Leave),
}

/// The service of a state directory as `airc service info` reports it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
struct Service {
    /// A definition is loaded at each login.
    registered: bool,
    running: bool,
    last_exit: Option<i32>,
    plist: Option<PathBuf>,
    log: Option<PathBuf>,
}

impl Service {
    fn arguments(&self) -> Vec<String> {
        self.plist
            .as_deref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .map(|text| arguments(&text))
            .unwrap_or_default()
    }

    /// Whether the definition names a program that no longer exists, as
    /// after the application was moved.
    fn stale(&self) -> bool {
        self.arguments()
            .first()
            .is_some_and(|program| !Path::new(program).is_file())
    }
}

/// The arguments a launchd definition runs, the program first.
fn arguments(plist: &str) -> Vec<String> {
    let Some((_, rest)) = plist.split_once("<key>ProgramArguments</key>") else {
        return Vec::new();
    };
    let Some((array, _)) = rest.split_once("</array>") else {
        return Vec::new();
    };
    array
        .split("<string>")
        .skip(1)
        .filter_map(|item| item.split_once("</string>"))
        .map(|(value, _)| {
            value
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&quot;", "\"")
                .replace("&apos;", "'")
                .replace("&amp;", "&")
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Suite {
    Classic,
    PostQuantum,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Keys {
    File,
    CredentialStore,
}

#[derive(Clone, Copy)]
enum Job {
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
    fn progress(self) -> &'static str {
        match self {
            Self::Inspect => "",
            Self::Setup(..) => "Creating the identity…",
            Self::Start | Self::Reinstall => "Starting the daemon…",
            Self::Restart | Self::Adopt => "Restarting the daemon…",
            Self::Stop | Self::StopDaemon => "Stopping the daemon…",
        }
    }

    /// Whether the daemon reads its settings again when the job succeeds.
    fn starts(self) -> bool {
        matches!(
            self,
            Self::Setup(..) | Self::Start | Self::Restart | Self::Adopt | Self::Reinstall
        )
    }
}

/// A failed job: what did not happen, and the command's reason.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Failure {
    title: String,
    detail: String,
}

impl Failure {
    fn new(title: &str, reason: &str) -> Self {
        Self {
            title: title.to_owned(),
            detail: sentences(reason),
        }
    }
}

/// A message of the command as sentences: without the prefixes it carries
/// in a terminal, each clause capitalized and closed.
fn sentences(message: &str) -> String {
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

struct Outcome {
    job: Job,
    /// What the job did, or why it failed.
    result: Result<&'static str, Failure>,
    service: Option<Service>,
    /// The command after the job, which may have installed it.
    tool: PathBuf,
}

/// The daemon window.
pub(crate) struct DaemonPane {
    paths: Paths,
    /// The launcher's own state directory.
    home: PathBuf,
    /// The `airc` command, when one was found.
    tool: Option<PathBuf>,
    tab: Tab,
    peer_address: String,
    adding_peer: bool,
    peers: peers::Inventory,
    remote: Option<crate::SshProfile>,
    sheet: Option<Sheet>,
    discovery: connections::Discovery,
    service: Option<Service>,
    /// Settings that the service's launch options replace.
    overrides: Overrides,
    /// `daemon.yaml` as last read or written.
    saved: Network,
    network: Network,
    /// Settings were saved while the daemon ran and it has not started
    /// since.
    restart_pending: bool,
    suite: Suite,
    keys: Keys,
    busy: Option<&'static str>,
    error: Option<Failure>,
    notice: Option<String>,
    send: Sender<Outcome>,
    outcomes: Receiver<Outcome>,
}

impl DaemonPane {
    pub fn new(
        ctx: &Context,
        paths: &Paths,
        home: &Path,
        remote: Option<&crate::SshProfile>,
    ) -> Self {
        let (send, outcomes) = mpsc::channel();
        let loaded = if remote.is_some() {
            Ok(Daemon::default())
        } else {
            Daemon::load(paths)
        };
        let (saved, error) = match loaded {
            Ok(daemon) => (Network::of(&daemon), None),
            Err(error) => (
                Network::of(&Daemon::default()),
                Some(Failure::new(
                    "The settings could not be read",
                    &error.to_string(),
                )),
            ),
        };
        let mut pane = Self {
            paths: paths.clone(),
            home: home.to_owned(),
            tool: remote.is_none().then(tool).flatten(),
            tab: Tab::Status,
            peer_address: String::new(),
            adding_peer: false,
            peers: peers::Inventory::default(),
            remote: remote.cloned(),
            sheet: None,
            discovery: connections::Discovery::new(ctx),
            service: None,
            overrides: Overrides::default(),
            network: saved.clone(),
            saved,
            restart_pending: false,
            suite: Suite::Classic,
            keys: Keys::File,
            busy: None,
            error,
            notice: None,
            send,
            outcomes,
        };
        pane.submit(ctx, Job::Inspect);
        pane
    }

    fn submit(&mut self, ctx: &Context, job: Job) {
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
    fn collect(&mut self) -> bool {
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

    pub fn connection_error(&mut self, reason: &str) {
        self.error = Some(Failure::new("Could not switch daemons", reason));
    }

    /// Whether local daemons are still being listed.
    #[cfg(test)]
    pub(crate) fn listing(&self) -> bool {
        self.discovery.listing()
    }

    /// Opens directly to the peer inventory for a compatibility notice.
    pub fn show_peers(&mut self) {
        self.tab = Tab::Peers;
        self.adding_peer = false;
    }

    /// The action of `leave`, or none while unsaved settings are asked
    /// about first.
    fn leave(&mut self, leave: Leave) -> Option<PaneAction> {
        if self.remote.is_none() && self.network != self.saved {
            self.tab = Tab::Network;
            self.sheet = Some(Sheet::Unsaved(leave));
            None
        } else {
            leave.action()
        }
    }

    pub fn show(
        &mut self,
        ctx: &Context,
        status: Option<&api::Status>,
        online: bool,
        choices: Choices<'_>,
    ) -> Option<PaneAction> {
        let mut action = self.collect().then_some(PaneAction::Reconnect);
        let status = status.filter(|_| online);
        if status.is_some() {
            self.peers.refresh(ctx, &choices.endpoint);
        } else {
            self.peers = peers::Inventory::default();
        }
        let busy = self.busy.is_some();
        let size = (ctx.content_rect().size() - egui::Vec2::splat(2.0 * WINDOW_MARGIN))
            .min(egui::vec2(WIDTH, HEIGHT))
            .max(egui::Vec2::splat(1.0));
        let id = Id::unique("daemon-window");
        let modal = Modal::new(id)
            .area(Modal::default_area(id).default_size(size))
            .frame(
                Frame::popup(&ctx.global_style())
                    .inner_margin(Margin::same(0))
                    .corner_radius(14),
            );
        let mut leave = None;
        let result = modal.show(ctx, |ui| {
            // Size the content before allocating any scroll area. The previous tab's
            // measured height may still be in the Area state during a tab switch.
            ui.set_min_size(size);
            ui.set_max_size(size);
            ui.spacing_mut().item_spacing.y = 0.0;
            if let Some(chosen) = self.header(ui, status, &choices) {
                leave = Some(Leave::Act(chosen));
            }
            self.tabs(ui);
            let body = (ui.available_height() - FOOTER).max(1.0);
            let width = ui.available_width();
            ui.allocate_ui_with_layout(
                egui::vec2(width, body),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_height(body);
                    Frame::new()
                        .inner_margin(Margin::symmetric(20, 14))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ScrollArea::vertical()
                                .id_salt(("daemon-body", self.tab, self.adding_peer))
                                .max_height(ui.available_height())
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 10.0;
                                    if let Some(section) = self.body(ui, status, &choices) {
                                        action = Some(section);
                                    }
                                });
                        });
                },
            );
            if let Some(footer) = self.footer(ui, status, &choices) {
                match footer {
                    Leave::Act(next) => action = Some(next),
                    Leave::Close => leave = Some(Leave::Close),
                }
            }
        });
        if let Some(sheet) = self.sheets(ctx, status, &choices) {
            leave = Some(sheet);
        }
        let close = !busy
            && self.sheet.is_none()
            && result.is_top_modal
            && !result.any_popup_open
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if close || result.backdrop_response.clicked() && !busy && self.sheet.is_none() {
            leave = Some(Leave::Close);
        }
        if let Some(leave) = leave {
            action = self.leave(leave).or(action);
        }
        action
    }

    /// The daemon menu and the state of the daemon. Returns the daemon
    /// chosen in the menu.
    fn header(
        &mut self,
        ui: &mut Ui,
        status: Option<&api::Status>,
        choices: &Choices<'_>,
    ) -> Option<PaneAction> {
        Frame::new()
            .fill(theme::TOOLBAR)
            .corner_radius(egui::CornerRadius {
                nw: 14,
                ne: 14,
                sw: 0,
                se: 0,
            })
            .inner_margin(Margin {
                left: 18,
                right: 18,
                top: 12,
                bottom: 8,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let chosen = self.picker(ui, status, choices);
                    ui.add_space(6.0);
                    let state = self.state_line(status, choices);
                    ui.add(egui::Label::new(RichText::new(state).color(MUTED)).truncate());
                    chosen
                })
                .inner
            })
            .inner
    }

    /// The state of the daemon in a few words.
    fn state_line(&self, status: Option<&api::Status>, choices: &Choices<'_>) -> String {
        let presence = Presence::of(status.is_some(), self.remote.is_some(), choices.connecting);
        let Some(status) = status else {
            return if presence == Presence::Stopped && !self.paths.keys().is_file() {
                "No identity yet".to_owned()
            } else {
                presence.word().to_owned()
            };
        };
        if self.restart_required(Some(status)) {
            return "Running · restart required".to_owned();
        }
        format!("Running · {}", self.peer_count(status))
    }

    /// How many peers are connected, of how many saved when that is known.
    fn peer_count(&self, status: &api::Status) -> String {
        match self.peers.saved() {
            Some(saved) => format!(
                "{} of {saved} {} connected",
                status.connected,
                if saved == 1 { "peer" } else { "peers" }
            ),
            None => format!(
                "{} {} connected",
                status.connected,
                if status.connected == 1 {
                    "peer"
                } else {
                    "peers"
                }
            ),
        }
    }

    fn tabs(&mut self, ui: &mut Ui) {
        Frame::new()
            .fill(theme::TOOLBAR)
            .inner_margin(Margin {
                left: 18,
                right: 18,
                top: 2,
                bottom: 12,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let before = self.tab;
                logicraft_ui::segments_sized(
                    ui,
                    TABS,
                    &mut self.tab,
                    &[
                        (Tab::Status, "Status", ""),
                        (Tab::Peers, "Peers", ""),
                        (Tab::Network, "Network", ""),
                    ],
                );
                if self.tab != before {
                    self.adding_peer = false;
                    if self.busy.is_none() {
                        self.notice = None;
                        self.error = None;
                    }
                }
            });
        let rect = ui.min_rect();
        ui.painter().hline(
            rect.x_range(),
            ui.cursor().top(),
            egui::Stroke::new(1.0_f32, BORDER),
        );
    }

    fn body(
        &mut self,
        ui: &mut Ui,
        status: Option<&api::Status>,
        choices: &Choices<'_>,
    ) -> Option<PaneAction> {
        if let Some(error) = &self.error {
            failure(ui, error);
        } else if let Some(notice) = self.busy.or(self.notice.as_deref()) {
            ui.label(RichText::new(notice).color(ACCENT));
        }
        match self.tab {
            Tab::Status => self.status(ui, status),
            Tab::Peers => self.peer_connections(ui, status, choices),
            Tab::Network => {
                self.network(ui, status);
                None
            }
        }
    }

    /// The bar of buttons under the section.
    fn footer(
        &mut self,
        ui: &mut Ui,
        status: Option<&api::Status>,
        choices: &Choices<'_>,
    ) -> Option<Leave> {
        let rect = ui.available_rect_before_wrap();
        ui.painter().hline(
            rect.x_range(),
            rect.top(),
            egui::Stroke::new(1.0_f32, BORDER),
        );
        Frame::new()
            .inner_margin(Margin::symmetric(18, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| match self.tab {
                    Tab::Network => self.network_footer(ui, status),
                    Tab::Peers if self.adding_peer => {
                        self.pairing_footer(ui, status, choices).map(Leave::Act)
                    }
                    _ => done_button(ui, self.busy.is_some()).then_some(Leave::Close),
                })
                .inner
            })
            .inner
    }

    fn status(&mut self, ui: &mut Ui, status: Option<&api::Status>) -> Option<PaneAction> {
        let mut action = None;
        if let Some(remote) = self.remote.clone() {
            if status.is_none() {
                look::banner(ui, Tone::Error, |ui| {
                    ui.label(
                        RichText::new(format!("Can't reach {}.", literal(&remote.name, false)))
                            .family(theme::bold_family())
                            .color(TEXT),
                    );
                    ui.label(
                        RichText::new(format!(
                            "The daemon at {} does not answer over SSH. AiRC keeps the \
                             connection's settings; retry, or edit the connection.",
                            literal(&remote.host, false)
                        ))
                        .color(TEXT),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.button("Edit connection").clicked() {
                            self.sheet = Some(Sheet::Ssh(connections::SshSheet::edit(&remote)));
                        }
                        if ui.button("Retry").clicked() {
                            action = Some(PaneAction::ConnectSsh(remote.clone()));
                        }
                    });
                });
            }
        } else if status.is_none() && !self.paths.keys().is_file() {
            return self.setup(ui);
        } else {
            self.service_card(ui, status);
        }
        look::card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 7.0;
            if let Some(remote) = &self.remote {
                look::fact(ui, "SSH host", &remote.host, None);
            }
            let Some(status) = status else {
                look::fact(ui, "Peers", "Unknown while the daemon is stopped", None);
                if let Some(code) = self.service.as_ref().and_then(|service| service.last_exit) {
                    look::fact(ui, "Last exit status", &code.to_string(), None);
                }
                return;
            };
            match &status.release {
                Some(release) => look::fact(ui, "Daemon build", &release.version, None),
                None => {
                    look::fact(ui, "Daemon build", "Unreported", None);
                    look::fact_note(
                        ui,
                        "This daemon predates build reporting. Update it to see build and \
                         protocol.",
                    );
                }
            }
            look::fact(ui, "Peers", &self.peer_count(status), None);
            look::fact(ui, "Channels", &status.channels.to_string(), None);
            if status.relays.is_empty() {
                look::fact(ui, "Relays", "None", None);
            } else {
                let relays = status.relays.join(", ");
                look::fact(ui, "Relays", &relays, Some(&relays));
            }
            look::fact(ui, "API version", &status.api_version.to_string(), None);
            if !status.version_notices.is_empty() && ui.link("View peer updates").clicked() {
                self.show_peers();
            }
        });
        look::card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 7.0;
            if let Some(status) = status {
                look::fact(
                    ui,
                    "Identity",
                    theme::short(&status.identity),
                    Some(&status.identity),
                );
                look::fact(
                    ui,
                    "Daemon ID",
                    theme::short(&status.endpoint),
                    Some(&status.endpoint),
                );
            }
            if self.remote.is_none() {
                let folder = self.paths.dir.display().to_string();
                look::fact(ui, "State folder", &folder, Some(&folder));
                if let Some(log) = self
                    .service
                    .as_ref()
                    .and_then(|service| service.log.as_ref())
                {
                    let log = log.display().to_string();
                    look::fact(ui, "Log", &log, Some(&log));
                }
                if let Some(tool) = &self.tool {
                    let tool = tool.display().to_string();
                    look::fact(ui, "Command", &tool, Some(&tool));
                }
            }
        });
        action
    }

    /// The state of a local daemon and its service, with the actions that
    /// change it.
    fn service_card(&mut self, ui: &mut Ui, status: Option<&api::Status>) {
        let managed = self.service.as_ref().is_some_and(|service| service.running);
        let registered = self
            .service
            .as_ref()
            .is_some_and(|service| service.registered);
        let stale = self.service.as_ref().is_some_and(Service::stale);
        let (health, title) = if status.is_some() {
            (Health::Good, "Running")
        } else {
            (Health::Off, "Stopped")
        };
        let process = status.map(|status| format!(" · process {}", status.pid));
        let detail = if self.tool.is_none() {
            "The airc command was found neither beside this application nor on the search \
             path. It starts and stops the daemon."
                .to_owned()
        } else if !SERVICE {
            format!(
                "Started with 'airc daemon run'{}",
                process.as_deref().unwrap_or("")
            )
        } else if stale {
            "The service names a command that no longer exists. Start registers it again."
                .to_owned()
        } else if managed && registered {
            format!("Service · starts at login{}", process.unwrap_or_default())
        } else if managed {
            format!("Service until logout{}", process.unwrap_or_default())
        } else if let Some(process) = process {
            format!("Started outside the service; does not start at login{process}")
        } else if registered {
            "Service · starts at login".to_owned()
        } else {
            "No service. Start runs the daemon now and at each login.".to_owned()
        };
        let enabled = self.busy.is_none() && self.tool.is_some();
        let mut job = None;
        look::card(ui, |ui| {
            ui.horizontal(|ui| {
                look::dot(ui, health);
                ui.add_space(4.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(enabled, |ui| {
                        if status.is_some() {
                            if theme::danger(ui, "Stop…").clicked() {
                                self.sheet = Some(Sheet::Stop { at_login: false });
                            }
                            if SERVICE {
                                let restart = ui.button("Restart");
                                let restart = if managed {
                                    restart
                                } else {
                                    restart.on_hover_text(
                                        "Stops the daemon and starts it as a service, which \
                                         also starts it at each login. Options it was started \
                                         with are not kept.",
                                    )
                                };
                                if restart.clicked() {
                                    job = Some(if managed { Job::Restart } else { Job::Adopt });
                                }
                            }
                        } else if SERVICE && ui.add(theme::primary("Start")).clicked() {
                            job = Some(if stale { Job::Reinstall } else { Job::Start });
                        }
                    });
                    if self.busy.is_some() {
                        ui.spinner();
                    }
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        look::heading(ui, title);
                        ui.add(egui::Label::new(caption(detail)).wrap());
                    });
                });
            });
        });
        if let Some(job) = job {
            self.submit(ui.ctx(), job);
        }
    }

    fn setup(&mut self, ui: &mut Ui) -> Option<PaneAction> {
        look::card(ui, |ui| {
            look::heading(ui, "Set up this computer");
            ui.label(caption(format!(
                "No identity exists in {}. Creating one writes its keys there{}.",
                self.paths.dir.display(),
                if SERVICE {
                    " and starts the daemon, now and at each login"
                } else {
                    ""
                }
            )));
            ui.add_space(6.0);
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                logicraft_ui::Property::settings("Suite")
                    .hover(
                        "The signatures and encryption of the identity and of the channels it \
                         creates. Members of a channel share its suite.",
                    )
                    .segments(
                        ui,
                        &mut self.suite,
                        &[
                            (Suite::Classic, "Classic", ""),
                            (Suite::PostQuantum, "Post-quantum", ""),
                        ],
                    );
                logicraft_ui::Property::settings("Secret keys")
                    .hover("Where the secret keys are kept.")
                    .segments(
                        ui,
                        &mut self.keys,
                        &[
                            (Keys::File, "In the state directory", ""),
                            (
                                Keys::CredentialStore,
                                if cfg!(target_os = "macos") {
                                    "In the keychain"
                                } else {
                                    "In the credential store"
                                },
                                "",
                            ),
                        ],
                    );
            });
            if self.tool.is_none() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "The airc command was found neither beside this application nor on \
                         the search path.",
                    )
                    .color(WARNING),
                );
            }
            ui.add_space(10.0);
            let enabled = self.busy.is_none() && self.tool.is_some();
            let create = if SERVICE {
                "Create identity and start"
            } else {
                "Create identity"
            };
            if ui.add_enabled(enabled, theme::primary(create)).clicked() {
                self.submit(ui.ctx(), Job::Setup(self.suite, self.keys));
            }
        });
        None
    }

    /// The sheet over the window, if any. Returns what leaves the window.
    fn sheets(
        &mut self,
        ctx: &Context,
        status: Option<&api::Status>,
        choices: &Choices<'_>,
    ) -> Option<Leave> {
        let sheet = self.sheet.take()?;
        let (next, leave) = match sheet {
            Sheet::Stop { at_login } => self.stop_sheet(ctx, status, at_login),
            Sheet::Folder(path) => self.folder_sheet(ctx, path),
            Sheet::Ssh(form) => self.ssh_sheet(ctx, form, choices),
            Sheet::Unsaved(leave) => match self.unsaved(ctx, &leave, status) {
                None => (Some(Sheet::Unsaved(leave)), None),
                Some(None) => (None, None),
                Some(Some(PaneAction::Close)) => (None, Some(Leave::Close)),
                Some(Some(action)) => (None, Some(Leave::Act(action))),
            },
        };
        if self.sheet.is_none() {
            self.sheet = next;
        }
        leave
    }

    fn stop_sheet(
        &mut self,
        ctx: &Context,
        status: Option<&api::Status>,
        mut at_login: bool,
    ) -> (Option<Sheet>, Option<Leave>) {
        let managed = self.service.as_ref().is_some_and(|service| service.running);
        let registered = self
            .service
            .as_ref()
            .is_some_and(|service| service.registered);
        let name = self.name();
        let connected = status.map_or(0, |status| status.connected);
        let mut decided = None;
        let modal = sheet(ctx, "daemon-stop", |ui| {
            look::heading(ui, &format!("Stop {}?", literal(&name, false)));
            let peers = match connected {
                0 => "Peers see this daemon as Offline.".to_owned(),
                1 => "Sync with the 1 connected peer halts, and peers see this daemon as \
                      Offline."
                    .to_owned(),
                count => format!(
                    "Sync with the {count} connected peers halts, and peers see this daemon \
                     as Offline."
                ),
            };
            ui.label(
                RichText::new(format!(
                    "{peers} The app stays attached and shows it as Stopped."
                ))
                .color(TEXT),
            );
            if managed && registered {
                ui.checkbox(&mut at_login, "Also stop starting at login");
                ui.label(caption(if at_login {
                    "The service is removed. Start registers it again."
                } else {
                    "Without this, the service starts the daemon again at your next login."
                }));
            } else if !managed {
                ui.label(caption(
                    "The daemon was started outside the service and does not start at login.",
                ));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::danger(ui, "Stop daemon").clicked() {
                        decided = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        decided = Some(false);
                    }
                });
            });
        });
        match decided {
            Some(true) => {
                let job = if managed && at_login {
                    Job::Stop
                } else {
                    Job::StopDaemon
                };
                self.submit(ctx, job);
                (None, None)
            }
            Some(false) => (None, None),
            None if modal.should_close() => (None, None),
            None => (Some(Sheet::Stop { at_login }), None),
        }
    }

    /// The name of the daemon this window shows.
    fn name(&self) -> String {
        match &self.remote {
            Some(remote) => remote.name.clone(),
            None => local_name(&self.paths.dir, &self.home),
        }
    }
}

/// A sheet over the daemon window, with the frame of a popup.
fn sheet(ctx: &Context, id: &str, add: impl FnOnce(&mut Ui)) -> egui::ModalResponse<()> {
    let id = Id::unique(id);
    Modal::new(id)
        .frame(
            Frame::popup(&ctx.global_style())
                .inner_margin(Margin::same(20))
                .corner_radius(12),
        )
        .show(ctx, |ui| {
            ui.set_width(SHEET);
            ui.spacing_mut().item_spacing.y = 10.0;
            add(ui);
        })
}

/// The button that closes the window. True when it was clicked.
fn done_button(ui: &mut Ui, busy: bool) -> bool {
    crate::profile::done(ui, busy)
}

/// A failure in a tinted box: what did not happen, then the reason.
fn failure(ui: &mut Ui, failure: &Failure) {
    look::banner(ui, Tone::Error, |ui| {
        ui.label(
            RichText::new(&failure.title)
                .family(theme::bold_family())
                .color(ERROR),
        );
        ui.label(
            RichText::new(literal(&failure.detail, true))
                .small()
                .color(TEXT),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_of_the_command_reads_as_sentences() {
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
    fn a_definition_names_its_arguments_and_a_moved_one_is_stale() {
        let plist = "<dict><key>Label</key><string>airc.daemon.0</string>\
            <key>ProgramArguments</key><array><string>/Apps/a &amp; b/airc</string>\
            <string>--state-dir</string><string>/s</string><string>daemon</string>\
            <string>run</string><string>--no-relay</string></array>\
            <key>StandardErrorPath</key><string>/s/daemon.log</string></dict>";
        assert_eq!(
            arguments(plist),
            [
                "/Apps/a & b/airc",
                "--state-dir",
                "/s",
                "daemon",
                "run",
                "--no-relay"
            ]
        );
        assert!(arguments("<dict/>").is_empty());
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

    #[test]
    fn a_daemon_is_named_by_its_folder_and_the_launcher_s_is_the_default() {
        let home = Path::new("/Users/a/Library/Application Support/airc");
        assert_eq!(local_name(home, home), "Default");
        assert_eq!(local_name(Path::new("/srv/airc-test"), home), "airc-test");
        assert_eq!(Presence::of(false, true, false).word(), "Unreachable");
        assert_eq!(Presence::of(false, false, false).word(), "Stopped");
        assert_eq!(Presence::of(true, true, true), Presence::Connecting);
    }
}
