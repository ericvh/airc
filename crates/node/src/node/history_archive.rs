//! History archives: the trusted local alternative to history keys from a
//! peer.
//!
//! [`Node::history_export`] seals the source epoch keys one local identity
//! holds to a recipient KEM key, with the source envelopes that check them.
//! [`Node::history_import`] stores those envelopes as the replica would
//! from a peer, and installs a key for the recipient's local identity only
//! once it opens a held source envelope of its epoch, as a delivery of
//! history keys is checked. See `docs/succession.md`, "History archive".

use airc_crypto::{KemPublicKey, PublicKey};
use airc_proto::ChannelId;
use airc_proto::migration::HistoryArchive;

use super::Node;
use super::history_keys::checked;
use super::ingest::Arrival;

/// What [`Node::history_export`] made.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct HistoryExport {
    /// The encoded archive, [`HistoryArchive::to_bytes`].
    pub archive: Vec<u8>,
    /// Epochs whose keys it carries.
    pub epochs: usize,
    /// Source envelopes it carries.
    pub envelopes: usize,
}

/// What [`Node::history_import`] did.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct HistoryImport {
    /// The source channel.
    pub source: ChannelId,
    /// The local identity whose KEM key the archive is sealed to, which
    /// received the keys.
    pub identity: PublicKey,
    /// Envelopes this replica did not hold before.
    pub stored: usize,
    /// Epochs whose keys were installed or completed.
    pub installed: usize,
    /// Epochs whose keys no held envelope can check yet.
    pub unchecked: usize,
}

impl Node {
    /// Seals the `source` epoch keys local identity `me` holds to
    /// `recipient`, a KEM key of any suite, with the source envelopes that
    /// check them: every ACL operation inside any cutover boundary and, for
    /// each epoch and chain, the smallest sealed entry held.
    pub fn history_export(
        &mut self,
        me: &PublicKey,
        source: &ChannelId,
        recipient: &KemPublicKey,
    ) -> crate::Result<HistoryExport> {
        if !self.locals.contains_key(me) {
            return Err(crate::Error::UnknownIdentity);
        }
        let replica = self
            .channels
            .get(source)
            .ok_or(crate::Error::UnknownChannel)?;
        let keys = replica.held_keys(me);
        if keys.is_empty() {
            return Err(
                airc_proto::Error::Invalid("this identity holds no key of the channel").into(),
            );
        }
        let envelopes = replica.key_evidence(&keys);
        let (epochs, count) = (keys.len(), envelopes.len());
        let archive = HistoryArchive::seal(
            source.clone(),
            recipient,
            &keys,
            envelopes,
            &self.registry,
            &mut *self.entropy,
        )?;
        Ok(HistoryExport {
            archive: archive.to_bytes()?,
            epochs,
            envelopes: count,
        })
    }

    /// The KEM key of the seat that the owner of local identity `me` holds
    /// in the successor of an undisputed cutover applied to `source`: where
    /// an archive of `me`'s keys goes when no recipient is given.
    pub fn history_recipient(&self, me: &PublicKey, source: &ChannelId) -> Option<KemPublicKey> {
        let parts = self.cutovers.undisputed(source)?;
        let local = self.locals.get(me)?;
        // A group seat belongs to the delegation's owner, a direct party to
        // its own key.
        [&local.owner, me].into_iter().find_map(|anchor| {
            let (owner, _) = self.contacts.migration_owner(anchor).ok()?;
            parts.roster.seat(&owner).map(|seat| seat.kem_key.clone())
        })
    }

    /// Imports an archive sealed to the KEM key of a local identity: stores
    /// its source envelopes, joining the source if needed, and installs for
    /// that identity each key that opens a held source envelope of its
    /// epoch. A key no held envelope can check is not installed; importing
    /// again once more of the source is held installs it. Importing twice
    /// changes nothing more. The stored envelopes are journaled like any
    /// others; the keys are not, so the caller keeps the archive and
    /// imports it again after a restart.
    pub fn history_import(&mut self, bytes: &[u8]) -> crate::Result<HistoryImport> {
        if self.mailbox {
            return Err(airc_proto::Error::Invalid("a mailbox holds no channel keys").into());
        }
        let archive = HistoryArchive::from_bytes(bytes, &self.registry)?;
        let identity = self
            .locals
            .iter()
            .find(|(_, local)| local.kem_public == *archive.recipient())
            .map(|(identity, _)| identity.clone())
            .ok_or(crate::Error::UnknownIdentity)?;
        let secret = self
            .kem_secrets
            .get(&identity)
            .ok_or(crate::Error::UnknownIdentity)?;
        let keys = archive.open_keys(secret, &self.registry)?;
        let source = archive.source().clone();
        self.join(&source);
        let before = self.held(&source);
        for signed in archive.envelopes() {
            self.on_envelope(signed.clone(), Arrival::Journal(None));
        }
        let stored = self.held(&source).saturating_sub(before);
        let registry = self.registry.clone();
        let replica = self
            .channels
            .get_mut(&source)
            .ok_or(crate::Error::UnknownChannel)?;
        let (mut installed, mut unchecked) = (0, 0);
        for (epoch, keys) in &keys {
            let (install, wait) = checked(replica, epoch, keys, &registry);
            if let Some(keys) = install
                && replica.install_keys(&identity, epoch, keys)
            {
                installed += 1;
            }
            unchecked += usize::from(wait);
        }
        let readable = replica.refresh_dirty(&self.kem_secrets, &registry);
        self.record_readable_streams(&source, readable);
        self.absorb_history_around(&source);
        Ok(HistoryImport {
            source,
            identity,
            stored,
            installed,
            unchecked,
        })
    }
}
