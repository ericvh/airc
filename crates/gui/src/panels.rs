use airc_api::api::{IgnoreScope, Ignores};
use egui::{
    Align, Align2, CursorIcon, FontId, Id, Layout, Rect, RichText, Role, ScrollArea, Sense,
    TextEdit, Ui, Vec2, WidgetInfo, pos2, vec2,
};

use crate::daemon::Stream;
use crate::daemon_label::Presence;
use crate::icons::{Duotone, Icon};
use crate::identifiers;
use crate::theme::{self, HOVER, MUTED, TEXT, accent, caption, on_selected, selected_fill};

pub(crate) const FILTER_ID: &str = "channel-filter";
pub(crate) const CREATE_MENU: &str = "new-conversation";
pub(crate) const JOIN: &str = "join-conversation";
pub(crate) const DAEMON_STATUS: &str = "daemon-status";
pub(crate) const IDENTITY_BUTTON: &str = "rail-identity";
pub(crate) const RAIL_WIDTH: f32 = 65.0;
const RAIL_AVATAR_SIZE: f32 = 36.0;
const SIDEBAR_ROW_HEIGHT: f32 = 27.0;
mod channel_header;
mod inspector;
mod sidebar;
#[cfg(test)]
pub(crate) use channel_header::CHANNEL_SECTION;
pub(crate) use inspector::{InfoAction, Inspector, may_change_role};
use sidebar::NavRow;
pub(crate) use sidebar::{Scope, Sidebar, sub_title, title};

pub(crate) enum RailAction {
    Scope(Scope),
    Conversation(NavAction),
    Identity,
    CopyContact,
    Activity,
    Later,
}

/// The navigation rail. `scope` is the list the left pane shows, `None`
/// while it shows Later.
pub(crate) fn rail(
    ui: &mut Ui,
    scope: Option<Scope>,
    unread: usize,
    activity: (bool, usize),
    later: (bool, usize),
    online: bool,
    me: Option<(&str, Option<&str>)>,
) -> Option<RailAction> {
    const BRAND_SIZE: f32 = 34.0;
    const ROW_HEIGHT: f32 = 50.0;
    const ROWS: f32 = 7.0;
    const BRAND_GAP: f32 = 12.0;

    let spacing = ui.spacing().item_spacing.y;
    let viewport_height = (ui.available_height() - RAIL_AVATAR_SIZE - spacing).max(0.0);
    let full_height = BRAND_SIZE + BRAND_GAP + ROWS * (ROW_HEIGHT + spacing);
    let (row_height, row_spacing, brand_gap) = if viewport_height < full_height {
        (42.0, 2.0, 4.0)
    } else {
        (ROW_HEIGHT, spacing, BRAND_GAP)
    };

    let mut action = None;
    ui.vertical_centered(|ui| {
        ScrollArea::vertical()
            .id_salt("rail-items")
            .max_height(viewport_height)
            .min_scrolled_height(0.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = row_spacing;
                let top = ui.cursor().top();
                let (badge, response) =
                    ui.allocate_exact_size(Vec2::splat(BRAND_SIZE), Sense::hover());
                brand(ui, badge);
                response.on_hover_text("Agents In Real Conversation");
                ui.add_space(brand_gap);
                for (view, icon, label, id, badge) in [
                    (Scope::Home, Icon::Home, "Home", "rail-home", 0),
                    (Scope::Direct, Icon::Direct, "DMs", "rail-direct", 0),
                    (Scope::Unread, Icon::Unread, "Unread", "rail-unread", unread),
                ] {
                    if icon
                        .destination(
                            ui,
                            Id::unique(id),
                            label,
                            scope == Some(view),
                            badge,
                            row_height,
                        )
                        .clicked()
                    {
                        action = Some(RailAction::Scope(view));
                    }
                }
                if Icon::Bell
                    .destination(
                        ui,
                        Id::unique("rail-activity"),
                        "Activity",
                        activity.0,
                        activity.1,
                        row_height,
                    )
                    .clicked()
                {
                    action = Some(RailAction::Activity);
                }
                if Icon::Bookmark
                    .destination(
                        ui,
                        Id::unique("rail-later"),
                        "Later",
                        later.0,
                        later.1,
                        row_height,
                    )
                    .on_hover_text("Saved messages and reminders")
                    .clicked()
                {
                    action = Some(RailAction::Later);
                }

                // Keep the actions near the profile when there is room, and
                // let them follow the destinations into the scroll area as it shrinks.
                let actions_top = top + viewport_height - (2.0 * row_height + row_spacing);
                ui.add_space((actions_top - ui.cursor().top()).max(0.0));
                if ui
                    .add_enabled_ui(online, |ui| {
                        Icon::Join
                            .destination(ui, Id::unique(JOIN), "Join", false, 0, row_height)
                            .on_hover_text("Join a channel by invitation")
                    })
                    .inner
                    .clicked()
                {
                    action = Some(RailAction::Conversation(NavAction::Join));
                }
                if let Some(next) = ui
                    .add_enabled_ui(online, |ui| {
                        let id = Id::unique(CREATE_MENU);
                        let open = egui::Popup::is_id_open(ui.ctx(), id.with("popup"));
                        let response = Icon::Compose
                            .destination(ui, id, "New", open, 0, row_height)
                            .on_hover_text("New conversation");
                        egui::Popup::menu(&response)
                            .show(|ui| {
                                for (icon, label, next) in [
                                    (Icon::Channel, "New channel", NavAction::Create),
                                    (Icon::Direct, "New direct message", NavAction::Direct),
                                ] {
                                    if icon.menu_item(ui, label).clicked() {
                                        ui.close();
                                        return Some(next);
                                    }
                                }
                                None
                            })
                            .and_then(|response| response.inner)
                    })
                    .inner
                {
                    action = Some(RailAction::Conversation(next));
                }
            });
        let identity = identity_button(ui, me);
        if identity.clicked() {
            action = Some(RailAction::Identity);
        }
        if online && me.is_some() {
            identity.context_menu(|ui| {
                if Icon::Copy.menu_item(ui, "Copy contact token").clicked() {
                    action = Some(RailAction::CopyContact);
                    ui.close();
                }
            });
        }
    });
    action
}

/// Paints the bubble of the application's icon over `badge`, in the
/// accent. `airc-bubble.png` is the bubble cut out of `airc-512.png`,
/// without the dark square behind it; its mint pixels are moved to the
/// accent with [`crate::theme::retint`], once per palette generation.
fn brand(ui: &Ui, badge: Rect) {
    let id = Id::unique("application-icon");
    let generation = crate::theme::generation();
    let texture = ui
        .data(|data| data.get_temp::<(u64, egui::TextureHandle)>(id))
        .filter(|(made, _)| *made == generation)
        .map(|(_, texture)| texture)
        .or_else(|| {
            let bytes = include_bytes!("../assets/icon/airc-bubble.png");
            let mut image = crate::imaging::bundled_png(bytes)?;
            let source = crate::theme::palette().source;
            if source != crate::theme::Palette::MINT.source {
                for pixel in image.pixels_mut() {
                    *pixel = crate::theme::retint(*pixel, source);
                }
            }
            let texture =
                ui.ctx()
                    .load_texture("application icon", image, egui::TextureOptions::LINEAR);
            ui.data_mut(|data| data.insert_temp(id, (generation, texture.clone())));
            Some(texture)
        });
    match texture {
        Some(texture) => egui::Image::new((texture.id(), badge.size())).paint_at(ui, badge),
        None => {
            ui.painter().rect_filled(badge, 9.0, selected_fill());
            Icon::Brand.paint(ui.painter(), badge.center(), 22.0, on_selected());
        }
    }
}

/// The local identity's avatar and status, which opens the profile.
fn identity_button(ui: &mut Ui, me: Option<(&str, Option<&str>)>) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(RAIL_AVATAR_SIZE), Sense::hover());
    let sense = if me.is_some() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui
        .interact(rect, Id::unique(IDENTITY_BUTTON), sense)
        .on_hover_cursor(CursorIcon::PointingHand);
    response
        .widget_info(|| WidgetInfo::labeled(Role::Button, me.is_some(), "Profile and preferences"));
    let Some((identity, name)) = me else {
        Icon::Person.paint(ui.painter(), rect.center(), 19.0, MUTED);
        return response;
    };
    let face = rect.shrink(3.0);
    crate::people::avatar(ui, face, identity, name);
    if response.hovered() || response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            9.0,
            egui::Stroke::new(1.5_f32, accent()),
            egui::StrokeKind::Inside,
        );
    }
    if let Some(emoji) = crate::people::status(ui.ctx(), identity).and_then(|s| s.emoji) {
        crate::people::status_badge(ui, face, &emoji);
    }
    response.on_hover_text("Profile and preferences")
}

pub(crate) fn filter_field(ui: &mut Ui, filter: &mut String, shortcuts: bool) -> bool {
    let clear = !filter.is_empty();
    theme::panel(theme::BACKGROUND, 7, 4)
        .corner_radius(7)
        .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(17.0, 22.0), Sense::hover());
                Icon::Search.paint(ui.painter(), rect.center(), 16.0, MUTED);
                let remaining = if clear { 29.0 } else { 1.0 };
                let field = ui.add(
                    TextEdit::singleline(filter)
                        .id(Id::unique(FILTER_ID))
                        .frame(egui::Frame::NONE)
                        .align(egui::Align2::LEFT_CENTER)
                        .desired_width((ui.available_width() - remaining).max(20.0))
                        .hint_text("Find a conversation…"),
                );
                if shortcuts
                    && ui.ctx().data_mut(|data| {
                        let id = crate::commands::filter_focus();
                        let requested = data.get_temp::<bool>(id).unwrap_or_default();
                        data.remove::<bool>(id);
                        requested
                    })
                {
                    field.request_focus();
                }
                let dismissed = clear
                    && ((shortcuts
                        && field.has_focus()
                        && ui.input_mut(|input| {
                            input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                        }))
                        || Icon::Close
                            .button(
                                ui,
                                Id::unique("clear-filter"),
                                "Clear conversation filter",
                                true,
                                false,
                            )
                            .clicked());
                if dismissed {
                    filter.clear();
                    field.request_focus();
                }
                field.changed() || dismissed
            })
            .inner
        })
        .inner
}

pub(crate) fn sidebar_title(ui: &mut Ui, scope: Scope) {
    ui.label(RichText::new(scope.title()).strong().size(18.0));
    ui.add_space(4.0);
}

pub(crate) enum NavAction {
    Create,
    Join,
    Direct,
    Filter,
    Select(Stream),
    /// Mutes or unmutes the notifications of a conversation.
    Mute(Stream, bool),
    /// Ignores a direct message's other participant.
    Ignore(IgnoreScope),
}

impl Sidebar {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        selected: Option<&Stream>,
        online: bool,
        can_ignore: bool,
        ignores: Option<&Ignores>,
    ) -> Option<NavAction> {
        let mut action = None;
        if self.rows.is_empty() {
            ui.label(caption("No conversations yet"));
        }
        let hidden = self.hidden_channels();
        let visible_count = self.rows.len() - hidden;
        ui.spacing_mut().item_spacing.y = 3.0;
        ScrollArea::vertical()
            .id_salt("navigation")
            .auto_shrink([false, false])
            .show_rows(ui, SIDEBAR_ROW_HEIGHT, visible_count, |ui, range| {
                for index in range {
                    let index = if index == 0 { 0 } else { index + hidden };
                    match &self.rows[index] {
                        NavRow::Channels => {
                            match channel_header::show(
                                ui,
                                self.channels_collapsed,
                                self.filtering,
                                online,
                            ) {
                                Some(channel_header::Action::Toggle) => {
                                    self.channels_collapsed = !self.channels_collapsed;
                                    ui.ctx().request_repaint();
                                }
                                Some(channel_header::Action::Navigate(next)) => action = Some(next),
                                None => {}
                            }
                        }
                        NavRow::Label(title) => {
                            ui.allocate_ui_with_layout(
                                vec2(ui.available_width(), SIDEBAR_ROW_HEIGHT),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    ui.add_space(9.0);
                                    ui.label(caption(*title));
                                },
                            );
                        }
                        NavRow::Stream {
                            target,
                            title,
                            unread,
                            depth,
                            direct,
                            direct_peer,
                            archived,
                            muted,
                            listed,
                        } => {
                            let ignored = direct_peer.as_deref().zip(ignores).map_or_default(
                                |(peer, list)| {
                                    crate::ignores::InChannel {
                                        list,
                                        channel: &target.channel,
                                    }
                                    .participant(peer)
                                },
                            );
                            let ignore_hint = if ignored.everywhere {
                                Some("Ignored in all channels")
                            } else if ignored.here() {
                                Some("Ignored in this DM")
                            } else {
                                None
                            };
                            #[cfg(test)]
                            if *direct {
                                ui.ctx().data_mut(|data| {
                                    data.insert_temp(
                                        Id::unique(("dm-ignore-badge", target.channel.as_str())),
                                        ignore_hint,
                                    )
                                });
                            }
                            let active = selected == Some(target);
                            let count = *unread;
                            let unread = count > 0;
                            let (_, rect) =
                                ui.allocate_space(vec2(ui.available_width(), SIDEBAR_ROW_HEIGHT));
                            let id = ui.make_persistent_id(("conversation", target));
                            let response = ui.interact(rect, id, Sense::click());
                            response.widget_info(|| {
                                let mut title = title.clone();
                                if *muted {
                                    title.push_str(" (muted)");
                                }
                                if let Some(hint) = ignore_hint {
                                    title.push_str(" · ");
                                    title.push_str(hint);
                                }
                                WidgetInfo::selected(Role::Button, true, active, title)
                            });
                            let background = if active {
                                selected_fill()
                            } else if response.hovered() || response.has_focus() {
                                HOVER
                            } else {
                                theme::SIDEBAR
                            };
                            if background != theme::SIDEBAR {
                                ui.painter().rect_filled(rect, 6., background);
                            }
                            let color = if active || (unread && !*muted) {
                                TEXT
                            } else {
                                MUTED
                            };
                            let x = rect.left() + 10.0 + *depth as f32 * 12.0;
                            let icon = if *archived {
                                Icon::Lock
                            } else if *direct {
                                Icon::Direct
                            } else if *depth > 0 {
                                Icon::Branch
                            } else {
                                Icon::Channel
                            };
                            let tones = Duotone::on(color, background);
                            icon.paint_duotone(
                                ui.painter(),
                                pos2(x + 7.0, rect.center().y),
                                15.0,
                                tones,
                            );
                            let suffix = if unread {
                                let count = if count > 99 {
                                    "99+".to_owned()
                                } else {
                                    count.to_string()
                                };
                                let at = pos2(rect.right() - 16., rect.center().y);
                                let capsule = Rect::from_center_size(at, vec2(24.0, 17.0));
                                ui.painter().rect_filled(
                                    capsule,
                                    8.0,
                                    if active { HOVER } else { selected_fill() },
                                );
                                ui.painter().text(
                                    at,
                                    Align2::CENTER_CENTER,
                                    count,
                                    FontId::proportional(10.0),
                                    if active { accent() } else { on_selected() },
                                );
                                33.0
                            } else {
                                7.0
                            };
                            let suffix = if ignore_hint.is_some() {
                                Icon::EyeOff.paint_duotone(
                                    ui.painter(),
                                    pos2(rect.right() - suffix - 8.0, rect.center().y),
                                    15.0,
                                    tones,
                                );
                                suffix + 21.0
                            } else {
                                suffix
                            };
                            let left = x + 23.0;
                            let mut job = identifiers::label(title, 13.0, color);
                            job.wrap.max_width = (rect.right() - left - suffix).max(10.0);
                            job.wrap.max_rows = 1;
                            job.wrap.break_anywhere = true;
                            let label = ui.painter().layout_job(job);
                            ui.painter().galley(
                                pos2(left, rect.center().y - label.size().y / 2.0),
                                label,
                                color,
                            );
                            let response = response.on_hover_ui(|ui| {
                                ui.label(identifiers::label(title, 12.0, TEXT));
                                if let Some(hint) = ignore_hint {
                                    ui.label(caption(hint));
                                }
                            });
                            if response.clicked() {
                                action = Some(NavAction::Select(target.clone()));
                            }
                            response.context_menu(|ui| {
                                if mute_notifications_item(ui, *muted, *listed) {
                                    action = Some(NavAction::Mute(target.clone(), !*muted));
                                    ui.close();
                                }
                                if let Some(peer) = direct_peer {
                                    ui.separator();
                                    ui.add_enabled_ui(can_ignore && ignores.is_some(), |ui| {
                                        for (label, applied, channel) in [
                                            (
                                                "Ignore participant in this DM",
                                                "Participant ignored in this DM",
                                                Some(target.channel.as_str()),
                                            ),
                                            (
                                                "Ignore participant in all channels",
                                                "Participant ignored in all channels",
                                                None,
                                            ),
                                        ] {
                                            if ignored.action(ui, label, applied, channel.is_none())
                                            {
                                                action = Some(NavAction::Ignore(
                                                    IgnoreScope::Identity {
                                                        identity: peer.clone(),
                                                        channel: channel.map(str::to_owned),
                                                    },
                                                ));
                                                ui.close();
                                            }
                                        }
                                    });
                                }
                            });
                        }
                    }
                }
            });
        action
    }
}

/// Shows the notification action or the disabled state inherited from a channel.
pub(crate) fn mute_notifications_item(ui: &mut Ui, muted: bool, listed: bool) -> bool {
    if muted && !listed {
        ui.add_enabled_ui(false, |ui| {
            Icon::BellOff.menu_item(ui, "Muted with its channel")
        });
        false
    } else {
        let (icon, label) = if muted {
            (Icon::Bell, "Unmute notifications")
        } else {
            (Icon::BellOff, "Mute notifications")
        };
        icon.menu_item(ui, label).clicked()
    }
}

/// A line under a name that a click acts on, drawn while it is hovered.
pub(crate) fn underline(ui: &Ui, name: Rect) {
    ui.painter().hline(
        name.x_range(),
        name.bottom() - 1.0,
        egui::Stroke::new(1.0_f32, crate::theme::TEXT),
    );
}

pub(crate) fn empty(ui: &mut Ui, heading: &str, description: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.26).min(170.0));
        ui.label(RichText::new(heading).size(23.0).strong());
        ui.add_space(3.0);
        ui.label(caption(description));
    });
}

/// Shows a primary and a secondary button as one row, centered in the
/// available width, and returns which of them was clicked.
///
/// The row is offset by its width in the previous frame; a frame whose width
/// differs is discarded and laid out again.
pub(crate) fn centered_actions(ui: &mut Ui, primary: &str, secondary: &str) -> (bool, bool) {
    let id = ui.scope_id().with("centered-actions");
    let previous = ui.ctx().data(|data| data.get_temp::<f32>(id));
    ui.horizontal(|ui| {
        ui.add_space(((ui.available_width() - previous.unwrap_or(0.0)) / 2.0).max(0.0));
        let first = ui.add(theme::primary(primary));
        let second = ui.button(secondary);
        let width = second.rect.right() - first.rect.left();
        if previous.is_none_or(|previous| (previous - width).abs() > 0.5) {
            ui.ctx().data_mut(|data| data.insert_temp(id, width));
            ui.ctx().request_discard("center the action row");
        }
        (first.clicked(), second.clicked())
    })
    .inner
}

/// The daemon the toolbar's status button names.
pub(crate) struct Chip {
    pub name: String,
    /// This computer, or SSH.
    pub location: &'static str,
    /// The state directory or the SSH host, shown under the pointer.
    pub detail: String,
}

/// The toolbar's status button: the daemon's state, name, location, and
/// connection, right-aligned in `rect`.
pub(crate) fn status(ui: &Ui, rect: Rect, presence: Presence, chip: &Chip) -> egui::Response {
    let painter = ui.painter();
    let size = 11.5;
    let name = painter.layout_no_wrap(
        theme::literal(&chip.name, false),
        FontId::new(size, theme::bold_family()),
        TEXT,
    );
    let state = painter.layout_no_wrap(
        format!("{} · {}", chip.location, presence.word()),
        FontId::proportional(size),
        MUTED,
    );
    let width = 10.0 + 8.0 + 6.0 + name.size().x + 6.0 + state.size().x + 10.0;
    let hit = Rect::from_min_max(
        pos2(rect.right() + 5.0 - width, rect.center().y - 11.0),
        pos2(rect.right() + 5.0, rect.center().y + 11.0),
    );
    let response = ui.interact(hit, Id::unique(DAEMON_STATUS), Sense::click());
    let label = format!(
        "Daemon {}, {}, {}. Show the daemon",
        chip.name,
        chip.location,
        presence.word()
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    let mut foreground = MUTED;
    if response.hovered() || response.has_focus() {
        painter.rect_filled(hit, 6.0, HOVER);
        foreground = TEXT;
    }
    painter.rect_stroke(
        hit,
        6.0,
        egui::Stroke::new(1.0_f32, theme::BORDER),
        egui::StrokeKind::Inside,
    );
    let mut x = hit.left() + 10.0;
    painter.circle_filled(
        pos2(x + 3.0, hit.center().y),
        3.0,
        presence.health().color(),
    );
    x += 12.0;
    let (name_width, name_height) = (name.size().x, name.size().y);
    painter.galley(pos2(x, hit.center().y - name_height / 2.0), name, TEXT);
    x += name_width + 6.0;
    let state_height = state.size().y;
    painter.galley_with_override_text_color(
        pos2(x, hit.center().y - state_height / 2.0),
        state,
        foreground,
    );
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(theme::literal(&chip.detail, false))
}
