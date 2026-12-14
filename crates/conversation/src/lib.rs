//! Conversation layout and editor gestures common to both frontends.
use egui::{Galley, Key, Modifiers, Ui};
use std::sync::Arc;
/// Inset from the row edge to the avatar.
pub const INSET: f32 = 20.0;
/// Body offset from the left edge.
pub const TEXT_LEFT: f32 = 66.0;
/// The space between a card's frame and its text, left and right together.
pub const CARD_PADDING: f32 = 24.0;

/// Space beside the avatar and inside the insets and optional card frame.
pub fn usable_width(width: f32, card: bool) -> f32 {
    width - TEXT_LEFT - INSET - if card { CARD_PADDING } else { 0.0 }
}

/// Docked threads use all available space. Other rows leave 10% clear on the right.
pub fn text_width(usable: f32, docked_thread: bool) -> f32 {
    let share = if docked_thread { 1.0 } else { 0.9 };
    (usable * share).max(40.0)
}

const AVATAR_OVERSHOOT: f32 = 1.0;
/// Cap height of the author font as a fraction of its size.
const CAP_HEIGHT: f32 = 0.72;
/// Offset of the first line's baseline from the top of the galley.
pub fn baseline(galley: &Galley, size: f32) -> f32 {
    galley
        .rows
        .first()
        .and_then(|row| row.glyphs.first().map(|glyph| row.pos.y + glyph.pos.y))
        .unwrap_or(0.8 * size)
}

/// Vertical offsets of the author line, relative to the top of the row's
/// content. The avatar's top meets the author's cap height and its bottom
/// meets the baseline of the first line of a plain body.
#[derive(Clone, Copy)]
pub struct Header {
    /// Time offset.
    pub at: f32,
    /// Avatar offset.
    pub avatar: f32,
    /// Avatar diameter.
    pub size: f32,
}

impl Header {
    /// Align avatar and time to the first two baselines.
    pub fn measure(
        ui: &Ui,
        author: &Galley,
        at: &Galley,
        author_size: f32,
        time_size: f32,
        line: f32,
        body: egui::TextFormat,
    ) -> Self {
        let size = body.font_id.size;
        let mut probe = egui::text::LayoutJob::default();
        probe.append("x", 0.0, body);
        let probe = ui.painter().layout_job(probe);

        let author_baseline = baseline(author, author_size);
        let avatar = (author_baseline - CAP_HEIGHT * author_size).round();
        let body_baseline = line + baseline(&probe, size);
        // The avatar reaches a point past the top of the name and past
        // the baseline of the text: its round corners make it look shorter
        // than the two lines.
        let size = (body_baseline - avatar).round() + 2.0 * AVATAR_OVERSHOOT;
        Self {
            at: author_baseline - baseline(at, time_size),
            avatar: avatar - AVATAR_OVERSHOOT,
            size,
        }
    }
}

impl Header {
    /// Paint the author and time around an optional status badge.
    pub fn paint(
        self,
        ui: &Ui,
        top: egui::Pos2,
        author: &Arc<Galley>,
        time: &Arc<Galley>,
        badge: f32,
        colors: [egui::Color32; 2],
    ) {
        ui.painter().galley(top, author.clone(), colors[0]);
        ui.painter().galley(
            top + egui::vec2(author.size().x + badge + 8., self.at),
            time.clone(),
            colors[1],
        );
    }
}

/// Consume the send gesture before the text editor inserts a newline.
pub fn submit(ui: &Ui, input_id: egui::Id, enabled: bool, command_sends: bool) -> bool {
    enabled
        && ui.memory(|m| m.has_focus(input_id))
        && ui.input_mut(|i| {
            let mut send = false;
            i.events.retain(|event| {
                let submit = matches!(event, egui::Event::Key {
                                key: Key::Enter, pressed: true, modifiers, ..
                            } if (!command_sends && modifiers.matches_exact(Modifiers::NONE))
                                || modifiers.matches_exact(Modifiers::COMMAND));
                send |= submit;
                !submit
            });
            send
        })
}
