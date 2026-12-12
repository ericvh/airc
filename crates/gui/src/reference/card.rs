//! Shared typography and sections for the compact reference previews.

use crate::{
    icons::{Duotone, Icon},
    people::People,
    theme::{self, BORDER, MUTED, PROSE, SURFACE, accent},
    typography::Typography,
};
use egui::{Color32, Frame, Margin, Pos2, RichText, Sense, Stroke, Ui, vec2};

pub(crate) const GREEN: Color32 = Color32::from_rgb(132, 216, 183);

pub(crate) fn arrow(ui: &Ui, center: Pos2, stroke: Stroke) {
    let tip = center + vec2(3.6, -3.6);
    for offset in [vec2(-3.6, 3.6), vec2(-3.6, -3.6), vec2(3.6, 3.6)] {
        ui.painter().line_segment([center + offset, tip], stroke);
    }
}

pub(crate) fn icon(ui: &mut Ui, icon: Icon) {
    let (rect, _) = ui.allocate_exact_size(vec2(15., 15.), Sense::hover());
    icon.paint_duotone(
        ui.painter(),
        rect.center(),
        15.,
        Duotone::on(accent(), SURFACE),
    );
}

pub(crate) fn bold(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .family(theme::bold_family())
        .color(PROSE)
}

pub(crate) fn meta(ui: &Ui, text: impl Into<String>) -> RichText {
    RichText::new(text)
        .size(Typography::get(ui.ctx()).link_target_size())
        .color(MUTED)
}

pub(crate) fn code(ui: &Ui, text: impl Into<String>) -> RichText {
    meta(ui, text).monospace().color(accent())
}

pub(crate) fn prose(ui: &mut Ui, text: impl Into<String>, heading: bool) {
    let t = Typography::get(ui.ctx());
    let label = if heading {
        bold(text).size(t.heading(3, PROSE).font_id.size)
    } else {
        RichText::new(text).color(PROSE).size(t.size)
    };
    ui.label(label.line_height(Some(t.leading().max(t.size * 1.25))));
}

pub(crate) fn badge(ui: &mut Ui, state: &str) {
    let tone = match state.to_ascii_lowercase().as_str() {
        "open" | "succeeded" => GREEN,
        "failed" => theme::ERROR,
        "merged" => accent(),
        _ => MUTED,
    };
    Frame::new()
        .corner_radius(99)
        .fill(SURFACE.lerp_to_gamma(tone, 0.12))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(meta(ui, state).family(theme::bold_family()).color(tone));
        });
}

fn rule(ui: &mut Ui) {
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.), Sense::hover());
    ui.painter()
        .hline(line.x_range(), line.center().y, Stroke::new(1., BORDER));
}

fn band(ui: &mut Ui, height: f32, content: impl FnOnce(&mut Ui)) {
    Frame::new()
        .inner_margin(Margin::symmetric(15, 9))
        .show(ui, |ui| {
            ui.spacing_mut().interact_size.y = height;
            ui.spacing_mut().item_spacing.y = 3.;
            ui.horizontal_wrapped(content);
        });
}

pub(crate) fn header(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    band(ui, 24., content);
    rule(ui);
}

pub(crate) fn body(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    Frame::new()
        .inner_margin(Margin::symmetric(15, 13))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(8., 7.);
            ui.spacing_mut().interact_size.y = 18.;
            content(ui);
        });
}

pub(crate) fn footer(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    rule(ui);
    band(ui, 19., content);
}

pub(crate) fn person(
    ui: &mut Ui,
    people: &People,
    id: &str,
    name: Option<&str>,
    content: impl FnOnce(&mut Ui),
) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 10.;
        let (rect, _) = ui.allocate_exact_size(vec2(36., 36.), Sense::hover());
        crate::people::paint(ui, rect, people.faces.get(id), id, name);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.;
            content(ui);
        });
    });
}

pub(crate) fn excerpt(ui: &mut Ui, label: &str, content: impl FnOnce(&mut Ui)) {
    ui.add_space(7.);
    let rect = Frame::new()
        .inner_margin(Margin {
            left: 13,
            ..Default::default()
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.;
            ui.label(meta(ui, label));
            content(ui);
        })
        .response
        .rect;
    ui.painter()
        .vline(rect.left() + 1., rect.y_range(), Stroke::new(2., accent()));
}
