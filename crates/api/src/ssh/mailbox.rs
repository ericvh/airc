//! Provision a keyless mailbox through a trusted SSH account.

use serde::Deserialize;

/// A keyless mailbox on the desktop's Docker engine or on an SSH host.
#[cfg_attr(not(unix), allow(dead_code))]
pub struct DockerMailbox {
    host: Option<String>,
    name: String,
    image: String,
}

impl DockerMailbox {
    /// Checks the container name, local image reference and optional SSH host.
    pub fn new(host: Option<&str>, name: &str, image: &str) -> Result<Self, &'static str> {
        let host = host.map(checked_host).transpose()?;
        let name = checked_name(name)?;
        let image = image.trim();
        if image.is_empty()
            || image.len() > 255
            || image.starts_with('-')
            || !image
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-:/@".contains(&b))
        {
            return Err("Enter a Docker image name, tag or digest.");
        }
        Ok(Self {
            host,
            name,
            image: image.to_owned(),
        })
    }

    /// Starts or reuses a mailbox on the chosen host's Docker engine.
    #[cfg(unix)]
    pub fn start(&self, sponsor_addr: &str) -> Result<MailboxReady, String> {
        use std::path::Path;
        use std::time::Duration;
        let routes = SponsorRoutes::new(sponsor_addr)?;
        if routes.sponsor.relays.is_empty() {
            return Err(
                "Docker mailboxes need an advertised relay that the container can reach.".into(),
            );
        }
        let script = self.script(&routes);
        check_script_size(&script)?;
        let limit = Duration::from_secs(45);
        let bytes = 32 * 1024;
        let failure = "Docker mailbox setup failed";
        let output = if let Some(host) = &self.host {
            super::run_script(host, Path::new("ssh"), &script, limit, bytes, failure)?
        } else {
            super::script_output(
                std::process::Command::new("/bin/sh").arg("-s"),
                &script,
                limit,
                bytes,
                failure,
            )?
        };
        routes.ready(&output)
    }

    /// Starts or reuses a mailbox on the chosen host's Docker engine.
    #[cfg(not(unix))]
    pub fn start(&self, _: &str) -> Result<MailboxReady, String> {
        Err("Docker mailbox setup is available on macOS and Linux desktops.".into())
    }

    #[cfg(unix)]
    fn script(&self, routes: &SponsorRoutes) -> String {
        let arguments = routes.arguments();
        format!(
            "name={}\nimage={}\narguments={}\nset -- {arguments}\n{}",
            shell_word(&self.name),
            shell_word(&self.image),
            shell_word(&arguments),
            include_str!("setup-docker-mailbox.sh"),
        )
    }
}

/// A mailbox service on a Linux SSH host.
#[derive(Clone, Debug)]
#[cfg_attr(not(unix), allow(dead_code))]
pub struct RemoteMailbox {
    host: String,
    name: String,
}

/// The public values the sponsoring daemon uses to register a running mailbox.
#[derive(Debug, Deserialize)]
pub struct MailboxReady {
    /// The mailbox's peer address.
    pub addr: String,
    /// The key the mailbox proves on its peer connection.
    pub peer_auth_key: String,
}

impl RemoteMailbox {
    /// Checks the SSH host and the name of the service in that account.
    pub fn new(host: &str, name: &str) -> Result<Self, &'static str> {
        Ok(Self {
            host: checked_host(host)?,
            name: checked_name(name)?,
        })
    }

    /// Starts or reuses the mailbox for the sponsor's public daemon address.
    #[cfg(unix)]
    pub fn start(&self, sponsor_addr: &str) -> Result<MailboxReady, String> {
        use std::path::Path;
        use std::time::Duration;

        let routes = SponsorRoutes::new(sponsor_addr)?;
        let script = self.script(&routes);
        check_script_size(&script)?;
        let output = super::run_script(
            &self.host,
            Path::new("ssh"),
            &script,
            Duration::from_secs(40),
            32 * 1024,
            "Mailbox setup failed on the SSH host",
        )?;
        routes.ready(&output)
    }

    /// Starts or reuses the mailbox for the sponsor's public daemon address.
    #[cfg(not(unix))]
    pub fn start(&self, _: &str) -> Result<MailboxReady, String> {
        Err("SSH mailbox setup is available on macOS and Linux desktops.".into())
    }

    #[cfg(unix)]
    fn script(&self, routes: &SponsorRoutes) -> String {
        format!(
            "name={}\narguments={}\n{}",
            shell_word(&self.name),
            shell_word(&routes.arguments()),
            include_str!("setup-mailbox.sh"),
        )
    }
}

fn checked_host(host: &str) -> Result<String, &'static str> {
    let host = host.trim();
    super::valid_host(host)
        .then(|| host.to_owned())
        .ok_or("Enter an SSH host alias or user@host.")
}

fn checked_name(name: &str) -> Result<String, &'static str> {
    let name = name.trim();
    if name.is_empty()
        || name.len() > 32
        || name.starts_with('-')
        || !name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(
            "Use 1–32 lowercase letters, digits, or hyphens for the mailbox name. Start with a letter or digit.",
        );
    }
    Ok(name.to_owned())
}

#[cfg(unix)]
fn check_script_size(script: &str) -> Result<(), String> {
    if script.len() > 8 * 1024 {
        return Err("The sponsor address is too large for mailbox setup.".into());
    }
    Ok(())
}

#[cfg(unix)]
fn shell_word(word: &str) -> String {
    format!("'{}'", word.replace('\'', "'\"'\"'"))
}

#[cfg(unix)]
struct SponsorRoutes {
    sponsor: airc_net::PeerAddr,
}

#[cfg(unix)]
impl SponsorRoutes {
    fn arguments(&self) -> String {
        let mut args = vec!["--peer".to_owned(), crate::text::peer_addr(&self.sponsor)];
        if self.sponsor.relays.is_empty() {
            args.push("--no-relay".to_owned());
        } else {
            args.push("--relay-only".to_owned());
            for relay in &self.sponsor.relays {
                args.push("--relay".to_owned());
                args.push(relay.clone());
            }
        }
        args.iter()
            .map(|arg| shell_word(arg))
            .collect::<Vec<_>>()
            .join(" ")
    }
    fn new(addr: &str) -> Result<Self, String> {
        let mut sponsor = crate::text::parse_peer_addr(addr)
            .ok_or("The daemon did not return a usable peer address.")?;
        sponsor.relays.sort();
        sponsor.relays.dedup();
        if sponsor.relays.is_empty() {
            sponsor
                .direct
                .retain(|addr| !addr.ip().is_loopback() && !addr.ip().is_unspecified());
            if sponsor.direct.is_empty() {
                return Err("The sponsoring daemon needs a relay or an address reachable from the mailbox host.".into());
            }
        } else {
            sponsor.direct.clear();
        }
        Ok(Self { sponsor })
    }

    fn ready(&self, output: &str) -> Result<MailboxReady, String> {
        #[derive(Deserialize)]
        struct Response {
            result: MailboxReady,
        }
        let line = output
            .lines()
            .find_map(|line| line.strip_prefix("airc-mailbox-ready "))
            .ok_or("The host did not report a ready mailbox.")?;
        let mut ready = serde_json::from_str::<Response>(line)
            .map_err(|_| "The host returned an invalid mailbox status.")?
            .result;
        let mut addr = crate::text::parse_peer_addr(&ready.addr)
            .ok_or("The host returned an invalid mailbox address.")?;
        if crate::text::parse_peer_auth_key(&ready.peer_auth_key).is_none() {
            return Err("The host returned an invalid mailbox peer authentication key.".into());
        }
        if !self.sponsor.relays.is_empty() {
            addr.relays
                .retain(|relay| self.sponsor.relays.contains(relay));
            if addr.relays.is_empty() {
                return Err("The mailbox started without connecting to a sponsor relay. Check the relay from the mailbox host, restart the mailbox, and retry.".into());
            }
            addr.direct.clear();
            ready.addr = crate::text::peer_addr(&addr);
        }
        Ok(ready)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::process::{Command, Output, Stdio};

    use airc_crypto::{OsEntropy, Suite, suites::Hybrid};
    use airc_net::{PeerAddr, PeerId};

    use super::{DockerMailbox, RemoteMailbox, SponsorRoutes};

    fn command(dir: &Path, name: &str, body: &str) {
        let path = dir.join(name);
        fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn run(home: &Path, script: &str, linger: &str, startup: &str) -> Output {
        let mut child = Command::new("/bin/sh")
            .env_clear()
            .env("HOME", home)
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", home.join("bin").display()),
            )
            .env("AIRC_TEST_LINGER", linger)
            .env("AIRC_TEST_READY", startup)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(script.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    #[test]
    fn docker_setup_reuses_the_container_and_refuses_unrelated_resources() {
        let directory = tempfile::tempdir().unwrap();
        let home = directory.path();
        let bin = home.join("bin");
        fs::create_dir(&bin).unwrap();
        command(
            &bin,
            "docker",
            r#"
if [ "$1" = context ]; then
    if [ "$2" = show ]; then echo desktop-linux; else echo unix:///test/docker.sock; fi
    exit
fi
[ "$1" = --host ] && [ "$2" = unix:///test/docker.sock ]
shift 2
case "$1:$2" in
    info:--format) echo linux ;;
    image:inspect) echo sha256:test-image ;;
    volume:inspect) cat "$HOME/volume" ;;
    volume:create) echo '1 local' > "$HOME/volume" ;;
    container:inspect)
        case "$4" in
            *StartedAt*) echo 2026-12-10T12:00:00.000000000Z ;;
            *State.Running*) cat "$HOME/running" 2>/dev/null || echo false ;;
            *) cat "$HOME/container" ;;
        esac ;;
    container:create)
        printf '%s\n' "$@" > "$HOME/create-args"
        for option in "$@"; do
            case "$option" in
                io.airc.mailbox.arguments=*) arguments=${option#*=} ;;
            esac
        done
        printf '%s\n' test-container sha256:test-image 1 "$arguments" airc-mailbox-office > "$HOME/container" ;;
    container:start) echo true >> "$HOME/running" ;;
    container:logs)
        [ "$3" = --since ] && [ "$4" = 2026-12-10T12:00:00.000000000Z ]
        printf '%s\n' "$AIRC_TEST_READY" ;;
    *) exit 1 ;;
esac
"#,
        );
        let docker = DockerMailbox::new(None, "office", "airc-mailbox:local").unwrap();
        assert!(DockerMailbox::new(Some("-oTest=yes"), "office", "airc:local").is_err());
        assert!(DockerMailbox::new(None, "office", "--privileged").is_err());
        let relay = "https://relay.example.test/".to_owned();
        let mut sponsor = PeerAddr {
            peer: PeerId(vec![4; 32]),
            relays: vec![relay.clone()],
            direct: vec!["192.0.2.2:4001".parse().unwrap()],
        };
        let plan = SponsorRoutes::new(&crate::text::peer_addr(&sponsor)).unwrap();
        let script = docker.script(&plan);
        let (_, key) = Hybrid.sig_keygen(&mut OsEntropy).unwrap();
        let mailbox_addr = crate::text::peer_addr(&PeerAddr {
            peer: PeerId(vec![6; 32]),
            relays: vec![relay],
            direct: Vec::new(),
        });
        let startup = serde_json::json!({
            "ok": true, "result": {"addr": mailbox_addr, "peer_auth_key": crate::text::peer_auth_key(&key)}
        }).to_string();

        let volume = home.join("volume");
        fs::write(&volume, "someone-elses-volume").unwrap();
        let refused = run(home, &script, "", &startup);
        assert!(!refused.status.success());
        assert!(!home.join("container").exists());
        fs::remove_file(&volume).unwrap();

        let first = run(home, &script, "", &startup);
        assert!(
            first.status.success(),
            "{}",
            String::from_utf8_lossy(&first.stderr)
        );
        let ready = plan.ready(&String::from_utf8_lossy(&first.stdout)).unwrap();
        assert_eq!(ready.addr, mailbox_addr);
        let routes = crate::text::parse_peer_addr(&ready.addr).unwrap();
        assert_eq!(routes.relays, plan.sponsor.relays);
        let args = fs::read_to_string(home.join("create-args")).unwrap();
        assert!(args.contains("--restart\nunless-stopped\n"));
        assert!(args.contains("source=airc-mailbox-office,target=/var/lib/airc-mailbox"));
        assert!(args.contains("--user\n65532:65532\n--read-only\n"));
        assert!(args.contains("--relay-only\n"));
        assert!(!args.contains("--publish"));

        let retried = run(home, &script, "", &startup);
        assert!(retried.status.success());
        assert_eq!(retried.stdout, first.stdout);
        assert_eq!(fs::read_to_string(home.join("running")).unwrap(), "true\n");
        sponsor.peer = PeerId(vec![5; 32]);
        let conflicting = SponsorRoutes::new(&crate::text::peer_addr(&sponsor)).unwrap();
        let refused = run(home, &docker.script(&conflicting), "", &startup);
        assert!(!refused.status.success());
        assert!(String::from_utf8_lossy(&refused.stderr).contains("different setup"));
        assert_eq!(fs::read_to_string(home.join("create-args")).unwrap(), args);
    }

    #[test]
    fn remote_setup_reuses_its_service_and_preserves_a_conflicting_setup() {
        let directory = tempfile::tempdir().unwrap();
        let home = directory.path();
        let bin = home.join("bin");
        fs::create_dir(&bin).unwrap();
        command(&bin, "uname", "echo Linux");
        command(&bin, "loginctl", "echo \"$AIRC_TEST_LINGER\"");
        // Translate the GNU no-target-directory flag for a macOS test host.
        command(&bin, "ln", "shift; exec /bin/ln \"$@\"");
        command(
            &bin,
            "airc",
            r#"
if [ "$*" = '--no-input mailbox register --help' ]; then exit 0; fi
printf '%s\n' "$$" > "$HOME/pid"
printf '%s\n' "$@" > "$HOME/arguments"
printf '%s\n' "$AIRC_TEST_READY"
"#,
        );
        command(
            &bin,
            "systemctl",
            r#"
[ "$1" = --user ]
case "$2" in
    show-environment|daemon-reload) exit 0 ;;
    show)
        case "$4" in
            --property=FragmentPath)
                unit="$HOME/.config/systemd/user/$3"
                if [ -f "$unit" ]; then printf '%s\n' "$unit"; fi ;;
            --property=MainPID) cat "$HOME/pid" ;;
        esac ;;
    enable)
        [ "$3" = --now ]
        [ "$4" = airc-mailbox-office.service ]
        if [ ! -f "$HOME/pid" ]; then "$HOME/.local/state/airc-mailboxes/office/run"; fi ;;
    *) exit 1 ;;
esac
"#,
        );

        let remote = RemoteMailbox::new("user@example.test", "office").unwrap();
        assert!(RemoteMailbox::new("-oTest=yes", "office").is_err());
        assert!(RemoteMailbox::new("example.test", "../office").is_err());
        let mut sponsor = PeerAddr {
            peer: PeerId(vec![4; 32]),
            relays: vec!["https://relay.example.test/path'quote".into()],
            direct: vec!["127.0.0.1:4001".parse().unwrap()],
        };
        let plan = SponsorRoutes::new(&crate::text::peer_addr(&sponsor)).unwrap();
        let script = remote.script(&plan);
        let endpoint = PeerId(vec![7; 32]);
        let mut mailbox = PeerAddr {
            peer: endpoint.clone(),
            relays: Vec::new(),
            direct: Vec::new(),
        };
        let (_, key) = Hybrid.sig_keygen(&mut OsEntropy).unwrap();
        let startup = |mailbox: &PeerAddr| {
            serde_json::json!({
                "ok": true,
                "result": {
                    "addr": crate::text::peer_addr(mailbox),
                    "peer_auth_key": crate::text::peer_auth_key(&key),
                },
            })
            .to_string()
        };
        let disconnected = format!("airc-mailbox-ready {}", startup(&mailbox));
        assert!(
            plan.ready(&disconnected)
                .unwrap_err()
                .contains("sponsor relay")
        );
        mailbox.relays = plan.sponsor.relays.clone();
        mailbox
            .relays
            .push("https://unrelated.example.test/".into());
        let startup = startup(&mailbox);
        let refused = run(home, &script, "no", &startup);
        assert!(!refused.status.success());
        assert!(!home.join(".config").exists());
        let first = run(home, &script, "yes", &startup);
        assert!(
            first.status.success(),
            "{}",
            String::from_utf8_lossy(&first.stderr)
        );
        let ready = plan.ready(&String::from_utf8_lossy(&first.stdout)).unwrap();
        let ready_addr = crate::text::parse_peer_addr(&ready.addr).unwrap();
        assert_eq!(ready_addr.peer, endpoint);
        assert_eq!(ready_addr.relays, plan.sponsor.relays);
        let args = fs::read_to_string(home.join("arguments")).unwrap();
        assert!(args.contains("--relay-only\n--relay\nhttps://relay.example.test/path'quote\n"));
        assert!(args.contains(&crate::text::peer_addr(&plan.sponsor)));
        let unit = home.join(".config/systemd/user/airc-mailbox-office.service");
        assert!(
            fs::read_to_string(unit)
                .unwrap()
                .contains("WantedBy=default.target")
        );

        let pid = fs::read(home.join("pid")).unwrap();
        let repeated = run(home, &script, "yes", &startup);
        assert!(repeated.status.success());
        assert_eq!(repeated.stdout, first.stdout);
        assert_eq!(fs::read(home.join("pid")).unwrap(), pid);

        sponsor.peer = PeerId(vec![5; 32]);
        let conflicting = SponsorRoutes::new(&crate::text::peer_addr(&sponsor)).unwrap();
        let refused = run(home, &remote.script(&conflicting), "yes", &startup);
        assert!(!refused.status.success());
        assert!(String::from_utf8_lossy(&refused.stderr).contains("name is already in use"));
        assert_eq!(fs::read_to_string(home.join("arguments")).unwrap(), args);
    }
}
