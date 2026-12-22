//! The history and the roster that a migration proposal commits to.
//!
//! A drafted seat is `<name> as <standing>`. The key of the seat comes from
//! the name. `classic` before the standing gives the seat classic keys, and
//! `like <name>` after it gives the seat the keys of another owner.
use airc_crypto::suites::{Classic, PostQuantum};
use airc_crypto::{Digest, PublicKey, Registry, SeededEntropy, SuiteId};
use airc_proto::migration::{
    MigrationHead, MigrationHistory, MigrationOwner, MigrationRoster, MigrationSeat,
    MigrationStanding, SuccessorTerms,
};
use airc_proto::{ChannelId, Error, HistoryAccess, MsgId, Role, encode, limits, signing_input};
use cucumber::{arguments::names, given, then, when};

use super::Protocol;
use super::migration::{digest, group};
use super::signing::suite;

const FIXTURE: &[u8] = include_bytes!("../fixtures/migration-history-v1.bin");

/// The evidence of one scenario. The first entry of a list is the original
/// and the last is what the caller made from it.
#[derive(Debug, Default)]
pub(super) struct Case {
    histories: Vec<MigrationHistory>,
    rosters: Vec<MigrationRoster>,
    /// The seats of the original roster as the owners drafted them.
    seats: Vec<MigrationSeat>,
    /// The file and the commitment of each history or roster made.
    commitments: Vec<(Vec<u8>, Digest)>,
}

impl Case {
    fn keep_history(&mut self, history: MigrationHistory) {
        self.commitments.push((
            history.to_bytes().unwrap(),
            history.commitment(&Registry::default()).unwrap(),
        ));
        self.histories.push(history);
    }

    fn keep_roster(&mut self, roster: MigrationRoster) {
        self.commitments.push((
            roster.to_bytes().unwrap(),
            roster.commitment(&Registry::default()).unwrap(),
        ));
        self.rosters.push(roster);
    }
}

fn author(name: &str) -> PublicKey {
    let registry = Registry::default();
    let mut entropy = SeededEntropy::new(format!("history author {name}").as_bytes());
    let suite = registry.get(Classic::ID).unwrap();
    suite.sig_keygen(&mut entropy).unwrap().1
}

fn head(name: &str) -> MigrationHead {
    MigrationHead {
        author: author(name),
        seq: 1,
        id: MsgId(digest(Classic::ID, &format!("head of {name}"))),
    }
}

/// The history of a group with the heads of `authors`.
pub(super) fn history(authors: &[&str]) -> MigrationHistory {
    let heads = authors.iter().map(|name| head(name)).collect();
    MigrationHistory::new(group(Classic::ID, "source"), heads, &Registry::default()).unwrap()
}

fn direct_source() -> ChannelId {
    ChannelId::direct(&author("Alice"), &author("Bob"), &Registry::default()).unwrap()
}

#[given(regex = r"^a group history has the heads of (.+)$")]
fn group_history(world: &mut Protocol, authors: String) {
    world.evidence.keep_history(history(&names(&authors)));
}

#[when("a caller lists the heads in reverse order")]
fn reversed_heads(world: &mut Protocol) {
    let original = &world.evidence.histories[0];
    let mut heads = original.heads().to_vec();
    heads.reverse();
    let history =
        MigrationHistory::new(original.source().clone(), heads, &Registry::default()).unwrap();
    world.evidence.keep_history(history);
}

#[then("the two histories are equal")]
fn equal_histories(world: &mut Protocol) {
    let [first, second] = world.evidence.histories.as_slice() else {
        panic!("make two histories");
    };
    assert_eq!(first, second);
}

#[then("the history file is version 1, the source and the heads in author order")]
fn history_file(world: &mut Protocol) {
    let history = &world.evidence.histories[0];
    let mut heads = history.heads().to_vec();
    heads.sort_unstable_by(|a, b| a.author.cmp(&b.author));
    assert_eq!(heads.len(), 2);
    assert_eq!(
        world.evidence.commitments[0].0,
        encode(&(1_u8, history.source(), heads)).unwrap()
    );
}

#[then(
    regex = r#"^the commitment is the (classic|post-quantum) hash of the file under "([^"]+)"$"#
)]
fn commitment(world: &mut Protocol, name: String, domain: String) {
    let (file, commitment) = &world.evidence.commitments[0];
    let registry = Registry::default();
    let suite = registry.get(suite(&name)).unwrap();
    assert_eq!(commitment, &suite.hash(&[&signing_input(&domain, file)]));
}

#[when(
    regex = r"^a caller makes the history with (Alice's head at the next position|another source)$"
)]
fn changed_history(world: &mut Protocol, change: String) {
    let original = &world.evidence.histories[0];
    let (mut source, mut heads) = (original.source().clone(), original.heads().to_vec());
    if change == "another source" {
        source = group(Classic::ID, "other source");
    } else {
        let alice = author("Alice");
        heads
            .iter_mut()
            .find(|head| head.author == alice)
            .unwrap()
            .seq += 1;
    }
    let history = MigrationHistory::new(source, heads, &Registry::default()).unwrap();
    world.evidence.keep_history(history);
}

#[then("the two commitments are different")]
fn different_commitments(world: &mut Protocol) {
    let [(_, first), (_, second)] = world.evidence.commitments.as_slice() else {
        panic!("make the evidence two times");
    };
    assert_ne!(first, second);
}

#[when("a replica reads the version 1 history fixture")]
fn read_fixture(world: &mut Protocol) {
    let history = MigrationHistory::from_bytes(FIXTURE, &Registry::default()).unwrap();
    world.digest = Some(history.commitment(&Registry::default()).unwrap());
    world.evidence.keep_history(history);
}

#[then(regex = r"^the history has one head at position (\d+)$")]
fn fixture_head(world: &mut Protocol, position: u64) {
    let [head] = world.evidence.histories[0].heads() else {
        panic!("expected one head");
    };
    assert_eq!(head.seq, position);
}

#[then("the source digest is 32 bytes of 0x11 and the head digest is 32 bytes of 0x22")]
fn fixture_digests(world: &mut Protocol) {
    let history = &world.evidence.histories[0];
    let classic = |byte| Digest::new(Classic::ID, vec![byte; 32]);
    assert_eq!(history.source(), &ChannelId::Group(classic(0x11)));
    assert_eq!(history.heads()[0].id, MsgId(classic(0x22)));
}

#[then("encoding the history gives the bytes of the fixture")]
fn fixture_bytes(world: &mut Protocol) {
    assert_eq!(world.evidence.commitments[0].0, FIXTURE);
}

#[when("a caller lists the head of Alice two times")]
fn repeated_head(world: &mut Protocol) {
    let source = world.evidence.histories[0].source().clone();
    let heads = vec![head("Alice"), head("Alice")];
    world.outcome = Some(MigrationHistory::new(source, heads, &Registry::default()).map(drop));
}

#[when(
    regex = r"^a replica reads the history with (its heads in reverse order|an overlong head count)$"
)]
fn read_changed_history(world: &mut Protocol, change: String) {
    let history = &world.evidence.histories[0];
    let bytes = if change == "an overlong head count" {
        let mut bytes = history.to_bytes().unwrap();
        let count = encode(&(1_u8, history.source())).unwrap().len();
        assert_eq!(usize::from(bytes[count]), history.heads().len());
        // The same count in two bytes: a continuation bit and a zero.
        let overlong = [bytes[count] | 0x80, 0];
        bytes.splice(count..=count, overlong);
        bytes
    } else {
        let mut heads = history.heads().to_vec();
        heads.reverse();
        encode(&(1_u8, history.source(), heads)).unwrap()
    };
    world.outcome = Some(MigrationHistory::from_bytes(&bytes, &Registry::default()).map(drop));
}

#[when(regex = r"^a caller makes a (group|direct) history with no heads$")]
fn empty_history(world: &mut Protocol, kind: String) {
    let source = if kind == "direct" {
        direct_source()
    } else {
        group(Classic::ID, "source")
    };
    let registry = Registry::default();
    let result = MigrationHistory::new(source, Vec::new(), &registry)
        .map(|history| world.evidence.keep_history(history));
    world.outcome = Some(result);
}

#[then("a replica reads the same history from its file")]
fn read_back(world: &mut Protocol) {
    let [(file, _)] = world.evidence.commitments.as_slice() else {
        panic!("make one history");
    };
    let history = MigrationHistory::from_bytes(file, &Registry::default()).unwrap();
    assert_eq!(history, world.evidence.histories[0]);
}

#[when(regex = r"^a replica reads a (group|direct) history that claims 1 more head than the most$")]
fn excessive_heads(world: &mut Protocol, kind: String) {
    // A direct history has a head for each of its two participants.
    let (source, most) = if kind == "direct" {
        (direct_source(), 2)
    } else {
        (
            group(Classic::ID, "source"),
            limits::MAX_MIGRATION_HISTORY_HEADS,
        )
    };
    let bytes = encode(&(1_u8, source, most + 1)).unwrap();
    world.outcome = Some(MigrationHistory::from_bytes(&bytes, &Registry::default()).map(drop));
}

fn terms() -> SuccessorTerms {
    SuccessorTerms {
        name: "Successor".into(),
        nonce: [7; 16],
        max_hops: limits::DEFAULT_MAX_HOPS,
        sub_lifetime_ms: limits::DEFAULT_SUB_LIFETIME_MS,
        max_subs: 0,
    }
}

fn seat(id: SuiteId, name: &str, standing: MigrationStanding) -> MigrationSeat {
    let registry = Registry::default();
    let suite = registry.get(id).unwrap();
    let mut entropy = SeededEntropy::new(format!("roster owner {name}").as_bytes());
    let (_, identity) = suite.sig_keygen(&mut entropy).unwrap();
    let (_, kem_key) = suite.kem_keygen(&mut entropy).unwrap();
    MigrationSeat {
        owner: MigrationOwner::Legacy(identity.clone()),
        identity,
        kem_key,
        standing,
    }
}

fn member(role: Role) -> MigrationStanding {
    MigrationStanding::Member {
        role,
        history: HistoryAccess::FromGrant,
    }
}

fn drafted(id: SuiteId, text: &str) -> MigrationSeat {
    let (name, standing) = text.split_once(" as ").expect("give the seat a standing");
    let (standing, like) = match standing.split_once(" like ") {
        Some((standing, other)) => (standing, Some(other)),
        None => (standing, None),
    };
    let (id, standing) = match standing.strip_prefix("classic ") {
        Some(standing) => (Classic::ID, standing),
        None => (id, standing),
    };
    let standing = match standing {
        "creator" => MigrationStanding::Creator,
        "observer" => MigrationStanding::Observer,
        "party" => MigrationStanding::Party,
        "writer" => member(Role::Writer),
        "admin" => member(Role::Admin),
        _ => panic!("unknown standing {standing:?}"),
    };
    let own = seat(id, name, standing);
    match like {
        Some(other) => MigrationSeat {
            owner: own.owner,
            ..seat(id, other, standing)
        },
        None => own,
    }
}

/// A post-quantum group roster with Alice as creator, Bob as observer and
/// Charlie as writer.
pub(super) fn roster() -> MigrationRoster {
    let seats = ["Alice as creator", "Bob as observer", "Charlie as writer"]
        .map(|text| drafted(PostQuantum::ID, text));
    MigrationRoster::group(terms(), seats.into(), &Registry::default()).unwrap()
}

#[given(regex = r"^the owners draft a (classic|post-quantum) (group|direct) roster with (.+)$")]
#[when(regex = r"^the owners draft a (classic|post-quantum) (group|direct) roster with (.+)$")]
fn draft(world: &mut Protocol, name: String, kind: String, seats: String) {
    let seats: Vec<_> = if seats == "no seats" {
        Vec::new()
    } else {
        names(&seats)
            .into_iter()
            .map(|text| drafted(suite(&name), text))
            .collect()
    };
    world.evidence.seats.clone_from(&seats);
    let registry = Registry::default();
    let result = if kind == "direct" {
        MigrationRoster::direct(seats, &registry)
    } else {
        MigrationRoster::group(terms(), seats, &registry)
    };
    world.outcome = Some(result.map(|roster| world.evidence.keep_roster(roster)));
}

#[when(
    regex = r"^the owners draft the roster with (the seats in reverse order|another name|Charlie as admin)$"
)]
fn redraft(world: &mut Protocol, change: String) {
    let mut seats = world.evidence.seats.clone();
    let mut terms = terms();
    match change.as_str() {
        "the seats in reverse order" => seats.reverse(),
        "another name" => "Other".clone_into(&mut terms.name),
        "Charlie as admin" => seats[2].standing = member(Role::Admin),
        _ => unreachable!("known roster change"),
    }
    let roster = MigrationRoster::group(terms, seats, &Registry::default()).unwrap();
    world.evidence.keep_roster(roster);
}

#[when("the owners draft a group roster with a sub-identity lifetime of 0")]
fn unbounded_terms(world: &mut Protocol) {
    let terms = SuccessorTerms {
        sub_lifetime_ms: 0,
        ..terms()
    };
    let seats = vec![drafted(PostQuantum::ID, "Alice as creator")];
    world.outcome = Some(MigrationRoster::group(terms, seats, &Registry::default()).map(drop));
}

#[when(regex = r"^a replica reads the roster with (its seats in reverse order|another successor)$")]
fn read_changed_roster(world: &mut Protocol, change: String) {
    let roster = &world.evidence.rosters[0];
    let mut seats = roster.seats().to_vec();
    let mut successor = roster.successor().clone();
    if change == "another successor" {
        successor = group(PostQuantum::ID, "elsewhere");
    } else {
        seats.reverse();
    }
    let bytes = encode(&(1_u8, (successor, Some(terms()), seats))).unwrap();
    world.outcome = Some(MigrationRoster::from_bytes(&bytes, &Registry::default()).map(drop));
}

#[then("the successor is the group that the genesis of the roster starts")]
fn group_successor(world: &mut Protocol) {
    let roster = &world.evidence.rosters[0];
    let genesis = roster.genesis().unwrap();
    assert_eq!(
        &genesis.channel_id(&Registry::default()).unwrap(),
        roster.successor()
    );
}

#[then("the genesis has the creator Alice, the one observer Bob and no delegations")]
fn genesis_seats(world: &mut Protocol) {
    let [alice, bob, _] = world.evidence.seats.as_slice() else {
        panic!("draft the three seats first");
    };
    let genesis = world.evidence.rosters[0].genesis().unwrap();
    assert_eq!(genesis.creator, alice.identity);
    assert_eq!(genesis.creator_kem, alice.kem_key);
    assert!(genesis.creator_chain.is_empty());
    let [observer] = genesis.observers.as_slice() else {
        panic!("expected one observer, got {:?}", genesis.observers);
    };
    assert_eq!(observer.identity, bob.identity);
    assert_eq!(observer.kem_key, bob.kem_key);
}

#[then("the seats are in owner order")]
fn seat_order(world: &mut Protocol) {
    let seats = world.evidence.rosters[0].seats();
    assert_eq!(seats.len(), world.evidence.seats.len());
    assert!(seats.is_sorted_by(|a, b| a.owner < b.owner));
}

#[then("the seat of Charlie is the drafted seat")]
fn seat_of(world: &mut Protocol) {
    let charlie = &world.evidence.seats[2];
    let found = world.evidence.rosters[0].seat(&charlie.owner);
    assert_eq!(found, Some(charlie));
}

#[then("the two rosters are equal")]
fn equal_rosters(world: &mut Protocol) {
    let [first, second] = world.evidence.rosters.as_slice() else {
        panic!("draft two rosters");
    };
    assert_eq!(first, second);
}

#[then("the two rosters have different successors")]
fn different_successors(world: &mut Protocol) {
    let [first, second] = world.evidence.rosters.as_slice() else {
        panic!("draft two rosters");
    };
    assert_ne!(first.successor(), second.successor());
}

#[then("the successor is the direct channel of Alice and Bob")]
fn direct_successor(world: &mut Protocol) {
    assert_eq!(world.outcome(), &Ok::<(), Error>(()));
    let [alice, bob] = world.evidence.seats.as_slice() else {
        panic!("draft the two seats first");
    };
    let expected = ChannelId::direct(&alice.identity, &bob.identity, &Registry::default()).unwrap();
    assert_eq!(world.evidence.rosters[0].successor(), &expected);
}

#[then("the roster has no genesis")]
fn no_genesis(world: &mut Protocol) {
    assert_eq!(world.evidence.rosters[0].genesis(), None);
}
