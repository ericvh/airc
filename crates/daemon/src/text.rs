//! Text forms of keys, channels, and addresses.
//!
//! A token is a prefix, a colon, and the lowercase hexadecimal canonical
//! encoding of the value. An identity alone is printed as `<suite>:<hex>`.

use airc_crypto::{Digest, KemPublicKey, PublicKey, SuiteId};
use airc_net::PeerId;
use airc_net::iroh::PeerAddr;
use airc_proto::owner::OwnerId;
use airc_proto::{
    ChannelId, Delegation, IdemKey, MsgId, QuorumProposal, QuorumStatement, Signed, decode_strict,
    encode,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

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

/// How to reach an endpoint.
pub fn peer_addr(addr: &PeerAddr) -> String {
    let direct: Vec<String> = addr.direct.iter().map(ToString::to_string).collect();
    token("peer", &(&addr.peer.0, &addr.relays, direct))
}

/// Parses [`peer_addr`].
pub fn parse_peer_addr(text: &str) -> Option<PeerAddr> {
    let (peer, relays, direct): (Vec<u8>, Vec<String>, Vec<String>) = parse("peer", text)?;
    Some(PeerAddr {
        peer: PeerId(peer),
        relays,
        direct: direct
            .iter()
            .map(|s| s.parse().ok())
            .collect::<Option<_>>()?,
    })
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
    let direct: Vec<String> = invite.addr.direct.iter().map(ToString::to_string).collect();
    token(
        INVITE,
        &(
            &invite.channel,
            &invite.inviter,
            (&invite.addr.peer.0, &invite.addr.relays, direct),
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
#[allow(clippy::type_complexity)]
pub fn parse_invite(text: &str) -> Option<Invite> {
    let (channel, inviter, (peer, relays, direct), secret, expires_ms): (
        ChannelId,
        PublicKey,
        (Vec<u8>, Vec<String>, Vec<String>),
        [u8; 16],
        u64,
    ) = parse(INVITE, text)?;
    Some(Invite {
        channel,
        inviter,
        addr: PeerAddr {
            peer: PeerId(peer),
            relays,
            direct: direct
                .iter()
                .map(|s| s.parse().ok())
                .collect::<Option<_>>()?,
        },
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
