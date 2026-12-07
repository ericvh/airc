//! Portable owner enrollment and resolution across independently verified paths.

use airc_crypto::{Digest, Registry, SecretKey, SeededEntropy, SuiteId, suites};
use airc_node::{OwnerConflict, OwnerResolution, resolve_owner};
use airc_proto::owner::{
    OwnerChange, OwnerEndorsement, OwnerId, OwnerKeys, OwnerLink, OwnerRecord, OwnerRecordId,
    RecoveryLink, RecoveryPolicy, VerifiedOwnerHistory,
};
use airc_proto::{Error, limits};

struct Identity {
    secret: SecretKey,
    keys: OwnerKeys,
}

impl Identity {
    fn from_seed(registry: &Registry, suite: SuiteId, seed: u8) -> Self {
        let suite = registry.get(suite).unwrap();
        let mut entropy = SeededEntropy::new(&[seed; 32]);
        let (secret, signing) = suite.sig_keygen(&mut entropy).unwrap();
        let (_, encapsulation) = suite.kem_keygen(&mut entropy).unwrap();
        Self {
            secret,
            keys: OwnerKeys {
                signing,
                encapsulation,
            },
        }
    }
}

struct Enrollment {
    registry: Registry,
    owner: Identity,
    offline: [Identity; 2],
    pin: OwnerId,
    root: OwnerRecord,
}

impl Enrollment {
    fn new() -> Self {
        let registry = Registry::default();
        let owner = Identity::from_seed(&registry, suites::Classic::ID, 1);
        let offline = [2, 3].map(|seed| Identity::from_seed(&registry, suites::Classic::ID, seed));
        let keys = owner.keys.clone();
        let recovery = RecoveryPolicy::new(
            2,
            offline.iter().map(|key| key.keys.signing.clone()).collect(),
            &registry,
        )
        .unwrap();
        let change = OwnerChange::Enroll { keys, recovery };
        let pin = change.enrollment_id(&registry).unwrap();
        let root = sign(&change, [&owner, &offline[0], &offline[1]], &registry);
        Self {
            registry,
            owner,
            offline,
            pin,
            root,
        }
    }

    fn classic(&self, seed: u8) -> Identity {
        Identity::from_seed(&self.registry, suites::Classic::ID, seed)
    }

    fn verify(&self, suffix: &[OwnerRecord]) -> airc_proto::Result<VerifiedOwnerHistory> {
        let mut path = vec![self.root.clone()];
        path.extend_from_slice(suffix);
        VerifiedOwnerHistory::verify(&self.pin, &path, &self.registry)
    }

    fn rotation(
        &self,
        history: &VerifiedOwnerHistory,
        former: &Identity,
        next: &Identity,
    ) -> OwnerRecord {
        sign(
            &OwnerChange::Rotate {
                link: link(history),
                replacement: next.keys.clone(),
            },
            [former, next],
            &self.registry,
        )
    }

    fn recovery(&self, history: &VerifiedOwnerHistory, next: &Identity) -> OwnerChange {
        OwnerChange::Recover {
            link: link(history),
            authority: authority(history),
            replacement: next.keys.clone(),
        }
    }
}

fn sign<'a>(
    change: &OwnerChange,
    signers: impl IntoIterator<Item = &'a Identity>,
    registry: &Registry,
) -> OwnerRecord {
    let endorsements = signers
        .into_iter()
        .map(|key| change.endorse(&key.secret, registry).unwrap())
        .collect();
    OwnerRecord::new(change, endorsements).unwrap()
}

fn link(history: &VerifiedOwnerHistory) -> OwnerLink {
    OwnerLink {
        owner: history.owner().clone(),
        previous: history.records().last().unwrap().clone(),
        sequence: history.records().len() as u64,
        current: history.keys().clone(),
    }
}

fn authority(history: &VerifiedOwnerHistory) -> RecoveryLink {
    RecoveryLink {
        previous: history.authority().last().unwrap().clone(),
        sequence: history.authority().len() as u64,
    }
}

#[test]
fn reads_the_original_v1_enrollment_and_recovery() {
    // Frozen Classic records from the initial v1 implementation, signed with
    // the deterministic Enrollment fixture and its replacement at seed 4.
    let enrollment = include_bytes!("fixtures/owner-v1/enrollment.postcard");
    let recovery = include_bytes!("fixtures/owner-v1/recovery.postcard");
    let pin = OwnerId(OwnerRecordId(Digest::new(
        suites::Classic::ID,
        vec![
            144, 130, 37, 176, 113, 33, 210, 146, 247, 187, 73, 36, 105, 217, 98, 37, 131, 187,
            160, 139, 32, 8, 250, 78, 198, 85, 127, 51, 99, 8, 153, 6,
        ],
    )));
    let head = OwnerRecordId(Digest::new(
        suites::Classic::ID,
        vec![
            135, 15, 45, 183, 183, 63, 46, 135, 78, 115, 61, 67, 15, 187, 90, 204, 61, 25, 231,
            106, 152, 145, 68, 94, 82, 254, 30, 207, 58, 87, 100, 190,
        ],
    ));
    let records = [enrollment.as_slice(), recovery.as_slice()].map(|bytes| {
        let record = OwnerRecord::from_bytes(bytes).unwrap();
        assert_eq!(record.to_bytes().unwrap(), bytes);
        record
    });
    let verified = VerifiedOwnerHistory::verify(&pin, &records, &Registry::default()).unwrap();
    assert_eq!(verified.records(), &[pin.0.clone(), head]);
    assert_eq!(verified.authority(), verified.records());
}

#[test]
fn a_replayed_path_cannot_roll_back_an_accepted_successor() {
    let fixture = Enrollment::new();
    let root = fixture.verify(&[]).unwrap();
    let successor = fixture.classic(4);
    let rotation = fixture.rotation(&root, &fixture.owner, &successor);
    let latest = fixture.verify(std::slice::from_ref(&rotation)).unwrap();
    let histories = [root.clone(), latest.clone(), root];
    assert_eq!(
        resolve_owner(&fixture.pin, &histories),
        OwnerResolution::Active(&latest)
    );
    assert_eq!(latest.keys(), &successor.keys);
    assert!(fixture.verify(&[rotation.clone(), rotation]).is_err());
}

#[test]
fn recovery_supersedes_competing_rotations_and_their_descendants() {
    let fixture = Enrollment::new();
    let root = fixture.verify(&[]).unwrap();
    let first = fixture.classic(4);
    let first_child = fixture.classic(5);
    let second = fixture.classic(6);
    let abandoned = fixture.rotation(&root, &fixture.owner, &first);
    let abandoned_head = fixture.verify(std::slice::from_ref(&abandoned)).unwrap();
    let descendant = fixture.rotation(&abandoned_head, &first, &first_child);
    let abandoned = fixture.verify(&[abandoned, descendant]).unwrap();
    let competing = fixture
        .verify(&[fixture.rotation(&root, &fixture.owner, &second)])
        .unwrap();
    let fork = [abandoned.clone(), competing.clone()];
    assert_eq!(
        resolve_owner(&fixture.pin, &fork),
        OwnerResolution::Disputed(OwnerConflict::Rotation)
    );

    let replacement = Identity::from_seed(&fixture.registry, suites::PostQuantum::ID, 7);
    let recover = fixture.recovery(&root, &replacement);
    let incomplete = sign(
        &recover,
        [&fixture.offline[0], &replacement],
        &fixture.registry,
    );
    assert!(fixture.verify(&[incomplete]).is_err());
    let no_acceptance = sign(
        &recover,
        [&fixture.offline[0], &fixture.offline[1]],
        &fixture.registry,
    );
    assert_eq!(
        fixture.verify(&[no_acceptance]),
        Err(Error::Invalid("insufficient owner endorsements"))
    );
    let recovered = sign(
        &recover,
        [&fixture.offline[0], &fixture.offline[1], &replacement],
        &fixture.registry,
    );
    let recovered_path = fixture.verify(std::slice::from_ref(&recovered)).unwrap();
    let reuse = fixture.recovery(&recovered_path, &fixture.owner);
    let reuse = sign(
        &reuse,
        [&fixture.offline[0], &fixture.offline[1], &fixture.owner],
        &fixture.registry,
    );
    assert!(fixture.verify(&[recovered, reuse]).is_err());
    let recovered = recovered_path;
    assert_eq!(recovered.keys(), &replacement.keys);
    let mut paths = [abandoned, competing, recovered.clone()];
    for _ in 0..3 {
        assert_eq!(
            resolve_owner(&fixture.pin, &paths),
            OwnerResolution::Active(&recovered)
        );
        paths.rotate_left(1);
    }
    paths.reverse();
    for _ in 0..3 {
        assert_eq!(
            resolve_owner(&fixture.pin, &paths),
            OwnerResolution::Active(&recovered)
        );
        paths.rotate_left(1);
    }
}

#[test]
fn recovery_policy_requires_the_current_authority_and_cannot_fork_silently() {
    let fixture = Enrollment::new();
    let root = fixture.verify(&[]).unwrap();
    let new_offline = fixture.classic(4);
    let new_owner = fixture.classic(5);
    let policy =
        RecoveryPolicy::new(1, vec![new_offline.keys.signing.clone()], &fixture.registry).unwrap();
    let update = OwnerChange::SetRecovery {
        link: link(&root),
        authority: authority(&root),
        replacement: new_owner.keys.clone(),
        recovery: policy,
    };
    let forged = sign(
        &update,
        [&fixture.owner, &new_owner, &new_offline],
        &fixture.registry,
    );
    assert_eq!(
        fixture.verify(&[forged]),
        Err(Error::Invalid("insufficient owner endorsements"))
    );
    let former_only = sign(
        &update,
        [
            &fixture.owner,
            &new_owner,
            &fixture.offline[0],
            &fixture.offline[1],
        ],
        &fixture.registry,
    );
    assert_eq!(
        fixture.verify(&[former_only]),
        Err(Error::Invalid("insufficient owner endorsements"))
    );
    let mut reused = update.clone();
    let OwnerChange::SetRecovery { replacement, .. } = &mut reused else {
        unreachable!()
    };
    replacement.encapsulation = fixture.owner.keys.encapsulation.clone();
    let reused = sign(
        &reused,
        [
            &fixture.owner,
            &new_owner,
            &fixture.offline[0],
            &fixture.offline[1],
            &new_offline,
        ],
        &fixture.registry,
    );
    assert_eq!(
        fixture.verify(&[reused]),
        Err(Error::Invalid(
            "replacement owner keys must be fresh and independent"
        ))
    );
    let update = sign(
        &update,
        [
            &fixture.owner,
            &new_owner,
            &fixture.offline[0],
            &fixture.offline[1],
            &new_offline,
        ],
        &fixture.registry,
    );
    let updated = fixture.verify(std::slice::from_ref(&update)).unwrap();
    let rotation = fixture
        .verify(&[fixture.rotation(&root, &fixture.owner, &fixture.classic(7))])
        .unwrap();
    let competing = [rotation, updated.clone()];
    assert_eq!(
        resolve_owner(&fixture.pin, &competing),
        OwnerResolution::Active(&updated)
    );
    assert_eq!(updated.keys(), &new_owner.keys);
    let next = fixture.classic(6);
    let recover = fixture.recovery(&updated, &next);
    let former_policy = sign(
        &recover,
        [&fixture.offline[0], &fixture.offline[1], &next],
        &fixture.registry,
    );
    assert!(fixture.verify(&[update.clone(), former_policy]).is_err());
    let approved = sign(&recover, [&new_offline, &next], &fixture.registry);
    let latest = fixture.verify(&[update, approved]).unwrap();
    assert_eq!(latest.keys(), &next.keys);

    let conflicting = fixture.recovery(&root, &next);
    let conflicting = sign(
        &conflicting,
        [&fixture.offline[0], &fixture.offline[1], &next],
        &fixture.registry,
    );
    let conflicting = fixture.verify(&[conflicting]).unwrap();
    let mut paths = [latest, conflicting];
    for _ in 0..2 {
        assert_eq!(
            resolve_owner(&fixture.pin, &paths),
            OwnerResolution::Disputed(OwnerConflict::Recovery)
        );
        paths.reverse();
    }
}

#[test]
fn detached_records_reject_tampering_and_key_reuse() {
    let fixture = Enrollment::new();
    let root = fixture.verify(&[]).unwrap();
    let next = fixture.classic(4);
    let change = fixture.recovery(&root, &next);
    let proofs = [&fixture.offline[0], &fixture.offline[1], &next]
        .map(|key| change.endorse(&key.secret, &fixture.registry).unwrap());
    assert!(OwnerRecord::new(&change, vec![proofs[0].clone(), proofs[0].clone()]).is_err());
    let record = OwnerRecord::new(&change, proofs.to_vec()).unwrap();
    let mut bytes = record.to_bytes().unwrap();
    assert_eq!(OwnerRecord::from_bytes(&bytes).unwrap(), record);
    bytes.push(0);
    assert!(OwnerRecord::from_bytes(&bytes).is_err());
    assert!(OwnerRecord::from_bytes(&vec![0; limits::MAX_OWNER_RECORD_BYTES + 1]).is_err());
    let future = airc_proto::encode(&(vec![2u8], Vec::<OwnerEndorsement>::new())).unwrap();
    assert_eq!(
        OwnerRecord::from_bytes(&future),
        Err(Error::Invalid("unsupported owner statement version"))
    );

    let mut tampered = change;
    let OwnerChange::Recover { replacement, .. } = &mut tampered else {
        unreachable!()
    };
    replacement.encapsulation = fixture.classic(5).keys.encapsulation;
    let tampered = OwnerRecord::new(&tampered, proofs.to_vec()).unwrap();
    assert!(fixture.verify(&[tampered]).is_err());

    let mut reused = fixture.recovery(&root, &next);
    let OwnerChange::Recover { replacement, .. } = &mut reused else {
        unreachable!()
    };
    replacement.encapsulation = fixture.owner.keys.encapsulation.clone();
    let reused = sign(
        &reused,
        [&fixture.offline[0], &fixture.offline[1], &next],
        &fixture.registry,
    );
    assert!(fixture.verify(&[reused]).is_err());

    let offline = &fixture.offline[0];
    let reuse_signer = fixture.rotation(&root, &fixture.owner, offline);
    assert!(fixture.verify(&[reuse_signer]).is_err());
}

#[test]
fn pin_and_canonical_public_keys_are_required() {
    let fixture = Enrollment::new();
    let root = fixture.verify(&[]).unwrap();
    let other = OwnerChange::Enroll {
        keys: fixture.classic(4).keys,
        recovery: root.recovery().clone(),
    };
    let other_pin = other.enrollment_id(&fixture.registry).unwrap();
    assert_eq!(
        VerifiedOwnerHistory::verify(
            &other_pin,
            std::slice::from_ref(&fixture.root),
            &fixture.registry
        ),
        Err(Error::Invalid("owner enrollment does not match pin"))
    );

    let next = fixture.classic(5);
    let mut replacement = next.keys.clone();
    replacement.encapsulation.bytes[31] |= 0x80;
    let rotate = OwnerChange::Rotate {
        link: link(&root),
        replacement,
    };
    let rotate = sign(&rotate, [&fixture.owner, &next], &fixture.registry);
    assert_eq!(
        fixture.verify(&[rotate]),
        Err(Error::Crypto(airc_crypto::Error::InvalidKey))
    );
}
