//! `gui.yaml`: what the desktop client keeps between runs.

use airc_daemon::settings;
use airc_daemon::state::{Error, Paths};
use serde::{Deserialize, Serialize};

use crate::preferences::Preferences;
use crate::typography::Typography;

/// Settings of the desktop client.
#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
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
    pub const VERSION: u32 = 3;

    /// Reads `gui.yaml`. The defaults when there is none.
    pub fn load(paths: &Paths) -> Result<Self, Error> {
        settings::load(&paths.gui_settings(), Self::VERSION)
    }

    /// Replaces `gui.yaml`.
    pub fn save(&self, paths: &Paths) -> Result<(), Error> {
        settings::save(&paths.gui_settings(), self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            "version: 3\nwindow:\n  width: 900\n  height: 701\npreferences:\n  clock: 24-hour\n  send: enter\n  pictures: true\ntypography:\n  font: lato\n  size: 15.0\n  line_height: 1.45\n  measure: 90\n  paragraph_gap: 0.5\n  message_gap: 8.0\n  group_gap: 14.0\n"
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
    fn refuses_another_version_and_unknown_keys() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path());
        for text in [
            "version: 2\n",
            "window:\n  width: 900\n",
            "version: 3\ntheme: light\n",
            "version: 3\npreferences:\n  clock: 13-hour\n",
            "version: 3\ntypography:\n  font: comic\n",
            "version: 3\ntypography:\n  leading: 2\n",
        ] {
            std::fs::write(paths.gui_settings(), text).unwrap();
            assert!(
                matches!(Settings::load(&paths), Err(Error::Settings { .. })),
                "{text}"
            );
        }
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
