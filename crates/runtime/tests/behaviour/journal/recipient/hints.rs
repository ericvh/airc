//! Route hints in the chosen contacts (ADR 0094). Each recipient states
//! the relays it shares; the opposite recipient's journal keeps them with
//! the contact it received.
use super::*;
use cucumber::arguments::{quoted, rows};
use cucumber::gherkin::Step;
use std::collections::BTreeMap;

/// What the recipients released and received in one exchange.
#[derive(Default)]
pub(in super::super) struct Held {
    /// The version of each sender's relay.
    relays: BTreeMap<String, u8>,
    /// For each recipient, the name of the identity whose contact it holds
    /// and that contact's route hints.
    contacts: BTreeMap<String, (String, Vec<String>)>,
}

/// `none`, or a quoted list of relay URLs.
fn route_hints(value: &str) -> Vec<String> {
    if value == "none" {
        return Vec::new();
    }
    let hints = quoted(value);
    assert!(!hints.is_empty(), "write none for no route hints");
    hints.into_iter().map(str::to_owned).collect()
}

fn accept(
    side: &mut Side,
    contact: ContactChoice<'_>,
    permission: Option<&Signed<Permission>>,
    route_hints: &[String],
) -> airc_node::Result<Status> {
    side.act(
        Response::Accept {
            trusted_introducer: &signing("Alice", side.key.suite).1,
            contact,
            permission,
            route_hints,
        },
        4,
    )
}

fn decided(status: airc_node::Result<Status>) -> Signed<Decision> {
    let Status::Decision(decision) = status.unwrap() else {
        panic!("expected acceptance")
    };
    decision
}

fn name(e: &Exchange, identity: &PublicKey) -> String {
    [&e.alice, &e.bob, &e.charlie, &e.cedar]
        .into_iter()
        .find(|side| &side.key == identity)
        .map(|side| side.name.to_owned())
        .expect("a participant of the exchange")
}

#[given(regex = r"^Alice introduces Charlie then Bob in requests of version (1|2)$")]
fn introduce(w: &mut Disk, version: u8) {
    start(w, Classic::ID, version == 2);
    let c = &w.exchange.as_ref().unwrap().charlie;
    assert_eq!(
        c.request.as_ref().unwrap().request().route_hints,
        version == 2
    );
}

#[when("the recipients accept with these choices:")]
fn choices(w: &mut Disk, #[step] step: &Step) {
    let e = &mut **w.exchange.as_mut().unwrap();
    let rows: Vec<_> = rows(step, ["Recipient", "Identity", "Shares"]).collect();
    let order: Vec<_> = rows.iter().map(|[who, ..]| who.as_str()).collect();
    assert_eq!(
        order,
        ["Charlie", "Bob"],
        "Charlie answers the first request"
    );
    let [_, identity, shares] = rows[0];
    let c = &mut e.charlie;
    let contact = match identity.as_str() {
        "primary" => ContactChoice::Primary,
        "private" => {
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
            ContactChoice::Private(&e.cedar.node, &e.cedar.key)
        }
        other => panic!("choose primary or private, not {other:?}"),
    };
    c.decision = Some(decided(accept(c, contact, None, &route_hints(shares))));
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
    let [_, identity, shares] = rows[1];
    assert_eq!(identity, "primary", "Bob has no private identity here");
    let b = &mut e.bob;
    b.decision = Some(decided(accept(
        b,
        ContactChoice::Primary,
        None,
        &route_hints(shares),
    )));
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

fn hold(e: &mut Exchange, recipient: &str, status: Status) {
    let Status::Received {
        peer, route_hints, ..
    } = status
    else {
        panic!("no contact for {recipient}")
    };
    let from = name(e, &peer.route.identity);
    e.hints
        .contacts
        .insert(recipient.to_owned(), (from, route_hints));
}

#[when("both recipients exchange their contacts")]
fn exchange(w: &mut Disk) {
    let e = &mut **w.exchange.as_mut().unwrap();
    let (left, _) = retry(&mut e.alice, &e.handle, &mut e.charlie, &mut e.bob);
    let (right, _) = retry(&mut e.alice, &e.handle, &mut e.bob, &mut e.charlie);
    for (sender, relay) in [("Charlie", &left), ("Bob", &right)] {
        let version = relay.to_bytes().unwrap()[0];
        e.hints.relays.insert(sender.to_owned(), version);
    }
    let status = e.bob.act(Response::Deliver(&left), 22).unwrap();
    hold(e, "Bob", status);
    let status = e.charlie.act(Response::Deliver(&right), 22).unwrap();
    hold(e, "Charlie", status);
}

#[when("both recipients restart and recover the contacts they received")]
fn recover(w: &mut Disk) {
    let e = &mut **w.exchange.as_mut().unwrap();
    e.charlie.restart();
    e.bob.restart();
    let status = e.bob.act(Response::RecoverContact, 24).unwrap();
    hold(e, "Bob", status);
    let status = e.charlie.act(Response::RecoverContact, 24).unwrap();
    hold(e, "Charlie", status);
}

#[then("these relays were released:")]
fn relays(w: &mut Disk, #[step] step: &Step) {
    let held = &w.exchange.as_ref().unwrap().hints;
    let expected: BTreeMap<String, u8> = rows(step, ["Sender", "Relay version"])
        .map(|[sender, version]| (sender.to_owned(), version.parse().unwrap()))
        .collect();
    assert_eq!(held.relays, expected);
}

#[then("the recipients hold these contacts:")]
fn contacts(w: &mut Disk, #[step] step: &Step) {
    let held = &w.exchange.as_ref().unwrap().hints;
    let expected: BTreeMap<String, (String, Vec<String>)> =
        rows(step, ["Recipient", "Contact of", "Route hints"])
            .map(|[recipient, from, hints]| {
                (recipient.to_owned(), (from.to_owned(), route_hints(hints)))
            })
            .collect();
    assert_eq!(held.contacts, expected);
}

#[then(regex = r"^Cedar's installed contact keeps the route hints (.+)$")]
fn installed(w: &mut Disk, hints: String) {
    let e = &mut **w.exchange.as_mut().unwrap();
    let hints = route_hints(&hints);
    let (from, held) = &e.hints.contacts["Charlie"];
    assert_eq!(from, "Bob");
    assert_eq!(held, &hints);
    let Status::Received { peer, .. } = e.charlie.act(Response::RecoverContact, 24).unwrap() else {
        panic!("no contact for Cedar")
    };
    let cedar = &mut e.cedar;
    let row = cedar
        .node
        .seal_private_contact(&cedar.key, &peer, held, 25)
        .unwrap();
    assert_eq!(
        cedar.node.open_private_contact(&cedar.key, &row).unwrap(),
        (*peer, hints)
    );
}

#[then("Charlie cannot share route hints even with his owner's permission")]
fn agent_hints(w: &mut Disk) {
    let c = &mut w.exchange.as_mut().unwrap().charlie;
    let (secret, owner) = signing("owner", c.key.suite);
    let permission = Signed::seal(
        &Permission {
            owner,
            agent: c.key.clone(),
            request: c.request.as_ref().unwrap().id().clone(),
            contact: c.key.clone(),
        },
        &secret,
        c.node.registry(),
    )
    .unwrap();
    let hints = route_hints("\"https://relay.example.org\"");
    assert_eq!(
        accept(c, ContactChoice::Primary, Some(&permission), &hints).err(),
        Some(airc_proto::Error::Invalid("agent cannot share route hints").into())
    );
    assert!(matches!(c.act(Response::Receive, 5), Ok(Status::Waiting)));
    decided(accept(c, ContactChoice::Primary, Some(&permission), &[]));
}

#[then(regex = r"^Charlie's retried acceptance must share (.+)$")]
fn retried(w: &mut Disk, hints: String) {
    let c = &mut w.exchange.as_mut().unwrap().charlie;
    let original = c.decision.clone().unwrap();
    let other = route_hints("\"https://other.example.org\"");
    assert_eq!(
        accept(c, ContactChoice::Primary, None, &other).err(),
        Some(airc_proto::Error::Invalid("changed introduction route hints").into())
    );
    let same = decided(accept(
        c,
        ContactChoice::Primary,
        None,
        &route_hints(&hints),
    ));
    assert_eq!(same, original);
}

// The rows of Alice, Charlie and Bob after the exchange in
// previous-build-v40.bin, as the build before route hints (a2b83142)
// wrote them: Charlie and Bob accepted with their primary identities and
// both delivered their contacts.
type Rows = Vec<(String, Vec<u8>, Vec<u8>)>;

fn previous_build() -> Rows {
    airc_proto::decode_strict(include_bytes!("previous-build-v40.bin")).unwrap()
}

fn rows_of(e: &Exchange) -> Rows {
    let charlie = e.charlie.request.as_ref().unwrap().journal_key();
    let bob = e.bob.request.as_ref().unwrap().journal_key();
    [
        (&e.alice, e.handle.journal_key()),
        (&e.charlie, charlie),
        (&e.bob, bob),
    ]
    .into_iter()
    .map(|(side, key)| {
        let row = side.journal.as_ref().unwrap().private(&key).unwrap();
        (side.name.to_owned(), key.to_vec(), row.unwrap())
    })
    .collect()
}

#[then("the journals hold the rows the previous build wrote for this exchange")]
fn same_rows(w: &mut Disk) {
    let e = w.exchange.as_ref().unwrap();
    assert!(rows_of(e) == previous_build(), "the rows differ");
}

#[given("the journals that the previous build wrote for this exchange at version 40")]
fn previous_journals(w: &mut Disk) {
    start(w, Classic::ID, false);
    let e = &mut **w.exchange.as_mut().unwrap();
    e.charlie.request = None;
    for (who, key, row) in previous_build() {
        let side = match who.as_str() {
            "Alice" => &mut e.alice,
            "Charlie" => &mut e.charlie,
            "Bob" => &mut e.bob,
            _ => unreachable!(),
        };
        let journal = side.journal.as_mut().unwrap();
        journal
            .append_with_private(&[], [airc_store::Change::Put(&key, &row)])
            .unwrap();
        drop(side.journal.take());
        rusqlite::Connection::open(Paths::at(side.temp.path()).journal())
            .unwrap()
            .pragma_update(None, "user_version", 40)
            .unwrap();
    }
}

#[when("the recipients and Alice open their journals")]
fn open_journals(w: &mut Disk) {
    let e = &mut **w.exchange.as_mut().unwrap();
    for (who, key, _) in previous_build() {
        let side = match who.as_str() {
            "Alice" => &mut e.alice,
            "Charlie" => &mut e.charlie,
            "Bob" => &mut e.bob,
            _ => unreachable!(),
        };
        let (journal, _) = Journal::open(&Paths::at(side.temp.path())).unwrap();
        if who != "Alice" {
            let key: [u8; 48] = key.try_into().unwrap();
            let row = journal.private(&key).unwrap().unwrap();
            side.request = Some(
                side.node
                    .recover_introduction_request(&side.key, &key, &row)
                    .unwrap(),
            );
        }
        side.journal = Some(journal);
    }
}

#[then("each journal is at the current version with its rows unchanged and a copy of version 40")]
fn upgraded(w: &mut Disk) {
    let e = w.exchange.as_ref().unwrap();
    for (who, key, row) in previous_build() {
        let side = [&e.alice, &e.charlie, &e.bob]
            .into_iter()
            .find(|side| side.name == who)
            .unwrap();
        let paths = Paths::at(side.temp.path());
        assert_eq!(
            airc_store::inspect(&paths.journal()).unwrap(),
            Some(airc_store::VERSION)
        );
        let backup = paths.dir.join("journal.db.v40");
        assert_eq!(airc_store::inspect(&backup).unwrap(), Some(40));
        assert_eq!(
            airc_store::read_private(&backup, &key).unwrap(),
            Some(row.clone())
        );
        assert_eq!(
            side.journal.as_ref().unwrap().private(&key).unwrap(),
            Some(row)
        );
    }
}
