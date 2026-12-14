//! The connection panes of the settings window: the state and login
//! service of the daemon the application is attached to, its peers, its
//! network settings, the other daemons it can attach to, and the first
//! setup of a state directory without an identity.
//!
//! The service and the setup are the `airc` command's own verbs, run as a
//! child process. An application bundle holds the command only to install
//! it: before a service is started the command is copied to a fixed place,
//! which the service then names wherever the application moves.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use airc_api::api;
use airc_state::Paths;
use airc_state::settings::{Daemon, SettingsFile};
use egui::{Context, RichText, Ui};

use crate::theme::accent;
use crate::widgets;

mod backup;
mod command;
mod connections;
mod inventory;
mod job;
mod mailbox;
mod network;
mod peers;
mod status;

pub(crate) use connections::Choices;

use command::tool;
pub(crate) use command::{answer, install_at_launch, update_command};
pub(crate) use inventory::Inventory;
use job::{Failure, Job, Keys, Outcome, Service, Suite};
use network::{Network, Overrides};

/// Width of a sheet over the window.
const SHEET: f32 = 440.0;

/// Whether the daemon can be run as a service of the login session.
const SERVICE: bool = cfg!(target_os = "macos");

/// What a connection pane asks of the application.
#[derive(Clone)]
pub(crate) enum PaneAction {
    Close,
    /// Ask the daemon for the workspace again now.
    Reconnect,
    /// Attach the workspace to another local daemon.
    Switch(PathBuf),
    /// Establish an SSH connection before replacing the current workspace.
    ConnectSsh(crate::RemoteDaemon),
    /// Save a direct peer address through the selected daemon's local API.
    AddDirectPeer(String),
    /// Add a saved peer's address again, so that the daemon tries it anew.
    RetryPeer(String),
    /// Disable a mailbox endpoint in one group channel.
    RevokeMailbox(api::MailboxRegistration),
    EditMailbox(api::MailboxRegistration),
    WithdrawMailbox(api::MailboxRegistration),
    RetryMailbox(api::MailboxRegistration),
}

/// An action that leaves the daemon's settings: closing the window or
/// attaching to another daemon. Unsaved settings are kept or dropped first.
#[derive(Clone)]
enum Leave {
    Close,
    Act(Box<PaneAction>),
}

impl Leave {
    fn action(&self) -> Option<PaneAction> {
        Some(match self {
            Self::Close => PaneAction::Close,
            Self::Act(action) => action.as_ref().clone(),
        })
    }
}

/// A connection pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Section {
    /// The daemon's state, its service, and its facts.
    Daemon,
    /// The peers it keeps.
    Peers,
    /// The mailboxes registered in its channels.
    Mailboxes,
    /// Its routing and discovery.
    Network,
    /// The other daemons the application can attach to.
    Daemons,
}

/// A sheet over the window.
enum Sheet {
    /// Confirm stopping the daemon. The flag also stops the service from
    /// starting it at login.
    Stop {
        at_login: bool,
    },
    /// Attach to the daemon of a state directory.
    Folder(connections::FolderSheet),
    Ssh(connections::SshSheet),
    Mailbox(mailbox::MailboxSheet),
    /// Keep or drop unsaved settings before leaving.
    Unsaved(Leave),
}

/// The outcome of a sheet after a frame: the decision `decided` holds, a
/// cancel when the sheet was dismissed without one, or `None` while it stays
/// open.
fn settle<D>(decided: Option<Option<D>>, modal: &egui::ModalResponse<()>) -> Option<Option<D>> {
    decided.or_else(|| modal.should_close().then_some(None))
}

/// The state of the connection panes.
pub(crate) struct DaemonPane {
    paths: Paths,
    /// The launcher's own state directory.
    home: PathBuf,
    /// The `airc` command, when one was found.
    tool: Option<PathBuf>,
    section: Section,
    peer_address: String,
    adding_peer: bool,
    peers: Inventory<Vec<api::Peer>>,
    mailboxes: Inventory<Vec<api::MailboxRegistration>>,
    remote: Option<crate::RemoteDaemon>,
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
    backup: Option<backup::Backup>,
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
        remote: Option<&crate::RemoteDaemon>,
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
            section: Section::Daemon,
            peer_address: String::new(),
            adding_peer: false,
            peers: Inventory::default(),
            mailboxes: Inventory::default(),
            remote: remote.cloned(),
            sheet: None,
            discovery: connections::Discovery::default(),
            service: None,
            overrides: Overrides::default(),
            network: saved.clone(),
            saved,
            restart_pending: false,
            suite: Suite::Classic,
            keys: Keys::File,
            busy: None,
            backup: None,
            error,
            notice: None,
            send,
            outcomes,
        };
        pane.submit(ctx, Job::Inspect);
        pane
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
        self.section = Section::Peers;
        self.adding_peer = false;
    }

    /// The pane shown.
    pub(crate) fn section(&self) -> Section {
        self.section
    }

    /// Shows `section`. Leaving a pane forgets the result of its last
    /// action, unless one is still running.
    pub(crate) fn show_section(&mut self, section: Section) {
        if self.section != section {
            self.section = section;
            self.adding_peer = false;
            if self.busy.is_none() {
                self.notice = None;
                self.error = None;
            }
        }
    }

    /// Whether an action of these panes is running.
    pub(crate) fn busy(&self) -> bool {
        self.busy.is_some()
    }

    /// Whether a sheet lies over the window.
    pub(crate) fn sheet_open(&self) -> bool {
        self.sheet.is_some()
    }

    /// The location of the active connection, independent of saved shortcuts.
    pub(crate) fn location(&self) -> &'static str {
        if self.remote.is_some() {
            crate::daemon_label::SSH
        } else {
            crate::daemon_label::THIS_COMPUTER
        }
    }

    /// Pair a packet endpoint with the same attributed name as the Peers pane.
    pub(crate) fn peer_label(&self, id: &str) -> Option<String> {
        self.peers
            .result()?
            .as_ref()
            .ok()?
            .iter()
            .find(|p| p.peer == id)?
            .name
            .as_ref()
            .map(peers::name_label)
    }

    /// Whether the network settings of the attached local daemon send the
    /// profile name to endpoints that connect. None for an SSH daemon,
    /// whose settings are not read here.
    pub(crate) fn advertises_name(&self) -> Option<bool> {
        self.remote
            .is_none()
            .then_some(self.saved.advertise_name || self.overrides.advertise_name)
    }

    /// The action of `leave`, or none while unsaved settings are asked
    /// about first.
    fn leave(&mut self, leave: Leave) -> Option<PaneAction> {
        if self.remote.is_none() && self.network != self.saved {
            self.section = Section::Network;
            self.sheet = Some(Sheet::Unsaved(leave));
            None
        } else {
            leave.action()
        }
    }

    /// Closing the window: [`PaneAction::Close`], or none while unsaved
    /// settings are asked about first.
    pub(crate) fn close(&mut self) -> Option<PaneAction> {
        self.leave(Leave::Close)
    }

    /// Takes what finished since the last frame and refreshes the visible
    /// inventory. Returns
    /// [`PaneAction::Reconnect`] when a finished action may have changed
    /// whether the daemon answers. `status` is that of a daemon that
    /// answers.
    pub(crate) fn begin(
        &mut self,
        ctx: &Context,
        status: Option<&api::Status>,
        choices: &Choices<'_>,
        shown: bool,
    ) -> Option<PaneAction> {
        let action = self.collect().then_some(PaneAction::Reconnect);
        self.poll_backup(ctx);
        if let Some(error) = self.discovery.collect() {
            self.connection_error(&format!(
                "Could not read the local daemon registry: {error}"
            ));
        }
        if status.is_none() {
            self.peers = Inventory::default();
            self.mailboxes = Inventory::default();
        } else if shown {
            match self.section {
                Section::Daemon | Section::Peers => {
                    self.peers.refresh(ctx, &choices.target, peers::list);
                }
                Section::Mailboxes => {
                    self.mailboxes.refresh(ctx, &choices.target, mailbox::list);
                }
                Section::Network | Section::Daemons => {}
            }
        }
        action
    }

    /// The rows of the pane shown, under the result of its last action.
    pub(crate) fn body(
        &mut self,
        ui: &mut Ui,
        status: Option<&api::Status>,
        choices: &Choices<'_>,
    ) -> Option<PaneAction> {
        if let Some(error) = &self.error {
            widgets::failure(ui, &error.title, &error.detail);
        } else if let Some(notice) = self.busy.or(self.notice.as_deref()) {
            ui.label(RichText::new(notice).color(accent()));
        }
        match self.section {
            Section::Daemon => self.status(ui, status, choices),
            Section::Peers => self.peer_connections(ui, status, choices),
            Section::Mailboxes => self.mailboxes(ui, status, choices),
            Section::Network => {
                self.network(ui, status);
                None
            }
            Section::Daemons => self
                .daemons(ui, status, choices)
                .and_then(|chosen| self.leave(Leave::Act(Box::new(chosen)))),
        }
    }

    /// Whether the pane shown keeps buttons in a bar under its rows.
    pub(crate) fn has_footer(&self) -> bool {
        match self.section {
            Section::Network => self.remote.is_none(),
            Section::Peers => self.adding_peer,
            Section::Daemon | Section::Mailboxes | Section::Daemons => false,
        }
    }

    /// The buttons under the pane shown, from the right.
    pub(crate) fn footer(
        &mut self,
        ui: &mut Ui,
        status: Option<&api::Status>,
        choices: &Choices<'_>,
    ) -> Option<PaneAction> {
        match self.section {
            Section::Network => {
                self.network_footer(ui, status);
                None
            }
            Section::Peers if self.adding_peer => self.pairing_footer(ui, status, choices),
            _ => None,
        }
    }

    /// The sheet over the window, if any. Returns what the sheet decided.
    pub(crate) fn sheets(
        &mut self,
        ctx: &Context,
        status: Option<&api::Status>,
        choices: &Choices<'_>,
    ) -> Option<PaneAction> {
        let sheet = self.sheet.take()?;
        let (next, leave) = match sheet {
            Sheet::Stop { at_login } => self.stop_sheet(ctx, status, at_login),
            Sheet::Folder(form) => self.folder_sheet(ctx, form),
            Sheet::Ssh(form) => self.ssh_sheet(ctx, form, choices),
            Sheet::Mailbox(form) => (self.mailbox_sheet(ctx, form), None),
            Sheet::Unsaved(leave) => match self.unsaved(ctx, &leave, status) {
                None => (Some(Sheet::Unsaved(leave)), None),
                Some(None) => (None, None),
                Some(Some(PaneAction::Close)) => (None, Some(Leave::Close)),
                Some(Some(action)) => (None, Some(Leave::Act(Box::new(action)))),
            },
        };
        if self.sheet.is_none() {
            self.sheet = next;
        }
        leave.and_then(|leave| self.leave(leave))
    }
}
