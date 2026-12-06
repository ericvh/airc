//! The conversation side panel uses the same timeline and composer as the main view.

use std::collections::HashMap;

use airc_daemon::api::{HistoryPage, ThreadPage};
use egui::{Align, Id, Layout, RichText, TopBottomPanel, Ui};

use crate::app::Draft;
use crate::daemon::{Stream, ThreadKey};
use crate::icons::Icon;
use crate::timeline::Timeline;
use crate::{composer, message, previews, theme};

pub(crate) struct Thread {
    pub key: ThreadKey,
    pub root: Option<String>,
    pub timeline: Timeline,
    pub error: Option<String>,
    pub focus: bool,
    pub notice: Option<String>,
    newer: bool,
}

pub(crate) enum Action {
    Close,
    Page {
        before: Option<u64>,
        after: Option<u64>,
    },
    Latest,
    Message(message::Action),
    Send,
}

impl Thread {
    pub fn new(stream: Stream, message: String, focus: bool, notice: Option<String>) -> Self {
        Self {
            key: ThreadKey {
                stream,
                message,
                before: None,
                after: None,
            },
            root: None,
            timeline: Timeline::default(),
            error: None,
            focus,
            notice,
            newer: false,
        }
    }

    pub fn accept(&mut self, page: ThreadPage) {
        let initial = self.root.is_none();
        self.root = Some(page.root.id.clone());
        self.newer = page.newer;
        self.error = None;
        self.timeline.accept_with_activity(
            HistoryPage {
                items: std::iter::once(page.root).chain(page.replies).collect(),
                cursor: 0,
                older: page.older,
            },
            page.activity,
        );
        if initial && self.root.as_ref() != Some(&self.key.message) {
            self.timeline.jump_to(self.key.message.clone());
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        names: &HashMap<String, String>,
        draft: Option<&mut Draft>,
        can_write: bool,
        pending: bool,
        cache: &mut previews::Cache,
    ) -> Option<Action> {
        let heading = ui
            .horizontal(|ui| {
                ui.label(RichText::new("Thread").size(18.0).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    Icon::Close
                        .button(ui, Id::new("close-thread"), "Close thread", true, false)
                        .clicked()
                })
                .inner
            })
            .inner;
        if heading {
            return Some(Action::Close);
        }
        if let Some(error) = &self.error {
            ui.label(RichText::new(error).color(theme::WARNING));
        }
        if let Some(draft) = draft {
            let mut send = false;
            TopBottomPanel::bottom("thread-composer")
                .frame(theme::panel(theme::BACKGROUND, 0, 5))
                .show_inside(ui, |ui| {
                    if let Some(error) = &draft.error {
                        ui.label(RichText::new(error).color(theme::ERROR));
                    }
                    let focus = self.focus && can_write && !pending;
                    if focus {
                        self.focus = false;
                    }
                    send = composer::show(
                        ui,
                        draft,
                        can_write && !pending,
                        can_write,
                        "Reply in thread",
                        "This thread is read only.",
                        focus,
                        Id::new("send-thread-reply"),
                    );
                });
            if send {
                return Some(Action::Send);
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
            ui.separator();
            self.timeline
                .show(
                    ui,
                    names,
                    can_write && !pending,
                    Some(previews::View {
                        cache,
                        channel: &self.key.stream.channel,
                    }),
                )
                .map(Action::Message)
        } else if self.error.is_none() {
            ui.spinner();
            None
        } else {
            None
        }
    }
}
