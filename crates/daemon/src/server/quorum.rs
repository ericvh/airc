//! Local API for owner-counted and quorum decisions.

use airc_proto::{
    Consistency, Decision, Electorate, MsgId, QuorumDeclaration, QuorumKind, QuorumOp,
    QuorumProposal, QuorumRequest, Threshold,
};
use serde_json::{Value, json};

use super::{Request, Shared, api, channel, idem, kind_out, message, now, text};

fn declaration(
    name: String,
    options: api::QuorumOptions,
    kind: QuorumKind,
) -> Result<QuorumDeclaration, api::Error> {
    if !options.owners.is_empty() && options.role.is_some() {
        return Err(api::Error::argument("electorate"));
    }
    let electorate = if options.owners.is_empty() {
        Electorate::Role(match options.role.unwrap_or(api::Role::Writer) {
            api::Role::Reader => airc_proto::Role::Reader,
            api::Role::Writer => airc_proto::Role::Writer,
            api::Role::Admin => airc_proto::Role::Admin,
        })
    } else {
        let mut owners: Vec<_> = options
            .owners
            .iter()
            .map(|owner| {
                text::parse_identity(owner).ok_or_else(|| api::Error::argument("owner identity"))
            })
            .collect::<Result<_, _>>()?;
        owners.sort_unstable();
        Electorate::Owners(owners)
    };
    Ok(QuorumDeclaration {
        name,
        electorate,
        threshold: match options.threshold {
            api::Threshold::Majority => Threshold::Majority,
            api::Threshold::TwoThirds => Threshold::TwoThirds,
            api::Threshold::Unanimous => Threshold::Unanimous,
        },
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

fn quorum_out(state: airc_node::QuorumState) -> api::Quorum {
    let cert =
        |item: &airc_node::CertifiedDecision| candidate(&item.id, &item.proposal, &item.statements);
    api::Quorum {
        id: text::message(&state.id),
        author: text::identity(&state.author),
        author_owner: text::identity(&state.author_owner),
        author_kind: kind_out(state.author_kind),
        name: state.declaration.name,
        kind: match state.declaration.kind {
            QuorumKind::Vote { .. } => "vote",
            _ => "leases",
        }
        .into(),
        epoch: text::message(&state.position.epoch),
        parent: text::message(&state.position.parent),
        owners: state.owners.iter().map(text::identity).collect(),
        threshold: match state.declaration.threshold {
            Threshold::Majority => api::Threshold::Majority,
            Threshold::TwoThirds => api::Threshold::TwoThirds,
            Threshold::Unanimous => api::Threshold::Unanimous,
        },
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

pub(super) fn describe(op: &QuorumOp) -> (&'static str, String, Option<String>, Vec<String>) {
    let (text, reference) = match op {
        QuorumOp::Declare { declaration, .. } => (format!("declared '{}'", declaration.name), None),
        QuorumOp::Request { contract, .. } => (
            "requested a quorum lease transition".to_owned(),
            Some(contract),
        ),
        QuorumOp::Propose(proposal) => (
            "proposed a quorum decision".to_owned(),
            Some(&proposal.position.contract),
        ),
        QuorumOp::Certificate { proposal, .. } => (
            "published quorum certificate evidence".to_owned(),
            Some(&proposal.position.contract),
        ),
        QuorumOp::Attest(_) => ("signed a quorum statement".to_owned(), None),
        QuorumOp::Evidence(_) => ("published quorum evidence".to_owned(), None),
        QuorumOp::DeclarationProof(_) => ("relayed a signed quorum declaration".to_owned(), None),
    };
    ("quorum", text, reference.map(text::message), Vec::new())
}

impl Shared {
    pub(super) fn handle_quorum(&self, request: Request) -> Result<Value, api::Error> {
        let me = &self.me;
        let declare = |token: &str, spec, key: Option<&str>| {
            let id = channel(token)?;
            let written = self
                .core()
                .node
                .declare_quorum(me, &id, spec, idem(key)?, now())?;
            Self::written(&written, &id)
        };
        let request_lease =
            |token: &str, contract: &str, request, auto_renew, key: Option<&str>| {
                let id = channel(token)?;
                let written = self.core().node.request_quorum_lease(
                    me,
                    &id,
                    &message(contract)?,
                    request,
                    auto_renew,
                    idem(key)?,
                    now(),
                )?;
                Self::written(&written, &id)
            };
        match request {
            Request::VoteDeclare {
                channel,
                name,
                deadline_ms,
                options,
                idem,
            } => {
                let spec = declaration(name, options, QuorumKind::Vote { deadline_ms })?;
                declare(&channel, spec, idem.as_deref())
            }
            Request::QuorumDeclare {
                channel,
                name,
                slots,
                lease_ms,
                margin_ms,
                options,
                idem,
            } => {
                let spec = declaration(
                    name,
                    options,
                    QuorumKind::Leases {
                        slots,
                        lease_ms,
                        margin_ms,
                    },
                )?;
                declare(&channel, spec, idem.as_deref())
            }
            Request::VoteCast {
                channel: token,
                contract,
                approve,
                idem: key,
            } => {
                let id = channel(&token)?;
                let written = self.core().node.cast_ballot(
                    me,
                    &id,
                    &message(&contract)?,
                    approve,
                    idem(key.as_deref())?,
                    now(),
                )?;
                Self::written(&written, &id)
            }
            Request::QuorumList { channel: token } => {
                let id = channel(&token)?;
                let quorums: Vec<_> = self
                    .core()
                    .node
                    .quorums(me, &id)?
                    .into_iter()
                    .map(quorum_out)
                    .collect();
                Ok(json!({ "quorums": quorums }))
            }
            Request::QuorumAcquire {
                channel,
                contract,
                token,
                auto_renew,
                idem,
            } => request_lease(
                &channel,
                &contract,
                QuorumRequest::Acquire(token),
                auto_renew,
                idem.as_deref(),
            ),
            Request::QuorumRenew {
                channel,
                contract,
                grant,
                idem,
            } => request_lease(
                &channel,
                &contract,
                QuorumRequest::Renew(message(&grant)?),
                false,
                idem.as_deref(),
            ),
            Request::QuorumRelease {
                channel,
                contract,
                grant,
                idem,
            } => request_lease(
                &channel,
                &contract,
                QuorumRequest::Release(message(&grant)?),
                false,
                idem.as_deref(),
            ),
            Request::QuorumPropose {
                channel: token,
                contract,
                idem: key,
            } => {
                let id = channel(&token)?;
                let written = self.core().node.propose_quorum(
                    me,
                    &id,
                    &message(&contract)?,
                    idem(key.as_deref())?,
                    now(),
                )?;
                Self::written(&written, &id)
            }
            Request::QuorumAck {
                channel: token,
                contract,
                candidate,
                idem: key,
            } => {
                let id = channel(&token)?;
                let written = self.core().node.acknowledge_quorum(
                    me,
                    &id,
                    &message(&contract)?,
                    &message(&candidate)?,
                    idem(key.as_deref())?,
                    now(),
                )?;
                Self::written(&written, &id)
            }
            _ => unreachable!("only quorum operations are dispatched here"),
        }
    }
}
