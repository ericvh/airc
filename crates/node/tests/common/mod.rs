//! Fixtures shared by the node's test targets: identities and owner
//! enrollments, nodes, sync between nodes without a simulated network,
//! reading, migration steps, and benchmark timing.

#![allow(dead_code, reason = "each test target uses a subset")]

pub mod bench;
pub mod direct_recovery;
pub mod gherkin;
pub mod served_source;

use airc_crypto::{KemSecretKey, PublicKey, Registry, SecretKey, SeededEntropy, SuiteId, suites};
use airc_net::{Datagram, PeerId};
use airc_node::{Item, Node, Stored};
use airc_proto::migration::{
    MigrationBootstrap, MigrationCertificate, MigrationHead, MigrationHistory, MigrationPolicy,
    MigrationProposal, MigrationRoster,
};
use airc_proto::owner::{
    OwnerChange, OwnerId, OwnerKeys, OwnerLink, OwnerRecord, RecoveryLink, RecoveryPolicy,
    VerifiedOwnerHistory,
};
use airc_proto::{
    Body, ChannelId, ChannelScope, Delegation, MsgId, ParticipantKind, Signed, TransportKind,
};

/// A signing and a KEM key pair of one suite.
pub struct Identity {
    pub secret: SecretKey,
    pub kem: KemSecretKey,
    pub keys: OwnerKeys,
}

impl Identity {
    /// Both key pairs drawn in turn from one entropy stream seeded with
    /// `seed`.
    pub fn from_seed(registry: &Registry, suite: SuiteId, seed: u8) -> Self {
        let suite = registry.get(suite).unwrap();
        let mut entropy = SeededEntropy::new(&[seed; 32]);
        let (secret, signing) = suite.sig_keygen(&mut entropy).unwrap();
        let (kem, encapsulation) = suite.kem_keygen(&mut entropy).unwrap();
        Self {
            secret,
            kem,
            keys: OwnerKeys {
                signing,
                encapsulation,
            },
        }
    }

    /// The signing key pair seeded with `seed` and the KEM key pair seeded
    /// with `kem {seed}`.
    pub fn named(registry: &Registry, suite: SuiteId, seed: &str) -> Self {
        let suite = registry.get(suite).unwrap();
        let (secret, signing) = suite
            .sig_keygen(&mut SeededEntropy::new(seed.as_bytes()))
            .unwrap();
        let (kem, encapsulation) = suite
            .kem_keygen(&mut SeededEntropy::new(format!("kem {seed}").as_bytes()))
            .unwrap();
        Self {
            secret,
            kem,
            keys: OwnerKeys {
                signing,
                encapsulation,
            },
        }
    }
}

/// An owner enrolled with a recovery policy of two offline keys, both
/// required.
pub struct Enrollment {
    pub registry: Registry,
    pub owner: Identity,
    pub offline: [Identity; 2],
    pub pin: OwnerId,
    pub root: OwnerRecord,
}

impl Enrollment {
    pub fn new() -> Self {
        Self::with_seeds(1, [2, 3])
    }

    /// An enrollment whose owner and recovery keys derive from `owner` and
    /// `offline`.
    pub fn with_seeds(owner: u8, offline: [u8; 2]) -> Self {
        let registry = Registry::default();
        let owner = Identity::from_seed(&registry, suites::Classic::ID, owner);
        let offline = offline.map(|seed| Identity::from_seed(&registry, suites::Classic::ID, seed));
        let keys = owner.keys.clone();
        let recovery = RecoveryPolicy::new(
            2,
            offline.iter().map(|key| key.keys.signing.clone()).collect(),
            &registry,
        )
        .unwrap();
        let change = OwnerChange::Enroll { keys, recovery };
        let pin = change.enrollment_id(&registry).unwrap();
        let root = sign(&change, [&owner, &offline[0], &offline[1]], &registry);
        Self {
            registry,
            owner,
            offline,
            pin,
            root,
        }
    }

    pub fn classic(&self, seed: u8) -> Identity {
        Identity::from_seed(&self.registry, suites::Classic::ID, seed)
    }

    pub fn verify(&self, suffix: &[OwnerRecord]) -> airc_proto::Result<VerifiedOwnerHistory> {
        let mut path = vec![self.root.clone()];
        path.extend_from_slice(suffix);
        VerifiedOwnerHistory::verify(&self.pin, &path, &self.registry)
    }

    pub fn rotation(
        &self,
        history: &VerifiedOwnerHistory,
        former: &Identity,
        next: &Identity,
    ) -> OwnerRecord {
        sign(
            &OwnerChange::Rotate {
                link: link(history),
                replacement: next.keys.clone(),
            },
            [former, next],
            &self.registry,
        )
    }

    pub fn recovery(&self, history: &VerifiedOwnerHistory, next: &Identity) -> OwnerChange {
        OwnerChange::Recover {
            link: link(history),
            authority: authority(history),
            replacement: next.keys.clone(),
        }
    }

    pub fn delegated(&self, issuer: &Identity, subject: &Identity) -> Signed<Delegation> {
        let link = Delegation {
            issuer: issuer.keys.signing.clone(),
            subject: subject.keys.signing.clone(),
            kind: ParticipantKind::Human,
            may_delegate: true,
            channels: ChannelScope::Any,
            not_before_ms: 0,
            not_after_ms: None,
            sub: false,
        };
        Signed::seal(&link, &issuer.secret, &self.registry).unwrap()
    }

    pub fn recovered(&self, next: &Identity) -> [OwnerRecord; 2] {
        let proof = self.recovery(&self.verify(&[]).unwrap(), next);
        [
            self.root.clone(),
            sign(
                &proof,
                [&self.offline[0], &self.offline[1], next],
                &self.registry,
            ),
        ]
    }
}

/// The record of `change` endorsed by `signers`.
pub fn sign<'a>(
    change: &OwnerChange,
    signers: impl IntoIterator<Item = &'a Identity>,
    registry: &Registry,
) -> OwnerRecord {
    let endorsements = signers
        .into_iter()
        .map(|key| change.endorse(&key.secret, registry).unwrap())
        .collect();
    OwnerRecord::new(change, endorsements).unwrap()
}

/// The position of a transition that extends `history`.
pub fn link(history: &VerifiedOwnerHistory) -> OwnerLink {
    OwnerLink {
        owner: history.owner().clone(),
        previous: history.records().last().unwrap().clone(),
        sequence: history.records().len() as u64,
        current: history.keys().clone(),
    }
}

/// The recovery position of a transition that extends `history`.
pub fn authority(history: &VerifiedOwnerHistory) -> RecoveryLink {
    RecoveryLink {
        previous: history.authority().last().unwrap().clone(),
        sequence: history.authority().len() as u64,
    }
}

/// A node at `endpoint` whose entropy derives from `seed`.
pub fn node(registry: Registry, endpoint: &[u8], seed: &[u8]) -> Node {
    Node::new(
        registry,
        PeerId(endpoint.to_vec()),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(seed)),
    )
}

pub fn contact_replica() -> Node {
    replica_at(b"contact replica")
}

/// A replica at `endpoint` with the entropy of [`contact_replica`].
pub fn replica_at(endpoint: &[u8]) -> Node {
    node(Registry::default(), endpoint, b"contact replica")
}

/// A replica at `endpoint` whose entropy also derives from it.
pub fn device(endpoint: &[u8]) -> Node {
    node(Registry::default(), endpoint, endpoint)
}

/// A device holding one identity derived from `identity`.
pub fn device_with(endpoint: &[u8], identity: Identity) -> (Node, PublicKey) {
    let mut node = device(endpoint);
    let key = node
        .add_identity(identity.secret, identity.kem, &[], 1)
        .unwrap();
    (node, key)
}

/// Runs sync rounds between every pair of `nodes` until no datagram is left.
pub fn settle(nodes: &mut [&mut Node], now_ms: u64) {
    for _ in 0..6 {
        for i in 0..nodes.len() {
            for j in 0..nodes.len() {
                if i != j {
                    let to = nodes[j].peer_id().clone();
                    nodes[i].sync(&to, now_ms).unwrap();
                }
            }
        }
        for _ in 0..200 {
            let datagrams: Vec<Datagram> = nodes.iter_mut().flat_map(|n| n.take_outbox()).collect();
            if datagrams.is_empty() {
                break;
            }
            for datagram in datagrams {
                if let Some(node) = nodes.iter_mut().find(|n| *n.peer_id() == datagram.to) {
                    node.handle(&datagram, now_ms);
                }
            }
        }
    }
}

/// The chat texts among `items`, in order.
pub fn chat_texts(items: Vec<Item>) -> Vec<String> {
    items
        .into_iter()
        .filter_map(|item| match item.body {
            Body::Chat { content, .. } => Some(content.text),
            _ => None,
        })
        .collect()
}

/// Chat texts `me` reads, or nothing when it cannot read the channel.
pub fn readable(node: &mut Node, me: &PublicKey, channel: &ChannelId) -> Vec<String> {
    node.read(me, channel, 0, usize::MAX)
        .map_or_else(|_| Vec::new(), chat_texts)
}

/// The position of held entry `id` as a cutover boundary names it.
pub fn head_of(node: &Node, channel: &ChannelId, id: &MsgId, registry: &Registry) -> MigrationHead {
    let envelope = airc_proto::Envelope::open(&node.export(channel, id).unwrap(), registry)
        .unwrap()
        .envelope;
    MigrationHead {
        author: envelope.author,
        seq: envelope.seq,
        id: id.clone(),
    }
}

/// Pins `policy` on `node` and returns the record restored.
pub fn pin_policy(node: &mut Node, policy: &MigrationPolicy, registry: &Registry) -> Stored {
    let expected = policy.id(registry).unwrap();
    let record = node
        .prepare_migration_policy(&expected, policy)
        .unwrap()
        .unwrap();
    node.restore(record.clone()).unwrap();
    record
}

/// `proposal` certified by the votes of `voters` under `policy`.
pub fn certify<'a>(
    proposal: MigrationProposal,
    policy: &MigrationPolicy,
    voters: impl IntoIterator<Item = &'a SecretKey>,
    registry: &Registry,
) -> MigrationCertificate {
    let votes = voters
        .into_iter()
        .map(|secret| {
            proposal
                .endorse(&proposal.policy, policy, secret, registry)
                .unwrap()
        })
        .collect();
    MigrationCertificate::new(proposal, votes).unwrap()
}

/// Applies a certified cutover on `node` and restores what it records.
pub fn apply(
    node: &mut Node,
    certificate: &MigrationCertificate,
    history: &MigrationHistory,
    roster: &MigrationRoster,
    bootstrap: Option<&MigrationBootstrap>,
) {
    for record in node
        .apply_migration(certificate, history, roster, bootstrap)
        .unwrap()
    {
        node.restore(record).unwrap();
    }
}
