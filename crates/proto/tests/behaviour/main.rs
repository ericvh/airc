//! Executable features of the protocol crate, in `tests/features/`: the
//! runner, the scenario state, and the steps.
//!
//! The bindings use the public interface. A body is written the way an
//! author writes it: a membership operation and an encrypted body are
//! signed in an envelope, and every other body is encrypted for its
//! position in the author's log.

mod body;
mod channel;
mod content;
mod delegation;
mod envelope;
mod introduction;
mod lifecycle;
mod lifecycle_proof;
mod migration;
mod migration_archive;
mod migration_evidence;
mod migration_files;
mod owner_statement;
mod revisions;
mod runs;
mod sealing;
mod signing;
#[path = "../support/mod.rs"]
mod support;
mod wire;

use airc_proto::Error;
use cucumber::{World, given, then, when};

/// The state of one scenario: the body the author prepares, and what the
/// protocol gave when the author wrote it.
#[derive(Debug, Default, World)]
struct Protocol {
    case: Option<body::Case>,
    entry: Option<Box<envelope::Case>>,
    channels: Vec<airc_proto::ChannelId>,
    signing: Option<signing::Case>,
    sealing: Option<airc_crypto::SuiteId>,
    wrap: Option<Box<sealing::Wrapped>>,
    revisions: Option<Box<revisions::Setup>>,
    runs: Option<runs::Case>,
    introduction: Option<Box<introduction::Case>>,
    advertisement: Option<Box<introduction::Advertisement>>,
    digest: Option<airc_crypto::Digest>,
    lifecycle: Option<lifecycle::Case>,
    proof: Option<lifecycle_proof::Case>,
    wire: Option<Box<wire::Case>>,
    migration: Option<Box<migration::Case>>,
    evidence: migration_evidence::Case,
    archive: Option<Box<migration_archive::Case>>,
    owner: Option<Box<owner_statement::Case>>,
    file: Option<migration_files::File>,
    principal: Option<Result<airc_proto::Principal, Error>>,
    outcome: Option<Result<(), Error>>,
}

impl Protocol {
    fn outcome(&self) -> &Result<(), Error> {
        self.outcome.as_ref().expect("write the body first")
    }
}

#[given(regex = r"^((?:an? )?[a-z -]+) in a (group|direct) channel$")]
fn prepare(world: &mut Protocol, kind: String, channel: String) {
    world.case = Some(body::Case::new(&kind, channel == "direct"));
}

#[given(regex = r"^its (.+?) (?:is|are) (.+)$")]
fn set(world: &mut Protocol, field: String, value: String) {
    world
        .case
        .as_mut()
        .expect("name a body first")
        .set(&field, &value);
}

#[given(regex = r"^it has (\d+|the most|1 more than the most|the default number of) ([a-z-]+)$")]
fn has(world: &mut Protocol, count: String, items: String) {
    world
        .case
        .as_mut()
        .expect("name a body first")
        .count(&items, &count);
}

#[given(regex = r"^its (.+?) (?:has|have) (\d+|the most|1 more than the most) bytes$")]
fn bytes(world: &mut Protocol, field: String, count: String) {
    world
        .case
        .as_mut()
        .expect("name a body first")
        .count(&format!("{field} bytes"), &count);
}

#[when("the author writes the body")]
fn write(world: &mut Protocol) {
    world.outcome = Some(world.case.as_ref().expect("name a body first").write());
}

#[then(regex = r"^the protocol accepts the (?:body|entry)$")]
fn accepted(world: &mut Protocol) {
    if let Err(error) = world.outcome() {
        panic!("expected the body to be accepted, got {error:?}");
    }
}

#[then(regex = r#"^the protocol refuses the (?:body|entry|channel): "([^"]+)"$"#)]
fn refused(world: &mut Protocol, reason: String) {
    match world.outcome() {
        Err(Error::Invalid(found)) => assert_eq!(*found, reason),
        Err(error @ Error::Crypto(_)) => assert_eq!(error.to_string(), reason),
        other => panic!("expected the refusal {reason:?}, got {other:?}"),
    }
}

#[then(regex = r"^the protocol refuses the (?:body|entry): the (.+) (?:is|are) too large$")]
fn too_large(world: &mut Protocol, what: String) {
    match world.outcome() {
        Err(Error::TooLarge { what: found, .. }) => assert_eq!(*found, what),
        other => panic!("expected {what:?} to be too large, got {other:?}"),
    }
}

#[then(regex = r"^(a majority|two thirds|unanimity) of (\d+) owners takes (\d+) owners$")]
fn takes(_: &mut Protocol, threshold: String, owners: usize, required: usize) {
    let threshold = match threshold.as_str() {
        "a majority" => airc_proto::Threshold::Majority,
        "two thirds" => airc_proto::Threshold::TwoThirds,
        _ => airc_proto::Threshold::Unanimous,
    };
    assert_eq!(threshold.required(owners), required);
}

#[test]
fn scenarios() {
    cucumber::Features::<Protocol>::new("AIRC_PROTO_SCENARIO", FEATURES).run_blocking();
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features");
cucumber::step_usage_test!(Protocol, FEATURES);
