//! The Status section of the daemon window: the daemon's state and login
//! service, its facts, the first setup, and the confirmation to stop it.

use airc_api::api;
use egui::{Context, RichText, Ui};

use super::job::{Job, Keys, Service, Suite};
use super::{DaemonPane, Leave, PaneAction, SERVICE, SHEET, Sheet, connections, look};
use crate::daemon_label::local_name;
use crate::theme::{self, TEXT, WARNING, caption, literal};
use crate::widgets::{self, Health, Tone};

impl DaemonPane {
    pub(super) fn status(
        &mut self,
        ui: &mut Ui,
        status: Option<&api::Status>,
    ) -> Option<PaneAction> {
        let mut action = None;
        if let Some(remote) = self.remote.clone() {
            if status.is_none() {
                widgets::banner(ui, Tone::Error, |ui| {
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
        if let Some(restart) = status.and_then(|status| status.restart_needed.as_ref()) {
            self.restart_needed(ui, restart, status);
        }
        if let Some(release) = crate::update_check::Release::newer(ui.ctx()) {
            release_notice(ui, &release);
        }
        widgets::card(ui, |ui| {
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
        widgets::card(ui, |ui| {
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

    /// A foreground daemon whose program file was replaced by a newer build
    /// it does not run yet.
    fn restart_needed(
        &mut self,
        ui: &mut Ui,
        restart: &api::RestartNeeded,
        status: Option<&api::Status>,
    ) {
        let restart_now = widgets::banner(ui, Tone::Warning, |ui| {
            ui.label(
                RichText::new(format!(
                    "Restart needed: {} now holds AiRC {}.",
                    literal(&restart.program, false),
                    literal(&restart.version, false)
                ))
                .color(TEXT),
            );
            ui.label(caption(
                "This daemon was started outside the login service and keeps running the \
                 build it started with until it is restarted.",
            ));
            self.can_restart(status) && ui.button("Restart now").clicked()
        });
        if restart_now {
            self.restart(ui.ctx(), status);
        }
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
        widgets::card(ui, |ui| {
            ui.horizontal(|ui| {
                widgets::dot(ui, health);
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
                        widgets::heading(ui, title);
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
        widgets::card(ui, |ui| {
            widgets::heading(ui, "Set up this computer");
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
                            (Suite::Hybrid, "Hybrid", ""),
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

    pub(super) fn stop_sheet(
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
        let modal = widgets::sheet(ctx, "daemon-stop", SHEET, |ui| {
            widgets::heading(ui, &format!("Stop {}?", literal(&name, false)));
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
            let cancel = widgets::sheet_buttons(ui, "Cancel", |ui| {
                if theme::danger(ui, "Stop daemon").clicked() {
                    decided = Some(Some(()));
                }
            });
            if cancel {
                decided = Some(None);
            }
        });
        match super::settle(decided, &modal) {
            Some(Some(())) => {
                let job = if managed && at_login {
                    Job::Stop
                } else {
                    Job::StopDaemon
                };
                self.submit(ctx, job);
                (None, None)
            }
            Some(None) => (None, None),
            None => (Some(Sheet::Stop { at_login }), None),
        }
    }

    /// The name of the daemon this window shows.
    pub(super) fn name(&self) -> String {
        match &self.remote {
            Some(remote) => remote.name.clone(),
            None => local_name(&self.paths.dir, &self.home),
        }
    }
}

/// A newer release the update check found: its version, the command that
/// installs it or the release page, and a link to the page.
fn release_notice(ui: &mut Ui, release: &crate::update_check::Release) {
    widgets::banner(ui, Tone::Info, |ui| {
        ui.label(
            RichText::new(format!(
                "AiRC {} is available",
                literal(&release.latest, false)
            ))
            .family(theme::bold_family())
            .color(TEXT),
        );
        match &release.install {
            Some(install) => look::fact(ui, "Install with", install, Some(install)),
            None => {
                ui.label(RichText::new("Download from the release page").color(TEXT));
            }
        }
        ui.hyperlink_to("Release page", &release.release_page);
    });
}
