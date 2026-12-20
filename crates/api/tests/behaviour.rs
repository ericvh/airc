//! Executable features of the local API crate, in `tests/features/`.
//!
//! The bindings use the public text forms. Invitation tokens in the
//! feature are literals, so a step does not call the private token
//! builder.
//!
//! Version 1 uses the dummy keys of the native invitation test. Version 2
//! adds a hybrid peer authentication key from the seed
//! `invitation peer authentication`. Version 3 uses a classic inviter
//! from the seed `invitation inviter` and the signed name `Ada`.

use airc_api::text::{Invite, invite, parse_invite};
use airc_crypto::suites::{Classic, Hybrid};
use airc_crypto::{Digest, PublicKey, Registry, SeededEntropy, Suite, SuiteId};
use airc_net::{PeerAddr, PeerId};
use airc_proto::{ChannelId, SignedName};
use cucumber::{World, given, then, when};

/// The state of one scenario: the invitation the caller writes, the token
/// that the caller wrote, and whether the last parse succeeded.
#[derive(Debug, Default, World)]
struct Api {
    invitation: Option<Invite>,
    written: Option<String>,
    parsed: Option<Option<Invite>>,
}

fn addr() -> PeerAddr {
    PeerAddr {
        peer: PeerId(vec![7; 32]),
        relays: vec!["https://relay.example/".into()],
        direct: vec![
            "127.0.0.1:4433".parse().expect("IPv4 address"),
            "[::1]:4433".parse().expect("IPv6 address"),
        ],
    }
}

fn version_1() -> Invite {
    Invite {
        channel: ChannelId::Group(Digest::new(SuiteId(1), vec![3; 32])),
        inviter: PublicKey::new(SuiteId(1), vec![5; 32]),
        addr: addr(),
        secret: [9; 16],
        expires_ms: 1_700_000_000_000,
        peer_auth: None,
        name: None,
    }
}

fn peer_auth() -> PublicKey {
    Hybrid
        .sig_keygen(&mut SeededEntropy::new(b"invitation peer authentication"))
        .expect("peer authentication key")
        .1
}

fn invitation(version: u8) -> Invite {
    match version {
        1 => version_1(),
        2 => Invite {
            peer_auth: Some(peer_auth()),
            ..version_1()
        },
        3 => {
            let (secret, inviter) = Classic
                .sig_keygen(&mut SeededEntropy::new(b"invitation inviter"))
                .expect("inviter");
            let name = SignedName::sign(&secret, &inviter, "Ada", 4, None, &Registry::default())
                .expect("signed name");
            Invite {
                inviter,
                peer_auth: Some(peer_auth()),
                name: Some(name),
                ..version_1()
            }
        }
        other => panic!("invitation version {other} is not 1, 2, or 3"),
    }
}

#[given(regex = r"^an invitation of version ([123])$")]
fn given_invitation(world: &mut Api, version: u8) {
    world.invitation = Some(invitation(version));
}

#[when("the caller writes the invitation")]
fn write(world: &mut Api) {
    let invitation = world.invitation.as_ref().expect("name an invitation first");
    world.written = Some(invite(invitation));
}

#[then(regex = r#"^the invitation token is "([^"]+)"$"#)]
fn token_is(world: &mut Api, expected: String) {
    let written = world.written.as_ref().expect("write the invitation first");
    assert_eq!(written, &expected);
}

#[then(regex = r#"^the reader parses "([^"]+)" as that invitation$"#)]
fn parses_as(world: &mut Api, token: String) {
    let invitation = world.invitation.as_ref().expect("name an invitation first");
    assert_eq!(parse_invite(&token).as_ref(), Some(invitation));
}

#[when(regex = r#"^the reader parses the invitation token "([^"]+)"$"#)]
fn parse_token(world: &mut Api, token: String) {
    world.parsed = Some(parse_invite(&token));
}

#[then("the reader refuses the invitation")]
fn refused(world: &mut Api) {
    match world.parsed.as_ref().expect("parse the invitation first") {
        None => {}
        Some(invitation) => {
            panic!("expected the reader to refuse the invitation, got {invitation:?}")
        }
    }
}

#[test]
fn scenarios() {
    cucumber::Features::<Api>::new("AIRC_API_SCENARIO", FEATURES).run_blocking();
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features");
cucumber::step_usage_test!(Api, FEATURES);
