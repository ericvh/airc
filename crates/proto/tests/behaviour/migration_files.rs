//! The version byte and the canonical form of each migration file.
use std::fmt;

use airc_crypto::Registry;
use airc_proto::Error;
use airc_proto::migration::{
    HistoryArchive, HistoryArchivePart, HistoryManifest, MigrationBootstrap, MigrationCertificate,
    MigrationHistory, MigrationPolicy, MigrationProposal, MigrationRoster, MigrationVote,
};
use airc_proto::owner::{OwnerEndorsement, OwnerStatement};
use cucumber::{given, then, when};

use super::{Protocol, migration, migration_archive, migration_evidence, owner_statement};

type Reader = Box<dyn Fn(&[u8]) -> Result<bool, Error>>;

/// A file and its reader, which tells if it read the original contents.
pub(super) struct File {
    bytes: Vec<u8>,
    read: Reader,
    original: bool,
}

impl fmt::Debug for File {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output
            .debug_struct("File")
            .field("bytes", &self.bytes.len())
            .finish_non_exhaustive()
    }
}

fn file<T: PartialEq + 'static>(
    original: T,
    write: impl Fn(&T) -> Result<Vec<u8>, Error>,
    read: impl Fn(&[u8]) -> Result<T, Error> + 'static,
) -> File {
    File {
        bytes: write(&original).unwrap(),
        read: Box::new(move |bytes| Ok(read(bytes)? == original)),
        original: false,
    }
}

/// [`file`] for a reader that takes the suite registry.
fn checked<T: PartialEq + 'static>(
    original: T,
    write: impl Fn(&T) -> Result<Vec<u8>, Error>,
    read: impl Fn(&[u8], &Registry) -> Result<T, Error> + 'static,
) -> File {
    file(original, write, move |bytes| {
        read(bytes, &Registry::default())
    })
}

#[given(regex = r#"^a file of type "([^"]+)"$"#)]
fn prepare(world: &mut Protocol, kind: String) {
    let case = migration::approved();
    let vote = || case.votes(&case.proposal, "Alice, Bob and Charlie");
    world.file = Some(match kind.as_str() {
        "migration policy" => checked(
            case.policy,
            MigrationPolicy::to_bytes,
            MigrationPolicy::from_bytes,
        ),
        "migration proposal" => checked(
            case.proposal,
            |proposal| proposal.to_bytes(&Registry::default()),
            MigrationProposal::from_bytes,
        ),
        "migration vote" => file(
            vote().remove(0),
            MigrationVote::to_bytes,
            MigrationVote::from_bytes,
        ),
        "migration certificate" => file(
            MigrationCertificate::new(case.proposal.clone(), vote()).unwrap(),
            MigrationCertificate::to_bytes,
            MigrationCertificate::from_bytes,
        ),
        "migration bootstrap" => file(
            case.bootstrap(),
            MigrationBootstrap::to_bytes,
            MigrationBootstrap::from_bytes,
        ),
        "migration history" => checked(
            migration_evidence::history(&["Alice", "Bob"]),
            MigrationHistory::to_bytes,
            MigrationHistory::from_bytes,
        ),
        "migration roster" => checked(
            migration_evidence::roster(),
            MigrationRoster::to_bytes,
            MigrationRoster::from_bytes,
        ),
        "history archive" => checked(
            migration_archive::samples().0,
            HistoryArchive::to_bytes,
            HistoryArchive::from_bytes,
        ),
        "history archive manifest" => checked(
            migration_archive::samples().1,
            HistoryManifest::to_bytes,
            HistoryManifest::from_bytes,
        ),
        "history archive part" => checked(
            migration_archive::samples().2,
            HistoryArchivePart::to_bytes,
            HistoryArchivePart::from_bytes,
        ),
        "owner statement file" => checked(
            owner_statement::samples().0,
            OwnerStatement::to_bytes,
            OwnerStatement::from_bytes,
        ),
        "owner endorsement" => file(
            owner_statement::samples().1,
            OwnerEndorsement::to_bytes,
            OwnerEndorsement::from_bytes,
        ),
        _ => panic!("unknown file type {kind:?}"),
    });
}

#[then(regex = r"^the file has format version (\d+)$")]
fn format_version(world: &mut Protocol, version: u8) {
    assert_eq!(world.file.as_ref().unwrap().bytes[0], version);
}

#[when(
    regex = r"^a replica reads (the file|the file with a byte added|the file as the next version|the file as version 0|an empty file)$"
)]
fn read(world: &mut Protocol, change: String) {
    let file = world.file.as_mut().unwrap();
    let mut bytes = file.bytes.clone();
    match change.as_str() {
        "the file" => {}
        "the file with a byte added" => bytes.push(0),
        "the file as the next version" => bytes[0] += 1,
        "the file as version 0" => bytes[0] = 0,
        "an empty file" => bytes.clear(),
        _ => unreachable!("known file change"),
    }
    let result = (file.read)(&bytes);
    file.original = result == Ok(true);
    world.outcome = Some(result.map(drop));
}

#[then("the replica has the original contents")]
fn original(world: &mut Protocol) {
    assert_eq!(world.outcome(), &Ok(()));
    assert!(world.file.as_ref().unwrap().original);
}
