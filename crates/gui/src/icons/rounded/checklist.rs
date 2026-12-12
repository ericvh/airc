//! The glyphs of the items of a checklist, one per state: a dashed ring for
//! an item not started, the same ring with its first half in the accent for
//! one in progress, and a disc with a check mark for one done. A plain item
//! among them has a bullet.

use egui::{Color32, Painter, Pos2};

use super::{Pen, arc};
use crate::markdown::CheckState;
use crate::theme::{BACKGROUND, MUTED, TEXT, accent};

const CENTRE: (f32, f32) = (12., 12.);
/// Radius of the rings, on the 24-unit grid.
const RING: f32 = 8.75;
/// Dashes of the ring of an item not started, and the degrees each covers.
const DASHES: usize = 8;
const DASH: f32 = 23.;
/// Dashes in the accent on the ring of an item in progress, from the top
/// clockwise: half the ring.
const DONE_DASHES: usize = DASHES / 2;

/// Radius of the bullet of a plain item, on the 24-unit grid.
const BULLET: f32 = 3.4;

/// Paints the glyph of `state`, or a bullet for an item without one,
/// centred on `center` in a square of `size` points.
pub(in crate::icons) fn paint(
    painter: &Painter,
    center: Pos2,
    size: f32,
    state: Option<CheckState>,
) {
    let pen = |color: Color32| Pen::new(painter, center, size, color);
    let Some(state) = state else {
        pen(TEXT).dot(CENTRE.0, CENTRE.1, BULLET);
        return;
    };
    match state {
        CheckState::Open => dashes(&pen, |_| MUTED),
        CheckState::Active => active(painter, center, size, accent()),
        CheckState::Done => {
            // The disc reaches the outer edge of the other states' rings.
            let mut disc = arc(CENTRE, RING + 0.95, 0., 360.);
            disc.pop();
            pen(MUTED).fill_convex(&disc, MUTED);
            pen(BACKGROUND).path(&[(7.75, 12.5), (10.75, 15.5), (16.5, 9.)]);
        }
    }
}

/// Draw the progress ring with the supplied accent so a study can compare
/// palettes without changing the active theme.
pub(in crate::icons) fn active(painter: &Painter, center: Pos2, size: f32, accent: Color32) {
    dashes(&|color| Pen::new(painter, center, size, color), |dash| {
        if dash < DONE_DASHES { accent } else { MUTED }
    });
}

/// The dashed ring: [`DASHES`] dashes counted clockwise from the top, each in
/// the colour `colour` gives its index.
fn dashes<'a>(pen: &impl Fn(Color32) -> Pen<'a>, colour: impl Fn(usize) -> Color32) {
    let step = 360. / DASHES as f32;
    for dash in 0..DASHES {
        let from = dash as f32 * step - 90. - DASH / 2.;
        pen(colour(dash)).curve(&arc(CENTRE, RING, from, from + DASH), false);
    }
}
