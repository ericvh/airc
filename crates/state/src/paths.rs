//! State directory resolution, file locations, and relocation.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{Error, io_at};

/// The name of the state directory under the platform's base directory.
pub const DIRECTORY: &str = "airc";

/// The file name of the daemon's local API socket in a state directory.
pub const SOCKET: &str = "daemon.sock";

/// A base directory that holds the default state directory on a Unix host,
/// relative to the home directory unless an environment variable names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnixBase {
    /// The environment variable that names the base directory when set and
    /// not empty.
    pub variable: Option<&'static str>,
    /// The base directory relative to `$HOME` otherwise.
    pub home: &'static str,
}

/// The base directories of the default state directory on Unix hosts: macOS
/// (`~/Library/Application Support`), then the XDG state directory of other
/// Unix systems. [`Paths::resolve`] uses the one of the platform it runs on;
/// a client looking on a remote host of unknown platform tries each.
pub const UNIX_BASES: [UnixBase; 2] = [
    UnixBase {
        variable: None,
        home: "Library/Application Support",
    },
    UnixBase {
        variable: Some("XDG_STATE_HOME"),
        home: ".local/state",
    },
];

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
        const NAME: &str = DIRECTORY;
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

    /// `signing.json`: where the journal last ran and the highest own
    /// positions recorded outside it, for the signing hold (ADR 0037).
    pub fn signing(&self) -> PathBuf {
        self.dir.join("signing.json")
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
        self.dir.join(SOCKET)
    }

    /// `profile.json`.
    pub fn profile(&self) -> PathBuf {
        self.dir.join("profile.json")
    }

    /// `history`: the history archives this daemon imported, which it
    /// imports again on start.
    pub fn history_archives(&self) -> PathBuf {
        self.dir.join("history")
    }
}

/// Whether a daemon serves the state directory: on Unix, whether its socket
/// accepts a connection; elsewhere, whether its daemon lock is held.
fn serving(paths: &Paths) -> bool {
    #[cfg(unix)]
    return std::os::unix::net::UnixStream::connect(paths.socket()).is_ok();
    #[cfg(not(unix))]
    return crate::upgrade::open_lock(&paths.dir.join("daemon.lock"))
        .is_ok_and(|lock| lock.try_lock().is_err());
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
    if serving(&from_paths) {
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
    use super::*;

    /// The platform's base directory is the one [`UNIX_BASES`] names for it.
    #[cfg(all(unix, not(target_os = "android")))]
    #[test]
    fn the_unix_bases_name_the_platform_state_base() {
        use etcetera::BaseStrategy;
        let native = etcetera::base_strategy::choose_native_strategy().unwrap();
        let base = native.state_dir().unwrap_or_else(|| native.data_dir());
        let home = etcetera::home_dir().unwrap();
        let expected = UNIX_BASES[if cfg!(target_os = "macos") { 0 } else { 1 }];
        let from_variable = expected
            .variable
            .and_then(std::env::var_os)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .filter(|path| path.is_absolute());
        assert_eq!(
            base,
            from_variable.unwrap_or_else(|| home.join(expected.home))
        );
    }

    /// Writes a key file of distinct content: what moves with the directory.
    fn create_keys(dir: &Path) -> String {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let content = format!(
            "keys {}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        crate::create_state_dir(dir).unwrap();
        fs::write(Paths::at(dir).keys(), &content).unwrap();
        content
    }

    #[test]
    fn a_state_directory_moves_only_to_a_vacant_place() {
        let base = tempfile::tempdir().unwrap();
        let from = base.path().join("old/airc");
        let to = base.path().join("new/Application Support/airc");
        let create = |dir: &Path| create_keys(dir);
        let identity = |dir: &Path| fs::read_to_string(Paths::at(dir).keys()).unwrap();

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
        create_keys(&from);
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
