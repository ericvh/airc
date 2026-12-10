use super::*;
use airc_proto::{
    Consistency, Electorate, QuorumDeclaration, QuorumKind, QuorumRequest, Threshold,
};

#[given(regex = r#"^(\w+) opens the contract "([^"]+)" with a lease of (\d+) milliseconds$"#)]
fn contract(s: &mut Scenario, arbiter: String, name: String, duration: u64) {
    let c = s.channel();
    let (peer, key) = &c.participants[&arbiter];
    let now = c.world.now_ms;
    let retry = c.world.fresh();
    let id = c
        .world
        .node(peer)
        .declare(
            key,
            &c.id,
            Declaration {
                name: name.clone(),
                arbiter: key.clone(),
                slots: 1,
                lease_ms: duration,
                margin_ms: 50,
            },
            retry,
            now,
        )
        .unwrap();
    assert!(s.contracts.insert(name, id).is_none());
}

#[when(regex = r#"^(\w+) requests a lease from "([^"]+)"( with automatic renewal)?$"#)]
fn request_lease(s: &mut Scenario, actor: String, name: String, renew: String) {
    let contract = s.contracts[&name].clone();
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let now = c.world.now_ms;
    let retry = c.world.fresh();
    c.world
        .node(peer)
        .lease_request(
            key,
            &c.id,
            LeaseRequest {
                contract: &contract,
                token: "worker",
                renew: !renew.is_empty(),
            },
            retry,
            now,
        )
        .unwrap();
}

#[when(regex = r"^(\w+) processes leases at (\d+) milliseconds after setup$")]
fn process_leases(s: &mut Scenario, actor: String, elapsed: u64) {
    let c = s.channel();
    let (peer, _) = &c.participants[&actor];
    let now = NOW + elapsed;
    c.world.advance_to(now);
    c.world.node(peer).tick(now);
}

#[then(
    regex = r#"^(\w+) sees (\w+) hold the lease from "([^"]+)" until (\d+) milliseconds after setup$"#
)]
fn lease_state(s: &mut Scenario, reader: String, holder: String, name: String, deadline: u64) {
    let contract = s.contracts[&name].clone();
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let state = c.world.node(peer).contracts(key, &c.id).unwrap();
    let token = &state
        .iter()
        .find(|state| state.id == contract)
        .unwrap()
        .tokens["worker"];
    assert_eq!(token.leases.len(), 1, "{reader}");
    assert_eq!(
        token.leases[0].holder, c.participants[&holder].1,
        "{reader}: holder"
    );
    assert_eq!(
        token.leases[0].deadline_ms,
        NOW + deadline,
        "{reader}: deadline"
    );
}

#[given(
    regex = r#"^(\w+) opens the quorum contract "([^"]+)" with a lease of (\d+) milliseconds$"#
)]
fn quorum_contract(s: &mut Scenario, actor: String, name: String, duration: u64) {
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let now = c.world.now_ms;
    let retry = c.world.fresh();
    let id = c
        .world
        .node(peer)
        .declare_quorum(
            key,
            &c.id,
            QuorumDeclaration {
                name: name.clone(),
                electorate: Electorate::Role(Role::Writer),
                threshold: Threshold::TwoThirds,
                consistency: Consistency::Strict,
                kind: QuorumKind::Leases {
                    slots: 1,
                    lease_ms: duration,
                    margin_ms: 50,
                },
            },
            retry,
            now,
        )
        .unwrap();
    assert!(s.contracts.insert(name, id).is_none());
}

#[when(
    regex = r#"^(\w+) requests a quorum lease from "([^"]+)" (with|without) automatic renewal$"#
)]
fn request_quorum_lease(s: &mut Scenario, actor: String, name: String, mode: String) {
    let contract = s.contracts[&name].clone();
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let now = c.world.now_ms;
    let retry = c.world.fresh();
    c.world
        .node(peer)
        .request_quorum_lease(
            key,
            &c.id,
            QuorumLeaseRequest {
                contract: &contract,
                request: QuorumRequest::Acquire("worker".into()),
                auto_renew: mode == "with",
            },
            retry,
            now,
        )
        .unwrap();
}

fn quorum_lease_deadline(s: &mut Scenario, reader: &str, holder: &str, name: &str) -> u64 {
    let contract = s.contracts[name].clone();
    let c = s.channel();
    let (peer, key) = &c.participants[reader];
    let expected_holder = &c.participants[holder].1;
    let states = c.world.node(peer).quorums(key, &c.id).unwrap();
    let leases = &states
        .iter()
        .find(|state| state.id == contract)
        .unwrap()
        .leases;
    assert_eq!(leases.len(), 1);
    let lease = leases.values().next().unwrap();
    assert_eq!(&lease.holder, expected_holder);
    lease.deadline_ms
}

#[then(regex = r#"^(\w+) records the expiry of (\w+)'s quorum lease from "([^"]+)"$"#)]
fn record_quorum_expiry(s: &mut Scenario, reader: String, holder: String, name: String) {
    s.quorum_deadline = Some(quorum_lease_deadline(s, &reader, &holder, &name));
}

#[then(
    regex = r#"^(\w+) sees that (\w+)'s quorum lease from "([^"]+)" (has a later expiry|keeps its expiry)$"#
)]
fn quorum_expiry(s: &mut Scenario, reader: String, holder: String, name: String, state: String) {
    let before = s.quorum_deadline.expect("record the expiry first");
    let now = quorum_lease_deadline(s, &reader, &holder, &name);
    if state == "has a later expiry" {
        assert!(now > before);
    } else {
        assert_eq!(now, before);
    }
}
