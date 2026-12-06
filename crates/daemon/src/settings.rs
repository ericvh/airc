//! Settings files: YAML that the user edits and a program reads at start.
//!
//! A file carries the version of its format in `version` and is refused
//! when the version or a key is not one this build knows. A missing file
//! stands for the defaults.
//!
//! [`load_upgrading`] is for a file a program also writes, which builds of
//! several ages may share: it reads older versions and reports a newer one
//! without refusing it.

use std::fs;
use std::io;
use std::path::Path;

use airc_net::iroh::Relays;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::state::{self, Error, Paths};

fn refused(path: &Path, reason: impl ToString) -> Error {
    Error::Settings {
        path: path.to_owned(),
        reason: reason.to_string(),
    }
}

/// Reads the settings at `path`, which must state `version`. The defaults
/// when there is no file.
pub fn load<T: DeserializeOwned + Default>(path: &Path, version: u32) -> Result<T, Error> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
        Err(source) => {
            return Err(Error::Io {
                path: path.to_owned(),
                source,
            });
        }
    };
    let value: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(&text).map_err(|e| refused(path, e))?;
    match value.get("version").map(serde_yaml_ng::Value::as_u64) {
        Some(Some(found)) if found == u64::from(version) => {}
        Some(Some(found)) => {
            return Err(refused(
                path,
                format!("version {found} is not supported; this build reads version {version}"),
            ));
        }
        _ => return Err(refused(path, format!("'version: {version}' is missing"))),
    }
    // Reading the text again gives errors that name the line.
    serde_yaml_ng::from_str(&text).map_err(|e| refused(path, e))
}

/// A step that turns the keys of one version of a file into those of the
/// next. `version` is set by the caller.
pub type Upgrade = fn(&mut serde_yaml_ng::Mapping);

/// What [`load_upgrading`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loaded<T> {
    /// The settings of a file of this build's version, or the defaults
    /// when there is no file.
    Current(T),
    /// The settings of a file of the older version given, as this build
    /// reads them. The file is unchanged.
    Upgraded(T, u32),
    /// The file states the newer version given. Its content is not read.
    Newer(u32),
}

/// Reads the settings at `path`, of `version` or an older one.
///
/// `upgrades` ends with the step from `version - 1` to `version`, so a
/// build reads the `upgrades.len()` versions before its own. A version
/// before those, a missing version, and an unknown key are refused. A newer
/// version is reported and not read.
pub fn load_upgrading<T: DeserializeOwned + Default>(
    path: &Path,
    version: u32,
    upgrades: &[Upgrade],
) -> Result<Loaded<T>, Error> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Loaded::Current(T::default())),
        Err(source) => {
            return Err(Error::Io {
                path: path.to_owned(),
                source,
            });
        }
    };
    let value: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(&text).map_err(|e| refused(path, e))?;
    let found = value
        .get("version")
        .and_then(serde_yaml_ng::Value::as_u64)
        .ok_or_else(|| refused(path, format!("'version: {version}' is missing")))?;
    let oldest = version.saturating_sub(upgrades.len().try_into().unwrap_or(u32::MAX));
    let found = match u32::try_from(found) {
        Ok(found) if found > version => return Ok(Loaded::Newer(found)),
        Ok(found) if found >= oldest => found,
        Ok(_) => {
            return Err(refused(
                path,
                format!(
                    "version {found} is not supported; this build reads versions {oldest} to {version}"
                ),
            ));
        }
        Err(_) => return Ok(Loaded::Newer(u32::MAX)),
    };
    if found == version {
        // Reading the text again gives errors that name the line.
        return serde_yaml_ng::from_str(&text)
            .map(Loaded::Current)
            .map_err(|e| refused(path, e));
    }
    let serde_yaml_ng::Value::Mapping(mut keys) = value else {
        return Err(refused(path, "the file is not a mapping of keys"));
    };
    for upgrade in &upgrades[(found - oldest) as usize..] {
        upgrade(&mut keys);
    }
    keys.insert("version".into(), version.into());
    serde_yaml_ng::from_value(serde_yaml_ng::Value::Mapping(keys))
        .map(|settings| Loaded::Upgraded(settings, found))
        .map_err(|e| refused(path, e))
}

/// Replaces the settings at `path`, creating its directory.
pub fn save<T: Serialize>(path: &Path, settings: &T) -> Result<(), Error> {
    let text = serde_yaml_ng::to_string(settings).map_err(|e| refused(path, e))?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| Error::Io {
            path: parent.to_owned(),
            source,
        })?;
    }
    state::replace(path, text.as_bytes())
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

    /// Reads and checks `daemon.yaml`.
    pub fn load(paths: &Paths) -> Result<Self, Error> {
        let path = paths.settings();
        let settings: Self = load(&path, Self::VERSION)?;
        settings.check().map_err(|reason| refused(&path, reason))?;
        Ok(settings)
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
        let settings = Daemon::load(&Paths::at(dir.path().join("absent"))).unwrap();
        assert_eq!(settings, Daemon::default());
        assert_eq!((settings.relays, settings.direct), (Relays::Public, true));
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
            save(&paths.settings(), &settings).unwrap();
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
            reason("version: 2\n"),
            "version 2 is not supported; this build reads version 1"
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
}
