//! `daemon.yaml`: the daemon's network settings and whether it advertises
//! its name.

use std::path::PathBuf;

use airc_net::Relays;
use serde::{Deserialize, Serialize};

use super::{SettingsFile, Upgrade, edit_settings};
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

/// The settings of `daemon.yaml`: how the daemon reaches peers and whether
/// it advertises its name. Matching `airc daemon run` options take precedence.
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
    /// Send the name advertisement frame to connected endpoints.
    pub advertise_name: bool,
    /// Maximum delay between automatic connection attempts in seconds.
    pub peer_retry_max_secs: u32,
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
            advertise_name: false,
            peer_retry_max_secs: 60,
        }
    }
}

/// Version 2 added name advertisement, false when absent. Mark a key
/// that was unknown in version 1 so decoding reports why it is refused.
fn from_version_1(keys: &mut serde_yaml_ng::Mapping) {
    if let Some(advertise) = keys.get_mut("advertise_name") {
        *advertise = "advertise_name requires version 2".into();
    }
}

/// Version 3 adds a configurable retry ceiling. Missing keys use the default.
fn from_version_2(keys: &mut serde_yaml_ng::Mapping) {
    if let Some(max) = keys.get_mut("peer_retry_max_secs") {
        *max = "peer_retry_max_secs requires version 3".into();
    }
}

impl SettingsFile for Daemon {
    /// Version of `daemon.yaml`.
    const VERSION: u32 = 3;

    /// `daemon.yaml` was introduced at version 1; version 2 added
    /// `advertise_name`, version 3 added `peer_retry_max_secs`.
    const UPGRADES: &[Upgrade] = &[from_version_1, from_version_2];

    fn path(paths: &Paths) -> PathBuf {
        paths.settings()
    }

    fn version(&self) -> u32 {
        self.version
    }

    fn check(&self) -> Result<(), &'static str> {
        if self.peer_retry_max_secs < 2 {
            return Err("peer_retry_max_secs must be at least 2");
        }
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

impl Daemon {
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
