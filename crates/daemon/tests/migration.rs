//! Offline migration features at the authority and journal boundaries.

#[path = "common/migration.rs"]
mod fixture;

use std::fmt;
use std::io::ErrorKind;

use airc_daemon::Error;
use airc_daemon::state::{
    Error as StateError, Journal, Keys, MigrationAuthority, Paths, create_state_dir,
};
use airc_node::Stored;
use airc_proto::migration::{
    AbandonmentSignature, MigrationAbandonment, MigrationCertificate, MigrationId,
    MigrationPolicyId, MigrationProposal, MigrationVote,
};
use cucumber::{World, given, then, when};
use fixture::{Fixture, initialized};

type SignedAbandonment = (MigrationAbandonment, AbandonmentSignature);

#[derive(World)]
#[world(init = Self::new)]
struct Scenario {
    paths: Paths,
    fixture: Fixture,
    authority: Option<MigrationAuthority>,
    open_error: Option<Error>,
    pin: Option<Result<(), Error>>,
    endorsement: Option<(MigrationProposal, Result<MigrationVote, Error>)>,
    first: Option<(MigrationProposal, MigrationVote)>,
    abandonment: Option<Result<SignedAbandonment, Error>>,
    first_abandonment: Option<SignedAbandonment>,
    compacted_wal: Option<(u64, u64)>,
    // Keep the directory until the authority and journal handles close.
    directory: tempfile::TempDir,
}

impl fmt::Debug for Scenario {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Scenario")
            .field("directory", &self.directory.path())
            .field("authority_open", &self.authority.is_some())
            .finish_non_exhaustive()
    }
}

impl Scenario {
    fn new() -> Self {
        let (directory, paths) = initialized("migration");
        Self {
            paths,
            fixture: Fixture::new(),
            authority: None,
            open_error: None,
            pin: None,
            endorsement: None,
            first: None,
            abandonment: None,
            first_abandonment: None,
            compacted_wal: None,
            directory,
        }
    }

    fn open_authority(&self) -> Result<MigrationAuthority, Error> {
        MigrationAuthority::open(&self.paths, self.fixture.registry.clone())
    }

    fn proposals(&self) -> Vec<MigrationId> {
        let fixture = &self.fixture;
        let mut proposals = vec![
            fixture.proposal.id(&fixture.registry).unwrap(),
            fixture.competing().id(&fixture.registry).unwrap(),
        ];
        proposals.sort_unstable();
        proposals
    }
}

#[given("the operator opens the offline authority")]
#[when("the operator opens the offline authority")]
fn open(scenario: &mut Scenario) {
    assert!(
        scenario.authority.is_none(),
        "the authority is already open"
    );
    scenario.authority = Some(scenario.open_authority().unwrap());
}

#[when("the operator closes the offline authority")]
fn close(scenario: &mut Scenario) {
    drop(scenario.authority.take().expect("the authority is open"));
}

#[when("the operator reopens the offline authority")]
fn reopen(scenario: &mut Scenario) {
    drop(scenario.authority.take().expect("the authority is open"));
    scenario.authority = Some(scenario.open_authority().unwrap());
}

#[when("another operator tries to open the same authority")]
fn try_open_again(scenario: &mut Scenario) {
    scenario.open_error = scenario.open_authority().err();
}

#[then("opening is refused because the state directory is in use")]
fn refused_open(scenario: &mut Scenario) {
    let error = scenario.open_error.take().expect("the second open failed");
    assert!(
        matches!(&error, Error::State(StateError::Io { source, .. }) if source.kind() == ErrorKind::AddrInUse),
        "unexpected refusal: {error}"
    );
}

#[given("the operator pins the authenticated policy")]
#[when("the operator pins the authenticated policy")]
fn pin(scenario: &mut Scenario) {
    let fixture = &scenario.fixture;
    scenario
        .authority
        .as_mut()
        .unwrap()
        .pin_policy(&fixture.proposal.policy, &fixture.policy)
        .unwrap();
}

#[when("the operator offers the policy with a different expected digest")]
fn try_pin(scenario: &mut Scenario) {
    let fixture = &scenario.fixture;
    let expected = MigrationPolicyId(fixture.competing().history);
    scenario.pin = Some(
        scenario
            .authority
            .as_mut()
            .unwrap()
            .pin_policy(&expected, &fixture.policy),
    );
}

#[then("the authority refuses to pin the policy because the digest differs")]
fn refused_pin(scenario: &mut Scenario) {
    refused(
        &scenario.pin.take().unwrap().unwrap_err(),
        "untrusted channel migration policy",
    );
}

#[when(regex = r"^the authority tries to endorse the (original|competing) proposal$")]
fn endorse(scenario: &mut Scenario, name: String) {
    let proposal = match name.as_str() {
        "original" => scenario.fixture.proposal.clone(),
        "competing" => scenario.fixture.competing(),
        _ => unreachable!("proposal name matched the step"),
    };
    let vote = scenario
        .authority
        .as_mut()
        .unwrap()
        .endorse(&proposal, &scenario.fixture.authority);
    scenario.endorsement = Some((proposal, vote));
}

#[then("the authority refuses the vote because the policy is not pinned")]
fn unpinned_vote(scenario: &mut Scenario) {
    let (_, vote) = scenario.endorsement.take().unwrap();
    refused(
        &vote.unwrap_err(),
        "channel migration policy is not durably pinned",
    );
}

#[then("the authority refuses the vote because it already chose a proposal")]
fn conflicting_vote(scenario: &mut Scenario) {
    let (_, vote) = scenario.endorsement.take().unwrap();
    refused(
        &vote.unwrap_err(),
        "owner already locked a different channel migration",
    );
}

fn refused(error: &Error, reason: &str) {
    assert!(
        matches!(error, Error::Node(airc_node::Error::Proto(airc_proto::Error::Invalid(actual))) if *actual == reason),
        "expected {reason:?}, got {error}"
    );
}

#[then("the authority signs its first vote")]
fn signed(scenario: &mut Scenario) {
    let (proposal, vote) = scenario.endorsement.take().unwrap();
    let vote = vote.unwrap();
    let fixture = &scenario.fixture;
    let certificate = MigrationCertificate::new(proposal.clone(), vec![vote.clone()]).unwrap();
    assert_eq!(
        certificate
            .verify(&fixture.proposal.policy, &fixture.policy, &fixture.registry)
            .unwrap(),
        proposal.id(&fixture.registry).unwrap()
    );
    assert!(scenario.first.replace((proposal, vote)).is_none());
}

#[then("the authority returns the same vote")]
fn same_vote(scenario: &mut Scenario) {
    let (proposal, vote) = scenario.endorsement.take().unwrap();
    assert_eq!(&(proposal, vote.unwrap()), scenario.first.as_ref().unwrap());
}

#[then("the journal tail holds only the policy pin and first vote lock")]
fn journal_records(scenario: &mut Scenario) {
    let (_, contents) = Journal::open(&scenario.paths).unwrap();
    let (proposal, _) = scenario.first.as_ref().unwrap();
    let id = proposal.id(&scenario.fixture.registry).unwrap();
    assert!(
        matches!(
            contents.records.as_slice(),
            [Stored::MigrationPolicy { policy }, Stored::MigrationVoteLock { source, owner, proposal: locked }]
                if policy == &scenario.fixture.policy
                    && source == &proposal.source
                    && owner == &policy.voters()[0].owner
                    && locked == &id
        ),
        "expected one pin and one lock for the first vote, got {:?}",
        contents.records
    );
}

#[when("the operator checkpoints and compacts the journal")]
fn compact(scenario: &mut Scenario) {
    let (mut journal, contents) = Journal::open(&scenario.paths).unwrap();
    let mut node = scenario.fixture.node();
    if let Some(checkpoint) = &contents.checkpoint {
        node.restore_checkpoint(checkpoint).unwrap();
    }
    for record in contents.records {
        node.restore(record).unwrap();
    }
    journal.checkpoint(&mut node).unwrap();
    let wal = scenario.paths.dir.join("journal.db-wal");
    let before = std::fs::metadata(&wal).unwrap().len();
    journal.compact().unwrap();
    // Closing the last connection can also truncate the WAL.
    let after = match std::fs::metadata(wal) {
        Ok(file) => file.len(),
        Err(error) if error.kind() == ErrorKind::NotFound => 0,
        Err(error) => panic!("read compacted write-ahead log size: {error}"),
    };
    scenario.compacted_wal = Some((before, after));
}

#[then("compaction truncates the write-ahead log")]
fn wal_truncated(scenario: &mut Scenario) {
    let (before, after) = scenario.compacted_wal.take().unwrap();
    assert!(
        before > 0,
        "the checkpoint wrote no WAL bytes before compaction"
    );
    assert_eq!(after, 0, "bytes in the WAL after compacting {before} bytes");
}

#[then("the journal has a checkpoint and an empty tail")]
fn compacted(scenario: &mut Scenario) {
    let (_, contents) = Journal::open(&scenario.paths).unwrap();
    assert!(contents.checkpoint.is_some(), "journal has no checkpoint");
    assert!(contents.records.is_empty(), "{:?}", contents.records);
}

#[when("the operator replaces the journal with a copy")]
fn copy_journal(scenario: &mut Scenario) {
    assert!(
        scenario.authority.is_none(),
        "close the authority before replacing the journal"
    );
    let copy = scenario.paths.dir.join("journal.copy");
    std::fs::copy(scenario.paths.journal(), &copy).unwrap();
    std::fs::rename(copy, scenario.paths.journal()).unwrap();
}

#[then("the authority refuses the vote because signing is held")]
fn held_vote(scenario: &mut Scenario) {
    let (_, vote) = scenario.endorsement.take().unwrap();
    let error = vote.unwrap_err();
    assert!(
        matches!(error, Error::Node(airc_node::Error::SigningHeld)),
        "{error}"
    );
}

#[when("the authority tries to abandon both proposals")]
fn abandon(scenario: &mut Scenario) {
    let proposals = scenario.proposals();
    let fixture = &scenario.fixture;
    scenario.abandonment = Some(scenario.authority.as_mut().unwrap().abandon(
        &fixture.proposal.source,
        proposals,
        &fixture.authority,
    ));
}

#[then("the authority refuses the abandonment because the policy is not pinned")]
fn unpinned_abandonment(scenario: &mut Scenario) {
    refused(
        &scenario.abandonment.take().unwrap().unwrap_err(),
        "channel migration policy is not durably pinned",
    );
}

#[then("the authority signs the abandonment of both proposals")]
fn abandoned(scenario: &mut Scenario) {
    let (abandonment, signature) = scenario.abandonment.take().unwrap().unwrap();
    assert_eq!(abandonment.abandoned(), scenario.proposals());
    assert_eq!(abandonment.source(), &scenario.fixture.proposal.source);
    assert_eq!(abandonment.policy(), &scenario.fixture.proposal.policy);
    let (proposal, vote) = scenario.first.as_ref().unwrap();
    assert_eq!(signature.position(), vote.position());
    assert_eq!(
        signature.locked(),
        Some(&proposal.id(&scenario.fixture.registry).unwrap())
    );
    assert!(
        scenario
            .first_abandonment
            .replace((abandonment, signature))
            .is_none()
    );
}

#[then("the authority refuses the vote because the proposal was abandoned")]
fn abandoned_vote(scenario: &mut Scenario) {
    let (_, vote) = scenario.endorsement.take().unwrap();
    refused(&vote.unwrap_err(), "the migration proposal was abandoned");
}

#[then("the journal tail holds the abandonment of both proposals")]
fn journal_abandonment(scenario: &mut Scenario) {
    let (_, contents) = Journal::open(&scenario.paths).unwrap();
    let fixture = &scenario.fixture;
    let proposals = scenario.proposals();
    assert!(
        contents.records.iter().any(|record| matches!(
            record,
            Stored::MigrationAbandonment { source, owner, abandoned }
                if source == &fixture.proposal.source
                    && owner == &fixture.policy.voters()[0].owner
                    && abandoned == &proposals
        )),
        "expected a journal record for both proposals, got {:?}",
        contents.records
    );
}

#[then("the authority returns the same abandonment and signature")]
fn same_abandonment(scenario: &mut Scenario) {
    let abandonment = scenario.abandonment.take().unwrap().unwrap();
    assert_eq!(&abandonment, scenario.first_abandonment.as_ref().unwrap());
}

#[test]
fn scenarios() {
    cucumber::Features::<Scenario>::new(
        "AIRC_DAEMON_SCENARIO",
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/migration"),
    )
    .run_blocking();
}
