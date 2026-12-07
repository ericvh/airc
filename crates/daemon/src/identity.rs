//! The identity of a state directory and its delegation chain.
//!
//! These operations read and write files only, so they work without a
//! running daemon.

use std::fs;
use std::io;

use airc_crypto::{KemPublicKey, OsEntropy, PublicKey, Registry};
use airc_net::PeerId;
use airc_node::Node;
use airc_proto::{ChannelId, ChannelScope, Delegation, ParticipantKind, Signed, verify_chain};

use crate::server::owner_contacts::Pairings;
use crate::state::{Error, Journal, Keys, Paths, io_at};
use crate::text;

/// The public side of a state directory's identity.
#[derive(Clone, Debug)]
pub struct Identity {
    /// Identity key.
    pub public: PublicKey,
    /// KEM key.
    pub kem: KemPublicKey,
    /// Delegation chain, root first. Empty when the identity is its own
    /// owner.
    pub chain: Vec<Signed<Delegation>>,
    /// Root key accountable for the identity.
    pub owner: PublicKey,
    /// Kind asserted by the owner. `None` without a chain.
    pub kind: Option<ParticipantKind>,
}

impl Identity {
    /// Contact token: identity, KEM key, and chain.
    pub fn contact(&self) -> String {
        text::contact(&self.public, &self.kem, &self.chain)
    }
}

fn chain_error(error: airc_proto::Error) -> Error {
    Error::Delegation(error.to_string())
}

/// Reads the stored chain. Empty if none was adopted.
pub fn stored_chain(paths: &Paths) -> Result<Vec<Signed<Delegation>>, Error> {
    let path = paths.delegation();
    match fs::read_to_string(&path) {
        Ok(token) => text::parse_delegation(token.trim()).ok_or(Error::Malformed(path)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(source) => Err(Error::Io { path, source }),
    }
}

/// Reads the identity and checks its chain as of `now_ms`. Needs no
/// passphrase.
pub fn load(paths: &Paths, now_ms: u64) -> Result<Identity, Error> {
    let registry = Registry::default();
    let keys = Keys::public(paths)?;
    let (public, kem) = (keys.identity, keys.kem);
    let chain = stored_chain(paths)?;
    let principal = verify_chain(&chain, &public, None, now_ms, &registry).map_err(chain_error)?;
    Ok(Identity {
        public,
        kem,
        chain,
        owner: principal.owner,
        kind: principal.kind,
    })
}

/// What a delegation grants.
#[derive(Clone, Debug)]
pub struct Terms {
    /// Kind of participant the subject is.
    pub kind: ParticipantKind,
    /// Whether the subject may delegate further.
    pub may_delegate: bool,
    /// Channels the delegation covers. Every channel when empty.
    pub channels: Vec<ChannelId>,
    /// End of validity, Unix milliseconds.
    pub not_after_ms: Option<u64>,
}

/// Signs a delegation from this state directory's identity to `subject` and
/// returns the subject's whole chain: this identity's own chain followed by
/// the new link. Protected keys need their passphrase.
pub fn delegate(
    paths: &Paths,
    passphrase: Option<&secrecy::SecretString>,
    subject: &PublicKey,
    terms: Terms,
    now_ms: u64,
) -> Result<Vec<Signed<Delegation>>, Error> {
    let keys = Keys::load(paths, passphrase)?;
    let registry = Registry::default();
    let issuer = registry
        .get(keys.identity.suite)?
        .sig_public(&keys.identity)?;
    let mut chain = stored_chain(paths)?;
    let authority = owner_authority(paths)?;
    verify_current(&authority, &chain, &issuer, now_ms)?;
    verify_current(&authority, &[], subject, now_ms)?;
    let link = Delegation {
        issuer,
        subject: subject.clone(),
        kind: terms.kind,
        may_delegate: terms.may_delegate,
        channels: if terms.channels.is_empty() {
            ChannelScope::Any
        } else {
            ChannelScope::Only(terms.channels)
        },
        not_before_ms: now_ms,
        not_after_ms: terms.not_after_ms,
        sub: false,
    };
    chain.push(Signed::seal(&link, &keys.identity, &registry).map_err(chain_error)?);
    verify_chain(&chain, subject, None, now_ms, &registry).map_err(chain_error)?;
    Ok(chain)
}

/// Adopts a delegation while the daemon is stopped. The directory lock
/// covers reading pinned owner evidence and replacing the chain. A running
/// daemon exposes the same policy through the local adoption request.
pub fn adopt(paths: &Paths, chain: &[Signed<Delegation>], now_ms: u64) -> Result<Identity, Error> {
    let public = Keys::public(paths)?.identity;
    let lock = paths.dir.join("daemon.lock");
    let _lock = crate::local::claim_daemon(paths).map_err(io_at(&lock))?;
    // A daemon from before directory locking can still own its listener.
    if crate::local::connect_blocking(paths).is_ok() {
        return Err(io_at(&lock)(io::ErrorKind::AddrInUse.into()));
    }
    verify_current(&owner_authority(paths)?, chain, &public, now_ms)?;
    crate::state::replace(&paths.delegation(), text::delegation(chain).as_bytes())?;
    load(paths, now_ms)
}

fn owner_authority(paths: &Paths) -> Result<Node, Error> {
    let mut authority = Node::new(
        Registry::default(),
        PeerId(Vec::new()),
        airc_proto::TransportKind::InMemory,
        Box::new(OsEntropy),
    );
    Journal::restore_owner_evidence(paths, &mut authority)?;
    Pairings::load(paths)?.restore_pins(&mut authority)?;
    Ok(authority)
}

fn verify_current(
    authority: &Node,
    chain: &[Signed<Delegation>],
    subject: &PublicKey,
    now_ms: u64,
) -> Result<(), Error> {
    authority
        .verify_current_delegation(chain, subject, None, now_ms)
        .map(drop)
        .map_err(|error| Error::Delegation(error.to_string()))
}
