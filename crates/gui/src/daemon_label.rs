//! The daemon the application is attached to, as the toolbar and the
//! daemon window name it: its name, where it runs, and how the
//! application stands with it.

use std::path::Path;

use crate::widgets::Health;

/// Where a daemon of this computer is, in the daemon menu and the toolbar.
pub(crate) const THIS_COMPUTER: &str = if cfg!(target_os = "macos") {
    "This Mac"
} else {
    "This computer"
};

/// Where an SSH daemon is.
pub(crate) const SSH: &str = "SSH";

/// The name of a local daemon: the launcher's own state directory is the
/// default daemon, any other is named by its folder.
pub(crate) fn local_name(directory: &Path, home: &Path) -> String {
    if directory == home {
        return "Default".to_owned();
    }
    directory
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| directory.display().to_string())
}

/// How the application stands with the daemon it is attached to, as the
/// toolbar and the window's header show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Presence {
    Connected,
    Connecting,
    /// A local daemon that does not answer.
    Stopped,
    /// An SSH daemon that does not answer.
    Unreachable,
}

impl Presence {
    pub(crate) fn of(online: bool, remote: bool, connecting: bool) -> Self {
        match (connecting, online, remote) {
            (true, ..) => Self::Connecting,
            (false, true, _) => Self::Connected,
            (false, false, true) => Self::Unreachable,
            (false, false, false) => Self::Stopped,
        }
    }

    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Connected => "Connected",
            Self::Connecting => "Connecting…",
            Self::Stopped => "Stopped",
            Self::Unreachable => "Unreachable",
        }
    }

    pub(crate) fn health(self) -> Health {
        match self {
            Self::Connected => Health::Good,
            Self::Connecting => Health::Waiting,
            Self::Stopped => Health::Off,
            Self::Unreachable => Health::Failed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_daemon_is_named_by_its_folder_and_the_launcher_s_is_the_default() {
        let home = Path::new("/Users/a/Library/Application Support/airc");
        assert_eq!(local_name(home, home), "Default");
        assert_eq!(local_name(Path::new("/srv/airc-test"), home), "airc-test");
        assert_eq!(Presence::of(false, true, false).word(), "Unreachable");
        assert_eq!(Presence::of(false, false, false).word(), "Stopped");
        assert_eq!(Presence::of(true, true, true), Presence::Connecting);
    }
}
