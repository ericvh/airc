//! The signed archive and deletion workflow in Channel settings.

use std::path::PathBuf;
use std::sync::Arc;

use airc_api::api::{self, ChannelLifecycleState, LifecycleDisposition, LifecyclePurge, Request};
use airc_api::{attachment, client, connection::Connection, text};
use airc_proto::lifecycle::LifecycleAction;
use airc_proto::limits::MAX_LIFECYCLE_PROOF_BYTES;
use egui::Ui;

use super::ChannelAction;
use crate::theme::{caption, literal, primary};

#[derive(Clone)]
pub(crate) enum Draft {
    Archive(Arc<api::ChannelArchivePreview>),
    Delete(Arc<api::LifecycleStatement>),
}

impl Draft {
    fn save(&self, path: &std::path::Path) -> Result<(), String> {
        let bytes = match self {
            Self::Archive(preview) => serde_json::to_vec_pretty(preview.as_ref()),
            Self::Delete(statement) => serde_json::to_vec_pretty(statement.as_ref()),
        }
        .map_err(|error| error.to_string())?;
        airc_state::files::write_new(path, &bytes)
            .map_err(|error| format!("Could not save the draft: {error}"))
    }
}

#[derive(Clone)]
pub(crate) struct Proof {
    bytes: Arc<[u8]>,
    channel: airc_proto::ChannelId,
    deleting: bool,
    name: String,
}

pub(crate) struct Target {
    pub(crate) serial: u64,
    pub(crate) channel: String,
    pub(crate) identity: String,
}

pub(crate) enum Job {
    Status,
    Preview { accept_partial: bool },
    PrepareDeletion,
    LoadProof(PathBuf),
    SaveDraft(Draft, PathBuf),
    Apply { proof: Proof, confirmation: String },
}

pub(crate) enum Reply {
    Status(api::ChannelLifecycle),
    Draft(Draft),
    Proof(Proof),
    Saved,
    Applied(api::LifecycleSubmission),
}

pub(crate) enum Pick {
    LoadProof,
    SaveDraft(Draft),
}

impl Pick {
    pub(crate) fn job(self, path: PathBuf) -> Job {
        match self {
            Self::LoadProof => Job::LoadProof(path),
            Self::SaveDraft(draft) => Job::SaveDraft(draft, path),
        }
    }
}

impl Job {
    pub(crate) fn run(self, target: &Target, connection: &mut Connection) -> Result<Reply, String> {
        let channel = target.channel.as_str();
        let mut call = |request| {
            connection.call(|client| {
                crate::daemon::check_primary_identity(client, &target.identity)?;
                client.call(&request)
            })
        };
        let channel_token =
            || text::parse_channel(channel).ok_or_else(|| "Invalid group token.".to_owned());
        let result = match self {
            Self::Status => call(Request::ChannelLifecycleStatus(
                api::op::ChannelLifecycleStatus {
                    channel: channel.to_owned(),
                },
            ))
            .and_then(decode)
            .map(Reply::Status),
            Self::Preview { accept_partial } => call(Request::ChannelArchivePreview(
                api::op::ChannelArchivePreview {
                    channel: channel.to_owned(),
                    accept_partial,
                    wait_ms: if accept_partial { 0 } else { 1_000 },
                },
            ))
            .and_then(decode)
            .map(|preview| Reply::Draft(Draft::Archive(Arc::new(preview)))),
            Self::PrepareDeletion => call(Request::ChannelDeletePrepare(
                api::op::ChannelDeletePrepare {
                    channel: channel.to_owned(),
                },
            ))
            .and_then(decode)
            .map(|statement| Reply::Draft(Draft::Delete(Arc::new(statement)))),
            Self::SaveDraft(draft, path) => return draft.save(&path).map(|()| Reply::Saved),
            Self::LoadProof(path) => {
                let id = channel_token()?;
                if !path
                    .metadata()
                    .map_err(|error| error.to_string())?
                    .is_file()
                {
                    return Err("Choose a regular proof file.".into());
                }
                let bytes = attachment::read_bounded(&path, MAX_LIFECYCLE_PROOF_BYTES)
                    .map_err(|error| format!("Could not read the proof: {error}"))?;
                let action = client::lifecycle_proof_action(&id, &bytes)
                    .map_err(|error| error.to_string())?;
                return Ok(Reply::Proof(Proof {
                    bytes: bytes.into(),
                    channel: id,
                    deleting: action == LifecycleAction::Delete,
                    name: path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                }));
            }
            Self::Apply {
                proof,
                confirmation,
            } => {
                if channel != confirmation || channel_token()? != proof.channel {
                    return Err("The confirmation must match the proof's exact group token.".into());
                }
                connection
                    .call(|client| {
                        crate::daemon::check_primary_identity(client, &target.identity)?;
                        client.submit_lifecycle_proof(proof.channel, &proof.bytes)
                    })
                    .and_then(decode)
                    .map(Reply::Applied)
            }
        };
        let reply = result.map_err(|error| error.to_string())?;
        let names_group = match &reply {
            Reply::Status(status) => status.channel == channel,
            Reply::Draft(Draft::Archive(preview)) => {
                preview.channel == channel
                    && preview
                        .proposal
                        .as_ref()
                        .is_none_or(|draft| draft.channel == channel)
            }
            Reply::Draft(Draft::Delete(draft)) => draft.channel == channel,
            Reply::Applied(_) | Reply::Proof(_) | Reply::Saved => true,
        };
        if !names_group {
            return Err("The daemon returned lifecycle information for another group.".into());
        }
        Ok(reply)
    }
}

fn decode<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> Result<T, client::Error> {
    serde_json::from_value(value).map_err(|_| client::Error::Protocol)
}

#[derive(Default)]
pub(super) struct Panel {
    pub(super) pending: Option<u64>,
    pub(super) status: Option<api::ChannelLifecycle>,
    draft: Option<Draft>,
    proof: Option<Proof>,
    confirmation: String,
}

impl Panel {
    pub(super) fn clear_proof(&mut self) {
        self.proof = None;
        self.confirmation.clear();
    }

    pub(super) fn complete(&mut self, reply: Reply) -> Option<&'static str> {
        match reply {
            Reply::Status(status) => self.status = Some(status),
            Reply::Draft(draft) => self.draft = Some(draft),
            Reply::Proof(proof) => {
                self.confirmation.clear();
                self.proof = Some(proof);
            }
            Reply::Saved => return Some("Draft saved. Take it to the signing authorities."),
            Reply::Applied(applied) => {
                self.clear_proof();
                self.status = applied.status;
                return Some(match applied.disposition {
                    Some(LifecycleDisposition::Selected) => "The daemon selected this proof.",
                    Some(LifecycleDisposition::AwaitingHistory) => "The proof is awaiting history.",
                    Some(LifecycleDisposition::Superseded) => {
                        "A different decision takes precedence."
                    }
                    None => "The daemon returned no decision.",
                });
            }
        }
        None
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        channel: &str,
        title: &str,
        can_manage: bool,
        archived: bool,
        actions: &mut Vec<ChannelAction>,
    ) {
        let ask = |job| ChannelAction::Lifecycle(job);
        let state = self.status.as_ref().map(|status| status.state);
        let archived = archived || state == Some(ChannelLifecycleState::Archived);
        let deleted = state == Some(ChannelLifecycleState::Deleted);
        ui.horizontal_wrapped(|ui| {
            ui.label(caption(title));
            ui.monospace(channel);
            if ui.button("Copy group token").clicked() {
                ui.ctx().copy_text(channel.to_owned());
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(caption(match state {
                Some(ChannelLifecycleState::Deleted) => "Deleted",
                Some(ChannelLifecycleState::Archived) => "Archived",
                Some(ChannelLifecycleState::Open) | None if archived => "Archived",
                Some(ChannelLifecycleState::Open) | None => "Open",
            }));
            if let Some(status) = &self.status {
                match status.purge {
                    LifecyclePurge::Pending => {
                        ui.label(caption("Local purge pending"));
                    }
                    LifecyclePurge::Complete => {
                        ui.label(caption("Local purge complete"));
                    }
                    LifecyclePurge::None => {}
                };
                if status.awaiting_history.is_some() {
                    ui.label(caption("An archive proof is awaiting history."));
                }
            }
            if ui.button("Refresh status").clicked() {
                actions.push(ask(Job::Status));
            }
        });
        if let Some(status) = &self.status
            && status.proof.is_some()
        {
            if status.proof_peers.is_empty() {
                ui.label(caption("No recent proof receipts at last refresh."));
            } else {
                ui.collapsing(format!("Reports at last refresh ({})", status.proof_peers.len()), |ui| {
                    ui.label(caption("These peers reported holding the proof in the preceding minute. Application and erasure are unverified."));
                    for peer in &status.proof_peers {
                        ui.monospace(literal(peer, false));
                    }
                });
            }
            let (action, claims, detail) = if deleted {
                (
                    "deletion",
                    &status.deletion_claim_peers,
                    "These peers claimed to have applied this deletion in the preceding minute. Signed claims cannot establish erasure.",
                )
            } else {
                (
                    "archive",
                    &status.archive_claim_peers,
                    "These peers claimed to have applied this archive boundary in the preceding minute.",
                )
            };
            if claims.is_empty() {
                ui.label(caption(format!(
                    "No recent signed {action} claims at last refresh."
                )));
            } else {
                ui.collapsing(
                    format!("Signed {action} claims at last refresh ({})", claims.len()),
                    |ui| {
                        ui.label(caption(detail));
                        for peer in claims {
                            ui.monospace(literal(peer, false));
                        }
                    },
                );
            }
        }
        if !can_manage || deleted {
            return;
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!archived, egui::Button::new("Preview archive"))
                .clicked()
            {
                actions.push(ask(Job::Preview {
                    accept_partial: false,
                }));
            }
            if ui.button("Prepare deletion").clicked() {
                actions.push(ask(Job::PrepareDeletion));
            }
            if ui.button("Open signed proof…").clicked() {
                actions.push(ChannelAction::PickLifecycle(Pick::LoadProof));
            }
        });
        if let Some(draft) = &self.draft {
            let ready = match draft {
                Draft::Archive(preview) => {
                    show_preview(ui, preview);
                    if preview.partial
                        && preview.proposal.is_none()
                        && ui.button("Accept partial boundary").clicked()
                    {
                        actions.push(ask(Job::Preview {
                            accept_partial: true,
                        }));
                    }
                    preview.proposal.is_some()
                }
                Draft::Delete(_) => {
                    ui.label(caption(
                        "Deletion requires the creating owner and every permanent observer.",
                    ));
                    true
                }
            };
            if ui
                .add_enabled(ready, egui::Button::new("Save draft…"))
                .clicked()
            {
                actions.push(ChannelAction::PickLifecycle(Pick::SaveDraft(draft.clone())));
            }
        }
        if let Some(proof) = &self.proof {
            ui.separator();
            ui.label(literal(&proof.name, false));
            let (effect, button) = if proof.deleting {
                (
                    "Replicas that receive this deletion proof will retire the group and purge their managed history.",
                    "Apply deletion",
                )
            } else {
                (
                    "Replicas that receive this archive proof will make the group read-only at its signed history boundary.",
                    "Apply archive",
                )
            };
            ui.label(effect);
            ui.label(caption("Enter the exact group token to apply the proof."));
            ui.add(
                egui::TextEdit::singleline(&mut self.confirmation)
                    .id(egui::Id::unique("lifecycle-confirm")),
            );
            if ui
                .add_enabled(self.confirmation == channel, primary(button))
                .clicked()
            {
                actions.push(ask(Job::Apply {
                    proof: proof.clone(),
                    confirmation: self.confirmation.clone(),
                }));
            }
        }
    }
}

fn show_preview(ui: &mut Ui, preview: &api::ChannelArchivePreview) {
    let cut = if preview.partial {
        "Partial archive"
    } else {
        "Archive preview"
    };
    ui.label(caption(format!(
        "{cut} · {} author logs · {} gaps · {} missing dependencies · {} held entries outside the boundary",
        preview.heads.len(), preview.gaps.len(), preview.missing_dependencies.len(), preview.excluded_entries,
    )));
    ui.collapsing("History boundary", |ui| {
        let rows = preview.heads.len()
            + preview.gaps.len()
            + preview.excluded.len()
            + preview.missing_dependencies.len();
        let row_height = ui.text_style_height(&egui::TextStyle::Monospace);
        egui::ScrollArea::vertical().max_height(170.0).show_rows(
            ui,
            row_height,
            rows,
            |ui, rows| {
                for row in rows {
                    let line = if let Some(head) = preview.heads.get(row) {
                        format!(
                            "{}  #{}  {}",
                            text::short(&head.author),
                            head.position,
                            head.message
                        )
                    } else {
                        let row = row - preview.heads.len();
                        if let Some(gap) = preview.gaps.get(row) {
                            format!(
                                "Gap in {}  #{}–{}",
                                text::short(&gap.author),
                                gap.first,
                                gap.last
                            )
                        } else {
                            let row = row - preview.gaps.len();
                            if let Some(range) = preview.excluded.get(row) {
                                format!(
                                    "Outside the boundary in {}  #{}–{}",
                                    text::short(&range.author),
                                    range.first,
                                    range.last
                                )
                            } else {
                                format!(
                                    "Missing dependency {}",
                                    preview.missing_dependencies[row - preview.excluded.len()]
                                )
                            }
                        }
                    };
                    ui.add(
                        egui::Label::new(egui::RichText::new(literal(&line, false)).monospace())
                            .truncate(),
                    )
                    .on_hover_text(literal(&line, false));
                }
            },
        );
    });
}
