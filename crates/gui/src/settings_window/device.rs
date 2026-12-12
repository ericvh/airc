//! The panes of the preferences this device keeps in `gui.yaml`:
//! appearance, messages, notifications, privacy, and the keyboard
//! shortcuts. Each edits a copy of the preferences; the window saves the
//! copy when it differs.

use egui::{Align, Layout, Ui};

use super::rows::{group, keys, row, rule, switch_row, value, wide_row};
use crate::commands::SPECS;
use crate::preferences::{
    Accent, Clock, NotificationContent, Preferences, QuickReactions, SendKey,
};
use crate::theme::{MUTED, TEXT, caption};
use crate::widgets;

/// Width the accent swatches take.
const SWATCHES: f32 = 368.0;

/// The name of the Command key, for which the fonts hold no glyph.
const COMMAND: &str = if cfg!(target_os = "macos") {
    "Cmd"
} else {
    "Ctrl"
};
/// The name of the Option key.
const OPTION: &str = if cfg!(target_os = "macos") {
    "Option"
} else {
    "Alt"
};

/// The accent colour and the form of the time of day.
pub(super) fn appearance(ui: &mut Ui, next: &mut Preferences) {
    group(ui, |ui| {
        let help = if crate::accent::SYSTEM_AVAILABLE {
            "System follows System Settings > Appearance."
        } else {
            ""
        };
        wide_row(ui, "Accent colour", help, SWATCHES, |ui| {
            accent(ui, &mut next.accent);
        });
    });
    group(ui, |ui| {
        row(ui, "Time of day", "", |ui| {
            widgets::segments(
                ui,
                &mut next.clock,
                &[
                    (Clock::TwentyFour, "14:05", "24-hour"),
                    (Clock::Twelve, "2:05 PM", "12-hour"),
                ],
            );
        });
    });
}

/// Let the swatches wrap before they run into the label on a narrow window.
fn accent(ui: &mut Ui, accent: &mut Accent) {
    let layout = Layout::right_to_left(Align::Center).with_main_wrap(true);
    ui.with_layout(layout, |ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        let mut rgb = match *accent {
            Accent::Custom(rgb) => rgb,
            other => other.colour().unwrap_or([52, 120, 246]),
        };
        if egui::color_picker::color_edit_button_srgb(ui, &mut rgb)
            .on_hover_text("Any colour")
            .changed()
        {
            *accent = Accent::Custom(rgb);
        }
        if crate::accent::SYSTEM_AVAILABLE
            && ui
                .selectable_label(*accent == Accent::System, "System")
                .clicked()
        {
            *accent = Accent::System;
        }
        for named in Accent::swatches().rev() {
            // The colour as chosen: the tones the interface draws it in
            // differ in lightness and would not tell two accents apart as
            // well.
            let [r, g, b] = named.colour().expect("a named accent has a colour");
            let colour = egui::Color32::from_rgb(r, g, b);
            if swatch(ui, colour, *accent == named, named.label()).clicked() {
                *accent = named;
            }
        }
    });
}

#[test]
fn accent_swatches_fit_the_control_column() {
    let ctx = egui::Context::default();
    crate::theme::install(&ctx);
    for width in [240.0, SWATCHES] {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.set_width(width);
            ui.set_height(0.0);
            let left = ui.max_rect().left();
            accent(ui, &mut Accent::default());
            assert!(ui.min_rect().left() >= left);
            assert_eq!(ui.min_rect().height() < 44.0, width == SWATCHES);
        });
        output.textures_delta.clear();
        let colours: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|item| match &item.shape {
                egui::Shape::Circle(circle) if circle.radius == 7.0 => Some(circle.fill),
                _ => None,
            })
            .collect();
        assert_eq!(colours.len(), Accent::swatches().count());
        assert!(colours.contains(&crate::theme::Palette::default().source));
    }
}

/// A round swatch of `colour`, ringed when `selected`.
pub(super) fn swatch(
    ui: &mut Ui,
    colour: egui::Color32,
    selected: bool,
    label: &str,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(22.0), egui::Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::RadioButton, enabled, selected, label)
    });
    let painter = ui.painter();
    if selected || response.hovered() {
        let ring = if selected { TEXT } else { MUTED };
        painter.circle_stroke(rect.center(), 10.0, egui::Stroke::new(1.5, ring));
    }
    painter.circle_filled(rect.center(), 7.0, colour);
    response
        .on_hover_text(label)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The key that sends, and the quick reactions.
pub(super) fn messages(ui: &mut Ui, current: &Preferences, next: &mut Preferences) {
    group(ui, |ui| {
        let other = match next.send {
            SendKey::Enter => "Shift+Enter starts a new line.",
            SendKey::CommandEnter => "Enter starts a new line.",
        };
        let command = format!("{COMMAND}+Enter");
        row(ui, "Send with", other, |ui| {
            widgets::segments(
                ui,
                &mut next.send,
                &[
                    (SendKey::Enter, "Enter", ""),
                    (SendKey::CommandEnter, &command, ""),
                ],
            );
        });
    });
    group(ui, |ui| {
        let help = format!(
            "Up to {} emoji that the toolbar of a message adds in one click.",
            QuickReactions::MAX
        );
        row(ui, "Quick reactions", &help, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let emoji = current.quick_reactions.emoji();
                if emoji.len() < QuickReactions::MAX {
                    let add = crate::emoji::add(
                        ui,
                        ui.make_persistent_id("add-quick-reaction"),
                        "Add a quick reaction",
                    );
                    if let Some(emoji) = crate::emoji::picker(&add) {
                        next.quick_reactions = next.quick_reactions.with(emoji);
                    }
                }
                for (index, emoji) in emoji.iter().enumerate().rev() {
                    let id = ui.make_persistent_id(("quick-reaction", index));
                    if crate::emoji::removable(ui, id, emoji).clicked() {
                        next.quick_reactions = next.quick_reactions.without(index);
                    }
                }
            });
        });
    });
}

/// Do not disturb, and what raises a notification.
pub(super) fn notifications(ui: &mut Ui, next: &mut Preferences) {
    group(ui, |ui| {
        switch_row(
            ui,
            "Do not disturb",
            "No desktop notifications are shown. Unread counts and Activity are unchanged.",
            &mut next.do_not_disturb,
        );
    });
    ui.label(caption(
        "Direct messages, mentions, and replies in watched threads raise a notification. \
         Mute a conversation from its menu. What a notification shows is under Privacy.",
    ));
}

pub(super) fn import_mutes(ui: &mut Ui, import: &super::MuteImport<'_>, idle: bool) -> bool {
    use crate::settings::DaemonLocation;
    use crate::theme::{literal, short};

    let destination = match &import.target.location {
        DaemonLocation::Local { directory } => directory.display().to_string(),
        DaemonLocation::Ssh { host, socket } => format!("{host} · {socket}"),
    };
    let mut clicked = false;
    group(ui, |ui| {
        ui.label("Legacy notification mutes");
        ui.label(caption(literal(&destination, false)));
        let identity = &import.target.identity;
        ui.label(caption(format!(
            "Identity {}",
            literal(short(identity), false)
        )))
        .on_hover_text(literal(identity, false));
        if import.remaining > 0 {
            ui.label(caption(format!(
                "{} local {} awaiting import for this identity.",
                import.remaining,
                if import.remaining == 1 {
                    "mute"
                } else {
                    "mutes"
                },
            )));
            let button = ui.add_enabled(
                idle && import.ready,
                egui::Button::new("Import legacy mutes"),
            );
            clicked = button.clicked();
            if import.legacy_daemon {
                ui.label(caption("Import requires a newer AiRC daemon."));
            }
        }
        for line in import.report {
            ui.label(caption(line.as_str()));
        }
    });
    clicked
}

/// What leaves this device and what the system is given. `advertised` is
/// whether the attached local daemon sends the profile name to endpoints
/// that connect, when that is known.
pub(super) fn privacy(ui: &mut Ui, next: &mut Preferences, advertised: Option<bool>) {
    ui.label(caption(
        "What leaves this device, and what the system is given.",
    ));
    group(ui, |ui| {
        switch_row(
            ui,
            "Download pictures",
            "When off, initials are shown and no pictures are downloaded.",
            &mut next.pictures,
        );
        rule(ui);
        let mut full = next.notification_content == NotificationContent::Full;
        if switch_row(
            ui,
            "Show author and text in notifications",
            "When off, a notification reads \"New message\" and passes no author, \
             conversation, or text. The system keeps what a notification shows and may \
             display it on the lock screen.",
            &mut full,
        )
        .changed()
        {
            next.notification_content = if full {
                NotificationContent::Full
            } else {
                NotificationContent::Generic
            };
        }
        rule(ui);
        let mut check = next.update_check == Some(true);
        if switch_row(
            ui,
            "Check for new releases daily",
            "Asks github.com for the latest release once a day. GitHub sees this \
             computer's address. Nothing is downloaded. A newer release is shown under \
             Daemon with the command that installs it.",
            &mut check,
        )
        .changed()
        {
            next.update_check = Some(check);
        }
    });
    if let Some(advertised) = advertised {
        group(ui, |ui| {
            row(
                ui,
                "Advertise my name",
                "Whether the daemon sends the profile name to every endpoint that \
                 connects. A daemon setting: change it under Network.",
                |ui| value(ui, if advertised { "On" } else { "Off" }),
            );
        });
    }
}

/// Reserve the last measured space for a static shortcut group outside
/// the viewport. A scope and its placeholder each consume one automatic ID.
fn shortcut_group(ui: &mut Ui, menu: &str, rows: impl FnOnce(&mut Ui)) {
    let id = ui.make_persistent_id(("shortcut-group", menu));
    let layout = [
        ui.available_width(),
        ui.pixels_per_point(),
        ui.text_style_height(&egui::TextStyle::Body),
        ui.text_style_height(&egui::TextStyle::Small),
        ui.spacing().item_spacing.x,
        ui.spacing().item_spacing.y,
    ];
    if let Some((previous, size)) = ui.data(|data| data.get_temp::<([f32; 6], egui::Vec2)>(id))
        && previous == layout
        && !ui.is_sizing_pass()
        && !ui.is_rect_visible(egui::Rect::from_min_size(ui.cursor().min, size))
        // Offscreen labels still belong in the accessibility tree.
        && !ui.ctx().has_accesskit_node(ui.unique_id())
    {
        ui.allocate_space(size);
        return;
    }
    let rect = ui
        .scope(|ui| {
            super::rows::title(ui, menu);
            group(ui, rows);
        })
        .response
        .rect;
    ui.data_mut(|data| data.insert_temp(id, (layout, rect.size())));
}

#[test]
fn clipped_shortcuts_keep_their_height_and_return_when_scrolled_into_view() {
    let ctx = egui::Context::default();
    let draw = |width, visible: bool| {
        let mut laid_out = false;
        let mut height = 0.;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.set_width(width);
            if !visible {
                ui.set_clip_rect(egui::Rect::NOTHING);
            }
            ui.scope(|ui| {
                shortcut_group(ui, "View", |ui| {
                    laid_out = true;
                    row(ui, "Zoom in", "", |ui| keys(ui, &[COMMAND, "+"]));
                });
            });
            height = ui.min_rect().height();
        });
        out.textures_delta.clear();
        (laid_out, height)
    };
    let (rendered, height) = draw(500., true);
    assert!(rendered && height > 0.);
    assert_eq!(draw(500., false), (false, height));
    assert_eq!(draw(500., true), (true, height));
    assert!(draw(300., false).0);
    ctx.enable_accesskit();
    assert!(draw(300., false).0);
}

/// The shortcuts of the desktop commands, by menu, then the keys of the
/// composer.
pub(super) fn keyboard(ui: &mut Ui, send: SendKey) {
    let mut menus: Vec<&str> = Vec::new();
    for spec in SPECS {
        if spec.chord.is_some() && !menus.contains(&spec.menu) {
            menus.push(spec.menu);
        }
    }
    for menu in menus {
        shortcut_group(ui, menu, |ui| {
            let mut first = true;
            for spec in SPECS.iter().filter(|spec| spec.menu == menu) {
                let Some((key, command, shift, option)) = spec.chord else {
                    continue;
                };
                if !std::mem::take(&mut first) {
                    rule(ui);
                }
                let key = key.symbol_or_name();
                let mut names = Vec::new();
                if command {
                    names.push(COMMAND);
                }
                if option {
                    names.push(OPTION);
                }
                if shift {
                    names.push("Shift");
                }
                names.push(key);
                row(ui, spec.title.trim_end_matches('…'), "", |ui| {
                    keys(ui, &names);
                });
            }
        });
    }
    super::rows::title(ui, "Composer");
    group(ui, |ui| {
        let (sends, line): (&[&str], &[&str]) = match send {
            SendKey::Enter => (&["Enter"], &["Shift", "Enter"]),
            SendKey::CommandEnter => (&[COMMAND, "Enter"], &["Enter"]),
        };
        row(ui, "Send", "Set under Messages.", |ui| keys(ui, sends));
        rule(ui);
        row(ui, "New line", "", |ui| keys(ui, line));
        rule(ui);
        row(ui, "Close a window or a list", "", |ui| {
            keys(ui, &["Escape"]);
        });
    });
}
