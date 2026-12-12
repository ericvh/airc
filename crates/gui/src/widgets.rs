//! Widgets shared by the client's windows: state dots, cards, headings,
//! banners, tags, key boxes, sheets, button rows, and segmented choices.

use egui::{
    Align, Color32, Context, Frame, Id, Layout, Margin, Modal, RichText, Sense, Stroke, Ui, vec2,
};

pub(crate) mod compose;
mod conversation_header;
mod segments;

pub(crate) use conversation_header::{ConversationHeader, HeaderAction};

pub(crate) use segments::{segments, segments_sized};

use crate::icons::Icon;
use crate::theme::{
    self, BORDER, ERROR, HOVER, MUTED, PLACEHOLDER, TEXT, WARNING, accent, literal,
};

/// Paints the bubble of the application's icon over `badge`, in the
/// accent. `airc-bubble.png` is the bubble cut out of `airc-512.png`,
/// without the dark square behind it; its mint pixels are moved to the
/// accent with [`crate::theme::retint`], once per accent change.
pub(crate) fn brand(ui: &Ui, badge: egui::Rect, palette: theme::Palette) {
    let id = Id::unique("application-icon");
    let source = palette.source;
    let texture = ui
        .data(|data| data.get_temp::<(Color32, egui::TextureHandle)>(id))
        .filter(|(made, _)| *made == source)
        .map(|(_, texture)| texture)
        .or_else(|| {
            let bytes = include_bytes!("../assets/icon/airc-bubble.png");
            let mut image = crate::imaging::bundled_png(bytes)?;
            if source != crate::theme::Palette::MINT.source {
                for pixel in image.pixels_mut() {
                    *pixel = crate::theme::retint(*pixel, source);
                }
            }
            let texture =
                ui.ctx()
                    .load_texture("application icon", image, egui::TextureOptions::LINEAR);
            ui.data_mut(|data| data.insert_temp(id, (source, texture.clone())));
            Some(texture)
        });
    match texture {
        Some(texture) => egui::Image::new((texture.id(), badge.size())).paint_at(ui, badge),
        None => {
            ui.painter().rect_filled(badge, 9.0, palette.selected);
            Icon::Brand.paint(ui.painter(), badge.center(), 22.0, palette.on_selected);
        }
    }
}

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
            Self::Good => accent(),
            Self::Waiting => WARNING,
            Self::Failed => ERROR,
            Self::Off => PLACEHOLDER,
        }
    }
}

/// A dot in the colour of a state.
pub(crate) fn dot(ui: &mut Ui, health: Health) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, 9.0), Sense::hover());
    ui.painter()
        .circle_filled(rect.center(), 4.0, health.color());
}

/// Size of the track of a switch.
const TRACK: egui::Vec2 = vec2(30.0, 18.0);

/// A switch followed by its label, for a setting or a filter that takes
/// effect as it changes. Clicking the label also flips it. A choice that
/// qualifies an action, or one item of a list to pick from, stays a checkbox.
pub(crate) fn toggle(ui: &mut Ui, on: &mut bool, label: &str) -> egui::Response {
    const GAP: f32 = 8.0;
    let galley = egui::WidgetText::from(label).into_galley(
        ui,
        None,
        (ui.available_width() - TRACK.x - GAP).max(0.0),
        egui::TextStyle::Body,
    );
    let size = vec2(
        TRACK.x + GAP + galley.size().x,
        TRACK.y.max(galley.size().y),
    );
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let enabled = response.enabled();
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, enabled, *on, label));
    if ui.is_rect_visible(rect) {
        let track = egui::Rect::from_min_size(
            egui::pos2(rect.left(), rect.center().y - TRACK.y / 2.0),
            TRACK,
        );
        paint_switch(ui, &response, track, *on);
        let text = egui::pos2(track.right() + GAP, rect.center().y - galley.size().y / 2.0);
        let colour = if enabled {
            TEXT
        } else {
            TEXT.gamma_multiply(0.45)
        };
        ui.painter().galley(text, galley, colour);
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// A switch alone, for a row that shows the name of its setting itself.
/// `name` is what assistive technology reads.
pub(crate) fn switch(ui: &mut Ui, on: &mut bool, name: &str) -> egui::Response {
    let (rect, mut response) = ui.allocate_exact_size(TRACK, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let enabled = response.enabled();
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, enabled, *on, name));
    if ui.is_rect_visible(rect) {
        paint_switch(ui, &response, rect, *on);
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// The track and knob of a switch in `track`.
fn paint_switch(ui: &Ui, response: &egui::Response, track: egui::Rect, on: bool) {
    let how_on = ui.ctx().animate_bool_responsive(response.id, on);
    let radius = TRACK.y / 2.0;
    let off = if response.hovered() { BORDER } else { HOVER };
    let fade = |color: Color32| {
        if response.enabled() {
            color
        } else {
            color.gamma_multiply(0.45)
        }
    };
    let painter = ui.painter();
    painter.rect_filled(
        track,
        radius,
        fade(off.lerp_to_gamma(theme::accent_surface(), how_on)),
    );
    let knob = egui::pos2(
        egui::lerp((track.left() + radius)..=(track.right() - radius), how_on),
        track.center().y,
    );
    painter.circle_filled(knob, radius - 2.0, fade(Color32::WHITE));
    if response.has_focus() {
        painter.rect_stroke(
            track.expand(2.0),
            radius + 2.0,
            Stroke::new(1.5, accent()),
            egui::StrokeKind::Outside,
        );
    }
}

/// A group of related content on a raised surface.
pub(crate) fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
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
pub(crate) fn heading(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .family(theme::bold_family())
            .size(15.0)
            .color(TEXT),
    );
}

#[derive(Clone, Copy)]
pub(crate) enum Tone {
    Info,
    Warning,
    Error,
}

/// A tinted box for what needs attention: what is wrong or pending, and
/// the action that resolves it.
pub(crate) fn banner<R>(ui: &mut Ui, tone: Tone, add: impl FnOnce(&mut Ui) -> R) -> R {
    let (fill, outline) = match tone {
        Tone::Info => (theme::info_fill(), theme::info_border()),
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

/// A key or token in a bordered box as wide as the column, on `fill`
/// inside `margin`.
pub(crate) fn key_box<R>(
    ui: &mut Ui,
    fill: Color32,
    margin: Margin,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(8)
        .inner_margin(margin)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// A copy button at the right end of the row that copies `value`. `id`
/// names the button from the layout that holds it.
pub(crate) fn copy_at_end(ui: &mut Ui, id: impl FnOnce(&Ui) -> Id, action: &str, value: &str) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if Icon::Copy.button(ui, id(ui), action, true, false).clicked() {
            ui.ctx().copy_text(value.to_owned());
        }
    });
}

/// A short state word on a tinted pill.
pub(crate) fn tag(ui: &mut Ui, text: &str, health: Health) {
    let (fill, color) = match health {
        Health::Good => (theme::selected_fill(), theme::on_selected()),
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

/// A row whose contents are laid out from its right end.
pub(crate) fn trailing<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), add)
            .inner
    })
    .inner
}

/// The buttons of a sheet in a row of their own: from its right end, those
/// `actions` adds, then `cancel`. True when `cancel` was clicked.
pub(crate) fn sheet_buttons(ui: &mut Ui, cancel: &str, actions: impl FnOnce(&mut Ui)) -> bool {
    ui.horizontal(|ui| end_buttons(ui, cancel, actions)).inner
}

/// The buttons of a sheet after what the row already holds: from its right
/// end, those `actions` adds, then `cancel`. True when `cancel` was clicked.
pub(crate) fn end_buttons(ui: &mut Ui, cancel: &str, actions: impl FnOnce(&mut Ui)) -> bool {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        actions(ui);
        ui.button(cancel).clicked()
    })
    .inner
}

/// A sheet over a window, `width` points wide, with the frame of a popup.
pub(crate) fn sheet(
    ctx: &Context,
    id: &str,
    width: f32,
    add: impl FnOnce(&mut Ui),
) -> egui::ModalResponse<()> {
    let id = Id::unique(id);
    Modal::new(id)
        .frame(
            Frame::popup(&ctx.global_style())
                .inner_margin(Margin::same(20))
                .corner_radius(12),
        )
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 10.0;
            add(ui);
        })
}

/// A failure in a tinted box: what did not happen, then the reason.
pub(crate) fn failure(ui: &mut Ui, title: &str, detail: &str) {
    banner(ui, Tone::Error, |ui| {
        ui.label(
            RichText::new(title)
                .family(theme::bold_family())
                .color(ERROR),
        );
        ui.label(RichText::new(literal(detail, true)).small().color(TEXT));
    });
}
