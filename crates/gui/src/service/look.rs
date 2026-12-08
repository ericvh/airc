//! The shapes of the daemon window: cards, state dots, banners, tags, and
//! named facts.

use egui::{
    Align, Color32, FontId, Frame, Id, Layout, Margin, Response, RichText, Sense, Stroke, Ui,
    WidgetInfo, pos2, vec2,
};

use crate::icons::Icon;
use crate::theme::{
    self, ACCENT, BORDER, ERROR, HOVER, MUTED, PLACEHOLDER, TEXT, WARNING, literal,
};

/// Width of the names in a list of facts.
const NAMES: f32 = 118.0;

/// How a daemon, a peer, or a setting stands, as its dot shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Health {
    /// Running, connected, or as saved.
    Good,
    /// Connecting, or changed and not yet in effect.
    Waiting,
    /// Unreachable or failed.
    Failed,
    /// Stopped or offline.
    Off,
}

impl Health {
    pub(crate) fn color(self) -> Color32 {
        match self {
            Self::Good => ACCENT,
            Self::Waiting => WARNING,
            Self::Failed => ERROR,
            Self::Off => PLACEHOLDER,
        }
    }
}

/// A dot in the colour of a state.
pub(super) fn dot(ui: &mut Ui, health: Health) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, 9.0), Sense::hover());
    ui.painter()
        .circle_filled(rect.center(), 4.0, health.color());
}

/// A group of related content on a raised surface.
pub(super) fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(theme::TOOLBAR)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// The heading of a card or a section.
pub(super) fn heading(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .family(theme::bold_family())
            .size(15.0)
            .color(TEXT),
    );
}

#[derive(Clone, Copy)]
pub(super) enum Tone {
    Info,
    Warning,
    Error,
}

/// A tinted box for what needs attention: what is wrong or pending, and
/// the action that resolves it.
pub(super) fn banner<R>(ui: &mut Ui, tone: Tone, add: impl FnOnce(&mut Ui) -> R) -> R {
    let (fill, outline) = match tone {
        Tone::Info => (theme::ACTIONS, theme::ACTIONS_BORDER),
        Tone::Warning => (
            Color32::from_rgb(56, 45, 31),
            Color32::from_rgb(130, 104, 72),
        ),
        Tone::Error => (
            Color32::from_rgb(52, 32, 36),
            Color32::from_rgb(110, 68, 75),
        ),
    };
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, outline))
        .corner_radius(8)
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 3.0;
            add(ui)
        })
        .inner
}

/// A short state word on a tinted pill.
pub(super) fn tag(ui: &mut Ui, text: &str, health: Health) {
    let (fill, color) = match health {
        Health::Good => (theme::SELECTED, ACCENT),
        Health::Waiting => (Color32::from_rgb(64, 50, 33), WARNING),
        Health::Failed => (Color32::from_rgb(64, 36, 41), ERROR),
        Health::Off => (HOVER, MUTED),
    };
    Frame::new()
        .fill(fill)
        .corner_radius(99)
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| ui.label(RichText::new(text).small().color(color)));
}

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
            ACCENT,
        );
    }
    response.clicked()
}
