//! Review an owner-counted vote and send a ballot.

use airc_api::api::{Quorum, Request, op};
use egui::Ui;

use crate::theme::{caption, literal, short};

#[derive(Clone)]
pub(crate) struct Vote {
    contract: String,
    deadline_ms: Option<u64>,
    review_epoch: Option<String>,
    owner: Option<String>,
    recorded: Option<bool>,
    closed: bool,
}

impl Vote {
    pub(crate) fn new(quorum: &Quorum, signer: Option<&str>) -> Self {
        let owner = signer
            .and_then(|signer| quorum.electorates.get(&quorum.epoch)?.get(signer))
            .cloned();
        Self {
            contract: quorum.id.clone(),
            deadline_ms: quorum.vote_deadline_ms,
            review_epoch: quorum.vote_review_epoch.clone(),
            recorded: owner
                .as_ref()
                .and_then(|owner| quorum.ballots.get(owner))
                .copied(),
            owner,
            closed: quorum.outcome.is_some() || !quorum.conflicting.is_empty(),
        }
    }
}

pub(crate) struct VoteForm {
    channel: String,
    vote: Vote,
    details: String,
    choice: Option<bool>,
}

impl VoteForm {
    pub(crate) fn new(channel: String, vote: Vote, details: String) -> Self {
        Self {
            channel,
            vote,
            details,
            choice: None,
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui) -> (&'static str, Option<Request>) {
        ui.label(literal(&self.details, true));
        if let Some(deadline) = self.vote.deadline_ms {
            ui.label(caption(format!(
                "Deadline · {}",
                crate::time::utc_minute(deadline)
            )));
        } else {
            ui.label(caption("Deadline unreported by this daemon"));
        }
        let Some(owner) = &self.vote.owner else {
            ui.label(caption(
                "This identity is not a signing identity in the current electorate.",
            ));
            return ("Cast ballot", None);
        };
        ui.label(caption(format!("Ballot for owner {}", short(owner))))
            .on_hover_text(owner);
        if let Some(recorded) = self.vote.recorded {
            ui.label(if recorded {
                "Recorded ballot · Approve"
            } else {
                "Recorded ballot · Reject"
            });
            return ("Cast ballot", None);
        }
        if self.vote.closed
            || self
                .vote
                .deadline_ms
                .is_some_and(|deadline| airc_api::text::now_ms() >= deadline)
        {
            ui.label(caption("Voting has closed."));
            return ("Cast ballot", None);
        }
        let Some(epoch) = &self.vote.review_epoch else {
            ui.label(caption(
                "Update the attached daemon to cast a ballot from this review.",
            ));
            return ("Cast ballot", None);
        };
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.choice, Some(true), "Approve");
            ui.selectable_value(&mut self.choice, Some(false), "Reject");
        });
        (
            "Cast ballot",
            self.choice.map(|approve| {
                Request::VoteCastInEpoch(op::VoteCastInEpoch {
                    channel: self.channel.clone(),
                    contract: self.vote.contract.clone(),
                    approve,
                    epoch: epoch.clone(),
                    idem: None,
                })
            }),
        )
    }
}
