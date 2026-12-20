use airc_api::api::{Member, Request, Role, op};
use egui::{Frame, Label, RichText, Sense, Stroke, Ui, vec2};

use crate::theme::{self, caption};

/// A new role for one member of a channel.
pub(crate) struct RoleForm {
    channel: String,
    role: Role,
    admin: bool,
    change: RoleChange,
}

struct RoleChange {
    identity: String,
    name: String,
    previous_role: Role,
    permanent: bool,
}

impl RoleForm {
    pub fn for_member(channel: String, actor: Role, member: Member, name: String) -> Self {
        Self {
            channel,
            role: member.role,
            admin: actor == Role::Admin,
            change: RoleChange {
                identity: member.identity,
                name,
                previous_role: member.role,
                permanent: member.permanent,
            },
        }
    }

    fn roles(&self) -> &'static [Role] {
        const ALL: &[Role] = &[Role::Reader, Role::Writer, Role::Operator, Role::Admin];
        let roles = if self.admin { ALL } else { &ALL[..2] };
        if !self.change.permanent {
            return roles;
        }
        let start = roles
            .iter()
            .position(|role| *role == self.change.previous_role);
        &roles[start.unwrap_or(roles.len())..]
    }

    fn lowering(&self) -> bool {
        let roles = self.roles();
        roles.iter().position(|role| *role == self.role)
            < roles
                .iter()
                .position(|role| *role == self.change.previous_role)
    }

    pub fn show(&mut self, ui: &mut Ui) -> (&'static str, Option<Request>) {
        let change = &self.change;
        change.show_member(ui);
        ui.add_space(8.0);
        ui.label(RichText::new("New role").small().strong());
        let options: Vec<_> = self
            .roles()
            .iter()
            .map(|&role| (role, theme::role(role), role_summary(role)))
            .collect();
        crate::widgets::segments_sized(ui, 36.0, &mut self.role, &options);
        ui.label(caption(role_summary(self.role)));
        let lowering = self.lowering();
        if lowering {
            ui.label(caption(
                "Helpers stay admitted. Helper roles above the new role are lowered.",
            ));
        }
        let previous = self.change.previous_role;
        (
            "Save role",
            (self.role != previous)
                .then(|| self.change_role(&self.change, lowering.then_some(previous))),
        )
    }

    fn change_role(&self, member: &RoleChange, previous: Option<Role>) -> Request {
        Request::ChannelChangeMemberRole(op::ChannelChangeMemberRole {
            channel: self.channel.clone(),
            identity: member.identity.clone(),
            role: self.role,
            previous,
            idem: None,
        })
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
        Request::LeaseRelease(op::LeaseRelease {
            channel: channel.to_owned(),
            contract: self.contract.clone(),
            request: self.request.clone(),
            idem: None,
        })
    }
}
