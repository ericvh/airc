use std::fmt;

use airc_crypto::suites::{Classic, Hybrid};
use airc_crypto::{Registry, SecretKey, SeededEntropy, SuiteId};
use airc_proto::lifecycle::{
    ArchiveBoundary, ArchiveStructuralRange, LifecycleApprover, LifecycleAuthorityHead,
    LifecycleEvidence, LifecycleProof, LifecycleSeatTransfer, LifecycleStatement,
    SeatTransferStatement,
};
use airc_proto::owner::{OwnerChange, OwnerKeys, OwnerLink, OwnerRecord, RecoveryPolicy};
use airc_proto::{
    ChannelScope, Delegation, Error, MsgId, Observer, ParticipantKind, Signed, encode, limits,
};
use cucumber::{given, then, when};

use super::{Protocol, lifecycle};

pub(super) struct Case {
    registry: Registry,
    statement: LifecycleStatement,
    evidence: LifecycleEvidence,
    owner: OwnerKeys,
}

impl fmt::Debug for Case {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output
            .debug_struct("LifecycleProof")
            .field("statement", &self.statement)
            .finish_non_exhaustive()
    }
}

fn identity(name: &str, suite: SuiteId, registry: &Registry) -> (SecretKey, OwnerKeys) {
    let suite = registry.get(suite).unwrap();
    let mut entropy = SeededEntropy::new(name.as_bytes());
    let (secret, signing) = suite.sig_keygen(&mut entropy).unwrap();
    let (_, encapsulation) = suite.kem_keygen(&mut entropy).unwrap();
    (
        secret,
        OwnerKeys {
            signing,
            encapsulation,
        },
    )
}

impl Case {
    fn signer(&self, name: &str) -> (SecretKey, OwnerKeys) {
        if name == "observer" {
            let (secret, seat) = lifecycle::observer(&self.registry, self.evidence.genesis.suite);
            return (
                secret,
                OwnerKeys {
                    signing: seat.identity,
                    encapsulation: seat.kem_key,
                },
            );
        }
        identity(name, self.evidence.genesis.suite, &self.registry)
    }

    fn transfer_endorsement(&self, approver: &LifecycleApprover) -> LifecycleAuthorityHead {
        let seat = match approver {
            LifecycleApprover::CreatingOwner => &self.evidence.genesis.creator,
            LifecycleApprover::Observer(seat) => seat,
        };
        let transfer = self
            .evidence
            .seat_transfers
            .iter()
            .rev()
            .find(|proof| &proof.statement().seat == seat)
            .unwrap();
        LifecycleAuthorityHead::SeatTransfer(transfer.commitment(&self.registry).unwrap())
    }

    fn verify_round_trip(&self) -> Result<(), Error> {
        let proof = LifecycleProof::new(
            self.statement.clone(),
            self.evidence.clone(),
            &self.registry,
        )?;
        let wire = proof.to_bytes(&self.registry)?;
        let decoded = LifecycleProof::from_bytes(&wire, self.statement.channel(), &self.registry)?;
        assert_eq!(decoded, proof);
        assert_eq!(decoded.to_bytes(&self.registry)?, wire);
        assert_eq!(decoded.creating_owner(), &self.owner.signing);
        Ok(())
    }
}

#[given(
    regex = r"^a portable (archive(?: with structural ranges)?|deletion) statement names a (self-owned|delegated|inconsistently delegated|cross-suite|hybrid) group( with two observers)?$"
)]
fn prepare_proof(world: &mut Protocol, action: String, group: String, extra: String) {
    let registry = Registry::default();
    let suite = if group == "hybrid" {
        Hybrid::ID
    } else {
        Classic::ID
    };
    let (owner_secret, owner) = identity("owner", suite, &registry);
    let mut genesis = lifecycle::genesis(&registry, &owner.signing, 8);
    if group == "cross-suite" {
        genesis.creator = identity("owner", Hybrid::ID, &registry).1.signing;
    } else if matches!(group.as_str(), "delegated" | "inconsistently delegated") {
        let (middle_secret, middle) = identity("middle", Classic::ID, &registry);
        let (_, creator) = identity("creator", Classic::ID, &registry);
        let next_start = if group == "delegated" { 20 } else { 50 };
        genesis.creator = creator.signing.clone();
        genesis.creator_chain = vec![
            Signed::seal(
                &Delegation {
                    issuer: owner.signing.clone(),
                    subject: middle.signing.clone(),
                    kind: ParticipantKind::Human,
                    may_delegate: true,
                    channels: ChannelScope::Any,
                    not_before_ms: 10,
                    not_after_ms: Some(50),
                    sub: false,
                },
                &owner_secret,
                &registry,
            )
            .unwrap(),
            Signed::seal(
                &Delegation {
                    issuer: middle.signing,
                    subject: creator.signing,
                    kind: ParticipantKind::Agent,
                    may_delegate: false,
                    channels: ChannelScope::Any,
                    not_before_ms: next_start,
                    not_after_ms: Some(90),
                    sub: false,
                },
                &middle_secret,
                &registry,
            )
            .unwrap(),
        ];
        genesis.creator_kem = creator.encapsulation;
    }
    if !extra.is_empty() {
        let (_, keys) = identity("auditor", suite, &registry);
        genesis.observers.push(Observer {
            identity: keys.signing,
            kem_key: keys.encapsulation,
        });
        genesis
            .observers
            .sort_unstable_by(|a, b| a.identity.cmp(&b.identity));
    }
    let channel = genesis.channel_id(&registry).unwrap();
    let boundary = if action == "deletion" {
        None
    } else {
        let history = lifecycle::boundary(&registry, &genesis.creator, &channel, 2);
        let boundary = if action == "archive with structural ranges" {
            ArchiveBoundary::new(
                history,
                vec![ArchiveStructuralRange {
                    head: 0,
                    first: 1,
                    last: 1,
                }],
            )
            .unwrap()
        } else {
            history.into()
        };
        Some(boundary)
    };
    let statement = match &boundary {
        Some(boundary) => LifecycleStatement::archive_boundary(boundary, &registry),
        None => LifecycleStatement::delete(channel, &registry),
    }
    .unwrap();
    world.proof = Some(Case {
        statement,
        registry,
        owner,
        evidence: LifecycleEvidence {
            genesis,
            boundary,
            approvals: Vec::new(),
            seat_transfers: Vec::new(),
            owner_history: Vec::new(),
        },
    });
}

#[given(regex = r"^the proof carries owner history (from|through|apart from) the genesis key$")]
fn proof_owner_path(world: &mut Protocol, route: String) {
    let case = world.proof.as_mut().unwrap();
    let first = if route == "from" {
        "owner"
    } else {
        "enrollment"
    };
    let (mut former, initial) = case.signer(first);
    let (recovery_secret, recovery) = case.signer("recovery");
    let enrollment = OwnerChange::Enroll {
        keys: initial,
        recovery: RecoveryPolicy::new(1, vec![recovery.signing], &case.registry).unwrap(),
    };
    let pin = enrollment.enrollment_id(&case.registry).unwrap();
    let sign = |change: &OwnerChange, secrets: [&SecretKey; 2]| {
        OwnerRecord::new(
            change,
            secrets
                .map(|secret| change.endorse(secret, &case.registry).unwrap())
                .into(),
        )
        .unwrap()
    };
    let mut records = vec![sign(&enrollment, [&former, &recovery_secret])];
    let replacements = if route == "through" {
        &["owner", "replacement"][..]
    } else {
        &["replacement"][..]
    };
    for name in replacements {
        let (secret, keys) = case.signer(name);
        let verified =
            airc_proto::owner::VerifiedOwnerHistory::verify(&pin, &records, &case.registry)
                .unwrap();
        let change = OwnerChange::Rotate {
            link: OwnerLink {
                owner: pin.clone(),
                previous: verified.records().last().unwrap().clone(),
                sequence: verified.records().len().try_into().unwrap(),
                current: verified.keys().clone(),
            },
            replacement: keys,
        };
        records.push(sign(&change, [&former, &secret]));
        former = secret;
    }
    case.evidence.owner_history = records;
}

#[given(regex = r"^the proof carries (observer|owner) seat consent to (\w+)(?: from (\w+))?$")]
fn proof_seat_transfer(world: &mut Protocol, seat: String, next: String, former: String) {
    let case = world.proof.as_mut().unwrap();
    let original = case.signer(&seat).1.signing;
    let (former_secret, former) = case.signer(if former.is_empty() { &seat } else { &former });
    let (next_secret, successor) = case.signer(&next);
    let previous = case
        .evidence
        .seat_transfers
        .iter()
        .find(|transfer| {
            let prior = transfer.statement();
            prior.seat == original && prior.successor == former.signing
        })
        .map(|transfer| transfer.commitment(&case.registry).unwrap());
    let transfer = SeatTransferStatement {
        channel: case.statement.channel().clone(),
        seat: original,
        former: former.signing,
        successor: successor.signing,
        rotation: MsgId(
            case.registry
                .get(case.evidence.genesis.suite)
                .unwrap()
                .hash(&[seat.as_bytes(), next.as_bytes()]),
        ),
        previous,
    };
    let old = transfer.endorse(&former_secret, &case.registry).unwrap();
    let new = transfer.endorse(&next_secret, &case.registry).unwrap();
    case.evidence
        .seat_transfers
        .push(LifecycleSeatTransfer::new(transfer, old, new, &case.registry).unwrap());
}

#[given(
    regex = r"^the (\w+) endorses the proof as (creating owner|observer)(?: under (owner history|a seat transfer))?( for another group)?$"
)]
fn endorse_proof(
    world: &mut Protocol,
    signer: String,
    role: String,
    evidence: String,
    alternate: String,
) {
    let case = world.proof.as_mut().unwrap();
    let signer = if case.evidence.genesis.creator.suite != case.evidence.genesis.suite {
        identity(&signer, case.evidence.genesis.creator.suite, &case.registry).0
    } else {
        case.signer(&signer).0
    };
    let approver = if role == "observer" {
        LifecycleApprover::Observer(case.signer("observer").1.signing)
    } else {
        LifecycleApprover::CreatingOwner
    };
    let head = match evidence.as_str() {
        "owner history" => {
            let records = &case.evidence.owner_history;
            let pin = records[0]
                .change()
                .unwrap()
                .enrollment_id(&case.registry)
                .unwrap();
            let history =
                airc_proto::owner::VerifiedOwnerHistory::verify(&pin, records, &case.registry)
                    .unwrap();
            LifecycleAuthorityHead::OwnerHistory(history.records().last().unwrap().clone())
        }
        "a seat transfer" => case.transfer_endorsement(&approver),
        _ => LifecycleAuthorityHead::Genesis,
    };
    let statement = if alternate.is_empty() {
        case.statement.clone()
    } else {
        let mut genesis = case.evidence.genesis.clone();
        genesis.nonce[0] ^= 1;
        LifecycleStatement::delete(genesis.channel_id(&case.registry).unwrap(), &case.registry)
            .unwrap()
    };
    case.evidence.approvals.push(
        statement
            .endorse(approver, head, &signer, &case.registry)
            .unwrap(),
    );
}

#[when(
    regex = r"^a recipient verifies the proof(?: with (a substituted genesis|a substituted boundary|stripped structural ranges))?$"
)]
fn verify_proof(world: &mut Protocol, altered: String) {
    let case = world.proof.as_mut().unwrap();
    match altered.as_str() {
        "a substituted genesis" => case.evidence.genesis.nonce[0] ^= 1,
        "a substituted boundary" => {
            case.evidence.boundary = Some(
                lifecycle::boundary(
                    &case.registry,
                    &case.evidence.genesis.creator,
                    case.statement.channel(),
                    3,
                )
                .into(),
            );
        }
        "stripped structural ranges" => {
            let history = case.evidence.boundary.take().unwrap().history().clone();
            case.evidence.boundary = Some(ArchiveBoundary::new(history, Vec::new()).unwrap());
        }
        _ => {}
    }
    world.outcome = Some(case.verify_round_trip());
}

#[when(
    regex = r"^a recipient reads (a proof for another group|a proof in a future version|a proof with trailing bytes|a proof larger than the limit|a proof with reversed approvals|a proof claiming too many approvals)$"
)]
fn read_proof(world: &mut Protocol, input: String) {
    let case = world.proof.as_ref().unwrap();
    let p = LifecycleProof::new(
        case.statement.clone(),
        case.evidence.clone(),
        &case.registry,
    )
    .unwrap();
    let mut bytes = p.to_bytes(&case.registry).unwrap();
    let mut expected = p.statement().channel().clone();
    match input.as_str() {
        "a proof for another group" => {
            expected = lifecycle::genesis(&case.registry, &case.owner.signing, 9)
                .channel_id(&case.registry)
                .unwrap();
        }
        "a proof in a future version" => bytes[0] += 1,
        "a proof with trailing bytes" => bytes.push(0),
        "a proof larger than the limit" => bytes.resize(limits::MAX_LIFECYCLE_PROOF_BYTES + 1, 0),
        "a proof claiming too many approvals" => {
            bytes = encode(&(
                bytes[0],
                p.statement().to_bytes(&case.registry).unwrap(),
                encode(&p.evidence().genesis).unwrap(),
                None::<Vec<u8>>,
                2 + limits::MAX_OBSERVERS,
            ))
            .unwrap();
        }
        "a proof with reversed approvals" => {
            let evidence = p.evidence();
            let mut reversed = evidence.approvals.clone();
            reversed.reverse();
            // Write the detached fields without applying the constructor's sort.
            bytes = encode(&(
                bytes[0],
                p.statement().to_bytes(&case.registry).unwrap(),
                encode(&evidence.genesis).unwrap(),
                None::<Vec<u8>>,
                &reversed,
                Vec::<Vec<u8>>::new(),
                Vec::<Vec<u8>>::new(),
            ))
            .unwrap();
        }
        _ => unreachable!("known proof input"),
    }
    world.outcome = Some(LifecycleProof::from_bytes(&bytes, &expected, &case.registry).map(drop));
}

#[then("the portable proof verifies")]
fn proof_valid(world: &mut Protocol) {
    assert_eq!(world.outcome(), &Ok(()));
}

#[then(regex = r#"^portable proof verification refuses: "([^"]+)"$"#)]
fn proof_refused(world: &mut Protocol, reason: String) {
    let expected = match world.outcome() {
        Err(Error::Invalid(found) | Error::Chain(found)) => *found,
        Err(Error::NonCanonical) => "non-canonical encoding",
        Err(Error::TooLarge { what, max, found }) => {
            let limit = match *what {
                "channel lifecycle proof" => limits::MAX_LIFECYCLE_PROOF_BYTES,
                "lifecycle approvals" => 1 + limits::MAX_OBSERVERS,
                _ => panic!("unexpected limit {what}"),
            };
            assert_eq!(*max, limit);
            assert_eq!(*found, max + 1);
            *what
        }
        result => panic!("expected proof refusal, got {result:?}"),
    };
    assert_eq!(expected, reason);
}
