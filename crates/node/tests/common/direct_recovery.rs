//! Signed direct-channel recovery fixtures shared by native tests and features.

use airc_crypto::{PublicKey, SecretKey};
use airc_node::Node;
use airc_proto::migration::{
    MigrationBootstrap, MigrationCertificate, MigrationHistory, MigrationOwner, MigrationPolicy,
    MigrationProposal, MigrationRoster, MigrationSeat, MigrationStanding, MigrationVoter,
};
use airc_proto::owner::{OwnerId, OwnerKeys};
use airc_proto::{ChannelId, Content, IdemKey, MAX_ENVELOPE_VERSION, MsgId};

use super::{Enrollment, Identity, certify, device, head_of, settle};

/// Two enrolled owners with messages in their original direct channel.
pub struct DirectCase {
    /// Alice's replica holds her original device key and can install the recovered key.
    pub alice: Node,
    /// Ben holds the other replica and keeps his original key.
    pub ben: Node,
    /// The direct channel derived from the original keys.
    pub source: ChannelId,
    /// Alice's original signing key.
    pub original_alice: PublicKey,
    /// Ben's signing key.
    pub ben_key: PublicKey,
    /// The keys that Alice's owner installs during recovery.
    pub replacement: Identity,
    /// The original messages in send order, and the cut heads for their authors.
    pub source_ids: [MsgId; 2],
    alice_owner: Enrollment,
    ben_owner: Enrollment,
}

/// A direct cutover signed by both original owners.
pub struct DirectCutover {
    /// The two owners' endorsements of the final cutover proposal.
    pub certificate: MigrationCertificate,
    /// The source log heads covered by the cutover.
    pub history: MigrationHistory,
    /// The recovered identity and its direct peer seated as parties.
    pub roster: MigrationRoster,
    /// The original owners' approval of the first migration policy.
    pub bootstrap: MigrationBootstrap,
}

impl DirectCase {
    /// Creates the source and synchronizes both messages into each replica.
    pub fn new(first: &str, reply: &str) -> Self {
        let alice_owner = Enrollment::new();
        let ben_owner = Enrollment::with_seeds(11, [12, 13]);
        let replacement = alice_owner.classic(100);
        let mut alice = device(b"alice device");
        let mut ben = device(b"ben device");
        let original_alice = alice
            .add_identity(
                alice_owner.owner.secret.clone(),
                alice_owner.owner.kem.clone(),
                &[],
                1,
            )
            .unwrap();
        let ben_key = ben
            .add_identity(
                ben_owner.owner.secret.clone(),
                ben_owner.owner.kem.clone(),
                &[],
                1,
            )
            .unwrap();
        for node in [&mut alice, &mut ben] {
            for owner in [&alice_owner, &ben_owner] {
                node.pin_owner(owner.pin.clone(), std::slice::from_ref(&owner.root))
                    .unwrap();
            }
        }
        let (source, first) = alice
            .dm(
                &original_alice,
                &ben_key,
                Some(&ben_owner.owner.keys.encapsulation),
                Content::text(first),
                IdemKey([1; 16]),
                2,
            )
            .unwrap();
        settle(&mut [&mut alice, &mut ben], 3);
        let reply = ben
            .send(
                &ben_key,
                &source,
                Content::text(reply),
                None,
                IdemKey([2; 16]),
                3,
            )
            .unwrap();
        settle(&mut [&mut alice, &mut ben], 3);
        Self {
            alice,
            ben,
            source,
            original_alice,
            ben_key,
            replacement,
            source_ids: [first, reply],
            alice_owner,
            ben_owner,
        }
    }

    /// Pins Alice's recovered authority on both replicas and adds her new key.
    pub fn recover_alice(&mut self) {
        let recovered = self.alice_owner.recovered(&self.replacement);
        for node in [&mut self.alice, &mut self.ben] {
            assert!(
                node.pin_owner(self.alice_owner.pin.clone(), &recovered)
                    .unwrap()
            );
        }
        assert_eq!(
            self.alice
                .add_identity(
                    self.replacement.secret.clone(),
                    self.replacement.kem.clone(),
                    &[],
                    4,
                )
                .unwrap(),
            self.replacement.keys.signing
        );
    }

    /// The ordinary direct channel of Alice's recovered key and Ben's key.
    pub fn successor(&self) -> ChannelId {
        ChannelId::direct(
            &self.replacement.keys.signing,
            &self.ben_key,
            &self.alice_owner.registry,
        )
        .unwrap()
    }

    /// Both owners approve the first policy and certify the source cut.
    pub fn certify_cutover(&mut self) -> DirectCutover {
        let a = &self.alice_owner;
        let b = &self.ben_owner;
        let registry = &a.registry;
        let history = MigrationHistory::new(
            self.source.clone(),
            self.source_ids
                .iter()
                .map(|id| head_of(&self.alice, &self.source, id, registry))
                .collect(),
            registry,
        )
        .unwrap();
        let policy = MigrationPolicy::new(
            self.source.clone(),
            2,
            0,
            vec![
                MigrationVoter {
                    owner: MigrationOwner::Enrolled(a.pin.clone()),
                    authority: self.replacement.keys.signing.clone(),
                },
                MigrationVoter {
                    owner: MigrationOwner::Enrolled(b.pin.clone()),
                    authority: self.ben_key.clone(),
                },
            ],
            registry,
        )
        .unwrap();
        let approve = |node: &mut Node, anchor: &PublicKey, secret: &SecretKey| {
            let lock = node
                .prepare_migration_approval(&policy, anchor, secret)
                .unwrap()
                .unwrap();
            node.restore(lock).unwrap();
            node.endorse_migration_bootstrap(&policy, anchor, secret)
                .unwrap()
        };
        let approvals = vec![
            approve(
                &mut self.alice,
                &self.original_alice,
                &self.replacement.secret,
            ),
            approve(&mut self.ben, &self.ben_key, &b.owner.secret),
        ];
        let bootstrap = MigrationBootstrap::new(policy.clone(), approvals).unwrap();
        let party = |owner: &OwnerId, keys: &OwnerKeys| MigrationSeat {
            owner: MigrationOwner::Enrolled(owner.clone()),
            identity: keys.signing.clone(),
            kem_key: keys.encapsulation.clone(),
            standing: MigrationStanding::Party,
        };
        let roster = MigrationRoster::direct(
            vec![
                party(&a.pin, &self.replacement.keys),
                party(&b.pin, &b.owner.keys),
            ],
            registry,
        )
        .unwrap();
        let proposal = MigrationProposal {
            source: self.source.clone(),
            policy: policy.id(registry).unwrap(),
            previous: None,
            acl: vec![],
            history: history.commitment(registry).unwrap(),
            successor: roster.successor().clone(),
            successor_version: MAX_ENVELOPE_VERSION,
            roster: roster.commitment(registry).unwrap(),
        };
        let certificate = certify(
            proposal,
            &policy,
            [&self.replacement.secret, &b.owner.secret],
            registry,
        );
        DirectCutover {
            certificate,
            history,
            roster,
            bootstrap,
        }
    }

    /// Opens the successor with Alice's recovered key and sends its first message.
    pub fn open_successor(&mut self, text: &str, now_ms: u64) -> (ChannelId, MsgId) {
        self.alice
            .dm(
                &self.replacement.keys.signing,
                &self.ben_key,
                Some(&self.ben_owner.owner.keys.encapsulation),
                Content::text(text),
                IdemKey([4; 16]),
                now_ms,
            )
            .unwrap()
    }

    /// Delivers the source history keys from Ben to Alice's recovered key.
    pub fn deliver_history(&mut self, now_ms: u64) -> Vec<MsgId> {
        self.ben
            .deliver_history(
                &self.ben_key,
                &self.source,
                &self.replacement.keys.signing,
                now_ms,
            )
            .unwrap()
    }

    /// Synchronizes the two replicas at the supplied time.
    pub fn synchronize(&mut self, now_ms: u64) {
        settle(&mut [&mut self.alice, &mut self.ben], now_ms);
    }
}
