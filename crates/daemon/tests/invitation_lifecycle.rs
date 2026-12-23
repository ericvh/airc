//! Full and compact invitations retrieve detached decisions after issuer restart.

use std::collections::BTreeSet;
use std::fs;
use std::time::Duration;

use airc_api::{
    api::{ChannelLifecycle, History, Invite, LifecyclePurge, Request, Role, Status, op},
    client, text,
};
use airc_crypto::{OsEntropy, PublicKey, Registry, SecretKey, suites::Hybrid};
use airc_daemon::state::{IssuedInvite, Journal, Keys, Paths, Saved};
use airc_net::PeerId;
use airc_node::Node;
use airc_proto::{ChannelId, TransportKind};
use airc_runtime::{LifecycleReceiptOutcome, fixtures};

mod common;
use common::compact_has_bytes;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_closed_full_invitation_can_only_retrieve_the_tombstone_after_restart() {
    let directory = common::directory("airc-invitation-close-");
    let issuer_paths = Paths::at(directory.path().join("issuer"));
    let reader_paths = Paths::at(directory.path().join("reader"));
    let wrong_paths = Paths::at(directory.path().join("wrong"));
    Keys::create(&reader_paths, None).unwrap();
    Keys::create(&wrong_paths, None).unwrap();
    let at = text::now_ms();
    let (mut node, group, owner, owner_secret) = issuer_group(&issuer_paths, at);
    let channel = text::channel(&group);
    let proof = fixtures::deletion_proof(&node, &group, &owner_secret);
    let active = [37; 16];
    let expired = [38; 16];
    let consumed = [39; 16];
    let expires_ms = at + 120_000;
    Saved {
        channels: vec![channel.clone()],
        invites: [
            (active, expires_ms, 1),
            (expired, at, 1),
            (consumed, expires_ms, 0),
        ]
        .into_iter()
        .map(|(secret, expiry, uses)| issued(&group, secret, expiry, uses))
        .collect(),
        ..Saved::default()
    }
    .store(&issuer_paths)
    .unwrap();
    let (mut journal, _) = Journal::open(&issuer_paths).unwrap();
    assert_eq!(
        journal
            .record_lifecycle_receipt(&mut node, &group, &proof)
            .unwrap(),
        LifecycleReceiptOutcome::Authorized,
    );
    drop(journal);

    let issuer = common::Daemon::start(&issuer_paths).await;
    // The request flushes committed decisions before answering.
    client::call(&issuer_paths, &Request::Status).await.unwrap();
    let state = Saved::load(&issuer_paths).unwrap();
    assert!(state.invites.is_empty());
    assert_eq!(state.closed_invites.len(), 1);
    let persisted = fs::read_to_string(issuer_paths.saved()).unwrap();
    for secret in [active, expired, consumed] {
        assert!(!persisted.contains(&text::hex(&secret)));
    }
    issuer.stop().await;

    let issuer = common::Daemon::start(&issuer_paths).await;
    let wrong = common::Daemon::start(&wrong_paths).await;
    // The issuer honors the original expiry and use counters.
    for secret in [expired, consumed] {
        let request = invite(&issuer_paths, &group, &owner, secret, expires_ms).await;
        client::call(&wrong_paths, &request).await.unwrap();
    }
    wait_for(|| async { status(&wrong_paths).await.connected > 0 }).await;
    let reader = common::Daemon::start(&reader_paths).await;
    let request = invite(&issuer_paths, &group, &owner, active, expires_ms).await;
    client::call(&reader_paths, &request).await.unwrap();
    wait_for_deletion(&reader_paths, &group).await;
    let members = Request::ChannelMembers(op::ChannelMembers { channel });
    let list = client::call(&wrong_paths, &members).await;
    assert!(!matches!(&list, Err(client::Error::Api(error)) if error.code == "deleted_channel"));
    if let Ok(response) = list {
        assert_eq!(response["members"], serde_json::json!([]));
    }
    assert!(Saved::load(&reader_paths).unwrap().joins.is_empty());
    reader.stop().await;
    wrong.stop().await;
    assert_eq!(
        Journal::inspect_history_purge(&reader_paths).unwrap().0,
        BTreeSet::from([group])
    );
    assert!(
        Journal::inspect_history_purge(&wrong_paths)
            .unwrap()
            .0
            .is_empty()
    );
    issuer.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pending_archive_keeps_the_invitation_route_for_a_later_deletion() {
    let directory = common::directory("airc-invitation-archive-");
    let issuer_paths = Paths::at(directory.path().join("issuer"));
    let reader_paths = Paths::at(directory.path().join("reader"));
    Keys::create(&reader_paths, None).unwrap();
    let at = text::now_ms();
    let (mut node, group, owner, owner_secret) = issuer_group(&issuer_paths, at);
    let deletion = fixtures::deletion_proof(&node, &group, &owner_secret);
    let archive = fixtures::archive_proof(&mut node, &group, &owner_secret);
    let secret = [41; 16];
    let expires_ms = at + 120_000;
    Saved {
        channels: vec![text::channel(&group)],
        invites: vec![issued(&group, secret, expires_ms, 1)],
        ..Saved::default()
    }
    .store(&issuer_paths)
    .unwrap();
    let (mut journal, _) = Journal::open(&issuer_paths).unwrap();
    assert_eq!(
        journal
            .record_lifecycle_receipt(&mut node, &group, &archive)
            .unwrap(),
        LifecycleReceiptOutcome::Authorized,
    );
    drop(journal);
    let destination = directory.path().join("backup");
    assert!(matches!(
        airc_daemon::backup(&issuer_paths, &destination),
        Err(airc_daemon::BackupError::PurgePending),
    ));
    assert!(!destination.exists());

    let issuer = common::Daemon::start(&issuer_paths).await;
    let reader = common::Daemon::start(&reader_paths).await;
    let request = invite(&issuer_paths, &group, &owner, secret, expires_ms).await;
    client::call(&reader_paths, &request).await.unwrap();
    wait_for(|| async {
        let pending = airc_store::read_state_and_tail(&reader_paths.journal()).unwrap();
        pending.records.iter().any(|record| {
            matches!(airc_proto::decode_strict(record),
                Ok(airc_node::Stored::LifecycleReceipt { pending_archive: Some(proof), .. })
                if proof == archive)
        })
    })
    .await;
    assert_eq!(Saved::load(&reader_paths).unwrap().joins.len(), 1);
    reader.stop().await;
    let reader = common::Daemon::start(&reader_paths).await;
    assert_eq!(Saved::load(&reader_paths).unwrap().joins.len(), 1);
    let saved = Saved::load(&issuer_paths).unwrap();
    assert!(saved.invites.is_empty());
    assert_eq!(saved.closed_invites.len(), 1);
    issuer.stop().await;

    let (mut journal, _) = Journal::open(&issuer_paths).unwrap();
    assert_eq!(
        journal
            .record_lifecycle_receipt(&mut node, &group, &deletion)
            .unwrap(),
        LifecycleReceiptOutcome::Authorized,
    );
    drop(journal);
    let issuer = common::Daemon::start(&issuer_paths).await;
    client::call(
        &reader_paths,
        &Request::PeerAdd(op::PeerAdd {
            addr: status(&issuer_paths).await.addr,
        }),
    )
    .await
    .unwrap();
    wait_for_deletion(&reader_paths, &group).await;
    assert!(Saved::load(&reader_paths).unwrap().joins.is_empty());
    reader.stop().await;
    issuer.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compact_invitation_keeps_only_proof_authority_across_archive_and_deletion() {
    let directory = common::directory("airc-compact-lifecycle-");
    let issuer_paths = Paths::at(directory.path().join("issuer"));
    let reader_paths = Paths::at(directory.path().join("reader"));
    let redeemed_paths = Paths::at(directory.path().join("redeemed"));
    let keys = Keys::create_with_suite(&issuer_paths, Hybrid::ID, None).unwrap();
    for paths in [&reader_paths, &redeemed_paths] {
        Keys::create_with_suite(paths, Hybrid::ID, None).unwrap();
    }
    let (mut node, group, _, owner) = group_for(keys, text::now_ms());
    let archive = fixtures::archive_proof(&mut node, &group, &owner);
    let deletion = fixtures::deletion_proof(&node, &group, &owner);
    Saved {
        channels: vec![text::channel(&group)],
        ..Saved::default()
    }
    .store(&issuer_paths)
    .unwrap();
    let (mut journal, _) = Journal::open(&issuer_paths).unwrap();
    journal.append(&node.take_stored()).unwrap();
    drop(journal);

    let issuer = common::Daemon::start(&issuer_paths).await;
    let active = compact_invite(&issuer_paths, &group, 120_000, 2).await;
    let consumed = compact_invite(&issuer_paths, &group, 120_000, 1).await;
    let redeemed = common::Daemon::start(&redeemed_paths).await;
    client::call(&redeemed_paths, &compact_join(&consumed))
        .await
        .unwrap();
    redeemed.stop().await;
    issuer.stop().await;

    let (mut journal, _) = Journal::open(&issuer_paths).unwrap();
    assert_eq!(
        journal
            .record_lifecycle_receipt(&mut node, &group, &archive)
            .unwrap(),
        LifecycleReceiptOutcome::Authorized,
    );
    drop(journal);
    let destination = directory.path().join("stopped-backup");
    assert!(matches!(
        airc_daemon::backup(&issuer_paths, &destination),
        Err(airc_daemon::BackupError::PurgePending),
    ));
    assert!(!destination.exists());

    let issuer = common::Daemon::start(&issuer_paths).await;
    let reader = common::Daemon::start(&reader_paths).await;
    client::call(
        &reader_paths,
        &Request::PeerAdd(op::PeerAdd {
            addr: status(&issuer_paths).await.addr,
        }),
    )
    .await
    .unwrap();
    for (token, error) in [
        (&consumed, "compact_refused"),
        (&active, "archived_channel"),
    ] {
        let response = client::call(&reader_paths, &compact_join(token)).await;
        assert!(
            matches!(&response, Err(client::Error::Api(e)) if e.code == error),
            "expected {error}, got {response:?}"
        );
    }
    let members = Request::ChannelMembers(op::ChannelMembers {
        channel: text::channel(&group),
    });
    assert!(matches!(client::call(&reader_paths, &members).await,
        Err(client::Error::Api(error)) if error.code == "unknown_channel"));
    assert!(Saved::load(&reader_paths).unwrap().channels.is_empty());
    let secret = airc_proto::encode(&active.capability.secret).unwrap();
    assert!(compact_has_bytes(&reader_paths, &secret));
    assert!(!compact_has_bytes(&issuer_paths, &secret));
    reader.stop().await;
    issuer.stop().await;
    let reader = common::Daemon::start(&reader_paths).await;
    assert!(matches!(client::call(&reader_paths, &members).await,
        Err(client::Error::Api(error)) if error.code == "unknown_channel"));
    reader.stop().await;
    airc_daemon::backup(&issuer_paths, &destination).unwrap();

    let (_, _, archive_permit) = node.lifecycle_reply(&group).unwrap();
    let (mut journal, _) = Journal::open(&issuer_paths).unwrap();
    assert_eq!(
        journal
            .record_lifecycle_receipt(&mut node, &group, &deletion)
            .unwrap(),
        LifecycleReceiptOutcome::Authorized,
    );
    assert!(!archive_permit.is_valid());
    drop(journal);
    let issuer = common::Daemon::start(&issuer_paths).await;
    let reader = common::Daemon::start(&reader_paths).await;
    client::call(
        &reader_paths,
        &Request::PeerAdd(op::PeerAdd {
            addr: status(&issuer_paths).await.addr,
        }),
    )
    .await
    .unwrap();
    wait_for_deletion(&reader_paths, &group).await;
    reader.stop().await;
    assert!(!compact_has_bytes(&reader_paths, &secret));
    for file in [
        reader_paths.journal(),
        reader_paths.journal().with_extension("db-wal"),
    ] {
        match fs::read(file) {
            Ok(bytes) => assert!(!bytes.windows(secret.len()).any(|part| part == secret)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => panic!("{error}"),
        }
    }
    assert_eq!(
        Journal::inspect_history_purge(&reader_paths).unwrap(),
        (BTreeSet::from([group]), false)
    );
    issuer.stop().await;
}

async fn compact_invite(
    paths: &Paths,
    group: &ChannelId,
    ttl_ms: u64,
    uses: u32,
) -> text::compact::Invitation {
    let response = client::call(
        paths,
        &Request::ChannelInviteCompact(op::ChannelInviteCompact {
            channel: text::channel(group),
            role: Role::Writer,
            history: History::Full,
            ttl_ms,
            uses,
        }),
    )
    .await
    .unwrap();
    let invite: Invite = serde_json::from_value(response).unwrap();
    text::compact::parse_invitation(&invite.invite).unwrap()
}

fn compact_join(invite: &text::compact::Invitation) -> Request {
    Request::ChannelJoin(op::ChannelJoin {
        channel: text::compact::invitation(invite).unwrap(),
    })
}

fn issuer_group(paths: &Paths, at: u64) -> (Node, ChannelId, PublicKey, SecretKey) {
    group_for(Keys::create(paths, None).unwrap(), at)
}

fn group_for(keys: Keys, at: u64) -> (Node, ChannelId, PublicKey, SecretKey) {
    let mut node = Node::new(
        Registry::default(),
        PeerId(Vec::new()),
        TransportKind::InMemory,
        Box::new(OsEntropy),
    );
    let owner = node
        .add_identity(keys.identity.clone(), keys.kem, &[], at)
        .unwrap();
    let group = node
        .create_channel(&owner, "Closed", &[], fixtures::retry_key(1), at)
        .unwrap();
    (node, group, owner, keys.identity)
}

fn issued(group: &ChannelId, secret: [u8; 16], expires_ms: u64, uses: u32) -> IssuedInvite {
    IssuedInvite {
        secret: text::hex(&secret),
        channel: text::channel(group),
        writer: true,
        full_history: true,
        expires_ms,
        uses,
    }
}

async fn status(paths: &Paths) -> Status {
    serde_json::from_value(client::call(paths, &Request::Status).await.unwrap()).unwrap()
}

async fn invite(
    issuer: &Paths,
    group: &ChannelId,
    owner: &PublicKey,
    secret: [u8; 16],
    expires_ms: u64,
) -> Request {
    Request::ChannelJoin(op::ChannelJoin {
        channel: text::invite(&text::Invite {
            channel: group.clone(),
            inviter: owner.clone(),
            addr: text::parse_peer_addr(&status(issuer).await.addr).unwrap(),
            secret,
            expires_ms,
            peer_auth: Keys::public(issuer).unwrap().peer_auth,
            name: None,
        }),
    })
}

/// Waits until the group is deleted and the journal and managed state have
/// finished its local purge.
async fn wait_for_deletion(paths: &Paths, group: &ChannelId) {
    let members = Request::ChannelMembers(op::ChannelMembers {
        channel: text::channel(group),
    });
    let lifecycle = Request::ChannelLifecycleStatus(op::ChannelLifecycleStatus {
        channel: text::channel(group),
    });
    wait_for(|| async {
        matches!(
            client::call(paths, &members).await,
            Err(client::Error::Api(error)) if error.code == "deleted_channel"
        ) && client::call(paths, &lifecycle)
            .await
            .ok()
            .and_then(|reply| serde_json::from_value::<ChannelLifecycle>(reply).ok())
            .is_some_and(|reply| reply.purge == LifecyclePurge::Complete)
    })
    .await;
}

#[track_caller]
fn wait_for<F, Fut>(check: F) -> impl Future<Output = ()>
where
    F: Fn() -> Fut,
    Fut: Future<Output = bool>,
{
    let caller = std::panic::Location::caller();
    async move {
        tokio::time::timeout(Duration::from_secs(25), async {
            while !check().await {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for the fixture at {caller}"));
    }
}
