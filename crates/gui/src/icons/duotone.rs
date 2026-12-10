//! Duo-tone boards: studies of glyphs drawn in two tones, the second a
//! shade of the accent. They render with the glyph inspector's renderer and
//! are not used by the application.
//!
//! ```sh
//! cargo test -p airc-gui --lib duotone -- --ignored
//! ```
//!
//! `AIRC_BOARDS` names the output directory (default `airc-boards` in the
//! temporary directory). Each test writes one board:
//!
//! - `duotone-styles.png`: twelve glyphs as outline, outline over an accent
//!   fill (tint), solid duo-tone, and line duo-tone, at 48, 21, 17, and 13
//!   points.
//! - `duotone-shades.png`: tint and solid in the rail's idle, hover, and
//!   selected states at three shade strengths.
//! - `duotone-context.png`: a rail, a menu, and a toolbar in each style.
//! - `duotone-strategies.png`: one rail per way of showing selection, with
//!   one destination selected and one hovered.
//! - `duotone-pairs.png`: each rail glyph idle beside selected, per
//!   strategy.
//! - `duotone-contrast.png`: contrast ratios of the tones per strategy.

use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};

use super::inspector::render;
use super::{DUOTONE_FILL, DUOTONE_LIFT, Duotone, Icon, Pen, arc, fillet};
use crate::theme::{
    ACCENT, BORDER, MUTED, ON_ACCENT, RAIL, SELECTED, SIDEBAR, SURFACE, TEXT, TOOLBAR,
};

/// How a glyph is drawn.
#[derive(Clone, Copy, PartialEq)]
enum Style {
    /// The application's outline glyph.
    Outline,
    /// The outline over its secondary region filled with the shade.
    Tint,
    /// The secondary region filled with the shade, primary details over it.
    Solid,
    /// The outline in the shade, its primary details in the primary tone.
    Line,
}

impl Style {
    fn name(self) -> &'static str {
        match self {
            Self::Outline => "Outline (today)",
            Self::Tint => "Tint: outline + accent fill",
            Self::Solid => "Solid duo-tone",
            Self::Line => "Line duo-tone",
        }
    }

    /// Strength of the accent shade over the background on the styles
    /// board.
    fn strength(self) -> f32 {
        match self {
            Self::Outline => 0.0,
            Self::Tint => 0.22,
            Self::Solid => 0.45,
            Self::Line => 0.8,
        }
    }
}

/// A glyph of the study, with its split into a secondary region and
/// primary details.
#[derive(Clone, Copy)]
enum Subject {
    Home,
    Direct,
    Unread,
    Bookmark,
    Bell,
    Person,
    PersonAdd,
    ShieldCheck,
    Lock,
    Folder,
    Calendar,
    Issue,
    Send,
    Archive,
    React,
}

/// The rail's destinations, in order.
const RAIL_SUBJECTS: [(Subject, &str); 6] = [
    (Subject::Home, "Home"),
    (Subject::Direct, "DMs"),
    (Subject::Unread, "Unread"),
    (Subject::Bookmark, "Later"),
    (Subject::Bell, "Activity"),
    (Subject::Person, "You"),
];

/// The glyphs of the styles board.
const STYLE_SUBJECTS: [(Subject, &str); 12] = [
    (Subject::Home, "Home"),
    (Subject::Direct, "Direct"),
    (Subject::PersonAdd, "PersonAdd"),
    (Subject::ShieldCheck, "ShieldCheck"),
    (Subject::Bell, "Bell"),
    (Subject::Lock, "Lock"),
    (Subject::Folder, "Folder"),
    (Subject::Calendar, "Calendar"),
    (Subject::Issue, "Issue"),
    (Subject::Send, "Send"),
    (Subject::Archive, "Archive"),
    (Subject::React, "React"),
];

type Points = Vec<(f32, f32)>;

/// Fills a convex polygon given in grid units.
type Fill<'a> = dyn Fn(&[(f32, f32)]) + 'a;

fn rect(a: (f32, f32), b: (f32, f32), radius: f32) -> Points {
    fillet(&[a, (b.0, a.1), b, (a.0, b.1)], true, |_| radius)
}

fn disc(center: (f32, f32), radius: f32) -> Points {
    let mut points = arc(center, radius, 0., 360.);
    points.pop();
    points
}

impl Subject {
    fn icon(self) -> Icon {
        match self {
            Self::Home => Icon::Home,
            Self::Direct => Icon::Direct,
            Self::Unread => Icon::Unread,
            Self::Bookmark => Icon::Bookmark,
            Self::Bell => Icon::Bell,
            Self::Person => Icon::Person,
            Self::PersonAdd => Icon::PersonAdd,
            Self::ShieldCheck => Icon::ShieldCheck,
            Self::Lock => Icon::Lock,
            Self::Folder => Icon::Folder,
            Self::Calendar => Icon::Calendar,
            Self::Issue => Icon::Issue,
            Self::Send => Icon::Send,
            Self::Archive => Icon::Archive,
            Self::React => Icon::React,
        }
    }

    /// The secondary region as convex pieces. Pieces may overlap: every
    /// tone is opaque.
    fn secondary(self) -> Vec<Points> {
        if let Some(body) = self.icon().duotone_body() {
            return body;
        }
        match self {
            Self::Bell => {
                let mut dome = arc((12., 9.5), 6., 180., 360.);
                dome.extend([(18., 15.), (6., 15.)]);
                vec![dome, vec![(6., 14.), (18., 14.), (20.5, 17.), (3.5, 17.)]]
            }
            Self::PersonAdd => vec![
                disc((8.5, 7.5), 4.),
                fillet(
                    &[
                        (2., 21.),
                        (2., 18.25),
                        (5.5, 15.),
                        (11.5, 15.),
                        (15., 18.25),
                        (15., 21.),
                    ],
                    true,
                    |_| 3.0,
                ),
            ],
            Self::ShieldCheck => vec![fillet(
                &[
                    (12., 2.5),
                    (20.5, 6.),
                    (19.5, 13.),
                    (17., 17.5),
                    (12., 21.5),
                    (7., 17.5),
                    (4.5, 13.),
                    (3.5, 6.),
                ],
                true,
                |_| 1.5,
            )],
            Self::Lock => vec![rect((4.5, 10.5), (19.5, 21.), 2.5)],
            Self::Folder => vec![
                fillet(
                    &[(2.5, 4.5), (9.5, 4.5), (12., 7.5), (2.5, 8.)],
                    true,
                    |_| 1.5,
                ),
                rect((2.5, 7.), (21.5, 19.5), 1.75),
            ],
            Self::Calendar => vec![rect((3.5, 5.), (20.5, 21.), 2.5)],
            Self::Issue => vec![disc((12., 12.), 8.5)],
            Self::Send => vec![vec![(21., 3.), (9., 14.5), (13.5, 21.)]],
            Self::Archive => vec![rect((4.5, 8.), (19.5, 20.5), 2.0)],
            Self::React => vec![disc((9.75, 14.25), 7.25)],
            Self::Home | Self::Direct | Self::Unread | Self::Bookmark | Self::Person => Vec::new(),
        }
    }

    /// The primary details of the solid style, drawn over the secondary
    /// region. `fill` fills a convex polygon in the primary tone.
    fn primary(self, pen: &Pen<'_>, fill: &Fill<'_>, background: Color32) {
        if self.icon().duotone_body().is_some() {
            self.icon().duotone_details(pen, background);
            return;
        }
        match self {
            Self::Bell => {
                let mut clapper = arc((12., 19.), 2.5, 0., 180.);
                clapper.push((14.5, 19.));
                fill(&clapper);
            }
            Self::PersonAdd => {
                pen.line((16.5, 9.), (22., 9.));
                pen.line((19.25, 6.25), (19.25, 11.75));
            }
            Self::ShieldCheck => pen.path(&[(8.5, 12.), (11., 14.5), (15.5, 9.5)]),
            Self::Lock => {
                let mut shackle = vec![(8., 10.5)];
                shackle.extend(arc((12., 7.), 4., 180., 360.));
                shackle.push((16., 10.5));
                pen.curve(&shackle, false);
                pen.line((12., 14.75), (12., 16.75));
            }
            Self::Folder => fill(&rect((2.5, 10.), (21.5, 19.5), 1.75)),
            Self::Calendar => {
                fill(&fillet(
                    &[(3.5, 5.), (20.5, 5.), (20.5, 10.), (3.5, 10.)],
                    true,
                    |i| if i < 2 { 2.5 } else { 0.0 },
                ));
                pen.line((8., 3.), (8., 7.));
                pen.line((16., 3.), (16., 7.));
                pen.dot(12., 15.5, 1.6);
            }
            Self::Issue => pen.dot(12., 12., 2.6),
            Self::Send => fill(&[(21., 3.), (2.5, 10.5), (9., 14.5)]),
            Self::Archive => {
                fill(&rect((3., 3.5), (21., 8.), 1.5));
                pen.line((12., 11.), (12., 17.5));
                pen.path(&[(9.5, 15.), (12., 17.5), (14.5, 15.)]);
            }
            Self::React => {
                pen.dot(7.25, 12.5, 1.3);
                pen.dot(12.25, 12.5, 1.3);
                pen.curve(&arc((9.75, 14.25), 3.9, 35., 145.), false);
                pen.line((19., 2.25), (19., 7.75));
                pen.line((16.25, 5.), (21.75, 5.));
            }
            Self::Home | Self::Direct | Self::Unread | Self::Bookmark | Self::Person => {}
        }
    }

    /// The part of the outline that keeps the primary tone in the line
    /// style.
    fn detail(self, pen: &Pen<'_>) {
        match self {
            Self::Home => pen.path(&[(10., 20.5), (10., 15.), (14., 15.), (14., 20.5)]),
            Self::Direct => pen.path_corners(&[
                (18., 7.5, 0.0),
                (21.5, 7.5, 3.0),
                (21.5, 21., 0.9),
                (17., 17.5, 1.5),
                (11., 17.5, 3.0),
                (11., 15.5, 0.0),
            ]),
            Self::Unread => pen.path(&[
                (2.5, 13.),
                (8., 13.),
                (9.5, 15.5),
                (14.5, 15.5),
                (16., 13.),
                (21.5, 13.),
            ]),
            Self::Bookmark => pen.line((5.5, 7.), (18.5, 7.)),
            Self::Bell => pen.path(&[(9.5, 20.), (11., 21.), (13., 21.), (14.5, 20.)]),
            Self::Person => pen.circle(12., 7.5, 4.5),
            Self::PersonAdd => {
                pen.line((16.5, 9.), (22., 9.));
                pen.line((19.25, 6.25), (19.25, 11.75));
            }
            Self::ShieldCheck => pen.path(&[(8.5, 12.), (11., 14.5), (15.5, 9.5)]),
            Self::Lock => pen.line((12., 14.75), (12., 16.75)),
            Self::Folder => pen.line((2.5, 10.5), (21.5, 10.5)),
            Self::Calendar => {
                pen.line((8., 3.), (8., 7.));
                pen.line((16., 3.), (16., 7.));
                pen.dot(12., 15.5, 1.5);
            }
            Self::Issue => pen.dot(12., 12., 2.2),
            Self::Send => pen.line((9., 14.5), (21., 3.)),
            Self::Archive => {
                pen.line((12., 11.5), (12., 17.5));
                pen.path(&[(9.5, 15.), (12., 17.5), (14.5, 15.)]);
            }
            Self::React => {
                pen.dot(7.25, 12.5, 1.2);
                pen.dot(12.25, 12.5, 1.2);
                pen.curve(&arc((9.75, 14.25), 3.9, 35., 145.), false);
                pen.line((19., 2.25), (19., 7.75));
                pen.line((16.25, 5.), (21.75, 5.));
            }
        }
    }

    /// Paints the glyph in `style` centred on `center`.
    fn paint(self, painter: &Painter, style: Style, center: Pos2, size: f32, tones: Duotone) {
        let scale = size / 24.0;
        let pen = |color: Color32| Pen {
            painter,
            origin: center - vec2(size, size) * 0.5,
            scale,
            stroke: Stroke::new((1.9 * scale).max(1.1), color),
        };
        let filler = |color: Color32| {
            let pen = pen(color);
            move |points: &[(f32, f32)]| {
                let points: Vec<Pos2> = points.iter().map(|&point| pen.at(point)).collect();
                painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
            }
        };
        let secondary = || {
            let fill = filler(tones.secondary);
            for piece in self.secondary() {
                fill(&piece);
            }
        };
        match style {
            Style::Outline => self.icon().paint(painter, center, size, tones.primary),
            Style::Tint => {
                secondary();
                self.icon().paint(painter, center, size, tones.primary);
            }
            Style::Solid => {
                secondary();
                self.primary(
                    &pen(tones.primary),
                    &filler(tones.primary),
                    tones.background,
                );
            }
            Style::Line => {
                self.icon().paint(painter, center, size, tones.secondary);
                self.detail(&pen(tones.primary));
            }
        }
    }
}

/// Relative luminance of an sRGB colour, as WCAG 2 defines it.
fn luminance(color: Color32) -> f32 {
    let [r, g, b, _] = color.to_array();
    let linear = |channel: u8| {
        let c = f32::from(channel) / 255.0;
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// WCAG 2 contrast ratio between two colours, from 1 to 21.
fn contrast(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// A state of a rail destination.
#[derive(Clone, Copy, PartialEq)]
enum State {
    Idle,
    Hover,
    Selected,
}

/// A way of showing the rail's states with duo-tone glyphs.
#[derive(Clone, Copy)]
enum Strategy {
    /// Today: outline glyphs, a green pill when selected.
    Outline,
    /// The idle duo-tone kept when selected, on the green pill.
    Same,
    /// The fill darkens below the pill when selected.
    Deepen,
    /// The fill turns full accent and the details dark when selected.
    Invert,
    /// The fill turns neutral when selected.
    Neutral,
    /// Grey duo-tone when idle, accent duo-tone when selected.
    Colourise,
    /// No pill: the glyph alone carries the selection.
    Bare,
    /// A neutral pill, so the accent fill has nothing to compete with.
    GreyPill,
    /// The fill brightens above the pill and the details turn white.
    Lift,
    /// Selected: the accent outline over a fill darker than the pill.
    OutlineOnSelect,
    /// Selected: the accent outline over a fill a little lighter than the
    /// pill.
    TintOnSelect,
}

const STRATEGIES: [Strategy; 11] = [
    Strategy::Outline,
    Strategy::Same,
    Strategy::Deepen,
    Strategy::Invert,
    Strategy::Neutral,
    Strategy::Colourise,
    Strategy::Bare,
    Strategy::GreyPill,
    Strategy::Lift,
    Strategy::OutlineOnSelect,
    Strategy::TintOnSelect,
];

impl Strategy {
    fn letter(self) -> &'static str {
        match self {
            Self::Outline => "A",
            Self::Same => "B",
            Self::Deepen => "C",
            Self::Invert => "D",
            Self::Neutral => "E",
            Self::Colourise => "F",
            Self::Bare => "G",
            Self::GreyPill => "H",
            Self::Lift => "I",
            Self::OutlineOnSelect => "J",
            Self::TintOnSelect => "K",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Outline => "Outline",
            Self::Same => "Same",
            Self::Deepen => "Deepen",
            Self::Invert => "Invert",
            Self::Neutral => "Neutral",
            Self::Colourise => "Colourise",
            Self::Bare => "No pill",
            Self::GreyPill => "Grey pill",
            Self::Lift => "Lift",
            Self::OutlineOnSelect => "Outline sel.",
            Self::TintOnSelect => "Tint sel.",
        }
    }

    fn style(self, state: State) -> Style {
        match (self, state) {
            (Self::Outline, _) => Style::Outline,
            (Self::OutlineOnSelect | Self::TintOnSelect, State::Selected) => Style::Tint,
            _ => Style::Solid,
        }
    }

    /// The pill behind the glyph in `state`, if any.
    fn pill(self, state: State) -> Option<Color32> {
        match (self, state) {
            (_, State::Idle) | (Self::Bare, State::Selected) => None,
            (_, State::Hover) => Some(SURFACE),
            (Self::GreyPill, State::Selected) => Some(SURFACE),
            (_, State::Selected) => Some(SELECTED),
        }
    }

    /// The tones of a glyph in `state`.
    fn tones(self, state: State) -> Duotone {
        let background = self.pill(state).unwrap_or(RAIL);
        let accent = |t| background.lerp_to_gamma(ACCENT, t);
        let (primary, secondary) = match (self, state) {
            (Self::Colourise, State::Idle) => (MUTED, background.lerp_to_gamma(MUTED, 0.35)),
            (Self::Colourise, State::Hover) => (TEXT, background.lerp_to_gamma(TEXT, 0.3)),
            (_, State::Idle) => (MUTED, accent(DUOTONE_FILL)),
            (_, State::Hover) => (TEXT, accent(DUOTONE_FILL)),
            (Self::Outline | Self::Same, State::Selected) => (ACCENT, accent(DUOTONE_FILL)),
            (Self::Deepen, State::Selected) => (ACCENT, SELECTED.lerp_to_gamma(RAIL, 0.7)),
            (Self::Invert, State::Selected) => (ON_ACCENT, ACCENT),
            (Self::Neutral, State::Selected) => (ACCENT, background.lerp_to_gamma(TEXT, 0.3)),
            (Self::Colourise, State::Selected) => (TEXT, accent(0.7)),
            (Self::Bare, State::Selected) => (ACCENT, accent(0.55)),
            (Self::GreyPill, State::Selected) => (ACCENT, accent(0.5)),
            (Self::Lift, State::Selected) => (TEXT, accent(DUOTONE_LIFT)),
            (Self::OutlineOnSelect, State::Selected) => (ACCENT, SELECTED.lerp_to_gamma(RAIL, 0.6)),
            (Self::TintOnSelect, State::Selected) => (ACCENT, accent(0.18)),
        };
        Duotone {
            primary,
            secondary,
            background,
        }
    }

    /// The colour of a destination's label in `state`.
    fn label(self, state: State) -> Color32 {
        match state {
            State::Idle => MUTED,
            State::Hover => TEXT,
            State::Selected => ACCENT,
        }
    }
}

fn label(painter: &Painter, at: Pos2, align: Align2, text: &str, size: f32, color: Color32) {
    painter.text(at, align, text, FontId::proportional(size), color);
}

/// Writes `image` as `name` in the boards directory.
fn save(image: &image::RgbaImage, name: &str) {
    let directory = std::env::var_os("AIRC_BOARDS").map_or_else(
        || std::env::temp_dir().join("airc-boards"),
        std::path::PathBuf::from,
    );
    std::fs::create_dir_all(&directory).expect("create the boards directory");
    let path = directory.join(name);
    image.save(&path).expect("write the board");
    println!("board: {}", path.display());
}

const STYLES: [Style; 4] = [Style::Outline, Style::Tint, Style::Solid, Style::Line];

#[test]
#[ignore = "writes a board for visual study"]
fn duotone_styles() {
    let (left, column, row, top) = (96.0, 168.0, 64.0, 34.0);
    let size = vec2(
        left + column * STYLES.len() as f32 + 8.0,
        top + row * STYLE_SUBJECTS.len() as f32 + 8.0,
    );
    let board = render(size, None, |ui| {
        let p = ui.painter();
        p.rect_filled(Rect::from_min_size(Pos2::ZERO, size), 0.0, TOOLBAR);
        for (c, style) in STYLES.into_iter().enumerate() {
            let x = left + column * c as f32;
            label(
                p,
                pos2(x + 4.0, 16.0),
                Align2::LEFT_CENTER,
                style.name(),
                12.0,
                MUTED,
            );
        }
        for (r, (subject, name)) in STYLE_SUBJECTS.into_iter().enumerate() {
            let y = top + row * r as f32 + row / 2.0;
            label(p, pos2(10.0, y), Align2::LEFT_CENTER, name, 12.0, MUTED);
            for (c, style) in STYLES.into_iter().enumerate() {
                let x = left + column * c as f32;
                let tones = Duotone::accent(TOOLBAR, TEXT, style.strength());
                subject.paint(p, style, pos2(x + 28.0, y), 48.0, tones);
                for (k, s) in [21.0, 17.0, 13.0].into_iter().enumerate() {
                    subject.paint(p, style, pos2(x + 76.0 + 30.0 * k as f32, y), s, tones);
                }
            }
        }
    });
    save(&board, "duotone-styles.png");
}

#[test]
#[ignore = "writes a board for visual study"]
fn duotone_shades() {
    let states = [
        ("idle", RAIL, MUTED),
        ("hover", SURFACE, TEXT),
        ("selected", SELECTED, ACCENT),
    ];
    let strengths = [0.2, 0.35, 0.55];
    let subjects = [
        (Subject::Home, "Home"),
        (Subject::Bell, "Bell"),
        (Subject::ShieldCheck, "ShieldCheck"),
        (Subject::Folder, "Folder"),
        (Subject::Calendar, "Calendar"),
        (Subject::React, "React"),
    ];
    let (left, cell, top, gap) = (150.0, 44.0, 52.0, 8.0);
    let size = vec2(
        left + cell * 9.0 + gap * 2.0 + 16.0,
        top + cell * (subjects.len() * 2) as f32 + 10.0,
    );
    let board = render(size, None, |ui| {
        let p = ui.painter();
        p.rect_filled(Rect::from_min_size(Pos2::ZERO, size), 0.0, SIDEBAR);
        let column =
            |s: usize, k: usize| left + (cell * 3.0 + gap) * s as f32 + cell * (k as f32 + 0.5);
        for (s, (state, _, _)) in states.iter().enumerate() {
            label(
                p,
                pos2(column(s, 1), 14.0),
                Align2::CENTER_CENTER,
                state,
                12.0,
                TEXT,
            );
            for (k, t) in strengths.iter().enumerate() {
                let text = format!("{:.0}%", t * 100.0);
                label(
                    p,
                    pos2(column(s, k), 34.0),
                    Align2::CENTER_CENTER,
                    &text,
                    10.5,
                    MUTED,
                );
            }
        }
        let rows = subjects
            .into_iter()
            .flat_map(|subject| [(subject, Style::Tint), (subject, Style::Solid)]);
        for (r, ((subject, name), style)) in rows.enumerate() {
            let y = top + cell * r as f32 + cell / 2.0;
            let kind = if style == Style::Tint {
                "tint"
            } else {
                "solid"
            };
            label(
                p,
                pos2(10.0, y),
                Align2::LEFT_CENTER,
                &format!("{name} · {kind}"),
                11.5,
                MUTED,
            );
            for (s, &(_, background, primary)) in states.iter().enumerate() {
                for (k, &t) in strengths.iter().enumerate() {
                    let center = pos2(column(s, k), y);
                    p.rect_filled(
                        Rect::from_center_size(center, vec2(36.0, 32.0)),
                        8.0,
                        background,
                    );
                    subject.paint(
                        p,
                        style,
                        center,
                        21.0,
                        Duotone::accent(background, primary, t),
                    );
                }
            }
        }
    });
    save(&board, "duotone-shades.png");
}

#[test]
#[ignore = "writes a board for visual study"]
fn duotone_context() {
    let styles = [Style::Outline, Style::Tint, Style::Solid];
    let (width, height) = (300.0, 330.0);
    let size = vec2(width * styles.len() as f32, height);
    let board = render(size, None, |ui| {
        let p = ui.painter();
        p.rect_filled(Rect::from_min_size(Pos2::ZERO, size), 0.0, SIDEBAR);
        for (i, style) in styles.into_iter().enumerate() {
            let x0 = width * i as f32;
            let strength = if style == Style::Tint { 0.25 } else { 0.45 };
            label(
                p,
                pos2(x0 + 12.0, 16.0),
                Align2::LEFT_CENTER,
                style.name(),
                12.0,
                TEXT,
            );
            let rail = Rect::from_min_size(pos2(x0 + 8.0, 32.0), vec2(64.0, 290.0));
            p.rect_filled(rail, 8.0, RAIL);
            for (k, (subject, name)) in RAIL_SUBJECTS.into_iter().take(5).enumerate() {
                let cy = rail.top() + 26.0 + 56.0 * k as f32;
                let icon = Rect::from_center_size(pos2(rail.center().x, cy), vec2(33.0, 30.0));
                let (background, primary) = if k == 0 {
                    (SELECTED, ACCENT)
                } else {
                    (RAIL, MUTED)
                };
                if k == 0 {
                    p.rect_filled(icon, 8.0, SELECTED);
                }
                subject.paint(
                    p,
                    style,
                    icon.center(),
                    21.0,
                    Duotone::accent(background, primary, strength),
                );
                label(
                    p,
                    pos2(rail.center().x, cy + 24.0),
                    Align2::CENTER_CENTER,
                    name,
                    10.5,
                    primary,
                );
            }
            let menu = Rect::from_min_size(pos2(x0 + 84.0, 40.0), vec2(204.0, 192.0));
            p.rect_filled(menu, 8.0, SURFACE);
            p.rect_stroke(menu, 8.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
            for (k, (subject, text)) in [
                (Subject::ShieldCheck, "Grant access…"),
                (Subject::PersonAdd, "Invite participants…"),
                (Subject::Bell, "Mute notifications"),
                (Subject::Archive, "Archive channel"),
                (Subject::Lock, "Request channel keys…"),
                (Subject::React, "Add emoji reaction"),
            ]
            .into_iter()
            .enumerate()
            {
                let cy = menu.top() + 21.0 + 30.0 * k as f32;
                let at = pos2(menu.left() + 18.0, cy);
                subject.paint(
                    p,
                    style,
                    at,
                    15.0,
                    Duotone::accent(SURFACE, MUTED, strength),
                );
                label(
                    p,
                    pos2(menu.left() + 34.0, cy),
                    Align2::LEFT_CENTER,
                    text,
                    13.0,
                    TEXT,
                );
            }
            let toolbar = Rect::from_min_size(pos2(x0 + 84.0, 250.0), vec2(204.0, 40.0));
            p.rect_filled(toolbar, 6.0, TOOLBAR);
            for (k, subject) in [
                Subject::Issue,
                Subject::Send,
                Subject::Lock,
                Subject::React,
                Subject::Folder,
            ]
            .into_iter()
            .enumerate()
            {
                let at = pos2(toolbar.left() + 22.0 + 40.0 * k as f32, toolbar.center().y);
                subject.paint(p, style, at, 17.0, Duotone::accent(TOOLBAR, TEXT, strength));
            }
        }
    });
    save(&board, "duotone-context.png");
}

/// Draws one rail destination in `state` under `strategy`.
fn destination(
    p: &Painter,
    strategy: Strategy,
    subject: Subject,
    name: &str,
    center: Pos2,
    state: State,
) {
    let icon = Rect::from_center_size(center, vec2(33.0, 30.0));
    if let Some(pill) = strategy.pill(state) {
        p.rect_filled(icon, 8.0, pill);
    }
    subject.paint(
        p,
        strategy.style(state),
        center,
        21.0,
        strategy.tones(state),
    );
    label(
        p,
        center + vec2(0.0, 24.0),
        Align2::CENTER_CENTER,
        name,
        10.5,
        strategy.label(state),
    );
}

#[test]
#[ignore = "writes a board for visual study"]
fn duotone_strategies() {
    let (width, top, step) = (84.0, 44.0, 56.0);
    let size = vec2(
        width * STRATEGIES.len() as f32 + 8.0,
        top + step * RAIL_SUBJECTS.len() as f32 + 12.0,
    );
    let board = render(size, None, |ui| {
        let p = ui.painter();
        p.rect_filled(Rect::from_min_size(Pos2::ZERO, size), 0.0, SIDEBAR);
        for (i, strategy) in STRATEGIES.into_iter().enumerate() {
            let rail = Rect::from_min_size(
                pos2(8.0 + width * i as f32, top - 8.0),
                vec2(width - 8.0, step * RAIL_SUBJECTS.len() as f32 + 8.0),
            );
            let title = format!("{} · {}", strategy.letter(), strategy.name());
            label(
                p,
                pos2(rail.center().x, 16.0),
                Align2::CENTER_CENTER,
                &title,
                11.0,
                TEXT,
            );
            p.rect_filled(rail, 8.0, RAIL);
            for (k, (subject, name)) in RAIL_SUBJECTS.into_iter().enumerate() {
                let state = match k {
                    0 => State::Selected,
                    1 => State::Hover,
                    _ => State::Idle,
                };
                let center = pos2(rail.center().x, top + 14.0 + step * k as f32);
                destination(p, strategy, subject, name, center, state);
            }
        }
    });
    save(&board, "duotone-strategies.png");
}

#[test]
#[ignore = "writes a board for visual study"]
fn duotone_pairs() {
    let (left, column, row, top) = (70.0, 92.0, 46.0, 40.0);
    let size = vec2(
        left + column * STRATEGIES.len() as f32 + 8.0,
        top + row * RAIL_SUBJECTS.len() as f32 + 8.0,
    );
    let board = render(size, None, |ui| {
        let p = ui.painter();
        p.rect_filled(Rect::from_min_size(Pos2::ZERO, size), 0.0, RAIL);
        for (c, strategy) in STRATEGIES.into_iter().enumerate() {
            let x = left + column * c as f32 + column / 2.0;
            let title = format!("{} · {}", strategy.letter(), strategy.name());
            label(p, pos2(x, 18.0), Align2::CENTER_CENTER, &title, 11.0, TEXT);
        }
        for (r, (subject, name)) in RAIL_SUBJECTS.into_iter().enumerate() {
            let y = top + row * r as f32 + row / 2.0;
            label(p, pos2(10.0, y), Align2::LEFT_CENTER, name, 11.5, MUTED);
            for (c, strategy) in STRATEGIES.into_iter().enumerate() {
                let x = left + column * c as f32 + column / 2.0;
                for (dx, state) in [(-20.0, State::Idle), (20.0, State::Selected)] {
                    let center = pos2(x + dx, y);
                    if let Some(pill) = strategy.pill(state) {
                        p.rect_filled(Rect::from_center_size(center, vec2(33.0, 30.0)), 8.0, pill);
                    }
                    subject.paint(
                        p,
                        strategy.style(state),
                        center,
                        21.0,
                        strategy.tones(state),
                    );
                }
            }
        }
    });
    save(&board, "duotone-pairs.png");
}

#[test]
#[ignore = "writes a board for visual study"]
fn duotone_contrast() {
    let columns = [
        "fill / rail, idle",
        "fill / pill, selected",
        "detail / fill, selected",
        "fill, idle → selected",
    ];
    let (left, column, row, top) = (130.0, 150.0, 26.0, 40.0);
    let size = vec2(
        left + column * columns.len() as f32 + 8.0,
        top + row * STRATEGIES.len() as f32 + 34.0,
    );
    let board = render(size, None, |ui| {
        let p = ui.painter();
        p.rect_filled(Rect::from_min_size(Pos2::ZERO, size), 0.0, SIDEBAR);
        for (c, text) in columns.iter().enumerate() {
            let x = left + column * c as f32 + column / 2.0;
            label(p, pos2(x, 20.0), Align2::CENTER_CENTER, text, 11.5, TEXT);
        }
        for (r, strategy) in STRATEGIES.into_iter().enumerate() {
            let y = top + row * r as f32 + row / 2.0;
            let title = format!("{} · {}", strategy.letter(), strategy.name());
            label(p, pos2(10.0, y), Align2::LEFT_CENTER, &title, 12.0, MUTED);
            let idle = strategy.tones(State::Idle);
            let selected = strategy.tones(State::Selected);
            let values = [
                contrast(idle.secondary, idle.background),
                contrast(selected.secondary, selected.background),
                contrast(selected.primary, selected.secondary),
                contrast(idle.secondary, selected.secondary),
            ];
            for (c, value) in values.into_iter().enumerate() {
                let x = left + column * c as f32 + column / 2.0;
                // The outline strategy draws no fill.
                let filled = !matches!(strategy, Strategy::Outline);
                let text = if filled {
                    format!("{value:.2}")
                } else {
                    "—".to_owned()
                };
                let weak = filled && c < 3 && value < 1.5;
                let colour = if weak { crate::theme::WARNING } else { TEXT };
                label(p, pos2(x, y), Align2::CENTER_CENTER, &text, 12.0, colour);
            }
        }
        let note = "WCAG 2 contrast ratios, 1 to 21; amber marks a ratio under 1.5.";
        label(
            p,
            pos2(10.0, size.y - 14.0),
            Align2::LEFT_CENTER,
            note,
            11.0,
            MUTED,
        );
    });
    save(&board, "duotone-contrast.png");
    for strategy in STRATEGIES {
        let (idle, selected) = (strategy.tones(State::Idle), strategy.tones(State::Selected));
        println!(
            "{} {:<18} {:5.2} {:5.2} {:5.2} {:5.2}",
            strategy.letter(),
            strategy.name(),
            contrast(idle.secondary, idle.background),
            contrast(selected.secondary, selected.background),
            contrast(selected.primary, selected.secondary),
            contrast(idle.secondary, selected.secondary),
        );
    }
}

/// The rail's two-tone bodies keep the contrast the study chose: a selected
/// body clears its pill by more than an idle body clears the rail, so the
/// two never merge.
#[test]
fn rail_bodies_stand_out_from_what_they_sit_on() {
    let idle = Duotone::accent(MUTED, RAIL, DUOTONE_FILL);
    let hover = Duotone::accent(TEXT, SURFACE, DUOTONE_FILL);
    let selected = Duotone::accent(TEXT, SELECTED, DUOTONE_LIFT);
    for (state, tones, least) in [
        ("idle", idle, 2.5),
        ("hover", hover, 2.0),
        ("selected", selected, 4.0),
    ] {
        let ratio = contrast(tones.secondary, tones.background);
        assert!(
            ratio >= least,
            "{state} body contrast {ratio:.2} is under {least}"
        );
    }
    assert!(contrast(selected.primary, selected.secondary) >= 1.8);
}
