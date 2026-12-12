//! Outlined duotone proposal, drawn independently of shipping glyphs.
use super::study::grid;
use super::{Duotone, Icon, arc, inspector::render, settings::Glyph};
use crate::theme::{BACKGROUND, MUTED, Palette, RAIL, SIDEBAR, SURFACE, TEXT, TOOLBAR};
use crate::visual_study::{Study, WIDTH, label};
use egui::{Align2, Color32 as C, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};
use image::RgbaImage;

type P = (f32, f32);
const ROWS: [(Icon, &str); 12] = [
    (Icon::Home, "Home"),
    (Icon::Direct, "Direct"),
    (Icon::Unread, "Unread"),
    (Icon::Bell, "Bell"),
    (Icon::Bookmark, "Bookmark"),
    (Icon::Compose, "Compose"),
    (Icon::Lock, "Lock"),
    (Icon::Gear, "Gear"),
    (Icon::Calendar, "Calendar"),
    (Icon::Folder, "Folder"),
    (Icon::Trash, "Trash"),
    (Icon::Forward, "Forward"),
];

fn proposed(p: &Painter, icon: Icon, c: Pos2, size: f32, ink: C, accent_fill: C, bg: C) {
    let scale = size / 24.;
    let at = |(x, y): P| c + vec2(x - 12., y - 12.) * scale;
    let coords = |ps: &[P]| ps.iter().copied().map(at).collect::<Vec<_>>();
    let stroke = Stroke::new((2.12 * scale).max(1.10), ink);
    let fill = |ps: &[P], col: C| {
        p.add(Shape::convex_polygon(coords(ps), col, Stroke::NONE));
    };
    let draw = |ps: &[P]| {
        p.add(Shape::closed_line(coords(ps), stroke));
    };
    let line = |ps: &[P]| {
        p.add(Shape::line(coords(ps), stroke));
    };
    let outline = |ps: &[P]| {
        fill(ps, accent_fill);
        draw(ps);
    };
    let rect = |l, t, r, b| [(l, t), (r, t), (r, b), (l, b)];
    let disk = |center: P, r: f32, col: C| {
        let mut pts = arc(center, r, 0., 360.);
        pts.pop();
        fill(&pts, col);
    };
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
        Icon::Bell => {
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
        }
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
        Icon::Lock => {
            let mut arch = vec![(7.2, 10.)];
            arch.extend(arc((12., 7.65), 4.8, 180., 360.));
            arch.push((16.8, 10.));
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
        Icon::Forward => {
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
        _ => unreachable!(),
    }
}

fn plate(p: &Painter, x: f32, y: f32, w: f32, h: f32, r: f32, col: C) {
    p.rect_filled(Rect::from_min_size(pos2(x, y), vec2(w, h)), r, col);
}
fn context(p: &Painter, pal: Palette, b: bool, y: f32) {
    let ink = if b { pal.accent } else { MUTED };
    let tag = if b { "B" } else { "A" };
    plate(
        p,
        34.,
        y - 11.,
        22.,
        22.,
        5.,
        if b { pal.selected } else { SURFACE },
    );
    label(p, pos2(45., y), Align2::CENTER_CENTER, tag, 12., ink);
    let show = |icon: Icon, x: f32, size: f32, col: C, bg: C| {
        let c = pos2(x, y);
        if b {
            proposed(p, icon, c, size, col, pal.surface(), bg);
        } else {
            icon.paint(p, c, size, col);
        }
    };
    show(Icon::Bookmark, 88., 13., pal.accent, BACKGROUND);
    label(
        p,
        pos2(101., y),
        Align2::LEFT_CENTER,
        "Saved for later",
        12.,
        pal.accent,
    );
    plate(p, 210., y - 16., 133., 32., 6., SIDEBAR);
    show(Icon::Lock, 226., 15., MUTED, SIDEBAR);
    label(p, pos2(241., y), Align2::LEFT_CENTER, "archive", 14., MUTED);
    plate(p, 355., y - 16., 173., 32., 6., TOOLBAR);
    show(Icon::Gear, 373., 16., MUTED, TOOLBAR);
    label(
        p,
        pos2(389., y),
        Align2::LEFT_CENTER,
        "Channel settings…",
        14.,
        TEXT,
    );
    plate(p, 540., y - 16., 169., 32., 6., TOOLBAR);
    for (n, i) in [Icon::Folder, Icon::Calendar, Icon::Forward, Icon::Trash]
        .into_iter()
        .enumerate()
    {
        show(i, 569. + 37. * n as f32, 17., TEXT, TOOLBAR);
    }
    plate(p, 721., y - 19., 245., 38., 8., RAIL);
    for (n, icon) in [
        Icon::Home,
        Icon::Direct,
        Icon::Unread,
        Icon::Bell,
        Icon::Bookmark,
        Icon::Compose,
    ]
    .into_iter()
    .enumerate()
    {
        let x = 746. + n as f32 * 39.;
        let (fg, bg) = match n {
            0 => (TEXT, pal.selected),
            1 => (TEXT, SURFACE),
            _ => (MUTED, RAIL),
        };
        if n < 2 {
            plate(p, x - 16.5, y - 15., 33., 30., 8., bg);
        }
        if b {
            proposed(
                p,
                icon,
                pos2(x, y),
                21.,
                fg,
                if n == 0 {
                    pal.surface().lerp_to_gamma(pal.accent, 0.30)
                } else {
                    pal.surface()
                },
                bg,
            );
        } else {
            icon.paint_duotone(p, pos2(x, y), 21., Duotone::of(pal, fg, bg));
        }
    }
}
fn examples(pal: Palette) -> RgbaImage {
    render(vec2(WIDTH, 132.), None, |ui| {
        let p = ui.painter();
        plate(p, 0., 0., WIDTH, 132., 0., BACKGROUND);
        for (x, s) in [
            (79., "Inline   13 pt"),
            (211., "Sidebar   15 pt"),
            (356., "Menu   16 pt"),
            (541., "Toolbar   17 pt"),
            (723., "Rail   21 pt"),
        ] {
            label(p, pos2(x, 14.), Align2::LEFT_CENTER, s, 12., MUTED);
        }
        context(p, pal, false, 49.);
        context(p, pal, true, 96.);
    })
}
fn settings(pal: Palette) -> RgbaImage {
    render(vec2(WIDTH, 154.), None, |ui| {
        let p = ui.painter();
        plate(p, 0., 0., WIDTH, 154., 0., BACKGROUND);
        plate(p, 24., 8., 952., 136., 8., SIDEBAR);
        let opt = [
            (Glyph::Messages, Icon::Direct, "Messages"),
            (Glyph::Notifications, Icon::Bell, "Notifications"),
            (Glyph::Privacy, Icon::Lock, "Privacy"),
            (Glyph::Policy, Icon::Gear, "Policy"),
        ];
        for (k, (g, i, title)) in opt.into_iter().enumerate() {
            let x = 106. + 222. * k as f32;
            label(p, pos2(x, 29.), Align2::LEFT_CENTER, title, 13., MUTED);
            for j in 0..2 {
                let y = 68. + j as f32 * 48.;
                if k == 0 {
                    label(
                        p,
                        pos2(49., y),
                        Align2::CENTER_CENTER,
                        if j == 0 { "A" } else { "B" },
                        14.,
                        if j == 0 { MUTED } else { pal.accent },
                    );
                }
                for (l, (ink, bg)) in [
                    (MUTED, SIDEBAR),
                    (TEXT, crate::theme::HOVER),
                    (TEXT, pal.selected),
                ]
                .into_iter()
                .enumerate()
                {
                    let q = pos2(x + 16. + l as f32 * 57., y);
                    plate(p, q.x - 17., y - 15., 34., 30., 6., bg);
                    if j == 0 {
                        g.paint(p, q, 17., Duotone::of(pal, ink, bg));
                    } else {
                        proposed(
                            p,
                            i,
                            q,
                            17.,
                            ink,
                            if l == 2 {
                                pal.surface().lerp_to_gamma(pal.accent, 0.3)
                            } else {
                                pal.surface()
                            },
                            bg,
                        );
                    }
                }
            }
        }
    })
}
#[test]
#[ignore = "writes a board for visual study"]
fn outlined_comparison() {
    let study = Study {
        number: 1,
        title: "Outlined duotone",
        description: "24-unit grid    /    Angular corners, flat ends and selective fills",
        keys: &["Current", "Proposed"],
        note: "Both families are sampled at every size. The lower rows show the colours used in each part of AiRC.",
    };
    let rows = ROWS.map(|(icon, title)| {
        let rail = icon.duotone_body().is_some();
        (
            (icon, rail),
            title,
            if rail { "Rail duotone" } else { "Outline" },
            if rail { RAIL } else { SIDEBAR },
        )
    });
    study.both("airc-icons", |pal, name, file| {
        let main = grid(
            &study,
            pal,
            ("Glyph", "Current family"),
            &rows,
            |p, (icon, rail), k, c, size| {
                let (ink, bg) = if rail { (MUTED, RAIL) } else { (TEXT, SIDEBAR) };
                if k == 1 {
                    proposed(p, icon, c, size, ink, pal.surface(), bg);
                } else if rail {
                    icon.paint_duotone(p, c, size, Duotone::of(pal, ink, bg));
                } else {
                    icon.paint(p, c, size, ink);
                }
            },
        );
        study.write(
            file,
            pal,
            name,
            &main,
            &[
                (
                    "In context",
                    "Rail   /   Home selected, Direct hovered, others idle",
                    &examples(pal),
                ),
                (
                    "Settings   /   17 pt",
                    "Each group   /   idle, hovered, selected",
                    &settings(pal),
                ),
            ],
        );
    });
}

#[test]
fn proposed_glyphs_fit_at_every_size() {
    for (icon, name) in ROWS {
        for (_, size, _) in super::study::COLUMNS {
            super::inspector::assert_fits(name, size, |p, c| {
                proposed(p, icon, c, size, TEXT, Palette::MINT.surface(), RAIL);
            });
        }
    }
}
