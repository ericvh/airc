//! Sidebar section disclosures and contextual channel controls.

use egui::{Align2, CursorIcon, FontId, Id, Popup, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};

use crate::icons::{Control, Icon};
use crate::theme::{MUTED, SURFACE, TEXT};

use super::{NavAction, SIDEBAR_ROW_HEIGHT};

pub(crate) const CHANNEL_SECTION: &str = "channel-section";

pub(super) fn channels(
    ui: &mut Ui,
    collapsed: &mut bool,
    filtering: bool,
    online: bool,
) -> Option<NavAction> {
    const BUTTON_WIDTH: f32 = 24.0;
    let id = Id::unique(CHANNEL_SECTION);
    let create = id.with("create");
    let filter = id.with("filter");
    let more = id.with("more");
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), SIDEBAR_ROW_HEIGHT));
    let button = |offset: f32| {
        Rect::from_center_size(
            pos2(
                rect.right() - 3.0 - (offset + 0.5) * BUTTON_WIDTH,
                rect.center().y,
            ),
            vec2(BUTTON_WIDTH, 23.0),
        )
    };
    let menu_open = Popup::is_id_open(ui.ctx(), more.with("popup"));
    let focused = ui.memory(|memory| {
        [id, create, filter, more]
            .into_iter()
            .any(|id| memory.has_focus(id))
    });
    let reveal = focused || menu_open || ui.rect_contains_pointer(rect.intersect(ui.clip_rect()));
    if reveal {
        ui.painter().rect_filled(rect, 5.0, SURFACE);
    }

    let label_rect = Rect::from_min_max(rect.min, pos2(button(2.0).left(), rect.bottom()));
    disclosure(ui, label_rect, id, "Channels", collapsed, filtering, reveal);

    let disabled =
        (!online).then(|| ui.new_child(egui::UiBuilder::new().max_rect(rect).disabled()));
    let network = disabled.as_ref().unwrap_or(ui);
    let control = |id, label, selected| Control {
        id,
        label,
        selected,
        visible: reveal,
    };
    let add = Icon::Plus.control(network, button(2.0), control(create, "New channel", false));
    let find = Icon::FindInList.control(
        ui,
        button(1.0),
        control(filter, "Filter conversations", false),
    );
    let menu = Icon::MoreVertical.control(
        network,
        button(0.0),
        control(more, "Channel options", menu_open),
    );
    let join = Popup::menu(&menu)
        .show(|ui| {
            if Icon::Join.menu_item(ui, "Join a channel").clicked() {
                ui.close();
                return true;
            }
            false
        })
        .is_some_and(|menu| menu.inner);
    if add.clicked() {
        Some(NavAction::Create)
    } else if find.clicked() {
        Some(NavAction::Filter)
    } else if join {
        Some(NavAction::Join)
    } else {
        None
    }
}

pub(super) fn direct(ui: &mut Ui, collapsed: &mut bool, filtering: bool) {
    let id = Id::unique("direct-section");
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), SIDEBAR_ROW_HEIGHT));
    let reveal = ui.memory(|memory| memory.has_focus(id))
        || ui.rect_contains_pointer(rect.intersect(ui.clip_rect()));
    if reveal {
        ui.painter().rect_filled(rect, 5.0, SURFACE);
    }
    disclosure(
        ui,
        rect,
        id,
        "Direct messages",
        collapsed,
        filtering,
        reveal,
    );
}

fn disclosure(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    title: &str,
    collapsed: &mut bool,
    filtering: bool,
    reveal: bool,
) {
    // Filtering temporarily opens the section so matches stay visible.
    let expanded = !*collapsed || filtering;
    let sense = if filtering {
        Sense::hover()
    } else {
        Sense::click()
    };
    let heading = ui.interact(rect, id, sense);
    heading.widget_info(|| WidgetInfo::selected(Role::Button, !filtering, expanded, title));
    let heading = if filtering {
        heading
    } else {
        heading.on_hover_cursor(CursorIcon::PointingHand)
    };
    let color = if reveal { TEXT } else { MUTED };
    let origin = pos2(rect.left() + 14.0, rect.center().y);
    Icon::Disclosure(expanded).paint(ui.painter(), origin, 12.0, color);
    ui.painter().text(
        pos2(rect.left() + 27.0, rect.center().y),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(14.0),
        color,
    );
    if heading.has_focus() {
        ui.painter().rect_stroke(
            rect,
            5.0,
            egui::Stroke::new(1.0, crate::theme::accent()),
            egui::StrokeKind::Inside,
        );
    }
    if heading.clicked() {
        *collapsed = !*collapsed;
        ui.ctx().request_repaint();
    }
}
