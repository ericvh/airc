//! Owner key history and migration commands across several state
//! directories: enrollment with recovery signers, owner key recovery onto a
//! new state directory, migration policy bootstrap, proposal, votes,
//! certification, application, and conversation continuity.

use std::path::Path;

use airc_api::text as tokens;
use serde_json::Value;

use crate::common::{Party, eventually, invite_writer, is_chat, items, text};

/// A file path in `dir`.
fn file(dir: &Path, name: &str) -> String {
    dir.join(name).to_str().unwrap().to_owned()
}

/// The endpoint of a running daemon's address, without its routes: a
/// pairing that the other side dials.
fn endpoint_only(party: &Party) -> String {
    let addr = text(&party.json(&["daemon", "status"]), "addr");
    let mut addr = tokens::parse_peer_addr(&addr).unwrap();
    addr.direct.clear();
    addr.relays.clear();
    tokens::peer_addr(&addr)
}

fn pairing(party: &Party, owner: &str, watch: &[String], share: &[String]) {
    let config = serde_json::json!({
        "version": 2,
        "owners": [{"id": owner, "records": [], "watch": watch, "share": share}],
    });
    std::fs::write(party.dir.join("owner-contacts.yaml"), config.to_string()).unwrap();
}

fn channel_row(party: &Party, channel: &str) -> Option<Value> {
    items(&party.json(&["channel", "list"]), "channels")
        .into_iter()
        .find(|row| row["channel"] == channel)
}

fn sorted(mut texts: Vec<String>) -> Vec<String> {
    texts.sort();
    texts
}

fn chat_texts(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| is_chat(item))
        .map(|item| item["text"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn an_enrolled_owner_recovers_and_its_channel_moves_to_a_certified_successor() {
    let files = tempfile::tempdir().unwrap();
    let path = |name: &str| file(files.path(), name);
    let mut alice = Party::new("recovery-owner");
    let mut bob = Party::new("recovery-observer");
    let signer = Party::new("recovery-signer");
    let second = Party::new("recovery-second");
    let mut recovered = Party::new("recovery-new-key");
    let identity = |party: &Party| text(&party.json(&["identity", "show"]), "identity");
    let contact = |party: &Party| text(&party.json(&["identity", "show"]), "contact");
    let (alice_key, bob_key, signer_key, second_key) = (
        identity(&alice),
        identity(&bob),
        identity(&signer),
        identity(&second),
    );
    let recovered_key = identity(&recovered);
    alice.start();
    bob.start();

    // Enrollment: alice's key is the operational key; two of two recovery
    // signers replace it. Drafting needs no daemon.
    let enrollment = path("enrollment");
    let drafted = alice.json(&[
        "owner",
        "enroll",
        "--recovery",
        &signer_key,
        "--recovery",
        &second_key,
        "--threshold",
        "2",
        "--to",
        &enrollment,
    ]);
    let owner = text(&drafted, "owner");
    assert_eq!(drafted["change"], "enroll");
    assert_eq!(drafted["keys"], serde_json::json!([alice_key]));
    assert_eq!(drafted["policies"][0]["threshold"], 2);
    // An existing file is not replaced.
    assert_eq!(
        alice
            .error(&[
                "owner",
                "enroll",
                "--recovery",
                &signer_key,
                "--threshold",
                "1",
                "--to",
                &enrollment,
            ])
            .0,
        "invalid_argument"
    );
    // A threshold above the signers is refused.
    assert_eq!(
        alice
            .error(&[
                "owner",
                "enroll",
                "--recovery",
                &signer_key,
                "--threshold",
                "2",
                "--to",
                &path("too-many"),
            ])
            .0,
        "invalid_argument"
    );
    let endorsements: Vec<String> = [
        (&alice, "e-alice"),
        (&signer, "e-signer"),
        (&second, "e-second"),
    ]
    .into_iter()
    .map(|(party, name)| {
        let endorsed = party.json(&["owner", "endorse", &enrollment, "--to", &path(name)]);
        assert_eq!(endorsed["owner"], owner.as_str());
        assert_eq!(endorsed["signer"], identity(party).as_str());
        path(name)
    })
    .collect();
    // An identity the statement does not ask to sign is refused.
    assert_eq!(
        bob.error(&["owner", "endorse", &enrollment, "--to", &path("e-bob")])
            .0,
        "invalid_argument"
    );
    // One recovery signer is not the threshold.
    assert_eq!(
        alice
            .error(&[
                "owner",
                "submit",
                &enrollment,
                "--endorsement",
                &endorsements[0],
                "--endorsement",
                &endorsements[1],
            ])
            .0,
        "invalid_argument"
    );
    let submit = |party: &Party, statement: &str, endorsements: &[String]| {
        let mut args = vec!["owner", "submit", statement];
        for endorsement in endorsements {
            args.extend(["--endorsement", endorsement.as_str()]);
        }
        party.json(&args)
    };
    let pinned = submit(&alice, &enrollment, &endorsements);
    assert_eq!(pinned["owner"], owner.as_str());
    assert_eq!(pinned["state"], "active");
    assert_eq!(pinned["identity"], alice_key.as_str());
    assert_eq!(pinned["mine"], true);
    assert_eq!(pinned["recovery"]["threshold"], 2);
    assert_eq!(pinned["records"][0]["change"], "enroll");
    assert_eq!(pinned["retired"], serde_json::json!([]));
    // Submitting again changes nothing; a recovery signer pins the owner
    // offline, without a daemon, so that it can draft a recovery later.
    assert_eq!(submit(&alice, &enrollment, &endorsements), pinned);
    let offline = submit(&signer, &enrollment, &endorsements);
    assert_eq!(offline["mine"], false);
    let (stdout, _, exit) = alice.plain(&["--plain", "owner", "show", &owner], None);
    assert_eq!(
        (stdout, exit),
        (format!("{owner}\tactive\t{alice_key}\t1\t\t-\tyes\n"), 0)
    );

    // Bob pins the owner and pairs with alice's daemon, which shares it.
    submit(&bob, &enrollment, &endorsements);
    pairing(&alice, &owner, &[], &[endpoint_only(&bob)]);
    alice.stop();
    alice.start();
    let alice_addr = text(&alice.json(&["daemon", "status"]), "addr");
    pairing(&bob, &owner, std::slice::from_ref(&alice_addr), &[]);
    bob.stop();
    bob.start();
    bob.json(&["peer", "add", &alice_addr]);
    // A pairing alone carries owner histories only: channels sync with a
    // peer address.
    let bob_addr = text(&bob.json(&["daemon", "status"]), "addr");
    alice.json(&["peer", "add", &bob_addr]);

    // A group with bob as its observer: the creator's owner and bob anchor it.
    let channel = text(
        &alice.json(&["channel", "create", "work", "--observer", &contact(&bob)]),
        "channel",
    );
    bob.json(&["channel", "join", &channel]);
    let mut carol = Party::new("recovery-writer");
    carol.start();
    invite_writer(&alice, &carol, &channel);
    alice.json(&["message", "send", &channel, "Before the recovery"]);
    carol.json(&["message", "send", &channel, "From a writer"]);
    // The two authors write concurrently, so each replica lists their
    // entries in its own arrival order.
    for party in [&alice, &bob, &carol] {
        party.until(&["message", "read", &channel, "--after", "0"], |read| {
            read["items"].is_array()
                && sorted(chat_texts(&read["items"])) == ["Before the recovery", "From a writer"]
        });
    }

    // The first migration policy: the owner votes through the recovery
    // signer's key, which a recovery does not retire.
    let policy = path("policy");
    let drafted = alice.json(&[
        "migration",
        "policy",
        &channel,
        "--voter",
        &format!("{owner}={signer_key}"),
        "--to",
        &policy,
    ]);
    let policy_id = text(&drafted, "id");
    assert_eq!(drafted["threshold"], 2);
    assert_eq!(drafted["max_faults"], 0);
    assert_eq!(drafted["voters"].as_array().unwrap().len(), 2);
    assert!(drafted.get("policy").is_none());
    // A threshold that two quorums cannot share is refused.
    assert_eq!(
        alice
            .error(&[
                "migration",
                "policy",
                &channel,
                "--threshold",
                "1",
                "--to",
                &path("weak"),
            ])
            .0,
        "invalid_argument"
    );
    let approvals: Vec<String> = [(&alice, "a-alice", &alice_key), (&bob, "a-bob", &bob_key)]
        .into_iter()
        .map(|(party, name, anchor)| {
            let approved = party.json(&["migration", "approve", &policy, "--to", &path(name)]);
            assert_eq!(approved["id"], policy_id.as_str());
            assert_eq!(approved["anchors"], serde_json::json!([anchor]));
            path(name)
        })
        .collect();
    // An approval is repeated for the same policy; the signer of no anchor
    // approves nothing.
    alice.json(&["migration", "approve", &policy, "--to", &path("a-again")]);
    let bootstrap = path("bootstrap");
    let assembled = alice.json(&[
        "migration",
        "bootstrap",
        &policy,
        "--approval",
        &approvals[0],
        "--approval",
        &approvals[1],
        "--to",
        &bootstrap,
    ]);
    assert_eq!(assembled["approvals"], 2);
    // Evidence without every anchor does not pin.
    let partial = path("partial");
    alice.json(&[
        "migration",
        "bootstrap",
        &policy,
        "--approval",
        &approvals[0],
        "--to",
        &partial,
    ]);
    assert_eq!(
        bob.error(&["migration", "pin", &partial]).0,
        "invalid_argument"
    );
    let status = bob.json(&["migration", "pin", &bootstrap]);
    assert_eq!(status["policy"]["id"], policy_id.as_str());
    assert!(status.get("migration").is_none());
    assert_eq!(
        bob.json(&["migration", "status", &channel])["policy"]["id"],
        policy_id.as_str()
    );

    // Owner key recovery: alice's key is lost. The recovery signer drafts
    // the recovery onto a new state directory's identity; both recovery
    // signers and the new identity endorse it.
    let recovery = path("recovery");
    let drafted = signer.json(&[
        "owner",
        "recover",
        "--owner",
        &owner,
        "--replacement",
        &contact(&recovered),
        "--to",
        &recovery,
    ]);
    assert_eq!(drafted["change"], "recover");
    assert_eq!(drafted["keys"], serde_json::json!([recovered_key]));
    let endorsements: Vec<String> = [
        (&signer, "r-signer"),
        (&second, "r-second"),
        (&recovered, "r-new"),
    ]
    .into_iter()
    .map(|(party, name)| {
        party.json(&["owner", "endorse", &recovery, "--to", &path(name)]);
        path(name)
    })
    .collect();
    // The retired key cannot endorse the recovery.
    assert_eq!(
        alice
            .error(&["owner", "endorse", &recovery, "--to", &path("r-alice")])
            .0,
        "invalid_argument"
    );
    // Submitted at alice's daemon, which shares the owner with bob; the new
    // state directory pins its own owner offline.
    let after = submit(&alice, &recovery, &endorsements);
    assert_eq!(after["identity"], recovered_key.as_str());
    assert_eq!(after["retired"], serde_json::json!([alice_key]));
    assert_eq!(after["records"][1]["change"], "recover");
    // Carol, who checks the successor roster, learns the recovery over her
    // own trusted route.
    submit(&carol, &recovery, &endorsements);
    let mine = submit(&recovered, &recovery, &endorsements);
    assert_eq!(mine["mine"], true);
    assert_eq!(mine["identity"], recovered_key.as_str());
    // The paired daemon learns the retirement.
    bob.until(&["owner", "show", &owner], |shown| {
        shown["owners"][0]["identity"] == recovered_key.as_str()
            && shown["owners"][0]["retired"] == serde_json::json!([alice_key])
    });

    // The new identity takes a history archive of alice's keys.
    let archive = path("archive");
    alice.json(&[
        "channel",
        "history",
        "export",
        &channel,
        "--to",
        &archive,
        "--recipient",
        &contact(&recovered),
    ]);
    recovered.start();
    // Daemons that know the recovery cannot verify approvals the retired key
    // made: they pin the policy by its trusted ID.
    for party in [&carol, &recovered] {
        let pinned = party.json(&["migration", "pin", "--policy", &policy, "--id", &policy_id]);
        assert_eq!(pinned["policy"]["id"], policy_id.as_str());
    }
    assert_eq!(
        carol.error(&["migration", "pin", &bootstrap]).0,
        "invalid_argument"
    );
    let imported = recovered.json(&["channel", "history", "import", "--from", &archive]);
    assert!(imported["installed"].as_u64().unwrap() >= 1, "{imported}");

    // Bob proposes the successor: the owner's creator seat moves to the new
    // identity, and bob keeps his observer seat.
    let (proposal, history, roster) = (path("proposal"), path("history"), path("roster"));
    let proposed = bob.json(&[
        "migration",
        "propose",
        &channel,
        "--name",
        "work 2",
        "--proposal",
        &proposal,
        "--history",
        &history,
        "--roster",
        &roster,
    ]);
    let migration = text(&proposed, "migration");
    let successor = text(&proposed, "successor");
    let seats = items(&proposed, "seats");
    assert_eq!(seats.len(), 3, "{proposed}");
    let creator = seats
        .iter()
        .find(|seat| seat["standing"] == "creator")
        .unwrap();
    assert_eq!(creator["owner"], owner.as_str());
    assert_eq!(creator["identity"], recovered_key.as_str());
    let observer = seats
        .iter()
        .find(|seat| seat["standing"] == "observer")
        .unwrap();
    assert_eq!(observer["identity"], bob_key.as_str());
    let member = seats
        .iter()
        .find(|seat| seat["standing"] == "member")
        .unwrap();
    assert_eq!(member["role"], "writer");
    assert_eq!(proposed["files"]["proposal"], proposal.as_str());
    let checked = bob.json(&[
        "migration",
        "check",
        "--proposal",
        &proposal,
        "--history",
        &history,
        "--roster",
        &roster,
    ]);
    assert_eq!(checked["migration"], migration.as_str());
    // A roster that is not the proposal's is refused.
    assert_eq!(
        bob.error(&[
            "migration",
            "check",
            "--proposal",
            &proposal,
            "--history",
            &history,
            "--roster",
            &history,
        ])
        .0,
        "invalid_argument"
    );

    // Carol writes once more before the cutover is applied: outside the
    // boundary, this message becomes a pending resend.
    carol.json(&["message", "send", &channel, "Written after the cut"]);

    // Votes: the recovery signer's state directory pins the policy by its
    // trusted ID and votes; bob votes with his daemon stopped.
    let signer_vote = path("v-signer");
    let voted = signer.json(&[
        "migration",
        "vote",
        "--proposal",
        &proposal,
        "--history",
        &history,
        "--roster",
        &roster,
        "--policy",
        &policy,
        "--policy-id",
        &policy_id,
        "--to",
        &signer_vote,
    ]);
    assert_eq!(voted["migration"], migration.as_str());
    // A running daemon refuses to vote.
    assert_eq!(
        bob.error(&[
            "migration",
            "vote",
            "--proposal",
            &proposal,
            "--history",
            &history,
            "--roster",
            &roster,
            "--to",
            &path("v-bob"),
        ]),
        ("daemon_already_running".to_owned(), 1)
    );
    bob.stop();
    let bob_vote = path("v-bob");
    bob.json(&[
        "migration",
        "vote",
        "--proposal",
        &proposal,
        "--history",
        &history,
        "--roster",
        &roster,
        "--to",
        &bob_vote,
    ]);
    // A second vote for the same proposal is retried; the file exists.
    assert_eq!(
        bob.error(&[
            "migration",
            "vote",
            "--proposal",
            &proposal,
            "--history",
            &history,
            "--roster",
            &roster,
            "--to",
            &bob_vote,
        ])
        .0,
        "invalid_argument"
    );
    bob.start();
    bob.json(&["peer", "add", &alice_addr]);

    // One vote is not a quorum; both certify.
    assert_eq!(
        bob.error(&[
            "migration",
            "certify",
            "--proposal",
            &proposal,
            "--vote",
            &bob_vote,
            "--to",
            &path("short"),
        ])
        .0,
        "invalid_argument"
    );
    let certificate = path("certificate");
    let certified = bob.json(&[
        "migration",
        "certify",
        "--proposal",
        &proposal,
        "--vote",
        &bob_vote,
        "--vote",
        &signer_vote,
        "--to",
        &certificate,
    ]);
    assert_eq!(certified["migration"], migration.as_str());
    assert_eq!(certified["votes"], 2);
    let applied = bob.json(&[
        "channel",
        "migrate",
        "--certificate",
        &certificate,
        "--history",
        &history,
        "--roster",
        &roster,
        "--bootstrap",
        &bootstrap,
    ]);
    assert_eq!(applied["successor"], successor.as_str());
    let status = bob.json(&["migration", "status", &channel]);
    assert_eq!(status["migration"], migration.as_str());
    assert_eq!(status["successor"], successor.as_str());
    assert!(status.get("pending_resends").is_none(), "{status}");

    // The new identity is served the source, applies the cutover, and
    // starts the successor as its creator.
    let bob_addr = text(&bob.json(&["daemon", "status"]), "addr");
    recovered.json(&["peer", "add", &bob_addr]);
    carol.json(&["peer", "add", &bob_addr]);
    for party in [&recovered, &carol] {
        bob.json(&[
            "peer",
            "add",
            &text(&party.json(&["daemon", "status"]), "addr"),
        ]);
    }
    recovered.json(&["channel", "join", &channel]);
    eventually(
        "the successor starts with every seat",
        || {
            [&recovered, &bob, &carol].into_iter().all(|party| {
                channel_row(party, &successor).is_some_and(|row| row["member"] == true)
            })
        },
        || {
            [&recovered, &bob, &carol]
                .into_iter()
                .map(|party| party.json(&["channel", "list"]).to_string())
                .collect::<Vec<_>>()
                .join("\n")
        },
    );
    assert_eq!(
        carol.json(&["migration", "status", &channel])["pending_resends"],
        1
    );

    // Continuity: a send to the source names the successor, and follows
    // it only when asked.
    assert_eq!(
        carol.error(&["message", "send", &channel, "Too late"]).0,
        "channel_succeeded"
    );
    let followed = carol.json(&[
        "message",
        "send",
        &channel,
        "Continued in the successor",
        "--follow-successor",
    ]);
    assert_eq!(followed["channel"], successor.as_str());
    // The pending message is listed and resent once.
    let pending = carol.json(&["message", "pending", &channel]);
    assert_eq!(chat_texts(&pending["items"]), ["Written after the cut"]);
    let pending_id = text(&items(&pending, "items")[0], "id");
    let resent = carol.json(&["message", "resend", &channel, &pending_id]);
    assert_eq!(resent["channel"], successor.as_str());
    assert_eq!(
        carol.json(&["message", "resend", &channel, &pending_id])["id"],
        resent["id"]
    );
    assert_eq!(
        carol.error(&["message", "resend", &channel, &migration]).0,
        "invalid_argument"
    );

    // The new identity reads the source up to its boundary, then the
    // successor, as one conversation.
    recovered.sees(
        &successor,
        &["Continued in the successor", "Written after the cut"],
    );
    // Source entries arrive from bob's replica and the archive.
    let read = recovered.until(
        &[
            "message",
            "read",
            &successor,
            "--after",
            "0",
            "--predecessor",
        ],
        // Entries of two authors are listed in local arrival order, which
        // differs between runs.
        |read| {
            read["predecessor"]["items"].is_array()
                && sorted(chat_texts(&read["predecessor"]["items"]))
                    == ["Before the recovery", "From a writer"]
        },
    );
    assert_eq!(read["predecessor"]["channel"], channel.as_str());
    assert_eq!(
        sorted(chat_texts(&read["predecessor"]["items"])),
        ["Before the recovery", "From a writer"]
    );
    let (stdout, _, exit) = recovered.plain(
        &[
            "message",
            "read",
            &successor,
            "--after",
            "0",
            "--predecessor",
        ],
        None,
    );
    assert_eq!(exit, 0);
    let boundary = format!("----- {channel} continues here: certified boundary -----");
    let lines: Vec<&str> = stdout.lines().collect();
    let at = lines.iter().position(|line| *line == boundary).unwrap();
    assert!(
        lines[..at]
            .iter()
            .any(|line| line.ends_with("Before the recovery"))
    );
    assert!(
        lines[at..]
            .iter()
            .any(|line| line.ends_with("Continued in the successor"))
    );
    let status = recovered.until(&["migration", "status", &successor], |status| {
        status.get("missing_history").is_none()
    });
    assert_eq!(status["predecessor"], channel.as_str());
}

#[test]
fn a_classic_channel_moves_to_the_hybrid_suite_through_a_certified_migration() {
    use airc_crypto::suites::{Classic, Hybrid};

    let files = tempfile::tempdir().unwrap();
    let path = |name: &str| file(files.path(), name);
    let mut alice = Party::new("hybrid-move-owner");
    let signer = Party::new("hybrid-move-signer");
    let mut next = Party::new_with_suite("hybrid-move-next", Hybrid::ID);
    let identity = |party: &Party| text(&party.json(&["identity", "show"]), "identity");
    let contact = |party: &Party| text(&party.json(&["identity", "show"]), "contact");
    let (alice_key, signer_key, next_key) = (identity(&alice), identity(&signer), identity(&next));
    alice.start();
    let submit = |party: &Party, statement: &str, endorsements: &[String]| {
        let mut args = vec!["owner", "submit", statement];
        for endorsement in endorsements {
            args.extend(["--endorsement", endorsement.as_str()]);
        }
        party.json(&args)
    };
    let endorse = |statement: &str, parties: &[(&Party, &str)]| -> Vec<String> {
        parties
            .iter()
            .map(|(party, name)| {
                party.json(&["owner", "endorse", statement, "--to", &path(name)]);
                path(name)
            })
            .collect()
    };

    // Alice's owner enrolls with one recovery signer, who also votes.
    let enrollment = path("enrollment");
    let owner = text(
        &alice.json(&[
            "owner",
            "enroll",
            "--recovery",
            &signer_key,
            "--threshold",
            "1",
            "--to",
            &enrollment,
        ]),
        "owner",
    );
    let endorsements = endorse(&enrollment, &[(&alice, "e-alice"), (&signer, "e-signer")]);
    for party in [&alice, &signer, &next] {
        submit(party, &enrollment, &endorsements);
    }

    // A classic group; its creator's owner is its only anchor.
    let channel = text(&alice.json(&["channel", "create", "work"]), "channel");
    assert_eq!(
        tokens::parse_channel(&channel).unwrap().suite(),
        Classic::ID
    );
    alice.json(&["message", "send", &channel, "Before the move"]);
    let policy = path("policy");
    let policy_id = text(
        &alice.json(&[
            "migration",
            "policy",
            &channel,
            "--voter",
            &format!("{owner}={signer_key}"),
            "--to",
            &policy,
        ]),
        "id",
    );
    let approval = path("approval");
    alice.json(&["migration", "approve", &policy, "--to", &approval]);
    let bootstrap = path("bootstrap");
    alice.json(&[
        "migration",
        "bootstrap",
        &policy,
        "--approval",
        &approval,
        "--to",
        &bootstrap,
    ]);
    alice.json(&["migration", "pin", &bootstrap]);

    // The owner rotates its key to the hybrid identity of another state
    // directory.
    let rotation = path("rotation");
    alice.json(&[
        "owner",
        "rotate",
        "--replacement",
        &contact(&next),
        "--to",
        &rotation,
    ]);
    let endorsements = endorse(&rotation, &[(&alice, "r-alice"), (&next, "r-next")]);
    let rotated = submit(&alice, &rotation, &endorsements);
    assert_eq!(rotated["identity"], next_key.as_str());
    assert_eq!(rotated["retired"], serde_json::json!([alice_key]));
    submit(&next, &rotation, &endorsements);

    // The proposal seats the owner's hybrid key as the successor's creator.
    let (proposal, history, roster) = (path("proposal"), path("history"), path("roster"));
    let proposed = alice.json(&[
        "migration",
        "propose",
        &channel,
        "--suite",
        "hybrid",
        "--name",
        "work 2",
        "--proposal",
        &proposal,
        "--history",
        &history,
        "--roster",
        &roster,
    ]);
    let successor = text(&proposed, "successor");
    assert_eq!(
        tokens::parse_channel(&successor).unwrap().suite(),
        Hybrid::ID
    );
    let seats = items(&proposed, "seats");
    assert_eq!(seats.len(), 1, "{proposed}");
    assert_eq!(seats[0]["standing"], "creator");
    assert_eq!(seats[0]["identity"], next_key.as_str());

    let vote = path("vote");
    signer.json(&[
        "migration",
        "vote",
        "--proposal",
        &proposal,
        "--history",
        &history,
        "--roster",
        &roster,
        "--policy",
        &policy,
        "--policy-id",
        &policy_id,
        "--to",
        &vote,
    ]);
    let certificate = path("certificate");
    alice.json(&[
        "migration",
        "certify",
        "--proposal",
        &proposal,
        "--vote",
        &vote,
        "--to",
        &certificate,
    ]);
    let applied = alice.json(&[
        "channel",
        "migrate",
        "--certificate",
        &certificate,
        "--history",
        &history,
        "--roster",
        &roster,
    ]);
    assert_eq!(applied["successor"], successor.as_str());

    // The hybrid identity is served the source up to the boundary and
    // applies the cutover from the files: its peer's only source identity
    // is the retired key, whose cutover offers it does not accept. It
    // starts the successor.
    next.start();
    next.json(&["migration", "pin", "--policy", &policy, "--id", &policy_id]);
    let alice_addr = text(&alice.json(&["daemon", "status"]), "addr");
    let next_addr = text(&next.json(&["daemon", "status"]), "addr");
    next.json(&["peer", "add", &alice_addr]);
    alice.json(&["peer", "add", &next_addr]);
    next.json(&["channel", "join", &channel]);
    next.until(
        &[
            "channel",
            "migrate",
            "--certificate",
            &certificate,
            "--history",
            &history,
            "--roster",
            &roster,
        ],
        |applied| applied["successor"] == successor.as_str(),
    );
    eventually(
        "the hybrid successor starts",
        || channel_row(&next, &successor).is_some_and(|row| row["member"] == true),
        || next.json(&["channel", "list"]).to_string(),
    );
    next.json(&["message", "send", &successor, "After the move"]);
    next.sees(&successor, &["After the move"]);
    // The retired classic key holds no seat in the successor.
    assert!(
        channel_row(&alice, &successor).is_none_or(|row| row["member"] != true),
        "{}",
        alice.json(&["channel", "list"])
    );
    // The retired key holds no seat to deliver history keys to; a history
    // archive carries the classic source keys to the hybrid identity.
    let archive = path("archive");
    alice.json(&[
        "channel",
        "history",
        "export",
        &channel,
        "--to",
        &archive,
        "--recipient",
        &contact(&next),
    ]);
    let imported = next.json(&["channel", "history", "import", "--from", &archive]);
    assert!(imported["installed"].as_u64().unwrap() >= 1, "{imported}");
    let read = next.until(
        &[
            "message",
            "read",
            &successor,
            "--after",
            "0",
            "--predecessor",
        ],
        |read| chat_texts(&read["predecessor"]["items"]) == ["Before the move"],
    );
    assert_eq!(read["predecessor"]["channel"], channel.as_str());
}

#[test]
fn split_migration_votes_are_unlocked_by_both_owners_and_then_certified_once() {
    let files = tempfile::tempdir().unwrap();
    let path = |name: &str| file(files.path(), name);
    let mut alice = Party::new("split-creator");
    let mut bob = Party::new("split-observer");
    let contact = |party: &Party| text(&party.json(&["identity", "show"]), "contact");
    alice.start();
    bob.start();
    let alice_addr = text(&alice.json(&["daemon", "status"]), "addr");
    let bob_addr = text(&bob.json(&["daemon", "status"]), "addr");
    alice.json(&["peer", "add", &bob_addr]);
    bob.json(&["peer", "add", &alice_addr]);

    // The creator and the observer anchor the group; both votes are needed.
    let channel = text(
        &alice.json(&["channel", "create", "pair", "--observer", &contact(&bob)]),
        "channel",
    );
    bob.json(&["channel", "join", &channel]);
    alice.json(&["message", "send", &channel, "Before the split"]);
    bob.sees(&channel, &["Before the split"]);
    let policy = path("policy");
    let drafted = alice.json(&["migration", "policy", &channel, "--to", &policy]);
    assert_eq!(drafted["threshold"], 2);
    let approvals: Vec<String> = [(&alice, "a-alice"), (&bob, "a-bob")]
        .into_iter()
        .map(|(party, name)| {
            party.json(&["migration", "approve", &policy, "--to", &path(name)]);
            path(name)
        })
        .collect();
    let bootstrap = path("bootstrap");
    alice.json(&[
        "migration",
        "bootstrap",
        &policy,
        "--approval",
        &approvals[0],
        "--approval",
        &approvals[1],
        "--to",
        &bootstrap,
    ]);
    for party in [&alice, &bob] {
        party.json(&["migration", "pin", &bootstrap]);
    }

    // Two proposals of the same source: each owner votes for another one.
    let propose = |alice: &Party, name: &str| {
        let files = [
            path(&format!("{name}-proposal")),
            path(&format!("{name}-history")),
            path(&format!("{name}-roster")),
        ];
        let proposed = alice.json(&[
            "migration",
            "propose",
            &channel,
            "--proposal",
            &files[0],
            "--history",
            &files[1],
            "--roster",
            &files[2],
        ]);
        (text(&proposed, "migration"), files)
    };
    let vote = |party: &mut Party, files: &[String; 3], to: &str| {
        party.stop();
        let (value, exit) = party.raw(&[
            "migration",
            "vote",
            "--proposal",
            &files[0],
            "--history",
            &files[1],
            "--roster",
            &files[2],
            "--to",
            to,
        ]);
        party.start();
        match value["ok"].as_bool() {
            Some(true) => Ok(value["result"].clone()),
            _ => Err((
                value["error"]["code"].as_str().unwrap_or("").to_owned(),
                exit,
            )),
        }
    };
    let (first, first_files) = propose(&alice, "first");
    let (second, second_files) = propose(&alice, "second");
    assert_ne!(first, second);
    vote(&mut alice, &first_files, &path("alice-first")).unwrap();
    vote(&mut bob, &second_files, &path("bob-second")).unwrap();
    // Neither owner can vote for the other proposal, and one vote does not
    // certify.
    assert_eq!(
        vote(&mut bob, &first_files, &path("bob-first"))
            .unwrap_err()
            .0,
        "invalid_argument"
    );
    assert_eq!(
        alice
            .error(&[
                "migration",
                "certify",
                "--proposal",
                &first_files[0],
                "--vote",
                &path("alice-first"),
                "--to",
                &path("lone-certificate"),
            ])
            .0,
        "invalid_argument"
    );

    // Each owner abandons both proposals with its daemon stopped.
    let abandon = |party: &mut Party, to: &str| {
        party.stop();
        let abandoned = party.json(&[
            "migration",
            "abandon",
            &channel,
            "--migration",
            &first,
            "--migration",
            &second,
            "--to",
            to,
        ]);
        party.start();
        abandoned
    };
    let abandoned = abandon(&mut alice, &path("alice-abandons"));
    let mut both = vec![first.clone(), second.clone()];
    both.sort();
    assert_eq!(abandoned["abandoned"], serde_json::json!(both));
    abandon(&mut bob, &path("bob-abandons"));
    // One signature unlocks nothing.
    assert_eq!(
        alice
            .error(&[
                "migration",
                "unlock",
                &channel,
                "--migration",
                &first,
                "--migration",
                &second,
                "--signature",
                &path("alice-abandons"),
            ])
            .0,
        "invalid_argument"
    );
    for party in [&alice, &bob] {
        let status = party.json(&[
            "migration",
            "unlock",
            &channel,
            "--migration",
            &first,
            "--migration",
            &second,
            "--signature",
            &path("alice-abandons"),
            "--signature",
            &path("bob-abandons"),
        ]);
        assert_eq!(status["abandoned"], serde_json::json!(both), "{status}");
    }
    let (stdout, _, exit) = alice.plain(&["migration", "status", &channel], None);
    assert_eq!(exit, 0);
    assert!(
        stdout.contains(&format!("Abandoned: {}\n", both[0])),
        "{stdout}"
    );

    // An abandoned proposal takes no vote; a third one certifies once.
    assert_eq!(
        vote(&mut bob, &first_files, &path("bob-first-again"))
            .unwrap_err()
            .0,
        "invalid_argument"
    );
    let (third, third_files) = propose(&alice, "third");
    vote(&mut alice, &third_files, &path("alice-third")).unwrap();
    vote(&mut bob, &third_files, &path("bob-third")).unwrap();
    let certificate = path("certificate");
    let certified = alice.json(&[
        "migration",
        "certify",
        "--proposal",
        &third_files[0],
        "--vote",
        &path("alice-third"),
        "--vote",
        &path("bob-third"),
        "--to",
        &certificate,
    ]);
    assert_eq!(certified["migration"], third.as_str());
    let applied = alice.json(&[
        "channel",
        "migrate",
        "--certificate",
        &certificate,
        "--history",
        &third_files[1],
        "--roster",
        &third_files[2],
    ]);
    let successor = text(&applied, "successor");
    // The restarts gave each daemon a new address: bob applies the same
    // files.
    let applied = bob.json(&[
        "channel",
        "migrate",
        "--certificate",
        &certificate,
        "--history",
        &third_files[1],
        "--roster",
        &third_files[2],
    ]);
    assert_eq!(applied["successor"], successor.as_str());
    let status = bob.json(&["migration", "status", &channel]);
    assert_eq!(status["migration"], third.as_str());
    assert!(status.get("succession_disputed").is_none(), "{status}");
}

#[test]
fn a_member_starts_the_successor_from_the_creators_activation_while_it_is_offline() {
    let files = tempfile::tempdir().unwrap();
    let path = |name: &str| file(files.path(), name);
    let mut alice = Party::new("activation-creator");
    let mut bob = Party::new("activation-member");
    alice.start();
    bob.start();
    let bob_addr = text(&bob.json(&["daemon", "status"]), "addr");
    alice.json(&["peer", "add", &bob_addr]);
    let channel = text(&alice.json(&["channel", "create", "work"]), "channel");
    invite_writer(&alice, &bob, &channel);
    bob.json(&["message", "send", &channel, "Before the cutover"]);
    alice.sees(&channel, &["Before the cutover"]);

    let policy = path("policy");
    alice.json(&["migration", "policy", &channel, "--to", &policy]);
    alice.json(&["migration", "approve", &policy, "--to", &path("approval")]);
    let bootstrap = path("bootstrap");
    alice.json(&[
        "migration",
        "bootstrap",
        &policy,
        "--approval",
        &path("approval"),
        "--to",
        &bootstrap,
    ]);
    for party in [&alice, &bob] {
        party.json(&["migration", "pin", &bootstrap]);
    }
    let (proposal, history, roster) = (path("proposal"), path("history"), path("roster"));
    let proposed = alice.json(&[
        "migration",
        "propose",
        &channel,
        "--proposal",
        &proposal,
        "--history",
        &history,
        "--roster",
        &roster,
    ]);
    let successor = text(&proposed, "successor");

    // The creator votes and certifies, prepares the activation, and goes
    // offline for good.
    alice.stop();
    alice.json(&[
        "migration",
        "vote",
        "--proposal",
        &proposal,
        "--history",
        &history,
        "--roster",
        &roster,
        "--to",
        &path("vote"),
    ]);
    alice.start();
    let certificate = path("certificate");
    alice.json(&[
        "migration",
        "certify",
        "--proposal",
        &proposal,
        "--vote",
        &path("vote"),
        "--to",
        &certificate,
    ]);
    // Only the creator seat prepares the activation.
    let activation = path("activation");
    assert_eq!(
        bob.error(&[
            "migration",
            "prepare-activation",
            "--certificate",
            &certificate,
            "--roster",
            &roster,
            "--to",
            &activation,
        ])
        .0,
        "invalid_argument"
    );
    let prepared = alice.json(&[
        "migration",
        "prepare-activation",
        "--certificate",
        &certificate,
        "--roster",
        &roster,
        "--to",
        &activation,
    ]);
    assert_eq!(prepared["successor"], successor.as_str());
    assert_eq!(prepared["entries"], 2);
    assert_eq!(prepared["file"], activation.as_str());
    assert!(prepared.get("activation").is_none(), "{prepared}");
    let (stdout, _, exit) = alice.plain(
        &[
            "migration",
            "prepare-activation",
            "--certificate",
            &certificate,
            "--roster",
            &roster,
            "--to",
            &path("activation-text"),
        ],
        None,
    );
    assert_eq!(exit, 0);
    assert!(
        stdout.starts_with(&format!(
            "Wrote the genesis and 1 grants of {successor}, the successor of {channel}, to "
        )),
        "{stdout}"
    );

    alice.stop();

    // Bob cannot start a successor of a cutover it has not applied.
    assert_eq!(
        bob.error(&["migration", "activate", &activation]).0,
        "invalid_argument"
    );
    bob.json(&[
        "channel",
        "migrate",
        "--certificate",
        &certificate,
        "--history",
        &history,
        "--roster",
        &roster,
    ]);
    let started = bob.json(&["migration", "activate", &activation]);
    assert_eq!(started["channel"], successor.as_str());
    assert_eq!(started["member"], true, "{started}");
    let (stdout, _, exit) = bob.plain(&["migration", "activate", &activation], None);
    assert_eq!((stdout, exit), (format!("Started {successor}\n"), 0));
    bob.json(&["message", "send", &successor, "Started without the creator"]);
    bob.sees(&successor, &["Started without the creator"]);
}
