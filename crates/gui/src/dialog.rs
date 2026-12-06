use airc_daemon::api::{History, Invite, Message, Request, Role, Status, Subchannel};
use egui::{
    Align, Context, DragValue, Frame, Id, Layout, Modal, RichText, ScrollArea, TextEdit, Ui,
};

use crate::daemon::Stream;
use crate::message::Details;
use crate::theme::{self, ERROR, MUTED, caption, literal, primary, short, time};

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
    Subscriptions {
        channel: String,
        patterns: String,
    },
    Revoke {
        channel: String,
        identity: String,
        name: String,
    },
    Identity(Status),
    Info {
        title: String,
        body: String,
    },
    Message(Message),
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
            Self::Invite(_) => "Invite a participant",
            Self::Invitation(_) => "Invitation ready",
            Self::NewDirect { .. } => "New direct message",
            Self::CreateSub { .. } => "Create a sub-channel",
            Self::EditSub { kind, .. } => match kind {
                SubEdit::Name(_) => "Rename sub-channel",
                SubEdit::Description(_) => "Edit sub-channel description",
                SubEdit::Archive(true) => "Archive sub-channel",
                SubEdit::Archive(false) => "Reopen sub-channel",
            },
            Self::Subscriptions { .. } => "Sub-channel subscriptions",
            Self::Revoke { .. } => "Remove a member",
            Self::Identity(_) => "Your identity",
            Self::Info { title, .. } => title,
            Self::Message(_) => "Message details",
        }
    }
}

pub(crate) struct InviteForm {
    pub channel: String,
    role: Role,
    history: History,
    minutes: u64,
    uses: u32,
}

impl InviteForm {
    pub fn new(channel: String) -> Self {
        Self {
            channel,
            role: Role::Writer,
            history: History::New,
            minutes: 60,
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
        let mut modal = Modal::new(Id::new(("modal", self.content.title())));
        if message_details {
            modal = modal.frame(
                Frame::popup(&ctx.style())
                    .inner_margin(18)
                    .corner_radius(14),
            );
        }
        let result = modal.show(ctx, |ui| {
            let mut title = RichText::new(self.content.title()).size(20.0).strong();
            if message_details {
                ui.set_width((ctx.content_rect().width() - 64.0).clamp(280.0, 410.0));
                title = title.family(theme::bold_family());
            } else {
                ui.set_width(ui.available_width().clamp(300.0, 450.0));
            }
            ui.label(title);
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
            ui.add_space(5.0);
            if let Some((label, request)) = form {
                ui.horizontal(|ui| {
                    let valid = request.is_some();
                    if ui.add_enabled(!pending && valid, primary(label)).clicked()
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
                })
                .inner
            } else if message_details {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_sized([65.0, 28.0], egui::Button::new("Done"))
                        .clicked()
                        .then_some(DialogAction::Close)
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
                ui.label("Role");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut form.role, Role::Writer, "Can read and post");
                    ui.selectable_value(&mut form.role, Role::Reader, "Read only");
                });
                ui.label("History access");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut form.history, History::New, "From admission");
                    ui.selectable_value(&mut form.history, History::Full, "Full history");
                });
                ui.horizontal(|ui| {
                    ui.label("Expires in");
                    ui.add(
                        DragValue::new(&mut form.minutes)
                            .range(1..=10080)
                            .suffix(" min"),
                    );
                    ui.label("Uses");
                    ui.add(DragValue::new(&mut form.uses).range(1..=100));
                });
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
                ui.label(caption(format!(
                    "{} use(s) · expires {} · keep this token private",
                    invite.uses,
                    time(invite.expires_ms, "%d %b %H:%M UTC")
                )));
                token_value(ui, "Copy invitation", &invite.invite);
                return None;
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
            Content::Subscriptions { channel, patterns } => {
                ui.label("Choose which sub-channels receive messages from peers on this device.");
                ui.label(caption("Enter one path or announcement ID per line. Use project.* for descendants, or * for every sub-channel."));
                if multiline(ui, patterns, "e.g. project.build").changed() {
                    self.error = None;
                }
                (
                    "Save subscriptions",
                    Some(Request::SubchannelSubscribe {
                        channel: channel.clone(),
                        patterns: patterns.split_whitespace().map(str::to_owned).collect(),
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
            Content::Identity(status) => {
                ui.label(caption("Identity"));
                ui.monospace(&status.identity);
                ui.label(caption("Accountable owner"));
                ui.monospace(&status.owner);
                if let Some(kind) = &status.kind {
                    ui.label(caption(format!("Owner claims {}", literal(kind, false))));
                }
                ui.label("Share your contact token to receive an invitation or a direct message.");
                token_value(ui, "Copy contact token", &status.contact);
                return None;
            }
            Content::Info { body, .. } => {
                ui.label(crate::identifiers::label(body, 14.0, crate::theme::TEXT));
                return None;
            }
            Content::Message(message) => {
                self.details.show(ui, message);
                return None;
            }
        };
        Some(result)
    }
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

fn token_value(ui: &mut Ui, label: &str, token: &str) {
    ui.label(RichText::new(short(token)).monospace().color(MUTED));
    if ui.button(label).clicked() {
        ui.ctx().copy_text(token.to_owned());
    }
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
            | Request::ChannelRevoke { idem, .. }
            | Request::SubchannelCreate { idem, .. }
            | Request::SubchannelRename { idem, .. }
            | Request::SubchannelDescribe { idem, .. }
            | Request::SubchannelArchive { idem, .. }
            | Request::SubchannelSubscribe { idem, .. }
            | Request::MessageSend { idem, .. }
            | Request::MessageDm { idem, .. } => idem,
            _ => return Ok(sent),
        };
        *key = Some(self.key(request)?);
        Ok(sent)
    }
}
