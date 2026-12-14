//! The conversation title and the controls that stay visible above the timeline.
use egui::{Align, Id, Label, Layout, Popup, Response, Sense, Ui, UiBuilder, Vec2, vec2};

use crate::icons::{self, Control, Duotone, Icon};
use crate::identifiers;
use crate::theme::{MUTED, TEXT, TOOLBAR};

// Scale the original 15 pt layout to 17 pt, rounded to whole points.
const TITLE_SIZE: f32 = 17.;
const GLYPH_SIZE: f32 = 19.;
const BUTTON: Vec2 = vec2(34., 32.);
const INSET: Vec2 = vec2(11., 9.);

fn button(ui: &mut Ui, icon: Icon, id: Id, label: &str, selected: bool) -> Response {
    let (_, rect) = ui.allocate_space(BUTTON);
    let style = Control {
        id,
        label,
        visible: true,
        selected,
    };
    icons::control(ui, rect, style, |ui, response, tones| {
        icon.paint_duotone(ui.painter(), response.rect.center(), GLYPH_SIZE, tones);
    })
}

fn latest(ui: &mut Ui) -> Response {
    let style = Control {
        id: Id::unique("conversation-latest"),
        label: "Back to latest messages",
        visible: true,
        selected: false,
    };
    // Collapse the label before crowding the title on narrow panes.
    let labelled = ui.available_width() >= 180.;
    let (_, rect) = ui.allocate_space(vec2(if labelled { 78. } else { BUTTON.x }, BUTTON.y));
    icons::control(ui, rect, style, |ui, _, _| {
        let color = crate::theme::accent();
        let center = if labelled {
            ui.painter().text(
                rect.left_center() + vec2(28., 0.),
                egui::Align2::LEFT_CENTER,
                "Latest",
                egui::FontId::proportional(13.),
                color,
            );
            rect.left_center() + vec2(16., 0.)
        } else {
            rect.center()
        };
        Icon::ArrowDown.paint(ui.painter(), center, 16., color);
    })
}

/// A single row for channels, sub-channels and direct messages.
pub(crate) struct ConversationHeader<'a> {
    /// The full conversation name or path, also shown on hover.
    pub title: &'a str,
    /// Offer a return to the live conversation even when history is empty.
    pub history: bool,
    /// The channel, branch or direct message glyph.
    pub icon: Icon,
    /// The state of the details panel, absent for direct messages.
    pub details_open: Option<bool>,
    /// Whether the actions menu and ignored chat controls are available.
    pub online: bool,
    /// The timeline's ignored chat icon, label and selection state.
    pub ignored: Option<(Icon, String, bool)>,
}

/// A header toggle. The caller handles the menu contents separately.
pub(crate) enum HeaderAction {
    /// Return to the latest messages and follow incoming ones.
    Latest,
    /// Show or hide the channel inspector.
    Details,
    /// Show or hide ignored entries in this conversation.
    ShowIgnored,
}

impl ConversationHeader<'_> {
    /// The height of the title row, including vertical padding.
    pub(crate) const HEIGHT: f32 = BUTTON.y + 2. * INSET.y;

    /// Paint the title in the space left by the right-aligned controls.
    pub(crate) fn show(self, ui: &mut Ui, menu: impl FnOnce(&mut Ui)) -> Option<HeaderAction> {
        let (bar, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), Self::HEIGHT), Sense::hover());
        ui.painter().rect_filled(bar, 0., TOOLBAR);
        let mut row = ui.new_child(
            UiBuilder::new()
                .max_rect(bar.shrink2(INSET))
                .layout(Layout::right_to_left(Align::Center)),
        );
        row.spacing_mut().item_spacing.x = 2.;
        let mut action = None;
        if let Some(open) = self.details_open {
            let label = if open {
                "Hide channel details"
            } else {
                "Show channel details"
            };
            if button(
                &mut row,
                Icon::Details,
                Id::unique("conversation-details"),
                label,
                open,
            )
            .clicked()
            {
                action = Some(HeaderAction::Details);
            }
        }
        if self.online {
            let label = if self.details_open.is_some() {
                "Channel actions"
            } else {
                "Conversation actions"
            };
            let id = Id::unique("conversation-options");
            let open = Popup::is_id_open(row.ctx(), id.with("popup"));
            let options = button(&mut row, Icon::More, id, label, open);
            Popup::menu(&options).show(menu);
            if let Some((icon, label, selected)) = self.ignored
                && button(
                    &mut row,
                    icon,
                    Id::unique("conversation-ignored"),
                    &label,
                    selected,
                )
                .clicked()
            {
                action = Some(HeaderAction::ShowIgnored);
            }
        }

        if self.history && latest(&mut row).clicked() {
            action = Some(HeaderAction::Latest);
        }

        // Measure after placing the controls so long paths never push them out of view.
        let mut title = row.available_rect_before_wrap();
        if title.width() >= 23. {
            self.icon.paint_duotone(
                row.painter(),
                title.left_center() + vec2(12., 0.),
                GLYPH_SIZE,
                Duotone::on(MUTED, TOOLBAR),
            );
            title.min.x += 28.;
        }
        title.max.x -= 5.;
        if title.width() > 0. {
            let mut text = row.new_child(
                UiBuilder::new()
                    .max_rect(title)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            text.shrink_clip_rect(title);
            text.add(Label::new(identifiers::label(self.title, TITLE_SIZE, TEXT)).truncate())
                .on_hover_ui(|ui| {
                    ui.label(identifiers::label(self.title, 14., TEXT));
                });
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, RawInput, Rect, Shape};

    #[test]
    fn a_long_path_leaves_room_for_every_action() {
        for width in [220., 1100.] {
            check_layout(width);
        }
    }

    fn check_layout(width: f32) {
        let ctx = Context::default();
        crate::theme::install(&ctx);
        let name = "design  /  desktop application  /  conversation header";
        let mut bar = Rect::NOTHING;
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            ui.set_width(width);
            bar = Rect::from_min_size(ui.cursor().min, vec2(width, 50.));
            ConversationHeader {
                title: name,
                history: true,
                icon: Icon::Branch,
                details_open: Some(true),
                online: true,
                ignored: Some((Icon::EyeOff, "Show ignored chat (2)".into(), false)),
            }
            .show(ui, |_| {});
            assert_eq!(ui.min_rect().bottom(), bar.bottom());
        });
        output.textures_delta.clear();
        let mut right = bar.right() - 11.;
        for id in [
            "conversation-details",
            "conversation-options",
            "conversation-ignored",
        ] {
            let control = ctx.read_response(Id::unique(id)).unwrap();
            assert_eq!(control.rect.size(), vec2(34., 32.));
            assert_eq!(control.rect.center().y, bar.center().y);
            assert_eq!(control.rect.right(), right);
            right = control.rect.left() - 2.;
        }
        let latest = ctx
            .read_response(Id::unique("conversation-latest"))
            .unwrap();
        assert_eq!(latest.rect.right(), right);
        assert_eq!(latest.rect.center().y, bar.center().y);
        assert_eq!(
            latest.rect.width(),
            if width == 220. { BUTTON.x } else { 78. }
        );
        right = latest.rect.left() - 2.;
        let title = output
            .shapes
            .iter()
            .find_map(|item| match &item.shape {
                Shape::Text(text) if text.galley.job.text == name => Some(text),
                _ => None,
            })
            .unwrap();
        assert_eq!(title.galley.elided, width == 220.);
        assert_eq!(title.galley.job.sections[0].format.font_id.size, 17.);
        assert_eq!(title.pos.x, bar.left() + 39.);
        assert!(title.pos.x + title.galley.size().x <= right);
    }

    #[test]
    fn direct_messages_and_offline_channels_keep_their_own_actions() {
        for group in [false, true] {
            for online in [false, true] {
                let ctx = Context::default();
                let mut output = ctx.run_ui(RawInput::default(), |ui| {
                    ConversationHeader {
                        title: "General",
                        history: false,
                        icon: if group { Icon::Channel } else { Icon::Direct },
                        details_open: group.then_some(false),
                        online,
                        ignored: None,
                    }
                    .show(ui, |_| {});
                });
                output.textures_delta.clear();
                let visible = |id| ctx.read_response(Id::unique(id)).is_some();
                assert_eq!(visible("conversation-details"), group);
                assert_eq!(visible("conversation-options"), online);
                assert!(!visible("conversation-ignored"));
                assert!(!visible("conversation-latest"));
            }
        }
    }
}
