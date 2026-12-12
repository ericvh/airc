//! Study 16. The original, intermediate and default painters at the same scale.
use super::{Duotone, FormatIcon, Icon, Outlined};
use crate::icons::{
    inspector::{assert_fits, render},
    study::{COLUMNS, grid},
};
use crate::theme::{
    BACKGROUND, BORDER, HOVER, MUTED, PLACEHOLDER, Palette, RAIL, SIDEBAR, SURFACE, TEXT,
};
use crate::visual_study::{Study, WIDTH, label};
use egui::{Align2, Color32 as C, Painter, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};
use image::RgbaImage;

mod art;
mod mockups;
mod send;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Version {
    Previous,
    Refined,
    Simple,
}
const VERSIONS: [Version; 3] = [Version::Previous, Version::Refined, Version::Simple];
const KEYS: [&str; 3] = ["Previous", "Refined", "Simple"];

impl Version {
    fn paint(self, p: &Painter, icon: Icon, at: Pos2, size: f32, tones: Duotone) {
        Outlined::new(p, at, size, tones).study(self, icon);
    }

    fn heading(self, p: &Painter, origin: Pos2, pal: Palette) {
        let (fg, bg) = if self == Self::Previous {
            (TEXT, SURFACE)
        } else {
            (pal.accent, pal.selected)
        };
        plate(p, origin, 24., 24., 5., bg);
        let i = self as usize;
        label(
            p,
            origin,
            Align2::CENTER_CENTER,
            ["A", "B", "C"][i],
            13.,
            fg,
        );
        label(
            p,
            origin + vec2(22., 0.),
            Align2::LEFT_CENTER,
            KEYS[i],
            15.,
            fg,
        );
    }
}

fn plate(p: &Painter, center: Pos2, w: f32, h: f32, radius: f32, fill: C) {
    p.rect_filled(Rect::from_center_size(center, vec2(w, h)), radius, fill);
}

type Row = (Icon, &'static str, &'static str, C);

const RAIL_ITEMS: [(Icon, &str); 7] = [
    (Icon::Home, "Home"),
    (Icon::Direct, "DMs"),
    (Icon::Unread, "Unread"),
    (Icon::Activity, "Activity"),
    (Icon::Bookmark, "Later"),
    (Icon::Join, "Join"),
    (Icon::Compose, "New"),
];

fn navigation_rows() -> Vec<Row> {
    let mut rows: Vec<_> = RAIL_ITEMS
        .into_iter()
        .map(|(icon, title)| (icon, title, "Rail", RAIL))
        .collect();
    rows.push((Icon::Search, "Search", "Search field", BACKGROUND));
    rows
}

fn composer_rows() -> Vec<Row> {
    let mut rows: Vec<_> = FormatIcon::sheet()
        .into_iter()
        .map(|(kind, title)| (Icon::Formatting(kind), title, "Formatting", SURFACE))
        .collect();
    rows.push((Icon::Attach, "Attach", "File picker", SURFACE));
    rows.push((Icon::Send, "Send", "Glyph only", SURFACE));
    rows
}

fn comparison(study: &Study, pal: Palette, rows: &[Row]) -> RgbaImage {
    grid(
        study,
        pal,
        ("Action", "Placement"),
        rows,
        |p, icon, i, center, size| {
            let (ink, bg) = match icon {
                Icon::Search => (MUTED, BACKGROUND),
                Icon::Formatting(_) | Icon::Attach | Icon::Send => (TEXT, SURFACE),
                _ => (MUTED, RAIL),
            };
            VERSIONS[i].paint(p, icon, center, size, Duotone::of(pal, ink, bg));
        },
    )
}

fn accents(study: &Study, stem: &str, draw: impl Fn(Palette, &str, &str)) {
    study.both(stem, &draw);
    draw(Palette::MINT, "MINT", &format!("{stem}-mint.png"));
}

#[test]
#[ignore = "writes the icon refinement comparison and complete control mockups"]
fn icon_refinement() {
    let nav = Study {
        number: 16,
        title: "Icon refinement",
        description: "Navigation    /    Silhouette, spacing and the distinction between Activity and Notices",
        keys: &KEYS,
        note: "Check the DM icons at 15 pt, the arrow at the door and the weight of each rail destination.",
    };
    accents(&nav, "airc-refinement", |pal, name, file| {
        nav.write(
            file,
            pal,
            name,
            &comparison(&nav, pal, &navigation_rows()),
            &[(
                "Rail and sidebar",
                "21 pt rail    /    15 pt rows    /    Home and one conversation selected",
                &mockups::rail(pal),
            )],
        );
    });
    let composer = Study {
        description: "Composer    /    Tool shapes, grouping and the use of colour",
        note: "Check whether idle tools look active, and whether inline code and code blocks are distinct.",
        ..nav
    };
    accents(&composer, "airc-refinement-composer", |pal, name, file| {
        composer.write(
            file,
            pal,
            name,
            &comparison(&composer, pal, &composer_rows()),
            &[
                (
                    "Empty composer",
                    "17 pt tools    /    19 pt Send    /    No draft",
                    &mockups::composer(pal, false),
                ),
                (
                    "Writing a message",
                    "Same draft with Bold hovered    /    Send enabled",
                    &mockups::composer(pal, true),
                ),
            ],
        );
    });
    let send = Study {
        description: "Send    /    Legibility of the disabled control and the transition to ready",
        note: "A uses the previous green button. B turns the plane to the right. C is the default.",
        ..nav
    };
    accents(&send, "airc-refinement-send", |pal, name, file| {
        send::sheet(&send, pal, name, file)
    });
}

#[test]
fn refinement_glyphs_fit_their_controls() {
    for (icon, title, _, bg) in navigation_rows().into_iter().chain(composer_rows()) {
        for version in VERSIONS {
            for size in COLUMNS.map(|(_, size, _)| size).into_iter().chain([19.]) {
                assert_fits(&format!("{version:?} {title}"), size, |p, center| {
                    version.paint(p, icon, center, size, Duotone::of(Palette::MINT, TEXT, bg));
                });
            }
        }
    }
}

/// Isolate stroke coverage from the coloured fills and the panel behind them.
fn simple_strokes(icon: Icon, size: f32) -> RgbaImage {
    render(vec2(size, size), None, |ui| {
        Version::Simple.paint(
            ui.painter(),
            icon,
            pos2(size / 2., size / 2.),
            size,
            Duotone {
                primary: C::WHITE,
                secondary: C::BLACK,
                background: C::BLACK,
            },
        );
    })
}

#[test]
fn unread_has_four_even_edges() {
    for (_, size, _) in COLUMNS {
        let img = simple_strokes(Icon::Unread, size);
        let mid = img.width() / 2;
        // Sum antialiased coverage through each side, stopping short of the fold.
        let mut widths = [0.; 4];
        for d in 0..mid * 3 / 4 {
            let far = img.width() - 1 - d;
            for (i, (x, y)) in [(mid, d), (mid, far), (d, mid), (far, mid)]
                .into_iter()
                .enumerate()
            {
                widths[i] += f32::from(img.get_pixel(x, y)[0]) / 255.;
            }
        }
        assert!(
            widths
                .iter()
                .all(|w| *w > 1. && (*w - widths[0]).abs() < 0.15),
            "{size} pt envelope borders in pixels: {widths:?}"
        );
    }
}

#[test]
fn join_arrow_clears_the_doorway() {
    for (_, size, _) in COLUMNS {
        let img = simple_strokes(Icon::Join, size);
        let px = |unit: f32| (unit * img.width() as f32 / 24.).round() as u32;
        // Both ends of the jamb must leave a gap before the arrowhead.
        for y in [6., 15.] {
            assert!(
                (px(7.)..px(11.))
                    .any(|x| (px(y)..px(y + 3.)).all(|row| img.get_pixel(x, row)[0] < 64)),
                "{size} pt arrow touches the door near y={y}"
            );
        }
    }
}
