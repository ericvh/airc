use egui::{
    Align2, Atom, Color32, CursorIcon, FontId, Id, Painter, Popup, Pos2, Rect, Response, Role,
    Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};

use crate::theme::{BORDER, HOVER, MUTED, RAIL, SURFACE, TEXT, accent, on_selected, selected_fill};

/// Strength of the accent in the body of an idle or hovered two-tone glyph
/// on the study boards.
#[cfg(test)]
const DUOTONE_FILL: f32 = 0.4;
/// Strength of the accent in the body of a selected two-tone glyph on the
/// study boards.
#[cfg(test)]
const DUOTONE_LIFT: f32 = 0.75;

/// The slash of a struck glyph, corner to corner of the grid.
const STRIKE: [(f32, f32); 2] = [(3., 3.), (21., 21.)];
/// Distance, in grid units and centre to centre, between the slash of a
/// struck glyph and the lines it crosses, so a stroke-wide gap stays visible
/// at small sizes.
const STRIKE_GAP: f32 = 3.0;

/// The parts of the polyline `points` farther than [`STRIKE_GAP`] from the
/// line of [`STRIKE`], each an open polyline. A segment that enters or leaves
/// the band is cut where it crosses the band's edge.
fn unstruck(points: &[(f32, f32)]) -> Vec<Vec<(f32, f32)>> {
    // Signed distance from the line y = x.
    let side = |(x, y): (f32, f32)| (x - y) * std::f32::consts::FRAC_1_SQRT_2;
    let inside = |point| side(point).abs() < STRIKE_GAP;
    let mut parts = Vec::new();
    let mut part = Vec::new();
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let (sa, sb) = (side(a), side(b));
        if part.is_empty() && !inside(a) {
            part.push(a);
        }
        let mut crossings: Vec<f32> = [STRIKE_GAP, -STRIKE_GAP]
            .into_iter()
            .filter(|edge| (sa - edge) * (sb - edge) < 0.0)
            .map(|edge| (edge - sa) / (sb - sa))
            .collect();
        crossings.sort_by(f32::total_cmp);
        let mut within = inside(a);
        for t in crossings {
            let point = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            if within {
                part = vec![point];
            } else {
                part.push(point);
                parts.push(std::mem::take(&mut part));
            }
            within = !within;
        }
        if !within {
            part.push(b);
        }
    }
    if part.len() > 1 {
        parts.push(part);
    }
    parts
}

/// The tones of a two-tone glyph.
#[derive(Clone, Copy)]
pub(crate) struct Duotone {
    /// The details drawn over the body.
    pub primary: Color32,
    /// The filled body.
    pub secondary: Color32,
    /// What the glyph sits on; it also separates overlapping parts.
    pub background: Color32,
}

impl Duotone {
    /// A body in `body`, the colour of the label beside it, with details in
    /// the accent's Surface tone ([`crate::theme::Tone::Surface`]) on
    /// `background`. The body and the selection pill carry the state; the
    /// details stay one tone, idle, hovered, or selected, as bright as a
    /// switch that is on.
    pub(crate) fn on(body: Color32, background: Color32) -> Self {
        Self::of(crate::theme::palette(), body, background)
    }

    /// [`Duotone::on`] for the accent of `palette`, which the boards use to
    /// paint several accents without changing the one in use.
    pub(crate) fn of(palette: crate::theme::Palette, body: Color32, background: Color32) -> Self {
        Self {
            primary: palette.surface(),
            secondary: body,
            background,
        }
    }

    /// Details in `primary` over a body of the accent laid on `background`
    /// at `strength`, for the study boards.
    #[cfg(test)]
    pub(crate) fn accent(
        palette: crate::theme::Palette,
        primary: Color32,
        background: Color32,
        strength: f32,
    ) -> Self {
        Self {
            primary,
            secondary: background.lerp_to_gamma(palette.accent, strength),
            background,
        }
    }
}

/// Declares a glyph enum and, for the glyph inspector, its sheet: every
/// glyph in declaration order with its label. A variant with a payload
/// gives the values the sheet shows after `in`, as `(value, label)` pairs.
macro_rules! glyphs {
    ($(#[$meta:meta])* $vis:vis enum $name:ident {
        $($(#[$doc:meta])* $variant:ident $(($payload:ty) in $samples:expr)?,)+
    }) => {
        $(#[$meta])*
        $vis enum $name {
            $($(#[$doc])* $variant $(($payload))?,)+
        }

        #[cfg(test)]
        impl $name {
            /// Every glyph in sheet order, with its label.
            pub(crate) fn sheet() -> Vec<(Self, &'static str)> {
                let mut sheet = Vec::new();
                $(glyphs!(@push sheet $variant $(($payload) in $samples)?);)+
                sheet
            }
        }
    };
    (@push $sheet:ident $variant:ident) => {
        $sheet.push((Self::$variant, stringify!($variant)))
    };
    (@push $sheet:ident $variant:ident ($payload:ty) in $samples:expr) => {
        for (value, label) in $samples {
            $sheet.push((Self::$variant(value), label));
        }
    };
}

glyphs! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Icon {
        Brand,
        Home,
        Direct,
        Unread,
        Bookmark,
        /// Takes a message off the saved list.
        BookmarkRemove,
        Compose,
        /// Edits or renames what exists, apart from [`Icon::Compose`],
        /// which starts something new.
        Pencil,
        /// Removes or retracts content.
        Trash,
        /// Shows what is known about an entry.
        Info,
        /// Reveals ignored chat.
        Eye,
        /// Hides what is ignored; also privacy.
        EyeOff,
        /// A countdown.
        Hourglass,
        /// Leaves a conversation, the reverse of [`Icon::Join`].
        Leave,
        /// A status: a face without the plus of [`Icon::React`].
        Smile,
        /// Settings.
        Gear,
        /// Help.
        Help,
        Join,
        Person,
        PersonAdd,
        PersonRemove,
        Search,
        FindInList,
        Plus,
        Channel,
        Branch,
        /// A forge issue.
        Issue,
        /// A pull or merge request.
        ChangeRequest,
        /// A commit.
        Commit,
        Lock,
        Unlock,
        ShieldCheck,
        Key,
        Bell,
        BellOff,
        Feed,
        Archive,
        RestoreArchive,
        Clock,
        Calendar,
        History,
        Folder,
        Terminal,
        Refresh,
        Details,
        More,
        MoreVertical,
        Close,
        Reply,
        Forward,
        React,
        Copy,
        Expand,
        /// A diff or patch, before the count of its changed lines.
        Diff,
        Check,
        ChevronRight,
        /// On the button that returns a timeline to its newest message.
        ArrowDown,
        Disclosure(bool) in [(false, "Disclosure(closed)"), (true, "Disclosure(open)")],
        Send,
        /// An image, on the control that attaches one.
        Picture,
        Formatting(FormatIcon) in FormatIcon::sheet(),
    }
}

glyphs! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum FormatIcon {
        Bold,
        Italic,
        Underline,
        Strike,
        Heading,
        Link,
        Ordered,
        Bulleted,
        Quote,
        Code,
        CodeBlock,
    }
}

impl Icon {
    /// Paints the glyph centered on `center` in a square of `size` points.
    /// Glyphs are drawn on a 24-unit grid as outlines with rounded caps and
    /// corners.
    pub fn paint(self, painter: &Painter, center: Pos2, size: f32, color: Color32) {
        let pen = Pen::new(painter, center, size, color);

        match self {
            Self::Brand => {
                pen.path(&[(5., 17.), (12., 7.), (19., 17.)]);
                pen.dot(5., 17., 2.4);
                pen.dot(12., 7., 2.4);
                pen.dot(19., 17., 2.4);
            }
            Self::Home => {
                pen.path(&[(2.5, 11.5), (12., 3.5), (21.5, 11.5)]);
                pen.path(&[(5., 9.5), (5., 20.5), (19., 20.5), (19., 9.5)]);
                pen.path(&[(10., 20.5), (10., 15.), (14., 15.), (14., 20.5)]);
            }
            Self::Direct => {
                // Two speech bubbles, the front one partly behind the back
                // one. Each tail continues the bubble's outer edge and ends
                // in a tighter corner than the bubble's.
                pen.shape_corners(&[
                    (2.5, 3.5, 3.0),
                    (15.5, 3.5, 3.0),
                    (15.5, 13.5, 3.0),
                    (7.5, 13.5, 1.5),
                    (2.5, 17.5, 0.9),
                ]);
                pen.path_corners(&[
                    (18., 7.5, 0.0),
                    (21.5, 7.5, 3.0),
                    (21.5, 21., 0.9),
                    (17., 17.5, 1.5),
                    (11., 17.5, 3.0),
                    (11., 15.5, 0.0),
                ]);
            }
            Self::Unread => {
                pen.shape(&[
                    (2.5, 13.),
                    (5.5, 4.),
                    (18.5, 4.),
                    (21.5, 13.),
                    (21.5, 20.),
                    (2.5, 20.),
                ]);
                pen.path(&[
                    (2.5, 13.),
                    (8., 13.),
                    (9.5, 15.5),
                    (14.5, 15.5),
                    (16., 13.),
                    (21.5, 13.),
                ]);
            }
            Self::Bookmark => {
                pen.shape_r(
                    &[
                        (5.5, 2.5),
                        (18.5, 2.5),
                        (18.5, 21.),
                        (12., 16.5),
                        (5.5, 21.),
                    ],
                    2.0,
                );
            }
            Self::BookmarkRemove => {
                // The bookmark with a minus, as PersonRemove has one.
                pen.shape_r(
                    &[
                        (5.5, 2.5),
                        (18.5, 2.5),
                        (18.5, 21.),
                        (12., 16.5),
                        (5.5, 21.),
                    ],
                    2.0,
                );
                pen.line((9., 9.), (15., 9.));
            }
            Self::Pencil => {
                pen.shape_r(
                    &[
                        (3.5, 20.5),
                        (4.5, 15.75),
                        (15.75, 4.5),
                        (19.5, 8.25),
                        (8.25, 19.5),
                    ],
                    1.0,
                );
                pen.line((13.25, 7.), (17., 10.75));
            }
            Self::Trash => {
                pen.line((3.5, 6.5), (20.5, 6.5));
                pen.path_r(&[(9., 6.5), (9., 3.5), (15., 3.5), (15., 6.5)], 1.0);
                pen.path_r(
                    &[(5.75, 6.5), (6.75, 20.5), (17.25, 20.5), (18.25, 6.5)],
                    2.0,
                );
                pen.line((10., 10.5), (10., 16.5));
                pen.line((14., 10.5), (14., 16.5));
            }
            Self::Info => {
                pen.circle(12., 12., 8.5);
                pen.dot(12., 7.75, 1.4);
                pen.line((12., 11.), (12., 16.5));
            }
            Self::Eye => {
                pen.curve(&arc((12., 20.5), 12., 225., 315.), false);
                pen.curve(&arc((12., 3.5), 12., 45., 135.), false);
                pen.dot(12., 12., 2.2);
            }
            Self::EyeOff => pen.struck(&[
                arc((12., 20.5), 12., 225., 315.),
                arc((12., 3.5), 12., 45., 135.),
            ]),
            Self::Hourglass => {
                pen.line((6., 3.5), (18., 3.5));
                pen.line((6., 20.5), (18., 20.5));
                pen.path_r(
                    &[(8., 3.5), (8., 7.), (12., 12.), (16., 7.), (16., 3.5)],
                    2.0,
                );
                pen.path_r(
                    &[(8., 20.5), (8., 17.), (12., 12.), (16., 17.), (16., 20.5)],
                    2.0,
                );
            }
            Self::Leave => {
                pen.path_r(&[(10., 3.5), (3.5, 3.5), (3.5, 20.5), (10., 20.5)], 3.0);
                pen.line((9.5, 12.), (21., 12.));
                pen.path(&[(16.5, 7.5), (21., 12.), (16.5, 16.5)]);
            }
            Self::Smile => {
                pen.circle(12., 12., 8.5);
                pen.dot(9., 10., 1.25);
                pen.dot(15., 10., 1.25);
                pen.curve(&arc((12., 12.), 4.5, 30., 150.), false);
            }
            Self::Gear => {
                // Eight teeth around a hub.
                let mut rim = Vec::new();
                for tooth in 0..8 {
                    let at = tooth as f32 * 45.;
                    for (angle, radius) in [
                        (at - 22.5 + 6., 7.),
                        (at - 11., 9.5),
                        (at + 11., 9.5),
                        (at + 22.5 - 6., 7.),
                    ] {
                        let angle = angle.to_radians();
                        rim.push((12. + radius * angle.cos(), 12. + radius * angle.sin()));
                    }
                }
                pen.shape_r(&rim, 0.75);
                pen.circle(12., 12., 3.);
            }
            Self::Help => {
                pen.circle(12., 12., 8.5);
                let mut hook = arc((12., 9.5), 2.75, 200., 400.);
                hook.push((12., 13.25));
                pen.curve(&hook, false);
                pen.dot(12., 16.5, 1.3);
            }
            Self::Compose => {
                pen.path_r(
                    &[
                        (11., 4.5),
                        (3.5, 4.5),
                        (3.5, 20.5),
                        (19.5, 20.5),
                        (19.5, 13.),
                    ],
                    2.5,
                );
                pen.shape(&[
                    (9., 15.),
                    (9.75, 11.25),
                    (17.5, 3.5),
                    (20.5, 6.5),
                    (12.75, 14.25),
                ]);
                pen.line((15.5, 5.5), (18.5, 8.5));
            }
            Self::Join => {
                pen.path_r(&[(14., 3.5), (20.5, 3.5), (20.5, 20.5), (14., 20.5)], 3.0);
                pen.line((3., 12.), (14.5, 12.));
                pen.path(&[(10., 7.5), (14.5, 12.), (10., 16.5)]);
            }
            Self::Person => {
                pen.circle(12., 7.5, 4.5);
                pen.shape_r(
                    &[
                        (3.5, 21.),
                        (3.5, 18.),
                        (7.5, 14.5),
                        (16.5, 14.5),
                        (20.5, 18.),
                        (20.5, 21.),
                    ],
                    3.5,
                );
            }
            Self::PersonAdd | Self::PersonRemove => {
                // Person, scaled down to leave room for the sign.
                pen.circle(8.5, 7.5, 4.);
                pen.shape_r(
                    &[
                        (2., 21.),
                        (2., 18.25),
                        (5.5, 15.),
                        (11.5, 15.),
                        (15., 18.25),
                        (15., 21.),
                    ],
                    3.0,
                );
                pen.line((16.5, 9.), (22., 9.));
                if matches!(self, Self::PersonAdd) {
                    pen.line((19.25, 6.25), (19.25, 11.75));
                }
            }
            Self::Search => pen.lens((10., 10.), 6.75, 10.75),
            Self::FindInList => {
                pen.line((3., 5.), (17., 5.));
                pen.line((3., 10.), (6.5, 10.));
                pen.line((3., 15.), (6.5, 15.));
                pen.lens((15., 14.5), 4.5, 6.);
            }
            Self::Plus => {
                pen.line((12., 4.), (12., 20.));
                pen.line((4., 12.), (20., 12.));
            }
            Self::Channel => {
                pen.line((10., 3.5), (7., 20.5));
                pen.line((17., 3.5), (14., 20.5));
                pen.line((4.5, 8.5), (20., 8.5));
                pen.line((4., 15.5), (19.5, 15.5));
            }
            Self::Branch => {
                // A parent and a child joined by a line: a nested item.
                // Square nodes, apart from the round commits of the forge
                // glyphs.
                pen.frame((3.5, 3.5), (10., 10.), 2.0);
                pen.path_r(&[(6.75, 10.), (6.75, 17.25), (14., 17.25)], 3.0);
                pen.frame((14., 14.), (20.5, 20.5), 2.0);
            }
            Self::Issue => {
                pen.circle(12., 12., 8.5);
                pen.dot(12., 12., 2.2);
            }
            Self::ChangeRequest => {
                // Two commits on one line, and a third joined to the first
                // by one curve. No arrowhead: inline in text it is about
                // ten points, where one blurs.
                pen.circle(6., 5.5, 2.75);
                pen.circle(6., 18.5, 2.75);
                pen.circle(18., 18.5, 2.75);
                pen.line((6., 8.25), (6., 15.75));
                pen.path_r(&[(18., 15.75), (18., 5.5), (8.75, 5.5)], 5.0);
            }
            Self::Commit => {
                pen.circle(12., 12., 4.);
                pen.line((2., 12.), (8., 12.));
                pen.line((16., 12.), (22., 12.));
            }
            Self::Lock | Self::Unlock => {
                pen.frame((4.5, 10.5), (19.5, 21.), 2.5);
                // An open shackle is raised, leaving a clear gap on its free side.
                let top = if matches!(self, Self::Lock) { 7. } else { 5.5 };
                let mut shackle = vec![(8., 10.5)];
                shackle.extend(arc((12., top), 4., 180., 360.));
                if matches!(self, Self::Lock) {
                    shackle.push((16., 10.5));
                }
                pen.curve(&shackle, false);
                pen.line((12., 14.75), (12., 16.75));
            }
            Self::ShieldCheck => {
                pen.shape_r(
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
                    1.5,
                );
                pen.path(&[(8.5, 12.), (11., 14.5), (15.5, 9.5)]);
            }
            Self::Key => {
                // Horizontal, so its outline differs from Search's lens.
                pen.circle(6.75, 12., 4.25);
                pen.dot(6.75, 12., 1.25);
                pen.path(&[(11., 12.), (21.25, 12.), (21.25, 16.)]);
                pen.line((17., 12.), (17., 15.));
            }
            Self::Bell | Self::BellOff => pen.bell(matches!(self, Self::BellOff)),
            Self::Feed => {
                pen.dot(5., 19., 1.6);
                pen.curve(&arc((5., 19.), 7.5, -90., 0.), false);
                pen.curve(&arc((5., 19.), 15., -90., 0.), false);
            }
            Self::Archive | Self::RestoreArchive => {
                pen.frame((3., 3.5), (21., 8.), 1.5);
                pen.path_r(&[(4.5, 8.5), (4.5, 20.5), (19.5, 20.5), (19.5, 8.5)], 2.0);
                pen.line((12., 11.5), (12., 17.5));
                let (base, tip) = if matches!(self, Self::RestoreArchive) {
                    (14., 11.5)
                } else {
                    (15., 17.5)
                };
                pen.path(&[(9.5, base), (12., tip), (14.5, base)]);
            }
            Self::Clock | Self::History => {
                if matches!(self, Self::History) {
                    // Refresh turned the other way: anticlockwise from the
                    // left, ending at the top with an open head.
                    pen.curve(&arc((12., 12.), 7.5, 200., -90.), false);
                    pen.path(&[(14.75, 1.75), (12., 4.5), (14.75, 7.25)]);
                    pen.path(&[(12., 8.25), (12., 12.), (15., 13.75)]);
                } else {
                    pen.circle(12., 12., 8.5);
                    pen.path(&[(12., 7.5), (12., 12.), (15.5, 14.)]);
                }
            }
            Self::Calendar => {
                pen.frame((3.5, 5.), (20.5, 21.), 2.5);
                pen.line((3.5, 10.), (20.5, 10.));
                pen.line((8., 3.), (8., 7.));
                pen.line((16., 3.), (16., 7.));
                pen.dot(12., 15.5, 1.5);
            }
            Self::Folder => {
                pen.shape_r(
                    &[
                        (2.5, 19.5),
                        (2.5, 4.5),
                        (9.5, 4.5),
                        (12., 7.5),
                        (21.5, 7.5),
                        (21.5, 19.5),
                    ],
                    1.75,
                );
            }
            Self::Terminal => {
                pen.frame((2.5, 4.5), (21.5, 19.5), 2.5);
                pen.path(&[(6.5, 8.5), (10., 12.), (6.5, 15.5)]);
                pen.line((12.5, 15.5), (17.5, 15.5));
            }
            Self::Refresh => {
                // Clockwise from the right, ending at the top with an open
                // head pointing into the gap.
                pen.curve(&arc((12., 12.), 7.5, -20., 270.), false);
                pen.path(&[(9.25, 1.75), (12., 4.5), (9.25, 7.25)]);
            }
            Self::Details => {
                pen.frame((2.5, 4.5), (21.5, 19.5), 3.0);
                pen.line((14., 4.5), (14., 19.5));
                pen.line((16.75, 9.), (18.75, 9.));
                pen.line((16.75, 12.5), (18.75, 12.5));
            }
            Self::More => {
                for x in [5., 12., 19.] {
                    pen.dot(x, 12., 1.9);
                }
            }
            Self::MoreVertical => {
                for y in [5., 12., 19.] {
                    pen.dot(12., y, 1.9);
                }
            }
            Self::Close => {
                pen.line((6., 6.), (18., 18.));
                pen.line((18., 6.), (6., 18.));
            }
            Self::Reply => {
                pen.path(&[(9., 4.5), (3., 10.5), (9., 16.5)]);
                let mut shaft = vec![(3., 10.5)];
                shaft.extend(arc((13., 18.5), 8., 270., 360.));
                shaft.push((21., 19.5));
                pen.curve(&shaft, false);
            }
            Self::Forward => {
                pen.path(&[(15., 4.5), (21., 10.5), (15., 16.5)]);
                let mut shaft = vec![(21., 10.5)];
                shaft.extend(arc((11., 18.5), 8., 270., 180.));
                shaft.push((3., 19.5));
                pen.curve(&shaft, false);
            }
            Self::React => {
                // The face is small enough for the plus to clear it by
                // more than a stroke at 13 points.
                pen.circle(9.5, 14.5, 6.75);
                pen.dot(7.25, 12.75, 1.15);
                pen.dot(11.75, 12.75, 1.15);
                pen.curve(&arc((9.5, 14.5), 3.6, 35., 145.), false);
                pen.line((19., 2.5), (19., 7.5));
                pen.line((16.5, 5.), (21.5, 5.));
            }
            Self::Copy => {
                pen.path_r(
                    &[(5.5, 16.5), (3., 16.5), (3., 3.), (16.5, 3.), (16.5, 5.5)],
                    2.5,
                );
                pen.frame((7.5, 7.5), (21., 21.), 2.5);
            }
            Self::Expand => {
                pen.path(&[(14., 3.5), (20.5, 3.5), (20.5, 10.)]);
                pen.line((20.5, 3.5), (13.5, 10.5));
                pen.path(&[(3.5, 14.), (3.5, 20.5), (10., 20.5)]);
                pen.line((3.5, 20.5), (10.5, 13.5));
            }
            Self::Diff => {
                // A plus over a minus in a frame.
                pen.frame((3.5, 3.5), (20.5, 20.5), 4.0);
                pen.line((8.5, 10.), (15.5, 10.));
                pen.line((12., 6.5), (12., 13.5));
                pen.line((8.5, 16.75), (15.5, 16.75));
            }
            Self::Check => pen.path(&[(4.5, 12.5), (9.5, 17.5), (19.5, 6.5)]),
            Self::ChevronRight => pen.path(&[(9., 5.), (16., 12.), (9., 19.)]),
            Self::ArrowDown => {
                pen.line((12., 4.5), (12., 19.5));
                pen.path(&[(5.5, 13.), (12., 19.5), (18.5, 13.)]);
            }
            Self::Disclosure(expanded) => {
                let points = if expanded {
                    [(5., 8.5), (19., 8.5), (12., 16.5)]
                } else {
                    [(8.5, 5.), (16.5, 12.), (8.5, 19.)]
                };
                pen.fill(&points);
            }
            Self::Picture => {
                // A framed view: a sun, and a mountain that rises from the
                // bottom edge to a peak and falls to the right edge. It
                // meets the frame on the straight part of its edges, clear
                // of the rounded corners, so at small sizes it does not
                // merge with a corner into a diagonal. Its ends stop on the
                // inner edge of the frame's stroke: a thin stroke is
                // lengthened past its ends (see `Pen::curve`), and from the
                // frame's centre line it would show outside the frame.
                pen.frame((3.5, 3.5), (20.5, 20.5), 4.0);
                pen.circle(9., 9., 1.75);
                pen.path_r(&[(9., 19.6), (15., 12.), (19.6, 15.6)], 1.5);
            }
            Self::Formatting(kind) => pen.format(kind),
            Self::Send => {
                // A paper plane flying up and to the right.
                pen.shape_r(&[(21., 3.), (2.5, 10.5), (9., 14.5), (13.5, 21.)], 1.5);
                pen.line((9., 14.5), (21., 3.));
            }
        }
    }

    /// Paints the glyph in two tones, centred on `center` in a square of
    /// `size` points: its body filled with `tones.secondary` and its details
    /// in `tones.primary`. A glyph without a two-tone form is painted as its
    /// outline in `tones.primary`.
    pub fn paint_duotone(self, painter: &Painter, center: Pos2, size: f32, tones: Duotone) {
        let Some(body) = self.duotone_body() else {
            self.paint(painter, center, size, tones.primary);
            return;
        };
        let pen = Pen::new(painter, center, size, tones.primary);
        for piece in body {
            pen.fill_convex(&piece, tones.secondary);
        }
        self.duotone_details(&pen, tones.background);
    }

    /// The body of the glyph's two-tone form as convex pieces in grid
    /// units, or `None` when it has no two-tone form. Pieces may overlap:
    /// the body is opaque.
    fn duotone_body(self) -> Option<Vec<Vec<(f32, f32)>>> {
        let rect = |a: (f32, f32), b: (f32, f32), radius: f32| {
            fillet(&[a, (b.0, a.1), b, (a.0, b.1)], true, |_| radius)
        };
        let body = match self {
            Self::Home => vec![fillet(
                &[(5., 20.5), (5., 9.5), (12., 3.8), (19., 9.5), (19., 20.5)],
                true,
                |_| 1.5,
            )],
            Self::Direct => vec![
                rect((2.5, 3.5), (15.5, 13.5), 3.0),
                vec![(2.5, 10.), (8.5, 13.5), (2.5, 17.5)],
            ],
            Self::Unread => vec![fillet(
                &[(5.5, 4.), (18.5, 4.), (21.5, 13.5), (2.5, 13.5)],
                true,
                |_| 1.5,
            )],
            Self::Bookmark => vec![
                fillet(
                    &[(5.5, 2.5), (12.25, 2.5), (12.25, 16.7), (5.5, 21.)],
                    true,
                    |i| if i == 0 { 2.0 } else { 0.0 },
                ),
                fillet(
                    &[(11.75, 2.5), (18.5, 2.5), (18.5, 21.), (11.75, 16.7)],
                    true,
                    |i| if i == 1 { 2.0 } else { 0.0 },
                ),
            ],
            Self::Bell => {
                let mut dome = arc((12., 9.5), 6., 180., 360.);
                dome.extend([(18., 15.), (6., 15.)]);
                vec![dome, vec![(6., 14.), (18., 14.), (19.5, 17.), (4.5, 17.)]]
            }
            Self::Person => vec![fillet(
                &[
                    (3.5, 21.),
                    (3.5, 18.),
                    (7.5, 14.5),
                    (16.5, 14.5),
                    (20.5, 18.),
                    (20.5, 21.),
                ],
                true,
                |_| 3.5,
            )],
            Self::Join => vec![rect((14., 3.5), (20.5, 20.5), 3.0)],
            Self::Compose => vec![rect((3.5, 4.5), (19.5, 20.5), 2.5)],
            _ => return None,
        };
        Some(body)
    }

    /// Draws the details of the glyph's two-tone form with `pen`, over the
    /// body. A detail that overlaps the body's outline is separated from it
    /// by a halo in `background`.
    fn duotone_details(self, pen: &Pen<'_>, background: Color32) {
        let fill = |points: &[(f32, f32)]| pen.fill_convex(points, pen.stroke.color);
        let haloed = |outline: &[(f32, f32)]| {
            let halo = Pen {
                stroke: Stroke::new(pen.stroke.width * 1.6, background),
                ..*pen
            };
            halo.curve(outline, true);
            fill(outline);
        };
        match self {
            Self::Home => {
                pen.path(&[(2.5, 11.5), (12., 3.5), (21.5, 11.5)]);
                fill(&fillet(
                    &[(10., 15.), (14., 15.), (14., 20.5), (10., 20.5)],
                    true,
                    |_| 1.0,
                ));
            }
            Self::Direct => haloed(&fillet(
                &[
                    (11., 7.5),
                    (21.5, 7.5),
                    (21.5, 21.),
                    (17., 17.5),
                    (11., 17.5),
                ],
                true,
                |i| if i == 2 { 0.9 } else { 2.5 },
            )),
            Self::Unread => {
                fill(&fillet(
                    &[(2.5, 13.), (8., 13.), (9.6, 15.6), (9.6, 20.), (2.5, 20.)],
                    true,
                    |i| if i == 4 { 2.0 } else { 0.0 },
                ));
                fill(&[(9.4, 15.5), (14.6, 15.5), (14.6, 20.), (9.4, 20.)]);
                fill(&fillet(
                    &[
                        (14.4, 15.6),
                        (16., 13.),
                        (21.5, 13.),
                        (21.5, 20.),
                        (14.4, 20.),
                    ],
                    true,
                    |i| if i == 3 { 2.0 } else { 0.0 },
                ));
            }
            Self::Bookmark => fill(&fillet(
                &[(5.5, 2.5), (18.5, 2.5), (18.5, 7.), (5.5, 7.)],
                true,
                |i| if i < 2 { 2.0 } else { 0.0 },
            )),
            Self::Bell => {
                let mut clapper = arc((12., 19.), 2.5, 0., 180.);
                clapper.push((14.5, 19.));
                fill(&clapper);
            }
            Self::Person => {
                let mut head = arc((12., 7.5), 4.5, 0., 360.);
                head.pop();
                fill(&head);
            }
            Self::Join => {
                pen.line((3., 12.), (14.5, 12.));
                pen.path(&[(10., 7.5), (14.5, 12.), (10., 16.5)]);
            }
            Self::Compose => haloed(&[
                (9., 15.),
                (9.75, 11.25),
                (17.5, 3.5),
                (20.5, 6.5),
                (12.75, 14.25),
            ]),
            _ => {}
        }
    }

    pub fn button(
        self,
        ui: &mut Ui,
        id: Id,
        label: &str,
        visible: bool,
        selected: bool,
    ) -> Response {
        let (_, rect) = ui.allocate_space(vec2(30.0, 28.0));
        self.control(
            ui,
            rect,
            Control {
                id,
                label,
                visible,
                selected,
            },
        )
    }

    pub fn control(self, ui: &Ui, rect: Rect, style: Control<'_>) -> Response {
        control(ui, rect, style, |ui, rect, color| {
            self.paint(ui.painter(), rect.center(), 17.0, color);
        })
    }

    pub fn menu<R>(
        self,
        ui: &mut Ui,
        id: Id,
        label: &str,
        reveal: bool,
        content: impl FnOnce(&mut Ui) -> R,
    ) -> Option<R> {
        let open = Popup::is_id_open(ui.ctx(), id.with("popup"));
        let response = self.button(ui, id, label, reveal || open, open);
        Popup::menu(&response)
            .show(content)
            .map(|response| response.inner)
    }

    /// A leading glyph for a menu button or submenu, with no separate focus target.
    pub fn menu_glyph(self) -> Atom<'static> {
        const SIZE: f32 = 16.0;
        const LABEL_PADDING: f32 = 4.0;
        Atom::paint(vec2(SIZE + LABEL_PADDING, SIZE), move |ui, args| {
            let center = args.rect.left_center() + vec2(SIZE / 2.0, 0.0);
            self.paint(ui.painter(), center, SIZE, MUTED);
        })
    }

    /// A labeled menu item using the same button behavior as text-only items.
    pub fn menu_item(self, ui: &mut Ui, label: &str) -> Response {
        ui.button((self.menu_glyph(), label))
    }

    pub fn destination(
        self,
        ui: &mut Ui,
        id: Id,
        label: &str,
        selected: bool,
        badge: usize,
        height: f32,
    ) -> Response {
        let (_, rect) = ui.allocate_space(vec2(52.0, height));
        let response = ui.interact(rect, id, Sense::click());
        let enabled = ui.is_enabled();
        response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, selected, label));
        let icon_height = (height - 18.0).min(30.0);
        let icon = Rect::from_center_size(
            pos2(rect.center().x, rect.top() + 2.0 + icon_height / 2.0),
            vec2(33.0, icon_height),
        );
        if selected || response.hovered() {
            ui.painter()
                .rect_filled(icon, 8.0, if selected { selected_fill() } else { SURFACE });
        }
        if response.has_focus() {
            ui.painter()
                .rect_stroke(icon, 8.0, Stroke::new(1.0_f32, BORDER), StrokeKind::Inside);
        }
        let color = if !enabled {
            MUTED.gamma_multiply(0.45)
        } else if selected {
            accent()
        } else if response.hovered() {
            TEXT
        } else {
            MUTED
        };
        // Two tones: the body in the colour of the state, the details in the
        // accent. A disabled destination keeps its outline.
        let tones = if !enabled {
            None
        } else if selected {
            Some(Duotone::on(TEXT, selected_fill()))
        } else if response.hovered() {
            Some(Duotone::on(TEXT, SURFACE))
        } else {
            Some(Duotone::on(MUTED, RAIL))
        };
        match tones {
            Some(tones) => self.paint_duotone(ui.painter(), icon.center(), 21.0, tones),
            None => self.paint(ui.painter(), icon.center(), 21.0, color),
        }
        ui.painter().text(
            pos2(rect.center().x, rect.bottom() - 10.0),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(10.5),
            color,
        );
        if badge > 0 {
            let text = if badge > 9 {
                "9+".to_owned()
            } else {
                badge.to_string()
            };
            paint_badge(ui, pos2(icon.right() - 1.0, rect.top() + 7.0), text);
        }
        response.on_hover_cursor(CursorIcon::PointingHand)
    }
}

/// Height of a count badge, in points; also its least width.
const BADGE_HEIGHT: f32 = 16.0;

/// Paints a count badge centred near `center`: a pill in the strong fill of
/// the palette ([`crate::theme::strong`]) with the count in bold in the
/// colour for text on it, as wide as the count needs,
/// in a ring of the rail's colour that separates it from the glyph under it.
/// The pill is placed on whole pixels so its edges and the digits stay sharp.
fn paint_badge(ui: &Ui, center: Pos2, text: String) {
    use egui::emath::GuiRounding as _;
    let painter = ui.painter();
    let galley = painter.layout_no_wrap(
        text,
        FontId::new(10.0, crate::theme::bold_family()),
        crate::theme::strong().1,
    );
    let width = (galley.size().x + 8.0).max(BADGE_HEIGHT);
    let pill = Rect::from_center_size(center, vec2(width, BADGE_HEIGHT))
        .round_to_pixels(ui.pixels_per_point());
    let ring = pill.expand(1.5);
    painter.rect_filled(ring, ring.height() / 2.0, RAIL);
    let (fill, on) = crate::theme::strong();
    painter.rect_filled(pill, pill.height() / 2.0, fill);
    let at = (pill.center() - galley.size() / 2.0).round_to_pixels(ui.pixels_per_point());
    painter.galley(at, galley, on);
}

/// Stroke width in pixels from which open strokes end in disc caps. A
/// narrower stroke is extended instead; see `Pen::curve`.
const ROUND_CAP_PIXELS: f32 = 4.0;

/// Corner radius of filleted outlines, in grid units.
const CORNER: f32 = 1.5;

/// Draws on a 24-unit grid placed over a square of the painter.
struct Pen<'a> {
    painter: &'a Painter,
    origin: Pos2,
    scale: f32,
    stroke: Stroke,
}

impl<'a> Pen<'a> {
    /// A pen for a glyph centred on `center` in a square of `size` points.
    fn new(painter: &'a Painter, center: Pos2, size: f32, color: Color32) -> Self {
        let scale = size / 24.0;
        Self {
            painter,
            origin: center - vec2(size, size) * 0.5,
            scale,
            stroke: Stroke::new((1.9 * scale).max(1.1), color),
        }
    }

    fn at(&self, (x, y): (f32, f32)) -> Pos2 {
        self.origin + vec2(x, y) * self.scale
    }

    /// An open polyline with rounded corners and caps.
    fn path(&self, points: &[(f32, f32)]) {
        self.path_r(points, CORNER);
    }

    fn path_r(&self, points: &[(f32, f32)], radius: f32) {
        self.curve(&fillet(points, false, |_| radius), false);
    }

    /// A closed polygon with rounded corners.
    fn shape(&self, points: &[(f32, f32)]) {
        self.shape_r(points, CORNER);
    }

    fn shape_r(&self, points: &[(f32, f32)], radius: f32) {
        self.curve(&fillet(points, true, |_| radius), true);
    }

    /// A magnifying glass: a ring and a handle leaving it down and to the
    /// right, ending `reach` units right of and below the centre. The handle
    /// starts on the ring's centre line, so its cap stays inside the ring's
    /// stroke.
    fn lens(&self, (x, y): (f32, f32), radius: f32, reach: f32) {
        self.circle(x, y, radius);
        let start = radius * std::f32::consts::FRAC_1_SQRT_2;
        self.line((x + start, y + start), (x + reach, y + reach));
    }

    /// A closed polygon whose corners each carry their own radius.
    fn shape_corners(&self, corners: &[(f32, f32, f32)]) {
        let points: Vec<(f32, f32)> = corners.iter().map(|&(x, y, _)| (x, y)).collect();
        self.curve(&fillet(&points, true, |i| corners[i].2), true);
    }

    /// An open polyline whose corners each carry their own radius.
    fn path_corners(&self, corners: &[(f32, f32, f32)]) {
        let points: Vec<(f32, f32)> = corners.iter().map(|&(x, y, _)| (x, y)).collect();
        self.curve(&fillet(&points, false, |i| corners[i].2), false);
    }

    fn line(&self, a: (f32, f32), b: (f32, f32)) {
        self.curve(&[a, b], false);
    }

    /// Strokes `points` as given. An open curve gets round caps.
    fn curve(&self, points: &[(f32, f32)], closed: bool) {
        let points: Vec<Pos2> = points.iter().map(|&point| self.at(point)).collect();
        if closed {
            self.painter
                .add(egui::Shape::closed_line(points, self.stroke));
            return;
        }
        let mut points = points;
        let count = points.len();
        if count < 2 {
            return;
        }
        let pixels_per_point = self.painter.pixels_per_point();
        let (first, last) = (count - 1, 0);
        if self.stroke.width * pixels_per_point < ROUND_CAP_PIXELS {
            // A disc over the end would overlap the stroke's anti-aliased
            // sides, and the overlap shows as a bulb wider than the line.
            // At this width a round end differs from a square one by under
            // half a pixel, so the stroke itself is extended: 0.8 of the
            // half width matches the area of a round cap.
            let reach = self.stroke.width * 0.4;
            extend(&mut points, last, 1, reach);
            extend(&mut points, first, count - 2, reach);
        } else {
            self.cap(points[last]);
            self.cap(points[first]);
            // Epaint ends an open stroke flat and fades it over one pixel
            // beyond the end, across the whole width; ending the stroke one
            // pixel short keeps the corners of that fade inside the cap.
            let feather = 1.0 / pixels_per_point;
            extend(&mut points, last, 1, -feather);
            extend(&mut points, first, count - 2, -feather);
        }
        self.painter.line(points, self.stroke);
    }

    /// A round cap: a disc one stroke wide.
    fn cap(&self, at: Pos2) {
        self.disc(at, self.stroke.width * 0.5);
    }

    /// A filled disc built as a polygon. Epaint draws small filled circles
    /// from pre-rendered discs that are anti-aliased differently from
    /// strokes and come out slightly wider than requested.
    fn disc(&self, at: Pos2, radius: f32) {
        let points = (0..16)
            .map(|step| {
                let angle = step as f32 * std::f32::consts::TAU / 16.0;
                at + vec2(angle.cos(), angle.sin()) * radius
            })
            .collect();
        self.painter.add(egui::Shape::convex_polygon(
            points,
            self.stroke.color,
            Stroke::NONE,
        ));
    }

    fn frame(&self, min: (f32, f32), max: (f32, f32), radius: f32) {
        self.painter.rect_stroke(
            Rect::from_min_max(self.at(min), self.at(max)),
            radius * self.scale,
            self.stroke,
            StrokeKind::Middle,
        );
    }

    /// A ring whose stroke is centred on `radius`, drawn as a closed path of
    /// 36 points. Epaint strokes its own circles outside their radius, from
    /// a coarse polygon for small radii whose corners show as bumps.
    fn circle(&self, x: f32, y: f32, radius: f32) {
        let mut ring = arc((x, y), radius, 0., 360.);
        ring.pop();
        self.curve(&ring, true);
    }

    /// Strokes the open polylines `curves` with a gap of [`STRIKE_GAP`]
    /// either side of the slash, then the slash.
    fn struck(&self, curves: &[Vec<(f32, f32)>]) {
        for curve in curves {
            for part in unstruck(curve) {
                self.curve(&part, false);
            }
        }
        self.line(STRIKE[0], STRIKE[1]);
    }

    /// Cuts the band of [`STRIKE_GAP`] either side of the slash out of what
    /// is painted already, in `background`, then strokes the slash: the
    /// struck form of a filled glyph.
    fn strike_over(&self, background: Color32) {
        let width = 2.0 * STRIKE_GAP * self.scale - self.stroke.width;
        let band = Pen {
            stroke: Stroke::new(width, background),
            ..*self
        };
        band.line(STRIKE[0], STRIKE[1]);
        self.line(STRIKE[0], STRIKE[1]);
    }

    fn dot(&self, x: f32, y: f32, radius: f32) {
        self.disc(self.at((x, y)), radius * self.scale);
    }

    fn bell(&self, muted: bool) {
        if muted {
            // The bell stops 3 units, centre to centre, either side of the
            // slash, so a stroke-wide gap stays visible at small sizes.
            self.curve(&arc((12., 9.5), 6., 237., 360.), false);
            self.line((18., 9.5), (18., 13.25));
            self.path_r(&[(6., 10.25), (6., 15.), (4.5, 17.), (12.75, 17.)], 1.0);
            self.line((3., 3.), (21., 21.));
        } else {
            let mut outline = vec![(4.5, 17.), (6., 15.)];
            outline.extend(arc((12., 9.5), 6., 180., 360.));
            outline.extend([(18., 15.), (19.5, 17.)]);
            self.curve(&outline, true);
        }
        self.path(&[(9.5, 20.), (11., 21.), (13., 21.), (14.5, 20.)]);
    }

    /// Fills a convex polygon given in grid units with `color`.
    fn fill_convex(&self, points: &[(f32, f32)], color: Color32) {
        let points = points.iter().map(|&point| self.at(point)).collect();
        self.painter
            .add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
    }

    /// A filled polygon with softened corners.
    fn fill(&self, points: &[(f32, f32)]) {
        let points = fillet(points, true, |_| 1.0)
            .into_iter()
            .map(|point| self.at(point))
            .collect();
        self.painter.add(egui::Shape::convex_polygon(
            points,
            self.stroke.color,
            Stroke::new(self.stroke.width * 0.5, self.stroke.color),
        ));
    }

    fn format(&self, kind: FormatIcon) {
        match kind {
            FormatIcon::Bold => {
                let mut top = vec![(6.5, 12.), (6.5, 3.5), (12.5, 3.5)];
                top.extend(arc((12.5, 7.75), 4.25, 270., 450.));
                top.push((6.5, 12.));
                self.curve(&top, true);
                let mut bottom = vec![(6.5, 12.), (13.5, 12.)];
                bottom.extend(arc((13.5, 16.25), 4.25, 270., 450.));
                bottom.extend([(6.5, 20.5), (6.5, 12.)]);
                self.curve(&bottom, true);
            }
            FormatIcon::Italic => {
                self.line((10., 3.5), (19., 3.5));
                self.line((5., 20.5), (14., 20.5));
                self.line((14.5, 3.5), (9.5, 20.5));
            }
            FormatIcon::Underline => {
                let mut cup = vec![(6.5, 3.5)];
                cup.extend(arc((12., 10.5), 5.5, 180., 0.));
                cup.push((17.5, 3.5));
                self.curve(&cup, false);
                self.line((5., 20.5), (19., 20.5));
            }
            FormatIcon::Strike => {
                let mut s = arc((12., 8.), 4., -30., -270.);
                s.extend(arc((12., 16.), 4., -90., 150.));
                self.curve(&s, false);
                self.line((4., 12.), (20., 12.));
            }
            FormatIcon::Heading => {
                self.line((6., 4.), (6., 20.));
                self.line((18., 4.), (18., 20.));
                self.line((6., 12.), (18., 12.));
            }
            FormatIcon::Link => {
                self.path_r(
                    &[
                        (10., 7.),
                        (13.5, 3.5),
                        (20.5, 3.5),
                        (20.5, 10.5),
                        (17., 14.),
                    ],
                    3.0,
                );
                self.path_r(
                    &[
                        (14., 17.),
                        (10.5, 20.5),
                        (3.5, 20.5),
                        (3.5, 13.5),
                        (7., 10.),
                    ],
                    3.0,
                );
                self.line((9., 15.), (15., 9.));
            }
            FormatIcon::Ordered => {
                self.path(&[(4., 5.), (6., 3.5), (6., 9.)]);
                let mut two = arc((6., 15.75), 2., 210., 360.);
                two.extend([(4., 20.), (8., 20.)]);
                self.curve(&two, false);
                self.line((11., 6.), (21., 6.));
                self.line((11., 17.), (21., 17.));
            }
            FormatIcon::Bulleted => {
                for y in [5., 12., 19.] {
                    self.dot(5., y, 1.6);
                    self.line((10., y), (21., y));
                }
            }
            FormatIcon::Quote => {
                self.line((4., 4.), (4., 20.));
                for (y, right) in [(6., 20.), (12., 20.), (18., 16.)] {
                    self.line((9., y), (right, y));
                }
            }
            FormatIcon::Code | FormatIcon::CodeBlock => {
                self.path(&[(8., 7.), (3., 12.), (8., 17.)]);
                self.path(&[(16., 7.), (21., 12.), (16., 17.)]);
                self.line((14., 5.), (10., 19.));
                if matches!(kind, FormatIcon::CodeBlock) {
                    self.line((3.5, 21.5), (20.5, 21.5));
                }
            }
        }
    }
}

/// Moves the end of `points` at `index` along its segment, away from the
/// point at `toward`, by `distance` (towards it when negative). A segment
/// shorter than twice the distance is left as it is.
fn extend(points: &mut [Pos2], index: usize, toward: usize, distance: f32) {
    let along = points[index] - points[toward];
    if along.length() > distance.abs() * 2.0 {
        points[index] += along.normalized() * distance;
    }
}

/// Points along a circle from `from` to `to` degrees (clockwise on screen
/// when `to > from`), at most 10 degrees apart.
fn arc(center: (f32, f32), radius: f32, from: f32, to: f32) -> Vec<(f32, f32)> {
    let steps = ((to - from).abs() / 10.0).ceil().max(1.0) as usize;
    (0..=steps)
        .map(|step| {
            let angle = (from + (to - from) * step as f32 / steps as f32).to_radians();
            (
                center.0 + radius * angle.cos(),
                center.1 + radius * angle.sin(),
            )
        })
        .collect()
}

/// Replaces each corner of a polyline with a quadratic curve of up to
/// `radius(index)` for the corner at `index`, limited to half of each
/// adjacent edge.
fn fillet(points: &[(f32, f32)], closed: bool, radius: impl Fn(usize) -> f32) -> Vec<(f32, f32)> {
    let n = points.len();
    if n < 3 {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity(n * 6);
    for i in 0..n {
        let corner = points[i];
        let ends = !closed && (i == 0 || i == n - 1);
        if ends {
            out.push(corner);
            continue;
        }
        let before = points[(i + n - 1) % n];
        let after = points[(i + 1) % n];
        let toward = |to: (f32, f32)| {
            let (dx, dy) = (to.0 - corner.0, to.1 - corner.1);
            let length = dx.hypot(dy);
            (dx / length, dy / length, length)
        };
        let (ax, ay, a) = toward(before);
        let (bx, by, b) = toward(after);
        let r = radius(i).min(a * 0.5).min(b * 0.5);
        // A sharp corner is one point: five copies of it would make edges of
        // no length, which break the normals of a filled polygon.
        if r <= f32::EPSILON {
            out.push(corner);
            continue;
        }
        let start = (corner.0 + ax * r, corner.1 + ay * r);
        let end = (corner.0 + bx * r, corner.1 + by * r);
        for step in 0..=4 {
            let t = step as f32 / 4.0;
            let u = 1.0 - t;
            out.push((
                u * u * start.0 + 2.0 * u * t * corner.0 + t * t * end.0,
                u * u * start.1 + 2.0 * u * t * corner.1 + t * t * end.1,
            ));
        }
    }
    out
}

pub(crate) struct Control<'a> {
    pub id: Id,
    pub label: &'a str,
    pub visible: bool,
    pub selected: bool,
}

/// A square control of a toolbar: hidden until `style.visible` or focused,
/// filled when hovered, focused, or selected. `glyph` paints its symbol in
/// the given color.
pub(crate) fn control(
    ui: &Ui,
    rect: Rect,
    style: Control<'_>,
    glyph: impl FnOnce(&Ui, Rect, Color32),
) -> Response {
    let focused = ui.memory(|mem| mem.has_focus(style.id));
    let exposed = style.visible || focused;
    // Focusable hidden targets stay in the tab order without taking a click
    // intended for underlying text. Pointer-driven areas reveal them first.
    let sense = if exposed {
        Sense::click()
    } else {
        Sense::focusable_noninteractive()
    };
    let response = ui.interact(rect, style.id, sense);
    response.widget_info(|| {
        WidgetInfo::selected(Role::Button, ui.is_enabled(), style.selected, style.label)
    });
    if exposed {
        if style.selected || response.hovered() || focused {
            let fill = if style.selected {
                selected_fill()
            } else {
                HOVER
            };
            ui.painter().rect_filled(rect, 6.0, fill);
        }
        let on_fill = if style.selected {
            on_selected()
        } else {
            accent()
        };
        if focused {
            ui.painter()
                .rect_stroke(rect, 6.0, Stroke::new(1.0_f32, on_fill), StrokeKind::Inside);
        }
        let color = if style.selected {
            on_fill
        } else if ui.is_enabled() {
            TEXT
        } else {
            MUTED.gamma_multiply(0.45)
        };
        glyph(ui, rect, color);
    }
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(style.label)
}

pub(crate) mod checklist;

#[cfg(test)]
pub(crate) mod inspector;

#[cfg(test)]
mod outline_study;

#[cfg(test)]
mod study;

#[cfg(test)]
mod duotone;

pub(crate) mod settings;
