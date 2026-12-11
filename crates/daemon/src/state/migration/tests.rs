use super::*;
use crate::state::create_state_dir;
use airc_crypto::{SeededEntropy, suites::Classic};
use airc_proto::migration::{MigrationCertificate, MigrationOwner, MigrationVoter};

#[path = "../../../tests/common/migration.rs"]
mod fixture;
use fixture::{Fixture, initialized};

impl Fixture {
    fn pin_record(&self, node: &mut Node) -> Stored {
        node.prepare_migration_policy(&self.proposal.policy, &self.policy)
            .unwrap()
            .unwrap()
    }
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
fn a_full_node_cannot_replace_replayed_authority_locks_with_a_blank_checkpoint() {
    let fixture = Fixture::new();
    let mut node = fixture.node();
    let blank = node.checkpoint().unwrap();
    fixture.node().restore_checkpoint(&blank).unwrap();
    let pin = fixture.pin_record(&mut node);
    node.restore(pin).unwrap();
    let vote = node
        .prepare_migration_vote(&fixture.proposal, &fixture.authority)
        .unwrap()
        .unwrap();
    node.restore(vote).unwrap();

    assert_eq!(
        node.restore_checkpoint(&blank),
        Err(airc_proto::Error::Invalid("cannot replace current migration authority state").into())
    );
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
