//! Validate signed cutover boundaries against the normal replica log.

use airc_proto::MAX_ENVELOPE_VERSION;
use airc_proto::migration::{
    MigrationCertificate, MigrationHead, MigrationHistory, MigrationOwner, MigrationPolicy,
    MigrationProposal, MigrationRoster, MigrationSeat, MigrationStanding, MigrationVoter,
    SuccessorTerms,
};

fn terms(name: &str) -> SuccessorTerms {
    SuccessorTerms {
        name: name.into(),
        nonce: [3; 16],
        max_hops: airc_proto::limits::DEFAULT_MAX_HOPS,
        sub_lifetime_ms: airc_proto::limits::DEFAULT_SUB_LIFETIME_MS,
        max_subs: 0,
    }
}

use super::*;

pub(super) fn held_head(
    world: &World,
    peer: &PeerId,
    channel: &ChannelId,
    id: &MsgId,
) -> MigrationHead {
    super::common::head_of(&world.nodes[peer], channel, id, &world.registry)
}

pub(super) fn electorate(
    world: &World,
    source: &ChannelId,
    owners: &[&PublicKey],
) -> MigrationPolicy {
    let voters = owners
        .iter()
        .map(|owner| MigrationVoter {
            owner: MigrationOwner::Legacy((*owner).clone()),
            authority: (*owner).clone(),
        })
        .collect();
    MigrationPolicy::new(
        source.clone(),
        u16::try_from(owners.len()).unwrap(),
        0,
        voters,
        &world.registry,
    )
    .unwrap()
}

fn proposal(
    world: &World,
    policy: &MigrationPolicy,
    history: &MigrationHistory,
    acl: Vec<MsgId>,
) -> MigrationProposal {
    let source = history.source();
    let suite = world.registry.get(source.suite()).unwrap();
    let successor_id = suite.hash(&[b"successor"]);
    let successor = if source.is_direct() {
        ChannelId::Direct(successor_id)
    } else {
        ChannelId::Group(successor_id)
    };
    MigrationProposal {
        source: source.clone(),
        policy: policy.id(&world.registry).unwrap(),
        previous: None,
        acl,
        history: history.commitment(&world.registry).unwrap(),
        successor,
        successor_version: MAX_ENVELOPE_VERSION,
        roster: suite.hash(&[b"successor roster"]),
    }
}

pub(super) fn pin(world: &mut World, peer: &PeerId, policy: &MigrationPolicy) {
    let node = world.nodes.get_mut(peer).unwrap();
    super::common::pin_policy(node, policy, &world.registry);
}

mod activation;
mod bootstrap;
mod boundaries;
mod cutover;
mod resend;
mod unlock;

pub(super) fn legacy_seat(
    world: &World,
    key: &PublicKey,
    standing: MigrationStanding,
) -> MigrationSeat {
    MigrationSeat {
        owner: MigrationOwner::Legacy(key.clone()),
        identity: key.clone(),
        kem_key: world.kems[key].clone(),
        standing,
    }
}

/// Certifies a cutover of `source` by the single legacy voter `voter` to a
/// group successor seating `seats`, and applies it on `peer`.
pub(super) fn certify_group(
    world: &World,
    policy: &MigrationPolicy,
    history: &MigrationHistory,
    acl: Vec<MsgId>,
    seats: Vec<MigrationSeat>,
    voters: &[&str],
) -> (MigrationCertificate, MigrationRoster) {
    let roster = MigrationRoster::group(terms("Successor"), seats, &world.registry).unwrap();
    let mut proposal = proposal(world, policy, history, acl);
    proposal.successor = roster.successor().clone();
    proposal.roster = roster.commitment(&world.registry).unwrap();
    let secrets: Vec<SecretKey> = voters.iter().map(|name| key(name).0).collect();
    let certificate = super::common::certify(proposal, policy, &secrets, &world.registry);
    (certificate, roster)
}

pub(super) fn apply(
    world: &mut World,
    peer: &PeerId,
    certificate: &MigrationCertificate,
    history: &MigrationHistory,
    roster: &MigrationRoster,
    bootstrap: Option<&airc_proto::migration::MigrationBootstrap>,
) {
    super::common::apply(world.node(peer), certificate, history, roster, bootstrap);
}

/// A proposal fixed at the source frontier before the owner applies it.
pub(super) struct DraftedCutover {
    policy: MigrationPolicy,
    pub(super) draft: airc_node::MigrationDraft,
}

impl DraftedCutover {
    pub(super) fn new(
        world: &mut World,
        peer: &PeerId,
        owner: &PublicKey,
        source: &ChannelId,
    ) -> Self {
        let policy = world
            .node(peer)
            .draft_migration_policy(source, &BTreeMap::new(), None, 0)
            .unwrap();
        pin(world, peer, &policy);
        let draft = world
            .node(peer)
            .propose_migration(
                owner,
                source,
                &airc_node::SuccessorDraft {
                    suite: source.suite(),
                    name: "successor".into(),
                    terms: airc_node::ChannelTerms::default(),
                },
            )
            .unwrap();
        Self { policy, draft }
    }

    /// Pins the drafted policy on `peer`, as a member that learned the
    /// proposal before voting does. A policy already pinned writes nothing.
    pub(super) fn pin_on(&self, world: &mut World, peer: &PeerId) {
        let node = world.nodes.get_mut(peer).unwrap();
        let expected = self.policy.id(&world.registry).unwrap();
        if let Some(record) = node
            .prepare_migration_policy(&expected, &self.policy)
            .unwrap()
        {
            node.restore(record).unwrap();
        }
    }

    pub(super) fn certificate(
        &self,
        signer: &SecretKey,
        registry: &Registry,
    ) -> MigrationCertificate {
        common::certify(
            self.draft.proposal.clone(),
            &self.policy,
            [signer],
            registry,
        )
    }

    pub(super) fn apply(
        self,
        world: &mut World,
        signer: &SecretKey,
        peers: &[&PeerId],
    ) -> ChannelId {
        let certificate = self.certificate(signer, &world.registry);
        for peer in peers {
            self.pin_on(world, peer);
            apply(
                world,
                peer,
                &certificate,
                &self.draft.history,
                &self.draft.roster,
                None,
            );
        }
        self.draft.roster.successor().clone()
    }
}

/// Drafts at the current frontier, then applies and starts the successor.
/// `before_apply` can create entries outside the proposed boundary.
fn cut_over_drafted(
    world: &mut World,
    a: &PeerId,
    alice: &PublicKey,
    source: &ChannelId,
    peers: &[&PeerId],
    before_apply: impl FnOnce(&mut World),
) -> airc_node::Result<Option<ChannelId>> {
    let drafted = DraftedCutover::new(world, a, alice, source);
    before_apply(world);
    let successor = drafted.apply(world, &key("alice").0, peers);
    let now = world.now_ms;
    let activated = world.node(a).activate_successor(alice, source, now)?;
    if let Some(id) = &activated {
        assert_eq!(id, &successor);
    }
    Ok(activated)
}
