//! Coordinator tests reopen a real journal with an independently restored identity.
use super::*;
use airc_crypto::{PublicKey, SecretKey, SeededEntropy};
use airc_node::introduction::{Action, Closure, Introduction, IntroductionRecord, Progress};
use airc_proto::Signed;
use airc_proto::introduction::{Choice, Decision, Leg, Offer, Request};

pub(super) struct Trial {
    node: Node,
    handle: Introduction,
    first: Signed<Request>,
    second: Option<Signed<Request>>,
    result: airc_node::Result<Progress>,
}

fn identity(name: &str) -> (SecretKey, PublicKey) {
    Registry::default()
        .get(Classic::ID)
        .unwrap()
        .sig_keygen(&mut SeededEntropy::new(name.as_bytes()))
        .unwrap()
}

fn request<'a>(trial: &'a Trial, who: &str) -> &'a Signed<Request> {
    match who {
        "Charlie" => &trial.first,
        "Bob" => trial.second.as_ref().unwrap(),
        _ => unreachable!(),
    }
}

fn decision(trial: &Trial, who: &str, choice: &str) -> Signed<Decision> {
    let (secret, recipient) = identity(who);
    let registry = Registry::default();
    let request = request(trial, who).open(&registry).unwrap();
    assert_eq!(request.value.recipient, recipient);
    let acceptance = (choice != "declines").then(|| {
        let (kind, salt, alias) = if who == "Charlie" {
            (Choice::Private, [0x5a; 32], "Cedar")
        } else {
            (Choice::Primary, [0xab; 32], "Bob")
        };
        let seed = format!("exchange for {who}");
        let (_, exchange) = registry
            .get(Classic::ID)
            .unwrap()
            .kem_keygen(&mut SeededEntropy::new(seed.as_bytes()))
            .unwrap();
        let offer = Offer::new(exchange, &salt, &identity(alias).1.bytes, &registry).unwrap();
        (kind, offer)
    });
    Signed::seal(
        &Decision {
            recipient,
            request: request.id,
            acceptance,
            trusted_introducer: (choice == "accepts").then_some(request.value.introducer),
        },
        &secret,
        &registry,
    )
    .unwrap()
}

#[given("Alice starts an introduction for Charlie then Bob expiring at 100 ms")]
fn start(w: &mut Disk) {
    let (mut node, introducer) = seeded_node(b"Alice");
    let handle = Introduction {
        introducer,
        exchange: retry_key(11),
    };
    let (mut journal, _) = Journal::open(&w.paths).unwrap();
    let result = journal
        .coordinate_introduction(
            &mut node,
            &handle,
            Action::Start {
                first: &identity("Charlie").1,
                second: &identity("Bob").1,
                expires_ms: 100,
                route_hints: false,
            },
            1,
        )
        .unwrap();
    let Ok(Progress::First(first)) = &result else {
        panic!("no first request")
    };
    w.trial = Some(Box::new(Trial {
        node,
        handle,
        first: first.clone(),
        second: None,
        result,
    }));
    w.journal = Some(journal);
}

#[given(regex = r"^(Charlie|Bob) (accepts|declines|accepts without trust) at (\d+) ms$")]
#[when(regex = r"^(Charlie|Bob) (accepts|declines|accepts without trust) at (\d+) ms$")]
fn answer(w: &mut Disk, who: String, what: String, at: u64) {
    let t = w.trial.as_mut().unwrap();
    let signed = decision(t, &who, &what);
    let journal = w.journal.as_mut().unwrap();
    let key = t.handle.journal_key();
    let before = journal.private(&key).unwrap();
    match journal.coordinate_introduction(&mut t.node, &t.handle, Action::Answer(&signed), at) {
        Err(error) => {
            w.failure = Some(error);
            assert!(before == journal.private(&key).unwrap(), "the row changed");
        }
        Ok(result) => {
            if let Ok(Progress::Second(request)) = &result {
                if let Some(original) = &t.second {
                    assert_eq!(original, request);
                }
                t.second = Some(request.clone());
            }
            if result.is_err() || result == t.result {
                assert!(before == journal.private(&key).unwrap(), "the row changed");
            }
            t.result = result;
        }
    }
}

#[when(expr = "Alice checkpoints, compacts and restarts at {int} ms")]
fn restart(w: &mut Disk, at: u64) {
    let t = w.trial.as_mut().unwrap();
    let journal = w.journal.as_mut().unwrap();
    journal.checkpoint(&mut t.node).unwrap();
    journal.compact().unwrap();
    drop(w.journal.take());
    let (mut journal, held) = Journal::open(&w.paths).unwrap();
    let (mut node, actor) = seeded_node(b"Alice");
    node.restore_journal(held.checkpoint.as_ref(), held.records)
        .unwrap();
    let reader = node.introduction_reader(&actor).unwrap();
    let page = journal.introduction_page(&reader, None).unwrap().unwrap();
    let [IntroductionRecord::Coordinator(saved)] = page.records.as_slice() else {
        panic!("expected one coordinator row after restart");
    };
    let result = journal
        .resume_introduction(&mut node, saved, Action::Resume, at)
        .unwrap();
    let new = result.as_ref().expect("resume must succeed after restart");
    if let Ok(old) = &t.result {
        assert_eq!(old, new);
    }
    t.node = node;
    t.result = result;
    w.journal = Some(journal);
}

#[then(regex = r"^only (Charlie|Bob) has a pending request$")]
fn pending(w: &mut Disk, who: String) {
    let t = w.trial.as_ref().unwrap();
    let ((Ok(Progress::First(signed)), "Charlie") | (Ok(Progress::Second(signed)), "Bob")) =
        (&t.result, who.as_str())
    else {
        panic!("unexpected coordinator phase");
    };
    assert_eq!(request(t, &who), signed);
    assert_eq!(
        signed.open(&Registry::default()).unwrap().value.recipient,
        identity(&who).1
    );
}

#[then("both recipients verify the committed bindings")]
fn committed(w: &mut Disk) {
    let t = w.trial.as_ref().unwrap();
    let Ok(Progress::Committed(bindings)) = &t.result else {
        panic!("no commitment")
    };
    for (binding, who, peer) in [
        (&bindings[0], "Charlie", "Bob"),
        (&bindings[1], "Bob", "Charlie"),
    ] {
        let registry = Registry::default();
        let own = decision(t, who, "accepts");
        let other = decision(t, peer, "accepts").open(&registry).unwrap();
        let leg = Leg {
            request: request(t, who),
            decision: &own,
        };
        assert_eq!(
            leg.verify_binding(binding, 99, &registry).unwrap(),
            other.value.acceptance.unwrap().1
        );
    }
}

#[then(
    regex = r"^the exchange remains (declined|withdrawn|expired|committed with delivery closed)$"
)]
fn closed(w: &mut Disk, kind: String) {
    let why = match kind.as_str() {
        "declined" => Closure::Declined,
        "withdrawn" => Closure::Withdrawn,
        "expired" => Closure::Expired,
        "committed with delivery closed" => Closure::DeliveryExpired,
        _ => unreachable!(),
    };
    assert_eq!(w.trial.as_ref().unwrap().result, Ok(Progress::Closed(why)));
}

#[then("the coordinator requires explicit trust")]
fn refused(w: &mut Disk) {
    assert_eq!(
        w.trial.as_ref().unwrap().result,
        Err(airc_proto::Error::Invalid("introducer not trusted for this request").into())
    );
}

#[given("the journal refuses the next introduction update")]
fn refuse(w: &mut Disk) {
    rusqlite::Connection::open(w.paths.journal()).unwrap().execute_batch(
        "CREATE TRIGGER refuse_update BEFORE UPDATE ON private_state BEGIN SELECT RAISE(ABORT, 'forced failure'); END;"
    ).unwrap();
}

#[then("the failed write yields no bindings")]
fn failed(w: &mut Disk) {
    let Some(Error::Store(error)) = w.failure.take() else {
        panic!("expected storage failure")
    };
    assert!(error.to_string().contains("forced failure"));
    rusqlite::Connection::open(w.paths.journal())
        .unwrap()
        .execute_batch("DROP TRIGGER refuse_update")
        .unwrap();
}

#[then("the journal and WAL contain neither recipient key nor the first request nonce")]
fn opaque(w: &mut Disk) {
    let t = w.trial.as_ref().unwrap();
    let first = t.first.open(&Registry::default()).unwrap();
    let second = identity("Bob").1;
    assert!(
        w.journal
            .as_ref()
            .unwrap()
            .private(&t.handle.journal_key())
            .unwrap()
            .is_some()
    );
    for bytes in removal::live(w) {
        for needle in [
            first.value.recipient.bytes.as_ref(),
            second.bytes.as_ref(),
            &first.value.nonce[..],
        ] {
            assert!(!removal::contains(&bytes, needle));
        }
    }
}

#[when(expr = "Alice repeats the start with the original inputs at {int} ms")]
fn same_start(w: &mut Disk, at: u64) {
    let t = w.trial.as_mut().unwrap();
    let journal = w.journal.as_mut().unwrap();
    let key = t.handle.journal_key();
    let before = journal.private(&key).unwrap();
    let start = Action::Start {
        first: &identity("Charlie").1,
        second: &identity("Bob").1,
        expires_ms: 100,
        route_hints: false,
    };
    let result = journal
        .coordinate_introduction(&mut t.node, &t.handle, start, at)
        .unwrap();
    if result == t.result {
        assert_eq!(
            before,
            journal.private(&key).unwrap(),
            "retry replaced the stored state"
        );
    }
    t.result = result;
}

#[when("the journal places Alice on a signing hold")]
fn hold(w: &mut Disk) {
    let t = w.trial.as_mut().unwrap();
    t.node
        .hold_signing(airc_node::HoldReason::OlderJournal, [], 6);
}

#[when("Alice releases the signing hold")]
fn release(w: &mut Disk) {
    let node = &mut w.trial.as_mut().unwrap().node;
    assert!(node.signing_hold().is_some());
    node.release_signing(None);
    assert!(node.signing_hold().is_none());
}

#[then("the hold prevents issuing bindings")]
fn held(w: &mut Disk) {
    assert_eq!(
        w.trial.as_ref().unwrap().result,
        Err(airc_node::Error::SigningHeld)
    );
}

#[when(expr = "Alice resumes the introduction at {int} ms")]
fn resume(w: &mut Disk, at: u64) {
    let t = w.trial.as_mut().unwrap();
    t.result = w
        .journal
        .as_mut()
        .unwrap()
        .coordinate_introduction(&mut t.node, &t.handle, Action::Resume, at)
        .unwrap();
}

#[when("Charlie's withdrawal wins while Bob's approval is being saved")]
fn race(w: &mut Disk) {
    let t = w.trial.as_mut().unwrap();
    let journal = w.journal.as_mut().unwrap();
    let key = t.handle.journal_key();
    let prior = journal.private(&key).unwrap().unwrap();
    let (mut other, _) = seeded_node(b"Alice");
    let yes = decision(t, "Bob", "accepts");
    let delayed = other
        .prepare_introduction(&t.handle, Action::Answer(&yes), Some(&prior), 20)
        .unwrap();
    let no = decision(t, "Charlie", "declines");
    t.result = journal
        .coordinate_introduction(&mut t.node, &t.handle, Action::Answer(&no), 21)
        .unwrap();
    let (mut stale, _) = airc_store::Log::open(&w.paths.journal()).unwrap();
    let result = delayed
        .commit(|next| stale.compare_exchange_private(&key, Some(&prior), next.unwrap()))
        .unwrap();
    assert_eq!(
        result,
        Err(airc_proto::Error::Invalid("stale introduction state").into())
    );
}

#[then("a changed recipient or deadline cannot reuse the exchange key")]
fn changed(w: &mut Disk) {
    let t = w.trial.as_mut().unwrap();
    let journal = w.journal.as_mut().unwrap();
    let key = t.handle.journal_key();
    let before = journal.private(&key).unwrap();
    for (first, second, expires_ms) in [
        ("Charlie", "Dana", 100),
        ("Dana", "Bob", 100),
        ("Charlie", "Bob", 101),
    ] {
        let action = Action::Start {
            first: &identity(first).1,
            second: &identity(second).1,
            expires_ms,
            route_hints: false,
        };
        let result = journal
            .coordinate_introduction(&mut t.node, &t.handle, action, 20)
            .unwrap();
        assert_eq!(
            result,
            Err(airc_proto::Error::Invalid("introduction retry changes the request").into())
        );
        assert!(before == journal.private(&key).unwrap());
    }
}

#[then("another exchange cannot resume a copied row")]
fn copied(w: &mut Disk) {
    let t = w.trial.as_mut().unwrap();
    let journal = w.journal.as_mut().unwrap();
    let old = journal.private(&t.handle.journal_key()).unwrap().unwrap();
    let other = Introduction {
        introducer: t.handle.introducer.clone(),
        exchange: retry_key(12),
    };
    let key = other.journal_key();
    journal
        .append_with_private(&[], Some(airc_store::Change::Put(&key, &old)))
        .unwrap();
    assert!(
        journal
            .coordinate_introduction(&mut t.node, &other, Action::Resume, 10)
            .unwrap()
            .is_err()
    );
    assert!(journal.private(&key).unwrap().unwrap() == old);
}
#[given("the same journal holds Charlie's request behind a page of unrelated rows")]
fn mixed(w: &mut Disk) {
    use airc_node::introduction::{RecipientRequest, Response, ResponseStatus};
    let t = w.trial.as_ref().unwrap();
    let journal = w.journal.as_mut().unwrap();
    let (mut node, actor) = seeded_node(b"Charlie");
    let request = RecipientRequest::new(t.first.clone(), &actor, node.registry()).unwrap();
    assert!(matches!(
        journal
            .respond_to_introduction(&mut node, &request, Response::Receive, 2)
            .unwrap()
            .unwrap(),
        ResponseStatus::Waiting
    ));
    let original = journal.private(&t.handle.journal_key()).unwrap().unwrap();
    let keys: Vec<_> = (0..16u8)
        .map(|i| {
            let mut key = [0; 48];
            key[47] = i;
            key
        })
        .collect();
    // Even a valid sealed row copied into another slot must be ignored.
    journal
        .append_with_private(
            &[],
            keys.iter()
                .map(|key| airc_store::Change::Put(key, &original)),
        )
        .unwrap();
}

#[when("both participants lose their handles and reopen the journal")]
fn lose_handles(w: &mut Disk) {
    drop(w.trial.take());
    drop(w.journal.take());
    w.journal = Some(Journal::open(&w.paths).unwrap().0);
}

fn discover(journal: &Journal, node: &Node, actor: &PublicKey) -> Vec<IntroductionRecord> {
    let reader = node.introduction_reader(actor).unwrap();
    let first = journal.introduction_page(&reader, None).unwrap().unwrap();
    assert!(first.records.is_empty());
    let cursor = first
        .next
        .expect("an empty page can still have a successor");
    let last = journal
        .introduction_page(&reader, Some(&cursor))
        .unwrap()
        .unwrap();
    assert!(last.next.is_none());
    last.records
}

#[then("Charlie can find only the request and Alice only the exchange")]
fn own_rows(w: &mut Disk) {
    use airc_node::introduction::{Response, ResponseStatus};
    let journal = w.journal.as_mut().unwrap();
    let (mut alice, a) = seeded_node(b"Alice");
    let (mut charlie, c) = seeded_node(b"Charlie");
    let (bob, b) = seeded_node(b"Bob");
    assert!(discover(journal, &bob, &b).is_empty());
    let [IntroductionRecord::Recipient(request)] = &discover(journal, &charlie, &c)[..] else {
        panic!("wrong recipient records")
    };
    let [IntroductionRecord::Coordinator(saved)] = &discover(journal, &alice, &a)[..] else {
        panic!("wrong coordinator records")
    };
    let start = Action::Start {
        first: &c,
        second: &b,
        expires_ms: 100,
        route_hints: false,
    };
    assert!(
        journal
            .resume_introduction(&mut alice, saved, start, 3)
            .unwrap()
            .is_err()
    );
    let Progress::First(first) = journal
        .resume_introduction(&mut alice, saved, Action::Resume, 3)
        .unwrap()
        .unwrap()
    else {
        panic!("a scan must not advance the exchange")
    };
    assert_eq!(request.id(), &first.open(alice.registry()).unwrap().id);
    let ResponseStatus::Decision(no) = journal
        .respond_to_introduction(&mut charlie, request, Response::Decline, 4)
        .unwrap()
        .unwrap()
    else {
        panic!("missing refusal")
    };
    let result = journal
        .resume_introduction(&mut alice, saved, Action::Answer(&no), 5)
        .unwrap()
        .unwrap();
    assert_eq!(result, Progress::Closed(Closure::Declined));
}

#[then("neither saved handle can recreate a missing row")]
fn no_recreation(w: &mut Disk) {
    let journal = w.journal.as_mut().unwrap();
    let (mut alice, a) = seeded_node(b"Alice");
    let [IntroductionRecord::Coordinator(saved)] = &discover(journal, &alice, &a)[..] else {
        panic!("missing closed exchange")
    };
    let (mut charlie, c) = seeded_node(b"Charlie");
    let [IntroductionRecord::Recipient(request)] = &discover(journal, &charlie, &c)[..] else {
        panic!("missing declined request")
    };
    let key = saved.journal_key();
    journal
        .append_with_private(&[], [airc_store::Change::Delete(&key)])
        .unwrap();
    assert!(
        journal
            .resume_introduction(&mut alice, saved, Action::Resume, 6)
            .unwrap()
            .is_err()
    );
    assert!(journal.private(&key).unwrap().is_none());
    let key = request.journal_key();
    journal
        .append_with_private(&[], [airc_store::Change::Delete(&key)])
        .unwrap();
    assert!(
        journal
            .respond_to_introduction(
                &mut charlie,
                request,
                airc_node::introduction::Response::Receive,
                6
            )
            .unwrap()
            .is_err(),
        "a recovered refusal was recreated as a new request"
    );
    assert!(journal.private(&key).unwrap().is_none());
}
