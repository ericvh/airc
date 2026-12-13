//! Local API for owner-counted and quorum decisions.

use airc_proto::{
    Consistency, Decision, Electorate, MsgId, QuorumDeclaration, QuorumKind, QuorumProposal,
    QuorumRequest,
};
use serde_json::{Value, json};

use super::{Shared, api, channel, identity_arg, kind_out, message};
use crate::text;

fn declaration(
    name: String,
    options: api::QuorumOptions,
    kind: QuorumKind,
) -> Result<QuorumDeclaration, api::Error> {
    if !options.owners.is_empty() && options.role.is_some() {
        return Err(api::Error::argument("electorate"));
    }
    let electorate = if options.owners.is_empty() {
        Electorate::Role(options.role.unwrap_or(api::Role::Writer).into())
    } else {
        let mut owners: Vec<_> = options
            .owners
            .iter()
            .map(|owner| identity_arg(owner, "owner identity"))
            .collect::<Result<_, _>>()?;
        owners.sort_unstable();
        Electorate::Owners(owners)
    };
    Ok(QuorumDeclaration {
        name,
        electorate,
        threshold: options.threshold.into(),
        consistency: if options.optimistic {
            Consistency::Optimistic
        } else {
            Consistency::Strict
        },
        kind,
    })
}

fn candidate(
    id: &MsgId,
    proposal: &QuorumProposal,
    proof: &[airc_proto::Signed<airc_proto::QuorumStatement>],
) -> api::QuorumCandidate {
    let decision = &proposal.decision;
    let (action, approved, subject) = match decision {
        Decision::Outcome(vote) => ("outcome", Some(*vote), None),
        Decision::Grant { request, .. } => ("grant", None, Some(request)),
        Decision::Extend { grant, .. } => ("extend", None, Some(grant)),
        Decision::End { grant, .. } => ("end", None, Some(grant)),
        Decision::Reconfigure { .. } => ("reconfigure", None, None),
    };
    let (token, holder) = match decision {
        Decision::Grant { token, holder, .. } => {
            (Some(token.clone()), Some(text::identity(holder)))
        }
        _ => (None, None),
    };
    api::QuorumCandidate {
        id: text::message(id),
        proposal: text::quorum_proposal(proposal),
        action: action.into(),
        approved,
        subject: subject.map(text::message),
        token,
        holder,
        evidence: proof.iter().map(text::quorum_statement).collect(),
    }
}

fn is_vote(state: &airc_node::QuorumState) -> bool {
    matches!(state.declaration.kind, QuorumKind::Vote { .. })
}

fn quorum_out(state: airc_node::QuorumState) -> api::Quorum {
    let kind = if is_vote(&state) {
        api::QuorumKind::Vote
    } else {
        api::QuorumKind::Leases
    };
    let cert =
        |item: &airc_node::CertifiedDecision| candidate(&item.id, &item.proposal, &item.statements);
    api::Quorum {
        id: text::message(&state.id),
        author: text::identity(&state.author),
        author_owner: text::identity(&state.author_owner),
        author_kind: kind_out(state.author_kind),
        name: state.declaration.name,
        kind,
        vote_deadline_ms: match state.declaration.kind {
            QuorumKind::Vote { deadline_ms } => Some(deadline_ms),
            QuorumKind::Leases { .. } => None,
        },
        vote_review_epoch: (kind == api::QuorumKind::Vote)
            .then(|| text::message(&state.position.epoch)),
        epoch: text::message(&state.position.epoch),
        parent: text::message(&state.position.parent),
        owners: state.owners.iter().map(text::identity).collect(),
        threshold: state.declaration.threshold.into(),
        electorates: state
            .electorates
            .iter()
            .map(|(epoch, voters)| {
                (
                    text::message(epoch),
                    voters
                        .iter()
                        .map(|(signer, owner)| (text::identity(signer), text::identity(owner)))
                        .collect(),
                )
            })
            .collect(),
        required: state.required,
        ballots: state
            .ballots
            .iter()
            .map(|(owner, vote)| (text::identity(owner), *vote))
            .collect(),
        outcome: state.outcome,
        leases: state
            .leases
            .into_values()
            .map(|lease| api::QuorumLease {
                grant: text::message(&lease.grant),
                request: text::message(&lease.request),
                token: lease.token,
                holder: text::identity(&lease.holder),
                fence: lease.fence,
                deadline_ms: lease.deadline_ms,
            })
            .collect(),
        pending: state
            .pending
            .iter()
            .map(|(id, proposal)| candidate(id, proposal, &[]))
            .collect(),
        tentative: state.tentative.as_ref().map(text::message),
        decisions: state.final_decisions.iter().map(cert).collect(),
        conflicting: state.conflicting.iter().map(cert).collect(),
        equivocations: state
            .equivocations
            .iter()
            .map(|proof| api::QuorumProof {
                owner: text::identity(&proof.owner),
                first: text::quorum_statement(&proof.first),
                second: text::quorum_statement(&proof.second),
            })
            .collect(),
        reconfiguring: state.reconfiguring,
    }
}

impl Shared {
    fn cast_ballot(
        &self,
        channel: &str,
        contract: &str,
        epoch: Option<&str>,
        approve: bool,
        idem: Option<&str>,
    ) -> Result<Value, api::Error> {
        self.write(channel, idem, |node, me, id, key, at| {
            let contract = message(contract)?;
            let epoch = epoch.map(message).transpose()?;
            let ballot = airc_node::Ballot {
                contract: &contract,
                epoch: epoch.as_ref(),
                approve,
            };
            node.cast_ballot(me, id, ballot, key, at)
                .map_err(super::node_error)
        })
    }

    /// Requests, renews, or releases a quorum lease.
    fn request_lease(
        &self,
        token: &str,
        contract: &str,
        request: QuorumRequest,
        auto_renew: bool,
        key: Option<&str>,
    ) -> Result<Value, api::Error> {
        self.write(token, key, |node, me, id, key, at| {
            let lease = airc_node::QuorumLeaseRequest {
                contract: &message(contract)?,
                request,
                auto_renew,
            };
            node.request_quorum_lease(me, id, lease, key, at)
                .map_err(super::node_error)
        })
    }

    /// Lists the quorums of a channel, or its votes alone.
    fn list_quorums(&self, token: String, votes: bool) -> Result<Value, api::Error> {
        let id = channel(&token)?;
        let quorums: Vec<_> = self
            .core()
            .node
            .quorums(&self.me, &id)
            .map_err(super::node_error)?
            .into_iter()
            .filter(|state| !votes || is_vote(state))
            .map(quorum_out)
            .collect();
        Ok(json!({ "quorums": quorums }))
    }

    pub(super) fn handle_vote_declare(
        &self,
        api::op::VoteDeclare {
            channel,
            name,
            deadline_ms,
            options,
            idem,
        }: api::op::VoteDeclare,
    ) -> Result<Value, api::Error> {
        let spec = declaration(name, options, QuorumKind::Vote { deadline_ms })?;
        self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
            node.declare_quorum(me, id, spec, key, at)
                .map_err(super::node_error)
        })
    }

    pub(super) fn handle_quorum_declare(
        &self,
        api::op::QuorumDeclare {
            channel,
            name,
            slots,
            lease_ms,
            margin_ms,
            options,
            idem,
        }: api::op::QuorumDeclare,
    ) -> Result<Value, api::Error> {
        let spec = declaration(
            name,
            options,
            QuorumKind::Leases {
                slots,
                lease_ms,
                margin_ms,
            },
        )?;
        self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
            node.declare_quorum(me, id, spec, key, at)
                .map_err(super::node_error)
        })
    }

    pub(super) fn handle_vote_cast(
        &self,
        api::op::VoteCast {
            channel,
            contract,
            approve,
            idem,
        }: api::op::VoteCast,
    ) -> Result<Value, api::Error> {
        self.cast_ballot(&channel, &contract, None, approve, idem.as_deref())
    }

    pub(super) fn handle_vote_cast_in_epoch(
        &self,
        api::op::VoteCastInEpoch {
            channel,
            contract,
            epoch,
            approve,
            idem,
        }: api::op::VoteCastInEpoch,
    ) -> Result<Value, api::Error> {
        self.cast_ballot(&channel, &contract, Some(&epoch), approve, idem.as_deref())
    }

    pub(super) fn handle_vote_list(
        &self,
        api::op::VoteList { channel }: api::op::VoteList,
    ) -> Result<Value, api::Error> {
        self.list_quorums(channel, true)
    }

    pub(super) fn handle_quorum_list(
        &self,
        api::op::QuorumList { channel }: api::op::QuorumList,
    ) -> Result<Value, api::Error> {
        self.list_quorums(channel, false)
    }

    pub(super) fn handle_quorum_acquire(
        &self,
        api::op::QuorumAcquire {
            channel,
            contract,
            token,
            auto_renew,
            idem,
        }: api::op::QuorumAcquire,
    ) -> Result<Value, api::Error> {
        self.request_lease(
            &channel,
            &contract,
            QuorumRequest::Acquire(token),
            auto_renew,
            idem.as_deref(),
        )
    }

    pub(super) fn handle_quorum_renew(
        &self,
        api::op::QuorumRenew {
            channel,
            contract,
            grant,
            idem,
        }: api::op::QuorumRenew,
    ) -> Result<Value, api::Error> {
        self.request_lease(
            &channel,
            &contract,
            QuorumRequest::Renew(message(&grant)?),
            false,
            idem.as_deref(),
        )
    }

    pub(super) fn handle_quorum_release(
        &self,
        api::op::QuorumRelease {
            channel,
            contract,
            grant,
            idem,
        }: api::op::QuorumRelease,
    ) -> Result<Value, api::Error> {
        self.request_lease(
            &channel,
            &contract,
            QuorumRequest::Release(message(&grant)?),
            false,
            idem.as_deref(),
        )
    }

    pub(super) fn handle_quorum_propose(
        &self,
        api::op::QuorumPropose {
            channel,
            contract,
            idem,
        }: api::op::QuorumPropose,
    ) -> Result<Value, api::Error> {
        self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
            node.propose_quorum(me, id, &message(&contract)?, key, at)
                .map_err(super::node_error)
        })
    }

    pub(super) fn handle_quorum_ack(
        &self,
        api::op::QuorumAck {
            channel,
            contract,
            candidate,
            idem,
        }: api::op::QuorumAck,
    ) -> Result<Value, api::Error> {
        self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
            let (contract, candidate) = (message(&contract)?, message(&candidate)?);
            node.acknowledge_quorum(me, id, &contract, &candidate, key, at)
                .map_err(super::node_error)
        })
    }
}
