//! `gui.yaml`: what the desktop client keeps between runs.

use airc_daemon::settings::{self, Loaded, Upgrade};
use airc_daemon::state::{Error, Paths};
use serde::{Deserialize, Serialize};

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
    /// Fonts, sizes, and spacing of text.
    pub typography: Typography,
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

impl Settings {
    /// Version of `gui.yaml`.
    pub const VERSION: u32 = 4;

    /// One step per earlier version, from 1 on. Versions 2, 3, and 4 each
    /// added a key that has a default (`preferences`, `typography`,
    /// `preferences.quick_reactions`), so no step changes a key.
    const UPGRADES: &[Upgrade] = &[|_| {}, |_| {}, |_| {}];

    /// Reads `gui.yaml`: the defaults when there is none, and an older
    /// version as this build reads it. A file of a newer version gives the
    /// defaults; [`Settings::newer`] tells that case apart.
    pub fn load(paths: &Paths) -> Result<Self, Error> {
        Ok(
            match settings::load_upgrading(&paths.gui_settings(), Self::VERSION, Self::UPGRADES)? {
                Loaded::Current(settings) | Loaded::Upgraded(settings, _) => settings,
                Loaded::Newer(_) => Self::default(),
            },
        )
    }

    /// The version of `gui.yaml` when a newer build wrote it. This build
    /// then runs on the defaults and leaves the file as it is.
    pub fn newer(paths: &Paths) -> Option<u32> {
        match settings::load_upgrading::<Self>(&paths.gui_settings(), Self::VERSION, Self::UPGRADES)
        {
            Ok(Loaded::Newer(version)) => Some(version),
            _ => None,
        }
    }

    /// Replaces `gui.yaml`, which upgrades a file of an older version.
    /// A file of a newer version is kept and the call fails.
    pub fn save(&self, paths: &Paths) -> Result<(), Error> {
        let path = paths.gui_settings();
        if let Some(version) = Self::newer(paths) {
            return Err(Error::Settings {
                path,
                reason: format!(
                    "version {version} was written by a newer build; this build reads up to \
                     version {} and leaves the file unchanged",
                    Self::VERSION
                ),
            });
        }
        settings::save(&path, self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preferences::QuickReactions;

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
            "version: 4\nwindow:\n  width: 900\n  height: 701\npreferences:\n  clock: 24-hour\n  send: enter\n  pictures: true\n  quick_reactions:\n  - 👀\n  - 👍\ntypography:\n  font: lato\n  size: 15.0\n  line_height: 1.45\n  measure: 90\n  paragraph_gap: 0.5\n  message_gap: 8.0\n  group_gap: 14.0\n"
        );
        assert_eq!(Settings::load(&paths).unwrap(), settings);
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
    fn older_versions_are_read_and_upgraded_when_saved() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path());
        let first = "version: 1\nwindow:\n  width: 900\n  height: 700\n";
        let second = "version: 2\nwindow:\n  width: 900\n  height: 700\npreferences:\n  clock: 12-hour\n  send: enter\n  pictures: false\n";
        let third = "version: 3\nwindow:\n  width: 900\n  height: 700\npreferences:\n  clock: 12-hour\n  send: enter\n  pictures: false\ntypography:\n  size: 15.0\n";
        for (text, pictures) in [(first, true), (second, false), (third, false)] {
            std::fs::write(paths.gui_settings(), text).unwrap();
            let settings = Settings::load(&paths).unwrap();
            assert_eq!(settings.version, Version(Settings::VERSION));
            assert_eq!(settings.window, Window::of([900.0, 700.0]));
            assert_eq!(settings.preferences.pictures, pictures);
            assert_eq!(settings.typography, Typography::default());
            assert_eq!(
                settings.preferences.quick_reactions,
                QuickReactions::default()
            );
            assert_eq!(Settings::newer(&paths), None);
            // Reading changes nothing on disk.
            assert_eq!(std::fs::read_to_string(paths.gui_settings()).unwrap(), text);
            settings.save(&paths).unwrap();
            let saved = std::fs::read_to_string(paths.gui_settings()).unwrap();
            assert!(saved.starts_with("version: 4\n"), "{saved}");
            assert_eq!(Settings::load(&paths).unwrap(), settings);
        }
        // A key the older version did not have is still refused.
        std::fs::write(paths.gui_settings(), "version: 2\ntheme: light\n").unwrap();
        assert!(matches!(
            Settings::load(&paths),
            Err(Error::Settings { .. })
        ));
    }

    #[test]
    fn a_newer_version_gives_the_defaults_and_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path());
        let text = "version: 5\nwindow:\n  width: 900\nlayout: wide\n";
        std::fs::write(paths.gui_settings(), text).unwrap();
        assert_eq!(Settings::load(&paths).unwrap(), Settings::default());
        assert_eq!(Settings::newer(&paths), Some(5));
        assert!(matches!(
            Settings::default().save(&paths),
            Err(Error::Settings { .. })
        ));
        assert_eq!(std::fs::read_to_string(paths.gui_settings()).unwrap(), text);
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
                matches!(Settings::load(&paths), Err(Error::Settings { .. })),
                "{text}"
            );
        }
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
