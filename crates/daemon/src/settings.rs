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
use std::path::Path;

use airc_net::iroh::Relays;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::state::{self, Error, Paths, io_at};

fn refused(path: &Path, reason: impl ToString) -> Error {
    Error::Settings {
        path: path.to_owned(),
        reason: reason.to_string(),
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

pub(crate) fn inspect_bounded<T: DeserializeOwned + Default>(
    path: &Path,
    version: u32,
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
    let file = document(path, version, &[], text)?;
    decode(path, Some(&file), version, &[])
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

fn write_lock(path: &Path) -> Result<fs::File, Error> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(parent) = parent {
        fs::create_dir_all(parent).map_err(io_at(parent))?;
    }
    let mut lock = path.as_os_str().to_owned();
    lock.push(".lock");
    state::upgrade::lock(Path::new(&lock))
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

fn edit_settings<T: DeserializeOwned + Default + Serialize>(
    path: &Path,
    version: u32,
    upgrades: &[Upgrade],
    edit: impl FnOnce(&mut T) -> Result<(), &'static str>,
) -> Result<T, Error> {
    let _lock = write_lock(path)?;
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

/// `daemon.yaml`: how the daemon reaches peers. Each key has the meaning of
/// the `airc daemon run` option of its name, which takes precedence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Daemon {
    /// [`Daemon::VERSION`].
    pub version: u32,
    /// `public`, `none`, or a list of relay URLs.
    #[serde(with = "relays")]
    pub relays: Relays,
    /// Whether to use IP paths. False sends all traffic through relays.
    pub direct: bool,
    /// Serve direct peer hints to endpoints that request them.
    pub share_known_peers: bool,
    /// Advertise and look up endpoints on the local network.
    pub discover_lan: bool,
    /// DNS zone for endpoint lookups.
    pub dns_discovery: Option<String>,
}

impl Default for Daemon {
    fn default() -> Self {
        Self {
            version: Self::VERSION,
            relays: Relays::Public,
            direct: true,
            share_known_peers: false,
            discover_lan: false,
            dns_discovery: None,
        }
    }
}

impl Daemon {
    /// Version of `daemon.yaml`.
    pub const VERSION: u32 = 1;

    /// `daemon.yaml` was introduced at version 1.
    const UPGRADES: &[Upgrade] = &[];

    /// Reads and checks `daemon.yaml` without writing it.
    pub fn load(paths: &Paths) -> Result<Self, Error> {
        let path = paths.settings();
        let settings: Self = inspect(&path, Self::VERSION, Self::UPGRADES)?;
        settings.check().map_err(|reason| refused(&path, reason))?;
        Ok(settings)
    }

    /// Opens `daemon.yaml` for use, upgrading an older format when necessary.
    pub fn open(paths: &Paths) -> Result<Self, Error> {
        open(
            &paths.settings(),
            Self::VERSION,
            Self::UPGRADES,
            Self::check,
        )
    }

    /// Saves checked settings without replacing a file from a newer build.
    pub fn save(&self, paths: &Paths) -> Result<(), Error> {
        let path = paths.settings();
        self.check().map_err(|reason| refused(&path, reason))?;
        if self.version != Self::VERSION {
            return Err(refused(
                &path,
                "only the current settings version can be written",
            ));
        }
        save(&path, Self::VERSION, Self::UPGRADES, self)
    }

    /// Enables direct paths and disables relays in the saved network settings.
    pub fn save_direct_only(paths: &Paths) -> Result<Self, Error> {
        edit_settings(
            &paths.settings(),
            Self::VERSION,
            Self::UPGRADES,
            |settings: &mut Self| {
                settings.relays = Relays::Disabled;
                settings.direct = true;
                settings.check()
            },
        )
    }

    /// Why the settings cannot be combined, if they cannot.
    pub fn check(&self) -> Result<(), &'static str> {
        match self {
            Self {
                relays: Relays::Custom(urls),
                ..
            } if urls.is_empty() => Err("relays is an empty list; write 'none' to use no relay"),
            Self {
                relays: Relays::Disabled,
                direct: false,
                ..
            } => Err("no relay and no direct path leaves no way to reach peers"),
            Self {
                discover_lan: true,
                direct: false,
                ..
            } => Err("local-network discovery needs direct paths"),
            _ => Ok(()),
        }
    }
}

/// [`Relays`] as `public`, `none`, or a list of URLs.
mod relays {
    use airc_net::iroh::Relays;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    enum Named {
        Public,
        None,
    }

    #[derive(Serialize, Deserialize)]
    #[serde(untagged)]
    enum Form {
        Named(Named),
        Urls(Vec<String>),
    }

    pub(super) fn serialize<S: Serializer>(relays: &Relays, to: S) -> Result<S::Ok, S::Error> {
        match relays {
            Relays::Public => Form::Named(Named::Public),
            Relays::Disabled => Form::Named(Named::None),
            Relays::Custom(urls) => Form::Urls(urls.clone()),
        }
        .serialize(to)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Relays, D::Error> {
        Form::deserialize(from)
            .map(|form| match form {
                Form::Named(Named::Public) => Relays::Public,
                Form::Named(Named::None) => Relays::Disabled,
                Form::Urls(urls) => Relays::Custom(urls),
            })
            .map_err(|_| serde::de::Error::custom("relays is not public, none, or a list of URLs"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(text: &str) -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path());
        fs::write(paths.settings(), text).unwrap();
        (dir, paths)
    }

    fn reason(text: &str) -> String {
        let (_dir, paths) = file(text);
        match Daemon::load(&paths) {
            Err(Error::Settings { path, reason }) => {
                assert_eq!(path, paths.settings());
                reason
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_missing_file_gives_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path().join("absent"));
        let settings = Daemon::load(&paths).unwrap();
        assert_eq!(settings, Daemon::default());
        assert_eq!(settings.relays, Relays::Public);
        assert!(settings.direct);
        assert_eq!(Daemon::open(&paths).unwrap(), settings);
        assert!(!paths.dir.exists());
    }

    #[test]
    fn reads_each_form_of_each_key() {
        let (_dir, paths) = file("version: 1\n");
        assert_eq!(Daemon::load(&paths).unwrap(), Daemon::default());
        let (_dir, paths) = file(
            "# comment\nversion: 1\nrelays: none\nshare_known_peers: true\ndiscover_lan: true\ndns_discovery: zone.example\n",
        );
        assert_eq!(
            Daemon::load(&paths).unwrap(),
            Daemon {
                relays: Relays::Disabled,
                share_known_peers: true,
                discover_lan: true,
                dns_discovery: Some("zone.example".to_owned()),
                ..Daemon::default()
            }
        );
        let (_dir, paths) = file(
            "version: 1\nrelays:\n  - https://a.example\n  - https://b.example\ndirect: false\n",
        );
        assert_eq!(
            Daemon::load(&paths).unwrap(),
            Daemon {
                relays: Relays::Custom(vec![
                    "https://a.example".to_owned(),
                    "https://b.example".to_owned()
                ]),
                direct: false,
                ..Daemon::default()
            }
        );
    }

    #[test]
    fn saved_settings_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path().join("new"));
        for relays in [
            Relays::Public,
            Relays::Disabled,
            Relays::Custom(vec!["https://a.example".to_owned()]),
        ] {
            let settings = Daemon {
                relays,
                dns_discovery: Some("zone.example".to_owned()),
                ..Daemon::default()
            };
            settings.save(&paths).unwrap();
            assert_eq!(Daemon::load(&paths).unwrap(), settings);
        }
        assert!(
            fs::read_to_string(paths.settings())
                .unwrap()
                .starts_with("version: 1\nrelays:\n- https://a.example\n")
        );
    }

    #[test]
    fn refuses_other_versions_keys_and_combinations() {
        assert_eq!(reason(""), "'version: 1' is missing");
        assert_eq!(reason("relays: none\n"), "'version: 1' is missing");
        assert_eq!(
            reason("version: 0\n"),
            "version 0 is not supported; this build reads version 1"
        );
        assert!(reason("version: 1\nrelay: none\n").contains("unknown field `relay`"));
        assert!(reason("version: 1\nrelays: private\n").contains("public, none, or a list"));
        assert!(reason("version: 1\ndirect: 3\n").contains("direct"));
        assert!(reason("version: [\n").contains("line"));
        assert!(reason("version: 1\nrelays: []\n").starts_with("relays is an empty list"));
        assert!(reason("version: 1\nrelays: none\ndirect: false\n").starts_with("no relay"));
        assert!(
            reason("version: 1\ndiscover_lan: true\ndirect: false\n").starts_with("local-network")
        );
    }

    #[test]
    fn current_daemon_yaml_stays_intact_and_newer_settings_cannot_be_replaced() {
        let current = "# keep this comment\r\nversion: 1\r\nrelays: none\r\n";
        let (_dir, paths) = file(current);
        let settings = Daemon::open(&paths).unwrap();
        assert_eq!(settings.relays, Relays::Disabled);
        assert_eq!(fs::read(paths.settings()).unwrap(), current.as_bytes());
        assert_eq!(fs::read_dir(&paths.dir).unwrap().count(), 1);

        let newer = "# a future daemon setting\nversion: 2\nrelay_codec: next\n";
        fs::write(paths.settings(), newer).unwrap();
        for error in [
            Daemon::load(&paths).unwrap_err(),
            Daemon::open(&paths).unwrap_err(),
            settings.save(&paths).unwrap_err(),
        ] {
            assert!(matches!(
                error,
                Error::NewerVersion {
                    path,
                    found: 2,
                    supported: 1,
                } if path == paths.settings()
            ));
        }
        assert_eq!(fs::read(paths.settings()).unwrap(), newer.as_bytes());
    }
}
