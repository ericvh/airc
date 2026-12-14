//! Settings files: YAML that the user edits and a program reads at start.
//!
//! A file carries the version of its format in `version` and is refused
//! when the version or a key is not one this build knows. A missing file
//! stands for the defaults.
//!
//! [`inspect`] reads without writing. [`open`] upgrades an older file after
//! validation and keeps its original bytes beside it.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{self as state, Error, Paths, io_at};

mod daemon;
pub mod desktop;

pub use daemon::{Daemon, RelayFlags, is_relay_url};
/// The YAML values an [`Upgrade`] step rewrites.
pub use serde_yaml_ng::{Mapping, Value};

/// [`Error::Settings`]: the file at `path` does not hold the settings of
/// this version, for `reason`.
pub fn refused(path: &Path, reason: impl ToString) -> Error {
    Error::Settings {
        path: path.to_owned(),
        reason: reason.to_string(),
    }
}

/// A settings file of a state directory: its schema, its versions, and
/// where it is.
pub trait SettingsFile: Serialize + DeserializeOwned + Default {
    /// The version this build writes.
    const VERSION: u32;
    /// One step per earlier version this build reads, ending with the step
    /// from `VERSION - 1`.
    const UPGRADES: &'static [Upgrade];

    /// The file in `paths`.
    fn path(paths: &Paths) -> PathBuf;

    /// The version these settings state.
    fn version(&self) -> u32;

    /// Why the settings cannot be combined, if they cannot.
    fn check(&self) -> Result<(), &'static str> {
        Ok(())
    }

    /// Reads and checks the file without writing it. An absent file gives
    /// the defaults.
    fn load(paths: &Paths) -> Result<Self, Error> {
        let path = Self::path(paths);
        let settings: Self = inspect(&path, Self::VERSION, Self::UPGRADES)?;
        settings.check().map_err(|reason| refused(&path, reason))?;
        Ok(settings)
    }

    /// Opens the file for use, upgrading an older version after the check
    /// and keeping its original bytes beside it.
    fn open(paths: &Paths) -> Result<Self, Error> {
        open(
            &Self::path(paths),
            Self::VERSION,
            Self::UPGRADES,
            |settings: &Self| settings.check(),
        )
    }

    /// Saves checked settings of the current version without replacing a
    /// file from a newer build.
    fn save(&self, paths: &Paths) -> Result<(), Error> {
        let path = Self::path(paths);
        self.check().map_err(|reason| refused(&path, reason))?;
        if self.version() != Self::VERSION {
            return Err(refused(
                &path,
                "only the current settings version can be written",
            ));
        }
        save(&path, Self::VERSION, Self::UPGRADES, self)
    }

    /// Reads, edits, and checks the settings under one lock, without
    /// overwriting changes to fields `edit` leaves alone. An unchanged
    /// value is kept byte for byte.
    fn update(paths: &Paths, edit: impl FnOnce(&mut Self)) -> Result<(), Error> {
        edit_settings(
            &Self::path(paths),
            Self::VERSION,
            Self::UPGRADES,
            |settings: &mut Self| {
                edit(settings);
                settings.check()
            },
        )
        .map(drop)
    }
}

/// A step that turns the keys of one version of a file into those of the
/// next. `version` is set by the caller.
pub type Upgrade = fn(&mut serde_yaml_ng::Mapping);

struct Document {
    text: String,
    value: serde_yaml_ng::Value,
    version: u32,
}

fn oldest(version: u32, upgrades: &[Upgrade]) -> u32 {
    version.saturating_sub(upgrades.len().try_into().unwrap_or(u32::MAX))
}

fn read(path: &Path, version: u32, upgrades: &[Upgrade]) -> Result<Option<Document>, Error> {
    match fs::read_to_string(path) {
        Ok(text) => document(path, version, upgrades, text).map(Some),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(io_at(path)(source)),
    }
}

fn document(
    path: &Path,
    version: u32,
    upgrades: &[Upgrade],
    text: String,
) -> Result<Document, Error> {
    let value: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(&text).map_err(|e| refused(path, e))?;
    let found = value
        .get("version")
        .and_then(serde_yaml_ng::Value::as_u64)
        .ok_or_else(|| refused(path, format!("'version: {version}' is missing")))?;
    if found > u64::from(version) {
        return Err(Error::NewerVersion {
            path: path.to_owned(),
            found: u32::try_from(found).unwrap_or(u32::MAX),
            supported: version,
        });
    }
    let found = found as u32;
    let oldest = oldest(version, upgrades);
    if found < oldest {
        let supported = if oldest == version {
            format!("version {version}")
        } else {
            format!("versions {oldest} to {version}")
        };
        return Err(refused(
            path,
            format!("version {found} is not supported; this build reads {supported}"),
        ));
    }
    Ok(Document {
        text,
        value,
        version: found,
    })
}

fn decode<T: DeserializeOwned + Default>(
    path: &Path,
    file: Option<&Document>,
    version: u32,
    upgrades: &[Upgrade],
) -> Result<T, Error> {
    let Some(file) = file else {
        return Ok(T::default());
    };
    if file.version == version {
        // Reading the text again gives errors that name the line.
        return serde_yaml_ng::from_str(&file.text).map_err(|e| refused(path, e));
    }
    let serde_yaml_ng::Value::Mapping(mut keys) = file.value.clone() else {
        return Err(refused(path, "the file is not a mapping of keys"));
    };
    let remaining = &upgrades[(file.version - oldest(version, upgrades)) as usize..];
    for (from, upgrade) in (file.version..version).zip(remaining) {
        upgrade(&mut keys);
        keys.insert("version".into(), (from + 1).into());
    }
    serde_yaml_ng::from_value(serde_yaml_ng::Value::Mapping(keys)).map_err(|e| refused(path, e))
}

/// Reads settings without writing. `upgrades` ends with the step from
/// `version - 1` to `version`. No file gives the defaults.
pub fn inspect<T: DeserializeOwned + Default>(
    path: &Path,
    version: u32,
    upgrades: &[Upgrade],
) -> Result<T, Error> {
    let file = read(path, version, upgrades)?;
    decode(path, file.as_ref(), version, upgrades)
}

/// As [`inspect`], refusing a file of more than `max_bytes` bytes.
pub fn inspect_bounded<T: DeserializeOwned + Default>(
    path: &Path,
    version: u32,
    upgrades: &[Upgrade],
    max_bytes: u64,
) -> Result<T, Error> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
        Err(source) => return Err(io_at(path)(source)),
    };
    let mut bytes = Vec::new();
    file.take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(io_at(path))?;
    if bytes.len() as u64 > max_bytes {
        return Err(refused(path, format!("file exceeds {max_bytes} bytes")));
    }
    let text = String::from_utf8(bytes).map_err(|error| refused(path, error))?;
    let file = document(path, version, upgrades, text)?;
    decode(path, Some(&file), version, upgrades)
}

/// Reads and validates settings. An older file is upgraded and its original
/// bytes are backed up. A current or missing file is unchanged.
pub fn open<T: DeserializeOwned + Default + Serialize>(
    path: &Path,
    version: u32,
    upgrades: &[Upgrade],
    validate: impl FnOnce(&T) -> Result<(), &'static str>,
) -> Result<T, Error> {
    let mut file = read(path, version, upgrades)?;
    let _lock = if file.as_ref().is_some_and(|file| file.version < version) {
        let lock = write_lock(path)?;
        file = read(path, version, upgrades)?;
        Some(lock)
    } else {
        None
    };
    let settings = decode(path, file.as_ref(), version, upgrades)?;
    validate(&settings).map_err(|reason| refused(path, reason))?;
    if file.as_ref().is_some_and(|file| file.version < version) {
        write(path, version, file, &encode(path, &settings)?)?;
    }
    Ok(settings)
}

fn lock_path(path: &Path) -> Result<PathBuf, Error> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(parent) = parent {
        fs::create_dir_all(parent).map_err(io_at(parent))?;
    }
    let mut lock = path.as_os_str().to_owned();
    lock.push(".lock");
    Ok(lock.into())
}

fn write_lock(path: &Path) -> Result<fs::File, Error> {
    state::upgrade::lock(&lock_path(path)?)
}

fn try_write_lock(path: &Path) -> Result<fs::File, Error> {
    let path = lock_path(path)?;
    let lock = state::upgrade::open_lock(&path).map_err(io_at(&path))?;
    lock.try_lock().map_err(|error| {
        let error = match error {
            fs::TryLockError::WouldBlock => io::ErrorKind::WouldBlock.into(),
            fs::TryLockError::Error(error) => error,
        };
        io_at(&path)(error)
    })?;
    Ok(lock)
}

fn encode(path: &Path, settings: &impl Serialize) -> Result<String, Error> {
    serde_yaml_ng::to_string(settings).map_err(|e| refused(path, e))
}

fn write(path: &Path, version: u32, file: Option<Document>, text: &str) -> Result<(), Error> {
    if let Some(file) = file.filter(|file| file.version < version) {
        state::upgrade::replace_upgraded(path, file.version, file.text.as_bytes(), text.as_bytes())
    } else {
        state::replace(path, text.as_bytes())
    }
}

/// Saves current settings. Keeps the original bytes of an older file and
/// refuses a newer file, even if it appeared after the settings were loaded.
pub fn save(
    path: &Path,
    version: u32,
    upgrades: &[Upgrade],
    settings: &impl Serialize,
) -> Result<(), Error> {
    let _lock = write_lock(path)?;
    let file = read(path, version, upgrades)?;
    write(path, version, file, &encode(path, settings)?)
}

/// Reads and changes settings under the same lock. An unchanged value is
/// kept byte for byte.
pub fn update<T: DeserializeOwned + Default + Serialize>(
    path: &Path,
    version: u32,
    upgrades: &[Upgrade],
    edit: impl FnOnce(&mut T),
) -> Result<(), Error> {
    edit_settings(path, version, upgrades, |settings| {
        edit(settings);
        Ok(())
    })
    .map(drop)
}

pub(crate) fn edit_settings<T: DeserializeOwned + Default + Serialize>(
    path: &Path,
    version: u32,
    upgrades: &[Upgrade],
    edit: impl FnOnce(&mut T) -> Result<(), &'static str>,
) -> Result<T, Error> {
    let _lock = write_lock(path)?;
    if crate::staging::prefix(path) == Some(crate::staging::DESKTOP) {
        crate::staging::discard(crate::files::parent(path), crate::staging::DESKTOP)?;
    }
    let file = read(path, version, upgrades)?;
    let mut settings: T = decode(path, file.as_ref(), version, upgrades)?;
    let previous = encode(path, &settings)?;
    edit(&mut settings).map_err(|reason| refused(path, reason))?;
    let updated = encode(path, &settings)?;
    if updated != previous {
        write(path, version, file, &updated)?;
    }
    Ok(settings)
}
