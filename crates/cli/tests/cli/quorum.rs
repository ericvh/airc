//! Process contracts for quorum commands.

use serde_json::json;

use crate::common::*;

#[test]
fn vote_and_quorum_lease_commands_show_certified_state() {
    let mut party = Party::new("quorum");
    party.start();
    let author = text(&party.json(&["identity", "show"]), "identity");
    let channel = text(&party.json(&["channel", "create", "ops"]), "channel");
    let votes = ["vote", "list", &channel];
    assert_eq!(party.plain(&votes, None), (String::new(), String::new(), 0));
    let deadline = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis()
        + 30_000)
        .to_string();
    let declared = [
        "vote",
        "declare",
        &channel,
        "Ship?",
        "--deadline-ms",
        &deadline,
        "--owner",
        &author,
        "--threshold",
        "unanimous",
        "--idem",
        "00000000000000000000000000000031",
    ];
    let vote = text(&party.json(&declared), "id");
    assert_eq!(text(&party.json(&declared), "id"), vote);
    let cast = [
        "vote",
        "cast",
        &channel,
        &vote,
        "approve",
        "--idem",
        "00000000000000000000000000000032",
    ];
    let cast_id = text(&party.json(&cast), "id");
    assert_eq!(text(&party.json(&cast), "id"), cast_id);
    let state = party.until(&votes, |v| v["quorums"][0]["outcome"] == true);
    assert_eq!(state["quorums"][0]["ballots"][&author], true);
    let certified = &state["quorums"][0]["decisions"][0];
    let encoded = text(certified, "proposal");
    let proposal: airc_proto::QuorumProposal = airc_proto::decode_strict(
        &airc_daemon::text::unhex(encoded.strip_prefix("quorum-proposal:").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(
        text(certified, "id"),
        airc_daemon::text::message(&proposal.id(&airc_crypto::Registry::default()).unwrap())
    );
    assert_eq!(state["quorums"][0]["electorates"][&vote][&author], author);
    let mut plain_args = vec!["--plain"];
    plain_args.extend(votes);
    assert_eq!(
        party.plain(&plain_args, None),
        (
            format!(
                "{vote}\tvote\t{vote}\t{}\t{author}\t{author}\t-\t1\t1\tapproved\t0\t0\tShip?\n",
                text(&state["quorums"][0], "parent")
            ),
            String::new(),
            0
        ),
    );
    assert_eq!(
        party.error(&["vote", "cast", &channel, &vote, "reject"]),
        ("invalid_argument".into(), 1)
    );
    party
        .assert(
            &[
                "vote",
                "declare",
                &channel,
                "Bad",
                "--deadline-ms",
                &deadline,
                "--owner",
                &author,
                "--role",
                "writer",
            ],
            None,
        )
        .code(2)
        .stdout(predicates::str::is_empty());

    let contract = text(
        &party.json(&[
            "quorum",
            "declare",
            &channel,
            "worker",
            "--lease-ms",
            "8000",
        ]),
        "id",
    );
    let list = ["quorum", "list", &channel];
    let request = text(
        &party.json(&[
            "quorum",
            "acquire",
            &channel,
            &contract,
            "build",
            "--auto-renew",
        ]),
        "id",
    );
    let state = party.until(&list, |v| {
        v["quorums"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["leases"][0]["request"] == request)
    });
    let contract_state = state["quorums"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == contract)
        .unwrap();
    let grant = text(&contract_state["leases"][0], "grant");
    assert_eq!(contract_state["leases"][0]["fence"], 1);
    let first_deadline = contract_state["leases"][0]["deadline_ms"].as_u64().unwrap();
    party.until(&list, |v| {
        v["quorums"].as_array().unwrap().iter().any(|c| {
            c["id"] == contract
                && c["leases"][0]["grant"] == grant
                && c["leases"][0]["deadline_ms"]
                    .as_u64()
                    .is_some_and(|deadline| deadline > first_deadline)
        })
    });
    let release = [
        "quorum",
        "release",
        &channel,
        &contract,
        &grant,
        "--idem",
        "00000000000000000000000000000033",
    ];
    let released = text(&party.json(&release), "id");
    let done = party.until(&list, |v| {
        v["quorums"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == contract && c["leases"] == json!([]))
    });
    let contract_state = done["quorums"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == contract)
        .unwrap();
    let decisions = items(contract_state, "decisions");
    assert_eq!(decisions[1]["action"], "extend");
    assert_eq!(decisions.last().unwrap()["action"], "end");
    assert_eq!(text(&party.json(&release), "id"), released);
    party.stop();
}
