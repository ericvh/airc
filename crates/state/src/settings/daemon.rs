//! `daemon.yaml`, the daemon's network settings.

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
