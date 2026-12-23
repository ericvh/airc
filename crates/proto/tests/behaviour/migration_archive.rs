//! History archives in one file, and in a manifest with ordered parts.
use std::fmt;

use airc_crypto::suites::{Classic, PostQuantum};
use airc_crypto::{KemPublicKey, KemSecretKey, Registry, SeededEntropy, SuiteId};
use airc_proto::migration::{
    HistoryArchive, HistoryArchivePart, HistoryManifest, MigrationId, history_archive_version,
};
use airc_proto::{
    Body, Chain, ChannelId, Content, Envelope, EpochKeys, Error, MsgId, Sealed, Signed, Slot,
    limits,
};
use cucumber::{given, then, when};

use super::Protocol;
use super::migration::{digest, group};

pub(super) struct Case {
    source: ChannelId,
    keys: Vec<(MsgId, EpochKeys)>,
    entries: Vec<Signed<Envelope>>,
    recipient: (KemSecretKey, KemPublicKey),
    /// The archive or the manifest as the exporter wrote it.
    file: Vec<u8>,
    parts: Vec<Vec<u8>>,
    archive: Option<HistoryArchive>,
    manifest: Option<HistoryManifest>,
}

/// Leaves out the epoch keys and the secret key of the recipient.
impl fmt::Debug for Case {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output
            .debug_struct("Archive")
            .field("source", &self.source)
            .field("parts", &self.parts.len())
            .finish_non_exhaustive()
    }
}

fn entropy(label: &str) -> SeededEntropy {
    SeededEntropy::new(format!("history archive {label}").as_bytes())
}

fn kem(id: SuiteId, name: &str) -> (KemSecretKey, KemPublicKey) {
    let registry = Registry::default();
    let suite = registry.get(id).unwrap();
    suite.kem_keygen(&mut entropy(name)).unwrap()
}

/// The first entry of the author `name` in `source`: a chat sealed under
/// the epoch key.
fn entry(source: &ChannelId, name: &str, keys: &[(MsgId, EpochKeys)]) -> Signed<Envelope> {
    let registry = Registry::default();
    let suite = registry.get(Classic::ID).unwrap();
    let (secret, author) = suite.sig_keygen(&mut entropy(name)).unwrap();
    let (epoch, keys) = &keys[0];
    let body = Body::Chat {
        content: Content::text("kept"),
        reply_to: None,
    };
    let slot = Slot {
        channel: source,
        author: &author,
        seq: 0,
    };
    let sealed = Sealed::seal(slot, Chain::Content, epoch, keys, &body, &registry).unwrap();
    let body = Body::Sealed(sealed);
    let mut envelope = Envelope::new(source.clone(), author.clone(), 0, None, body);
    envelope.auth = vec![epoch.clone()];
    envelope.seal(&secret, &registry).unwrap()
}

impl Case {
    fn new(recipient: SuiteId, entries: usize) -> Self {
        let source = group(Classic::ID, "archived source");
        let epoch = MsgId(digest(Classic::ID, "first epoch"));
        let registry = Registry::default();
        let key = EpochKeys::generate(Classic::ID, &registry, &mut entropy("epoch")).unwrap();
        let keys = vec![(epoch, key)];
        Self {
            entries: (0..entries)
                .map(|index| entry(&source, &format!("author {index}"), &keys))
                .collect(),
            source,
            keys,
            recipient: kem(recipient, "recipient"),
            file: Vec::new(),
            parts: Vec::new(),
            archive: None,
            manifest: None,
        }
    }

    fn seal(
        &self,
        keys: &[(MsgId, EpochKeys)],
        entries: Vec<Signed<Envelope>>,
    ) -> Result<HistoryArchive, Error> {
        HistoryArchive::seal(
            self.source.clone(),
            &self.recipient.1,
            keys,
            entries,
            &Registry::default(),
            &mut entropy("sealing"),
        )
    }

    fn split(&mut self) {
        // The smallest part size that an exporter can ask for.
        let size = limits::MIN_HISTORY_ARCHIVE_PART_BYTES;
        let entries = self.entries.clone();
        self.parts = HistoryArchivePart::split(&self.source, entries, size, &Registry::default())
            .unwrap()
            .iter()
            .map(|part| part.to_bytes().unwrap())
            .collect();
        assert!(self.parts.len() > 1, "the entries need more than one part");
    }

    fn seal_manifest(
        &self,
        boundary: Option<MigrationId>,
        parts: &[Vec<u8>],
    ) -> Result<HistoryManifest, Error> {
        HistoryManifest::seal(
            self.source.clone(),
            boundary,
            &self.recipient.1,
            &self.keys,
            parts,
            &Registry::default(),
            &mut entropy("sealing"),
        )
    }

    /// Opens the epoch keys of the file that the replica read.
    fn open(&self, secret: &KemSecretKey) -> Result<Vec<(MsgId, EpochKeys)>, Error> {
        let registry = Registry::default();
        match (&self.archive, &self.manifest) {
            (Some(archive), None) => archive.open_keys(secret, &registry),
            (None, Some(manifest)) => manifest.open_keys(secret, &registry),
            _ => panic!("read one archive or one manifest first"),
        }
    }
}

/// An archive, a manifest and its first part, for the file formats.
pub(super) fn samples() -> (HistoryArchive, HistoryManifest, HistoryArchivePart) {
    let mut case = Case::new(PostQuantum::ID, 6);
    case.split();
    (
        case.seal(&case.keys, case.entries.clone()).unwrap(),
        case.seal_manifest(Some(cutover()), &case.parts).unwrap(),
        HistoryArchivePart::from_bytes(&case.parts[0], &Registry::default()).unwrap(),
    )
}

fn cutover() -> MigrationId {
    MigrationId(digest(Classic::ID, "cutover"))
}

fn case(world: &mut Protocol) -> &mut Case {
    world.archive.as_mut().expect("export an archive first")
}

#[given(
    "an exporter seals an epoch key and 1 entry of a classic group to a post-quantum recipient"
)]
fn export(world: &mut Protocol) {
    let mut case = Case::new(PostQuantum::ID, 1);
    let archive = case.seal(&case.keys, case.entries.clone()).unwrap();
    case.file = archive.to_bytes().unwrap();
    case.archive = Some(archive);
    world.archive = Some(Box::new(case));
}

#[when("a replica reads the archive file")]
fn read_archive(world: &mut Protocol) {
    let case = case(world);
    case.archive = Some(HistoryArchive::from_bytes(&case.file, &Registry::default()).unwrap());
}

#[then(regex = r"^the file has archive version (\d+)$")]
fn archive_version(world: &mut Protocol, version: u8) {
    assert_eq!(history_archive_version(&case(world).file), Some(version));
}

#[then("the archive names the group and the recipient")]
fn archive_names(world: &mut Protocol) {
    let case = case(world);
    let archive = case.archive.as_ref().unwrap();
    assert_eq!(archive.source(), &case.source);
    assert_eq!(archive.recipient(), &case.recipient.1);
}

#[then("the archive holds the exported entries")]
fn archive_entries(world: &mut Protocol) {
    let case = case(world);
    assert_eq!(case.archive.as_ref().unwrap().envelopes(), case.entries);
}

#[then("the recipient opens the exported epoch key")]
fn recipient_opens(world: &mut Protocol) {
    let case = case(world);
    let opened = case.open(&case.recipient.0).unwrap();
    assert!(opened == case.keys, "the opened epoch keys are different");
}

#[then("another KEM key does not open the epoch key")]
fn stranger_opens(world: &mut Protocol) {
    let (secret, _) = kem(PostQuantum::ID, "stranger");
    let refusal = case(world).open(&secret).err();
    assert_eq!(refusal, Some(Error::Crypto(airc_crypto::Error::Decrypt)));
}

#[then("the archive file does not contain the epoch key")]
fn sealed_key(world: &mut Protocol) {
    let case = case(world);
    let (_, keys) = &case.keys[0];
    let content = keys.content.as_ref().unwrap();
    for key in [&keys.control[..], &content[..]] {
        assert!(!case.file.windows(key.len()).any(|window| window == key));
    }
}

#[when(
    regex = r"^the exporter seals an archive with (an entry of another group|the same epoch two times|a key of 3 bytes)$"
)]
fn invalid_export(world: &mut Protocol, content: String) {
    let case = case(world);
    let (mut keys, mut entries) = (case.keys.clone(), Vec::new());
    match content.as_str() {
        "an entry of another group" => {
            let other = group(Classic::ID, "other source");
            entries.push(entry(&other, "author 0", &case.keys));
        }
        "the same epoch two times" => keys.push(keys[0].clone()),
        "a key of 3 bytes" => keys[0].1 = EpochKeys::new(vec![0; 3], None),
        _ => unreachable!("known archive content"),
    }
    world.outcome = Some(case.seal(&keys, entries).map(drop));
}

#[when("a replica reads the archive with a changed entry signature")]
fn changed_signature(world: &mut Protocol) {
    let case = case(world);
    // The signature of the last entry ends the file.
    let mut bytes = case.file.clone();
    let signature = &case.entries.last().unwrap().signature().bytes;
    assert!(bytes.ends_with(signature));
    *bytes.last_mut().unwrap() ^= 1;
    world.outcome = Some(HistoryArchive::from_bytes(&bytes, &Registry::default()).map(drop));
}

#[when("a replica reads a history archive of 1 more than the most bytes")]
fn oversized_archive(world: &mut Protocol) {
    let bytes = vec![1; limits::MAX_HISTORY_ARCHIVE_BYTES + 1];
    world.outcome = Some(HistoryArchive::from_bytes(&bytes, &Registry::default()).map(drop));
}

#[given(regex = r"^an exporter splits (\d+) entries of a classic group into parts$")]
fn split(world: &mut Protocol, entries: usize) {
    let mut case = Case::new(Classic::ID, entries);
    case.split();
    world.archive = Some(Box::new(case));
}

#[given("the exporter seals an epoch key and a cutover in the manifest of the parts")]
fn export_manifest(world: &mut Protocol) {
    let case = case(world);
    let manifest = case.seal_manifest(Some(cutover()), &case.parts).unwrap();
    case.file = manifest.to_bytes().unwrap();
}

#[when("a replica reads the manifest file")]
fn read_manifest(world: &mut Protocol) {
    let case = case(world);
    let manifest = HistoryManifest::from_bytes(&case.file, &Registry::default()).unwrap();
    case.manifest = Some(manifest);
}

#[then("the manifest names the cutover and the total size of the parts")]
fn manifest_names(world: &mut Protocol) {
    let case = case(world);
    let manifest = case.manifest.as_ref().unwrap();
    assert_eq!(manifest.source(), &case.source);
    assert_eq!(manifest.boundary(), Some(&cutover()));
    let total: usize = case.parts.iter().map(Vec::len).sum();
    assert_eq!(manifest.total(), total as u64);
}

#[then("the manifest accepts each part at its index")]
fn part_indices(world: &mut Protocol) {
    let case = case(world);
    let manifest = case.manifest.as_ref().unwrap();
    assert_eq!(manifest.parts().len(), case.parts.len());
    for (index, bytes) in case.parts.iter().enumerate() {
        let part = manifest.check_part(bytes, &Registry::default()).unwrap();
        assert_eq!(part.index(), index);
    }
}

#[then("the parts hold the exported entries in order")]
fn part_entries(world: &mut Protocol) {
    let case = case(world);
    let mut carried = Vec::new();
    for bytes in &case.parts {
        let part = HistoryArchivePart::from_bytes(bytes, &Registry::default()).unwrap();
        carried.extend(part.envelopes().iter().cloned());
    }
    assert_eq!(carried, case.entries);
}

#[when(
    regex = r"^a replica checks (the first part against a manifest of the first part|the second part against a manifest of the first part|a first part with other entries)$"
)]
fn check_part(world: &mut Protocol, which: String) {
    let case = case(world);
    let registry = Registry::default();
    let manifest = case.seal_manifest(None, &case.parts[..1]).unwrap();
    let part = match which.as_str() {
        "the first part against a manifest of the first part" => case.parts[0].clone(),
        "the second part against a manifest of the first part" => case.parts[1].clone(),
        "a first part with other entries" => {
            // Valid entries of the same source, in a part of the same index.
            let others = vec![entry(&case.source, "another author", &case.keys)];
            let size = limits::MIN_HISTORY_ARCHIVE_PART_BYTES;
            let parts = HistoryArchivePart::split(&case.source, others, size, &registry).unwrap();
            assert_eq!(parts[0].index(), 0);
            parts[0].to_bytes().unwrap()
        }
        _ => unreachable!("known archive part"),
    };
    world.outcome = Some(manifest.check_part(&part, &registry).map(drop));
}

#[when("the exporter seals a manifest with no parts")]
fn no_parts(world: &mut Protocol) {
    world.outcome = Some(case(world).seal_manifest(None, &[]).map(drop));
}

#[when(
    regex = r"^a replica reads (the manifest as a single archive|a single archive as a manifest)$"
)]
fn other_format(world: &mut Protocol, file: String) {
    let case = case(world);
    let registry = Registry::default();
    let result = if file == "the manifest as a single archive" {
        HistoryArchive::from_bytes(&case.file, &registry).map(drop)
    } else {
        let archive = case.seal(&case.keys, case.entries.clone()).unwrap();
        HistoryManifest::from_bytes(&archive.to_bytes().unwrap(), &registry).map(drop)
    };
    world.outcome = Some(result);
}
