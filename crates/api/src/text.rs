//! Text forms of keys, channels, and addresses.
//!
//! A token is a prefix, a colon, and the lowercase hexadecimal canonical
//! encoding of the value. An identity alone is printed as `<suite>:<hex>`.

use airc_crypto::suites::Hybrid;
use airc_crypto::{Digest, KemPublicKey, PublicKey, Registry, Suite, SuiteId};
use airc_net::PeerAddr;
use airc_net::PeerId;
use airc_proto::owner::OwnerId;
use airc_proto::{
    ChannelId, Delegation, IdemKey, MsgId, QuorumProposal, QuorumStatement, Signed, SignedName,
    decode_strict, encode,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

pub mod compact;

pub use airc_proto::text::acts;

/// Lowercase hexadecimal.
pub fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(2 * bytes.len());
    push_hex(&mut text, bytes);
    text
}

/// Appends [`hex`] of `bytes` to `text`, in one pass over a table.
#[allow(clippy::disallowed_methods, reason = "the one hexadecimal encoder")]
fn push_hex(text: &mut String, bytes: &[u8]) {
    let start = text.len();
    let mut buffer = std::mem::take(text).into_bytes();
    buffer.resize(start + 2 * bytes.len(), 0);
    ::hex::encode_to_slice(bytes, &mut buffer[start..]).expect("the buffer fits");
    *text = String::from_utf8(buffer).expect("hexadecimal is ASCII");
}

/// Parses hexadecimal of either case.
#[allow(clippy::disallowed_methods, reason = "the one hexadecimal decoder")]
pub fn unhex(text: &str) -> Option<Vec<u8>> {
    ::hex::decode(text).ok()
}

fn token<T: Serialize>(prefix: &str, value: &T) -> String {
    let bytes = encode(value).expect("value encodes");
    let mut text = String::with_capacity(prefix.len() + 1 + 2 * bytes.len());
    text.push_str(prefix);
    text.push(':');
    push_hex(&mut text, &bytes);
    text
}

fn parse<T: Serialize + DeserializeOwned>(prefix: &str, text: &str) -> Option<T> {
    let rest = text.strip_prefix(prefix)?.strip_prefix(':')?;
    decode_strict(&unhex(rest)?).ok()
}

/// An identity as `<suite>:<hex>`: the `Display` form of [`PublicKey`],
/// encoded in one pass. Every message the daemon returns carries two.
pub fn identity(key: &PublicKey) -> String {
    let mut text = String::with_capacity(5 + 2 * key.bytes.len());
    // Four digits, as `{:04x}` writes a `u16`.
    push_hex(&mut text, &key.suite.0.to_be_bytes());
    text.push(':');
    push_hex(&mut text, &key.bytes);
    text
}

/// Parses [`identity`].
pub fn parse_identity(text: &str) -> Option<PublicKey> {
    let (suite, bytes) = text.split_once(':')?;
    let suite = u16::from_str_radix(suite, 16).ok()?;
    Some(PublicKey::new(SuiteId(suite), unhex(bytes)?))
}

/// A peer authentication key as `0003:<hex>`, the form of an identity.
pub fn peer_auth_key(key: &PublicKey) -> String {
    identity(key)
}

/// Parses [`peer_auth_key`]: a valid signing key of suite `0x0003`.
pub fn parse_peer_auth_key(text: &str) -> Option<PublicKey> {
    let key = parse_identity(text)?;
    (key.suite == Hybrid::ID && Hybrid.validate_signing_key(&key).is_ok()).then_some(key)
}

/// What another party needs to admit an identity to a channel or open a
/// direct channel with it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Contact {
    /// Identity key.
    pub identity: PublicKey,
    /// KEM key that channel keys are wrapped to.
    pub kem: KemPublicKey,
    /// Delegation chain, root first. Empty for an identity that is its own
    /// owner. Not verified by parsing.
    pub chain: Vec<Signed<Delegation>>,
    /// The identity's advertised name, from a token of version 2. Parsing
    /// verifies its signature by the identity; the name remains a claim.
    pub name: Option<SignedName>,
}

/// Version of contact tokens that carry the identity's advertised name. A
/// token of version 1 ends after the delegation chain.
pub const CONTACT_VERSION: u8 = 2;

/// A contact token of version 1, without a name.
pub fn contact(identity: &PublicKey, kem: &KemPublicKey, chain: &[Signed<Delegation>]) -> String {
    token(CONTACT, &(identity, kem, chain))
}

/// A contact token: of version 2 when `name` is given, which appends the
/// version byte `02` and the name to the fields of version 1. Builds that
/// read only version 1 refuse it.
pub fn named_contact(
    identity: &PublicKey,
    kem: &KemPublicKey,
    chain: &[Signed<Delegation>],
    name: Option<&SignedName>,
) -> String {
    match name {
        None => contact(identity, kem, chain),
        Some(name) => token(CONTACT, &((identity, kem, chain), CONTACT_VERSION, name)),
    }
}

/// The prefix of a contact token.
const CONTACT: &str = "contact";

/// The fields of a contact token of version 1.
type ContactV1 = (PublicKey, KemPublicKey, Vec<Signed<Delegation>>);

/// Parses [`named_contact`], of version 1 or 2. Version 1 is a strict
/// prefix of version 2, so a token parses as one version only. A name that
/// another identity signed, or whose signature does not verify, is refused.
pub fn parse_contact(text: &str) -> Option<Contact> {
    let ((identity, kem, chain), name) = match parse::<(ContactV1, u8, SignedName)>(CONTACT, text) {
        Some((v1, CONTACT_VERSION, name)) => (v1, Some(name)),
        Some(_) => return None,
        None => (parse::<ContactV1>(CONTACT, text)?, None),
    };
    if let Some(name) = &name
        && !verified_name(name, &identity)
    {
        return None;
    }
    Some(Contact {
        identity,
        kem,
        chain,
        name,
    })
}

/// Whether `name` is signed by `identity`, without an endpoint key.
fn verified_name(name: &SignedName, identity: &PublicKey) -> bool {
    name.identity == *identity && name.verify(None, &Registry::default()).is_ok()
}

/// A delegation chain, root first.
pub fn delegation(chain: &[Signed<Delegation>]) -> String {
    token("delegation", &chain)
}

/// Parses [`delegation`].
pub fn parse_delegation(text: &str) -> Option<Vec<Signed<Delegation>>> {
    parse("delegation", text)
}

/// A channel ID.
pub fn channel(id: &ChannelId) -> String {
    token("ch", id)
}

/// Parses [`channel`].
pub fn parse_channel(text: &str) -> Option<ChannelId> {
    parse("ch", text)
}

/// An envelope ID.
pub fn message(id: &MsgId) -> String {
    token("msg", id)
}

/// Parses [`message`].
pub fn parse_message(text: &str) -> Option<MsgId> {
    parse("msg", text)
}

/// A content digest as an attachment token.
pub fn blob(digest: &Digest) -> String {
    token("blob", digest)
}

/// Parses a content digest from an attachment token.
pub fn parse_blob(text: &str) -> Option<Digest> {
    parse("blob", text)
}

/// Consent of the replacement identity for a group rotation.
pub fn rotation(consent: &Signed<airc_proto::Rotation>) -> String {
    token("rotation", consent)
}

/// Parses a replacement identity's rotation token.
pub fn parse_rotation(text: &str) -> Option<Signed<airc_proto::Rotation>> {
    parse("rotation", text)
}

/// A detached statement from a certified quorum or equivocation proof.
pub fn quorum_statement(statement: &Signed<QuorumStatement>) -> String {
    token("quorum", statement)
}

/// The canonical preimage of a quorum candidate ID.
pub fn quorum_proposal(proposal: &QuorumProposal) -> String {
    token("quorum-proposal", proposal)
}

/// A stable owner enrollment ID.
pub fn owner(id: &OwnerId) -> String {
    token("owner", id)
}

/// Parses an owner ID independently of its signed history.
pub fn parse_owner(text: &str) -> Option<OwnerId> {
    parse("owner", text)
}

/// An owner a migration counts: `owner:…` for an enrolled owner, the
/// identity of a legacy owner's key.
pub fn migration_owner(owner: &airc_proto::migration::MigrationOwner) -> String {
    match owner {
        airc_proto::migration::MigrationOwner::Enrolled(id) => self::owner(id),
        airc_proto::migration::MigrationOwner::Legacy(key) => identity(key),
    }
}

/// Parses [`migration_owner`]'s form.
pub fn parse_migration_owner(text: &str) -> Option<airc_proto::migration::MigrationOwner> {
    use airc_proto::migration::MigrationOwner;
    if text.starts_with("owner:") {
        parse_owner(text).map(MigrationOwner::Enrolled)
    } else {
        parse_identity(text).map(MigrationOwner::Legacy)
    }
}

/// A [`PeerAddr`] as tokens encode it: endpoint ID, relay URLs, and
/// direct socket addresses as text.
type AddrWire = (Vec<u8>, Vec<String>, Vec<String>);

/// The encoded form of `addr`; it encodes as an [`AddrWire`].
fn addr_wire(addr: &PeerAddr) -> (&Vec<u8>, &Vec<String>, Vec<String>) {
    let direct = addr.direct.iter().map(ToString::to_string).collect();
    (&addr.peer.0, &addr.relays, direct)
}

/// Parses the direct addresses of an [`AddrWire`].
fn addr_from_wire((peer, relays, direct): AddrWire) -> Option<PeerAddr> {
    Some(PeerAddr {
        peer: PeerId(peer),
        relays,
        direct: direct
            .iter()
            .map(|s| s.parse().ok())
            .collect::<Option<_>>()?,
    })
}

/// How to reach an endpoint.
pub fn peer_addr(addr: &PeerAddr) -> String {
    token("peer", &addr_wire(addr))
}

/// Parses [`peer_addr`].
pub fn parse_peer_addr(text: &str) -> Option<PeerAddr> {
    addr_from_wire(parse("peer", text)?)
}

/// What a member hands to someone it invites to a group channel.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Invite {
    /// The channel.
    pub channel: ChannelId,
    /// The inviting member.
    pub inviter: PublicKey,
    /// How to reach the inviter's endpoint.
    pub addr: PeerAddr,
    /// Secret that the inviter admits a requester for.
    pub secret: [u8; 16],
    /// When the inviter stops honouring it, Unix milliseconds.
    pub expires_ms: u64,
    /// The peer authentication key of the inviter's endpoint, which the
    /// invitee pins for it. Absent from tokens of version 1.
    pub peer_auth: Option<PublicKey>,
    /// The inviter's advertised name, from a token of version 3. Parsing
    /// verifies its signature by the inviter; the name remains a claim.
    pub name: Option<SignedName>,
}

/// Version of invitation tokens that carry the inviter's peer
/// authentication key. A token of version 1 ends after `expires_ms`.
pub const INVITE_VERSION: u8 = 2;

/// Version of invitation tokens that also carry the inviter's advertised
/// name.
pub const NAMED_INVITE_VERSION: u8 = 3;

/// An invitation. Whoever holds the token can use it. The token is of
/// version 2 when it carries a peer authentication key, and of version 3
/// when it also carries a name: the version byte `03`, the key, and the
/// name follow the fields of version 1. A name without a peer
/// authentication key is left out. Builds that read only earlier versions
/// refuse a later one.
pub fn invite(invite: &Invite) -> String {
    let v1 = (
        &invite.channel,
        &invite.inviter,
        addr_wire(&invite.addr),
        invite.secret,
        invite.expires_ms,
    );
    match (&invite.peer_auth, &invite.name) {
        (None, _) => token(INVITE, &v1),
        (Some(key), None) => token(INVITE, &(v1, INVITE_VERSION, key)),
        (Some(key), Some(name)) => token(INVITE, &(v1, NAMED_INVITE_VERSION, key, name)),
    }
}

/// Whether `text` has the form of an invitation token, which names an
/// endpoint to connect to, whether or not it parses.
pub fn is_invite(text: &str) -> bool {
    text.strip_prefix(INVITE)
        .is_some_and(|rest| rest.starts_with(':'))
}

/// The prefix of an invitation token.
const INVITE: &str = "invite";

/// Largest full or compact invitation accepted by the local approval path.
pub const MAX_STAGED_INVITATION_BYTES: usize = 64 * 1024;

/// The fields of an invitation token of version 1.
type InviteV1 = (ChannelId, PublicKey, AddrWire, [u8; 16], u64);

/// Parses [`invite`], of version 1, 2, or 3. Each version decodes as that
/// version only. A name that another identity than the inviter signed, or
/// whose signature does not verify, is refused.
pub fn parse_invite(text: &str) -> Option<Invite> {
    let (v1, peer_auth, name) = if let Some((v1, version, key, name)) =
        parse::<(InviteV1, u8, PublicKey, SignedName)>(INVITE, text)
    {
        if version != NAMED_INVITE_VERSION || !verified_name(&name, &v1.1) {
            return None;
        }
        (v1, Some(key), Some(name))
    } else if let Some((v1, version, key)) = parse::<(InviteV1, u8, PublicKey)>(INVITE, text) {
        if version != INVITE_VERSION {
            return None;
        }
        (v1, Some(key), None)
    } else {
        (parse::<InviteV1>(INVITE, text)?, None, None)
    };
    let (channel, inviter, addr, secret, expires_ms) = v1;
    let peer_auth = match peer_auth {
        Some(key) => Some(parse_peer_auth_key(&key.to_string())?),
        None => None,
    };
    Some(Invite {
        channel,
        inviter,
        addr: addr_from_wire(addr)?,
        secret,
        expires_ms,
        peer_auth,
        name,
    })
}

/// An endpoint ID in hexadecimal.
pub fn peer(id: &PeerId) -> String {
    hex(&id.0)
}

/// Parses a retry key: 32 hexadecimal digits.
pub fn parse_idem(text: &str) -> Option<IdemKey> {
    Some(IdemKey(unhex(text)?.try_into().ok()?))
}

/// The prefix of every token this module writes. An identity's prefix is
/// its suite, four hexadecimal digits.
pub const PREFIXES: [&str; 11] = [
    "ch",
    "msg",
    "blob",
    "peer",
    "contact",
    "invite",
    "delegation",
    "rotation",
    "quorum",
    "quorum-proposal",
    "owner",
];

/// Whether `word` has the shape of a token this module writes, whole or
/// shortened by [`short`]: a prefix of [`PREFIXES`] or an identity's suite,
/// a colon, and at least eight hexadecimal digits. It need not parse.
pub fn is_token(word: &str) -> bool {
    let hex = |value: &str| value.bytes().all(|byte| byte.is_ascii_hexdigit());
    let Some((prefix, value)) = word.split_once(':') else {
        return false;
    };
    compact::is_token(word)
        || (value.len() >= 8
            && hex(value)
            && ((prefix.len() == 4 && hex(prefix)) || PREFIXES.contains(&prefix)))
}

/// The short form of a key or token shown where its full form does not
/// fit: its first 13 characters; for a channel or message token, its
/// prefix and the 13 characters after it. Anything shorter is returned
/// whole.
pub fn short(key: &str) -> &str {
    let end = match key.split_once(':') {
        Some(("msg" | "ch", _)) => key.find(':').unwrap_or(0) + 13,
        _ => 13,
    };
    key.get(..end).unwrap_or(key)
}

/// The current time in Unix milliseconds; 0 before 1970.
#[allow(clippy::disallowed_methods, reason = "the clients' clock")]
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

/// A span of whole minutes in its largest whole unit: "5 min", "1 hour",
/// "3 days".
pub fn span(minutes: u64) -> String {
    let (count, unit) = match minutes {
        0..60 => return format!("{minutes} min"),
        60..1440 => (minutes / 60, "hour"),
        _ => (minutes / 1440, "day"),
    };
    format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}

/// How long before `now` the time `ms` was, both Unix milliseconds: "just
/// now" within a minute, else "5 min ago", "1 hour ago", "3 days ago". A
/// time after `now` is "just now".
pub fn ago(ms: u64, now: u64) -> String {
    match now.saturating_sub(ms) / 60_000 {
        0 => "just now".to_owned(),
        minutes => format!("{} ago", span(minutes)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr() -> PeerAddr {
        PeerAddr {
            peer: PeerId(vec![7; 32]),
            relays: vec!["https://relay.example/".into()],
            direct: vec![
                "127.0.0.1:4433".parse().unwrap(),
                "[::1]:4433".parse().unwrap(),
            ],
        }
    }

    #[test]
    fn every_token_written_has_a_listed_prefix_and_the_shape_of_a_token() {
        let suite = SuiteId(1);
        let key = PublicKey::new(suite, vec![5; 32]);
        let digest = Digest::new(suite, vec![3; 32]);
        let written = [
            identity(&key),
            channel(&ChannelId::Group(digest.clone())),
            blob(&digest),
            message(&MsgId(digest.clone())),
            peer_addr(&addr()),
        ];
        for text in &written {
            let (prefix, _) = text.split_once(':').unwrap();
            assert!(PREFIXES.contains(&prefix) || prefix == "0001", "{text}");
            assert!(is_token(text), "{text}");
            assert!(is_token(short(text)), "{text}");
        }
        for text in [
            "0001:89abcdef",
            "ch:0123456789ab",
            "quorum-proposal:abcdef01",
            "owner:00000000",
        ] {
            assert!(is_token(text), "{text}");
        }
        for text in [
            "0001:89abcde",
            "sha256:0123456789abcdef",
            "0x89abcdef",
            "chan:0123456789",
            "000g:89abcdef",
            "ch:0123456z",
            "89abcdef0123",
            "ch:",
        ] {
            assert!(!is_token(text), "{text}");
        }
    }

    #[test]
    fn an_identity_is_written_in_the_display_form_of_its_key() {
        for key in [
            PublicKey::new(SuiteId(1), (0..32).collect()),
            PublicKey::new(SuiteId(0x0003), (0..=255).cycle().take(1984).collect()),
            PublicKey::new(SuiteId(0xff01), Vec::new()),
        ] {
            assert_eq!(identity(&key), key.to_string());
            assert_eq!(parse_identity(&identity(&key)), Some(key));
        }
        assert_eq!(hex(&[0x00, 0x0a, 0xf0, 0xff]), "000af0ff");
        assert_eq!(hex(&[]), "");
    }

    #[test]
    fn short_keeps_thirteen_characters_after_a_channel_or_message_prefix() {
        let identity = format!("0001:{}", "ab".repeat(32));
        assert_eq!(short(&identity), "0001:abababab");
        assert_eq!(short(&format!("ch:{}", "cd".repeat(40))), "ch:cdcdcdcdcdcd");
        assert_eq!(
            short(&format!("msg:{}", "ef".repeat(40))),
            "msg:efefefefefef"
        );
        assert_eq!(short("0001:ab"), "0001:ab");
        assert_eq!(short("é".repeat(10).as_str()), "é".repeat(10));
    }

    #[test]
    fn spans_use_their_largest_whole_unit() {
        let now = 10_000_000_000;
        assert_eq!(ago(now, now), "just now");
        assert_eq!(ago(now + 60_000, now), "just now");
        assert_eq!(ago(now - 59_999, now), "just now");
        assert_eq!(ago(now - 120_000, now), "2 min ago");
        assert_eq!(ago(now - 3_600_000, now), "1 hour ago");
        assert_eq!(ago(now - 3 * 86_400_000, now), "3 days ago");
        assert_eq!(span(1439), "23 hours");
        assert_eq!(span(1440), "1 day");
    }

    #[test]
    fn a_peer_address_keeps_its_encoding_and_parses_back() {
        let addr = addr();
        let direct: Vec<String> = addr.direct.iter().map(ToString::to_string).collect();
        let owned: AddrWire = (addr.peer.0.clone(), addr.relays.clone(), direct);
        let text = peer_addr(&addr);
        assert_eq!(text, token("peer", &owned));
        assert_eq!(parse_peer_addr(&text), Some(addr));
    }

    #[test]
    fn an_invitation_keeps_its_encoding_and_parses_back() {
        let invite = Invite {
            channel: ChannelId::Group(Digest::new(SuiteId(1), vec![3; 32])),
            inviter: PublicKey::new(SuiteId(1), vec![5; 32]),
            addr: addr(),
            secret: [9; 16],
            expires_ms: 1_700_000_000_000,
            peer_auth: None,
            name: None,
        };
        let direct: Vec<String> = invite.addr.direct.iter().map(ToString::to_string).collect();
        let owned = (
            &invite.channel,
            &invite.inviter,
            (
                invite.addr.peer.0.clone(),
                invite.addr.relays.clone(),
                direct,
            ),
            invite.secret,
            invite.expires_ms,
        );
        let text = self::invite(&invite);
        assert_eq!(text, token(INVITE, &owned));
        assert_eq!(parse_invite(&text), Some(invite.clone()));

        // Version 2 appends the version and the inviter's peer
        // authentication key.
        let (_, key) = Hybrid.sig_keygen(&mut airc_crypto::OsEntropy).unwrap();
        let pinned = Invite {
            peer_auth: Some(key.clone()),
            ..invite.clone()
        };
        let text = self::invite(&pinned);
        assert_eq!(text, token(INVITE, &(owned, INVITE_VERSION, &key)));
        assert_eq!(parse_invite(&text), Some(pinned.clone()));
        assert_eq!(parse_peer_auth_key(&peer_auth_key(&key)), Some(key.clone()));
        assert_eq!(
            parse_peer_auth_key(&format!("0001:{}", hex(&key.bytes))),
            None
        );

        // Another version, or a key of another suite, is refused.
        let owned_again = {
            let direct: Vec<String> = pinned.addr.direct.iter().map(ToString::to_string).collect();
            (
                pinned.channel.clone(),
                pinned.inviter.clone(),
                (
                    pinned.addr.peer.0.clone(),
                    pinned.addr.relays.clone(),
                    direct,
                ),
                pinned.secret,
                pinned.expires_ms,
            )
        };
        assert_eq!(
            parse_invite(&token(INVITE, &(&owned_again, 3u8, &key))),
            None
        );
        let classic = PublicKey::new(SuiteId(1), vec![5; 32]);
        assert_eq!(
            parse_invite(&token(INVITE, &(&owned_again, INVITE_VERSION, &classic))),
            None
        );
    }

    fn signed_name(secret: &airc_crypto::SecretKey, identity: &PublicKey) -> SignedName {
        SignedName::sign(secret, identity, "Ada", 4, None, &Registry::default()).unwrap()
    }

    #[test]
    fn a_contact_token_of_version_1_parses_unchanged_and_version_2_round_trips() {
        use airc_crypto::suites::Classic;
        let mut entropy = airc_crypto::OsEntropy;
        let (secret, identity) = Classic.sig_keygen(&mut entropy).unwrap();
        let (_, kem) = Classic.kem_keygen(&mut entropy).unwrap();

        let v1 = contact(&identity, &kem, &[]);
        assert_eq!(
            v1,
            token(
                CONTACT,
                &(&identity, &kem, Vec::<Signed<Delegation>>::new())
            )
        );
        assert_eq!(named_contact(&identity, &kem, &[], None), v1);
        let parsed = parse_contact(&v1).unwrap();
        assert_eq!(
            (&parsed.identity, &parsed.kem, parsed.name),
            (&identity, &kem, None)
        );

        let name = signed_name(&secret, &identity);
        let v2 = named_contact(&identity, &kem, &[], Some(&name));
        let chain: &[Signed<Delegation>] = &[];
        assert_eq!(
            v2,
            token(CONTACT, &((&identity, &kem, chain), CONTACT_VERSION, &name))
        );
        assert!(is_token(&v2));
        assert_eq!(parse_contact(&v2).unwrap().name, Some(name.clone()));

        // A name with a broken signature, signed by another identity, or a
        // token of another version is refused.
        let broken = SignedName {
            name: "Eve".into(),
            ..name.clone()
        };
        assert_eq!(
            parse_contact(&named_contact(&identity, &kem, &[], Some(&broken))),
            None
        );
        let (other_secret, other) = Classic.sig_keygen(&mut entropy).unwrap();
        let foreign = signed_name(&other_secret, &other);
        assert_eq!(
            parse_contact(&named_contact(&identity, &kem, &[], Some(&foreign))),
            None
        );
        assert_eq!(
            parse_contact(&token(CONTACT, &((&identity, &kem, chain), 3u8, &name))),
            None
        );
    }

    #[test]
    fn an_invitation_of_version_3_carries_the_inviter_s_name() {
        use airc_crypto::suites::Classic;
        let mut entropy = airc_crypto::OsEntropy;
        let (secret, inviter) = Classic.sig_keygen(&mut entropy).unwrap();
        let (_, key) = Hybrid.sig_keygen(&mut entropy).unwrap();
        let name = signed_name(&secret, &inviter);
        let unnamed = Invite {
            channel: ChannelId::Group(Digest::new(SuiteId(1), vec![3; 32])),
            inviter,
            addr: addr(),
            secret: [9; 16],
            expires_ms: 1_700_000_000_000,
            peer_auth: Some(key.clone()),
            name: None,
        };
        let named = Invite {
            name: Some(name.clone()),
            ..unnamed.clone()
        };
        let v2 = invite(&unnamed);
        let v3 = invite(&named);
        let v1 = (
            &named.channel,
            &named.inviter,
            addr_wire(&named.addr),
            named.secret,
            named.expires_ms,
        );
        assert_eq!(v3, token(INVITE, &(&v1, NAMED_INVITE_VERSION, &key, &name)));
        assert_eq!(parse_invite(&v3), Some(named.clone()));
        assert_eq!(parse_invite(&v2), Some(unnamed));
        // Without the name, the token is the version 2 token.
        let mut dropped = parse_invite(&v3).unwrap();
        dropped.name = None;
        assert_eq!(invite(&dropped), v2);
        // A name needs a peer authentication key to be written.
        assert_eq!(
            parse_invite(&invite(&Invite {
                peer_auth: None,
                ..named.clone()
            }))
            .unwrap()
            .name,
            None
        );

        let broken = SignedName {
            revision: 5,
            ..name.clone()
        };
        assert_eq!(
            parse_invite(&token(INVITE, &(&v1, NAMED_INVITE_VERSION, &key, &broken))),
            None
        );
        assert_eq!(
            parse_invite(&token(INVITE, &(&v1, INVITE_VERSION, &key, &name))),
            None
        );
        let (other_secret, other) = Classic.sig_keygen(&mut entropy).unwrap();
        let foreign = signed_name(&other_secret, &other);
        assert_eq!(
            parse_invite(&token(INVITE, &(&v1, NAMED_INVITE_VERSION, &key, &foreign))),
            None
        );
    }
}
