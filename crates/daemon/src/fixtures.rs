//! Nodes, envelopes, and retry keys shared by unit tests and benchmarks.

use airc_crypto::{PublicKey, Registry, SeededEntropy, suites::Classic};
use airc_node::Node;
use airc_proto::IdemKey;

/// A signed envelope derived from `seed`; the journal does not look inside.
pub(crate) fn envelope(seed: u8) -> airc_proto::Signed<airc_proto::Envelope> {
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
pub(crate) fn seeded_node(seed: &[u8]) -> (Node, PublicKey) {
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
pub(crate) fn retry_key(n: u64) -> IdemKey {
    let mut key = [0u8; 16];
    key[..8].copy_from_slice(&n.to_le_bytes());
    IdemKey(key)
}
