//! Certified source and new-key devices for history delivery tests.

use super::{Enrollment, Identity, device, head_of};
use airc_node::Node;
use airc_proto::{Content, HistoryAccess, IdemKey, Role, limits};

/// What a group source, its applied cutover to a successor that seats a
/// recovered owner's new key, and the holder's node consist of.
pub struct ServedSource {
    pub f: Enrollment,
    pub next: Identity,
    pub holder: Node,
    pub creator_key: airc_crypto::PublicKey,
    pub observer_key: airc_crypto::PublicKey,
    observer_secret: airc_crypto::SecretKey,
    pub source: airc_proto::ChannelId,
    pub policy: airc_proto::migration::MigrationPolicy,
}

impl ServedSource {
    /// Deletion approved by the recovered owner and the original observer.
    pub fn deletion_proof(&self) -> Vec<u8> {
        use airc_proto::lifecycle::{
            LifecycleApprover, LifecycleAuthorityHead, LifecycleEvidence, LifecycleProof,
            LifecycleStatement,
        };

        let registry = &self.f.registry;
        let records = self.f.recovered(&self.next);
        let history = self.f.verify(&records[1..]).unwrap();
        let statement = LifecycleStatement::delete(self.source.clone(), registry).unwrap();
        let owner = statement
            .endorse(
                LifecycleApprover::CreatingOwner,
                LifecycleAuthorityHead::OwnerHistory(history.records().last().unwrap().clone()),
                &self.next.secret,
                registry,
            )
            .unwrap();
        let observer = statement
            .endorse(
                LifecycleApprover::Observer(self.observer_key.clone()),
                LifecycleAuthorityHead::Genesis,
                &self.observer_secret,
                registry,
            )
            .unwrap();
        let evidence = LifecycleEvidence {
            genesis: self.holder.lifecycle_genesis(&self.source).unwrap(),
            boundary: None,
            approvals: vec![owner, observer],
            seat_transfers: Vec::new(),
            owner_history: records.into(),
        };
        LifecycleProof::new(statement, evidence, registry)
            .unwrap()
            .to_bytes(registry)
            .unwrap()
    }
}

/// A source whose creator belongs to an owner that then recovers to a new
/// key, with a first epoch whose content the holder later discards and a
/// second epoch, cut over to a successor seating the owner's new key as
/// creator beside the observer. The holder node holds the creator and the
/// observer and applied the cutover.
pub fn served_source() -> ServedSource {
    use airc_proto::migration::{
        MigrationCertificate, MigrationHistory, MigrationOwner, MigrationPolicy, MigrationProposal,
        MigrationRoster, MigrationSeat, MigrationStanding, MigrationVoter, SuccessorTerms,
    };
    use airc_proto::{MAX_ENVELOPE_VERSION, Observer};

    let f = Enrollment::new();
    let registry = f.registry.clone();
    let creator = f.classic(110);
    let observer = f.classic(111);
    let next = f.classic(112);
    let member = f.classic(113);
    let mut holder = device(b"holder");
    let creator_key = holder
        .add_identity(
            creator.secret.clone(),
            creator.kem.clone(),
            &[f.delegated(&f.owner, &creator)],
            1,
        )
        .unwrap();
    let observer_key = holder
        .add_identity(observer.secret.clone(), observer.kem.clone(), &[], 1)
        .unwrap();
    let source = holder
        .create_channel(
            &creator_key,
            "source",
            &[Observer {
                identity: observer_key.clone(),
                kem_key: observer.keys.encapsulation.clone(),
            }],
            IdemKey([110; 16]),
            1,
        )
        .unwrap();
    holder
        .send(
            &creator_key,
            &source,
            Content::text("Before the recovery"),
            None,
            IdemKey([111; 16]),
            2,
        )
        .unwrap();
    // A second epoch, so that retention can discard the first one's content.
    holder
        .grant(
            &creator_key,
            &source,
            airc_node::MemberAdmission {
                subject: &member.keys.signing,
                kem_key: &member.keys.encapsulation,
                chain: &[],
                role: Role::Writer,
                history: HistoryAccess::Full,
            },
            IdemKey([112; 16]),
            3,
        )
        .unwrap();
    let revoke = holder
        .revoke(
            &creator_key,
            &source,
            &member.keys.signing,
            IdemKey([113; 16]),
            10,
        )
        .unwrap();
    holder
        .pin_owner(f.pin.clone(), std::slice::from_ref(&f.root))
        .unwrap();
    holder
        .pin_owner(f.pin.clone(), &f.recovered(&next))
        .unwrap();

    let history = MigrationHistory::new(
        source.clone(),
        vec![head_of(&holder, &source, &revoke, &registry)],
        &registry,
    )
    .unwrap();
    let policy = MigrationPolicy::new(
        source.clone(),
        2,
        0,
        vec![
            MigrationVoter {
                owner: MigrationOwner::Enrolled(f.pin.clone()),
                authority: next.keys.signing.clone(),
            },
            MigrationVoter {
                owner: MigrationOwner::Legacy(observer_key.clone()),
                authority: observer_key.clone(),
            },
        ],
        &registry,
    )
    .unwrap();
    let pin = holder
        .prepare_migration_policy(&policy.id(&registry).unwrap(), &policy)
        .unwrap()
        .unwrap();
    holder.restore(pin).unwrap();
    let roster = MigrationRoster::group(
        SuccessorTerms {
            name: "Successor".into(),
            nonce: [6; 16],
            max_hops: limits::DEFAULT_MAX_HOPS,
            sub_lifetime_ms: limits::DEFAULT_SUB_LIFETIME_MS,
            max_subs: 0,
        },
        vec![
            MigrationSeat {
                owner: MigrationOwner::Enrolled(f.pin.clone()),
                identity: next.keys.signing.clone(),
                kem_key: next.keys.encapsulation.clone(),
                standing: MigrationStanding::Creator,
            },
            MigrationSeat {
                owner: MigrationOwner::Legacy(observer_key.clone()),
                identity: observer_key.clone(),
                kem_key: observer.keys.encapsulation.clone(),
                standing: MigrationStanding::Observer,
            },
        ],
        &registry,
    )
    .unwrap();
    let proposal = MigrationProposal {
        source: source.clone(),
        policy: policy.id(&registry).unwrap(),
        previous: None,
        acl: vec![revoke],
        history: history.commitment(&registry).unwrap(),
        successor: roster.successor().clone(),
        successor_version: MAX_ENVELOPE_VERSION,
        roster: roster.commitment(&registry).unwrap(),
    };
    let votes = [&next.secret, &observer.secret]
        .map(|secret| {
            proposal
                .endorse(&proposal.policy, &policy, secret, &registry)
                .unwrap()
        })
        .to_vec();
    let certificate = MigrationCertificate::new(proposal, votes).unwrap();
    for record in holder
        .apply_migration(&certificate, &history, &roster, None)
        .unwrap()
    {
        holder.restore(record).unwrap();
    }
    ServedSource {
        f,
        next,
        holder,
        creator_key,
        observer_key,
        observer_secret: observer.secret,
        source,
        policy,
    }
}

/// A device whose only identity is the recovered owner's new key, with the
/// owner's history and the source's policy pinned.
pub fn new_key_device(served: &ServedSource) -> (Node, airc_crypto::PublicKey) {
    let f = &served.f;
    let mut device = device(b"new key device");
    let next_key = device
        .add_identity(served.next.secret.clone(), served.next.kem.clone(), &[], 4)
        .unwrap();
    device
        .pin_owner(f.pin.clone(), std::slice::from_ref(&f.root))
        .unwrap();
    device
        .pin_owner(f.pin.clone(), &f.recovered(&served.next))
        .unwrap();
    let pin = device
        .prepare_migration_policy(&served.policy.id(&f.registry).unwrap(), &served.policy)
        .unwrap()
        .unwrap();
    device.restore(pin).unwrap();
    (device, next_key)
}
