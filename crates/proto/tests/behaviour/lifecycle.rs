//! Stateless checks on detached group lifecycle statements and approvals.

use std::fmt;

use airc_crypto::{PublicKey, Registry, SecretKey, SeededEntropy, SuiteId, suites::Classic};
use airc_proto::lifecycle::{
    LifecycleAction, LifecycleApproval, LifecycleApprover, LifecycleAuthorityHead,
    LifecycleStatement,
};
use airc_proto::migration::{MigrationHead, MigrationHistory};
use airc_proto::{
    ChannelId, Error, Genesis, MsgId, Observer, Signable, Signed, encode, limits, signing_input,
};
use cucumber::{given, then, when};

use super::Protocol;

pub(super) struct Case {
    registry: Registry,
    owner: PublicKey,
    secret: SecretKey,
    statement: LifecycleStatement,
    signed: Option<Signed<LifecycleApproval>>,
}

impl fmt::Debug for Case {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output
            .debug_struct("Lifecycle")
            .field("statement", &self.statement)
            .field("endorsed", &self.signed.is_some())
            .finish_non_exhaustive()
    }
}

pub(super) fn boundary(
    registry: &Registry,
    owner: &PublicKey,
    channel: &ChannelId,
    seq: u64,
) -> MigrationHistory {
    let suite = registry.get(channel.suite()).unwrap();
    let head = MigrationHead {
        author: owner.clone(),
        seq,
        id: MsgId(suite.hash(&[&seq.to_le_bytes()])),
    };
    MigrationHistory::new(channel.clone(), vec![head], registry).unwrap()
}

pub(super) fn observer(registry: &Registry, suite: SuiteId) -> (SecretKey, Observer) {
    let suite = registry.get(suite).unwrap();
    let mut entropy = SeededEntropy::new(b"observer seat");
    let (secret, identity) = suite.sig_keygen(&mut entropy).unwrap();
    let (_, kem_key) = suite.kem_keygen(&mut entropy).unwrap();
    (secret, Observer { identity, kem_key })
}

pub(super) fn genesis(registry: &Registry, owner: &PublicKey, nonce: u8) -> Genesis {
    let suite = registry.get(owner.suite).unwrap();
    let (_, creator_kem) = suite
        .kem_keygen(&mut SeededEntropy::new(b"genesis KEM"))
        .unwrap();
    Genesis {
        suite: owner.suite,
        creator: owner.clone(),
        creator_kem,
        creator_chain: vec![],
        name: "Group".into(),
        nonce: [nonce; 16],
        observers: vec![observer(registry, owner.suite).1],
        max_hops: limits::DEFAULT_MAX_HOPS,
        sub_lifetime_ms: limits::DEFAULT_SUB_LIFETIME_MS,
        max_subs: limits::DEFAULT_MAX_SUBS,
    }
}

fn group(registry: &Registry, owner: &PublicKey, nonce: u8) -> ChannelId {
    genesis(registry, owner, nonce)
        .channel_id(registry)
        .unwrap()
}

#[given(regex = r"^the creating owner prepares (an archive|a deletion) statement$")]
fn prepare_statement(world: &mut Protocol, action: String) {
    let registry = Registry::default();
    let suite = registry.get(Classic::ID).unwrap();
    let (secret, owner) = suite
        .sig_keygen(&mut SeededEntropy::new(b"creating owner"))
        .unwrap();
    let channel = group(&registry, &owner, 1);
    let statement = if action == "an archive" {
        LifecycleStatement::archive(&boundary(&registry, &owner, &channel, 3), &registry)
    } else {
        LifecycleStatement::delete(channel, &registry)
    };
    world.lifecycle = Some(Case {
        statement: statement.unwrap(),
        registry,
        owner,
        secret,
        signed: None,
    });
}

#[given("the creating owner endorses the statement")]
fn sign_statement(world: &mut Protocol) {
    let case = world.lifecycle.as_mut().unwrap();
    case.signed = Some(
        case.statement
            .endorse(
                LifecycleApprover::CreatingOwner,
                LifecycleAuthorityHead::Genesis,
                &case.secret,
                &case.registry,
            )
            .unwrap(),
    );
}

#[when(
    regex = r"^a replica checks the endorsement against (the original statement|deletion of the same group|deletion of another group|an archive at a different boundary)$"
)]
fn check_endorsement(world: &mut Protocol, candidate: String) {
    let case = world.lifecycle.as_mut().unwrap();
    let channel = case.statement.channel();
    let statement = match candidate.as_str() {
        "the original statement" => case.statement.clone(),
        "deletion of the same group" => {
            LifecycleStatement::delete(channel.clone(), &case.registry).unwrap()
        }
        "deletion of another group" => {
            LifecycleStatement::delete(group(&case.registry, &case.owner, 2), &case.registry)
                .unwrap()
        }
        "an archive at a different boundary" => LifecycleStatement::archive(
            &boundary(&case.registry, &case.owner, channel, 4),
            &case.registry,
        )
        .unwrap(),
        _ => unreachable!("the step restricts the candidate"),
    };
    world.outcome = Some(
        statement
            .check_approval(case.signed.as_ref().unwrap(), &case.registry)
            .map(|approval| {
                assert_eq!(approval.signer(), &case.owner);
                assert_eq!(approval.approver(), &LifecycleApprover::CreatingOwner);
                assert_eq!(approval.head(), &LifecycleAuthorityHead::Genesis);
            }),
    );
}

#[when("a replica checks the endorsement with a changed authority head")]
fn changed_head(world: &mut Protocol) {
    let case = world.lifecycle.as_mut().unwrap();
    let suite = case.registry.get(Classic::ID).unwrap();
    let head = LifecycleAuthorityHead::SeatTransfer(suite.hash(&[b"replacement authority"]));
    let renewal = case
        .statement
        .endorse(
            LifecycleApprover::CreatingOwner,
            head,
            &case.secret,
            &case.registry,
        )
        .unwrap();
    let original = case.signed.as_ref().unwrap();
    let changed = Signed::from_parts(renewal.payload().to_vec(), original.signature().clone());
    world.outcome = Some(
        case.statement
            .check_approval(&changed, &case.registry)
            .map(drop),
    );
}

#[when("an observer endorses the statement")]
fn observer_endorsement(world: &mut Protocol) {
    let case = world.lifecycle.as_mut().unwrap();
    let registry = &case.registry;
    let (secret, seat) = observer(registry, Classic::ID);
    let observer = LifecycleApprover::Observer(seat.identity.clone());
    let signed = case.statement.endorse(
        observer.clone(),
        LifecycleAuthorityHead::Genesis,
        &secret,
        registry,
    );
    world.outcome = Some(signed.and_then(|signed| {
        let approval = case.statement.check_approval(&signed, registry)?;
        assert_eq!(approval.approver(), &observer);
        assert_eq!(approval.signer(), &seat.identity);
        Ok(())
    }));
}

#[when("a replica checks an observer approval signed by a different key")]
fn wrong_observer_signer(world: &mut Protocol) {
    let case = world.lifecycle.as_ref().unwrap();
    let registry = &case.registry;
    let (_, seat) = observer(registry, Classic::ID);
    let payload = encode(&(
        case.statement.commitment(registry).unwrap(),
        LifecycleApprover::Observer(seat.identity),
        LifecycleAuthorityHead::Genesis,
        &case.owner,
    ))
    .unwrap();
    let suite = registry.get(Classic::ID).unwrap();
    let signature = suite
        .sign(
            &case.secret,
            &signing_input(LifecycleApproval::DOMAIN, &payload),
        )
        .unwrap();
    let signed = Signed::from_parts(payload, signature);
    world.outcome = Some(case.statement.check_approval(&signed, registry).map(drop));
}

fn direct_channel(registry: &Registry) -> (PublicKey, ChannelId) {
    let suite = registry.get(Classic::ID).unwrap();
    let (_, first) = suite
        .sig_keygen(&mut SeededEntropy::new(b"first direct participant"))
        .unwrap();
    let (_, second) = suite
        .sig_keygen(&mut SeededEntropy::new(b"second direct participant"))
        .unwrap();
    let channel = ChannelId::direct(&first, &second, registry).unwrap();
    (first, channel)
}

#[when(regex = r"^a participant prepares (an archive|a deletion) statement for a direct channel$")]
fn prepare_direct_statement(world: &mut Protocol, action: String) {
    let registry = Registry::default();
    let (first, channel) = direct_channel(&registry);
    let prepared = if action == "an archive" {
        let history = boundary(&registry, &first, &channel, 3);
        LifecycleStatement::archive(&history, &registry)
    } else {
        LifecycleStatement::delete(channel, &registry)
    };
    world.outcome = Some(prepared.map(drop));
}

#[when(regex = r"^a replica checks evidence of (the signed|a different) archive boundary$")]
fn check_boundary(world: &mut Protocol, evidence: String) {
    let case = world.lifecycle.as_mut().unwrap();
    let seq = if evidence == "the signed" { 3 } else { 4 };
    let boundary = boundary(&case.registry, &case.owner, case.statement.channel(), seq);
    world.outcome = Some(
        case.statement
            .check_boundary_commitment(&boundary, &case.registry),
    );
}

#[when(
    regex = r"^a replica decodes (the canonical statement|a statement with a newer version|a statement with trailing bytes|a statement above the size limit|a statement for a direct channel)$"
)]
fn decode_statement(world: &mut Protocol, input: String) {
    let case = world.lifecycle.as_mut().unwrap();
    let mut bytes = case.statement.to_bytes(&case.registry).unwrap();
    match input.as_str() {
        "the canonical statement" => {}
        "a statement with a newer version" => bytes[0] += 1,
        "a statement with trailing bytes" => bytes.push(0),
        "a statement above the size limit" => {
            bytes.resize(limits::MAX_LIFECYCLE_STATEMENT_BYTES + 1, 0);
        }
        "a statement for a direct channel" => {
            let (_, channel) = direct_channel(&case.registry);
            bytes = encode(&(bytes[0], channel, LifecycleAction::Delete)).unwrap();
        }
        _ => unreachable!("the step restricts the input"),
    }
    world.outcome = Some(
        LifecycleStatement::from_bytes(&bytes, &case.registry).map(|read| {
            assert_eq!(read, case.statement);
            assert_eq!(read.to_bytes(&case.registry).unwrap(), bytes);
        }),
    );
}

#[then(
    regex = r"^the lifecycle check (succeeds|rejects a different statement|rejects a different boundary|rejects the version|rejects the encoding|rejects the size|rejects the signature|rejects the observer|rejects the observer signer|rejects the direct channel)$"
)]
fn lifecycle_result(world: &mut Protocol, expected: String) {
    let actual = world
        .outcome
        .as_ref()
        .expect("run the lifecycle check first");
    match expected.as_str() {
        "succeeds" => assert_eq!(actual, &Ok(())),
        "rejects a different statement" => assert_eq!(
            actual,
            &Err(Error::Invalid(
                "lifecycle approval signs a different statement"
            ))
        ),
        "rejects a different boundary" => assert_eq!(
            actual,
            &Err(Error::Invalid(
                "archive boundary does not match the statement"
            ))
        ),
        "rejects the version" => assert_eq!(
            actual,
            &Err(Error::Invalid(
                "unsupported channel lifecycle statement version"
            ))
        ),
        "rejects the encoding" => assert_eq!(actual, &Err(Error::NonCanonical)),
        "rejects the signature" => {
            assert_eq!(
                actual,
                &Err(Error::Crypto(airc_crypto::Error::InvalidSignature))
            );
        }
        "rejects the direct channel" => assert_eq!(
            actual,
            &Err(Error::Invalid(
                "channel lifecycle decisions require a group"
            ))
        ),
        "rejects the observer signer" => assert_eq!(
            actual,
            &Err(Error::Invalid(
                "genesis observer approval must be signed by its seat"
            ))
        ),
        "rejects the observer" => assert_eq!(
            actual,
            &Err(Error::Invalid("only deletion takes observer approvals"))
        ),
        "rejects the size" => assert_eq!(
            actual,
            &Err(Error::TooLarge {
                what: "channel lifecycle statement",
                max: limits::MAX_LIFECYCLE_STATEMENT_BYTES,
                found: limits::MAX_LIFECYCLE_STATEMENT_BYTES + 1,
            })
        ),
        _ => unreachable!("the step restricts the outcome"),
    }
}
