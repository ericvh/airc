//! The account panes of the settings window: how others see this
//! identity, its status, and the keys and contact token others need.

use airc_api::api::{self, Request, StatusText};
use egui::{Align, Layout, RichText, Sense, TextEdit, TextureHandle, Ui, pos2, vec2};

use crate::daemon::Workspace;
use crate::icons::Icon;
use crate::people;
use crate::preferences::Preferences;
use crate::settings_window::rows::{copied, field, group, row, rule, wide_row};
use crate::theme::{BORDER, ERROR, HOVER, MUTED, SURFACE, TEXT, accent, caption, primary, short};

const AVATAR: f32 = 56.0;

mod form;

pub(crate) use form::ProfilePane;
use form::{ClearAfter, PRESETS, Picture};

/// What an account pane or a preference asks of the application.
pub(crate) enum ProfileAction {
    Submit(Request),
    PickPicture,
    Preferences(Preferences),
}

impl ProfilePane {
    /// The result of the last write, or why it failed.
    pub(crate) fn message(&self, ui: &mut Ui) {
        if let Some(error) = &self.error {
            ui.label(RichText::new(error).color(ERROR));
        } else if let Some(notice) = &self.notice {
            ui.label(RichText::new(notice).color(accent()));
        }
    }

    /// Forgets the result of the last write.
    pub(crate) fn clear_message(&mut self) {
        self.error = None;
        self.notice = None;
    }

    /// The Profile pane: the picture, the display name, and the
    /// description.
    pub(crate) fn profile(
        &mut self,
        ui: &mut Ui,
        workspace: &Workspace,
        face: Option<&TextureHandle>,
        pending: bool,
    ) -> Option<ProfileAction> {
        let mut action = None;
        group(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(AVATAR, AVATAR), Sense::hover());
                let face = match &self.picture {
                    Picture::Unchanged => face,
                    Picture::New(_, texture) => Some(texture),
                    Picture::Removed => None,
                };
                let name = self.name.trim();
                people::paint(
                    ui,
                    rect,
                    face,
                    &workspace.identity.identity,
                    (!name.is_empty()).then_some(name),
                );
                // The picture's buttons end the row, level with its middle.
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let enabled = !pending && !self.preparing;
                    let has_picture = match &self.picture {
                        Picture::Unchanged => workspace
                            .profile
                            .card
                            .as_ref()
                            .is_some_and(|card| card.avatar.is_some()),
                        Picture::New(..) => true,
                        Picture::Removed => false,
                    };
                    if ui
                        .add_enabled(enabled, egui::Button::new("Choose picture…"))
                        .clicked()
                    {
                        action = Some(ProfileAction::PickPicture);
                    }
                    if has_picture
                        && ui
                            .add_enabled(enabled, egui::Button::new("Remove"))
                            .clicked()
                    {
                        self.picture = Picture::Removed;
                    }
                    if self.preparing {
                        ui.spinner();
                    }
                });
            });
        });
        group(ui, |ui| {
            field(ui, "Display name", |ui, label| {
                ui.add(
                    TextEdit::singleline(&mut self.name)
                        .hint_text("How others see you")
                        .char_limit(64)
                        .desired_width(f32::INFINITY),
                )
                .labelled_by(label);
            });
            rule(ui);
            field(ui, "About", |ui, label| {
                ui.add(
                    TextEdit::multiline(&mut self.about)
                        .hint_text("What you work on (optional)")
                        .desired_rows(3)
                        .char_limit(1024)
                        .desired_width(f32::INFINITY),
                )
                .labelled_by(label);
            });
        });
        ui.label(caption(
            "Published to every channel you’re in and to channels you join later. \
             Names are not unique, so others also see your identity.",
        ));
        action
    }

    /// The buttons of the Profile pane, from the right.
    pub(crate) fn profile_footer(
        &self,
        ui: &mut Ui,
        workspace: &Workspace,
        pending: bool,
    ) -> Option<ProfileAction> {
        let card = self.card(workspace);
        let changed = workspace.profile.card.as_ref() != Some(&card);
        let valid = !card.display_name.is_empty() && card.display_name.len() <= 64;
        let busy = pending || self.preparing;
        let save = ui
            .add_enabled(valid && changed && !busy, primary("Save profile"))
            .clicked();
        if pending {
            ui.spinner();
        }
        save.then_some(ProfileAction::Submit(Request::ProfileSet { card }))
    }

    /// The Status pane: an emoji and a line of text, when they clear, and
    /// suggestions.
    pub(crate) fn status(&mut self, ui: &mut Ui) {
        group(ui, |ui| {
            ui.horizontal(|ui| {
                // As tall as the text field beside it.
                let height = ui.spacing().interact_size.y;
                let (rect, response) =
                    ui.allocate_exact_size(vec2(height + 4.0, height), Sense::click());
                let fill = if response.hovered() { HOVER } else { SURFACE };
                ui.painter().rect_filled(rect, 7.0, fill);
                ui.painter().rect_stroke(
                    rect,
                    7.0,
                    egui::Stroke::new(1.0_f32, BORDER),
                    egui::StrokeKind::Inside,
                );
                match &self.emoji {
                    Some(emoji) => crate::emoji::paint(
                        ui,
                        egui::Rect::from_center_size(rect.center(), vec2(18.0, 18.0)),
                        emoji,
                        TEXT,
                    ),
                    None => Icon::React.paint(ui.painter(), rect.center(), 17.0, MUTED),
                }
                let response = response
                    .on_hover_text("Choose an emoji")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if let Some(emoji) = crate::emoji::picker(&response) {
                    self.emoji = Some(emoji);
                }
                ui.add(
                    TextEdit::singleline(&mut self.status)
                        .hint_text("What’s your status?")
                        .char_limit(128)
                        .desired_width(f32::INFINITY),
                );
            });
            rule(ui);
            row(ui, "Clear after", "", |ui| {
                egui::ComboBox::from_id_salt("status-clear-after")
                    .selected_text(self.clear_after.label())
                    .show_ui(ui, |ui| {
                        for choice in ClearAfter::ALL {
                            ui.selectable_value(&mut self.clear_after, choice, choice.label());
                        }
                    });
            });
        });
        crate::settings_window::rows::title(ui, "Suggestions");
        group(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (emoji, text, clear_after) in PRESETS {
                let (rect, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
                if response.hovered() {
                    ui.painter()
                        .rect_filled(rect.expand2(vec2(6.0, 0.0)), 6.0, HOVER);
                }
                crate::emoji::paint(
                    ui,
                    egui::Rect::from_min_size(
                        pos2(rect.left(), rect.center().y - 10.0),
                        vec2(20.0, 20.0),
                    ),
                    emoji,
                    TEXT,
                );
                ui.painter().text(
                    pos2(rect.left() + 30.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    text,
                    egui::FontId::proportional(14.0),
                    TEXT,
                );
                ui.painter().text(
                    pos2(rect.right(), rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    clear_after.label(),
                    egui::FontId::proportional(12.0),
                    MUTED,
                );
                if response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.emoji = Some(emoji.to_owned());
                    text.clone_into(&mut self.status);
                    self.clear_after = clear_after;
                }
            }
        });
        ui.label(caption(
            "Shown beside your name in every channel. It does not show whether you are online.",
        ));
    }

    /// The buttons of the Status pane, from the right.
    pub(crate) fn status_footer(
        &mut self,
        ui: &mut Ui,
        workspace: &Workspace,
        pending: bool,
    ) -> Option<ProfileAction> {
        let mut action = None;
        let status = StatusText {
            emoji: self.emoji.clone(),
            text: self.status.trim().to_owned(),
            until_ms: self.clear_after.until_ms(),
        };
        let idle = !pending && !self.preparing;
        if ui
            .add_enabled(idle && !status.is_clear(), primary("Set status"))
            .clicked()
        {
            action = Some(ProfileAction::Submit(Request::ProfileStatus { status }));
        }
        if workspace.profile.status.is_some()
            && ui
                .add_enabled(idle, egui::Button::new("Clear status"))
                .clicked()
        {
            self.emoji = None;
            self.status.clear();
            action = Some(ProfileAction::Submit(Request::ProfileStatus {
                status: StatusText::default(),
            }));
        }
        if pending {
            ui.spinner();
        }
        action
    }
}

/// The start and end of a long key, so that two keys are told apart.
fn abbreviated(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.len() <= 30 {
        return key.to_owned();
    }
    let head: String = chars[..short(key).chars().count().max(13) + 4]
        .iter()
        .collect();
    let tail: String = chars[chars.len() - 10..].iter().collect();
    format!("{head}…{tail}")
}

/// The Identity pane: the contact token and the keys of this identity.
pub(crate) fn identity(ui: &mut Ui, status: &api::Status) {
    group(ui, |ui| {
        copied(
            ui,
            "Contact token",
            "Others need it to invite you or to send you a direct message.",
            &abbreviated(&status.contact),
            &status.contact,
        );
    });
    group(ui, |ui| {
        copied(
            ui,
            "Identity",
            "The key that signs everything you write.",
            &abbreviated(&status.identity),
            &status.identity,
        );
        rule(ui);
        if status.owner == status.identity {
            wide_row(ui, "Accountable owner", "", 280.0, |ui| {
                crate::settings_window::rows::value(ui, "This identity is its own owner");
            });
        } else {
            copied(
                ui,
                "Accountable owner",
                "The key that delegated this identity and answers for it.",
                &abbreviated(&status.owner),
                &status.owner,
            );
        }
        if let Some(kind) = &status.kind {
            rule(ui);
            let kind = match kind.as_str() {
                "agent" => "An agent",
                "human" => "A person",
                other => other,
            };
            row(
                ui,
                "Kind",
                "What the owner states this identity is.",
                |ui| {
                    crate::settings_window::rows::value(ui, &crate::theme::literal(kind, false));
                },
            );
        }
    });
}
