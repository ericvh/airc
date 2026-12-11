//! The editable channel policy and scoped forge configuration.

use airc_api::api::{ChannelPolicy, Forge, ForgeProvider, Request};
use egui::Ui;

use crate::daemon::Stream;
use crate::theme::{caption, literal};

pub(crate) struct ChannelSettings {
    stream: Stream,
    name: String,
    policy: Option<ChannelPolicy>,
    edits: bool,
    operator_retraction: bool,
    initial_forge: Option<Forge>,
    provider: Option<ForgeProvider>,
    base: String,
    repository: String,
    show_forge: bool,
}

impl ChannelSettings {
    pub(crate) fn new(
        stream: Stream,
        name: String,
        policy: Option<ChannelPolicy>,
        forge: Option<Forge>,
    ) -> Self {
        Self {
            show_forge: stream.sub.is_some() || policy.is_none(),
            stream,
            name,
            edits: policy.as_ref().is_some_and(|policy| policy.edits),
            operator_retraction: policy
                .as_ref()
                .is_some_and(|policy| policy.operator_retraction),
            policy,
            provider: forge.as_ref().map(|forge| forge.provider),
            base: forge
                .as_ref()
                .map_or_else(String::new, |forge| forge.base_url.clone()),
            repository: forge
                .as_ref()
                .and_then(|forge| forge.repository.clone())
                .unwrap_or_default(),
            initial_forge: forge,
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui) -> (&'static str, Option<Request>) {
        ui.label(literal(&self.name, false));
        if self.policy.is_some() {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.show_forge, false, "Policy");
                ui.selectable_value(&mut self.show_forge, true, "Forge");
            });
        }
        if self.show_forge {
            self.forge(ui)
        } else {
            self.policy(ui)
        }
    }

    fn policy(&mut self, ui: &mut Ui) -> (&'static str, Option<Request>) {
        ui.label(caption("These rules apply to the whole channel."));
        ui.checkbox(&mut self.edits, "Authors can edit their messages");
        ui.checkbox(
            &mut self.operator_retraction,
            "Operators can retract ordinary members’ messages",
        );
        let request = self.policy.as_ref().and_then(|policy| {
            let edits = (policy.edits != self.edits).then_some(self.edits);
            let operator_retraction = (policy.operator_retraction != self.operator_retraction)
                .then_some(self.operator_retraction);
            (edits.is_some() || operator_retraction.is_some()).then(|| Request::ChannelPolicySet {
                channel: self.stream.channel.clone(),
                edits,
                operator_retraction,
                idem: None,
            })
        });
        ("Save policy", request)
    }

    fn forge(&mut self, ui: &mut Ui) -> (&'static str, Option<Request>) {
        ui.label(caption(if self.stream.sub.is_some() {
            "Forge links for this sub-channel. Inherit uses the nearest parent setting."
        } else {
            "Forge links for this channel and sub-channels that inherit them."
        }));
        let clear = if self.stream.sub.is_some() {
            "Inherit"
        } else {
            "None"
        };
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.provider, None, clear);
            for (provider, name) in [
                (ForgeProvider::Github, "GitHub"),
                (ForgeProvider::Gitlab, "GitLab"),
            ] {
                if ui
                    .selectable_value(&mut self.provider, Some(provider), name)
                    .changed()
                {
                    self.base.clear();
                }
            }
        });
        let forge = self.provider.map(|provider| {
            let default = match provider {
                ForgeProvider::Github => "https://github.com",
                ForgeProvider::Gitlab => "https://gitlab.com",
            };
            super::field(ui, "Forge URL", &mut self.base, default, false);
            super::field(
                ui,
                "Repository",
                &mut self.repository,
                "owner/project",
                false,
            );
            let base_url = if self.base.trim().is_empty() {
                default
            } else {
                self.base.trim()
            }
            .to_owned();
            let repository = self.repository.trim();
            Forge {
                provider,
                base_url,
                repository: (!repository.is_empty()).then(|| repository.to_owned()),
            }
        });
        if let Some(forge) = &forge
            && let Err(error) = airc_proto::ForgeLink::from(forge.clone()).validate()
        {
            ui.label(caption(error.to_string()));
            return ("Save forge", None);
        }
        (
            "Save forge",
            (forge != self.initial_forge).then(|| Request::ChannelForge {
                channel: self.stream.channel.clone(),
                sub: self.stream.sub.clone(),
                forge,
                idem: None,
            }),
        )
    }
}
