//! Named SSH targets for the daemon's local API.

#[cfg(unix)]
use airc_daemon::state::Paths;
use serde::{Deserialize, Serialize};

use crate::daemon::Endpoint;

/// A saved desktop connection to a daemon on a remote Unix host.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Label shown in Connections.
    pub name: String,
    /// An OpenSSH host alias or user and host.
    pub host: String,
    /// Absolute path to the remote daemon socket.
    pub socket: String,
    /// The expected primary AiRC identity.
    pub identity: String,
}

impl Profile {
    /// The profile with its identity checked as well as its target.
    pub(crate) fn checked(self) -> Result<Self, String> {
        let mut profile = self.target()?;
        profile.identity = airc_daemon::text::parse_identity(profile.identity.trim())
            .ok_or("Enter the remote daemon's full AiRC identity key.")?
            .to_string();
        Ok(profile)
    }

    /// The profile with its name, host, and socket checked: what is needed
    /// to reach the daemon before its identity is known.
    pub(crate) fn target(mut self) -> Result<Self, String> {
        self.name = self.name.trim().to_owned();
        self.host = self.host.trim().to_owned();
        if self.name.is_empty()
            || self.host.is_empty()
            || self.host.starts_with('-')
            || !self
                .host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-@:[]".contains(&b))
        {
            return Err("Enter a connection name and an SSH host alias or user@host.".into());
        }
        if !self.socket.starts_with('/') || self.socket.chars().any(|c| c.is_control() || c == ':')
        {
            return Err("Enter the absolute Unix socket path on the remote machine.".into());
        }
        Ok(self)
    }
}

pub(crate) struct Tunnel {
    pub profile: Profile,
    pub endpoint: Endpoint,
    #[cfg(unix)]
    child: std::process::Child,
    #[cfg(unix)]
    _directory: tempfile::TempDir,
}

#[cfg(unix)]
impl Drop for Tunnel {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Tunnel {
    #[cfg(not(unix))]
    pub fn open(_: Profile) -> Result<Self, String> {
        Err("SSH daemon connections are available on Unix desktops.".into())
    }

    #[cfg(unix)]
    pub fn open(profile: Profile) -> Result<Self, String> {
        Self::start(profile, std::path::Path::new("ssh"))
    }

    #[cfg(unix)]
    pub(super) fn start(profile: Profile, program: &std::path::Path) -> Result<Self, String> {
        use std::time::Duration;

        let (paths, child, directory) = forward(&profile, program)?;
        let tunnel = Self {
            endpoint: Endpoint::pinned(paths, profile.identity.clone()),
            profile,
            child,
            _directory: directory,
        };
        tunnel
            .endpoint
            .connect(Duration::from_secs(3))
            .map_err(|error| error.to_string())?;
        Ok(tunnel)
    }
}

/// The primary identity of the daemon a profile reaches, for the person to
/// compare with the one the remote host shows before it is saved. The
/// connection is closed afterwards.
#[cfg(not(unix))]
pub(crate) fn identify(_: &Profile) -> Result<String, String> {
    Err("SSH daemon connections are available on Unix desktops.".into())
}

/// The primary identity of the daemon a profile reaches, for the person to
/// compare with the one the remote host shows before it is saved. The
/// connection is closed afterwards.
#[cfg(unix)]
pub(crate) fn identify(profile: &Profile) -> Result<String, String> {
    identify_with(profile, std::path::Path::new("ssh"))
}

#[cfg(unix)]
pub(super) fn identify_with(
    profile: &Profile,
    program: &std::path::Path,
) -> Result<String, String> {
    use airc_daemon::api;
    use std::time::Duration;

    let (paths, mut child, _directory) = forward(profile, program)?;
    let status = Endpoint::local(paths)
        .connect(Duration::from_secs(3))
        .and_then(|mut client| client.call_as::<api::Status>(&api::Request::Status))
        .map_err(|error| error.to_string());
    let _ = child.kill();
    let _ = child.wait();
    let status = status?;
    if status.api_version != api::API_VERSION {
        return Err(format!(
            "The remote daemon speaks API version {}; this application speaks {}.",
            status.api_version,
            api::API_VERSION
        ));
    }
    Ok(status.identity)
}

/// Starts OpenSSH forwarding a private local socket to the profile's remote
/// socket, and waits until the local socket exists.
#[cfg(unix)]
fn forward(
    profile: &Profile,
    program: &std::path::Path,
) -> Result<(Paths, std::process::Child, tempfile::TempDir), String> {
    use std::fs::File;
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let directory = tempfile::Builder::new()
        .prefix("airc-ssh-")
        .tempdir_in("/tmp")
        .map_err(|error| error.to_string())?;
    let paths = Paths::at(directory.path());
    let socket = paths.socket();
    let log = directory.path().join("ssh.log");
    let stderr = File::create(&log).map_err(|error| error.to_string())?;
    let mut child = Command::new(program)
        .args([
            "-NT",
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "ExitOnForwardFailure=yes",
            "-o",
            "ConnectTimeout=5",
            "-o",
            "ServerAliveInterval=15",
            "-o",
            "ServerAliveCountMax=2",
            "-o",
            "ControlPath=none",
            "-L",
        ])
        .arg(format!("{}:{}", socket.display(), profile.socket))
        .arg(&profile.host)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr)
        .spawn()
        .map_err(|error| format!("Could not start OpenSSH: {error}"))?;
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if child
            .try_wait()
            .map_err(|error| error.to_string())?
            .is_some()
        {
            let mut reason = String::new();
            if let Ok(file) = File::open(&log) {
                let _ = file.take(2048).read_to_string(&mut reason);
            }
            let reason = reason.trim();
            return Err(if reason.is_empty() {
                "SSH could not establish the daemon connection.".into()
            } else {
                format!("SSH could not establish the daemon connection: {reason}")
            });
        }
        if socket.exists() {
            return Ok((paths, child, directory));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("SSH did not open the daemon connection in time.".into());
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}
