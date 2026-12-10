//! The Network section: `daemon.yaml` as a form with one way to commit it,
//! the launch options that take the place of its settings, and whether the
//! running daemon still uses what was saved before.

use airc_api::api;
use airc_net::Relays;
use airc_state::settings::{Daemon, RelayFlags, SettingsFile, is_relay_url};
use egui::{RichText, ScrollArea, TextEdit, Ui};
use serde::Deserialize;

use crate::icons::Icon;
use crate::theme::{self, ERROR, MUTED, TEXT, caption};

use super::{DaemonPane, Failure, Job, Leave, PaneAction, SERVICE, TABS};
use crate::widgets::{self, Health, Tone};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RelayChoice {
    Public,
    None,
    Custom,
}

/// `daemon.yaml` as the window edits it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Network {
    pub relays: RelayChoice,
    /// Relay URLs, one a line.
    pub custom: String,
    pub direct: bool,
    pub share_known_peers: bool,
    pub discover_lan: bool,
    pub dns_discovery: String,
    /// Send the profile name to connected endpoints.
    pub advertise_name: bool,
}

impl Network {
    pub fn of(daemon: &Daemon) -> Self {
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
            advertise_name: daemon.advertise_name,
        }
    }

    pub fn daemon(&self) -> Daemon {
        let zone = self.dns_discovery.trim();
        Daemon {
            version: Daemon::VERSION,
            relays: match self.relays {
                RelayChoice::Public => Relays::Public,
                RelayChoice::None => Relays::Disabled,
                RelayChoice::Custom => Relays::Custom(self.urls().map(str::to_owned).collect()),
            },
            direct: self.direct,
            share_known_peers: self.share_known_peers,
            discover_lan: self.discover_lan,
            dns_discovery: (!zone.is_empty()).then(|| zone.to_owned()),
            advertise_name: self.advertise_name,
        }
    }

    fn urls(&self) -> impl Iterator<Item = &str> {
        self.custom
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
    }

    /// Why the form cannot be saved, in the words of the form.
    pub fn problem(&self) -> Option<String> {
        if self.relays == RelayChoice::Custom {
            for (index, line) in self.custom.lines().enumerate() {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                if !is_relay_url(line) {
                    return Some(format!("Line {} is not a relay URL.", index + 1));
                }
            }
            if self.urls().next().is_none() {
                return Some("Enter at least one relay URL, or choose None.".into());
            }
        }
        if self.relays == RelayChoice::None && !self.direct {
            return Some("No route left. Turn on direct paths or choose a relay.".into());
        }
        if self.discover_lan && !self.direct {
            return Some("Discovering peers on LAN needs direct paths.".into());
        }
        None
    }

    /// The names of the settings that differ from `other`.
    pub fn changes(&self, other: &Self) -> Vec<&'static str> {
        let mut names = Vec::new();
        if self.relays != other.relays
            || self.relays == RelayChoice::Custom && self.daemon().relays != other.daemon().relays
        {
            names.push("Relays");
        }
        if self.direct != other.direct {
            names.push("Use direct paths");
        }
        if self.discover_lan != other.discover_lan {
            names.push("Discover peers on LAN");
        }
        if self.share_known_peers != other.share_known_peers {
            names.push("Share saved peer addresses");
        }
        if self.dns_discovery.trim() != other.dns_discovery.trim() {
            names.push("DNS discovery zone");
        }
        if self.advertise_name != other.advertise_name {
            names.push("Advertise my name");
        }
        names
    }
}

/// The `daemon run` options a service definition records, as
/// `airc service info` reports them in `run_options`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub(super) struct RunOptions {
    pub relay: Vec<String>,
    pub no_relay: bool,
    pub relay_only: bool,
    pub share_known_peers: bool,
    pub discover_lan: bool,
    pub dns_discovery: Option<String>,
    pub advertise_name: bool,
}

/// Settings that the options recorded in the service definition take the
/// place of, as `airc daemon run` applies them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Overrides {
    flags: RelayFlags,
    pub share_known_peers: bool,
    pub discover_lan: bool,
    pub dns_discovery: Option<String>,
    pub advertise_name: bool,
}

impl Overrides {
    /// The overrides of the options a service definition records.
    pub fn of(options: &RunOptions) -> Self {
        Self {
            flags: RelayFlags {
                relay: options.relay.clone(),
                no_relay: options.no_relay,
                relay_only: options.relay_only,
            },
            share_known_peers: options.share_known_peers,
            discover_lan: options.discover_lan,
            dns_discovery: options.dns_discovery.clone(),
            advertise_name: options.advertise_name,
        }
    }

    /// The relays the options set, if they set any.
    pub fn relays(&self) -> Option<Relays> {
        let mut probe = Daemon {
            relays: Relays::Public,
            ..Daemon::default()
        };
        probe.apply_relay_flags(self.flags.clone());
        (self.flags.no_relay || !self.flags.relay.is_empty()).then_some(probe.relays)
    }

    /// Whether the options set direct paths on or off, if they set either.
    pub fn direct(&self) -> Option<bool> {
        let mut probe = Daemon::default();
        probe.apply_relay_flags(self.flags.clone());
        (self.flags.no_relay || self.flags.relay_only).then_some(probe.direct)
    }

    /// The settings a daemon started from the definition runs with.
    pub fn apply(&self, mut daemon: Daemon) -> Daemon {
        daemon.apply_relay_flags(self.flags.clone());
        daemon.share_known_peers |= self.share_known_peers;
        daemon.discover_lan |= self.discover_lan;
        daemon.advertise_name |= self.advertise_name;
        if self.dns_discovery.is_some() {
            daemon.dns_discovery.clone_from(&self.dns_discovery);
        }
        daemon
    }
}

/// Whether the relays a running daemon reports differ from the relays of
/// the settings it would start with. Public relays are known only by being
/// some relay, so a change between public and custom relays is found only
/// when the custom list is the one saved.
pub(super) fn relays_differ(expected: &Relays, running: &[String]) -> bool {
    let trim = |url: &str| url.trim_end_matches('/').to_owned();
    match expected {
        Relays::Disabled => !running.is_empty(),
        Relays::Public => running.is_empty(),
        Relays::Custom(urls) => {
            let mut expected: Vec<_> = urls.iter().map(|url| trim(url)).collect();
            let mut running: Vec<_> = running.iter().map(|url| trim(url)).collect();
            expected.sort();
            running.sort();
            expected != running
        }
    }
}

const LOCKED: &str = "Set by a launch option. Change it in the service's launch command.";

impl DaemonPane {
    /// Whether the running daemon uses other settings than it would start
    /// with now. The relays it reports are compared only for a daemon the
    /// service runs: the options of one started otherwise are unknown.
    pub(super) fn restart_required(&self, status: Option<&api::Status>) -> bool {
        let Some(status) = status else {
            return false;
        };
        let managed = self.service.as_ref().is_some_and(|service| service.running);
        let expected = self.overrides.apply(self.saved.daemon());
        self.restart_pending || managed && relays_differ(&expected.relays, &status.relays)
    }

    pub(super) fn network(&mut self, ui: &mut Ui, status: Option<&api::Status>) {
        if self.remote.is_some() {
            widgets::card(ui, |ui| {
                widgets::heading(ui, "Network");
                ui.label(caption(
                    "The routing and discovery of an SSH daemon are changed on its host, in \
                     daemon.yaml or with the options of 'airc daemon run'.",
                ));
            });
            return;
        }
        let dirty = self.network != self.saved;
        if self.restart_required(status) && !dirty {
            let restart = widgets::banner(ui, Tone::Warning, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(
                            "Restart required. Saved routing differs from what the daemon is \
                             running.",
                        )
                        .color(TEXT),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_enabled(self.can_restart(status), egui::Button::new("Restart now"))
                            .clicked()
                    })
                    .inner
                })
                .inner
            });
            if restart {
                self.restart(ui.ctx(), status);
            }
        }
        let (health, line) = if dirty {
            (Health::Waiting, "Unsaved changes.".to_owned())
        } else if self.restart_required(status) {
            let running = match status.map(|status| status.relays.is_empty()) {
                Some(true) => "no relays",
                _ => "relays",
            };
            (
                Health::Waiting,
                format!("Saved: {} · Running: {running}", describe(&self.saved)),
            )
        } else if status.is_some() {
            (
                Health::Good,
                "Running settings match saved settings.".to_owned(),
            )
        } else {
            (
                Health::Off,
                "The daemon is stopped. It reads these settings when it starts.".to_owned(),
            )
        };
        ui.horizontal(|ui| {
            widgets::dot(ui, health);
            ui.label(RichText::new(line).color(MUTED));
        });
        ui.add_space(4.0);
        let problem = self.network.problem();
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.columns(2, |columns| {
                widgets::card(&mut columns[0], |ui| self.routing(ui, problem.as_deref()));
                widgets::card(&mut columns[1], |ui| self.discovery_settings(ui));
            });
        });
        ui.label(caption(self.paths.settings().display().to_string()));
    }

    fn routing(&mut self, ui: &mut Ui, problem: Option<&str>) {
        ui.spacing_mut().item_spacing.y = 8.0;
        widgets::heading(ui, "Routing");
        let locked_relays = self.overrides.relays();
        ui.label(caption("Relays"))
            .on_hover_text("Relays carry traffic to peers that no direct path reaches.");
        if let Some(relays) = &locked_relays {
            let mut shown = Network::of(&Daemon {
                relays: relays.clone(),
                ..Daemon::default()
            });
            ui.add_enabled_ui(false, |ui| relay_segments(ui, &mut shown.relays));
            locked(ui);
        } else {
            relay_segments(ui, &mut self.network.relays);
            ui.label(caption(match self.network.relays {
                RelayChoice::Public => "Direct when possible, public relays as fallback.",
                RelayChoice::None => {
                    "Direct paths only. Peers must reach each other on LAN or VPN."
                }
                RelayChoice::Custom => "Direct when possible, your relays as fallback.",
            }));
            if self.network.relays == RelayChoice::Custom {
                let label = ui.label(caption("Relay URLs, one per line"));
                ScrollArea::vertical()
                    .id_salt("custom-relay-urls")
                    .max_height(72.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.add(
                            TextEdit::multiline(&mut self.network.custom)
                                .hint_text("https://relay.example/")
                                .font(egui::TextStyle::Monospace)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY),
                        )
                        .labelled_by(label.id);
                    });
            }
        }
        if let Some(direct) = self.overrides.direct() {
            let mut shown = direct;
            ui.add_enabled_ui(false, |ui| {
                widgets::toggle(ui, &mut shown, "Use direct paths")
            });
            locked(ui);
        } else {
            widgets::toggle(ui, &mut self.network.direct, "Use direct paths")
                .on_hover_text("When off, all traffic passes through relays.");
        }
        if let Some(problem) = problem {
            widgets::banner(ui, Tone::Error, |ui| {
                ui.label(RichText::new(problem).color(ERROR));
            });
        }
    }

    fn discovery_settings(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 8.0;
        widgets::heading(ui, "Discovery");
        if self.overrides.discover_lan {
            ui.add_enabled_ui(false, |ui| {
                widgets::toggle(ui, &mut true, "Discover peers on LAN")
            });
            locked(ui);
        } else {
            widgets::toggle(ui, &mut self.network.discover_lan, "Discover peers on LAN")
                .on_hover_text("Advertises this daemon's addresses on the local network.");
        }
        if self.overrides.share_known_peers {
            ui.add_enabled_ui(false, |ui| {
                widgets::toggle(ui, &mut true, "Share saved peer addresses")
            });
            locked(ui);
        } else {
            widgets::toggle(
                ui,
                &mut self.network.share_known_peers,
                "Share saved peer addresses",
            )
            .on_hover_text("Any daemon that connects can ask for these addresses.");
        }
        let label = ui.label(caption("DNS discovery zone"));
        if let Some(zone) = &self.overrides.dns_discovery {
            let mut shown = zone.clone();
            ui.add_enabled(
                false,
                TextEdit::singleline(&mut shown).desired_width(f32::INFINITY),
            )
            .labelled_by(label.id);
            locked(ui);
        } else {
            ui.add(
                TextEdit::singleline(&mut self.network.dns_discovery)
                    .hint_text("No DNS zone")
                    .desired_width(f32::INFINITY),
            )
            .labelled_by(label.id);
        }
        if self.overrides.advertise_name {
            ui.add_enabled_ui(false, |ui| {
                widgets::toggle(ui, &mut true, "Advertise my name")
            });
            locked(ui);
        } else {
            widgets::toggle(ui, &mut self.network.advertise_name, "Advertise my name")
                .on_hover_text(
                    "Sends the profile name to every daemon that connects. Peers see it \
                     marked unverified.",
                );
        }
    }

    /// Whether the window can restart or start the daemon now.
    pub(super) fn can_restart(&self, status: Option<&api::Status>) -> bool {
        let managed = self.service.as_ref().is_some_and(|service| service.running);
        SERVICE
            && self.remote.is_none()
            && self.busy.is_none()
            && self.tool.is_some()
            && (managed || status.is_some() || self.paths.keys().is_file())
    }

    /// Restarts the daemon, or starts it when it is stopped, as a service.
    pub(super) fn restart(&mut self, ctx: &egui::Context, status: Option<&api::Status>) {
        let managed = self.service.as_ref().is_some_and(|service| service.running);
        let job = if managed {
            Job::Restart
        } else if status.is_some() {
            Job::Adopt
        } else if self.service.as_ref().is_some_and(super::Service::stale) {
            Job::Reinstall
        } else {
            Job::Start
        };
        self.submit(ctx, job);
    }

    /// Writes the form. True when it was written.
    pub(super) fn save(&mut self, status: Option<&api::Status>) -> bool {
        match self.network.daemon().save(&self.paths) {
            Ok(()) => {
                self.saved = self.network.clone();
                self.error = None;
                if status.is_some() {
                    self.restart_pending = true;
                    self.notice = None;
                } else {
                    self.notice = Some("Saved. The daemon reads it when it starts.".to_owned());
                }
                true
            }
            Err(error) => {
                self.notice = None;
                self.error = Some(Failure::new(
                    "The settings were not saved",
                    &error.to_string(),
                ));
                false
            }
        }
    }

    /// The buttons under the Network section.
    pub(super) fn network_footer(
        &mut self,
        ui: &mut Ui,
        status: Option<&api::Status>,
    ) -> Option<Leave> {
        let dirty = self.network != self.saved;
        let valid = self.network.problem().is_none();
        let idle = self.busy.is_none();
        if self.remote.is_some() {
            return widgets::done(ui, self.busy.is_some()).then_some(Leave::Close);
        }
        if ui
            .add_enabled(dirty && idle, egui::Button::new("Discard"))
            .clicked()
        {
            self.network = self.saved.clone();
        }
        let mut leave = None;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::done(ui, self.busy.is_some()) {
                leave = Some(Leave::Close);
            }
            let (rect, _) = ui.allocate_exact_size(egui::vec2(13.0, 22.0), egui::Sense::hover());
            ui.painter().vline(
                rect.center().x,
                rect.y_range(),
                egui::Stroke::new(1.0_f32, theme::BORDER),
            );
            let restartable = self.can_restart(status);
            if restartable {
                let label = save_label(true, status);
                let enabled = dirty && valid && idle;
                let button = if enabled {
                    theme::primary(label)
                } else {
                    egui::Button::new(label)
                };
                if ui.add_enabled(enabled, button).clicked() && self.save(status) {
                    self.restart(ui.ctx(), status);
                }
            }
            let save = if restartable { "Save only" } else { "Save" };
            if ui
                .add_enabled(dirty && valid && idle, egui::Button::new(save))
                .clicked()
            {
                self.save(status);
            }
        });
        leave
    }

    /// Asks whether to keep unsaved settings before `leave` goes ahead.
    pub(super) fn unsaved(
        &mut self,
        ctx: &egui::Context,
        leave: &Leave,
        status: Option<&api::Status>,
    ) -> Option<Option<PaneAction>> {
        let changes = self.network.changes(&self.saved).join(", ");
        let restartable = self.can_restart(status);
        let valid = self.network.problem().is_none();
        let mut outcome = None;
        let modal = widgets::sheet(ctx, "daemon-unsaved", super::SHEET, |ui| {
            widgets::heading(ui, "Save network changes?");
            ui.label(
                RichText::new(format!(
                    "You changed {changes}. If you close now, the changes are lost."
                ))
                .color(TEXT),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Discard").clicked() {
                    self.network = self.saved.clone();
                    outcome = Some(leave.action());
                }
                let label = save_label(restartable, status);
                let keep = widgets::end_buttons(ui, "Keep editing", |ui| {
                    if ui.add_enabled(valid, theme::primary(label)).clicked() && self.save(status) {
                        if restartable {
                            self.restart(ui.ctx(), status);
                        }
                        outcome = Some(leave.action());
                    }
                });
                if keep {
                    outcome = Some(None);
                }
            });
        });
        super::settle(outcome, &modal)
    }
}

fn relay_segments(ui: &mut Ui, relays: &mut RelayChoice) {
    crate::widgets::segments_sized(
        ui,
        TABS,
        relays,
        &[
            (RelayChoice::Public, "Public", ""),
            (RelayChoice::None, "None", ""),
            (RelayChoice::Custom, "Custom", ""),
        ],
    );
}

fn locked(ui: &mut Ui) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
        Icon::Lock.paint(ui.painter(), rect.center(), 11.0, MUTED);
        ui.label(caption(LOCKED));
    });
}

/// The label of the button that saves the settings: it also restarts a
/// running daemon, or starts a stopped one, when `restartable`.
fn save_label(restartable: bool, status: Option<&api::Status>) -> &'static str {
    match (restartable, status) {
        (false, _) => "Save",
        (true, Some(_)) => "Save and restart",
        (true, None) => "Save and start",
    }
}

/// The relays of saved settings in a few words.
fn describe(network: &Network) -> &'static str {
    match network.relays {
        RelayChoice::Public => "public relays",
        RelayChoice::None => "no relays",
        RelayChoice::Custom => "custom relays",
    }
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
                advertise_name: true,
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
    fn a_form_the_daemon_would_refuse_names_its_problem() {
        let mut form = Network::of(&Daemon::default());
        assert_eq!(form.problem(), None);
        form.relays = RelayChoice::None;
        form.direct = false;
        assert_eq!(
            form.problem().as_deref(),
            Some("No route left. Turn on direct paths or choose a relay.")
        );
        assert!(form.daemon().check().is_err());
        form.relays = RelayChoice::Custom;
        assert_eq!(
            form.problem().as_deref(),
            Some("Enter at least one relay URL, or choose None.")
        );
        form.custom = "https://relay.example/\nrelay two\n".into();
        assert_eq!(
            form.problem().as_deref(),
            Some("Line 2 is not a relay URL.")
        );
        form.custom = "https://relay.example/".into();
        form.discover_lan = true;
        assert!(form.problem().is_some());
        assert!(form.daemon().check().is_err());
        form.direct = true;
        assert_eq!(form.problem(), None);
        assert_eq!(form.daemon().check(), Ok(()));
    }

    #[test]
    fn the_changes_are_named_in_the_words_of_the_form() {
        let saved = Network::of(&Daemon::default());
        let mut form = saved.clone();
        assert!(form.changes(&saved).is_empty());
        form.relays = RelayChoice::Custom;
        form.custom = "https://a".into();
        form.dns_discovery = "zone.example".into();
        assert_eq!(form.changes(&saved), ["Relays", "DNS discovery zone"]);
    }

    #[test]
    fn launch_options_take_the_place_of_settings_as_the_daemon_applies_them() {
        assert_eq!(Overrides::of(&RunOptions::default()), Overrides::default());
        assert_eq!(Overrides::default().relays(), None);
        assert_eq!(Overrides::default().direct(), None);
        let overrides = Overrides::of(&RunOptions {
            relay: vec!["https://a".into(), "https://b".into()],
            relay_only: true,
            dns_discovery: Some("zone.example".into()),
            discover_lan: true,
            ..RunOptions::default()
        });
        assert_eq!(
            overrides.relays(),
            Some(Relays::Custom(vec!["https://a".into(), "https://b".into()]))
        );
        assert_eq!(overrides.direct(), Some(false));
        assert!(overrides.discover_lan && !overrides.share_known_peers);
        let applied = overrides.apply(Daemon::default());
        assert_eq!(applied.dns_discovery.as_deref(), Some("zone.example"));
        assert!(!applied.direct);
        let none = Overrides::of(&RunOptions {
            no_relay: true,
            ..RunOptions::default()
        });
        assert_eq!(none.relays(), Some(Relays::Disabled));
        assert_eq!(none.direct(), Some(true));
        assert_eq!(none.apply(Daemon::default()).relays, Relays::Disabled);
    }

    #[test]
    fn running_relays_are_compared_with_the_saved_kind() {
        let public = ["https://euc1-1.relay.n0.iroh.link/".to_owned()];
        assert!(!relays_differ(&Relays::Public, &public));
        assert!(relays_differ(&Relays::Public, &[]));
        assert!(!relays_differ(&Relays::Disabled, &[]));
        assert!(relays_differ(&Relays::Disabled, &public));
        let custom = Relays::Custom(vec!["https://relay.example".into()]);
        assert!(!relays_differ(&custom, &["https://relay.example/".into()]));
        assert!(relays_differ(&custom, &public));
    }
}
