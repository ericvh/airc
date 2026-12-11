//! Daemon reconfiguration and journal replay for detached contact histories.

#[path = "owner_contacts/adoption.rs"]
mod adoption;
#[path = "owner_contacts/behaviour.rs"]
mod behaviour;
mod common;

use std::time::Duration;

use airc_api::{
    api::{Peer, Request, Status},
    client, text,
};
use airc_crypto::{Registry, SeededEntropy};
use airc_daemon::state::{Journal, Keys, MigrationAuthority};
use airc_node::Stored;
use airc_proto::owner::{
    OwnerChange, OwnerId, OwnerKeys, OwnerLink, OwnerRecord, RecoveryLink, RecoveryPolicy,
};
use airc_state::Paths;
use common::{Daemon, options};
use serde_json::json;
use tokio::time;

const DEADLINE: Duration = Duration::from_secs(15);

impl Daemon {
    async fn status(&self) -> Status {
        let result = client::call(&self.paths, &Request::Status).await.unwrap();
        serde_json::from_value(result).unwrap()
    }

    async fn peers(&self) -> Vec<Peer> {
        let mut result = client::call(&self.paths, &Request::PeerList).await.unwrap();
        serde_json::from_value(result["peers"].take()).unwrap()
    }

    async fn stop(mut self) {
        time::timeout(DEADLINE, async {
            client::call(&self.paths, &Request::Stop).await.unwrap();
            (&mut self.task).await.unwrap().unwrap();
        })
        .await
        .unwrap();
    }
}

fn directory() -> tempfile::TempDir {
    common::directory("airc-owner-")
}

fn enroll(paths: &Paths) -> (OwnerId, [OwnerRecord; 2]) {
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

fn configure(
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

fn history_records(paths: &Paths, owner: &OwnerId) -> Vec<Vec<Vec<u8>>> {
    let (_, journal) = Journal::open(paths).unwrap();
    journal
        .records
        .into_iter()
        .filter_map(|entry| match entry {
            Stored::OwnerHistory {
                owner: pinned,
                records,
            } if &pinned == owner => Some(records),
            _ => None,
        })
        .collect()
}

#[test]
fn migration_signing_honors_and_persists_configured_retirement() {
    use airc_proto::migration::{
        MigrationOwner, MigrationPolicy, MigrationProposal, MigrationVoter,
    };
    use airc_proto::{ChannelId, MsgId};

    let root = directory();
    let paths = Paths::at(root.path().join("voter"));
    Keys::create(&paths, None).unwrap();
    let registry = Registry::default();
    let keys = Keys::load(&paths, None).unwrap();
    let (owner, records) = enroll(&paths);
    let suite = registry.get(keys.identity.suite).unwrap();
    let source = ChannelId::Group(suite.hash(&[b"voter source"]));
    let policy = MigrationPolicy::new(
        source.clone(),
        1,
        0,
        vec![MigrationVoter {
            owner: MigrationOwner::Enrolled(owner.clone()),
            authority: suite.sig_public(&keys.identity).unwrap(),
        }],
        &registry,
    )
    .unwrap();
    let proposal = MigrationProposal {
        source,
        policy: policy.id(&registry).unwrap(),
        previous: None,
        acl: vec![MsgId(suite.hash(&[b"latest ACL"]))],
        history: suite.hash(&[b"history"]),
        successor: ChannelId::Group(suite.hash(&[b"successor"])),
        successor_version: airc_proto::MAX_ENVELOPE_VERSION,
        roster: suite.hash(&[b"roster"]),
    };

    configure(&paths, &owner, &records[..1], &[], &[]);
    let mut signer = MigrationAuthority::open(&paths, registry.clone()).unwrap();
    signer.pin_policy(&proposal.policy, &policy).unwrap();
    signer.endorse(&proposal, &keys.identity).unwrap();
    drop(signer);

    configure(&paths, &owner, &records, &[], &[]);
    let mut signer = MigrationAuthority::open(&paths, registry.clone()).unwrap();
    assert!(matches!(
        signer.endorse(&proposal, &keys.identity),
        Err(airc_daemon::Error::Node(
            airc_node::Error::UnavailableSigner
        ))
    ));
    drop(signer);

    std::fs::remove_file(paths.dir.join("owner-contacts.yaml")).unwrap();
    let mut signer = MigrationAuthority::open(&paths, registry).unwrap();
    assert!(matches!(
        signer.endorse(&proposal, &keys.identity),
        Err(airc_daemon::Error::Node(
            airc_node::Error::UnavailableSigner
        ))
    ));
}
