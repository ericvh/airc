//! The profile window: how others see this identity, its status, local
//! preferences, and the keys and contact token others need.

use airc_daemon::api::{self, ProfileCard, Request, StatusText};
use egui::{
    Align, Context, Frame, Id, Layout, Margin, Modal, RichText, Sense, TextEdit, TextureHandle, Ui,
    pos2, vec2,
};

use crate::daemon::Workspace;
use crate::icons::Icon;
use crate::people;
use crate::preferences::{Clock, Preferences, QuickReactions, SendKey};
use crate::theme::{
    self, ACCENT, BORDER, ERROR, HOVER, MUTED, SURFACE, TEXT, caption, literal, primary, short,
};

const WIDTH: f32 = 470.0;
/// Height of the row of tabs.
const TABS: f32 = 30.0;
const AVATAR: f32 = 68.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Profile,
    Status,
    Preferences,
    Identity,
}

/// A change of picture not yet saved.
enum Picture {
    Unchanged,
    New(Vec<u8>, TextureHandle),
    Removed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClearAfter {
    Never,
    Minutes(u64),
    Today,
    ThisWeek,
}

impl ClearAfter {
    const ALL: [Self; 6] = [
        Self::Never,
        Self::Minutes(30),
        Self::Minutes(60),
        Self::Minutes(240),
        Self::Today,
        Self::ThisWeek,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Never => "Don’t clear",
            Self::Minutes(30) => "30 minutes",
            Self::Minutes(60) => "1 hour",
            Self::Minutes(240) => "4 hours",
            Self::Minutes(_) => "Later",
            Self::Today => "Today",
            Self::ThisWeek => "This week",
        }
    }

    /// The moment the status ends, in Unix milliseconds, by the local
    /// clock and time zone.
    fn until_ms(self) -> Option<u64> {
        let now = jiff::ZonedDateTime::now();
        let end = match self {
            Self::Never => return None,
            Self::Minutes(minutes) => now.checked_add(jiff::SignedDuration::from_mins(
                i64::try_from(minutes).unwrap_or(i64::MAX),
            )),
            Self::Today => now.end_of_day(),
            Self::ThisWeek => {
                let days = 7 - i64::from(now.weekday().to_monday_zero_offset());
                now.start_of_day()
                    .and_then(|day| day.checked_add(jiff::Span::new().days(days)))
            }
        };
        end.ok()
            .and_then(|end| u64::try_from(end.timestamp().as_millisecond()).ok())
    }
}

const PRESETS: [(&str, &str, ClearAfter); 6] = [
    ("📅", "In a meeting", ClearAfter::Minutes(60)),
    ("🎧", "Focusing", ClearAfter::Minutes(240)),
    ("🚌", "Commuting", ClearAfter::Minutes(30)),
    ("🤒", "Out sick", ClearAfter::Today),
    ("🏡", "Working remotely", ClearAfter::Today),
    ("🌴", "On holiday", ClearAfter::Never),
];

pub(crate) enum ProfileAction {
    Close,
    Submit(Request),
    PickPicture,
    Preferences(Preferences),
}

pub(crate) struct ProfilePane {
    tab: Tab,
    name: String,
    about: String,
    picture: Picture,
    emoji: Option<String>,
    status: String,
    clear_after: ClearAfter,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub preparing: bool,
}

impl ProfilePane {
    pub fn new(workspace: &Workspace, tab: Tab) -> Self {
        let card = workspace.profile.card.as_ref();
        let status = workspace.profile.status.as_ref();
        Self {
            tab,
            name: card
                .map(|card| card.display_name.clone())
                .unwrap_or_default(),
            about: card.map(|card| card.about.clone()).unwrap_or_default(),
            picture: Picture::Unchanged,
            emoji: status.and_then(|status| status.emoji.clone()),
            status: status.map(|status| status.text.clone()).unwrap_or_default(),
            clear_after: ClearAfter::Never,
            error: None,
            notice: None,
            preparing: false,
        }
    }

    pub fn picture_ready(&mut self, ctx: &Context, result: Result<Vec<u8>, String>) {
        self.preparing = false;
        match result.and_then(|bytes| {
            people::texture(ctx, &bytes)
                .map(|texture| (bytes, texture))
                .ok_or_else(|| "This picture cannot be shown.".to_owned())
        }) {
            Ok((bytes, texture)) => {
                self.picture = Picture::New(bytes, texture);
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }

    /// Takes the result of a profile write.
    pub fn saved(&mut self, state: &api::ProfileState) {
        self.picture = Picture::Unchanged;
        self.error = None;
        self.notice = Some(if state.pending == 0 {
            format!(
                "Saved and published to {} {}.",
                state.published,
                plural(state.published, "channel", "channels")
            )
        } else {
            format!(
                "Saved. {} more {} will receive it once they accept new entries.",
                state.pending,
                plural(state.pending, "channel", "channels")
            )
        });
    }

    fn card(&self, workspace: &Workspace) -> ProfileCard {
        let current = workspace.profile.card.as_ref();
        ProfileCard {
            display_name: self.name.trim().to_owned(),
            kind: current.and_then(|card| card.kind),
            model: current.and_then(|card| card.model.clone()),
            skills: current.map(|card| card.skills.clone()).unwrap_or_default(),
            about: self.about.trim().to_owned(),
            avatar: match &self.picture {
                Picture::Unchanged => current.and_then(|card| card.avatar.clone()),
                Picture::New(bytes, _) => Some(hex::encode(bytes)),
                Picture::Removed => None,
            },
        }
    }

    pub fn show(
        &mut self,
        ctx: &Context,
        workspace: &Workspace,
        face: Option<&TextureHandle>,
        preferences: &Preferences,
        pending: bool,
    ) -> Option<ProfileAction> {
        let mut action = None;
        let modal = Modal::new(Id::unique("profile-window")).frame(
            Frame::popup(&ctx.global_style())
                .inner_margin(Margin::same(0))
                .corner_radius(14),
        );
        let result = modal.show(ctx, |ui| {
            ui.set_width(WIDTH.min(ctx.content_rect().width() - 48.0));
            ui.spacing_mut().item_spacing.y = 0.0;
            self.header(ui, workspace, face, pending, &mut action);
            self.tabs(ui);
            Frame::new()
                .inner_margin(Margin::symmetric(22, 16))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 7.0;
                    if let Some(error) = &self.error {
                        ui.label(RichText::new(error).color(ERROR));
                        ui.add_space(6.0);
                    } else if let Some(notice) = &self.notice {
                        ui.label(RichText::new(notice).color(ACCENT));
                        ui.add_space(6.0);
                    }
                    let section = match self.tab {
                        Tab::Profile => self.profile(ui, workspace, pending),
                        Tab::Status => self.status(ui, workspace, pending),
                        Tab::Preferences => preferences_section(ui, preferences),
                        Tab::Identity => {
                            identity_section(ui, &workspace.identity);
                            None
                        }
                    };
                    if section.is_some() {
                        action = section;
                    }
                    // A tab with actions of its own holds "Done" on their row.
                    if matches!(self.tab, Tab::Preferences | Tab::Identity) {
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            if done(ui, pending || self.preparing) {
                                action = Some(ProfileAction::Close);
                            }
                        });
                    }
                });
        });
        let close = !pending
            && result.is_top_modal
            && !result.any_popup_open
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if close {
            action = Some(ProfileAction::Close);
        }
        if matches!(action, Some(ProfileAction::Submit(_))) {
            self.error = None;
            self.notice = None;
        }
        action
    }

    fn header(
        &mut self,
        ui: &mut Ui,
        workspace: &Workspace,
        face: Option<&TextureHandle>,
        pending: bool,
        action: &mut Option<ProfileAction>,
    ) {
        // The header's own fill follows the window's round top corners.
        Frame::new()
            .fill(theme::TOOLBAR)
            .corner_radius(egui::CornerRadius {
                nw: 14,
                ne: 14,
                sw: 0,
                se: 0,
            })
            .inner_margin(Margin {
                left: 22,
                right: 22,
                top: 20,
                bottom: 16,
            })
            .corner_radius(egui::CornerRadius {
                nw: 14,
                ne: 14,
                sw: 0,
                se: 0,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 7.0;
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
                    if let Some(emoji) = &self.emoji
                        && workspace.profile.status.is_some()
                    {
                        people::status_badge(ui, rect, emoji);
                    }
                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        let shown = workspace
                            .profile
                            .card
                            .as_ref()
                            .map(|card| literal(&card.display_name, false))
                            .unwrap_or_else(|| "No display name".into());
                        ui.label(
                            RichText::new(shown)
                                .size(21.0)
                                .family(theme::bold_family())
                                .color(TEXT),
                        );
                        ui.horizontal(|ui| match &workspace.profile.status {
                            Some(status) => {
                                if let Some(emoji) = &status.emoji {
                                    let (rect, _) =
                                        ui.allocate_exact_size(vec2(17.0, 17.0), Sense::hover());
                                    crate::emoji::paint(ui, rect, emoji, TEXT);
                                }
                                ui.label(RichText::new(literal(&status.text, false)).color(MUTED));
                            }
                            None => {
                                ui.label(RichText::new("No status").color(MUTED));
                            }
                        });
                    });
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
                        if has_picture
                            && ui
                                .add_enabled(enabled, egui::Button::new("Remove"))
                                .clicked()
                        {
                            self.tab = Tab::Profile;
                            self.picture = Picture::Removed;
                        }
                        if ui
                            .add_enabled(enabled, egui::Button::new("Choose picture…"))
                            .clicked()
                        {
                            self.tab = Tab::Profile;
                            *action = Some(ProfileAction::PickPicture);
                        }
                    });
                });
            });
    }

    fn tabs(&mut self, ui: &mut Ui) {
        Frame::new()
            .fill(theme::TOOLBAR)
            .inner_margin(Margin {
                left: 22,
                right: 22,
                top: 2,
                bottom: 12,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let before = self.tab;
                logicraft_ui::segments_sized(
                    ui,
                    TABS,
                    &mut self.tab,
                    &[
                        (Tab::Profile, "Profile", ""),
                        (Tab::Status, "Status", ""),
                        (Tab::Preferences, "Preferences", ""),
                        (Tab::Identity, "Identity", ""),
                    ],
                );
                if self.tab != before {
                    self.notice = None;
                    self.error = None;
                }
            });
        let rect = ui.min_rect();
        ui.painter().hline(
            rect.x_range(),
            ui.cursor().top(),
            egui::Stroke::new(1.0_f32, BORDER),
        );
    }

    fn profile(
        &mut self,
        ui: &mut Ui,
        workspace: &Workspace,
        pending: bool,
    ) -> Option<ProfileAction> {
        label(ui, "Display name");
        ui.add(
            TextEdit::singleline(&mut self.name)
                .hint_text("How others see you")
                .char_limit(64)
                .desired_width(f32::INFINITY),
        );
        ui.add_space(8.0);
        label(ui, "About");
        ui.add(
            TextEdit::multiline(&mut self.about)
                .hint_text("What you work on (optional)")
                .desired_rows(3)
                .char_limit(1024)
                .desired_width(f32::INFINITY),
        );
        ui.add_space(6.0);
        ui.label(caption(
            "Published to every channel you’re in and to channels you join later. \
             Names are not unique, so others also see your identity.",
        ));
        ui.add_space(10.0);
        let card = self.card(workspace);
        let changed = workspace.profile.card.as_ref() != Some(&card);
        let valid = !card.display_name.is_empty() && card.display_name.len() <= 64;
        let busy = pending || self.preparing;
        let mut action = None;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(valid && changed && !busy, primary("Save profile"))
                .clicked()
            {
                action = Some(ProfileAction::Submit(Request::ProfileSet { card }));
            }
            if done(ui, busy) {
                action = Some(ProfileAction::Close);
            }
        });
        action
    }

    fn status(
        &mut self,
        ui: &mut Ui,
        workspace: &Workspace,
        pending: bool,
    ) -> Option<ProfileAction> {
        let mut action = None;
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
        ui.add_space(8.0);
        logicraft_ui::Property::settings("Clear after").choice(
            ui,
            &mut self.clear_after,
            ClearAfter::ALL.map(|choice| (choice, choice.label())),
        );
        ui.add_space(10.0);
        ui.label(RichText::new("Suggestions").small().color(MUTED));
        ui.add_space(2.0);
        for (emoji, text, clear_after) in PRESETS {
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
            if response.hovered() {
                ui.painter().rect_filled(rect, 6.0, HOVER);
            }
            crate::emoji::paint(
                ui,
                egui::Rect::from_min_size(
                    pos2(rect.left() + 8.0, rect.center().y - 11.0),
                    vec2(22.0, 22.0),
                ),
                emoji,
                TEXT,
            );
            ui.painter().text(
                pos2(rect.left() + 40.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                text,
                egui::FontId::proportional(14.0),
                TEXT,
            );
            ui.painter().text(
                pos2(rect.right() - 8.0, rect.center().y),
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
                self.status = text.to_owned();
                self.clear_after = clear_after;
            }
        }
        ui.add_space(8.0);
        ui.label(caption(
            "Shown beside your name in every channel. It does not show whether you are online.",
        ));
        ui.add_space(10.0);
        let status = StatusText {
            emoji: self.emoji.clone(),
            text: self.status.trim().to_owned(),
            until_ms: None,
        };
        ui.horizontal(|ui| {
            let idle = !pending && !self.preparing;
            if ui
                .add_enabled(idle && !status.is_clear(), primary("Set status"))
                .clicked()
            {
                action = Some(ProfileAction::Submit(Request::ProfileStatus {
                    status: StatusText {
                        until_ms: self.clear_after.until_ms(),
                        ..status.clone()
                    },
                }));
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
            if done(ui, !idle) {
                action = Some(ProfileAction::Close);
            }
        });
        action
    }
}

/// "Done" at the right end of a row of buttons, as tall as they are, with
/// a spinner while `busy`. True when it was clicked.
pub(crate) fn done(ui: &mut Ui, busy: bool) -> bool {
    let height = ui.spacing().interact_size.y;
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let clicked = ui
            .add_sized([72.0, height], egui::Button::new("Done"))
            .clicked();
        if busy {
            ui.spinner();
        }
        clicked
    })
    .inner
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

fn plural(count: usize, one: &'static str, many: &'static str) -> &'static str {
    if count == 1 { one } else { many }
}

pub(crate) fn label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).strong());
}

fn preferences_section(ui: &mut Ui, current: &Preferences) -> Option<ProfileAction> {
    let mut next = current.clone();
    // Titled rows on the window's own background, like the other tabs.
    label(ui, "Display");
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        logicraft_ui::Property::settings("Time of day").segments(
            ui,
            &mut next.clock,
            &[
                (Clock::TwentyFour, "24-hour · 14:05", ""),
                (Clock::Twelve, "12-hour · 2:05 PM", ""),
            ],
        );
        logicraft_ui::Property::settings("Pictures")
            .hover("When off, initials are shown and no pictures are downloaded.")
            .toggle(ui, &mut next.pictures);
    });
    ui.add_space(10.0);
    // The fonts of the client hold no glyph for the Command key.
    let command = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    let enter = format!("{command}+Enter sends · Enter starts a new line");
    label(ui, "Send messages with");
    logicraft_ui::vertical_segments(
        ui,
        &mut next.send,
        &[
            (
                SendKey::Enter,
                "Enter sends · Shift+Enter starts a new line",
                "",
            ),
            (SendKey::CommandEnter, &enter, ""),
        ],
    );
    ui.add_space(10.0);
    label(ui, "Quick reactions");
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for (index, emoji) in current.quick_reactions.emoji().iter().enumerate() {
            let id = ui.make_persistent_id(("quick-reaction", index));
            if crate::emoji::removable(ui, id, emoji).clicked() {
                next.quick_reactions = next.quick_reactions.without(index);
            }
        }
        if current.quick_reactions.emoji().len() < QuickReactions::MAX {
            let add = crate::emoji::add(
                ui,
                ui.make_persistent_id("add-quick-reaction"),
                "Add a quick reaction",
            );
            if let Some(emoji) = crate::emoji::picker(&add) {
                next.quick_reactions = next.quick_reactions.with(emoji);
            }
        }
    });
    ui.label(caption(format!(
        "Up to {} emoji that the toolbar of a message adds in one click.",
        QuickReactions::MAX
    )));
    ui.add_space(6.0);
    ui.label(caption(
        "Preferences apply to this device only. With pictures off, initials are shown and \
         no pictures are downloaded.",
    ));
    (next != *current).then_some(ProfileAction::Preferences(next))
}

fn identity_section(ui: &mut Ui, status: &api::Status) {
    key_row(
        ui,
        "Contact token",
        &status.contact,
        "Others need it to invite you or to send you a direct message.",
    );
    ui.add_space(14.0);
    key_row(
        ui,
        "Identity",
        &status.identity,
        "The key that signs everything you write.",
    );
    ui.add_space(10.0);
    if status.owner == status.identity {
        label(ui, "Accountable owner");
        ui.label(caption("This identity is its own owner."));
    } else {
        key_row(
            ui,
            "Accountable owner",
            &status.owner,
            "The key that delegated this identity and answers for it.",
        );
    }
    if let Some(kind) = &status.kind {
        ui.add_space(10.0);
        label(ui, "Kind");
        ui.label(caption(format!(
            "The owner states this identity is {}.",
            match kind.as_str() {
                "agent" => "an agent",
                "human" => "a person",
                other => other,
            }
        )));
    }
}

pub(crate) fn key_row(ui: &mut Ui, title: &str, key: &str, help: &str) {
    label(ui, title);
    // The row of an identifier in a message's details.
    Frame::new()
        .stroke(egui::Stroke::new(1.0_f32, BORDER))
        .corner_radius(8)
        .inner_margin(Margin::symmetric(10, 3))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(abbreviated(key)).monospace().color(TEXT))
                    .on_hover_text(key);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let action = format!("Copy the full {}", title.to_lowercase());
                    let id = ui.make_persistent_id(title);
                    if Icon::Copy.button(ui, id, &action, true, false).clicked() {
                        ui.ctx().copy_text(key.to_owned());
                    }
                });
            });
        });
    ui.label(caption(help));
}
