//! Local operations and automatic participation in quorum contracts.

use airc_crypto::PublicKey;
use airc_proto::{
    Body, ChannelId, EVIDENCE_BATCH, IdemKey, MsgId, QuorumClaim, QuorumDeclaration, QuorumKind,
    QuorumOp, QuorumRequest, QuorumStatement, Role, Signed,
};

use super::{Error, Node};
use crate::QuorumState;
use crate::channel::Reject;
use crate::quorum::{Evaluation, roster_id};

const CLOCK_SAMPLE_MS: u64 = 1_000;

/// A quorum lease operation and its local renewal policy.
pub struct QuorumLeaseRequest<'a> {
    /// Quorum contract controlling the lease.
    pub contract: &'a MsgId,
    /// Acquisition, renewal, or release.
    pub request: QuorumRequest,
    /// Whether to extend a newly acquired lease automatically.
    pub auto_renew: bool,
}

impl Node {
    /// Announces an owner-counted vote or quorum lease contract.
    pub fn declare_quorum(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        declaration: QuorumDeclaration,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(id) = self.existing(me, channel, Some(idem))? {
            return Ok(id);
        }
        let replica = self.replica(channel)?;
        if !replica.may_write(me) {
            return Err(Reject::Role.into());
        }
        let voters = replica.current_quorum_voters(&declaration.electorate);
        if voters.is_empty() {
            return Err(airc_proto::Error::Invalid("the electorate has no eligible owners").into());
        }
        let roster = roster_id(channel, &voters, &self.registry)?;
        self.write_quorum(
            me,
            channel,
            QuorumOp::Declare {
                declaration,
                roster,
            },
            Some(idem),
            now_ms,
        )
    }

    /// Lists quorum contracts visible to a local identity.
    pub fn quorums(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
    ) -> crate::Result<Vec<QuorumState>> {
        if !self.locals.contains_key(me) {
            return Err(Error::UnknownIdentity);
        }
        let registry = self.registry.clone();
        Ok(self
            .replica(channel)?
            .quorum_state(me, &registry)
            .into_iter()
            .map(|evaluation| evaluation.state)
            .collect())
    }

    fn quorum(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        id: &MsgId,
    ) -> crate::Result<Evaluation> {
        let registry = self.registry.clone();
        self.replica(channel)?
            .quorum_state(me, &registry)
            .into_iter()
            .find(|evaluation| evaluation.state.id == *id)
            .ok_or(Error::UnknownContract)
    }

    /// Casts a ballot for or against a vote. Each owner can cast one ballot per electorate epoch.
    pub fn cast_ballot(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        contract: &MsgId,
        approve: bool,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(id) = self.existing(me, channel, Some(idem))? {
            return Ok(id);
        }
        let evaluation = self.quorum(me, channel, contract)?;
        let QuorumKind::Vote { deadline_ms } = evaluation.state.declaration.kind else {
            return Err(Error::UnknownContract);
        };
        let owner = evaluation.voters.get(me).ok_or(Reject::Role)?;
        if now_ms >= deadline_ms || evaluation.state.outcome.is_some() {
            return Err(airc_proto::Error::Invalid("the ballot is closed").into());
        }
        if evaluation.owner_claims.get(owner).is_some_and(|claims| {
            claims
                .iter()
                .any(|claim| matches!(claim, QuorumClaim::Ballot(_)))
        }) {
            return Err(airc_proto::Error::Invalid("this owner has cast a ballot").into());
        }
        self.attest(
            QuorumStatement {
                channel: channel.clone(),
                signer: me.clone(),
                position: evaluation.state.position,
                timestamp_ms: now_ms,
                claim: QuorumClaim::Ballot(approve),
            },
            Some(idem),
        )
    }

    /// Requests a lease transition. Renewal and release reference the grant's candidate ID.
    pub fn request_quorum_lease(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        lease: QuorumLeaseRequest<'_>,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        let QuorumLeaseRequest {
            contract,
            request,
            auto_renew,
        } = lease;
        if let Some(id) = self.existing(me, channel, Some(idem))? {
            return Ok(id);
        }
        let evaluation = self.quorum(me, channel, contract)?;
        if !matches!(evaluation.state.declaration.kind, QuorumKind::Leases { .. }) {
            return Err(Error::UnknownContract);
        }
        match &request {
            QuorumRequest::Acquire(_) => {
                if !self.replica(channel)?.may_write(me) {
                    return Err(Reject::Role.into());
                }
            }
            QuorumRequest::Renew(grant) | QuorumRequest::Release(grant) => {
                let lease = evaluation.state.leases.get(grant).ok_or(Error::NoLease)?;
                let releases = matches!(request, QuorumRequest::Release(_));
                if !releases && (evaluation.state.reconfiguring || now_ms >= lease.deadline_ms) {
                    return Err(Error::NoLease);
                }
                if lease.holder != *me
                    && !(releases
                        && self
                            .replica(channel)?
                            .members()
                            .get(me)
                            .is_some_and(|member| member.role >= Role::Operator))
                {
                    return Err(Reject::Role.into());
                }
            }
        }
        self.write_quorum(
            me,
            channel,
            QuorumOp::Request {
                contract: contract.clone(),
                request,
                auto_renew,
            },
            Some(idem),
            now_ms,
        )
    }

    /// Publishes the next transition the local replica can justify.
    pub fn propose_quorum(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        contract: &MsgId,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(id) = self.existing(me, channel, Some(idem))? {
            return Ok(id);
        }
        let evaluation = self.quorum(me, channel, contract)?;
        if !evaluation.voters.contains_key(me) {
            return Err(Reject::Role.into());
        }
        let proposed = evaluation
            .suggested
            .ok_or(airc_proto::Error::Invalid("no quorum transition is ready"))?;
        self.write_quorum(me, channel, QuorumOp::Propose(proposed), Some(idem), now_ms)
    }

    /// Acknowledges a candidate using this identity's owner slot.
    pub fn acknowledge_quorum(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        contract: &MsgId,
        candidate: &MsgId,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        if let Some(id) = self.existing(me, channel, Some(idem))? {
            return Ok(id);
        }
        let evaluation = self.quorum(me, channel, contract)?;
        let owner = evaluation.voters.get(me).ok_or(Reject::Role)?;
        if !evaluation.state.pending.contains_key(candidate) {
            return Err(airc_proto::Error::Invalid("candidate is not eligible").into());
        }
        if has_acknowledged(evaluation.owner_claims.get(owner)) {
            return Err(
                airc_proto::Error::Invalid("this owner has acknowledged a candidate").into(),
            );
        }
        self.attest(
            QuorumStatement {
                channel: channel.clone(),
                signer: me.clone(),
                position: evaluation.state.position,
                timestamp_ms: now_ms,
                claim: QuorumClaim::Acknowledge(candidate.clone()),
            },
            Some(idem),
        )
    }

    fn write_quorum(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        op: QuorumOp,
        idem: Option<IdemKey>,
        now_ms: u64,
    ) -> crate::Result<MsgId> {
        self.author(me, channel, Body::Quorum(op), idem, now_ms)
    }

    fn attest(
        &mut self,
        statement: QuorumStatement,
        idem: Option<IdemKey>,
    ) -> crate::Result<MsgId> {
        let secret = &self
            .locals
            .get(&statement.signer)
            .ok_or(Error::UnknownIdentity)?
            .secret;
        let signed = Signed::seal(&statement, secret, &self.registry)?;
        self.write_quorum(
            &statement.signer,
            &statement.channel,
            QuorumOp::Attest(signed),
            idem,
            statement.timestamp_ms,
        )
    }

    pub(super) fn coordinate_quorums(&mut self, now_ms: u64) {
        let registry = self.registry.clone();
        let locals: Vec<_> = self.locals.keys().cloned().collect();
        let channels: Vec<_> = self.channels.keys().cloned().collect();
        for channel in &channels {
            for me in &locals {
                let Ok(replica) = self.replica(channel) else {
                    continue;
                };
                let evaluations = replica.quorum_state(me, &registry);
                for evaluation in evaluations {
                    self.publish_quorum_evidence(me, channel, &evaluation, now_ms);
                    self.quorum_vote_and_clock(me, channel, &evaluation, now_ms);
                    self.quorum_renewals(me, channel, &evaluation, now_ms);
                }
            }
        }
    }

    fn publish_quorum_evidence(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        evaluation: &Evaluation,
        now_ms: u64,
    ) {
        if let Some(declaration) = &evaluation.publish_declaration {
            let _ = self.write_quorum(
                me,
                channel,
                QuorumOp::DeclarationProof(declaration.clone()),
                None,
                now_ms,
            );
        }
        let mut published = evaluation.published.clone();
        for decision in &evaluation.state.final_decisions {
            let mut outstanding: Vec<_> = decision
                .statements
                .iter()
                .filter_map(|signed| {
                    let id = MsgId(signed.open(&self.registry).ok()?.id);
                    published.insert(id).then(|| signed.clone())
                })
                .collect();
            if outstanding.is_empty()
                && !evaluation.published_candidates.contains(&decision.id)
                && let Some(statement) = decision.statements.first()
            {
                outstanding.push(statement.clone());
            }
            for piece in outstanding.chunks(EVIDENCE_BATCH) {
                let _ = self.write_quorum(
                    me,
                    channel,
                    QuorumOp::Certificate {
                        proposal: decision.proposal.clone(),
                        statements: piece.to_vec(),
                    },
                    None,
                    now_ms,
                );
            }
        }
        for proof in &evaluation.state.equivocations {
            let outstanding: Vec<_> = [&proof.first, &proof.second]
                .into_iter()
                .filter_map(|signed| {
                    let id = MsgId(signed.open(&self.registry).ok()?.id);
                    published.insert(id).then(|| signed.clone())
                })
                .collect();
            if !outstanding.is_empty() {
                let _ =
                    self.write_quorum(me, channel, QuorumOp::Evidence(outstanding), None, now_ms);
            }
        }
    }

    fn quorum_vote_and_clock(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        evaluation: &Evaluation,
        now_ms: u64,
    ) {
        let Some(owner) = evaluation.voters.get(me) else {
            return;
        };
        let state = &evaluation.state;
        if !state.conflicting.is_empty() {
            return;
        }
        if !has_acknowledged(evaluation.owner_claims.get(owner)) {
            if let Some((candidate, _)) = state.pending.first_key_value() {
                let _ = self.attest(
                    QuorumStatement {
                        channel: channel.clone(),
                        signer: me.clone(),
                        position: state.position.clone(),
                        timestamp_ms: now_ms,
                        claim: QuorumClaim::Acknowledge(candidate.clone()),
                    },
                    None,
                );
            } else if let Some(candidate) = &evaluation.suggested
                && automatic_proposer(state).is_some_and(|selected| selected == owner)
            {
                let _ = self.write_quorum(
                    me,
                    channel,
                    QuorumOp::Propose(candidate.clone()),
                    None,
                    now_ms,
                );
            }
        }
        let need_clock = match state.declaration.kind {
            QuorumKind::Vote { deadline_ms } => state.outcome.is_none() && now_ms >= deadline_ms,
            QuorumKind::Leases { .. } => !state.leases.is_empty() || evaluation.waiting_for_lease,
        };
        if need_clock
            && evaluation
                .latest_time
                .get(owner)
                .is_none_or(|last| now_ms.saturating_sub(*last) >= CLOCK_SAMPLE_MS)
        {
            let _ = self.attest(
                QuorumStatement {
                    channel: channel.clone(),
                    signer: me.clone(),
                    position: state.position.clone(),
                    timestamp_ms: now_ms,
                    claim: QuorumClaim::Time(now_ms),
                },
                None,
            );
        }
    }

    fn quorum_renewals(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        evaluation: &Evaluation,
        now_ms: u64,
    ) {
        let state = &evaluation.state;
        let QuorumKind::Leases { lease_ms, .. } = state.declaration.kind else {
            return;
        };
        if state.reconfiguring || !state.conflicting.is_empty() {
            return;
        }
        let registry = self.registry.clone();
        for lease in state.leases.values().filter(|lease| {
            lease.holder == *me
                && now_ms < lease.deadline_ms
                && now_ms.saturating_add(lease_ms / 2) >= lease.deadline_ms
        }) {
            if self
                .channels
                .get_mut(channel)
                .is_none_or(|replica| !replica.quorum_auto_renews(me, &lease.request, &registry))
            {
                continue;
            }
            let mut bytes = [0; 16];
            let Ok(encoded) = airc_proto::encode(&(&lease.grant, lease.deadline_ms)) else {
                continue;
            };
            let Ok(suite) = registry.get(channel.suite()) else {
                continue;
            };
            let hash = suite.hash(&[b"airc/quorum-auto-renew/v1", &encoded]);
            let Some(prefix) = hash.bytes.get(..16) else {
                continue;
            };
            bytes.copy_from_slice(prefix);
            let _ = self.request_quorum_lease(
                me,
                channel,
                QuorumLeaseRequest {
                    contract: &state.id,
                    request: QuorumRequest::Renew(lease.grant.clone()),
                    auto_renew: false,
                },
                IdemKey(bytes),
                now_ms,
            );
        }
    }
}

fn automatic_proposer(state: &QuorumState) -> Option<&PublicKey> {
    let discriminator = usize::from(*state.position.parent.0.bytes.first()?);
    state.owners.iter().nth(discriminator % state.owners.len())
}

fn has_acknowledged(claims: Option<&Vec<QuorumClaim>>) -> bool {
    claims.is_some_and(|claims| {
        claims
            .iter()
            .any(|claim| matches!(claim, QuorumClaim::Acknowledge(_)))
    })
}
