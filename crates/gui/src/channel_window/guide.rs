//! The current peer-authored guide and the admin's draft.

use std::time::{Duration, Instant};

use airc_api::api::{
    ChannelGuide, ChannelGuideStatus, Request, Role, UNSET_CHANNEL_GUIDE_REVISION, op,
};
use airc_api::limits::MAX_CHANNEL_GUIDE_BYTES;
use egui::{RichText, TextEdit, Ui};

use crate::dialog::Retry;
use crate::theme::{self, ERROR, caption, code_text, literal, short};
use crate::widgets;

use super::{ChannelAction, Write};

const GUIDE_RETRY: Duration = Duration::from_secs(2);
const GUIDE_WAIT: Duration = Duration::from_secs(30);
const EDITOR: &str = "channel-guide-editor";

#[derive(Default)]
pub(super) struct Guide {
    pub(super) reading: Option<u64>,
    view: Option<Result<ChannelGuide, String>>,
    pending_until: Option<Instant>,
    retry_at: Option<Instant>,
    draft: Option<String>,
    retry: Retry,
}

impl Guide {
    pub(super) fn needs_read(&self, now: Instant) -> bool {
        self.reading.is_none() && (self.view.is_none() || self.retry_at.is_some_and(|at| now >= at))
    }

    pub(super) fn complete(
        &mut self,
        serial: u64,
        result: Result<ChannelGuide, String>,
        now: Instant,
    ) -> Option<Duration> {
        if self.reading != Some(serial) {
            return None;
        }
        self.reading = None;
        let pending = result
            .as_ref()
            .is_ok_and(|view| view.status == ChannelGuideStatus::Pending);
        self.view = Some(result);
        self.retry_at = if pending {
            let until = *self.pending_until.get_or_insert(now + GUIDE_WAIT);
            let retry_at = now + GUIDE_RETRY;
            (retry_at <= until).then_some(retry_at)
        } else {
            self.pending_until = None;
            None
        };
        self.retry_at.map(|at| at.duration_since(now))
    }

    pub(super) fn rows(&mut self, ui: &mut Ui, role: Role) {
        if role != Role::Admin {
            self.draft = None;
            self.retry = Retry::default();
        }
        match self.view.as_ref() {
            None => {
                ui.spinner();
            }
            Some(Err(error)) => {
                ui.label(RichText::new(error).color(ERROR));
            }
            Some(Ok(view)) => {
                ui.label(caption(
                    "Peer-authored conventions shared with this group and its sub-channels.",
                ));
                match view.status {
                    ChannelGuideStatus::Available | ChannelGuideStatus::NoGuide => {
                        self.document(ui, role);
                    }
                    ChannelGuideStatus::Pending => {
                        ui.label("The channel guide is still syncing.");
                    }
                    ChannelGuideStatus::Unknown => {
                        ui.label("This version cannot display the channel guide.");
                    }
                }
            }
        }
    }

    fn document(&mut self, ui: &mut Ui, role: Role) {
        let Some(Ok(view)) = &self.view else {
            return;
        };
        if let Some(revision) = &view.revision {
            for (label, copy, value) in [
                ("Revision", "Copy revision", Some(revision)),
                ("Signed by", "Copy signer", view.author.as_ref()),
                ("Owner", "Copy owner", view.owner.as_ref()),
            ] {
                if let Some(value) = value {
                    ui.horizontal(|ui| {
                        ui.label(caption(label));
                        ui.monospace(literal(short(value), false));
                        widgets::copy_at_end(ui, |ui| ui.scope_id().with(copy), copy, value);
                    });
                }
            }
        }
        if role == Role::Admin
            && let Some(draft) = &mut self.draft
        {
            let mut escaped = |ui: &Ui, input: &dyn egui::TextBuffer, width: f32| {
                let text = code_text(input.as_str());
                let font = egui::TextStyle::Monospace.resolve(ui.style());
                let color = ui.visuals().text_color();
                ui.fonts_mut(|fonts| fonts.layout(text, font, color, width))
            };
            ui.add(
                TextEdit::multiline(draft)
                    .id(egui::Id::unique(EDITOR))
                    .font(egui::TextStyle::Monospace)
                    .desired_width(f32::INFINITY)
                    .desired_rows(8)
                    .layouter(&mut escaped)
                    .hint_text("Channel guide in Markdown"),
            );
            ui.label(caption(format!(
                "{} / {MAX_CHANNEL_GUIDE_BYTES} bytes",
                draft.len()
            )));
        } else if let Some(markdown) = &view.markdown {
            ui.add(egui::Label::new(RichText::new(code_text(markdown)).monospace()).wrap());
        } else {
            ui.label("There is no channel guide.");
        }
    }

    pub(super) fn footer(
        &mut self,
        ui: &mut Ui,
        channel: &str,
        role: Role,
        enabled: bool,
    ) -> Result<Option<ChannelAction>, String> {
        if enabled
            && role == Role::Admin
            && let Some(Ok(view)) = &self.view
            && matches!(
                view.status,
                ChannelGuideStatus::Available | ChannelGuideStatus::NoGuide
            )
        {
            let (markdown, notice) = if let Some(draft) = &self.draft {
                let ready =
                    draft.len() <= MAX_CHANNEL_GUIDE_BYTES && view.markdown.as_ref() != Some(draft);
                if ui
                    .add_enabled(ready, theme::primary("Publish guide"))
                    .clicked()
                {
                    (Some(draft.clone()), "Channel guide published.")
                } else {
                    if ui.button("Cancel edit").clicked() {
                        self.draft = None;
                        return Ok(None);
                    }
                    return Ok(self.reload_button(ui, enabled));
                }
            } else {
                let label = if view.markdown.is_some() {
                    "Edit guide"
                } else {
                    "Write guide"
                };
                if ui.add(theme::primary(label)).clicked() {
                    self.draft = Some(view.markdown.clone().unwrap_or_default());
                    let editor = egui::Id::unique(EDITOR);
                    TextEdit::store_state(
                        ui.ctx(),
                        editor,
                        egui::text_edit::TextEditState::default(),
                    );
                    ui.memory_mut(|memory| memory.request_focus(editor));
                    return Ok(None);
                }
                if ui
                    .add_enabled(view.markdown.is_some(), egui::Button::new("Clear guide"))
                    .clicked()
                {
                    (None, "Channel guide cleared.")
                } else {
                    return Ok(self.reload_button(ui, enabled));
                }
            };
            let request = self
                .retry
                .prepare(Request::ChannelGuideSet(op::ChannelGuideSet {
                    channel: channel.to_owned(),
                    markdown,
                    expected_revision: Some(
                        view.revision
                            .clone()
                            .unwrap_or_else(|| UNSET_CHANNEL_GUIDE_REVISION.to_owned()),
                    ),
                    idem: None,
                }))?;
            return Ok(Some(ChannelAction::Write(
                request,
                Write::Guide {
                    channel: channel.to_owned(),
                    notice,
                },
            )));
        }
        Ok(self.reload_button(ui, enabled))
    }

    fn reload_button(&self, ui: &mut Ui, enabled: bool) -> Option<ChannelAction> {
        let label = if self.draft.is_some() {
            "Discard and reload"
        } else {
            "Reload guide"
        };
        ui.add_enabled(enabled && self.reading.is_none(), egui::Button::new(label))
            .clicked()
            .then_some(ChannelAction::ReloadGuide)
    }
}
