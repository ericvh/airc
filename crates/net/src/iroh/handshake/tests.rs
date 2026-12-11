use std::net::Ipv4Addr;
use std::time::Duration;

use airc_crypto::{CompactSecret, KeyFingerprint};
use airc_proto::compact::{ExchangeReply, ExchangeRequest};

use super::super::{Config, Error, Relays, Transport, now_ms};
use super::*;

fn source(port: u16) -> Source {
    Source::Direct(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
}

fn permit(decision: Decision) -> Permit {
    let Decision::Admit(permit) = decision else {
        panic!("handshake was refused");
    };
    permit
}

#[test]
fn a_source_cannot_take_another_slot_while_at_its_limit() {
    let budget = Arc::new(Handshakes::new(&Limits::default()));
    let at = Instant::now();
    let src = source(1);
    let first = permit(budget.decide(src, Priority::General, at));
    let second = permit(budget.decide(src, Priority::General, at));
    assert!(matches!(
        budget.decide(src, Priority::Configured, at),
        Decision::Refuse
    ));
    drop(first);
    let third = permit(budget.decide(src, Priority::General, at));
    drop((second, third));
    let state = budget.state.lock().unwrap();
    assert!(state.sources.is_empty());
    assert_eq!(state.occupied, [0, 0]);
}

#[test]
fn configured_handshakes_keep_a_work_budget_after_general_attempts_finish() {
    let budget = Arc::new(Handshakes::new(&Limits::default()));
    let at = Instant::now();
    for index in 0..budget.slots[0] * 4 {
        let src = source(u16::try_from(index + 1).unwrap());
        drop(permit(budget.decide(src, Priority::General, at)));
    }
    let src = source(2_001);
    assert!(matches!(
        budget.decide(src, Priority::General, at),
        Decision::Refuse
    ));
    for _ in 0..budget.per_source {
        assert!(matches!(
            budget.decide(src, Priority::ValidateAddress, at),
            Decision::Retry
        ));
    }
    assert!(matches!(
        budget.decide(src, Priority::ValidateAddress, at),
        Decision::Refuse
    ));
    for index in 0..budget.slots[1] * 4 - budget.per_source {
        let other = source(u16::try_from(3_000 + index).unwrap());
        assert!(matches!(
            budget.decide(other, Priority::ValidateAddress, at),
            Decision::Retry
        ));
    }
    assert!(matches!(
        budget.decide(source(4_000), Priority::ValidateAddress, at),
        Decision::Refuse
    ));
    let reserved = permit(budget.decide(src, Priority::Configured, at));
    assert_eq!(reserved.lane, 1);
    drop(reserved);
    let next = permit(budget.decide(src, Priority::General, at + Duration::from_secs(1)));
    assert_eq!(next.lane, 0);
}

#[test]
fn the_reserve_has_a_separate_concurrency_ceiling() {
    let budget = Arc::new(Handshakes::new(&Limits::default()));
    let at = Instant::now();
    let mut in_flight = Vec::new();
    for index in 0..budget.slots.iter().sum::<usize>() {
        let src = source(u16::try_from(index + 1).unwrap());
        in_flight.push(permit(budget.decide(src, Priority::Configured, at)));
    }
    let src = source(2_001);
    assert!(matches!(
        budget.decide(src, Priority::Configured, at),
        Decision::Refuse
    ));
    assert!(matches!(
        budget.decide(src, Priority::ValidateAddress, at),
        Decision::Refuse
    ));
    drop(in_flight.pop());
    let replacement = permit(budget.decide(src, Priority::Configured, at));
    assert_eq!(replacement.lane, 1);
}

async fn exchange_with_general_slots_held(
    issuer: &Transport,
    known: &Transport,
    other: &Transport,
) {
    // Hold synthetic permits without launching extra traffic. The two real dials
    // still pass through the endpoint accept loop and compact proof gate.
    let budget = &issuer.shared.handshakes;
    let occupied: Vec<_> = (0..budget.slots[0])
        .map(|index| {
            let src = source(u16::try_from(index + 1).unwrap());
            permit(budget.decide(src, Priority::General, Instant::now()))
        })
        .collect();
    let mut requests = issuer.compact_requests();
    let addr = issuer.addr();
    let fingerprint = KeyFingerprint::peer_auth(&issuer.peer_auth_key());
    let expires = now_ms() + 25_000;
    let lookup = || ExchangeRequest::Contact(CompactSecret::generate().unwrap());

    let refused = other.compact_exchange(&addr, fingerprint, expires, lookup());
    tokio::select! {
        result = refused => assert!(matches!(result, Err(Error::CompactExchange))),
        _ = requests.recv() => panic!("the other peer used reserved handshake capacity"),
    }
    let secret = CompactSecret::generate().unwrap();
    let accepted = known.compact_exchange(
        &addr,
        fingerprint,
        expires,
        ExchangeRequest::Contact(secret.clone()),
    );
    let reply = async {
        let request = requests.recv().await.unwrap();
        assert!(
            matches!(&request.request, ExchangeRequest::Contact(received) if received == &secret)
        );
        request.reply(ExchangeReply::Refused);
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(accepted, reply)
    })
    .await
    .unwrap();
    assert!(matches!(result, Ok(ExchangeReply::Refused)));
    assert_eq!(budget.state.lock().unwrap().occupied, [occupied.len(), 0]);
}

#[tokio::test]
async fn a_configured_loopback_route_has_handshake_capacity_under_load() {
    let config = Config {
        relays: Relays::Disabled,
        loopback: true,
        ..Config::default()
    };
    let (issuer, known, other) = three(config).await;
    issuer.add_private_peer(&known.addr()).unwrap();
    exchange_with_general_slots_held(&issuer, &known, &other).await;
}

async fn three(config: Config) -> (Transport, Transport, Transport) {
    let endpoints = tokio::join!(
        Transport::bind(config.clone()),
        Transport::bind(config.clone()),
        Transport::bind(config),
    );
    (
        endpoints.0.unwrap(),
        endpoints.1.unwrap(),
        endpoints.2.unwrap(),
    )
}

#[cfg(feature = "test-utils")]
#[tokio::test]
async fn a_pinned_relay_peer_has_handshake_capacity_under_load() {
    let relay = super::super::testing::Relay::spawn().await;
    let config = Config {
        relays: Relays::Custom(vec![relay.url.clone()]),
        direct: false,
        insecure_relay_certificates: true,
        ..Config::default()
    };
    let (issuer, known, other) = three(config).await;
    issuer.set_compact_pins(
        [],
        [],
        [(
            known.peer_id(),
            KeyFingerprint::peer_auth(&known.peer_auth_key()),
        )],
    );
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(issuer.online(), known.online(), other.online());
    })
    .await
    .unwrap();
    exchange_with_general_slots_held(&issuer, &known, &other).await;
}
