//! Shared deterministic electorate and temporary authority state.

use super::{Keys, Paths, create_state_dir};
use airc_crypto::{OsEntropy, Registry, SecretKey, SeededEntropy, suites::Classic};
use airc_net::PeerId;
use airc_node::Node;
use airc_proto::migration::{MigrationOwner, MigrationPolicy, MigrationProposal, MigrationVoter};
use airc_proto::{ChannelId, MsgId, TransportKind};

pub(super) struct Fixture {
    pub(super) registry: Registry,
    pub(super) policy: MigrationPolicy,
    pub(super) proposal: MigrationProposal,
    pub(super) authority: SecretKey,
}

impl Fixture {
    pub(super) fn new() -> Self {
        let registry = Registry::default();
        let suite = registry.get(Classic::ID).unwrap();
        let mut entropy = SeededEntropy::new(b"offline cutover");
        let (authority, authority_key) = suite.sig_keygen(&mut entropy).unwrap();
        let (_, legacy) = suite.sig_keygen(&mut entropy).unwrap();
        let source = ChannelId::Group(suite.hash(&[b"source"]));
        let policy = MigrationPolicy::new(
            source.clone(),
            1,
            0,
            vec![MigrationVoter {
                owner: MigrationOwner::Legacy(legacy),
                authority: authority_key,
            }],
            &registry,
        )
        .unwrap();
        let proposal = MigrationProposal {
            source,
            policy: policy.id(&registry).unwrap(),
            previous: None,
            acl: vec![MsgId(suite.hash(&[b"source acl"]))],
            history: suite.hash(&[b"accepted history"]),
            successor: ChannelId::Group(suite.hash(&[b"successor"])),
            successor_version: airc_proto::MAX_ENVELOPE_VERSION,
            roster: suite.hash(&[b"successor roster"]),
        };
        Self {
            registry,
            policy,
            proposal,
            authority,
        }
    }

    pub(super) fn competing(&self) -> MigrationProposal {
        MigrationProposal {
            history: self
                .registry
                .get(Classic::ID)
                .unwrap()
                .hash(&[b"competing history"]),
            ..self.proposal.clone()
        }
    }

    pub(super) fn node(&self) -> Node {
        Node::new(
            self.registry.clone(),
            PeerId(Vec::new()),
            TransportKind::InMemory,
            Box::new(OsEntropy),
        )
    }
}

pub(super) fn initialized(name: &str) -> (tempfile::TempDir, Paths) {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::at(dir.path().join(name));
    create_state_dir(&paths.dir).unwrap();
    Keys::create(&paths, None).unwrap();
    (dir, paths)
}
