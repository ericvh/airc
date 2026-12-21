//! The storage ceiling (ADR 0007): how much the journal may hold before the
//! mailbox refuses new entries, and the status file that reports it.

use std::fs;
use std::io;

use airc_state::Paths;
use serde::{Deserialize, Serialize};

use crate::Error;

/// Journal bytes, with the write-ahead log, at which a mailbox stops
/// storing new entries unless `--max-storage` says otherwise: 4 GiB.
pub const DEFAULT_MAX_STORAGE: u64 = 4 << 30;

/// The status file of a mailbox state directory.
pub(crate) const STATUS_FILE: &str = "mailbox-status.json";

/// Format version of [`STATUS_FILE`].
const STATUS_VERSION: u32 = 1;

/// What the running mailbox last wrote to [`STATUS_FILE`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Recorded {
    /// [`STATUS_VERSION`].
    pub(crate) version: u32,
    /// The ceiling the mailbox runs with, in bytes.
    pub(crate) max_storage_bytes: u64,
    /// Since when, in Unix milliseconds, new entries are refused; none
    /// while the mailbox stores them.
    pub(crate) stalled_since_ms: Option<u64>,
}

impl Recorded {
    /// Reads the status file; `None` if there is none. A file of a newer
    /// version is refused.
    pub(crate) fn read(paths: &Paths) -> Result<Option<Self>, Error> {
        let path = paths.dir.join(STATUS_FILE);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let recorded: Self = serde_json::from_slice(&bytes).map_err(|_| Error::Status)?;
        if recorded.version != STATUS_VERSION {
            return Err(Error::Status);
        }
        Ok(Some(recorded))
    }

    fn write(&self, paths: &Paths) -> Result<(), Error> {
        let bytes = serde_json::to_vec(self).map_err(|_| Error::Status)?;
        airc_state::replace(&paths.dir.join(STATUS_FILE), &bytes)?;
        Ok(())
    }
}

/// Bytes the journal holds: the database and its write-ahead log.
pub(crate) fn used(paths: &Paths) -> u64 {
    let journal = paths.journal();
    let mut wal = journal.clone().into_os_string();
    wal.push("-wal");
    [journal, wal.into()]
        .iter()
        .filter_map(|path| fs::metadata(path).ok())
        .map(|metadata| metadata.len())
        .sum()
}

/// Whether the mailbox stores new entries, by the journal's size against
/// the ceiling. New entries are refused from the time the journal holds
/// the ceiling until it holds less than nine tenths of it.
pub(crate) struct Ceiling {
    max: u64,
    stalled_since_ms: Option<u64>,
}

impl Ceiling {
    /// Starts storing, and records the ceiling in the status file.
    pub(crate) fn new(paths: &Paths, max: u64) -> Result<Self, Error> {
        let ceiling = Self {
            max,
            stalled_since_ms: None,
        };
        ceiling.record(paths)?;
        Ok(ceiling)
    }

    /// Whether new entries are refused.
    pub(crate) fn stalled(&self) -> bool {
        self.stalled_since_ms.is_some()
    }

    /// Measures the journal at `now_ms` and changes state at the ceiling or
    /// below nine tenths of it, logging and recording each change.
    pub(crate) fn check(&mut self, paths: &Paths, now_ms: u64) -> Result<u64, Error> {
        let used = used(paths);
        let stalled = if self.stalled() {
            used.saturating_mul(10) >= self.max.saturating_mul(9)
        } else {
            used >= self.max
        };
        if stalled == self.stalled() {
            return Ok(used);
        }
        if stalled {
            tracing::warn!(
                used,
                max = self.max,
                "mailbox storage reached its ceiling; new entries are refused, held ones are \
                 still served"
            );
            self.stalled_since_ms = Some(now_ms);
        } else {
            tracing::warn!(
                used,
                max = self.max,
                "mailbox storage is below its ceiling again; new entries are stored"
            );
            self.stalled_since_ms = None;
        }
        self.record(paths)?;
        Ok(used)
    }

    pub(crate) fn snapshot(
        &self,
        bytes: u64,
        last_commit: Option<u64>,
    ) -> crate::metrics::Snapshot {
        crate::metrics::Snapshot {
            bytes,
            limit: self.max,
            stalled_since: self.stalled_since_ms,
            last_commit,
        }
    }

    fn record(&self, paths: &Paths) -> Result<(), Error> {
        Recorded {
            version: STATUS_VERSION,
            max_storage_bytes: self.max,
            stalled_since_ms: self.stalled_since_ms,
        }
        .write(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ceiling_stalls_at_the_maximum_and_resumes_below_nine_tenths() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path());
        fs::write(paths.journal(), vec![0; 1_000]).unwrap();
        let mut ceiling = Ceiling::new(&paths, 1_000).unwrap();
        assert!(!ceiling.stalled());
        ceiling.check(&paths, 5).unwrap();
        assert!(ceiling.stalled());
        let recorded = Recorded::read(&paths).unwrap().unwrap();
        assert_eq!(recorded.stalled_since_ms, Some(5));
        assert_eq!(recorded.max_storage_bytes, 1_000);
        fs::write(paths.journal(), vec![0; 950]).unwrap();
        ceiling.check(&paths, 6).unwrap();
        assert!(ceiling.stalled(), "950 bytes is above nine tenths");
        fs::write(paths.journal(), vec![0; 899]).unwrap();
        ceiling.check(&paths, 7).unwrap();
        assert!(!ceiling.stalled());
        assert_eq!(
            Recorded::read(&paths).unwrap().unwrap().stalled_since_ms,
            None
        );
    }

    #[test]
    fn a_status_file_of_another_version_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path());
        assert_eq!(Recorded::read(&paths).unwrap(), None);
        fs::write(
            dir.path().join(STATUS_FILE),
            br#"{"version":2,"max_storage_bytes":1,"stalled_since_ms":null}"#,
        )
        .unwrap();
        assert!(matches!(Recorded::read(&paths), Err(Error::Status)));
    }
}
