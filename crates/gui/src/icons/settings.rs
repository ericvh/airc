//! Two-tone glyphs for the navigation of the settings mock
//! (`profile::inspector`). They are studies: the application does not use
//! them. A glyph that already has a two-tone form in [`Icon`] is painted
//! with it.

use egui::{Painter, Pos2};

use super::{Duotone, Icon, Pen, arc, fillet};

/// A destination of the settings navigation.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Glyph {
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

fn disc(center: (f32, f32), radius: f32) -> Vec<(f32, f32)> {
    let mut points = arc(center, radius, 0., 360.);
    points.pop();
    points
}

fn rect(a: (f32, f32), b: (f32, f32), radius: f32) -> Vec<(f32, f32)> {
    fillet(&[a, (b.0, a.1), b, (a.0, b.1)], true, |_| radius)
}

impl Glyph {
    /// Paints the glyph centred on `center` in a square of `size` points:
    /// its body in `tones.secondary`, its details in `tones.primary`.
    pub(crate) fn paint(self, painter: &Painter, center: Pos2, size: f32, tones: Duotone) {
        let pen = Pen::new(painter, center, size, tones.primary);
        let body = |points: &[(f32, f32)]| pen.fill_convex(points, tones.secondary);
        let fill = |points: &[(f32, f32)]| pen.fill_convex(points, tones.primary);
        match self {
            Self::Profile => Icon::Person.paint_duotone(painter, center, size, tones),
            Self::Messages => Icon::Compose.paint_duotone(painter, center, size, tones),
            // A face with a plus beside it.
            Self::Status => {
                body(&disc((9.75, 14.25), 7.75));
                pen.dot(7.25, 12.5, 1.3);
                pen.dot(12.25, 12.5, 1.3);
                pen.curve(&arc((9.75, 14.25), 3.9, 35., 145.), false);
                pen.line((19., 2.25), (19., 7.75));
                pen.line((16.25, 5.), (21.75, 5.));
            }
            // A key: the bow is the body, the shaft and its teeth the
            // details.
            Self::Identity => {
                body(&disc((6.75, 12.), 5.25));
                pen.dot(6.75, 12., 1.5);
                pen.path(&[(12., 12.), (21.25, 12.), (21.25, 16.)]);
                pen.line((17., 12.), (17., 15.));
            }
            // A disc, half of it in the primary tone.
            Self::Appearance => {
                body(&disc((12., 12.), 9.));
                fill(&arc((12., 12.), 6., -90., 90.));
                pen.circle(12., 12., 9.);
            }
            // A bell: the dome is the body, the clapper the detail.
            Self::Notifications => {
                let mut dome = arc((12., 9.5), 6., 180., 360.);
                dome.extend([(18., 15.), (6., 15.)]);
                body(&dome);
                body(&[(6., 14.), (18., 14.), (20.5, 17.), (3.5, 17.)]);
                let mut clapper = arc((12., 19.), 2.5, 0., 180.);
                clapper.push((14.5, 19.));
                fill(&clapper);
            }
            // A lock: the case is the body, the shackle and keyhole the
            // details.
            Self::Privacy => {
                body(&rect((4.5, 10.5), (19.5, 21.), 2.5));
                let mut shackle = vec![(8., 10.5)];
                shackle.extend(arc((12., 7.), 4., 180., 360.));
                shackle.push((16., 10.5));
                pen.curve(&shackle, false);
                pen.line((12., 14.75), (12., 16.75));
            }
            // A keyboard: three keys over a space bar.
            Self::Keyboard => {
                body(&rect((2., 5.5), (22., 18.5), 3.));
                for x in [7., 12., 17.] {
                    pen.dot(x, 10., 1.2);
                }
                pen.line((8., 14.5), (16., 14.5));
            }
            // A machine of two units, each with a light.
            Self::Daemon => {
                body(&rect((3., 3.5), (21., 20.5), 3.));
                for y in [8., 16.] {
                    pen.dot(7.5, y, 1.3);
                    pen.line((11.5, y), (17., y));
                }
            }
            // Three endpoints joined to one another.
            Self::Peers => {
                pen.path(&[(12., 6.5), (5.5, 17.5), (18.5, 17.5), (12., 6.5)]);
                for at in [(12., 6.5), (5.5, 17.5), (18.5, 17.5)] {
                    body(&disc(at, 4.));
                    pen.dot(at.0, at.1, 1.3);
                }
            }
            // A globe: the equator and one meridian.
            Self::Network => {
                body(&disc((12., 12.), 9.5));
                pen.line((3., 12.), (21., 12.));
                let meridian: Vec<_> = arc((0., 0.), 9., 0., 360.)
                    .into_iter()
                    .map(|(x, y)| (12. + x * 0.42, 12. + y))
                    .collect();
                pen.curve(&meridian, true);
            }
            // A terminal with a prompt: a daemon to attach to.
            Self::Daemons => {
                body(&rect((2., 4.), (22., 20.), 3.));
                pen.path(&[(6.5, 9.), (10., 12.), (6.5, 15.)]);
                pen.line((12.5, 15.5), (17., 15.5));
            }
        }
    }
}
