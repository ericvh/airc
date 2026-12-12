//! Shared framing for AiRC visual studies. Preserve the native pixel grid of
//! each panel, including captures whose windows are wider than the title.

use std::path::PathBuf;

use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, pos2, vec2};
use image::{Rgba, RgbaImage, imageops::replace};

use crate::icons::{
    Duotone, Icon,
    inspector::{PIXELS_PER_POINT, render},
};
use crate::theme::{BACKGROUND, MUTED, Palette, SURFACE, TEXT};

/// Minimum sheet width in application points.
pub(crate) const WIDTH: f32 = 1000.;
const HEADER: f32 = 138.;
const FOOTER: f32 = 56.;
const SECTION: f32 = 54.;

/// Text shared by the variants of one study. The first key is the baseline.
pub(crate) struct Study {
    /// Stable position in the review gallery.
    pub number: u8,
    /// Topic under comparison.
    pub title: &'static str,
    /// What varies across the sheet.
    pub description: &'static str,
    /// Column labels, in order from A. Empty for a reference capture.
    pub keys: &'static [&'static str],
    /// Reading instructions or limits on the comparison.
    pub note: &'static str,
}

/// Draw a proportional label using the application font.
pub(crate) fn label(p: &Painter, at: Pos2, align: Align2, text: &str, size: f32, color: Color32) {
    p.text(at, align, text, FontId::proportional(size), color);
}

fn pixels(points: f32) -> u32 {
    (points * PIXELS_PER_POINT) as u32
}

impl Study {
    /// Render the default and pink independently of the active palette.
    pub(crate) fn both(&self, stem: &str, draw: impl Fn(Palette, &str, &str)) {
        use crate::preferences::Accent;
        for (accent, suffix) in [(Accent::default(), ""), (Accent::Pink, "-pink")] {
            let [r, g, b] = accent.colour().expect("fixed study accent");
            draw(
                Palette::from_accent(Color32::from_rgb(r, g, b)),
                &accent.label().to_uppercase(),
                &format!("{stem}{suffix}.png"),
            );
        }
    }

    /// Stack panels at their original resolution. A heading separates each
    /// supporting panel from the size comparison or reference view above it.
    pub(crate) fn write(
        &self,
        file: &str,
        palette: Palette,
        accent: &str,
        main: &RgbaImage,
        panels: &[(&str, &str, &RgbaImage)],
    ) {
        let directory = std::env::var_os("AIRC_BOARDS")
            .map_or_else(|| std::env::temp_dir().join("airc-boards"), PathBuf::from);
        std::fs::create_dir_all(&directory).expect("create study directory");
        let width = panels
            .iter()
            .fold(pixels(WIDTH).max(main.width()), |w, (_, _, img)| {
                w.max(img.width())
            });
        let band_height = HEADER + FOOTER + SECTION * panels.len() as f32;
        let height = pixels(band_height)
            + main.height()
            + panels.iter().map(|(_, _, img)| img.height()).sum::<u32>();
        let mut sheet = RgbaImage::from_pixel(width, height, Rgba(BACKGROUND.to_array()));
        let band = render(
            vec2(width as f32 / PIXELS_PER_POINT, band_height),
            None,
            |ui| {
                let p = ui.painter();
                let w = width as f32 / PIXELS_PER_POINT;
                p.rect_filled(
                    Rect::from_min_size(Pos2::ZERO, vec2(w, band_height)),
                    0.,
                    BACKGROUND,
                );
                self.header(p, w, palette, accent);
                let mut y = HEADER;
                for (title, details, _) in panels {
                    label(p, pos2(34., y + 30.), Align2::LEFT_CENTER, title, 21., TEXT);
                    label(
                        p,
                        pos2(w - 34., y + 30.),
                        Align2::RIGHT_CENTER,
                        details,
                        12.,
                        MUTED,
                    );
                    y += SECTION;
                }
                p.line_segment(
                    [pos2(34., y + 6.), pos2(w - 34., y + 6.)],
                    Stroke::new(0.5, SURFACE),
                );
                label(
                    p,
                    pos2(34., y + 30.),
                    Align2::LEFT_CENTER,
                    self.note,
                    12.,
                    MUTED,
                );
                label(
                    p,
                    pos2(w - 34., y + 30.),
                    Align2::RIGHT_CENTER,
                    &format!("AiRC   /   egui    ·    {PIXELS_PER_POINT}×"),
                    12.,
                    MUTED,
                );
            },
        );
        let mut y = 0;
        let mut src = 0;
        let mut append = |points: f32, img: &RgbaImage| {
            let h = pixels(points);
            replace(
                &mut sheet,
                &*image::imageops::crop_imm(&band, 0, src, width, h),
                0,
                i64::from(y),
            );
            y += h;
            src += h;
            replace(
                &mut sheet,
                img,
                i64::from((width - img.width()) / 2),
                i64::from(y),
            );
            y += img.height();
        };
        append(HEADER, main);
        for (_, _, img) in panels {
            append(SECTION, img);
        }
        replace(
            &mut sheet,
            &*image::imageops::crop_imm(&band, 0, src, width, pixels(FOOTER)),
            0,
            i64::from(y),
        );
        let path = directory.join(file);
        sheet.save(&path).expect("write study");
        println!("Study {:02}  {}", self.number, path.display());
    }

    fn header(&self, p: &Painter, w: f32, pal: Palette, name: &str) {
        let left = |x, y, s: &str, sz, col| label(p, pos2(x, y), Align2::LEFT_CENTER, s, sz, col);
        Icon::Brand.paint_duotone(
            p,
            pos2(46., 33.),
            24.,
            Duotone::of(pal, pal.accent, BACKGROUND),
        );
        left(66., 33., "AiRC", 16., TEXT);
        let mono = |x, s: &str, col| {
            p.text(
                pos2(x, 34.),
                Align2::LEFT_CENTER,
                s,
                FontId::monospace(11.),
                col,
            );
        };
        mono(
            117.,
            &format!("/   VISUAL STUDY    {:02}", self.number),
            MUTED,
        );
        mono(w - 220., "DARK   /", MUTED);
        p.circle_filled(pos2(w - 139., 34.), 4.5, pal.accent);
        mono(w - 125., name, pal.accent);
        left(33., 78., self.title, 34., TEXT);
        left(35., 111., self.description, 14., MUTED);
        for (idx, (&key, letter)) in self.keys.iter().zip('A'..='Z').enumerate() {
            let x = w - 74. - (self.keys.len() - idx) as f32 * 136.;
            let (fg, bg) = if idx == 0 {
                (TEXT, SURFACE)
            } else {
                (pal.accent, pal.selected)
            };
            let tag = Rect::from_min_size(pos2(x, 73.), vec2(26., 26.));
            p.rect_filled(tag, 6., bg);
            label(
                p,
                tag.center(),
                Align2::CENTER_CENTER,
                &letter.to_string(),
                14.,
                fg,
            );
            left(x + 36., 86., key, 16., fg);
        }
    }
}

/// Keep individual inspector exports unframed for the manual. The gallery
/// opts in to the study header and footer on these same captures.
pub(crate) fn reference(
    image: &RgbaImage,
    variable: &str,
    filename: &str,
    number: u8,
    title: &'static str,
    description: &'static str,
    accent: &str,
) {
    if std::env::var_os("AIRC_STUDIES").is_some() {
        Study {
            number,
            title,
            description,
            keys: &[],
            note: "Current implementation    /    Headless reference capture at application scale",
        }
        .write(filename, Palette::default(), accent, image, &[]);
    } else {
        let path = std::env::var_os(variable)
            .map_or_else(|| std::env::temp_dir().join(filename), PathBuf::from);
        image.save(&path).expect("write reference capture");
        println!("{title}  {}", path.display());
    }
}
