//! A current daemon exchanging version observations with a loopback wire fixture.

use std::num::NonZeroU8;
use std::path::{Path, PathBuf};
use std::time::Duration;

use airc_api::text::{parse_peer_addr, peer_addr};
use airc_net::iroh::Transport;
use airc_net::{Config, Relays};
use airc_proto::{
    BUILD_VERSION, MAX_ENVELOPE_VERSION, MIN_WIRE_VERSION, PeerRelease, RELEASE_VERSION,
    VersionNotice, WIRE_VERSION, Wire,
};
use predicates::prelude::PredicateBooleanExt;
use serde_json::json;

use crate::common::{Party, peer_entry, text};

#[test]
fn offline_member_learns_deletion_after_restart() {
    check_offline_deletion(None);
}

#[test]
#[ignore = "requires AIRC_TEST_BEFORE_LIFECYCLE pointing at a pre-lifecycle daemon"]
fn offline_member_learns_deletion_after_lifecycle_upgrade() {
    let previous = PathBuf::from(
        std::env::var_os("AIRC_TEST_BEFORE_LIFECYCLE").expect("supply a pre-lifecycle build"),
    );
    check_offline_deletion(Some(&previous));
}

fn check_offline_deletion(previous: Option<&Path>) {
    let current = assert_cmd::cargo::cargo_bin("airc");
    let initial_build = previous.unwrap_or(&current);
    let options = ["--no-relay", "--loopback"];
    let mut owner = Party::new("offline-owner");
    let mut member = Party::new("offline-member");
    owner.start_daemon_using(initial_build, &options);
    member.start_daemon_using(initial_build, &options);
    let initial = member.json(&["daemon", "status"]);
    let endpoint = text(&initial, "endpoint");
    let group = text(
        &owner.json(&["channel", "create", "Offline deletion"]),
        "channel",
    );
    crate::common::invite_writer(&owner, &member, &group);
    member.json(&["message", "send", &group, "Before deletion"]);
    owner.sees(&group, &["Before deletion"]);
    let lifecycle = ["channel", "lifecycle", &group];
    if previous.is_some() {
        let request = airc_api::api::Request::ChannelLifecycleStatus(
            airc_api::api::op::ChannelLifecycleStatus {
                channel: group.clone(),
            },
        );
        let error = member.call_result(&request).unwrap_err();
        assert!(
            error.unknown_operation(request.operation().as_str()),
            "{error}"
        );
    }

    member.stop();
    owner.restart();
    let digest = crate::common::delete_group_using(&mut owner, &group, &current, &options);
    owner.stop();

    // The owner stays offline until the member has reopened its own history.
    member.start();
    let upgraded = member.json(&["daemon", "status"]);
    assert_eq!(upgraded["identity"], initial["identity"]);
    assert_eq!(upgraded["endpoint"], endpoint);
    assert_eq!(upgraded["release"]["version"], BUILD_VERSION);
    if previous.is_some() {
        assert!(kept_upgrade_copy(&member.dir));
    }
    assert_eq!(member.json(&lifecycle)["state"], "open");
    assert_eq!(member.chats(&group), ["Before deletion"]);

    owner.start();
    member.json(&[
        "peer",
        "add",
        &text(&owner.json(&["daemon", "status"]), "addr"),
    ]);
    let check_deleted = |member: &Party, status: serde_json::Value| {
        assert_eq!(status["state"], "deleted");
        assert_eq!(status["proof"], digest);
        assert_eq!(status["purge"], "complete");
        assert_eq!(
            member.error(&["message", "read", &group]),
            ("deleted_channel".into(), 1)
        );
    };
    let deleted = member.until(&lifecycle, |s| s["purge"] == "complete");
    check_deleted(&member, deleted);
    owner.until(&lifecycle, |s| {
        assert_eq!(s["proof"], digest);
        s["proof_peers"] == json!([endpoint]) && s["deletion_claim_peers"] == json!([endpoint])
    });
    owner.stop();
    member.restart();
    check_deleted(&member, member.json(&lifecycle));
}

#[test]
#[ignore = "requires AIRC_TEST_BEFORE_CLAIMS pointing at a daemon with deletion but no signed claims"]
fn deletion_across_claim_versions_with_either_peer_upgrading() {
    let previous = PathBuf::from(
        std::env::var_os("AIRC_TEST_BEFORE_CLAIMS").expect("supply a pre-claim build"),
    );
    let current = assert_cmd::cargo::cargo_bin("airc");
    check_deletion_upgrade(&current, &previous);
    check_deletion_upgrade(&previous, &current);
}

fn check_deletion_upgrade(owner_build: &Path, member_build: &Path) {
    let options = ["--no-relay", "--loopback"];
    let mut owner = Party::new("delete-owner");
    let mut member = Party::new("delete-member");
    owner.start_daemon_using(owner_build, &options);
    member.start_daemon_using(member_build, &options);
    let owner_status = owner.json(&["daemon", "status"]);
    let initial = member.json(&["daemon", "status"]);
    assert_ne!(
        initial["release"]["version"],
        owner_status["release"]["version"]
    );
    let endpoint = text(&initial, "endpoint");
    let group = text(
        &owner.json(&["channel", "create", "Delete across versions"]),
        "channel",
    );
    crate::common::invite_writer(&owner, &member, &group);
    owner.json(&["message", "send", &group, "Before deletion"]);
    member.sees(&group, &["Before deletion"]);

    let digest = crate::common::delete_group_using(&mut owner, &group, owner_build, &options);
    let lifecycle = ["channel", "lifecycle", &group];
    let read = ["message", "read", &group];
    let reconnect = |owner: &Party, member: &Party| {
        member.json(&[
            "peer",
            "add",
            &text(&owner.json(&["daemon", "status"]), "addr"),
        ]);
    };
    reconnect(&owner, &member);
    let deleted = member.until(&lifecycle, |s| s["purge"] == "complete");
    assert_eq!(deleted["state"], "deleted");
    assert_eq!(deleted["proof"], digest);
    assert_eq!(member.error(&read), ("deleted_channel".into(), 1));
    owner.until(&lifecycle, |s| {
        assert_eq!(s["proof"], digest);
        assert!(s.get("deletion_claim_peers").is_none());
        s["proof_peers"] == json!([endpoint])
    });

    // Each peer must reopen the decision without help from the other.
    owner.stop();
    member.restart();
    let upgraded = member.json(&["daemon", "status"]);
    assert_eq!(upgraded["release"]["version"], BUILD_VERSION);
    assert_eq!(upgraded["endpoint"], endpoint);
    assert_eq!(upgraded["identity"], initial["identity"]);
    let reopened = member.json(&lifecycle);
    assert_eq!(reopened["state"], "deleted");
    assert_eq!(reopened["proof"], digest);
    assert_eq!(reopened["purge"], "complete");
    assert_eq!(member.error(&read), ("deleted_channel".into(), 1));

    member.stop();

    owner.start();
    let current_owner = owner.json(&["daemon", "status"]);
    assert_eq!(current_owner["release"]["version"], BUILD_VERSION);
    assert_eq!(current_owner["endpoint"], owner_status["endpoint"]);
    let offline = owner.json(&lifecycle);
    assert_eq!(offline["proof"], digest);
    assert!(offline.get("proof_peers").is_none());
    assert!(offline.get("deletion_claim_peers").is_none());

    member.start();
    reconnect(&owner, &member);
    owner.until(&lifecycle, |s| {
        assert_eq!(s["proof"], digest);
        s["proof_peers"] == json!([endpoint]) && s["deletion_claim_peers"] == json!([endpoint])
    });
}

#[test]
// A pre-guide build shares a group with the current build here. Since 0.5.0
// new group keys reach only 0.5 members and clients refuse a daemon of
// another local API version, so this passes only from the v0.4.0 tag.
#[ignore = "run from the v0.4.0 tag with AIRC_TEST_BEFORE_GUIDES pointing at a sync 9 or 10 pre-guide binary"]
fn a_pre_guide_daemon_keeps_the_control_chain_and_recovers_the_guide_after_upgrade() {
    use airc_daemon::state::{Journal, Paths};

    let previous = PathBuf::from(
        std::env::var_os("AIRC_TEST_BEFORE_GUIDES").expect("supply a pre-guide build"),
    );
    let mut publisher = Party::new("guide-publisher");
    let mut holder = Party::new("guide-old");
    publisher.start();
    holder.start_daemon_using(&previous, &["--no-relay", "--loopback"]);
    let identity = text(&publisher.json(&["daemon", "status"]), "identity");
    let channel = text(
        &publisher.json(&["channel", "create", "Guide continuity"]),
        "channel",
    );
    publisher.json(&["message", "send", &channel, "Private earlier conversation"]);
    let file = publisher.dir.join("guide.md");
    let markdown = "# Group guide\nReport lease results in this group.\n";
    std::fs::write(&file, markdown).unwrap();
    let revision = text(
        &publisher.json(&["channel", "guide", "set", &channel, file.to_str().unwrap()]),
        "id",
    );

    let invite = text(&publisher.json(&["channel", "invite", &channel]), "invite");
    holder.json(&["channel", "join", &invite]);
    holder.until(&["channel", "list"], |r| r["channels"][0]["member"] == true);
    assert_eq!(
        holder.error(&["channel", "guide", "show", &channel]),
        ("unsupported_daemon".into(), 1)
    );
    publisher.json(&["message", "send", &channel, "Ordinary chat after the guide"]);
    holder.sees(&channel, &["Ordinary chat after the guide"]);

    let contract = text(
        &publisher.json(&[
            "contract",
            "declare",
            &channel,
            "build",
            "--arbiter",
            &identity,
            "--lease-ms",
            "60000",
        ]),
        "id",
    );
    let listing = ["contract", "list", &channel];
    holder.until(&listing, |r| r["contracts"][0]["complete"] == true);
    let request = text(
        &holder.json(&["lease", "request", &channel, &contract, "worker"]),
        "id",
    );
    holder.until(&listing, |r| {
        r["contracts"][0]["tokens"]["worker"]["leases"][0]["request"] == request
    });

    publisher.stop();
    holder.json(&["channel", "retain", &channel, "--since-ms", "0"]);
    holder.stop();
    let (_, stored) = Journal::open(&Paths::at(&holder.dir)).unwrap();
    assert!(stored.checkpoint.is_some());
    assert!(stored.records.is_empty());
    holder.start();
    let guide = holder.json(&["channel", "guide", "show", &channel]);
    assert_eq!(guide["status"], "available");
    assert_eq!(guide["revision"], revision);
    assert_eq!(guide["author"], identity);
    assert_eq!(guide["markdown"], markdown);
    holder.sees(&channel, &["Ordinary chat after the guide"]);
}

#[test]
fn known_loopback_peer_can_exchange_version_notices() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let mut party = Party::new("version-notices");
    party.start();
    let status = party.json(&["daemon", "status"]);
    assert!(status.get("version_notices").is_none());
    assert_eq!(status["release"]["version"], BUILD_VERSION);
    party
        .assert(&["--version"], None)
        .success()
        .stdout(format!("airc {BUILD_VERSION}\n"));
    let daemon_addr = parse_peer_addr(&text(&status, "addr")).unwrap();
    let peer = runtime
        .block_on(Transport::bind(Config {
            relays: Relays::Disabled,
            loopback: true,
            ..Config::default()
        }))
        .unwrap();
    peer.add_peer(&daemon_addr).unwrap();
    let added = party.json(&["peer", "add", &peer_addr(&peer.addr())]);
    let peer_id = text(&added, "peer");
    let sync = Wire::Sync {
        bindings: Vec::new(),
        summaries: Vec::new(),
        reply: true,
    }
    .to_bytes()
    .unwrap();
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), peer.send(&daemon_addr.peer, &sync))
            .await
            .unwrap()
            .unwrap();
    });
    let legacy = party.until(&["peer", "list"], |list| {
        list["peers"][0]["observed_sync"] == WIRE_VERSION
    });
    assert_eq!(legacy["peers"][0]["connected"], true);
    assert!(legacy["peers"][0]["release"].is_null());
    party
        .assert(&["peer", "list"], None)
        .success()
        .stdout(predicates::str::contains(format!(
            "sync {WIRE_VERSION} observed  release unreported"
        )));
    let generation = party.json(&["daemon", "changes"])["generation"]
        .as_u64()
        .unwrap();

    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), async {
            // The older empty Sync contains its enum tag, two empty lists,
            // and the reply flag.
            peer.send(&daemon_addr.peer, &[MIN_WIRE_VERSION - 1, 0, 0, 0, 1])
                .await
                .unwrap();
            loop {
                let received = peer.recv().await.unwrap();
                if VersionNotice::from_bytes(&received.bytes) == Some(VersionNotice::CURRENT) {
                    assert_eq!(received.from, daemon_addr.peer);
                    break;
                }
            }
        })
        .await
        .expect("the older datagram must receive the fixed version notice");
    });
    assert_eq!(
        party.json(&["daemon", "status"])["version_notices"][0],
        serde_json::json!({
            "count": 1,
            "layer": "sync",
            "peer": peer_id,
            "supported": WIRE_VERSION,
            "version": MIN_WIRE_VERSION - 1,
        })
    );
    let changed = party.json(&["daemon", "changes"])["generation"]
        .as_u64()
        .unwrap();
    assert!(changed > generation);

    runtime.block_on(async {
        tokio::time::timeout(
            Duration::from_secs(10),
            peer.send(
                &daemon_addr.peer,
                &VersionNotice(NonZeroU8::new(WIRE_VERSION + 1).unwrap()).to_bytes(),
            ),
        )
        .await
        .unwrap()
        .unwrap();
    });
    party.json(&[
        "daemon",
        "changes",
        "--after",
        &changed.to_string(),
        "--wait",
        "5",
    ]);
    assert_eq!(
        party.json(&["daemon", "status"])["version_notices"][0]["version"],
        WIRE_VERSION + 1
    );
    runtime.block_on(async {
        peer.send(&daemon_addr.peer, &PeerRelease::current_frame())
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let received = peer.recv().await.unwrap();
                if let Some(release) = PeerRelease::from_bytes(&received.bytes) {
                    // The release version alone: the source commit of the
                    // build stays in local status.
                    assert_eq!(release.version, RELEASE_VERSION);
                    assert_eq!(release.sync, WIRE_VERSION);
                    assert_eq!(received.from, daemon_addr.peer);
                    break;
                }
            }
        })
        .await
        .expect("the connected daemon must advertise its release");
    });
    let list = party.until(&["peer", "list"], |list| {
        !list["peers"][0]["release"].is_null()
    });
    let peer_entry = &list["peers"][0];
    assert_eq!(peer_entry["peer"], peer_id);
    assert_eq!(peer_entry["connected"], true);
    assert_eq!(
        peer_entry["version_notices"][0]["version"],
        WIRE_VERSION + 1
    );
    assert_eq!(
        peer_entry["release"],
        json!({
            "version": RELEASE_VERSION,
            "sync": WIRE_VERSION,
            "envelope": MAX_ENVELOPE_VERSION,
        })
    );
    party.assert(&["peer", "list"], None).success().stdout(
        predicates::str::contains(format!("AiRC {RELEASE_VERSION}"))
            .and(predicates::str::contains("Update AiRC")),
    );
    party.assert(&["daemon", "status"], None).success().stdout(
        predicates::str::contains("Update AiRC: a peer uses a newer version")
            .and(predicates::str::contains(peer_id.as_str())),
    );
    runtime.block_on(peer.close());
    party.until(&["peer", "list"], |list| {
        let entry = &list["peers"][0];
        entry["peer"] == peer_id && entry["connected"] == false && entry["addr"].is_string()
    });
}

/// Whether `dir` holds a journal copy made by an upgrade (`journal.db.vN`).
fn kept_upgrade_copy(dir: &std::path::Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            entry
                .file_name()
                .to_str()
                .and_then(|name| name.strip_prefix("journal.db.v"))
                .is_some_and(|version| version.parse::<u32>().is_ok())
        })
    })
}

#[test]
#[ignore = "requires AIRC_TEST_PREVIOUS_WIRE pointing at a daemon of sync version MIN_WIRE_VERSION - 1"]
fn two_daemon_builds_warn_and_keep_channels_across_restart() {
    let previous_build = PathBuf::from(
        std::env::var_os("AIRC_TEST_PREVIOUS_WIRE").expect("supply the previous-wire build"),
    );
    let options = ["--no-relay", "--loopback"];
    let mut alice = Party::new("version-alice");
    let mut bob = Party::new("version-bob");
    alice.start_daemon_using(&previous_build, &options);
    bob.start_daemon_using(&previous_build, &options);

    let initial_alice = alice.json(&["daemon", "status"]);
    let initial_bob = bob.json(&["daemon", "status"]);
    alice.json(&["peer", "add", &text(&initial_bob, "addr")]);
    let channel = text(&alice.json(&["channel", "create", "versioned"]), "channel");
    let invite = text(
        &alice.json(&["channel", "invite", &channel, "--history", "full"]),
        "invite",
    );
    alice.json(&["message", "send", &channel, "before upgrade"]);
    bob.json(&["channel", "join", &invite]);
    bob.sees(&channel, &["before upgrade"]);
    bob.json(&["message", "send", &channel, "received before upgrade"]);
    alice.sees(&channel, &["before upgrade", "received before upgrade"]);

    // Cross the checkpoint interval and leave a tail on both old daemons.
    let backed = (0..260)
        .map(|i| format!("checkpoint message {i}"))
        .collect::<Vec<_>>();
    let input = backed
        .iter()
        .map(|text| json!({"text": text}).to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let (stdout, stderr, exit) = alice.plain(
        &["--json", "message", "send", &channel, "--batch"],
        Some(&input),
    );
    assert_eq!(
        (exit, stderr.as_str(), stdout.lines().count()),
        (0, "", backed.len())
    );
    let mut before_upgrade = vec!["before upgrade", "received before upgrade"];
    before_upgrade.extend(backed.iter().map(String::as_str));
    bob.sees(&channel, &before_upgrade);

    bob.stop();
    bob.start();
    let upgraded_bob = bob.json(&["daemon", "status"]);
    assert!(kept_upgrade_copy(&bob.dir), "no journal upgrade copy");
    assert_eq!(upgraded_bob["identity"], initial_bob["identity"]);
    assert_eq!(upgraded_bob["endpoint"], initial_bob["endpoint"]);
    for (party, peer, supported, version) in [
        (
            &alice,
            &upgraded_bob["endpoint"],
            MIN_WIRE_VERSION - 1,
            WIRE_VERSION,
        ),
        (
            &bob,
            &initial_alice["endpoint"],
            WIRE_VERSION,
            MIN_WIRE_VERSION - 1,
        ),
    ] {
        party.until(&["daemon", "status"], |status| {
            status["version_notices"].as_array().is_some_and(|notices| {
                notices.iter().any(|notice| {
                    &notice["peer"] == peer
                        && notice["layer"] == "sync"
                        && notice["supported"] == supported
                        && notice["version"] == version
                })
            })
        });
    }
    assert_eq!(alice.chats(&channel), before_upgrade);
    assert_eq!(bob.chats(&channel), before_upgrade);
    alice.json(&["message", "send", &channel, "written during version split"]);
    assert_eq!(bob.chats(&channel), before_upgrade);

    alice.stop();
    alice.start();
    assert!(kept_upgrade_copy(&alice.dir), "no journal upgrade copy");
    alice.json(&[
        "peer",
        "add",
        &text(&bob.json(&["daemon", "status"]), "addr"),
    ]);
    before_upgrade.push("written during version split");
    bob.sees(&channel, &before_upgrade);
    alice.json(&["message", "send", &channel, "after both upgrades"]);
    before_upgrade.push("after both upgrades");
    bob.sees(&channel, &before_upgrade);
    bob.until(&["daemon", "status"], |status| {
        status.get("version_notices").is_none()
    });
}

/// A daemon of a sync-compatible build from before the name advertisement
/// frame (ADR 0036) keeps syncing with a daemon that sends the frame.
#[test]
#[ignore = "requires AIRC_TEST_BEFORE_NAMES pointing at a sync 9 build without name frames"]
fn a_build_without_name_frames_keeps_syncing_with_an_advertising_daemon() {
    let previous = PathBuf::from(
        std::env::var_os("AIRC_TEST_BEFORE_NAMES").expect("supply the build before name frames"),
    );
    let mut old = Party::new("names-old");
    let mut new = Party::new("names-new");
    let mut observer = Party::new("names-observer");
    old.start_daemon_using(&previous, &["--no-relay", "--loopback"]);
    new.start_daemon(&["--no-relay", "--loopback", "--advertise-name"]);
    observer.start();
    new.json(&["profile", "set", "--name", "Advertiser"]);
    let new_status = new.json(&["daemon", "status"]);
    let old_status = old.json(&["daemon", "status"]);
    old.json(&["peer", "add", &text(&new_status, "addr")]);
    observer.json(&["peer", "add", &text(&new_status, "addr")]);
    // The earlier build writes the invitation, a version it and this build
    // both read.
    let channel = text(&old.json(&["channel", "create", "names"]), "channel");
    let invite = text(
        &old.json(&["channel", "invite", &channel, "--history", "full"]),
        "invite",
    );
    old.json(&["message", "send", &channel, "from the earlier build"]);
    new.json(&["channel", "join", &invite]);
    new.sees(&channel, &["from the earlier build"]);
    peer_entry(&new, &text(&old_status, "endpoint"), |peer| {
        peer["connected"] == true
    });
    let new_endpoint = text(&new_status, "endpoint");
    peer_entry(&observer, &new_endpoint, |peer| {
        peer["name"] == "Advertiser" && peer["name_source"] == "advertised"
    });
    // A fresh frame is advertised while the earlier build is connected.
    new.json(&["profile", "set", "--name", "Renamed advertiser"]);
    peer_entry(&observer, &new_endpoint, |peer| {
        peer["name"] == "Renamed advertiser" && peer["name_source"] == "advertised"
    });
    new.json(&["message", "send", &channel, "from the advertising build"]);
    old.sees(
        &channel,
        &["from the earlier build", "from the advertising build"],
    );
    old.json(&["message", "send", &channel, "after the frames"]);
    new.sees(
        &channel,
        &[
            "from the earlier build",
            "from the advertising build",
            "after the frames",
        ],
    );
}

#[test]
#[ignore = "requires AIRC_TEST_BEFORE_COMPACT pointing at a daemon from before compact sharing"]
fn a_full_invitation_issued_by_the_older_daemon_redeems_after_upgrade() {
    use airc_crypto::suites::Hybrid;

    let previous = PathBuf::from(
        std::env::var_os("AIRC_TEST_BEFORE_COMPACT")
            .expect("supply the build before compact sharing"),
    );
    let mut issuer = Party::new_with_suite("old-inviter", Hybrid::ID);
    let mut holder = Party::new_with_suite("new-invited", Hybrid::ID);
    issuer.start_daemon_using(&previous, &["--no-relay", "--loopback"]);
    let initial = issuer.json(&["daemon", "status"]);
    let channel = text(
        &issuer.json(&["channel", "create", "Field notes"]),
        "channel",
    );
    let issued = issuer.json(&["channel", "invite", &channel, "--history", "full"]);
    let invitation = text(&issued, "invite");
    assert!(airc_api::text::parse_invite(&invitation).is_some());
    issuer.json(&["message", "send", &channel, "Before upgrade"]);
    issuer.stop();

    issuer.start();
    holder.start();
    let upgraded = issuer.json(&["daemon", "status"]);
    assert_eq!(upgraded["identity"], initial["identity"]);
    assert_eq!(upgraded["endpoint"], initial["endpoint"]);
    assert_eq!(upgraded["release"]["version"], BUILD_VERSION);
    assert_ne!(
        upgraded["release"]["version"],
        initial["release"]["version"]
    );
    assert!(kept_upgrade_copy(&issuer.dir));

    holder.json(&["channel", "join", &invitation]);
    holder.json(&["peer", "add", &text(&upgraded, "addr")]);
    holder.sees(&channel, &["Before upgrade"]);
    issuer.json(&["message", "send", &channel, "After upgrade"]);
    holder.sees(&channel, &["Before upgrade", "After upgrade"]);
}

/// A daemon of a build from before peer authentication (ALPN airc/1 only)
/// is reported `absent` in compatibility mode and refused in required mode.
#[test]
#[ignore = "requires AIRC_TEST_BEFORE_PEER_AUTH pointing at a build that speaks only airc/1"]
fn a_build_without_peer_authentication_is_absent_or_refused() {
    let previous = PathBuf::from(
        std::env::var_os("AIRC_TEST_BEFORE_PEER_AUTH")
            .expect("supply the build before peer authentication"),
    );
    // The earlier build reads only key files it wrote. Builds before peer
    // authentication use sync 8, which this build does not read, so only
    // the transport results are checked; the sync notice is covered by
    // two_daemon_builds_warn_and_keep_channels_across_restart.
    let mut old = Party::uninitialized("auth-old");
    let initialized = std::process::Command::new(&previous)
        .arg("--state-dir")
        .arg(&old.dir)
        .arg("init")
        .output()
        .unwrap();
    assert!(initialized.status.success(), "{initialized:?}");
    let mut compatible = Party::new("auth-compatible");
    let mut strict = Party::new("auth-strict");
    old.start_daemon_using(&previous, &["--no-relay", "--loopback"]);
    compatible.start_daemon(&["--no-relay", "--loopback"]);
    strict.start_daemon(&["--no-relay", "--loopback", "--require-peer-auth"]);
    let old_status = old.json(&["daemon", "status"]);
    let old_endpoint = text(&old_status, "endpoint");
    compatible.json(&["peer", "add", &text(&old_status, "addr")]);
    strict.json(&["peer", "add", &text(&old_status, "addr")]);
    let entry = peer_entry(&compatible, &old_endpoint, |peer| {
        peer["peer_auth"] == "absent"
    });
    assert_eq!(entry["connected"], true, "{entry}");
    let entry = peer_entry(&strict, &old_endpoint, |peer| {
        peer["failure"] == airc_net::iroh::Error::PeerAuthAbsent.to_string()
    });
    assert_ne!(entry["peer_auth"], "authenticated", "{entry}");
    assert_ne!(entry["connected"], true, "{entry}");
}
