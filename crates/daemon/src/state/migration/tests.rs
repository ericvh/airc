use super::*;
use crate::state::{Error as StateError, Paths, create_state_dir};
use airc_crypto::{OsEntropy, SeededEntropy, suites::Classic};
use airc_net::PeerId;
use airc_proto::migration::{MigrationCertificate, MigrationOwner, MigrationVoter};
use airc_proto::{ChannelId, MsgId, TransportKind};

struct Fixture {
    registry: Registry,
    policy: MigrationPolicy,
    proposal: MigrationProposal,
    authority: SecretKey,
}

impl Fixture {
    fn new() -> Self {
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

    fn competing(&self) -> MigrationProposal {
        MigrationProposal {
            history: self
                .registry
                .get(Classic::ID)
                .unwrap()
                .hash(&[b"competing history"]),
            ..self.proposal.clone()
        }
    }

    fn pin_record(&self, node: &mut Node) -> Stored {
        node.prepare_migration_policy(&self.proposal.policy, &self.policy)
            .unwrap()
            .unwrap()
    }

    fn node(&self) -> Node {
        Node::new(
            self.registry.clone(),
            PeerId(Vec::new()),
            TransportKind::InMemory,
            Box::new(OsEntropy),
        )
    }
}

fn initialized(name: &str) -> (tempfile::TempDir, Paths) {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::at(dir.path().join(name));
    create_state_dir(&paths.dir).unwrap();
    Keys::create(&paths, None).unwrap();
    (dir, paths)
}

#[test]
fn migration_vote_is_unavailable_until_durable_replay() {
    let f = Fixture::new();
    let mut node = f.node();
    assert!(
        node.prepare_migration_vote(&f.proposal, &f.authority)
            .is_err()
    );

    let pin = f.pin_record(&mut node);
    assert!(
        node.prepare_migration_vote(&f.proposal, &f.authority)
            .is_err()
    );
    assert!(node.checkpoint().is_err());
    node.restore(pin).unwrap();

    let record = node
        .prepare_migration_vote(&f.proposal, &f.authority)
        .unwrap()
        .unwrap();
    assert_eq!(
        node.prepare_migration_vote(&f.proposal, &f.authority)
            .unwrap(),
        Some(record.clone())
    );
    assert!(node.endorse_migration(&f.proposal, &f.authority).is_err());
    assert!(
        node.prepare_migration_vote(&f.competing(), &f.authority)
            .is_err()
    );
    assert!(node.checkpoint().is_err());

    // Replay after append confirms the lock. Both replay and endorsement
    // can be retried without changing the first decision.
    node.restore(record.clone()).unwrap();
    node.restore(record).unwrap();
    assert!(
        node.prepare_migration_vote(&f.proposal, &f.authority)
            .unwrap()
            .is_none()
    );
    let vote = node.endorse_migration(&f.proposal, &f.authority).unwrap();
    let certificate = MigrationCertificate::new(f.proposal.clone(), vec![vote]).unwrap();
    assert_eq!(
        node.verify_migration_certificate(&certificate).unwrap(),
        f.proposal.id(&f.registry).unwrap()
    );
    assert!(
        node.endorse_migration(&f.competing(), &f.authority)
            .is_err()
    );
}

#[test]
fn offline_migration_votes_survive_restart_and_compaction() {
    let (_directory, paths) = initialized("migration");
    let f = Fixture::new();
    let mut authority = MigrationAuthority::open(&paths, f.registry.clone()).unwrap();
    let competing_pin = airc_proto::migration::MigrationPolicyId(f.competing().history);
    assert!(authority.pin_policy(&competing_pin, &f.policy).is_err());
    assert!(authority.endorse(&f.proposal, &f.authority).is_err());
    assert!(matches!(
        MigrationAuthority::open(&paths, f.registry.clone()),
        Err(Error::State(StateError::Io { source, .. })) if source.kind() == std::io::ErrorKind::AddrInUse
    ));

    authority.pin_policy(&f.proposal.policy, &f.policy).unwrap();
    authority.pin_policy(&f.proposal.policy, &f.policy).unwrap();
    let vote = authority.endorse(&f.proposal, &f.authority).unwrap();
    drop(authority);

    {
        let mut restarted = MigrationAuthority::open(&paths, f.registry.clone()).unwrap();
        assert!(restarted.endorse(&f.competing(), &f.authority).is_err());
        let retried = restarted.endorse(&f.proposal, &f.authority).unwrap();
        assert_eq!(retried, vote);
    }

    let (mut journal, contents) = Journal::open(&paths).unwrap();
    assert_eq!(contents.records.len(), 2);
    let mut full_node = f.node();
    let blank = full_node.checkpoint().unwrap();
    for record in contents.records {
        full_node.restore(record).unwrap();
    }
    assert!(full_node.restore_checkpoint(&blank).is_err());
    journal.checkpoint(&mut full_node).unwrap();
    journal.compact().unwrap();
    drop(journal);

    let mut restarted = MigrationAuthority::open(&paths, f.registry.clone()).unwrap();
    assert!(restarted.endorse(&f.competing(), &f.authority).is_err());
    assert_eq!(restarted.endorse(&f.proposal, &f.authority).unwrap(), vote);
}

#[test]
fn a_trusted_migration_policy_cannot_be_replaced() {
    let f = Fixture::new();
    let (_, replacement_key) = f
        .registry
        .get(Classic::ID)
        .unwrap()
        .sig_keygen(&mut SeededEntropy::new(b"other voting authority"))
        .unwrap();
    let mut node = f.node();
    let initial = f.pin_record(&mut node);
    let replacement = MigrationPolicy::new(
        f.proposal.source.clone(),
        1,
        0,
        vec![MigrationVoter {
            owner: MigrationOwner::Legacy(replacement_key.clone()),
            authority: replacement_key,
        }],
        &f.registry,
    )
    .unwrap();
    let pin = replacement.id(&f.registry).unwrap();
    assert_ne!(pin, f.proposal.policy);
    assert!(node.prepare_migration_policy(&pin, &replacement).is_err());
    node.restore(initial).unwrap();
    assert!(node.prepare_migration_policy(&pin, &replacement).is_err());
    assert!(
        node.restore(Stored::MigrationPolicy {
            policy: replacement
        })
        .is_err()
    );
}

#[test]
fn migration_bootstrap_lock_survives_journal_replay_and_compaction() {
    let (_directory, paths) = initialized("migration-bootstrap");
    let f = Fixture::new();
    let suite = f.registry.get(Classic::ID).unwrap();
    let mut entropy = SeededEntropy::new(b"original group owner");
    let (secret, owner) = suite.sig_keygen(&mut entropy).unwrap();
    let (kem, _) = suite.kem_keygen(&mut entropy).unwrap();
    let make_node = || {
        let mut node = f.node();
        node.add_identity(secret.clone(), kem.clone(), &[], 1)
            .unwrap();
        node
    };
    let mut node = make_node();
    let source = node
        .create_channel(&owner, "group", &[], airc_proto::IdemKey([1; 16]), 1)
        .unwrap();
    let policy = |authority| {
        MigrationPolicy::new(
            source.clone(),
            1,
            0,
            vec![MigrationVoter {
                owner: MigrationOwner::Legacy(owner.clone()),
                authority,
            }],
            &f.registry,
        )
        .unwrap()
    };
    let (_, alternate) = suite.sig_keygen(&mut entropy).unwrap();
    let first = policy(owner.clone());
    let second = policy(alternate);
    let (mut journal, _) = Journal::open(&paths).unwrap();
    journal.append(&node.take_stored()).unwrap();
    let lock = node
        .prepare_migration_approval(&first, &owner, &secret)
        .unwrap()
        .unwrap();
    journal.append(&[lock]).unwrap();
    // Replay confirms the commit even if the original node did not observe it.
    drop(journal);
    drop(node);

    let (mut journal, contents) = Journal::open(&paths).unwrap();
    let mut restarted = make_node();
    for record in contents.records {
        restarted.restore(record).unwrap();
    }
    restarted
        .endorse_migration_bootstrap(&first, &owner, &secret)
        .unwrap();
    assert!(
        restarted
            .prepare_migration_approval(&second, &owner, &secret)
            .is_err()
    );
    assert!(restarted.checkpoint_at_version(6).is_err());
    journal.checkpoint(&mut restarted).unwrap();
    journal.compact().unwrap();
    drop(journal);

    let mut offline = MigrationAuthority::open(&paths, f.registry.clone()).unwrap();
    assert!(
        offline
            .pin_policy(&second.id(&f.registry).unwrap(), &second)
            .is_err()
    );
    offline
        .pin_policy(&first.id(&f.registry).unwrap(), &first)
        .unwrap();
}

#[test]
fn a_signing_hold_refuses_a_new_vote_lock_and_keeps_an_existing_one() {
    use airc_node::HoldReason;

    let f = Fixture::new();
    let mut node = f.node();
    let pin = f.pin_record(&mut node);
    node.restore(pin).unwrap();
    node.hold_signing(HoldReason::Moved, [], 1);
    assert_eq!(
        node.prepare_migration_vote(&f.proposal, &f.authority),
        Err(airc_node::Error::SigningHeld)
    );
    node.release_signing(None);
    let record = node
        .prepare_migration_vote(&f.proposal, &f.authority)
        .unwrap()
        .unwrap();
    node.restore(record).unwrap();

    // The lock the store holds decides: the same proposal can be signed
    // again under a hold, another cannot be.
    node.hold_signing(HoldReason::Moved, [], 2);
    assert!(
        node.prepare_migration_vote(&f.proposal, &f.authority)
            .unwrap()
            .is_none()
    );
    node.endorse_migration(&f.proposal, &f.authority).unwrap();
    assert!(
        node.prepare_migration_vote(&f.competing(), &f.authority)
            .is_err()
    );
}

#[cfg(unix)]
#[test]
fn an_offline_authority_whose_journal_is_another_file_holds_new_votes() {
    let (_directory, paths) = initialized("migration-moved");
    let f = Fixture::new();
    {
        let mut authority = MigrationAuthority::open(&paths, f.registry.clone()).unwrap();
        authority.pin_policy(&f.proposal.policy, &f.policy).unwrap();
    }
    // The state directory is restored from a copy: a new journal file.
    let copy = paths.dir.join("journal.copy");
    std::fs::copy(paths.journal(), &copy).unwrap();
    std::fs::rename(&copy, paths.journal()).unwrap();
    {
        let mut authority = MigrationAuthority::open(&paths, f.registry.clone()).unwrap();
        assert!(matches!(
            authority.endorse(&f.proposal, &f.authority),
            Err(Error::Node(airc_node::Error::SigningHeld))
        ));
    }
    // The hold is journaled: it stays after the next open.
    let mut authority = MigrationAuthority::open(&paths, f.registry.clone()).unwrap();
    assert!(matches!(
        authority.endorse(&f.proposal, &f.authority),
        Err(Error::Node(airc_node::Error::SigningHeld))
    ));
}

#[test]
fn an_offline_abandonment_survives_restart_and_compaction() {
    let (_directory, paths) = initialized("abandonment");
    let f = Fixture::new();
    let mut authority = MigrationAuthority::open(&paths, f.registry.clone()).unwrap();
    let source = f.proposal.source.clone();
    let ids = vec![
        f.proposal.id(&f.registry).unwrap(),
        f.competing().id(&f.registry).unwrap(),
    ];
    // Without a pin there is no electorate to abandon for.
    assert!(
        authority
            .abandon(&source, ids.clone(), &f.authority)
            .is_err()
    );
    authority.pin_policy(&f.proposal.policy, &f.policy).unwrap();
    authority.endorse(&f.proposal, &f.authority).unwrap();
    let (abandonment, signature) = authority
        .abandon(&source, ids.clone(), &f.authority)
        .unwrap();
    assert_eq!(abandonment.abandoned().len(), 2);
    // The abandoned proposals take no vote, not even the one voted for.
    assert!(authority.endorse(&f.proposal, &f.authority).is_err());
    assert!(authority.endorse(&f.competing(), &f.authority).is_err());
    drop(authority);

    let (mut journal, contents) = Journal::open(&paths).unwrap();
    assert!(contents.records.iter().any(|record| matches!(
        record,
        Stored::MigrationAbandonment { abandoned, .. } if abandoned.len() == 2
    )));
    let mut full_node = f.node();
    for record in contents.records {
        full_node.restore(record).unwrap();
    }
    journal.checkpoint(&mut full_node).unwrap();
    journal.compact().unwrap();
    drop(journal);

    let mut restarted = MigrationAuthority::open(&paths, f.registry.clone()).unwrap();
    assert!(restarted.endorse(&f.competing(), &f.authority).is_err());
    // Signing the same abandonment again commits nothing new and gives the
    // same signature.
    let (_, again) = restarted.abandon(&source, ids, &f.authority).unwrap();
    assert_eq!(again, signature);
}
