//! Ignore rules and the owners available to ignore.

use std::collections::BTreeSet;

use airc_api::{
    api::{IgnoreScope, OwnerHistory},
    text::{parse_owner, short},
};
use egui::{Id, RichText, Ui};

use super::{
    IGNORES_REQUIRE_UPGRADE, IgnoreListError, Pane, SettingsWindow, Shown, WindowAction, rows,
};
use crate::daemon::Workspace;
use crate::icons::Icon;
use crate::theme::{ERROR, caption, literal};

impl SettingsWindow {
    pub(super) fn ignored_chat(
        &mut self,
        ui: &mut Ui,
        workspace: &Workspace,
        shown: &Shown<'_>,
        actions: &mut Vec<WindowAction>,
    ) {
        let ready = self.ignores_visible && shown.online;
        let list = shown.ignores.filter(|_| ready);
        let owners = shown.ignore_owners.filter(|_| ready);
        if matches!(list, Some(Err(IgnoreListError::RequiresUpgrade))) {
            if rows::group(ui, |ui| {
                rows::wide_row(ui, IGNORES_REQUIRE_UPGRADE, "", 120.0, |ui| {
                    ui.button("Show daemon").clicked()
                })
            }) {
                self.show_pane(Pane::Daemon);
            }
            return;
        }

        if let Some(error) = &self.error {
            ui.label(RichText::new(error).color(ERROR));
        }
        let enabled = shown.online && !shown.pending;
        rows::group(ui, |ui| {
            rows::title(ui, "Active ignores");
            match list {
                None if shown.online => {
                    ui.label(caption("Loading ignores…"));
                }
                None => {
                    ui.label(caption("Connect to the daemon to view your ignores."));
                }
                Some(Err(IgnoreListError::Request(error))) => {
                    ui.label(RichText::new(error).color(ERROR));
                    if ui
                        .add_enabled(enabled, egui::Button::new("Retry"))
                        .clicked()
                    {
                        actions.push(WindowAction::ReadIgnores);
                    }
                }
                Some(Err(IgnoreListError::RequiresUpgrade)) => {}
                Some(Ok(list)) if list.items.is_empty() => {
                    ui.label(caption("No active ignores"));
                }
                Some(Ok(list)) => {
                    let known = owners.and_then(|owners| owners.as_ref().ok());
                    for (index, scope) in list.items.iter().enumerate() {
                        if index > 0 {
                            rows::rule(ui);
                        }
                        if active_row(
                            ui,
                            scope,
                            workspace,
                            shown,
                            known.map_or(&[], Vec::as_slice),
                            enabled,
                        ) {
                            self.error = None;
                            actions.push(WindowAction::SetIgnore(scope.clone(), false));
                        }
                    }
                }
            }
        });
        let enabled = enabled && list.is_some_and(Result::is_ok);
        let ignored = list
            .and_then(|list| list.as_ref().ok())
            .into_iter()
            .flat_map(|list| &list.items)
            .filter_map(|scope| match scope {
                IgnoreScope::Owner { owner } => Some(owner.as_str()),
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        rows::group(ui, |ui| {
            rows::title(ui, "Known owners");
            match owners {
                None if shown.online => {
                    ui.label(caption("Loading owners…"));
                }
                None => {
                    ui.label(caption("Connect to the daemon to view known owners."));
                }
                Some(Err(error)) => {
                    ui.label(caption("Could not load known owners."))
                        .on_hover_text(error);
                    if ui
                        .add_enabled(enabled, egui::Button::new("Retry"))
                        .clicked()
                    {
                        actions.push(WindowAction::ReadIgnores);
                    }
                }
                Some(Ok(owners)) => {
                    if let Some(owner) = available_owners(ui, owners, &ignored, shown, enabled) {
                        self.error = None;
                        actions.push(WindowAction::SetIgnore(IgnoreScope::Owner { owner }, true));
                    }
                }
            }
            rows::rule(ui);
            egui::CollapsingHeader::new("Enter an owner token…").show(ui, |ui| {
                rows::field(ui, "Owner token", |ui, label| {
                    ui.add_enabled(
                        enabled,
                        egui::TextEdit::singleline(&mut self.ignore_owner)
                            .desired_width(f32::INFINITY),
                    )
                    .labelled_by(label);
                });
                let owner = self.ignore_owner.trim();
                if ui
                    .add_enabled(
                        enabled && parse_owner(owner).is_some(),
                        egui::Button::new("Ignore owner"),
                    )
                    .clicked()
                {
                    self.error = None;
                    actions.push(WindowAction::SetIgnore(
                        IgnoreScope::Owner {
                            owner: owner.to_owned(),
                        },
                        true,
                    ));
                }
            });
        });
    }
}

fn owner_name<'a>(owner: &'a OwnerHistory, shown: &'a Shown<'_>) -> Option<&'a str> {
    shown
        .known_names
        .get(owner.identity.as_ref()?)
        .map(String::as_str)
}

fn available_owners(
    ui: &mut Ui,
    owners: &[OwnerHistory],
    ignored: &BTreeSet<&str>,
    shown: &Shown<'_>,
    enabled: bool,
) -> Option<String> {
    let mut available = owners
        .iter()
        .filter(|owner| !owner.mine && !ignored.contains(owner.owner.as_str()))
        .map(|owner| (owner, owner_name(owner, shown)))
        .collect::<Vec<_>>();
    available
        .sort_by_key(|(owner, name)| (name.is_none(), name.unwrap_or(&owner.owner), &owner.owner));
    if available.is_empty() {
        ui.label(caption("No known owners to ignore"));
    }
    let mut action = None;
    for (index, (owner, name)) in available.into_iter().enumerate() {
        if index > 0 {
            rows::rule(ui);
        }
        let token = short(&owner.owner);
        let (name, detail) = name.map_or((token, ""), |name| (name, token));
        let id = Id::unique(("ignore-owner", &owner.owner));
        let label = format!("Ignore owner {name}");
        if action_row(ui, name, detail, enabled, id, Icon::EyeOff, &label) {
            action = Some(owner.owner.clone());
        }
    }
    action
}

fn active_row(
    ui: &mut Ui,
    scope: &IgnoreScope,
    workspace: &Workspace,
    shown: &Shown<'_>,
    owners: &[OwnerHistory],
    enabled: bool,
) -> bool {
    let channel_label = |token: &str| {
        workspace
            .channels
            .iter()
            .find(|channel| channel.channel == token)
            .and_then(|channel| channel.name.as_deref())
            .map_or_else(
                || literal(short(token), false),
                |name| format!("#{}", literal(name, false)),
            )
    };
    let (id, name, detail) = match scope {
        IgnoreScope::Message { channel, message } => (
            Id::unique(("remove-thread-ignore", channel, message)),
            format!("Thread {}", short(message)),
            channel_label(channel),
        ),
        IgnoreScope::Identity { identity, channel } => (
            Id::unique(("remove-participant-ignore", identity, channel)),
            format!("Participant {}", short(identity)),
            channel
                .as_deref()
                .map_or_else(|| "Across channels".into(), channel_label),
        ),
        IgnoreScope::Owner { owner } => (
            Id::unique(("remove-owner-ignore", owner)),
            owners
                .iter()
                .find(|known| &known.owner == owner)
                .and_then(|known| owner_name(known, shown))
                .map_or_else(|| format!("Owner {}", short(owner)), str::to_owned),
            "Across channels".into(),
        ),
    };
    let label = format!("Remove ignore for {name}");
    action_row(ui, &name, &detail, enabled, id, Icon::Eye, &label)
}

fn action_row(
    ui: &mut Ui,
    name: &str,
    detail: &str,
    enabled: bool,
    id: Id,
    icon: Icon,
    label: &str,
) -> bool {
    rows::entry(ui, None, name, detail, None, |ui| {
        let hovered = ui.rect_contains_pointer(ui.max_rect());
        ui.add_enabled_ui(enabled, |ui| {
            icon.button(ui, id, label, hovered, false).clicked()
        })
        .inner
    })
    .1
}
