//! Unused invitations after group closure.

use std::time::Duration;

use airc_api::{api, client, text};
use airc_crypto::suites::Hybrid;
use airc_daemon::state::{Journal, Keys, Paths, Saved};
use cucumber::{given, then, when};
use serde_json::json;
use tokio::time;

use super::{Daemon, Lifecycle, complete, prepare};

const JOIN_PROGRESS: &[u8] = b"join-observations/v1";

#[derive(Debug)]
pub(super) struct Fixture {
    holder: Daemon,
    invitee: Daemon,
    invite: api::Invite,
    compact: bool,
    issuer_addr: String,
}

async fn issue(issuer: &Daemon, channel: &str, compact: bool, ttl_ms: u64) -> api::Invite {
    let op = if compact {
        "channel_invite_compact"
    } else {
        "channel_invite"
    };
    let invite = issuer
        .call(json!({
            "op": op, "channel": channel, "role": "reader", "history": "full",
            "ttl_ms": ttl_ms, "uses": 1
        }))
        .await;
    serde_json::from_value(invite).unwrap()
}

#[given(regex = r"^the issuer has given the invitee an unused (full|compact) invitation$")]
async fn invitation(s: &mut Lifecycle, format: String) {
    let dir = s.local.directory.path();
    let issuer_paths = Paths::at(dir.join("issuer"));
    let holder_paths = Paths::at(dir.join("holder"));
    let invitee_paths = Paths::at(dir.join("invitee"));
    for paths in [&issuer_paths, &holder_paths, &invitee_paths] {
        Keys::create_with_suite(paths, Hybrid::ID, None).unwrap();
    }
    let issuer = Daemon::start(&issuer_paths).await;
    let holder = Daemon::start(&holder_paths).await;
    s.name = "Release".into();
    s.channel = issuer.create_group(&s.name).await.channel;
    holder.join_writer(&issuer, &s.channel).await;
    holder.wait_for_admission(&s.channel).await;
    let compact = format == "compact";
    s.invitation = Some(Fixture {
        holder,
        invitee: Daemon::start(&invitee_paths).await,
        invite: issue(&issuer, &s.channel, compact, 300_000).await,
        compact,
        issuer_addr: issuer.status().await.addr,
    });
    s.local.daemon = Some(issuer);
}

async fn wait_for_proof(daemon: &Daemon, s: &Lifecycle) {
    let request = api::Request::ChannelLifecycleStatus(api::op::ChannelLifecycleStatus {
        channel: s.channel.clone(),
    });
    time::timeout(Duration::from_secs(45), async {
        loop {
            match client::call(&daemon.paths, &request).await {
                Ok(value) => {
                    let status: api::ChannelLifecycle = serde_json::from_value(value).unwrap();
                    if status.state == api::ChannelLifecycleState::Deleted {
                        assert!(status.awaiting_history.is_none());
                        assert_eq!(status.proof.as_deref(), Some(s.digest.as_str()));
                        return;
                    }
                }
                Err(client::Error::Api(e)) if e.code == "unknown_channel" => {}
                Err(error) => panic!("{error}"),
            }
            time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("the signed deletion did not arrive");
}

#[given("another member holds the signed deletion while the issuer is offline")]
async fn offline(s: &mut Lifecycle) {
    prepare(s, "a deletion".into()).await;
    complete(s).await;
    let fixture = s.invitation.as_ref().unwrap();
    wait_for_proof(&fixture.holder, s).await;
    s.local.daemon.take().unwrap().stop().await;
}

#[when("the invitee tries to join and exchanges messages with the holder in another group")]
async fn try_join(s: &mut Lifecycle) {
    let f = s.invitation.as_ref().unwrap();
    let control = f.holder.create_group("Control").await.channel;
    f.invitee.join_writer(&f.holder, &control).await;
    f.invitee.wait_for_admission(&control).await;
    if f.compact {
        // Compact tokens carry no direct loopback address.
        f.invitee
            .call(json!({"op":"peer_add", "addr":f.issuer_addr}))
            .await;
    }
    let result = client::call(
        &f.invitee.paths,
        &api::Request::ChannelJoin(api::op::ChannelJoin {
            channel: f.invite.invite.clone(),
        }),
    )
    .await;
    if f.compact {
        assert!(
            matches!(&result, Err(client::Error::Api(e)) if e.code == "compact_exchange"),
            "{result:?}"
        );
    } else {
        result.unwrap();
    }
    f.invitee.deliver(&f.holder, &control, "ping", &mut 0).await;
    f.holder.deliver(&f.invitee, &control, "pong", &mut 0).await;
}

#[then("the invitation remains pending without membership or a deletion proof")]
async fn pending(s: &mut Lifecycle) {
    let f = s.invitation.as_ref().unwrap();
    let group = listed_join(&f.invitee, &s.channel).await;
    assert!(!group.member);
    assert!(pending_stage(&group), "{:?}", group.join_stage);
    if f.compact {
        assert!(group.can_cancel_join);
    } else {
        assert!(
            Saved::load(&f.invitee.paths)
                .unwrap()
                .joins
                .contains(&f.invite.invite)
        );
    }
    let status = f
        .invitee
        .try_call(json!({"op":"channel_lifecycle_status","channel":s.channel}))
        .await;
    if f.compact {
        assert!(
            matches!(&status, Err(client::Error::Api(e)) if e.code == "unknown_channel"),
            "{status:?}"
        );
    } else {
        assert_eq!(status.unwrap()["state"], "open");
    }
}

#[when("the invitee starts another join after the other holder goes offline")]
async fn other_join(s: &mut Lifecycle) {
    let f = s.invitation.take().unwrap();
    s.other_join = f.holder.create_group("Later").await.channel;
    let other = issue(&f.holder, &s.other_join, false, 300_000).await;
    f.holder.stop().await;
    let pending: api::Channel = f
        .invitee
        .request(api::Request::ChannelJoin(api::op::ChannelJoin {
            channel: other.invite,
        }))
        .await;
    assert!(!pending.member && pending.join_stage.is_some());
    s.join_progress = airc_store::read_private(&f.invitee.paths.journal(), JOIN_PROGRESS)
        .unwrap()
        .unwrap();
    s.local.daemon = Some(f.invitee);
}

#[when("the issuer returns and the invitee reconnects")]
async fn reconnect(s: &mut Lifecycle) {
    let issuer = Daemon::start(&Paths::at(s.local.directory.path().join("issuer"))).await;
    connect_issuer(s, issuer).await;
}

async fn connect_issuer(s: &mut Lifecycle, issuer: Daemon) {
    s.local
        .running()
        .call(json!({"op":"peer_add","addr":issuer.status().await.addr}))
        .await;
    s.peer_owner = Some(issuer);
}

#[then("the invitee receives the signed deletion and cannot read the group")]
async fn deleted(s: &mut Lifecycle) {
    let invitee = s.local.running();
    wait_for_proof(invitee, s).await;
    let read = invitee
        .try_call(json!({"op":"message_read","channel":s.channel}))
        .await;
    assert!(
        matches!(&read, Err(client::Error::Api(e)) if e.code == "deleted_channel"),
        "{read:?}"
    );
    s.peer_owner.take().unwrap().stop().await;
}

#[then("the channel list omits the deleted group and shows the other join as pending")]
async fn absent(s: &mut Lifecycle) {
    let list = s.local.running().call(json!({"op":"channel_list"})).await;
    let channels: Vec<api::Channel> = serde_json::from_value(list["channels"].clone()).unwrap();
    assert!(!channels.iter().any(|group| group.channel == s.channel));
    assert!(
        channels.iter().any(|group| group.channel == s.other_join
            && !group.member
            && group.join_stage.is_some())
    );
    assert!(
        channels
            .iter()
            .any(|group| group.member && group.name.as_deref() == Some("Control"))
    );
}

#[when("the stopped invitee has a stale join record from before deletion")]
async fn stale(s: &mut Lifecycle) {
    let invitee = s.local.daemon.take().unwrap();
    let paths = invitee.paths.clone();
    invitee.stop().await;
    // Isolate the stale record as the only new reason to refuse backup.
    airc_daemon::backup(&paths, &s.local.directory.path().join("clean")).unwrap();
    let (mut journal, _) = Journal::open(&paths).unwrap();
    journal
        .append_with_private(
            &[],
            [airc_store::Change::Put(JOIN_PROGRESS, &s.join_progress)],
        )
        .unwrap();
}

#[then("backup refuses to copy the stale join record")]
fn refused(s: &mut Lifecycle) {
    let dir = s.local.directory.path();
    let to = dir.join("stale");
    assert!(matches!(
        airc_daemon::backup(&Paths::at(dir.join("invitee")), &to),
        Err(airc_daemon::BackupError::PurgePending)
    ));
    assert!(!to.exists());
}

#[when("the invitee starts again")]
async fn start(s: &mut Lifecycle) {
    s.local.daemon =
        Some(Daemon::start(&Paths::at(s.local.directory.path().join("invitee"))).await);
}

#[then("the invitee can back up the journal")]
async fn backup(s: &mut Lifecycle) {
    let dir = s.local.directory.path();
    let recovered = dir.join("recovered");
    let _: api::Backup = s
        .local
        .running()
        .request(api::Request::DaemonBackup(api::op::DaemonBackup {
            to: api::BackupPath::from_path(&recovered),
        }))
        .await;
    // Stopped backup checks the copied join records directly.
    airc_daemon::backup(&Paths::at(recovered), &dir.join("verified"))
        .expect("the recovered journal should pass stopped backup");
}

#[given("the issuer gives the invitee two compact invitations with different expiry times")]
async fn compact_invitations(s: &mut Lifecycle) {
    let dir = s.local.directory.path();
    let paths = Paths::at(dir.join("issuer"));
    Keys::create_with_suite(&paths, Hybrid::ID, None).unwrap();
    let issuer = Daemon::start(&paths).await;
    s.name = "Release".into();
    s.channel = issuer.create_group(&s.name).await.channel;
    s.compact_invites = Some([
        issue(&issuer, &s.channel, true, 10_000).await,
        issue(&issuer, &s.channel, true, 300_000).await,
    ]);
    s.local.daemon = Some(issuer);
}

fn verifiers(s: &Lifecycle) -> [bool; 2] {
    let state = crate::common::compact_state(&s.local.running().paths).unwrap();
    s.compact_invites
        .as_ref()
        .unwrap()
        .each_ref()
        .map(|invite| {
            let token = text::compact::parse_invitation(&invite.invite).unwrap();
            let verifier =
                airc_proto::encode(&token.capability.secret.invitation_verifier()).unwrap();
            state.windows(verifier.len()).any(|part| part == verifier)
        })
}

#[then("the issuer keeps both verifiers until the first invitation expires")]
async fn retained(s: &mut Lifecycle) {
    until_expiry(s, async || verifiers(s), [true, true]).await;
}

async fn until_expiry<T: Eq + std::fmt::Debug>(
    s: &Lifecycle,
    sample: impl AsyncFn() -> T,
    expected: T,
) {
    let expiry = s.compact_invites.as_ref().unwrap()[0].expires_ms;
    time::timeout(Duration::from_secs(15), async {
        let mut checked = false;
        loop {
            let held = sample().await;
            // Sample time after each read in case it straddled expiry.
            let now = text::now_ms();
            if now >= expiry {
                assert!(checked, "setup took longer than the invitation lifetime");
                break;
            }
            assert_eq!(held, expected, "compact state changed before expiry");
            checked = true;
            time::sleep(Duration::from_millis((expiry - now).min(250))).await;
        }
    })
    .await
    .expect("the first invitation did not expire");
}

#[then("the issuer removes only the first verifier")]
async fn removed(s: &mut Lifecycle) {
    time::timeout(Duration::from_secs(10), async {
        while verifiers(s)[0] {
            time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("the issuer retained the expired verifier");
    assert_eq!(verifiers(s), [false, true]);
}

#[when("the invitee tries the expired invitation")]
#[when("the invitee tries the first invitation")]
async fn first_join(s: &mut Lifecycle) {
    let issuer = s.local.daemon.take().unwrap();
    let paths = Paths::at(s.local.directory.path().join("invitee"));
    Keys::create_with_suite(&paths, Hybrid::ID, None).unwrap();
    let invitee = Daemon::start(&paths).await;
    invitee
        .call(json!({"op":"peer_add","addr":issuer.status().await.addr}))
        .await;
    let first = &s.compact_invites.as_ref().unwrap()[0];
    let result = invitee
        .try_call(json!({"op":"channel_join","channel":first.invite}))
        .await;
    let Err(client::Error::Api(error)) = result else {
        panic!("expected a join error, got {result:?}");
    };
    s.error = Some(error);
    s.peer_owner = Some(issuer);
    s.local.daemon = Some(invitee);
}

#[then("the join fails with invitation_expired without a deletion proof")]
async fn no_proof(s: &mut Lifecycle) {
    assert_eq!(s.error.take().unwrap().code, "invitation_expired");
    let status = s
        .local
        .running()
        .try_call(json!({"op":"channel_lifecycle_status","channel":s.channel}))
        .await;
    assert!(
        matches!(&status, Err(client::Error::Api(e)) if e.code == "unknown_channel"),
        "{status:?}"
    );
}

#[when("the invitee uses the other invitation")]
async fn valid_join(s: &mut Lifecycle) {
    let valid = &s.compact_invites.as_ref().unwrap()[1];
    let result = s
        .local
        .running()
        .try_call(json!({"op":"channel_join","channel":valid.invite}))
        .await;
    assert!(
        matches!(&result, Err(client::Error::Api(e)) if e.code == "deleted_channel"),
        "{result:?}"
    );
}

#[then("the join reports archived_channel")]
fn archived(s: &mut Lifecycle) {
    assert_eq!(s.error.take().unwrap().code, "archived_channel");
}

fn pending_stage(group: &api::Channel) -> bool {
    matches!(
        group.join_stage,
        Some(
            api::JoinStage::ContactingIssuer
                | api::JoinStage::IssuerUnreachable
                | api::JoinStage::ExchangeIncomplete
        )
    )
}

async fn listed_join(invitee: &Daemon, channel: &str) -> api::Channel {
    let list = invitee.call(json!({"op":"channel_list"})).await;
    let channels: Vec<api::Channel> = serde_json::from_value(list["channels"].clone()).unwrap();
    channels
        .into_iter()
        .find(|group| group.channel == channel)
        .expect("missing invitation attempt")
}

#[then("the invitee awaits history for the signed archive without membership")]
async fn awaiting_history(s: &mut Lifecycle) {
    let status = s.status().await;
    assert_eq!(status.state, api::ChannelLifecycleState::Open);
    assert!(status.proof.is_none());
    assert_eq!(status.awaiting_history.as_deref(), Some(s.digest.as_str()));
    assert!(!listed_join(s.local.running(), &s.channel).await.member);
}

#[when("the issuer goes offline")]
async fn stop_issuer(s: &mut Lifecycle) {
    s.peer_owner.take().unwrap().stop().await;
}

fn has_retry_token(s: &Lifecycle) -> bool {
    let first = &s.compact_invites.as_ref().unwrap()[0];
    let token = text::compact::parse_invitation(&first.invite).unwrap();
    let secret = airc_proto::encode(&token.capability.secret).unwrap();
    crate::common::compact_has_bytes(&s.local.running().paths, &secret)
}

#[then("the join stays pending with its retry token until the first invitation expires")]
async fn retains_retry(s: &mut Lifecycle) {
    until_expiry(
        s,
        async || {
            let group = listed_join(s.local.running(), &s.channel).await;
            (
                has_retry_token(s),
                group.can_cancel_join,
                pending_stage(&group),
            )
        },
        (true, true, true),
    )
    .await;
}

async fn expired_attempt(s: &Lifecycle) {
    assert!(!has_retry_token(s));
    let group = listed_join(s.local.running(), &s.channel).await;
    assert_eq!(group.join_stage, Some(api::JoinStage::Expired));
    assert!(!group.can_cancel_join);
}

#[then("the invitee discards the retry token and lists the join as expired")]
async fn discards_retry(s: &mut Lifecycle) {
    time::timeout(Duration::from_secs(10), async {
        while has_retry_token(s) {
            time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("the invitee retained the expired retry token");
    expired_attempt(s).await;
}

#[then("the invitee lists the expired join and cannot resume it")]
async fn cannot_resume(s: &mut Lifecycle) {
    expired_attempt(s).await;
    let result = client::call(
        &s.local.running().paths,
        &api::Request::ChannelJoinResume(api::op::ChannelJoinResume {
            channel: s.channel.clone(),
        }),
    )
    .await;
    assert!(
        matches!(&result, Err(client::Error::Api(e)) if e.code == "compact_refused"),
        "{result:?}"
    );
}

#[when("the issuer returns and deletes the group")]
async fn delete_after_expiry(s: &mut Lifecycle) {
    let invitee = s.local.daemon.take().unwrap();
    s.local.daemon = Some(Daemon::start(&Paths::at(s.local.directory.path().join("issuer"))).await);
    prepare(s, "a deletion".into()).await;
    complete(s).await;
    let issuer = s.local.daemon.replace(invitee).unwrap();
    connect_issuer(s, issuer).await;
}
