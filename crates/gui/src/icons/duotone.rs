//! Historical two-tone experiments. Render them with `scripts/visual-studies.py`
//! or run `cargo test -p airc-gui --lib duotone -- --ignored`.
//! `AIRC_BOARDS` overrides the default temporary `airc-boards` directory.

use super::study::grid;
use crate::visual_study::{Study, label};
use egui::{Align2, Color32, Painter, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};
use image::RgbaImage;

use super::inspector::render;
use super::{DUOTONE_FILL, DUOTONE_LIFT, Duotone, Icon, Pen, arc, fillet};
use crate::theme::{BORDER, MUTED, Palette, RAIL, SIDEBAR, SURFACE, TEXT, TOOLBAR, contrast};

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
            Self::Outline => "Outline",
            Self::Tint => "Tint",
            Self::Solid => "Solid",
            Self::Line => "Line",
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
            Self::Home
            | Self::Direct
            | Self::Unread
            | Self::Bookmark
            | Self::Person
            | Self::Bell => Vec::new(),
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
            Self::Home
            | Self::Direct
            | Self::Unread
            | Self::Bookmark
            | Self::Person
            | Self::Bell => {}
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
    fn pill(self, state: State, palette: Palette) -> Option<Color32> {
        match (self, state) {
            (_, State::Idle) | (Self::Bare, State::Selected) => None,
            (_, State::Hover) => Some(SURFACE),
            (Self::GreyPill, State::Selected) => Some(SURFACE),
            (_, State::Selected) => Some(palette.selected),
        }
    }

    /// The tones of a glyph in `state`.
    fn tones(self, state: State, palette: Palette) -> Duotone {
        let background = self.pill(state, palette).unwrap_or(RAIL);
        let shade = |t| background.lerp_to_gamma(palette.accent, t);
        let (primary, secondary) = match (self, state) {
            (Self::Colourise, State::Idle) => (MUTED, background.lerp_to_gamma(MUTED, 0.35)),
            (Self::Colourise, State::Hover) => (TEXT, background.lerp_to_gamma(TEXT, 0.3)),
            (_, State::Idle) => (MUTED, shade(DUOTONE_FILL)),
            (_, State::Hover) => (TEXT, shade(DUOTONE_FILL)),
            (Self::Outline | Self::Same, State::Selected) => (palette.accent, shade(DUOTONE_FILL)),
            (Self::Deepen, State::Selected) => {
                (palette.accent, palette.selected.lerp_to_gamma(RAIL, 0.7))
            }
            (Self::Invert, State::Selected) => (palette.on_accent, palette.accent),
            (Self::Neutral, State::Selected) => {
                (palette.accent, background.lerp_to_gamma(TEXT, 0.3))
            }
            (Self::Colourise, State::Selected) => (TEXT, shade(0.7)),
            (Self::Bare, State::Selected) => (palette.accent, shade(0.55)),
            (Self::GreyPill, State::Selected) => (palette.accent, shade(0.5)),
            (Self::Lift, State::Selected) => (TEXT, shade(DUOTONE_LIFT)),
            (Self::OutlineOnSelect, State::Selected) => {
                (palette.accent, palette.selected.lerp_to_gamma(RAIL, 0.6))
            }
            (Self::TintOnSelect, State::Selected) => (palette.accent, shade(0.18)),
        };
        Duotone {
            primary,
            secondary,
            background,
        }
    }

    /// The colour of a destination's label in `state`.
    fn label(self, state: State, palette: Palette) -> Color32 {
        match state {
            State::Idle => MUTED,
            State::Hover => TEXT,
            State::Selected => palette.accent,
        }
    }
}

const STYLES: [Style; 4] = [Style::Outline, Style::Tint, Style::Solid, Style::Line];

const SHADE_SUBJECTS: [(Subject, &str); 6] = [
    (Subject::Home, "Home"),
    (Subject::Bell, "Bell"),
    (Subject::ShieldCheck, "ShieldCheck"),
    (Subject::Folder, "Folder"),
    (Subject::Calendar, "Calendar"),
    (Subject::React, "React"),
];
fn shades_panel(palette: Palette) -> RgbaImage {
    let states = [
        ("idle", RAIL, MUTED),
        ("hover", SURFACE, TEXT),
        ("selected", palette.selected, palette.accent),
    ];
    let strengths = [0.2, 0.35, 0.55];
    let subjects = SHADE_SUBJECTS;
    let (left, cell, top, gap) = (150.0, 44.0, 52.0, 8.0);
    let size = vec2(
        left + cell * 9.0 + gap * 2.0 + 16.0,
        top + cell * (subjects.len() * 2) as f32 + 10.0,
    );
    render(size, None, |ui| {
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
                        Duotone::accent(palette, primary, background, t),
                    );
                }
            }
        }
    })
}

fn context_panel(palette: Palette, styles: &[Style], columns: usize) -> RgbaImage {
    let (width, height) = (300.0, 330.0);
    let size = vec2(
        width * columns as f32,
        height * styles.len().div_ceil(columns) as f32,
    );
    render(size, None, |ui| {
        let p = ui.painter();
        p.rect_filled(Rect::from_min_size(Pos2::ZERO, size), 0.0, SIDEBAR);
        for (i, style) in styles.iter().copied().enumerate() {
            let x0 = width * (i % columns) as f32;
            let y0 = height * (i / columns) as f32;
            let strength = style.strength();
            label(
                p,
                pos2(x0 + 12.0, y0 + 16.0),
                Align2::LEFT_CENTER,
                style.name(),
                12.0,
                TEXT,
            );
            let rail = Rect::from_min_size(pos2(x0 + 8.0, y0 + 32.0), vec2(64.0, 290.0));
            p.rect_filled(rail, 8.0, RAIL);
            for (k, (subject, name)) in RAIL_SUBJECTS.into_iter().take(5).enumerate() {
                let cy = rail.top() + 26.0 + 56.0 * k as f32;
                let icon = Rect::from_center_size(pos2(rail.center().x, cy), vec2(33.0, 30.0));
                let (background, primary) = if k == 0 {
                    (palette.selected, palette.accent)
                } else {
                    (RAIL, MUTED)
                };
                if k == 0 {
                    p.rect_filled(icon, 8.0, palette.selected);
                }
                subject.paint(
                    p,
                    style,
                    icon.center(),
                    21.0,
                    Duotone::accent(palette, primary, background, strength),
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
            let menu = Rect::from_min_size(pos2(x0 + 84.0, y0 + 40.0), vec2(204.0, 192.0));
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
                    16.0,
                    Duotone::accent(palette, MUTED, SURFACE, strength),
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
            let toolbar = Rect::from_min_size(pos2(x0 + 84.0, y0 + 250.0), vec2(204.0, 40.0));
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
                subject.paint(
                    p,
                    style,
                    at,
                    17.0,
                    Duotone::accent(palette, TEXT, TOOLBAR, strength),
                );
            }
        }
    })
}

/// Draws one rail destination in `state` under `strategy`.
fn destination(
    p: &Painter,
    strategy: Strategy,
    subject: Subject,
    name: &str,
    center: Pos2,
    state: State,
    palette: Palette,
) {
    let icon = Rect::from_center_size(center, vec2(33.0, 30.0));
    if let Some(pill) = strategy.pill(state, palette) {
        p.rect_filled(icon, 8.0, pill);
    }
    subject.paint(
        p,
        strategy.style(state),
        center,
        21.0,
        strategy.tones(state, palette),
    );
    label(
        p,
        center + vec2(0.0, 24.0),
        Align2::CENTER_CENTER,
        name,
        10.5,
        strategy.label(state, palette),
    );
}

fn strategies_panel(palette: Palette) -> RgbaImage {
    let (width, top, step) = (84.0, 44.0, 56.0);
    let size = vec2(
        width * STRATEGIES.len() as f32 + 8.0,
        top + step * RAIL_SUBJECTS.len() as f32 + 12.0,
    );
    render(size, None, |ui| {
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
                destination(p, strategy, subject, name, center, state, palette);
            }
        }
    })
}

fn pairs_panel(palette: Palette) -> RgbaImage {
    let (left, column, row, top) = (70.0, 82.0, 46.0, 40.0);
    let size = vec2(
        left + column * STRATEGIES.len() as f32 + 8.0,
        top + row * RAIL_SUBJECTS.len() as f32 + 8.0,
    );
    render(size, None, |ui| {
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
                    if let Some(pill) = strategy.pill(state, palette) {
                        p.rect_filled(Rect::from_center_size(center, vec2(33.0, 30.0)), 8.0, pill);
                    }
                    subject.paint(
                        p,
                        strategy.style(state),
                        center,
                        21.0,
                        strategy.tones(state, palette),
                    );
                }
            }
        }
    })
}

fn contrast_panel(palette: Palette) -> RgbaImage {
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
    render(size, None, |ui| {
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
            let idle = strategy.tones(State::Idle, palette);
            let selected = strategy.tones(State::Selected, palette);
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
        let note = "WCAG 2 contrast ratios run from 1 to 21. Amber flags values below 1.5 in the first three columns.";
        label(
            p,
            pos2(10.0, size.y - 14.0),
            Align2::LEFT_CENTER,
            note,
            11.0,
            MUTED,
        );
    })
}

/// The rail's two-tone bodies keep the contrast the study chose: a selected
/// body clears its pill by more than an idle body clears the rail, so the
/// two never merge.
#[test]
fn rail_bodies_stand_out_from_what_they_sit_on() {
    let palette = Palette::MINT;
    let idle = Duotone::accent(palette, MUTED, RAIL, DUOTONE_FILL);
    let hover = Duotone::accent(palette, TEXT, SURFACE, DUOTONE_FILL);
    let selected = Duotone::accent(palette, TEXT, palette.selected, DUOTONE_LIFT);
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

fn style_sheet(study: Study, stem: &str, subjects: &[(Subject, &str)], columns: usize) {
    let styles = &STYLES[..study.keys.len()];
    let rows: Vec<_> = subjects
        .iter()
        .map(|&(subject, name)| (subject, name, "Toolbar", TOOLBAR))
        .collect();
    study.both(stem, |palette, name, file| {
        let main = grid(
            &study,
            palette,
            ("Glyph", "Surface"),
            &rows,
            |p, subject, k, c, size| {
                let style = styles[k];
                subject.paint(
                    p,
                    style,
                    c,
                    size,
                    Duotone::accent(palette, TEXT, TOOLBAR, style.strength()),
                );
            },
        );
        study.write(
            file,
            palette,
            name,
            &main,
            &[(
                "In context",
                "Rail   /   21 pt     ·     Menu   /   16 pt     ·     Toolbar   /   17 pt",
                &context_panel(palette, styles, columns),
            )],
        );
    });
}

#[test]
#[ignore = "writes a board for visual study"]
fn duotone_styles() {
    style_sheet(
        Study {
            number: 2,
            title: "Icon styles",
            description: "Four treatments of the same twelve glyphs",
            keys: &["Outline", "Tint", "Solid", "Line"],
            note: "The accent strength is 22% for tint, 45% for solid and 80% for line.",
        },
        "duotone-styles",
        &STYLE_SUBJECTS,
        2,
    );
}

#[test]
#[ignore = "writes a board for visual study"]
fn duotone_shades() {
    let study = Study {
        number: 3,
        title: "Shade strength",
        description: "Tint and solid on the idle rail at 35% accent",
        keys: &["Tint", "Solid"],
        note: "Compare the fill with its background and check that the interior details remain distinct.",
    };
    let rows = SHADE_SUBJECTS.map(|(subject, name)| (subject, name, "Idle rail", RAIL));
    study.both("duotone-shades", |palette, name, file| {
        let main = grid(
            &study,
            palette,
            ("Glyph", "Surface"),
            &rows,
            |p, subject, k, c, size| {
                subject.paint(
                    p,
                    [Style::Tint, Style::Solid][k],
                    c,
                    size,
                    Duotone::accent(palette, MUTED, RAIL, 0.35),
                );
            },
        );
        study.write(
            file,
            palette,
            name,
            &main,
            &[(
                "Rail states",
                "21 pt    /    Each state at 20%, 35% and 55% accent",
                &shades_panel(palette),
            )],
        );
    });
}

#[test]
#[ignore = "writes a board for visual study"]
fn duotone_context() {
    style_sheet(
        Study {
            number: 4,
            title: "Icons in context",
            description: "Navigation glyphs in isolation and beside labels and controls",
            keys: &["Outline", "Tint", "Solid"],
            note: "Home is selected in each rail. Compare the menu and toolbar against their own backgrounds.",
        },
        "duotone-context",
        &RAIL_SUBJECTS,
        3,
    );
}

fn rail_sheet(
    study: Study,
    stem: &str,
    subject: Subject,
    section: &str,
    details: &str,
    panel: fn(Palette) -> RgbaImage,
) {
    let states = if study.keys.len() == 2 {
        &[State::Idle, State::Selected][..]
    } else {
        &[State::Idle, State::Hover, State::Selected][..]
    };
    let rows = STRATEGIES.map(|s| (s, s.name(), s.letter(), RAIL));
    study.both(stem, |palette, name, file| {
        let main = grid(
            &study,
            palette,
            ("Strategy", "Rail ID"),
            &rows,
            |p, strategy, k, c, size| {
                let state = states[k];
                if let Some(pill) = strategy.pill(state, palette) {
                    p.rect_filled(
                        Rect::from_center_size(c, vec2(size + 8., size + 6.)),
                        7.,
                        pill,
                    );
                }
                subject.paint(
                    p,
                    strategy.style(state),
                    c,
                    size,
                    strategy.tones(state, palette),
                );
            },
        );
        study.write(
            file,
            palette,
            name,
            &main,
            &[(section, details, &panel(palette))],
        );
    });
}

#[test]
#[ignore = "writes a board for visual study"]
fn duotone_strategies() {
    rail_sheet(
        Study {
            number: 5,
            title: "Rail selection",
            description: "Home across eleven selection strategies",
            keys: &["Idle", "Hovered", "Selected"],
            note: "Each rail repeats the same destinations with a different selection treatment.",
        },
        "duotone-strategies",
        Subject::Home,
        "Navigation rails",
        "21 pt    /    Home selected, DMs hovered, others idle",
        strategies_panel,
    );
}

#[test]
#[ignore = "writes a board for visual study"]
fn duotone_pairs() {
    rail_sheet(
        Study {
            number: 6,
            title: "State pairs",
            description: "Bookmark before and after selection",
            keys: &["Idle", "Selected"],
            note: "Read each pair from left to right. Look for changes in both the body and the surrounding pill.",
        },
        "duotone-pairs",
        Subject::Bookmark,
        "All destinations",
        "21 pt    /    Idle on the left, selected on the right",
        pairs_panel,
    );
}

#[test]
#[ignore = "writes a board for visual study"]
fn duotone_contrast() {
    rail_sheet(
        Study {
            number: 7,
            title: "Rail contrast",
            description: "Bell across selection strategies and their measured colour ratios",
            keys: &["Idle", "Selected"],
            note: "The outline has no fill. The last column measures the change in fill colour between states.",
        },
        "duotone-contrast",
        Subject::Bell,
        "Tone contrast",
        "WCAG 2    /    Values use the colours shown above",
        contrast_panel,
    );
}
