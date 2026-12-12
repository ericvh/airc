//! History archives: the trusted local alternative to history keys from a
//! peer.
//!
//! [`Node::history_export`] seals the source epoch keys one local identity
//! holds to a recipient KEM key, with the source envelopes that check them:
//! one file when it fits a local API request, or else a manifest and
//! ordered parts. [`Node::history_import`] reads a file or a manifest and
//! [`Node::history_import_part`] a part; each stores the envelopes it
//! carries as the replica would from a peer, and installs a key for the
//! recipient's local identity only once it opens a held source envelope of
//! its epoch, as a delivery of history keys is checked. An import of a
//! manifest and some of its parts reports the parts still missing, and the
//! next part continues it. See `docs/succession.md`, "History archive".

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{Digest, KemPublicKey, PublicKey};
use airc_proto::migration::{
    HistoryArchive, HistoryArchivePart, HistoryManifest, history_archive_version,
};
use airc_proto::{ChannelId, EpochKeys, MsgId, Signed};

use super::Node;
use super::history_keys::checked;
use super::ingest::Arrival;

/// What [`Node::history_export`] made.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct HistoryExport {
    /// The encoded archive, [`HistoryArchive::to_bytes`], or the manifest
    /// of a multi-part archive, [`HistoryManifest::to_bytes`].
    pub archive: Vec<u8>,
    /// The encoded parts of a multi-part archive, in order; empty for a
    /// single file.
    pub parts: Vec<Vec<u8>>,
    /// Epochs whose keys it carries.
    pub epochs: usize,
    /// Source envelopes it carries.
    pub envelopes: usize,
}

/// What [`Node::history_import`] or [`Node::history_import_part`] did.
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
    /// For a multi-part archive, its manifest's ID and the number of its
    /// parts; `None` for a single file.
    pub manifest: Option<(Digest, usize)>,
    /// Indices of the parts of a multi-part archive not yet imported.
    pub missing_parts: Vec<usize>,
}

/// A manifest whose keys were opened, and the parts imported so far.
pub(super) struct ArchiveImport {
    manifest: HistoryManifest,
    identity: PublicKey,
    keys: Vec<(MsgId, EpochKeys)>,
    held: BTreeSet<usize>,
    /// The byte length of the parts held.
    bytes: u64,
}

/// What the import `import` of the manifest `id` has done so far, with no
/// envelopes or keys counted.
fn progress_of(id: &Digest, import: &ArchiveImport) -> HistoryImport {
    let count = import.manifest.parts().len();
    HistoryImport {
        source: import.manifest.source().clone(),
        identity: import.identity.clone(),
        stored: 0,
        installed: 0,
        unchecked: 0,
        manifest: Some((id.clone(), count)),
        missing_parts: (0..count)
            .filter(|index| !import.held.contains(index))
            .collect(),
    }
}

/// Imports of multi-part archives in progress, by manifest ID. Kept in
/// memory and dropped once every part is held: the caller keeps the
/// manifest and the parts it imported and imports them again after a
/// restart.
pub(super) type ArchiveImports = BTreeMap<Digest, ArchiveImport>;

impl Node {
    pub(super) fn discard_archive_imports(&mut self, source: &ChannelId) {
        self.archive_imports
            .retain(|_, import| import.manifest.source() != source);
    }

    /// Seals the `source` epoch keys local identity `me` holds to
    /// `recipient`, a KEM key of any suite, with the source envelopes that
    /// check them: every ACL operation inside any cutover boundary and, for
    /// each epoch and chain, the smallest sealed entry held. One file when
    /// it fits [`airc_proto::limits::MAX_HISTORY_ARCHIVE_BYTES`], or else a
    /// manifest and parts of at most that size.
    pub fn history_export(
        &mut self,
        me: &PublicKey,
        source: &ChannelId,
        recipient: &KemPublicKey,
    ) -> crate::Result<HistoryExport> {
        self.history_export_in(me, source, recipient, None)
    }

    /// As [`Node::history_export`]. With `part_bytes`, always a manifest
    /// and parts of at most that many bytes, within
    /// [`airc_proto::limits::MIN_HISTORY_ARCHIVE_PART_BYTES`] and
    /// [`airc_proto::limits::MAX_HISTORY_ARCHIVE_PART_BYTES`]; an envelope
    /// larger than `part_bytes` takes a part of its own.
    pub fn history_export_in(
        &mut self,
        me: &PublicKey,
        source: &ChannelId,
        recipient: &KemPublicKey,
        part_bytes: Option<usize>,
    ) -> crate::Result<HistoryExport> {
        if !self.locals.contains_key(me) {
            return Err(crate::Error::UnknownIdentity);
        }
        self.require_not_deleted(source)?;
        let replica = self
            .channels
            .get(source)
            .ok_or(crate::Error::UnknownChannel)?;
        if replica.is_archived()
            && self.history_recipient(me, source).as_ref() != Some(recipient)
            && self.locals[me].kem_public != *recipient
        {
            return Err(crate::Error::ArchivedChannel);
        }
        let keys: Vec<_> = replica
            .held_keys(me)
            .into_iter()
            .filter(|(epoch, _)| replica.shares_archived_key(epoch))
            .collect();
        if keys.is_empty() {
            return Err(
                airc_proto::Error::Invalid("this identity holds no key of the channel").into(),
            );
        }
        let envelopes = replica.key_evidence(&keys);
        let (epochs, count) = (keys.len(), envelopes.len());
        if part_bytes.is_none() {
            let single = HistoryArchive::seal(
                source.clone(),
                recipient,
                &keys,
                envelopes.clone(),
                &self.registry,
                &mut *self.entropy,
            );
            match single {
                Ok(archive) => {
                    return Ok(HistoryExport {
                        archive: archive.to_bytes()?,
                        parts: Vec::new(),
                        epochs,
                        envelopes: count,
                    });
                }
                Err(airc_proto::Error::TooLarge { .. }) => {}
                Err(error) => return Err(error.into()),
            }
        }
        let parts = HistoryArchivePart::split(
            source,
            envelopes,
            part_bytes.unwrap_or(airc_proto::limits::MAX_HISTORY_ARCHIVE_PART_BYTES),
            &self.registry,
        )?
        .iter()
        .map(HistoryArchivePart::to_bytes)
        .collect::<airc_proto::Result<Vec<_>>>()?;
        let boundary = self
            .cutovers
            .succession(source)
            .map(|succession| succession.migration);
        let manifest = HistoryManifest::seal(
            source.clone(),
            boundary,
            recipient,
            &keys,
            &parts,
            &self.registry,
            &mut *self.entropy,
        )?;
        Ok(HistoryExport {
            archive: manifest.to_bytes()?,
            parts,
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

    /// Imports an archive file sealed to the KEM key of a local identity:
    /// a single file, which carries its envelopes, or the manifest of a
    /// multi-part archive, whose parts follow with
    /// [`Node::history_import_part`]. Stores the envelopes, joining the
    /// source if needed, and installs for that identity each key that opens
    /// a held source envelope of its epoch. A key no held envelope can
    /// check is not installed; importing again once more of the source is
    /// held installs it. Importing twice changes nothing more. The stored
    /// envelopes are journaled like any others; the keys are not, so the
    /// caller keeps the archive, and the parts it imported, and imports
    /// them again after a restart.
    pub fn history_import(&mut self, bytes: &[u8]) -> crate::Result<HistoryImport> {
        if self.mailbox {
            return Err(airc_proto::Error::Invalid("a mailbox holds no channel keys").into());
        }
        if history_archive_version(bytes) == Some(2) {
            return self.import_manifest(bytes);
        }
        let archive = HistoryArchive::from_bytes(bytes, &self.registry)?;
        self.require_not_deleted(archive.source())?;
        let identity = self.archive_recipient(archive.recipient())?;
        let secret = self
            .kem_secrets
            .get(&identity)
            .ok_or(crate::Error::UnknownIdentity)?;
        let keys = archive.open_keys(secret, &self.registry)?;
        let source = archive.source().clone();
        let (stored, installed, unchecked) =
            self.import_archived(&source, &identity, archive.envelopes(), &keys)?;
        Ok(HistoryImport {
            source,
            identity,
            stored,
            installed,
            unchecked,
            manifest: None,
            missing_parts: Vec::new(),
        })
    }

    /// Imports one part of a multi-part archive whose manifest this node
    /// imported: checks it once against the commitments of every manifest
    /// imported, stores its envelopes, and installs the keys of each
    /// matching manifest that held envelopes can now check. Importing a
    /// part twice changes nothing more. A part that would make the parts of
    /// a manifest exceed, or once complete differ from, the total the
    /// manifest names is refused. An import whose parts are all held is
    /// dropped from memory: its envelopes are journaled, and the caller
    /// keeps the files for a restart.
    pub fn history_import_part(&mut self, bytes: &[u8]) -> crate::Result<HistoryImport> {
        if self.mailbox {
            return Err(airc_proto::Error::Invalid("a mailbox holds no channel keys").into());
        }
        let part = HistoryArchivePart::from_bytes(bytes, &self.registry)?;
        self.require_not_deleted(part.source())?;
        let commitment = HistoryArchivePart::commitment(part.source(), bytes, &self.registry)?;
        let length = bytes.len() as u64;
        let matching: Vec<Digest> = self
            .archive_imports
            .iter()
            .filter(|(_, import)| import.manifest.commits_to(&part, &commitment))
            .map(|(id, _)| id.clone())
            .collect();
        if matching.is_empty() {
            return Err(airc_proto::Error::Invalid(
                "no imported history archive manifest commits to this part",
            )
            .into());
        }
        for id in &matching {
            let import = &self.archive_imports[id];
            if import.held.contains(&part.index()) {
                continue;
            }
            let bytes = import.bytes + length;
            let complete = import.held.len() + 1 == import.manifest.parts().len();
            if bytes > import.manifest.total() || (complete && bytes != import.manifest.total()) {
                return Err(airc_proto::Error::Invalid(
                    "history archive parts do not add up to the manifest's total",
                )
                .into());
            }
        }
        let mut envelopes = part.envelopes();
        let (mut stored, mut installed, mut unchecked) = (0, 0, 0);
        let mut progress = None;
        for id in matching {
            let import = &self.archive_imports[&id];
            let (source, identity, keys) = (
                import.manifest.source().clone(),
                import.identity.clone(),
                import.keys.clone(),
            );
            // The envelopes are stored once; each manifest's keys are
            // installed for its own recipient.
            let (newly, done, waiting) =
                self.import_archived(&source, &identity, envelopes, &keys)?;
            envelopes = &[];
            stored += newly;
            installed += done;
            unchecked = unchecked.max(waiting);
            let import = self
                .archive_imports
                .get_mut(&id)
                .expect("the import was found above");
            if import.held.insert(part.index()) {
                import.bytes += length;
            }
            let report = progress_of(&id, import);
            if report.missing_parts.is_empty() {
                self.archive_imports.remove(&id);
            }
            progress.get_or_insert(report);
        }
        let mut report = progress.expect("a matching import was found above");
        (report.stored, report.installed, report.unchecked) = (stored, installed, unchecked);
        Ok(report)
    }

    /// Opens a manifest's keys, keeps it for its parts, and installs the
    /// keys that envelopes already held check. A manifest that names a
    /// boundary is refused when this node holds cutovers of the source,
    /// applied or disputed, and none of them is that boundary; a manifest
    /// without one, or a node without a cutover of the source, accepts it,
    /// since each key is checked against the envelopes it opens.
    fn import_manifest(&mut self, bytes: &[u8]) -> crate::Result<HistoryImport> {
        let manifest = HistoryManifest::from_bytes(bytes, &self.registry)?;
        let source = manifest.source().clone();
        self.require_not_deleted(&source)?;
        if let Some(boundary) = manifest.boundary() {
            let mut known = self.cutovers.known(&source).peekable();
            if known.peek().is_some() && !known.any(|id| id == boundary) {
                return Err(airc_proto::Error::Invalid(
                    "the archive was exported under another cutover of the channel",
                )
                .into());
            }
        }
        let identity = self.archive_recipient(manifest.recipient())?;
        let secret = self
            .kem_secrets
            .get(&identity)
            .ok_or(crate::Error::UnknownIdentity)?;
        let mut keys = manifest.open_keys(secret, &self.registry)?;
        if let Some(replica) = self.channels.get(&source) {
            keys.retain(|(epoch, _)| replica.shares_archived_key(epoch));
        }
        let id = self.registry.get(source.suite())?.hash(&[bytes]);
        let (stored, installed, unchecked) =
            self.import_archived(&source, &identity, &[], &keys)?;
        let import = self
            .archive_imports
            .entry(id.clone())
            .or_insert_with(|| ArchiveImport {
                manifest,
                identity,
                keys,
                held: BTreeSet::new(),
                bytes: 0,
            });
        Ok(HistoryImport {
            stored,
            installed,
            unchecked,
            ..progress_of(&id, import)
        })
    }

    /// The local identity whose KEM key is `recipient`.
    fn archive_recipient(&self, recipient: &KemPublicKey) -> crate::Result<PublicKey> {
        self.locals
            .iter()
            .find(|(_, local)| local.kem_public == *recipient)
            .map(|(identity, _)| identity.clone())
            .ok_or(crate::Error::UnknownIdentity)
    }

    /// Stores `envelopes` of `source` and installs for `identity` each of
    /// `keys` that a held envelope checks. Returns the envelopes newly
    /// held, the epochs installed or completed, and the epochs no held
    /// envelope can check yet.
    fn import_archived(
        &mut self,
        source: &ChannelId,
        identity: &PublicKey,
        envelopes: &[Signed<airc_proto::Envelope>],
        keys: &[(MsgId, EpochKeys)],
    ) -> crate::Result<(usize, usize, usize)> {
        self.join(source);
        let before = self.held(source);
        for signed in envelopes {
            self.on_envelope(signed.clone(), Arrival::HistoryImport);
        }
        let stored = self.held(source).saturating_sub(before);
        let registry = self.registry.clone();
        let replica = self
            .channels
            .get_mut(source)
            .ok_or(crate::Error::UnknownChannel)?;
        let (mut installed, mut unchecked) = (0, 0);
        for (epoch, keys) in keys {
            if !replica.shares_archived_key(epoch) {
                continue;
            }
            let (install, wait) = checked(replica, epoch, keys, &registry);
            if let Some(keys) = install
                && replica.install_keys(identity, epoch, keys)
            {
                installed += 1;
            }
            unchecked += usize::from(wait);
        }
        let readable = replica.refresh_dirty(&self.kem_secrets, &registry);
        self.record_readable_streams(source, readable);
        self.absorb_history_around(source);
        Ok((stored, installed, unchecked))
    }
}
