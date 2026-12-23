//! Owner statement files and the endorsements of their signers.
use std::fmt;

use airc_crypto::suites::Classic;
use airc_crypto::{Registry, SecretKey, SeededEntropy};
use airc_proto::Error;
use airc_proto::owner::{
    OwnerEndorsement, OwnerId, OwnerKeys, OwnerRecord, OwnerStatement, RecoveryPolicy,
    VerifiedOwnerHistory,
};
use cucumber::{given, then, when};

use super::Protocol;

#[derive(Debug)]
struct Assembled {
    owner: OwnerId,
    records: Vec<OwnerRecord>,
    history: VerifiedOwnerHistory,
}

pub(super) struct Case {
    statement: OwnerStatement,
    assembled: Option<Assembled>,
}

impl fmt::Debug for Case {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output
            .debug_struct("OwnerStatement")
            .field("statement", &self.statement)
            .finish_non_exhaustive()
    }
}

/// The classic keys of a person, or of `the next key` of the owner.
fn keys(name: &str) -> (SecretKey, OwnerKeys) {
    let registry = Registry::default();
    let suite = registry.get(Classic::ID).unwrap();
    let mut entropy = SeededEntropy::new(format!("owner statement {name}").as_bytes());
    let (secret, signing) = suite.sig_keygen(&mut entropy).unwrap();
    let (_, encapsulation) = suite.kem_keygen(&mut entropy).unwrap();
    let keys = OwnerKeys {
        signing,
        encapsulation,
    };
    (secret, keys)
}

fn enrollment() -> OwnerStatement {
    let registry = Registry::default();
    let recovery = RecoveryPolicy::new(1, vec![keys("Rita").1.signing], &registry).unwrap();
    OwnerStatement::enroll(keys("Olivia").1, recovery, &registry).unwrap()
}

/// The statement as its file gives it back.
fn through_file(statement: &OwnerStatement) -> OwnerStatement {
    let file = statement.to_bytes().unwrap();
    OwnerStatement::from_bytes(&file, &Registry::default()).unwrap()
}

/// A planned rotation, whose file carries the enrollment that it extends,
/// and the endorsement of the owner, for the file formats.
pub(super) fn samples() -> (OwnerStatement, OwnerEndorsement) {
    let registry = Registry::default();
    let enrollment = enrollment();
    let endorsements = ["Olivia", "Rita"].map(|name| endorse(&enrollment, name).unwrap());
    let (_, records, _) = enrollment.assemble(endorsements.into(), &registry).unwrap();
    let rotation = OwnerStatement::rotate(records, keys("the next key").1, &registry).unwrap();
    let endorsement = endorse(&rotation, "Olivia").unwrap();
    (rotation, endorsement)
}

fn endorse(statement: &OwnerStatement, name: &str) -> Result<OwnerEndorsement, Error> {
    statement.endorse(&keys(name).0, &Registry::default())
}

fn case(world: &mut Protocol) -> &mut Case {
    world.owner.as_mut().expect("draft a statement first")
}

#[given("Olivia drafts an enrollment with the recovery key of Rita")]
fn enroll(world: &mut Protocol) {
    world.owner = Some(Box::new(Case {
        statement: enrollment(),
        assembled: None,
    }));
}

#[given("Rita drafts a recovery to the next key and saves it to a file")]
fn recover(world: &mut Protocol) {
    let case = case(world);
    let records = case.assembled.take().expect("enroll first").records;
    let next = keys("the next key").1;
    let recovery = OwnerStatement::recover(records, next, &Registry::default()).unwrap();
    case.statement = through_file(&recovery);
}

#[given(
    regex = r"^(Olivia|Olivia and Rita|Rita and the next key) (?:endorse|endorses) the statement through files$"
)]
#[when(
    regex = r"^(Olivia|Olivia and Rita|Rita and the next key) (?:endorse|endorses) the statement through files$"
)]
fn complete(world: &mut Protocol, signers: String) {
    let case = case(world);
    let statement = through_file(&case.statement);
    let endorsements = signers
        .split(" and ")
        .map(|name| {
            let file = endorse(&statement, name).unwrap().to_bytes().unwrap();
            OwnerEndorsement::from_bytes(&file).unwrap()
        })
        .collect();
    let result =
        statement
            .assemble(endorsements, &Registry::default())
            .map(|(owner, records, history)| {
                case.assembled = Some(Assembled {
                    owner,
                    records,
                    history,
                });
            });
    world.outcome = Some(result);
}

#[when(regex = r"^(Olivia|Mallory) endorses the statement$")]
fn endorse_alone(world: &mut Protocol, name: String) {
    world.outcome = Some(endorse(&case(world).statement, &name).map(drop));
}

#[then("the statement gives a key history of the owner that it names")]
fn completed(world: &mut Protocol) {
    assert_eq!(world.outcome(), &Ok(()));
    let case = case(world);
    let assembled = case.assembled.as_ref().unwrap();
    assert_eq!(assembled.history.owner(), &assembled.owner);
    let registry = Registry::default();
    assert_eq!(case.statement.owner(&registry).unwrap(), assembled.owner);
    // The owner keeps the ID of the enrollment.
    assert_eq!(enrollment().owner(&registry).unwrap(), assembled.owner);
}

#[then(regex = r"^the history has (\d+) records and the next key is active$")]
fn recovered(world: &mut Protocol, records: usize) {
    let assembled = case(world).assembled.as_ref().unwrap();
    assert_eq!(assembled.records.len(), records);
    assert_eq!(assembled.history.keys(), &keys("the next key").1);
}
