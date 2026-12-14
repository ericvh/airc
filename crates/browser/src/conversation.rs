//! Only chat text can enter this view.
use super::{Rc, RefCell, View};
use airc_conversation::{Header, INSET, TEXT_LEFT, submit, text_width, usable_width};
use airc_crypto::{Entropy, OsEntropy};
use airc_web::Chat;
use eframe::egui::{self, Color32, FontId, Frame, Panel, RichText, Ui, pos2, vec2};

pub(super) struct Conversation(pub(super) Rc<RefCell<View>>);
const INK: Color32 = Color32::from_rgb(25, 39, 60);
const MUTED: Color32 = Color32::from_rgb(83, 105, 122);
const ACCENT: Color32 = Color32::from_rgb(0, 103, 98);

fn row(ui: &mut Ui, chat: &Chat, own: bool, writer: bool) -> bool {
    let width = ui.available_width();
    let short = chat.author.get(..13).unwrap_or(&chat.author);
    let author = ui.painter().layout_no_wrap(
        if own {
            format!("You · {short}")
        } else {
            short.to_owned()
        },
        FontId::proportional(15.),
        ACCENT,
    );
    let minutes = chat.at_ms / 60_000 % 1440;
    let time = ui.painter().layout_no_wrap(
        format!("{:02}:{:02} UTC", minutes / 60, minutes % 60),
        FontId::proportional(12.),
        MUTED,
    );
    let body = FontId::proportional(16.);
    let metrics = Header::measure(
        ui,
        &author,
        &time,
        15.,
        12.,
        22.,
        egui::TextFormat::simple(body.clone(), INK),
    );
    let (rect, response) = ui.allocate_exact_size(vec2(width, 22.), egui::Sense::hover());
    let top = rect.min + vec2(TEXT_LEFT, 0.);
    let center = rect.min + vec2(INSET, metrics.avatar) + vec2(metrics.size, metrics.size) * 0.5;
    ui.painter()
        .circle_filled(center, metrics.size * 0.5, if own { ACCENT } else { MUTED });
    ui.painter().text(
        center,
        egui::Align2::CENTER_CENTER,
        short.get(5..7).unwrap_or("?"),
        FontId::monospace(13.),
        Color32::WHITE,
    );
    metrics.paint(ui, top, &author, &time, 0., [ACCENT, MUTED]);
    response.on_hover_text(&chat.author);
    let reply = writer
        && ui
            .put(
                egui::Rect::from_min_size(pos2(rect.right() - 58., rect.top()), vec2(52., 22.)),
                egui::Button::new("Reply").frame(false),
            )
            .clicked();
    ui.horizontal_top(|ui| {
        ui.add_space(TEXT_LEFT - ui.spacing().item_spacing.x);
        ui.vertical(|ui| {
            ui.set_max_width(text_width(usable_width(width, false), false));
            if let Some((_, preview)) = &chat.reply {
                ui.label(
                    RichText::new(format!("↳  {preview}"))
                        .color(MUTED)
                        .size(13.),
                );
            }
            ui.add(
                egui::Label::new(RichText::new(&chat.text).font(body).color(INK))
                    .wrap()
                    .selectable(true),
            );
        });
    });
    ui.add_space(12.);
    reply
}

fn compose(ui: &mut Ui, v: &mut View) {
    let ready = !v.busy();
    if v.refused {
        ui.colored_label(
            Color32::DARK_RED,
            "Request refused. Check your role and message size.",
        );
    }
    if let Some(id) = v.reply.clone() {
        ui.horizontal(|ui| {
            if ui
                .add_enabled(ready, egui::Button::new("Cancel reply").small())
                .clicked()
            {
                v.reply = None;
            }
            ui.label(format!("Reply to {}", id.get(..17).unwrap_or(&id)));
        });
    }
    let id = ui.scope_id().with("draft");
    let enter = submit(ui, id, ready, false);
    let mut send = false;
    ui.horizontal(|ui| {
        ui.add_enabled(
            ready,
            egui::TextEdit::multiline(&mut v.draft)
                .id(id)
                .return_key(egui::KeyboardShortcut::new(
                    egui::Modifiers::SHIFT,
                    egui::Key::Enter,
                ))
                .hint_text("Write a message…")
                .desired_width((ui.available_width() - 92.).max(50.))
                .desired_rows(2),
        );
        let enabled =
            ready && !v.draft.trim().is_empty() && v.draft.len() <= airc_web::MAX_TEXT_BYTES;
        let button = egui::Button::new(RichText::new("Send").color(Color32::WHITE))
            .fill(ACCENT)
            .min_size(vec2(72., 36.));
        send = enabled && enter || ui.add_enabled(enabled, button).clicked();
    });
    if send {
        let mut idem = [0; 16];
        if OsEntropy.fill(&mut idem).is_err() || v.post(idem).and_then(|op| v.send(op)).is_none() {
            v.pending = super::Pending::Idle;
            v.refused = true;
        }
        ui.memory_mut(|m| m.request_focus(id));
    }
}

impl eframe::App for Conversation {
    fn persist_egui_memory(&self) -> bool {
        false
    }
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let mut v = self.0.borrow_mut();
        let Some(status) = v.status.clone() else {
            return;
        };
        let frame = Frame::new().fill(Color32::WHITE).inner_margin(14);
        if status.writer {
            Panel::bottom("compose")
                .frame(frame)
                .show(ui, |ui| compose(ui, &mut v));
        }
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            let Some(page) = v.page.as_ref() else {
                ui.spinner();
                return;
            };
            let mut reply = None;
            let mut navigate = None;
            let older = v.before.is_some();
            let ready = !v.busy();
            egui::ScrollArea::vertical()
                .stick_to_bottom(!older)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if page.more
                            && ui
                                .add_enabled(ready, egui::Button::new("Earlier messages"))
                                .clicked()
                        {
                            navigate = Some(page.messages.first().map(|m| m.id.clone()));
                        }
                        if older
                            && ui
                                .add_enabled(ready, egui::Button::new("Back to latest"))
                                .clicked()
                        {
                            navigate = Some(None);
                        }
                    });
                    if page.messages.is_empty() {
                        ui.add_space(30.);
                        ui.vertical_centered(|ui| {
                            ui.heading("No messages yet");
                            ui.label(if status.guest {
                                "New group chat will appear here."
                            } else {
                                "Messages readable by this identity will appear here."
                            });
                        });
                    }
                    for chat in &page.messages {
                        if ui
                            .push_id(&chat.id, |ui| {
                                row(
                                    ui,
                                    chat,
                                    chat.author == status.identity,
                                    status.writer && ready,
                                )
                            })
                            .inner
                        {
                            reply = Some(chat.id.clone());
                        }
                    }
                });
            if let Some(before) = navigate {
                let previous = v.before.clone();
                let read = v.read(before);
                if v.send(read).is_none() {
                    v.before = previous;
                    v.pending = super::Pending::Idle;
                    v.refused = true;
                }
            }
            if reply.is_some() {
                v.reply = reply;
            }
        });
    }
}
