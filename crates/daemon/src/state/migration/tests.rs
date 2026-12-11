use super::*;
use crate::state::{JournalContents, create_state_dir};

use airc_proto::migration::MigrationCertificate;

#[path = "../../../tests/common/migration.rs"]
mod fixture;
use fixture::{Bootstrap, Fixture, initialized, restore_journal};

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
fn a_pending_pin_and_record_replay_refuse_a_replacement_policy() {
    let f = Fixture::new();
    let mut node = f.node();
    let initial = f.pin_record(&mut node);
    let replacement = f.replacement_policy(None);
    let pin = replacement.id(&f.registry).unwrap();
    assert_ne!(pin, f.proposal.policy);
    assert!(node.prepare_migration_policy(&pin, &replacement).is_err());
    node.restore(initial).unwrap();
    assert!(
        node.restore(Stored::MigrationPolicy {
            policy: replacement
        })
        .is_err()
    );
}

#[test]
fn checkpoint_version_six_refuses_a_replayed_bootstrap_lock() {
    let (_directory, paths) = initialized("migration-bootstrap");
    let (_, bootstrap) = Bootstrap::commit(&paths);
    let (_, contents) = Journal::open(&paths).unwrap();
    let restarted = restore_journal(bootstrap.node(), contents);
    assert_eq!(
        restarted.checkpoint_at_version(6).err(),
        Some(airc_proto::Error::Invalid("version 6 cannot store bootstrap locks").into()),
    );
    restarted.checkpoint_at_version(7).unwrap();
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
