//! The conversation side panel uses the same timeline and composer as the main view.

use std::collections::HashMap;

use airc_api::api::{HistoryPage, ThreadPage};
use egui::{Align, Id, Layout, Panel, RichText, Ui};

use crate::app::Draft;
use crate::daemon::{Stream, ThreadKey};
use crate::icons::Icon;
use crate::timeline::Timeline;
use crate::{composer, message, previews, theme};

const COMPOSER_INSET: i8 = 9;

pub(crate) struct Thread {
    pub key: ThreadKey,
    pub root: Option<String>,
    pub timeline: Timeline,
    pub error: Option<String>,
    pub focus: bool,
    pub activity: Option<String>,
    newer: bool,
    /// Whether the replies of the group thread address this identity.
    /// Absent in direct messages and until the thread is read.
    watched: Option<bool>,
    /// Whether the reader may edit its messages and retract others' as a
    /// moderator, set by the workspace before each frame.
    pub revise: message::Revising,
}

pub(crate) enum Action {
    Close,
    ToggleIgnored,
    Page {
        before: Option<u64>,
        after: Option<u64>,
    },
    Latest,
    /// Watch the thread, or stop.
    Watch(bool),
    Message(message::Action),
    Composer(composer::Action),
}

/// What the reader may do in an open thread.
#[derive(Clone, Copy)]
pub(crate) struct Access<'a> {
    /// Whether the reader may write in the thread's conversation.
    pub can_write: bool,
    /// Whether a write is in progress.
    pub pending: bool,
    /// A settings window currently blocks the message buttons.
    pub toolbar_blocked: bool,
    /// The ignore rules when the app is ready to change them.
    pub ignores: Option<&'a airc_api::api::Ignores>,
}

impl Thread {
    pub fn new(stream: Stream, message: String, focus: bool, activity: Option<String>) -> Self {
        Self {
            key: ThreadKey {
                stream,
                message,
                before: None,
                after: None,
                include_ignored: false,
            },
            root: None,
            timeline: Timeline::default(),
            error: None,
            focus,
            activity,
            newer: false,
            watched: None,
            revise: message::Revising::default(),
        }
    }

    pub fn accept(&mut self, ctx: &egui::Context, page: ThreadPage) {
        // The previous timeline includes the root even before the first reply.
        if !page.newer && self.timeline.advances(page.replies.last()) {
            crate::forge::preview::github::activity(ctx, &self.key.stream);
        }
        let initial = self.root.is_none();
        self.root = Some(page.root.id.clone());
        self.newer = page.newer;
        self.watched = airc_api::text::parse_channel(&self.key.stream.channel)
            .filter(|channel| !channel.is_direct())
            .map(|_| page.watched);
        self.error = None;
        // The pane is the thread: its first message does not count its
        // replies again, and a reply does not point back at it.
        self.timeline.thread_root = self.root.clone();
        let mut activity = page.activity;
        for item in &mut activity {
            if Some(&item.message) == self.root.as_ref() {
                item.replies = 0;
                item.participants.clear();
            }
        }
        self.timeline.accept_with_activity(
            HistoryPage {
                items: std::iter::once(page.root).chain(page.replies).collect(),
                omitted: page.omitted,
                cursor: 0,
                older: page.older,
            },
            activity,
        );
        if initial && self.root.as_ref() != Some(&self.key.message) {
            self.timeline.jump_to(self.key.message.clone());
        }
    }

    /// The loaded group thread's root and whether its replies notify this identity.
    pub fn watch_target(&self) -> Option<(&str, bool)> {
        if self.error.is_some() {
            return None;
        }
        Some((self.root.as_deref()?, self.watched?))
    }

    /// A missing position can be an unread reply in a different thread.
    /// Only advance over consecutive replies on the displayed latest page.
    pub fn read_through(&self, mut position: u64) -> u64 {
        if self.timeline.watched
            && let Some(page) = &self.timeline.page
        {
            for reply in page.items.iter().skip(1) {
                if reply.position > position.saturating_add(1) {
                    break;
                }
                position = position.max(reply.position);
            }
        }
        position
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        names: &HashMap<String, String>,
        people: &crate::mention::People,
        draft: Option<&mut Draft>,
        access: Access<'_>,
        cache: &mut previews::Cache,
    ) -> Option<Action> {
        let Access {
            can_write,
            pending,
            toolbar_blocked,
            ignores,
        } = access;
        let watched = self.watch_target().map(|(_, watched)| watched);
        let heading = ui
            .horizontal(|ui| {
                // In line with the text of the composer below.
                ui.add_space(10.0);
                ui.label(RichText::new("Thread").size(18.0).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if Icon::Close
                        .button(ui, Id::unique("close-thread"), "Close thread", true, false)
                        .clicked()
                    {
                        return Some(Action::Close);
                    }
                    let showing = self.key.include_ignored;
                    if let Some((icon, label)) = self.timeline.ignored_chat_control(showing)
                        && icon
                            .button(ui, Id::unique("thread-ignored"), &label, true, showing)
                            .clicked()
                    {
                        return Some(Action::ToggleIgnored);
                    }
                    let watched = watched?;
                    let (label, hint) = if watched {
                        (
                            RichText::new("Watching").color(theme::accent()),
                            "Replies in this thread notify you. Click to stop.",
                        )
                    } else {
                        (
                            RichText::new("Watch").color(theme::MUTED),
                            "Notify me of replies in this thread. A reply that mentions you notifies you either way.",
                        )
                    };
                    ui.add_enabled(!pending, egui::Button::new(label.size(13.0)).selected(watched))
                        .on_hover_text(hint)
                        .clicked()
                        .then_some(Action::Watch(!watched))
                })
                .inner
            })
            .inner;
        if heading.is_some() {
            return heading;
        }
        if let Some(error) = &self.error {
            ui.label(RichText::new(error).color(theme::WARNING));
        }
        if let Some(draft) = draft {
            let mut action = None;
            Panel::bottom("thread-composer")
                .show_separator_line(false)
                // With the pane's own margin of 10 by 8, the margins of
                // the main composer: 19 by 12.
                .frame(theme::panel(theme::BACKGROUND, COMPOSER_INSET, 4))
                .show(ui, |ui| {
                    let focus = self.focus && can_write && !pending;
                    if focus {
                        self.focus = false;
                    }
                    let writing = composer::Writing {
                        can_write,
                        pending,
                        channel_tasks: false,
                        hint: "Reply in thread",
                        reason: "This thread is read only.",
                    };
                    action = composer::show(
                        ui,
                        draft,
                        people,
                        writing,
                        focus,
                        Id::unique("send-thread-reply"),
                    );
                });
            if let Some(action) = action {
                return Some(Action::Composer(action));
            }
        }
        if let Some(page) = &self.timeline.page {
            let page_action = ui
                .horizontal(|ui| {
                    if page.older
                        && ui.button("Earlier replies").clicked()
                        && let Some(first) = page.items.get(1)
                    {
                        return Some(Action::Page {
                            before: Some(first.position),
                            after: None,
                        });
                    }
                    if self.newer
                        && ui.button("Newer replies").clicked()
                        && let Some(last) = page.items.last()
                    {
                        return Some(Action::Page {
                            before: None,
                            after: Some(last.position),
                        });
                    }
                    if (self.key.before.is_some() || self.key.after.is_some() || self.newer)
                        && ui.button("Latest").clicked()
                    {
                        return Some(Action::Latest);
                    }
                    None
                })
                .inner;
            if page_action.is_some() {
                return page_action;
            }
            ui.add_space(4.0);
            let action = self
                .timeline
                .show(
                    ui,
                    names,
                    message::Permissions {
                        toolbar_blocked,
                        write: can_write && !pending,
                        request_task: can_write && !pending && watched.is_some(),
                        watch: watched.is_some(),
                        unread: true,
                        revising: self.revise,
                        ignores: ignores.map(|list| crate::ignores::InChannel {
                            list,
                            channel: &self.key.stream.channel,
                        }),
                    },
                    COMPOSER_INSET,
                    Some(previews::View {
                        cache,
                        channel: &self.key.stream.channel,
                    }),
                )
                .map(Action::Message);
            self.timeline.watched = self.error.is_none()
                && !self.newer
                && self.key.before.is_none()
                && self.key.after.is_none()
                && self.timeline.at_end;
            action
        } else if self.error.is_none() {
            ui.spinner();
            None
        } else {
            None
        }
    }
}
