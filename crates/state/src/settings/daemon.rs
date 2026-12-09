//! `daemon.yaml`: the daemon's network settings and whether it advertises
//! its name.

use airc_net::Relays;
use serde::{Deserialize, Serialize};

use super::{Upgrade, edit_settings, inspect, open, refused, save};
use crate::{Error, Paths};

/// The relay options of `airc daemon run` and `airc mailbox run`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RelayFlags {
    /// `--relay`: relay URLs that take the place of the configured relays.
    pub relay: Vec<String>,
    /// `--no-relay`: no relay, direct paths only.
    pub no_relay: bool,
    /// `--relay-only`: no direct path.
    pub relay_only: bool,
}

/// Whether `url` names a relay: an absolute `http` or `https` URL with a
/// host.
pub fn is_relay_url(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "https" | "http") && url.has_host())
}

/// The network settings of `daemon.yaml`: how the daemon reaches peers.
/// Each key has the meaning of the `airc daemon run` option of its name,
/// which takes precedence. [`DaemonFile`] adds the other settings of the
/// file.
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

/// All of `daemon.yaml`: the network settings and whether the daemon
/// advertises its name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DaemonFile {
    /// The network settings.
    pub network: Daemon,
    /// Send the name advertisement frame to connected endpoints. The
    /// `--advertise-name` option of `airc daemon run` sets it.
    pub advertise_name: bool,
}

/// `daemon.yaml` as written: the keys of [`Daemon`] and of [`DaemonFile`].
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct File {
    version: u32,
    #[serde(with = "relays")]
    relays: Relays,
    direct: bool,
    share_known_peers: bool,
    discover_lan: bool,
    dns_discovery: Option<String>,
    advertise_name: bool,
}

impl Default for File {
    fn default() -> Self {
        Self::from(DaemonFile::default())
    }
}

impl From<DaemonFile> for File {
    fn from(file: DaemonFile) -> Self {
        let Daemon {
            version,
            relays,
            direct,
            share_known_peers,
            discover_lan,
            dns_discovery,
        } = file.network;
        Self {
            version,
            relays,
            direct,
            share_known_peers,
            discover_lan,
            dns_discovery,
            advertise_name: file.advertise_name,
        }
    }
}

impl From<File> for DaemonFile {
    fn from(file: File) -> Self {
        Self {
            network: Daemon {
                version: file.version,
                relays: file.relays,
                direct: file.direct,
                share_known_peers: file.share_known_peers,
                discover_lan: file.discover_lan,
                dns_discovery: file.dns_discovery,
            },
            advertise_name: file.advertise_name,
        }
    }
}

impl File {
    fn check(&self) -> Result<(), &'static str> {
        DaemonFile::from(Self {
            relays: self.relays.clone(),
            dns_discovery: self.dns_discovery.clone(),
            ..*self
        })
        .network
        .check()
    }
}

/// Version 2 added `advertise_name`, false when absent: no key changes.
fn from_version_1(_keys: &mut serde_yaml_ng::Mapping) {}

impl DaemonFile {
    /// Reads and checks `daemon.yaml` without writing it.
    pub fn load(paths: &Paths) -> Result<Self, Error> {
        let path = paths.settings();
        let file: File = inspect(&path, Daemon::VERSION, Daemon::UPGRADES)?;
        file.check().map_err(|reason| refused(&path, reason))?;
        Ok(file.into())
    }

    /// Opens `daemon.yaml` for use, upgrading an older format when
    /// necessary and keeping the original bytes beside it.
    pub fn open(paths: &Paths) -> Result<Self, Error> {
        open(
            &paths.settings(),
            Daemon::VERSION,
            Daemon::UPGRADES,
            File::check,
        )
        .map(|file: File| file.into())
    }

    /// Saves checked settings without replacing a file from a newer build.
    pub fn save(&self, paths: &Paths) -> Result<(), Error> {
        let path = paths.settings();
        self.network
            .check()
            .map_err(|reason| refused(&path, reason))?;
        if self.network.version != Daemon::VERSION {
            return Err(refused(
                &path,
                "only the current settings version can be written",
            ));
        }
        save(
            &path,
            Daemon::VERSION,
            Daemon::UPGRADES,
            &File::from(self.clone()),
        )
    }
}

impl Daemon {
    /// Version of `daemon.yaml`.
    pub const VERSION: u32 = 2;

    /// `daemon.yaml` was introduced at version 1; version 2 added
    /// `advertise_name`.
    const UPGRADES: &[Upgrade] = &[from_version_1];

    /// Reads and checks the network settings of `daemon.yaml` without
    /// writing it.
    pub fn load(paths: &Paths) -> Result<Self, Error> {
        DaemonFile::load(paths).map(|file| file.network)
    }

    /// Opens `daemon.yaml` for use, upgrading an older format when
    /// necessary, and returns its network settings.
    pub fn open(paths: &Paths) -> Result<Self, Error> {
        DaemonFile::open(paths).map(|file| file.network)
    }

    /// Saves checked network settings without replacing a file from a newer
    /// build. The other settings of the file are kept.
    pub fn save(&self, paths: &Paths) -> Result<(), Error> {
        let path = paths.settings();
        self.check().map_err(|reason| refused(&path, reason))?;
        if self.version != Self::VERSION {
            return Err(refused(
                &path,
                "only the current settings version can be written",
            ));
        }
        let network = self.clone();
        edit_settings(&path, Self::VERSION, Self::UPGRADES, |file: &mut File| {
            let advertise_name = file.advertise_name;
            *file = File::from(DaemonFile {
                network,
                advertise_name,
            });
            file.check()
        })
        .map(drop)
    }

    /// Enables direct paths and disables relays in the saved network settings.
    pub fn save_direct_only(paths: &Paths) -> Result<Self, Error> {
        edit_settings(
            &paths.settings(),
            Self::VERSION,
            Self::UPGRADES,
            |file: &mut File| {
                file.relays = Relays::Disabled;
                file.direct = true;
                file.check()
            },
        )
        .map(|file| DaemonFile::from(file).network)
    }

    /// Applies the relay options of `airc daemon run` and `airc mailbox
    /// run` over these settings.
    pub fn apply_relay_flags(&mut self, flags: RelayFlags) {
        if flags.no_relay {
            // Without a relay only direct paths remain.
            self.relays = Relays::Disabled;
            self.direct = true;
        } else if !flags.relay.is_empty() {
            self.relays = Relays::Custom(flags.relay);
        }
        if flags.relay_only {
            self.direct = false;
        }
    }

    /// The relay entries that are not an `http` or `https` URL with a host.
    /// Earlier builds started with them, so they are reported, not refused;
    /// the desktop refuses them in what it writes.
    pub fn unusual_relays(&self) -> impl Iterator<Item = &str> {
        let urls = match &self.relays {
            Relays::Custom(urls) => urls.as_slice(),
            Relays::Public | Relays::Disabled => &[],
        };
        urls.iter()
            .map(String::as_str)
            .filter(|url| !is_relay_url(url))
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
    use airc_net::Relays;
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
    use std::fs;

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
        let (_dir, paths) = file("version: 2\n");
        assert_eq!(Daemon::load(&paths).unwrap(), Daemon::default());
        let (_dir, paths) = file(
            "# comment\nversion: 2\nrelays: none\nshare_known_peers: true\ndiscover_lan: true\ndns_discovery: zone.example\n",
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
            "version: 2\nrelays:\n  - https://a.example\n  - https://b.example\ndirect: false\n",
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
                .starts_with("version: 2\nrelays:\n- https://a.example\n")
        );
    }

    #[test]
    fn refuses_other_versions_keys_and_combinations() {
        assert_eq!(reason(""), "'version: 2' is missing");
        assert_eq!(reason("relays: none\n"), "'version: 2' is missing");
        assert_eq!(
            reason("version: 0\n"),
            "version 0 is not supported; this build reads versions 1 to 2"
        );
        assert!(reason("version: 2\nrelay: none\n").contains("unknown field `relay`"));
        assert!(reason("version: 2\nrelays: private\n").contains("public, none, or a list"));
        assert!(reason("version: 2\ndirect: 3\n").contains("direct"));
        assert!(reason("version: 2\nadvertise_name: 1\n").contains("advertise_name"));
        assert!(reason("version: [\n").contains("line"));
        assert!(reason("version: 2\nrelays: []\n").starts_with("relays is an empty list"));
        assert!(reason("version: 2\nrelays: none\ndirect: false\n").starts_with("no relay"));
        assert!(
            reason("version: 2\ndiscover_lan: true\ndirect: false\n").starts_with("local-network")
        );
    }

    #[test]
    fn relay_flags_take_the_place_of_settings() {
        let flags = |relay: &[&str], no_relay, relay_only| RelayFlags {
            relay: relay.iter().map(|url| (*url).to_owned()).collect(),
            no_relay,
            relay_only,
        };
        let applied = |flags| {
            let mut settings = Daemon {
                relays: Relays::Custom(vec!["https://saved.example".to_owned()]),
                direct: false,
                ..Daemon::default()
            };
            settings.apply_relay_flags(flags);
            (settings.relays, settings.direct)
        };
        assert_eq!(
            applied(flags(&[], false, false)),
            (
                Relays::Custom(vec!["https://saved.example".to_owned()]),
                false
            )
        );
        assert_eq!(applied(flags(&[], true, false)), (Relays::Disabled, true));
        assert_eq!(
            applied(flags(&["https://a.example"], false, true)),
            (Relays::Custom(vec!["https://a.example".to_owned()]), false)
        );
        let mut defaults = Daemon::default();
        defaults.apply_relay_flags(flags(&[], false, true));
        assert_eq!((defaults.relays, defaults.direct), (Relays::Public, false));
    }

    #[test]
    fn relay_urls_are_http_or_https_with_a_host() {
        assert!(is_relay_url("https://relay.example"));
        assert!(is_relay_url("http://127.0.0.1:3340/"));
        assert!(!is_relay_url("relay.example"));
        assert!(!is_relay_url("ftp://relay.example"));
        assert!(!is_relay_url("https://"));
    }

    #[test]
    fn a_relay_an_earlier_build_started_with_is_reported_not_refused() {
        let settings = Daemon {
            relays: Relays::Custom(vec!["https://a.example".into(), "relay.example:443".into()]),
            ..Daemon::default()
        };
        assert_eq!(settings.check(), Ok(()));
        assert_eq!(
            settings.unusual_relays().collect::<Vec<_>>(),
            ["relay.example:443"]
        );
    }

    #[test]
    fn current_daemon_yaml_stays_intact_and_newer_settings_cannot_be_replaced() {
        let current = "# keep this comment\r\nversion: 2\r\nrelays: none\r\n";
        let (_dir, paths) = file(current);
        let settings = Daemon::open(&paths).unwrap();
        assert_eq!(settings.relays, Relays::Disabled);
        assert_eq!(fs::read(paths.settings()).unwrap(), current.as_bytes());
        assert_eq!(fs::read_dir(&paths.dir).unwrap().count(), 1);

        let newer = "# a future daemon setting\nversion: 3\nrelay_codec: next\n";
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
                    found: 3,
                    supported: 2,
                } if path == paths.settings()
            ));
        }
        assert_eq!(fs::read(paths.settings()).unwrap(), newer.as_bytes());
    }

    #[test]
    fn version_1_upgrades_to_version_2_without_advertising_the_name() {
        let original =
            "# written by an earlier build\nversion: 1\nrelays: none\nshare_known_peers: true\n";
        let (_dir, paths) = file(original);
        let expected = DaemonFile {
            network: Daemon {
                relays: Relays::Disabled,
                share_known_peers: true,
                ..Daemon::default()
            },
            advertise_name: false,
        };
        // Reading writes nothing.
        assert_eq!(DaemonFile::load(&paths).unwrap(), expected);
        assert_eq!(fs::read_to_string(paths.settings()).unwrap(), original);

        assert_eq!(DaemonFile::open(&paths).unwrap(), expected);
        let upgraded = fs::read_to_string(paths.settings()).unwrap();
        assert!(upgraded.starts_with("version: 2\n"), "{upgraded}");
        assert!(upgraded.contains("advertise_name: false\n"), "{upgraded}");
        let mut backup = paths.settings().into_os_string();
        backup.push(".v1");
        assert_eq!(fs::read_to_string(backup).unwrap(), original);
        assert_eq!(DaemonFile::load(&paths).unwrap(), expected);
    }

    #[test]
    fn saving_the_network_settings_keeps_advertise_name() {
        let (_dir, paths) = file("version: 2\nadvertise_name: true\n");
        let file = DaemonFile::load(&paths).unwrap();
        assert!(file.advertise_name);
        assert_eq!(file.network, Daemon::default());

        let network = Daemon {
            dns_discovery: Some("zone.example".to_owned()),
            ..Daemon::default()
        };
        network.save(&paths).unwrap();
        assert_eq!(
            DaemonFile::load(&paths).unwrap(),
            DaemonFile {
                network: network.clone(),
                advertise_name: true,
            }
        );
        Daemon::save_direct_only(&paths).unwrap();
        assert!(DaemonFile::load(&paths).unwrap().advertise_name);

        DaemonFile {
            network,
            advertise_name: false,
        }
        .save(&paths)
        .unwrap();
        assert!(!DaemonFile::load(&paths).unwrap().advertise_name);
    }
}
