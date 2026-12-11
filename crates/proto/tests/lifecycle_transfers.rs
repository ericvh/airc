//! Exercise detached transfer signatures across all production suites.

use airc_crypto::suites::{Classic, Hybrid, PostQuantum};
use airc_crypto::{Registry, SecretKey, SeededEntropy};
use airc_proto::lifecycle::{LifecycleSeatTransfer, SeatTransferStatement};
use airc_proto::{ChannelId, Error, MsgId, limits};

fn certify(
    statement: SeatTransferStatement,
    before: &SecretKey,
    after: &SecretKey,
    registry: &Registry,
) -> LifecycleSeatTransfer {
    let former = statement.endorse(before, registry).unwrap();
    let successor = statement.endorse(after, registry).unwrap();
    LifecycleSeatTransfer::new(statement, former, successor, registry).unwrap()
}

fn check_signed_change(
    original: &SeatTransferStatement,
    altered: SeatTransferStatement,
    former: &SecretKey,
    successor: &SecretKey,
    registry: &Registry,
) {
    for signatures in [
        (
            original.endorse(former, registry),
            altered.endorse(successor, registry),
        ),
        (
            altered.endorse(former, registry),
            original.endorse(successor, registry),
        ),
    ] {
        assert!(matches!(
            LifecycleSeatTransfer::new(
                altered.clone(),
                signatures.0.unwrap(),
                signatures.1.unwrap(),
                registry
            ),
            Err(Error::Crypto(airc_crypto::Error::InvalidSignature))
        ));
    }
}

fn check_wire_refusals(bytes: &[u8], registry: &Registry) {
    let mut wrong_version = bytes.to_vec();
    wrong_version[0] += 1;
    assert_eq!(
        LifecycleSeatTransfer::from_bytes(&wrong_version, registry),
        Err(Error::Invalid(
            "unsupported lifecycle seat transfer version"
        ))
    );
    let mut trailing = bytes.to_vec();
    trailing.push(0);
    assert_eq!(
        LifecycleSeatTransfer::from_bytes(&trailing, registry),
        Err(Error::NonCanonical)
    );
    trailing.resize(limits::MAX_LIFECYCLE_TRANSFER_BYTES + 1, 0);
    assert_eq!(
        LifecycleSeatTransfer::from_bytes(&trailing, registry),
        Err(Error::TooLarge {
            what: "lifecycle seat transfer",
            max: limits::MAX_LIFECYCLE_TRANSFER_BYTES,
            found: limits::MAX_LIFECYCLE_TRANSFER_BYTES + 1,
        })
    );
}

#[test]
fn both_seat_keys_sign_each_transfer_and_its_position_in_the_chain() {
    let registry = Registry::default();
    for id in [Classic::ID, PostQuantum::ID, Hybrid::ID] {
        let suite = registry.get(id).unwrap();
        let mut entropy = SeededEntropy::new(b"lifecycle transfer chain");
        let (initial_secret, initial) = suite.sig_keygen(&mut entropy).unwrap();
        let (second_secret, second) = suite.sig_keygen(&mut entropy).unwrap();
        let (third_secret, third) = suite.sig_keygen(&mut entropy).unwrap();
        let first = SeatTransferStatement {
            channel: ChannelId::Group(suite.hash(&[b"group"])),
            seat: initial.clone(),
            rotation: MsgId(suite.hash(&[b"first rotation"])),
            previous: None,
            former: initial,
            successor: second.clone(),
        };

        assert_eq!(
            first.endorse(&third_secret, &registry),
            Err(Error::SignerMismatch)
        );
        let before = first.endorse(&initial_secret, &registry).unwrap();
        let after = first.endorse(&second_secret, &registry).unwrap();
        for (former, successor) in [
            (before.clone(), before.clone()),
            (after.clone(), after.clone()),
        ] {
            assert!(matches!(
                LifecycleSeatTransfer::new(first.clone(), former, successor, &registry),
                Err(Error::Crypto(_))
            ));
        }

        let original = LifecycleSeatTransfer::new(first.clone(), before, after, &registry).unwrap();
        let bytes = original.to_bytes().unwrap();
        let opened = LifecycleSeatTransfer::from_bytes(&bytes, &registry).unwrap();
        assert_eq!(opened, original);
        assert_eq!(opened.to_bytes().unwrap(), bytes);
        check_wire_refusals(&bytes, &registry);

        let first_id = original.commitment(&registry).unwrap();
        let second_rotation = MsgId(suite.hash(&[b"second rotation"]));
        let next = SeatTransferStatement {
            rotation: second_rotation.clone(),
            previous: Some(first_id),
            former: second.clone(),
            successor: third,
            ..first.clone()
        };
        let continued = certify(next.clone(), &second_secret, &third_secret, &registry);
        continued.check_previous(&opened, &registry).unwrap();
        let different_seat = SeatTransferStatement {
            seat: second.clone(),
            ..next.clone()
        };
        check_signed_change(
            &next,
            different_seat,
            &second_secret,
            &third_secret,
            &registry,
        );

        let different_predecessor = SeatTransferStatement {
            previous: Some(suite.hash(&[b"other transfer"])),
            ..next
        };
        let misplaced = certify(
            different_predecessor,
            &second_secret,
            &third_secret,
            &registry,
        );
        assert_eq!(
            misplaced.check_previous(&opened, &registry),
            Err(Error::Invalid(
                "lifecycle seat transfer does not continue the preceding transfer"
            ))
        );

        for altered in [
            SeatTransferStatement {
                channel: ChannelId::Group(suite.hash(&[b"other group"])),
                ..first.clone()
            },
            SeatTransferStatement {
                rotation: second_rotation,
                ..first.clone()
            },
            SeatTransferStatement {
                previous: Some(suite.hash(&[b"unexpected previous transfer"])),
                ..first.clone()
            },
        ] {
            check_signed_change(&first, altered, &initial_secret, &second_secret, &registry);
        }

        let unrelated_seat = SeatTransferStatement {
            seat: second,
            ..first
        };
        assert_eq!(
            unrelated_seat.endorse(&initial_secret, &registry),
            Err(Error::Invalid("invalid lifecycle seat transfer endpoints"))
        );
    }
}
