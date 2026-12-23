//! The IDs that a genesis and two member keys give to a channel.
use super::{Protocol, support::*};
use airc_crypto::PublicKey;
use airc_crypto::suites::{Classic, insecure::Insecure};
use airc_proto::{ChannelId, Genesis};
use cucumber::{given, then, when};

fn first() -> Genesis {
    genesis(&key(Classic::ID, "Alice").1, 0)
}

#[given("Alice computes the ID of a group channel from its genesis")]
fn group_id(world: &mut Protocol) {
    world
        .channels
        .push(first().channel_id(&registry()).unwrap());
}

#[when(
    regex = r"^Alice computes the ID again from (the same genesis|a genesis with another nonce|a genesis with another name|a genesis of another creator)$"
)]
fn second_group_id(world: &mut Protocol, which: String) {
    let mut genesis = first();
    match which.as_str() {
        "the same genesis" => (),
        "a genesis with another nonce" => genesis.nonce = [1; 16],
        "a genesis with another name" => genesis.name.push('2'),
        _ => genesis.creator = key(Classic::ID, "Bob").1,
    }
    world
        .channels
        .push(genesis.channel_id(&registry()).unwrap());
}

/// Dave has a key of another suite.
fn member(name: &str) -> PublicKey {
    key(
        if name == "Dave" {
            Insecure::ID
        } else {
            Classic::ID
        },
        name,
    )
    .1
}

#[given(regex = r"^(\w+) computes the ID of the direct channel with (\w+)$")]
#[when(regex = r"^(\w+) computes the ID of the direct channel with (\w+)$")]
fn direct_id(world: &mut Protocol, own: String, other: String) {
    let id = ChannelId::direct(&member(&own), &member(&other), &registry());
    world.outcome = Some(id.map(|id| world.channels.push(id)));
}

#[then(regex = r"^the two IDs are (the same|different)$")]
fn compare(world: &mut Protocol, expected: String) {
    let [first, second] = world.channels.as_slice() else {
        panic!("expected two IDs, got {:?}", world.channels);
    };
    assert_eq!(first == second, expected == "the same");
}

#[then(regex = r"^each ID is of a (group|direct) channel$")]
fn kind(world: &mut Protocol, expected: String) {
    assert!(!world.channels.is_empty());
    for id in &world.channels {
        assert_eq!(id.is_direct(), expected == "direct");
    }
}
