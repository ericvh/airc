//! Executable features of the local API crate, in `tests/features/`.
//!
//! The bindings use the public text forms. Tokens in the features are
//! literals, so a step does not call the private token builder.
//!
//! Invitations: version 1 uses the dummy keys of the native invitation test. Version 2
//! adds a hybrid peer authentication key from the seed
//! `invitation peer authentication`. Version 3 uses a classic inviter
//! from the seed `invitation inviter` and the signed name `Ada`.
//!
//! Contacts: the identity key and the KEM key are classic, from the seeds
//! `contact identity` and `contact KEM`. The delegation chain is empty.
//! Version 2 adds the name `Ada`, signed by the identity.

use airc_api::text::{
    Contact, Invite, contact, invite, named_contact, parse_contact, parse_invite, parse_peer_addr,
    peer_addr,
};
use airc_crypto::suites::{Classic, Hybrid};
use airc_crypto::{Digest, PublicKey, Registry, SecretKey, SeededEntropy, Suite, SuiteId};
use airc_net::{PeerAddr, PeerId};
use airc_proto::{ChannelId, SignedName};
use cucumber::{World, given, then, when};

/// The state of one scenario: the value the caller writes, the token that
/// the caller wrote, and the result of the last parse.
#[derive(Debug, Default, World)]
struct Api {
    value: Option<Value>,
    written: Option<String>,
    parsed: Option<Option<Value>>,
}

/// A value that has a token form.
#[derive(Debug, PartialEq)]
enum Value {
    Invitation(Invite),
    PeerAddress(PeerAddr),
    Contact(Contact),
}

impl Value {
    fn kind(&self) -> &'static str {
        match self {
            Self::Invitation(_) => "invitation",
            Self::PeerAddress(_) => "peer address",
            Self::Contact(_) => "contact",
        }
    }

    fn write(&self) -> String {
        match self {
            Self::Invitation(invitation) => invite(invitation),
            Self::PeerAddress(addr) => peer_addr(addr),
            Self::Contact(value) => {
                let Contact {
                    identity,
                    kem,
                    chain,
                    name,
                } = value;
                let token = named_contact(identity, kem, chain, name.as_ref());
                // Both public writers give the same token without a name.
                if name.is_none() {
                    assert_eq!(contact(identity, kem, chain), token);
                }
                token
            }
        }
    }

    fn parse(kind: &str, token: &str) -> Option<Self> {
        match kind {
            "invitation" => parse_invite(token).map(Self::Invitation),
            "peer address" => parse_peer_addr(token).map(Self::PeerAddress),
            "contact" => parse_contact(token).map(Self::Contact),
            other => panic!("{other} has no token form here"),
        }
    }
}

impl Api {
    /// The value of the scenario, which the step names as a `kind`.
    fn value(&self, kind: &str) -> &Value {
        let value = self.value.as_ref().expect("name a value first");
        assert_eq!(value.kind(), kind, "the scenario has another value");
        value
    }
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

fn sign_name(secret: &SecretKey, identity: &PublicKey) -> SignedName {
    SignedName::sign(secret, identity, "Ada", 4, None, &Registry::default()).expect("signed name")
}

fn contact_of(version: u8) -> Contact {
    let (secret, identity) = Classic
        .sig_keygen(&mut SeededEntropy::new(b"contact identity"))
        .expect("identity key");
    let (_, kem) = Classic
        .kem_keygen(&mut SeededEntropy::new(b"contact KEM"))
        .expect("KEM key");
    let name = (version == 2).then(|| sign_name(&secret, &identity));
    Contact {
        identity,
        kem,
        chain: Vec::new(),
        name,
    }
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
            let name = sign_name(&secret, &inviter);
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
    world.value = Some(Value::Invitation(invitation(version)));
}

#[given(regex = r"^a contact of version ([12])$")]
fn given_contact(world: &mut Api, version: u8) {
    world.value = Some(Value::Contact(contact_of(version)));
}

#[given(regex = r#"^a peer address with relay URLs "([^"]*)" and socket addresses "([^"]*)"$"#)]
fn given_peer_address(world: &mut Api, relays: String, sockets: String) {
    let items = |list: &str| -> Vec<String> {
        list.split_terminator(", ").map(ToOwned::to_owned).collect()
    };
    world.value = Some(Value::PeerAddress(PeerAddr {
        relays: items(&relays),
        direct: items(&sockets)
            .iter()
            .map(|socket| socket.parse().expect("socket address"))
            .collect(),
        ..addr()
    }));
}

#[when(regex = r"^the caller writes the (invitation|peer address|contact)$")]
fn write(world: &mut Api, kind: String) {
    world.written = Some(world.value(&kind).write());
}

#[then(regex = r#"^the (invitation|peer address|contact) token is "([^"]+)"$"#)]
fn token_is(world: &mut Api, kind: String, expected: String) {
    world.value(&kind);
    let written = world.written.as_ref().expect("write the value first");
    assert_eq!(written, &expected);
}

#[then(regex = r#"^the reader parses "([^"]+)" as that (invitation|peer address|contact)$"#)]
fn parses_as(world: &mut Api, token: String, kind: String) {
    assert_eq!(
        Value::parse(&kind, &token).as_ref(),
        Some(world.value(&kind))
    );
}

#[when(regex = r#"^the reader parses the (invitation|peer address|contact) token "([^"]+)"$"#)]
fn parse_token(world: &mut Api, kind: String, token: String) {
    world.parsed = Some(Value::parse(&kind, &token));
}

#[then(regex = r"^the reader refuses the (invitation|peer address|contact)$")]
fn refused(world: &mut Api, kind: String) {
    match world.parsed.as_ref().expect("parse a token first") {
        None => {}
        Some(value) => panic!("expected the reader to refuse the {kind}, got {value:?}"),
    }
}

#[test]
fn scenarios() {
    cucumber::Features::<Api>::new("AIRC_API_SCENARIO", FEATURES).run_blocking();
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features");
cucumber::step_usage_test!(Api, FEATURES);
