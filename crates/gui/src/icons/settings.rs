//! Two-tone glyphs for the navigation of the settings and channel windows. A glyph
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
    Following,
    Invitations,
    Grant,
    Helpers,
    Guide,
    Policy,
    SubChannels,
    Forge,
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
    pub(crate) const SHEET: [(Self, &'static str); 22] = [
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
        (Self::Following, "Following"),
        (Self::Invitations, "Invitations"),
        (Self::Grant, "Grant access"),
        (Self::Helpers, "Helpers"),
        (Self::Guide, "Guide"),
        (Self::Policy, "Policy"),
        (Self::SubChannels, "Sub-channels"),
        (Self::Forge, "Forge"),
    ];

    /// Paints the glyph centred on `center` in a square of `size` points:
    /// its body in `tones.secondary`, its details in `tones.primary`.
    pub(crate) fn paint(self, painter: &Painter, center: Pos2, size: f32, tones: Duotone) {
        let pen = Pen::new(painter, center, size, tones.primary);
        let body = |points: &[(f32, f32)]| pen.fill_convex(points, tones.secondary);
        let fill = |points: &[(f32, f32)]| pen.fill_convex(points, tones.primary);
        match self {
            Self::Guide => Icon::Info.paint_duotone(painter, center, size, tones),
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
            // A padlock: what this device keeps to itself. The case is the
            // body, the shackle and the keyhole the details.
            Self::Privacy => {
                let mut shackle = vec![(7.5, 11.)];
                shackle.extend(arc((12., 7.5), 4.5, 180., 360.));
                shackle.push((16.5, 11.));
                pen.curve(&shackle, false);
                body(&rect((4., 10.), (20., 21.), 3.));
                pen.dot(12., 14.75, 1.75);
                pen.line((12., 15.5), (12., 17.75));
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
            // A feed: a quarter disc, a source dot and an outer wave.
            Self::Following => {
                let mut pie = vec![(5., 19.)];
                pie.extend(arc((5., 19.), 10., -90., 0.));
                body(&pie);
                pen.curve(&arc((5., 19.), 15., -90., 0.), false);
                pen.dot(5., 19., 1.8);
            }
            // A person beside a plus: the torso is the body.
            Self::Invitations => {
                body(&fillet(
                    &[
                        (2., 21.),
                        (2., 18.25),
                        (5.5, 15.),
                        (11.5, 15.),
                        (15., 18.25),
                        (15., 21.),
                    ],
                    true,
                    |_| 3.,
                ));
                fill(&disc((8.5, 7.5), 4.));
                pen.line((16.5, 9.), (22., 9.));
                pen.line((19.25, 6.25), (19.25, 11.75));
            }
            // A shield with a check.
            Self::Grant => {
                body(&fillet(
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
                ));
                pen.path(&[(8.5, 12.), (11., 14.5), (15.5, 9.5)]);
            }
            // An hourglass: the bulbs are the body, the caps and the sand
            // that has run the details.
            Self::Helpers => {
                body(&[(7.5, 4.5), (16.5, 4.5), (16.5, 7.), (12., 11.5), (7.5, 7.)]);
                body(&[
                    (12., 12.5),
                    (16.5, 17.),
                    (16.5, 19.5),
                    (7.5, 19.5),
                    (7.5, 17.),
                ]);
                fill(&[(12., 15.5), (15., 19.5), (9., 19.5)]);
                pen.line((5.5, 3.5), (18.5, 3.5));
                pen.line((5.5, 20.5), (18.5, 20.5));
            }
            // A gear: a disc and eight teeth, with its hub.
            Self::Policy => {
                body(&disc((12., 12.), 7.5));
                for tooth in 0..8 {
                    let at = tooth as f32 * 45.;
                    let point = |angle: f32, radius: f32| {
                        let angle = angle.to_radians();
                        (12. + radius * angle.cos(), 12. + radius * angle.sin())
                    };
                    body(&[
                        point(at - 16., 7.),
                        point(at - 10., 10.),
                        point(at + 10., 10.),
                        point(at + 16., 7.),
                    ]);
                }
                fill(&disc((12., 12.), 2.75));
            }
            // A parent and a child joined by a line.
            Self::SubChannels => {
                body(&rect((3., 3.), (10.5, 10.5), 2.));
                body(&rect((13.5, 13.5), (21., 21.), 2.));
                pen.path_r(&[(6.75, 10.5), (6.75, 17.25), (13.5, 17.25)], 3.);
            }
            // Three commits joined: a change request on a forge.
            Self::Forge => {
                pen.line((6., 8.), (6., 16.));
                pen.path_r(&[(18., 16.), (18., 5.5), (9., 5.5)], 5.);
                for at in [(6., 5.5), (6., 18.5), (18., 18.5)] {
                    body(&disc(at, 3.25));
                    pen.dot(at.0, at.1, 1.2);
                }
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
