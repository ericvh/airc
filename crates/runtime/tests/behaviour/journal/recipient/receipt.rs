//! Signed outcomes travel only to the participant who refused.
use super::*;
use RefusalOutcome::{AlreadyCommitted, Closed};
use airc_node::introduction::Closure;
use airc_proto::introduction::{RefusalOutcome, RefusalReceipt};

fn coordinate(e: &mut Exchange, action: Action<'_>, now: u64) -> airc_node::Result<Progress> {
    e.alice
        .journal
        .as_mut()
        .unwrap()
        .coordinate_introduction(&mut e.alice.node, &e.handle, action, now)
        .unwrap()
}

fn receipt(e: &mut Exchange, decision: &Signed<Decision>, now: u64) -> Signed<RefusalReceipt> {
    let Progress::Receipt(proof) = coordinate(e, Action::Refuse(decision), now).unwrap() else {
        panic!("expected only a refusal receipt")
    };
    proof
}

fn pending(side: &mut Side, now: u64) -> Signed<Decision> {
    match side.act(Response::ResumeDecision, now).unwrap() {
        Status::Withdrawing(value) | Status::Decision(value) => {
            assert!(
                value
                    .open(side.node.registry())
                    .unwrap()
                    .value
                    .acceptance
                    .is_none()
            );
            value
        }
        _ => panic!("expected a signed refusal"),
    }
}

fn settle(side: &mut Side, proof: &Signed<RefusalReceipt>, expected: RefusalOutcome, now: u64) {
    assert!(
        matches!(side.act(Response::Acknowledge(proof), now).unwrap(), Status::Acknowledged(actual) if actual == expected)
    );
    side.restart();
    for response in [
        Response::Receive,
        Response::ResumeDecision,
        Response::Decline,
        Response::Acknowledge(proof),
    ] {
        assert!(
            matches!(side.act(response, now).unwrap(), Status::Acknowledged(actual) if actual == expected)
        );
    }
    assert!(matches!(
        side.accept(ContactChoice::Primary, None).unwrap(),
        Status::Closed
    ));
    let mut contradictory = proof.open(side.node.registry()).unwrap().value;
    contradictory.outcome = match expected {
        Closed => AlreadyCommitted,
        AlreadyCommitted => Closed,
    };
    let other = Signed::seal(
        &contradictory,
        &signing("Alice", side.key.suite).0,
        side.node.registry(),
    )
    .unwrap();
    assert!(side.act(Response::Acknowledge(&other), now).is_err());
    assert!(
        matches!(side.act(Response::Receive, now).unwrap(), Status::Acknowledged(actual) if actual == expected)
    );
}

// First and Declined use the unchanged journal 35 encoding.
fn upgrade(side: &mut Side, key: &[u8]) {
    let paths = Paths::at(side.temp.path());
    let old = side.journal.take().unwrap().private(key).unwrap().unwrap();
    rusqlite::Connection::open(paths.journal())
        .unwrap()
        .pragma_update(None, "user_version", 35)
        .unwrap();
    let (journal, _) = Journal::open(&paths).unwrap();
    let backup = paths.dir.join("journal.db.v35");
    assert_eq!(airc_store::inspect(&backup).unwrap(), Some(35));
    assert_eq!(
        airc_store::read_private(&backup, key).unwrap().unwrap(),
        old
    );
    assert_eq!(journal.private(key).unwrap().unwrap(), old);
    side.journal = Some(journal);
    side.restart();
}

#[when("Alice and Charlie upgrade their pending journals from version 35")]
fn upgrade_pending(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    upgrade(&mut e.alice, &e.handle.journal_key());
    let key = e.charlie.request.as_ref().unwrap().journal_key();
    upgrade(&mut e.charlie, &key);
}

// Classic fixture from the version 35 answer path (ccdcb4aad). After
// second(), Charlie withdrew and Bob declined at 11 ms. Alice recorded
// Charlie's answer at 12 ms. Freeze the sealed row and both signed inputs.
fn legacy() -> (Vec<u8>, Signed<Decision>, Signed<Decision>) {
    airc_proto::decode_strict(include_bytes!("closed-v35.bin")).unwrap()
}

#[when("Alice upgrades a version 35 journal closed by Charlie's withdrawal and restarts")]
fn upgrade_closed(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    let (row, _, _) = legacy();
    let key = e.handle.journal_key();
    e.alice
        .journal
        .as_mut()
        .unwrap()
        .append_with_private(&[], [airc_store::Change::Put(&key, &row)])
        .unwrap();
    upgrade(&mut e.alice, &key);
}

#[then("Alice can prove closure to Charlie but cannot confirm Bob's request")]
fn legacy_receipts(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    let (_, first, second) = legacy();
    assert_eq!(
        coordinate(e, Action::Resume, 13).unwrap(),
        Progress::Closed(Closure::Withdrawn)
    );
    let proof = receipt(e, &first, 14)
        .open(e.alice.node.registry())
        .unwrap()
        .value;
    assert_eq!(proof.outcome, Closed);
    assert_eq!(
        proof.refusal,
        first.open(e.alice.node.registry()).unwrap().id
    );
    let refusal = second.open(e.alice.node.registry()).unwrap().value;
    assert_eq!(&refusal.request, e.bob.request.as_ref().unwrap().id());
    assert_eq!(refusal.recipient, e.bob.key);
    assert!(refusal.acceptance.is_none());
    assert_eq!(
        coordinate(e, Action::Refuse(&second), 15),
        Err(
            airc_proto::Error::Invalid("expected a refusal of an issued introduction request")
                .into()
        )
    );
}

fn fail_write(side: &Side) -> rusqlite::Connection {
    let conn = rusqlite::Connection::open(Paths::at(side.temp.path()).journal()).unwrap();
    conn.execute_batch("CREATE TRIGGER refuse BEFORE UPDATE ON private_state BEGIN SELECT RAISE(ABORT, 'receipt failure'); END;").unwrap();
    conn
}

#[then("each failed journal write leaves the refusal safe to retry after restart")]
fn failed_writes(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    let no = pending(&mut e.charlie, 5);
    let conn = fail_write(&e.alice);
    let a = &mut e.alice;
    let result = a.journal.as_mut().unwrap().coordinate_introduction(
        &mut a.node,
        &e.handle,
        Action::Refuse(&no),
        6,
    );
    assert!(
        matches!(result,Err(Error::Store(error)) if error.to_string().contains("receipt failure"))
    );
    conn.execute_batch("DROP TRIGGER refuse").unwrap();
    e.alice.restart();
    assert!(matches!(
        coordinate(e, Action::Resume, 7),
        Ok(Progress::First(_))
    ));
    let proof = receipt(e, &no, 8);
    let c = &mut e.charlie;
    let conn = fail_write(c);
    let result = c.journal.as_mut().unwrap().respond_to_introduction(
        &mut c.node,
        c.request.as_ref().unwrap(),
        Response::Acknowledge(&proof),
        9,
    );
    assert!(
        matches!(result,Err(Error::Store(error)) if error.to_string().contains("receipt failure"))
    );
    conn.execute_batch("DROP TRIGGER refuse").unwrap();
    c.restart();
    assert_eq!(pending(c, 101), no);
    e.alice.restart();
    let retry = receipt(e, &no, 102);
    assert_eq!(
        retry.open(e.alice.node.registry()).unwrap().value,
        proof.open(e.alice.node.registry()).unwrap().value
    );
    settle(&mut e.charlie, &retry, Closed, 103);
}

#[given("Alice has sent Bob the second request and awaits his decision")]
fn second(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    e.charlie.approve(ContactChoice::Primary);
    let yes = e.charlie.decision.clone().unwrap();
    assert!(coordinate(e, Action::Refuse(&yes), 5).is_err());
    let Progress::Second(request) = coordinate(e, Action::Answer(&yes), 6).unwrap() else {
        panic!("expected Bob's request")
    };
    e.bob.receive(request);
}

#[then("a hold delays the receipt and each refusal needs its own proof")]
fn held(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    let no = pending(&mut e.charlie, 12);
    e.alice
        .node
        .hold_signing(airc_node::HoldReason::OlderJournal, [], 13);
    assert_eq!(
        coordinate(e, Action::Refuse(&no), 14).unwrap(),
        Progress::Closed(Closure::Withdrawn)
    );
    e.alice.restart();
    e.alice.node.release_signing(None);
    let first = receipt(e, &no, 15);
    assert!(e.bob.act(Response::Acknowledge(&first), 16).is_err());
    e.bob.approve(ContactChoice::Primary);
    let late = e.bob.decision.clone().unwrap();
    assert_eq!(
        coordinate(e, Action::Answer(&late), 17).unwrap(),
        Progress::Closed(Closure::Withdrawn)
    );
    assert!(matches!(
        e.bob.act(Response::Decline, 18),
        Ok(Status::Withdrawing(_))
    ));
    assert!(e.bob.act(Response::Acknowledge(&first), 19).is_err());
    let other = pending(&mut e.bob, 20);
    let proof = receipt(e, &other, 21);
    assert!(e.charlie.act(Response::Acknowledge(&proof), 22).is_err());
    settle(&mut e.bob, &proof, Closed, 23);
    e.charlie
        .node
        .hold_signing(airc_node::HoldReason::OlderJournal, [], 24);
    assert!(matches!(
        e.charlie.act(Response::Decline, 25).unwrap(),
        Status::RefusalPending
    ));
    block(&mut e.charlie);
    assert!(matches!(
        e.charlie.act(Response::Acknowledge(&first), 26).unwrap(),
        Status::Acknowledged(Closed)
    ));
}

#[then("a stale withdrawal cannot claim to have closed a committed exchange")]
fn stale_receipt(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    let no = pending(&mut e.charlie, 12);
    let key = e.handle.journal_key();
    let prior = e
        .alice
        .journal
        .as_ref()
        .unwrap()
        .private(&key)
        .unwrap()
        .unwrap();
    let (mut other, _) = participant("Alice", "Alice", 3, e.alice.key.suite);
    let delayed = other
        .prepare_introduction(&e.handle, Action::Refuse(&no), Some(&prior), 13)
        .unwrap();
    e.bob.approve(ContactChoice::Primary);
    let yes = e.bob.decision.clone().unwrap();
    assert!(matches!(
        coordinate(e, Action::Answer(&yes), 14),
        Ok(Progress::Committed(_))
    ));
    let (mut stale, _) = airc_store::Log::open(&Paths::at(e.alice.temp.path()).journal()).unwrap();
    assert_eq!(
        delayed
            .commit(|next| stale.compare_exchange_private(&key, Some(&prior), next.unwrap()))
            .unwrap(),
        Err(airc_proto::Error::Invalid("stale introduction state").into())
    );
    drop(stale);
    let mut evidence = confirm(&mut e.alice, &e.handle, &mut e.charlie, &mut e.bob);
    let proof = receipt(e, &no, 19);
    settle(&mut e.charlie, &proof, AlreadyCommitted, 19);
    let challenge = evidence.challenge.take().unwrap();
    assert!(matches!(
        e.charlie.release(&evidence, challenge).unwrap(),
        Status::Closed
    ));
    e.alice.restart();
    let proof = receipt(e, &no, 101);
    settle(&mut e.charlie, &proof, AlreadyCommitted, 102);
    assert_eq!(
        coordinate(e, Action::Resume, 30).unwrap(),
        Progress::Closed(Closure::DeliveryExpired)
    );
}
#[then("Alice records expiry while held and cannot resume delivery after clock reversal")]
fn expiry_while_held(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    let no = pending(&mut e.charlie, 12);
    e.alice
        .node
        .hold_signing(airc_node::HoldReason::OlderJournal, [], 13);
    assert_eq!(
        coordinate(e, Action::Refuse(&no), 14),
        Ok(Progress::Closed(Closure::DeliveryExpired))
    );
    let result = coordinate(e, Action::Refuse(&no), 100);
    e.alice.restart();
    e.alice.node.release_signing(None);
    assert!(
        matches!(
            coordinate(e, Action::Resume, 15),
            Ok(Progress::Closed(Closure::DeliveryExpired))
        ),
        "delivery reopened after clock reversal"
    );
    assert_eq!(result, Ok(Progress::Closed(Closure::DeliveryExpired)));
    let proof = receipt(e, &no, 16);
    settle(&mut e.charlie, &proof, AlreadyCommitted, 17);
}
#[then("restoring Alice before the withdrawal cannot make Bob release his contact")]
fn restored_alice(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    let path = Paths::at(e.alice.temp.path()).journal();
    let backup = e.alice.temp.path().join("prior.db");
    airc_store::copy(&path, &backup).unwrap();
    let no = pending(&mut e.charlie, 12);
    let proof = receipt(e, &no, 13);
    settle(&mut e.charlie, &proof, Closed, 14);
    e.bob.approve(ContactChoice::Primary);
    let yes = e.bob.decision.clone().unwrap();
    assert_eq!(
        coordinate(e, Action::Answer(&yes), 15).unwrap(),
        Progress::Closed(Closure::Withdrawn)
    );

    drop(e.alice.journal.take());
    airc_store::copy(&backup, &path).unwrap();
    e.alice.journal = Some(Journal::open(&Paths::at(e.alice.temp.path())).unwrap().0);
    e.alice.restart();
    assert!(matches!(
        coordinate(e, Action::Answer(&yes), 16),
        Ok(Progress::Committed(_))
    ));
    assert!(
        try_confirm(&mut e.alice, &e.handle, &mut e.bob, &mut e.charlie).is_none(),
        "restored coordinator authorised disclosure despite the recorded withdrawal"
    );
}

fn bob_decision(e: &mut Exchange) -> airc_crypto::Digest {
    let Status::Accepted { decision, .. } = e.bob.act(Response::Receive, 15).unwrap() else {
        panic!("Bob has not accepted")
    };
    decision
}

fn ask_charlie(
    e: &mut Exchange,
    decision: &airc_crypto::Digest,
) -> (Signed<Binding>, airc_crypto::Digest) {
    let Progress::Revalidate { binding, challenge } = coordinate(
        e,
        Action::Confirm {
            decision,
            challenge: [1; 32],
            revalidation: None,
        },
        16,
    )
    .unwrap() else {
        panic!("expected a challenge for Charlie")
    };
    (binding, challenge)
}

#[then("Alice refuses Charlie's earlier answer to Bob's new challenge")]
fn replay(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    let id = bob_decision(e);
    let (binding, challenge) = ask_charlie(e, &id);
    let Status::Revalidated(proof) = e
        .charlie
        .act(
            Response::Revalidate {
                binding: &binding,
                challenge: &challenge,
            },
            17,
        )
        .unwrap()
    else {
        panic!("no answer")
    };
    e.alice.restart();
    let retry = |nonce| Action::Confirm {
        decision: &id,
        challenge: [nonce; 32],
        revalidation: Some(&proof),
    };
    assert_eq!(
        coordinate(e, retry(2), 18),
        Err(airc_proto::Error::Invalid("stale or unrelated introduction revalidation").into())
    );
    assert!(matches!(
        coordinate(e, retry(1), 19),
        Ok(Progress::Confirmed { .. })
    ));
}

#[then("a signing hold or a concurrent block stops Charlie answering Alice")]
fn block_answer(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    let id = bob_decision(e);
    let (binding, challenge) = ask_charlie(e, &id);
    let response = || Response::Revalidate {
        binding: &binding,
        challenge: &challenge,
    };
    let c = &mut e.charlie;
    c.node
        .hold_signing(airc_node::HoldReason::OlderJournal, [], 17);
    assert!(matches!(
        c.act(response(), 18),
        Err(airc_node::Error::SigningHeld)
    ));
    c.node.release_signing(None);
    race_block(c, response());
    c.restart();
    assert!(matches!(c.act(response(), 21), Ok(Status::Blocked)));
}

#[then("Alice cannot confirm at the deadline or after restart with an earlier clock")]
fn held_confirmation(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    let id = bob_decision(e);
    let check = || Action::Confirm {
        decision: &id,
        challenge: [1; 32],
        revalidation: None,
    };
    e.alice
        .node
        .hold_signing(airc_node::HoldReason::OlderJournal, [], 17);
    assert_eq!(
        coordinate(e, check(), 18),
        Err(airc_node::Error::SigningHeld)
    );
    let at_deadline = coordinate(e, check(), 100);
    e.alice.restart();
    e.alice.node.release_signing(None);
    let expired = Ok(Progress::Closed(Closure::DeliveryExpired));
    assert_eq!(coordinate(e, check(), 19), expired);
    assert_eq!(at_deadline, expired);
}

#[then("Alice refuses delivery after Charlie restores the earlier approval")]
fn restored_charlie(w: &mut Disk) {
    let e = w.exchange.as_mut().unwrap();
    let path = Paths::at(e.charlie.temp.path()).journal();
    let backup = e.charlie.temp.path().join("accepted.db");
    airc_store::copy(&path, &backup).unwrap();
    let Status::Withdrawing(no) = e.charlie.act(Response::Decline, 11).unwrap() else {
        panic!("missing withdrawal")
    };
    let proof = receipt(e, &no, 12);
    settle(&mut e.charlie, &proof, AlreadyCommitted, 13);
    drop(e.charlie.journal.take());
    airc_store::copy(&backup, &path).unwrap();
    e.charlie.journal = Some(Journal::open(&Paths::at(e.charlie.temp.path())).unwrap().0);
    e.charlie.restart();
    let Status::Accepted { decision, .. } = e.charlie.act(Response::Receive, 14).unwrap() else {
        panic!("backup must still contain Charlie's approval")
    };
    e.alice.restart();
    for id in [decision, bob_decision(e)] {
        assert_eq!(
            coordinate(
                e,
                Action::Confirm {
                    decision: &id,
                    challenge: [1; 32],
                    revalidation: None
                },
                16
            ),
            Ok(Progress::Closed(Closure::DeliveryExpired))
        );
    }
}
