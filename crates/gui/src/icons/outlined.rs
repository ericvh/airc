//! Outlined duotone glyphs. Coordinates are on a 24-unit design grid.
use super::{Duotone, Icon, settings::Glyph};
use crate::icons::{FormatIcon, arc};
use crate::markdown::CheckState;
use egui::{Color32 as C, Painter, Pos2, Shape, Stroke, pos2, vec2};

type P = (f32, f32);

/// Emit the same paths to a painter or to the control mesh cache.
pub(super) trait Surface {
    fn add(&self, shape: Shape);
    fn pixels_per_point(&self) -> f32;
}

impl Surface for Painter {
    fn add(&self, shape: Shape) {
        self.add(shape);
    }

    fn pixels_per_point(&self) -> f32 {
        self.pixels_per_point()
    }
}

fn rect(l: f32, t: f32, r: f32, b: f32) -> [P; 4] {
    [(l, t), (r, t), (r, b), (l, b)]
}

/// One glyph's grid, colours and drawing surface.
#[derive(Clone, Copy)]
pub(super) struct Outlined<'a> {
    p: &'a dyn Surface,
    c: Pos2,
    size: f32,
    ink: C,
    accent_fill: C,
    bg: C,
    mirror: bool,
}

impl<'a> Outlined<'a> {
    /// Centre a design grid on this glyph's square.
    pub(super) fn new(p: &'a dyn Surface, c: Pos2, size: f32, tones: Duotone) -> Self {
        Self {
            p,
            c,
            size,
            ink: tones.primary,
            accent_fill: tones.secondary,
            bg: tones.background,
            mirror: false,
        }
    }

    fn coords(&self, ps: &[P]) -> Vec<Pos2> {
        let scale = self.size / 24.;
        ps.iter()
            .map(|&(x, y)| {
                self.c + vec2(if self.mirror { 12. - x } else { x - 12. }, y - 12.) * scale
            })
            .collect()
    }
    fn stroke(&self) -> Stroke {
        Stroke::new((2.12 * self.size / 24.).max(1.10), self.ink)
    }
    fn fill(&self, ps: &[P], color: C) {
        self.p
            .add(Shape::convex_polygon(self.coords(ps), color, Stroke::NONE));
    }
    fn draw(&self, ps: &[P]) {
        self.p
            .add(Shape::closed_line(self.coords(ps), self.stroke()));
    }
    fn line(&self, ps: &[P]) {
        self.p.add(Shape::line(self.coords(ps), self.stroke()));
    }
    fn outline(&self, ps: &[P]) {
        self.fill(ps, self.accent_fill);
        self.draw(ps);
    }
    fn disk(&self, center: P, r: f32, color: C) {
        let mut pts = arc(center, r, 0., 360.);
        pts.pop();
        self.fill(&pts, color);
    }
    fn round(&self, center: P, r: f32) {
        let mut pts = arc(center, r, 0., 360.);
        pts.pop();
        self.outline(&pts);
    }
    fn slash(&self) {
        let path = self.coords(&[(2.7, 2.7), (21.3, 21.3)]);
        self.p.add(Shape::line(
            path.clone(),
            Stroke::new(self.stroke().width * 2.35, self.bg),
        ));
        self.p.add(Shape::line(path, self.stroke()));
    }

    /// Draw a standard glyph. Reply reflects the same ribbon as Forward.
    pub(super) fn icon(mut self, icon: Icon) {
        self.mirror = icon == Icon::Reply;
        let (ink, accent_fill, bg, size) = (self.ink, self.accent_fill, self.bg, self.size);
        let fill = |ps: &[P], col| self.fill(ps, col);
        let line = |ps: &[P]| self.line(ps);
        let draw = |ps: &[P]| self.draw(ps);
        let disk = |center, r, col| self.disk(center, r, col);
        let outline = |ps: &[P]| self.outline(ps);
        match icon {
            Icon::Home => {
                fill(
                    &[
                        (4.8, 9.6),
                        (12., 3.45),
                        (19.2, 9.6),
                        (19.2, 20.5),
                        (4.8, 20.5),
                    ],
                    accent_fill,
                );
                fill(&rect(9.6, 13., 14.4, 21.), bg);
                line(&[(1.8, 12.1), (12., 3.35), (22.2, 12.1)]);
                line(&[
                    (4.8, 9.7),
                    (4.8, 20.5),
                    (9.6, 20.5),
                    (9.6, 13.),
                    (14.4, 13.),
                    (14.4, 20.5),
                    (19.2, 20.5),
                    (19.2, 9.7),
                ]);
            }
            Icon::Direct => {
                self.fill(&rect(3., 4., 21., 16.5), self.accent_fill);
                self.fill(&[(6., 16.), (6., 20.), (11., 16.)], self.accent_fill);
                self.draw(&[
                    (3., 4.),
                    (21., 4.),
                    (21., 16.5),
                    (11., 16.5),
                    (6., 20.),
                    (6., 16.5),
                    (3., 16.5),
                ]);
                for x in [8., 12., 16.] {
                    self.disk((x, 10.25), 1.15, self.ink);
                }
            }
            Icon::Unread => {
                let body = rect(2.75, 5., 21.25, 19.);
                let flap = [body[0], (12., 13.), body[1]];
                self.fill(&body, self.accent_fill);
                self.fill(&flap, self.bg);
                self.line(&flap);
                // The flap reaches the top edge. Paint the frame last so
                // its inner half survives the background cutout.
                self.draw(&body);
            }
            Icon::Activity => {
                for (y, x) in [(5., 21.), (12., 17.), (19., 20.)] {
                    self.disk(
                        (4.5, y),
                        2.1,
                        if y == 5. { self.accent_fill } else { self.ink },
                    );
                    self.line(&[(9., y), (x, y)]);
                }
            }
            Icon::Bell | Icon::BellOff => {
                let mut points = arc((12., 9.), 6.15, 180., 360.);
                points.extend([(18.15, 13.8), (20.25, 17.3), (3.75, 17.3), (5.85, 13.8)]);
                let mut cap = arc((12., 9.), 6.15, 180., 360.);
                cap.extend([(18.15, 15.2), (5.85, 15.2)]);
                fill(&cap, accent_fill);
                fill(
                    &[(5.85, 13.7), (18.15, 13.7), (20.25, 17.3), (3.75, 17.3)],
                    accent_fill,
                );
                draw(&points);
                fill(&arc((12., 19.45), 2.55, 0., 180.), ink);
                if icon == Icon::BellOff {
                    self.slash();
                }
            }
            Icon::Bookmark | Icon::BookmarkRemove => {
                let notch = 12.75;
                self.fill(&rect(4.75, 3.5, 19.25, 20.5), self.accent_fill);
                self.fill(&[(4.75, 20.5), (12., notch), (19.25, 20.5)], self.bg);
                self.draw(&[
                    (4.75, 3.5),
                    (19.25, 3.5),
                    (19.25, 20.5),
                    (12., notch),
                    (4.75, 20.5),
                ]);
                if icon == Icon::BookmarkRemove {
                    line(&[(8.3, 8.5), (15.7, 8.5)]);
                }
            }
            Icon::Compose => {
                self.outline(&rect(3., 3., 21., 21.));
                self.line(&[(12., 6.75), (12., 17.25)]);
                self.line(&[(6.75, 12.), (17.25, 12.)]);
            }
            Icon::Lock | Icon::Unlock => {
                let mut arch = vec![(7.2, 10.)];
                if icon == Icon::Lock {
                    arch.extend(arc((12., 7.65), 4.8, 180., 360.));
                    arch.push((16.8, 10.));
                } else {
                    arch.extend(arc((11.6, 6.7), 4.4, 180., 360.));
                }
                line(&arch);
                outline(&rect(4.4, 10., 19.6, 20.9));
            }
            Icon::Gear => {
                let pt = |angle: f32, r: f32| {
                    let (sin, cos) = angle.to_radians().sin_cos();
                    (12. + r * cos, 12. + r * sin)
                };
                let mut contour = Vec::new();
                for k in 0..6 {
                    let a = k as f32 * 60.;
                    let q = [
                        pt(a - 18., 7.45),
                        pt(a - 12.5, 10.1),
                        pt(a + 12.5, 10.1),
                        pt(a + 18., 7.45),
                    ];
                    contour.extend(q);
                    fill(
                        &[pt(a - 18., 6.2), q[1], q[2], pt(a + 18., 6.2)],
                        accent_fill,
                    );
                }
                disk((12., 12.), 7.4, accent_fill);
                draw(&contour);
                disk((12., 12.), 3.92, ink);
                disk((12., 12.), 2.0, bg);
            }
            Icon::Calendar => {
                let v = if size <= 15. {
                    vec![12.]
                } else {
                    vec![9., 15.]
                };
                fill(&rect(3., 9.5, 21., 20.8), accent_fill);
                draw(&rect(3., 4.75, 21., 20.8));
                for x in [7.25, 16.75] {
                    line(&[(x, 1.9), (x, 5.)]);
                }
                line(&[(3., 9.5), (21., 9.5)]);
                line(&[(3., 15.1), (21., 15.1)]);
                for x in v {
                    line(&[(x, 9.5), (x, 20.8)]);
                }
            }
            Icon::Attach => {
                // A plus marks attachment as an action, distinct from browsing files.
                self.line(&[(12., 4.), (12., 20.)]);
                self.line(&[(4., 12.), (20., 12.)]);
            }
            Icon::Folder => {
                fill(&rect(2.5, 7., 21.5, 19.6), accent_fill);
                fill(
                    &[(2.5, 4.45), (9.45, 4.45), (13.1, 8.2), (2.5, 8.2)],
                    accent_fill,
                );
                draw(&[
                    (2.5, 4.45),
                    (9.45, 4.45),
                    (12.4, 7.05),
                    (21.5, 7.05),
                    (21.5, 19.6),
                    (2.5, 19.6),
                ]);
            }
            Icon::Trash => {
                fill(&[(8., 5.), (9.45, 2.55), (14.55, 2.55), (16., 5.)], ink);
                line(&[(2.95, 5.4), (21.05, 5.4)]);
                let bin = [(5.35, 8.15), (6.6, 20.75), (17.4, 20.75), (18.65, 8.15)];
                fill(&bin, accent_fill);
                line(&bin);
            }
            Icon::Forward | Icon::Reply => {
                // Two curves form a tapered ribbon. The head keeps a full cut-in on each side.
                let curve = |a: P, b: P, h: P, d: P| {
                    let bezier = egui::epaint::CubicBezierShape::from_points_stroke(
                        [a, b, h, d].map(|(x, y)| pos2(x, y)),
                        false,
                        C::TRANSPARENT,
                        Stroke::NONE,
                    );
                    (0..=20)
                        .map(|i| {
                            let point = bezier.sample(i as f32 / 20.);
                            (point.x, point.y)
                        })
                        .collect::<Vec<_>>()
                };
                let mut outer = curve((4.4, 19.4), (1.5, 11.9), (6.35, 7.35), (13.1, 7.35));
                let mut inner = curve((13.1, 13.9), (9.55, 13.9), (6.9, 14.7), (5.15, 19.32));
                let head = [(13.1, 3.55), (21.35, 10.6), (13.1, 17.65)];
                let mut path = outer.clone();
                path.extend(head);
                path.extend(inner.iter().copied());
                outer.extend([(13.1, 13.9), (5.15, 19.32)]);
                fill(&outer, accent_fill);
                inner.extend([(5.15, 20.5), (13.1, 20.5)]);
                fill(&inner, bg);
                fill(
                    &[(12.65, 7.35), (13.5, 7.35), (13.5, 13.9), (12.65, 13.9)],
                    accent_fill,
                );
                fill(&head, accent_fill);
                draw(&path);
            }

            Icon::Brand => {
                super::brand::Fold::for_size(size).paint(self.p, self.c, size, ink, accent_fill)
            }
            Icon::Pencil => {
                outline(&[
                    (3., 21.),
                    (4.25, 15.4),
                    (16.9, 2.75),
                    (21.25, 7.1),
                    (8.6, 19.75),
                ]);
                line(&[(13.65, 6.), (18., 10.35)]);
            }
            Icon::Info => {
                self.round((12., 12.), 9.35);
                disk((12., 7.65), 1.28, ink);
                line(&[(9.45, 11.), (12., 11.), (12., 16.55)]);
                line(&[(9.4, 16.55), (14.6, 16.55)]);
            }
            Icon::Help => {
                self.round((12., 12.), 9.35);
                let mut hook = arc((12., 9.35), 2.8, 190., 395.);
                hook.extend([(12., 13.), (12., 14.15)]);
                line(&hook);
                disk((12., 17.15), 1.24, ink);
            }
            Icon::Issue => {
                self.round((12., 12.), 9.35);
                disk((12., 12.), 2.65, ink);
            }
            Icon::Clock => {
                self.round((12., 12.), 9.35);
                line(&[(12., 5.9), (12., 12.), (16.1, 14.4)]);
            }
            Icon::Smile => {
                self.round((12., 12.), 9.35);
                for x in [8.9, 15.1] {
                    disk((x, 10.), 1.28, ink);
                }
                line(&arc((12., 12.), 4.9, 27., 153.));
            }
            Icon::Eye | Icon::EyeOff => {
                let mut lens = arc((12., 16.4), 11.1, 203.35, 336.65);
                let lower = arc((12., 7.6), 11.1, 23.35, 156.65);
                lens.extend_from_slice(&lower[1..lower.len() - 1]);
                draw(&lens);
                self.round((12., 12.), 3.45);
                if icon == Icon::EyeOff {
                    self.slash();
                }
            }
            Icon::Hourglass => {
                for y in [3.25, 20.75] {
                    line(&[(4., y), (20., y)]);
                }
                fill(&[(6.5, 6.8), (17.5, 6.8), (12., 12.)], accent_fill);
                fill(&[(12., 14.5), (17.5, 20.75), (6.5, 20.75)], accent_fill);
                for x in [6.5, 17.5] {
                    line(&[(x, 3.25), (x, 7.25), (12., 12.), (x, 16.75), (x, 20.75)]);
                }
            }
            Icon::Join => {
                line(&[
                    (6.5, 7.),
                    (6.5, 3.),
                    (21., 3.),
                    (21., 21.),
                    (6.5, 21.),
                    (6.5, 17.),
                ]);
                line(&[(2., 12.), (15.5, 12.)]);
                line(&[(11., 7.), (15.5, 12.), (11., 17.)]);
            }
            Icon::Leave => {
                outline(&rect(3., 3.25, 10., 20.75));
                line(&[(9.5, 12.), (21.5, 12.)]);
                line(&[(16.5, 7.), (21.5, 12.), (16.5, 17.)]);
            }
            Icon::Person | Icon::PersonAdd | Icon::PersonRemove => {
                let x = if icon == Icon::Person { 12. } else { 8.75 };
                self.round((x, 6.7), 4.05);
                let w = if icon == Icon::Person { 8.75 } else { 6.35 };
                outline(&[
                    (x - w, 21.),
                    (x - w, 17.),
                    (x - w + 3., 14.),
                    (x + w - 3., 14.),
                    (x + w, 17.),
                    (x + w, 21.),
                ]);
                if icon != Icon::Person {
                    line(&[(15.3, 8.6), (22.6, 8.6)]);
                    if icon == Icon::PersonAdd {
                        line(&[(18.95, 4.95), (18.95, 12.25)]);
                    }
                }
            }
            Icon::Search => {
                line(&[(15., 15.), (21.5, 21.5)]);
                self.accent_fill = bg;
                self.round((10., 10.), 7.2);
            }
            Icon::FindInList => {
                for (y, x) in [(4., 20.), (10.5, 7.), (17., 7.)] {
                    line(&[(2.4, y), (x, y)]);
                }
                line(&[(17., 16.25), (22., 21.25)]);
                self.round((14.5, 13.75), 4.75);
            }
            Icon::Plus => {
                line(&[(12., 3.), (12., 21.)]);
                line(&[(3., 12.), (21., 12.)]);
            }
            Icon::Channel => {
                fill(
                    &[(9., 8.5), (16., 8.5), (15., 15.5), (8., 15.5)],
                    accent_fill,
                );
                for x in [10., 17.] {
                    line(&[(x, 2.75), (x - 3., 21.25)]);
                }
                for y in [8.5, 15.5] {
                    line(&[(3., y), (21., y)]);
                }
            }
            Icon::Branch => {
                line(&[(6.5, 10.), (6.5, 17.5), (14., 17.5)]);
                outline(&rect(3., 3., 10., 10.));
                outline(&rect(14., 14., 21., 21.));
            }
            Icon::ChangeRequest => {
                line(&[(6., 18.5), (6., 5.5), (14.5, 5.5), (18., 9.), (18., 18.5)]);
                for at in [(6., 5.5), (6., 18.5), (18., 18.5)] {
                    self.round(at, 3.05);
                }
            }
            Icon::Commit => {
                line(&[(1.5, 12.), (22.5, 12.)]);
                self.round((12., 12.), 4.85);
            }
            Icon::ShieldCheck => {
                outline(&[
                    (12., 2.),
                    (20.75, 5.4),
                    (20., 13.),
                    (17.5, 17.8),
                    (12., 21.8),
                    (6.5, 17.8),
                    (4., 13.),
                    (3.25, 5.4),
                ]);
                line(&[(7.55, 11.4), (10.65, 14.5), (16.45, 8.7)]);
            }
            Icon::Key => {
                line(&[(11., 12.), (21.25, 12.), (21.25, 17.)]);
                line(&[(17., 12.), (17., 15.75)]);
                self.round((7., 12.), 4.85);
                disk((7., 12.), 1.25, ink);
            }
            Icon::Feed => {
                self.round((5.35, 18.65), 2.55);
                for r in [9., 16.] {
                    line(&arc((4., 20.), r, -90., 0.));
                }
            }
            Icon::Archive | Icon::RestoreArchive => {
                outline(&rect(4.25, 8., 19.75, 21.));
                draw(&rect(2.5, 3., 21.5, 8.));
                let (tip, base) = if icon == Icon::Archive {
                    (17.95, 14.45)
                } else {
                    (11.05, 14.55)
                };
                line(&[(12., 11.), (12., 18.)]);
                line(&[(8.5, base), (12., tip), (15.5, base)]);
            }
            Icon::History | Icon::Refresh => {
                let history = icon == Icon::History;
                let (start, end, base, tip) = if history {
                    (195., -90., 13.25, 9.5)
                } else {
                    (-15., 270., 10.75, 14.5)
                };
                line(&arc((12., 12.5), 8., start, end));
                if history {
                    line(&[(12., 8.5), (12., 12.5), (16., 14.75)]);
                }
                outline(&[(base, 1.95), (tip, 4.5), (base, 7.05)]);
            }
            Icon::Terminal => {
                outline(&rect(2.25, 4.25, 21.75, 19.75));
                line(&[(6., 8.5), (9.5, 12.), (6., 15.5)]);
                line(&[(12., 15.5), (18., 15.5)]);
            }
            Icon::Details => {
                fill(&rect(13., 4.25, 21.75, 19.75), accent_fill);
                draw(&rect(2.25, 4.25, 21.75, 19.75));
                line(&[(13., 4.25), (13., 19.75)]);
                for y in [9.75, 14.25] {
                    line(&[(15.5, y), (19.25, y)]);
                }
            }
            Icon::More | Icon::MoreVertical => {
                for t in [5., 12., 19.] {
                    let (x, y) = if icon == Icon::More {
                        (t, 12.)
                    } else {
                        (12., t)
                    };
                    fill(&rect(x - 2., y - 2., x + 2., y + 2.), ink);
                }
            }
            Icon::Close => {
                line(&[(5., 5.), (19., 19.)]);
                line(&[(19., 5.), (5., 19.)]);
            }
            Icon::React => {
                self.round((9.5, 14.5), 7.15);
                for x in [7.2, 11.8] {
                    disk((x, 12.85), 1.1, ink);
                }
                line(&arc((9.5, 14.5), 3.55, 30., 150.));
                line(&[(18.9, 1.55), (18.9, 8.45)]);
                line(&[(15.45, 5.), (22.35, 5.)]);
            }
            Icon::Copy => {
                draw(&rect(2.75, 2.75, 16.25, 16.25));
                outline(&rect(7.75, 7.75, 21.25, 21.25));
            }
            Icon::Expand => {
                for sign in [-1., 1.] {
                    let a = 12. + 8.5 * sign;
                    let b = 12. + sign;
                    line(&[(b, a), (a, a), (a, b)]);
                    line(&[(a, a), (12. + 1.75 * sign, 12. + 1.75 * sign)]);
                }
            }
            Icon::Diff => {
                outline(&rect(3., 3., 21., 21.));
                for y in [9., 16.6] {
                    line(&[(7.8, y), (16.2, y)]);
                }
                line(&[(12., 5.3), (12., 12.7)]);
            }
            Icon::Check => line(&[(3.3, 12.), (9.2, 17.9), (20.7, 6.4)]),
            Icon::ChevronRight => line(&[(8.5, 4.), (16.5, 12.), (8.5, 20.)]),
            Icon::ArrowDown => {
                line(&[(12., 2.5), (12., 20.5)]);
                line(&[(4.5, 13.), (12., 20.5), (19.5, 13.)]);
            }
            Icon::Disclosure(open) => {
                if open {
                    outline(&[(4., 8.), (20., 8.), (12., 16.5)]);
                } else {
                    outline(&[(8., 4.), (16.5, 12.), (8., 20.)]);
                }
            }
            Icon::NewTask => {
                // A clipboard with a check beneath the clip.
                outline(&rect(4., 4.5, 20., 21.));
                let clip = rect(8.5, 2.5, 15.5, 7.);
                fill(&clip, bg);
                draw(&clip);
                line(&[(7.5, 13.), (10.8, 16.3), (16.8, 10.3)]);
            }
            Icon::Send => {
                self.line(&[(3.75, 12.25), (12., 4.), (20.25, 12.25)]);
                self.line(&[(12., 4.5), (12., 21.)]);
            }
            Icon::Picture => {
                fill(
                    &[(6.25, 20.), (15., 10.75), (21., 16.), (21., 20.)],
                    accent_fill,
                );
                draw(&rect(3., 4., 21., 20.));
                disk((8.45, 9.2), 2.05, ink);
                line(&[(6.25, 20.), (15., 10.75), (21., 16.)]);
            }
            Icon::Formatting(format) => self.format(format),
        }
    }

    fn bold(&self) {
        for (y, x) in [(7.75, 13.), (16.25, 14.)] {
            let mut bowl = vec![(6.25, y - 4.25)];
            bowl.extend(arc((x, y), 4.25, -90., 90.));
            bowl.push((6.25, y + 4.25));
            self.outline(&bowl);
        }
        self.fill(&rect(5., 2.5, 8., 21.5), self.ink);
    }

    fn format(mut self, kind: FormatIcon) {
        let line = |ps: &[P]| self.line(ps);
        match kind {
            FormatIcon::Bold => {
                self.accent_fill = self.bg;
                self.bold();
            }
            FormatIcon::Italic => {
                line(&[(10., 3.5), (20., 3.5)]);
                line(&[(4., 20.5), (14., 20.5)]);
                line(&[(15., 3.5), (9., 20.5)]);
            }
            FormatIcon::Underline => {
                let mut cup = vec![(6., 2.75)];
                cup.extend(arc((12., 10.), 6., 180., 0.));
                cup.push((18., 2.75));
                line(&cup);
                line(&[(4., 20.5), (20., 20.5)]);
            }
            FormatIcon::Strike => {
                let mut s = vec![(17.5, 5.75), (15.25, 3.5)];
                s.extend(arc((10.5, 7.75), 4.25, 270., 90.));
                s.extend(arc((13.5, 16.25), 4.25, -90., 90.));
                s.extend([(8.75, 20.5), (6.5, 18.25)]);
                line(&s);
                line(&[(2.5, 12.), (21.5, 12.)]);
            }
            FormatIcon::Heading => {
                for x in [5., 13.] {
                    line(&[(x, 3.5), (x, 20.5)]);
                }
                line(&[(5., 12.), (13., 12.)]);
                let mut two = arc((18.75, 12.), 2.8, 190., 375.);
                two.extend([(16., 20.), (22., 20.)]);
                line(&two);
            }
            FormatIcon::Link => {
                for sign in [-1., 1.] {
                    let coords = [(-2.5, -5.), (1., -8.5), (8.5, -8.5), (8.5, -1.), (5., 2.5)];
                    line(&coords.map(|(x, y)| (12. + sign * x, 12. + sign * y)));
                }
                line(&[(8., 16.), (16., 8.)]);
            }
            FormatIcon::Ordered => {
                self.line(&[(2., 5.5), (5.5, 3.), (5.5, 10.)]);
                let mut two = arc((5., 15.7), 2.6, 190., 370.);
                two.extend([(2.75, 20.75), (8.25, 20.75)]);
                self.line(&two);
                for y in [6.5, 17.] {
                    self.line(&[(11.75, y), (22., y)]);
                }
            }
            FormatIcon::Bulleted => {
                for y in [5., 12., 19.] {
                    self.disk((4.5, y), 1.9, self.ink);
                    self.line(&[(10., y), (21.5, y)]);
                }
            }
            FormatIcon::Quote => {
                for x in [3., 14.] {
                    self.fill(&rect(x, 5.5, x + 7., 12.5), self.ink);
                    self.line(&[(x + 6., 12.), (x + 6., 15.), (x + 1., 19.)]);
                }
            }
            FormatIcon::Code => {
                line(&[(7.5, 7.), (2.5, 12.), (7.5, 17.)]);
                line(&[(16.5, 7.), (21.5, 12.), (16.5, 17.)]);
                line(&[(14.25, 4.5), (9.75, 19.5)]);
            }
            FormatIcon::CodeBlock => {
                self.draw(&rect(2.25, 4., 21.75, 20.));
                line(&[(6., 8.), (10., 12.), (6., 16.)]);
                line(&[(12., 16.), (18., 16.)]);
            }
        }
    }

    /// Draw the navigation equivalent of a standard glyph or its dedicated symbol.
    pub(super) fn settings(self, glyph: Glyph) {
        match glyph {
            Glyph::Profile => self.icon(Icon::Person),
            Glyph::Status => self.icon(Icon::Smile),
            Glyph::Identity => self.icon(Icon::Key),
            Glyph::IgnoredChat => {
                self.icon(Icon::Direct);
                self.slash();
            }
            Glyph::Appearance => {
                self.fill(&arc((12., 12.), 9.25, 90., 270.), self.accent_fill);
                let mut edge = arc((12., 12.), 9.25, 0., 360.);
                edge.pop();
                self.draw(&edge);
                self.line(&[(12., 2.75), (12., 21.25)]);
            }
            Glyph::Messages => self.icon(Icon::Direct),
            Glyph::Notifications => self.icon(Icon::Bell),
            Glyph::Privacy => self.icon(Icon::Lock),
            Glyph::Keyboard => {
                self.outline(&rect(2., 5., 22., 19.));
                for x in [7., 12., 17.] {
                    self.fill(&rect(x - 1.25, 8.45, x + 1.25, 10.95), self.ink);
                }
                self.line(&[(7., 14.5), (17., 14.5)]);
            }
            Glyph::Daemon => {
                self.outline(&rect(3., 3.25, 21., 20.75));
                self.line(&[(3., 12.), (21., 12.)]);
                for y in [7.6, 16.4] {
                    self.disk((7.4, y), 1.25, self.ink);
                    self.line(&[(11., y), (17.5, y)]);
                }
            }
            Glyph::DaemonActivity => {
                for y in [3., 10., 17.] {
                    for x in [3., 10., 17.] {
                        self.fill(&rect(x, y, x + 4., y + 4.), self.ink);
                    }
                }
            }
            Glyph::Peers => {
                let nodes = [(12., 5.35), (5.1, 17.95), (18.9, 17.95)];
                self.draw(&nodes);
                for pt in nodes {
                    self.round(pt, 3.1);
                }
            }
            Glyph::Mailboxes => self.icon(Icon::Unread),
            Glyph::Network => {
                self.round((12., 12.), 2.8);
                for a in [0., 180.] {
                    for r in [6.6, 10.3] {
                        self.line(&arc((12., 12.), r, a - 40., a + 40.));
                    }
                }
            }
            Glyph::Daemons => self.icon(Icon::Terminal),
            Glyph::Following => self.icon(Icon::Feed),
            Glyph::Invitations => self.icon(Icon::PersonAdd),
            Glyph::Grant => self.icon(Icon::ShieldCheck),
            Glyph::Helpers => self.icon(Icon::Hourglass),
            Glyph::Guide => self.icon(Icon::Info),
            Glyph::Policy => self.icon(Icon::Gear),
            Glyph::SubChannels => self.icon(Icon::Branch),
            Glyph::Forge => self.icon(Icon::ChangeRequest),
            Glyph::Archive => self.icon(Icon::Archive),
        }
    }

    /// Draw a checklist item in its current state.
    pub(super) fn checklist(&self, state: Option<CheckState>) {
        let center = (12., 12.);
        match state {
            None => self.fill(&rect(9., 9., 15., 15.), self.ink),
            Some(CheckState::Open | CheckState::Active) => {
                let mut edge = arc(center, 9., 0., 360.);
                edge.pop();
                if state == Some(CheckState::Active) {
                    self.fill(&arc(center, 9., -90., 90.), self.accent_fill);
                    self.line(&[(12., 3.), (12., 21.)]);
                }
                self.draw(&edge);
            }
            Some(CheckState::Done) => {
                self.round(center, 9.);
                self.line(&[(6.9, 12.), (10.35, 15.45), (17., 8.8)]);
            }
        }
    }
}

#[cfg(test)]
mod refinement;
