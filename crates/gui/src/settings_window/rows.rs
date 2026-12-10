//! The shapes of a settings pane: cards of rows, each a name and caption
//! on the left and a control or a value on the right.

use egui::{
    Align, Align2, FontId, Frame, Id, Layout, Margin, Rect, Response, RichText, Sense, Stroke, Ui,
    UiBuilder, pos2, vec2,
};

use crate::icons::Icon;
use crate::theme::{self, BORDER, HOVER, MUTED, SURFACE, TEXT, TOOLBAR, caption, literal};
use crate::widgets::{self, Health};

/// Width of the column of controls.
pub(crate) const CONTROLS: f32 = 190.0;
/// Width of the column of a value that is copied, such as a key or a path.
pub(crate) const COPIED: f32 = 280.0;

/// A card of rows.
pub(crate) fn group<R>(ui: &mut Ui, rows: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(TOOLBAR)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(14, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 7.0;
            rows(ui)
        })
        .inner
}

/// The title over a card.
pub(crate) fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).family(theme::bold_family()).color(TEXT));
}

/// A line between two rows of a card.
pub(crate) fn rule(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .hline(rect.x_range(), rect.center().y, Stroke::new(1.0, BORDER));
}

/// One setting: its name and caption on the left, its control in the
/// column on the right.
pub(crate) fn row<R>(
    ui: &mut Ui,
    title: &str,
    help: &str,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    wide_row(ui, title, help, CONTROLS, control)
}

/// [`row`] with a control `width` points wide. The first line of the name
/// and the control share a centre line: the shorter of the two is moved
/// down by half the difference, measured in the previous frame.
pub(crate) fn wide_row<R>(
    ui: &mut Ui,
    title: &str,
    help: &str,
    width: f32,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    named_row(ui, title, help, width, control).1
}

/// [`wide_row`] that also returns where the name was drawn.
fn named_row<R>(
    ui: &mut Ui,
    title: &str,
    help: &str,
    width: f32,
    control: impl FnOnce(&mut Ui) -> R,
) -> (Rect, R) {
    let id = ui.scope_id().with(("row", title));
    let (line, tall): (f32, f32) = ui.data(|data| data.get_temp(id)).unwrap_or_default();
    let (name_down, control_down) = (
        ((tall - line) / 2.0).max(0.0),
        ((line - tall) / 2.0).max(0.0),
    );
    let origin = ui.cursor().min;
    let full = ui.available_width();
    let width = width.min(full * 0.7);
    let names = Rect::from_min_size(
        origin + vec2(0.0, name_down),
        vec2(full - width - 12.0, 0.0),
    );
    let mut left = ui.new_child(
        UiBuilder::new()
            .max_rect(names)
            .layout(Layout::top_down(Align::Min)),
    );
    left.spacing_mut().item_spacing.y = 2.0;
    let name = left.label(RichText::new(title).color(TEXT)).rect;
    if !help.is_empty() {
        left.label(caption(help));
    }
    let controls = Rect::from_min_size(
        pos2(origin.x + full - width, origin.y + control_down),
        vec2(width, 0.0),
    );
    let mut right = ui.new_child(
        UiBuilder::new()
            .max_rect(controls)
            .layout(Layout::top_down(Align::Max)),
    );
    let inner = control(&mut right);
    ui.data_mut(|data| data.insert_temp(id, (name.height(), right.min_rect().height())));
    let bottom = left.min_rect().bottom().max(right.min_rect().bottom());
    ui.allocate_exact_size(vec2(full, bottom - origin.y), Sense::hover());
    (name, inner)
}

/// A setting that is on or off: its name and caption, and a switch at the
/// right edge. Clicking the name flips the switch too.
pub(crate) fn switch_row(ui: &mut Ui, title: &str, help: &str, on: &mut bool) -> Response {
    let (name, mut response) =
        named_row(ui, title, help, 40.0, |ui| widgets::switch(ui, on, title));
    let label = ui.interact(
        name,
        ui.scope_id().with(("switch-name", title)),
        Sense::click(),
    );
    if ui.is_enabled() && label.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response
}

/// A value the row only shows. Text from elsewhere is passed through
/// [`literal`] by the caller.
pub(crate) fn value(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(MUTED)).truncate())
        .on_hover_text(text);
}

/// A named value with a button that copies `full`, which may be longer
/// than the text `shown`.
pub(crate) fn copied(ui: &mut Ui, title: &str, help: &str, shown: &str, full: &str) {
    wide_row(ui, title, help, COPIED, |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let id = ui.make_persistent_id(("copy-value", title));
            let action = format!("Copy {}", title.to_lowercase());
            if Icon::Copy.button(ui, id, &action, true, false).clicked() {
                ui.ctx().copy_text(full.to_owned());
            }
            let shown = literal(shown, false);
            ui.add(egui::Label::new(RichText::new(shown).monospace().color(MUTED)).truncate())
                .on_hover_text(literal(full, false));
        });
    });
}

/// The keys of a shortcut, each on a cap.
pub(crate) fn keys(ui: &mut Ui, names: &[&str]) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for name in names.iter().rev() {
            Frame::new()
                .fill(SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER))
                .corner_radius(5)
                .inner_margin(Margin::symmetric(7, 1))
                .show(ui, |ui| ui.label(RichText::new(*name).small().color(TEXT)));
        }
    });
}

/// A field under its name, as wide as the card.
pub(crate) fn field<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui, Id) -> R) -> R {
    let label = ui.label(RichText::new(title).color(TEXT));
    add(ui, label.id)
}

/// A daemon, a peer, or a conversation in a list: its state as a dot, its
/// name, and what is known of it. `trailing` adds what ends the row, from
/// the right. With `click`, the row is a button of that id. `name` and
/// `detail` are shown as given: text from elsewhere is escaped by the
/// caller.
pub(crate) fn entry<R>(
    ui: &mut Ui,
    health: Option<Health>,
    name: &str,
    detail: &str,
    click: Option<Id>,
    trailing: impl FnOnce(&mut Ui) -> R,
) -> (Option<Response>, R) {
    let height = if detail.is_empty() { 26.0 } else { 36.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let response = click.map(|id| {
        let response = ui.interact(rect, id, Sense::click());
        let enabled = ui.is_enabled();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
        if response.hovered() || response.has_focus() {
            ui.painter()
                .rect_filled(rect.expand2(vec2(6.0, 2.0)), 6.0, HOVER);
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    });
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    let inner = trailing(&mut child);
    let left = match health {
        Some(health) => {
            ui.painter().circle_filled(
                pos2(rect.left() + 6.0, rect.center().y),
                4.0,
                health.color(),
            );
            rect.left() + 20.0
        }
        None => rect.left(),
    };
    let width = (child.min_rect().left() - 8.0 - left).max(0.0);
    let name_text = theme::single_line(ui, name, FontId::proportional(14.0), TEXT, width);
    let painter = ui.painter();
    if detail.is_empty() {
        let y = rect.center().y - name_text.size().y / 2.0;
        painter.galley(pos2(left, y), name_text, TEXT);
    } else {
        painter.galley(pos2(left, rect.top() + 1.0), name_text, TEXT);
        let detail = theme::single_line(ui, detail, FontId::proportional(11.5), MUTED, width);
        painter.galley(pos2(left, rect.bottom() - 16.0), detail, MUTED);
    }
    let _ = Align2::LEFT_CENTER;
    (response, inner)
}
