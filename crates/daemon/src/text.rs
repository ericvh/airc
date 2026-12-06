//! Text forms of keys, channels, and addresses.
//!
//! A token is a prefix, a colon, and the lowercase hexadecimal canonical
//! encoding of the value. An identity alone is printed as `<suite>:<hex>`.

use airc_crypto::{KemPublicKey, PublicKey, SuiteId};
use airc_net::PeerId;
use airc_net::iroh::PeerAddr;
use airc_proto::{ChannelId, IdemKey, MsgId, decode_strict, encode};
use serde::Serialize;
use serde::de::DeserializeOwned;

/// Lowercase hexadecimal.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Parses hexadecimal of either case.
pub fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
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
/// direct channel with it: the identity key and its KEM key.
pub fn contact(identity: &PublicKey, kem: &KemPublicKey) -> String {
    token("contact", &(identity, kem))
}

/// Parses [`contact`].
pub fn parse_contact(text: &str) -> Option<(PublicKey, KemPublicKey)> {
    parse("contact", text)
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

/// An endpoint ID in hexadecimal.
pub fn peer(id: &PeerId) -> String {
    hex(&id.0)
}

/// Parses a retry key: 32 hexadecimal digits.
pub fn parse_idem(text: &str) -> Option<IdemKey> {
    Some(IdemKey(unhex(text)?.try_into().ok()?))
}
