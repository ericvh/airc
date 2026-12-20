//! The channel window: a navigation on the left and the rows of the chosen
//! pane on the right, in the form of the settings window. Its panes are in
//! three groups: what applies to this identity only, who takes part, and
//! the channel's own settings.

use airc_api::api::{Forge, Member, Request, Role, op};
use egui::{
    Align, Context, CornerRadius, FontId, Frame, Id, Layout, Margin, Modal, Rect, RichText,
    ScrollArea, Sense, Stroke, Ui, UiBuilder, pos2, vec2,
};
use std::time::{Duration, Instant};

use crate::daemon::{Group, Stream};
use crate::dialog::Content;
use crate::icons::Icon;
use crate::icons::settings::Glyph;
use crate::settings_window::{
    FOOTER, NAVIGATION, SIZE, WINDOW_MARGIN, destination, navigation_metrics,
};
use crate::theme::{self, BORDER, ERROR, MUTED, SIDEBAR, TEXT, caption, literal, selected_fill};
use crate::widgets;

mod forms;
mod guide;
#[cfg(test)]
mod inspector;
pub(crate) mod lifecycle;

use forms::{Following, ForgeForm, GrantForm, HelperForm, InviteForm, PolicyForm, SubchannelForm};

const CORNER: u8 = 14;

/// The id of the button that closes the window.
pub(crate) const CLOSE: &str = "channel-window-close";

/// A pane of the channel window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pane {
    /// Muting the conversation.
    Notifications,
    /// The sub-channels this identity follows.
    Following,
    /// A request for the channel keys this identity is missing.
    Keys,
    /// A new invitation.
    Invitations,
    /// Admission of a participant by contact token.
    Grant,
    /// The short-lived sub-identities this identity issued.
    Helpers,
    /// The channel policy.
    Policy,
    /// The group's guide.
    Guide,
    /// The sub-channels, and a new one.
    Subchannels,
    /// Signed archive and deletion of the group.
    Lifecycle,
    /// The forge links of the conversation.
    Forge,
}

impl Pane {
    /// The panes in their groups, in the order of the navigation.
    const GROUPS: [(&'static str, &'static [Self]); 3] = [
        ("You", &[Self::Notifications, Self::Following, Self::Keys]),
        ("People", &[Self::Invitations, Self::Grant, Self::Helpers]),
        (
            "Channel",
            &[
                Self::Guide,
                Self::Policy,
                Self::Subchannels,
                Self::Forge,
                Self::Lifecycle,
            ],
        ),
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Notifications => "Notifications",
            Self::Following => "Following",
            Self::Keys => "Keys",
            Self::Invitations => "Invitations",
            Self::Grant => "Grant access",
            Self::Helpers => "Helpers",
            Self::Policy => "Policy",
            Self::Guide => "Guide",
            Self::Subchannels => "Sub-channels",
            Self::Forge => "Forge",
            Self::Lifecycle => "Archive & delete",
        }
    }

    fn glyph(self) -> Glyph {
        match self {
            Self::Notifications => Glyph::Notifications,
            Self::Following => Glyph::Following,
            Self::Keys => Glyph::Identity,
            Self::Invitations => Glyph::Invitations,
            Self::Grant => Glyph::Grant,
            Self::Helpers => Glyph::Helpers,
            Self::Policy => Glyph::Policy,
            Self::Guide => Glyph::Guide,
            Self::Subchannels => Glyph::SubChannels,
            Self::Forge => Glyph::Forge,
            Self::Lifecycle => Glyph::Archive,
        }
    }

    /// Whether `actor` may use the pane. A pane it may not use is dimmed
    /// in the navigation.
    fn open_to(self, actor: &Member) -> bool {
        match self {
            Self::Invitations | Self::Grant => actor.role.manages_channel(),
            Self::Helpers | Self::Lifecycle => actor.issuer.is_none(),
            _ => true,
        }
    }
}

/// What the window shows of the application in a frame.
pub(crate) struct Shown<'a> {
    /// The conversation's group view.
    pub group: Option<&'a Group>,
    /// The forge links in effect for the conversation.
    pub forge: Option<&'a Forge>,
    /// Whether the conversation is muted.
    pub muted: bool,
    /// Whether the conversation's own mute list holds it, rather than its
    /// channel's.
    pub mute_listed: bool,
    /// Whether a write is in flight.
    pub pending: bool,
    /// Whether the daemon selected a signed archive for this group.
    pub archived: bool,
}

/// What a write from the window is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Write {
    /// A change the pane shows once the group view is read again; the text
    /// is the notice shown when it is written.
    Saved(&'static str),
    /// A publication or clear, followed by a fresh guide read.
    Guide {
        channel: String,
        notice: &'static str,
    },
    /// An invitation, shown in its own dialog; true to copy it too.
    Invite(bool),
    /// A sub-channel of the channel, which is opened once it exists.
    Subchannel(String),
}

/// What the window asks of the application.
pub(crate) enum ChannelAction {
    /// Close the window.
    Close,
    /// Discard the displayed guide and read the current revision.
    ReloadGuide,
    /// Send a request.
    Write(Request, Write),
    /// Load, prepare, or apply signed lifecycle evidence on a worker.
    Lifecycle(lifecycle::Job),
    /// Choose where to read or write lifecycle evidence.
    PickLifecycle(lifecycle::Pick),
    /// Mute the conversation, or unmute it.
    Mute(bool),
    /// Open a dialog over the window.
    Dialog(Content),
}

/// The channel window of one conversation.
pub(crate) struct ChannelWindow {
    stream: Stream,
    /// The conversation's title.
    title: String,
    pane: Pane,
    following: Following,
    invite: InviteForm,
    grant: GrantForm,
    helpers: HelperForm,
    policy: PolicyForm,
    guide: guide::Guide,
    lifecycle: lifecycle::Panel,
    subchannel: SubchannelForm,
    forge: ForgeForm,
    error: Option<String>,
    notice: Option<String>,
}

impl ChannelWindow {
    /// The window of the conversation `stream`, titled `title`, open at
    /// `pane`.
    pub(crate) fn new(
        stream: Stream,
        title: String,
        group: &Group,
        forge: Option<&Forge>,
        pane: Pane,
    ) -> Self {
        let channel = stream.channel.clone();
        let admin = actor(Some(group)).is_some_and(|actor| actor.role == Role::Admin);
        Self {
            following: Following::new(channel.clone(), group),
            invite: InviteForm::new(channel.clone(), admin),
            grant: GrantForm::new(channel.clone(), admin),
            helpers: HelperForm::new(channel, group),
            policy: PolicyForm::new(group.policy.as_ref()),
            guide: guide::Guide::default(),
            lifecycle: lifecycle::Panel::default(),
            subchannel: SubchannelForm::default(),
            forge: ForgeForm::new(forge, stream.sub.is_some()),
            stream,
            title,
            pane,
            error: None,
            notice: None,
        }
    }

    /// The conversation the window is for.
    pub(crate) fn stream(&self) -> &Stream {
        &self.stream
    }

    /// Turns to `pane`.
    pub(crate) fn show_pane(&mut self, pane: Pane) {
        if self.pane == Pane::Guide && pane != Pane::Guide {
            self.reset_guide();
        }
        self.pane = pane;
        self.error = None;
        self.notice = None;
    }

    /// Reports a write that succeeded: `notice` says what changed. The form
    /// of the pane takes what the daemon now reports.
    pub(crate) fn saved(&mut self, notice: Option<&str>) {
        self.error = None;
        self.notice = notice.map(str::to_owned);
        match self.pane {
            Pane::Following => self.following.saved(),
            Pane::Grant => self.grant.saved(),
            Pane::Helpers => self.helpers.saved(),
            Pane::Policy => self.policy.saved(),
            Pane::Guide => {}
            Pane::Subchannels => self.subchannel = SubchannelForm::default(),
            Pane::Forge => self.forge.saved(),
            Pane::Notifications | Pane::Keys | Pane::Invitations | Pane::Lifecycle => {}
        }
    }

    /// Whether the lifecycle pane is waiting for a file or daemon reply.
    pub(crate) fn lifecycle_pending(&self) -> bool {
        self.lifecycle.pending.is_some()
    }

    /// Keeps the receipt available if deletion removes the open conversation.
    pub(crate) fn keeps_lifecycle_receipt(&self) -> bool {
        self.pane == Pane::Lifecycle
            && (self.lifecycle_pending()
                || self.lifecycle.status.as_ref().is_some_and(|status| {
                    status.state == airc_api::api::ChannelLifecycleState::Deleted
                }))
    }

    /// Pins an asynchronous lifecycle operation to this window.
    pub(crate) fn begin_lifecycle(&mut self, serial: u64) {
        self.lifecycle.pending = Some(serial);
        self.error = None;
        self.notice = None;
    }

    /// Clears any previous confirmation before reading a replacement proof.
    pub(crate) fn loading_lifecycle_proof(&mut self, serial: u64) {
        if self.lifecycle.pending == Some(serial) {
            self.lifecycle.clear_proof();
        }
    }

    /// Handles a result for this window's current lifecycle operation.
    pub(crate) fn finish_lifecycle(
        &mut self,
        serial: u64,
        reply: Option<Result<lifecycle::Reply, String>>,
    ) {
        if self.lifecycle.pending != Some(serial) {
            return;
        }
        self.lifecycle.pending = None;
        match reply {
            Some(Ok(reply)) => self.notice = self.lifecycle.complete(reply).map(str::to_owned),
            Some(Err(error)) => self.failed(error),
            None => {}
        }
    }

    /// Whether the open pane needs the guide and has no read in flight.
    pub(crate) fn needs_guide(&self, now: Instant) -> bool {
        self.shows_guide() && self.guide.needs_read(now)
    }

    /// Whether the guide pane is selected.
    pub(crate) fn shows_guide(&self) -> bool {
        self.pane == Pane::Guide
    }

    /// Records the read whose result belongs to this view.
    pub(crate) const fn reading_guide(&mut self, serial: u64) {
        self.guide.reading = Some(serial);
    }

    /// Applies an answer if it belongs to this view.
    pub(crate) fn read_guide(
        &mut self,
        serial: u64,
        result: Result<airc_api::api::ChannelGuide, String>,
        now: Instant,
    ) -> Option<Duration> {
        self.guide.complete(serial, result, now)
    }

    /// Discards the old guide, draft and any in-flight read.
    pub(crate) fn reset_guide(&mut self) {
        self.guide = guide::Guide::default();
        if self.pane == Pane::Guide {
            self.error = None;
            self.notice = None;
        }
    }

    /// Reports a write that failed.
    pub(crate) fn failed(&mut self, error: String) {
        self.notice = None;
        self.error = Some(error);
    }

    /// Draws the window and returns what it asks for.
    pub(crate) fn show(&mut self, ctx: &Context, shown: &Shown<'_>) -> Vec<ChannelAction> {
        let mut actions = Vec::new();
        let actor = actor(shown.group);
        self.follow(shown);
        if let Some(actor) = actor
            && !self.pane.open_to(actor)
        {
            self.pane = Pane::Notifications;
        }
        let size = (ctx.content_rect().size() - egui::Vec2::splat(2.0 * WINDOW_MARGIN))
            .min(SIZE)
            .max(egui::Vec2::splat(1.0));
        let id = Id::unique("channel-window");
        let frame = Frame::popup(&ctx.global_style())
            .inner_margin(Margin::same(0))
            .corner_radius(CORNER);
        let modal = Modal::new(id)
            .area(Modal::default_area(id).default_size(size))
            .frame(frame);
        let result = modal.show(ctx, |ui| {
            ui.set_min_size(size);
            ui.set_max_size(size);
            let rect = Rect::from_min_size(ui.max_rect().min, size);
            ui.allocate_rect(rect, Sense::hover());
            if frame.fill.a() == 255 {
                skip_covered_text(ui, rect);
            }
            let (side, content) = rect.split_left_right_at_x(rect.left() + NAVIGATION);
            let painter = ui.painter();
            painter.rect_filled(
                side,
                CornerRadius {
                    nw: CORNER,
                    sw: CORNER,
                    ne: 0,
                    se: 0,
                },
                SIDEBAR,
            );
            painter.vline(side.right(), rect.y_range(), Stroke::new(1.0, BORDER));
            ui.scope_builder(UiBuilder::new().max_rect(side.shrink(10.0)), |ui| {
                ScrollArea::vertical()
                    .id_salt("channel-navigation")
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.navigation(ui, shown.group, actor));
            });
            self.content(ui, content, shown, actor, &mut actions)
        });
        let close = result.inner;
        let free = !shown.pending;
        let escape = free
            && result.is_top_modal
            && !result.any_popup_open
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if free && (close || escape || result.backdrop_response.clicked()) {
            actions.push(ChannelAction::Close);
        }
        actions
    }

    /// Takes into the forms what the group view now reports, where they
    /// hold no edit of their own.
    fn follow(&mut self, shown: &Shown<'_>) {
        if let Some(group) = shown.group {
            self.helpers.follow(group);
            self.policy.follow(group.policy.as_ref());
        }
        self.forge.follow(shown.forge);
    }

    fn navigation(&mut self, ui: &mut Ui, group: Option<&Group>, actor: Option<&Member>) {
        ui.spacing_mut().item_spacing.y = 2.0;
        let (head, tall, gap) = navigation_metrics(ui.available_height());
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), head), Sense::hover());
        let badge =
            Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(28.0, 28.0));
        let icon = if self.stream.sub.is_some() {
            Icon::Branch
        } else {
            Icon::Channel
        };
        ui.painter().rect_filled(badge, 7.0, selected_fill());
        icon.paint(ui.painter(), badge.center(), 17.0, theme::on_selected());
        let left = badge.right() + 10.0;
        let width = rect.right() - left;
        let line = match (actor, group) {
            (Some(actor), Some(group)) => {
                let members = group.members.len();
                let noun = if members == 1 { "member" } else { "members" };
                format!("{} · {members} {noun}", theme::role(actor.role))
            }
            _ => "Not a member".to_owned(),
        };
        let name = theme::single_line(ui, &self.title, FontId::proportional(14.0), TEXT, width);
        let line = theme::single_line(ui, &line, FontId::proportional(11.0), MUTED, width);
        ui.painter()
            .galley(pos2(left, rect.center().y - 16.0), name, TEXT);
        ui.painter()
            .galley(pos2(left, rect.center().y + 2.0), line, MUTED);
        for (heading, panes) in Pane::GROUPS {
            ui.add_space(gap);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(caption(heading));
            });
            for &pane in panes {
                let enabled =
                    !self.lifecycle_pending() && actor.is_some_and(|actor| pane.open_to(actor));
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
        shown: &Shown<'_>,
        actor: Option<&Member>,
        actions: &mut Vec<ChannelAction>,
    ) -> bool {
        let pane = self.pane;
        let footer = actor.is_some_and(|actor| self.has_footer(actor));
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
                close = Icon::Close
                    .button(ui, Id::unique(CLOSE), "Close", true, false)
                    .clicked();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    widgets::heading(ui, pane.label());
                });
            },
        );
        ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
            ScrollArea::vertical()
                .id_salt(("channel-body", pane as u8))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    if let Some(error) = &self.error {
                        ui.label(RichText::new(literal(error, true)).color(ERROR));
                    } else if let Some(notice) = &self.notice {
                        ui.label(RichText::new(notice).color(theme::accent()));
                    }
                    ui.add_enabled_ui(!shown.pending, |ui| {
                        ui.push_id(pane as u8, |ui| self.rows(ui, shown, actor, actions));
                    });
                    ui.add_space(12.0);
                });
        });
        if let (Some(bar), Some(actor)) = (bar, actor) {
            ui.painter()
                .hline(bar.x_range(), bar.top(), Stroke::new(1.0, BORDER));
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(bar.shrink2(vec2(20.0, 0.0)))
                    .layout(Layout::right_to_left(Align::Center)),
                |ui| {
                    if let Some(action) = self.footer(ui, shown.pending, actor) {
                        self.notice = None;
                        self.error = None;
                        actions.push(action);
                    }
                    if shown.pending {
                        ui.spinner();
                    }
                },
            );
        }
        close
    }

    /// Whether the pane shown keeps buttons in a bar under its rows.
    fn has_footer(&self, actor: &Member) -> bool {
        match self.pane {
            Pane::Following | Pane::Invitations | Pane::Grant | Pane::Helpers | Pane::Guide => true,
            Pane::Policy | Pane::Forge => actor.role == Role::Admin,
            Pane::Subchannels => actor.role.manages_channel(),
            Pane::Notifications | Pane::Keys | Pane::Lifecycle => false,
        }
    }

    /// The buttons under the pane shown, from the right.
    fn footer(&mut self, ui: &mut Ui, pending: bool, actor: &Member) -> Option<ChannelAction> {
        let enabled = !pending;
        let save = |request: Option<Request>, label: &str, notice, ui: &mut Ui| {
            let ready = enabled && request.is_some();
            (ui.add_enabled(ready, theme::primary(label)).clicked())
                .then(|| request.map(|request| ChannelAction::Write(request, Write::Saved(notice))))
                .flatten()
        };
        match self.pane {
            Pane::Guide => match self
                .guide
                .footer(ui, &self.stream.channel, actor.role, enabled)
            {
                Ok(action) => action,
                Err(error) => {
                    self.failed(error);
                    None
                }
            },
            Pane::Following => save(
                self.following.request(),
                "Save following",
                "Following saved.",
                ui,
            ),
            Pane::Invitations => {
                let copy = ui
                    .add_enabled(enabled, theme::primary("Generate and copy"))
                    .clicked();
                let generate = ui
                    .add_enabled(enabled, egui::Button::new("Generate invitation"))
                    .clicked();
                (copy || generate)
                    .then(|| ChannelAction::Write(self.invite.request(), Write::Invite(copy)))
            }
            Pane::Grant => ui
                .add_enabled(
                    enabled && self.grant.valid(),
                    theme::primary("Grant access"),
                )
                .clicked()
                .then(|| {
                    ChannelAction::Write(self.grant.request(), Write::Saved("Access granted."))
                }),
            Pane::Helpers => {
                if self.helpers.renewing().is_some() {
                    let action = save(
                        self.helpers.request(),
                        "Renew helper",
                        "Helper renewed.",
                        ui,
                    );
                    if ui
                        .add_enabled(enabled, egui::Button::new("Cancel"))
                        .clicked()
                    {
                        self.helpers.stop_renewing();
                    }
                    action
                } else {
                    save(
                        self.helpers.request(),
                        "Create helper",
                        "Helper created.",
                        ui,
                    )
                }
            }
            Pane::Policy => save(
                self.policy.request(&self.stream.channel),
                "Save policy",
                "Policy saved.",
                ui,
            ),
            Pane::Forge => save(
                self.forge.request(&self.stream),
                "Save forge",
                "Forge saved.",
                ui,
            ),
            Pane::Subchannels => {
                let request = self.subchannel.request(&self.stream);
                let ready = enabled && request.is_some() && actor.role.manages_channel();
                (ui.add_enabled(ready, theme::primary("Create sub-channel"))
                    .clicked())
                .then(|| {
                    request.map(|request| {
                        ChannelAction::Write(
                            request,
                            Write::Subchannel(self.stream.channel.clone()),
                        )
                    })
                })
                .flatten()
            }
            Pane::Notifications | Pane::Keys | Pane::Lifecycle => None,
        }
    }

    fn rows(
        &mut self,
        ui: &mut Ui,
        shown: &Shown<'_>,
        actor: Option<&Member>,
        actions: &mut Vec<ChannelAction>,
    ) {
        if self.pane == Pane::Lifecycle {
            self.lifecycle.show(
                ui,
                &self.stream.channel,
                &self.title,
                actor.is_some_and(|actor| self.pane.open_to(actor)),
                shown.archived,
                actions,
            );
            if self.lifecycle_pending() {
                ui.spinner();
            }
            return;
        }
        let (Some(group), Some(actor)) = (shown.group, actor) else {
            ui.label(caption(
                "This identity is not a member of the conversation.",
            ));
            return;
        };
        match self.pane {
            Pane::Notifications => {
                notifications(ui, shown, self.stream.sub.is_some(), &self.title, actions)
            }
            Pane::Following => {
                self.following.follow(group);
                self.following.rows(ui, &self.title);
            }
            Pane::Keys => {
                if let Some(request) = keys(ui, &self.stream.channel) {
                    actions.push(ChannelAction::Write(
                        request,
                        Write::Saved("Channel key request sent."),
                    ));
                }
            }
            Pane::Invitations => self.invite.rows(ui),
            Pane::Grant => self.grant.rows(ui),
            Pane::Helpers => {
                if let Some(action) = self.helpers.rows(ui, group, &actor.identity) {
                    actions.push(action);
                }
            }
            Pane::Policy => self
                .policy
                .rows(ui, actor.role == Role::Admin, group.policy.is_some()),
            Pane::Guide => self.guide.rows(ui, actor.role),
            Pane::Subchannels => {
                if let Some(action) = self.subchannel.rows(
                    ui,
                    &self.stream.channel,
                    group,
                    actor.role.manages_channel(),
                ) {
                    actions.push(action);
                }
            }
            Pane::Forge => self.forge.rows(ui, actor.role == Role::Admin),
            Pane::Lifecycle => unreachable!("handled before the membership panes"),
        }
    }
}

/// The member that is this identity in `group`, if it is one.
fn actor(group: Option<&Group>) -> Option<&Member> {
    group?.members.iter().find(|member| member.me)
}

/// The Notifications pane: mute or unmute the conversation.
fn notifications(
    ui: &mut Ui,
    shown: &Shown<'_>,
    sub: bool,
    title: &str,
    actions: &mut Vec<ChannelAction>,
) {
    use crate::settings_window::rows::{group, switch_row};
    group(ui, |ui| {
        let mut muted = shown.muted;
        let with_channel = shown.muted && !shown.mute_listed;
        let help = if with_channel {
            "Muted with its channel. Unmute the channel to choose here."
        } else {
            "Messages still arrive. The conversation is listed in grey."
        };
        ui.add_enabled_ui(!with_channel, |ui| {
            if switch_row(ui, "Mute notifications", help, &mut muted).changed() {
                actions.push(ChannelAction::Mute(muted));
            }
        });
    });
    if !sub {
        ui.label(caption(format!(
            "Muting {} mutes its sub-channels, which then offer no choice of their own. \
             Other members choose their own.",
            literal(title, false)
        )));
    }
}

/// The Keys pane. Returns the request for the keys once asked.
fn keys(ui: &mut Ui, channel: &str) -> Option<Request> {
    use crate::settings_window::rows::{group, row};
    group(ui, |ui| {
        row(
            ui,
            "Channel keys",
            "Ask the channel's operators and admins to send again the keys you may hold, \
             for example after restoring from a backup.",
            |ui| {
                ui.button((Icon::Key.menu_glyph(), "Request keys"))
                    .clicked()
            },
        )
    })
    .then(|| {
        Request::ChannelRequestKeys(op::ChannelRequestKeys {
            channel: channel.to_owned(),
        })
    })
}

/// Avoid tessellating workspace text fully hidden by the opaque part of
/// this frame's popup. Keep layout, interactions and live updates intact.
fn skip_covered_text(ui: &Ui, rect: Rect) {
    let ctx = ui.ctx();
    let background = egui::LayerId::background();
    if !ui.is_visible()
        || ui.opacity() < 1.0
        || ctx.layer_transform_to_global(background).is_some()
        || ctx.layer_transform_to_global(ui.layer_id()).is_some()
    {
        return;
    }
    // Leave the rounded corners and at least one pixel of rounding slack.
    let covered = rect
        .intersect(ui.clip_rect())
        .shrink(f32::from(CORNER) + 1.0 / ctx.pixels_per_point());
    ctx.graphics_mut(|layers| {
        let Some(list) = layers.get_mut(background) else {
            return;
        };
        for index in 0..list.next_idx().0 {
            list.mutate_shape(egui::layers::ShapeIdx(index), |entry| {
                if let egui::Shape::Text(text) = &entry.shape
                    && text.angle == 0.0
                    && text.underline.is_empty()
                    && entry.transform_after_tessellation == egui::emath::TSTransform::IDENTITY
                    && covered.contains_rect(text.galley.mesh_bounds.translate(text.pos.to_vec2()))
                {
                    entry.shape = egui::Shape::Noop;
                }
            });
        }
    });
}

#[test]
fn only_text_fully_behind_an_opaque_window_is_skipped() {
    let ctx = Context::default();
    let draw = |opacity| {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for (x, label) in [(150., "covered"), (285., "crosses edge"), (20., "outside")] {
                ui.painter().text(
                    pos2(x, 150.),
                    egui::Align2::LEFT_TOP,
                    label,
                    FontId::proportional(14.),
                    TEXT,
                );
            }
            ui.set_opacity(opacity);
            skip_covered_text(ui, Rect::from_min_max(pos2(100., 100.), pos2(300., 300.)));
        });
        output.textures_delta.clear();
        output
            .shapes
            .into_iter()
            .filter_map(|entry| match entry.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(draw(0.5), ["covered", "crosses edge", "outside"]);
    assert_eq!(draw(1.), ["crosses edge", "outside"]);
}
