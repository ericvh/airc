//! Detached signatures only. No fixture sends a control message.
mod route_hints;

pub(super) use route_hints::Advertisement;

use super::{Protocol, support::key};
use airc_crypto::{
    KemPublicKey, KemSecretKey, Registry, SeededEntropy, SuiteId,
    suites::{Classic, Hybrid, PostQuantum},
};
use airc_proto::{
    Error, Signed, TransportBinding, TransportKind,
    introduction::{
        Binding, Choice, Contact, Decision, Disclosure, HintedContact, Leg, Link, Relay, Request,
        bindings,
    },
};
use cucumber::{given, then, when};

struct Pair {
    request: Signed<Request>,
    decision: Signed<Decision>,
    secret: KemSecretKey,
    disclosure: Disclosure,
    /// The contact with route hints, when the recipient chose some: the
    /// decision commits to it instead of `disclosure`.
    hinted: Option<Disclosure<HintedContact>>,
}

impl std::fmt::Debug for Pair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pair").finish_non_exhaustive()
    }
}
impl Pair {
    fn leg(&self) -> Leg<'_> {
        Leg {
            request: &self.request,
            decision: &self.decision,
        }
    }
}
#[derive(Debug)]
pub(super) struct Case {
    suite: SuiteId,
    first: Pair,
    second: Pair,
    now: u64,
    result: Option<Result<[Binding; 2], Error>>,
    /// Whether the first and the second request allow route hints.
    allowed: [bool; 2],
    /// Charlie's and Bob's route hints: none for a version 1 contact.
    hints: [Option<Vec<String>>; 2],
    /// Why a recipient could not sign a contact with its route hints.
    signing: Option<Error>,
    /// Charlie's sealed relay, as bytes.
    relay: Option<Result<Vec<u8>, Error>>,
}
const LINK_SALT: [u8; 32] = [0x75; 32];

fn contact(suite: SuiteId, recipient: &str, choice: Choice, exchange: KemPublicKey) -> Disclosure {
    let (salt, identity) = match choice {
        Choice::Private => ([0xa7; 32], "Cedar"),
        Choice::Primary => ([0x61; 32], recipient),
    };
    let (_, encryption) = Registry::default()
        .get(suite)
        .unwrap()
        .kem_keygen(&mut SeededEntropy::new(
            format!("contact-{identity}").as_bytes(),
        ))
        .unwrap();
    let (secret, signer) = key(suite, identity);
    let contact = Contact {
        route: TransportBinding {
            identity: signer,
            transport: TransportKind::InMemory,
            node_id: format!("endpoint-{identity}").into_bytes(),
            not_after_ms: 100,
        },
        kem_key: encryption,
        exchange,
    };
    Disclosure {
        salt,
        contact: Signed::seal(&contact, &secret, &Registry::default()).unwrap(),
    }
}

fn pair(
    suite: SuiteId,
    recipient: &str,
    n: u8,
    previous: Option<airc_crypto::Digest>,
    choice: Choice,
) -> Pair {
    build(suite, recipient, n, previous, choice, false, None).unwrap()
}

/// A recipient's signed request and decision. With route hints, the
/// decision commits to a contact that carries them; signing that contact
/// is what can fail.
fn build(
    suite: SuiteId,
    recipient: &str,
    n: u8,
    previous: Option<airc_crypto::Digest>,
    choice: Choice,
    route_hints: bool,
    hints: Option<&[String]>,
) -> Result<Pair, Error> {
    let registry = Registry::default();
    let (alice, introducer) = key(suite, "Alice");
    let (secret, public) = key(suite, recipient);
    let (request, opened) = Signed::seal_opened(
        Request {
            introducer: introducer.clone(),
            recipient: public.clone(),
            nonce: [n; 32],
            expires_ms: 100,
            link: match previous {
                None => Link::first(
                    &key(suite, "Bob").1,
                    &[2; 32],
                    &LINK_SALT,
                    &introducer,
                    &registry,
                )
                .unwrap(),
                Some(id) => Link::Second(id),
            },
            route_hints,
        },
        &alice,
        &registry,
    )
    .unwrap();
    let (exchange_secret, exchange) = registry
        .get(suite)
        .unwrap()
        .kem_keygen(&mut SeededEntropy::new(
            format!("exchange-{recipient}-{n}").as_bytes(),
        ))
        .unwrap();
    let disclosure = contact(suite, recipient, choice, exchange);
    let hinted = hints
        .map(|hints| hinted(&disclosure, recipient, choice, hints))
        .transpose()?;
    let offer = match &hinted {
        Some(hinted) => hinted.offer(&registry).unwrap(),
        None => disclosure.offer(&registry).unwrap(),
    };
    let decision = Signed::seal(
        &Decision {
            recipient: public,
            request: opened.id,
            acceptance: Some((choice, offer)),
            trusted_introducer: Some(introducer),
        },
        &secret,
        &registry,
    )
    .unwrap();
    Ok(Pair {
        request,
        decision,
        disclosure,
        hinted,
        secret: exchange_secret,
    })
}

/// The same contact as `disclosure`, signed again with `hints`.
fn hinted(
    disclosure: &Disclosure,
    recipient: &str,
    choice: Choice,
    hints: &[String],
) -> Result<Disclosure<HintedContact>, Error> {
    let registry = Registry::default();
    let contact = disclosure.contact.open(&registry).unwrap().value;
    let identity = match choice {
        Choice::Private => "Cedar",
        Choice::Primary => recipient,
    };
    let secret = key(contact.route.identity.suite, identity).0;
    Ok(Disclosure {
        contact: Signed::seal(
            &HintedContact {
                contact,
                route_hints: hints.to_vec(),
            },
            &secret,
            &registry,
        )?,
        salt: disclosure.salt,
    })
}
fn case(w: &mut Protocol) -> &mut Case {
    w.introduction.as_deref_mut().unwrap()
}

#[given(
    regex = r"^Charlie and Bob explicitly trust Alice for one (classic|post-quantum|hybrid) introduction$"
)]
fn arrange(w: &mut Protocol, name: String) {
    let suite = match name.as_str() {
        "classic" => Classic::ID,
        "hybrid" => Hybrid::ID,
        "post-quantum" => PostQuantum::ID,
        _ => unreachable!(),
    };
    let first = pair(suite, "Charlie", 1, None, Choice::Private);
    let id = first.decision.open(&Registry::default()).unwrap().id;
    let second = pair(suite, "Bob", 2, Some(id), Choice::Primary);
    let mut case = Case {
        suite,
        first,
        second,
        now: 99,
        result: None,
        allowed: [false; 2],
        hints: Default::default(),
        signing: None,
        relay: None,
    };
    case.rebuild();
    w.introduction = Some(Box::new(case));
}

impl Case {
    /// Signs both legs again from the request flags and route hints. A
    /// contact that cannot be signed leaves the legs as they were.
    fn rebuild(&mut self) {
        let registry = Registry::default();
        let first = match build(
            self.suite,
            "Charlie",
            1,
            None,
            Choice::Private,
            self.allowed[0],
            self.hints[0].as_deref(),
        ) {
            Ok(first) => first,
            Err(error) => {
                self.signing = Some(error);
                return;
            }
        };
        let id = first.decision.open(&registry).unwrap().id;
        let second = match build(
            self.suite,
            "Bob",
            2,
            Some(id),
            Choice::Primary,
            self.allowed[1],
            self.hints[1].as_deref(),
        ) {
            Ok(second) => second,
            Err(error) => {
                self.signing = Some(error);
                return;
            }
        };
        // The route-hint flag's inheritance is a scenario of its own.
        if self.allowed == [false; 2] {
            let next = first
                .leg()
                .second_request(key(self.suite, "Bob").1, [2; 32], &LINK_SALT, 1, &registry)
                .unwrap();
            assert_eq!(next, second.request.open(&registry).unwrap().value);
        }
        self.first = first;
        self.second = second;
    }
}

#[given(
    regex = r"^(Charlie|Bob) (accepts without trust|declines|trusts another introducer|answers another request)$"
)]
fn change(w: &mut Protocol, who: String, what: String) {
    let c = case(w);
    let registry = Registry::default();
    let leg = if who == "Charlie" {
        &mut c.first
    } else {
        &mut c.second
    };
    let mut decision = leg.decision.open(&registry).unwrap().value;
    match what.as_str() {
        "accepts without trust" => decision.trusted_introducer = None,
        "declines" => {
            decision.acceptance = None;
            decision.trusted_introducer = None;
        }
        "trusts another introducer" => decision.trusted_introducer = Some(key(c.suite, "Dana").1),
        "answers another request" => {
            decision.request = pair(c.suite, &who, 3, None, Choice::Private)
                .request
                .open(&registry)
                .unwrap()
                .id
        }
        _ => unreachable!(),
    }
    leg.decision = Signed::seal(&decision, &key(c.suite, &who).0, &registry).unwrap();
}
#[given("Bob answers a different first approval")]
fn unrelated(w: &mut Protocol) {
    let c = case(w);
    let id = pair(c.suite, "Charlie", 4, None, Choice::Private)
        .decision
        .open(&Registry::default())
        .unwrap()
        .id;
    c.second = pair(c.suite, "Bob", 2, Some(id), Choice::Primary);
}
#[given(regex = r"^Alice changes the second (recipient|nonce)$")]
fn redirected(w: &mut Protocol, field: String) {
    let c = case(w);
    let id = c.first.decision.open(&Registry::default()).unwrap().id;
    let (who, nonce) = if field == "recipient" {
        ("Dana", 2)
    } else {
        ("Bob", 5)
    };
    assert!(
        c.first
            .leg()
            .second_request(
                key(c.suite, who).1,
                [nonce; 32],
                &LINK_SALT,
                1,
                &Registry::default()
            )
            .is_err()
    );
    // Also check an independently signed second request that bypassed the constructor.
    c.second = pair(c.suite, who, nonce, Some(id), Choice::Primary);
}

#[given("the introduction has reached its expiry")]
fn expired(w: &mut Protocol) {
    case(w).now = 100;
}

#[when("Alice verifies the two signed decisions")]
fn prepare(w: &mut Protocol) {
    let c = case(w);
    c.result = Some(bindings(
        c.first.leg(),
        c.second.leg(),
        &LINK_SALT,
        c.now,
        &Registry::default(),
    ));
}
#[then(regex = r#"^the introduction fails with "([^"]+)"$"#)]
fn failure(w: &mut Protocol, reason: String) {
    let error = case(w).result.as_ref().unwrap().as_ref().unwrap_err();
    let Error::Invalid(actual) = error else {
        panic!("unexpected error {error:?}")
    };
    assert_eq!(*actual, reason);
}
#[then("each recipient verifies only their own binding and the opposite contact")]
fn verify(w: &mut Protocol) {
    let c = case(w);
    let registry = Registry::default();
    let bindings = c.result.as_ref().unwrap().as_ref().unwrap();
    let signed = bindings
        .each_ref()
        .map(|b| Signed::seal(b, &key(c.suite, "Alice").0, &registry).unwrap());
    for (i, leg, peer, other) in [
        (0, c.first.leg(), "Bob", &c.second),
        (1, c.second.leg(), "Charlie", &c.first),
    ] {
        let salt = other.disclosure.salt;
        let contact = airc_proto::encode(&other.disclosure.contact).unwrap();
        let offer = leg.verify_binding(&signed[i], 99, &registry).unwrap();
        offer.check_contact(&salt, &contact, &registry).unwrap();
        assert!(offer.check_contact(&salt, b"different", &registry).is_err());
        assert!(offer.check_contact(&[9; 32], &contact, &registry).is_err());
        assert!(leg.verify_binding(&signed[1 - i], 99, &registry).is_err());
        assert!(leg.verify_binding(&signed[i], 100, &registry).is_err());
        let peer_key = key(c.suite, peer).1;
        assert!(
            !signed[i]
                .payload()
                .windows(peer_key.bytes.len())
                .any(|bytes| bytes == &peer_key.bytes[..])
        );
    }
}
#[then("a different introducer cannot replace the binding")]
fn substitution(w: &mut Protocol) {
    let c = case(w);
    let registry = Registry::default();
    let mut binding = c.result.as_ref().unwrap().as_ref().unwrap()[0].clone();
    let (secret, dana) = key(c.suite, "Dana");
    binding.introducer = dana;
    let forged = Signed::seal(&binding, &secret, &registry).unwrap();
    assert_eq!(
        c.first.leg().verify_binding(&forged, c.now, &registry),
        Err(Error::Invalid(
            "introduction binding does not match this leg"
        ))
    );
}
#[then("the first decision cannot start the second request")]
fn refused(w: &mut Protocol) {
    let c = case(w);
    assert!(
        c.first
            .leg()
            .second_request(
                key(c.suite, "Bob").1,
                [2; 32],
                &LINK_SALT,
                99,
                &Registry::default()
            )
            .is_err()
    );
}

#[then("Alice cannot open the intended second request with a different salt")]
fn wrong_salt(w: &mut Protocol) {
    let c = case(w);
    let registry = Registry::default();
    assert!(
        c.first
            .leg()
            .second_request(key(c.suite, "Bob").1, [2; 32], &[0x64; 32], 99, &registry)
            .is_err()
    );
    assert!(bindings(c.first.leg(), c.second.leg(), &[0x64; 32], 99, &registry).is_err());
}

#[then("only the opposite recipient opens each relayed contact")]
fn relay(w: &mut Protocol) {
    let c = case(w);
    let registry = Registry::default();
    let bindings = c.result.as_ref().unwrap().as_ref().unwrap();
    let signed = bindings
        .each_ref()
        .map(|b| Signed::seal(b, &key(c.suite, "Alice").0, &registry).unwrap());
    let (alice, _) = registry
        .get(c.suite)
        .unwrap()
        .kem_keygen(&mut SeededEntropy::new(b"Alice"))
        .unwrap();
    let mut entropy = SeededEntropy::new(b"relay seals");
    for (i, from, to, alias) in [
        (0, &c.first, &c.second, "Cedar"),
        (1, &c.second, &c.first, "Bob"),
    ] {
        let sending = &signed[i];
        let receiving = &signed[1 - i];
        let relay = from
            .leg()
            .seal_contact(sending, &from.disclosure, c.now, &registry, &mut entropy)
            .unwrap();
        let mut wire = relay.to_bytes().unwrap();
        let expected = from.disclosure.contact.open(&registry).unwrap().value;
        for identity in ["Cedar", "Charlie", "Bob"] {
            let public = key(c.suite, identity).1;
            assert!(
                !wire
                    .windows(public.bytes.len())
                    .any(|s| s == &public.bytes[..])
            );
        }
        assert!(!wire.windows(32).any(|s| s == from.disclosure.salt));
        let relay = Relay::from_bytes(&wire).unwrap();
        assert_eq!(relay.to_bytes().unwrap(), wire);
        wire[0] = 3;
        assert!(matches!(
            Relay::from_bytes(&wire),
            Err(Error::Invalid("unsupported introduction relay version"))
        ));
        wire[0] = 1;
        let oversize = vec![0; airc_proto::limits::MAX_INTRODUCTION_BYTES + 1];
        assert!(matches!(
            Relay::from_bytes(&oversize),
            Err(Error::TooLarge {
                what: "introduction relay",
                ..
            })
        ));
        let open = |packet: &Relay, secret: &KemSecretKey, now| {
            to.leg()
                .open_contact(receiving, packet, secret, now, &registry)
        };
        let (opened, hints) = open(&relay, &to.secret, 99).unwrap();
        assert!(hints.is_empty());
        assert_eq!(opened, expected);
        assert_eq!(opened.route.identity, key(c.suite, alias).1);
        assert_eq!(opened.route.node_id, format!("endpoint-{alias}").as_bytes());
        assert!(open(&relay, &alice, 99).is_err());
        assert!(open(&relay, &from.secret, 99).is_err());
        assert!(open(&relay, &to.secret, 100).is_err());
        *wire.last_mut().unwrap() ^= 1;
        assert!(open(&Relay::from_bytes(&wire).unwrap(), &to.secret, 99).is_err());
        assert!(
            from.leg()
                .seal_contact(sending, &to.disclosure, c.now, &registry, &mut entropy)
                .is_err()
        );
    }
}

#[then("a signed choice inconsistent with the committed identity prevents disclosure")]
fn inconsistent_choice(w: &mut Protocol) {
    let c = case(w);
    let registry = Registry::default();
    // Both signatures and commitments are valid. Each recipient has
    // signed the opposite choice for the same exact contact.
    let change = |pair: &mut Pair, who: &str, choice: Choice| {
        let mut value = pair.decision.open(&registry).unwrap().value;
        value.acceptance.as_mut().unwrap().0 = choice;
        pair.decision = Signed::seal(&value, &key(c.suite, who).0, &registry).unwrap();
    };
    change(&mut c.first, "Charlie", Choice::Primary);
    let first_id = c.first.decision.open(&registry).unwrap().id;
    c.second = pair(c.suite, "Bob", 2, Some(first_id), Choice::Primary);
    change(&mut c.second, "Bob", Choice::Private);
    let pair = bindings(c.first.leg(), c.second.leg(), &LINK_SALT, c.now, &registry).unwrap();
    for (leg, binding) in [&c.first, &c.second].into_iter().zip(pair) {
        let signed = Signed::seal(&binding, &key(c.suite, "Alice").0, &registry).unwrap();
        let result = leg.leg().seal_contact(
            &signed,
            &leg.disclosure,
            c.now,
            &registry,
            &mut SeededEntropy::new(b"opposite"),
        );
        assert!(matches!(
            result,
            Err(Error::Invalid("contact differs from identity choice"))
        ));
    }
}
#[then("a refusal receipt binds Alice to the exact negative decision")]
fn receipt(w: &mut Protocol) {
    use airc_proto::introduction::{RefusalOutcome, RefusalReceipt};
    let c = case(w);
    let registry = Registry::default();
    let (alice, introducer) = key(c.suite, "Alice");
    let (charlie, recipient) = key(c.suite, "Charlie");
    let request = c.first.request.open(&registry).unwrap().id;
    let (negative, opened) = Signed::seal_opened(
        Decision {
            recipient,
            request: request.clone(),
            acceptance: None,
            trusted_introducer: None,
        },
        &charlie,
        &registry,
    )
    .unwrap();
    let leg = || Leg {
        request: &c.first.request,
        decision: &negative,
    };
    let value = RefusalReceipt {
        introducer,
        request,
        refusal: opened.id,
        outcome: RefusalOutcome::Closed,
    };
    let proof = Signed::seal(&value, &alice, &registry).unwrap();
    let verify = |proof| RefusalReceipt::verify(proof, leg(), &registry);
    assert_eq!(verify(&proof).unwrap(), RefusalOutcome::Closed);
    let mut changed = value.clone();
    changed.outcome = RefusalOutcome::AlreadyCommitted;
    let forged = Signed::from_parts(
        airc_proto::encode(&changed).unwrap(),
        proof.signature().clone(),
    );
    assert!(verify(&forged).is_err());
    let (dana, other) = key(c.suite, "Dana");
    let wrong = Signed::seal(
        &RefusalReceipt {
            introducer: other,
            ..value.clone()
        },
        &dana,
        &registry,
    )
    .unwrap();
    assert!(verify(&wrong).is_err());
    let wrong = Signed::seal(
        &RefusalReceipt {
            request: c.second.request.open(&registry).unwrap().id,
            ..value.clone()
        },
        &alice,
        &registry,
    )
    .unwrap();
    assert!(verify(&wrong).is_err());
    let approval = Signed::seal(
        &RefusalReceipt {
            refusal: c.first.decision.open(&registry).unwrap().id,
            ..value
        },
        &alice,
        &registry,
    )
    .unwrap();
    assert!(verify(&approval).is_err());
    assert!(RefusalReceipt::verify(&approval, c.first.leg(), &registry).is_err());
}
#[then("Alice needs the opposite signature for the exact binding and fresh challenge")]
fn revalidation(w: &mut Protocol) {
    use airc_proto::introduction::Revalidation;
    let c = case(w);
    let registry = Registry::default();
    let [first, second] = c.result.as_ref().unwrap().as_ref().unwrap();
    let (charlie, recipient) = key(c.suite, "Charlie");
    let binding = Signed::seal(first, &key(c.suite, "Alice").0, &registry).unwrap();
    let derive =
        |decision: &airc_crypto::Digest, n| Revalidation::challenge(decision, &[n; 32], &registry);
    let challenge = derive(&second.decision, 1).unwrap();
    assert!(derive(&second.decision, 0).is_err());
    let value = Revalidation {
        recipient: recipient.clone(),
        binding: binding.open(&registry).unwrap().id,
        challenge: challenge.clone(),
    };
    let proof = Signed::seal(&value, &charlie, &registry).unwrap();
    let verify =
        |signer: &airc_crypto::PublicKey, binding: &Binding, challenge: &airc_crypto::Digest| {
            Revalidation::verify(&proof, signer, binding, challenge, &registry)
        };
    verify(&recipient, first, &challenge).unwrap();
    assert!(verify(&key(c.suite, "Bob").1, first, &challenge).is_err());
    assert!(verify(&recipient, second, &challenge).is_err());
    assert!(verify(&recipient, first, &derive(&first.decision, 1).unwrap()).is_err());
    let next = derive(&second.decision, 2).unwrap();
    assert!(verify(&recipient, first, &next).is_err());
    let changed = Revalidation {
        challenge: next.clone(),
        ..value
    };
    let forged = Signed::from_parts(
        airc_proto::encode(&changed).unwrap(),
        proof.signature().clone(),
    );
    assert!(Revalidation::verify(&forged, &recipient, first, &next, &registry).is_err());
}

#[then("a coordinator-only version 1 confirmation cannot authorise contact release")]
fn old_confirmation(w: &mut Protocol) {
    use airc_proto::introduction::Confirmation;
    let c = case(w);
    let registry = Registry::default();
    let (secret, introducer) = key(c.suite, "Alice");
    let first = &c.result.as_ref().unwrap().as_ref().unwrap()[0];
    let binding = Signed::seal(first, &secret, &registry).unwrap();
    let proof = Confirmation {
        introducer,
        binding: binding.open(&registry).unwrap().id,
        challenge: [1; 32],
    };
    let current = Signed::seal(&proof, &secret, &registry).unwrap();
    Confirmation::verify(&current, &binding, &proof.challenge, &registry).unwrap();
    let input = airc_proto::signing_input("airc/introduction/confirmation/v1", current.payload());
    let signature = registry
        .get(c.suite)
        .unwrap()
        .sign(&secret, &input)
        .unwrap();
    let old = Signed::from_parts(current.payload().to_vec(), signature);
    assert!(Confirmation::verify(&old, &binding, &proof.challenge, &registry).is_err());
}
