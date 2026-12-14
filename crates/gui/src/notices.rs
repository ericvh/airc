//! Notices of the attached daemon and of the application: what needs the
//! user's attention outside any conversation. A toolbar button opens them
//! as a list, each with the view that resolves it and a control that
//! dismisses it.

use std::collections::{BTreeMap, BTreeSet};

use airc_api::api;
use airc_api::text::short;
use egui::{
    Align, Frame, Id, Layout, Popup, PopupCloseBehavior, Rect, RectAlign, RichText, ScrollArea,
    Stroke, Ui, vec2,
};

use crate::icons::{Control, Icon};
use crate::theme::{self, BORDER, TEXT, TOOLBAR, WARNING, accent, caption, literal};
use crate::update_check::Release;

/// The toolbar button that opens the list.
pub(crate) const BUTTON: &str = "notices-button";

/// Width of the list.
const WIDTH: f32 = 340.0;
/// Height the rows of the list take before they scroll.
const MAX_HEIGHT: f32 = 320.0;

/// The view that resolves a notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Open {
    /// The peers of the settings window.
    Peers,
    /// The settings window.
    Daemon,
}

impl Open {
    fn label(self) -> &'static str {
        match self {
            Self::Peers => "View peer updates",
            Self::Daemon => "Show daemon",
        }
    }
}

/// How much a notice asks of the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level {
    /// Something is available.
    Info,
    /// Something does not work until the user acts.
    Warning,
}

/// One notice. Its text is escaped for display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Notice {
    /// What the notice is about. A dismissal holds while a notice of this
    /// key stays current.
    key: String,
    level: Level,
    title: String,
    detail: String,
    open: Open,
}

/// "one peer" or "N peers", naming up to three.
fn peers(peers: &BTreeSet<&str>) -> String {
    let named: Vec<_> = peers.iter().take(3).map(|peer| short(peer)).collect();
    let named = literal(&named.join(", "), false);
    match peers.len() {
        1 => format!("Peer {named}"),
        count @ 2..=3 => format!("{count} peers: {named}"),
        count => format!("{count} peers: {named} and {} more", count - 3),
    }
}

/// The notices of a daemon's `status` and of a newer `release`, the ones
/// that ask most first.
pub(crate) fn current(status: Option<&api::Status>, release: Option<&Release>) -> Vec<Notice> {
    let mut notices = Vec::new();
    if let Some(status) = status {
        // One notice per recommended action, for all the peers it concerns.
        let mut versions: BTreeMap<(bool, &str), BTreeSet<&str>> = BTreeMap::new();
        for notice in &status.version_notices {
            versions
                .entry((notice.version <= notice.supported, notice.update_message()))
                .or_default()
                .insert(&notice.peer);
        }
        for ((_, title), concerned) in versions {
            let key: Vec<_> = concerned.iter().copied().collect();
            notices.push(Notice {
                key: format!("version:{title}:{}", key.join(",")),
                level: Level::Warning,
                title: title.to_owned(),
                detail: peers(&concerned),
                open: Open::Peers,
            });
        }
        for notice in &status.suite_notices {
            notices.push(Notice {
                key: format!("suite:{}:{}", notice.channel, notice.successor),
                level: Level::Warning,
                title: notice.update_message().to_owned(),
                detail: format!(
                    "Channel {} moved to suite {}",
                    literal(short(&notice.channel), false),
                    literal(&notice.suite, false)
                ),
                open: Open::Daemon,
            });
        }
        if let Some(restart) = &status.restart_needed {
            notices.push(Notice {
                key: format!("restart:{}:{}", restart.version, restart.program),
                level: Level::Warning,
                title: format!(
                    "Restart the daemon to run AiRC {}",
                    literal(&restart.version, false)
                ),
                detail: "Its program file was replaced. It keeps running the build it \
                         started with."
                    .to_owned(),
                open: Open::Daemon,
            });
        }
    }
    if let Some(release) = release {
        notices.push(Notice {
            key: format!("release:{}", release.latest),
            level: Level::Info,
            title: format!("AiRC {} is available", literal(&release.latest, false)),
            detail: "Daemon in the settings window shows how to install it.".to_owned(),
            open: Open::Daemon,
        });
    }
    notices
}

/// Which notices the user dismissed.
#[derive(Default)]
pub(crate) struct Notices {
    dismissed: BTreeSet<String>,
    /// Height of the rows as last drawn. The list is as tall as its rows
    /// until they pass [`MAX_HEIGHT`].
    rows_height: f32,
}

impl Notices {
    /// The notices of `current` not dismissed. A dismissal is forgotten
    /// once its notice is no longer current, so a notice that comes back
    /// is shown again.
    pub(crate) fn pending(&mut self, current: Vec<Notice>) -> Vec<Notice> {
        self.dismissed
            .retain(|key| current.iter().any(|notice| &notice.key == key));
        current
            .into_iter()
            .filter(|notice| !self.dismissed.contains(&notice.key))
            .collect()
    }

    /// Draws the button in `rect` and, while it is open, the list of
    /// `pending` notices under it. Returns the view a chosen notice opens.
    pub(crate) fn show(&mut self, ui: &Ui, rect: Rect, pending: &[Notice]) -> Option<Open> {
        let id = Id::unique(BUTTON);
        let label = match pending.len() {
            0 => "Notices".to_owned(),
            1 => "Notices, 1 to read".to_owned(),
            count => format!("Notices, {count} to read"),
        };
        let open = Popup::is_id_open(ui.ctx(), id.with("popup"));
        let button = Icon::Bell.control(
            ui,
            rect,
            Control {
                id,
                label: &label,
                visible: true,
                selected: open,
            },
        );
        if !pending.is_empty() {
            // A dot on the bell's shoulder, ringed in the toolbar's color.
            let center = rect.right_top() + vec2(-7.0, 6.0);
            ui.painter().circle_filled(center, 4.5, TOOLBAR);
            ui.painter().circle_filled(center, 3.0, WARNING);
        }
        let popup = Popup::from_toggle_button_response(&button);
        let popup_id = popup.get_id();
        let chosen = popup
            .align(RectAlign::BOTTOM_END)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .gap(6.0)
            .frame(
                Frame::popup(&ui.ctx().global_style())
                    .corner_radius(12)
                    .inner_margin(0),
            )
            .show(|ui| self.list(ui, pending))
            .and_then(|popup| popup.inner);
        if chosen.is_some() {
            Popup::close_id(ui.ctx(), popup_id);
        }
        chosen
    }

    fn list(&mut self, ui: &mut Ui, pending: &[Notice]) -> Option<Open> {
        ui.set_width(WIDTH);
        ui.spacing_mut().item_spacing.y = 0.0;
        Frame::new().inner_margin(vec2(14.0, 10.0)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Notices")
                        .family(theme::bold_family())
                        .color(TEXT),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if pending.len() > 1 && ui.link("Dismiss all").clicked() {
                        self.dismissed
                            .extend(pending.iter().map(|notice| notice.key.clone()));
                    }
                });
            });
        });
        rule(ui);
        if pending.is_empty() {
            Frame::new().inner_margin(vec2(14.0, 18.0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical_centered(|ui| ui.label(caption("No notices")));
            });
            return None;
        }
        let mut chosen = None;
        // A popup offers the height it had: without the least height the
        // list would keep the height of its first frame.
        let rows = ScrollArea::vertical()
            .id_salt("notices")
            .max_height(MAX_HEIGHT)
            .min_scrolled_height(self.rows_height.min(MAX_HEIGHT))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (index, notice) in pending.iter().enumerate() {
                    if index > 0 {
                        rule(ui);
                    }
                    chosen = self.row(ui, notice).or(chosen);
                }
            });
        self.rows_height = rows.content_size.y;
        chosen
    }

    fn row(&mut self, ui: &mut Ui, notice: &Notice) -> Option<Open> {
        let mut chosen = None;
        Frame::new().inner_margin(vec2(14.0, 10.0)).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing = vec2(9.0, 3.0);
                let (dot, _) = ui.allocate_exact_size(vec2(7.0, 18.0), egui::Sense::hover());
                let color = match notice.level {
                    Level::Info => accent(),
                    Level::Warning => WARNING,
                };
                ui.painter().circle_filled(dot.center(), 3.5, color);
                // The text wraps short of the control that dismisses.
                let text = ui.available_width() - 30.0 - 9.0;
                ui.vertical(|ui| {
                    ui.set_width(text);
                    ui.label(RichText::new(&notice.title).color(TEXT));
                    ui.label(caption(&notice.detail));
                    if ui.link(notice.open.label()).clicked() {
                        chosen = Some(notice.open);
                    }
                });
                let dismiss = Icon::Close.button(
                    ui,
                    Id::unique(("dismiss-notice", notice.key.as_str())),
                    "Dismiss",
                    true,
                    false,
                );
                if dismiss.clicked() {
                    self.dismissed.insert(notice.key.clone());
                }
            });
        });
        chosen
    }
}

/// A line between the parts of the list, as wide as the list.
fn rule(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0_f32, BORDER),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(peer: &str, version: u8, supported: u8) -> api::PeerVersion {
        api::PeerVersion {
            peer: peer.to_owned(),
            layer: api::VersionLayer::Sync,
            version,
            supported,
            count: 1,
        }
    }

    fn of(versions: Vec<api::PeerVersion>) -> Vec<Notice> {
        current(Some(&status_with(versions)), None)
    }

    fn status_with(version_notices: Vec<api::PeerVersion>) -> api::Status {
        let mut status: api::Status = serde_json::from_value(serde_json::json!({
            "api_version": api::API_VERSION, "pid": 1, "endpoint": "00", "identity": "i",
            "owner": "o", "contact": "c", "addr": "a", "relays": [],
            "connected": 0, "channels": 0,
        }))
        .unwrap();
        status.version_notices = version_notices;
        status
    }

    #[test]
    fn repeated_observations_leave_the_workspace_asleep_until_a_warning_changes() {
        use crate::daemon::workspace_status;

        let mut status = status_with(vec![version("aa", 8, 10)]);
        status.suite_notices.push(api::SuiteNotice {
            peer: "bb".into(),
            channel: "old".into(),
            successor: "new".into(),
            suite: "0003".into(),
            count: 1,
        });
        let before = workspace_status(status.clone());
        status.version_notices[0].count += 1;
        status.suite_notices[0].count += 1;
        status.local_connections = Some(api::LocalConnections { open: 3, limit: 10 });
        assert_eq!(workspace_status(status.clone()), before);
        assert_eq!(current(Some(&before), None), current(Some(&status), None));
        status.version_notices[0].version = 11;
        assert_ne!(workspace_status(status.clone()), before);
        status.version_notices.clear();
        assert_ne!(workspace_status(status), before);
    }

    #[test]
    fn peers_with_one_recommended_action_share_a_notice() {
        let notices = of(vec![
            version("aa", 1, 9),
            version("bb", 1, 9),
            version("cc", 12, 9),
        ]);
        let shown: Vec<_> = notices
            .iter()
            .map(|notice| (notice.title.as_str(), notice.detail.as_str(), notice.open))
            .collect();
        assert_eq!(
            shown,
            [
                (
                    "Update AiRC: a peer uses a newer version",
                    "Peer cc",
                    Open::Peers
                ),
                (
                    "A peer needs to update AiRC",
                    "2 peers: aa, bb",
                    Open::Peers
                ),
            ]
        );
    }

    #[test]
    fn a_dismissal_holds_until_the_notice_changes_or_goes() {
        let mut notices = Notices::default();
        let one = of(vec![version("aa", 1, 9)]);
        assert_eq!(notices.pending(one.clone()), one);
        notices.dismissed.insert(one[0].key.clone());
        assert_eq!(notices.pending(one.clone()), []);
        // Another peer makes it a notice not seen yet.
        let two = of(vec![version("aa", 1, 9), version("bb", 1, 9)]);
        assert_eq!(notices.pending(two.clone()), two);
        // The dismissed one went meanwhile: it shows when it comes back.
        assert_eq!(notices.pending(one.clone()), one);
    }

    #[test]
    fn a_newer_release_is_a_notice_without_a_daemon() {
        let release = Release {
            latest: "9.9.9".into(),
            newer: true,
            install: None,
            release_page: String::new(),
        };
        let notices = current(None, Some(&release));
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].title, "AiRC 9.9.9 is available");
        assert_eq!(notices[0].open, Open::Daemon);
    }
}
