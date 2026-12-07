use airc_daemon::api::{History, Invite, Message, Request, Role, Subchannel};
use egui::{Align, Context, Frame, Id, Layout, Modal, RichText, ScrollArea, TextEdit, Ui};

use crate::daemon::Stream;
use crate::message::Details;
use crate::theme::{self, ERROR, caption, primary, time};

mod administration;
pub(crate) use administration::{GrantForm, LeaseRelease};

pub(crate) struct Dialog {
    pub content: Content,
    pub error: Option<String>,
    retry: Retry,
    focus: bool,
    details: Details,
}

pub(crate) enum Content {
    Create {
        name: String,
        observers: String,
    },
    Join {
        token: String,
    },
    Invite(InviteForm),
    Invitation(Invite),
    Grant(GrantForm),
    RequestKeys {
        channel: String,
    },
    ReleaseLease {
        channel: String,
        lease: LeaseRelease,
    },
    NewDirect {
        contact: String,
        text: String,
    },
    CreateSub {
        stream: Stream,
        name: String,
        description: String,
    },
    EditSub {
        channel: String,
        id: String,
        kind: SubEdit,
    },
    Subscriptions(SubscriptionForm),
    Leave {
        channel: String,
        title: String,
    },
    Revoke {
        channel: String,
        identity: String,
        name: String,
    },
    Info {
        title: String,
        body: String,
    },
    Message(Message),
    Forward(ForwardForm),
}

/// Where to forward a message, and the comment that goes with it.
pub(crate) struct ForwardForm {
    /// Channel of the message forwarded.
    from: String,
    /// The message forwarded.
    message: String,
    /// The conversations it can go to: channel token and title.
    choices: Vec<(String, String)>,
    /// The index of the chosen conversation in `choices`.
    to: Option<usize>,
    text: String,
}

impl ForwardForm {
    pub fn new(from: String, message: String, choices: Vec<(String, String)>) -> Self {
        Self {
            from,
            message,
            choices,
            to: None,
            text: String::new(),
        }
    }

    fn request(&self) -> Option<Request> {
        let (channel, _) = self.choices.get(self.to?)?;
        Some(Request::MessageForward {
            channel: channel.clone(),
            sub: None,
            from: self.from.clone(),
            message: self.message.clone(),
            text: self.text.trim().to_owned(),
            mentions: Vec::new(),
            idem: None,
        })
    }
}

pub(crate) enum SubEdit {
    Name(String),
    Description(String),
    Archive(bool),
}

impl Content {
    pub fn edit_sub(channel: String, sub: &Subchannel, kind: SubEdit) -> Self {
        Self::EditSub {
            channel,
            id: sub.id.clone(),
            kind,
        }
    }

    fn title(&self) -> &str {
        match self {
            Self::Create { .. } => "Create a channel",
            Self::Join { .. } => "Join a channel",
            Self::Invite(_) => "Invite participants",
            Self::Invitation(_) => "Invitation ready",
            Self::Grant(form) => form.title(),
            Self::RequestKeys { .. } => "Request channel keys",
            Self::ReleaseLease { .. } => "Release lease",
            Self::NewDirect { .. } => "New direct message",
            Self::CreateSub { .. } => "Create a sub-channel",
            Self::EditSub { kind, .. } => match kind {
                SubEdit::Name(_) => "Rename sub-channel",
                SubEdit::Description(_) => "Edit sub-channel description",
                SubEdit::Archive(true) => "Archive sub-channel",
                SubEdit::Archive(false) => "Reopen sub-channel",
            },
            Self::Subscriptions(_) => "Follow sub-channels",
            Self::Leave { .. } => "Leave channel",
            Self::Revoke { .. } => "Remove a member",
            Self::Info { title, .. } => title,
            Self::Message(_) => "Message details",
            Self::Forward(_) => "Forward message",
        }
    }
}

/// Which sub-channels of one channel this identity follows: the
/// sub-channels chosen from the list, every one, and patterns.
pub(crate) struct SubscriptionForm {
    channel: String,
    /// The channel's title.
    name: String,
    /// Whether the pattern `*` is set.
    all: bool,
    /// Each sub-channel: its announcement token, its title, and whether it
    /// is followed by its token or by its exact path.
    subs: Vec<(String, String, bool)>,
    /// The other patterns, one per line.
    patterns: String,
}

impl SubscriptionForm {
    /// The form for the patterns `set` of a channel with `subs`, each given
    /// by its announcement token, its path if it has one, and its title.
    pub fn new(
        channel: String,
        name: String,
        set: &std::collections::BTreeSet<String>,
        subs: impl IntoIterator<Item = (String, Option<String>, String)>,
    ) -> Self {
        let mut rest = set.clone();
        let all = rest.remove("*");
        let subs = subs
            .into_iter()
            .map(|(id, path, title)| {
                let by_id = rest.remove(&id);
                let by_path = path.is_some_and(|path| rest.remove(&path));
                (id, title, by_id || by_path)
            })
            .collect();
        Self {
            channel,
            name,
            all,
            subs,
            patterns: rest.into_iter().collect::<Vec<_>>().join("\n"),
        }
    }

    /// The request that sets what the form shows. A sub-channel chosen from
    /// the list is followed by its announcement token, which a rename does
    /// not change.
    fn request(&self) -> Request {
        let chosen = self
            .subs
            .iter()
            .filter(|(_, _, followed)| *followed)
            .map(|(id, _, _)| id.clone());
        Request::SubchannelSubscribe {
            channel: self.channel.clone(),
            patterns: self
                .all
                .then(|| "*".to_owned())
                .into_iter()
                .chain(chosen)
                .chain(self.patterns.split_whitespace().map(str::to_owned))
                .collect(),
            idem: None,
        }
    }
}

pub(crate) struct InviteForm {
    pub channel: String,
    role: Role,
    history: History,
    full_history_allowed: bool,
    minutes: u64,
    uses: u32,
}

impl InviteForm {
    pub fn new(channel: String, full_history_allowed: bool) -> Self {
        Self {
            channel,
            role: Role::Writer,
            history: History::New,
            full_history_allowed,
            // The default of `airc channel invite`.
            minutes: 1440,
            uses: 1,
        }
    }
}

pub(crate) enum DialogAction {
    Close,
    Submit(Request),
}

impl Dialog {
    pub fn new(content: Content) -> Self {
        Self {
            content,
            error: None,
            retry: Retry::default(),
            focus: true,
            details: Details::default(),
        }
    }

    pub fn show(&mut self, ctx: &Context, pending: bool) -> Option<DialogAction> {
        let message_details = matches!(&self.content, Content::Message(_));
        let role_change = matches!(&self.content, Content::Grant(form) if form.is_role_change());
        let modal = Modal::new(Id::unique(("modal", self.content.title()))).frame(
            Frame::popup(&ctx.global_style())
                .inner_margin(18)
                .corner_radius(14),
        );
        let result = modal.show(ctx, |ui| {
            let mut title = RichText::new(self.content.title()).size(20.0).strong();
            if message_details {
                ui.set_width((ctx.content_rect().width() - 64.0).clamp(280.0, 410.0));
                title = title.family(theme::bold_family());
            } else if role_change {
                ui.set_width((ctx.content_rect().width() - 52.0).clamp(220.0, 340.0));
                title = title.size(18.0).family(theme::bold_family());
            } else {
                ui.set_width(ui.available_width().clamp(300.0, 450.0));
            }
            ui.label(title);
            ui.add_space(4.0);
            ui.add_space(5.0);
            if let Some(error) = &self.error {
                ui.label(RichText::new(error).color(ERROR));
            }
            let form = ScrollArea::vertical()
                .max_height((ctx.content_rect().height() * 0.55).max(135.0))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add_enabled_ui(!pending, |ui| self.fields(ui)).inner
                })
                .inner;
            ui.add_space(if role_change { 9.0 } else { 5.0 });
            if let Some((label, request)) = form {
                let actions = |ui: &mut Ui| {
                    let enabled = !pending && request.is_some();
                    let submit = if role_change && !enabled {
                        egui::Button::new(RichText::new(label).strong().color(theme::MUTED))
                    } else {
                        primary(label)
                    };
                    if ui.add_enabled(enabled, submit).clicked()
                        && let Some(request) = request
                    {
                        match self.retry.prepare(request) {
                            Ok(request) => return Some(DialogAction::Submit(request)),
                            Err(error) => self.error = Some(error),
                        }
                    }
                    if pending {
                        ui.spinner();
                    }
                    ui.add_enabled(!pending, egui::Button::new("Cancel"))
                        .clicked()
                        .then_some(DialogAction::Close)
                };
                if role_change {
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), actions)
                            .inner
                    })
                    .inner
                } else {
                    ui.horizontal(actions).inner
                }
            } else if message_details {
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_sized([65.0, 28.0], egui::Button::new("Done"))
                            .clicked()
                            .then_some(DialogAction::Close)
                    })
                    .inner
                })
                .inner
            } else if let Content::Invitation(invite) = &self.content {
                let id = egui::Id::unique("invitation-copied");
                let now = ui.input(|input| input.time);
                let copied = ui
                    .data(|data| data.get_temp::<f64>(id))
                    .is_some_and(|at| now - at < 2.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let label = if copied { "Copied" } else { "Copy invitation" };
                        if ui.add_sized([132.0, 28.0], primary(label)).clicked() {
                            ui.ctx().copy_text(invite.invite.clone());
                            ui.data_mut(|data| data.insert_temp(id, now));
                        }
                        if copied {
                            ui.ctx()
                                .request_repaint_after(std::time::Duration::from_millis(250));
                        }
                        ui.add_sized([65.0, 28.0], egui::Button::new("Done"))
                            .clicked()
                            .then_some(DialogAction::Close)
                    })
                    .inner
                })
                .inner
            } else {
                ui.button("Done").clicked().then_some(DialogAction::Close)
            }
        });
        let close = !pending
            && result.is_top_modal
            && !result.any_popup_open
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        result.inner.or(close.then_some(DialogAction::Close))
    }

    fn fields(&mut self, ui: &mut Ui) -> Option<(&'static str, Option<Request>)> {
        let focus = !ui.is_sizing_pass() && std::mem::take(&mut self.focus);
        let result = match &mut self.content {
            Content::Create { name, observers } => {
                field(ui, "Channel name", name, "e.g. Engineering", focus);
                ui.label("Permanent observers (optional)");
                ui.label(caption("Paste a contact token for each observer. Observers can read the channel’s full history for its lifetime."));
                multiline(ui, observers, "One contact token per line");
                (
                    "Create channel",
                    (!name.trim().is_empty()).then(|| Request::ChannelCreate {
                        name: name.trim().to_owned(),
                        observers: observers.split_whitespace().map(str::to_owned).collect(),
                        max_hops: None,
                        sub_ttl_ms: None,
                        max_subs: None,
                        idem: None,
                    }),
                )
            }
            Content::Join { token } => {
                field(ui, "Invitation or channel token", token, "invite:…", focus);
                (
                    "Join channel",
                    (!token.trim().is_empty()).then(|| Request::ChannelJoin {
                        channel: token.trim().to_owned(),
                    }),
                )
            }
            Content::Invite(form) => {
                ui.label(RichText::new("Role").strong()).on_hover_text(
                    "What those who join with the invitation may do in the channel. Both roles read it; \
                     only \u{201c}Can read and post\u{201d} writes messages.",
                );
                logicraft_ui::segments(
                    ui,
                    &mut form.role,
                    &[
                        (Role::Writer, "Can read and post", ""),
                        (Role::Reader, "Read only", ""),
                    ],
                );
                ui.add_space(8.0);
                if form.full_history_allowed {
                    ui.label(RichText::new("History access").strong())
                        .on_hover_text(
                            "How far back they read. \u{201c}From admission\u{201d} \
                             starts when each joins; \u{201c}Full history\u{201d} includes \
                             everything written before.",
                        );
                    logicraft_ui::segments(
                        ui,
                        &mut form.history,
                        &[
                            (History::New, "From admission", ""),
                            (History::Full, "Full history", ""),
                        ],
                    );
                }
                ui.label(caption(match form.history {
                    History::New => "Reads what is written after joining.",
                    _ => "Also reads everything written before joining.",
                }));
                ui.add_space(8.0);
                titled(
                    ui,
                    "After this time the invitation admits nobody. Until then it is a \
                     secret: whoever holds it can join.",
                    |ui, hover| {
                        logicraft_ui::Property::settings("Expires after")
                            .hover(hover)
                            .choice(
                                ui,
                                &mut form.minutes,
                                [
                                    (15, "15 minutes"),
                                    (60, "1 hour"),
                                    (1440, "1 day"),
                                    (10080, "7 days"),
                                ],
                            );
                    },
                );
                titled(
                    ui,
                    "How many participants this one invitation admits. Each one who \
                     joins with it uses it once; after the last use it admits nobody.",
                    |ui, hover| {
                        logicraft_ui::Property::settings("Can be used")
                            .hover(hover)
                            .choice(
                                ui,
                                &mut form.uses,
                                [
                                    (1, "Once"),
                                    (5, "5 times"),
                                    (25, "25 times"),
                                    (100, "100 times"),
                                ],
                            );
                    },
                );
                ui.add_space(4.0);
                (
                    "Generate invitation",
                    Some(Request::ChannelInvite {
                        channel: form.channel.clone(),
                        role: form.role,
                        history: form.history,
                        ttl_ms: form.minutes * 60_000,
                        uses: form.uses,
                    }),
                )
            }
            Content::Invitation(invite) => {
                ui.label(
                    "Send this invitation to the people you are inviting. Whoever holds it \
                     can join, so send it privately.",
                );
                ui.add_space(8.0);
                // The token on one line, cut with an ellipsis, in a box of
                // its own.
                egui::Frame::new()
                    .fill(theme::BACKGROUND)
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
                    .corner_radius(8)
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let token = theme::single_line(
                            ui,
                            &invite.invite,
                            egui::FontId::monospace(crate::typography::monospaced(14.0)),
                            theme::TEXT,
                            ui.available_width(),
                        );
                        ui.label(token);
                    });
                ui.add_space(6.0);
                ui.label(caption(format!(
                    "Admits {} · expires {}",
                    if invite.uses == 1 {
                        "one participant".to_owned()
                    } else {
                        format!("{} participants", invite.uses)
                    },
                    time(invite.expires_ms, "%d %b %H:%M UTC")
                )));
                ui.add_space(8.0);
                return None;
            }
            Content::Grant(form) => form.show(ui, focus),
            Content::RequestKeys { channel } => {
                ui.label(
                    "Ask the channel’s operators and admins to resend the keys you can access.",
                );
                (
                    "Send request",
                    Some(Request::ChannelRequestKeys {
                        channel: channel.clone(),
                    }),
                )
            }
            Content::ReleaseLease { channel, lease } => {
                ("Confirm release", Some(lease.show(ui, channel)))
            }
            Content::NewDirect { contact, text } => {
                field(ui, "Recipient contact token", contact, "contact:…", focus);
                ui.label("Message");
                multiline(ui, text, "Write a message");
                (
                    "Send message",
                    (!contact.trim().is_empty() && !text.trim().is_empty()).then(|| {
                        Request::MessageDm {
                            contact: contact.trim().to_owned(),
                            text: text.clone(),
                            idem: None,
                        }
                    }),
                )
            }
            Content::CreateSub {
                stream,
                name,
                description,
            } => {
                field(ui, "Name", name, "e.g. build", focus);
                ui.label(caption(
                    "Use lowercase letters, digits, hyphens and underscores.",
                ));
                ui.label("Description (optional)");
                multiline(ui, description, "Describe this conversation");
                (
                    "Create sub-channel",
                    (!name.trim().is_empty()).then(|| Request::SubchannelCreate {
                        channel: stream.channel.clone(),
                        parent: stream.sub.clone(),
                        name: name.trim().to_owned(),
                        description: description.trim().to_owned(),
                        idem: None,
                    }),
                )
            }
            Content::EditSub { channel, id, kind } => match kind {
                SubEdit::Name(name) => {
                    field(ui, "Name", name, "", focus);
                    (
                        "Rename",
                        (!name.trim().is_empty()).then(|| Request::SubchannelRename {
                            channel: channel.clone(),
                            sub: id.clone(),
                            name: name.trim().to_owned(),
                            idem: None,
                        }),
                    )
                }
                SubEdit::Description(description) => {
                    ui.label("Description");
                    multiline(ui, description, "Describe this conversation");
                    (
                        "Save",
                        Some(Request::SubchannelDescribe {
                            channel: channel.clone(),
                            sub: id.clone(),
                            description: description.trim().to_owned(),
                            idem: None,
                        }),
                    )
                }
                SubEdit::Archive(archived) => {
                    if *archived {
                        ui.label("This closes the sub-channel and its descendants to new messages. Their history remains readable.");
                    } else {
                        ui.label("This reopens the sub-channel when all its ancestors are open.");
                    }
                    (
                        if *archived { "Archive" } else { "Reopen" },
                        Some(Request::SubchannelArchive {
                            channel: channel.clone(),
                            sub: id.clone(),
                            archived: *archived,
                            idem: None,
                        }),
                    )
                }
            },
            Content::Subscriptions(form) => {
                ui.label(format!(
                    "You receive the messages of a sub-channel of {} only if you follow \
                     it.",
                    form.name
                ));
                ui.label(caption(
                    "Messages of the channel itself always arrive, and so does a notice \
                     when someone mentions you in a sub-channel you do not follow. This \
                     is your setting for this channel; other members choose their own.",
                ));
                ui.add_space(6.0);
                ui.checkbox(
                    &mut form.all,
                    "Follow every sub-channel, including those created later",
                );
                ui.add_space(4.0);
                if form.subs.is_empty() {
                    ui.label(caption("This channel has no sub-channels yet."));
                } else {
                    ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                        ui.add_enabled_ui(!form.all, |ui| {
                            for (_, title, followed) in &mut form.subs {
                                let mut shown = form.all || *followed;
                                if ui.checkbox(&mut shown, title.as_str()).changed() {
                                    *followed = shown;
                                }
                            }
                        });
                    });
                }
                ui.add_space(6.0);
                ui.label("Also follow by pattern").on_hover_text(
                    "A path follows the sub-channel of that name, also one created or \
                     renamed to it later. A path ending in .* follows everything under it.",
                );
                ui.label(caption(
                    "One per line, for example project.build or project.*",
                ));
                if multiline(ui, &mut form.patterns, "project.*").changed() {
                    self.error = None;
                }
                ("Save", Some(form.request()))
            }
            Content::Leave { channel, title } => {
                ui.label(format!("Leave {title}?"));
                (
                    "Leave channel",
                    Some(Request::ChannelLeave {
                        channel: channel.clone(),
                        idem: None,
                    }),
                )
            }
            Content::Revoke {
                channel,
                identity,
                name,
            } => {
                ui.label(format!("Remove {name} from this channel?"));
                ui.monospace(identity.as_str());
                ui.label(caption(
                    "This revokes access to future messages once the channel receives the change.",
                ));
                (
                    "Remove member",
                    Some(Request::ChannelRevoke {
                        channel: channel.clone(),
                        identity: identity.clone(),
                        idem: None,
                    }),
                )
            }
            Content::Info { body, .. } => {
                ui.label(crate::identifiers::label(body, 14.0, crate::theme::TEXT));
                return None;
            }
            Content::Message(message) => {
                self.details.show(ui, message);
                return None;
            }
            Content::Forward(form) => {
                ui.label("To");
                let chosen = form
                    .to
                    .and_then(|index| form.choices.get(index))
                    .map_or("Choose a conversation", |(_, title)| title.as_str());
                egui::ComboBox::from_id_salt("forward-to")
                    .width(ui.available_width())
                    .selected_text(chosen)
                    .show_ui(ui, |ui| {
                        for (index, (_, title)) in form.choices.iter().enumerate() {
                            ui.selectable_value(&mut form.to, Some(index), title);
                        }
                    });
                ui.label("Comment (optional)");
                multiline(ui, &mut form.text, "Add a message");
                ui.label(caption(
                    "The forward names the original and does not copy it. Members who cannot \
                     read its conversation see only that a message was forwarded.",
                ));
                ("Forward", form.request())
            }
        };
        Some(result)
    }
}

/// A settings row whose title, as well as its control, shows `hover` when
/// the pointer rests on it. The row draws its title itself, in a column of
/// the width given here.
fn titled(ui: &mut Ui, hover: &str, row: impl FnOnce(&mut Ui, &str)) {
    const TITLE: f32 = 91.0;
    let top = ui.cursor().min;
    row(ui, hover);
    let title = egui::Rect::from_min_max(top, egui::pos2(top.x + TITLE, ui.cursor().top()));
    ui.interact(
        title,
        ui.scope_id().with(("title", hover)),
        egui::Sense::hover(),
    )
    .on_hover_text(hover);
}

fn field(ui: &mut Ui, label: &str, value: &mut String, hint: &str, focus: bool) {
    let label = ui.label(label);
    let answer = ui
        .add(
            TextEdit::singleline(value)
                .hint_text(hint)
                .desired_width(f32::INFINITY),
        )
        .labelled_by(label.id);
    if focus {
        answer.request_focus();
    }
}

fn multiline(ui: &mut Ui, value: &mut String, hint: &str) -> egui::Response {
    ui.add(
        TextEdit::multiline(value)
            .hint_text(hint)
            .desired_rows(3)
            .desired_width(f32::INFINITY),
    )
}

pub(crate) struct Retry<T = Request> {
    last: Option<(T, String)>,
}

impl<T> Default for Retry<T> {
    fn default() -> Self {
        Self { last: None }
    }
}

impl<T: PartialEq> Retry<T> {
    pub fn key(&mut self, value: T) -> Result<String, String> {
        if let Some((_, key)) = self.last.as_ref().filter(|(last, _)| last == &value) {
            return Ok(key.clone());
        }
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|_| "Could not generate a retry key.".to_owned())?;
        let key = airc_daemon::text::hex(&bytes);
        self.last = Some((value, key.clone()));
        Ok(key)
    }
}

impl Retry {
    pub fn prepare(&mut self, request: Request) -> Result<Request, String> {
        let mut sent = request.clone();
        let key = match &mut sent {
            Request::ChannelCreate { idem, .. }
            | Request::ChannelGrant { idem, .. }
            | Request::ChannelChangeMemberRole { idem, .. }
            | Request::ChannelRevoke { idem, .. }
            | Request::LeaseRelease { idem, .. }
            | Request::SubchannelCreate { idem, .. }
            | Request::SubchannelRename { idem, .. }
            | Request::SubchannelDescribe { idem, .. }
            | Request::SubchannelArchive { idem, .. }
            | Request::SubchannelSubscribe { idem, .. }
            | Request::MessageSend { idem, .. }
            | Request::MessageForward { idem, .. }
            | Request::MessageDm { idem, .. } => idem,
            _ => return Ok(sent),
        };
        *key = Some(self.key(request)?);
        Ok(sent)
    }
}

#[cfg(test)]
mod subscription_tests {
    use super::*;

    #[test]
    fn the_follow_form_reads_patterns_into_choices_and_writes_them_back() {
        let set = ["*", "msg:b", "docs", "proj.*", "gone.path"]
            .map(str::to_owned)
            .into();
        let subs = [
            ("msg:a", Some("proj.build"), "proj.build"),
            ("msg:b", Some("ops"), "ops"),
            ("msg:c", Some("docs"), "docs"),
            ("msg:d", None, "unnamed"),
        ]
        .map(|(id, path, title)| (id.to_owned(), path.map(str::to_owned), title.to_owned()));
        let mut form = SubscriptionForm::new("ch:1".into(), "Team".into(), &set, subs);
        assert!(form.all);
        let followed: Vec<_> = form
            .subs
            .iter()
            .map(|(id, _, on)| (id.as_str(), *on))
            .collect();
        assert_eq!(
            followed,
            [
                ("msg:a", false),
                ("msg:b", true),
                ("msg:c", true),
                ("msg:d", false)
            ]
        );
        // Patterns that name no listed sub-channel stay as written.
        assert_eq!(form.patterns, "gone.path\nproj.*");

        form.all = false;
        form.subs[0].2 = true;
        form.subs[1].2 = false;
        let Request::SubchannelSubscribe {
            channel, patterns, ..
        } = form.request()
        else {
            panic!("the form sets subscriptions");
        };
        assert_eq!(channel, "ch:1");
        // A path chosen from the list is written as the token.
        assert_eq!(patterns, ["msg:a", "msg:c", "gone.path", "proj.*"]);
    }
}
