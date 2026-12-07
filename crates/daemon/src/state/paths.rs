//! State directory resolution, file locations, and relocation.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{Error, io_at};

/// Locations of an identity's files.
#[derive(Clone, Debug)]
pub struct Paths {
    /// The state directory.
    pub dir: PathBuf,
    /// The directory of the settings files.
    settings: PathBuf,
}

impl Paths {
    /// A state directory that also holds its settings.
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        Self {
            settings: dir.clone(),
            dir,
        }
    }

    /// The directory given, or `$AIRC_STATE_DIR`, with the settings inside
    /// it. Otherwise the platform's directories:
    ///
    /// | | State | Settings |
    /// |---|---|---|
    /// | macOS | `~/Library/Application Support/airc` | the same |
    /// | Windows | `%APPDATA%\airc` | the same |
    /// | elsewhere | `$XDG_STATE_HOME/airc` | `$XDG_CONFIG_HOME/airc` |
    ///
    /// A state directory at the default location of earlier versions is
    /// moved to the platform's directory first.
    pub fn resolve(explicit: Option<PathBuf>) -> Result<Self, Error> {
        use etcetera::BaseStrategy;
        const NAME: &str = "airc";
        let env = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
        if let Some(dir) = explicit.or_else(|| env("AIRC_STATE_DIR").map(PathBuf::from)) {
            return Ok(Self::at(dir));
        }
        let Ok(native) = etcetera::base_strategy::choose_native_strategy() else {
            // No home directory is known.
            return Ok(Self::at("airc-state"));
        };
        let dir = native
            .state_dir()
            .unwrap_or_else(|| native.data_dir())
            .join(NAME);
        // Earlier versions followed XDG on every Unix.
        if let Ok(earlier) = etcetera::choose_base_strategy() {
            let earlier = earlier
                .state_dir()
                .unwrap_or_else(|| earlier.data_dir())
                .join(NAME);
            relocate(&earlier, &dir)?;
        }
        let settings = if cfg!(target_os = "macos") {
            // Application Support holds settings an application manages
            // itself; Preferences belongs to the defaults system.
            dir.clone()
        } else {
            native.config_dir().join(NAME)
        };
        Ok(Self { dir, settings })
    }

    /// `daemon.yaml`: the daemon's settings.
    pub fn settings(&self) -> PathBuf {
        self.settings.join("daemon.yaml")
    }

    /// `gui.yaml`: the desktop client's settings.
    pub fn gui_settings(&self) -> PathBuf {
        self.settings.join("gui.yaml")
    }

    /// `keys.json`.
    pub fn keys(&self) -> PathBuf {
        self.dir.join("keys.json")
    }

    /// `subs.json`.
    pub fn subs(&self) -> PathBuf {
        self.dir.join("subs.json")
    }

    /// `delegation`: the identity's delegation chain as a token.
    pub fn delegation(&self) -> PathBuf {
        self.dir.join("delegation")
    }

    /// `journal.db`.
    pub fn journal(&self) -> PathBuf {
        self.dir.join("journal.db")
    }

    /// `state.json`.
    pub fn saved(&self) -> PathBuf {
        self.dir.join("state.json")
    }

    /// `daemon.sock`.
    pub fn socket(&self) -> PathBuf {
        self.dir.join("daemon.sock")
    }

    /// `profile.json`.
    pub fn profile(&self) -> PathBuf {
        self.dir.join("profile.json")
    }
}

/// Moves the state directory `from` to `to` when `from` holds keys and
/// `to` holds nothing. A daemon serving `from` blocks the move: it would
/// keep its socket and journal at paths that no client looks up.
fn relocate(from: &Path, to: &Path) -> Result<(), Error> {
    let from_paths = Paths::at(from);
    if from == to || !from_paths.keys().is_file() {
        return Ok(());
    }
    let vacant = match fs::read_dir(to) {
        Ok(mut entries) => entries.next().is_none(),
        Err(e) => e.kind() == io::ErrorKind::NotFound,
    };
    if !vacant {
        return Ok(());
    }
    if crate::local::connect_blocking(&from_paths).is_ok() {
        return Err(Error::RelocationBlocked {
            from: from.to_owned(),
            to: to.to_owned(),
        });
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(io_at(parent))?;
    }
    // An empty directory at the destination would make the rename fail on
    // Windows.
    let _ = fs::remove_dir(to);
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        // Another process moved it first.
        Err(_) if !from.exists() && Paths::at(to).keys().is_file() => Ok(()),
        Err(source) => Err(Error::Io {
            path: from.to_owned(),
            source,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::super::Keys;
    use super::*;

    #[test]
    fn a_state_directory_moves_only_to_a_vacant_place() {
        let base = tempfile::tempdir().unwrap();
        let from = base.path().join("old/airc");
        let to = base.path().join("new/Application Support/airc");
        let create = |dir: &Path| {
            Keys::create(&Paths::at(dir), None).unwrap();
            Keys::public(&Paths::at(dir)).unwrap().identity
        };
        let identity = |dir: &Path| Keys::public(&Paths::at(dir)).unwrap().identity;

        // Nothing to move.
        relocate(&from, &to).unwrap();
        fs::create_dir_all(&from).unwrap();
        relocate(&from, &to).unwrap();
        assert!(from.exists() && !to.exists());

        // To a place that does not exist, with every file.
        let moved = create(&from);
        fs::write(from.join("state.json"), "{}").unwrap();
        relocate(&from, &to).unwrap();
        assert!(!from.exists());
        assert_eq!(identity(&to), moved);
        assert_eq!(fs::read_to_string(to.join("state.json")).unwrap(), "{}");
        relocate(&from, &to).unwrap();

        // To an empty directory.
        fs::rename(&to, &from).unwrap();
        fs::create_dir_all(&to).unwrap();
        relocate(&from, &to).unwrap();
        assert_eq!(identity(&to), moved);

        // Not over anything: both stay.
        let other = create(&from);
        relocate(&from, &to).unwrap();
        assert_eq!((identity(&from), identity(&to)), (other, moved));
        relocate(&to, &to).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_state_directory_stays_while_its_daemon_runs() {
        let base = tempfile::tempdir().unwrap();
        let (from, to) = (base.path().join("old"), base.path().join("new"));
        Keys::create(&Paths::at(&from), None).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(Paths::at(&from).socket()).unwrap();
        let error = relocate(&from, &to).unwrap_err();
        assert!(
            matches!(&error, Error::RelocationBlocked { from: a, to: b } if (a, b) == (&from, &to)),
            "{error}"
        );
        assert!(from.exists() && !to.exists());
        drop(listener);
        relocate(&from, &to).unwrap();
        assert!(!from.exists() && Paths::at(&to).keys().is_file());
    }
}
