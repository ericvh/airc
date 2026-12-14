//! Nodes, envelopes, and retry keys shared by unit tests and benchmarks.

use airc_crypto::{PublicKey, Registry, SecretKey, SeededEntropy, suites::Classic};
use airc_node::Node;
use airc_proto::lifecycle::{ArchiveBoundary, LifecycleStatement};
use airc_proto::{ChannelId, IdemKey};

/// A signed envelope derived from `seed`; the journal does not look inside.
pub fn envelope(seed: u8) -> airc_proto::Signed<airc_proto::Envelope> {
    use airc_proto::{AclOp, Body, Envelope, Genesis, MsgId};
    let registry = Registry::default();
    let suite = registry.get(Classic::ID).unwrap();
    let (secret, public) = suite.sig_keygen(&mut SeededEntropy::new(&[seed])).unwrap();
    let (_, kem) = suite.kem_keygen(&mut SeededEntropy::new(&[seed])).unwrap();
    let genesis = Genesis {
        suite: Classic::ID,
        creator: public.clone(),
        creator_kem: kem,
        creator_chain: Vec::new(),
        name: "x".to_owned(),
        nonce: [seed; 16],
        observers: Vec::new(),
        max_hops: 8,
        sub_lifetime_ms: airc_proto::limits::DEFAULT_SUB_LIFETIME_MS,
        max_subs: airc_proto::limits::DEFAULT_MAX_SUBS,
    };
    let channel = genesis.channel_id(&registry).unwrap();
    Envelope {
        auth: vec![MsgId(channel.digest().clone())],
        ..Envelope::new(channel, public, 0, None, Body::Acl(AclOp::Leave))
    }
    .seal(&secret, &registry)
    .unwrap()
}

/// A node holding the Classic identity derived from `seed`.
pub fn seeded_node(seed: &[u8]) -> (Node, PublicKey) {
    let registry = Registry::default();
    let suite = registry.get(Classic::ID).unwrap();
    let (secret, _) = suite.sig_keygen(&mut SeededEntropy::new(seed)).unwrap();
    let (kem, _) = suite.kem_keygen(&mut SeededEntropy::new(seed)).unwrap();
    let mut node = Node::new(
        registry,
        airc_net::PeerId(seed.to_vec()),
        airc_proto::TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"node")),
    );
    let me = node.add_identity(secret, kem, &[], 1).unwrap();
    (node, me)
}

/// The retry key numbered `n`.
pub fn retry_key(n: u64) -> IdemKey {
    let mut key = [0u8; 16];
    key[..8].copy_from_slice(&n.to_le_bytes());
    IdemKey(key)
}

/// Owner deletion proof for a group whose genesis is still queued.
pub fn deletion_proof(node: &Node, channel: &ChannelId, secret: &SecretKey) -> Vec<u8> {
    let statement = LifecycleStatement::delete(channel.clone(), node.registry()).unwrap();
    lifecycle_proof(node, secret, statement, None)
}

/// Owner archive proof for a group whose genesis is still queued.
pub fn archive_proof(node: &mut Node, channel: &ChannelId, secret: &SecretKey) -> Vec<u8> {
    let preview = node.preview_archive(channel).unwrap();
    let statement = preview.statement(false).unwrap().clone();
    lifecycle_proof(node, secret, statement, Some(preview.boundary().clone()))
}

fn lifecycle_proof(
    node: &Node,
    secret: &SecretKey,
    statement: LifecycleStatement,
    boundary: Option<ArchiveBoundary>,
) -> Vec<u8> {
    use airc_proto::lifecycle::{
        LifecycleApprover, LifecycleAuthorityHead, LifecycleEvidence, LifecycleProof,
    };
    use airc_proto::{AclOp, Body, Envelope};

    let registry = node.registry();
    let genesis_entry = node
        .pending_records()
        .iter()
        .find_map(|record| {
            let signed = record.envelope()?;
            let envelope = Envelope::open(signed, registry).ok()?.envelope;
            (envelope.channel == *statement.channel()).then_some(signed)
        })
        .unwrap();
    let Body::Acl(AclOp::Create(genesis, _)) = Envelope::open(genesis_entry, registry)
        .unwrap()
        .envelope
        .body
    else {
        panic!("expected the group genesis")
    };
    let approval = statement
        .endorse(
            LifecycleApprover::CreatingOwner,
            LifecycleAuthorityHead::Genesis,
            secret,
            registry,
        )
        .unwrap();
    LifecycleProof::new(
        statement,
        LifecycleEvidence {
            genesis,
            boundary,
            approvals: vec![approval],
            seat_transfers: Vec::new(),
            owner_history: Vec::new(),
        },
        registry,
    )
    .unwrap()
    .to_bytes(registry)
    .unwrap()
}

/// Minimum journal tail length for a periodic checkpoint in driver scenarios.
pub const CHECKPOINT_INTERVAL: usize = crate::journal::CHECKPOINT_INTERVAL;
/// Divisor used to size a periodic checkpoint interval for a large replica.
pub const CHECKPOINT_FRACTION: usize = crate::journal::CHECKPOINT_FRACTION;
