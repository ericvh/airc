//! The Mailboxes pane and setup of a keyless mailbox through SSH or Docker.

use std::collections::BTreeSet;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use airc_api::api::{
    Channel, ChannelKind, MailboxRegistration, MailboxRegistrations, Request, Role, Status, op,
};
use airc_api::client::{self, Client};
use airc_api::connection::Target;
use airc_api::lists;
use airc_api::ssh::{DockerMailbox, MailboxReady, RemoteMailbox};
use airc_api::text::{ago, now_ms};
use egui::{Context, Id, RichText, Ui};

use super::{Choices, DaemonPane, Failure, PaneAction, SHEET, Sheet};
use crate::icons::Icon;
use crate::settings_window::rows::{group, rule};
use crate::theme::{self, ERROR, MUTED, TEXT, caption, literal};
use crate::widgets::{self, Health};

const API_WAIT: Duration = Duration::from_secs(5);

struct SponsorshipChoices {
    sponsor: String,
    channels: Vec<Channel>,
}

#[derive(Default)]
struct Report {
    registered: usize,
    failures: Vec<(Channel, String)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Runtime {
    SshService,
    DockerLocal,
    DockerSsh,
}

impl Runtime {
    fn label(self) -> &'static str {
        match self {
            Self::SshService => "Linux service over SSH",
            Self::DockerLocal => "Docker on this computer",
            Self::DockerSsh => "Docker over SSH",
        }
    }

    fn uses_ssh(self) -> bool {
        self != Self::DockerLocal
    }
}

enum Installation {
    Service(RemoteMailbox),
    Docker(DockerMailbox),
}

pub(super) fn list(client: &mut Client) -> Result<Vec<MailboxRegistration>, String> {
    client
        .call_as::<MailboxRegistrations>(&Request::MailboxList)
        .map(|list| list.registrations)
        .map_err(|error| {
            if error.unknown_operation("mailbox_list") {
                "Update the selected daemon to a build that supports sponsored mailboxes.".into()
            } else {
                error.to_string()
            }
        })
}

pub(super) struct MailboxSheet {
    target: Target,
    host: String,
    name: String,
    runtime: Runtime,
    image: String,
    choices: Option<SponsorshipChoices>,
    selected: BTreeSet<String>,
    loading: Option<Receiver<Result<SponsorshipChoices, String>>>,
    starting: Option<Receiver<Result<Report, String>>>,
    error: Option<String>,
    report: Option<Report>,
}

fn background<T: Send + 'static>(
    ctx: &Context,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Receiver<Result<T, String>> {
    let (send, receive) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = send.send(work());
        ctx.request_repaint();
    });
    receive
}

fn finished<T>(receiver: &mut Option<Receiver<Result<T, String>>>) -> Option<Result<T, String>> {
    let result = match receiver.as_ref()?.try_recv() {
        Ok(result) => result,
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => Err("Mailbox setup ended early. Try again.".into()),
    };
    *receiver = None;
    Some(result)
}

fn daemon(target: &Target) -> Result<(Client, Status), String> {
    let mut client = target
        .connect(API_WAIT)
        .map_err(|error| error.to_string())?;
    let status: Status = client
        .call_as(&Request::Status)
        .map_err(|error| error.to_string())?;
    client::check_version(&status).map_err(|error| error.to_string())?;
    if status.sub.is_some() {
        return Err("Select the daemon's primary identity to sponsor a mailbox.".into());
    }
    Ok((client, status))
}

fn can_sponsor(client: &mut Client, channel: &Channel) -> Result<bool, String> {
    lists::members(client, &channel.channel)
        .map(|members| {
            members
                .iter()
                .any(|member| member.me && member.issuer.is_none() && member.role != Role::Reader)
        })
        .map_err(|error| error.to_string())
}

fn choices(target: &Target) -> Result<SponsorshipChoices, String> {
    let (mut client, status) = daemon(target)?;
    list(&mut client)?;
    let tracked = lists::channels(&mut client).map_err(|error| error.to_string())?;
    let mut channels = Vec::new();
    for channel in tracked
        .into_iter()
        .filter(|channel| channel.kind == ChannelKind::Group && channel.member)
    {
        if can_sponsor(&mut client, &channel)? {
            channels.push(channel);
        }
    }
    Ok(SponsorshipChoices {
        sponsor: status.identity,
        channels,
    })
}

fn setup(
    target: &Target,
    sponsor: &str,
    channels: Vec<Channel>,
    start: impl FnOnce(&str) -> Result<MailboxReady, String>,
) -> Result<Report, String> {
    let (mut client, status) = daemon(target)?;
    if status.identity != sponsor {
        return Err("The sponsoring daemon's identity changed. Open mailbox setup again.".into());
    }
    for channel in &channels {
        if !can_sponsor(&mut client, channel)? {
            return Err("You need the writer role in every selected channel. Reload the channels and try again.".into());
        }
    }
    let ready = start(&status.addr)?;
    let mut report = Report::default();
    for channel in channels {
        let request = Request::MailboxRegister(op::MailboxRegister {
            channel: channel.channel.clone(),
            addr: ready.addr.clone(),
            key: Some(ready.peer_auth_key.clone()),
        });
        match client.call(&request) {
            Ok(_) => report.registered += 1,
            Err(error) => report.failures.push((channel, error.to_string())),
        }
    }
    Ok(report)
}

impl MailboxSheet {
    pub(super) fn new(ctx: &Context, target: Target) -> Self {
        let mut form = Self {
            target,
            host: String::new(),
            name: "mailbox".into(),
            runtime: Runtime::SshService,
            image: "airc-mailbox:local".into(),
            choices: None,
            selected: BTreeSet::new(),
            loading: None,
            starting: None,
            error: None,
            report: None,
        };
        form.load(ctx);
        form
    }

    fn load(&mut self, ctx: &Context) {
        let target = self.target.clone();
        self.error = None;
        self.loading = Some(background(ctx, move || choices(&target)));
    }

    fn start(&mut self, ctx: &Context) {
        let Some(choices) = &self.choices else { return };
        let installation = match self.runtime {
            Runtime::SshService => {
                RemoteMailbox::new(&self.host, &self.name).map(Installation::Service)
            }
            Runtime::DockerLocal | Runtime::DockerSsh => {
                let host = self.runtime.uses_ssh().then_some(self.host.as_str());
                DockerMailbox::new(host, &self.name, &self.image).map(Installation::Docker)
            }
        };
        let installation = match installation {
            Ok(installation) => installation,
            Err(error) => {
                self.error = Some(error.into());
                return;
            }
        };
        let channels: Vec<Channel> = choices
            .channels
            .iter()
            .filter(|channel| self.selected.contains(&channel.channel))
            .cloned()
            .collect();
        if channels.is_empty() {
            return;
        }
        let sponsor = choices.sponsor.clone();
        let target = self.target.clone();
        self.error = None;
        self.report = None;
        self.starting = Some(background(ctx, move || {
            setup(&target, &sponsor, channels, |addr| match installation {
                Installation::Service(remote) => remote.start(addr),
                Installation::Docker(docker) => docker.start(addr),
            })
        }));
    }

    fn fields(&mut self, ui: &mut Ui, loading: bool) {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let label = ui.label(RichText::new("Run the mailbox with").small().color(MUTED));
            let combo = egui::ComboBox::from_id_salt("mailbox-runtime")
                .width(ui.available_width())
                .selected_text(self.runtime.label())
                .show_ui(ui, |ui| {
                    for runtime in [
                        Runtime::SshService,
                        Runtime::DockerLocal,
                        Runtime::DockerSsh,
                    ] {
                        ui.selectable_value(&mut self.runtime, runtime, runtime.label());
                    }
                });
            combo.response.labelled_by(label.id);
            ui.label(caption(if self.runtime == Runtime::SshService {
                "Starts a systemd user service on a Linux host with AiRC installed."
            } else {
                "Uses an image already built or loaded on the chosen Docker engine."
            }));
        });
        if self.runtime.uses_ssh() {
            super::connections::field(
                ui,
                "SSH host alias or user@host",
                &mut self.host,
                Some("Uses your SSH config, its trusted host keys, and your agent."),
                true,
            );
        }
        super::connections::field(ui, "Mailbox name", &mut self.name, None, false);
        if self.runtime != Runtime::SshService {
            super::connections::field(ui, "Docker image", &mut self.image, None, true);
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new("Channels to sponsor").small().color(MUTED));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::icons::Icon::Refresh
                    .button(
                        ui,
                        egui::Id::unique("mailbox-reload-channels"),
                        "Reload channels",
                        !loading,
                        false,
                    )
                    .clicked()
                    && !loading
                {
                    self.load(ui.ctx());
                }
            });
        });
        let Some(choices) = &self.choices else {
            return;
        };
        group(ui, |ui| {
            if choices.channels.is_empty() {
                ui.label(caption(
                    "You need the writer role in a group channel to set up its mailbox.",
                ));
                return;
            }
            egui::ScrollArea::vertical()
                .id_salt("mailbox-channels")
                .max_height(150.0)
                .show(ui, |ui| {
                    for channel in &choices.channels {
                        let mut selected = self.selected.contains(&channel.channel);
                        let label = theme::channel_label(channel.name.as_deref(), &channel.channel);
                        if ui.checkbox(&mut selected, label).changed() {
                            if selected {
                                self.selected.insert(channel.channel.clone());
                            } else {
                                self.selected.remove(&channel.channel);
                            }
                        }
                    }
                });
        });
        ui.label(caption(format!(
            "Registered with your identity {} as sponsor.",
            theme::short(&choices.sponsor)
        )));
    }
}

impl DaemonPane {
    /// The Mailboxes pane: the mailboxes registered in the daemon's
    /// channels, and the setup of another.
    pub(super) fn mailboxes(
        &mut self,
        ui: &mut Ui,
        status: Option<&Status>,
        choices: &Choices<'_>,
    ) -> Option<PaneAction> {
        let editable = !choices.pending_write && !choices.connecting && self.busy.is_none();
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if cfg!(unix)
                    && ui
                        .add_enabled(
                            editable && status.is_some(),
                            egui::Button::new("Set up mailbox…"),
                        )
                        .clicked()
                {
                    self.sheet = Some(Sheet::Mailbox(MailboxSheet::new(
                        ui.ctx(),
                        choices.target.clone(),
                    )));
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    if status.is_some()
                        && let Some(Ok(mailboxes)) = self.mailboxes.result()
                    {
                        let connected = mailboxes
                            .iter()
                            .filter(|mailbox| mailbox.active && mailbox.connected)
                            .map(|mailbox| mailbox.endpoint.as_str())
                            .collect::<BTreeSet<_>>()
                            .len();
                        let count = mailboxes.len();
                        let registrations = if count == 1 {
                            "registration"
                        } else {
                            "registrations"
                        };
                        let endpoints = if connected == 1 {
                            "endpoint"
                        } else {
                            "endpoints"
                        };
                        ui.label(caption(format!(
                            "{count} {registrations} · {connected} connected {endpoints}"
                        )));
                    }
                });
            });
        });
        let action = self.mailbox_inventory(ui, status, editable);
        ui.label(caption(
            "A mailbox keeps the channel's encrypted envelopes for members who are offline. \
             It holds no channel keys and cannot read the envelopes.",
        ));
        action
    }

    /// Refreshes registrations after a write.
    pub(crate) fn refresh_mailboxes(&mut self) {
        self.mailboxes.invalidate();
    }

    /// Shows whether the daemon accepted the sponsor's retry.
    pub(crate) fn mailbox_retried(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.refresh_mailboxes();
                self.error = None;
                self.notice = Some("Mailbox sync retry requested.".into());
            }
            Err(error) => {
                self.notice = None;
                self.error = Some(Failure::new("Could not retry mailbox sync", &error));
            }
        }
    }

    fn mailbox_inventory(
        &self,
        ui: &mut Ui,
        status: Option<&Status>,
        editable: bool,
    ) -> Option<PaneAction> {
        if status.is_none() {
            ui.label(caption("Start or reach the daemon to see its mailboxes."));
            return None;
        }
        let Some(Ok(mailboxes)) = self.mailboxes.result() else {
            if let Some(Err(error)) = self.mailboxes.result() {
                widgets::failure(
                    ui,
                    "Could not read the mailbox list",
                    &literal(error, false),
                );
            } else {
                ui.label(caption("Loading mailboxes…"));
            }
            return None;
        };
        if mailboxes.is_empty() {
            group(ui, |ui| {
                ui.label(caption(
                    "No mailboxes yet. Set one up to keep a channel reachable while its members are offline.",
                ));
            });
            return None;
        }
        let now = now_ms();
        group(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let mut action = None;
            for (index, mailbox) in mailboxes.iter().enumerate() {
                if index > 0 {
                    rule(ui);
                }
                if let Some(chosen) = mailbox_row(ui, mailbox, now, editable) {
                    action = Some(chosen);
                }
            }
            action
        })
    }

    pub(super) fn mailbox_sheet(&mut self, ctx: &Context, mut form: MailboxSheet) -> Option<Sheet> {
        if let Some(result) = finished(&mut form.loading) {
            match result {
                Ok(choices) => {
                    form.selected.retain(|id| {
                        choices
                            .channels
                            .iter()
                            .any(|channel| &channel.channel == id)
                    });
                    form.choices = Some(choices);
                }
                Err(error) => form.error = Some(error),
            }
        }
        if let Some(result) = finished(&mut form.starting) {
            match result {
                Ok(report) if report.failures.is_empty() => {
                    let count = report.registered;
                    self.notice = Some(if count == 1 {
                        "Mailbox registered in one channel.".into()
                    } else {
                        format!("Mailbox registered in {count} channels.")
                    });
                    self.refresh_mailboxes();
                    return None;
                }
                Ok(report) => {
                    form.selected = report
                        .failures
                        .iter()
                        .map(|(channel, _)| channel.channel.clone())
                        .collect();
                    form.report = Some(report);
                    self.refresh_mailboxes();
                }
                Err(error) => form.error = Some(error),
            }
        }
        let starting = form.starting.is_some();
        let loading = form.loading.is_some();
        let mut close = false;
        let modal = widgets::sheet(ctx, "setup-mailbox", SHEET, |ui| {
            widgets::heading(ui, "Set up mailbox");
            ui.add_enabled_ui(!starting, |ui| form.fields(ui, loading));
            if let Some(report) = &form.report {
                ui.label(caption(format!(
                    "The mailbox is running. Registered in {} channels.",
                    report.registered
                )));
                for (channel, error) in &report.failures {
                    let channel = theme::channel_label(channel.name.as_deref(), &channel.channel);
                    ui.label(
                        RichText::new(format!("{channel} · {}", literal(error, true))).color(ERROR),
                    );
                }
            }
            if let Some(error) = &form.error {
                ui.label(RichText::new(literal(error, true)).color(ERROR));
            }
            if starting || loading {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(caption(if starting {
                        "Starting the mailbox and registering channels…"
                    } else {
                        "Loading channels…"
                    }));
                });
            }
            ui.add_enabled_ui(!starting, |ui| {
                close = widgets::sheet_buttons(ui, "Cancel", |ui| {
                    let ready = !loading
                        && (!form.runtime.uses_ssh() || !form.host.trim().is_empty())
                        && !form.selected.is_empty();
                    if ui
                        .add_enabled(ready, theme::primary("Set up mailbox"))
                        .clicked()
                    {
                        form.start(ui.ctx());
                    }
                });
            });
        });
        if form.starting.is_none() && (close || modal.should_close()) {
            None
        } else {
            Some(Sheet::Mailbox(form))
        }
    }
}

/// How a mailbox stands, as its row shows it.
fn mailbox_state(mailbox: &MailboxRegistration) -> (Health, &'static str) {
    if !mailbox.active {
        (Health::Off, "Revoked")
    } else if !mailbox.connected {
        (Health::Off, "Offline")
    } else if mailbox
        .statistics
        .as_ref()
        .is_some_and(|stats| !stats.stale && stats.stalled)
    {
        (Health::Failed, "Storage full")
    } else {
        (Health::Good, "Connected")
    }
}

/// A byte count in the largest binary unit that keeps it at or above one.
fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KiB", "MiB", "GiB", "TiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// One mailbox registration: its state, its sponsor, and the latest
/// statistics the sponsor holds. Returns the action chosen in its menu.
fn mailbox_row(
    ui: &mut Ui,
    mailbox: &MailboxRegistration,
    now: u64,
    editable: bool,
) -> Option<PaneAction> {
    let (health, word) = mailbox_state(mailbox);
    let registration = (&mailbox.channel, &mailbox.endpoint, &mailbox.sponsor);
    let mut action = None;
    let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(
        size,
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            widgets::tag(ui, word, health);
            let revoke = mailbox.can_revoke && mailbox.active;
            if mailbox.can_manage || revoke {
                ui.add_enabled_ui(editable, |ui| {
                    let id = Id::unique(("mailbox-options", registration));
                    Icon::More.menu(ui, id, "Mailbox actions", true, |ui| {
                        let mut choose = |ui: &mut Ui, chosen: PaneAction| {
                            action = Some(chosen);
                            ui.close();
                        };
                        if mailbox.can_manage {
                            if Icon::Refresh.menu_item(ui, "Retry sync").clicked() {
                                choose(ui, PaneAction::RetryMailbox(mailbox.clone()));
                            }
                            if Icon::Pencil.menu_item(ui, "Edit registration…").clicked() {
                                choose(ui, PaneAction::EditMailbox(mailbox.clone()));
                            }
                            if Icon::Leave.menu_item(ui, "Withdraw sponsorship…").clicked() {
                                choose(ui, PaneAction::WithdrawMailbox(mailbox.clone()));
                            }
                        }
                        if revoke && Icon::Trash.menu_item(ui, "Revoke authorization…").clicked()
                        {
                            choose(ui, PaneAction::RevokeMailbox(mailbox.clone()));
                        }
                    });
                });
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                widgets::dot(ui, health);
                ui.add_space(4.0);
                ui.label(
                    RichText::new(theme::short(&mailbox.endpoint))
                        .monospace()
                        .color(MUTED),
                )
                .on_hover_text(literal(&mailbox.endpoint, false));
                if Icon::Copy
                    .button(
                        ui,
                        Id::unique(("copy-mailbox", registration)),
                        "Copy mailbox ID",
                        true,
                        false,
                    )
                    .clicked()
                {
                    ui.ctx().copy_text(mailbox.endpoint.clone());
                }
                let channel =
                    theme::channel_label(mailbox.channel_name.as_deref(), &mailbox.channel);
                ui.add(egui::Label::new(RichText::new(&channel).color(TEXT)).truncate())
                    .on_hover_text(channel);
            });
        },
    );
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 17,
            ..egui::Margin::ZERO
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            mailbox_details(ui, mailbox, now);
        });
    action
}

/// The lines under a mailbox: its sponsor, then what its latest report says.
fn mailbox_details(ui: &mut Ui, mailbox: &MailboxRegistration, now: u64) {
    let sponsor = theme::short(&mailbox.sponsor);
    let sponsor = mailbox.sponsor_name.as_deref().map_or_else(
        || sponsor.to_owned(),
        |name| format!("{} · {sponsor}", literal(name, false)),
    );
    ui.label(caption(format!("Sponsored by {sponsor}")))
        .on_hover_text(literal(&mailbox.sponsor, false));
    let Some(stats) = &mailbox.statistics else {
        if mailbox.can_manage {
            ui.label(caption("Waiting for the mailbox’s first report"));
        }
        return;
    };
    ui.label(caption(format!(
        "{} envelopes · {} · {} received, {} offered in the current and previous minute",
        stats.retained_envelopes,
        size(stats.ciphertext_bytes),
        stats.received_envelopes,
        stats.offered_envelopes
    )));
    let times = format!(
        "Reported {} · Last sync summary {}",
        ago(stats.reported_ms, now),
        ago(stats.last_sync_ms, now)
    );
    if stats.stale {
        // A row of text only: no taller than the caption lines around it.
        ui.scope(|ui| {
            ui.spacing_mut().interact_size.y = 0.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(caption("Stale report").color(theme::WARNING));
                ui.label(caption(times));
            });
        });
    } else {
        ui.label(caption(times));
    }
    if stats.stalled {
        ui.label(caption(if stats.stale {
            "The last report showed the mailbox at its storage ceiling."
        } else {
            "The mailbox refuses new content at its storage ceiling."
        }));
    }
}
