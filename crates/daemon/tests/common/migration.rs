//! Shared deterministic electorate and temporary authority state.

use super::{Journal, JournalContents, Keys, Paths, create_state_dir};
use airc_crypto::{OsEntropy, PublicKey, Registry, SecretKey, SeededEntropy, suites::Classic};
use airc_net::PeerId;
use airc_node::Node;
use airc_proto::migration::{MigrationOwner, MigrationPolicy, MigrationProposal, MigrationVoter};
use airc_proto::{ChannelId, IdemKey, MsgId, TransportKind};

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
        let (authority, _) = suite.sig_keygen(&mut entropy).unwrap();
        let (_, legacy) = suite.sig_keygen(&mut entropy).unwrap();
        Self::for_source(MigrationOwner::Legacy(legacy), authority, b"source")
    }

    pub(super) fn for_source(
        owner: MigrationOwner,
        authority: SecretKey,
        source_seed: &[u8],
    ) -> Self {
        let registry = Registry::default();
        let suite = registry.get(authority.suite).unwrap();
        let source = ChannelId::Group(suite.hash(&[source_seed]));
        Self::for_channel(owner, authority, source)
    }

    fn for_channel(owner: MigrationOwner, authority: SecretKey, source: ChannelId) -> Self {
        let registry = Registry::default();
        let suite = registry.get(authority.suite).unwrap();
        let authority_key = suite.sig_public(&authority).unwrap();
        let policy = policy_for_voter(&registry, source.clone(), owner, authority_key);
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

    pub(super) fn replacement_policy(&self, owner: Option<MigrationOwner>) -> MigrationPolicy {
        let (_, key) = self
            .registry
            .get(Classic::ID)
            .unwrap()
            .sig_keygen(&mut SeededEntropy::new(b"other voting authority"))
            .unwrap();
        let owner = owner.unwrap_or_else(|| MigrationOwner::Legacy(key.clone()));
        policy_for_voter(&self.registry, self.proposal.source.clone(), owner, key)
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
        empty_replica(self.registry.clone())
    }
}

fn policy_for_voter(
    registry: &Registry,
    source: ChannelId,
    owner: MigrationOwner,
    authority: PublicKey,
) -> MigrationPolicy {
    MigrationPolicy::new(
        source,
        1,
        0,
        vec![MigrationVoter { owner, authority }],
        registry,
    )
    .unwrap()
}

fn empty_replica(registry: Registry) -> Node {
    Node::new(
        registry,
        PeerId(Vec::new()),
        TransportKind::InMemory,
        Box::new(OsEntropy),
    )
}

pub(super) struct Bootstrap {
    pub(super) keys: Keys,
    pub(super) signer: PublicKey,
}

impl Bootstrap {
    pub(super) fn commit(paths: &Paths) -> (Fixture, Self) {
        let keys = Keys::load(paths, None).unwrap();
        let signer = Keys::public(paths).unwrap().identity;
        let bootstrap = Self { keys, signer };
        let mut node = bootstrap.node();
        let source = node
            .create_channel(&bootstrap.signer, "group", &[], IdemKey([1; 16]), 1)
            .unwrap();
        let fixture = Fixture::for_channel(
            MigrationOwner::Legacy(bootstrap.signer.clone()),
            bootstrap.keys.identity.clone(),
            source,
        );
        let (mut journal, _) = Journal::open(paths).unwrap();
        journal.append(&node.take_stored()).unwrap();
        let lock = node
            .prepare_migration_approval(
                &fixture.policy,
                &bootstrap.signer,
                &bootstrap.keys.identity,
            )
            .unwrap()
            .unwrap();
        journal.append(&[lock]).unwrap();
        // The original node has yet to see the committed lock.
        (fixture, bootstrap)
    }

    pub(super) fn node(&self) -> Node {
        let mut node = empty_replica(Registry::default());
        node.add_identity(self.keys.identity.clone(), self.keys.kem.clone(), &[], 1)
            .unwrap();
        node
    }
}

pub(super) fn restore_journal(mut node: Node, contents: JournalContents) -> Node {
    if let Some(checkpoint) = &contents.checkpoint {
        node.restore_checkpoint(checkpoint).unwrap();
    }
    for record in contents.records {
        node.restore(record).unwrap();
    }
    node
}

pub(super) fn initialized(name: &str) -> (tempfile::TempDir, Paths) {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::at(dir.path().join(name));
    create_state_dir(&paths.dir).unwrap();
    Keys::create(&paths, None).unwrap();
    (dir, paths)
}
