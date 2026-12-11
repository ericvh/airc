//! Manage the short-lived sub-identities issued by the current participant.

use std::collections::BTreeSet;

use airc_api::api::{Member, Request, Role};
use egui::Ui;

use crate::theme::{caption, literal, short, time};

pub(crate) struct Helpers {
    channel: String,
    role: Role,
    members: Vec<Member>,
    renewable: Result<BTreeSet<String>, String>,
    selected: Option<usize>,
    remove: bool,
    ttl: String,
    subscriptions: String,
    allow_writer: bool,
}

impl Helpers {
    pub(crate) fn new(
        channel: String,
        issuer: &Member,
        members: &[Member],
        renewable: Result<BTreeSet<String>, String>,
    ) -> Self {
        let allow_writer = issuer.role != Role::Reader;
        Self {
            channel,
            allow_writer,
            role: if allow_writer {
                Role::Writer
            } else {
                Role::Reader
            },
            members: members
                .iter()
                .filter(|member| member.issuer.as_deref() == Some(&issuer.identity))
                .cloned()
                .collect(),
            renewable,
            selected: None,
            remove: false,
            ttl: String::new(),
            subscriptions: String::new(),
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui) -> (&'static str, Option<Request>) {
        ui.label(caption(
            "Helpers may act in this group until their admission expires.",
        ));
        ui.selectable_value(&mut self.selected, None, "New helper");
        for (index, member) in self.members.iter().enumerate() {
            let role = if member.role == Role::Reader {
                "Reader"
            } else {
                "Writer"
            };
            let expiry = member.expires_ms.map_or_else(
                || "Expiry unreported".to_owned(),
                |at| time(at, "%Y-%m-%d %H:%M UTC"),
            );
            ui.horizontal(|ui| {
                if ui
                    .selectable_value(&mut self.selected, Some(index), short(&member.identity))
                    .clicked()
                {
                    self.remove = false;
                }
                ui.label(caption(format!("{role} · {expiry}")));
                if ui.small_button("Copy identity").clicked() {
                    ui.ctx().copy_text(member.identity.clone());
                }
            });
        }
        ui.separator();
        let helper = self.selected.and_then(|index| self.members.get(index));
        if let Some(member) = helper {
            let can_renew = self
                .renewable
                .as_ref()
                .is_ok_and(|held| held.contains(&member.identity));
            if can_renew {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.remove, false, "Renew");
                    ui.selectable_value(&mut self.remove, true, "Remove");
                });
            } else {
                match &self.renewable {
                    Ok(_) => ui.label(caption("Renew from a daemon that holds this helper.")),
                    Err(error) => ui.label(caption(format!(
                        "Could not check which helpers this daemon holds. {}",
                        literal(error, false)
                    ))),
                };
            }
            if !can_renew || self.remove {
                ui.label(caption(
                    "Remove this helper and end its access to new messages?",
                ));
                return (
                    "Remove helper",
                    Some(Request::ChannelRevoke {
                        channel: self.channel.clone(),
                        identity: member.identity.clone(),
                        idem: None,
                    }),
                );
            }
        }
        let operation = if helper.is_none() {
            "Create helper"
        } else {
            "Renew helper"
        };
        super::field(
            ui,
            "Lifetime in minutes",
            &mut self.ttl,
            "Channel limit",
            false,
        );
        let ttl_ms = if self.ttl.trim().is_empty() {
            None
        } else if let Some(ms) = self
            .ttl
            .trim()
            .parse::<u64>()
            .ok()
            .and_then(|minutes| minutes.checked_mul(60_000))
            .filter(|ms| *ms != 0)
        {
            Some(ms)
        } else {
            ui.label(caption(
                "Enter a positive number of minutes or leave it empty.",
            ));
            return (operation, None);
        };
        let request = if let Some(member) = helper {
            Request::SubRenew {
                channel: self.channel.clone(),
                identity: member.identity.clone(),
                ttl_ms,
                idem: None,
            }
        } else {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.role, Role::Reader, "Reader");
                if self.allow_writer {
                    ui.selectable_value(&mut self.role, Role::Writer, "Writer");
                }
            });
            super::multiline(
                ui,
                &mut self.subscriptions,
                "Sub-channel subscriptions (one per line)",
            );
            Request::SubCreate {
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
            }
        };
        (operation, Some(request))
    }
}
