//! Timeline and thread checklist marks, on the same grid as other icons.
use super::{Duotone, outlined::Outlined};
use crate::{
    markdown::CheckState,
    theme::{BACKGROUND, MUTED, TEXT},
};
use egui::{Painter, Pos2};

/// Paint an empty, half-filled or checked circle, or a square bullet for plain items.
pub(crate) fn paint(painter: &Painter, center: Pos2, size: f32, state: Option<CheckState>) {
    let ink = if state.is_some() { MUTED } else { TEXT };
    Outlined::new(painter, center, size, Duotone::on(ink, BACKGROUND)).checklist(state);
}
