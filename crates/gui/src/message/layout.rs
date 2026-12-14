//! A row's cached layout: building it, marking the parts a change of
//! names, clock, original, saved mark, or activity makes stale, and
//! rebuilding only those parts.

use std::collections::{HashMap, HashSet};

use airc_api::api::{Message, MessageActivity};
use egui::Ui;
use jiff::tz::TimeZone;

use super::activity::Activity;
use super::body::BodyLayout;
use super::kind::{Kind, RowStyle};
use super::mention::Mention;
use super::quote::Quote;
use super::{
    CARD_HEIGHT, EDITED_HEIGHT, REFERENCE_HEIGHT, Reference, Row, SAVED_HEIGHT, TEXT_LEFT, details,
    header_layout, saved_layout, text_width, usable_width,
};
use crate::previews;
use crate::typography::Typography;

#[derive(Default, Eq, PartialEq)]
pub(super) struct StaleLayout {
    pub body: bool,
    pub header: bool,
    pub activity: bool,
    pub quote: bool,
    pub saved: bool,
}

#[derive(Clone, Copy)]
pub(crate) enum LayoutUpdate<'a> {
    Names {
        before: &'a HashMap<String, String>,
        after: &'a HashMap<String, String>,
    },
    Clock,
    Original(&'a crate::forward::Key),
    Saved(&'a HashSet<String>),
    /// The forge settings of a channel or sub-channel changed.
    Forge,
}

#[derive(Clone, Copy)]
pub(crate) struct RowLayout<'a> {
    pub channel: Option<&'a str>,
    pub width: f32,
    pub docked_thread: bool,
    pub fence_width: f32,
    pub max_fence_height: f32,
    pub continued: bool,
    pub zone: &'a TimeZone,
    pub lease: Option<&'a super::Lease>,
    pub prior_syntax: Option<&'a crate::syntax::Plan>,
}

impl Row {
    /// Width of a fence starting at the message text and ending at or
    /// before the composer edge.
    pub(crate) fn fence_width(pane_width: f32, composer_inset: i8) -> f32 {
        (pane_width * 0.9)
            .min(pane_width - TEXT_LEFT - f32::from(composer_inset))
            .floor()
            .max(0.0)
    }

    pub(crate) fn estimated_attachment_height(message: &Message, width: f32) -> f32 {
        if message.attachments.is_empty() {
            return 0.0;
        }
        let style = Kind::of(message).presentation().style;
        previews::estimated_height(
            &message.attachments,
            usable_width(width, matches!(style, RowStyle::Card)),
        )
    }

    /// Width the body text wraps at.
    #[cfg(test)]
    pub(crate) fn wrap_width(&self) -> f32 {
        self.body.width
    }

    #[cfg(test)]
    pub(crate) fn body_galley(&self) -> &std::sync::Arc<egui::Galley> {
        self.body.first_galley()
    }

    pub(crate) fn layout(
        ui: &Ui,
        message: &Message,
        name: Option<&str>,
        names: &HashMap<String, String>,
        layout: RowLayout<'_>,
    ) -> Self {
        let kind = Kind::of(message);
        let presentation = kind.presentation();
        let typography = Typography::get(ui.ctx());
        let (author, at, header) = header_layout(ui, message, name, &typography, layout);
        let reference = (message.refers_to.is_some() || message.notice.is_some()).then(|| {
            layout
                .lease
                .map_or_else(|| kind.reference(), |l| Reference::Lease(l.jump))
        });
        let card = matches!(presentation.style, RowStyle::Card);
        let usable = usable_width(layout.width, card);
        let text_width = text_width(usable, layout.docked_thread);
        let mention = Mention::read(ui.ctx(), layout.channel, message);
        let body = BodyLayout::new(
            ui,
            message,
            names,
            &typography,
            layout,
            text_width,
            mention.as_ref(),
        );
        let attachments = previews::Layout::new(ui, &message.attachments, usable);
        let quote = message
            .forwarded
            .as_ref()
            .map(|original| Quote::layout(ui, original, text_width, &typography));
        let saved = saved_layout(ui, message, &typography, layout.zone);
        let countdown = (message.retraction.is_none())
            .then(|| crate::countdown::read(&message.text))
            .flatten()
            .map(|(at_ms, _)| at_ms);
        let height = mention
            .as_ref()
            .map_or(body.height, |m| m.height(body.height, &typography))
            + if saved.is_some() { SAVED_HEIGHT } else { 0.0 }
            + quote.as_ref().map_or(0.0, Quote::height)
            + attachments.height
            + typography.below()
            + if layout.continued {
                typography.above()
            } else {
                typography.above_group() + typography.author_line()
            }
            + if card {
                CARD_HEIGHT
            } else if matches!(presentation.style, RowStyle::Labelled) {
                super::label_height(&typography)
            } else {
                0.0
            }
            + if matches!(reference, Some(Reference::Footer(_))) {
                REFERENCE_HEIGHT
            } else {
                0.0
            }
            + if message.edited.is_some() {
                EDITED_HEIGHT
            } else {
                0.0
            }
            + if countdown.is_some() {
                EDITED_HEIGHT
            } else {
                0.0
            }
            + if layout.continued && matches!(presentation.style, RowStyle::Event) {
                17.0
            } else {
                0.0
            };

        Self {
            kind,
            presentation,
            lease: layout.lease.cloned().map(Box::new),
            mention,
            author,
            at,
            body,
            stale: StaleLayout::default(),
            name: name.map(str::to_owned),
            header,
            reference,
            height,
            activity: None,
            attachments,
            quote,
            saved,
            edited: message.edited.is_some(),
            countdown,
        }
    }

    pub(crate) fn set_activity(
        &mut self,
        activity: Option<&MessageActivity>,
        names: &HashMap<String, String>,
    ) {
        self.height -= self.activity.as_ref().map_or(0.0, Activity::height);
        self.activity = activity.map(|activity| Activity::new(activity, names));
        self.height += self.activity.as_ref().map_or(0.0, Activity::height);
    }

    pub(crate) fn mark_activity_changed(&mut self) {
        self.stale.activity = true;
    }

    pub(crate) fn mark_layout(
        &mut self,
        message: &Message,
        activity: Option<&MessageActivity>,
        update: LayoutUpdate<'_>,
    ) {
        match update {
            LayoutUpdate::Names { before, after } => {
                let changed = |id: &str| before.get(id) != after.get(id);
                self.stale.header |= changed(&message.author);
                self.stale.body |= self.kind == Kind::Mention
                    || if self.kind.uses_markdown() {
                        message.mentions.iter().any(|id| changed(id))
                    } else {
                        self.kind == Kind::Membership
                            && details::membership_subject(&message.text)
                                .is_some_and(|(_, id)| changed(id))
                            || self.kind == Kind::Retracted
                                && message
                                    .retraction
                                    .as_ref()
                                    .is_some_and(|retraction| changed(&retraction.by))
                    };
                self.stale.activity |= activity.is_some_and(|activity| {
                    activity
                        .participants
                        .iter()
                        .chain(
                            activity
                                .reactions
                                .iter()
                                .flat_map(|reaction| &reaction.reactors),
                        )
                        .any(|id| changed(id))
                });
            }
            LayoutUpdate::Clock => self.stale.header = true,
            LayoutUpdate::Original(key) => {
                self.stale.quote |= message
                    .forwarded
                    .as_ref()
                    .is_some_and(|original| original.channel == key.0 && original.message == key.1);
            }
            LayoutUpdate::Saved(changed) => self.stale.saved |= changed.contains(&message.id),
            LayoutUpdate::Forge => {
                self.stale.body |= self.kind.uses_markdown() || self.kind == Kind::Mention
            }
        }
    }

    /// Refreshes the affected parts while keeping their previous measurements
    /// until the timeline can correct the scroll anchor.
    pub(crate) fn refresh_layout(
        &mut self,
        ui: &Ui,
        message: &Message,
        names: &HashMap<String, String>,
        layout: RowLayout<'_>,
        activity: Option<&MessageActivity>,
    ) -> bool {
        let changed = std::mem::take(&mut self.stale);
        let mention = Mention::read(ui.ctx(), layout.channel, message);
        let body_changed = changed.body
            || self.body.syntax.changed()
            || self.lease.as_deref() != layout.lease
            || self.mention != mention
            || (mention.is_some() && self.body.needs_fit(layout.max_fence_height));
        let height = self.height;
        if !body_changed {
            self.height += self.body.fit_fences(layout.max_fence_height);
        }
        if changed == StaleLayout::default() && !body_changed {
            return height != self.height;
        }
        let typography = Typography::get(ui.ctx());
        let text_width = self.body.width;
        if body_changed {
            let layout = RowLayout {
                prior_syntax: (self.mention == mention).then_some(&self.body.syntax),
                ..layout
            };
            let body = BodyLayout::new(
                ui,
                message,
                names,
                &typography,
                layout,
                text_width,
                mention.as_ref(),
            );
            self.height += mention
                .as_ref()
                .map_or(body.height, |m| m.height(body.height, &typography))
                - self.mention.as_ref().map_or(self.body.height, |m| {
                    m.height(self.body.height, &typography)
                });
            self.lease = layout.lease.cloned().map(Box::new);
            self.mention = mention;
            self.body = body;
        }
        if changed.header {
            let name = names.get(&message.author).map(String::as_str);
            (self.author, self.at, self.header) =
                header_layout(ui, message, name, &typography, layout);
            self.name = name.map(str::to_owned);
        }
        if changed.activity {
            self.set_activity(activity, names);
        }
        if changed.quote {
            self.height -= self.quote.as_ref().map_or(0.0, Quote::height);
            self.quote = message
                .forwarded
                .as_ref()
                .map(|original| Quote::layout(ui, original, text_width, &typography));
            self.height += self.quote.as_ref().map_or(0.0, Quote::height);
        }
        if changed.saved {
            let saved = saved_layout(ui, message, &typography, layout.zone);
            self.height +=
                SAVED_HEIGHT * (f32::from(saved.is_some()) - f32::from(self.saved.is_some()));
            self.saved = saved;
        }
        height != self.height
    }

    /// Drops the link to the entry this one refers to, when `drop` is set.
    pub(crate) fn without_reference(mut self, drop: bool) -> Self {
        if drop && matches!(self.reference.take(), Some(Reference::Footer(_))) {
            self.height -= REFERENCE_HEIGHT;
        }
        self
    }

    pub(crate) fn fit_previews(
        &mut self,
        message: &Message,
        view: &previews::View<'_>,
        visible_frame: Option<u64>,
    ) -> bool {
        let change = self.attachments.fit(message, view, visible_frame);
        self.height += change;
        change != 0.0
    }
}
