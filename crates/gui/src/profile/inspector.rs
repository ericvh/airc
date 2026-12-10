//! Preferences inspector: renders a proposed settings window to a PNG
//! without a daemon.
//!
//! ```sh
//! cargo test -p airc-gui --lib preferences_inspector -- --ignored --nocapture
//! ```
//!
//! `AIRC_PREFERENCES` names the output file (default `airc-preferences.png`
//! in the temporary directory). The sheet shows the window once per
//! settings pane: navigation on the left, the rows of the chosen pane on
//! the right. The window gathers the profile window's tabs and the daemon
//! window's sections. Daemon, peer, and conversation values are samples. It
//! is edited here and changes nothing in the application.

use egui::{
    Align, Align2, FontId, Frame, Layout, Margin, Pos2, Rect, RichText, Stroke, Ui, UiBuilder,
    pos2, vec2,
};

use super::accent_swatch;
use crate::icons::Duotone;
use crate::icons::settings::Glyph;
use crate::preferences::{
    Accent, Clock, NotificationContent, Preferences, QuickReactions, SendKey,
};
use crate::theme::{
    BACKGROUND, BORDER, MUTED, SIDEBAR, SURFACE, TEXT, TOOLBAR, caption, primary, selected_fill,
};
use crate::widgets::{self, Health};

const GAP: f32 = 24.0;
/// Size of the mocked settings window.
const WINDOW: egui::Vec2 = vec2(760.0, 540.0);
/// Width of the navigation.
const NAVIGATION: f32 = 200.0;
/// Width of the column of controls.
const CONTROLS: f32 = 190.0;
/// Width the accent swatches take.
const SWATCHES: f32 = 290.0;
/// Height of the bar of actions fixed to the bottom of a pane.
const FOOTER: f32 = 52.0;
/// Windows in one line of the sheet.
const COLUMNS: usize = 3;

/// A destination of the navigation.
#[derive(Clone, Copy, PartialEq)]
enum Pane {
    Profile,
    Status,
    Identity,
    Appearance,
    Messages,
    Notifications,
    Privacy,
    Keyboard,
    Daemon,
    Peers,
    Network,
    Daemons,
}

impl Pane {
    /// The account's panes, the preferences of this device, then the
    /// daemon and what it connects to.
    const GROUPS: [(&'static str, &'static [Self]); 3] = [
        ("Account", &[Self::Profile, Self::Status, Self::Identity]),
        (
            "This device",
            &[
                Self::Appearance,
                Self::Messages,
                Self::Notifications,
                Self::Privacy,
                Self::Keyboard,
            ],
        ),
        (
            "Connections",
            &[Self::Daemon, Self::Peers, Self::Network, Self::Daemons],
        ),
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Profile => "Profile",
            Self::Status => "Status",
            Self::Identity => "Identity",
            Self::Appearance => "Appearance",
            Self::Messages => "Messages",
            Self::Notifications => "Notifications",
            Self::Privacy => "Privacy",
            Self::Keyboard => "Keyboard shortcuts",
            Self::Daemon => "Daemon",
            Self::Peers => "Peers",
            Self::Network => "Network",
            Self::Daemons => "Other daemons",
        }
    }

    fn glyph(self) -> Glyph {
        match self {
            Self::Profile => Glyph::Profile,
            Self::Status => Glyph::Status,
            Self::Identity => Glyph::Identity,
            Self::Appearance => Glyph::Appearance,
            Self::Messages => Glyph::Messages,
            Self::Notifications => Glyph::Notifications,
            Self::Privacy => Glyph::Privacy,
            Self::Keyboard => Glyph::Keyboard,
            Self::Daemon => Glyph::Daemon,
            Self::Peers => Glyph::Peers,
            Self::Network => Glyph::Network,
            Self::Daemons => Glyph::Daemons,
        }
    }
}

#[test]
#[ignore = "writes a PNG for visual inspection"]
fn preferences_inspector() {
    let preferences = Preferences {
        update_check: Some(true),
        ..Preferences::default()
    };
    let shown = [
        Pane::Appearance,
        Pane::Messages,
        Pane::Notifications,
        Pane::Privacy,
        Pane::Keyboard,
        Pane::Daemon,
        Pane::Peers,
        Pane::Network,
        Pane::Daemons,
    ];
    let lines = shown.len().div_ceil(COLUMNS);
    let size = vec2(
        GAP + (WINDOW.x + GAP) * COLUMNS as f32,
        GAP + (WINDOW.y + GAP) * lines as f32,
    );
    logicraft_ui::set_accent(crate::accent::controls(crate::theme::palette()));
    let sheet = crate::icons::inspector::render(size, None, |ui| {
        ui.painter()
            .rect_filled(Rect::from_min_size(Pos2::ZERO, size), 0.0, BACKGROUND);
        for (index, pane) in shown.into_iter().enumerate() {
            let min = pos2(
                GAP + (index % COLUMNS) as f32 * (WINDOW.x + GAP),
                GAP + (index / COLUMNS) as f32 * (WINDOW.y + GAP),
            );
            window(ui, Rect::from_min_size(min, WINDOW), pane, &preferences);
        }
    });
    let path = std::env::var_os("AIRC_PREFERENCES").map_or_else(
        || std::env::temp_dir().join("airc-preferences.png"),
        std::path::PathBuf::from,
    );
    sheet.save(&path).expect("write the preferences sheet");
    println!("preferences sheet: {}", path.display());
}

/// The settings window with `pane` chosen.
fn window(ui: &mut Ui, rect: Rect, pane: Pane, preferences: &Preferences) {
    let painter = ui.painter();
    painter.rect_filled(rect, 14.0, SURFACE);
    let (side, content) = rect.split_left_right_at_x(rect.left() + NAVIGATION);
    painter.rect_filled(
        side,
        egui::CornerRadius {
            nw: 14,
            sw: 14,
            ne: 0,
            se: 0,
        },
        SIDEBAR,
    );
    painter.vline(side.right(), rect.y_range(), Stroke::new(1.0, BORDER));
    painter.rect_stroke(
        rect,
        14.0,
        Stroke::new(1.0, BORDER),
        egui::StrokeKind::Inside,
    );
    ui.scope_builder(UiBuilder::new().max_rect(side.shrink(10.0)), |ui| {
        navigation(ui, pane);
    });
    // A pane with actions of its own keeps them in a bar fixed to the
    // bottom of the window; its rows scroll above the bar.
    let content = if pane == Pane::Network {
        let (rows, bar) = content.split_top_bottom_at_y(content.bottom() - FOOTER);
        ui.painter()
            .hline(bar.x_range(), bar.top(), Stroke::new(1.0, BORDER));
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(bar.shrink2(vec2(20.0, 0.0)))
                .layout(Layout::right_to_left(Align::Center)),
            |ui| {
                let _ = ui.add(primary("Save and restart"));
                action(ui, "Save only");
                action(ui, "Discard");
            },
        );
        rows
    } else {
        content
    };
    ui.scope_builder(
        UiBuilder::new().max_rect(content.shrink2(vec2(20.0, 16.0))),
        |ui| {
            ui.push_id(pane.label(), |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                widgets::heading(ui, pane.label());
                ui.add_space(2.0);
                rows(ui, pane, preferences);
            });
        },
    );
}

/// The navigation: who the account is, then the panes in groups.
fn navigation(ui: &mut Ui, chosen: Pane) {
    ui.spacing_mut().item_spacing.y = 2.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), egui::Sense::hover());
    let painter = ui.painter();
    let face = pos2(rect.left() + 20.0, rect.center().y);
    painter.circle_filled(face, 14.0, selected_fill());
    painter.text(
        face,
        Align2::CENTER_CENTER,
        "H",
        FontId::proportional(14.0),
        TEXT,
    );
    painter.text(
        pos2(rect.left() + 44.0, rect.center().y - 7.0),
        Align2::LEFT_CENTER,
        "Hugo",
        FontId::proportional(14.0),
        TEXT,
    );
    painter.text(
        pos2(rect.left() + 44.0, rect.center().y + 9.0),
        Align2::LEFT_CENTER,
        "No status",
        FontId::proportional(11.0),
        MUTED,
    );
    for (title, panes) in Pane::GROUPS {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.label(caption(title));
        });
        for &pane in panes {
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 28.0), egui::Sense::click());
            let painter = ui.painter();
            // The body is the accent surface, idle or chosen; the
            // details and the pill mark the chosen pane.
            let (colour, background) = if pane == chosen {
                painter.rect_filled(rect, 7.0, selected_fill());
                (TEXT, selected_fill())
            } else {
                (MUTED, SIDEBAR)
            };
            let tones = Duotone {
                primary: colour,
                secondary: crate::theme::accent_surface(),
                background,
            };
            pane.glyph().paint(
                painter,
                pos2(rect.left() + 18.0, rect.center().y),
                17.0,
                tones,
            );
            painter.text(
                pos2(rect.left() + 36.0, rect.center().y),
                Align2::LEFT_CENTER,
                pane.label(),
                FontId::proportional(14.0),
                colour,
            );
        }
    }
}

/// The rows of `pane`.
fn rows(ui: &mut Ui, pane: Pane, current: &Preferences) {
    let mut next = current.clone();
    let mut on = true;
    let mut off = false;
    match pane {
        Pane::Profile | Pane::Status | Pane::Identity => {}
        Pane::Appearance => {
            group(ui, |ui| {
                wide_row(ui, "Accent colour", "", SWATCHES, |ui| {
                    accent(ui, &mut next.accent);
                });
            });
            group(ui, |ui| {
                row(ui, "Time of day", "", |ui| {
                    crate::widgets::segments(
                        ui,
                        &mut next.clock,
                        &[
                            (Clock::TwentyFour, "14:05", ""),
                            (Clock::Twelve, "2:05 PM", ""),
                        ],
                    );
                });
            });
            // `typography` of gui.yaml, which no window edits today.
            group(ui, |ui| {
                let mut font = 0;
                row(ui, "Font", "", |ui| {
                    crate::widgets::segments(ui, &mut font, &[(0, "Lato", ""), (1, "Ubuntu", "")]);
                });
                rule(ui);
                row(ui, "Text size", "", |ui| value(ui, "15 pt"));
                rule(ui);
                row(ui, "Line height", "", |ui| value(ui, "1.45"));
                rule(ui);
                row(ui, "Longest line", "", |ui| value(ui, "90 characters"));
            });
        }
        Pane::Messages => {
            group(ui, |ui| {
                let command = if cfg!(target_os = "macos") {
                    "Cmd+Enter"
                } else {
                    "Ctrl+Enter"
                };
                let other = match next.send {
                    SendKey::Enter => "Shift+Enter starts a new line.",
                    SendKey::CommandEnter => "Enter starts a new line.",
                };
                row(ui, "Send with", other, |ui| {
                    crate::widgets::segments(
                        ui,
                        &mut next.send,
                        &[
                            (SendKey::Enter, "Enter", ""),
                            (SendKey::CommandEnter, command, ""),
                        ],
                    );
                });
            });
            group(ui, |ui| {
                let help = format!(
                    "Up to {} emoji on the toolbar of a message.",
                    QuickReactions::MAX
                );
                row(ui, "Quick reactions", &help, |ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if current.quick_reactions.emoji().len() < QuickReactions::MAX {
                            let id = ui.make_persistent_id("add-quick-reaction");
                            crate::emoji::add(ui, id, "Add a quick reaction");
                        }
                        let emoji = current.quick_reactions.emoji();
                        for (index, emoji) in emoji.iter().enumerate().rev() {
                            let id = ui.make_persistent_id(("quick-reaction", index));
                            crate::emoji::removable(ui, id, emoji);
                        }
                    });
                });
            });
        }
        Pane::Notifications => {
            group(ui, |ui| {
                row(
                    ui,
                    "Do not disturb",
                    "Unread counts and Activity are unchanged.",
                    |ui| switch(ui, &mut next.do_not_disturb),
                );
            });
            ui.label(caption(
                "Direct messages, mentions, and replies in watched threads notify.",
            ));
            ui.add_space(4.0);
            ui.label(RichText::new("Muted conversations").strong());
            group(ui, |ui| {
                row(ui, "#general", "With its sub-channels", |ui| {
                    action(ui, "Unmute");
                });
                rule(ui);
                row(ui, "#design › reviews", "", |ui| action(ui, "Unmute"));
            });
        }
        Pane::Privacy => {
            ui.label(caption(
                "What leaves this device, and what the system is given.",
            ));
            group(ui, |ui| {
                row(
                    ui,
                    "Download pictures",
                    "When off, initials are shown and no pictures are downloaded.",
                    |ui| switch(ui, &mut next.pictures),
                );
                rule(ui);
                let mut full = next.notification_content == NotificationContent::Full;
                row(
                    ui,
                    "Show author and text in notifications",
                    "When off, a notification reads \"New message\". The system keeps \
                     notifications and may display them on the lock screen.",
                    |ui| switch(ui, &mut full),
                );
                rule(ui);
                let mut check = next.update_check == Some(true);
                row(
                    ui,
                    "Check for new releases daily",
                    "Asks github.com once a day; GitHub sees this computer's address. \
                     Nothing is downloaded.",
                    |ui| switch(ui, &mut check),
                );
            });
            group(ui, |ui| {
                row(
                    ui,
                    "Advertise my name",
                    "Sends the profile name to every endpoint that connects. A daemon \
                     setting, also under Network.",
                    |ui| switch(ui, &mut off),
                );
            });
        }
        Pane::Keyboard => {
            let command = if cfg!(target_os = "macos") {
                "Cmd"
            } else {
                "Ctrl"
            };
            group(ui, |ui| {
                row(ui, "Search messages", "", |ui| keys(ui, &[command, "K"]));
                rule(ui);
                row(ui, "Filter conversations", "", |ui| {
                    keys(ui, &[command, "Shift", "K"]);
                });
                rule(ui);
                row(ui, "Next unread conversation", "", |ui| {
                    keys(ui, &["Option", "Shift", "Down"]);
                });
            });
            group(ui, |ui| {
                row(ui, "Send", "Set under Messages.", |ui| keys(ui, &["Enter"]));
                rule(ui);
                row(ui, "New line", "", |ui| keys(ui, &["Shift", "Enter"]));
                rule(ui);
                row(ui, "Close a window or a list", "", |ui| {
                    keys(ui, &["Escape"])
                });
            });
        }
        Pane::Daemon => {
            group(ui, |ui| {
                wide_row(
                    ui,
                    "Running",
                    "Default · 1 of 4 peers connected",
                    220.0,
                    |ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            action(ui, "Stop…");
                            action(ui, "Restart");
                        });
                    },
                );
                rule(ui);
                row(
                    ui,
                    "Start at login",
                    "Runs the daemon as a service.",
                    |ui| switch(ui, &mut on),
                );
            });
            group(ui, |ui| {
                row(ui, "Daemon build", "", |ui| {
                    value(ui, airc_proto::BUILD_VERSION)
                });
                rule(ui);
                row(ui, "Channels", "", |ui| value(ui, "12"));
                rule(ui);
                row(ui, "Relays", "", |ui| value(ui, "Public"));
                rule(ui);
                row(ui, "API version", "", |ui| value(ui, "7"));
            });
            group(ui, |ui| {
                wide_row(ui, "Daemon ID", "", 260.0, |ui| {
                    copyable(ui, "5c1e9a…7d02f4b810")
                });
                rule(ui);
                wide_row(ui, "State directory", "", 260.0, |ui| {
                    copyable(ui, "~/.local/state/airc");
                });
                rule(ui);
                wide_row(ui, "Log", "", 260.0, |ui| {
                    copyable(ui, "~/.local/state/airc/daemon.log");
                });
            });
        }
        Pane::Peers => {
            group(ui, |ui| {
                peer(
                    ui,
                    Health::Failed,
                    "relay-box",
                    "Unreachable for 5 min",
                    Some("Retry"),
                );
                rule(ui);
                peer(
                    ui,
                    Health::Waiting,
                    "ana · advertised, unverified",
                    "Waiting · added 2 min ago",
                    None,
                );
                rule(ui);
                peer(
                    ui,
                    Health::Good,
                    "build-host",
                    "Connected · 203.0.113.7:4433 · 0.2.0",
                    None,
                );
                rule(ui);
                peer(
                    ui,
                    Health::Off,
                    "old-laptop",
                    "Offline · last connected 3 days ago",
                    None,
                );
            });
            ui.horizontal(|ui| {
                action(ui, "Add peer…");
                action(ui, "Copy my address");
            });
        }
        Pane::Network => {
            ui.label(RichText::new("Routing").strong());
            group(ui, |ui| {
                let mut relays = 0;
                wide_row(ui, "Relays", "", 240.0, |ui| {
                    crate::widgets::segments(
                        ui,
                        &mut relays,
                        &[(0, "Public", ""), (1, "None", ""), (2, "Custom", "")],
                    );
                });
                rule(ui);
                row(ui, "Direct paths", "", |ui| switch(ui, &mut on));
            });
            ui.label(RichText::new("Discovery").strong());
            group(ui, |ui| {
                row(ui, "Find peers on the local network", "", |ui| {
                    switch(ui, &mut on);
                });
                rule(ui);
                row(ui, "Share saved peer addresses", "", |ui| {
                    switch(ui, &mut on)
                });
                rule(ui);
                row(ui, "DNS discovery zone", "", |ui| value(ui, "None"));
                rule(ui);
                row(
                    ui,
                    "Advertise my name",
                    "Sends the profile name to every endpoint that connects.",
                    |ui| switch(ui, &mut off),
                );
            });
        }
        Pane::Daemons => {
            ui.label(caption(
                "The window acts as the identity of the daemon it is attached to.",
            ));
            ui.label(RichText::new("On this computer").strong());
            group(ui, |ui| {
                peer(ui, Health::Good, "Default", "Attached · running", None);
                rule(ui);
                peer(
                    ui,
                    Health::Good,
                    "one",
                    "Running · ~/agents/one",
                    Some("Attach"),
                );
                rule(ui);
                peer(
                    ui,
                    Health::Off,
                    "two",
                    "Stopped · ~/agents/two",
                    Some("Attach"),
                );
            });
            ui.label(RichText::new("Over SSH").strong());
            group(ui, |ui| {
                peer(
                    ui,
                    Health::Good,
                    "build host",
                    "me@build.example.org · identity pinned",
                    Some("Attach"),
                );
            });
            ui.horizontal(|ui| {
                action(ui, "Open state folder…");
                action(ui, "Add SSH connection…");
            });
        }
    }
}

/// A value the row only shows.
fn value(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(MUTED));
}

/// A button of a row or under a card.
fn action(ui: &mut Ui, text: &str) {
    let _ = ui.button(text);
}

/// A value with the button that copies it.
fn copyable(ui: &mut Ui, text: &str) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::click());
        crate::icons::Icon::Copy.paint(ui.painter(), rect.center(), 14.0, MUTED);
        ui.label(RichText::new(text).monospace().color(MUTED));
    });
}

/// The keys of a shortcut, each on a cap.
fn keys(ui: &mut Ui, names: &[&str]) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for name in names.iter().rev() {
            Frame::new()
                .fill(SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER))
                .corner_radius(5)
                .inner_margin(Margin::symmetric(7, 1))
                .show(ui, |ui| ui.label(RichText::new(*name).small().color(TEXT)));
        }
    });
}

/// A peer or a daemon: its state as a dot, its name, what is known of it,
/// and the action it offers.
fn peer(ui: &mut Ui, health: Health, name: &str, detail: &str, offer: Option<&str>) {
    let origin = ui.cursor().min;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.circle_filled(pos2(origin.x + 6.0, rect.center().y), 4.0, health.color());
    painter.text(
        pos2(origin.x + 20.0, rect.top() + 9.0),
        Align2::LEFT_CENTER,
        name,
        FontId::proportional(14.0),
        TEXT,
    );
    painter.text(
        pos2(origin.x + 20.0, rect.top() + 27.0),
        Align2::LEFT_CENTER,
        detail,
        FontId::proportional(11.5),
        MUTED,
    );
    if let Some(offer) = offer {
        let place = Rect::from_min_max(pos2(rect.right() - 90.0, rect.top() + 6.0), rect.max);
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(place)
                .layout(Layout::right_to_left(Align::Min)),
        );
        action(&mut child, offer);
    }
}

/// A card of rows.
fn group(ui: &mut Ui, rows: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(TOOLBAR)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(14, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 7.0;
            rows(ui);
        });
}

/// A line between two rows of a card.
fn rule(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter()
        .hline(rect.x_range(), rect.center().y, Stroke::new(1.0, BORDER));
}

/// One setting: its name and caption on the left, its control in the
/// column on the right.
fn row(ui: &mut Ui, title: &str, help: &str, control: impl FnOnce(&mut Ui)) {
    wide_row(ui, title, help, CONTROLS, control);
}

/// [`row`] with a control `width` points wide. The first line of the name
/// and the control share a centre line: the shorter of the two is moved
/// down by half the difference, measured in the previous frame.
fn wide_row(ui: &mut Ui, title: &str, help: &str, width: f32, control: impl FnOnce(&mut Ui)) {
    let id = ui.scope_id().with(("row", title));
    let (line, tall): (f32, f32) = ui.data(|data| data.get_temp(id)).unwrap_or_default();
    let (name_down, control_down) = (
        ((tall - line) / 2.0).max(0.0),
        ((line - tall) / 2.0).max(0.0),
    );
    let origin = ui.cursor().min;
    let full = ui.available_width();
    let names = Rect::from_min_size(
        origin + vec2(0.0, name_down),
        vec2(full - width - 12.0, 0.0),
    );
    let mut left = ui.new_child(
        UiBuilder::new()
            .max_rect(names)
            .layout(Layout::top_down(Align::Min)),
    );
    left.spacing_mut().item_spacing.y = 2.0;
    let line = left.label(RichText::new(title).color(TEXT)).rect.height();
    if !help.is_empty() {
        left.label(caption(help));
    }
    let controls = Rect::from_min_size(
        pos2(origin.x + full - width, origin.y + control_down),
        vec2(width, 0.0),
    );
    let mut right = ui.new_child(
        UiBuilder::new()
            .max_rect(controls)
            .layout(Layout::top_down(Align::Max)),
    );
    control(&mut right);
    ui.data_mut(|data| data.insert_temp(id, (line, right.min_rect().height())));
    let bottom = left.min_rect().bottom().max(right.min_rect().bottom());
    ui.allocate_exact_size(vec2(full, bottom - origin.y), egui::Sense::hover());
}

/// A switch at the right edge of the column of controls.
fn switch(ui: &mut Ui, on: &mut bool) {
    // The switch reserves a gap for the label it does not have here.
    let rect = ui.max_rect().translate(vec2(8.0, 0.0));
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::right_to_left(Align::Min)),
    );
    widgets::toggle(&mut child, on, "");
    ui.allocate_exact_size(vec2(30.0, 18.0), egui::Sense::hover());
}

/// The named accents in one line, then the system's.
fn accent(ui: &mut Ui, accent: &mut Accent) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let _ = ui.selectable_label(*accent == Accent::System, "System");
        for named in Accent::NAMED.into_iter().rev() {
            let [r, g, b] = named.colour().expect("a named accent has a colour");
            let colour =
                crate::theme::Palette::from_accent(egui::Color32::from_rgb(r, g, b)).accent;
            accent_swatch(ui, colour, *accent == named, named.label());
        }
    });
}

/// Renders the tones of every named accent to a PNG: each tone as a swatch
/// with its CIE lightness, then the uses of the tones on the sidebar and on
/// a surface.
///
/// ```sh
/// cargo test -p airc-gui --lib accent_tones_board -- --ignored --nocapture
/// ```
///
/// `AIRC_TONES` names the output file (default `airc-tones.png` in the
/// temporary directory). The board paints from each accent's palette and
/// leaves the palette in use alone.
#[test]
#[ignore = "writes a PNG for visual inspection"]
fn accent_tones_board() {
    use crate::theme::{Palette, Tone};
    const LINE: f32 = 52.0;
    const SWATCH: egui::Vec2 = vec2(92.0, 34.0);
    let accents = Accent::NAMED;
    let size = vec2(960.0, LINE * (accents.len() as f32 + 1.0) + 12.0);
    let sheet = crate::icons::inspector::render(size, None, |ui| {
        let painter = ui.painter();
        let text = |at: Pos2, align: Align2, what: &str, points: f32, colour| {
            painter.text(at, align, what, FontId::proportional(points), colour);
        };
        painter.rect_filled(Rect::from_min_size(Pos2::ZERO, size), 0.0, BACKGROUND);
        let (side, surface) = (
            Rect::from_min_max(pos2(420.0, 0.0), pos2(600.0, size.y)),
            Rect::from_min_max(pos2(600.0, 0.0), pos2(size.x, size.y)),
        );
        painter.rect_filled(side, 0.0, SIDEBAR);
        painter.rect_filled(surface, 0.0, SURFACE);
        let heads = [
            (20.0, "Accent"),
            (120.0, "Wash"),
            (220.0, "Surface"),
            (320.0, "Mark"),
            (436.0, "On the sidebar"),
            (616.0, "On a surface"),
        ];
        for (x, head) in heads {
            text(pos2(x, LINE / 2.0), Align2::LEFT_CENTER, head, 12.0, MUTED);
        }
        for (index, accent) in accents.into_iter().enumerate() {
            let [r, g, b] = accent.colour().expect("a named accent has a colour");
            let palette = Palette::from_accent(egui::Color32::from_rgb(r, g, b));
            let middle = LINE * (index as f32 + 1.5);
            text(
                pos2(20.0, middle),
                Align2::LEFT_CENTER,
                accent.label(),
                14.0,
                TEXT,
            );
            // Mint's accent and selection are its kept colours; the others'
            // are the tones themselves.
            let shades = [
                (palette.selected, Tone::Wash),
                (palette.surface(), Tone::Surface),
                (palette.accent, Tone::Mark),
            ];
            for (column, (colour, tone)) in shades.into_iter().enumerate() {
                let rect = Rect::from_center_size(
                    pos2(120.0 + column as f32 * 100.0 + SWATCH.x / 2.0, middle),
                    SWATCH,
                );
                painter.rect_filled(rect, 6.0, colour);
                let lightness = 116.0 * crate::theme::luminance(colour).cbrt() - 16.0;
                let on = if tone == Tone::Mark {
                    palette.on_accent
                } else {
                    egui::Color32::WHITE
                };
                let label = format!("L* {lightness:.0}");
                text(rect.center(), Align2::CENTER_CENTER, &label, 12.0, on);
            }
            // A chosen row of the navigation and an idle glyph.
            let pill = Rect::from_center_size(pos2(500.0, middle), vec2(128.0, 30.0));
            painter.rect_filled(pill, 7.0, palette.selected);
            Glyph::Notifications.paint(
                painter,
                pos2(pill.left() + 18.0, middle),
                17.0,
                Duotone {
                    primary: TEXT,
                    secondary: palette.surface(),
                    background: palette.selected,
                },
            );
            text(
                pos2(pill.left() + 36.0, middle),
                Align2::LEFT_CENTER,
                "Chosen",
                14.0,
                TEXT,
            );
            Glyph::Notifications.paint(
                painter,
                pos2(580.0, middle),
                17.0,
                Duotone {
                    primary: MUTED,
                    secondary: palette.surface(),
                    background: SIDEBAR,
                },
            );
            // A switch that is on.
            let track = Rect::from_center_size(pos2(634.0, middle), vec2(30.0, 18.0));
            painter.rect_filled(track, 9.0, palette.surface());
            painter.circle_filled(pos2(track.right() - 9.0, middle), 7.0, egui::Color32::WHITE);
            // The chosen segment and the primary button.
            for (x, title) in [(700.0, "Public"), (790.0, "Save")] {
                let rect = Rect::from_center_size(pos2(x, middle), vec2(72.0, 24.0));
                painter.rect_filled(rect, 5.0, palette.surface());
                text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    title,
                    12.0,
                    egui::Color32::WHITE,
                );
            }
            // A count badge and a link.
            let badge = Rect::from_center_size(pos2(858.0, middle), vec2(24.0, 18.0));
            painter.rect_filled(badge, 9.0, palette.accent);
            text(
                badge.center(),
                Align2::CENTER_CENTER,
                "3",
                12.0,
                palette.on_accent,
            );
            text(
                pos2(886.0, middle),
                Align2::LEFT_CENTER,
                "A link",
                14.0,
                palette.accent,
            );
        }
    });
    let path = std::env::var_os("AIRC_TONES").map_or_else(
        || std::env::temp_dir().join("airc-tones.png"),
        std::path::PathBuf::from,
    );
    sheet.save(&path).expect("write the tones board");
    println!("tones board: {}", path.display());
}
