//! The glyphs of the items of a checklist, one per state: a dashed ring for
//! an item not started, a ring with a turning arc for one in progress, and a
//! disc with a check mark for one done. A plain item among them has a
//! bullet.

use std::time::Duration;

use egui::{Color32, Painter, Pos2};

use super::{Pen, arc};
use crate::markdown::CheckState;
use crate::theme::{BACKGROUND, BORDER, MUTED, TEXT, accent};

/// How long the arc of an item in progress takes to go round.
pub(crate) const TURN_SECONDS: f64 = 1.6;
/// The time between two frames while an arc turns.
pub(crate) const FRAME: Duration = Duration::from_millis(33);

const CENTRE: (f32, f32) = (12., 12.);
/// Radius of the rings, on the 24-unit grid.
const RING: f32 = 8.75;
/// Dashes of the ring of an item not started, and the degrees each covers.
const DASHES: usize = 8;
const DASH: f32 = 23.;
/// Degrees the arc of an item in progress covers.
const SWEEP: f32 = 100.;

/// Radius of the bullet of a plain item, on the 24-unit grid.
const BULLET: f32 = 3.4;

/// Paints the glyph of `state`, or a bullet for an item without one,
/// centred on `center` in a square of `size` points. `turn`, from 0 to 1,
/// is how far round the arc of an item in progress is.
pub(crate) fn paint(
    painter: &Painter,
    center: Pos2,
    size: f32,
    state: Option<CheckState>,
    turn: f32,
) {
    let pen = |color: Color32| Pen::new(painter, center, size, color);
    let Some(state) = state else {
        pen(TEXT).dot(CENTRE.0, CENTRE.1, BULLET);
        return;
    };
    match state {
        CheckState::Open => {
            let pen = pen(MUTED);
            let step = 360. / DASHES as f32;
            for dash in 0..DASHES {
                let from = dash as f32 * step - DASH / 2.;
                pen.curve(&arc(CENTRE, RING, from, from + DASH), false);
            }
        }
        CheckState::Active => {
            pen(BORDER).circle(CENTRE.0, CENTRE.1, RING);
            let from = turn * 360. - 90.;
            pen(accent()).curve(&arc(CENTRE, RING, from, from + SWEEP), false);
        }
        CheckState::Done => {
            // The disc reaches the outer edge of the other states' rings.
            let mut disc = arc(CENTRE, RING + 0.95, 0., 360.);
            disc.pop();
            pen(MUTED).fill_convex(&disc, MUTED);
            pen(BACKGROUND).path(&[(7.75, 12.5), (10.75, 15.5), (16.5, 9.)]);
        }
    }
}
