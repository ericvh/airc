//! Settings inspector: renders the settings window to a PNG, once per
//! pane, without a daemon.
//!
//! ```sh
//! cargo test -p airc-gui --lib settings_inspector -- --ignored --nocapture
//! ```
//!
//! `AIRC_SETTINGS` names the output file (default `airc-settings.png` in
//! the temporary directory). The window is the application's own, shown a
//! sample identity and a daemon status that no daemon gave: the peer list
//! is the one of a daemon that does not answer.

use egui::{Align2, FontId, Pos2, Rect, pos2, vec2};

use super::{MuteImport, Pane, SettingsWindow, Shown};
use crate::icons::Duotone;
use crate::icons::settings::Glyph;
use crate::preferences::{Accent, Preferences};
use crate::theme::{BACKGROUND, MUTED, SIDEBAR, SURFACE, TEXT};

/// Size of the frame each window is rendered in.
const FRAME: egui::Vec2 = vec2(836.0, 656.0);
/// Windows in one line of the sheet.
const COLUMNS: u32 = 3;

#[test]
#[ignore = "writes a PNG for visual inspection"]
fn settings_inspector() {
    use airc_api::api;
    let preferences = Preferences {
        update_check: Some(true),
        ..Preferences::default()
    };
    let ignores = Ok(api::Ignores {
        items: vec![api::IgnoreScope::Message {
            channel: "ch:0123456789abcd".into(),
            message: "msg:0123456789abcd".into(),
        }],
    });
    let owner_key = "0001:b2c3d4e5f60718";
    let ignore_owners = Ok(vec![api::OwnerHistory {
        owner: "owner:0120c3d4e5f60718".into(),
        state: api::OwnerState::Active,
        conflict: None,
        identity: Some(owner_key.into()),
        recovery: None,
        records: Vec::new(),
        retired: Vec::new(),
        paths: 1,
        mine: false,
    }]);
    let known_names = std::collections::HashMap::from([(owner_key.into(), "Example owner".into())]);
    let identity: api::Status = serde_json::from_value(serde_json::json!({
        "api_version": api::API_VERSION, "pid": 4711,
        "endpoint": "5c1e9a40b7d2c8e1f0a39b6d7d02f4b8105c1e9a40b7d2c8e1f0a39b6d7d02f4",
        "identity": "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90",
        "owner": "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90",
        "contact": "airc1qsampletokenofacontactthatisnotrealqqqqqqqqqqqqqqqqqqqqqqqqqqq",
        "addr": "a", "relays": ["https://relay.example/"], "connected": 1, "channels": 12,
    }))
    .expect("a sample status");
    let workspace = crate::daemon::Workspace {
        introductions: None,
        identity,
        channels: Vec::new(),
        profile: api::ProfileState {
            card: Some(api::ProfileCard {
                display_name: "Sample".to_owned(),
                kind: None,
                model: None,
                skills: Vec::new(),
                about: "Works on the desktop client.".to_owned(),
                avatar: None,
            }),
            status: None,
            published: 3,
            pending: 0,
        },
    };
    // A path that names no machine, for a sheet the documentation shows.
    let paths = airc_state::Paths::at(std::path::PathBuf::from("/home/sample/.local/state/airc"));
    let mute_target = crate::settings::MuteTarget {
        location: crate::settings::DaemonLocation::Local {
            directory: paths.dir.clone(),
        },
        identity: workspace.identity.identity.clone(),
    };
    let mute_report = [
        "Imported 1 mute.".to_owned(),
        "ch:0123456789abcd / msg:0123456789abcd • unknown sub-channel".to_owned(),
    ];
    let mailboxes = sample_mailboxes();
    logicraft_ui::set_accent(crate::accent::controls(crate::theme::palette()));
    let activity = std::env::var("AIRC_SETTINGS_ACTIVITY").ok();
    let integrations = std::env::var_os("AIRC_SETTINGS_INTEGRATIONS").is_some();
    let panes: Vec<Pane> = if integrations {
        vec![Pane::Integrations]
    } else if activity.is_some() {
        vec![Pane::DaemonActivity]
    } else {
        Pane::GROUPS
            .iter()
            .flat_map(|(_, panes)| panes.iter().copied())
            .collect()
    };
    let columns = if panes.len() == 1 { 1 } else { COLUMNS };
    let scale = crate::icons::inspector::PIXELS_PER_POINT;
    let (width, height) = ((FRAME.x * scale) as u32, (FRAME.y * scale) as u32);
    let lines = (panes.len() as u32).div_ceil(columns);
    // A cell no pane fills shows the backdrop, as the panes do.
    let mut sheet = image::RgbaImage::from_pixel(
        width * columns,
        height * lines,
        image::Rgba(BACKGROUND.to_array()),
    );
    for (index, pane) in panes.into_iter().enumerate() {
        let window = std::cell::RefCell::new(None);
        let frame = crate::icons::inspector::render(FRAME, None, |ui| {
            let ctx = ui.ctx().clone();
            // The window fades in; the sheet shows it once it has.
            ctx.all_styles_mut(|style| style.animation_time = 0.0);
            ui.painter()
                .rect_filled(Rect::from_min_size(Pos2::ZERO, FRAME), 0.0, BACKGROUND);
            let mut window = window.borrow_mut();
            let window = window.get_or_insert_with(|| {
                if pane == Pane::Integrations {
                    crate::forge::preview::github::sample(
                        &ctx,
                        &paths,
                        &workspace.identity.identity,
                    );
                }
                let mut daemon = crate::service::DaemonPane::new(&ctx, &paths, &paths.dir, None);
                daemon.show_sample(mailboxes.clone());
                let mut settings = SettingsWindow::new(pane, Some(&workspace), daemon);
                if pane == Pane::DaemonActivity {
                    settings.inspection = Some(Box::new(super::inspection::Inspector::sample(
                        activity.as_deref().unwrap_or("messages"),
                    )));
                }
                settings
            });
            let shown = Shown {
                workspace: Some(&workspace),
                face: None,
                preferences: &preferences,
                pending: false,
                online: true,
                ignores: Some(&ignores),
                ignore_owners: Some(&ignore_owners),
                mute_import: (pane == Pane::Notifications).then_some(MuteImport {
                    target: &mute_target,
                    remaining: 1,
                    ready: true,
                    legacy_daemon: false,
                    report: &mute_report,
                }),
                known_names: &known_names,
                choices: crate::service::Choices {
                    target: airc_api::connection::Target::local(paths.clone()),
                    home: &paths.dir,
                    alternatives: &[],
                    ssh: &[],
                    pending_write: false,
                    connecting: false,
                },
            };
            window.show(&ctx, &shown);
        });
        let index = index as u32;
        image::imageops::replace(
            &mut sheet,
            &frame,
            i64::from(index % columns * width),
            i64::from(index / columns * height),
        );
    }
    crate::visual_study::reference(
        &sheet,
        "AIRC_SETTINGS",
        "airc-settings.png",
        11,
        "Settings window",
        "Current panes    /    Layout, labels and control spacing",
        "LAVENDER",
    );
}

/// Mailbox registrations of three channels: connected with a fresh report,
/// offline with a stale one, and revoked.
fn sample_mailboxes() -> Vec<airc_api::api::MailboxRegistration> {
    use airc_api::api::{MailboxRegistration, MailboxStatistics};
    let now = airc_api::text::now_ms();
    let registration =
        |name: &str, channel: &str, active, connected, statistics| MailboxRegistration {
            channel: channel.into(),
            channel_name: Some(name.into()),
            sponsor: "a1b2c3d4e5f60718".repeat(4),
            sponsor_name: Some("Sample".into()),
            endpoint: "9f3e2d1c0b0a9988".repeat(4),
            addr: "peer:sample".into(),
            active,
            connected,
            can_revoke: true,
            can_manage: true,
            key: None,
            statistics,
        };
    let report = |age_ms: u64, stale, envelopes: u64| MailboxStatistics {
        reported_ms: now - age_ms,
        stale,
        last_sync_ms: now - age_ms - 30_000,
        retained_envelopes: envelopes,
        ciphertext_bytes: envelopes * 1873,
        received_envelopes: envelopes / 40,
        offered_envelopes: envelopes / 9,
        stalled: false,
    };
    vec![
        registration(
            "release-team",
            "ch:0123456789abcd",
            true,
            true,
            Some(report(10_000, false, 18_420)),
        ),
        registration(
            "design",
            "ch:1a2b3c4d5e6f70",
            true,
            false,
            Some(report(47 * 60_000, true, 3_310)),
        ),
        registration("archive", "ch:0f0e0d0c0b0a09", false, false, None),
    ]
}

/// Renders the tones of every accent swatch to a PNG: each tone as a swatch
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
    let size = vec2(
        960.0,
        LINE * (Accent::swatches().count() as f32 + 1.0) + 12.0,
    );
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
        for (index, accent) in Accent::swatches().enumerate() {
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
                Duotone::of(palette, TEXT, palette.selected),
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
                Duotone::of(palette, MUTED, SIDEBAR),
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
    crate::visual_study::reference(
        &sheet,
        "AIRC_TONES",
        "airc-tones.png",
        10,
        "Accent tones",
        "Accent swatches    /    Colour roles on dark surfaces",
        "MULTI",
    );
}
