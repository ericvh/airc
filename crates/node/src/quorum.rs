//! Deterministic evaluation of detached quorum evidence.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{PublicKey, Registry};
use airc_proto::{
    ChannelId, Consistency, Decision, Electorate, Envelope, MsgId, ParticipantKind, QuorumClaim,
    QuorumDeclaration, QuorumKind, QuorumOp, QuorumPosition, QuorumProposal, QuorumRequest,
    QuorumStatement, Signed,
};

/// A signed control entry as held by a replica.
pub(crate) struct Move {
    pub id: MsgId,
    pub author: PublicKey,
    pub owner: PublicKey,
    pub kind: Option<ParticipantKind>,
    pub auth: Vec<MsgId>,
    pub valid: bool,
    pub writer: bool,
    pub may_release: bool,
    pub op: QuorumOp,
}

/// Identity-to-owner mapping fixed for one electorate epoch.
pub(crate) type Voters = BTreeMap<PublicKey, PublicKey>;

/// Two contradictory signatures from one owner.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Equivocation {
    /// Accountable owner, including when its agents signed separately.
    pub owner: PublicKey,
    /// First signed statement.
    pub first: Signed<QuorumStatement>,
    /// Contradictory signed statement.
    pub second: Signed<QuorumStatement>,
}

/// One final transition, with its quorum evidence.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CertifiedDecision {
    /// Canonical candidate ID.
    pub id: MsgId,
    /// Candidate that was certified.
    pub proposal: QuorumProposal,
    /// Independently verifiable signatures supporting the transition.
    pub statements: Vec<Signed<QuorumStatement>>,
}

/// A lease granted by a quorum.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct QuorumLease {
    /// Candidate ID of the original grant.
    pub grant: MsgId,
    /// Original lease request.
    pub request: MsgId,
    /// Resource name.
    pub token: String,
    /// Holding identity.
    pub holder: PublicKey,
    /// Monotonic position in the certified contract history.
    pub fence: u64,
    /// Deadline established from a quorum's clock witnesses.
    pub deadline_ms: u64,
}

/// Resolved quorum state for a channel contract.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct QuorumState {
    /// Declaration envelope ID.
    pub id: MsgId,
    /// Declaring identity.
    pub author: PublicKey,
    /// Owner accountable for the declaration.
    pub author_owner: PublicKey,
    /// Kind asserted by the declaring owner's delegation, if recorded.
    pub author_kind: Option<ParticipantKind>,
    /// Contract parameters.
    pub declaration: QuorumDeclaration,
    /// Current electorate epoch and next decision slot.
    pub position: QuorumPosition,
    /// Unique owner keys in the current epoch.
    pub owners: BTreeSet<PublicKey>,
    /// Signing identity to accountable owner for each observed electorate epoch.
    pub electorates: BTreeMap<MsgId, BTreeMap<PublicKey, PublicKey>>,
    /// Current certificate threshold.
    pub required: usize,
    /// Certified binary outcome, when decided.
    pub outcome: Option<bool>,
    /// Single-valued ballots from owners in the deciding or active epoch.
    pub ballots: BTreeMap<PublicKey, bool>,
    /// Current leases keyed by grant ID.
    pub leases: BTreeMap<MsgId, QuorumLease>,
    /// Certified transitions in their logical order.
    pub final_decisions: Vec<CertifiedDecision>,
    /// Proposals eligible for acknowledgement in the next slot.
    pub pending: BTreeMap<MsgId, QuorumProposal>,
    /// Tentative selection when optimistic consistency was requested.
    pub tentative: Option<MsgId>,
    /// Evidence of contradictory signatures.
    pub equivocations: Vec<Equivocation>,
    /// Conflicting certificates beyond the configured fault tolerance.
    pub conflicting: Vec<CertifiedDecision>,
    /// Whether current membership selects a different electorate.
    pub reconfiguring: bool,
}

#[derive(Clone)]
struct Attestation {
    value: QuorumStatement,
    signed: Signed<QuorumStatement>,
}

struct Candidate {
    proposal: QuorumProposal,
    valid: bool,
}

/// A contract's derived state, with what local participation needs.
pub(crate) struct Evaluation {
    pub state: QuorumState,
    pub voters: Voters,
    pub participation: Participation,
    pub owner_claims: BTreeMap<PublicKey, Vec<QuorumClaim>>,
    pub latest_time: BTreeMap<PublicKey, u64>,
    pub waiting_for_lease: bool,
}

/// What a local participant may publish next. Derived from the same set
/// of entries as the state, so it is independent of arrival order.
pub(crate) struct Participation {
    /// The next transition the rules allow, if none is pending.
    pub suggested: Option<QuorumProposal>,
    /// Statements already published in the channel.
    pub published: BTreeSet<MsgId>,
    /// Candidates already published in the channel.
    pub published_candidates: BTreeSet<MsgId>,
    /// A held declaration entry to publish: the contract has final
    /// decisions and no valid published copy of its declaration is held.
    pub publish_declaration: Option<Signed<Envelope>>,
}

struct Transcript<'a> {
    candidates: BTreeMap<QuorumPosition, BTreeMap<MsgId, Candidate>>,
    requests: BTreeMap<&'a MsgId, (&'a Move, &'a QuorumRequest)>,
    statements: BTreeMap<QuorumPosition, BTreeMap<MsgId, Attestation>>,
    published: BTreeSet<MsgId>,
    published_candidates: BTreeSet<MsgId>,
}

impl<'a> Transcript<'a> {
    fn gather(channel: &ChannelId, moves: &'a [Move], registry: &Registry) -> Self {
        let mut trace = Self {
            candidates: BTreeMap::new(),
            requests: BTreeMap::new(),
            statements: BTreeMap::new(),
            published: BTreeSet::new(),
            published_candidates: BTreeSet::new(),
        };
        for item in moves {
            match &item.op {
                QuorumOp::Request { request, .. } => {
                    trace.requests.insert(&item.id, (item, request));
                }
                QuorumOp::Propose(proposal) => {
                    trace.add_candidate(proposal, item.valid, false, registry);
                }
                QuorumOp::Attest(signed) => {
                    trace.add_statement(signed, channel, Some(&item.author), false, registry);
                }
                QuorumOp::Evidence(statements) | QuorumOp::Certificate { statements, .. } => {
                    if let QuorumOp::Certificate { proposal, .. } = &item.op {
                        trace.add_candidate(proposal, item.valid, true, registry);
                    }
                    for signed in statements {
                        trace.add_statement(signed, channel, None, item.valid, registry);
                    }
                }
                QuorumOp::Declare { .. } | QuorumOp::DeclarationProof(_) => {}
            }
        }
        trace
    }

    fn add_candidate(
        &mut self,
        proposal: &QuorumProposal,
        valid: bool,
        in_certificate: bool,
        registry: &Registry,
    ) {
        if let Ok(id) = proposal.id(registry) {
            if valid && in_certificate {
                self.published_candidates.insert(id.clone());
            }
            self.candidates
                .entry(proposal.position.clone())
                .or_default()
                .entry(id)
                .and_modify(|candidate| candidate.valid |= valid)
                .or_insert_with(|| Candidate {
                    proposal: proposal.clone(),
                    valid,
                });
        }
    }

    fn add_statement(
        &mut self,
        signed: &Signed<QuorumStatement>,
        channel: &ChannelId,
        carrying_author: Option<&PublicKey>,
        published: bool,
        registry: &Registry,
    ) {
        let Ok(opened) = signed.open(registry) else {
            return;
        };
        if &opened.value.channel != channel
            || carrying_author.is_some_and(|author| author != &opened.value.signer)
        {
            return;
        }
        let id = MsgId(opened.id);
        if published {
            self.published.insert(id.clone());
        }
        self.statements
            .entry(opened.value.position.clone())
            .or_default()
            .entry(id)
            .or_insert_with(|| Attestation {
                value: opened.value,
                signed: signed.clone(),
            });
    }

    fn slot<'t>(&'t self, position: &QuorumPosition, voters: &'t Voters) -> Slot<'t> {
        Slot {
            statements: self.statements.get(position),
            voters,
        }
    }
}

struct Slot<'a> {
    statements: Option<&'a BTreeMap<MsgId, Attestation>>,
    voters: &'a Voters,
}

impl<'a> Slot<'a> {
    fn iter(&self) -> impl Iterator<Item = (&'a MsgId, &'a PublicKey, &'a Attestation)> + '_ {
        self.statements
            .into_iter()
            .flat_map(BTreeMap::iter)
            .filter_map(|(id, record)| Some((id, self.voters.get(&record.value.signer)?, record)))
    }

    fn witnesses(&self, ids: &[MsgId]) -> Option<BTreeMap<&PublicKey, &Attestation>> {
        let mut selected = BTreeMap::new();
        for id in ids {
            let record = self.statements?.get(id)?;
            let owner = self.voters.get(&record.value.signer)?;
            if selected.insert(owner, record).is_some() {
                return None;
            }
        }
        Some(selected)
    }

    fn equivocations(&self) -> Vec<Equivocation> {
        let mut first: BTreeMap<(&PublicKey, u8), &Attestation> = BTreeMap::new();
        let mut proof = Vec::new();
        let mut exposed = BTreeSet::new();
        for (_, owner, record) in self.iter() {
            let class = match record.value.claim {
                QuorumClaim::Ballot(_) => 0,
                QuorumClaim::Acknowledge(_) => 1,
                QuorumClaim::Time(_) => continue,
            };
            let first = first.entry((owner, class)).or_insert(record);
            if first.value.claim != record.value.claim && exposed.insert((owner, class)) {
                proof.push(Equivocation {
                    owner: owner.clone(),
                    first: first.signed.clone(),
                    second: record.signed.clone(),
                });
            }
        }
        proof
    }

    fn latest_times(&self) -> BTreeMap<&PublicKey, (&MsgId, u64)> {
        let mut times = BTreeMap::new();
        for (id, owner, record) in self.iter() {
            if let QuorumClaim::Time(time) = record.value.claim {
                let current = times.entry(owner).or_insert((id, time));
                if time > current.1 {
                    *current = (id, time);
                }
            }
        }
        times
    }
}

fn owners(voters: &Voters) -> BTreeSet<PublicKey> {
    voters.values().cloned().collect()
}

fn median<'a>(
    witnesses: impl IntoIterator<Item = &'a Attestation>,
    required: usize,
) -> Option<u64> {
    let mut times: Vec<_> = witnesses
        .into_iter()
        .filter_map(|record| match record.value.claim {
            QuorumClaim::Time(time) => Some(time),
            _ => None,
        })
        .collect();
    if times.len() < required || required == 0 {
        return None;
    }
    // The lower median: the element a sort would place at this index.
    let middle = (times.len() - 1) / 2;
    Some(*times.select_nth_unstable(middle).1)
}

struct Rule<'a, F> {
    state: &'a QuorumState,
    trace: &'a Transcript<'a>,
    slot: &'a Slot<'a>,
    voters: &'a Voters,
    current_voters: &'a Voters,
    current_roster: &'a MsgId,
    resolve_voters: &'a F,
    elapsed: u64,
}

impl<F> Rule<'_, F>
where
    F: Fn(&[MsgId], &Electorate, Option<&MsgId>) -> Option<Voters>,
{
    fn request(&self, id: &MsgId) -> Option<(&Move, &QuorumRequest)> {
        let &(item, request) = self.trace.requests.get(id)?;
        match &item.op {
            QuorumOp::Request { contract, .. } if *contract == self.state.id && item.valid => {
                Some((item, request))
            }
            _ => None,
        }
    }

    fn time(&self, proposal: &QuorumProposal) -> Option<u64> {
        let witnesses = self.slot.witnesses(&proposal.witnesses)?;
        median(witnesses.values().copied(), self.state.required)
            .filter(|median| *median >= self.elapsed)
    }

    fn uses_time(&self, decision: &Decision) -> bool {
        match decision {
            Decision::Grant { .. } | Decision::Extend { .. } => true,
            Decision::End { release, .. } => release.is_none(),
            Decision::Reconfigure { .. } => !self.state.leases.is_empty(),
            Decision::Outcome(_) => false,
        }
    }

    /// Checks transitions against the certified state. A new acknowledgement
    /// also checks its live request. A final certificate carries that consent
    /// even when the underlying request is later removed.
    fn allows(&self, proposal: &QuorumProposal, live: bool) -> bool {
        let state = self.state;
        if proposal.position != state.position {
            return false;
        }
        match (&state.declaration.kind, &proposal.decision) {
            (QuorumKind::Vote { deadline_ms }, Decision::Outcome(approved))
                if state.outcome.is_none() =>
            {
                let Some(witnesses) = self.slot.witnesses(&proposal.witnesses) else {
                    return false;
                };
                let votes = witnesses
                    .values()
                    .filter(|record| {
                        record.value.timestamp_ms < *deadline_ms
                            && record.value.claim == QuorumClaim::Ballot(*approved)
                    })
                    .count();
                if *approved {
                    votes >= state.required
                } else {
                    votes > state.owners.len().saturating_sub(state.required)
                        || self.time(proposal).is_some_and(|time| time >= *deadline_ms)
                }
            }
            (
                QuorumKind::Leases { slots, .. },
                Decision::Grant {
                    request,
                    token,
                    holder,
                },
            ) => {
                (!live
                    || (!state.reconfiguring
                        && self.request(request).is_some_and(|(item, req)| {
                            item.writer
                                && item.author == *holder
                                && *req == QuorumRequest::Acquire(token.clone())
                        })))
                    && self.time(proposal).is_some()
                    && state
                        .leases
                        .values()
                        .filter(|lease| lease.token == *token)
                        .count()
                        < usize::from(*slots)
                    && state
                        .leases
                        .values()
                        .all(|lease| lease.token != *token || lease.holder != *holder)
                    && !state.final_decisions.iter().any(|d| {
                        matches!(&d.proposal.decision,
                        Decision::Grant { request: granted, .. } if granted == request)
                    })
            }
            (QuorumKind::Leases { lease_ms, .. }, Decision::Extend { grant, request }) => {
                let Some(lease) = state.leases.get(grant) else {
                    return false;
                };
                (!live
                    || (!state.reconfiguring
                        && self.request(request).is_some_and(|(item, req)| {
                            item.author == lease.holder
                                && *req == QuorumRequest::Renew(grant.clone())
                        })))
                    && self.time(proposal).is_some_and(|time| {
                        time < lease.deadline_ms
                            && time.saturating_add(*lease_ms) > lease.deadline_ms
                    })
                    && !state.final_decisions.iter().any(|d| {
                        matches!(&d.proposal.decision,
                    Decision::Extend { request: renewed, .. } if renewed == request)
                    })
            }
            (QuorumKind::Leases { .. }, Decision::End { grant, release }) => {
                let Some(lease) = state.leases.get(grant) else {
                    return false;
                };
                if let Some(release) = release {
                    proposal.witnesses.is_empty()
                        && (!live
                            || self.request(release).is_some_and(|(item, req)| {
                                (item.author == lease.holder || item.may_release)
                                    && *req == QuorumRequest::Release(grant.clone())
                            }))
                } else {
                    self.time(proposal)
                        .is_some_and(|time| time >= lease.deadline_ms)
                }
            }
            (_, Decision::Reconfigure { auth, roster }) => {
                let Some(new) =
                    (self.resolve_voters)(auth, &state.declaration.electorate, Some(roster))
                else {
                    return false;
                };
                !new.is_empty()
                    && &new != self.voters
                    && (!live || (&new == self.current_voters && state.reconfiguring))
                    && if state.leases.is_empty() {
                        proposal.witnesses.is_empty()
                    } else {
                        self.time(proposal).is_some_and(|time| {
                            state.leases.values().all(|lease| time >= lease.deadline_ms)
                        })
                    }
            }
            _ => false,
        }
    }

    fn certificate(&self, id: &MsgId, proposal: &QuorumProposal) -> Option<CertifiedDecision> {
        let mut acks = BTreeMap::new();
        for (_, owner, record) in self.slot.iter() {
            if record.value.claim == QuorumClaim::Acknowledge(id.clone()) {
                acks.entry(owner).or_insert(record);
            }
        }
        if acks.len() < self.state.required || !self.allows(proposal, false) {
            return None;
        }
        let mut statements: Vec<_> = acks.values().map(|proof| proof.signed.clone()).collect();
        statements.extend(
            proposal
                .witnesses
                .iter()
                .filter_map(|id| self.slot.statements?.get(id))
                .map(|proof| proof.signed.clone()),
        );
        Some(CertifiedDecision {
            id: id.clone(),
            proposal: proposal.clone(),
            statements,
        })
    }
}

impl<F> Rule<'_, F>
where
    F: Fn(&[MsgId], &Electorate, Option<&MsgId>) -> Option<Voters>,
{
    fn suggested(&self, current_auth: &[MsgId]) -> Option<QuorumProposal> {
        let times: Vec<_> = self
            .slot
            .latest_times()
            .into_values()
            .map(|(id, _)| id.clone())
            .collect();
        let proposal = |decision, mut witnesses: Vec<MsgId>| {
            witnesses.sort_unstable();
            QuorumProposal {
                position: self.state.position.clone(),
                decision,
                witnesses,
            }
        };
        let witnessed = |decision| {
            let witnesses = if self.uses_time(&decision) {
                times.clone()
            } else {
                Vec::new()
            };
            proposal(decision, witnesses)
        };
        let consider = |proposed| self.allows(&proposed, true).then_some(proposed);
        if self.state.reconfiguring
            && let Some(change) = consider(witnessed(Decision::Reconfigure {
                auth: current_auth.to_vec(),
                roster: self.current_roster.clone(),
            }))
        {
            return Some(change);
        }
        match self.state.declaration.kind {
            QuorumKind::Vote { deadline_ms } if self.state.outcome.is_none() => {
                for vote in [true, false] {
                    let mut ballots = BTreeMap::new();
                    for (id, owner, record) in self.slot.iter() {
                        if record.value.claim == QuorumClaim::Ballot(vote)
                            && record.value.timestamp_ms < deadline_ms
                        {
                            ballots.entry(owner).or_insert_with(|| id.clone());
                        }
                    }
                    if let Some(decision) = consider(proposal(
                        Decision::Outcome(vote),
                        ballots.into_values().collect(),
                    )) {
                        return Some(decision);
                    }
                }
                consider(proposal(Decision::Outcome(false), times))
            }
            QuorumKind::Leases { .. } => {
                for grant in self.state.leases.keys() {
                    if let Some(end) = consider(witnessed(Decision::End {
                        grant: grant.clone(),
                        release: None,
                    })) {
                        return Some(end);
                    }
                }
                let requests = || {
                    self.trace.requests.iter().filter_map(|(&id, _)| {
                        let (item, request) = self.request(id)?;
                        Some((id, item, request))
                    })
                };
                for (id, _, request) in requests() {
                    let decision = match request {
                        QuorumRequest::Release(grant) => Decision::End {
                            grant: grant.clone(),
                            release: Some(id.clone()),
                        },
                        QuorumRequest::Renew(grant) => Decision::Extend {
                            grant: grant.clone(),
                            request: id.clone(),
                        },
                        QuorumRequest::Acquire(_) => continue,
                    };
                    if let Some(change) = consider(witnessed(decision)) {
                        return Some(change);
                    }
                }
                for (id, item, request) in requests() {
                    if let QuorumRequest::Acquire(token) = request
                        && let Some(grant) = consider(witnessed(Decision::Grant {
                            request: id.clone(),
                            token: token.clone(),
                            holder: item.author.clone(),
                        }))
                    {
                        return Some(grant);
                    }
                }
                None
            }
            _ => None,
        }
    }
}

fn apply(state: &mut QuorumState, certified: &CertifiedDecision, time: Option<u64>) {
    let duration = match state.declaration.kind {
        QuorumKind::Leases { lease_ms, .. } => lease_ms,
        QuorumKind::Vote { .. } => 0,
    };
    let deadline = time.unwrap_or_default().saturating_add(duration);
    match &certified.proposal.decision {
        Decision::Outcome(result) => state.outcome = Some(*result),
        Decision::Grant {
            request,
            token,
            holder,
        } => {
            state.leases.insert(
                certified.id.clone(),
                QuorumLease {
                    grant: certified.id.clone(),
                    request: request.clone(),
                    token: token.clone(),
                    holder: holder.clone(),
                    fence: state.final_decisions.len() as u64 + 1,
                    deadline_ms: deadline,
                },
            );
        }
        Decision::Extend { grant, .. } => {
            if let Some(lease) = state.leases.get_mut(grant) {
                lease.deadline_ms = deadline;
            }
        }
        Decision::End { grant, .. } => {
            state.leases.remove(grant);
        }
        Decision::Reconfigure { .. } => {
            state.leases.clear();
            state.position.epoch = certified.id.clone();
        }
    }
    state.position.parent = certified.id.clone();
}

pub(crate) fn evaluate(
    channel: &ChannelId,
    moves: &[Move],
    current_auth: &[MsgId],
    resolve_voters: impl Fn(&[MsgId], &Electorate, Option<&MsgId>) -> Option<Voters>,
    registry: &Registry,
) -> Vec<Evaluation> {
    let trace = Transcript::gather(channel, moves, registry);
    let mut contracts = Vec::new();
    for declared in moves {
        let QuorumOp::Declare {
            declaration,
            roster,
        } = &declared.op
        else {
            continue;
        };
        if !declared.writer {
            continue;
        }
        let Some(mut voters) =
            resolve_voters(&declared.auth, &declaration.electorate, Some(roster))
        else {
            continue;
        };
        if voters.is_empty() {
            continue;
        }
        let Some(current) = resolve_voters(current_auth, &declaration.electorate, None) else {
            continue;
        };
        let Ok(current_roster) = airc_proto::roster_id(channel, &current, registry) else {
            continue;
        };
        let initial = QuorumPosition {
            contract: declared.id.clone(),
            epoch: declared.id.clone(),
            parent: declared.id.clone(),
        };
        let mut state = QuorumState {
            id: declared.id.clone(),
            author: declared.author.clone(),
            author_owner: declared.owner.clone(),
            author_kind: declared.kind,
            declaration: declaration.clone(),
            position: initial,
            owners: BTreeSet::new(),
            electorates: BTreeMap::new(),
            required: 0,
            outcome: None,
            ballots: BTreeMap::new(),
            leases: BTreeMap::new(),
            final_decisions: Vec::new(),
            pending: BTreeMap::new(),
            tentative: None,
            equivocations: Vec::new(),
            conflicting: Vec::new(),
            reconfiguring: false,
        };
        let mut elapsed = 0;
        loop {
            state.owners = owners(&voters);
            state
                .electorates
                .entry(state.position.epoch.clone())
                .or_insert_with(|| voters.clone());
            state.required = declaration.threshold.required(state.owners.len());
            state.reconfiguring = current != voters;
            let slot = trace.slot(&state.position, &voters);
            if let QuorumKind::Vote { deadline_ms } = state.declaration.kind
                && state.outcome.is_none()
            {
                let mut ballots = BTreeMap::new();
                for (_, owner, record) in slot.iter() {
                    if let QuorumClaim::Ballot(vote) = record.value.claim
                        && record.value.timestamp_ms < deadline_ms
                    {
                        let selected = ballots.entry(owner.clone()).or_insert(Some(vote));
                        if *selected != Some(vote) {
                            *selected = None;
                        }
                    }
                }
                state.ballots = ballots
                    .into_iter()
                    .filter_map(|(owner, vote)| Some((owner, vote?)))
                    .collect();
            }
            let equivocations = slot.equivocations();
            let rule = Rule {
                state: &state,
                trace: &trace,
                slot: &slot,
                voters: &voters,
                current_voters: &current,
                current_roster: &current_roster,
                resolve_voters: &resolve_voters,
                elapsed,
            };
            let candidates = trace
                .candidates
                .get(&state.position)
                .into_iter()
                .flat_map(BTreeMap::iter);
            let mut certified: Vec<_> = candidates
                .clone()
                .filter_map(|(id, candidate)| rule.certificate(id, &candidate.proposal))
                .collect();
            if certified.len() != 1 {
                if !declared.valid && state.final_decisions.is_empty() && certified.is_empty() {
                    break;
                }
                let waiting_for_lease = trace.requests.iter().any(|(&id, (_, request))| {
                    matches!(request, QuorumRequest::Acquire(_))
                        && rule.request(id).is_some()
                        && !state.final_decisions.iter().any(|d| {
                            matches!(&d.proposal.decision,
                            Decision::Grant { request: granted, .. } if granted == id)
                        })
                });
                let mut pending = BTreeMap::new();
                let mut suggested = None;
                if certified.is_empty() {
                    pending.extend(
                        candidates
                            .filter(|(_, candidate)| {
                                candidate.valid && rule.allows(&candidate.proposal, true)
                            })
                            .map(|(id, candidate)| (id.clone(), candidate.proposal.clone())),
                    );
                    suggested = rule.suggested(current_auth);
                }
                let mut owner_claims: BTreeMap<PublicKey, Vec<QuorumClaim>> = BTreeMap::new();
                for (_, owner, record) in slot.iter() {
                    owner_claims
                        .entry(owner.clone())
                        .or_default()
                        .push(record.value.claim.clone());
                }
                let latest_time = slot
                    .latest_times()
                    .into_iter()
                    .map(|(owner, (_, time))| (owner.clone(), time))
                    .collect();
                if declaration.consistency == Consistency::Optimistic {
                    state.tentative = pending.keys().next().cloned();
                }
                state.pending = pending;
                state.conflicting = certified;
                state.equivocations.extend(equivocations);
                contracts.push(Evaluation {
                    state,
                    voters,
                    participation: Participation {
                        suggested,
                        published: trace.published.clone(),
                        published_candidates: trace.published_candidates.clone(),
                        publish_declaration: None,
                    },
                    owner_claims,
                    latest_time,
                    waiting_for_lease,
                });
                break;
            }
            let certified = certified.pop().expect("one certificate");
            let time = rule
                .uses_time(&certified.proposal.decision)
                .then(|| rule.time(&certified.proposal))
                .flatten();
            if let Decision::Reconfigure { auth, roster } = &certified.proposal.decision {
                voters = resolve_voters(auth, &declaration.electorate, Some(roster))
                    .expect("validated electorate");
            }
            if let Some(time) = time {
                elapsed = time;
            }
            apply(&mut state, &certified, time);
            state.equivocations.extend(equivocations);
            state.final_decisions.push(certified);
        }
    }
    contracts.sort_unstable_by(|a, b| a.state.id.cmp(&b.state.id));
    contracts
}
