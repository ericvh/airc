use airc_daemon::{
    api::{History, Member, Request, Role},
    text,
};
use egui::Ui;

use crate::theme::{self, caption};

use super::field;

pub(crate) struct GrantForm {
    channel: String,
    contact: String,
    role: Role,
    history: History,
    admin: bool,
    change: Option<RoleChange>,
}

struct RoleChange {
    identity: String,
    name: String,
    previous_role: Role,
    permanent: bool,
}

impl GrantForm {
    pub fn new(channel: String, actor: Role) -> Self {
        Self {
            channel,
            contact: String::new(),
            role: Role::Writer,
            history: History::New,
            admin: actor == Role::Admin,
            change: None,
        }
    }

    pub fn for_member(channel: String, actor: Role, member: Member, name: String) -> Self {
        Self {
            role: member.role,
            change: Some(RoleChange {
                identity: member.identity,
                name,
                previous_role: member.role,
                permanent: member.permanent,
            }),
            ..Self::new(channel, actor)
        }
    }

    pub fn title(&self) -> &'static str {
        if self.change.is_some() {
            "Change role"
        } else {
            "Grant access"
        }
    }

    fn roles(&self) -> &'static [Role] {
        const ALL: &[Role] = &[Role::Reader, Role::Writer, Role::Operator, Role::Admin];
        let roles = if self.admin { ALL } else { &ALL[..2] };
        let Some(change) = self.change.as_ref().filter(|change| change.permanent) else {
            return roles;
        };
        let start = roles.iter().position(|role| *role == change.previous_role);
        &roles[start.unwrap_or(roles.len())..]
    }

    fn lowering(&self) -> bool {
        self.change.as_ref().is_some_and(|change| {
            let roles = self.roles();
            roles.iter().position(|role| *role == self.role)
                < roles.iter().position(|role| *role == change.previous_role)
        })
    }

    pub fn show(&mut self, ui: &mut Ui, focus: bool) -> (&'static str, Option<Request>) {
        let valid_contact = if let Some(change) = &self.change {
            ui.label(&change.name);
            ui.label(caption(format!(
                "Current role · {}",
                theme::role(change.previous_role)
            )));
            true
        } else {
            field(ui, "Contact token", &mut self.contact, "contact:…", focus);
            let token = self.contact.trim();
            let valid = text::parse_contact(token).is_some();
            if !valid && !token.is_empty() {
                ui.label(caption("Paste a valid contact token."));
            }
            valid
        };
        ui.label("Role");
        let roles = self.roles();
        egui::ComboBox::from_id_salt("grant-role")
            .selected_text(theme::role(self.role))
            .show_ui(ui, |ui| {
                for role in roles {
                    ui.selectable_value(&mut self.role, *role, theme::role(*role));
                }
            });
        let lowering = self.lowering();
        if self.admin && self.change.is_none() {
            ui.label("History access");
            logicraft_ui::segments(
                ui,
                &mut self.history,
                &[
                    (History::New, "From admission", ""),
                    (History::Full, "Full history", ""),
                ],
            );
        }
        if let Some(change) = &self.change {
            if lowering {
                ui.label(caption(
                    "Helpers stay admitted. Any helper above the new role moves to that role.",
                ));
            }
            return (
                "Save role",
                (self.role != change.previous_role)
                    .then(|| self.change_role(change, lowering.then_some(change.previous_role))),
            );
        }
        (
            "Grant access",
            valid_contact.then(|| Request::ChannelGrant {
                channel: self.channel.clone(),
                contact: self.contact.trim().to_owned(),
                role: self.role,
                history: self.history,
                idem: None,
            }),
        )
    }

    fn change_role(&self, member: &RoleChange, previous: Option<Role>) -> Request {
        Request::ChannelChangeMemberRole {
            channel: self.channel.clone(),
            identity: member.identity.clone(),
            role: self.role,
            previous,
            idem: None,
        }
    }
}

#[derive(Clone)]
pub(crate) struct LeaseRelease {
    pub contract: String,
    pub contract_name: String,
    pub request: String,
    pub resource: String,
    pub holder: String,
    pub fence: u64,
}

impl LeaseRelease {
    pub fn show(&self, ui: &mut Ui, channel: &str) -> Request {
        ui.label(format!(
            "Release {}’s lease for {}?",
            self.holder, self.resource
        ));
        ui.label(caption(format!(
            "{} · Fence {}",
            self.contract_name, self.fence
        )));
        ui.label(caption(
            "The arbiter ends the lease after it receives the release.",
        ));
        Request::LeaseRelease {
            channel: channel.to_owned(),
            contract: self.contract.clone(),
            request: self.request.clone(),
            idem: None,
        }
    }
}
