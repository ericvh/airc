//! A reaction's emoji and participants, anchored to its chip.

use egui::{
    Align, FontId, Frame, Label, Layout, RectAlign, Response, RichText, Shape, Stroke, TextFormat,
    Tooltip, pos2, text::LayoutJob, vec2,
};

use crate::theme::{self, BACKGROUND, BORDER, MUTED, TEXT, TOOLBAR};

pub(crate) fn show(anchor: &Response, emoji: &str, actors: &str) {
    const WIDTH: f32 = 192.0;
    const PREVIEW: f32 = 60.0;
    let mut tooltip = if anchor.enabled() {
        Tooltip::for_enabled(anchor)
    } else {
        Tooltip::for_disabled(anchor)
    };
    tooltip.popup = tooltip
        .popup
        .align(RectAlign::TOP)
        .gap(7.0)
        .width(WIDTH)
        .frame(
            Frame::popup(&anchor.ctx.global_style())
                .fill(TOOLBAR)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(10)
                .inner_margin(10),
        );
    if let Some(card) = tooltip.layout(Layout::top_down(Align::Center)).show(|ui| {
        ui.set_width(WIDTH);
        let (_, tile) = ui.allocate_space(vec2(PREVIEW, PREVIEW));
        ui.painter().rect_filled(tile, 5.0, TEXT);
        super::paint(ui, tile.shrink(4.0), emoji, BACKGROUND);
        ui.add_space(3.0);
        let mut label = LayoutJob {
            halign: Align::Center,
            ..Default::default()
        };
        label.append(
            actors,
            0.0,
            TextFormat::simple(FontId::new(13.0, theme::bold_family()), TEXT),
        );
        label.append(
            " reacted with",
            0.0,
            TextFormat::simple(FontId::proportional(13.0), MUTED),
        );
        ui.add(Label::new(label).wrap());
        if let Some(name) = super::picker::name(emoji) {
            ui.label(RichText::new(name).color(MUTED));
        }
    }) {
        let rect = card.response.rect;
        let (edge, direction) = if rect.bottom() < anchor.rect.top() {
            (rect.bottom(), 1.0)
        } else if rect.top() > anchor.rect.bottom() {
            (rect.top(), -1.0)
        } else {
            return;
        };
        let x = anchor
            .rect
            .center()
            .x
            .clamp(rect.left() + 12.0, rect.right() - 12.0);
        let side = edge - direction;
        let points = vec![
            pos2(x - 5.0, side),
            pos2(x, edge + direction * 5.0),
            pos2(x + 5.0, side),
        ];
        let painter = anchor.ctx.layer_painter(card.response.layer_id);
        painter.add(Shape::convex_polygon(points.clone(), TOOLBAR, Stroke::NONE));
        painter.add(Shape::line(points, Stroke::new(1.0, BORDER)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, RawInput, Rect, Sense};

    #[test]
    fn hovering_opens_the_reaction_card_above_the_chip() {
        let ctx = Context::default();
        theme::install(&ctx);
        ctx.global_style_mut(|style| style.interaction.tooltip_delay = 0.0);
        let chip = Rect::from_min_size(pos2(240.0, 250.0), vec2(42.0, 25.0));
        let frame = |time, events| {
            let mut output = ctx.run_ui(
                RawInput {
                    time: Some(time),
                    events,
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 480.0))),
                    ..Default::default()
                },
                |ui| {
                    let response =
                        ui.interact(chip, ui.make_persistent_id("reaction"), Sense::click());
                    show(&response, "🎉", "Ada, Blake, and Chen");
                },
            );
            output.textures_delta.clear();
            output
        };
        let has_text = |output: &egui::FullOutput, label: &str| {
            output.shapes.iter().any(
                |shape| matches!(&shape.shape, Shape::Text(text) if text.galley.text() == label),
            )
        };
        assert!(!has_text(&frame(0.0, Vec::new()), "party popper"));
        frame(0.1, vec![Event::PointerMoved(chip.center())]);
        let hover = frame(1.0, Vec::new());
        assert!(has_text(&hover, "Ada, Blake, and Chen reacted with"));
        assert!(has_text(&hover, "party popper"));
        assert!(hover.shapes.iter().any(|shape| {
            matches!(&shape.shape, Shape::Rect(rect) if rect.rect.size() == vec2(60.0, 60.0) && rect.rect.bottom() < chip.top())
        }));
    }
}
