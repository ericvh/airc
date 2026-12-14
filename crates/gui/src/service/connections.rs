//! The Other daemons pane: local daemons, recent state folders, and named
//! SSH connections; and the sheets that open a state folder and add an SSH
//! connection.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use airc_api::api;
use airc_api::discovery::{self, LocalDaemon};
use egui::{Context, Id, RichText, TextEdit, Ui};

use crate::RemoteDaemon;
use crate::icons::Icon;
use crate::picker::Pending;
use crate::theme::{self, ERROR, MUTED, TEXT, caption, literal};
use airc_api::ssh::Found;

use super::{DaemonPane, Leave, PaneAction, Sheet};
use crate::daemon_label::{SSH, THIS_COMPUTER, local_name};
use crate::settings_window::rows::{entry, group, rule, title};
use crate::widgets::{self, Health, Tone};

pub(crate) struct Choices<'a> {
    pub target: airc_api::connection::Target,
    /// The launcher's own state directory.
    pub home: &'a Path,
    pub alternatives: &'a [PathBuf],
    pub ssh: &'a [RemoteDaemon],
    pub pending_write: bool,
    pub connecting: bool,
}

#[derive(Default)]
pub(super) struct Discovery {
    started: bool,
    waiting: Option<Receiver<Result<Vec<LocalDaemon>, std::io::Error>>>,
    running: Vec<LocalDaemon>,
}

impl DaemonPane {
    fn refresh_discovery(&mut self, ctx: &Context) {
        if self.discovery.waiting.is_none() {
            self.discovery.started = true;
            let (send, receive) = mpsc::channel();
            let ctx = ctx.clone();
            #[cfg(not(test))]
            let list = discovery::running;
            #[cfg(test)]
            let list = {
                // The fixture keeps sibling daemon states under a common root.
                let registry = self.paths.dir.parent().unwrap().join(discovery::DIRECTORY);
                move || discovery::running_in(&registry)
            };
            std::thread::spawn(move || {
                let _ = send.send(list());
                ctx.request_repaint();
            });
            self.discovery.waiting = Some(receive);
        }
    }
}

impl Discovery {
    pub(super) fn collect(&mut self) -> Option<std::io::Error> {
        let waiting = self.waiting.as_ref()?;
        match waiting.try_recv() {
            Ok(found) => {
                self.waiting = None;
                match found {
                    Ok(running) => {
                        self.running = running;
                        None
                    }
                    Err(error) => Some(error),
                }
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.waiting = None;
                None
            }
        }
    }

    #[cfg(test)]
    pub(super) fn listing(&self) -> bool {
        self.waiting.is_some()
    }

    fn running(&self, directory: &Path) -> Option<&LocalDaemon> {
        self.running
            .iter()
            .find(|daemon| daemon.directory == directory)
    }
}

/// The form of [`Sheet::Folder`]: the path as typed, and the folder chooser
/// while it is open.
#[derive(Default)]
pub(super) struct FolderSheet {
    path: String,
    choosing: Option<Pending>,
}

/// What reaching an SSH host found.
enum Probe {
    /// The daemon at this socket answered with this identity.
    Identified {
        socket: String,
        identity: String,
    },
    /// Several daemons run on the host: the person chooses one.
    Choose(Vec<Found>),
    Failed(String),
}

/// The two steps of adding an SSH connection.
pub(super) struct SshSheet {
    profile: RemoteDaemon,
    /// The identity found at the target, once it was reached.
    found: Option<String>,
    /// The daemons found on the host, when there are several.
    choices: Vec<Found>,
    probing: Option<Receiver<Probe>>,
    error: Option<String>,
}

impl SshSheet {
    fn new() -> Self {
        Self {
            profile: RemoteDaemon::default(),
            found: None,
            choices: Vec::new(),
            probing: None,
            error: None,
        }
    }

    /// The first step, filled in with a saved connection.
    pub(super) fn edit(profile: &RemoteDaemon) -> Self {
        Self {
            profile: RemoteDaemon {
                identity: String::new(),
                ..profile.clone()
            },
            ..Self::new()
        }
    }

    /// Reaches the host: the daemon at the socket given, or else the one
    /// running there.
    fn probe(&mut self, ctx: &Context) {
        let checked = if self.profile.socket.trim().is_empty() {
            self.profile.clone().host()
        } else {
            self.profile.clone().target()
        };
        let profile = match checked {
            Ok(profile) => profile,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        self.choices.clear();
        self.error = None;
        let (send, receive) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = send.send(probe(profile));
            ctx.request_repaint();
        });
        self.probing = Some(receive);
    }

    fn collect(&mut self) {
        let Some(probing) = &self.probing else {
            return;
        };
        let result = match probing.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Probe::Failed("The SSH check ended early.".into()),
        };
        self.probing = None;
        match result {
            Probe::Identified { socket, identity } => {
                self.profile.socket = socket;
                self.found = Some(identity);
            }
            Probe::Choose(choices) => self.choices = choices,
            Probe::Failed(error) => self.error = Some(error),
        }
    }
}

/// Reaches the daemon of a profile and reads its identity. Without a
/// socket, the host's running daemons are listed first: one is used, and
/// several are offered.
fn probe(profile: RemoteDaemon) -> Probe {
    probe_with(profile, airc_api::ssh::discover, airc_api::ssh::identify)
}

fn probe_with(
    mut profile: RemoteDaemon,
    discover: impl FnOnce(&RemoteDaemon) -> Result<Vec<Found>, String>,
    identify: impl FnOnce(&RemoteDaemon) -> Result<String, String>,
) -> Probe {
    if profile.socket.is_empty() {
        let mut found = match discover(&profile) {
            Ok(found) => found,
            Err(error) => return Probe::Failed(error),
        };
        match found.len() {
            0 => {
                return Probe::Failed(format!(
                    "No AiRC daemon was found for this user on {}. Start one there, or enter \
                     its socket under Advanced.",
                    profile.host
                ));
            }
            1 => profile.socket = found.remove(0).socket,
            _ => return Probe::Choose(found),
        }
    }
    match identify(&profile) {
        Ok(identity) => Probe::Identified {
            socket: profile.socket,
            identity,
        },
        Err(error) => Probe::Failed(error),
    }
}

impl DaemonPane {
    /// Whether Other daemons has requested its first registry scan.
    #[cfg(test)]
    pub(crate) fn discovery_started(&self) -> bool {
        self.discovery.started
    }

    /// The Other daemons pane: the local daemons, the recent state folders,
    /// and the saved SSH connections. Returns the daemon chosen.
    pub(super) fn daemons(
        &mut self,
        ui: &mut Ui,
        status: Option<&api::Status>,
        choices: &Choices<'_>,
    ) -> Option<PaneAction> {
        // Only this list needs the local registry. Keep the result, including
        // an empty list or a failure, until the user asks for a refresh.
        if !self.discovery.started {
            self.refresh_discovery(ui.ctx());
        }
        let free = !choices.pending_write && !choices.connecting && self.busy.is_none();
        ui.label(caption(if choices.connecting {
            "Connecting over SSH…"
        } else {
            "The window acts as the identity of the daemon it is attached to. Choose a \
             daemon to attach to it."
        }));
        ui.add_enabled_ui(free, |ui| self.daemon_lists(ui, status, choices))
            .inner
    }

    fn daemon_lists(
        &mut self,
        ui: &mut Ui,
        status: Option<&api::Status>,
        choices: &Choices<'_>,
    ) -> Option<PaneAction> {
        let mut chosen = None;
        // Above the lists, which grow with the daemons found.
        ui.horizontal(|ui| {
            if Icon::Folder.menu_item(ui, "Open state folder…").clicked() {
                self.sheet = Some(Sheet::Folder(FolderSheet::default()));
            }
            if cfg!(unix)
                && Icon::Terminal
                    .menu_item(ui, "Add SSH connection…")
                    .clicked()
            {
                self.sheet = Some(Sheet::Ssh(SshSheet::new()));
            }
            if ui
                .add_enabled_ui(self.discovery.waiting.is_none(), |ui| {
                    Icon::Refresh.menu_item(ui, "Refresh list")
                })
                .inner
                .clicked()
            {
                self.refresh_discovery(ui.ctx());
            }
        });
        title(ui, THIS_COMPUTER);
        // Running daemons first, in the order of recent use, then recent
        // state folders whose daemon does not answer.
        let mut local: Vec<PathBuf> = Vec::new();
        let mut running: Vec<_> = self.discovery.running.iter().collect();
        running.sort_by_key(|daemon| {
            choices
                .alternatives
                .iter()
                .position(|path| *path == daemon.directory)
                .unwrap_or(usize::MAX)
        });
        local.extend(running.iter().map(|daemon| daemon.directory.clone()));
        local.extend(choices.alternatives.iter().cloned());
        let mut seen = Vec::new();
        let mut rows = Vec::new();
        for directory in local {
            if seen.contains(&directory) || self.remote.is_none() && directory == self.paths.dir {
                continue;
            }
            let name = local_name(&directory, choices.home);
            let (health, detail) = match self.discovery.running(&directory) {
                Some(daemon) => (
                    Health::Good,
                    format!("Running · {}", theme::short(&daemon.identity)),
                ),
                None if self.discovery.waiting.is_some() => {
                    (Health::Waiting, "Checking…".to_owned())
                }
                None => (Health::Off, "Not running".to_owned()),
            };
            seen.push(directory.clone());
            rows.push((directory, health, name, detail));
        }
        // Many daemons scroll in their card; the SSH connections stay in view.
        let most = ((ui.ctx().content_rect().height() - 300.0) / 2.0).clamp(80.0, 240.0);
        group(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("local-daemons")
                .max_height(most)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let mut first = true;
                    if self.remote.is_none() {
                        first = false;
                        let (health, detail) = if status.is_some() {
                            (Health::Good, "Running · attached")
                        } else {
                            (Health::Off, "Stopped · attached")
                        };
                        entry(
                            ui,
                            Some(health),
                            &literal(&self.name(), false),
                            detail,
                            None,
                            attached,
                        );
                    }
                    for (directory, health, name, detail) in &rows {
                        if !std::mem::take(&mut first) {
                            rule(ui);
                        }
                        let id = Id::unique(("attach-daemon", directory));
                        let (row, ()) = entry(
                            ui,
                            Some(*health),
                            &literal(name, false),
                            &literal(detail, false),
                            Some(id),
                            |_| {},
                        );
                        if row.is_some_and(|row| row.clicked()) {
                            chosen = Some(PaneAction::Switch(directory.clone()));
                        }
                    }
                    if first && self.discovery.waiting.is_none() {
                        ui.label(caption("No other daemon or state folder is known."));
                    }
                });
        });
        if self.discovery.waiting.is_some() {
            ui.label(caption("Checking local daemons…"));
        }
        if cfg!(unix) {
            title(ui, SSH);
            group(ui, |ui| {
                if choices.ssh.is_empty() {
                    ui.label(caption("No saved SSH connections."));
                }
                for (index, profile) in choices.ssh.iter().enumerate() {
                    if index > 0 {
                        rule(ui);
                    }
                    let current = self
                        .remote
                        .as_ref()
                        .is_some_and(|remote| remote.name == profile.name);
                    let (health, state) = match (current, status.is_some()) {
                        (true, true) => (Health::Good, "attached"),
                        (true, false) => (Health::Failed, "unreachable"),
                        (false, _) => (Health::Off, "not connected"),
                    };
                    let detail = format!("{} · {state}", literal(&profile.host, false));
                    let id = Id::unique(("attach-ssh", &profile.name));
                    let (row, ()) = entry(
                        ui,
                        Some(health),
                        &literal(&profile.name, false),
                        &detail,
                        Some(id),
                        |ui| {
                            if current {
                                attached(ui);
                            }
                        },
                    );
                    if row.is_some_and(|row| row.clicked()) && (!current || status.is_none()) {
                        chosen = Some(PaneAction::ConnectSsh(profile.clone()));
                    }
                }
            });
        }
        chosen
    }

    pub(super) fn folder_sheet(
        &mut self,
        ctx: &Context,
        mut form: FolderSheet,
    ) -> (Option<Sheet>, Option<Leave>) {
        if let Some(choice) = form.choosing.as_ref().and_then(Pending::poll) {
            form.choosing = None;
            if let Some(folder) = choice {
                form.path = folder.display().to_string();
            }
        }
        let FolderSheet { mut path, choosing } = form;
        let mut choose = false;
        let mut decided = None;
        let modal = widgets::sheet(ctx, "daemon-open-folder", super::SHEET, |ui| {
            widgets::heading(ui, "Open a state folder");
            ui.label(
                RichText::new("Attach the app to the daemon whose state lives in this folder.")
                    .color(TEXT),
            );
            let label = ui.label(caption("State folder"));
            let enter = ui
                .horizontal(|ui| {
                    let field = ui
                        .add(
                            TextEdit::singleline(&mut path)
                                .id(Id::unique("daemon-state-directory"))
                                .font(egui::TextStyle::Monospace)
                                .desired_width((ui.available_width() - 90.0).max(72.0))
                                .hint_text("Path to an AiRC state directory"),
                        )
                        .labelled_by(label.id);
                    if cfg!(feature = "native") {
                        choose = ui
                            .add_enabled(choosing.is_none(), egui::Button::new("Choose…"))
                            .clicked();
                    }
                    field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter))
                })
                .inner;
            let chosen = expand(path.trim());
            let found = !path.trim().is_empty() && airc_state::Paths::at(&chosen).keys().is_file();
            if !path.trim().is_empty() {
                if found {
                    let name = local_name(&chosen, &self.home);
                    let text = if self.discovery.running(&chosen).is_some() {
                        format!("Found {name}, running.")
                    } else if self.discovery.waiting.is_some() {
                        format!("Found {name}, checking whether it is running…")
                    } else {
                        format!("Found {name}, stopped. Start it from Status after you attach.")
                    };
                    widgets::banner(ui, Tone::Info, |ui| {
                        ui.label(RichText::new(literal(&text, false)).color(TEXT));
                    });
                } else {
                    ui.label(RichText::new("This folder holds no AiRC identity.").color(ERROR));
                }
            }
            let cancel = widgets::sheet_buttons(ui, "Cancel", |ui| {
                let attach = ui.add_enabled(found, theme::primary("Attach"));
                if attach.clicked() || found && enter {
                    decided = Some(Some(chosen.clone()));
                }
            });
            if cancel {
                decided = Some(None);
            }
        });
        match super::settle(decided, &modal) {
            Some(Some(directory)) => (
                None,
                Some(Leave::Act(Box::new(PaneAction::Switch(directory)))),
            ),
            Some(None) => (None, None),
            None => {
                let choosing = choosing.or_else(|| choose.then(|| Pending::folder(ctx)).flatten());
                (Some(Sheet::Folder(FolderSheet { path, choosing })), None)
            }
        }
    }

    pub(super) fn ssh_sheet(
        &mut self,
        ctx: &Context,
        mut form: SshSheet,
        choices: &Choices<'_>,
    ) -> (Option<Sheet>, Option<Leave>) {
        form.collect();
        let mut close = false;
        let mut connect = None;
        let modal = widgets::sheet(ctx, "daemon-ssh", super::SHEET, |ui| {
            match form.found.clone() {
                None => {
                    ui.label(caption("Step 1 of 2"));
                    widgets::heading(ui, "Add SSH connection");
                    let probing = form.probing.is_some();
                    ui.add_enabled_ui(!probing, |ui| {
                        field(ui, "Name", &mut form.profile.name, None, false);
                        field(
                            ui,
                            "SSH host alias or user@host",
                            &mut form.profile.host,
                            Some("Uses your SSH config, its trusted host keys, and your agent."),
                            true,
                        );
                    });
                    egui::CollapsingHeader::new(RichText::new("Advanced").small().color(MUTED))
                        .id_salt("ssh-advanced")
                        .default_open(!form.profile.socket.is_empty())
                        .show(ui, |ui| {
                            ui.add_enabled_ui(!probing, |ui| {
                                field(
                                    ui,
                                    "Remote daemon socket",
                                    &mut form.profile.socket,
                                    Some(
                                        "Leave empty to use the daemon AiRC finds on the host. \
                                     Otherwise the absolute path of daemon.sock in the \
                                     remote state folder.",
                                    ),
                                    true,
                                );
                            });
                        });
                    if !form.choices.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "{} daemons run for this user on {}. Choose one.",
                                form.choices.len(),
                                literal(&form.profile.host, false)
                            ))
                            .color(TEXT),
                        );
                        let mut chosen = None;
                        egui::ScrollArea::vertical()
                            .id_salt("ssh-choices")
                            .max_height(160.0)
                            .show(ui, |ui| {
                                for (index, found) in form.choices.iter().enumerate() {
                                    let (health, detail) = match &found.identity {
                                        Some(identity) => (
                                            Health::Good,
                                            format!("Running · {}", theme::short(identity)),
                                        ),
                                        None => (Health::Off, "Default state folder".to_owned()),
                                    };
                                    let id = Id::unique(("ssh-choice", index));
                                    let (row, ()) = entry(
                                        ui,
                                        Some(health),
                                        &literal(&found.socket, false),
                                        &detail,
                                        Some(id),
                                        |_| {},
                                    );
                                    if row.is_some_and(|row| row.clicked()) {
                                        chosen = Some(index);
                                    }
                                }
                            });
                        if let Some(index) = chosen {
                            form.profile.socket.clone_from(&form.choices[index].socket);
                            form.probe(ui.ctx());
                        }
                    }
                    if let Some(error) = &form.error {
                        ui.label(RichText::new(literal(error, true)).color(ERROR));
                    }
                    close |= widgets::sheet_buttons(ui, "Cancel", |ui| {
                        if ui
                            .add_enabled(!probing, theme::primary("Continue"))
                            .clicked()
                        {
                            form.probe(ui.ctx());
                        }
                        if probing {
                            ui.spinner();
                            ui.label(caption(format!(
                                "Reaching {}…",
                                literal(&form.profile.host, false)
                            )));
                        }
                    });
                }
                Some(identity) => {
                    ui.label(caption("Step 2 of 2"));
                    widgets::heading(
                        ui,
                        &format!(
                            "Confirm {}'s identity",
                            literal(form.profile.name.trim(), false)
                        ),
                    );
                    ui.label(
                        RichText::new(format!(
                            "AiRC reached {} and found this daemon. Compare its identity with \
                         Identity on that daemon's Status before you connect.",
                            literal(form.profile.host.trim(), false)
                        ))
                        .color(TEXT),
                    );
                    widgets::card(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new(grouped(&literal(&identity, false)))
                                    .monospace()
                                    .size(14.0)
                                    .color(TEXT),
                            );
                        });
                    });
                    ui.label(caption(format!(
                        "Socket {}",
                        literal(&form.profile.socket, false)
                    )));
                    ui.label(caption(
                        "AiRC saves this identity and refuses to connect if the daemon at this \
                     address ever has another one.",
                    ));
                    let busy = choices.pending_write || choices.connecting;
                    ui.horizontal(|ui| {
                        if ui.button("Back").clicked() {
                            form.found = None;
                        }
                        close |= widgets::end_buttons(ui, "Cancel", |ui| {
                            if ui
                                .add_enabled(!busy, theme::primary("Connect over SSH"))
                                .clicked()
                            {
                                connect = Some(RemoteDaemon {
                                    identity: identity.clone(),
                                    ..form.profile.clone()
                                });
                            }
                        });
                    });
                }
            }
        });
        if let Some(profile) = connect {
            return (
                None,
                Some(Leave::Act(Box::new(PaneAction::ConnectSsh(profile)))),
            );
        }
        if close || modal.should_close() && form.probing.is_none() {
            return (None, None);
        }
        (Some(Sheet::Ssh(form)), None)
    }
}

/// The mark of the daemon the application is attached to.
fn attached(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
    Icon::Check.paint(ui.painter(), rect.center(), 14.0, theme::accent());
}

pub(super) fn field(ui: &mut Ui, title: &str, value: &mut String, hint: Option<&str>, mono: bool) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        let label = ui.label(RichText::new(title).small().color(MUTED));
        let mut edit = TextEdit::singleline(value).desired_width(f32::INFINITY);
        if mono {
            edit = edit.font(egui::TextStyle::Monospace);
        }
        ui.add(edit).labelled_by(label.id);
        if let Some(hint) = hint {
            ui.label(caption(hint));
        }
    });
}

/// A path as typed, with a leading `~` for the home folder.
fn expand(path: &str) -> PathBuf {
    let path = Path::new(path);
    path.strip_prefix("~")
        .ok()
        .and_then(|suffix| std::env::home_dir().map(|home| home.join(suffix)))
        .unwrap_or_else(|| path.to_owned())
}

/// A key in groups of four characters, so that two can be compared aloud.
fn grouped(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    chars
        .chunks(4)
        .map(|chunk| chunk.iter().collect::<String>())
        .collect::<Vec<_>>()
        .chunks(8)
        .map(|line| line.join(" "))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_daemon_found_is_used_and_several_are_offered() {
        let profile = RemoteDaemon {
            name: "build".into(),
            host: "build-01".into(),
            ..RemoteDaemon::default()
        };
        let at = |socket: &str| Found {
            socket: socket.into(),
            identity: None,
        };
        let identify = |profile: &RemoteDaemon| Ok(format!("identity at {}", profile.socket));
        assert!(matches!(
            probe_with(profile.clone(), |_| Ok(vec![at("/a.sock")]), identify),
            Probe::Identified { socket, identity }
                if socket == "/a.sock" && identity == "identity at /a.sock"
        ));
        assert!(matches!(
            probe_with(profile.clone(), |_| Ok(vec![at("/a.sock"), at("/b.sock")]), identify),
            Probe::Choose(found) if found.len() == 2
        ));
        assert!(matches!(
            probe_with(profile.clone(), |_| Ok(Vec::new()), identify),
            Probe::Failed(reason) if reason.starts_with("No AiRC daemon was found")
        ));
        // A socket given is reached without looking for others.
        let given = RemoteDaemon {
            socket: "/given.sock".into(),
            ..profile
        };
        assert!(matches!(
            probe_with(given, |_| panic!("no discovery"), identify),
            Probe::Identified { socket, .. } if socket == "/given.sock"
        ));
    }

    #[test]
    fn a_key_is_shown_in_groups_of_four() {
        assert_eq!(grouped("4f2a9c1e77bd"), "4f2a 9c1e 77bd");
        assert_eq!(
            grouped(&"a".repeat(36)),
            format!("{}\naaaa", ["aaaa"; 8].join(" "))
        );
        assert_eq!(expand("/srv/airc"), PathBuf::from("/srv/airc"));
    }
}
