//! Offline migration features at the authority and journal boundaries.

mod common;
#[path = "common/migration.rs"]
mod fixture;
#[path = "common/owner_history.rs"]
mod owner_history;

use std::fmt;
use std::io::ErrorKind;

use airc_api::api::{Request, SigningRelease, op};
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
    // On the heap, as the replica: a scenario moves through many frames.
    authority: Option<Box<MigrationAuthority>>,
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

    fn journal(&self) -> JournalContents {
        Journal::open(&self.paths).unwrap().1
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
fn open(s: &mut Scenario) {
    assert!(s.authority.is_none(), "the authority is already open");
    s.authority = Some(Box::new(s.open_authority().unwrap()));
}

#[when("the operator closes the offline authority")]
fn close(s: &mut Scenario) {
    drop(s.authority.take().expect("the authority is open"));
}

#[when("another operator tries to open the same authority")]
fn try_open_again(s: &mut Scenario) {
    s.open_error = s.open_authority().err();
}

#[then("opening is refused because the state directory is in use")]
fn refused_open(s: &mut Scenario) {
    let error = s.open_error.take().expect("the second open failed");
    assert!(
        matches!(&error, Error::State(StateError::Io { source, .. }) if source.kind() == ErrorKind::AddrInUse),
        "unexpected refusal: {error}"
    );
}

#[given(
    regex = r"^the operator pins (the authenticated original policy|an authenticated policy for a second source)$"
)]
fn pin(s: &mut Scenario, source: String) {
    let second;
    let fixture = if source == "an authenticated policy for a second source" {
        second = s.second_source();
        assert_ne!(second.proposal.source, s.fixture.proposal.source);
        &second
    } else {
        &s.fixture
    };
    s.authority
        .as_mut()
        .unwrap()
        .pin_policy(&fixture.proposal.policy, &fixture.policy)
        .unwrap();
}

#[when(
    regex = r"^the operator tries to pin (the authenticated original policy|the original policy with a different expected digest|a different authenticated policy for the same source)$"
)]
fn attempt_pin(s: &mut Scenario, offer: String) {
    let f = &s.fixture;
    let replacement;
    let digest;
    let (expected, policy) = match offer.as_str() {
        "the authenticated original policy" => (&f.proposal.policy, &f.policy),
        "the original policy with a different expected digest" => {
            digest = MigrationPolicyId(f.competing().history);
            (&digest, &f.policy)
        }
        _ => {
            replacement = s.replacement_policy();
            digest = replacement.id(&f.registry).unwrap();
            assert_ne!(digest, f.proposal.policy);
            (&digest, &replacement)
        }
    };
    s.pin = Some(s.authority.as_mut().unwrap().pin_policy(expected, policy));
}

#[then("the authority holds the original policy")]
fn original_policy(s: &mut Scenario) {
    if let Some(result) = s.pin.take() {
        result.unwrap();
    }
    let fixture = &s.fixture;
    assert_eq!(
        s.authority
            .as_ref()
            .unwrap()
            .policy(&fixture.proposal.source),
        Some(&fixture.policy),
    );
}

#[given("the source replica has committed a bootstrap approval lock for the original policy")]
fn commit_bootstrap_lock(s: &mut Scenario) {
    let (fixture, bootstrap) = Bootstrap::commit(&s.paths);
    s.fixture = fixture;
    s.bootstrap = Some(bootstrap);
}

#[when("the replica reopens its journal")]
fn reopen_replica(s: &mut Scenario) {
    let contents = s.journal();
    s.replica = Some(Box::new(restore_journal(s.node(), contents)));
}

#[then("the original bootstrap policy can still be approved")]
fn approve_original(s: &mut Scenario) {
    let bootstrap = s.bootstrap.as_ref().unwrap();
    let fixture = &s.fixture;
    let approval = s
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
fn refuse_bootstrap_approval(s: &mut Scenario) {
    let candidate = s.replacement_policy();
    let bootstrap = s.bootstrap.as_ref().unwrap();
    let error = s
        .replica
        .as_mut()
        .unwrap()
        .prepare_migration_approval(&candidate, &bootstrap.signer, &bootstrap.keys.identity)
        .unwrap_err();
    assert_eq!(
        error,
        airc_proto::Error::Invalid("source already locked a different migration bootstrap").into()
    );
}

#[given("the voter's enrolled owner is in the authority's configuration")]
fn enrolled_voter(s: &mut Scenario) {
    let (owner, records) = enroll(&s.paths);
    configure(&s.paths, &owner, &records[..1], &[], &[]);
    let keys = Keys::load(&s.paths, None).unwrap();
    s.fixture = Fixture::for_source(
        MigrationOwner::Enrolled(owner.clone()),
        keys.identity,
        b"recovered owner's source",
    );
    s.owner_history = Some((owner, records));
}

#[when("the operator records the owner's recovery in the configuration")]
fn record_recovery(s: &mut Scenario) {
    assert!(s.authority.is_none());
    let (owner, records) = s.owner_history.as_ref().unwrap();
    configure(&s.paths, owner, records, &[], &[]);
}

#[when("the operator removes the owner contact configuration")]
fn remove_configuration(s: &mut Scenario) {
    assert!(s.authority.is_none());
    std::fs::remove_file(s.paths.dir.join("owner-contacts.yaml")).unwrap();
}

#[when(
    regex = r"^the authority tries to endorse the (original|competing|second source's) proposal$"
)]
fn endorse(s: &mut Scenario, name: String) {
    let proposal = match name.as_str() {
        "original" => s.fixture.proposal.clone(),
        "competing" => s.fixture.competing(),
        "second source's" => s.second_source().proposal,
        _ => unreachable!("proposal name matched the step"),
    };
    let vote = s
        .authority
        .as_mut()
        .unwrap()
        .endorse(&proposal, &s.fixture.authority);
    s.endorsement = Some((proposal, vote));
}

#[then(regex = r"^the authority refuses the (pin|vote|abandonment) because (.+)$")]
fn refusal(s: &mut Scenario, operation: String, reason: String) {
    use airc_node::Error::{SigningHeld, UnavailableSigner};
    let error = match operation.as_str() {
        "pin" => s.pin.take().unwrap().unwrap_err(),
        "vote" => s.endorsement.take().unwrap().1.unwrap_err(),
        "abandonment" => s.abandonment.take().unwrap().unwrap_err(),
        _ => unreachable!(),
    };
    let Error::Node(actual) = error else {
        panic!("{operation}: {error}")
    };
    use airc_proto::Error::Invalid;
    let conflict = Invalid("owner already locked a different channel migration");
    let expected = match (operation.as_str(), reason.as_str()) {
        ("pin", "the digest differs") => Invalid("untrusted channel migration policy").into(),
        ("pin", "a different policy is pinned") => {
            Invalid("conflicting channel migration policy").into()
        }
        ("pin", "the policy conflicts with the bootstrap lock") => {
            Invalid("migration policy conflicts with the bootstrap lock").into()
        }
        ("vote" | "abandonment", "the policy is not pinned") => {
            Invalid("channel migration policy is not durably pinned").into()
        }
        ("vote", "it already chose a proposal") => conflict.into(),
        ("vote", "the proposal was abandoned") => {
            Invalid("the migration proposal was abandoned").into()
        }
        ("vote", "the voting key is retired") => UnavailableSigner,
        ("vote", "signing is held") => SigningHeld,
        ("vote", "it would replace a vote during a signing hold") => {
            assert!(
                actual == SigningHeld || actual == conflict.into(),
                "{reason}: {actual}"
            );
            return;
        }
        _ => panic!("unknown {operation} refusal: {reason}"),
    };
    assert_eq!(actual, expected, "{operation}: {reason}");
}

#[then(regex = r"^the authority returns (its first|the same) signed vote$")]
fn signed(s: &mut Scenario, which: String) {
    let (proposal, vote) = s.endorsement.take().unwrap();
    let vote = vote.unwrap();
    if which == "the same" {
        assert_eq!(&(proposal, vote), s.first.as_ref().unwrap());
        return;
    }
    let f = &s.fixture;
    let certificate = MigrationCertificate::new(proposal.clone(), vec![vote.clone()]).unwrap();
    let verified = certificate
        .verify(&f.proposal.policy, &f.policy, &f.registry)
        .unwrap();
    assert_eq!(verified, proposal.id(&f.registry).unwrap());
    assert!(s.first.replace((proposal, vote)).is_none());
}

#[then(regex = r"^the journal tail contains exactly these (records|vote locks) in order$")]
fn journal_records(s: &mut Scenario, scope: String, #[step] step: &cucumber::gherkin::Step) {
    let mut actual = s.journal().records;
    if scope == "vote locks" {
        actual.retain(|record| matches!(record, Stored::MigrationVoteLock { .. }));
    }
    let expected: Vec<_> = cucumber::arguments::rows(step, ["record"])
        .map(|[record]| match record.as_str() {
            "original policy pin" if scope == "records" => Stored::MigrationPolicy {
                policy: s.fixture.policy.clone(),
            },
            "first vote lock" => s.first_vote_lock(),
            _ => panic!("invalid {scope} entry: {record}"),
        })
        .collect();
    assert_eq!(actual, expected);
}

#[when("the operator checkpoints and compacts the journal")]
fn compact(s: &mut Scenario) {
    let (mut journal, contents) = Journal::open(&s.paths).unwrap();
    let mut node = restore_journal(s.node(), contents);
    journal.checkpoint(&mut node).unwrap();
    let wal = s.paths.dir.join("journal.db-wal");
    let before = std::fs::metadata(&wal).unwrap().len();
    journal.compact().unwrap();
    // Closing the last connection can also truncate the WAL.
    let after = match std::fs::metadata(wal) {
        Ok(file) => file.len(),
        Err(error) if error.kind() == ErrorKind::NotFound => 0,
        Err(error) => panic!("read compacted write-ahead log size: {error}"),
    };
    s.compacted_wal = Some((before, after));
}

#[then("compaction truncates the write-ahead log")]
fn wal_truncated(s: &mut Scenario) {
    let (before, after) = s.compacted_wal.take().unwrap();
    assert!(
        before > 0,
        "the checkpoint wrote no WAL bytes before compaction"
    );
    assert_eq!(after, 0, "bytes in the WAL after compacting {before} bytes");
}

#[then("the journal has a checkpoint and an empty tail")]
fn compacted(s: &mut Scenario) {
    let contents = s.journal();
    assert!(contents.checkpoint.is_some(), "journal has no checkpoint");
    assert!(contents.records.is_empty(), "{:?}", contents.records);
}

#[when("the operator replaces the journal with a copy at the same path")]
fn copy_journal(s: &mut Scenario) {
    assert!(
        s.authority.is_none(),
        "close the authority before replacing the journal"
    );
    let copy = s.paths.dir.join("journal.copy");
    std::fs::copy(s.paths.journal(), &copy).unwrap();
    std::fs::rename(copy, s.paths.journal()).unwrap();
}

#[when("a signing hold is recorded in the journal")]
fn journal_hold(s: &mut Scenario) {
    assert!(s.authority.is_none());
    let mut node = s.fixture.node();
    node.hold_signing(HoldReason::OlderJournal, [], 1);
    let (mut journal, _) = Journal::open(&s.paths).unwrap();
    journal.append(&node.take_stored()).unwrap();
}

#[when("the owner releases the whole signing hold through the daemon")]
async fn release_signing(s: &mut Scenario) {
    assert!(s.authority.is_none());
    let daemon = common::Daemon::start(&s.paths).await;
    assert!(
        daemon.status().await.signing_hold.is_some(),
        "daemon opens with the offline hold"
    );
    s.signing_release = Some(
        daemon
            .request(Request::SigningRelease(op::SigningRelease {
                channel: None,
            }))
            .await,
    );
    daemon.stop().await;
}

#[then("the daemon reports that the whole hold ended")]
fn signing_released(s: &mut Scenario) {
    assert!(s.signing_release.take().unwrap().ended);
}

#[when("the authority tries to abandon both proposals")]
fn abandon(s: &mut Scenario) {
    let proposals = s.proposals();
    let fixture = &s.fixture;
    s.abandonment = Some(s.authority.as_mut().unwrap().abandon(
        &fixture.proposal.source,
        proposals,
        &fixture.authority,
    ));
}

#[then(
    regex = r"^the authority returns (its first|the same) signed abandonment of both proposals$"
)]
fn abandoned(s: &mut Scenario, which: String) {
    let decision = s.abandonment.take().unwrap().unwrap();
    if which == "the same" {
        assert_eq!(&decision, s.first_abandonment.as_ref().unwrap());
        return;
    }
    let (abandonment, signature) = decision;
    assert_eq!(abandonment.abandoned(), s.proposals());
    assert_eq!(abandonment.source(), &s.fixture.proposal.source);
    assert_eq!(abandonment.policy(), &s.fixture.proposal.policy);
    let locked = s.first.as_ref().map(|(proposal, vote)| {
        assert_eq!(signature.position(), vote.position());
        proposal.id(&s.fixture.registry).unwrap()
    });
    assert_eq!(
        signature.position(),
        0,
        "the only voter holds position zero"
    );
    assert_eq!(signature.locked(), locked.as_ref());
    let unlock = MigrationUnlock::new(abandonment.clone(), vec![signature.clone()]).unwrap();
    let fixture = &s.fixture;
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
        s.first_abandonment
            .replace((abandonment, signature))
            .is_none()
    );
}

#[then("the journal tail holds the abandonment of both proposals")]
fn journal_abandonment(s: &mut Scenario) {
    let contents = s.journal();
    let fixture = &s.fixture;
    let record = Stored::MigrationAbandonment {
        source: fixture.proposal.source.clone(),
        owner: fixture.policy.voters()[0].owner.clone(),
        abandoned: s.proposals(),
    };
    assert!(
        contents.records.contains(&record),
        "expected {record:?} in {:?}",
        contents.records
    );
}

#[tokio::test]
async fn scenarios() {
    cucumber::Features::<Scenario>::new("AIRC_DAEMON_SCENARIO", FEATURES)
        .run()
        .await;
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/migration");
cucumber::step_usage_test!(Scenario, FEATURES);
