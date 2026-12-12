//! Studies 17–19. Compare the rail mark and the app icon against the original artwork.
use egui::{Align2, FontId, Painter, Pos2, Rect, Shape, Stroke, Ui, pos2, vec2};
use image::RgbaImage;

use super::{Icon, inspector::render, study::rail_items};
use crate::theme::{self, BACKGROUND, BORDER, MUTED, Palette, RAIL, SIDEBAR, SURFACE, TEXT};
use crate::visual_study::{Study, label};

mod monogram;

const WIDTH: f32 = 1080.;
const KEYS: [&str; 4] = ["Original", "Mesh", "Monogram", "Duet"];
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Original,
    Mesh,
    Monogram,
    Duet,
    Refined(monogram::Design),
}
const MARKS: [Mark; 4] = [Mark::Original, Mark::Mesh, Mark::Monogram, Mark::Duet];

fn center(column: usize) -> f32 {
    144. + column as f32 * 264.
}

impl Mark {
    fn rail(self, ui: &Ui, pal: Palette, at: Pos2, size: f32) {
        if self == Self::Original {
            // Keep study 17 independent of changes to the shipping mark.
            let id = egui::Id::unique(("original-brand", pal.source));
            let texture = ui
                .data(|data| data.get_temp::<egui::TextureHandle>(id))
                .unwrap_or_else(|| {
                    let mut image = crate::imaging::bundled_png(include_bytes!(
                        "../../assets/icon/study/original-bubble.png"
                    ))
                    .unwrap();
                    if pal != Palette::MINT {
                        for pixel in image.pixels_mut() {
                            *pixel = theme::retint(*pixel, pal.source);
                        }
                    }
                    let texture = ui.ctx().load_texture(
                        "original brand",
                        image,
                        egui::TextureOptions::LINEAR,
                    );
                    ui.data_mut(|data| data.insert_temp(id, texture.clone()));
                    texture
                });
            let badge = Rect::from_center_size(at, vec2(size, size));
            egui::Image::new((texture.id(), badge.size())).paint_at(ui, badge);
        } else {
            self.draw(ui.painter(), pal, at, size);
        }
    }

    // The same 32-unit artwork is used on the rail and on the Dock plate.
    fn draw(self, p: &Painter, pal: Palette, at: Pos2, size: f32) {
        let scale = size / 32.;
        let point = |(x, y): (f32, f32)| at + vec2(x - 16., y - 16.) * scale;
        let path = |points: &[(f32, f32)]| points.iter().copied().map(point).collect::<Vec<_>>();
        let fill = |points: &[_], color| {
            p.add(Shape::convex_polygon(path(points), color, Stroke::NONE));
        };
        let light = pal.accent;
        let dark = pal.surface().lerp_to_gamma(light, 0.18);
        match self {
            Self::Original => unreachable!("use the bundled artwork"),
            Self::Refined(design) => design.draw(p, pal, at, size),
            Self::Mesh => {
                // The three peers stay connected inside one angular speech outline.
                let body = [
                    (3., 4.),
                    (24.5, 4.),
                    (29., 8.5),
                    (29., 23.),
                    (11., 23.),
                    (3., 29.),
                ];
                // Overlap the tail and the body to avoid a hairline between antialiased edges.
                fill(
                    &[body[0], body[1], body[2], body[3], (3., 23.)],
                    pal.selected,
                );
                fill(&[(3., 18.), body[4], body[5]], pal.selected);
                p.add(Shape::closed_line(
                    path(&body),
                    Stroke::new(2.4 * scale, light),
                ));
                let nodes = [(10., 17.5), (16., 9.5), (22., 17.5)];
                p.add(Shape::closed_line(
                    path(&nodes),
                    Stroke::new(1.7 * scale, dark),
                ));
                for node in nodes {
                    p.circle_filled(point(node), 2.3 * scale, light);
                }
            }
            Self::Monogram => {
                // Split the A into a folded pair of strokes and a speech-tail crossbar.
                fill(&[(13., 3.), (19., 3.), (30., 28.), (23.5, 28.)], dark);
                fill(&[(13., 3.), (19., 3.), (8.5, 28.), (2., 28.)], light);
                fill(
                    &[(15.5, 16.5), (23., 16.5), (25.25, 21.5), (13.4, 21.5)],
                    light,
                );
                fill(&[(14.5, 18.88), (19., 21.), (11., 27.2)], light);
            }
            Self::Duet => {
                // Leave a clear channel between the speakers at the smallest sizes.
                fill(&[(24., 10.), (30., 10.), (30., 29.), (24., 24.)], dark);
                fill(&[(10., 19.), (28., 19.), (28., 24.), (10., 24.)], dark);
                fill(&[(2., 3.), (21., 3.), (21., 16.), (2., 16.)], light);
                fill(&[(2., 13.), (12., 14.), (2., 22.)], light);
            }
        }
    }
}

fn panel(height: f32, draw: impl Fn(&Ui)) -> RgbaImage {
    let size = vec2(WIDTH, height);
    render(size, None, |ui| {
        ui.painter()
            .rect_filled(Rect::from_min_size(Pos2::ZERO, size), 0., BACKGROUND);
        draw(ui);
    })
}

fn overview(pal: Palette, marks: [Mark; 4], keys: &[&str], descriptions: [&str; 4]) -> RgbaImage {
    panel(302., |ui| {
        let p = ui.painter();
        for (i, mark) in marks.into_iter().enumerate() {
            let x = center(i);
            let center = |y| pos2(x, y);
            let card = Rect::from_center_size(center(150.), vec2(251., 292.));
            p.rect_filled(card, 8., RAIL);
            let tag = pos2(x - 99., 29.);
            let color = if i == 0 { TEXT } else { pal.accent };
            p.rect_filled(
                Rect::from_center_size(tag, vec2(23., 23.)),
                5.,
                if i == 0 { SURFACE } else { pal.selected },
            );
            label(
                p,
                tag,
                Align2::CENTER_CENTER,
                ["A", "B", "C", "D"][i],
                13.,
                color,
            );
            label(
                p,
                tag + vec2(22., 0.),
                Align2::LEFT_CENTER,
                keys[i],
                16.,
                TEXT,
            );
            mark.rail(ui, pal, center(107.), 96.);
            let line = descriptions[i];
            label(p, center(176.), Align2::CENTER_CENTER, line, 13., MUTED);
            p.line_segment(
                [pos2(x - 106., 199.), pos2(x + 106., 199.)],
                Stroke::new(0.5, BORDER),
            );
            for (offset, size, caption) in [
                (-74., 34., "Rail · 34 pt"),
                (0., 24., "24 pt"),
                (74., 16., "16 pt"),
            ] {
                mark.rail(ui, pal, pos2(x + offset, 235.), size);
                label(
                    p,
                    pos2(x + offset, 273.),
                    Align2::CENTER_CENTER,
                    caption,
                    12.,
                    MUTED,
                );
            }
        }
    })
}

fn rails(pal: Palette, marks: [Mark; 4]) -> RgbaImage {
    panel(600., |ui| {
        let p = ui.painter();
        for (i, mark) in marks.into_iter().enumerate() {
            let x = center(i) - 125.5;
            let split = x + crate::panels::RAIL_WIDTH;
            p.rect_filled(
                Rect::from_min_size(pos2(x, 4.), vec2(crate::panels::RAIL_WIDTH, 586.)),
                0.,
                RAIL,
            );
            p.rect_filled(
                Rect::from_min_size(pos2(split, 4.), vec2(186., 586.)),
                0.,
                SIDEBAR,
            );
            p.line_segment(
                [pos2(split, 4.), pos2(split, 590.)],
                Stroke::new(1., BORDER),
            );
            let center = |y| pos2(x + 32.5, y);
            mark.rail(ui, pal, center(30.), 34.);
            rail_items(p, pal, center(83.), Icon::Bookmark, |icon, at, tones| {
                icon.paint_duotone(p, at, 21., tones);
            });
            // Keep the neighbouring list identical to judge the weight of the mark.
            let left = |dx, y, text: &str, size, color| {
                label(
                    p,
                    pos2(split + dx, y),
                    Align2::LEFT_CENTER,
                    text,
                    size,
                    color,
                );
            };
            let bold = |dx, y, text: &str, size| {
                p.text(
                    pos2(split + dx, y),
                    Align2::LEFT_CENTER,
                    text,
                    FontId::new(size, theme::bold_family()),
                    TEXT,
                );
            };
            bold(11., 29., "Later", 18.);
            for (row, (channel, person, first, second)) in [
                (
                    "#design",
                    "Ada",
                    "Can we try the smaller",
                    "mark on the rail?",
                ),
                ("#desktop", "Sam", "The new build is ready", "for review."),
                ("#release", "Alex", "I’ll send the notes", "in the morning."),
            ]
            .into_iter()
            .enumerate()
            {
                let y = 75. + row as f32 * 94.;
                left(18., y, channel, 12., MUTED);
                bold(18., y + 19., person, 14.);
                left(18., y + 38., first, 13., TEXT.gamma_multiply(0.8));
                left(18., y + 54., second, 13., TEXT.gamma_multiply(0.8));
            }
        }
    })
}

fn dock(marks: [Mark; 4]) -> RgbaImage {
    let current =
        crate::imaging::bundled_png(include_bytes!("../../assets/icon/study/original-512.png"))
            .unwrap();
    panel(146., |ui| {
        let image = ui
            .ctx()
            .load_texture("Dock", current.clone(), egui::TextureOptions::LINEAR);
        let p = ui.painter();
        for (i, mark) in marks.into_iter().enumerate() {
            let x = center(i);
            p.rect_filled(
                Rect::from_center_size(pos2(x, 70.), vec2(251., 134.)),
                8.,
                BORDER,
            );
            for (offset, size) in [(-52., 112.), (33., 48.), (85., 24.)] {
                let at = pos2(x + offset, 70.);
                if mark == Mark::Original {
                    egui::Image::new((image.id(), vec2(size, size)))
                        .paint_at(ui, Rect::from_center_size(at, vec2(size, size)));
                } else {
                    let side = size * 0.805;
                    let plate = Rect::from_center_size(at, vec2(side, side));
                    p.rect_filled(plate, side * 0.225, RAIL);
                    mark.draw(p, Palette::default(), at, size * 0.64);
                }
            }
        }
    })
}

#[test]
#[ignore = "writes the brand mark comparison"]
fn brand_mark() {
    let study = Study {
        number: 17,
        title: "Brand mark",
        description: "96 pt detail and the mark at smaller sizes",
        keys: &KEYS,
        note: "Compare at app size. Look for a distinct silhouette beside Home and DMs, and a clear selection on Later.",
    };
    let descriptions = [
        "Gradient and three peers",
        "Three peers in one outline",
        "An A with a speech tail",
        "Two voices in turn",
    ];
    let dock = dock(MARKS);
    let draw = |pal, name: &str, file: &str| {
        study.write(
            file,
            pal,
            name,
            &overview(pal, MARKS, &KEYS, descriptions),
            &[
                (
                    "In the rail",
                    "34 pt mark    /    21 pt navigation icons    /    Later selected",
                    &rails(pal, MARKS),
                ),
                (
                    "Dock concepts",
                    "Lavender    /    112, 48 and 24 pt    /    A uses the original mint icon",
                    &dock,
                ),
            ],
        );
    };
    study.both("airc-brand", draw);
    draw(Palette::MINT, "MINT", "airc-brand-mint.png");
}

#[test]
fn proposed_marks_fit_at_every_sample_size() {
    for (i, mark) in MARKS.into_iter().enumerate().skip(1) {
        for size in [16., 24., 34., 96., 24. * 0.64, 48. * 0.64, 112. * 0.64] {
            super::inspector::assert_fits(KEYS[i], size, |p, at| {
                mark.draw(p, Palette::default(), at, size);
            });
        }
    }
}
