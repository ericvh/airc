//! The daemon window: the running daemon, its login service, its network
//! settings, and the first setup of a state directory without an identity.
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
use airc_net::iroh::Relays;
use egui::{Context, Frame, Id, Margin, Modal, RichText, ScrollArea, TextEdit, Ui};
use serde::Deserialize;

use crate::icons::Icon;
use crate::profile::{done, key_row, label};
use crate::theme::{self, ACCENT, BORDER, ERROR, MUTED, TEXT, WARNING, caption, literal};

mod command;
mod connections;
mod peers;

pub(crate) use connections::Choices;

use command::{explicit, invoke, perform, prepare, tool};

const WIDTH: f32 = 700.0;
const HEIGHT: f32 = 560.0;
const WINDOW_MARGIN: f32 = 18.0;
const TABS: f32 = 30.0;
/// Width of the names in the list of facts.
const NAMES: f32 = 118.0;

/// Whether the daemon can be run as a service of the login session.
const SERVICE: bool = cfg!(target_os = "macos");

/// What the window asks of the application.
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Tab {
    Status,
    Peers,
    Network,
    LocalDaemons,
    Ssh,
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
    /// Whether the definition names a program that no longer exists, as
    /// after the application was moved.
    fn stale(&self) -> bool {
        self.plist
            .as_deref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| program(&text))
            .is_some_and(|program| !program.is_file())
    }
}

/// The program a launchd definition runs: the first of its arguments.
fn program(plist: &str) -> Option<PathBuf> {
    let arguments = plist.split_once("<key>ProgramArguments</key>")?.1;
    let first = arguments
        .split_once("<string>")?
        .1
        .split_once("</string>")?
        .0;
    Some(PathBuf::from(
        first
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&"),
    ))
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
    Stop,
    /// Stop a daemon that runs outside the service.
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
    /// What the job did, or why it failed.
    result: Result<&'static str, Failure>,
    service: Option<Service>,
    /// The command after the job, which may have installed it.
    tool: PathBuf,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RelayChoice {
    Public,
    None,
    Custom,
}

/// `daemon.yaml` as the window edits it.
#[derive(Clone, PartialEq, Eq)]
struct Network {
    relays: RelayChoice,
    /// Relay URLs, one a line.
    custom: String,
    direct: bool,
    share_known_peers: bool,
    discover_lan: bool,
    dns_discovery: String,
}

impl Network {
    fn of(daemon: &Daemon) -> Self {
        let (relays, custom) = match &daemon.relays {
            Relays::Public => (RelayChoice::Public, String::new()),
            Relays::Disabled => (RelayChoice::None, String::new()),
            Relays::Custom(urls) => (RelayChoice::Custom, urls.join("\n")),
        };
        Self {
            relays,
            custom,
            direct: daemon.direct,
            share_known_peers: daemon.share_known_peers,
            discover_lan: daemon.discover_lan,
            dns_discovery: daemon.dns_discovery.clone().unwrap_or_default(),
        }
    }

    fn daemon(&self) -> Daemon {
        let zone = self.dns_discovery.trim();
        Daemon {
            version: Daemon::VERSION,
            relays: match self.relays {
                RelayChoice::Public => Relays::Public,
                RelayChoice::None => Relays::Disabled,
                RelayChoice::Custom => Relays::Custom(
                    self.custom
                        .lines()
                        .map(str::trim)
                        .filter(|line| !line.is_empty())
                        .map(str::to_owned)
                        .collect(),
                ),
            },
            direct: self.direct,
            share_known_peers: self.share_known_peers,
            discover_lan: self.discover_lan,
            dns_discovery: (!zone.is_empty()).then(|| zone.to_owned()),
        }
    }
}

/// The daemon window.
pub(crate) struct DaemonPane {
    paths: Paths,
    /// The `airc` command, when one was found.
    tool: Option<PathBuf>,
    tab: Tab,
    directory: String,
    peer_address: String,
    pairing_peer: bool,
    peers: peers::Inventory,
    remote: Option<String>,
    ssh_form: Option<crate::SshProfile>,
    discovery: connections::Discovery,
    service: Option<Service>,
    /// `daemon.yaml` as last read or written.
    saved: Network,
    network: Network,
    suite: Suite,
    keys: Keys,
    busy: Option<&'static str>,
    error: Option<Failure>,
    notice: Option<String>,
    send: Sender<Outcome>,
    outcomes: Receiver<Outcome>,
}

impl DaemonPane {
    pub fn new(ctx: &Context, paths: &Paths, remote: Option<&str>) -> Self {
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
            tool: remote.is_none().then(tool).flatten(),
            tab: Tab::Status,
            directory: String::new(),
            peer_address: String::new(),
            pairing_peer: false,
            peers: peers::Inventory::default(),
            remote: remote.map(str::to_owned),
            ssh_form: None,
            discovery: connections::Discovery::new(ctx),
            service: None,
            network: saved.clone(),
            saved,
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
            self.service = outcome.service;
            self.tool = Some(outcome.tool);
            match outcome.result {
                Ok("") => {}
                Ok(notice) => {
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

    /// Opens directly to the peer inventory for a compatibility notice.
    pub fn show_peers(&mut self) {
        self.tab = Tab::Peers;
        self.pairing_peer = false;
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
        let result = modal.show(ctx, |ui| {
            // Size the content before allocating any scroll area. The previous tab's
            // measured height may still be in the Area state during a tab switch.
            ui.set_min_size(size);
            ui.set_max_size(size);
            ui.spacing_mut().item_spacing.y = 0.0;
            let close = self.header(ui, status);
            self.tabs(ui);
            Frame::new()
                .inner_margin(Margin::symmetric(20, 14))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    let section = self.body(ui, status, &choices);
                    action = section.or(action.take());
                });
            if close {
                action = Some(PaneAction::Close);
            }
        });
        let close = !busy
            && result.is_top_modal
            && !result.any_popup_open
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if close || result.backdrop_response.clicked() && !busy {
            action = Some(PaneAction::Close);
        }
        action
    }

    fn body(
        &mut self,
        ui: &mut Ui,
        status: Option<&api::Status>,
        choices: &Choices<'_>,
    ) -> Option<PaneAction> {
        if matches!(self.tab, Tab::Peers | Tab::LocalDaemons | Tab::Ssh) {
            self.current_daemon(ui, status);
        }
        if let Some(error) = &self.error {
            failure(ui, error);
        } else if let Some(notice) = self.busy.or(self.notice.as_deref()) {
            ui.label(RichText::new(notice).color(ACCENT));
        }
        match self.tab {
            Tab::Status | Tab::Network => {
                ScrollArea::vertical()
                    .id_salt(("daemon-settings", self.tab))
                    .max_height(ui.available_height())
                    .auto_shrink([false, true])
                    .show(ui, |ui| match self.tab {
                        Tab::Network => self.network(ui, status.is_some()),
                        _ => self.status(ui, status),
                    })
                    .inner
            }
            Tab::Peers => self.peer_connections(ui, status, choices),
            Tab::LocalDaemons | Tab::Ssh => self.daemon_targets(ui, choices),
        }
    }

    fn header(&self, ui: &mut Ui, status: Option<&api::Status>) -> bool {
        Frame::new()
            .fill(theme::TOOLBAR)
            .corner_radius(egui::CornerRadius {
                nw: 14,
                ne: 14,
                sw: 0,
                se: 0,
            })
            .inner_margin(Margin {
                left: 20,
                right: 12,
                top: 11,
                bottom: 6,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Daemon")
                            .family(theme::bold_family())
                            .size(18.0)
                            .color(TEXT),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close = ui
                            .add_enabled_ui(self.busy.is_none(), |ui| {
                                Icon::Close
                                    .button(
                                        ui,
                                        Id::unique("close-daemon"),
                                        "Close daemon",
                                        true,
                                        false,
                                    )
                                    .clicked()
                            })
                            .inner;
                        let (label, color) = if status.is_some() {
                            ("Connected", ACCENT)
                        } else {
                            ("Offline", WARNING)
                        };
                        ui.label(RichText::new(label).small().color(color));
                        close
                    })
                    .inner
                })
                .inner
            })
            .inner
    }

    fn tabs(&mut self, ui: &mut Ui) {
        Frame::new()
            .fill(theme::TOOLBAR)
            .inner_margin(Margin {
                left: 22,
                right: 22,
                top: 2,
                bottom: 12,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let before = self.tab;
                let mut tabs = vec![(Tab::Status, "Status", ""), (Tab::Peers, "Peers", "")];
                if self.remote.is_none() {
                    tabs.push((Tab::Network, "Network", ""));
                }
                tabs.push((Tab::LocalDaemons, "Local daemons", ""));
                if cfg!(unix) {
                    tabs.push((Tab::Ssh, "SSH", ""));
                }
                logicraft_ui::segments_sized(ui, TABS, &mut self.tab, &tabs);
                if self.tab != before {
                    self.pairing_peer = false;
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

    fn status(&mut self, ui: &mut Ui, status: Option<&api::Status>) -> Option<PaneAction> {
        if let Some(status) = status {
            let build = status.release.as_ref().map_or_else(
                || "Unreported".into(),
                |release| literal(&release.version, false),
            );
            fact(ui, "Daemon build", &build);
        }
        if let Some(remote) = &self.remote {
            fact(ui, "SSH connection", &literal(remote, false));
            if let Some(status) = status {
                fact(ui, "Identity", theme::short(&status.identity));
                fact(ui, "Process", &status.pid.to_string());
                fact(ui, "Peers connected", &status.connected.to_string());
                fact(ui, "Channels", &status.channels.to_string());
            } else {
                ui.label(caption("Open SSH to reconnect to this daemon."));
            }
            return None;
        }
        if status.is_none() && !self.paths.keys().is_file() {
            return self.setup(ui);
        }
        if let Some(status) = status {
            fact(ui, "Process", &status.pid.to_string());
            fact(ui, "Peers connected", &status.connected.to_string());
            fact(ui, "Channels", &status.channels.to_string());
            let relays = if status.relays.is_empty() {
                "None".to_owned()
            } else {
                status.relays.join(", ")
            };
            fact(ui, "Relays", &relays);
            fact(ui, "API version", &status.api_version.to_string());
            if !status.version_notices.is_empty() && ui.link("View peer updates").clicked() {
                self.show_peers();
            }
        } else {
            ui.label(caption(
                "No daemon answers for this state directory. Nothing is sent or received \
                 until one runs.",
            ));
            if let Some(code) = self.service.as_ref().and_then(|service| service.last_exit) {
                fact(ui, "Last exit status", &code.to_string());
            }
        }
        path(ui, "State directory", &self.paths.dir);
        if let Some(log) = self
            .service
            .as_ref()
            .and_then(|service| service.log.as_ref())
        {
            path(ui, "Log", log);
        }
        if let Some(tool) = &self.tool {
            path(ui, "Command", tool);
        }
        if let Some(status) = status {
            ui.add_space(8.0);
            key_row(
                ui,
                "Endpoint",
                &status.endpoint,
                "The key of this daemon's network endpoint.",
            );
        }
        ui.add_space(10.0);
        label(ui, "Service");
        let managed = self.service.as_ref().is_some_and(|service| service.running);
        let registered = self
            .service
            .as_ref()
            .is_some_and(|service| service.registered);
        let stale = self.service.as_ref().is_some_and(Service::stale);
        ui.label(caption(if self.tool.is_none() {
            "The airc command was found neither beside this application nor on the search \
             path. It starts and stops the daemon."
        } else if !SERVICE {
            "On this system the daemon is started with 'airc daemon run'."
        } else if stale {
            "The service names a command that no longer exists. Starting registers it again."
        } else if managed && registered {
            "The daemon runs as a service and starts at each login."
        } else if managed {
            "The daemon runs as a service until logout."
        } else if status.is_some() {
            "The daemon was started outside the service. It does not start at login."
        } else if registered {
            "The service is registered and the daemon is stopped."
        } else {
            "No service is registered. Starting one runs the daemon now and at each login."
        }));
        let mut action = None;
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let enabled = self.busy.is_none() && self.tool.is_some();
            let mut job = None;
            ui.add_enabled_ui(enabled, |ui| {
                if SERVICE && managed {
                    if theme::caution(ui, "Restart").clicked() {
                        job = Some(Job::Restart);
                    }
                    if stop(ui) {
                        job = Some(Job::Stop);
                    }
                } else if status.is_some() {
                    if SERVICE && restart_as_service(ui) {
                        job = Some(Job::Adopt);
                    }
                    if stop(ui) {
                        job = Some(Job::StopDaemon);
                    }
                } else if SERVICE && ui.button("Start").clicked() {
                    job = Some(if stale { Job::Reinstall } else { Job::Start });
                }
            });
            if status.is_none() && ui.button("Retry connection").clicked() {
                action = Some(PaneAction::Reconnect);
            }
            if let Some(job) = job {
                self.submit(ui.ctx(), job);
            }
            if done(ui, self.busy.is_some()) {
                action = Some(PaneAction::Close);
            }
        });
        action
    }

    fn setup(&mut self, ui: &mut Ui) -> Option<PaneAction> {
        label(ui, "Set up this computer");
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
                    "The airc command was found neither beside this application nor on the \
                     search path.",
                )
                .color(WARNING),
            );
        }
        let mut action = None;
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let enabled = self.busy.is_none() && self.tool.is_some();
            let create = if SERVICE {
                "Create identity and start"
            } else {
                "Create identity"
            };
            if ui.add_enabled(enabled, egui::Button::new(create)).clicked() {
                self.submit(ui.ctx(), Job::Setup(self.suite, self.keys));
            }
            if done(ui, self.busy.is_some()) {
                action = Some(PaneAction::Close);
            }
        });
        action
    }

    fn network(&mut self, ui: &mut Ui, online: bool) -> Option<PaneAction> {
        self.relay_policy(ui);
        ui.separator();
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 22.0;
            ui.columns(2, |columns| {
                self.traffic_paths(&mut columns[0]);
                self.peer_discovery(&mut columns[1]);
            });
        });
        ui.separator();
        ui.label(caption(
            "Changes apply on restart. Launch options take precedence.",
        ))
        .on_hover_text(self.paths.settings().display().to_string());
        let mut action = None;
        ui.horizontal(|ui| {
            let changed = self.network != self.saved;
            let managed = self.service.as_ref().is_some_and(|service| service.running);
            if ui
                .add_enabled(
                    changed && self.busy.is_none(),
                    theme::primary("Save changes"),
                )
                .clicked()
            {
                let daemon = self.network.daemon();
                let saved = daemon.save(&self.paths).map_err(|error| error.to_string());
                match saved {
                    Ok(()) => {
                        self.saved = self.network.clone();
                        self.error = None;
                        self.notice =
                            Some("Saved. The daemon reads it at its next start.".to_owned());
                    }
                    Err(error) => {
                        self.notice = None;
                        self.error = Some(Failure::new("The settings were not saved", &error));
                    }
                }
            }
            if ui
                .add_enabled(changed && self.busy.is_none(), egui::Button::new("Revert"))
                .clicked()
            {
                self.network = self.saved.clone();
            }
            let restart = ui
                .add_enabled_ui(
                    SERVICE && self.busy.is_none() && self.tool.is_some() && (managed || online),
                    |ui| {
                        if managed {
                            theme::caution(ui, "Restart daemon").clicked()
                        } else {
                            restart_as_service(ui)
                        }
                    },
                )
                .inner;
            if restart {
                self.submit(ui.ctx(), if managed { Job::Restart } else { Job::Adopt });
            }
            if done(ui, self.busy.is_some()) {
                action = Some(PaneAction::Close);
            }
        });
        action
    }

    fn traffic_paths(&mut self, ui: &mut Ui) {
        label(ui, "Traffic paths");
        ui.label(caption("Relays"))
            .on_hover_text("Relays carry traffic to peers that no direct path reaches.");
        logicraft_ui::segments_sized(
            ui,
            TABS,
            &mut self.network.relays,
            &[
                (RelayChoice::Public, "Public", ""),
                (RelayChoice::None, "None", ""),
                (RelayChoice::Custom, "Custom", ""),
            ],
        );
        if self.network.relays == RelayChoice::Custom {
            let relays = ui.label(caption("Relay URLs"));
            ScrollArea::vertical()
                .id_salt("custom-relay-urls")
                .max_height(72.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add(
                        TextEdit::multiline(&mut self.network.custom)
                            .hint_text("One https:// URL per line")
                            .desired_rows(2)
                            .desired_width(f32::INFINITY),
                    )
                    .labelled_by(relays.id);
                });
        }
        ui.checkbox(&mut self.network.direct, "Use direct paths")
            .on_hover_text("When off, all traffic passes through relays.");
    }

    fn peer_discovery(&mut self, ui: &mut Ui) {
        label(ui, "Peer discovery");
        ui.checkbox(&mut self.network.discover_lan, "Discover peers on LAN")
            .on_hover_text("Advertises this endpoint's addresses on the local network.");
        ui.checkbox(
            &mut self.network.share_known_peers,
            "Share saved peer addresses",
        )
        .on_hover_text("Any endpoint that connects can ask for these addresses.");
        let dns = ui.label(caption("DNS discovery zone"));
        ui.add(
            TextEdit::singleline(&mut self.network.dns_discovery)
                .hint_text("No DNS zone")
                .desired_width(f32::INFINITY),
        )
        .labelled_by(dns.id);
    }
}

/// The button that stops the daemon, in the colour of a destructive action.
/// True when it was clicked.
fn stop(ui: &mut Ui) -> bool {
    theme::danger(ui, "Stop").clicked()
}

/// The button that restarts a daemon started outside the service. True
/// when it was clicked.
fn restart_as_service(ui: &mut Ui) -> bool {
    theme::caution(ui, "Restart daemon")
        .on_hover_text(
            "Stops the daemon and starts it as a service, which also starts it at each \
             login. Options it was started with are not kept.",
        )
        .clicked()
}

/// A failure in a tinted box: what did not happen, then the reason.
fn failure(ui: &mut Ui, failure: &Failure) {
    Frame::new()
        .fill(egui::Color32::from_rgb(52, 32, 36))
        .stroke(egui::Stroke::new(
            1.0_f32,
            egui::Color32::from_rgb(110, 68, 75),
        ))
        .corner_radius(8)
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 3.0;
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

/// One named value of the list of facts.
fn fact(ui: &mut Ui, name: &str, value: &str) {
    ui.horizontal(|ui| {
        let height = ui.text_style_height(&egui::TextStyle::Body);
        ui.allocate_ui_with_layout(
            egui::vec2(NAMES, height),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(NAMES);
                ui.label(RichText::new(name).color(MUTED));
            },
        );
        ui.add(egui::Label::new(RichText::new(literal(value, false)).color(TEXT)).truncate())
            .on_hover_text(literal(value, false));
    });
}

/// A named path, with a button that copies all of it.
fn path(ui: &mut Ui, name: &str, value: &Path) {
    let value = value.display().to_string();
    ui.horizontal(|ui| {
        let height = ui.text_style_height(&egui::TextStyle::Body);
        ui.allocate_ui_with_layout(
            egui::vec2(NAMES, height),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(NAMES);
                ui.label(RichText::new(name).color(MUTED));
            },
        );
        // The button takes its place first; the path is cut to what is left.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let action = format!("Copy the {}", name.to_lowercase());
            let id = ui.make_persistent_id(("copy-path", name));
            if Icon::Copy.button(ui, id, &action, true, false).clicked() {
                ui.ctx().copy_text(value.clone());
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(
                    egui::Label::new(RichText::new(literal(&value, false)).color(TEXT)).truncate(),
                )
                .on_hover_text(literal(&value, false));
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_survive_the_form() {
        for daemon in [
            Daemon::default(),
            Daemon {
                relays: Relays::Disabled,
                discover_lan: true,
                ..Daemon::default()
            },
            Daemon {
                relays: Relays::Custom(vec!["https://relay.example".into(), "https://b".into()]),
                direct: false,
                share_known_peers: true,
                dns_discovery: Some("discovery.example.org".into()),
                ..Daemon::default()
            },
        ] {
            assert_eq!(Network::of(&daemon).daemon(), daemon);
        }
        let mut form = Network::of(&Daemon::default());
        form.relays = RelayChoice::Custom;
        form.custom = "  https://a \n\n https://b\n".into();
        form.dns_discovery = "  ".into();
        let daemon = form.daemon();
        assert_eq!(
            daemon.relays,
            Relays::Custom(vec!["https://a".into(), "https://b".into()])
        );
        assert_eq!(daemon.dns_discovery, None);
        form.custom.clear();
        assert!(form.daemon().check().is_err());
    }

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
    fn a_definition_names_its_program_and_a_moved_one_is_stale() {
        let plist = "<dict><key>Label</key><string>airc.daemon.0</string>\
            <key>ProgramArguments</key><array><string>/Apps/a &amp; b/airc</string>\
            <string>--state-dir</string></array></dict>";
        assert_eq!(program(plist), Some(PathBuf::from("/Apps/a & b/airc")));
        assert_eq!(program("<dict/>"), None);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("service.plist");
        std::fs::write(&path, plist).unwrap();
        let service = Service {
            plist: Some(path),
            ..Service::default()
        };
        assert!(service.stale());
        assert!(!Service::default().stale());
    }
}
