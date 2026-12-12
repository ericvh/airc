//! The settings window: a navigation on the left and the rows of the
//! chosen pane on the right. It gathers the account (profile, status,
//! identity, ignored chat), the preferences of this device, and the daemon the
//! application is attached to with its peers, network, and the other
//! daemons it can attach to.

use std::collections::HashMap;

use airc_api::api::{IgnoreScope, Ignores, OwnerHistory};
use egui::{
    Align, Align2, Context, FontId, Frame, Id, Layout, Margin, Modal, Rect, RichText, ScrollArea,
    Sense, Stroke, TextureHandle, Ui, UiBuilder, pos2, vec2,
};

use crate::daemon::Workspace;
use crate::icons::Duotone;
use crate::icons::settings::Glyph;
use crate::people;
use crate::preferences::Preferences;
use crate::profile::{self, ProfileAction, ProfilePane};
use crate::service::{Choices, DaemonPane, PaneAction, Section};
use crate::theme::{
    self, BORDER, ERROR, HOVER, MUTED, SIDEBAR, TEXT, caption, literal, selected_fill,
};
use crate::widgets;

mod device;
mod ignored;
mod inspection;
#[cfg(test)]
mod inspector;
pub(crate) mod rows;

/// The most the window takes.
pub(crate) const SIZE: egui::Vec2 = vec2(800.0, 620.0);
/// What the window leaves free around it.
pub(crate) const WINDOW_MARGIN: f32 = 18.0;
/// Width of the navigation.
pub(crate) const NAVIGATION: f32 = 200.0;
/// Height from which the navigation is drawn at its full size.
pub(crate) const ROOMY: f32 = 500.0;
/// Height of the bar of buttons fixed to the bottom of a pane.
pub(crate) const FOOTER: f32 = 52.0;
/// The id of the button that closes the window.
pub(crate) const CLOSE: &str = "settings-close";

/// What the user needs when the connected daemon predates ignore rules.
pub(crate) const IGNORES_REQUIRE_UPGRADE: &str = "Ignored chat requires a newer AiRC daemon.";

/// Why the ignored chat pane could not load the rules.
pub(crate) enum IgnoreListError {
    /// The daemon does not recognize the ignore-list operation.
    RequiresUpgrade,
    /// The request failed and can be tried again.
    Request(String),
}

/// A destination of the navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Pane {
    /// The picture, display name, and description others see.
    Profile,
    /// The status beside the name.
    Status,
    /// The contact token and the keys.
    Identity,
    /// The account's ignores.
    IgnoredChat,
    /// The accent colour and the form of the time of day.
    Appearance,
    /// The key that sends, and the quick reactions.
    Messages,
    /// Do not disturb.
    Notifications,
    /// What leaves this device and what the system is given.
    Privacy,
    /// Reader-controlled GitHub CLI previews.
    Integrations,
    /// The shortcuts of the desktop commands.
    Keyboard,
    /// The state of the attached daemon, its service, and its facts.
    Daemon,
    /// Recent messages, journal records and packet traffic.
    DaemonActivity,
    /// The peers the daemon keeps.
    Peers,
    /// The keyless mailboxes registered in the daemon's channels.
    Mailboxes,
    /// The daemon's routing and discovery.
    Network,
    /// The other daemons the application can attach to.
    Daemons,
}

impl Pane {
    /// The account's panes, the preferences of this device, then the
    /// daemon and what it connects to.
    const GROUPS: [(&'static str, &'static [Self]); 3] = [
        (
            "Account",
            &[
                Self::Profile,
                Self::Status,
                Self::Identity,
                Self::IgnoredChat,
            ],
        ),
        (
            "This device",
            &[
                Self::Appearance,
                Self::Messages,
                Self::Notifications,
                Self::Privacy,
                Self::Integrations,
                Self::Keyboard,
            ],
        ),
        (
            "Connections",
            &[
                Self::Daemon,
                Self::DaemonActivity,
                Self::Peers,
                Self::Mailboxes,
                Self::Network,
                Self::Daemons,
            ],
        ),
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Profile => "Profile",
            Self::Status => "Status",
            Self::Identity => "Identity",
            Self::IgnoredChat => "Ignored chat",
            Self::Appearance => "Appearance",
            Self::Messages => "Messages",
            Self::Notifications => "Notifications",
            Self::Privacy => "Privacy",
            Self::Integrations => "Integrations",
            Self::Keyboard => "Keyboard shortcuts",
            Self::Daemon => "Daemon",
            Self::DaemonActivity => "Daemon activity",
            Self::Peers => "Peers",
            Self::Mailboxes => "Mailboxes",
            Self::Network => "Network",
            Self::Daemons => "Other daemons",
        }
    }

    fn glyph(self) -> Glyph {
        match self {
            Self::Profile => Glyph::Profile,
            Self::Status => Glyph::Status,
            Self::Identity => Glyph::Identity,
            Self::IgnoredChat => Glyph::IgnoredChat,
            Self::Appearance => Glyph::Appearance,
            Self::Messages => Glyph::Messages,
            Self::Notifications => Glyph::Notifications,
            Self::Privacy => Glyph::Privacy,
            Self::Integrations => Glyph::Forge,
            Self::Keyboard => Glyph::Keyboard,
            Self::Daemon => Glyph::Daemon,
            Self::DaemonActivity => Glyph::DaemonActivity,
            Self::Peers => Glyph::Peers,
            Self::Mailboxes => Glyph::Mailboxes,
            Self::Network => Glyph::Network,
            Self::Daemons => Glyph::Daemons,
        }
    }

    /// Whether the pane shows or edits the identity, which needs a daemon
    /// that has answered.
    fn account(self) -> bool {
        matches!(
            self,
            Self::Profile | Self::Status | Self::Identity | Self::IgnoredChat
        )
    }

    /// The connection pane this is, if it is one.
    fn section(self) -> Option<Section> {
        match self {
            Self::Daemon | Self::DaemonActivity => Some(Section::Daemon),
            Self::Peers => Some(Section::Peers),
            Self::Mailboxes => Some(Section::Mailboxes),
            Self::Network => Some(Section::Network),
            Self::Daemons => Some(Section::Daemons),
            _ => None,
        }
    }

    fn of(section: Section) -> Self {
        match section {
            Section::Daemon => Self::Daemon,
            Section::Peers => Self::Peers,
            Section::Mailboxes => Self::Mailboxes,
            Section::Network => Self::Network,
            Section::Daemons => Self::Daemons,
        }
    }
}

/// What the window asks of the application.
pub(crate) enum WindowAction {
    /// Close the window.
    Close,
    /// Offer to issue a compact contact for this identity.
    IssueContact,
    /// An account pane or a preference.
    Profile(ProfileAction),
    /// Read the attached identity's ignores.
    ReadIgnores,
    /// Add or remove an ignore.
    SetIgnore(IgnoreScope, bool),
    /// Move legacy notification rules into the selected daemon's policy.
    ImportMutes,
    /// A connection pane.
    Daemon(PaneAction),
}

/// What the window shows of the application in one frame.
pub(crate) struct Shown<'a> {
    /// The workspace, once a daemon has answered.
    pub workspace: Option<&'a Workspace>,
    /// This identity's picture.
    pub face: Option<&'a TextureHandle>,
    pub preferences: &'a Preferences,
    /// A write to the daemon is under way.
    pub pending: bool,
    /// The daemon answers.
    pub online: bool,
    /// The attached identity's ignores, once read.
    pub ignores: Option<&'a Result<Ignores, IgnoreListError>>,
    /// Owner key histories available to the acting identity.
    pub ignore_owners: Option<&'a Result<Vec<OwnerHistory>, String>>,
    pub mute_import: Option<MuteImport<'a>>,
    /// Escaped display names read from participant cards.
    pub known_names: &'a HashMap<String, String>,
    pub choices: Choices<'a>,
}

pub(crate) struct MuteImport<'a> {
    pub target: &'a crate::settings::MuteTarget,
    pub remaining: usize,
    pub ready: bool,
    pub legacy_daemon: bool,
    pub report: &'a [String],
}

/// The settings window.
pub(crate) struct SettingsWindow {
    pane: Pane,
    /// The form of the account panes, with the identity it was filled in
    /// from.
    account: Option<(String, ProfilePane)>,
    daemon: DaemonPane,
    /// Why a change in the chosen pane failed.
    error: Option<String>,
    ignore_owner: String,
    ignores_visible: bool,
    inspection: Option<Box<inspection::Inspector>>,
}

impl SettingsWindow {
    /// The window open at `pane`. `daemon` is the state of the connection
    /// panes for the daemon the application is attached to.
    pub(crate) fn new(pane: Pane, workspace: Option<&Workspace>, daemon: DaemonPane) -> Self {
        let mut window = Self {
            pane,
            account: None,
            daemon,
            error: None,
            ignore_owner: String::new(),
            ignores_visible: false,
            inspection: None,
        };
        window.follow(workspace);
        window.show_pane(pane);
        window
    }

    /// Shows `pane`.
    pub(crate) fn show_pane(&mut self, pane: Pane) {
        if pane != Pane::DaemonActivity {
            self.inspection = None;
        }
        self.pane = pane;
        if let Some(section) = pane.section() {
            self.daemon.show_section(section);
        }
    }

    /// The form of the account panes, once a daemon has answered.
    pub(crate) fn account(&mut self) -> Option<&mut ProfilePane> {
        self.account.as_mut().map(|(_, form)| form)
    }

    /// The state of the connection panes.
    pub(crate) fn daemon(&mut self) -> &mut DaemonPane {
        &mut self.daemon
    }

    /// Whether local daemons are still being listed.
    #[cfg(test)]
    pub(crate) fn listing(&self) -> bool {
        self.daemon.listing()
    }

    /// Shows why the preferences were not saved.
    pub(crate) fn preferences_error(&mut self, error: String) {
        self.error = Some(error);
    }

    /// Shows a failed ignore write while its pane is open.
    pub(crate) fn show_ignore_error(&mut self, error: &str) -> bool {
        if self.pane != Pane::IgnoredChat {
            return false;
        }
        self.error = Some(error.to_owned());
        true
    }

    /// Fills the account form in from the identity of `workspace` when it
    /// is another than the form's.
    fn follow(&mut self, workspace: Option<&Workspace>) {
        if let Some(workspace) = workspace {
            let identity = &workspace.identity.identity;
            if self.account.as_ref().is_none_or(|(of, _)| of != identity) {
                self.account = Some((identity.clone(), ProfilePane::new(workspace)));
            }
        }
    }

    /// Draws the window and returns what it asks for.
    pub(crate) fn show(&mut self, ctx: &Context, shown: &Shown<'_>) -> Vec<WindowAction> {
        let mut actions = Vec::new();
        self.follow(shown.workspace);
        let workspace = shown.workspace.filter(|_| self.account.is_some());
        if self.pane.account() && workspace.is_none() {
            self.show_pane(Pane::Daemon);
        }
        let status = workspace
            .map(|workspace| &workspace.identity)
            .filter(|_| shown.online);
        let connections = self.pane.section().is_some();
        if let Some(action) = self.daemon.begin(ctx, status, &shown.choices, connections) {
            actions.push(WindowAction::Daemon(action));
        }
        let size = (ctx.content_rect().size() - egui::Vec2::splat(2.0 * WINDOW_MARGIN))
            .min(SIZE)
            .max(egui::Vec2::splat(1.0));
        let id = Id::unique("settings-window");
        let modal = Modal::new(id)
            .area(Modal::default_area(id).default_size(size))
            .frame(
                Frame::popup(&ctx.global_style())
                    .inner_margin(Margin::same(0))
                    .corner_radius(14),
            );
        let result = modal.show(ctx, |ui| {
            ui.set_min_size(size);
            ui.set_max_size(size);
            let rect = Rect::from_min_size(ui.max_rect().min, size);
            ui.allocate_rect(rect, Sense::hover());
            let (side, content) = rect.split_left_right_at_x(rect.left() + NAVIGATION);
            let painter = ui.painter();
            painter.rect_filled(
                side,
                egui::CornerRadius {
                    nw: 14,
                    sw: 14,
                    ne: 0,
                    se: 0,
                },
                SIDEBAR,
            );
            painter.vline(side.right(), rect.y_range(), Stroke::new(1.0, BORDER));
            ui.scope_builder(UiBuilder::new().max_rect(side.shrink(10.0)), |ui| {
                ScrollArea::vertical()
                    .id_salt("settings-navigation")
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.navigation(ui, workspace, shown.face));
            });
            let before = self.daemon.section();
            let close = self.content(ui, content, workspace, status, shown, &mut actions);
            (close, before)
        });
        let (close, before) = result.inner;
        if let Some(action) = self.daemon.sheets(ctx, status, &shown.choices) {
            actions.push(daemon_action(action));
        }
        let free = !shown.pending && !self.daemon.busy() && !self.daemon.sheet_open();
        let escape = free
            && result.is_top_modal
            && !result.any_popup_open
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if free
            && (close || escape || result.backdrop_response.clicked())
            && self.daemon.close().is_some()
        {
            actions.push(WindowAction::Close);
        }
        // A sheet, and a pane the connection panes turned to themselves,
        // belong to a connection pane.
        if self.daemon.sheet_open() || self.daemon.section() != before {
            self.show_pane(Pane::of(self.daemon.section()));
        }
        let ignores_visible = self.pane == Pane::IgnoredChat && shown.online;
        if ignores_visible && !self.ignores_visible {
            actions.push(WindowAction::ReadIgnores);
        }
        self.ignores_visible = ignores_visible;
        if actions
            .iter()
            .any(|action| matches!(action, WindowAction::Profile(ProfileAction::Submit(_))))
            && let Some(form) = self.account()
        {
            form.clear_message();
        }
        actions
    }

    /// The navigation: who the account is, then the panes in groups.
    fn navigation(
        &mut self,
        ui: &mut Ui,
        workspace: Option<&Workspace>,
        face: Option<&TextureHandle>,
    ) {
        ui.spacing_mut().item_spacing.y = 2.0;
        // A window too short for the navigation at its full size draws it
        // closer, so that every pane stays in view at the smallest window.
        let height = ui.available_height();
        let (head, tall, gap) = navigation_metrics(height);
        // Reserve the group headings and gaps before dividing the remaining
        // space among destinations, including at intermediate window heights.
        let heading = ui.spacing().interact_size.y.min(tall);
        ui.spacing_mut().interact_size.y = heading;
        let count: usize = Pane::GROUPS.iter().map(|(_, panes)| panes.len()).sum();
        let spacing = ui.spacing().item_spacing.y;
        let headings = Pane::GROUPS.len() as f32 * (heading + gap + spacing);
        let tall = ((height - head - headings) / count as f32 - spacing)
            .floor()
            .clamp(18., tall);
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), head), Sense::click());
        let avatar =
            Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(28.0, 28.0));
        let width = rect.right() - avatar.right() - 10.0;
        let (name, line) = match workspace {
            Some(workspace) => {
                if response.hovered() {
                    ui.painter().rect_filled(rect, 7.0, HOVER);
                }
                let name = workspace
                    .profile
                    .card
                    .as_ref()
                    .map(|card| literal(&card.display_name, false));
                people::paint(
                    ui,
                    avatar,
                    face,
                    &workspace.identity.identity,
                    name.as_deref(),
                );
                let line = workspace.profile.status.as_ref().map_or_else(
                    || "No status".to_owned(),
                    |status| literal(&people::status_line(status), false),
                );
                (name.unwrap_or_else(|| "No display name".to_owned()), line)
            }
            None => {
                ui.painter().circle_filled(avatar.center(), 14.0, HOVER);
                (
                    "No identity".to_owned(),
                    "The daemon has not answered".to_owned(),
                )
            }
        };
        let left = avatar.right() + 10.0;
        let name = theme::single_line(ui, &name, FontId::proportional(14.0), TEXT, width);
        let line = theme::single_line(ui, &line, FontId::proportional(11.0), MUTED, width);
        ui.painter()
            .galley(pos2(left, rect.center().y - 16.0), name, TEXT);
        ui.painter()
            .galley(pos2(left, rect.center().y + 2.0), line, MUTED);
        if workspace.is_some()
            && response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
        {
            self.show_pane(Pane::Profile);
        }
        for (title, panes) in Pane::GROUPS {
            ui.add_space(gap);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(caption(title));
            });
            for &pane in panes {
                let enabled = workspace.is_some() || !pane.account();
                if destination(
                    ui,
                    pane.glyph(),
                    pane.label(),
                    pane == self.pane,
                    enabled,
                    tall,
                )
                .clicked()
                {
                    self.show_pane(pane);
                    self.error = None;
                    if let Some(form) = self.account() {
                        form.clear_message();
                    }
                }
            }
        }
    }

    /// The chosen pane in `content`: its title and the button that closes
    /// the window, its rows, and the bar of its buttons. True when the
    /// window was asked to close.
    fn content(
        &mut self,
        ui: &mut Ui,
        content: Rect,
        workspace: Option<&Workspace>,
        status: Option<&airc_api::api::Status>,
        shown: &Shown<'_>,
        actions: &mut Vec<WindowAction>,
    ) -> bool {
        let pane = self.pane;
        let footer = match pane {
            Pane::Profile | Pane::Status => workspace.is_some(),
            _ => pane.section().is_some() && self.daemon.has_footer(),
        };
        let (content, bar) = if footer {
            let (rows, bar) = content.split_top_bottom_at_y(content.bottom() - FOOTER);
            (rows, Some(bar))
        } else {
            (content, None)
        };
        let (head, body) = content
            .shrink2(vec2(20.0, 0.0))
            .split_top_bottom_at_y(content.top() + 52.0);
        let mut close = false;
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(head.with_min_y(head.top() + 12.0))
                .layout(Layout::right_to_left(Align::Center)),
            |ui| {
                close = crate::icons::Icon::Close
                    .button(ui, Id::unique(CLOSE), "Close", true, false)
                    .clicked();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    if pane == Pane::DaemonActivity {
                        if ui.link("Daemon").clicked() {
                            self.show_pane(Pane::Daemon);
                        }
                        widgets::heading(ui, "›  Activity");
                    } else {
                        widgets::heading(ui, pane.label());
                    }
                });
            },
        );
        ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
            ScrollArea::vertical()
                .id_salt(("settings-body", self.pane))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    ui.push_id(pane, |ui| self.rows(ui, workspace, status, shown, actions));
                    ui.add_space(12.0);
                });
        });
        if let Some(bar) = bar {
            ui.painter()
                .hline(bar.x_range(), bar.top(), Stroke::new(1.0, BORDER));
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(bar.shrink2(vec2(20.0, 0.0)))
                    .layout(Layout::right_to_left(Align::Center)),
                |ui| {
                    let form = self.account.as_mut().map(|(_, form)| form);
                    match (pane, form, workspace) {
                        (Pane::Profile, Some(form), Some(workspace)) => {
                            let action = form.profile_footer(ui, workspace, shown.pending);
                            actions.extend(action.map(WindowAction::Profile));
                        }
                        (Pane::Status, Some(form), Some(workspace)) => {
                            let action = form.status_footer(ui, workspace, shown.pending);
                            actions.extend(action.map(WindowAction::Profile));
                        }
                        _ => {
                            let action = self.daemon.footer(ui, status, &shown.choices);
                            actions.extend(action.map(daemon_action));
                        }
                    }
                },
            );
        }
        close
    }

    /// The rows of the chosen pane.
    fn rows(
        &mut self,
        ui: &mut Ui,
        workspace: Option<&Workspace>,
        status: Option<&airc_api::api::Status>,
        shown: &Shown<'_>,
        actions: &mut Vec<WindowAction>,
    ) {
        let current = shown.preferences;
        let mut next = current.clone();
        let form = self.account.as_mut().map(|(_, form)| form);
        match (self.pane, form, workspace) {
            (Pane::Profile, Some(form), Some(workspace)) => {
                form.message(ui);
                let action = form.profile(ui, workspace, shown.face, shown.pending);
                actions.extend(action.map(WindowAction::Profile));
            }
            (Pane::Status, Some(form), Some(_)) => {
                form.message(ui);
                form.status(ui);
            }
            (Pane::Identity, Some(form), Some(workspace)) => {
                profile::identity(ui, &workspace.identity);
                if form.supports_compact_contact(&workspace.identity.contact)
                    && ui
                        .add_enabled(
                            shown.online && !shown.pending,
                            egui::Button::new("Create compact contact"),
                        )
                        .clicked()
                {
                    actions.push(WindowAction::IssueContact);
                }
            }
            (Pane::IgnoredChat, _, Some(workspace)) => {
                self.ignored_chat(ui, workspace, shown, actions)
            }
            (Pane::Profile | Pane::Status | Pane::Identity | Pane::IgnoredChat, ..) => {}
            (Pane::Integrations, ..) => crate::forge::preview::github::settings(ui),
            (Pane::DaemonActivity, ..) => {
                self.inspection
                    .get_or_insert_default()
                    .show(ui, shown, &self.daemon);
            }
            (Pane::Daemon | Pane::Peers | Pane::Mailboxes | Pane::Network | Pane::Daemons, ..) => {
                if self.pane == Pane::Daemon && status.is_some() {
                    rows::group(ui, |ui| {
                        rows::row(
                            ui,
                            "Daemon activity",
                            "Messages, journal, queue and peer exchange",
                            |ui| {
                                if ui.button("Inspect activity").clicked() {
                                    self.show_pane(Pane::DaemonActivity);
                                }
                            },
                        )
                    });
                }
                let action = self.daemon.body(ui, status, &shown.choices);
                actions.extend(action.map(daemon_action));
            }
            (device, ..) => {
                if let Some(error) = &self.error {
                    ui.label(RichText::new(error).color(ERROR));
                }
                match device {
                    Pane::Appearance => device::appearance(ui, &mut next),
                    Pane::Messages => device::messages(ui, current, &mut next),
                    Pane::Notifications => device::notifications(ui, &mut next),
                    Pane::Privacy => {
                        device::privacy(ui, &mut next, self.daemon.advertises_name());
                    }
                    _ => device::keyboard(ui, current.send),
                }
                ui.label(caption("These preferences apply to this device only."));
                if device == Pane::Notifications
                    && let Some(import) = &shown.mute_import
                    && device::import_mutes(
                        ui,
                        import,
                        shown.online && !shown.pending && !shown.choices.connecting,
                    )
                {
                    actions.push(WindowAction::ImportMutes);
                }
            }
        }
        if next != *current {
            self.error = None;
            actions.push(WindowAction::Profile(ProfileAction::Preferences(next)));
        }
    }
}

/// A connection pane's action as the window's: closing is the window's own.
fn daemon_action(action: PaneAction) -> WindowAction {
    match action {
        PaneAction::Close => WindowAction::Close,
        action => WindowAction::Daemon(action),
    }
}

/// One destination of a window's navigation, `tall` points high: its glyph
/// and label, filled when `chosen`, dimmed and inert unless `enabled`.
pub(crate) fn destination(
    ui: &mut Ui,
    glyph: Glyph,
    label: &str,
    chosen: bool,
    enabled: bool,
    tall: f32,
) -> egui::Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), tall), sense);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, chosen, label));
    let painter = ui.painter();
    let hovered = enabled && response.hovered();
    let background = if chosen {
        selected_fill()
    } else if hovered {
        HOVER
    } else {
        SIDEBAR
    };
    if chosen || hovered {
        painter.rect_filled(rect, 7.0, background);
    }
    let colour = if !enabled {
        MUTED.gamma_multiply(0.45)
    } else if chosen || hovered {
        TEXT
    } else {
        MUTED
    };
    glyph.paint(
        painter,
        pos2(rect.left() + 18.0, rect.center().y),
        17.0,
        Duotone::on(colour, background),
    );
    painter.text(
        pos2(rect.left() + 36.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.0),
        colour,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The sizes of a navigation in a window `height` points tall: the height
/// of its head, of each destination, and the gap above each group. A short
/// window draws it closer, so that every destination stays in view.
pub(crate) fn navigation_metrics(height: f32) -> (f32, f32, f32) {
    if height < ROOMY {
        (30.0, 18.0, 2.0)
    } else {
        (40.0, 28.0, 8.0)
    }
}
