//! The daemon window: the running daemon, its login service, its network
//! settings, and the first setup of a state directory without an identity.
//!
//! The service and the setup are the `airc` command's own verbs, run as a
//! child process. An application bundle holds the command only to install
//! it: before a service is started the command is copied to a fixed place,
//! which the service then names wherever the application moves.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};

use airc_daemon::api;
use airc_daemon::settings::{self, Daemon};
use airc_daemon::state::Paths;
use airc_net::iroh::Relays;
use egui::{Context, Frame, Id, Margin, Modal, RichText, TextEdit, Ui};
use serde::Deserialize;

use crate::icons::Icon;
use crate::profile::{done, key_row, label};
use crate::theme::{self, ACCENT, BORDER, ERROR, MUTED, TEXT, WARNING, caption, literal};

const WIDTH: f32 = 470.0;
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
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Status,
    Network,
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
    pub fn new(ctx: &Context, paths: &Paths) -> Self {
        let (send, outcomes) = mpsc::channel();
        let (saved, error) = match Daemon::load(paths) {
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
            tool: tool(),
            tab: Tab::Status,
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

    pub fn show(
        &mut self,
        ctx: &Context,
        status: Option<&api::Status>,
        online: bool,
    ) -> Option<PaneAction> {
        let mut action = self.collect().then_some(PaneAction::Reconnect);
        let status = status.filter(|_| online);
        let busy = self.busy.is_some();
        let modal = Modal::new(Id::unique("daemon-window")).frame(
            Frame::popup(&ctx.global_style())
                .inner_margin(Margin::same(0))
                .corner_radius(14),
        );
        let result = modal.show(ctx, |ui| {
            ui.set_width(WIDTH.min(ctx.content_rect().width() - 48.0));
            ui.spacing_mut().item_spacing.y = 0.0;
            self.header(ui, status);
            self.tabs(ui);
            Frame::new()
                .inner_margin(Margin::symmetric(22, 16))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 7.0;
                    if let Some(error) = &self.error {
                        failure(ui, error);
                        ui.add_space(6.0);
                    } else if let Some(notice) = self.busy.or(self.notice.as_deref()) {
                        ui.label(RichText::new(notice).color(ACCENT));
                        ui.add_space(6.0);
                    }
                    let section = match self.tab {
                        Tab::Status => self.status(ui, status),
                        Tab::Network => self.network(ui, status.is_some()),
                    };
                    action = section.or(action.take());
                });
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

    fn header(&self, ui: &mut Ui, status: Option<&api::Status>) {
        // The header's own fill follows the window's round top corners.
        Frame::new()
            .fill(theme::TOOLBAR)
            .corner_radius(egui::CornerRadius {
                nw: 14,
                ne: 14,
                sw: 0,
                se: 0,
            })
            .inner_margin(Margin {
                left: 22,
                right: 22,
                top: 16,
                bottom: 12,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Daemon")
                            .family(theme::bold_family())
                            .size(17.0)
                            .color(TEXT),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        match status {
                            Some(status) => {
                                ui.label(
                                    RichText::new(format!("Connected · process {}", status.pid))
                                        .color(ACCENT),
                                );
                            }
                            None => {
                                ui.label(RichText::new("Offline").color(WARNING));
                            }
                        }
                    });
                });
            });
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
                logicraft_ui::segments_sized(
                    ui,
                    TABS,
                    &mut self.tab,
                    &[(Tab::Status, "Status", ""), (Tab::Network, "Network", "")],
                );
                if self.tab != before && self.busy.is_none() {
                    self.notice = None;
                    self.error = None;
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
        if status.is_none() && !self.paths.keys().is_file() {
            return self.setup(ui);
        }
        if let Some(status) = status {
            fact(ui, "Peers connected", &status.connected.to_string());
            fact(ui, "Channels", &status.channels.to_string());
            let relays = if status.relays.is_empty() {
                "None".to_owned()
            } else {
                status.relays.join(", ")
            };
            fact(ui, "Relays", &relays);
            fact(ui, "API version", &status.api_version.to_string());
            for notice in &status.version_notices {
                let layer = match notice.layer {
                    api::VersionLayer::Sync => "Sync",
                    api::VersionLayer::Envelope => "Envelope",
                };
                fact(
                    ui,
                    layer,
                    &format!(
                        "Version {} from {}. Seen {} times.",
                        notice.version,
                        theme::short(&notice.peer),
                        notice.count
                    ),
                );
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
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 5.0;
            logicraft_ui::Property::settings("Relays")
                .hover("Relays carry traffic to peers that no direct path reaches.")
                .segments(
                    ui,
                    &mut self.network.relays,
                    &[
                        (RelayChoice::Public, "Public", ""),
                        (RelayChoice::None, "None", ""),
                        (RelayChoice::Custom, "Custom", ""),
                    ],
                );
            if self.network.relays == RelayChoice::Custom {
                ui.add(
                    TextEdit::multiline(&mut self.network.custom)
                        .hint_text("https://relay.example, one URL a line")
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                );
            }
            logicraft_ui::Property::settings("Direct paths")
                .hover("When off, all traffic passes through relays.")
                .toggle(ui, &mut self.network.direct);
            logicraft_ui::Property::settings("Local discovery")
                .hover("Advertises this endpoint's addresses on the local network.")
                .toggle(ui, &mut self.network.discover_lan);
            logicraft_ui::Property::settings("Share peers")
                .hover(
                    "Gives the addresses of saved peers to any endpoint that connects and \
                     asks.",
                )
                .toggle(ui, &mut self.network.share_known_peers);
        });
        ui.add_space(6.0);
        label(ui, "DNS discovery zone");
        ui.add(
            TextEdit::singleline(&mut self.network.dns_discovery)
                .hint_text("None")
                .desired_width(f32::INFINITY),
        );
        ui.add_space(6.0);
        ui.label(caption(format!(
            "Written to {}. The daemon reads it when it starts. An option given when the \
             daemon or its service was started takes precedence.",
            self.paths.settings().display()
        )));
        let mut action = None;
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let changed = self.network != self.saved;
            let managed = self.service.as_ref().is_some_and(|service| service.running);
            if ui
                .add_enabled(changed && self.busy.is_none(), egui::Button::new("Save"))
                .clicked()
            {
                let daemon = self.network.daemon();
                let saved = daemon.check().map_err(str::to_owned).and_then(|()| {
                    settings::save(&self.paths.settings(), &daemon)
                        .map_err(|error| error.to_string())
                });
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

/// File name of the command.
const NAME: &str = if cfg!(windows) { "airc.exe" } else { "airc" };

/// The command an application bundle holds beside this executable.
fn bundled() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let in_bundle = dir.ends_with("Contents/MacOS");
    let command = dir.join(NAME);
    (in_bundle && command.is_file()).then_some(command)
}

/// Where the bundled command is installed: `~/.local/bin/airc`.
fn installed() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty())?;
    Some(PathBuf::from(home).join(".local/bin").join(NAME))
}

/// The `airc` command: in a bundle the installed one while it equals the
/// bundled one; else the one beside this executable, the installed one, and
/// the first on the search path and in the
/// places installers use, which a login session's path may lack.
fn tool() -> Option<PathBuf> {
    // Tests run no command.
    if cfg!(test) {
        return None;
    }
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join(NAME)));
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let known = [
        home.as_ref().map(|home| home.join(".cargo/bin")),
        Some(PathBuf::from("/opt/homebrew/bin")),
        Some(PathBuf::from("/usr/local/bin")),
    ];
    let path = std::env::var_os("PATH").unwrap_or_default();
    // In a bundle the installed command counts while it is the bundle's
    // own: another one is replaced at the next start.
    let first =
        bundled().and_then(|bundled| installed().filter(|installed| same(&bundled, installed)));
    first
        .into_iter()
        .chain(beside)
        .chain(installed())
        .chain(
            std::env::split_paths(&path)
                .chain(known.into_iter().flatten())
                .map(|dir| dir.join(NAME)),
        )
        .find(|candidate| candidate.is_file())
}

/// Whether two files hold the same bytes.
fn same(a: &Path, b: &Path) -> bool {
    let length = |path: &Path| path.metadata().map(|data| data.len()).ok();
    length(a).is_some() && length(a) == length(b) && std::fs::read(a).ok() == std::fs::read(b).ok()
}

/// Copies `from` to `to` unless `to` already holds the same bytes. The copy
/// replaces `to` in one rename and carries no extended attribute, so that a
/// download's quarantine does not follow it.
fn install(from: &Path, to: &Path) -> std::io::Result<()> {
    if same(from, to) {
        return Ok(());
    }
    let bytes = std::fs::read(from)?;
    let dir = to.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(dir)?;
    let partial = dir.join(format!(".{NAME}.{}", std::process::id()));
    let written = std::fs::write(&partial, bytes)
        .and_then(|()| executable(&partial))
        .and_then(|()| std::fs::rename(&partial, to));
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written
}

#[cfg(unix)]
fn executable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn executable(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

/// The command `job` runs. A job that starts the daemon first installs the
/// bundled command, when this executable is in a bundle, and runs the
/// installed one. On failure: the command as it was, and why.
fn prepare(tool: PathBuf, job: Job) -> Result<PathBuf, (PathBuf, String)> {
    let starts = matches!(
        job,
        Job::Setup(..) | Job::Start | Job::Restart | Job::Adopt | Job::Reinstall
    );
    let (Some(from), Some(to)) = (bundled().filter(|_| starts), installed()) else {
        return Ok(tool);
    };
    match install(&from, &to) {
        Ok(()) => Ok(to),
        Err(error) => Err((
            tool,
            format!("airc could not be installed at {}: {error}", to.display()),
        )),
    }
}

/// The state directory to name to the command: none when it is the one the
/// command chooses by itself.
fn explicit(paths: &Paths) -> Option<PathBuf> {
    let default = Paths::resolve(None).ok().map(|paths| paths.dir);
    (default.as_deref() != Some(paths.dir.as_path())).then(|| paths.dir.clone())
}

fn perform(tool: &Path, state: Option<&Path>, job: Job) -> Result<&'static str, Failure> {
    let run = |title: &str, args: &[&str]| {
        invoke(tool, state, args)
            .map(|_| ())
            .map_err(|reason| Failure::new(title, &reason))
    };
    const START: &str = "The daemon did not start";
    const STOP: &str = "The daemon was not stopped";
    // Asked before a running daemon is stopped: whether this command can
    // start one for the state directory as it is.
    let check = |title: &str| run(title, &["daemon", "check"]);
    const KEPT: &str = "The daemon was left running: this airc cannot start it again";
    match job {
        Job::Inspect => Ok(""),
        Job::Setup(suite, keys) => {
            let mut args = vec!["init", "--suite"];
            args.push(match suite {
                Suite::Classic => "classic",
                Suite::PostQuantum => "post-quantum",
            });
            if keys == Keys::CredentialStore {
                args.push("--credential-store");
            }
            run("The identity was not created", &args)?;
            if SERVICE {
                run(
                    "The identity was created, and the daemon did not start",
                    &["service", "start"],
                )?;
                Ok("The identity was created and the daemon runs.")
            } else {
                Ok("The identity was created. Start the daemon with 'airc daemon run'.")
            }
        }
        Job::Start => {
            check(START)?;
            run(START, &["service", "start"]).map(|()| "The daemon runs.")
        }
        Job::Reinstall => {
            check(START)?;
            run(START, &["service", "stop"])?;
            run(START, &["service", "start"]).map(|()| "The daemon runs.")
        }
        Job::Restart => {
            check(KEPT)?;
            run("The daemon was not restarted", &["service", "restart"])
                .map(|()| "The daemon was restarted.")
        }
        Job::Adopt => {
            check(KEPT)?;
            run(STOP, &["daemon", "stop"])?;
            // The stopped daemon may hold its socket for a moment longer.
            let start = || {
                run(
                    "The daemon was stopped and did not start again",
                    &["service", "start"],
                )
            };
            let mut started = start();
            for _ in 0..20 {
                if started.is_ok() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(250));
                started = start();
            }
            started.map(|()| "The daemon was restarted and now runs as a service.")
        }
        Job::Stop => run(STOP, &["service", "stop"]).map(|()| "The daemon was stopped."),
        Job::StopDaemon => run(STOP, &["daemon", "stop"]).map(|()| "The daemon was stopped."),
    }
}

/// Runs the command and returns its JSON result, or its error message.
fn invoke(tool: &Path, state: Option<&Path>, args: &[&str]) -> Result<serde_json::Value, String> {
    let mut command = Command::new(tool);
    command.args(["--json", "--no-input"]);
    if let Some(dir) = state {
        command.arg("--state-dir").arg(dir);
    }
    let output = command
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("{} could not be run: {error}", tool.display()))?;
    answer(&output.stdout).unwrap_or_else(|| {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(stderr.lines().last().map_or_else(
            || format!("airc ended with {}", output.status),
            str::to_owned,
        ))
    })
}

/// The result or the error message of the command's JSON answer.
fn answer(stdout: &[u8]) -> Option<Result<serde_json::Value, String>> {
    let mut answer: serde_json::Value = serde_json::from_slice(stdout).ok()?;
    Some(if answer["ok"] == true {
        Ok(answer["result"].take())
    } else {
        Err(answer["error"]["message"].as_str()?.to_owned())
    })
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
    fn answers_give_the_result_or_the_message() {
        let ok = br#"{"ok":true,"result":{"registered":true,"running":false,"loaded":true,"pid":null,"last_exit":78,"plist":"/a b/x.plist","log":"/l","label":"airc.daemon.0"}}"#;
        let service: Service = serde_json::from_value(answer(ok).unwrap().unwrap()).unwrap();
        assert_eq!(
            service,
            Service {
                registered: true,
                running: false,
                last_exit: Some(78),
                plist: Some("/a b/x.plist".into()),
                log: Some("/l".into()),
            }
        );
        let failed = br#"{"error":{"code":"keys_locked","message":"the keys are protected","retryable":false},"ok":false}"#;
        assert_eq!(
            answer(failed).unwrap().unwrap_err(),
            "the keys are protected"
        );
        assert!(answer(b"panicked").is_none());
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

    #[test]
    fn installing_copies_the_command_and_leaves_an_equal_one_alone() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("bundle-airc");
        let to = dir.path().join("home/.local/bin/airc");
        std::fs::write(&from, b"first").unwrap();
        install(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"first");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(to.metadata().unwrap().permissions().mode() & 0o777, 0o755);
        }
        let before = to.metadata().unwrap().modified().unwrap();
        install(&from, &to).unwrap();
        assert_eq!(to.metadata().unwrap().modified().unwrap(), before);
        std::fs::write(&from, b"second").unwrap();
        install(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"second");
        // Nothing but the command is left in its directory.
        assert_eq!(std::fs::read_dir(to.parent().unwrap()).unwrap().count(), 1);
        assert!(install(&dir.path().join("absent"), &to).is_err());
    }
}
