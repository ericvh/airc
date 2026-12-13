//! The forms of the channel window's panes. Each keeps what is typed and
//! builds the request that sends it; a form without an edit of its own
//! takes what the group view reports.

use std::collections::BTreeSet;

use airc_api::api::{ChannelPolicy, Forge, ForgeProvider, History, Request, Role, op};
use airc_api::text;
use egui::{ComboBox, Id, RichText, TextEdit, Ui};

use super::ChannelAction;
use crate::daemon::{Group, Stream};
use crate::dialog::{Content, SubEdit};
use crate::icons::Icon;
use crate::settings_window::rows::{entry, group, row, rule, switch_row, title};
use crate::theme::{self, TEXT, caption, literal, short};
use crate::widgets::{self, Health};

/// A field under its name, as wide as the card.
fn field(ui: &mut Ui, name: &str, value: &mut String, hint: &str) -> egui::Response {
    let label = ui.label(RichText::new(name).color(TEXT));
    ui.add(
        TextEdit::singleline(value)
            .hint_text(hint)
            .desired_width(f32::INFINITY),
    )
    .labelled_by(label.id)
}

/// A text of several lines under its name and caption.
fn lines(ui: &mut Ui, name: &str, help: &str, value: &mut String, hint: &str) -> egui::Response {
    let label = ui.label(RichText::new(name).color(TEXT));
    if !help.is_empty() {
        ui.label(caption(help));
    }
    ui.add(
        TextEdit::multiline(value)
            .hint_text(hint)
            .desired_rows(3)
            .desired_width(f32::INFINITY),
    )
    .labelled_by(label.id)
}

/// The words of a role in a segment, and what it may do.
fn role_choice(role: Role) -> (Role, &'static str, &'static str) {
    match role {
        Role::Reader => (Role::Reader, "Reader", "Reads messages."),
        Role::Writer => (Role::Writer, "Writer", "Reads and sends messages."),
        Role::Operator => (
            Role::Operator,
            "Operator",
            "Manages ordinary members and sub-channels.",
        ),
        Role::Admin => (
            Role::Admin,
            "Admin",
            "Manages member roles, history access, and mailboxes.",
        ),
    }
}

fn history_row(ui: &mut Ui, history: &mut History) -> bool {
    let help = match history {
        History::New => "Reads what is written after joining.",
        _ => "Also reads everything written before joining.",
    };
    row(ui, "History", help, |ui| {
        widgets::segments(
            ui,
            history,
            &[
                (History::New, "From admission", ""),
                (History::Full, "Full history", ""),
            ],
        )
    })
}

/// Which sub-channels of the channel this identity follows.
pub(super) struct Following {
    channel: String,
    /// The patterns the form was filled in from.
    basis: BTreeSet<String>,
    /// The sub-channels it lists, by announcement token.
    listed: Vec<String>,
    /// Whether the pattern `*` is set.
    all: bool,
    /// Each sub-channel: its announcement token, its title, and whether it
    /// is followed by its token or by its exact path.
    subs: Vec<(String, String, bool)>,
    /// The other patterns, one per line.
    patterns: String,
    touched: bool,
}

impl Following {
    pub(super) fn new(channel: String, group: &Group) -> Self {
        let mut rest = group.subscriptions.patterns.clone();
        let all = rest.remove("*");
        let subs: Vec<_> = group
            .subchannels
            .iter()
            .map(|sub| {
                let by_id = rest.remove(&sub.id);
                let by_path = sub.path.as_ref().is_some_and(|path| rest.remove(path));
                (
                    sub.id.clone(),
                    crate::panels::sub_title(sub),
                    by_id || by_path,
                )
            })
            .collect();
        Self {
            channel,
            basis: group.subscriptions.patterns.clone(),
            listed: subs.iter().map(|(id, _, _)| id.clone()).collect(),
            all,
            subs,
            patterns: rest.into_iter().collect::<Vec<_>>().join("\n"),
            touched: false,
        }
    }

    pub(super) fn follow(&mut self, group: &Group) {
        let listed = group.subchannels.iter().map(|sub| &sub.id);
        let changed = group.subscriptions.patterns != self.basis || !listed.eq(self.listed.iter());
        if changed && !self.touched {
            *self = Self::new(self.channel.clone(), group);
        }
    }

    pub(super) fn saved(&mut self) {
        self.touched = false;
    }

    /// The request that sets what the form shows, once it changed. A
    /// sub-channel chosen from the list is followed by its announcement
    /// token, which a rename does not change.
    pub(super) fn request(&self) -> Option<Request> {
        if !self.touched {
            return None;
        }
        let patterns: Vec<String> = self
            .all
            .then(|| "*".to_owned())
            .into_iter()
            .chain(
                self.subs
                    .iter()
                    .filter(|(_, _, followed)| *followed)
                    .map(|(id, _, _)| id.clone()),
            )
            .chain(self.patterns.split_whitespace().map(str::to_owned))
            .collect();
        Some(Request::SubchannelSubscribe(op::SubchannelSubscribe {
            channel: self.channel.clone(),
            patterns,
            idem: None,
        }))
    }

    pub(super) fn rows(&mut self, ui: &mut Ui, title: &str) {
        group(ui, |ui| {
            self.touched |= switch_row(
                ui,
                "Follow every sub-channel",
                "Including those created later.",
                &mut self.all,
            )
            .changed();
        });
        crate::settings_window::rows::title(ui, "Sub-channels");
        group(ui, |ui| {
            if self.subs.is_empty() {
                ui.label(caption("This channel has no sub-channels yet."));
                return;
            }
            let all = self.all;
            ui.add_enabled_ui(!all, |ui| {
                for (index, (_, name, followed)) in self.subs.iter_mut().enumerate() {
                    if index > 0 {
                        rule(ui);
                    }
                    let mut shown = all || *followed;
                    if switch_row(ui, name, "", &mut shown).changed() {
                        *followed = shown;
                        self.touched = true;
                    }
                }
            });
        });
        crate::settings_window::rows::title(ui, "Patterns");
        group(ui, |ui| {
            self.touched |= lines(
                ui,
                "Also follow by pattern",
                "One per line, for example project.build or project.*",
                &mut self.patterns,
                "project.*",
            )
            .on_hover_text(
                "A path follows the sub-channel of that name, also one created or renamed \
                 to it later. A path ending in .* follows everything under it.",
            )
            .changed();
        });
        ui.label(caption(format!(
            "Messages of {} itself always arrive, and so does a notice when someone \
             mentions you in a sub-channel you do not follow. Other members choose their own.",
            literal(title, false)
        )));
    }
}

/// A new invitation.
pub(super) struct InviteForm {
    channel: String,
    role: Role,
    history: History,
    full_history_allowed: bool,
    minutes: u64,
    uses: u32,
    supports_compact: bool,
    compact: bool,
}

impl InviteForm {
    pub(super) fn new(channel: String, full_history_allowed: bool) -> Self {
        let compact = text::compact::supports_invitation(&channel);
        Self {
            channel,
            role: Role::Writer,
            history: History::New,
            full_history_allowed,
            // The default of `airc channel invite`.
            minutes: 1440,
            uses: 1,
            supports_compact: compact,
            compact,
        }
    }

    pub(super) fn request(&self) -> Request {
        if self.compact {
            Request::ChannelInviteCompact(op::ChannelInviteCompact {
                channel: self.channel.clone(),
                role: self.role,
                history: self.history,
                ttl_ms: self.minutes * 60_000,
                uses: self.uses,
            })
        } else {
            Request::ChannelInvite(op::ChannelInvite {
                channel: self.channel.clone(),
                role: self.role,
                history: self.history,
                ttl_ms: self.minutes * 60_000,
                uses: self.uses,
                name: true,
            })
        }
    }

    pub(super) fn rows(&mut self, ui: &mut Ui) {
        group(ui, |ui| {
            if self.supports_compact {
                if switch_row(
                    ui,
                    "Compact invitation",
                    "Shorter to share. The recipient needs a version of AiRC that supports it.",
                    &mut self.compact,
                )
                .changed()
                    && self.compact
                {
                    self.uses = self.uses.min(25);
                }
                rule(ui);
            }
            row(ui, "Role", role_choice(self.role).2, |ui| {
                widgets::segments(
                    ui,
                    &mut self.role,
                    &[role_choice(Role::Writer), role_choice(Role::Reader)],
                );
            });
            if self.full_history_allowed {
                rule(ui);
                history_row(ui, &mut self.history);
            }
            rule(ui);
            row(ui, "Expires after", "", |ui| {
                let choices = [
                    (15, "15 minutes"),
                    (60, "1 hour"),
                    (1440, "1 day"),
                    (10080, "7 days"),
                ];
                choice(ui, "invite-expiry", &mut self.minutes, &choices);
            });
            rule(ui);
            row(ui, "Can be used", "", |ui| {
                let choices = [
                    (1, "Once"),
                    (5, "5 times"),
                    (25, "25 times"),
                    (100, "100 times"),
                ];
                let options = if self.compact {
                    &choices[..3]
                } else {
                    &choices
                };
                choice(ui, "invite-uses", &mut self.uses, options);
            });
        });
        ui.label(caption(
            "Whoever holds the invitation can join until it expires or is used up, so \
             send it privately.",
        ));
    }
}

/// A drop-down of `choices` as wide as the column of controls.
fn choice<T: Copy + PartialEq>(ui: &mut Ui, id: &str, value: &mut T, choices: &[(T, &str)]) {
    let shown = choices
        .iter()
        .find(|(option, _)| option == value)
        .map_or("", |(_, name)| name);
    ComboBox::from_id_salt(id)
        .width(ui.available_width())
        .selected_text(shown)
        .show_ui(ui, |ui| {
            for (option, name) in choices {
                ui.selectable_value(value, *option, *name);
            }
        });
}

/// Only the parts of a verified contact needed for the caption. Look up
/// the current local name separately, even while the token stays the same.
enum GrantContact {
    Invalid,
    Full {
        identity: String,
        signed: Option<String>,
    },
    /// The daemon resolves compact contacts and reports newer versions.
    ForDaemon,
}

impl GrantContact {
    fn check(input: &str) -> Self {
        let token = input.trim();
        if let Some(contact) = text::parse_contact(token) {
            Self::Full {
                identity: text::identity(&contact.identity),
                signed: contact.name.map(|name| name.name),
            }
        } else if text::compact::parse_contact(token).is_some()
            || (token.starts_with("contact:v") && text::compact::unsupported_version(token))
        {
            Self::ForDaemon
        } else {
            Self::Invalid
        }
    }
}

/// Admission of a participant by contact token.
pub(super) struct GrantForm {
    channel: String,
    contact: String,
    checked: GrantContact,
    role: Role,
    history: History,
    admin: bool,
}

impl GrantForm {
    pub(super) fn new(channel: String, admin: bool) -> Self {
        Self {
            channel,
            contact: String::new(),
            checked: GrantContact::Invalid,
            role: Role::Writer,
            history: History::New,
            admin,
        }
    }

    pub(super) fn saved(&mut self) {
        self.contact.clear();
        self.checked = GrantContact::Invalid;
    }

    pub(super) fn valid(&self) -> bool {
        !matches!(self.checked, GrantContact::Invalid)
    }

    pub(super) fn request(&self) -> Request {
        Request::ChannelGrant(op::ChannelGrant {
            channel: self.channel.clone(),
            contact: self.contact.trim().to_owned(),
            role: self.role,
            history: self.history,
            idem: None,
        })
    }

    pub(super) fn rows(&mut self, ui: &mut Ui) {
        group(ui, |ui| {
            if field(ui, "Contact token", &mut self.contact, "contact:…").changed() {
                self.checked = GrantContact::check(&self.contact);
            }
            if let GrantContact::Full { identity, signed } = &self.checked {
                let name = crate::people::token_caption(ui.ctx(), identity, signed.as_deref());
                ui.label(caption(format!("Contact of {name}")));
            } else if !self.valid() && !self.contact.trim().is_empty() {
                ui.label(caption("Paste a valid contact token."));
            } else {
                ui.label(caption(
                    "The participant copies it from Settings → Identity.",
                ));
            }
            rule(ui);
            row(ui, "Role", role_choice(self.role).2, |ui| {
                let roles = [Role::Reader, Role::Writer, Role::Operator, Role::Admin]
                    .map(|role| (role, theme::role(role)));
                let choices = if self.admin { &roles[..] } else { &roles[..2] };
                choice(ui, "grant-role", &mut self.role, choices);
            });
            if self.admin {
                rule(ui);
                history_row(ui, &mut self.history);
            }
        });
    }
}

/// The helpers this identity issued, and a new one or a renewal.
pub(super) struct HelperForm {
    channel: String,
    allow_writer: bool,
    role: Role,
    ttl: String,
    subscriptions: String,
    /// The helper being renewed.
    renewing: Option<String>,
}

impl HelperForm {
    pub(super) fn new(channel: String, group: &Group) -> Self {
        let allow_writer = super::actor(Some(group)).is_none_or(|actor| actor.role != Role::Reader);
        Self {
            channel,
            allow_writer,
            role: if allow_writer {
                Role::Writer
            } else {
                Role::Reader
            },
            ttl: String::new(),
            subscriptions: String::new(),
            renewing: None,
        }
    }

    /// Stops a renewal of a helper that is no longer listed.
    pub(super) fn follow(&mut self, group: &Group) {
        if let Some(identity) = &self.renewing
            && !group
                .members
                .iter()
                .any(|member| &member.identity == identity)
        {
            self.renewing = None;
        }
    }

    pub(super) fn saved(&mut self) {
        self.ttl.clear();
        self.subscriptions.clear();
        self.renewing = None;
    }

    pub(super) fn renewing(&self) -> Option<&str> {
        self.renewing.as_deref()
    }

    pub(super) fn stop_renewing(&mut self) {
        self.renewing = None;
    }

    /// The lifetime typed, in milliseconds: `Ok(None)` for the channel's
    /// limit, `Err` for a text that is no positive number of minutes.
    fn ttl_ms(&self) -> Result<Option<u64>, ()> {
        let ttl = self.ttl.trim();
        if ttl.is_empty() {
            return Ok(None);
        }
        ttl.parse::<u64>()
            .ok()
            .and_then(|minutes| minutes.checked_mul(60_000))
            .filter(|ms| *ms != 0)
            .map(Some)
            .ok_or(())
    }

    pub(super) fn request(&self) -> Option<Request> {
        let ttl_ms = self.ttl_ms().ok()?;
        Some(match &self.renewing {
            Some(identity) => Request::SubRenew(op::SubRenew {
                channel: self.channel.clone(),
                identity: identity.clone(),
                ttl_ms,
                idem: None,
            }),
            None => Request::SubCreate(op::SubCreate {
                channel: self.channel.clone(),
                role: Some(self.role),
                kind: None,
                ttl_ms,
                subscribe: self
                    .subscriptions
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(str::to_owned)
                    .collect(),
                idem: None,
            }),
        })
    }

    pub(super) fn rows(
        &mut self,
        ui: &mut Ui,
        view: &Group,
        issuer: &str,
    ) -> Option<ChannelAction> {
        let mut action = None;
        let mut helpers = view
            .members
            .iter()
            .filter(|member| member.issuer.as_deref() == Some(issuer))
            .peekable();
        if helpers.peek().is_some() {
            title(ui, "Your helpers");
            group_card(ui, |ui| {
                for (index, member) in helpers.enumerate() {
                    if index > 0 {
                        rule(ui);
                    }
                    let renewable = view
                        .renewable_helpers
                        .as_ref()
                        .is_ok_and(|held| held.contains(&member.identity));
                    let expiry = member.expires_ms.map_or_else(
                        || "expiry unreported".to_owned(),
                        |at| format!("ends {}", crate::time::utc_minute(at)),
                    );
                    let detail = format!("{} · {expiry}", theme::role(member.role));
                    let name = short(&member.identity);
                    let health = if self.renewing.as_deref() == Some(&member.identity) {
                        Health::Waiting
                    } else {
                        Health::Good
                    };
                    entry(ui, Some(health), name, &detail, None, |ui| {
                        let id = Id::unique(("helper-options", &member.identity));
                        Icon::More.menu(ui, id, "Helper actions", true, |ui| {
                            if renewable && Icon::Hourglass.menu_item(ui, "Renew…").clicked() {
                                self.renewing = Some(member.identity.clone());
                                ui.close();
                            }
                            if Icon::Copy.menu_item(ui, "Copy identity").clicked() {
                                ui.ctx().copy_text(member.identity.clone());
                                ui.close();
                            }
                            if Icon::PersonRemove.menu_item(ui, "Remove…").clicked() {
                                action = Some(ChannelAction::Dialog(Content::Revoke {
                                    channel: self.channel.clone(),
                                    identity: member.identity.clone(),
                                    name: name.to_owned(),
                                }));
                                ui.close();
                            }
                        });
                    });
                }
            });
            if let Err(error) = &view.renewable_helpers {
                ui.label(caption(format!(
                    "Could not check which helpers this daemon holds. {}",
                    literal(error, false)
                )));
            } else {
                ui.label(caption(
                    "Renew a helper from the daemon that holds its keys.",
                ));
            }
        }
        match &self.renewing {
            Some(identity) => title(ui, &format!("Renew {}", short(identity))),
            None => title(ui, "New helper"),
        }
        group_card(ui, |ui| {
            if self.renewing.is_none() {
                row(ui, "Role", role_choice(self.role).2, |ui| {
                    if self.allow_writer {
                        widgets::segments(
                            ui,
                            &mut self.role,
                            &[role_choice(Role::Writer), role_choice(Role::Reader)],
                        );
                    } else {
                        crate::settings_window::rows::value(ui, "Reader");
                    }
                });
                rule(ui);
            }
            let help = if self.ttl_ms().is_err() {
                "Enter a positive number of minutes, or leave it empty."
            } else {
                "In minutes. Empty takes the channel's limit."
            };
            row(ui, "Lifetime", help, |ui| {
                ui.add(
                    TextEdit::singleline(&mut self.ttl)
                        .hint_text("Channel limit")
                        .desired_width(ui.available_width()),
                );
            });
            if self.renewing.is_none() {
                rule(ui);
                lines(
                    ui,
                    "Sub-channels to follow",
                    "One per line. Leave it empty to follow none.",
                    &mut self.subscriptions,
                    "build",
                );
            }
        });
        ui.label(caption(
            "A helper acts in this channel on your behalf until its admission ends.",
        ));
        action
    }
}

fn group_card<R>(ui: &mut Ui, rows: impl FnOnce(&mut Ui) -> R) -> R {
    group(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        rows(ui)
    })
}

/// The channel policy.
pub(super) struct PolicyForm {
    basis: Option<ChannelPolicy>,
    edits: bool,
    operator_retraction: bool,
    touched: bool,
}

impl PolicyForm {
    pub(super) fn new(policy: Option<&ChannelPolicy>) -> Self {
        Self {
            basis: policy.cloned(),
            edits: policy.is_some_and(|policy| policy.edits),
            operator_retraction: policy.is_some_and(|policy| policy.operator_retraction),
            touched: false,
        }
    }

    pub(super) fn follow(&mut self, policy: Option<&ChannelPolicy>) {
        if policy != self.basis.as_ref() && !self.touched {
            *self = Self::new(policy);
        }
    }

    pub(super) fn saved(&mut self) {
        self.touched = false;
    }

    pub(super) fn request(&self, channel: &str) -> Option<Request> {
        let policy = self.basis.as_ref()?;
        let edits = (policy.edits != self.edits).then_some(self.edits);
        let operator_retraction = (policy.operator_retraction != self.operator_retraction)
            .then_some(self.operator_retraction);
        (edits.is_some() || operator_retraction.is_some()).then(|| {
            Request::ChannelPolicySet(op::ChannelPolicySet {
                channel: channel.to_owned(),
                edits,
                operator_retraction,
                idem: None,
            })
        })
    }

    pub(super) fn rows(&mut self, ui: &mut Ui, admin: bool, reported: bool) {
        if !reported {
            group(ui, |ui| {
                ui.label(caption(
                    "The daemon reports no channel policy. It may predate channel policies.",
                ));
            });
            return;
        }
        ui.add_enabled_ui(admin, |ui| {
            group(ui, |ui| {
                self.touched |= switch_row(
                    ui,
                    "Authors can edit their messages",
                    "Earlier versions stay readable to members.",
                    &mut self.edits,
                )
                .changed();
                rule(ui);
                self.touched |= switch_row(
                    ui,
                    "Operators can retract ordinary members' messages",
                    "",
                    &mut self.operator_retraction,
                )
                .changed();
            });
        });
        ui.label(caption(if admin {
            "These rules apply to the whole channel."
        } else {
            "These rules apply to the whole channel. Only admins change them."
        }));
    }
}

/// The sub-channels, and a new one.
#[derive(Default)]
pub(super) struct SubchannelForm {
    name: String,
    description: String,
}

impl SubchannelForm {
    pub(super) fn request(&self, stream: &Stream) -> Option<Request> {
        (!self.name.trim().is_empty()).then(|| {
            Request::SubchannelCreate(op::SubchannelCreate {
                channel: stream.channel.clone(),
                parent: stream.sub.clone(),
                name: self.name.trim().to_owned(),
                description: self.description.trim().to_owned(),
                idem: None,
            })
        })
    }

    pub(super) fn rows(
        &mut self,
        ui: &mut Ui,
        channel: &str,
        view: &Group,
        manager: bool,
    ) -> Option<ChannelAction> {
        let mut action = None;
        group_card(ui, |ui| {
            if view.subchannels.is_empty() {
                ui.label(caption("This channel has no sub-channels yet."));
            }
            for (index, sub) in view.subchannels.iter().enumerate() {
                if index > 0 {
                    rule(ui);
                }
                let description = if sub.description.is_empty() {
                    "No description".to_owned()
                } else {
                    literal(&sub.description, false)
                };
                entry(
                    ui,
                    None,
                    &crate::panels::sub_title(sub),
                    &description,
                    None,
                    |ui| {
                        if manager {
                            let id = Id::unique(("subchannel-options", &sub.id));
                            Icon::More.menu(ui, id, "Sub-channel actions", true, |ui| {
                                let archive = if sub.archived {
                                    (Icon::RestoreArchive, "Reopen…")
                                } else {
                                    (Icon::Archive, "Archive…")
                                };
                                for (icon, label, edit) in [
                                    (Icon::Pencil, "Rename…", SubEdit::Name(sub.name.clone())),
                                    (
                                        Icon::Pencil,
                                        "Edit description…",
                                        SubEdit::Description(sub.description.clone()),
                                    ),
                                    (archive.0, archive.1, SubEdit::Archive(!sub.archived)),
                                ] {
                                    if icon.menu_item(ui, label).clicked() {
                                        action = Some(ChannelAction::Dialog(Content::edit_sub(
                                            channel.to_owned(),
                                            sub,
                                            edit,
                                        )));
                                        ui.close();
                                    }
                                }
                            });
                        }
                        if sub.archived {
                            widgets::tag(ui, "Archived", Health::Off);
                        }
                    },
                );
            }
        });
        if !manager {
            ui.label(caption(
                "Operators and admins create and edit sub-channels.",
            ));
            return action;
        }
        title(ui, "New sub-channel");
        group(ui, |ui| {
            field(ui, "Name", &mut self.name, "e.g. build");
            ui.label(caption(
                "Use lowercase letters, digits, hyphens and underscores.",
            ));
            rule(ui);
            lines(
                ui,
                "Description",
                "Optional.",
                &mut self.description,
                "Describe this conversation",
            );
        });
        action
    }
}

/// The forge links of the conversation.
pub(super) struct ForgeForm {
    basis: Option<Forge>,
    sub: bool,
    provider: Option<ForgeProvider>,
    base: String,
    repository: String,
    touched: bool,
}

impl ForgeForm {
    pub(super) fn new(forge: Option<&Forge>, sub: bool) -> Self {
        Self {
            basis: forge.cloned(),
            sub,
            provider: forge.map(|forge| forge.provider),
            base: forge.map_or_else(String::new, |forge| forge.base_url.clone()),
            repository: forge
                .and_then(|forge| forge.repository.clone())
                .unwrap_or_default(),
            touched: false,
        }
    }

    pub(super) fn follow(&mut self, forge: Option<&Forge>) {
        if forge != self.basis.as_ref() && !self.touched {
            *self = Self::new(forge, self.sub);
        }
    }

    pub(super) fn saved(&mut self) {
        self.touched = false;
    }

    fn default_base(&self) -> &'static str {
        match self.provider {
            Some(ForgeProvider::Github) => "https://github.com",
            Some(ForgeProvider::Gitlab) => "https://gitlab.com",
            None => "",
        }
    }

    fn forge(&self) -> Option<Forge> {
        let provider = self.provider?;
        let base = self.base.trim();
        let repository = self.repository.trim();
        Some(Forge {
            provider,
            base_url: if base.is_empty() {
                self.default_base().to_owned()
            } else {
                base.to_owned()
            },
            repository: (!repository.is_empty()).then(|| repository.to_owned()),
        })
    }

    fn problem(&self) -> Option<String> {
        let forge = self.forge()?;
        airc_proto::ForgeLink::from(forge)
            .validate()
            .err()
            .map(|error| error.to_string())
    }

    pub(super) fn request(&self, stream: &Stream) -> Option<Request> {
        let forge = self.forge();
        (self.problem().is_none() && forge != self.basis).then(|| {
            Request::ChannelForge(op::ChannelForge {
                channel: stream.channel.clone(),
                sub: stream.sub.clone(),
                forge,
                idem: None,
            })
        })
    }

    pub(super) fn rows(&mut self, ui: &mut Ui, admin: bool) {
        ui.add_enabled_ui(admin, |ui| {
            group(ui, |ui| {
                let clear = if self.sub { "Inherit" } else { "None" };
                row(ui, "Provider", "", |ui| {
                    let before = self.provider;
                    widgets::segments(
                        ui,
                        &mut self.provider,
                        &[
                            (None, clear, ""),
                            (Some(ForgeProvider::Github), "GitHub", ""),
                            (Some(ForgeProvider::Gitlab), "GitLab", ""),
                        ],
                    );
                    if self.provider != before {
                        self.base.clear();
                        self.touched = true;
                    }
                });
                if self.provider.is_some() {
                    rule(ui);
                    let base = self.default_base();
                    self.touched |= field(ui, "Forge URL", &mut self.base, base).changed();
                    rule(ui);
                    self.touched |=
                        field(ui, "Repository", &mut self.repository, "owner/project").changed();
                }
                if let Some(problem) = self.problem() {
                    ui.label(caption(problem));
                }
            });
        });
        ui.label(caption(match (self.sub, admin) {
            (true, _) => {
                "Links issues, change requests, and commits mentioned in this sub-channel. \
                 Inherit takes the nearest parent's setting."
            }
            (false, true) => {
                "Links issues, change requests, and commits mentioned in this channel and in \
                 sub-channels that inherit the setting."
            }
            (false, false) => {
                "Links issues, change requests, and commits mentioned in this channel. Only \
                 admins change it."
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(patterns: &[&str], subs: &[(&str, Option<&str>, &str)]) -> Group {
        Group {
            members: Vec::new(),
            renewable_helpers: Ok(BTreeSet::new()),
            cards: Vec::new(),
            statuses: Vec::new(),
            subchannels: subs
                .iter()
                .map(|&(id, path, name)| airc_api::api::Subchannel {
                    id: id.to_owned(),
                    parent: None,
                    name: name.to_owned(),
                    path: path.map(str::to_owned),
                    description: String::new(),
                    archived: false,
                    forge: None,
                })
                .collect(),
            subscriptions: airc_api::api::Subscriptions {
                patterns: patterns.iter().map(|&pattern| pattern.to_owned()).collect(),
            },
            pending: None,
            policy: None,
        }
    }

    #[test]
    fn following_reads_patterns_into_choices_and_writes_them_back() {
        let view = group(
            &["*", "msg:b", "docs", "proj.*", "gone.path"],
            &[
                ("msg:a", Some("proj.build"), "build"),
                ("msg:b", Some("ops"), "ops"),
                ("msg:c", Some("docs"), "docs"),
                ("msg:d", None, "unnamed"),
            ],
        );
        let mut form = Following::new("ch:1".into(), &view);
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
        // An untouched form sends nothing.
        assert!(form.request().is_none());

        form.all = false;
        form.subs[0].2 = true;
        form.subs[1].2 = false;
        form.touched = true;
        let Some(Request::SubchannelSubscribe(op::SubchannelSubscribe {
            channel, patterns, ..
        })) = form.request()
        else {
            panic!("the form sets subscriptions");
        };
        assert_eq!(channel, "ch:1");
        // A path chosen from the list is written as the token.
        assert_eq!(patterns, ["msg:a", "msg:c", "gone.path", "proj.*"]);
    }

    #[test]
    fn following_takes_a_new_report_only_without_an_edit_of_its_own() {
        let mut form = Following::new("ch:1".into(), &group(&[], &[("msg:a", None, "a")]));
        form.follow(&group(&["msg:a"], &[("msg:a", None, "a")]));
        assert!(form.subs[0].2);
        form.subs[0].2 = false;
        form.touched = true;
        form.follow(&group(&["*"], &[("msg:a", None, "a")]));
        assert!(!form.all && !form.subs[0].2);
    }
}
