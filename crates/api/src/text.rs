//! Text forms of keys, channels, and addresses.
//!
//! A token is a prefix, a colon, and the lowercase hexadecimal canonical
//! encoding of the value. An identity alone is printed as `<suite>:<hex>`.

use airc_crypto::{Digest, KemPublicKey, PublicKey, SuiteId};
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
pub fn hex(bytes: &[u8]) -> String {
    ::hex::encode(bytes)
}

/// Parses hexadecimal of either case.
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
}

/// An invitation. Whoever holds the token can use it.
pub fn invite(invite: &Invite) -> String {
    token(
        INVITE,
        &(
            &invite.channel,
            &invite.inviter,
            addr_wire(&invite.addr),
            invite.secret,
            invite.expires_ms,
        ),
    )
}

/// Whether `text` has the form of an invitation token, which names an
/// endpoint to connect to, whether or not it parses.
pub fn is_invite(text: &str) -> bool {
    text.strip_prefix(INVITE)
        .is_some_and(|rest| rest.starts_with(':'))
}

/// The prefix of an invitation token.
const INVITE: &str = "invite";

/// Parses [`invite`].
pub fn parse_invite(text: &str) -> Option<Invite> {
    let (channel, inviter, addr, secret, expires_ms): (ChannelId, PublicKey, AddrWire, _, u64) =
        parse(INVITE, text)?;
    Some(Invite {
        channel,
        inviter,
        addr: addr_from_wire(addr)?,
        secret,
        expires_ms,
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
        assert_eq!(parse_invite(&text), Some(invite));
    }
}
