//! The signed notice stays in the main stream. Only its displayed body
//! comes from the cited sub-channel, under the current viewer's ignores.

use super::{REFERENCE_HEIGHT, inline_link};
use crate::{
    reference::local::{Key, Value},
    theme,
    typography::Typography,
};
use airc_api::api::{Message, MessageKind};
use egui::{Context, Id, Pos2, Rect, RichText, Ui, vec2};

#[derive(PartialEq, Eq)]
pub(super) struct Mention {
    key: Key,
    value: Value,
    expanded: bool,
}

impl Mention {
    pub fn read(ctx: &Context, channel: Option<&str>, notice: &Message) -> Option<Self> {
        if notice.kind != MessageKind::SubMention || notice.ignored {
            return None;
        }
        let sub = notice.sub.as_ref()?;
        let key = Key::new(channel?, notice.refers_to.as_ref()?, false);
        let value = match key.value(ctx) {
            Value::Message(m, _)
                if m.author != notice.author
                    || m.sub.as_ref() != Some(sub)
                    || m.ignored
                    || !matches!(
                        m.kind,
                        MessageKind::Chat | MessageKind::Retracted | MessageKind::Forward
                    ) =>
            {
                Value::Unavailable
            }
            v => v,
        };
        let expanded_id = Self::id(&key).with(crate::reference::local::generation(ctx));
        let expanded = ctx.data(|d| d.get_temp(expanded_id)).unwrap_or(false);
        Some(Self {
            key,
            value,
            expanded,
        })
    }
    fn id(key: &Key) -> Id {
        Id::unique(("expanded-mention", key))
    }
    pub fn source(&self) -> Option<&Message> {
        match &self.value {
            Value::Message(m, _) => Some(m),
            _ => None,
        }
    }
    pub fn fallback(&self) -> &'static str {
        match self.value {
            Value::Missing => "Message isn’t stored locally.",
            Value::Pending => "Looking up message…",
            _ => "Message unavailable",
        }
    }
    fn control(&self, height: f32, t: &Typography) -> Option<&'static str> {
        if self.value == Value::Missing {
            Some("Load message")
        } else if height > 6. * t.leading() + 1. {
            Some(if self.expanded {
                "Show less"
            } else {
                "Show more"
            })
        } else {
            None
        }
    }
    pub fn visible(&self, height: f32, t: &Typography) -> f32 {
        if !self.expanded && height > 6. * t.leading() + 1. {
            6. * t.leading()
        } else {
            height
        }
    }
    pub fn height(&self, height: f32, t: &Typography) -> f32 {
        self.visible(height, t)
            + if self.control(height, t).is_some() {
                REFERENCE_HEIGHT
            } else {
                0.
            }
    }
    pub fn footer(&self, ui: &mut Ui, start: Pos2, height: f32, t: &Typography) {
        self.key.want(ui.ctx());
        if let Some(label) = self.control(height, t) {
            let rect = Rect::from_min_size(
                start + vec2(0., self.visible(height, t)),
                vec2(120., REFERENCE_HEIGHT),
            );
            if inline_link(
                ui,
                rect,
                RichText::new(label).small().color(theme::accent()),
                None,
            )
            .clicked()
            {
                if self.value == Value::Missing {
                    self.key.load(ui.ctx());
                } else {
                    let expanded_id =
                        Self::id(&self.key).with(crate::reference::local::generation(ui.ctx()));
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(expanded_id, !self.expanded));
                    ui.ctx().request_repaint();
                }
            }
        }
    }
}
