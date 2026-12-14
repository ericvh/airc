//! The folded Ai mark on a 32-unit grid. The bubble shares the right diagonal.
use super::outlined::Surface;
use egui::{Color32, Pos2, Shape, Stroke, vec2};

/// The tip and lower edge of the speech bubble in study 19.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Fold {
    tip: f32,
    base: f32,
}

impl Fold {
    pub(super) const SKETCH: Self = Self {
        tip: 10.75,
        base: 22.75,
    };
    pub(super) const WIDER_GAP: Self = Self {
        tip: 12.,
        ..Self::SKETCH
    };
    #[cfg(test)]
    pub(super) const LONGER_TAIL: Self = Self {
        base: 21.,
        ..Self::SKETCH
    };

    /// Use the mark's width in points, independent of display density.
    pub(super) fn for_size(size: f32) -> Self {
        if size <= 24. {
            Self::WIDER_GAP
        } else {
            Self::SKETCH
        }
    }

    pub(super) fn paint(
        self,
        p: &dyn Surface,
        at: Pos2,
        size: f32,
        light: Color32,
        surface: Color32,
    ) {
        let dark = surface.lerp_to_gamma(light, 0.18);
        let scale = size / 32.;
        let fill = |points: &[(f32, f32)], color| {
            let path = points
                .iter()
                .map(|&(x, y)| at + vec2(x - 16., y - 16.) * scale)
                .collect();
            p.add(Shape::convex_polygon(path, color, Stroke::NONE));
        };
        // The cut separates the fold from the bubble. The right edge
        // continues the same diagonal all the way down to the foot.
        let edge = |y| 19. + (y - 3.) * 0.42;
        let cut = 13.5;
        let top = 16.;
        let base = self.base;
        let tip = self.tip;
        let tail = |y| tip + (28. - y) * 0.42;
        fill(
            &[
                (13., 3.),
                (19., 3.),
                (edge(cut), cut),
                (edge(cut) - 6.25, cut),
            ],
            dark,
        );
        fill(&[(13., 3.), (19., 3.), (8.5, 28.), (2., 28.)], light);
        // Underlap the flat base to avoid an antialiased seam.
        let y = base - 1.;
        fill(
            &[
                (edge(y) - 6.25, y),
                (edge(y), y),
                (edge(28.), 28.),
                (edge(28.) - 6.25, 28.),
            ],
            dark,
        );
        fill(
            &[
                (tail(top), top),
                (edge(top), top),
                (edge(base), base),
                (tail(base), base),
            ],
            light,
        );
        // A sharp miter bleeds below the baseline. End with a short
        // horizontal edge, half a physical pixel at small sizes.
        let cap = (0.5 / (scale * p.pixels_per_point())).max(0.25);
        fill(
            &[
                (tail(base - 2.), base - 2.),
                (tip + 7., base),
                (tip + cap, 28.),
                (tip, 28.),
            ],
            light,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icons::inspector::render_at;
    use crate::theme::{Palette, RAIL};
    use egui::{Pos2, Rect, Vec2};
    use std::path::PathBuf;

    #[test]
    fn rail_and_small_marks_match_study_19() {
        let palette = Palette::default();
        for density in [1., 2.] {
            for (size, expected) in [
                (16., Fold::WIDER_GAP),
                (24., Fold::WIDER_GAP),
                (34., Fold::SKETCH),
            ] {
                let bounds = Vec2::splat(size);
                let badge = Rect::from_min_size(Pos2::ZERO, bounds);
                let actual = render_at(bounds, density, None, |ui| {
                    crate::widgets::brand(ui, badge, palette);
                });
                let reference = render_at(bounds, density, None, |ui| {
                    expected.paint(
                        ui.painter(),
                        badge.center(),
                        size,
                        palette.accent,
                        palette.surface(),
                    );
                });
                assert!(actual == reference, "{size} pt at {density}×");
            }
        }
    }

    /// Use the same mark size as the Dock previews in the brand studies.
    fn icon(points: u32, scale: u32) -> image::RgbaImage {
        let size = Vec2::splat(points as f32);
        let mut image = render_at(size, scale as f32, None, |ui| {
            ui.painter()
                .rect_filled(Rect::from_min_size(Pos2::ZERO, size), 0., RAIL);
            let badge = Rect::from_center_size((size / 2.).to_pos2(), size * 0.64);
            crate::widgets::brand(ui, badge, Palette::default());
        });
        // The macOS template has an 824 px plate with 185 px corners at 1024 px.
        // Measure coverage at pixel centres so the corner radius scales continuously.
        let unit = image.width() as f32 / 1024.;
        let radius = 185. * unit;
        let straight = 412. * unit - radius;
        let corner = |x: u32| ((x as f32 + 0.5 - 512. * unit).abs() - straight).max(0.);
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            let coverage = (radius + 0.5 - corner(x).hypot(corner(y))).clamp(0., 1.);
            pixel[3] = (255. * coverage).round() as u8;
            if pixel[3] == 0 {
                pixel.0 = [0; 4];
            }
        }
        image
    }

    #[test]
    #[ignore = "writes the macOS iconset for scripts/render-icon.py"]
    fn render_iconset() {
        let dir = PathBuf::from(std::env::var_os("AIRC_ICONSET").expect("set AIRC_ICONSET"));
        for points in [16, 32, 128, 256, 512] {
            for (scale, suffix) in [(1, ""), (2, "@2x")] {
                let file = format!("icon_{points}x{points}{suffix}.png");
                icon(points, scale).save(dir.join(file)).unwrap();
            }
        }
    }
}
