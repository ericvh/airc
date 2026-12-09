use airc_api::{
    api::{History, Member, Request, Role},
    text,
};
use egui::{Frame, Label, RichText, Sense, Stroke, Ui, vec2};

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
        if self.is_role_change() {
            "Change role"
        } else {
            "Grant access"
        }
    }

    pub fn is_role_change(&self) -> bool {
        self.change.is_some()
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
        if let Some(change) = &self.change {
            change.show_member(ui);
            ui.add_space(8.0);
            ui.label(RichText::new("New role").small().strong());
            let options: Vec<_> = self
                .roles()
                .iter()
                .map(|&role| (role, theme::role(role), role_summary(role)))
                .collect();
            logicraft_ui::segments_sized(ui, 36.0, &mut self.role, &options);
            ui.label(caption(role_summary(self.role)));

            let lowering = self.lowering();
            if lowering {
                ui.label(caption(
                    "Helpers stay admitted. Helper roles above the new role are lowered.",
                ));
            }

            return (
                "Save role",
                (self.role != change.previous_role)
                    .then(|| self.change_role(change, lowering.then_some(change.previous_role))),
            );
        }

        field(ui, "Contact token", &mut self.contact, "contact:…", focus);
        let token = self.contact.trim();
        let contact = text::parse_contact(token);
        let valid_contact = contact.is_some();
        if !valid_contact && !token.is_empty() {
            ui.label(caption("Paste a valid contact token."));
        }
        if let Some(contact) = &contact {
            let identity = text::identity(&contact.identity);
            let people = crate::people::People::get(ui.ctx());
            let name = crate::people::token_name(
                people.names.get(&identity).map(String::as_str),
                contact.name.as_ref().map(|name| name.name.as_str()),
            );
            ui.label(caption(match name {
                Some(name) => format!("Contact of {name} · {}", theme::short(&identity)),
                None => format!("Contact of {}", theme::short(&identity)),
            }));
        }
        ui.label("Role");
        let roles = self.roles();
        egui::ComboBox::from_id_salt("grant-role")
            .selected_text(theme::role(self.role))
            .show_ui(ui, |ui| {
                for role in roles {
                    ui.selectable_value(&mut self.role, *role, theme::role(*role));
                }
            });
        if self.admin {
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

impl RoleChange {
    fn show_member(&self, ui: &mut Ui) {
        Frame::new()
            .fill(theme::TOOLBAR)
            .stroke(Stroke::new(1.0, theme::BORDER))
            .corner_radius(9)
            .inner_margin(10)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_width(ui.available_width());
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let (rect, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                    crate::people::avatar(ui, rect, &self.identity, Some(&self.name));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.add(Label::new(RichText::new(&self.name).strong()).truncate());
                        ui.label(caption(format!(
                            "Current role · {}",
                            theme::role(self.previous_role)
                        )));
                    });
                });
            });
    }
}

fn role_summary(role: Role) -> &'static str {
    match role {
        Role::Reader => "Read messages.",
        Role::Writer => "Read and send messages.",
        Role::Operator => "Manage ordinary members and sub-channels.",
        Role::Admin => "Manage member roles, history access, and mailboxes.",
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
