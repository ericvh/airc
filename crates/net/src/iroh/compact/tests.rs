use airc_crypto::CompactSecret;

use super::super::{Config, Relays, now_ms};
use super::*;

mod authentication;

async fn endpoint() -> Transport {
    Transport::bind(Config {
        relays: Relays::Disabled,
        loopback: true,
        ..Config::default()
    })
    .await
    .unwrap()
}

fn lookup() -> ExchangeRequest {
    ExchangeRequest::Contact(CompactSecret::generate().unwrap())
}

#[tokio::test]
async fn a_hintless_token_needs_a_route_source() {
    let (holder, issuer) = tokio::join!(endpoint(), endpoint());
    let mut address = issuer.addr();
    address.direct.clear();
    let expected = KeyFingerprint::peer_auth(&issuer.peer_auth_key());
    let (gate, refused) =
        holder.prepare_compact_exchange(&address, expected, now_ms() + 30_000, lookup());
    assert!(gate.is_none());
    assert!(matches!(refused.await, Err(Error::CompactRoute)));

    holder.add_private_peer(&issuer.addr()).unwrap();
    let mut incoming = issuer.compact_requests();
    let approved = holder.compact_exchange(&address, expected, now_ms() + 30_000, lookup());
    let reply = async {
        incoming.recv().await.unwrap().reply(ExchangeReply::Refused);
    };
    let (result, ()) = tokio::time::timeout(TIMEOUT, async { tokio::join!(approved, reply) })
        .await
        .unwrap();
    assert!(matches!(result, Ok(ExchangeReply::Refused)));
}

#[tokio::test]
async fn an_unapproved_relay_hint_prevents_even_the_direct_candidate_from_dialing() {
    let approved_relay = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let holder = Transport::bind(Config {
        relays: Relays::Custom(vec![format!(
            "http://{}/",
            approved_relay.local_addr().unwrap()
        )]),
        loopback: true,
        ..Config::default()
    })
    .await
    .unwrap();
    let unapproved_relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let peer = super::super::peer_id(&::iroh::SecretKey::from_bytes(&[22; 32]).public());
    let mut address = PeerAddr {
        peer,
        relays: vec![format!(
            "http://{}/",
            unapproved_relay.local_addr().unwrap()
        )],
        direct: vec![target.local_addr().unwrap()],
    };
    let expected = KeyFingerprint::peer_auth(&holder.peer_auth_key());
    let (gate, refused) =
        holder.prepare_compact_exchange(&address, expected, now_ms() + 30_000, lookup());
    assert!(gate.is_none());
    assert!(matches!(refused.await, Err(Error::CompactRoute)));
    let mut packet = [0; 1_500];
    let observe = Duration::from_millis(150);
    let (direct, relay) = tokio::join!(
        tokio::time::timeout(observe, target.recv_from(&mut packet)),
        tokio::time::timeout(observe, unapproved_relay.accept()),
    );
    assert!(direct.is_err() && relay.is_err());
    assert!(!holder.has_address(&address.peer));
    assert!(
        holder
            .shared
            .endpoint
            .remote_info(endpoint_id(&address.peer).unwrap())
            .await
            .is_none()
    );

    address.relays.clear();
    let approved = holder.compact_exchange(&address, expected, now_ms() + 30_000, lookup());
    tokio::select! {
        packet = tokio::time::timeout(Duration::from_secs(3), target.recv_from(&mut packet)) => {
            assert!(packet.unwrap().unwrap().0 > 0);
        }
        _ = approved => panic!("the approved direct control ended before sending a datagram"),
    }
}

#[tokio::test]
async fn a_failed_peer_proof_does_not_give_ordinary_dials_a_route() {
    let (holder, issuer) = tokio::join!(endpoint(), endpoint());
    let mut incoming = issuer.compact_requests();
    let wrong = KeyFingerprint::peer_auth(&holder.peer_auth_key());
    let address = issuer.addr();
    let failed = holder.compact_exchange(&address, wrong, now_ms() + 30_000, lookup());
    tokio::select! {
        result = failed => assert!(matches!(result, Err(Error::PeerAuthUnpinned))),
        _ = incoming.recv() => panic!("a request passed a wrong issuer fingerprint"),
    }

    assert!(!holder.has_address(&address.peer));
    assert!(
        holder
            .shared
            .endpoint
            .remote_info(issuer.shared.endpoint.id())
            .await
            .is_none()
    );
    assert!(
        holder
            .send(&address.peer, b"ordinary message")
            .await
            .is_err()
    );
}

#[tokio::test]
async fn an_existing_ordinary_dial_does_not_learn_the_alternate_compact_path() {
    let config = Config {
        secret: Some([41; 32]),
        relays: Relays::Disabled,
        loopback: true,
        ..Config::default()
    };
    let (holder, ordinary, alternate) = tokio::join!(
        endpoint(),
        Transport::bind(config.clone()),
        Transport::bind(config)
    );
    let (ordinary, alternate) = (ordinary.unwrap(), alternate.unwrap());
    assert_eq!(ordinary.peer_id(), alternate.peer_id());
    let (ordinary_addr, alternate_addr) = (ordinary.addr(), alternate.addr());
    assert_ne!(ordinary_addr.direct, alternate_addr.direct);
    ordinary.add_peer(&holder.addr()).unwrap();
    ordinary
        .send(&holder.peer_id(), b"ordinary path")
        .await
        .unwrap();
    assert_eq!(
        holder.recv().await.unwrap().bytes.as_ref(),
        b"ordinary path"
    );
    assert!(!holder.has_address(&ordinary.peer_id()));

    let mut incoming = alternate.compact_requests();
    let expected = KeyFingerprint::peer_auth(&alternate.peer_auth_key());
    let (cancel, exchange) =
        holder.prepare_compact_exchange(&alternate_addr, expected, now_ms() + 30_000, lookup());
    let done = async {
        let exchange = incoming.recv().await.unwrap();
        cancel.unwrap().cancel();
        exchange.reply(ExchangeReply::Refused);
    };
    let (result, ()) = tokio::time::timeout(TIMEOUT, async { tokio::join!(exchange, done) })
        .await
        .unwrap();
    assert!(matches!(result, Err(Error::PeerAuthUnpinned)));
    let remote = holder
        .shared
        .endpoint
        .remote_info(ordinary.shared.endpoint.id())
        .await
        .unwrap();
    assert!(remote.addrs().any(|addr| matches!(addr.addr(), TransportAddr::Ip(socket) if ordinary_addr.direct.contains(socket))));
    assert!(!remote.addrs().any(|addr| matches!(addr.addr(), TransportAddr::Ip(socket) if alternate_addr.direct.contains(socket))));
    holder
        .send(&ordinary.peer_id(), b"ordinary still works")
        .await
        .unwrap();
    assert_eq!(
        ordinary.recv().await.unwrap().bytes.as_ref(),
        b"ordinary still works"
    );
}

#[tokio::test]
async fn a_successful_exchange_returns_only_the_authenticated_path() {
    let (holder, issuer) = tokio::join!(endpoint(), endpoint());
    let mut incoming = issuer.compact_requests();
    let mut address = issuer.addr();
    let silent = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    address.direct.push(silent.local_addr().unwrap());
    let expected = KeyFingerprint::peer_auth(&issuer.peer_auth_key());
    let (_, exchange) =
        holder.prepare_compact_exchange(&address, expected, now_ms() + 30_000, lookup());
    let reply = async {
        incoming.recv().await.unwrap().reply(ExchangeReply::Refused);
    };
    let (result, ()) = tokio::time::timeout(TIMEOUT, async { tokio::join!(exchange, reply) })
        .await
        .unwrap();
    let path = result.unwrap().route;
    assert_eq!(path.unwrap(), issuer.addr());
    assert!(!holder.has_address(&address.peer));
}

#[cfg(feature = "test-utils")]
#[tokio::test]
async fn an_empty_hint_uses_the_configured_relay_without_registering_a_route() {
    let relay = super::super::testing::Relay::spawn().await;
    let config = Config {
        relays: Relays::Custom(vec![relay.url.clone()]),
        direct: false,
        insecure_relay_certificates: true,
        ..Config::default()
    };
    let (holder, issuer) = tokio::join!(Transport::bind(config.clone()), Transport::bind(config));
    let (holder, issuer) = (holder.unwrap(), issuer.unwrap());
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(holder.online(), issuer.online());
    })
    .await
    .unwrap();
    let address = PeerAddr {
        peer: issuer.peer_id(),
        relays: Vec::new(),
        direct: Vec::new(),
    };
    let mut incoming = issuer.compact_requests();
    let expected = KeyFingerprint::peer_auth(&issuer.peer_auth_key());
    let (_, exchange) =
        holder.prepare_compact_exchange(&address, expected, now_ms() + 30_000, lookup());
    let reply = async {
        incoming.recv().await.unwrap().reply(ExchangeReply::Refused);
    };
    let (result, ()) = tokio::time::timeout(TIMEOUT, async { tokio::join!(exchange, reply) })
        .await
        .unwrap();
    let path = result.unwrap().route;
    assert_eq!(path.unwrap(), issuer.addr());
    assert!(
        holder
            .shared
            .endpoint
            .remote_info(issuer.shared.endpoint.id())
            .await
            .is_none()
    );
    assert!(
        holder
            .send(&address.peer, b"ordinary message")
            .await
            .is_err()
    );
}

#[tokio::test]
async fn discovery_can_supply_a_usable_path_after_a_filtered_answer() {
    use ::iroh::address_lookup::{AddressLookup, Error as LookupError, Item};

    #[derive(Debug)]
    struct Answers([EndpointAddr; 2]);

    impl AddressLookup for Answers {
        fn resolve(
            &self,
            _: EndpointId,
        ) -> Option<n0_future::boxed::BoxStream<Result<Item, LookupError>>> {
            Some(
                stream::iter(self.0.clone())
                    .map(|addr| Ok(Item::new(addr.into(), "compact test", None)))
                    .boxed(),
            )
        }
    }

    let (holder, issuer) = tokio::join!(endpoint(), endpoint());
    let issuer_id = issuer.shared.endpoint.id();
    let address = PeerAddr {
        peer: issuer.peer_id(),
        relays: Vec::new(),
        direct: Vec::new(),
    };
    holder
        .shared
        .endpoint
        .address_lookup()
        .unwrap()
        .add(Answers([
            EndpointAddr::new(issuer_id).with_ip_addr("192.0.2.1:40352".parse().unwrap()),
            issuer.addr().to_iroh().unwrap(),
        ]));
    let mut incoming = issuer.compact_requests();
    let expected = KeyFingerprint::peer_auth(&issuer.peer_auth_key());
    let (_, exchange) =
        holder.prepare_compact_exchange(&address, expected, now_ms() + 30_000, lookup());
    let reply = async {
        incoming.recv().await.unwrap().reply(ExchangeReply::Refused);
    };
    let (result, ()) = tokio::time::timeout(TIMEOUT, async { tokio::join!(exchange, reply) })
        .await
        .unwrap();
    assert_eq!(result.unwrap().route.unwrap(), issuer.addr());
    assert!(
        holder
            .shared
            .endpoint
            .remote_info(issuer_id)
            .await
            .is_none()
    );
}

#[tokio::test]
async fn removing_a_pin_invalidates_an_exchange_queued_before_connecting() {
    let (holder, issuer) = tokio::join!(endpoint(), endpoint());
    let mut incoming = issuer.compact_requests();
    let address = issuer.addr();
    let fingerprint = KeyFingerprint::peer_auth(&issuer.peer_auth_key());
    let expires_ms = now_ms() + 30_000;
    holder.set_compact_pins([], [], [(issuer.peer_id(), fingerprint)]);
    let queued = holder.compact_exchange(&address, fingerprint, expires_ms, lookup());
    holder.set_compact_pins([], [], []);

    tokio::select! {
        result = queued => assert!(matches!(result, Err(Error::PeerAuthUnpinned))),
        _ = incoming.recv() => panic!("an invalidated request reached the issuer"),
    }

    // A fresh lookup survives a change to a different endpoint's policy.
    let fresh = holder.compact_exchange(&address, fingerprint, expires_ms, lookup());
    holder.set_compact_pins([], [], [(holder.peer_id(), fingerprint)]);
    let reply = async {
        incoming.recv().await.unwrap().reply(ExchangeReply::Refused);
    };
    let (result, ()) = tokio::time::timeout(TIMEOUT, async { tokio::join!(fresh, reply) })
        .await
        .unwrap();
    assert!(matches!(result, Ok(ExchangeReply::Refused)));
}

#[tokio::test]
async fn a_reply_received_after_expiry_is_refused() {
    let (holder, issuer) = tokio::join!(endpoint(), endpoint());
    let mut incoming = issuer.compact_requests();
    let address = issuer.addr();
    let fingerprint = KeyFingerprint::peer_auth(&issuer.peer_auth_key());
    let expires_ms = now_ms() + 2_000;
    let reply = async {
        let exchange = incoming.recv().await.unwrap();
        while !expired(expires_ms) {
            tokio::time::sleep(Duration::from_millis(expires_ms.saturating_sub(now_ms()))).await;
        }
        assert!(exchange.is_open());
        exchange.reply(ExchangeReply::Refused);
    };
    let exchange = holder.compact_exchange(&address, fingerprint, expires_ms, lookup());
    let (result, ()) = tokio::time::timeout(TIMEOUT, async { tokio::join!(exchange, reply) })
        .await
        .unwrap();
    assert!(matches!(result, Err(Error::CompactExchange)));
}

#[tokio::test]
async fn a_configured_private_route_can_carry_a_compact_exchange() {
    let (holder, issuer) = tokio::join!(endpoint(), endpoint());
    let mut incoming = issuer.compact_requests();
    let address = issuer.addr();
    let mut hint = address.clone();
    hint.direct = vec!["192.0.2.1:443".parse().unwrap()];
    let fingerprint = KeyFingerprint::peer_auth(&issuer.peer_auth_key());
    let expires_ms = now_ms() + 30_000;

    let refused = holder.compact_exchange(&hint, fingerprint, expires_ms, lookup());
    assert!(matches!(refused.await, Err(Error::CompactRoute)));
    assert!(!holder.has_address(&address.peer));

    holder.add_private_peer(&address).unwrap();
    let exchange = holder.compact_exchange(&hint, fingerprint, expires_ms, lookup());
    let reply = async {
        incoming.recv().await.unwrap().reply(ExchangeReply::Refused);
    };
    let (result, ()) = tokio::time::timeout(TIMEOUT, async { tokio::join!(exchange, reply) })
        .await
        .unwrap();
    assert!(matches!(result, Ok(ExchangeReply::Refused)));
    assert_eq!(
        holder.configured_address(&address.peer),
        Some(address.clone())
    );
    assert!(!holder.has_public_address(&address.peer));
}

#[tokio::test]
async fn a_peer_with_only_the_ordinary_protocol_cannot_receive_a_compact_request() {
    let (holder, issuer) = tokio::join!(endpoint(), endpoint());
    issuer
        .shared
        .endpoint
        .set_alpns(vec![super::super::ALPN.to_vec()]);
    let mut incoming = issuer.compact_requests();
    let address = issuer.addr();
    let fingerprint = KeyFingerprint::peer_auth(&issuer.peer_auth_key());
    let exchange = holder.compact_exchange(&address, fingerprint, now_ms() + 30_000, lookup());

    tokio::select! {
        result = exchange => assert!(matches!(result, Err(Error::CompactExchange))),
        _ = incoming.recv() => panic!("the compact request reached the issuer"),
    }
}

#[tokio::test]
async fn cancellation_closes_only_the_selected_exchange() {
    let (holder, issuer) = tokio::join!(endpoint(), endpoint());
    let mut incoming = issuer.compact_requests();
    let address = issuer.addr();
    let fingerprint = KeyFingerprint::peer_auth(&issuer.peer_auth_key());
    let expires_ms = now_ms() + 30_000;
    let (cancellation, cancelled) =
        holder.prepare_compact_exchange(&address, fingerprint, expires_ms, lookup());
    let cancellation = cancellation.unwrap();
    let respond = async {
        let request = incoming.recv().await.unwrap();
        assert!(request.is_open());
        cancellation.cancel();
        request.reply(ExchangeReply::Refused);

        let request = incoming.recv().await.unwrap();
        assert!(request.is_open());
        request.reply(ExchangeReply::Refused);
    };
    let client = async {
        assert!(matches!(cancelled.await, Err(Error::PeerAuthUnpinned)));
        let fresh = holder.compact_exchange(&address, fingerprint, expires_ms, lookup());
        cancellation.cancel();
        assert!(matches!(fresh.await, Ok(ExchangeReply::Refused)));
    };
    tokio::time::timeout(TIMEOUT, async { tokio::join!(client, respond) })
        .await
        .unwrap();
}

fn fill_unknown(budget: &mut RateBudget<EndpointId>, limit: [usize; 2], per_endpoint: usize) {
    // Keep the filled window stable while the loopback exchange is scheduled.
    let at = Instant::now() + 3 * TIMEOUT;
    for marker in 0..limit[0] {
        let peer = ::iroh::SecretKey::from_bytes(&[u8::try_from(marker).unwrap(); 32]).public();
        assert!(budget.take(peer, false, at, limit, per_endpoint));
    }
}

async fn configured_peer_can_exchange(setup: impl FnOnce(&mut State)) {
    let (unknown, configured, issuer) = tokio::join!(endpoint(), endpoint(), endpoint());
    let mut incoming = issuer.compact_requests();
    issuer.add_private_peer(&configured.addr()).unwrap();
    setup(&mut issuer.shared.compact.lock().expect("lock"));
    let issuer_addr = issuer.addr();
    let fingerprint = KeyFingerprint::peer_auth(&issuer.peer_auth_key());

    let refused = unknown.compact_exchange(&issuer_addr, fingerprint, now_ms() + 30_000, lookup());
    tokio::select! {
        result = refused => assert!(result.is_err()),
        _ = incoming.recv() => panic!("a request exceeded its budget"),
    }

    let accepted =
        configured.compact_exchange(&issuer_addr, fingerprint, now_ms() + 30_000, lookup());
    let reply = async {
        let request = incoming.recv().await.unwrap();
        assert_eq!(
            request.connection.remote_id(),
            endpoint_id(&configured.peer_id()).unwrap()
        );
        request.reply(ExchangeReply::Refused);
    };
    let (result, ()) = tokio::time::timeout(TIMEOUT, async { tokio::join!(accepted, reply) })
        .await
        .unwrap();
    assert!(matches!(result, Ok(ExchangeReply::Refused)));
}

#[tokio::test]
async fn proof_capacity_is_reserved_for_configured_peers() {
    configured_peer_can_exchange(|state| {
        fill_unknown(
            &mut state.proofs,
            PROOFS_PER_SECOND,
            PROOFS_PER_ENDPOINT_PER_SECOND,
        );
    })
    .await;
}

#[tokio::test]
async fn request_capacity_is_reserved_for_configured_peers() {
    configured_peer_can_exchange(|state| {
        fill_unknown(
            &mut state.requests,
            REQUESTS_PER_SECOND,
            REQUESTS_PER_ENDPOINT_PER_SECOND,
        );
    })
    .await;
}

#[test]
fn rate_budget_refills_the_endpoint_and_its_class_together() {
    let start = Instant::now();
    let peer = ::iroh::SecretKey::from_bytes(&[1; 32]).public();
    let mut budget = RateBudget::default();
    let limit = [2, 1];

    assert!(budget.take(peer, false, start, limit, 1));
    assert!(!budget.take(peer, false, start, limit, 1));
    assert!(!budget.take(peer, true, start, limit, 1));
    assert!(budget.take(peer, false, start + Duration::from_secs(1), limit, 1));
}

fn signed_join(
    holder: &Transport,
    issuer: EndpointId,
    channel: airc_proto::ChannelId,
) -> ExchangeRequest {
    use airc_crypto::{SeededEntropy, Suite, suites::Hybrid};
    use airc_proto::Signed;
    use airc_proto::compact::{CompactJoin, ContactBundle};

    let mut entropy = SeededEntropy::new(b"compact holder");
    let (secret, identity) = Hybrid.sig_keygen(&mut entropy).unwrap();
    let (_, kem_key) = Hybrid.kem_keygen(&mut entropy).unwrap();
    let request = CompactJoin {
        issuer: *issuer.as_bytes(),
        channel,
        holder: ContactBundle {
            identity,
            kem_key,
            chain: Vec::new(),
        },
        secret: CompactSecret::generate().unwrap(),
    };
    ExchangeRequest::Join(Signed::seal(&request, &secret, &holder.shared.registry).unwrap())
}

#[tokio::test]
async fn only_v2_can_fetch_a_large_lifecycle_proof() {
    use airc_crypto::{Suite, suites::Hybrid};
    use airc_proto::ChannelId;

    let (holder, issuer) = tokio::join!(endpoint(), endpoint());
    let address = issuer.addr().to_iroh().unwrap();
    let mut incoming = issuer.compact_requests();
    let expected = KeyFingerprint::peer_auth(&issuer.peer_auth_key());
    let channel = ChannelId::Group(Hybrid.hash(&[b"compact lifecycle"]));
    let bytes = Arc::new(vec![42; LIFECYCLE_PAGE_BYTES + 17]);
    let reference =
        LifecycleProofRef::new(channel.clone(), &bytes, &holder.shared.registry).unwrap();
    let expires_ms = now_ms() + 30_000;
    for alpn in [ALPN, ALPN_LIFECYCLE] {
        let connection = holder
            .shared
            .endpoint
            .connect(address.clone(), alpn)
            .await
            .unwrap();
        let session = Session::begin(&holder.shared, address.id, None).unwrap();
        session.attach(&connection).unwrap();
        let exchange = holder.exchange_on(
            &session,
            &connection,
            expected,
            expires_ms,
            signed_join(&holder, address.id, channel.clone()),
        );
        let reply = async {
            let incoming = incoming.recv().await.unwrap();
            incoming.reply_lifecycle(
                reference.clone(),
                Arc::clone(&bytes),
                expires_ms,
                DatagramPermit::default(),
            );
        };
        let (result, ()) = tokio::time::timeout(TIMEOUT, async { tokio::join!(exchange, reply) })
            .await
            .unwrap();
        if alpn == ALPN {
            assert!(matches!(result, Ok((ExchangeReply::Refused, None))));
        } else {
            let (ExchangeReply::Lifecycle(held), Some(proof)) = result.unwrap() else {
                panic!("expected the detached proof");
            };
            assert_eq!(held, reference);
            assert_eq!(proof.as_slice(), bytes.as_slice());
        }
    }
}

#[tokio::test]
async fn revocation_interrupts_a_proof_stream_already_in_progress() {
    use ::iroh::endpoint::{ConnectOptions, QuicTransportConfig};
    use airc_crypto::{Suite, suites::Hybrid};
    use airc_proto::ChannelId;

    let (holder, issuer) = tokio::join!(endpoint(), endpoint());
    let address = issuer.addr().to_iroh().unwrap();
    let target = address.id;
    let mut incoming = issuer.compact_requests();
    let channel = ChannelId::Group(Hybrid.hash(&[b"superseded compact lifecycle"]));
    let proof = Arc::new(vec![42; LIFECYCLE_PAGE_BYTES + 17]);
    let reference =
        LifecycleProofRef::new(channel.clone(), &proof, &holder.shared.registry).unwrap();
    let permit = DatagramPermit::default();
    let reply = async {
        incoming.recv().await.unwrap().reply_lifecycle(
            reference.clone(),
            proof,
            now_ms() + 30_000,
            permit.clone(),
        );
    };
    let fetch_then_stop = async {
        // Retain unread proof data in the stream while changing the permit.
        let config = QuicTransportConfig::builder()
            .stream_receive_window(16_384u32.into())
            .build();
        let connection = holder
            .shared
            .endpoint
            .connect_with_opts(
                address,
                ALPN_LIFECYCLE,
                ConnectOptions::new().with_transport_config(config),
            )
            .await
            .unwrap()
            .await
            .unwrap();
        let key = Arc::clone(&holder.shared.peer_auth_key.lock().expect("lock"));
        let issuer_key = peer_auth::dial(
            &connection,
            connection.open_bi().await.unwrap(),
            holder.shared.endpoint.id(),
            &key.secret,
            &holder.shared.registry,
        )
        .await
        .unwrap();
        assert_eq!(issuer_key, issuer.peer_auth_key());
        let (mut send, mut recv) = connection.open_bi().await.unwrap();
        send.write_all(&[READY]).await.unwrap();
        let mut ready = [0];
        recv.read_exact(&mut ready).await.unwrap();
        assert_eq!(ready, [READY]);
        send.write_all(&encode(&signed_join(&holder, target, channel)).unwrap())
            .await
            .unwrap();
        send.finish().unwrap();
        let metadata = recv.read_to_end(MAX_COMPACT_EXCHANGE_BYTES).await.unwrap();
        assert!(
            matches!(decode_strict(&metadata), Ok(ExchangeReply::Lifecycle(held)) if held == reference)
        );
        let mut stream = connection.accept_uni().await.unwrap();
        let mut first = [0];
        stream.read_exact(&mut first).await.unwrap();
        assert_eq!(first, [42]);
        permit.revoke();
        assert!(stream.read_to_end(MAX_LIFECYCLE_PROOF_BYTES).await.is_err());
        assert!(
            matches!(connection.closed().await, ConnectionError::ApplicationClosed(close) if close.error_code == 1u32.into())
        );
    };
    tokio::time::timeout(TIMEOUT, async { tokio::join!(fetch_then_stop, reply) })
        .await
        .unwrap();
}
