//! Lifecycle requests exercised through the local socket with detached approvals.

#[path = "invitation.rs"]
mod invitation;

use std::time::Duration;

use airc_api::{api, client, text};
use airc_crypto::{OsEntropy, Registry};
use airc_daemon::state::{Journal, Keys, Paths, Saved};
use airc_net::PeerId;
use airc_node::Node;
use airc_proto::lifecycle::{
    ArchiveBoundary, LifecycleApprover, LifecycleAuthorityHead, LifecycleEvidence, LifecycleProof,
    LifecycleProofRef, LifecycleStatement,
};
use airc_proto::{ChannelId, Content, Envelope, TransportKind, decode_strict};
use airc_runtime::fixtures;
use cucumber::{World, given, then, when};
use serde_json::json;

use super::{Local, wire::Socket};
use crate::common::Daemon;

#[derive(Debug, Default, World)]
struct Lifecycle {
    local: Local,
    invitation: Option<invitation::Fixture>,
    compact_invites: Option<[api::Invite; 2]>,
    join_progress: Vec<u8>,
    other_join: String,
    peer_owner: Option<Daemon>,
    desktop_lock: Option<std::fs::File>,
    channel: String,
    name: String,
    proof: Vec<u8>,
    digest: String,
    uploaded: usize,
    competing: Option<(Vec<u8>, String)>,
    confirmation: Option<api::LifecycleSubmission>,
    draft: Option<LifecycleStatement>,
    preview: Option<api::ChannelArchivePreview>,
    error: Option<api::Error>,
    wait_helper: Option<String>,
    subchannel: Option<String>,
    pending_reads: Vec<(Socket, bool)>,
}

impl Lifecycle {
    async fn status(&self) -> api::ChannelLifecycle {
        self.local
            .running()
            .request(api::Request::ChannelLifecycleStatus(
                api::op::ChannelLifecycleStatus {
                    channel: self.channel.clone(),
                },
            ))
            .await
    }

    fn submission(&self, offset: usize, end: usize, digest: &str) -> api::Request {
        api::Request::ChannelLifecycleSubmit(api::op::ChannelLifecycleSubmit {
            channel: self.channel.clone(),
            digest: digest.to_owned(),
            total_bytes: self.proof.len().try_into().unwrap(),
            offset: offset.try_into().unwrap(),
            part: text::hex(&self.proof[offset..end]),
        })
    }
}

#[given(regex = r"^the primary identity creates the lifecycle group (\w+)$")]
async fn group(s: &mut Lifecycle, name: String) {
    s.local.start().await;
    s.channel = s.local.running().create_group(&name).await.channel;
    s.name = name;
}

#[when(regex = r"^the primary identity prepares (an archive|a deletion)$")]
async fn prepare(s: &mut Lifecycle, action: String) {
    let daemon = s.local.running();
    let proposal = if action == "an archive" {
        let preview: api::ChannelArchivePreview = daemon
            .request(api::Request::ChannelArchivePreview(
                api::op::ChannelArchivePreview {
                    channel: s.channel.clone(),
                    accept_partial: false,
                    wait_ms: 0,
                },
            ))
            .await;
        let proposal = preview.proposal.clone().unwrap();
        s.preview = Some(preview);
        proposal
    } else {
        s.preview = None;
        daemon
            .request(api::Request::ChannelDeletePrepare(
                api::op::ChannelDeletePrepare {
                    channel: s.channel.clone(),
                },
            ))
            .await
    };
    assert_eq!(proposal.channel, s.channel);
    assert_eq!(proposal.name, s.name);
    let registry = Registry::default();
    let id: ChannelId = text::parse_channel(&s.channel).unwrap();
    let statement =
        LifecycleStatement::from_bytes(&text::unhex(&proposal.statement).unwrap(), &registry)
            .unwrap();
    let genesis = decode_strict(&text::unhex(&proposal.genesis).unwrap()).unwrap();
    let boundary = s.preview.as_ref().map(|preview| {
        ArchiveBoundary::from_bytes(
            &text::unhex(&preview.boundary).unwrap(),
            statement.action(),
            &registry,
        )
        .unwrap()
    });
    let owner_key = Keys::load(&daemon.paths, None).unwrap().identity;
    let approval = statement
        .endorse(
            LifecycleApprover::CreatingOwner,
            LifecycleAuthorityHead::Genesis,
            &owner_key,
            &registry,
        )
        .unwrap();
    s.proof = LifecycleProof::new(
        statement.clone(),
        LifecycleEvidence {
            genesis,
            boundary,
            approvals: vec![approval],
            seat_transfers: Vec::new(),
            owner_history: Vec::new(),
        },
        &registry,
    )
    .unwrap()
    .to_bytes(&registry)
    .unwrap();
    s.digest = text::hex(
        &LifecycleProofRef::new(id, &s.proof, &registry)
            .unwrap()
            .digest
            .bytes,
    );
    s.draft = Some(statement);
    s.uploaded = 0;
}

#[then("the draft identifies the exact group and held boundary")]
fn draft(s: &mut Lifecycle) {
    let draft = s.draft.as_ref().unwrap();
    let preview = s.preview.as_ref().unwrap();
    assert_eq!(text::channel(draft.channel()), s.channel);
    assert_eq!(preview.channel, s.channel);
    assert_eq!(preview.name, s.name);
    assert!(!preview.partial);
    assert_eq!(preview.heads.len(), 1);
    assert!(preview.gaps.is_empty());
    assert!(preview.excluded.is_empty());
}

#[when("the primary identity uploads and repeats the first proof part")]
async fn first_part(s: &mut Lifecycle) {
    let next = s.proof.len() / 2;
    let request = s.submission(0, next, &s.digest);
    for _ in 0..2 {
        let reply: api::LifecycleSubmission = s.local.running().request(request.clone()).await;
        assert_eq!(reply.received as usize, next);
        assert!(reply.status.is_none());
    }
    s.uploaded = next;
}

#[when("the primary identity completes the proof upload")]
async fn complete(s: &mut Lifecycle) {
    let request = s.submission(s.uploaded, s.proof.len(), &s.digest);
    s.confirmation = None;
    for _ in 0..2 {
        let reply: api::LifecycleSubmission = s.local.running().request(request.clone()).await;
        assert_eq!(reply.received as usize, s.proof.len());
        if let Some(previous) = &s.confirmation {
            assert_eq!(reply.disposition, previous.disposition);
            assert_eq!(
                reply.status.as_ref().unwrap().proof,
                previous.status.as_ref().unwrap().proof
            );
        }
        s.confirmation = Some(reply);
    }
}

#[then(regex = r"^the local lifecycle reports (open|archived|deleted)$")]
async fn status(s: &mut Lifecycle, state: String) {
    let reply = s.status().await;
    assert_eq!(reply.channel, s.channel);
    assert_eq!(serde_json::to_value(reply.state).unwrap(), state);
    assert!(reply.awaiting_history.is_none());
}

#[when("the lifecycle daemon restarts")]
async fn restart(s: &mut Lifecycle) {
    let daemon = s.local.daemon.take().unwrap();
    let paths = daemon.paths.clone();
    daemon.stop().await;
    s.local.daemon = Some(Daemon::start(&paths).await);
}

#[then("the journal and managed state finish local purge")]
async fn purge(s: &mut Lifecycle) {
    tokio::time::timeout(Duration::from_secs(12), async {
        while s.status().await.purge != api::LifecyclePurge::Complete {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap();
    let paths = &s.local.running().paths;
    let id = text::parse_channel(&s.channel).unwrap();
    let (deleted, pending) = Journal::inspect_history_purge(paths).unwrap();
    assert!(deleted.contains(&id));
    assert!(!pending);
    assert!(!Saved::load(paths).unwrap().channels.contains(&s.channel));
}

#[then(regex = r"^group writes fail with (\w+)$")]
async fn write_error(s: &mut Lifecycle, code: String) {
    let reply = s
        .local
        .running()
        .try_call(json!({"op":"message_send", "channel":s.channel, "text":"after closure"}))
        .await;
    assert!(
        matches!(&reply, Err(client::Error::Api(error)) if error.code == code),
        "{reply:?}"
    );
}

#[when("a helper attempts to submit the proof")]
async fn helper(s: &mut Lifecycle) {
    let helper = s.local.admit(&s.channel, "writer").await;
    let mut socket = Socket::connect(&s.local.running().paths).await;
    socket.bind(&helper.identity).await;
    let request = s.submission(0, s.proof.len(), &s.digest);
    s.error = Some(
        socket
            .call(serde_json::to_value(request).unwrap())
            .await
            .unwrap_err(),
    );
}

#[when(
    regex = r"^the primary identity submits the proof (with a different digest|to a different group)$"
)]
async fn mismatched_proof(s: &mut Lifecycle, error: String) {
    let daemon = s.local.running();
    let (target, digest) = if error == "to a different group" {
        let other = daemon.create_group("Other").await.channel;
        let id = text::parse_channel(&other).unwrap();
        let reference = LifecycleProofRef::new(id, &s.proof, &Registry::default()).unwrap();
        (other, text::hex(&reference.digest.bytes))
    } else {
        (s.channel.clone(), "00".repeat(s.digest.len() / 2))
    };
    let mut request = s.submission(0, s.proof.len(), &digest);
    let api::Request::ChannelLifecycleSubmit(api::op::ChannelLifecycleSubmit { channel, .. }) =
        &mut request
    else {
        unreachable!()
    };
    *channel = target;
    let Err(client::Error::Api(error)) = client::call(&daemon.paths, &request).await else {
        panic!("the daemon should reject mismatched evidence");
    };
    s.error = Some(error);
}

#[then(regex = r"^the lifecycle request fails with (\w+)$")]
fn request_error(s: &mut Lifecycle, code: String) {
    assert_eq!(s.error.take().unwrap().code, code);
}

#[when("the primary identity prepares a competing archive after another message")]
async fn competing(s: &mut Lifecycle) {
    let registry = Registry::default();
    let first = s.draft.as_ref().unwrap().commitment(&registry).unwrap();
    let mut other = (std::mem::take(&mut s.proof), std::mem::take(&mut s.digest));
    s.local.send(&s.channel, None, "more history", &[]).await;
    prepare(s, "an archive".into()).await;
    let second = s.draft.as_ref().unwrap().commitment(&registry).unwrap();
    assert_ne!(first, second);
    if first < second {
        std::mem::swap(&mut s.proof, &mut other.0);
        std::mem::swap(&mut s.digest, &mut other.1);
    }
    s.competing = Some(other);
}

#[when("the primary identity switches to the competing proof")]
fn switch_proof(s: &mut Lifecycle) {
    (s.proof, s.digest) = s.competing.take().unwrap();
    s.uploaded = 0;
}

#[then(regex = r"^the upload reports the proof as (selected|superseded)$")]
fn disposition(s: &mut Lifecycle, expected: String) {
    let result = s.confirmation.as_ref().unwrap();
    assert_eq!(
        serde_json::to_value(result.disposition.unwrap()).unwrap(),
        expected
    );
    let selected = result.status.as_ref().unwrap().proof.as_deref();
    assert_eq!(selected == Some(s.digest.as_str()), expected == "selected");
}

#[given("the primary identity holds a group with a history gap")]
async fn gap(s: &mut Lifecycle) {
    let paths = Paths::at(s.local.directory.path().join("daemon"));
    let keys = Keys::create(&paths, None).unwrap();
    let mut node = Node::new(
        Registry::default(),
        PeerId(Vec::new()),
        TransportKind::InMemory,
        Box::new(OsEntropy),
    );
    let at = text::now_ms();
    let author = node.add_identity(keys.identity, keys.kem, &[], at).unwrap();
    let channel = node
        .create_channel(&author, "Incomplete", &[], fixtures::retry_key(1), at)
        .unwrap();
    for (number, content) in [(2, "missing"), (3, "held later")] {
        node.send(
            &author,
            &channel,
            Content::text(content),
            None,
            fixtures::retry_key(number),
            at,
        )
        .unwrap();
    }
    let mut records = node.take_stored();
    records.retain(|record| {
        record.envelope().is_none_or(|signed| {
            Envelope::open(signed, node.registry())
                .unwrap()
                .envelope
                .seq
                != 1
        })
    });
    let (mut journal, _) = Journal::open(&paths).unwrap();
    journal.append(&records).unwrap();
    drop(journal);
    s.channel = text::channel(&channel);
    Saved {
        channels: vec![s.channel.clone()],
        ..Saved::default()
    }
    .store(&paths)
    .unwrap();
    s.local.daemon = Some(Daemon::start(&paths).await);
}

#[when(
    regex = r"^the primary identity previews the group (and accepts|without accepting) partial history$"
)]
async fn partial_preview(s: &mut Lifecycle, acceptance: String) {
    s.preview = Some(
        s.local
            .running()
            .request(api::Request::ChannelArchivePreview(
                api::op::ChannelArchivePreview {
                    channel: s.channel.clone(),
                    accept_partial: acceptance == "and accepts",
                    wait_ms: 25,
                },
            ))
            .await,
    );
}

#[then(regex = r"^the preview reports a gap and (includes|withholds) the statement$")]
fn gap_preview(s: &mut Lifecycle, statement: String) {
    let preview = s.preview.as_ref().unwrap();
    assert!(preview.partial);
    assert!(!preview.gaps.is_empty());
    assert_eq!(preview.proposal.is_some(), statement == "includes");
}

#[tokio::test]
async fn scenarios() {
    cucumber::Features::<Lifecycle>::new("AIRC_DAEMON_SCENARIO", FEATURES)
        .after(|state, passed| {
            Box::pin(async move {
                state.local.finish(passed).await;
            })
        })
        .run()
        .await;
}

const FEATURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/features/local-requests/lifecycle.feature"
);
cucumber::step_usage_test!(Lifecycle, FEATURES);

#[given("a helper has reader access to the group")]
async fn wait_helper(s: &mut Lifecycle) {
    s.wait_helper = Some(s.local.admit(&s.channel, "reader").await.identity);
}

#[when("the primary identity opens a sub-channel")]
async fn late_subchannel(s: &mut Lifecycle) {
    let written: api::Written = s
        .local
        .primary(json!({
            "op": "subchannel_create",
            "channel": s.channel,
            "name": "late",
        }))
        .await;
    s.subchannel = Some(written.id);
}

#[when("clients wait for new messages in the group and sub-channel")]
async fn wait_for_messages(s: &mut Lifecycle) {
    let subchannel = s.subchannel.as_deref().unwrap();
    let helper = s.wait_helper.as_deref().unwrap();
    for (sub, helper) in [
        (None, None),
        (Some(subchannel), None),
        (None, Some(helper)),
        (Some(subchannel), Some(helper)),
    ] {
        let mut socket = Socket::connect(&s.local.running().paths).await;
        if let Some(helper) = helper {
            socket.bind(helper).await;
        }
        let request = json!({"op": "message_read", "channel": s.channel, "sub": sub});
        let page: api::Messages =
            serde_json::from_value(socket.call(request.clone()).await.unwrap()).unwrap();
        assert!(!page.more);
        let mut wait = request;
        wait["after"] = json!(page.next);
        wait["wait_ms"] = json!(60_000);
        socket.send(wait).await;
        socket.assert_pending().await;
        s.pending_reads.push((socket, helper.is_some()));
    }
}

#[then(regex = r"^the message waits end with (\w+)$")]
async fn terminal_reads(s: &mut Lifecycle, code: String) {
    for (mut socket, bound) in s.pending_reads.drain(..) {
        let error = socket.reply().await.unwrap_err();
        assert_eq!(error.code, code);
        assert!(!error.retryable);
        if bound && code == "deleted_channel" {
            socket.assert_closed().await;
        }
    }
}

const MESSAGE: &str = "Before deletion";
const COUNTDOWN: &str = "Countdown before deletion";

#[given("a member backs up the group with a message and a countdown and goes offline")]
async fn member_backup(s: &mut Lifecycle) {
    let dir = s.local.directory.path();
    let paths = Paths::at(dir.join("member"));
    let member = Daemon::create(&paths, false).await;
    let owner = s.local.running();
    member.join_writer(owner, &s.channel).await;
    member.wait_for_admission(&s.channel).await;
    owner.deliver(&member, &s.channel, MESSAGE, &mut 0).await;
    std::fs::write(
        paths.gui_settings(),
        serde_json::to_vec(&json!({
            "version": airc_state::settings::desktop::VERSION,
            "countdowns": [{"channel": s.channel, "at_ms": 60_000, "text": COUNTDOWN}]
        }))
        .unwrap(),
    )
    .unwrap();
    let _: api::Backup = member
        .request(api::Request::DaemonBackup(api::op::DaemonBackup {
            to: api::BackupPath::from_path(&dir.join("before")),
        }))
        .await;
    member.stop().await;
}

#[when("the owner restores a backup taken after purge")]
async fn restore_after(s: &mut Lifecycle) {
    let owner = s.local.daemon.take().unwrap();
    let paths = owner.paths.clone();
    owner.stop().await;
    let copy = Paths::at(s.local.directory.path().join("after"));
    airc_daemon::backup(&paths, &copy.dir).unwrap();
    s.local.daemon = Some(Daemon::start(&copy).await);
}

#[then("the restored daemon holds the signed deletion and refuses group reads")]
async fn restored_deletion(s: &mut Lifecycle) {
    let status = s.status().await;
    assert_eq!(status.state, api::ChannelLifecycleState::Deleted);
    assert_eq!(status.proof.as_deref(), Some(s.digest.as_str()));
    let read = s
        .local
        .running()
        .try_call(json!({"op":"message_read","channel":s.channel}))
        .await;
    assert!(
        matches!(&read, Err(client::Error::Api(error)) if error.code == "deleted_channel"),
        "{read:?}"
    );
}

#[when("the member restores the older backup offline")]
async fn restore_before(s: &mut Lifecycle) {
    s.local.daemon.take().unwrap().stop().await;
    let copy = Paths::at(s.local.directory.path().join("before"));
    s.local.daemon = Some(Daemon::start(&copy).await);
}

#[then("the member can read the message and the countdown remains")]
async fn before_reconnect(s: &mut Lifecycle) {
    let page: api::Messages = s
        .local
        .primary(json!({"op":"message_read","channel":s.channel}))
        .await;
    assert!(page.items.iter().any(|item| item.text == MESSAGE));
    assert!(
        std::fs::read_to_string(s.local.running().paths.gui_settings())
            .unwrap()
            .contains(COUNTDOWN)
    );
}

#[when("the member reconnects to the restored owner with desktop cleanup blocked")]
async fn reconnect(s: &mut Lifecycle) {
    let lock = s.local.running().paths.dir.join("gui.yaml.lock");
    s.desktop_lock = Some(airc_state::upgrade::lock(&lock).unwrap());
    let owner = Daemon::start(&Paths::at(s.local.directory.path().join("after"))).await;
    s.local
        .running()
        .call(json!({"op":"peer_add","addr":owner.status().await.addr}))
        .await;
    tokio::time::timeout(Duration::from_secs(30), async {
        while s.status().await.state == api::ChannelLifecycleState::Open {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("the member did not learn the deletion");
    s.peer_owner = Some(owner);
}

#[then(regex = r"^the owner sees the member's proof receipt (alone|and signed deletion claim)$")]
async fn peer_claim(s: &mut Lifecycle, expected: String) {
    let owner = s.peer_owner.as_ref().unwrap();
    let applied = expected != "alone";
    let member = s.local.running().status().await.endpoint;
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let status: api::ChannelLifecycle = owner
                .request(api::Request::ChannelLifecycleStatus(
                    api::op::ChannelLifecycleStatus {
                        channel: s.channel.clone(),
                    },
                ))
                .await;
            assert_eq!(status.proof.as_deref(), Some(s.digest.as_str()));
            let claimed = status.deletion_claim_peers.contains(&member);
            if !applied {
                assert!(!claimed);
            }
            if status.proof_peers.contains(&member) && claimed == applied {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("missing proof receipt or signed deletion claim");
    if applied {
        s.peer_owner.take().unwrap().stop().await;
    } else {
        assert_eq!(s.status().await.purge, api::LifecyclePurge::Pending);
    }
}

#[when("the member releases the desktop settings lock")]
fn release_desktop(s: &mut Lifecycle) {
    drop(s.desktop_lock.take().unwrap());
}

#[then("the member's countdown is gone")]
fn countdown_removed(s: &mut Lifecycle) {
    assert!(
        !std::fs::read_to_string(s.local.running().paths.gui_settings())
            .unwrap()
            .contains(COUNTDOWN)
    );
}
