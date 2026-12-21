//! Category counts span every page of the current view, before filtering.
use super::{Event, Inspector, MessageKind, View};
use crate::theme::{self, TEXT};
use egui::{Color32, FontId, Sense, Ui, pos2, vec2};

/// Activity categories keep the same colours across appearance changes.
pub(super) const SWATCHES: [Color32; 6] = [
    Color32::from_rgb(101, 151, 255),
    Color32::from_rgb(32, 206, 132),
    Color32::from_rgb(255, 181, 55),
    Color32::from_rgb(206, 128, 247),
    Color32::from_rgb(69, 207, 228),
    Color32::from_rgb(156, 164, 186),
];

pub(super) fn highlight(fill: Color32) -> Color32 {
    fill.lerp_to_gamma(Color32::WHITE, 0.34)
}

#[test]
fn activity_blocks_stand_out_from_empty_slots_and_the_board() {
    for fill in SWATCHES {
        let mark = highlight(fill);
        for background in [theme::SURFACE, theme::BACKGROUND] {
            assert!(theme::contrast(fill, background) >= 3.0);
            assert!(theme::contrast(mark, background) >= 3.0);
        }
        assert!(theme::luminance(mark) > theme::luminance(fill));
    }
}

impl View {
    pub(super) fn legend(self) -> &'static [&'static str] {
        match self {
            Self::Messages => &["Chat", "Task", "Reaction", "Status", "Forward", "Other"],
            Self::Journal => &["Received", "Envelope", "Policy", "Other"],
            Self::Queue | Self::Exchange => &["Envelopes", "Sync", "Fetch", "Other"],
        }
    }
    pub(super) fn category(self, event: &Event) -> usize {
        use MessageKind as K;
        match event {
            Event::Recorded { kind, .. } if self == Self::Messages => match kind {
                Some(K::Chat) => 0,
                Some(K::Request | K::Progress | K::Result | K::Cancel) => 1,
                Some(K::Reaction) => 2,
                Some(K::Status) => 3,
                Some(K::Forward) => 4,
                _ => 5,
            },
            Event::Recorded {
                record, received, ..
            } => match record.as_str() {
                "envelope" => usize::from(received.is_none()),
                "retention" | "subscription" | "renewal" => 2,
                _ => 3,
            },
            Event::Received(p) | Event::Sending(p) => match p.frame.as_str() {
                "envelopes" => 0,
                "sync" => 1,
                "fetch" => 2,
                _ => 3,
            },
            Event::Finished { .. } => 3,
        }
    }
}

#[derive(Default)]
pub(super) struct Legend {
    pub(super) counts: [usize; SWATCHES.len()],
    hidden: [bool; SWATCHES.len()],
}

impl Legend {
    pub(super) fn filtered(&self) -> bool {
        self.hidden.contains(&true)
    }

    pub(super) fn matches(&self, view: View, event: &Event) -> bool {
        !self.hidden[view.category(event)]
    }

    fn choose(&mut self, category: Option<usize>, shift: bool, view: View) {
        let hidden = &mut self.hidden[..view.legend().len()];
        let Some(i) = category else {
            hidden.fill(false);
            return;
        };
        if shift {
            hidden[i] = !hidden[i];
            if !hidden.contains(&false) {
                hidden.fill(false);
            }
        } else {
            let only = !hidden[i] && hidden.iter().filter(|&&h| !h).count() == 1;
            hidden.fill(!only);
            hidden[i] = false;
        }
    }
}

impl Inspector {
    /// Prune only the displayed sequences. Keep the full cross-links and
    /// send outcomes so that following an event can reveal its target.
    pub(super) fn filter_index(&mut self) {
        self.legend.counts.fill(0);
        let problem = self.problems && matches!(self.view, View::Queue | View::Exchange);
        let at = self.at();
        let slow_after = self.slow_after_ms;
        let is_problem = |seq, event: &airc_api::api::DaemonEvent| {
            matches!(event.event, Event::Sending(_))
                && self.index.finished.get(&seq).map_or_else(
                    || at.saturating_sub(event.at_ms) >= slow_after,
                    |&(_, success)| !success,
                )
        };
        let mut keep = |&seq: &u64| {
            let event = self.data.get(seq).expect("indexed event");
            if problem && !is_problem(seq, event) {
                return false;
            }
            let i = self.view.category(&event.event);
            self.legend.counts[i] += 1;
            !self.legend.hidden[i]
        };
        match self.view {
            View::Messages => self.index.messages.retain(keep),
            View::Journal => self.index.journal.retain(keep),
            View::Queue => {
                for (id, peer) in &mut self.index.peers {
                    if self.lane.is_none() || *id == self.peer {
                        peer.pending.retain(&mut keep);
                    }
                }
            }
            View::Exchange => {
                for (id, peer) in &mut self.index.peers {
                    if !self.peer.is_empty() && id != &self.peer {
                        continue;
                    }
                    if self.lane != Some(true) {
                        peer.outgoing.retain(&mut keep);
                    }
                    if self.lane != Some(false) {
                        peer.incoming.retain(&mut keep);
                    }
                }
            }
        }
    }

    pub(super) fn choose_category(&mut self, category: Option<usize>, shift: bool) {
        self.legend.choose(category, shift, self.view);
        self.position = Default::default();
        self.queue_page = 0;
        self.reindex();
    }

    pub(super) fn legend_row(&mut self, ui: &mut Ui) {
        let filtered = self.legend.filtered();
        let mut clicked = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(2., 3.);
            if legend_button(ui, "All", None, !filtered, false).clicked() {
                clicked = Some(None);
            }
            for (i, name) in self.view.legend().iter().enumerate() {
                let hidden = self.legend.hidden[i];
                let label = format!("{name} {}", self.legend.counts[i]);
                let response =
                    legend_button(ui, &label, Some(SWATCHES[i]), filtered && !hidden, hidden);
                if response.clicked() {
                    clicked = Some(Some(i));
                }
            }
        });
        if let Some(category) = clicked {
            self.choose_category(category, ui.input(|input| input.modifiers.shift));
            ui.ctx().request_repaint();
        }
    }
}

/// Keep a swatch, its name and its count together when the legend wraps.
fn legend_button(
    ui: &mut Ui,
    label: &str,
    colour: Option<Color32>,
    selected: bool,
    hidden: bool,
) -> egui::Response {
    let ink = if selected { TEXT } else { theme::MUTED };
    let text = ui
        .painter()
        .layout_no_wrap(label.to_owned(), FontId::proportional(12.), ink);
    let inset = if colour.is_some() { 17. } else { 7. };
    let padding = if colour.is_some() { 4. } else { 7. };
    let (rect, response) =
        ui.allocate_exact_size(vec2(inset + text.size().x + padding, 24.), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    let painter = ui.painter();
    if selected || response.hovered() || response.has_focus() {
        painter.rect_filled(
            rect,
            6.,
            if selected {
                theme::selected_fill()
            } else {
                theme::HOVER
            },
        );
    }
    if let Some(color) = colour {
        let square =
            egui::Rect::from_center_size(pos2(rect.left() + 8.5, rect.center().y), vec2(9., 9.));
        if hidden {
            painter.rect_stroke(square, 2., (1.25, color), egui::StrokeKind::Inside);
        } else {
            painter.rect_filled(square, 2., color);
        }
    }
    painter.galley(
        pos2(rect.left() + inset, rect.center().y - text.size().y / 2.),
        text,
        ink,
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(if colour.is_some() {
            "Click to isolate or reset · Shift-click to show or hide"
        } else {
            "Show all categories"
        })
}
