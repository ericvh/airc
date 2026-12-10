//! Daemons on remote Unix hosts reached through OpenSSH: named targets,
//! discovery of the remote user's daemon sockets, and a forwarded local
//! socket pinned to the expected primary identity. The desktop can also
//! set up a keyless mailbox as a service on a remote host.
//!
//! OpenSSH is started as `ssh` with batch mode and strict host key
//! checking: it never prompts, and a host it does not know is refused.

use airc_state::Paths;
use serde::{Deserialize, Serialize};

use crate::connection::Target;

mod mailbox;

pub use mailbox::{DockerMailbox, MailboxReady, RemoteMailbox};

/// A saved desktop connection to a daemon on a remote Unix host.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoteDaemon {
    /// Label shown in Connections.
    pub name: String,
    /// An OpenSSH host alias or user and host.
    pub host: String,
    /// Absolute path to the remote daemon socket.
    pub socket: String,
    /// The expected primary AiRC identity.
    pub identity: String,
}

impl RemoteDaemon {
    /// The profile with its identity checked as well as its target.
    pub fn checked(self) -> Result<Self, String> {
        let mut profile = self.target()?;
        profile.identity = crate::text::parse_identity(profile.identity.trim())
            .ok_or("Enter the remote daemon's full AiRC identity key.")?
            .to_string();
        Ok(profile)
    }

    /// The profile with its name, host, and socket checked: what is needed
    /// to reach the daemon before its identity is known.
    pub fn target(self) -> Result<Self, String> {
        let profile = self.host()?;
        if !socket_path(&profile.socket) {
            return Err("Enter the absolute Unix socket path on the remote machine.".into());
        }
        Ok(profile)
    }

    /// The profile with its name and host checked: what is needed to look
    /// for daemons on the host.
    pub fn host(mut self) -> Result<Self, String> {
        self.name = self.name.trim().to_owned();
        self.host = self.host.trim().to_owned();
        self.socket = self.socket.trim().to_owned();
        if self.name.is_empty() || !valid_host(&self.host) {
            return Err("Enter a connection name and an SSH host alias or user@host.".into());
        }
        Ok(self)
    }
}

fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && !host.starts_with('-')
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-@:[]".contains(&b))
}

/// Whether `path` can name a remote socket in an OpenSSH forward.
fn socket_path(path: &str) -> bool {
    path.starts_with('/') && !path.chars().any(|c| c.is_control() || c == ':')
}

/// A daemon socket found on a remote host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// Absolute path of the socket on the host.
    pub socket: String,
    /// The identity the host's discovery registry gives for it; none for a
    /// socket found at a default place.
    pub identity: Option<String>,
}

/// The POSIX shell script that lists the daemon sockets of the remote
/// user: the records of the running daemons' discovery registry, then the
/// sockets in the default state directories. It reads files and writes
/// nothing; the remote login shell only starts `sh -s`. The directory and
/// file names come from [`airc_state::UNIX_BASES`],
/// [`airc_state::DIRECTORY`], [`crate::discovery::DIRECTORY`],
/// [`crate::discovery::PREFIX`], and [`airc_state::SOCKET`].
pub fn discovery_script() -> String {
    let registry = crate::discovery::DIRECTORY;
    let prefix = crate::discovery::PREFIX;
    let socket = airc_state::SOCKET;
    let bases: Vec<String> = airc_state::UNIX_BASES
        .iter()
        .map(|base| {
            let home = format!("$HOME/{}", base.home);
            let base = match base.variable {
                Some(variable) => format!("${{{variable}:-{home}}}"),
                None => home,
            };
            format!("\"{base}/{}\"", airc_state::DIRECTORY)
        })
        .collect();
    format!(
        r#"for base in {bases}; do
  for record in "$base"/{registry}/{prefix}*; do
    [ -f "$record" ] || continue
    printf 'record '
    head -c {record_bytes} "$record"
    printf '\n'
  done
  if [ -S "$base/{socket}" ]; then
    printf 'socket %s\n' "$base/{socket}"
  fi
done
exit 0
"#,
        bases = bases.join(" "),
        record_bytes = crate::discovery::RECORD_BYTES,
    )
}

/// The most the discovery script's output is read.
#[cfg(unix)]
const DISCOVERY_BYTES: u64 = 256 * 1024;

/// The daemon sockets in the output of [`discovery_script`]: those of registry
/// records first, each once. The output is the remote host's: a line that
/// does not parse or names no usable socket is left out.
#[cfg_attr(not(unix), allow(dead_code))]
fn found(output: &str) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    let mut add = |entry: Found| {
        if !found.iter().any(|known| known.socket == entry.socket) {
            found.push(entry);
        }
    };
    let mut defaults = Vec::new();
    for line in output.lines() {
        if let Some(record) = line.strip_prefix("record ") {
            let Ok(daemon) = serde_json::from_str::<crate::discovery::LocalDaemon>(record) else {
                continue;
            };
            let Some(identity) = crate::text::parse_identity(&daemon.identity) else {
                continue;
            };
            let socket = Paths::at(&daemon.directory).socket();
            let Some(socket) = socket.to_str().filter(|socket| socket_path(socket)) else {
                continue;
            };
            add(Found {
                socket: socket.to_owned(),
                identity: Some(identity.to_string()),
            });
        } else if let Some(socket) = line.strip_prefix("socket ")
            && socket_path(socket)
        {
            defaults.push(Found {
                socket: socket.to_owned(),
                identity: None,
            });
        }
    }
    for entry in defaults {
        add(entry);
    }
    found
}

/// The daemon sockets of the remote user on the profile's host.
#[cfg(not(unix))]
pub fn discover(_: &RemoteDaemon) -> Result<Vec<Found>, String> {
    Err("SSH daemon connections are available on Unix desktops.".into())
}

/// The daemon sockets of the remote user on the profile's host.
#[cfg(unix)]
pub fn discover(profile: &RemoteDaemon) -> Result<Vec<Found>, String> {
    discover_with(profile, std::path::Path::new("ssh"))
}

/// [`discover`] with the OpenSSH program at `program`.
#[cfg(unix)]
pub fn discover_with(
    profile: &RemoteDaemon,
    program: &std::path::Path,
) -> Result<Vec<Found>, String> {
    let output = run_script(
        &profile.host,
        program,
        &discovery_script(),
        std::time::Duration::from_secs(10),
        DISCOVERY_BYTES,
        "SSH could not reach the host",
    )?;
    Ok(found(&output))
}

#[cfg(unix)]
fn run_script(
    host: &str,
    program: &std::path::Path,
    script: &str,
    wait: std::time::Duration,
    max_bytes: u64,
    failure: &str,
) -> Result<String, String> {
    let mut command = std::process::Command::new(program);
    command
        .args([
            "-T",
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "ConnectTimeout=5",
            "-o",
            "ControlPath=none",
            "-o",
            "ClearAllForwardings=yes",
            "-o",
            "ForwardAgent=no",
            "--",
        ])
        .arg(host)
        .args(["sh", "-s"]);
    script_output(&mut command, script, wait, max_bytes, failure)
}

#[cfg(unix)]
fn script_output(
    command: &mut std::process::Command,
    script: &str,
    wait: std::time::Duration,
    max_bytes: u64,
    failure: &str,
) -> Result<String, String> {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("{failure}: {error}"))?;
    // The script is far smaller than a pipe's buffer.
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(script.as_bytes());
    }
    let output = crate::process::collect_within(child, Some(wait), max_bytes)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("{failure}: The command did not finish in time."))?;
    // Text that is not UTF-8 counts as no text.
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap_or_default();
    let status = output.status;
    let (output, reason) = (text(output.stdout), text(output.stderr));
    if !status.success() {
        let reason: String = reason.trim().chars().take(2048).collect();
        return Err(if reason.is_empty() {
            format!("{failure}.")
        } else {
            format!("{failure}: {reason}")
        });
    }
    Ok(output)
}

/// An OpenSSH process forwarding a private local socket to a profile's
/// remote socket. Dropping it ends the process.
pub struct Tunnel {
    /// The profile reached.
    pub profile: RemoteDaemon,
    /// The forwarded socket, pinned to the profile's identity.
    pub target: Target,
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
    /// Forwards a local socket to the profile's remote socket and checks
    /// that the daemon there answers as the profile's identity.
    #[cfg(not(unix))]
    pub fn open(_: RemoteDaemon) -> Result<Self, String> {
        Err("SSH daemon connections are available on Unix desktops.".into())
    }

    /// Forwards a local socket to the profile's remote socket and checks
    /// that the daemon there answers as the profile's identity.
    #[cfg(unix)]
    pub fn open(profile: RemoteDaemon) -> Result<Self, String> {
        Self::start(profile, std::path::Path::new("ssh"))
    }

    /// [`Tunnel::open`] with the OpenSSH program at `program`.
    #[cfg(unix)]
    pub fn start(profile: RemoteDaemon, program: &std::path::Path) -> Result<Self, String> {
        use std::time::Duration;

        let (paths, child, directory) = forward(&profile, program)?;
        let tunnel = Self {
            target: Target::pinned(paths, profile.identity.clone()),
            profile,
            child,
            _directory: directory,
        };
        tunnel
            .target
            .connect(Duration::from_secs(3))
            .map_err(|error| error.to_string())?;
        Ok(tunnel)
    }
}

/// The primary identity of the daemon a profile reaches, for the person to
/// compare with the one the remote host shows before it is saved. The
/// connection is closed afterwards.
#[cfg(not(unix))]
pub fn identify(_: &RemoteDaemon) -> Result<String, String> {
    Err("SSH daemon connections are available on Unix desktops.".into())
}

/// The primary identity of the daemon a profile reaches, for the person to
/// compare with the one the remote host shows before it is saved. The
/// connection is closed afterwards.
#[cfg(unix)]
pub fn identify(profile: &RemoteDaemon) -> Result<String, String> {
    identify_with(profile, std::path::Path::new("ssh"))
}

/// [`identify`] with the OpenSSH program at `program`.
#[cfg(unix)]
pub fn identify_with(profile: &RemoteDaemon, program: &std::path::Path) -> Result<String, String> {
    use crate::api;
    use std::time::Duration;

    let (paths, mut child, _directory) = forward(profile, program)?;
    let status = Target::local(paths)
        .connect(Duration::from_secs(3))
        .and_then(|mut client| client.call_as::<api::Status>(&api::Request::Status))
        .map_err(|error| error.to_string());
    let _ = child.kill();
    let _ = child.wait();
    let status = status?;
    crate::client::check_version(&status).map_err(|error| error.to_string())?;
    Ok(status.identity)
}

/// Starts OpenSSH forwarding a private local socket to the profile's remote
/// socket, and waits until the local socket exists.
#[cfg(unix)]
fn forward(
    profile: &RemoteDaemon,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_discovery_script_names_exactly_the_state_and_registry_locations() {
        let script = discovery_script();
        let bases: Vec<&str> = script
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("for base in "))
            .and_then(|line| line.strip_suffix("; do"))
            .unwrap()
            .split('"')
            .filter(|part| !part.trim().is_empty())
            .collect();
        assert_eq!(
            bases,
            [
                "$HOME/Library/Application Support/airc",
                "${XDG_STATE_HOME:-$HOME/.local/state}/airc",
            ]
        );
        assert_eq!(bases.len(), airc_state::UNIX_BASES.len());
        for (quoted, base) in bases.iter().zip(airc_state::UNIX_BASES) {
            assert!(quoted.contains(base.home));
            assert!(base.variable.is_none_or(|name| quoted.contains(name)));
            assert!(quoted.ends_with(&format!("/{}", airc_state::DIRECTORY)));
            // Each part is placed inside double quotes unescaped.
            assert!(!base.home.contains(['"', '`', '\\', '$']));
        }
        let registry = format!(
            "\"$base\"/{}/{}*",
            crate::discovery::DIRECTORY,
            crate::discovery::PREFIX
        );
        assert!(script.contains(&registry), "{script}");
        assert!(script.contains(&format!("head -c {} ", crate::discovery::RECORD_BYTES)));
        let socket = format!("\"$base/{}\"", airc_state::SOCKET);
        assert_eq!(script.matches(&socket).count(), 2, "{script}");
        assert_eq!(
            airc_state::Paths::at("/x").socket(),
            std::path::Path::new("/x").join(airc_state::SOCKET)
        );
    }

    #[test]
    fn registry_records_come_before_default_sockets_and_bad_lines_are_left_out() {
        let identity = "0001:".to_owned() + &"ab".repeat(32);
        let record = |directory: &str| {
            format!(
                "record {}",
                serde_json::json!({ "directory": directory, "identity": identity, "pid": 7 })
            )
        };
        let output = [
            "socket /home/a/.local/state/airc/daemon.sock".to_owned(),
            record("/home/a/.local/state/airc"),
            record("/srv/airc-test"),
            record("relative/airc"),
            "record {not json".to_owned(),
            record("/srv/with:colon"),
            "socket relative.sock".to_owned(),
            "socket /home/a/Library/Application Support/airc/daemon.sock".to_owned(),
            "something else".to_owned(),
        ]
        .join("\n");
        let found = found(&output);
        let identity = crate::text::parse_identity(&identity).map(|key| key.to_string());
        assert_eq!(
            found,
            [
                Found {
                    socket: "/home/a/.local/state/airc/daemon.sock".into(),
                    identity: identity.clone(),
                },
                Found {
                    socket: "/srv/airc-test/daemon.sock".into(),
                    identity,
                },
                Found {
                    socket: "/home/a/Library/Application Support/airc/daemon.sock".into(),
                    identity: None,
                },
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_discovery_script_reads_the_registry_and_default_sockets_of_the_remote_user() {
        use std::os::unix::fs::PermissionsExt;

        let home = tempfile::tempdir().unwrap();
        let state = home.path().join("state/airc");
        std::fs::create_dir_all(state.join("running-v1")).unwrap();
        let identity = "0001:".to_owned() + &"cd".repeat(32);
        let daemon = home.path().join("other");
        std::fs::write(
            state.join("running-v1/daemon-1"),
            serde_json::json!({ "directory": daemon, "identity": identity, "pid": 7 }).to_string(),
        )
        .unwrap();
        let _listener = std::os::unix::net::UnixListener::bind(state.join("daemon.sock")).unwrap();
        // OpenSSH runs the command on the host; this one runs it here, in
        // the temporary home.
        let program = home.path().join("ssh-fixture");
        std::fs::write(
            &program,
            format!(
                "#!/bin/sh\nHOME='{}' XDG_STATE_HOME='{}' exec /bin/sh -s\n",
                home.path().display(),
                home.path().join("state").display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let profile = RemoteDaemon {
            host: "airc-test".into(),
            ..RemoteDaemon::default()
        };
        let found = discover_with(&profile, &program).unwrap();
        assert_eq!(
            found
                .iter()
                .map(|found| found.socket.clone())
                .collect::<Vec<_>>(),
            [
                daemon.join("daemon.sock").display().to_string(),
                state.join("daemon.sock").display().to_string(),
            ]
        );
        assert!(found[0].identity.is_some() && found[1].identity.is_none());

        std::fs::write(
            &program,
            "#!/bin/sh\necho 'Host key verification failed.' >&2\nexit 255\n",
        )
        .unwrap();
        assert_eq!(
            discover_with(&profile, &program),
            Err("SSH could not reach the host: Host key verification failed.".into())
        );
    }
}
