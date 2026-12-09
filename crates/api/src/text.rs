//! Text forms of keys, channels, and addresses.
//!
//! A token is a prefix, a colon, and the lowercase hexadecimal canonical
//! encoding of the value. An identity alone is printed as `<suite>:<hex>`.

use airc_crypto::suites::Hybrid;
use airc_crypto::{Digest, KemPublicKey, PublicKey, Suite, SuiteId};
use airc_net::PeerAddr;
use airc_net::PeerId;
use airc_proto::owner::OwnerId;
use airc_proto::{
    ChannelId, Delegation, IdemKey, MsgId, QuorumProposal, QuorumStatement, Signed, decode_strict,
    encode,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

/// Whether a display would act on the character in text written by another
/// participant instead of showing it: control characters, line and
/// paragraph separators, characters that change the direction of text, and
/// invisible characters that hide or join others (soft hyphen, zero-width
/// space, word joiner and the invisible operators, byte order mark). Every
/// client replaces these before showing peer text.
pub fn acts(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{00ad}'
                | '\u{061c}'
                | '\u{200b}'
                | '\u{200e}'
                | '\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
        )
}

/// Lowercase hexadecimal.
#[allow(clippy::disallowed_methods, reason = "the one hexadecimal encoder")]
pub fn hex(bytes: &[u8]) -> String {
    ::hex::encode(bytes)
}

/// Parses hexadecimal of either case.
#[allow(clippy::disallowed_methods, reason = "the one hexadecimal decoder")]
pub fn unhex(text: &str) -> Option<Vec<u8>> {
    ::hex::decode(text).ok()
}

fn token<T: Serialize>(prefix: &str, value: &T) -> String {
    let bytes = encode(value).expect("value encodes");
    format!("{prefix}:{}", hex(&bytes))
}

fn parse<T: Serialize + DeserializeOwned>(prefix: &str, text: &str) -> Option<T> {
    let rest = text.strip_prefix(prefix)?.strip_prefix(':')?;
    decode_strict(&unhex(rest)?).ok()
}

/// An identity as `<suite>:<hex>`.
pub fn identity(key: &PublicKey) -> String {
    key.to_string()
}

/// Parses [`identity`].
pub fn parse_identity(text: &str) -> Option<PublicKey> {
    let (suite, bytes) = text.split_once(':')?;
    let suite = u16::from_str_radix(suite, 16).ok()?;
    Some(PublicKey::new(SuiteId(suite), unhex(bytes)?))
}

/// A peer authentication key as `0003:<hex>`, the form of an identity.
pub fn peer_auth_key(key: &PublicKey) -> String {
    key.to_string()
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
}

/// A contact token.
pub fn contact(identity: &PublicKey, kem: &KemPublicKey, chain: &[Signed<Delegation>]) -> String {
    token("contact", &(identity, kem, chain))
}

/// Parses [`contact`].
pub fn parse_contact(text: &str) -> Option<Contact> {
    let (identity, kem, chain) = parse("contact", text)?;
    Some(Contact {
        identity,
        kem,
        chain,
    })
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
}

/// Version of invitation tokens that carry the inviter's peer
/// authentication key. A token of version 1 ends after `expires_ms`.
pub const INVITE_VERSION: u8 = 2;

/// An invitation. Whoever holds the token can use it. The token is of
/// version 2 when it carries a peer authentication key; builds that read
/// only version 1 refuse it.
pub fn invite(invite: &Invite) -> String {
    let v1 = (
        &invite.channel,
        &invite.inviter,
        addr_wire(&invite.addr),
        invite.secret,
        invite.expires_ms,
    );
    match &invite.peer_auth {
        None => token(INVITE, &v1),
        Some(key) => token(INVITE, &(v1, INVITE_VERSION, key)),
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

/// The fields of an invitation token of version 1.
type InviteV1 = (ChannelId, PublicKey, AddrWire, [u8; 16], u64);

/// Parses [`invite`], of version 1 or 2. Version 1 is a strict prefix of
/// version 2, so a token parses as one version only.
pub fn parse_invite(text: &str) -> Option<Invite> {
    let ((channel, inviter, addr, secret, expires_ms), peer_auth) =
        match parse::<(InviteV1, u8, PublicKey)>(INVITE, text) {
            Some((v1, INVITE_VERSION, key)) => (v1, Some(parse_peer_auth_key(&key.to_string())?)),
            Some(_) => return None,
            None => (parse::<InviteV1>(INVITE, text)?, None),
        };
    Some(Invite {
        channel,
        inviter,
        addr: addr_from_wire(addr)?,
        secret,
        expires_ms,
        peer_auth,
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
    value.len() >= 8
        && hex(value)
        && ((prefix.len() == 4 && hex(prefix)) || PREFIXES.contains(&prefix))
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
    #[test]
    fn invisible_and_direction_characters_act_and_letters_do_not() {
        for c in [
            '\u{0}', '\u{1b}', '\n', '\u{00ad}', '\u{061c}', '\u{200b}', '\u{200e}', '\u{2028}',
            '\u{202e}', '\u{2060}', '\u{2066}', '\u{2069}', '\u{206f}', '\u{feff}',
        ] {
            assert!(super::acts(c), "{c:?}");
        }
        for c in ['a', ' ', 'é', '\u{200d}', '\u{fe0f}', '😀'] {
            assert!(!super::acts(c), "{c:?}");
        }
    }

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
}
