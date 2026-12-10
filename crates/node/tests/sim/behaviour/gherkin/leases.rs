use super::*;
use airc_proto::{QuorumKind, QuorumRequest};

const TOKEN: &str = "worker";

#[given(
    regex = r#"^(\w+) opens the (quorum )?lease contract "([^"]+)" with a lease of (\d+) milliseconds$"#
)]
fn contract(s: &mut Scenario, actor: String, quorum: String, name: String, duration: u64) {
    let c = s.channel();
    let id = if quorum.is_empty() {
        let (peer, key) = &c.participants[&actor];
        let now = c.world.now_ms;
        let retry = c.world.fresh();
        c.world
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
            .unwrap()
    } else {
        super::quorum::open_quorum(
            c,
            &actor,
            &name,
            QuorumKind::Leases {
                slots: 1,
                lease_ms: duration,
                margin_ms: 50,
            },
        )
    };
    assert!(s.contracts.insert(name, id).is_none());
}

#[when(
    regex = r#"^(\w+) requests a (quorum )?lease from "([^"]+)" (with|without) automatic renewal$"#
)]
fn request_lease(s: &mut Scenario, actor: String, quorum: String, name: String, renew: String) {
    let contract = s.contracts[&name].clone();
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let now = c.world.now_ms;
    let retry = c.world.fresh();
    let renew = renew == "with";
    let node = c.world.node(peer);
    if quorum.is_empty() {
        node.lease_request(
            key,
            &c.id,
            LeaseRequest {
                contract: &contract,
                token: TOKEN,
                renew,
            },
            retry,
            now,
        )
        .unwrap();
    } else {
        node.request_quorum_lease(
            key,
            &c.id,
            QuorumLeaseRequest {
                contract: &contract,
                request: QuorumRequest::Acquire(TOKEN.into()),
                auto_renew: renew,
            },
            retry,
            now,
        )
        .unwrap();
    }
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
    regex = r#"^(\w+) sees (\w+) hold the (quorum )?lease from "([^"]+)" until (\d+) milliseconds after setup$"#
)]
fn lease_state(
    s: &mut Scenario,
    reader: String,
    holder: String,
    quorum: String,
    name: String,
    expires: u64,
) {
    let contract = s.contracts[&name].clone();
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let (actual_holder, actual_deadline) = if quorum.is_empty() {
        let state = c
            .world
            .node(peer)
            .contracts(key, &c.id)
            .unwrap()
            .into_iter()
            .find(|state| state.id == contract)
            .unwrap_or_else(|| panic!("{reader} has no contract {name:?}"));
        let [lease] = state.tokens[TOKEN].leases.as_slice() else {
            panic!("{reader} must see one lease for {name:?}");
        };
        (lease.holder.clone(), lease.deadline_ms)
    } else {
        let state = c
            .world
            .node(peer)
            .quorums(key, &c.id)
            .unwrap()
            .into_iter()
            .find(|state| state.id == contract)
            .unwrap_or_else(|| panic!("{reader} has no quorum contract {name:?}"));
        assert_eq!(
            state.leases.len(),
            1,
            "{reader}: quorum leases for {name:?}"
        );
        let lease = state.leases.into_values().next().unwrap();
        (lease.holder, lease.deadline_ms)
    };
    assert_eq!(
        (&actual_holder, actual_deadline),
        (&c.participants[&holder].1, NOW + expires),
        "{reader}: expected {holder} to hold the lease from {name:?} until {expires} ms after setup"
    );
}
