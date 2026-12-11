//! Desktop setup of a keyless mailbox through SSH or Docker.

use std::collections::BTreeSet;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use airc_api::api::{Channel, ChannelKind, Request, Role, Status};
use airc_api::client::{self, Client};
use airc_api::connection::Target;
use airc_api::lists;
use airc_api::ssh::{DockerMailbox, MailboxReady, RemoteMailbox};
use egui::{Context, RichText, Ui};

use super::{DaemonPane, SHEET, Sheet};
use crate::settings_window::rows::group;
use crate::theme::{self, ERROR, MUTED, caption, literal};
use crate::widgets;

const API_WAIT: Duration = Duration::from_secs(5);

struct Choices {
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

pub(super) struct MailboxSheet {
    target: Target,
    host: String,
    name: String,
    runtime: Runtime,
    image: String,
    choices: Option<Choices>,
    selected: BTreeSet<String>,
    loading: Option<Receiver<Result<Choices, String>>>,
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

fn choices(target: &Target) -> Result<Choices, String> {
    let (mut client, status) = daemon(target)?;
    client.call(&Request::MailboxList).map_err(|error| {
        if error.unknown_operation("mailbox_list") {
            "Update the selected daemon to a build that supports sponsored mailboxes.".to_owned()
        } else {
            error.to_string()
        }
    })?;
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
    Ok(Choices {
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
        let request = Request::MailboxRegister {
            channel: channel.channel.clone(),
            addr: ready.addr.clone(),
            key: Some(ready.peer_auth_key.clone()),
        };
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
