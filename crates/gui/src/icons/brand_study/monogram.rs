//! Studies 18 and 19. Start each page with the unmodified C from study 17.
use super::*;
use crate::icons::brand::Fold;
use crate::icons::inspector::{assert_fits, render_at};
use image::imageops::{FilterType, replace, resize};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Design {
    Corner { dotted: bool },
    Cutout { dotted: bool },
    Float(Leg),
    Folded(Fold),
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Leg {
    Joined,
    Dotted,
    Facet,
    Apex,
    Upright,
}

struct Page {
    stem: &'static str,
    description: &'static str,
    keys: &'static [&'static str; 4],
    lines: [&'static str; 4],
    designs: [Design; 3],
}

impl Page {
    fn marks(&self) -> [Mark; 4] {
        let [b, c, d] = self.designs.map(Mark::Refined);
        [Mark::Monogram, b, c, d]
    }
}

const BUBBLES: [&str; 4] = ["Original C", "Corner", "Float", "Cutout"];
const FOLDED: Page = Page {
    stem: "airc-folded",
    description: "Can the fold suggest an i and the crossbar read as speech?",
    keys: &["Original C", "Sketch", "More space", "Longer tail"],
    lines: [
        "Study 17, version C",
        "A level cut below the fold",
        "A wider gap beside the tail",
        "A higher base for the bubble",
    ],
    designs: [
        Design::Folded(Fold::SKETCH),
        Design::Folded(Fold::WIDER_GAP),
        Design::Folded(Fold::LONGER_TAIL),
    ],
};

const PAGES: [Page; 3] = [
    Page {
        stem: "airc-monogram",
        description: "Bubble    /    Make the crossbar read as speech",
        keys: &BUBBLES,
        lines: [
            "Study 17, version C",
            "Square body and vertical tail",
            "A bubble between the strokes",
            "Speech in negative space",
        ],
        designs: [
            Design::Corner { dotted: false },
            Design::Float(Leg::Joined),
            Design::Cutout { dotted: false },
        ],
    },
    Page {
        stem: "airc-monogram-ai",
        description: "Ai    /    Separate the right stroke to suggest a lowercase i",
        keys: &BUBBLES,
        lines: [
            "Study 17, version C",
            "Sloping i and square bubble",
            "Detached i and floating bubble",
            "Dot over a wider stem",
        ],
        designs: [
            Design::Corner { dotted: true },
            Design::Float(Leg::Dotted),
            Design::Cutout { dotted: true },
        ],
    },
    Page {
        stem: "airc-monogram-stem",
        description: "Letterforms    /    Three ways to draw the i with the floating bubble",
        keys: &["Original C", "Facet", "Apex", "Upright"],
        lines: [
            "Study 17, version C",
            "A break in the folded stroke",
            "One dot above both strokes",
            "A straight stem and a round dot",
        ],
        designs: [
            Design::Float(Leg::Facet),
            Design::Float(Leg::Apex),
            Design::Float(Leg::Upright),
        ],
    },
];

impl Design {
    pub(super) fn draw(self, p: &Painter, pal: Palette, at: Pos2, size: f32) {
        let scale = size / 32.;
        let point = |(x, y)| at + vec2(x - 16., y - 16.) * scale;
        let fill = |points: &[(f32, f32)], color| {
            p.add(Shape::convex_polygon(
                points.iter().copied().map(point).collect(),
                color,
                Stroke::NONE,
            ));
        };
        let light = pal.accent;
        let dark = pal.surface().lerp_to_gamma(light, 0.18);
        let small = size < 22.;
        let dot = |x, y| {
            let (x, y, radius) = if small { (21., 4.5, 3.) } else { (x, y, 3.1) };
            p.circle_filled(point((x, y)), scale * radius, dark);
        };
        let rect = |x, y, right, bottom, radius: f32, color| {
            p.rect_filled(
                Rect::from_min_max(point((x, y)), point((right, bottom))),
                radius * scale,
                color,
            );
        };
        // Below 22 pt, keep the aperture and the dot clear on a 1× display.
        let left = |outer, inner, foot| {
            fill(&[(outer, 3.), (inner, 3.), (foot, 28.), (1.5, 28.)], light);
        };
        match self {
            Self::Folded(fold) => fold.paint(p, at, size, light, pal.surface()),
            Self::Corner { dotted } => {
                // A vertical left wall and a level base, with the stem visible on both sides.
                if dotted {
                    fill(&[(19., 11.), (25., 11.), (31., 28.), (25., 28.)], dark);
                    dot(20., 5.25);
                    left(10., if small { 15. } else { 15.5 }, 7.5);
                } else {
                    fill(&[(12., 3.), (18., 3.), (30., 28.), (24., 28.)], dark);
                    left(12., 18., 7.5);
                }
                let x = if dotted { 14. } else { 16. };
                rect(x, 15., 28., 22., 0., light);
                fill(&[(x, 20.), (x + 7., 21.), (x, 28.)], light);
            }
            Self::Float(leg) => {
                match leg {
                    Leg::Dotted => {
                        fill(&[(20., 11.), (25.25, 11.), (31., 28.), (25.5, 28.)], dark);
                        dot(20.75, 5.25);
                        left(10.5, if small { 15.5 } else { 16. }, 6.75);
                    }
                    Leg::Joined => {
                        fill(&[(13., 3.), (19., 3.), (31., 28.), (25.5, 28.)], dark);
                        left(13., 19., 6.5);
                    }
                    Leg::Facet => {
                        // Use the folded tip itself as the dot.
                        fill(&[(13., 3.), (19., 3.), (21.4, 8.), (15.4, 8.)], dark);
                        fill(&[(17.3, 12.), (23.3, 12.), (31., 28.), (25.5, 28.)], dark);
                        left(13., 19., 6.5);
                    }
                    Leg::Apex => {
                        // A round apex floats above both diagonal strokes.
                        fill(&[(11., 11.), (16.5, 11.), (6.75, 28.), (1., 28.)], light);
                        fill(&[(17.75, 11.), (23., 11.), (31., 28.), (25.5, 28.)], dark);
                        p.circle_filled(point((17., 5.)), 3.5 * scale, dark);
                    }
                    Leg::Upright => {
                        left(12.75, 18.75, 7.);
                        rect(23.5, 11., 29.5, 28., 0., dark);
                        p.circle_filled(point((26., 5.)), 3.25 * scale, dark);
                    }
                }
                // Give the floating bubble a clear perimeter and a distinct step at the tail.
                let (x, top, bottom) = if small {
                    (10., 16., 23.)
                } else {
                    (10.5, 16.5, 23.)
                };
                rect(x - 1.25, top - 1.25, 33.25 - x, bottom + 1.25, 3., RAIL);
                rect(x, top, 32. - x, bottom, 1.75, light);
                fill(&[(12., 21.), (18.5, 22.), (12., 28.)], light);
            }
            Self::Cutout { dotted } => {
                // The right leg widens into the crossbar around a speech-shaped aperture.
                if dotted {
                    fill(&[(19., 11.), (24., 11.), (31., 28.), (24., 28.)], dark);
                    dot(20., 5.25);
                } else {
                    fill(&[(12., 3.), (18., 3.), (31., 28.), (24., 28.)], dark);
                }
                fill(&[(10., 12.), (22., 12.), (28., 25.5), (6., 25.5)], dark);
                if dotted {
                    left(10., 15.5, 7.5);
                } else {
                    left(12., 18., 7.5);
                }
                rect(10., 14., 22., 20., 1., RAIL);
                fill(&[(12., 18.), (18., 19.), (12., 23.75)], RAIL);
            }
        }
    }
}

#[test]
#[ignore = "writes the monogram comparison"]
fn monogram() {
    for page in PAGES {
        page.write(
            18,
            "Monogram",
            "Start at 16 pt. Look for the tail, then check the letterforms at rail size. A repeats the original on every page.",
        );
    }
}

#[test]
#[ignore = "writes the folded Ai comparison"]
fn folded_ai() {
    FOLDED.write(
        19,
        "Folded Ai",
        "Compare B with C and D at 16 pt. Look for a clear cut under the fold and a distinct tail beside the left stroke.",
    );
}

impl Page {
    fn write(&self, number: u8, title: &'static str, note: &'static str) {
        let marks = self.marks();
        let stem = self.stem;
        let study = Study {
            number,
            title,
            description: self.description,
            keys: self.keys,
            note,
        };
        let dock = dock(marks);
        let draw = |pal, name: &str, file: &str| {
            study.write(
                file,
                pal,
                name,
                &overview(pal, marks, self.keys, self.lines),
                &[
                    (
                        "Small sizes",
                        "16 pt at 1× and 2×    /    Each sample enlarged 8× without smoothing",
                        &pixels(pal, marks),
                    ),
                    (
                        "In the rail",
                        "34 pt mark    /    21 pt navigation icons    /    Later selected",
                        &rails(pal, marks),
                    ),
                    (
                        "Dock concepts",
                        "Fixed lavender    /    112, 48 and 24 pt",
                        &dock,
                    ),
                ],
            );
        };
        study.both(stem, draw);
        draw(Palette::MINT, "MINT", &format!("{stem}-mint.png"));
    }
}

/// Capture the small mark on each pixel grid before magnification.
fn sample(mark: Mark, pal: Palette, density: f32) -> RgbaImage {
    render_at(vec2(16., 16.), density, None, |ui| {
        ui.painter()
            .rect_filled(Rect::from_min_size(Pos2::ZERO, vec2(16., 16.)), 0., RAIL);
        mark.draw(ui.painter(), pal, pos2(8., 8.), 16.);
    })
}

fn pixels(pal: Palette, marks: [Mark; 4]) -> RgbaImage {
    let mut sheet = panel(174., |ui| {
        for i in 0..4 {
            for (offset, text) in [(-64., "1×"), (64., "2×")] {
                label(
                    ui.painter(),
                    pos2(center(i) + offset, 150.),
                    Align2::CENTER_CENTER,
                    text,
                    12.,
                    MUTED,
                );
            }
        }
    });
    for (i, mark) in marks.into_iter().enumerate() {
        for (offset, density) in [(-64., 1.), (64., 2.)] {
            let enlarged = resize(&sample(mark, pal, density), 256, 256, FilterType::Nearest);
            replace(
                &mut sheet,
                &enlarged,
                ((center(i) + offset - 64.) * 2.) as i64,
                8,
            );
        }
    }
    sheet
}

#[test]
fn refinements_fit_at_rail_and_dock_sizes() {
    for page in PAGES.into_iter().chain([FOLDED]) {
        for (i, mark) in page.marks().into_iter().enumerate() {
            for size in [16., 24., 34., 96., 24. * 0.64, 48. * 0.64, 112. * 0.64] {
                assert_fits(page.keys[i], size, |p, at| {
                    mark.draw(p, Palette::default(), at, size)
                });
            }
        }
    }
}

#[test]
fn folded_marks_keep_the_cut_and_tail_at_16_pt() {
    for density in [1., 2.] {
        for (i, mark) in FOLDED.marks().into_iter().enumerate().skip(1) {
            let image = sample(mark, Palette::default(), density);
            let px = |unit: f32| (unit * density / 2.) as u32;
            let blue = |x, y| image.get_pixel(px(x), px(y))[2];
            let name = FOLDED.keys[i];
            let ink = blue(20., 11.).min(blue(20., 17.));
            assert!(
                ink.saturating_sub(blue(20., 14.)) > 100,
                "{name} cut at {density}×"
            );
            let tail = if i == 2 { 15. } else { 13. };
            let gap = blue(11., 24.).max(blue(18., 24.));
            assert!(
                blue(tail, 24.).saturating_sub(gap) > 100,
                "{name} tail at {density}×"
            );
            for row in image.rows().skip(px(28.) as usize) {
                assert!(
                    row.into_iter().all(|p| p[2] == RAIL.b()),
                    "{name} baseline at {density}×"
                );
            }
        }
    }
}

#[test]
fn small_dots_and_tails_stay_separate() {
    // Compare coverage in the blue channel of the lavender mark at 16 pt.
    for density in [1., 2.] {
        for (i, mark) in PAGES[1].marks().into_iter().enumerate().skip(1) {
            let image = sample(mark, Palette::default(), density);
            let px = |unit: f32| (unit * density / 2.) as u32;
            let blue = |x, y| image.get_pixel(px(x), px(y))[2];
            let gap = blue(21., 9.);
            let ink = blue(21., 5.).min(blue(21., 13.));
            assert!(
                ink.saturating_sub(gap) > 60,
                "{} at {density}× has no clear gap under the dot",
                BUBBLES[i]
            );
            // The two positive tails reach below the body, with open space beside them.
            if i < 3 {
                let x = if i == 1 { 15. } else { 13. };
                assert!(blue(x, 25.).saturating_sub(blue(x + 4., 25.)) > 100);
            }
        }
    }
}
