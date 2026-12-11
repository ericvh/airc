//! Offline migration features at the authority and journal boundaries.

mod common;
#[path = "common/migration.rs"]
mod fixture;
#[path = "common/owner_history.rs"]
mod owner_history;

use std::fmt;
use std::io::ErrorKind;

use airc_api::{
    api::{Request, SigningRelease, Status},
    client,
};
use airc_daemon::Error;
use airc_daemon::state::{
    Error as StateError, Journal, JournalContents, Keys, MigrationAuthority, Paths,
    create_state_dir,
};
use airc_node::{HoldReason, Node, Stored};
use airc_proto::migration::{
    AbandonmentSignature, MigrationAbandonment, MigrationBootstrap, MigrationCertificate,
    MigrationId, MigrationOwner, MigrationPolicy, MigrationPolicyId, MigrationProposal,
    MigrationUnlock, MigrationVote,
};
use airc_proto::owner::{OwnerId, OwnerRecord};
use cucumber::{World, given, then, when};
use fixture::{Bootstrap, Fixture, initialized, restore_journal};
use owner_history::{configure, enroll};

type SignedAbandonment = (MigrationAbandonment, AbandonmentSignature);

#[derive(World)]
#[world(init = Self::new)]
struct Scenario {
    paths: Paths,
    fixture: Fixture,
    owner_history: Option<(OwnerId, [OwnerRecord; 2])>,
    bootstrap: Option<Bootstrap>,
    replica: Option<Box<Node>>,
    authority: Option<MigrationAuthority>,
    open_error: Option<Error>,
    signing_release: Option<SigningRelease>,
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
        let (directory, paths) = initialized(common::directory("airc-migration-"), "voter");
        Self {
            paths,
            fixture: Fixture::new(),
            owner_history: None,
            bootstrap: None,
            replica: None,
            authority: None,
            open_error: None,
            signing_release: None,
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

    fn node(&self) -> Node {
        match &self.bootstrap {
            Some(bootstrap) => bootstrap.node(),
            None => self.fixture.node(),
        }
    }

    fn replacement_policy(&self) -> MigrationPolicy {
        let owner = self
            .bootstrap
            .as_ref()
            .map(|bootstrap| MigrationOwner::Legacy(bootstrap.signer.clone()));
        self.fixture.replacement_policy(owner)
    }

    fn second_source(&self) -> Fixture {
        Fixture::for_source(
            self.fixture.policy.voters()[0].owner.clone(),
            self.fixture.authority.clone(),
            b"second voting source",
        )
    }

    fn first_vote_lock(&self) -> Stored {
        let (proposal, _) = self.first.as_ref().unwrap();
        Stored::MigrationVoteLock {
            source: proposal.source.clone(),
            owner: self.fixture.policy.voters()[0].owner.clone(),
            proposal: proposal.id(&self.fixture.registry).unwrap(),
        }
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

#[given("the operator pins the authenticated original policy")]
#[when("the operator pins the authenticated original policy")]
fn pin(scenario: &mut Scenario) {
    try_pin_original(scenario);
    scenario.pin.take().unwrap().unwrap();
}

#[when("the operator tries to pin the authenticated original policy")]
fn try_pin_original(scenario: &mut Scenario) {
    let fixture = &scenario.fixture;
    scenario.pin = Some(
        scenario
            .authority
            .as_mut()
            .unwrap()
            .pin_policy(&fixture.proposal.policy, &fixture.policy),
    );
}

#[given("the operator pins an authenticated policy for a second source")]
fn pin_second_source(scenario: &mut Scenario) {
    let second = scenario.second_source();
    assert_ne!(second.proposal.source, scenario.fixture.proposal.source);
    scenario
        .authority
        .as_mut()
        .unwrap()
        .pin_policy(&second.proposal.policy, &second.policy)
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

#[when("the operator tries to pin a different authenticated policy for the same source")]
fn try_pin_replacement(scenario: &mut Scenario) {
    let fixture = &scenario.fixture;
    let replacement = scenario.replacement_policy();
    let digest = replacement.id(&fixture.registry).unwrap();
    assert_ne!(digest, fixture.proposal.policy);
    scenario.pin = Some(
        scenario
            .authority
            .as_mut()
            .unwrap()
            .pin_policy(&digest, &replacement),
    );
}

#[then("the authority refuses to replace the pinned policy")]
fn refused_replacement(scenario: &mut Scenario) {
    refused(
        &scenario.pin.take().unwrap().unwrap_err(),
        "conflicting channel migration policy",
    );
}

#[then("the authority holds the original policy")]
fn original_policy(scenario: &mut Scenario) {
    if let Some(result) = scenario.pin.take() {
        result.unwrap();
    }
    let fixture = &scenario.fixture;
    assert_eq!(
        scenario
            .authority
            .as_ref()
            .unwrap()
            .policy(&fixture.proposal.source),
        Some(&fixture.policy),
    );
}

#[given("the source replica has committed a bootstrap approval lock for the original policy")]
fn commit_bootstrap_lock(scenario: &mut Scenario) {
    let (fixture, bootstrap) = Bootstrap::commit(&scenario.paths);
    scenario.fixture = fixture;
    scenario.bootstrap = Some(bootstrap);
}

#[when("the replica reopens its journal")]
fn reopen_replica(scenario: &mut Scenario) {
    let (_, contents) = Journal::open(&scenario.paths).unwrap();
    scenario.replica = Some(Box::new(restore_journal(scenario.node(), contents)));
}

#[then("the original bootstrap policy can still be approved")]
fn approve_original(scenario: &mut Scenario) {
    let bootstrap = scenario.bootstrap.as_ref().unwrap();
    let fixture = &scenario.fixture;
    let approval = scenario
        .replica
        .as_ref()
        .unwrap()
        .endorse_migration_bootstrap(&fixture.policy, &bootstrap.signer, &bootstrap.keys.identity)
        .unwrap();
    let evidence = MigrationBootstrap::new(fixture.policy.clone(), vec![approval]).unwrap();
    assert_eq!(
        evidence
            .verify(
                &[(&bootstrap.signer, &bootstrap.signer)].into(),
                &fixture.registry
            )
            .unwrap(),
        fixture.proposal.policy,
    );
}

#[then("the replica refuses the replacement because it locks the original bootstrap policy")]
fn refuse_bootstrap_approval(scenario: &mut Scenario) {
    let candidate = scenario.replacement_policy();
    let bootstrap = scenario.bootstrap.as_ref().unwrap();
    let error = scenario
        .replica
        .as_mut()
        .unwrap()
        .prepare_migration_approval(&candidate, &bootstrap.signer, &bootstrap.keys.identity)
        .unwrap_err();
    refused(
        &Error::Node(error),
        "source already locked a different migration bootstrap",
    );
}

#[then("the authority refuses a policy that conflicts with the bootstrap lock")]
fn refused_bootstrap_pin(scenario: &mut Scenario) {
    refused(
        &scenario.pin.take().unwrap().unwrap_err(),
        "migration policy conflicts with the bootstrap lock",
    );
}

#[given("the voter's enrolled owner is in the authority's configuration")]
fn enrolled_voter(scenario: &mut Scenario) {
    let (owner, records) = enroll(&scenario.paths);
    configure(&scenario.paths, &owner, &records[..1], &[], &[]);
    let keys = Keys::load(&scenario.paths, None).unwrap();
    scenario.fixture = Fixture::for_source(
        MigrationOwner::Enrolled(owner.clone()),
        keys.identity,
        b"recovered owner's source",
    );
    scenario.owner_history = Some((owner, records));
}

#[when("the operator records the owner's recovery in the configuration")]
fn record_recovery(scenario: &mut Scenario) {
    assert!(scenario.authority.is_none());
    let (owner, records) = scenario.owner_history.as_ref().unwrap();
    configure(&scenario.paths, owner, records, &[], &[]);
}

#[when("the operator removes the owner contact configuration")]
fn remove_configuration(scenario: &mut Scenario) {
    assert!(scenario.authority.is_none());
    std::fs::remove_file(scenario.paths.dir.join("owner-contacts.yaml")).unwrap();
}

#[when(
    regex = r"^the authority tries to endorse the (original|competing|second source's) proposal$"
)]
fn endorse(scenario: &mut Scenario, name: String) {
    let proposal = match name.as_str() {
        "original" => scenario.fixture.proposal.clone(),
        "competing" => scenario.fixture.competing(),
        "second source's" => scenario.second_source().proposal,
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

#[then("the authority refuses the retired voting key")]
fn retired_voter(scenario: &mut Scenario) {
    let (_, vote) = scenario.endorsement.take().unwrap();
    let error = vote.unwrap_err();
    assert!(
        matches!(error, Error::Node(airc_node::Error::UnavailableSigner)),
        "{error}"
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
    assert_eq!(
        contents.records,
        [
            Stored::MigrationPolicy {
                policy: scenario.fixture.policy.clone(),
            },
            scenario.first_vote_lock(),
        ],
    );
}

#[then("the journal tail holds just the original vote lock")]
fn only_first_lock(scenario: &mut Scenario) {
    let (_, contents) = Journal::open(&scenario.paths).unwrap();
    let locks = contents
        .records
        .into_iter()
        .filter(|record| matches!(record, Stored::MigrationVoteLock { .. }))
        .collect::<Vec<_>>();
    assert_eq!(locks, [scenario.first_vote_lock()]);
}

#[when("the operator checkpoints and compacts the journal")]
fn compact(scenario: &mut Scenario) {
    let (mut journal, contents) = Journal::open(&scenario.paths).unwrap();
    let mut node = restore_journal(scenario.node(), contents);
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

#[when("the operator replaces the journal with a copy at the same path")]
fn copy_journal(scenario: &mut Scenario) {
    assert!(
        scenario.authority.is_none(),
        "close the authority before replacing the journal"
    );
    let copy = scenario.paths.dir.join("journal.copy");
    std::fs::copy(scenario.paths.journal(), &copy).unwrap();
    std::fs::rename(copy, scenario.paths.journal()).unwrap();
}

#[when("a signing hold is recorded in the journal")]
fn journal_hold(scenario: &mut Scenario) {
    assert!(scenario.authority.is_none());
    let mut node = scenario.fixture.node();
    node.hold_signing(HoldReason::OlderJournal, [], 1);
    let (mut journal, _) = Journal::open(&scenario.paths).unwrap();
    journal.append(&node.take_stored()).unwrap();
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

#[then("the authority refuses to replace its recorded vote")]
fn refuses_held_replacement(scenario: &mut Scenario) {
    let (_, vote) = scenario.endorsement.take().unwrap();
    let error = vote.unwrap_err();
    if !matches!(error, Error::Node(airc_node::Error::SigningHeld)) {
        refused(&error, "owner already locked a different channel migration");
    }
}

#[when("the owner releases the whole signing hold through the daemon")]
async fn release_signing(scenario: &mut Scenario) {
    assert!(scenario.authority.is_none());
    let daemon = common::Daemon::start(&scenario.paths).await;
    let status = client::call(&scenario.paths, &Request::Status)
        .await
        .unwrap();
    let status: Status = serde_json::from_value(status).unwrap();
    assert!(
        status.signing_hold.is_some(),
        "daemon opens with the offline hold"
    );
    let released = client::call(&scenario.paths, &Request::SigningRelease { channel: None })
        .await
        .unwrap();
    scenario.signing_release = Some(serde_json::from_value(released).unwrap());
    daemon.stop().await;
}

#[then("the daemon reports that the whole hold ended")]
fn signing_released(scenario: &mut Scenario) {
    assert!(scenario.signing_release.take().unwrap().ended);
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
    let locked = scenario.first.as_ref().map(|(proposal, vote)| {
        assert_eq!(signature.position(), vote.position());
        proposal.id(&scenario.fixture.registry).unwrap()
    });
    assert_eq!(
        signature.position(),
        0,
        "the only voter holds position zero"
    );
    assert_eq!(signature.locked(), locked.as_ref());
    let unlock = MigrationUnlock::new(abandonment.clone(), vec![signature.clone()]).unwrap();
    let fixture = &scenario.fixture;
    let verified = unlock.verify(&fixture.proposal.policy, &fixture.policy, &fixture.registry);
    if locked.is_some() {
        // A valid signature with a declared vote is enough to prevent a one-voter unlock.
        assert_eq!(
            verified,
            Err(airc_proto::Error::Invalid(
                "an abandoned migration proposal may already have its threshold of votes",
            )),
        );
    } else {
        verified.unwrap();
    }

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

#[tokio::test]
async fn scenarios() {
    cucumber::Features::<Scenario>::new("AIRC_DAEMON_SCENARIO", FEATURES)
        .run()
        .await;
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/migration");
cucumber::step_usage_test!(Scenario, FEATURES);
