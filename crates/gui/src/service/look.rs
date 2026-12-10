//! The shapes of the daemon window: named facts, the daemon menu button,
//! and its rows.

use egui::{
    Align, FontId, Id, Layout, Response, RichText, Sense, Stroke, Ui, WidgetInfo, pos2, vec2,
};

use crate::icons::Icon;
use crate::theme::{self, BORDER, HOVER, MUTED, TEXT, accent, literal};
use crate::widgets::Health;

/// Width of the names in a list of facts.
const NAMES: f32 = 118.0;

/// One named value of a list of facts. With `copy`, a button copies that
/// text, which may be longer than the value shown.
pub(super) fn fact(ui: &mut Ui, name: &str, value: &str, copy: Option<&str>) {
    ui.horizontal(|ui| {
        let height = ui.text_style_height(&egui::TextStyle::Body);
        ui.allocate_ui_with_layout(
            vec2(NAMES, height),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_width(NAMES);
                ui.label(RichText::new(name).color(MUTED));
            },
        );
        // The button takes its place first; the value is cut to what is left.
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(copy) = copy {
                let id = ui.make_persistent_id(("copy-fact", name));
                let action = format!("Copy {}", name.to_lowercase());
                if Icon::Copy.button(ui, id, &action, true, false).clicked() {
                    ui.ctx().copy_text(copy.to_owned());
                }
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let value = literal(value, false);
                ui.add(egui::Label::new(RichText::new(&value).color(TEXT)).truncate())
                    .on_hover_text(value);
            });
        });
    });
}

/// A note under the value of the fact before it.
pub(super) fn fact_note(ui: &mut Ui, text: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.add_space(NAMES + ui.spacing().item_spacing.x);
        ui.label(theme::caption(text));
    });
}

/// The button that opens the daemon menu: the daemon's state, name, and
/// location, and a chevron.
pub(super) fn picker(
    ui: &mut Ui,
    id: Id,
    health: Health,
    name: &str,
    location: &str,
    open: bool,
) -> Response {
    let size = ui.text_style_height(&egui::TextStyle::Body);
    let name_text = ui.painter().layout_no_wrap(
        literal(name, false),
        FontId::new(size, theme::bold_family()),
        TEXT,
    );
    let place =
        ui.painter()
            .layout_no_wrap(location.to_owned(), FontId::proportional(size - 1.0), MUTED);
    let width = 12.0 + 8.0 + 8.0 + name_text.size().x + 8.0 + place.size().x + 10.0 + 10.0 + 12.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, 30.0), Sense::hover());
    let response = ui.interact(rect, id, Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| {
        WidgetInfo::labeled(
            egui::Role::Button,
            enabled,
            format!("Choose daemon: {name}, {location}"),
        )
    });
    let painter = ui.painter();
    let fill = if open || response.hovered() || response.has_focus() {
        HOVER
    } else {
        theme::SURFACE
    };
    painter.rect(
        rect,
        7.0,
        fill,
        Stroke::new(1.0_f32, BORDER),
        egui::StrokeKind::Inside,
    );
    let mut x = rect.left() + 12.0;
    painter.circle_filled(pos2(x + 4.0, rect.center().y), 4.0, health.color());
    x += 16.0;
    let name_height = name_text.size().y;
    let name_width = name_text.size().x;
    painter.galley(
        pos2(x, rect.center().y - name_height / 2.0),
        name_text,
        TEXT,
    );
    x += name_width + 8.0;
    let place_height = place.size().y;
    let place_width = place.size().x;
    painter.galley(pos2(x, rect.center().y - place_height / 2.0), place, MUTED);
    x += place_width + 10.0;
    let center = pos2(x + 5.0, rect.center().y);
    let stroke = Stroke::new(1.6_f32, MUTED);
    painter.line_segment([center + vec2(-3.5, -1.5), center + vec2(0.0, 2.0)], stroke);
    painter.line_segment([center + vec2(0.0, 2.0), center + vec2(3.5, -1.5)], stroke);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A row of the daemon menu: a state, a name, and a detail line. True when
/// it was clicked.
pub(super) fn menu_row(
    ui: &mut Ui,
    health: Health,
    title: &str,
    detail: &str,
    selected: bool,
) -> bool {
    let width = ui.available_width().max(260.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 40.0), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, enabled, title));
    let painter = ui.painter();
    if response.hovered() || response.has_focus() {
        painter.rect_filled(rect, 5.0, HOVER);
    }
    painter.circle_filled(
        pos2(rect.left() + 12.0, rect.center().y),
        4.0,
        health.color(),
    );
    let text_width = (rect.width() - 28.0 - 26.0).max(0.0);
    let title_text = theme::single_line(
        ui,
        &literal(title, false),
        egui::TextStyle::Body.resolve(ui.style()),
        TEXT,
        text_width,
    );
    let detail_text = theme::single_line(
        ui,
        &literal(detail, false),
        egui::TextStyle::Small.resolve(ui.style()),
        MUTED,
        text_width,
    );
    let left = rect.left() + 26.0;
    painter.galley(pos2(left, rect.top() + 4.0), title_text, TEXT);
    painter.galley(pos2(left, rect.bottom() - 18.0), detail_text, MUTED);
    if selected {
        Icon::Check.paint(
            painter,
            pos2(rect.right() - 14.0, rect.center().y),
            14.0,
            accent(),
        );
    }
    response.clicked()
}
