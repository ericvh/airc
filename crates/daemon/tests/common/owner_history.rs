//! Signed enrollment and recovery fixtures for daemon tests.

use airc_api::text;
use airc_crypto::{Registry, SeededEntropy};
use airc_daemon::state::Keys;
use airc_proto::owner::{
    OwnerChange, OwnerId, OwnerKeys, OwnerLink, OwnerRecord, RecoveryLink, RecoveryPolicy,
};
use airc_state::Paths;
use serde_json::json;

pub(super) fn enroll(paths: &Paths) -> (OwnerId, [OwnerRecord; 2]) {
    let registry = Registry::default();
    let held = Keys::load(paths, None).unwrap();
    let public = Keys::public(paths).unwrap();
    let suite = registry.get(public.identity.suite).unwrap();
    let mut entropy = SeededEntropy::new(b"daemon contact recovery fixture");
    let (offline, recovery_signer) = suite.sig_keygen(&mut entropy).unwrap();
    let (next, signing) = suite.sig_keygen(&mut entropy).unwrap();
    let (_, encapsulation) = suite.kem_keygen(&mut entropy).unwrap();
    let current = OwnerKeys {
        signing: public.identity,
        encapsulation: public.kem,
    };
    let enroll = OwnerChange::Enroll {
        keys: current.clone(),
        recovery: RecoveryPolicy::new(1, vec![recovery_signer], &registry).unwrap(),
    };
    let owner = enroll.enrollment_id(&registry).unwrap();
    let sign = |change: &OwnerChange, signers: [&airc_crypto::SecretKey; 2]| {
        let proofs = signers
            .into_iter()
            .map(|key| change.endorse(key, &registry).unwrap())
            .collect();
        OwnerRecord::new(change, proofs).unwrap()
    };
    let root = sign(&enroll, [&held.identity, &offline]);
    let recover = OwnerChange::Recover {
        link: OwnerLink {
            owner: owner.clone(),
            previous: owner.0.clone(),
            sequence: 1,
            current,
        },
        authority: RecoveryLink {
            previous: owner.0.clone(),
            sequence: 1,
        },
        replacement: OwnerKeys {
            signing,
            encapsulation,
        },
    };
    (owner, [root, sign(&recover, [&offline, &next])])
}

pub(super) fn configure(
    paths: &Paths,
    owner: &OwnerId,
    records: &[OwnerRecord],
    watch: &[String],
    share: &[String],
) {
    let records: Vec<_> = records
        .iter()
        .map(|record| text::hex(&record.to_bytes().unwrap()))
        .collect();
    let config = json!({
        "version": 1,
        "owners": [{"id": text::owner(owner), "records": records, "watch": watch, "share": share}]
    });
    std::fs::write(paths.dir.join("owner-contacts.yaml"), config.to_string()).unwrap();
}
