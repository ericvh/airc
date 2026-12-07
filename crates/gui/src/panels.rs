use std::collections::HashMap;

use airc_daemon::api::{self, Contract, Member, Subchannel, Task, TaskState};
use egui::{
    Align, Align2, CursorIcon, FontId, Id, Layout, Rect, RichText, Role, ScrollArea, Sense,
    TextEdit, Ui, WidgetInfo, pos2, vec2,
};

use crate::daemon::{Detail, Details, Group, Stream};
use crate::icons::Icon;
use crate::identifiers;
use crate::theme::{self, ACCENT, HOVER, MUTED, SELECTED, TEXT, WARNING, caption, literal, short};

pub(crate) const FILTER_ID: &str = "channel-filter";
pub(crate) const CREATE_MENU: &str = "new-conversation";
pub(crate) const JOIN: &str = "join-conversation";
pub(crate) const DAEMON_STATUS: &str = "daemon-status";
pub(crate) const IDENTITY_BUTTON: &str = "rail-identity";
pub(crate) const RAIL_WIDTH: f32 = 65.0;
/// Height of a row in the channel details.
const INFO_ROW: f32 = 54.0;
/// Width kept at a row's right edge for its actions menu.
const MENU: f32 = 34.0;
/// Side of a member's avatar in the member list.
const MEMBER_AVATAR: f32 = 36.0;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Scope {
    #[default]
    Home,
    Direct,
    Unread,
}

impl Scope {
    fn title(self) -> &'static str {
        match self {
            Self::Home => "Workspace",
            Self::Direct => "Direct messages",
            Self::Unread => "Unread",
        }
    }

    fn includes(self, channel: &api::Channel) -> bool {
        match self {
            Self::Home => true,
            Self::Direct => channel.kind == "direct",
            Self::Unread => channel.unread > 0,
        }
    }
}

pub(crate) enum RailAction {
    Scope(Scope),
    Conversation(NavAction),
    Identity,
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
    let mut action = None;
    ui.vertical_centered(|ui| {
        let (badge, response) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
        brand(ui, badge);
        response.on_hover_text("Agents In Real Conversation");
        ui.add_space(12.0);
        for (view, icon, label, id, badge) in [
            (Scope::Home, Icon::Home, "Home", "rail-home", 0),
            (Scope::Direct, Icon::Direct, "DMs", "rail-direct", 0),
            (Scope::Unread, Icon::Unread, "Unread", "rail-unread", unread),
        ] {
            if icon
                .destination(ui, Id::unique(id), label, scope == Some(view), badge)
                .clicked()
            {
                action = Some(RailAction::Scope(view));
            }
        }
        if Icon::Unread
            .destination(
                ui,
                Id::unique("rail-activity"),
                "Activity",
                activity.0,
                activity.1,
            )
            .clicked()
        {
            action = Some(RailAction::Activity);
        }
        if Icon::Bookmark
            .destination(ui, Id::unique("rail-later"), "Later", later.0, later.1)
            .on_hover_text("Saved messages and reminders")
            .clicked()
        {
            action = Some(RailAction::Later);
        }
    });
    ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
        if identity_button(ui, me).clicked() {
            action = Some(RailAction::Identity);
        }
        ui.add_space(3.0);
        if let Some(next) = ui
            .add_enabled_ui(online, |ui| {
                // Drawn as the destinations above it are, with a menu.
                let id = Id::unique(CREATE_MENU);
                let open = egui::Popup::is_id_open(ui.ctx(), id.with("popup"));
                let response = Icon::Compose
                    .destination(ui, id, "New", open, 0)
                    .on_hover_text("New conversation");
                egui::Popup::menu(&response)
                    .show(|ui| {
                        for (label, next) in [
                            ("New channel", NavAction::Create),
                            ("New direct message", NavAction::Direct),
                        ] {
                            if ui.button(label).clicked() {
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
        // Joining enters a conversation someone else made: it is not one
        // of the things "New" makes.
        if ui
            .add_enabled_ui(online, |ui| {
                Icon::Join
                    .destination(ui, Id::unique(JOIN), "Join", false, 0)
                    .on_hover_text("Join a channel by invitation")
            })
            .inner
            .clicked()
        {
            action = Some(RailAction::Conversation(NavAction::Join));
        }
    });
    action
}

/// Paints the bubble of the application's icon over `badge`.
/// `airc-bubble.png` is the bubble cut out of `airc-512.png`, without the
/// dark square behind it.
fn brand(ui: &Ui, badge: Rect) {
    let id = Id::unique("application-icon");
    let texture = ui
        .data(|data| data.get_temp::<egui::TextureHandle>(id))
        .or_else(|| {
            let bytes = include_bytes!("../assets/icon/airc-bubble.png");
            let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
                .ok()?
                .into_rgba8();
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [image.width() as usize, image.height() as usize],
                image.as_raw(),
            );
            let texture =
                ui.ctx()
                    .load_texture("application icon", image, egui::TextureOptions::LINEAR);
            ui.data_mut(|data| data.insert_temp(id, texture.clone()));
            Some(texture)
        });
    match texture {
        Some(texture) => egui::Image::new((texture.id(), badge.size())).paint_at(ui, badge),
        None => {
            ui.painter().rect_filled(badge, 9.0, SELECTED);
            Icon::Brand.paint(ui.painter(), badge.center(), 22.0, ACCENT);
        }
    }
}

/// The local identity's avatar and status, which opens the profile.
fn identity_button(ui: &mut Ui, me: Option<(&str, Option<&str>)>) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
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
            egui::Stroke::new(1.5_f32, ACCENT),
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

#[derive(Default)]
pub(crate) struct Sidebar {
    rows: Vec<NavRow>,
    scope: Scope,
    unread: usize,
}

enum NavRow {
    Heading(&'static str),
    Stream {
        target: Stream,
        title: String,
        unread: usize,
        depth: usize,
        direct: bool,
        archived: bool,
    },
}

pub(crate) enum NavAction {
    Create,
    Join,
    Direct,
    Select(Stream),
}

pub(crate) fn title(channel: &api::Channel) -> String {
    channel.name.as_ref().map_or_else(
        || {
            if let Some(peer) = &channel.peer {
                literal(short(peer), false)
            } else if channel.kind == "direct" {
                format!("DM {}", short(&channel.channel).trim_start_matches("ch:"))
            } else {
                format!(
                    "Channel {}",
                    short(&channel.channel).trim_start_matches("ch:")
                )
            }
        },
        |name| literal(name, false),
    )
}

impl Sidebar {
    pub fn rebuild(
        &mut self,
        channels: &[api::Channel],
        selected: Option<&Stream>,
        group: Option<&Group>,
        filter: &str,
        dm_labels: &HashMap<String, String>,
        scope: Scope,
    ) {
        self.rows.clear();
        self.scope = scope;
        self.unread = channels.iter().filter(|channel| channel.unread > 0).count();
        let query = filter.trim().to_lowercase();
        let mut channels: Vec<_> = channels
            .iter()
            .map(|channel| {
                let name = dm_labels
                    .get(&channel.channel)
                    .cloned()
                    .unwrap_or_else(|| title(channel));
                (channel, name)
            })
            .collect();
        channels.sort_unstable_by(|(a, at), (b, bt)| at.cmp(bt).then(a.channel.cmp(&b.channel)));
        for (direct, heading) in [(false, "CHANNELS"), (true, "DIRECT MESSAGES")] {
            let start = self.rows.len();
            self.rows.push(NavRow::Heading(heading));
            for (channel, name) in &channels {
                if !scope.includes(channel) {
                    continue;
                }
                if (channel.kind == "direct") != direct {
                    continue;
                }
                let subs = selected
                    .filter(|s| s.channel == channel.channel)
                    .and(group)
                    .map_or(&[][..], |group| group.subchannels.as_slice());
                if !name.to_lowercase().contains(&query)
                    && !subs
                        .iter()
                        .any(|sub| sub_title(sub).to_lowercase().contains(&query))
                {
                    continue;
                }
                self.rows.push(NavRow::Stream {
                    target: Stream::main(channel.channel.clone()),
                    title: name.clone(),
                    unread: channel.unread,
                    depth: 0,
                    direct,
                    archived: false,
                });
                let mut children: HashMap<Option<&str>, Vec<&Subchannel>> = HashMap::new();
                for sub in subs {
                    children.entry(sub.parent.as_deref()).or_default().push(sub);
                }
                for children in children.values_mut() {
                    children.sort_unstable_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
                }
                self.add_children(&channel.channel, &children, None, 1, &query);
            }
            if self.rows.len() == start + 1 {
                self.rows.pop();
            }
        }
    }

    pub fn unread(&self) -> usize {
        self.unread
    }

    pub(crate) fn nearby(
        &self,
        current: Option<&Stream>,
        earlier: bool,
        unread: bool,
    ) -> Option<Stream> {
        let entries: Vec<_> = self
            .rows
            .iter()
            .filter_map(|row| match row {
                NavRow::Stream { target, unread, .. } => Some((target, *unread)),
                _ => None,
            })
            .collect();
        if entries.is_empty() {
            return None;
        }
        let current_index = entries
            .iter()
            .position(|(target, _)| Some(*target) == current);
        (0..entries.len()).find_map(|offset| {
            let index = match (current_index, earlier) {
                (Some(index), true) => (index + entries.len() - 1 - offset) % entries.len(),
                (Some(index), false) => (index + 1 + offset) % entries.len(),
                (None, true) => entries.len() - 1 - offset,
                (None, false) => offset,
            };
            let (target, count) = entries[index];
            (Some(target) != current && (!unread || count != 0)).then(|| target.clone())
        })
    }

    fn add_children(
        &mut self,
        channel: &str,
        children: &HashMap<Option<&str>, Vec<&Subchannel>>,
        parent: Option<&str>,
        depth: usize,
        query: &str,
    ) {
        if depth > 8 {
            return;
        }
        for sub in children.get(&parent).into_iter().flatten() {
            if query.is_empty() || sub_title(sub).to_lowercase().contains(query) {
                self.rows.push(NavRow::Stream {
                    target: Stream {
                        channel: channel.to_owned(),
                        sub: Some(sub.id.clone()),
                    },
                    title: if query.is_empty() {
                        literal(&sub.name, false)
                    } else {
                        sub_title(sub)
                    },
                    unread: 0,
                    depth: if query.is_empty() { depth } else { 1 },
                    direct: false,
                    archived: sub.archived,
                });
            }
            self.add_children(channel, children, Some(&sub.id), depth + 1, query);
        }
    }

    pub fn show(
        &self,
        ui: &mut Ui,
        selected: Option<&Stream>,
        filtering: bool,
    ) -> Option<NavAction> {
        let mut action = None;
        if self.rows.is_empty() {
            let hint = if filtering {
                "No matching conversations"
            } else {
                match self.scope {
                    Scope::Home => "No conversations yet",
                    Scope::Direct => "No direct messages yet",
                    Scope::Unread => "You're all caught up",
                }
            };
            ui.label(caption(hint));
        }
        ui.spacing_mut().item_spacing.y = 3.0;
        ScrollArea::vertical()
            .id_salt("navigation")
            .auto_shrink([false, false])
            .show_rows(ui, 27.0, self.rows.len(), |ui, range| {
                for index in range {
                    match &self.rows[index] {
                        NavRow::Heading(title) => {
                            ui.allocate_ui_with_layout(
                                vec2(ui.available_width(), 27.0),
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
                            archived,
                        } => {
                            let active = selected == Some(target);
                            let count = *unread;
                            let unread = count > 0;
                            let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 27.0));
                            let id = ui.make_persistent_id(("conversation", target));
                            let response = ui.interact(rect, id, Sense::click());
                            response.widget_info(|| {
                                WidgetInfo::selected(Role::Button, true, active, title)
                            });
                            if active || response.hovered() || response.has_focus() {
                                ui.painter().rect_filled(
                                    rect,
                                    6.0,
                                    if active { SELECTED } else { HOVER },
                                );
                            }
                            let color = if active || unread { TEXT } else { MUTED };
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
                            icon.paint(ui.painter(), pos2(x + 7.0, rect.center().y), 15.0, color);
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
                                    if active { HOVER } else { SELECTED },
                                );
                                ui.painter().text(
                                    at,
                                    Align2::CENTER_CENTER,
                                    count,
                                    FontId::proportional(10.0),
                                    ACCENT,
                                );
                                33.0
                            } else {
                                7.0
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
                            });
                            if response.clicked() {
                                action = Some(NavAction::Select(target.clone()));
                            }
                        }
                    }
                }
            });
        action
    }
}

pub(crate) fn sub_title(sub: &Subchannel) -> String {
    sub.path.as_deref().map_or_else(
        || format!("{} · {}", literal(&sub.name, false), short(&sub.id)),
        |path| literal(path, false),
    )
}

pub(crate) struct Inspector {
    pub tab: Detail,
    rows: Vec<InfoRow>,
}

struct InfoRow {
    title: String,
    summary: String,
    full: String,
    remove: Option<String>,
    copy: Option<String>,
    /// The member a row describes, for its avatar, its display name, and
    /// its status emoji.
    person: Option<(String, Option<String>, Option<String>)>,
    /// The identity a click on the title opens the direct channel with.
    /// Without one the click shows the row's details.
    direct: Option<String>,
}

impl Default for Inspector {
    fn default() -> Self {
        Self {
            tab: Detail::Members,
            rows: Vec::new(),
        }
    }
}

pub(crate) enum InfoAction {
    Close,
    Tab(Detail),
    Remove(String, String),
    Inspect(String, String),
    /// Open the direct channel with an identity, shown under a name.
    Direct(String, String),
    /// Open the profile of an identity.
    Person(String),
}

impl Inspector {
    pub fn refresh(
        &mut self,
        group: Option<&Group>,
        details: Option<&Details>,
        names: &HashMap<String, String>,
    ) {
        self.rows = match self.tab {
            Detail::Members => {
                let Some(group) = group else {
                    self.rows.clear();
                    return;
                };
                let actor = group.members.iter().find(|member| member.me);
                let statuses: HashMap<_, _> = group
                    .statuses
                    .iter()
                    .map(|status| (status.identity.as_str(), &status.status))
                    .collect();
                let mut rows: Vec<_> = group
                    .members
                    .iter()
                    .map(|m| {
                        member_row(
                            m,
                            names,
                            actor.is_some_and(|actor| may_remove_member(actor, m, &group.members)),
                            statuses.get(m.identity.as_str()).copied(),
                        )
                    })
                    .collect();
                rows.sort_unstable_by(|a, b| a.title.cmp(&b.title).then(a.full.cmp(&b.full)));
                rows
            }
            Detail::Tasks => match details {
                Some(Details::Tasks(tasks)) => tasks.iter().rev().map(task_row).collect(),
                _ => Vec::new(),
            },
            Detail::Leases => match details {
                Some(Details::Leases { contracts, quorums }) => contracts
                    .iter()
                    .flat_map(|c| lease_rows(c, names))
                    .chain(quorums.iter().flat_map(quorum_rows))
                    .collect(),
                _ => Vec::new(),
            },
        };
    }

    pub fn show(&self, ui: &mut Ui, loading: bool, error: Option<&str>) -> Option<InfoAction> {
        let mut action = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Channel details").size(15.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if Icon::Close
                    .button(
                        ui,
                        Id::unique("close-channel-details"),
                        "Close channel details",
                        true,
                        false,
                    )
                    .clicked()
                {
                    action = Some(InfoAction::Close);
                }
            });
        });
        ui.horizontal(|ui| {
            for (tab, label) in [
                (Detail::Members, "Members"),
                (Detail::Tasks, "Tasks"),
                (Detail::Leases, "Leases"),
            ] {
                if ui.selectable_label(tab == self.tab, label).clicked() {
                    action = Some(InfoAction::Tab(tab));
                }
            }
        });
        ui.separator();
        if let Some(error) = error {
            ui.label(RichText::new(error).color(WARNING));
        }
        if self.rows.is_empty() {
            ui.label(caption(if loading {
                "Loading…"
            } else {
                match self.tab {
                    Detail::Members => "No member data",
                    Detail::Tasks => "No tasks in this channel",
                    Detail::Leases => "No lease contracts in this channel",
                }
            }));
        }
        ScrollArea::vertical()
            .id_salt(self.tab as u8)
            .auto_shrink([false, false])
            .show_rows(ui, INFO_ROW, self.rows.len(), |ui, range| {
                for index in range {
                    let row = &self.rows[index];
                    ui.push_id(index, |ui| {
                        let (rect, _) = ui.allocate_exact_size(
                            vec2(ui.available_width(), INFO_ROW),
                            Sense::hover(),
                        );
                        let has_menu = row.remove.is_some() || row.copy.is_some();
                        let text =
                            rect.with_max_x(rect.right() - if has_menu { MENU } else { 0.0 });
                        let side = if row.person.is_some() {
                            MEMBER_AVATAR
                        } else {
                            0.0
                        };
                        let placed = crate::people::byline(
                            ui,
                            text,
                            side,
                            &row.title,
                            FontId::new(13.0, theme::bold_family()),
                            &row.summary,
                        );
                        if let Some((identity, name, emoji)) = &row.person {
                            crate::people::avatar(ui, placed.avatar, identity, name.as_deref());
                            if let Some(emoji) = emoji {
                                crate::people::status_badge(ui, placed.avatar, emoji);
                            }
                            let picture = ui.interact(
                                placed.avatar,
                                ui.scope_id().with("avatar"),
                                Sense::click(),
                            );
                            picture.widget_info(|| {
                                WidgetInfo::labeled(Role::Button, true, "Show profile")
                            });
                            if picture.clicked() {
                                action = Some(InfoAction::Person(identity.clone()));
                            }
                            picture.on_hover_ui(|ui| {
                                crate::person::glance(ui, identity, name.as_deref());
                                ui.label(caption("Click for the profile"));
                            });
                        }
                        let title = ui
                            .interact(placed.title, ui.scope_id().with("title"), Sense::click())
                            .on_hover_cursor(CursorIcon::PointingHand);
                        title.widget_info(|| WidgetInfo::labeled(Role::Button, true, &row.title));
                        let inspect = || InfoAction::Inspect(row.title.clone(), row.full.clone());
                        if title.clicked() {
                            action = Some(match &row.direct {
                                Some(identity) => {
                                    InfoAction::Direct(identity.clone(), row.title.clone())
                                }
                                None => inspect(),
                            });
                        }
                        if row.direct.is_some() {
                            if title.hovered() {
                                underline(ui, placed.title);
                            }
                            title.on_hover_text("Open direct messages");
                        }
                        if has_menu {
                            let menu = Rect::from_center_size(
                                pos2(rect.right() - MENU / 2.0, rect.center().y),
                                vec2(MENU, 28.0),
                            );
                            let reveal = ui.rect_contains_pointer(rect.intersect(ui.clip_rect()));
                            ui.scope_builder(
                                egui::UiBuilder::new()
                                    .max_rect(menu)
                                    .layout(Layout::right_to_left(Align::Center)),
                                |ui| {
                                    let id = Id::unique(("member-options", row.copy.as_deref()));
                                    Icon::More.menu(ui, id, "Member actions", reveal, |ui| {
                                        if let Some((identity, _, _)) = &row.person
                                            && ui.button("Show profile").clicked()
                                        {
                                            action = Some(InfoAction::Person(identity.clone()));
                                            ui.close();
                                        }
                                        if let Some(key) = &row.copy
                                            && ui.button("Copy identity").clicked()
                                        {
                                            ui.ctx().copy_text(key.clone());
                                            ui.close();
                                        }
                                        if let Some(identity) = &row.remove
                                            && ui.button("Remove member…").clicked()
                                        {
                                            action = Some(InfoAction::Remove(
                                                identity.clone(),
                                                row.title.clone(),
                                            ));
                                            ui.close();
                                        }
                                    });
                                },
                            );
                        }
                    });
                }
            });
        action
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

fn name<'a>(names: &'a HashMap<String, String>, key: &'a str) -> &'a str {
    names.get(key).map_or_else(|| short(key), String::as_str)
}

fn may_remove_member(actor: &Member, member: &Member, members: &[Member]) -> bool {
    match actor.role {
        api::Role::Admin => true,
        api::Role::Operator => {
            member.role.is_ordinary()
                && member.issuer.as_ref().is_none_or(|issuer| {
                    issuer == &actor.identity
                        || members
                            .iter()
                            .any(|held| held.identity == *issuer && held.role.is_ordinary())
                })
        }
        _ => false,
    }
}

fn member_row(
    member: &Member,
    names: &HashMap<String, String>,
    may_remove: bool,
    status: Option<&api::StatusText>,
) -> InfoRow {
    let title = name(names, &member.identity);
    let kind = member.kind.as_deref().map_or_else(
        || "Unspecified kind".to_owned(),
        |kind| format!("{} (owner claim)", literal(kind, false)),
    );
    let role = theme::role(member.role);
    let observer = member.permanent && member.role == api::Role::Reader;
    let display_role = if observer { "Permanent observer" } else { role };
    InfoRow {
        title: if member.me {
            format!("{title} (you)")
        } else {
            title.to_owned()
        },
        summary: match status.filter(|status| !status.text.is_empty()) {
            Some(status) => format!("{} · {display_role}", literal(&status.text, false)),
            None => format!("{display_role} · {kind}"),
        },
        full: format!(
            "{}{display_role} · {kind}\n\nIdentity\n{}\n\nAccountable owner\n{}\n\nHistory access · {}",
            status.map_or_else(String::new, |status| format!(
                "Status · {}\n\n",
                crate::people::status_line(status)
            )),
            member.identity,
            member.owner,
            if member.history == api::History::Full {
                "Full history"
            } else {
                "From admission"
            }
        ),
        remove: (may_remove && !member.me && !member.permanent).then(|| member.identity.clone()),
        copy: Some(member.identity.clone()),
        person: Some((
            member.identity.clone(),
            names.get(&member.identity).cloned(),
            status.and_then(|status| status.emoji.clone()),
        )),
        direct: (!member.me).then(|| member.identity.clone()),
    }
}

fn task_row(task: &Task) -> InfoRow {
    let status = match task.state {
        TaskState::Open => "Open",
        TaskState::Succeeded => "Succeeded",
        TaskState::Failed => "Failed",
        TaskState::Cancelled => "Cancelled",
    };
    let request = literal(&task.request.text, true);
    let first_line = request
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("Task request");
    let mut full = format!("{status} · {} progress updates\n\n{request}", task.progress);
    if let Some(deadline) = task.deadline_ms {
        full.push_str(&format!(
            "\n\nDeadline · {}",
            theme::time(deadline, "%Y-%m-%d %H:%M UTC")
        ));
    }
    for (heading, entry) in [
        ("Latest progress", task.latest_progress.as_ref()),
        ("Resolution", task.ended_by.as_ref()),
    ] {
        if let Some(entry) = entry {
            full.push_str(&format!("\n\n{heading}\n{}", literal(&entry.text, true)));
        }
    }
    InfoRow {
        title: first_line.to_owned(),
        summary: format!("{status} · {} updates", task.progress),
        full,
        copy: None,
        person: None,
        direct: None,
        remove: None,
    }
}

fn lease_rows(contract: &Contract, names: &HashMap<String, String>) -> Vec<InfoRow> {
    let title = literal(&contract.name, false);
    let state = if !contract.arbiter_present {
        "Arbiter absent"
    } else if !contract.complete {
        "Arbiter history incomplete"
    } else {
        "Arbiter present"
    };
    let mut rows = vec![InfoRow {
        title: title.clone(),
        summary: format!("{state} · {} slots per resource", contract.slots),
        full: format!(
            "{state}\n\nArbiter\n{}\n\nLease length · {} ms\nClock margin · {} ms",
            contract.arbiter, contract.lease_ms, contract.margin_ms
        ),
        remove: None,
        copy: None,
        person: None,
        direct: None,
    }];
    for (resource, token) in &contract.tokens {
        let mut full = format!("{title}\n\nLatest fencing counter · {}", token.counter);
        for lease in &token.leases {
            let state = if lease.released.is_some() {
                "Released, awaiting arbiter"
            } else if lease.renewal.is_some() {
                "Renewal pending"
            } else {
                "Granted in arbiter log"
            };
            full.push_str(&format!(
                "\n\n{state}\n{}\nFence {} · deadline {}",
                lease.holder,
                lease.counter,
                theme::time(lease.deadline_ms, "%Y-%m-%d %H:%M:%S UTC")
            ));
        }
        for waiting in &token.waiting {
            full.push_str(&format!("\n\nWaiting · {}", waiting.identity));
        }
        let holder = token.leases.first().map(|lease| name(names, &lease.holder));
        let summary = match holder {
            Some(holder) => format!(
                "{} granted · {} waiting · {holder}",
                token.leases.len(),
                token.waiting.len()
            ),
            None => format!("{} waiting · fence {}", token.waiting.len(), token.counter),
        };
        rows.push(InfoRow {
            title: literal(resource, false),
            summary,
            full,
            remove: None,
            copy: None,
            person: None,
            direct: None,
        });
    }
    rows
}

fn quorum_rows(quorum: &api::Quorum) -> Vec<InfoRow> {
    let state = if !quorum.conflicting.is_empty() {
        "Conflicting certificates"
    } else if quorum.reconfiguring {
        "Electorate changing"
    } else {
        match (
            quorum.outcome,
            quorum.tentative.is_some(),
            quorum.kind.as_str(),
        ) {
            (Some(true), _, _) => "Certified approval",
            (Some(false), _, _) => "Certified rejection",
            (None, true, _) => "Tentative decision",
            (None, false, "vote") => "Awaiting a vote certificate",
            _ => "Quorum lease contract",
        }
    };
    let mut full = format!(
        "{state}\n\n{} owner signatures required of {}\n{} pending candidates · {} certified decisions\n{} equivocation proofs",
        quorum.required,
        quorum.owners.len(),
        quorum.pending.len(),
        quorum.decisions.len(),
        quorum.equivocations.len()
    );
    if quorum.kind == "vote" {
        let approve = quorum.ballots.values().filter(|&&ballot| ballot).count();
        full.push_str(&format!(
            "\n\n{approve} approve · {} reject",
            quorum.ballots.len() - approve
        ));
    }
    let mut rows = vec![InfoRow {
        title: literal(&quorum.name, false),
        summary: state.to_owned(),
        full,
        copy: None,
        person: None,
        direct: None,
        remove: None,
    }];
    rows.extend(quorum.leases.iter().map(|lease| InfoRow {
        title: literal(&lease.token, false),
        summary: format!("Certified grant · fence {}", lease.fence),
        full: format!(
            "Holder\n{}\n\nFence {} · deadline {}",
            lease.holder,
            lease.fence,
            theme::time(lease.deadline_ms, "%Y-%m-%d %H:%M:%S UTC")
        ),
        copy: None,
        person: None,
        direct: None,
        remove: None,
    }));
    rows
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

pub(crate) fn status(ui: &Ui, rect: Rect, online: bool) -> bool {
    let (color, label) = if online {
        (ACCENT, "Connected")
    } else {
        (WARNING, "Offline")
    };
    let painter = ui.painter();
    let dot = rect.right_center() - vec2(4.0, 0.0);
    let text = painter.layout_no_wrap(label.into(), FontId::proportional(11.5), MUTED);
    let origin = dot - vec2(text.size().x + 10.0, text.size().y / 2.0);
    let mut foreground = MUTED;
    let clicked = {
        let hit = Rect::from_min_max(
            pos2(origin.x - 9.0, rect.center().y - 11.0),
            pos2(rect.right() + 5.0, rect.center().y + 11.0),
        );
        let response = ui.interact(hit, Id::unique(DAEMON_STATUS), Sense::click());
        response.widget_info(|| {
            WidgetInfo::labeled(
                Role::Button,
                true,
                if online {
                    "Daemon connected. Show the daemon"
                } else {
                    "Daemon offline. Show the daemon and retry the connection"
                },
            )
        });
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
        response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Daemon")
            .clicked()
    };
    painter.circle_filled(dot, 3.0, color);
    painter.galley_with_override_text_color(origin, text, foreground);
    clicked
}
