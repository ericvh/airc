//! Protocol evidence is passed explicitly between independent journals.
//! Only the eventual DM uses the node's normal synchronisation protocol.
#[path = "recipient/hints.rs"]
mod hints;
#[path = "recipient/receipt.rs"]
mod receipt;

use super::*;
use airc_crypto::{
    PublicKey, SecretKey, SeededEntropy, SuiteId,
    suites::{Hybrid, PostQuantum},
};
use airc_node::introduction::{
    Action, Challenge, ContactChoice, Introduction, IntroductionRecord, Progress, RecipientRequest,
    Response, ResponseStatus as Status,
};
use airc_proto::introduction::{
    Binding, Confirmation, Contact, Decision, Permission, Relay, Request,
};
use airc_proto::{Body, ChannelScope, Delegation, ParticipantKind, Signed, TransportKind};

fn signing(name: &str, suite: SuiteId) -> (SecretKey, PublicKey) {
    Registry::default()
        .get(suite)
        .unwrap()
        .sig_keygen(&mut SeededEntropy::new(name.as_bytes()))
        .unwrap()
}

fn participant(name: &str, endpoint: &str, boot: u32, suite: SuiteId) -> (Node, PublicKey) {
    let registry = Registry::default();
    let (secret, _) = signing(name, suite);
    let (kem, _) = registry
        .get(suite)
        .unwrap()
        .kem_keygen(&mut SeededEntropy::new(format!("kem {name}").as_bytes()))
        .unwrap();
    let mut node = Node::new(
        registry,
        airc_net::PeerId(endpoint.as_bytes().to_vec()),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(
            format!("entropy {name} {boot}").as_bytes(),
        )),
    );
    let key = node.add_identity(secret, kem, &[], 1).unwrap();
    (node, key)
}

struct Side {
    name: &'static str,
    node: Node,
    key: PublicKey,
    journal: Option<Journal>,
    temp: tempfile::TempDir,
    boot: u32,
    request: Option<RecipientRequest>,
    decision: Option<Signed<Decision>>,
    peer: Option<Contact>,
}

impl Side {
    fn new(name: &'static str, suite: SuiteId) -> Self {
        let (node, key) = participant(name, name, 0, suite);
        let temp = tempfile::tempdir().unwrap();
        let (journal, _) = Journal::open(&Paths::at(temp.path())).unwrap();
        Self {
            name,
            node,
            key,
            journal: Some(journal),
            temp,
            boot: 0,
            request: None,
            decision: None,
            peer: None,
        }
    }

    fn receive(&mut self, signed: Signed<Request>) {
        self.request =
            Some(RecipientRequest::new(signed, &self.key, self.node.registry()).unwrap());
        assert!(matches!(
            self.act(Response::Receive, 2),
            Ok(Status::Waiting)
        ));
    }

    fn act(&mut self, action: Response<'_>, now: u64) -> airc_node::Result<Status> {
        self.journal
            .as_mut()
            .unwrap()
            .respond_to_introduction(&mut self.node, self.request.as_ref().unwrap(), action, now)
            .unwrap()
    }

    fn restart(&mut self) {
        let mut journal = self.journal.take().unwrap();
        journal.checkpoint(&mut self.node).unwrap();
        journal.compact().unwrap();
        drop(journal);
        let had_request = self.request.take().is_some();
        self.decision = None;
        self.peer = None;
        let (journal, held) = Journal::open(&Paths::at(self.temp.path())).unwrap();
        self.boot += 1;
        let (mut node, key) = participant(self.name, self.name, self.boot, self.key.suite);
        assert_eq!(key, self.key);
        node.restore_journal(held.checkpoint.as_ref(), held.records)
            .unwrap();
        if had_request {
            let reader = node.introduction_reader(&self.key).unwrap();
            let mut after = None;
            let mut found = Vec::new();
            loop {
                let page = journal
                    .introduction_page(&reader, after.as_ref())
                    .unwrap()
                    .unwrap();
                found.extend(page.records);
                after = page.next;
                if after.is_none() {
                    break;
                }
            }
            let [IntroductionRecord::Recipient(request)] = found.as_slice() else {
                panic!("expected exactly one local request");
            };
            let key = request.journal_key();
            let row = journal.private(&key).unwrap().unwrap();
            let mut wrong = key;
            wrong[0] ^= 1;
            assert!(
                node.recover_introduction_request(&self.key, &wrong, &row)
                    .is_err()
            );
            self.request = Some(
                node.recover_introduction_request(&self.key, &key, &row)
                    .unwrap(),
            );
        }
        self.node = node;
        self.journal = Some(journal);
    }

    fn accept(
        &mut self,
        contact: ContactChoice<'_>,
        permission: Option<&Signed<Permission>>,
    ) -> airc_node::Result<Status> {
        self.act(
            Response::Accept {
                trusted_introducer: &signing("Alice", self.key.suite).1,
                contact,
                permission,
                route_hints: &[],
            },
            4,
        )
    }

    fn approve(&mut self, contact: ContactChoice<'_>) {
        let Status::Decision(value) = self.accept(contact, None).unwrap() else {
            panic!("expected acceptance")
        };
        assert!(
            value
                .open(self.node.registry())
                .unwrap()
                .value
                .acceptance
                .is_some()
        );
        if let Some(old) = &self.decision {
            assert_eq!(old, &value);
        }
        self.decision = Some(value);
    }

    fn release(&mut self, evidence: &Evidence, challenge: Challenge) -> airc_node::Result<Status> {
        self.act(
            Response::Release {
                challenge,
                binding: &evidence.binding,
                proof: &evidence.proof,
            },
            20,
        )
    }
}

struct Evidence {
    binding: Signed<Binding>,
    proof: Signed<Confirmation>,
    challenge: Option<Challenge>,
}

fn confirm(
    alice: &mut Side,
    handle: &Introduction,
    recipient: &mut Side,
    opposite: &mut Side,
) -> Evidence {
    try_confirm(alice, handle, recipient, opposite).expect("current consent")
}

fn try_confirm(
    alice: &mut Side,
    handle: &Introduction,
    recipient: &mut Side,
    opposite: &mut Side,
) -> Option<Evidence> {
    let challenge = recipient.node.introduction_challenge().unwrap();
    let decision = match recipient.act(Response::Receive, 17).unwrap() {
        Status::Accepted { decision, .. } => decision,
        // Model a late reply from an unaware coordinator. The recipient
        // has erased this decision, but Alice still has the committed pair.
        Status::Expired | Status::RefusalPending => {
            assert_eq!(recipient.name, "Charlie");
            let Progress::Committed(pair) = alice
                .journal
                .as_mut()
                .unwrap()
                .coordinate_introduction(&mut alice.node, handle, Action::Resume, 17)
                .unwrap()
                .unwrap()
            else {
                panic!("no commitment")
            };
            pair[0].open(alice.node.registry()).unwrap().value.decision
        }
        _ => panic!("unexpected recipient state"),
    };
    let mut check = |revalidation| {
        alice
            .journal
            .as_mut()
            .unwrap()
            .coordinate_introduction(
                &mut alice.node,
                handle,
                Action::Confirm {
                    decision: &decision,
                    challenge: challenge.nonce(),
                    revalidation,
                },
                18,
            )
            .unwrap()
            .unwrap()
    };
    let Progress::Revalidate {
        binding,
        challenge: opaque,
    } = check(None)
    else {
        panic!("Alice must consult the opposite participant first")
    };
    let reply = match opposite
        .act(
            Response::Revalidate {
                binding: &binding,
                challenge: &opaque,
            },
            18,
        )
        .unwrap()
    {
        Status::Revalidated(reply) => reply,
        Status::Closed | Status::Blocked | Status::Expired => return None,
        _ => panic!("unexpected revalidation outcome"),
    };
    let Progress::Confirmed { binding, proof } = check(Some(&reply)) else {
        panic!("no current confirmation")
    };
    Some(Evidence {
        binding,
        proof,
        challenge: Some(challenge),
    })
}

fn retry(
    alice: &mut Side,
    handle: &Introduction,
    recipient: &mut Side,
    opposite: &mut Side,
) -> (Relay, Evidence) {
    let mut evidence = confirm(alice, handle, recipient, opposite);
    let challenge = evidence.challenge.take().unwrap();
    let Status::Outbound(relay) = recipient.release(&evidence, challenge).unwrap() else {
        panic!("no relay")
    };
    (relay, evidence)
}

pub(super) struct Exchange {
    handle: Introduction,
    alice: Side,
    bob: Side,
    charlie: Side,
    cedar: Side,
    hints: hints::Held,
}

#[given("Charlie saves a private request from Alice")]
fn saved(w: &mut Disk) {
    start(w, Classic::ID, false);
}

#[given(regex = r"^Charlie saves a (Classic|Post-Quantum|Hybrid) request from Alice$")]
fn suite_request(w: &mut Disk, suite: String) {
    start(
        w,
        match suite.as_str() {
            "Classic" => Classic::ID,
            "Post-Quantum" => PostQuantum::ID,
            "Hybrid" => Hybrid::ID,
            _ => unreachable!(),
        },
        false,
    );
}

fn start(w: &mut Disk, suite: SuiteId, route_hints: bool) {
    let mut alice = Side::new("Alice", suite);
    let mut charlie = Side::new("Charlie", suite);
    let bob = Side::new("Bob", suite);
    let handle = Introduction {
        introducer: alice.key.clone(),
        exchange: retry_key(99),
    };
    let Progress::First(request) = alice
        .journal
        .as_mut()
        .unwrap()
        .coordinate_introduction(
            &mut alice.node,
            &handle,
            Action::Start {
                first: &charlie.key,
                second: &bob.key,
                expires_ms: 100,
                route_hints,
            },
            1,
        )
        .unwrap()
        .unwrap()
    else {
        panic!("no request")
    };
    assert!(RecipientRequest::new(request.clone(), &bob.key, bob.node.registry()).is_err());
    charlie.receive(request);
    w.exchange = Some(Box::new(Exchange {
        handle,
        alice,
        bob,
        charlie,
        cedar: Side::new("Cedar", suite),
        hints: hints::Held::default(),
    }));
}

#[when("Charlie silently dismisses the request")]
fn silent(w: &mut Disk) {
    assert!(matches!(
        w.exchange
            .as_mut()
            .unwrap()
            .charlie
            .act(Response::Dismiss, 3),
        Ok(Status::Closed)
    ));
}

#[when("Charlie declines the saved request")]
fn refuse(w: &mut Disk) {
    let c = &mut w.exchange.as_mut().unwrap().charlie;
    let Status::Decision(value) = c.act(Response::Decline, 3).unwrap() else {
        panic!("no refusal")
    };
    let answer = value.open(c.node.registry()).unwrap().value;
    assert!(answer.acceptance.is_none() && answer.trusted_introducer.is_none());
    c.decision = Some(value);
}

#[then("reopening or accepting the request cannot change the closed response")]
fn closed(w: &mut Disk) {
    let c = &mut w.exchange.as_mut().unwrap().charlie;
    let original = c.decision.take();
    if original.is_some() {
        assert!(c.act(Response::Dismiss, 3).is_err());
    }
    c.restart();
    if let Some(refusal) = original {
        assert!(matches!(
            c.act(Response::Receive, 4),
            Ok(Status::RefusalPending)
        ));
        assert!(
            matches!(c.act(Response::ResumeDecision,4),Ok(Status::Decision(value)) if value == refusal)
        );
    } else {
        assert!(matches!(c.act(Response::Dismiss, 4), Ok(Status::Closed)));
        assert!(matches!(c.act(Response::Receive, 4), Ok(Status::Closed)));
        assert!(matches!(
            c.act(Response::ResumeDecision, 4),
            Ok(Status::Closed)
        ));
    }
    assert!(matches!(
        c.accept(ContactChoice::Primary, None),
        Ok(Status::Closed)
    ));
}

#[then("Charlie cannot approve with a different trusted key")]
fn wrong_key(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    assert!(
        matches!(e.charlie.act(Response::Accept {trusted_introducer:&e.bob.key, contact:ContactChoice::Primary,permission:None,route_hints:&[]},3), Err(error) if error == airc_proto::Error::Invalid("introducer not trusted for this request").into())
    );
}

#[then("Charlie cannot offer a private identity on the primary endpoint")]
fn same_endpoint(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    let (node, id) = participant("Cedar", "Charlie", 0, e.charlie.key.suite);
    assert!(
        e.charlie
            .act(
                Response::PreparePrivate {
                    directory: retry_key(8),
                    node: &node,
                    identity: &id
                },
                3
            )
            .is_err()
    );
    assert!(
        e.charlie
            .accept(ContactChoice::Private(&node, &id), None)
            .is_err()
    );
    assert!(matches!(
        e.charlie.act(Response::Receive, 5),
        Ok(Status::Waiting)
    ));
}

#[when("Charlie's journal refuses to save the approval")]
fn fails(w: &mut Disk) {
    let c = &mut w.exchange.as_mut().unwrap().charlie;
    let conn = rusqlite::Connection::open(Paths::at(c.temp.path()).journal()).unwrap();
    conn.execute_batch("CREATE TRIGGER refuse BEFORE UPDATE ON private_state BEGIN SELECT RAISE(ABORT, 'refuse approval'); END;").unwrap();
    let result = c.journal.as_mut().unwrap().respond_to_introduction(
        &mut c.node,
        c.request.as_ref().unwrap(),
        Response::Accept {
            trusted_introducer: &signing("Alice", c.key.suite).1,
            contact: ContactChoice::Primary,
            permission: None,
            route_hints: &[],
        },
        3,
    );
    assert!(
        matches!(result,Err(Error::Store(error)) if error.to_string().contains("refuse approval"))
    );
    conn.execute_batch("DROP TRIGGER refuse").unwrap();
}

#[then("Charlie still has a pending request after restart")]
fn pending(w: &mut Disk) {
    let c = &mut w.exchange.as_mut().unwrap().charlie;
    c.restart();
    assert!(matches!(c.act(Response::Receive, 5), Ok(Status::Waiting)));
}
#[given("Charlie is a delegated agent")]
fn agent(w: &mut Disk) {
    let c = &mut w.exchange.as_mut().unwrap().charlie;
    let (secret, issuer) = signing("owner", c.key.suite);
    let delegation = Signed::seal(
        &Delegation {
            issuer,
            subject: c.key.clone(),
            kind: ParticipantKind::Agent,
            may_delegate: false,
            channels: ChannelScope::Any,
            not_before_ms: 0,
            not_after_ms: Some(120),
            sub: false,
        },
        &secret,
        c.node.registry(),
    )
    .unwrap();
    c.node.set_delegation(&c.key, &[delegation], 2).unwrap();
}

#[then("Charlie must have the owner's permission for this request and contact")]
fn permission(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    let c = &mut e.charlie;
    let (secret, owner) = signing("owner", c.key.suite);
    let mut statement = Permission {
        owner,
        agent: c.key.clone(),
        request: c.request.as_ref().unwrap().id().clone(),
        contact: c.key.clone(),
    };
    let valid = Signed::seal(&statement, &secret, c.node.registry()).unwrap();
    statement.contact = e.cedar.key.clone();
    let wrong_contact = Signed::seal(&statement, &secret, c.node.registry()).unwrap();
    statement.contact = c.key.clone();
    statement.request = c
        .node
        .registry()
        .get(Classic::ID)
        .unwrap()
        .hash(&[b"different request"]);
    let invalid = Signed::seal(&statement, &secret, c.node.registry()).unwrap();
    assert!(c.accept(ContactChoice::Primary, None).is_err());
    for permission in [&invalid, &wrong_contact] {
        assert!(matches!(
            c.accept(ContactChoice::Primary, Some(permission)),
            Err(error) if error == airc_proto::Error::Invalid("wrong introduction permission").into()
        ));
    }
    assert!(
        c.accept(
            ContactChoice::Private(&e.cedar.node, &e.cedar.key),
            Some(&valid)
        )
        .is_err()
    );
    let Status::Decision(approval) = c.accept(ContactChoice::Primary, Some(&valid)).unwrap() else {
        panic!("missing decision")
    };
    c.decision = Some(approval);
}

#[then("the agent can retry the same decision after restart without a second permission")]
fn retry_agent(w: &mut Disk) {
    let c = &mut w.exchange.as_mut().unwrap().charlie;
    let original = c.decision.take().unwrap();
    c.restart();
    // The restored participant must still be acting for the same owner.
    assert!(c.act(Response::ResumeDecision, 6).is_err());
    assert!(
        c.accept(ContactChoice::Primary, None).is_err(),
        "cached approval lost its owner check"
    );
    agent(w);
    let c = &mut w.exchange.as_mut().unwrap().charlie;
    assert!(
        matches!(c.act(Response::ResumeDecision,7),Ok(Status::Decision(value)) if value == original)
    );
}

#[given("Charlie approves using Cedar and Alice obtains both approvals")]
fn both(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    let c = &mut e.charlie;
    assert!(matches!(
        c.act(
            Response::PreparePrivate {
                directory: retry_key(8),
                node: &e.cedar.node,
                identity: &e.cedar.key
            },
            3
        ),
        Ok(Status::PrivateIdentity(_))
    ));
    c.approve(ContactChoice::Private(&e.cedar.node, &e.cedar.key));
    let original = c.decision.take().unwrap();
    c.restart();
    assert!(
        matches!(c.act(Response::Receive, 4), Ok(Status::Accepted {decision,identity,released:false}) if decision == original.open(c.node.registry()).unwrap().id && identity == e.cedar.key)
    );
    assert!(c.accept(ContactChoice::Primary, None).is_err());
    let (changed, same) = participant("Cedar", "other endpoint", 0, c.key.suite);
    assert!(
        c.accept(ContactChoice::Private(&changed, &same), None)
            .is_err()
    );
    let (mut changed, same) = participant("Cedar", "Cedar", 0, c.key.suite);
    let (different_kem, _) = changed
        .registry()
        .get(c.key.suite)
        .unwrap()
        .kem_keygen(&mut SeededEntropy::new(b"replacement"))
        .unwrap();
    changed
        .add_identity(signing("Cedar", c.key.suite).0, different_kem, &[], 1)
        .unwrap();
    assert!(
        c.accept(ContactChoice::Private(&changed, &same), None)
            .is_err()
    );
    c.approve(ContactChoice::Private(&e.cedar.node, &e.cedar.key));
    assert_eq!(c.decision.as_ref(), Some(&original));
    let j = e.alice.journal.as_mut().unwrap();
    let Progress::Second(request) = j
        .coordinate_introduction(
            &mut e.alice.node,
            &e.handle,
            Action::Answer(c.decision.as_ref().unwrap()),
            6,
        )
        .unwrap()
        .unwrap()
    else {
        panic!("no second request")
    };
    e.bob.receive(request);
    e.bob.approve(ContactChoice::Primary);
    assert!(matches!(
        j.coordinate_introduction(
            &mut e.alice.node,
            &e.handle,
            Action::Answer(e.bob.decision.as_ref().unwrap()),
            10
        ),
        Ok(Ok(Progress::Committed(_)))
    ));
}

#[when("Charlie withdraws locally before receiving the binding")]
fn withdraw(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    assert!(matches!(
        e.charlie.act(Response::Decline, 11),
        Ok(Status::Withdrawing(_))
    ));
}

#[then("the restarted recipient refuses the late binding and can retry the withdrawal")]
fn withdrawn(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    e.charlie.restart();
    let mut evidence = confirm(&mut e.alice, &e.handle, &mut e.charlie, &mut e.bob);
    let challenge = evidence.challenge.take().unwrap();
    assert!(matches!(
        e.charlie.release(&evidence, challenge),
        Ok(Status::Closed)
    ));
    if e.charlie.node.signing_hold().is_some() {
        assert!(matches!(
            e.charlie.act(Response::Decline, 20),
            Ok(Status::RefusalPending)
        ));
        e.charlie.node.release_signing(None);
    }
    let Status::Withdrawing(value) = e.charlie.act(Response::Decline, 21).unwrap() else {
        panic!("withdrawal was lost")
    };
    assert!(
        value
            .open(e.charlie.node.registry())
            .unwrap()
            .value
            .acceptance
            .is_none()
    );
}

#[then("an earlier confirmation does not answer a fresh challenge after restart")]
fn stale(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    let evidence = confirm(&mut e.alice, &e.handle, &mut e.charlie, &mut e.bob);
    e.charlie.restart();
    let fresh = e.charlie.node.introduction_challenge().unwrap();
    assert_ne!(evidence.challenge.as_ref().unwrap().nonce(), fresh.nonce());
    reject_stale(&mut e.charlie, &evidence, fresh);
}

fn reject_stale(recipient: &mut Side, evidence: &Evidence, fresh: Challenge) {
    assert!(matches!(
        recipient.release(evidence, fresh),
        Err(error) if error == airc_proto::Error::Invalid("stale or unrelated introduction confirmation").into()
    ));
}

#[then("the wrong binding cannot authorise a release")]
fn unrelated(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    let mut other = confirm(&mut e.alice, &e.handle, &mut e.bob, &mut e.charlie);
    let challenge = other.challenge.take().unwrap();
    assert!(e.charlie.release(&other, challenge).is_err());
    let mut own = confirm(&mut e.alice, &e.handle, &mut e.charlie, &mut e.bob);
    own.binding = other.binding;
    let challenge = own.challenge.take().unwrap();
    assert!(e.charlie.release(&own, challenge).is_err());
}

#[when("Charlie observes the exclusive deadline")]
fn expiry(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    assert!(matches!(
        e.charlie.act(Response::Receive, 100),
        Ok(Status::Expired)
    ));
}

#[then("a fresh confirmation cannot revive expired consent after restart")]
fn expired(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    e.charlie.restart();
    let mut evidence = confirm(&mut e.alice, &e.handle, &mut e.charlie, &mut e.bob);
    let challenge = evidence.challenge.take().unwrap();
    assert!(matches!(
        e.charlie.release(&evidence, challenge),
        Ok(Status::Expired)
    ));
}

#[when("both recipients restart and exchange their sealed contacts twice")]
fn relay(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    let mut original = None;
    for _ in 0..2 {
        e.charlie.restart();
        e.bob.restart();
        e.alice.restart();
        if let Some((_, evidence)) = &original {
            let fresh = e.charlie.node.introduction_challenge().unwrap();
            reject_stale(&mut e.charlie, evidence, fresh);
        }
        let (left, evidence) = retry(&mut e.alice, &e.handle, &mut e.charlie, &mut e.bob);
        let (right, _) = retry(&mut e.alice, &e.handle, &mut e.bob, &mut e.charlie);
        let bytes = (left.to_bytes().unwrap(), right.to_bytes().unwrap());
        if let Some((held, _)) = &original {
            assert!(held == &bytes, "relay changed after restart");
        }
        original = Some((bytes, evidence));
        for (side, packet) in [(&mut e.bob, &left), (&mut e.charlie, &right)] {
            let before = side.peer.take();
            side.restart();
            let Status::Received { identity, peer, .. } =
                side.act(Response::Deliver(packet), 22).unwrap()
            else {
                panic!("no contact")
            };
            if side.key == identity {
                assert_eq!(identity, signing("Bob", identity.suite).1);
                if let Some(old) = before {
                    assert_eq!(old, *peer);
                }
                side.peer = Some(*peer);
            } else {
                assert_eq!(identity, e.cedar.key);
                assert_eq!(side.key, signing("Charlie", identity.suite).1);
                if let Some(old) = &e.cedar.peer {
                    assert_eq!(old, &*peer);
                }
                e.cedar.peer = Some(*peer);
            }
        }
    }
}

#[when("the local handoffs are lost and both recipients restart without redelivery")]
fn lost_handoff(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    e.cedar.restart();
    e.charlie.restart();
    e.bob.restart();
    let Status::Received { identity, peer, .. } =
        e.charlie.act(Response::RecoverContact, 24).unwrap()
    else {
        panic!("lost contact for Cedar")
    };
    assert_eq!(identity, e.cedar.key);
    e.cedar.peer = Some(*peer);
    let Status::Received { identity, peer, .. } = e.bob.act(Response::RecoverContact, 24).unwrap()
    else {
        panic!("lost contact for Bob")
    };
    assert_eq!(identity, e.bob.key);
    e.bob.peer = Some(*peer);
}

#[then("Bob knows only Cedar's chosen contact and Cedar knows Bob's")]
fn contacts(w: &mut Disk) {
    let e = w.exchange.as_ref().unwrap();
    assert!(e.charlie.peer.is_none());
    for (side, opposite) in [(&e.bob, &e.cedar), (&e.cedar, &e.bob)] {
        let contact = side.peer.as_ref().unwrap();
        assert_eq!(contact.route.identity, opposite.key);
        assert_eq!(contact.route.node_id, opposite.node.peer_id().0);
        assert_eq!(
            contact.kem_key,
            opposite.node.kem_key(&opposite.key).unwrap()
        );
        assert!(!removal::contains(
            &airc_proto::encode(contact).unwrap(),
            &e.charlie.key.bytes
        ));
    }
    for side in [&e.charlie, &e.bob] {
        let path = Paths::at(side.temp.path());
        for file in [path.journal(), path.dir.join("journal.db-wal")] {
            let bytes = fs::read(file).unwrap();
            for who in [&e.alice, &e.charlie, &e.cedar, &e.bob] {
                assert!(!removal::contains(&bytes, &who.key.bytes));
            }
        }
    }
}

#[then("Bob and Cedar can read their new direct message but Alice and Charlie cannot")]
fn direct(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    let bob = &mut e.bob;
    let cedar = &mut e.cedar;
    let contact = bob.peer.as_ref().unwrap();
    let (channel, _) = bob
        .node
        .dm(
            &bob.key,
            &contact.route.identity,
            Some(&contact.kem_key),
            Content::text("only us"),
            retry_key(1),
            26,
        )
        .unwrap();
    let records = bob.node.take_stored();
    driver::record(bob.journal.as_mut().unwrap(), &mut bob.node, &records).unwrap();
    for side in [&mut e.alice, &mut e.charlie] {
        side.node.join(&channel);
    }
    for round in 0..2 {
        let start = 27 + round * 15;
        cedar.node.sync(bob.node.peer_id(), start).unwrap();
        bob.node.sync(cedar.node.peer_id(), start).unwrap();
        for now in start + 1..start + 12 {
            for packet in bob.node.take_outbox() {
                e.alice.node.handle(&packet, now);
                e.charlie.node.handle(&packet, now);
                cedar.node.handle(&packet, now);
            }
            for packet in cedar.node.take_outbox() {
                e.alice.node.handle(&packet, now);
                e.charlie.node.handle(&packet, now);
                bob.node.handle(&packet, now);
            }
        }
        if round == 0 {
            let other = cedar.peer.as_ref().unwrap();
            let (same, _) = cedar
                .node
                .dm(
                    &cedar.key,
                    &other.route.identity,
                    Some(&other.kem_key),
                    Content::text("received"),
                    retry_key(2),
                    40,
                )
                .unwrap();
            assert_eq!(same, channel);
            let records = cedar.node.take_stored();
            driver::record(cedar.journal.as_mut().unwrap(), &mut cedar.node, &records).unwrap();
        }
    }
    for side in [bob, cedar] {
        let items = side.node.read(&side.key, &channel, 0, 10).unwrap();
        let messages: Vec<_> = items
            .iter()
            .filter_map(|item| match &item.body {
                Body::Chat { content, .. } => Some(content.text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            messages,
            ["only us", "received"],
            "wrong DM for {}",
            side.name
        );
    }
    for side in [&mut e.alice, &mut e.charlie] {
        let items = side.node.read(&side.key, &channel, 0, 10).unwrap();
        assert!(
            !items
                .iter()
                .any(|item| matches!(item.body, Body::Chat { .. }))
        );
    }
}

#[when("Charlie withdraws while signing is held")]
fn held_withdrawal(w: &mut Disk) {
    let c = &mut w.exchange.as_mut().unwrap().charlie;
    c.node
        .hold_signing(airc_node::HoldReason::OlderJournal, [], 11);
    assert!(matches!(
        c.act(Response::Decline, 12),
        Ok(Status::RefusalPending)
    ));
}
fn block(side: &mut Side) {
    side.journal
        .as_mut()
        .unwrap()
        .block_introducer(&side.node, side.request.as_ref().unwrap())
        .unwrap()
        .unwrap();
}

#[when("Charlie blocks Alice and restarts")]
fn blocked(w: &mut Disk) {
    let c = &mut w.exchange.as_mut().unwrap().charlie;
    block(c);
    c.restart();
    block(c);
    assert!(matches!(c.act(Response::Receive, 4), Ok(Status::Blocked)));
}

fn another_request(side: &mut Side, introducer: &str) -> RecipientRequest {
    let (secret, key) = signing(introducer, side.key.suite);
    let mut request = side.request.as_ref().unwrap().request().clone();
    request.introducer = key;
    request.nonce = [9; 32];
    let signed = Signed::seal(&request, &secret, side.node.registry()).unwrap();
    RecipientRequest::new(signed, &side.key, side.node.registry()).unwrap()
}

#[then("a new request from Alice is blocked without recording it")]
fn suppressed(w: &mut Disk) {
    let c = &mut w.exchange.as_mut().unwrap().charlie;
    let request = another_request(c, "Alice");
    let key = request.journal_key();
    c.request = Some(request);
    assert!(matches!(c.act(Response::Receive, 5), Ok(Status::Blocked)));
    assert!(c.journal.as_ref().unwrap().private(&key).unwrap().is_none());
}

#[then("a new request from Dana can still be considered")]
fn other(w: &mut Disk) {
    let c = &mut w.exchange.as_mut().unwrap().charlie;
    c.request = Some(another_request(c, "Dana"));
    assert!(matches!(c.act(Response::Receive, 6), Ok(Status::Waiting)));
}

#[when("Charlie blocks Alice while the sealed contact is being saved")]
fn blocked_race(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    let c = &mut e.charlie;
    let mut evidence = confirm(&mut e.alice, &e.handle, c, &mut e.bob);
    race_block(
        c,
        Response::Release {
            challenge: evidence.challenge.take().unwrap(),
            binding: &evidence.binding,
            proof: &evidence.proof,
        },
    );
}

fn race_block(c: &mut Side, action: Response<'_>) {
    let request = c.request.as_ref().unwrap();
    let key = request.journal_key();
    let prior = c.journal.as_ref().unwrap().private(&key).unwrap().unwrap();
    let prepared = c
        .node
        .prepare_response(request, action, Some(&prior), 20)
        .unwrap();
    block(c);
    let (mut stale, _) = airc_store::Log::open(&Paths::at(c.temp.path()).journal()).unwrap();
    let result = prepared
        .commit(|next, unless| stale.commit_private(&key, Some(&prior), next, unless))
        .unwrap();
    assert!(
        matches!(result, Err(err) if err == airc_proto::Error::Invalid("stale introduction response").into())
    );
    assert!(stale.private(&key).unwrap() == Some(prior));
}

#[then("the blocked recipient cannot release a contact after restart")]
fn blocked_release(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    e.charlie.restart();
    assert!(matches!(
        e.charlie.act(Response::Receive, 21),
        Ok(Status::Blocked)
    ));
    assert!(matches!(
        e.charlie
            .accept(ContactChoice::Private(&e.cedar.node, &e.cedar.key), None),
        Ok(Status::Blocked)
    ));
    assert!(matches!(
        e.charlie.act(Response::Decline, 22),
        Ok(Status::Withdrawing(_))
    ));
}
