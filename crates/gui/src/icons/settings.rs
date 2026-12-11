//! Two-tone glyphs for the navigation of the settings window. A glyph
//! that already has a two-tone form in [`Icon`] is painted with it.

use egui::{Painter, Pos2};

use super::{Duotone, Icon, Pen, arc, fillet};

/// A destination of the settings navigation.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Glyph {
    Profile,
    Status,
    Identity,
    IgnoredChat,
    Appearance,
    Messages,
    Notifications,
    Privacy,
    Keyboard,
    Daemon,
    Peers,
    Mailboxes,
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
    /// Every glyph, with its label, in the order of the navigation.
    #[cfg(test)]
    pub(crate) const SHEET: [(Self, &'static str); 14] = [
        (Self::Profile, "Profile"),
        (Self::Status, "Status"),
        (Self::Identity, "Identity"),
        (Self::IgnoredChat, "Ignored chat"),
        (Self::Appearance, "Appearance"),
        (Self::Messages, "Messages"),
        (Self::Notifications, "Notifications"),
        (Self::Privacy, "Privacy"),
        (Self::Keyboard, "Keyboard"),
        (Self::Daemon, "Daemon"),
        (Self::Peers, "Peers"),
        (Self::Mailboxes, "Mailboxes"),
        (Self::Network, "Network"),
        (Self::Daemons, "Other daemons"),
    ];

    /// Paints the glyph centred on `center` in a square of `size` points:
    /// its body in `tones.secondary`, its details in `tones.primary`.
    pub(crate) fn paint(self, painter: &Painter, center: Pos2, size: f32, tones: Duotone) {
        let pen = Pen::new(painter, center, size, tones.primary);
        let body = |points: &[(f32, f32)]| pen.fill_convex(points, tones.secondary);
        let fill = |points: &[(f32, f32)]| pen.fill_convex(points, tones.primary);
        match self {
            Self::Profile => Icon::Person.paint_duotone(painter, center, size, tones),
            Self::Messages => Icon::Direct.paint_duotone(painter, center, size, tones),
            Self::IgnoredChat => {
                Icon::Direct.paint_duotone(painter, center, size, tones);
                pen.strike_over(tones.background);
            }
            // A face, without the plus that adds a reaction.
            Self::Status => {
                body(&disc((12., 12.), 9.));
                pen.dot(9., 10., 1.3);
                pen.dot(15., 10., 1.3);
                pen.curve(&arc((12., 12.), 4.75, 30., 150.), false);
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
            Self::Notifications => Icon::Bell.paint_duotone(painter, center, size, tones),
            // An eye crossed out: what leaves the device. The eye is the
            // body, its pupil and the slash the details.
            Self::Privacy => {
                let mut eye = arc((12., 20.5), 12., 225., 315.);
                eye.extend(arc((12., 3.5), 12., 45., 135.));
                body(&eye);
                pen.dot(12., 12., 2.25);
                pen.strike_over(tones.background);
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
            // A tray that holds what arrives while its owner is away.
            Self::Mailboxes => {
                body(&rect((3., 4.5), (21., 19.5), 3.));
                pen.path(&[
                    (3., 13.),
                    (8., 13.),
                    (9.5, 15.5),
                    (14.5, 15.5),
                    (16., 13.),
                    (21., 13.),
                ]);
            }
            // A broadcast: a node, and two waves either side of it. The
            // pane holds the relays, the direct paths, and discovery.
            Self::Network => {
                body(&disc((12., 12.), 3.25));
                pen.dot(12., 12., 1.5);
                pen.curve(&arc((12., 12.), 6., 140., 220.), false);
                pen.curve(&arc((12., 12.), 6., -40., 40.), false);
                pen.curve(&arc((12., 12.), 10., 145., 215.), false);
                pen.curve(&arc((12., 12.), 10., -35., 35.), false);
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
