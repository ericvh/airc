//! `gui.yaml`: what the desktop client keeps between runs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use airc_api::api::Mute;
use airc_state::Paths;
use airc_state::settings::SettingsFile;
use airc_state::settings::{Upgrade, desktop};
use serde::{Deserialize, Serialize};

use crate::daemon::Stream;
use crate::preferences::Preferences;
use crate::typography::Typography;

/// Settings of the desktop client.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Settings {
    /// [`Settings::VERSION`].
    pub version: Version,
    /// Size of the window.
    pub window: Window,
    /// Clock, send key, and pictures.
    pub preferences: Preferences,
    /// GitHub CLI and the reader's explicit repository permissions.
    #[serde(skip_serializing_if = "crate::forge::preview::github::Options::is_empty")]
    pub(crate) github: crate::forge::preview::github::Options,
    /// Fonts, sizes, and spacing of text.
    pub typography: Typography,
    /// Other local daemon state directories selected from this launcher's window.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub daemon_directories: Vec<PathBuf>,
    /// Named SSH endpoints and their pinned AiRC identities.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ssh_connections: Vec<crate::RemoteDaemon>,
    /// Legacy conversations that raise no desktop notification.
    #[serde(skip_serializing_if = "Muted::is_empty")]
    pub muted: Muted,
    /// Legacy rules handled for each selected daemon and identity.
    #[serde(skip_serializing_if = "MuteImports::is_empty")]
    pub(crate) mute_imports: MuteImports,
    /// When the update check last answered, Unix milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_checked_ms: Option<u64>,
    /// Countdowns started against the local daemon that have not ended.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub countdowns: Vec<Countdown>,
    /// Started countdowns for each SSH daemon, by its pinned identity.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub remote_countdowns: BTreeMap<String, Vec<Countdown>>,
    /// Verified group deletions recorded by the local daemon.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) deleted_local_channels: BTreeSet<String>,
    /// Confirmed deletions by pinned SSH identity, independent of local history.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) deleted_remote_channels: BTreeMap<String, BTreeSet<String>>,
}

impl Settings {
    /// The running countdowns for the local daemon or one pinned SSH identity.
    pub(crate) fn countdowns_for(&self, remote: Option<&crate::RemoteDaemon>) -> &[Countdown] {
        match remote {
            Some(profile) => self
                .remote_countdowns
                .get(&profile.identity)
                .map_or(&[], Vec::as_slice),
            None => &self.countdowns,
        }
    }

    /// Tombstones learned by any window using the selected daemon.
    pub(crate) fn deletions_for(
        &self,
        remote: Option<&crate::RemoteDaemon>,
    ) -> Option<&BTreeSet<String>> {
        match remote {
            Some(profile) => self.deleted_remote_channels.get(&profile.identity),
            None => Some(&self.deleted_local_channels),
        }
        .filter(|deleted| !deleted.is_empty())
    }

    pub(crate) fn is_deleted_countdown(&self, countdown: &Countdown) -> bool {
        countdown
            .channel
            .as_deref()
            .is_some_and(|channel| self.local_channel_deleted(channel))
    }

    pub(crate) fn local_channel_deleted(&self, channel: &str) -> bool {
        includes_deleted_channel(&self.deleted_local_channels, channel)
    }

    /// Replaces only the selected daemon's countdowns.
    pub(crate) fn set_countdowns(
        &mut self,
        remote: Option<&crate::RemoteDaemon>,
        mut countdowns: Vec<Countdown>,
    ) {
        if let Some(profile) = remote
            && let Some(deleted) = self.deleted_remote_channels.get(&profile.identity)
        {
            countdowns.retain(|item| {
                !item
                    .channel
                    .as_deref()
                    .is_some_and(|c| includes_deleted_channel(deleted, c))
            });
        }
        match remote {
            Some(profile) if countdowns.is_empty() => {
                self.remote_countdowns.remove(&profile.identity);
            }
            Some(profile) => {
                self.remote_countdowns
                    .insert(profile.identity.clone(), countdowns);
            }
            None => {
                self.countdowns = countdowns
                    .into_iter()
                    .filter(|countdown| !self.is_deleted_countdown(countdown))
                    .collect();
            }
        }
    }
}

/// Checks a channel token against canonical local tombstones.
pub(crate) fn includes_deleted_channel(deleted: &BTreeSet<String>, channel: &str) -> bool {
    deleted.contains(channel)
        || airc_api::text::parse_channel(channel)
            .is_some_and(|id| deleted.contains(&airc_api::text::channel(&id)))
}

/// A countdown started with `/countdown`, of which this client notifies
/// its user when it ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Countdown {
    /// When it ends, Unix milliseconds.
    pub at_ms: u64,
    /// Its text.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// The channel of its message; absent when it was not sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// The token of its message; absent when it was not sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Conversations that raise no notification. A muted
/// channel mutes its sub-channels too. Unread counts are unchanged.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Muted(BTreeSet<Mute>);

/// A local daemon directory or a remote socket, independent of SSH tunnel paths.
#[derive(Clone, Debug, Hash, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum DaemonLocation {
    Local { directory: PathBuf },
    Ssh { host: String, socket: String },
}

/// The destination for acknowledged legacy notification rules.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MuteTarget {
    pub(crate) location: DaemonLocation,
    pub(crate) identity: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MuteImport {
    target: MuteTarget,
    handled: Muted,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct MuteImports(Vec<MuteImport>);

impl MuteImports {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn handled(&self, target: &MuteTarget) -> impl Iterator<Item = &Mute> {
        self.0
            .iter()
            .filter(move |entry| &entry.target == target)
            .flat_map(|entry| entry.handled.rules())
    }

    pub(crate) fn forget(&mut self, target: &MuteTarget, deleted: &BTreeSet<String>) {
        self.0.retain_mut(|entry| {
            if &entry.target != target {
                return true;
            }
            entry.handled.forget(deleted);
            !entry.handled.is_empty()
        });
    }

    pub(crate) fn pending(&self, legacy: &Muted, target: &MuteTarget) -> Muted {
        self.0
            .iter()
            .find(|entry| &entry.target == target)
            .map_or_else(
                || legacy.clone(),
                |entry| Muted(legacy.0.difference(&entry.handled.0).cloned().collect()),
            )
    }

    pub(crate) fn record(&mut self, legacy: &Muted, target: &MuteTarget, rules: &[Mute]) {
        let handled = rules
            .iter()
            .filter(|rule| legacy.0.contains(*rule))
            .cloned();
        let mut handled = handled.peekable();
        if handled.peek().is_none() {
            return;
        }
        if let Some(entry) = self.0.iter_mut().find(|entry| &entry.target == target) {
            entry.handled.0.extend(handled);
        } else {
            self.0.push(MuteImport {
                target: target.clone(),
                handled: Muted(handled.collect()),
            });
        }
    }
}

impl Muted {
    pub(crate) fn forget(&mut self, deleted: &BTreeSet<String>) {
        self.0
            .retain(|rule| !includes_deleted_channel(deleted, &rule.channel));
    }

    /// Whether nothing is muted.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether `stream` is muted itself, or through its channel.
    pub(crate) fn mutes(&self, stream: &Stream) -> bool {
        self.lists(stream)
            || (stream.sub.is_some() && self.lists(&Stream::main(stream.channel.clone())))
    }

    /// Whether `stream` itself is on the list. A sub-channel of a muted
    /// channel is muted without being listed.
    pub(crate) fn lists(&self, stream: &Stream) -> bool {
        self.0.contains(&Mute {
            channel: stream.channel.clone(),
            sub: stream.sub.clone(),
        })
    }

    /// Adds `stream` to the list, or takes it off.
    pub(crate) fn set(&mut self, stream: &Stream, muted: bool) {
        let rule = Mute {
            channel: stream.channel.clone(),
            sub: stream.sub.clone(),
        };
        if muted {
            self.0.insert(rule);
        } else {
            self.0.remove(&rule);
        }
    }

    pub(crate) fn rules(&self) -> impl Iterator<Item = &Mute> {
        self.0.iter()
    }

    pub(crate) fn merge(&mut self, rules: impl IntoIterator<Item = Mute>) {
        self.0.extend(rules);
    }
}

/// The version a file states. [`Settings::VERSION`] by default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Version(pub u32);

impl Default for Version {
    fn default() -> Self {
        Self(Settings::VERSION)
    }
}

/// Inner size of the window in points.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Window {
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            width: 1180,
            height: 780,
        }
    }
}

impl Window {
    /// Smallest size the layout fits in.
    pub const MIN: Self = Self {
        width: 650,
        height: 480,
    };

    /// The size as the window takes it: no smaller than [`Window::MIN`].
    pub fn size(self) -> [f32; 2] {
        // Sizes beyond the exact range of f32 exceed any display.
        [
            self.width.clamp(Self::MIN.width, 1 << 16) as f32,
            self.height.clamp(Self::MIN.height, 1 << 16) as f32,
        ]
    }

    /// The size of a window measuring `size` points.
    pub fn of(size: [f32; 2]) -> Self {
        let whole = |length: f32, least: u32| {
            if length.is_finite() {
                (length.round() as u32).max(least)
            } else {
                least
            }
        };
        Self {
            width: whole(size[0], Self::MIN.width),
            height: whole(size[1], Self::MIN.height),
        }
    }
}

impl SettingsFile for Settings {
    const VERSION: u32 = desktop::VERSION;
    const UPGRADES: &'static [Upgrade] = desktop::UPGRADES;

    fn path(paths: &Paths) -> PathBuf {
        paths.gui_settings()
    }

    fn version(&self) -> u32 {
        self.version.0
    }
}

#[cfg(test)]
mod tests {
    use airc_state::Error;

    use super::*;
    use crate::preferences::{Clock, NotificationContent, QuickReactions};

    #[test]
    fn a_saved_window_size_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path().join("state"));
        assert_eq!(Settings::load(&paths).unwrap(), Settings::default());
        let settings = Settings {
            window: Window::of([900.4, 700.6]),
            ..Settings::default()
        };
        settings.save(&paths).unwrap();
        assert_eq!(
            std::fs::read_to_string(paths.gui_settings()).unwrap(),
            format!(
                "version: {}\nwindow:\n  width: 900\n  height: 701\npreferences:\n  clock: 24-hour\n  send: enter\n  pictures: true\n  quick_reactions:\n  - 👀\n  - 👍\n  do_not_disturb: false\n  notification_content: full\n  accent: '#454b83'\ntypography:\n  font: lato\n  size: 15.0\n  line_height: 1.45\n  paragraph_gap: 0.5\n  message_gap: 8.0\n  group_gap: 14.0\n",
                Settings::VERSION
            )
        );
        assert_eq!(Settings::load(&paths).unwrap(), settings);
    }

    #[test]
    fn lavender_is_the_default_and_saved_accents_take_precedence() {
        use crate::preferences::Accent;

        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path());
        for (value, expected) in [
            ("", Accent::LAVENDER),
            ("  accent: '#454b83'", Accent::LAVENDER),
            ("  accent: mint", Accent::Mint),
            ("  accent: '#123456'", Accent::Custom([0x12, 0x34, 0x56])),
            ("  accent: system", Accent::System),
        ] {
            let file = format!(
                "version: {}\npreferences:\n  pictures: true\n{value}\n",
                Settings::VERSION
            );
            std::fs::write(paths.gui_settings(), file).unwrap();
            assert_eq!(Settings::load(&paths).unwrap().preferences.accent, expected);
        }
    }

    #[test]
    fn mutes_and_do_not_disturb_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path());
        let mut settings = Settings::default();
        settings.preferences.do_not_disturb = true;
        settings.muted.set(&Stream::main("ch:a".to_owned()), true);
        settings.muted.set(
            &Stream {
                channel: "ch:b".to_owned(),
                sub: Some("sub:x".to_owned()),
            },
            true,
        );
        settings.save(&paths).unwrap();
        let text = std::fs::read_to_string(paths.gui_settings()).unwrap();
        assert!(text.contains("  do_not_disturb: true\n"), "{text}");
        assert!(
            text.ends_with("muted:\n- channel: ch:a\n- channel: ch:b\n  sub: sub:x\n"),
            "{text}"
        );
        assert_eq!(Settings::load(&paths).unwrap(), settings);
        std::fs::write(
            paths.gui_settings(),
            format!(
                "version: {}\nmuted:\n- channel: ch:a\n  mode: all\n",
                Settings::VERSION
            ),
        )
        .unwrap();
        assert!(matches!(
            Settings::load(&paths),
            Err(Error::Settings { .. })
        ));
    }

    #[test]
    fn v12_mutes_remain_pending_for_each_daemon_and_identity_until_handled() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path());
        let original = "version: 12\nmuted:\n- channel: ch:team\n  sub: msg:build\n";
        std::fs::write(paths.gui_settings(), original).unwrap();
        let mut settings = Settings::open(&paths).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("gui.yaml.v12")).unwrap(),
            original,
        );
        let target = MuteTarget {
            location: DaemonLocation::Ssh {
                host: "test".to_owned(),
                socket: "/srv/airc.sock".to_owned(),
            },
            identity: "first identity".to_owned(),
        };
        let other_identity = MuteTarget {
            identity: "second identity".to_owned(),
            ..target.clone()
        };
        let other_daemon = MuteTarget {
            location: DaemonLocation::Local {
                directory: dir.path().to_owned(),
            },
            ..target.clone()
        };
        let legacy: Vec<_> = settings.muted.rules().cloned().collect();
        assert_eq!(
            settings.mute_imports.pending(&settings.muted, &target),
            settings.muted
        );
        settings
            .mute_imports
            .record(&settings.muted, &target, &legacy);
        settings
            .mute_imports
            .record(&settings.muted, &target, &legacy);
        settings.save(&paths).unwrap();
        assert_eq!(Settings::load(&paths).unwrap(), settings);
        assert!(
            settings
                .mute_imports
                .pending(&settings.muted, &target)
                .is_empty()
        );
        for target in [other_identity, other_daemon] {
            assert_eq!(
                settings.mute_imports.pending(&settings.muted, &target),
                settings.muted
            );
        }
    }

    #[test]
    fn generic_notification_content_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path());
        let mut settings = Settings::default();
        settings.preferences.notification_content = NotificationContent::Generic;
        settings.save(&paths).unwrap();
        let text = std::fs::read_to_string(paths.gui_settings()).unwrap();
        assert!(text.contains("  notification_content: generic\n"), "{text}");
        assert_eq!(Settings::load(&paths).unwrap(), settings);
        std::fs::write(
            paths.gui_settings(),
            format!(
                "version: {}\npreferences:\n  notification_content: none\n",
                Settings::VERSION
            ),
        )
        .unwrap();
        assert!(matches!(
            Settings::load(&paths),
            Err(Error::Settings { .. })
        ));
    }

    #[test]
    fn the_update_check_answer_and_time_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path());
        let mut settings = Settings::default();
        settings.preferences.update_check = Some(true);
        settings.update_checked_ms = Some(1_785_000_000_000);
        settings.save(&paths).unwrap();
        let text = std::fs::read_to_string(paths.gui_settings()).unwrap();
        assert!(text.contains("  update_check: true\n"), "{text}");
        assert!(
            text.ends_with("update_checked_ms: 1785000000000\n"),
            "{text}"
        );
        assert_eq!(Settings::load(&paths).unwrap(), settings);
    }

    #[test]
    fn countdowns_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path());
        let settings = Settings {
            countdowns: vec![
                Countdown {
                    at_ms: 1_797_000_000_000,
                    text: "tea".to_owned(),
                    channel: None,
                    message: None,
                },
                Countdown {
                    at_ms: 1_797_000_060_000,
                    text: String::new(),
                    channel: Some("ch:a".to_owned()),
                    message: Some("msg:b".to_owned()),
                },
            ],
            ..Settings::default()
        };
        settings.save(&paths).unwrap();
        let text = std::fs::read_to_string(paths.gui_settings()).unwrap();
        assert!(
            text.ends_with(
                "countdowns:\n- at_ms: 1797000000000\n  text: tea\n- at_ms: 1797000060000\n  \
                 channel: ch:a\n  message: msg:b\n"
            ),
            "{text}"
        );
        assert_eq!(Settings::load(&paths).unwrap(), settings);
    }

    #[test]
    fn version_11_countdowns_keep_their_records_in_the_local_list() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path());
        let original = "version: 11\ncountdowns:\n- at_ms: 1797000000000\n  text: tea\n";
        std::fs::write(paths.gui_settings(), original).unwrap();
        let settings = Settings::open(&paths).unwrap();
        assert_eq!(settings.version, Version(Settings::VERSION));
        assert_eq!(
            settings.countdowns,
            [Countdown {
                at_ms: 1_797_000_000_000,
                text: "tea".to_owned(),
                channel: None,
                message: None,
            }]
        );
        assert!(settings.remote_countdowns.is_empty());
        assert_eq!(
            std::fs::read_to_string(paths.dir.join("gui.yaml.v11")).unwrap(),
            original
        );
        assert_eq!(Settings::load(&paths).unwrap(), settings);
    }

    #[test]
    fn a_stale_local_countdown_save_respects_a_durable_deletion() {
        let directory = tempfile::tempdir().unwrap();
        let paths = Paths::at(directory.path());
        let countdown = Countdown {
            at_ms: 60000,
            text: "local countdown".into(),
            channel: Some("ch:deleted".into()),
            message: None,
        };
        let personal = Countdown {
            at_ms: 60001,
            text: "personal countdown".into(),
            channel: None,
            message: None,
        };
        let settings = Settings {
            countdowns: vec![countdown.clone(), personal.clone()],
            remote_countdowns: [("ssh-id".into(), vec![countdown.clone()])].into(),
            ..Settings::default()
        };
        settings.save(&paths).unwrap();
        let deleted = BTreeSet::from(["ch:deleted".to_owned()]);
        desktop::reclaim(&paths, &deleted, |channel| deleted.contains(channel)).unwrap();
        Settings::update(&paths, |current| {
            current.set_countdowns(None, settings.countdowns.clone());
        })
        .unwrap();
        let updated = Settings::load(&paths).unwrap();
        assert_eq!(updated.countdowns, [personal]);
        assert_eq!(updated.remote_countdowns["ssh-id"], [countdown]);
        assert_eq!(updated.deleted_local_channels, deleted);
    }

    #[test]
    fn upgrading_v15_leaves_github_previews_off() {
        let directory = tempfile::tempdir().unwrap();
        let paths = Paths::at(directory.path());
        let before = "version: 15\npreferences:\n  pictures: false\n";
        std::fs::write(paths.gui_settings(), before).unwrap();
        let settings = Settings::open(&paths).unwrap();
        assert_eq!(settings.version, Version(Settings::VERSION));
        assert!(!settings.preferences.pictures);
        assert!(settings.github.is_empty());
        assert_eq!(
            std::fs::read_to_string(paths.dir.join("gui.yaml.v15")).unwrap(),
            before
        );
    }

    #[test]
    fn upgrading_v14_keeps_remote_countdowns_until_the_pinned_daemon_confirms_deletion() {
        let directory = tempfile::tempdir().unwrap();
        let paths = Paths::at(directory.path());
        let before = "version: 14\nremote_countdowns:\n  alice:\n    - at_ms: 60000\n      channel: ch:old\n";
        std::fs::write(paths.gui_settings(), before).unwrap();
        let mut settings = Settings::open(&paths).unwrap();
        assert_eq!(settings.version, Version(Settings::VERSION));
        assert_eq!(
            std::fs::read_to_string(paths.dir.join("gui.yaml.v14")).unwrap(),
            before
        );
        assert!(settings.deleted_remote_channels.is_empty());
        let profile = crate::RemoteDaemon {
            identity: "alice".into(),
            host: "work".into(),
            socket: "/socket".into(),
            name: "Work".into(),
        };
        let stale = settings.countdowns_for(Some(&profile)).to_vec();
        assert_eq!(stale.len(), 1);
        settings
            .deleted_remote_channels
            .insert("alice".into(), BTreeSet::from(["ch:old".into()]));
        settings.set_countdowns(Some(&profile), stale);
        assert!(settings.remote_countdowns.is_empty());
    }

    #[test]
    fn sizes_stay_within_what_a_window_takes() {
        assert_eq!(Window::of([10.0, f32::NAN]), Window::MIN);
        assert_eq!(
            Window {
                width: 1,
                height: u32::MAX
            }
            .size(),
            [650.0, 65536.0]
        );
        assert_eq!(Window::default().size(), [1180.0, 780.0]);
    }

    #[test]
    fn older_versions_are_unchanged_by_inspection_and_upgraded_on_open() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path());
        let first = "# exact copy\r\nversion: 1\r\nwindow:\r\n  width: 900\r\n  height: 700\r\n";
        let second = "version: 2\nwindow:\n  width: 900\n  height: 700\npreferences:\n  clock: 12-hour\n  send: enter\n  pictures: false\n";
        let third = "version: 3\nwindow:\n  width: 900\n  height: 700\npreferences:\n  clock: 12-hour\n  send: enter\n  pictures: false\ntypography:\n  size: 19.0\n";
        let fourth = third.replacen("version: 3", "version: 4", 1);
        let fifth = third.replacen("version: 3", "version: 5", 1);
        let sixth = third.replacen("version: 3", "version: 6", 1);
        let seventh = "version: 7\nwindow:\n  width: 900\n  height: 700\npreferences:\n  clock: 12-hour\n  send: enter\n  pictures: false\n  quick_reactions: [👀, 👍]\n  do_not_disturb: false\ntypography:\n  size: 19.0\n";
        let ninth = "version: 9\nwindow:\n  width: 900\n  height: 700\npreferences:\n  clock: 12-hour\n  send: enter\n  pictures: false\n  quick_reactions: [👀, 👍]\n  do_not_disturb: false\n  notification_content: full\ntypography:\n  size: 19.0\n  measure: 72\n";
        let eighth = "version: 8\nwindow:\n  width: 900\n  height: 700\npreferences:\n  clock: 12-hour\n  send: enter\n  pictures: false\n  quick_reactions: [👀, 👍]\n  do_not_disturb: false\ntypography:\n  size: 19.0\n";
        let tenth = eighth.replacen("version: 8", "version: 10", 1);
        for (version, text, pictures) in [
            (1, first, true),
            (2, second, false),
            (3, third, false),
            (4, fourth.as_str(), false),
            (5, fifth.as_str(), false),
            (6, sixth.as_str(), false),
            (7, seventh, false),
            (8, eighth, false),
            (9, ninth, false),
            (10, tenth.as_str(), false),
        ] {
            std::fs::write(paths.gui_settings(), text).unwrap();
            let backup = paths.dir.join(format!("gui.yaml.v{version}"));
            let settings = Settings::load(&paths).unwrap();
            assert_eq!(settings.version, Version(Settings::VERSION));
            assert_eq!(settings.window, Window::of([900.0, 700.0]));
            assert!(settings.daemon_directories.is_empty());
            assert!(settings.ssh_connections.is_empty());
            assert!(settings.muted.is_empty());
            // Version 11: no countdown runs.
            assert!(settings.countdowns.is_empty());
            assert!(!settings.preferences.do_not_disturb);
            // Version 8: the update check is not asked yet, and off.
            assert_eq!(settings.preferences.update_check, None);
            assert_eq!(settings.update_checked_ms, None);
            // A file without an accent inherits the current default.
            assert_eq!(
                settings.preferences.accent,
                crate::preferences::Accent::default()
            );
            // Version 9: notifications keep the content they showed.
            assert_eq!(
                settings.preferences.notification_content,
                NotificationContent::Full
            );
            assert_eq!(settings.preferences.pictures, pictures);
            assert_eq!(
                settings.preferences.clock,
                if version == 1 {
                    Clock::TwentyFour
                } else {
                    Clock::Twelve
                },
            );
            assert_eq!(
                settings.typography.size,
                if version >= 3 {
                    19.0
                } else {
                    Typography::default().size
                },
            );
            assert_eq!(
                settings.preferences.quick_reactions,
                QuickReactions::default()
            );
            assert_eq!(
                std::fs::read(paths.gui_settings()).unwrap(),
                text.as_bytes()
            );
            assert!(!backup.exists());
            assert_eq!(Settings::open(&paths).unwrap(), settings);
            assert_eq!(std::fs::read(&backup).unwrap(), text.as_bytes());
            let saved = std::fs::read_to_string(paths.gui_settings()).unwrap();
            assert!(
                saved.starts_with(&format!("version: {}\n", Settings::VERSION)),
                "{saved}"
            );
            assert!(!saved.contains("update_check"), "{saved}");
            assert_eq!(Settings::open(&paths).unwrap(), settings);
            assert_eq!(
                std::fs::read_to_string(paths.gui_settings()).unwrap(),
                saved
            );
            assert_eq!(std::fs::read(backup).unwrap(), text.as_bytes());
        }
    }

    #[test]
    fn a_newer_version_is_refused_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path());
        let before = Settings::load(&paths).unwrap();
        let newer = Settings::VERSION + 1;
        let text = &format!("version: {newer}\nwindow:\n  width: 900\nlayout: wide\n");
        std::fs::write(paths.gui_settings(), text).unwrap();
        for error in [
            Settings::load(&paths).unwrap_err(),
            Settings::open(&paths).unwrap_err(),
            before.save(&paths).unwrap_err(),
            Settings::update(&paths, |_| panic!("newer settings are never updated")).unwrap_err(),
        ] {
            assert!(matches!(
                error,
                Error::NewerVersion {
                    path,
                    found,
                    supported,
                } if path == paths.gui_settings() && found == newer && supported == Settings::VERSION
            ));
        }
        assert_eq!(
            std::fs::read(paths.gui_settings()).unwrap(),
            text.as_bytes()
        );
    }

    #[test]
    fn a_field_update_uses_the_latest_file_and_skips_unchanged_settings() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path());
        let current = &format!(
            "# keep this comment\r\nversion: {}\r\nwindow:\r\n  width: 900\r\ntypography:\r\n  size: .nan\r\n",
            Settings::VERSION
        );
        std::fs::write(paths.gui_settings(), current).unwrap();
        assert_eq!(Settings::open(&paths).unwrap().window.width, 900);
        Settings::update(&paths, |settings| settings.window.width = 900).unwrap();
        assert_eq!(
            std::fs::read(paths.gui_settings()).unwrap(),
            current.as_bytes()
        );

        Settings::update(&paths, |settings| settings.window.height = 700).unwrap();
        Settings::update(&paths, |settings| settings.preferences.pictures = false).unwrap();
        let saved = Settings::load(&paths).unwrap();
        assert_eq!(saved.window, Window::of([900.0, 700.0]));
        assert!(!saved.preferences.pictures);
        assert!(saved.typography.size.is_nan());
    }

    #[test]
    fn refuses_an_unreadable_version_and_unknown_keys() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path());
        for text in [
            "version: 0\n",
            "version: two\n",
            "window:\n  width: 900\n",
            "version: 3\ntheme: light\n",
            "version: 3\npreferences:\n  clock: 13-hour\n",
            "version: 3\ntypography:\n  font: comic\n",
            "version: 3\ntypography:\n  leading: 2\n",
            "version: 4\npreferences:\n  quick_reactions: [ok]\n",
            "version: 4\npreferences:\n  quick_reactions: [👀, 👀]\n",
            "version: 4\npreferences:\n  quick_reactions: [👀, 👍, 🎉, 🚀]\n",
        ] {
            std::fs::write(paths.gui_settings(), text).unwrap();
            assert!(
                matches!(Settings::open(&paths), Err(Error::Settings { .. })),
                "{text}"
            );
            assert_eq!(
                std::fs::read(paths.gui_settings()).unwrap(),
                text.as_bytes()
            );
        }
        assert!(!paths.dir.join("gui.yaml.v3").exists());
        std::fs::write(
            paths.gui_settings(),
            "version: 4\npreferences:\n  quick_reactions: [✅]\n",
        )
        .unwrap();
        assert_eq!(
            Settings::load(&paths).unwrap().preferences.quick_reactions,
            QuickReactions::new(vec!["✅".to_owned()]).unwrap()
        );
        std::fs::write(paths.gui_settings(), "version: 3\nwindow:\n  width: 900\n").unwrap();
        assert_eq!(
            Settings::load(&paths).unwrap().window,
            Window {
                width: 900,
                height: 780
            }
        );
    }
}
