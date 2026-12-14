//! One transient preview per window. No preview participates in row layout.

pub(crate) mod card;
pub(crate) mod local;

use egui::{Context, Id, Response, Ui};
use std::time::Duration;

#[derive(Clone, Default)]
struct Hover {
    target: Option<Id>,
    last: u64,
    due: f64,
    until: f64,
    open: bool,
    dismissed: bool,
    card: Option<(egui::LayerId, egui::Rect)>,
    anchor: Option<egui::Rect>,
}

fn state(ctx: &Context) -> Id {
    Id::unique(("reference-preview", ctx.viewport_id()))
}

#[cfg(test)]
pub(crate) fn popup_rect(ctx: &Context) -> Option<egui::Rect> {
    let id = state(ctx);
    ctx.data(|d| d.get_temp::<Hover>(id))
        .filter(|h| h.open && h.last == ctx.cumulative_pass_nr())?
        .card
        .map(|(_, rect)| rect)
}

fn dismiss(ctx: &Context) {
    let id = state(ctx);
    ctx.data_mut(|d| d.remove::<Hover>(id));
}

pub(crate) enum Layout {
    Card,
    File,
}

pub(crate) fn hover(response: &Response, draw: impl FnOnce(&mut Ui)) {
    hover_menu(response, Layout::Card, draw, |_| {});
}

pub(crate) fn hover_menu(
    response: &Response,
    layout: Layout,
    draw: impl FnOnce(&mut Ui),
    menu: impl FnOnce(&mut Ui),
) {
    if !response.visible() || !response.interact_rect.is_positive() {
        return;
    }
    let ctx = &response.ctx;
    let id = state(ctx);
    let mut explicit = response.has_focus()
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::F10));
    response.context_menu(|ui| {
        if ui.button("Preview").clicked() {
            explicit = true;
            ui.close();
        }
        menu(ui);
    });
    let target = response.id;
    let mut h = ctx.data(|d| d.get_temp::<Hover>(id)).unwrap_or_default();
    let pass = ctx.cumulative_pass_nr();
    let (now, escape, pointer, down, moved) = ctx.input(|i| {
        (
            i.time,
            i.key_pressed(egui::Key::Escape),
            i.pointer.hover_pos(),
            i.pointer.any_down(),
            i.pointer.delta() != egui::Vec2::ZERO,
        )
    });

    if pass > h.last + 1 {
        h = Hover::default();
    }
    // A stationary pointer must not reclaim a target from keyboard
    // navigation. Likewise an old focus must not override pointer movement.
    let focus = response.has_focus();
    let over = response.hovered() || focus;
    let enter =
        response.gained_focus() || (response.hovered() && moved) || (h.target.is_none() && over);
    if explicit || (enter && h.target != Some(target)) {
        let delay = if explicit || response.has_focus() {
            0.
        } else if h.open && now < h.until {
            0.09
        } else {
            0.32
        };
        h = Hover {
            target: Some(target),
            anchor: Some(response.rect),
            due: now + delay,
            ..Hover::default()
        };
    }
    if h.target != Some(target) {
        return;
    }
    h.last = pass;
    let focused = ctx
        .memory(|m| m.focused())
        .and_then(|id| ctx.read_response(id));
    let in_card = h.card.is_some_and(|(layer, rect)| {
        focused.is_some_and(|r| r.layer_id == layer)
            || pointer.is_some_and(|p| rect.contains(p))
            || (down && ctx.input(|i| i.pointer.press_origin().is_some_and(|p| rect.contains(p))))
    });
    if h.open && !over && h.anchor != Some(response.rect) {
        dismiss(ctx);
        return;
    }
    h.anchor = Some(response.rect);
    if !explicit && (escape || response.clicked() || response.context_menu_opened()) {
        h.dismissed = true;
        h.open = false;
    }
    if h.dismissed || (!over && !explicit && !in_card && (!h.open || now >= h.until)) {
        if !over {
            dismiss(ctx);
            return;
        }
    } else if now < h.due {
        ctx.request_repaint_after(Duration::from_secs_f64(h.due - now));
    } else {
        h.open = true;
        let screen = ctx.content_rect();
        let popup = egui::Frame::popup(&ctx.global_style());
        let (width, frame) = match layout {
            Layout::Card => (456_f32, popup.inner_margin(0).corner_radius(10)),
            Layout::File => (620., popup),
        };
        let width = width.min((screen.width() - 32.).max(40.));
        let height =
            (screen.bottom() - response.rect.bottom()).max(response.rect.top() - screen.top());
        let shown = egui::Popup::from_response(response)
            .id(id.with(target))
            .open(true)
            .frame(frame)
            .gap(5.)
            .width(width)
            .show(|ui| {
                ui.set_width(width);
                if matches!(layout, Layout::Card) {
                    ui.spacing_mut().item_spacing.y = 0.;
                }
                // A previous frame may have shown only a loading label or
                // a collapsed footer. Let the area grow to fit new content.
                ui.set_max_height((height - 28.).clamp(60., 560.));
                egui::ScrollArea::vertical().show(ui, draw);
            });
        h.card = shown.map(|s| (s.response.layer_id, s.response.rect));
        if over || explicit || in_card {
            h.until = now + if explicit { 3. } else { 0.35 };
        }
        ctx.request_repaint_after(Duration::from_secs_f64((h.until - now).max(0.01)));
    }
    ctx.data_mut(|d| d.insert_temp(id, h));
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, RawInput, pos2, vec2};

    #[test]
    fn previews_wait_for_dwell_and_escape_requires_reentry() {
        let ctx = Context::default();
        let pointer = Event::PointerMoved(pos2(16., 16.));
        let frame = |time, events| {
            let mut seen = false;
            let mut output = ctx.run_ui(
                RawInput {
                    time: Some(time),
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(pos2(0., 0.), vec2(320., 360.))),
                    ..Default::default()
                },
                |ui| {
                    let response = ui.add_sized([120., 32.], egui::Button::new("Hover"));
                    hover(&response, |ui| {
                        seen = true;
                        ui.label("Details");
                    });
                },
            );
            output.textures_delta.clear();
            seen
        };
        assert!(!frame(0., vec![]));
        assert!(!frame(0.01, vec![pointer.clone()]));
        assert!(!frame(0.3, vec![]));
        assert!(frame(0.34, vec![]));
        assert!(!frame(
            0.35,
            vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE
            }]
        ));
        assert!(!frame(1., vec![]));
        assert!(!frame(1.1, vec![Event::PointerMoved(pos2(300., 320.))]));
        assert!(!frame(1.2, vec![pointer]));
        assert!(frame(1.53, vec![]));
    }

    #[test]
    fn a_stationary_pointer_or_focused_control_keeps_the_preview_open() {
        let ctx = Context::default();
        let frame = |time, events| {
            let mut control = None;
            let mut output = ctx.run_ui(
                RawInput {
                    time: Some(time),
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(pos2(0., 0.), vec2(320., 360.))),
                    ..Default::default()
                },
                |ui| {
                    let response = ui.add_sized([100., 30.], egui::Button::new("Hover"));
                    hover(&response, |ui| {
                        control = Some(ui.link("Open this revision"));
                    });
                },
            );
            output.textures_delta.clear();
            control
        };
        frame(0., vec![]);
        frame(0.01, vec![Event::PointerMoved(pos2(12., 12.))]);
        frame(0.34, vec![]);
        let button = frame(0.36, vec![]).unwrap();
        frame(0.4, vec![Event::PointerMoved(button.rect.center())]);
        let button = frame(1., vec![]).unwrap();
        button.request_focus();
        frame(1.01, vec![Event::PointerMoved(pos2(300., 310.))]);
        assert!(frame(2., vec![]).is_some_and(|control| control.has_focus()));
    }
}
