//! The original outlined glyphs (A) and the intermediate refinement (B).
use super::super::{FormatIcon, Icon, Outlined, arc, rect};
use super::Version;

impl Outlined<'_> {
    pub(super) fn study(self, version: Version, icon: Icon) {
        match version {
            Version::Previous => self.previous(icon),
            Version::Refined => self.refined(icon),
            Version::Simple => self.icon(icon),
        }
    }

    fn previous(self, icon: Icon) {
        let (accent_fill, bg, size) = (self.accent_fill, self.bg, self.size);
        let fill = |ps: &[_], col| self.fill(ps, col);
        let line = |ps: &[_]| self.line(ps);
        let draw = |ps: &[_]| self.draw(ps);
        let outline = |ps: &[_]| self.outline(ps);
        match icon {
            Icon::Direct => {
                // The lower balloon sits behind the foreground balloon.
                fill(&rect(9.5, 8., 21.5, 17.65), accent_fill);
                fill(&[(16., 17.), (21.5, 16.), (21.5, 21.)], accent_fill);
                draw(&[
                    (9.5, 8.),
                    (21.5, 8.),
                    (21.5, 20.6),
                    (17., 17.6),
                    (9.5, 17.6),
                ]);
                fill(&rect(2.5, 3.5, 15.5, 13.6), bg);
                fill(&[(2.5, 12.5), (8., 12.5), (2.5, 17.1)], bg);
                draw(&[
                    (2.5, 3.5),
                    (15.5, 3.5),
                    (15.5, 13.6),
                    (7., 13.6),
                    (2.5, 16.8),
                ]);
            }
            Icon::Unread => {
                let shape = [
                    (2.6, 12.9),
                    (5.7, 4.),
                    (18.3, 4.),
                    (21.4, 12.9),
                    (21.4, 20.),
                    (2.6, 20.),
                ];
                fill(&rect(2.6, 12.7, 21.4, 20.), accent_fill);
                fill(&[(7.2, 12.2), (16.8, 12.2), (14.7, 15.5), (9.3, 15.5)], bg);
                draw(&shape);
                line(&[
                    (2.6, 12.7),
                    (7.5, 12.7),
                    (9.35, 15.35),
                    (14.65, 15.35),
                    (16.5, 12.7),
                    (21.4, 12.7),
                ]);
            }
            Icon::Compose => {
                line(&[
                    (12.25, 4.75),
                    (3., 4.75),
                    (3., 21.),
                    (19.25, 21.),
                    (19.25, 11.75),
                ]);
                let pencil = [
                    (8.05, 15.95),
                    (9.05, 11.3),
                    (18.05, 2.3),
                    (21.7, 5.95),
                    (12.7, 14.95),
                ];
                outline(&pencil);
                if size > 15. {
                    line(&[(15.4, 4.95), (19.05, 8.6)]);
                }
            }
            Icon::Send => {
                fill(&[(9.25, 14.75), (20.75, 3.25), (13.75, 21.)], accent_fill);
                draw(&[(20.75, 3.25), (3., 10.25), (9.25, 14.75), (13.75, 21.)]);
                line(&[(9.25, 14.75), (20.75, 3.25)]);
            }
            Icon::Activity => self.icon(Icon::Bell),
            Icon::Bookmark => {
                let edge = if size <= 15. { 20.4 } else { 20.65 };
                fill(&rect(5.25, 3., 18.75, edge), accent_fill);
                fill(&[(5.25, edge), (12., 16.1), (18.75, edge)], bg);
                draw(&[
                    (5.25, 3.),
                    (18.75, 3.),
                    (18.75, edge),
                    (12., 16.1),
                    (5.25, edge),
                ]);
            }
            Icon::Join => {
                outline(&rect(14., 3.25, 21., 20.75));
                fill(&rect(8., 8., 13., 16.), bg);
                line(&[(2., 12.), (14., 12.)]);
                line(&[(9., 7.), (14., 12.), (9., 17.)]);
            }
            Icon::Search => {
                line(&[(14., 14.), (21.6, 21.6)]);
                self.round((10., 10.), 7.15);
            }
            Icon::Attach => self.icon(Icon::Folder),
            Icon::Formatting(kind) => match kind {
                FormatIcon::Bold => self.bold(),
                FormatIcon::Heading => {
                    for x in [6., 18.] {
                        line(&[(x, 3.5), (x, 20.5)]);
                        for y in [3.5, 20.5] {
                            line(&[(x - 3., y), (x + 3., y)]);
                        }
                    }
                    line(&[(6., 12.), (18., 12.)]);
                }
                FormatIcon::Ordered => {
                    line(&[(3., 5.5), (5.5, 3.5), (5.5, 9.)]);
                    let mut two = arc((5.3, 15.75), 2.2, 195., 375.);
                    two.extend([(3.25, 20.5), (8.25, 20.5)]);
                    line(&two);
                    for y in [6., 17.5] {
                        line(&[(11., y), (21.5, y)]);
                    }
                }
                FormatIcon::Bulleted => {
                    for y in [5., 12., 19.] {
                        self.fill(&rect(2.5, y - 2., 6.5, y + 2.), self.ink);
                        line(&[(9.5, y), (21.5, y)]);
                    }
                }
                FormatIcon::Quote => {
                    self.fill(&rect(2.5, 3., 6., 21.), self.accent_fill);
                    for (y, x) in [(5., 21.), (12., 21.), (19., 16.5)] {
                        line(&[(9., y), (x, y)]);
                    }
                }
                FormatIcon::CodeBlock => {
                    line(&[(7.5, 5.5), (2.5, 10.5), (7.5, 15.5)]);
                    line(&[(16.5, 5.5), (21.5, 10.5), (16.5, 15.5)]);
                    line(&[(14.25, 3.), (9.75, 18.)]);
                    line(&[(2.75, 21.25), (21.25, 21.25)]);
                }
                _ => self.format(kind),
            },
            _ => self.icon(icon),
        }
    }

    fn refined(mut self, icon: Icon) {
        let small = self.size <= 17.;
        match icon {
            Icon::Direct => {
                // Leave a broad coloured edge on the back balloon at sidebar sizes.
                let edge = if small { 13.5 } else { 14.5 };
                self.fill(&rect(9., 8.5, 21., 17.5), self.accent_fill);
                self.fill(&[(16., 17.), (21., 17.), (21., 21.)], self.accent_fill);
                self.line(&[
                    (edge, 8.5),
                    (21., 8.5),
                    (21., 20.5),
                    (16., 17.5),
                    (9., 17.5),
                    (9., 13.),
                ]);
                self.fill(&rect(3., 3.5, edge, 13.), self.bg);
                self.draw(&[(3., 3.5), (edge, 3.5), (edge, 13.), (7., 13.), (3., 16.)]);
            }
            Icon::Unread => {
                self.line(&[(2.75, 11.), (6.5, 4.), (17.5, 4.), (21.25, 11.)]);
                self.fill(&rect(2.75, 11., 21.25, 20.), self.accent_fill);
                self.fill(&[(7., 11.), (9., 15.), (15., 15.), (17., 11.)], self.bg);
                self.draw(&[
                    (2.75, 11.),
                    (7., 11.),
                    (9., 15.),
                    (15., 15.),
                    (17., 11.),
                    (21.25, 11.),
                    (21.25, 20.),
                    (2.75, 20.),
                ]);
            }
            Icon::Compose => {
                self.line(&[(10., 4.), (3., 4.), (3., 21.), (20., 21.), (20., 14.)]);
                self.outline(&[
                    (8., 16.),
                    (9., 10.75),
                    (17.5, 2.25),
                    (21.75, 6.5),
                    (13.25, 15.),
                ]);
            }
            Icon::Send => {
                // A horizontal fold stays crisp at 19 pt. Taper it before the nose
                // so the three strokes do not pile up at one point.
                let tip = (21.25, 12.);
                let fold = (6., 12.);
                self.fill(&[fold, tip, (3., 20.5)], self.accent_fill);
                self.draw(&[tip, (3., 3.5), fold, (3., 20.5)]);
                self.fill(&[(5.5, 10.75), (18., 12.), (5.5, 13.25)], self.ink);
            }
            Icon::Activity => {
                self.line(&[
                    (1.8, 12.),
                    (6.3, 12.),
                    (9.3, 4.5),
                    (14., 19.5),
                    (17., 12.),
                    (22.2, 12.),
                ]);
            }
            Icon::Bookmark => {
                let notch = 15.;
                self.fill(&rect(4.75, 3.5, 19.25, 20.5), self.accent_fill);
                self.fill(&[(4.75, 20.5), (12., notch), (19.25, 20.5)], self.bg);
                self.draw(&[
                    (4.75, 3.5),
                    (19.25, 3.5),
                    (19.25, 20.5),
                    (12., notch),
                    (4.75, 20.5),
                ]);
            }
            Icon::Join => {
                self.outline(&rect(14.75, 3., 21.5, 21.));
                let tip = if small { 10. } else { 11. };
                self.line(&[(2., 12.), (tip, 12.)]);
                self.line(&[(tip - 4.5, 7.), (tip, 12.), (tip - 4.5, 17.)]);
            }
            Icon::Search => {
                self.line(&[(15., 15.), (21.5, 21.5)]);
                self.accent_fill = self.bg.lerp_to_gamma(self.accent_fill, 0.45);
                self.round((10., 10.), 7.2);
            }
            Icon::Formatting(FormatIcon::Heading) => {
                for x in [5., 18.] {
                    self.line(&[(x, 3.5), (x, 20.5)]);
                }
                self.line(&[(5., 12.), (18., 12.)]);
            }
            Icon::Formatting(FormatIcon::Quote) => {
                self.accent_fill = self.ink;
                self.previous(icon);
            }
            Icon::Formatting(FormatIcon::CodeBlock) => {
                self.draw(&rect(2.25, 4., 21.75, 20.));
                self.line(&[(10., 8.), (6., 12.), (10., 16.)]);
                self.line(&[(14., 8.), (18., 12.), (14., 16.)]);
            }
            Icon::Attach | Icon::Formatting(FormatIcon::Bulleted) => self.previous(icon),
            _ => self.icon(icon),
        }
    }
}
