//! Shared icon comparison at the sizes used by AiRC.
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, pos2, vec2};
use image::RgbaImage;

use super::inspector::render;
use crate::theme::{BACKGROUND, MUTED, Palette, TEXT, TOOLBAR};
use crate::visual_study::{Study, WIDTH, label};

/// Centre, point size and usage of each comparison column.
pub(super) const COLUMNS: [(f32, f32, &str); 6] = [
    (257., 48., "Detail"),
    (418., 13., "Inline"),
    (540., 15., "Sidebar"),
    (662., 16., "Menu"),
    (784., 17., "Toolbar"),
    (906., 21., "Rail"),
];

/// One row per subject with the same variants repeated under each size.
pub(super) fn grid<T: Copy>(
    study: &Study,
    palette: Palette,
    heading: (&str, &str),
    rows: &[(T, &str, &str, Color32)],
    paint: impl Fn(&Painter, T, usize, Pos2, f32),
) -> RgbaImage {
    let count = study.keys.len();
    let (detail, small) = match count {
        2 => (78., 50.),
        3 => (59., 36.),
        4 => (48., 28.),
        _ => panic!("an icon grid needs two to four variants"),
    };
    let cells = || {
        COLUMNS.into_iter().flat_map(|(x, size, _)| {
            let step = if size == 48. { detail } else { small };
            (0..count).map(move |k| (x + step * (k as f32 - (count - 1) as f32 / 2.), size, k))
        })
    };
    let size = vec2(WIDTH, 61. + rows.len() as f32 * 62.);
    render(size, None, |ui| {
        let p = ui.painter();
        let left =
            |y, text: &str, sz, col| label(p, pos2(45., y), Align2::LEFT_CENTER, text, sz, col);
        let line = |a, b| {
            p.line_segment([a, b], Stroke::new(0.5, Color32::from_rgb(54, 54, 61)));
        };
        p.rect_filled(Rect::from_min_size(Pos2::ZERO, size), 0., BACKGROUND);
        p.rect_filled(
            Rect::from_min_size(pos2(24., 0.), vec2(952., 71.)),
            9.,
            TOOLBAR,
        );
        left(20., heading.0, 14., TEXT);
        left(42., heading.1, 12., MUTED);
        for (x, sz, name) in COLUMNS {
            label(
                p,
                pos2(x, 20.),
                Align2::CENTER_CENTER,
                &format!("{name}  ·  {sz} pt"),
                13.,
                TEXT,
            );
        }
        for (x, _, k) in cells() {
            label(
                p,
                pos2(x, 44.),
                Align2::CENTER_CENTER,
                ["A", "B", "C", "D"][k],
                11.,
                if k == 0 { MUTED } else { palette.accent },
            );
        }
        for (i, &(item, title, subtitle, bg)) in rows.iter().enumerate() {
            let y = 92. + i as f32 * 62.;
            p.rect_filled(
                Rect::from_min_size(pos2(24., y - 31.), vec2(952., 62.)),
                0.,
                bg,
            );
            if i > 0 {
                line(pos2(41., y - 31.), pos2(959., y - 31.));
            }
            // Long inspector names such as Disclosure(closed) must clear the divider.
            let width = p
                .layout_no_wrap(title.into(), FontId::proportional(16.), TEXT)
                .size()
                .x;
            left(y - 8., title, 16. * (105. / width).min(1.), TEXT);
            left(y + 11., subtitle, 11.5, MUTED);
            for (x, sz, k) in cells() {
                paint(p, item, k, pos2(x, y), sz);
            }
        }
        for x in [158., 357., 479., 601., 723., 845.] {
            line(pos2(x, 9.), pos2(x, size.y));
        }
    })
}
