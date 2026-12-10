//! Segmented choices: one frame holding a segment per option, the chosen
//! one filled. Taken from `logicraft-ui` so the client can change how they
//! look. The chosen segment takes its colours from the client's palette.

use egui::emath::GuiRounding;
use egui::{
    Align2, Color32, FontId, Id, Painter, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use logicraft_ui::theme::one_line;

use crate::theme::{self, MUTED, Palette, TEXT};

/// Default height of the control.
const HEIGHT: f32 = 26.0;
/// Corner radius of the frame.
const RADIUS: u8 = 6;
/// Space between the frame and a segment drawn inside it.
const INSET: u8 = 3;
const SEGMENT_RADIUS: u8 = RADIUS.saturating_sub(INSET);
/// Space between the left edge of a segment and a title that leads it.
const PADDING: f32 = 7.0;
const TEXT_SIZE: f32 = 11.5;
/// The frame's fill and outline: those of the controls `logicraft-ui`
/// draws, such as its text fields, which sit beside this one in forms.
const FRAME: Color32 = Color32::from_rgb(32, 32, 36);
const FRAME_BORDER: Color32 = Color32::from_rgb(53, 53, 58);
/// How far the fill of the chosen segment moves toward the accent under
/// the pointer.
const HOVER_LIFT: f32 = 0.12;

/// The fill of the chosen segment in `palette`, [`Palette::surface`], and
/// the colour of its title: white, or black where the pointer has lifted
/// the fill past the point white is legible on.
fn chosen(palette: Palette, hovered: bool) -> (Color32, Color32) {
    let lift = if hovered { HOVER_LIFT } else { 0.0 };
    let fill = palette.surface().lerp_to_gamma(palette.accent, lift);
    (fill, crate::accent::readable(fill))
}

/// Allocates the frame, `height` points tall and as wide as the space
/// left, and paints it. Returns its id and the area for the segments.
fn strip(ui: &mut Ui, height: f32) -> Option<(Id, Rect)> {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    ui.painter().rect(
        rect,
        RADIUS,
        FRAME,
        Stroke::new(1.0, FRAME_BORDER),
        StrokeKind::Inside,
    );
    let inner = rect.shrink(f32::from(INSET));
    inner.is_positive().then_some((response.id, inner))
}

/// Paints one segment. The chosen one is a fill without an outline: the
/// frame is the one border of the control.
fn paint(painter: &Painter, rect: Rect, title: &str, selected: bool, hovered: bool, align: Align2) {
    let (fill, color) = match (selected, hovered) {
        (true, _) => chosen(theme::palette(), hovered),
        (false, true) => (FRAME_BORDER.gamma_multiply(0.6), TEXT),
        (false, false) => (Color32::TRANSPARENT, MUTED),
    };
    painter.rect_filled(rect, SEGMENT_RADIUS, fill);
    let text_rect = if align == Align2::LEFT_CENTER {
        rect.shrink2(vec2(PADDING.min(rect.width() / 2.0), 0.0))
    } else {
        rect
    };
    let galley = one_line(
        painter,
        title,
        FontId::proportional(TEXT_SIZE),
        color,
        text_rect.width(),
    );
    let position = align.align_size_within_rect(galley.size(), text_rect).min;
    painter.galley(position, galley, color);
}

/// A control holding one segment per option, with the chosen one filled.
/// Each option is `(value, title, hover text)`. Returns whether the value
/// changed.
pub(crate) fn segments<T: Copy + PartialEq>(
    ui: &mut Ui,
    value: &mut T,
    options: &[(T, &str, &str)],
) -> bool {
    segments_sized(ui, HEIGHT, value, options)
}

/// [`segments`] as the control of a `logicraft-ui` property row: its title
/// on the left, the segments on the right.
pub(crate) fn titled_segments<T: Copy + PartialEq>(
    property: logicraft_ui::Property<'_>,
    ui: &mut Ui,
    value: &mut T,
    options: &[(T, &str, &str)],
) -> bool {
    property.show(ui, |ui| segments(ui, value, options))
}

/// [`segments`] in a control `height` points tall, for a row that leads a
/// window, such as its tabs. The text keeps its size. Segments are equally
/// wide when every title fits; otherwise each takes the width of its title.
pub(crate) fn segments_sized<T: Copy + PartialEq>(
    ui: &mut Ui,
    height: f32,
    value: &mut T,
    options: &[(T, &str, &str)],
) -> bool {
    if options.is_empty() {
        return false;
    }
    let Some((id, inner)) = strip(ui, height) else {
        return false;
    };
    let equal_width = inner.width() / options.len() as f32;
    let label_widths: Vec<_> = options
        .iter()
        .map(|&(_, title, _)| {
            ui.painter()
                .layout_no_wrap(title.to_owned(), FontId::proportional(TEXT_SIZE), TEXT)
                .size()
                .x
                + 6.0
        })
        .collect();
    let equal = label_widths.iter().all(|&width| width <= equal_width);
    let total: f32 = label_widths.iter().sum();
    let scale = (inner.width() / total).min(1.0);
    let extra = (inner.width() - total).max(0.0) / options.len() as f32;
    let mut left = inner.left();
    let rects = label_widths.into_iter().map(|label_width| {
        let width = if equal {
            equal_width
        } else {
            label_width * scale + extra
        };
        let right = left + width;
        let rect =
            Rect::from_min_max(pos2(left, inner.top()), pos2(right, inner.bottom())).round_ui();
        left = right;
        rect
    });
    choices(ui, id, value, options, rects, Align2::CENTER_CENTER)
}

/// Long choices stacked in one frame, each as wide as the frame, with its
/// title at the left.
pub(crate) fn vertical_segments<T: Copy + PartialEq>(
    ui: &mut Ui,
    value: &mut T,
    options: &[(T, &str, &str)],
) -> bool {
    const ROW_HEIGHT: f32 = 24.0;
    const ROW_GAP: f32 = 2.0;
    if options.is_empty() {
        return false;
    }
    let inset = f32::from(INSET);
    let height =
        2.0 * inset + ROW_HEIGHT * options.len() as f32 + ROW_GAP * (options.len() - 1) as f32;
    let Some((id, inner)) = strip(ui, height) else {
        return false;
    };
    let rects = (0..options.len()).map(|index| {
        let top = inner.top() + index as f32 * (ROW_HEIGHT + ROW_GAP);
        Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), ROW_HEIGHT)).round_ui()
    });
    choices(ui, id, value, options, rects, Align2::LEFT_CENTER)
}

/// Senses and paints the segments at `rects`, one per option.
fn choices<T: Copy + PartialEq>(
    ui: &Ui,
    id: Id,
    value: &mut T,
    options: &[(T, &str, &str)],
    rects: impl Iterator<Item = Rect>,
    align: Align2,
) -> bool {
    let before = *value;
    let responses: Vec<_> = rects
        .enumerate()
        .map(|(index, rect)| {
            ui.interact(rect, id.with(index), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
        })
        .collect();
    if let Some(index) = responses.iter().position(Response::clicked) {
        *value = options[index].0;
    }
    for (segment, &(option, title, hint)) in responses.into_iter().zip(options) {
        let rect = segment.rect;
        let selected = *value == option;
        paint(
            ui.painter(),
            rect,
            title,
            selected,
            segment.hovered(),
            align,
        );
        if segment.has_focus() {
            ui.painter().rect_stroke(
                rect,
                SEGMENT_RADIUS,
                Stroke::new(1.0, theme::accent()),
                StrokeKind::Inside,
            );
        }
        segment.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::RadioButton, segment.enabled(), selected, title)
        });
        if !hint.is_empty() {
            segment.on_hover_text(hint);
        }
    }
    *value != before
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sized_control_takes_the_height_it_is_given() {
        let ctx = egui::Context::default();
        let mut heights = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let mut value = 0;
            let options = [(0, "One", ""), (1, "Two", "")];
            ui.spacing_mut().item_spacing.y = 0.0;
            let top = ui.cursor().top();
            segments(ui, &mut value, &options);
            heights.push(ui.min_rect().bottom() - top);
            let top = ui.min_rect().bottom();
            segments_sized(ui, 32.0, &mut value, &options);
            heights.push(ui.min_rect().bottom() - top);
        });
        output.textures_delta.clear();
        assert_eq!(heights, [HEIGHT, 32.0]);
    }

    #[test]
    fn the_title_of_the_chosen_segment_is_legible_in_every_named_accent() {
        for accent in crate::preferences::Accent::NAMED {
            let [r, g, b] = accent.colour().unwrap();
            let palette = Palette::from_accent(Color32::from_rgb(r, g, b));
            for hovered in [false, true] {
                let (fill, text) = chosen(palette, hovered);
                assert!(theme::contrast(text, fill) >= 4.5, "{accent} {hovered}");
            }
        }
    }
}
