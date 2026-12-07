use super::*;
use crate::contract::{Token, Waiting};
use airc_crypto::{Digest, SuiteId};

fn key(n: u8) -> PublicKey {
    PublicKey::new(SuiteId(1), vec![n])
}

fn id(n: u8) -> MsgId {
    MsgId(Digest::new(SuiteId(1), vec![n]))
}

fn reference(n: u8, author: &PublicKey) -> EntryRef {
    EntryRef {
        id: id(n),
        author: author.clone(),
        seq: u64::from(n),
    }
}

fn lease(holder: &PublicKey, request: u8, grant: u8, deadline_ms: u64) -> Lease {
    Lease {
        grant: id(grant),
        request: id(request),
        holder: holder.clone(),
        counter: u64::from(grant),
        deadline_ms,
        extensions: 0,
        renewal: None,
        released: None,
    }
}

fn contract(arbiter: &PublicKey, token: Token) -> Contract {
    Contract {
        id: id(1),
        declared_by: arbiter.clone(),
        declared_owner: arbiter.clone(),
        declared_kind: None,
        declaration: Declaration {
            name: "build".into(),
            arbiter: arbiter.clone(),
            slots: 2,
            lease_ms: 1_000,
            margin_ms: 0,
        },
        complete: true,
        arbiter_present: true,
        tokens: BTreeMap::from([("worker".into(), token)]),
    }
}

#[test]
fn expiration_and_extension_precede_the_first_eligible_grant_in_receipt_order() {
    let arbiter = key(1);
    let peer = key(2);
    let renewal = reference(6, &arbiter);
    let first_eligible = reference(9, &peer);
    let held = [
        reference(7, &arbiter),
        reference(8, &peer),
        first_eligible.clone(),
        renewal.clone(),
    ];
    let state = contract(
        &arbiter,
        Token {
            leases: vec![
                lease(&peer, 2, 3, 1_000),
                Lease {
                    renewal: Some(renewal.id.clone()),
                    ..lease(&arbiter, 4, 5, 1_400)
                },
            ],
            waiting: held[..3]
                .iter()
                .map(|entry| Waiting {
                    request: entry.id.clone(),
                    identity: entry.author.clone(),
                })
                .collect(),
            ..Token::default()
        },
    );
    let view = LeaseView {
        identity: &arbiter,
        states: std::slice::from_ref(&state),
        members: &BTreeMap::new(),
        direct: true,
        positions: Some(&BTreeMap::from([(id(7), 0), (id(9), 1), (id(8), 2)])),
    };
    let plan = view.plan(
        1_000,
        |_| false,
        |id| held.iter().find(|entry| entry.id == *id).cloned(),
    );
    assert_eq!(plan.live_requests, BTreeSet::from([id(4), id(7)]));
    assert_eq!(
        plan.operations,
        [
            ContractOp::End {
                contract: id(1),
                grant: id(3),
                reason: EndReason::Expired,
            },
            ContractOp::Extend {
                contract: id(1),
                grant: id(5),
                renew: renewal,
            },
            ContractOp::Grant {
                contract: id(1),
                request: first_eligible,
            },
        ]
    );
}

#[test]
fn an_incomplete_view_allows_holder_renewal_at_midpoint() {
    let arbiter = key(1);
    let state = Contract {
        complete: false,
        ..contract(
            &arbiter,
            Token {
                leases: vec![lease(&arbiter, 2, 3, 1_000)],
                waiting: vec![Waiting {
                    request: id(4),
                    identity: key(2),
                }],
                ..Token::default()
            },
        )
    };
    let view = LeaseView {
        identity: &arbiter,
        states: std::slice::from_ref(&state),
        members: &BTreeMap::new(),
        direct: true,
        positions: Some(&BTreeMap::from([(id(4), 0)])),
    };
    let plan = |at| view.plan(at, |request| *request == id(2), |_| panic!("arbiter move"));
    assert!(plan(499).operations.is_empty());
    assert_eq!(
        plan(500).operations,
        [ContractOp::Renew {
            contract: id(1),
            grant: id(3),
        }]
    );
    assert!(plan(1_000).operations.is_empty());
    assert_eq!(plan(1_000).live_requests, BTreeSet::from([id(2)]));
}
