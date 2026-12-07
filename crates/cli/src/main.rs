//! `airc`: command-line client of the daemon, and the daemon itself.

use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use airc_daemon::api::{self, Request};
use airc_daemon::client::{self, Client};
use airc_daemon::identity;
use airc_daemon::state::{self, Keys, Paths};
use airc_daemon::{Options, settings, text};
use airc_net::iroh::Relays;
use airc_proto::ParticipantKind;
use clap::Parser;
use secrecy::{ExposeSecret, SecretString};

mod args;
mod attachments;
mod output;
mod profile;
mod quorum;
mod service;
mod skills;

use args::*;
use output::*;
use serde_json::{Value, json};

/// Where a passphrase may come from.
struct Input {
    file: Option<PathBuf>,
    no_input: bool,
}

impl Input {
    fn read(file: &std::path::Path) -> Result<SecretString, Failure> {
        let text = std::fs::read_to_string(file)
            .map_err(|e| failure("invalid_argument", format!("{}: {e}", file.display())))?;
        let passphrase = text.trim_end_matches(['\n', '\r']);
        if passphrase.is_empty() {
            return Err(failure(
                "invalid_argument",
                format!("{} holds no passphrase", file.display()),
            ));
        }
        Ok(passphrase.into())
    }

    fn can_prompt(&self) -> bool {
        !self.no_input && std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
    }

    fn prompt(text: &str) -> Result<SecretString, Failure> {
        rpassword::prompt_password(text)
            .map(SecretString::from)
            .map_err(|e| failure("invalid_argument", format!("passphrase: {e}")))
    }

    /// The passphrase file named by the option or the environment.
    fn passphrase_file(&self) -> Option<PathBuf> {
        self.file
            .clone()
            .or_else(|| std::env::var_os("AIRC_PASSPHRASE_FILE").map(PathBuf::from))
    }

    /// The passphrase file a daemon without a terminal is to read: none
    /// when the keys are unprotected or their passphrase is in the
    /// credential store.
    fn unattended(&self, paths: &Paths) -> Result<Option<PathBuf>, Failure> {
        if !Keys::public(paths)?.protected {
            return Ok(None);
        }
        match self.passphrase_file() {
            Some(file) => {
                Self::read(&file)?;
                std::path::absolute(&file)
                    .map(Some)
                    .map_err(|e| failure("invalid_argument", format!("{}: {e}", file.display())))
            }
            None if Keys::stored_passphrase(paths)?.is_some() => Ok(None),
            None => Err(failure(
                "keys_locked",
                "the keys are protected by a passphrase and a service cannot prompt; \
                 pass --passphrase-file FILE or run 'airc identity protect --keyring'",
            )),
        }
    }

    /// The passphrase of the keys in `paths`, if they are protected.
    fn unlock(&self, paths: &Paths) -> Result<Option<SecretString>, Failure> {
        if !Keys::public(paths)?.protected {
            return Ok(None);
        }
        match self.passphrase_file() {
            Some(file) => Self::read(&file).map(Some),
            None => match Keys::stored_passphrase(paths)? {
                Some(stored) => Ok(Some(stored)),
                None => self.ask(),
            },
        }
    }

    /// The passphrase from a prompt, where one is possible.
    fn ask(&self) -> Result<Option<SecretString>, Failure> {
        match () {
            () if self.can_prompt() => Self::prompt("Passphrase: ").map(Some),
            () => Err(failure(
                "keys_locked",
                "the keys are protected by a passphrase; pass --passphrase-file FILE",
            )),
        }
    }

    /// A new passphrase: from `file`, or typed twice.
    fn choose(&self, file: Option<&PathBuf>) -> Result<SecretString, Failure> {
        if let Some(file) = file {
            return Self::read(file);
        }
        if !self.can_prompt() {
            return Err(failure(
                "invalid_argument",
                "no passphrase given; pass a passphrase file",
            ));
        }
        let first = Self::prompt("New passphrase: ")?;
        let second = Self::prompt("Repeat passphrase: ")?;
        if first.expose_secret().is_empty() || first.expose_secret() != second.expose_secret() {
            return Err(failure(
                "invalid_argument",
                "the passphrases are empty or differ",
            ));
        }
        Ok(first)
    }
}

fn terms_end(expires_days: Option<u64>, now: u64) -> Option<u64> {
    expires_days.map(|days| now + days.saturating_mul(86_400_000))
}

fn run_daemon(
    paths: Paths,
    args: DaemonRunArgs,
    passphrase: Option<SecretString>,
) -> Result<Output, Failure> {
    // Diagnostics of the daemon and the transport go to stderr, from the
    // level $AIRC_LOG names (error, warn, info, debug, trace); warn when
    // unset.
    let level = std::env::var("AIRC_LOG")
        .ok()
        .and_then(|level| level.parse().ok())
        .unwrap_or(tracing_subscriber::filter::LevelFilter::WARN);
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(level)
        .try_init();
    let loopback = args.loopback;
    let settings::Daemon {
        version: _,
        relays,
        direct,
        share_known_peers,
        discover_lan,
        dns_discovery,
    } = daemon_settings(&paths, args)?;
    let options = Options {
        paths: paths.clone(),
        relays,
        direct,
        share_known_peers,
        discover_lan,
        dns_discovery,
        passphrase,
        loopback,
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| failure("daemon_failed", e.to_string()))?;
    let dir = paths.dir.display().to_string();
    runtime
        .block_on(airc_daemon::run(options, || {
            eprintln!("airc: daemon running for {dir}");
        }))
        .map_err(|e| {
            let code = match &e {
                airc_daemon::Error::Running(_) => "daemon_already_running",
                airc_daemon::Error::State(state::Error::Uninitialized(_)) => "not_initialized",
                airc_daemon::Error::State(state::Error::CredentialStore(_)) => "keyring",
                airc_daemon::Error::State(state::Error::Passphrase) => "wrong_passphrase",
                airc_daemon::Error::State(state::Error::Locked(_)) => "keys_locked",
                _ => "daemon_failed",
            };
            failure(code, e.to_string())
        })?;
    Ok(Output {
        plain: None,
        value: json!({}),
        text: "Daemon stopped".to_owned(),
    })
}

/// The settings of `daemon.yaml` with each option given taking the place
/// of its setting.
fn daemon_settings(paths: &Paths, args: DaemonRunArgs) -> Result<settings::Daemon, Failure> {
    let mut settings = settings::Daemon::load(paths)?;
    let DaemonRunArgs {
        transport:
            RunArgs {
                relay,
                no_relay,
                relay_only,
            },
        share_known_peers,
        discover_lan,
        dns_discovery,
        loopback: _,
    } = args;
    if no_relay {
        // Without a relay only direct paths remain.
        settings.relays = Relays::Disabled;
        settings.direct = true;
    } else if !relay.is_empty() {
        settings.relays = Relays::Custom(relay);
    }
    if relay_only {
        settings.direct = false;
    }
    settings.share_known_peers |= share_known_peers;
    settings.discover_lan |= discover_lan;
    if dns_discovery.is_some() {
        settings.dns_discovery = dns_discovery;
    }
    settings.check().map_err(|reason| {
        failure(
            "invalid_settings",
            format!(
                "the options and {} do not combine: {reason}",
                paths.settings().display()
            ),
        )
    })?;
    Ok(settings)
}

fn transport_options(args: RunArgs) -> (Relays, bool) {
    let relays = if args.no_relay {
        Relays::Disabled
    } else if args.relay.is_empty() {
        Relays::Public
    } else {
        Relays::Custom(args.relay)
    };
    (relays, !args.relay_only)
}

fn run_mailbox(
    paths: Paths,
    channels: Vec<String>,
    peers: Vec<String>,
    args: RunArgs,
    mode: Mode,
    quiet: bool,
) -> Result<Output, Failure> {
    let channels = channels
        .iter()
        .map(|token| {
            text::parse_channel(token)
                .ok_or_else(|| failure("invalid_argument", "invalid channel token"))
        })
        .collect::<Result<_, _>>()?;
    let peers = peers
        .iter()
        .map(|token| {
            text::parse_peer_addr(token)
                .ok_or_else(|| failure("invalid_argument", "invalid peer address"))
        })
        .collect::<Result<_, _>>()?;
    let (relays, direct) = transport_options(args);
    let options = airc_mailbox::Options {
        paths,
        channels,
        peers,
        relays,
        direct,
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| failure("mailbox_failed", e.to_string()))?;
    runtime
        .block_on(airc_mailbox::run(options, |addr| {
            if !quiet {
                let addr = text::peer_addr(&addr);
                match mode {
                    Mode::Json => println!("{}", json!({ "ok": true, "result": { "addr": addr } })),
                    Mode::Plain => println!("{addr}"),
                    Mode::Text => println!("Mailbox address {addr}"),
                }
            }
        }))
        .map_err(|e| failure("mailbox_failed", e.to_string()))?;
    std::process::exit(0);
}

fn retention_output(value: Value) -> Result<Output, Failure> {
    let policy: api::Retention = typed(&value)?;
    let since = policy
        .since_ms
        .map_or_else(|| "all".to_owned(), |since| since.to_string());
    let epoch = policy.epoch_ms.map(|epoch| epoch.to_string());
    let description = match (policy.since_ms, policy.epoch_ms) {
        (None, _) => "Retaining all available history".to_owned(),
        (Some(since), Some(epoch)) => {
            format!("Requested cutoff {since} ms, retaining epochs from {epoch} ms")
        }
        (Some(since), None) => format!("Requested cutoff {since} ms, awaiting epoch history"),
    };
    Ok(Output {
        plain: records([vec![since, optional(epoch.as_deref())]]),
        text: description,
        value,
    })
}

/// How results are printed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Text,
    Plain,
    Json,
}

/// Sends one request per line of stdin and prints one result line per
/// record. `fixed` holds the fields every record gets: the operation and
/// the channel.
fn batch(client: &mut Client, fixed: &Value, mode: Mode, quiet: bool) -> Result<Output, Failure> {
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return Err(usage(
            "--batch reads records from stdin, which is a terminal; pipe them in",
        ));
    }
    let mut out = std::io::stdout().lock();
    let (mut total, mut failed) = (0usize, 0usize);
    for (number, line) in std::io::BufRead::lines(stdin.lock()).enumerate() {
        let line = line.map_err(|e| failure("invalid_argument", format!("stdin: {e}")))?;
        if line.trim().is_empty() {
            continue;
        }
        total += 1;
        let outcome: Result<Value, api::Error> = serde_json::from_str::<Value>(&line)
            .ok()
            .and_then(|record| match record {
                Value::Object(mut fields) => {
                    for (key, value) in fixed.as_object().expect("fixed fields") {
                        fields.insert(key.clone(), value.clone());
                    }
                    serde_json::from_value::<Request>(Value::Object(fields)).ok()
                }
                _ => None,
            })
            .ok_or_else(|| api::Error::new("invalid_argument", "not a record of this command"))
            .and_then(|request| match client.call(&request) {
                Ok(value) => Ok(value),
                Err(client::Error::Api(error)) => Err(error),
                Err(other) => Err(api::Error::new("connection_failed", other.to_string())),
            });
        let printed = match (&outcome, mode) {
            (Ok(value), Mode::Json) => json!({ "ok": true, "result": value }).to_string(),
            (Err(error), Mode::Json) => json!({ "ok": false, "error": error }).to_string(),
            (Ok(value), _) if quiet => {
                let _ = value;
                String::new()
            }
            (Ok(value), Mode::Plain) => value["id"].as_str().unwrap_or_default().to_owned(),
            (Ok(value), Mode::Text) => {
                format!("Wrote {}", value["id"].as_str().unwrap_or_default())
            }
            // A record that failed keeps its line, so that lines and
            // records correspond.
            (Err(_), Mode::Plain) if !quiet => "-".to_owned(),
            (Err(_), _) => String::new(),
        };
        if let Err(error) = &outcome {
            failed += 1;
            if mode != Mode::Json {
                eprintln!("airc: record {}: {}", number + 1, error.message);
            }
        }
        if !printed.is_empty() && writeln!(out, "{printed}").is_err() {
            // The reader is gone. Records already sent stay written.
            break;
        }
    }
    if failed > 0 {
        // The lines above are the report.
        std::process::exit(1);
    }
    let _ = total;
    std::process::exit(0);
}

fn message_page(value: serde_json::Value, messages: &[api::Message]) -> Output {
    let lines: Vec<String> = messages.iter().map(message_line).collect();
    Output {
        plain: records(messages.iter().map(message_fields)),
        text: lines.join("\n"),
        value,
    }
}

fn follow(
    client: &mut Client,
    channel: String,
    sub: Option<String>,
    mut after: Option<u64>,
    limit: usize,
    ack: bool,
    mode: Mode,
) -> Result<Output, Failure> {
    let mut out = std::io::stdout().lock();
    loop {
        let messages: api::Messages = client.call_as(&Request::MessageRead {
            channel: channel.clone(),
            sub: sub.clone(),
            after,
            limit: Some(limit),
            wait_ms: 30_000,
            ack,
            max_bytes: None,
        })?;
        for message in &messages.items {
            let line = match mode {
                Mode::Json => serde_json::to_string(message).expect("message serializes"),
                Mode::Plain => message_fields(message).join("\t"),
                Mode::Text => message_line(message),
            };
            // A closed pipe ends the stream.
            if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
                std::process::exit(0);
            }
        }
        if let Some(last) = messages.items.last() {
            after = Some(last.position);
        } else if after.is_none() {
            after = Some(messages.cursor);
        }
    }
}

fn execute(cli: Cli) -> Result<Output, Failure> {
    let explicit_state_dir = cli.state_dir.is_some()
        || std::env::var_os("AIRC_STATE_DIR").is_some_and(|value| !value.is_empty());
    let paths = Paths::resolve(cli.state_dir)?;
    let mode = if cli.json {
        Mode::Json
    } else if cli.plain {
        Mode::Plain
    } else {
        Mode::Text
    };
    let quiet = cli.quiet;
    let input = Input {
        file: cli.passphrase_file,
        no_input: cli.no_input,
    };
    let acting = cli.acting;
    let connect =
        || -> Result<Client, Failure> { Ok(Client::connect(&paths)?.acting(acting.clone())) };
    let call = |request: Request| -> Result<Value, Failure> { Ok(connect()?.call(&request)?) };
    match cli.command {
        Command::Claude(AgentCommand::Init) => skills::install(skills::Host::Claude),
        Command::Codex(CodexCommand::Init) => skills::install(skills::Host::Codex {
            state_dir: explicit_state_dir.then_some(paths.dir.as_path()),
        }),
        Command::Init {
            protect,
            credential_store,
            suite,
        } => {
            let passphrase = if protect {
                Some(input.choose(input.file.as_ref())?)
            } else {
                None
            };
            let suite = match suite {
                SuiteArg::Classic => airc_crypto::suites::Classic::ID,
                SuiteArg::PostQuantum => airc_crypto::suites::PostQuantum::ID,
            };
            if credential_store {
                Keys::create_in_credential_store(&paths, suite)?;
            } else {
                Keys::create_with_suite(&paths, suite, passphrase.as_ref())?;
            }
            let value = identity_value(&paths, &identity::load(&paths, now_ms())?);
            Ok(Output {
                plain: None,
                text: format!(
                    "Created keys in {}\n{}\nStart the daemon with 'airc daemon run'.",
                    paths.dir.display(),
                    identity_text(&value)
                ),
                value,
            })
        }
        Command::Identity(IdentityCommand::Show) => {
            let value = identity_value(&paths, &identity::load(&paths, now_ms())?);
            Ok(Output {
                plain: None,
                text: identity_text(&value),
                value,
            })
        }
        Command::Identity(IdentityCommand::Delegate {
            contact,
            kind,
            expires_days,
            may_delegate,
            channel,
        }) => {
            let argument = |what: &str| failure("invalid_argument", format!("invalid {what}"));
            let subject = text::parse_contact(&contact).ok_or_else(|| argument("contact"))?;
            let channels = channel
                .iter()
                .map(|token| text::parse_channel(token).ok_or_else(|| argument("channel")))
                .collect::<Result<Vec<_>, _>>()?;
            let now = now_ms();
            let terms = identity::Terms {
                kind: match kind {
                    KindArg::Agent => ParticipantKind::Agent,
                    KindArg::Human => ParticipantKind::Human,
                },
                may_delegate,
                channels,
                not_after_ms: terms_end(expires_days, now),
            };
            let passphrase = input.unlock(&paths)?;
            let chain =
                identity::delegate(&paths, passphrase.as_ref(), &subject.identity, terms, now)?;
            let token = text::delegation(&chain);
            Ok(Output {
                plain: Some(token.clone()),
                text: format!(
                    "Delegation for {}:\n{token}\nThe identity adopts it with 'airc identity adopt DELEGATION'.",
                    subject.identity
                ),
                value: json!({
                    "delegation": token,
                    "subject": text::identity(&subject.identity),
                    "not_after_ms": terms_end(expires_days, now),
                }),
            })
        }
        Command::Identity(IdentityCommand::Adopt { delegation }) => {
            let chain = text::parse_delegation(&delegation)
                .ok_or_else(|| failure("invalid_argument", "invalid delegation"))?;
            let adopted = identity::adopt(&paths, &chain, now_ms())?;
            // A running daemon takes the chain up at once.
            let reloaded = match Client::connect(&paths) {
                Ok(mut client) => {
                    client.call(&Request::IdentityReload)?;
                    true
                }
                Err(_) => false,
            };
            let mut value = identity_value(&paths, &adopted);
            value["daemon_reloaded"] = reloaded.into();
            Ok(Output {
                plain: None,
                text: format!("Adopted delegation\n{}", identity_text(&value)),
                value,
            })
        }
        Command::Identity(IdentityCommand::Protect {
            new_passphrase_file,
            keyring,
        }) => {
            let current = input.unlock(&paths)?;
            if keyring {
                Keys::protect_with_stored_passphrase(&paths, current.as_ref())?;
            } else {
                let new = input.choose(new_passphrase_file.as_ref())?;
                Keys::protect(&paths, current.as_ref(), Some(&new))?;
            }
            Ok(Output {
                plain: None,
                value: json!({ "protected": true }),
                text: "The secret keys are encrypted under the passphrase".to_owned(),
            })
        }
        Command::Identity(IdentityCommand::RotationProof { channel, former }) => {
            let value = call(Request::IdentityRotationProof { channel, former })?;
            let consent: api::RotationOffer = typed(&value)?;
            Ok(Output {
                plain: Some(consent.rotation.clone()),
                text: consent.rotation,
                value,
            })
        }
        Command::Identity(IdentityCommand::Store) => {
            let current = input.unlock(&paths)?;
            Keys::move_to_credential_store(&paths, current.as_ref())?;
            Ok(Output {
                plain: None,
                value: json!({ "key_storage": "credential_store" }),
                text: "Stored the private keys in the system credential store".to_owned(),
            })
        }
        Command::Identity(IdentityCommand::Unprotect) => {
            let current = input.unlock(&paths)?;
            Keys::protect(&paths, current.as_ref(), None)?;
            Ok(Output {
                plain: None,
                value: json!({ "protected": false }),
                text: "The secret keys are stored unencrypted".to_owned(),
            })
        }
        Command::Daemon(DaemonCommand::Run(args)) => {
            let passphrase = input.unlock(&paths)?;
            run_daemon(paths, args, passphrase)
        }
        Command::Daemon(DaemonCommand::Changes { after, wait }) => {
            let value = call(Request::Changes {
                after,
                wait_ms: wait.saturating_mul(1000),
            })?;
            let changes: api::Changes = typed(&value)?;
            Ok(Output {
                plain: Some(changes.generation.to_string()),
                text: format!("Change counter: {}", changes.generation),
                value,
            })
        }
        Command::Daemon(DaemonCommand::Status) => {
            let value = call(Request::Status)?;
            let status: api::Status = typed(&value)?;
            let relays = if status.relays.is_empty() {
                "none".to_owned()
            } else {
                status.relays.join(", ")
            };
            Ok(Output {
                plain: None,
                text: format!(
                    "Identity:  {}\nContact:   {}\nEndpoint:  {}\nAddress:   {}\nRelays:    {relays}\nConnected: {} peers\nChannels:  {}\nPID:       {}{}",
                    status.identity,
                    status.contact,
                    status.endpoint,
                    status.addr,
                    status.connected,
                    status.channels,
                    status.pid,
                    status.sub.as_ref().map_or_else(String::new, |sub| format!(
                        "\nSub of:    {}\nChannel:   {}\nExpires:   {} (in {} s, unless renewed by its issuer)",
                        sub.issuer,
                        sub.channel,
                        utc(sub.expires_ms),
                        sub.remaining_ms / 1000
                    ))
                ),
                value,
            })
        }
        Command::Daemon(DaemonCommand::Check) => {
            Keys::public(&paths)?;
            settings::Daemon::load(&paths)?;
            let journal = state::Journal::rehearse(&paths)?;
            let line = match (journal.found, &journal.backup) {
                (None, _) => "none yet".to_owned(),
                (Some(found), Some(backup)) => format!(
                    "format version {found}; the next start upgrades it to {} and keeps a \
                     copy as {backup}",
                    journal.reads
                ),
                (Some(found), None) => format!("format version {found}"),
            };
            Ok(Output {
                plain: Some(
                    if journal.backup.is_some() {
                        "upgrade"
                    } else {
                        "ok"
                    }
                    .to_owned(),
                ),
                text: format!("This build can start the daemon\nJournal: {line}"),
                value: json!({
                    "journal_version": journal.found,
                    "reads_version": journal.reads,
                    "upgrade": journal.backup.is_some(),
                    "backup": journal.backup,
                }),
            })
        }
        Command::Daemon(DaemonCommand::Stop) => Ok(Output {
            plain: None,
            value: call(Request::Stop)?,
            text: "Daemon stopping".to_owned(),
        }),
        Command::Service(command) => service::execute(&paths, command, || input.unattended(&paths)),
        Command::Peer(PeerCommand::Add { addr }) => {
            let value = call(Request::PeerAdd { addr })?;
            let peer: api::Peer = typed(&value)?;
            Ok(Output {
                plain: None,
                text: format!("Added peer {}", peer.peer),
                value,
            })
        }
        Command::Peer(PeerCommand::List) => {
            let value = call(Request::PeerList)?;
            let peers: Vec<api::Peer> = list(&value, "peers")?;
            let lines: Vec<String> = peers
                .iter()
                .map(|p| {
                    let state = if p.connected {
                        "connected"
                    } else {
                        "not connected"
                    };
                    format!("{}  {state}", p.peer)
                })
                .collect();
            Ok(Output {
                plain: records(peers.iter().map(|p| {
                    vec![
                        p.peer.clone(),
                        yes(p.connected).to_owned(),
                        optional(p.addr.as_deref()),
                    ]
                })),
                text: if lines.is_empty() {
                    "No peers. Add one with 'airc peer add ADDR'.".to_owned()
                } else {
                    lines.join("\n")
                },
                value,
            })
        }
        Command::Peer(PeerCommand::Discover { addr }) => {
            let value = call(Request::PeerDiscover { addr })?;
            let peers: Vec<api::PeerHint> = list(&value, "peers")?;
            let text = if peers.is_empty() {
                "No direct peer addresses shared.".to_owned()
            } else {
                peers
                    .iter()
                    .map(|peer| format!("{}  {}", peer.peer, peer.addr))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            Ok(Output {
                plain: records(
                    peers
                        .iter()
                        .map(|peer| vec![peer.peer.clone(), peer.addr.clone()]),
                ),
                text,
                value,
            })
        }
        Command::Peer(PeerCommand::Lookup { endpoint }) => {
            let value = call(Request::PeerLookup { peer: endpoint })?;
            let peer: api::PeerHint = typed(&value)?;
            Ok(Output {
                plain: Some(peer.addr.clone()),
                text: peer.addr,
                value,
            })
        }
        Command::Channel(command) => match command {
            ChannelCommand::Rotate {
                channel,
                rotation,
                idem,
            } => written(
                "Rotated",
                call(Request::ChannelRotate {
                    channel,
                    rotation,
                    idem: idem.idem,
                })?,
            ),
            ChannelCommand::Retention { channel } => {
                retention_output(call(Request::ChannelRetention { channel })?)
            }
            ChannelCommand::Retain {
                channel,
                since_ms,
                idem,
                ..
            } => retention_output(call(Request::ChannelRetain {
                channel,
                since_ms,
                idem: idem.idem,
            })?),
            ChannelCommand::Create {
                name,
                observer,
                max_hops,
                sub_ttl,
                max_subs,
                idem,
            } => {
                let value = call(Request::ChannelCreate {
                    name,
                    observers: observer,
                    max_hops: Some(max_hops),
                    sub_ttl_ms: Some(sub_ttl.saturating_mul(1000)),
                    max_subs: Some(max_subs),
                    idem: idem.idem,
                })?;
                let channel: api::Channel = typed(&value)?;
                Ok(Output {
                    plain: Some(channel.channel.clone()),
                    text: format!("Created channel {}", channel.channel),
                    value,
                })
            }
            ChannelCommand::Join { channel } => {
                let value = call(Request::ChannelJoin { channel })?;
                let channel: api::Channel = typed(&value)?;
                Ok(Output {
                    plain: Some(channel.channel.clone()),
                    text: format!("Tracking channel {}", channel.channel),
                    value,
                })
            }
            ChannelCommand::Invite {
                channel,
                role,
                history,
                ttl,
                uses,
            } => {
                let value = call(Request::ChannelInvite {
                    channel,
                    role: match role {
                        InviteRoleArg::Reader => api::Role::Reader,
                        InviteRoleArg::Writer => api::Role::Writer,
                    },
                    history: match history {
                        HistoryArg::New => api::History::New,
                        HistoryArg::Full => api::History::Full,
                    },
                    ttl_ms: ttl.saturating_mul(1000),
                    uses,
                })?;
                let invite: api::Invite = typed(&value)?;
                Ok(Output {
                    plain: None,
                    text: invite.invite,
                    value,
                })
            }
            ChannelCommand::List => {
                let value = call(Request::ChannelList)?;
                let channels: Vec<api::Channel> = list(&value, "channels")?;
                let lines: Vec<String> = channels.iter().map(channel_line).collect();
                Ok(Output {
                    plain: records(channels.iter().map(|c| {
                        vec![
                            c.channel.clone(),
                            c.kind.clone(),
                            yes(c.member).to_owned(),
                            c.unread.to_string(),
                            c.cursor.to_string(),
                            optional(c.name.as_deref()),
                        ]
                    })),
                    text: if lines.is_empty() {
                        "No channels. Create one with 'airc channel create NAME'.".to_owned()
                    } else {
                        lines.join("\n")
                    },
                    value,
                })
            }
            ChannelCommand::Direct { identity } => {
                let value = call(Request::ChannelDirect { identity })?;
                let channel: api::Channel = typed(&value)?;
                Ok(Output {
                    plain: Some(channel.channel.clone()),
                    text: format!("Opened {}", channel_line(&channel)),
                    value,
                })
            }
            ChannelCommand::Members { channel } => {
                let value = call(Request::ChannelMembers { channel })?;
                let members: Vec<api::Member> = list(&value, "members")?;
                let lines: Vec<String> = members
                    .iter()
                    .map(|m| {
                        let mut line = format!(
                            "{:<6}  {:<4}  {}",
                            format!("{:?}", m.role).to_lowercase(),
                            format!("{:?}", m.history).to_lowercase(),
                            m.identity
                        );
                        match &m.kind {
                            Some(kind) => {
                                line.push_str(&format!("  {kind} of {}", short(&m.owner)));
                            }
                            None => line.push_str("  own owner"),
                        }
                        if m.permanent {
                            line.push_str("  permanent");
                        }
                        if let (Some(issuer), Some(end)) = (&m.issuer, m.expires_ms) {
                            line.push_str(&format!(
                                "  sub of {} until {}",
                                short(issuer),
                                utc(end)
                            ));
                        }
                        if m.me {
                            line.push_str("  (you)");
                        }
                        line
                    })
                    .collect();
                Ok(Output {
                    plain: records(members.iter().map(|m| {
                        vec![
                            m.identity.clone(),
                            m.owner.clone(),
                            optional(m.kind.as_deref()),
                            format!("{:?}", m.role).to_lowercase(),
                            format!("{:?}", m.history).to_lowercase(),
                            yes(m.permanent).to_owned(),
                            yes(m.me).to_owned(),
                            optional(m.issuer.as_deref()),
                            m.expires_ms
                                .map_or_else(|| "-".to_owned(), |end| end.to_string()),
                        ]
                    })),
                    text: lines.join("\n"),
                    value,
                })
            }
            ChannelCommand::Grant {
                channel,
                contact,
                role,
                history,
                idem,
            } => written(
                "Granted access with",
                call(Request::ChannelGrant {
                    channel,
                    contact,
                    role: match role {
                        RoleArg::Reader => api::Role::Reader,
                        RoleArg::Writer => api::Role::Writer,
                        RoleArg::Admin => api::Role::Admin,
                    },
                    history: match history {
                        HistoryArg::New => api::History::New,
                        HistoryArg::Full => api::History::Full,
                    },
                    idem: idem.idem,
                })?,
            ),
            ChannelCommand::Revoke {
                channel,
                identity,
                idem,
            } => written(
                "Removed member with",
                call(Request::ChannelRevoke {
                    channel,
                    identity,
                    idem: idem.idem,
                })?,
            ),
            ChannelCommand::RequestKeys { channel } => written(
                "Asked for the keys with",
                call(Request::ChannelRequestKeys { channel })?,
            ),
            ChannelCommand::Leave { channel, idem } => written(
                "Left channel with",
                call(Request::ChannelLeave {
                    channel,
                    idem: idem.idem,
                })?,
            ),
        },
        Command::Mailbox(MailboxCommand::Run {
            channel,
            peer,
            transport,
        }) => run_mailbox(paths, channel, peer, transport, mode, quiet),
        Command::Mailbox(command) => {
            let enabled = matches!(command, MailboxCommand::Allow(_));
            let (MailboxCommand::Allow(scope) | MailboxCommand::Remove(scope)) = command else {
                unreachable!();
            };
            written(
                if enabled {
                    "Authorized mailbox with"
                } else {
                    "Removed mailbox with"
                },
                call(Request::MailboxSet {
                    channel: scope.channel,
                    addr: scope.addr,
                    enabled,
                    idem: scope.idem.idem,
                })?,
            )
        }
        Command::Subchannel(command) => match command {
            SubchannelCommand::Create {
                channel,
                name,
                parent,
                description,
                idem,
            } => written(
                "Announced",
                call(Request::SubchannelCreate {
                    channel,
                    name,
                    parent,
                    description,
                    idem: idem.idem,
                })?,
            ),
            SubchannelCommand::List { channel } => {
                let value = call(Request::SubchannelList { channel })?;
                let subchannels: Vec<api::Subchannel> = list(&value, "subchannels")?;
                Ok(Output {
                    plain: records(subchannels.iter().map(|sub| {
                        vec![
                            sub.id.clone(),
                            optional(sub.parent.as_deref()),
                            optional(sub.path.as_deref()),
                            yes(sub.archived).to_owned(),
                            field(&sub.name),
                            field(&sub.description),
                        ]
                    })),
                    text: subchannels
                        .iter()
                        .map(|sub| {
                            format!(
                                "{}  {}{}{}",
                                sub.id,
                                label(sub.path.as_deref().unwrap_or(&sub.name)),
                                if sub.archived { "  [archived]" } else { "" },
                                if sub.description.is_empty() {
                                    String::new()
                                } else {
                                    format!("  {}", label(&sub.description))
                                }
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                    value,
                })
            }
            SubchannelCommand::Rename { scope, name } => written(
                "Renamed with",
                call(Request::SubchannelRename {
                    channel: scope.channel,
                    sub: scope.sub,
                    name,
                    idem: scope.idem.idem,
                })?,
            ),
            SubchannelCommand::Describe { scope, description } => written(
                "Updated with",
                call(Request::SubchannelDescribe {
                    channel: scope.channel,
                    sub: scope.sub,
                    description,
                    idem: scope.idem.idem,
                })?,
            ),
            SubchannelCommand::Archive(_) | SubchannelCommand::Reopen(_) => {
                let archived = matches!(command, SubchannelCommand::Archive(_));
                let (SubchannelCommand::Archive(scope) | SubchannelCommand::Reopen(scope)) =
                    command
                else {
                    unreachable!();
                };
                written(
                    if archived {
                        "Archived with"
                    } else {
                        "Reopened with"
                    },
                    call(Request::SubchannelArchive {
                        channel: scope.channel,
                        sub: scope.sub,
                        archived,
                        idem: scope.idem.idem,
                    })?,
                )
            }
            SubchannelCommand::Subscribe { .. } | SubchannelCommand::Subscriptions { .. } => {
                let request = match command {
                    SubchannelCommand::Subscribe {
                        channel,
                        patterns,
                        idem,
                    } => Request::SubchannelSubscribe {
                        channel,
                        patterns,
                        idem: idem.idem,
                    },
                    SubchannelCommand::Subscriptions { channel } => {
                        Request::SubchannelSubscriptions { channel }
                    }
                    _ => unreachable!(),
                };
                let value = call(request)?;
                let patterns: Vec<String> = list(&value, "patterns")?;
                let text = patterns.join("\n");
                Ok(Output {
                    plain: records(patterns.into_iter().map(|pattern| vec![pattern])),
                    text,
                    value,
                })
            }
        },
        Command::Message(command) => match command {
            MessageCommand::Attach(args) => attachments::attach(args, call),
            MessageCommand::Download(args) => attachments::download(args, call),
            MessageCommand::Send {
                channel,
                sub,
                batch: Batch { batch: true },
                ..
            } => {
                let mut fixed = json!({ "op": "message_send", "channel": channel });
                if let Some(sub) = sub {
                    fixed["sub"] = sub.into();
                }
                batch(&mut connect()?, &fixed, mode, quiet)
            }
            MessageCommand::Send {
                channel,
                sub,
                text,
                mention,
                reply_to,
                idem,
                ..
            } => written(
                "Sent",
                call(Request::MessageSend {
                    channel,
                    sub,
                    text: text_argument(text.unwrap_or_default())?,
                    mentions: mention,
                    reply_to,
                    idem: idem.idem,
                })?,
            ),
            MessageCommand::Forward {
                channel,
                from,
                message,
                text,
                sub,
                mention,
                idem,
            } => written(
                "Forwarded",
                call(Request::MessageForward {
                    channel,
                    sub,
                    from,
                    message,
                    text: text_argument(text)?,
                    mentions: mention,
                    idem: idem.idem,
                })?,
            ),
            MessageCommand::Dm {
                contact,
                text,
                idem,
            } => {
                let value = call(Request::MessageDm {
                    contact,
                    text: text_argument(text)?,
                    idem: idem.idem,
                })?;
                let entry: api::Written = typed(&value)?;
                Ok(Output {
                    plain: None,
                    text: format!("Sent {} in {}", entry.id, entry.channel),
                    value,
                })
            }
            MessageCommand::Fetch {
                channel,
                message,
                wait,
            } => {
                let value = call(Request::MessageFetch {
                    channel,
                    message,
                    wait_ms: Some(wait.saturating_mul(1000)),
                })?;
                let item: api::Message = typed(&value)?;
                Ok(Output {
                    plain: records([message_fields(&item)]),
                    text: message_line(&item),
                    value,
                })
            }
            MessageCommand::Read {
                channel,
                sub,
                after,
                limit,
                ack,
                follow: true,
                ..
            } => follow(&mut connect()?, channel, sub, after, limit, ack, mode),
            MessageCommand::Read {
                channel,
                sub,
                after,
                limit,
                wait,
                ack,
                follow: false,
                max_bytes,
            } => {
                let value = call(Request::MessageRead {
                    channel,
                    sub,
                    after,
                    limit: Some(limit),
                    wait_ms: wait.saturating_mul(1000),
                    ack,
                    max_bytes,
                })?;
                let messages: api::Messages = typed(&value)?;
                Ok(message_page(value, &messages.items))
            }
            MessageCommand::History {
                channel,
                sub,
                before,
                limit,
            } => {
                let value = call(Request::MessageHistory {
                    channel,
                    sub,
                    before,
                    limit: Some(limit),
                })?;
                let page: api::HistoryPage = typed(&value)?;
                Ok(message_page(value, &page.items))
            }
            MessageCommand::Timeline {
                channel,
                sub,
                before,
                after,
                limit,
            } => {
                let value = call(Request::MessageTimeline {
                    channel,
                    sub,
                    before,
                    after,
                    limit: Some(limit),
                })?;
                let timeline: api::TimelinePage = typed(&value)?;
                Ok(message_page(value, &timeline.page.items))
            }
            MessageCommand::Thread {
                channel,
                message,
                before,
                after,
                limit,
            } => {
                let value = call(Request::MessageThread {
                    channel,
                    message,
                    before,
                    after,
                    limit: Some(limit),
                })?;
                let thread: api::ThreadPage = typed(&value)?;
                let items = std::iter::once(thread.root)
                    .chain(thread.replies)
                    .collect::<Vec<_>>();
                Ok(message_page(value, &items))
            }
            MessageCommand::Watch {
                channel,
                message,
                off,
                default,
            } => {
                let value = call(Request::MessageWatch {
                    channel,
                    message,
                    watch: (!default).then_some(!off),
                })?;
                let watch: api::ThreadWatch = typed(&value)?;
                let state = if watch.watched {
                    "Watching"
                } else {
                    "Not watching"
                };
                Ok(Output {
                    plain: Some(format!("{}\t{}", watch.root, watch.watched)),
                    text: format!("{state} thread {}", watch.root),
                    value,
                })
            }
            MessageCommand::React {
                channel,
                message,
                emoji,
                remove,
                idem,
            } => written(
                "Reaction updated",
                call(Request::MessageReact {
                    channel,
                    message,
                    emoji,
                    active: !remove,
                    idem: idem.idem,
                })?,
            ),
            MessageCommand::Search { query, limit } => {
                let value = call(Request::MessageSearch {
                    query,
                    limit: Some(limit),
                })?;
                let found: api::SearchResults = typed(&value)?;
                Ok(Output {
                    plain: records(found.items.iter().map(|hit| {
                        vec![
                            hit.channel.clone(),
                            hit.sub.clone().unwrap_or_default(),
                            hit.message.clone(),
                            field(&hit.preview),
                        ]
                    })),
                    text: found
                        .items
                        .iter()
                        .map(|hit| {
                            format!(
                                "{}  {}  {}",
                                hit.channel,
                                hit.message,
                                printable(&hit.preview).replace('\n', " ")
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                    value,
                })
            }
            MessageCommand::Context {
                channel,
                message,
                radius,
            } => {
                let value = call(Request::MessageContext {
                    channel,
                    message,
                    radius: Some(radius),
                })?;
                let page: api::MessageContext = typed(&value)?;
                Ok(message_page(value, &page.page.items))
            }
            MessageCommand::Wait { timeout, limit } => {
                let value = call(Request::MessageWait {
                    wait_ms: timeout.saturating_mul(1000),
                    limit: Some(limit),
                })?;
                let items: Vec<api::Addressed> = list(&value, "items")?;
                let reminders: Vec<api::LaterItem> = if value.get("reminders").is_some() {
                    list(&value, "reminders")?
                } else {
                    Vec::new()
                };
                let lines: Vec<String> = items
                    .iter()
                    .map(|item| format!("{}  {}", item.channel, message_line(&item.message)))
                    .chain(reminders.iter().map(later_line))
                    .collect();
                Ok(Output {
                    plain: records(items.iter().map(|item| {
                        let mut row = vec![item.channel.clone(), item.channel_kind.clone()];
                        row.extend(message_fields(&item.message));
                        row
                    })),
                    text: lines.join("\n"),
                    value,
                })
            }
            MessageCommand::Mentions { limit } => {
                let value = call(Request::MessageMentions { limit: Some(limit) })?;
                let mentions: api::MentionResults = typed(&value)?;
                Ok(Output {
                    plain: records(mentions.items.iter().map(|item| {
                        vec![
                            item.target.channel.clone(),
                            item.target.sub.clone().unwrap_or_default(),
                            item.notice.clone(),
                            item.target.message.clone(),
                            field(&item.target.preview),
                        ]
                    })),
                    text: mentions
                        .items
                        .iter()
                        .map(|item| {
                            format!(
                                "{}  {}  {}  {}",
                                item.target.channel,
                                item.notice,
                                item.target.message,
                                printable(&item.target.preview).replace('\n', " ")
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                    value,
                })
            }
            MessageCommand::MentionRead { channel, notice } => {
                let value = call(Request::MessageMentionRead { channel, notice })?;
                Ok(Output {
                    plain: None,
                    text: "Mention marked read".to_owned(),
                    value,
                })
            }
            MessageCommand::Ack {
                channel,
                sub,
                position,
            } => {
                let value = call(Request::MessageAck {
                    channel,
                    sub,
                    position,
                })?;
                Ok(Output {
                    plain: Some(value["cursor"].to_string()),
                    text: format!("Read cursor at {}", value["cursor"]),
                    value,
                })
            }
            MessageCommand::Save {
                channel,
                message,
                remind_in,
                remove,
            } => {
                let remind_ms = remind_in.map(|seconds| {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |now| now.as_millis() as u64)
                        .saturating_add(seconds.saturating_mul(1000))
                });
                let value = call(Request::MessageSave {
                    channel,
                    message,
                    remind_ms,
                    remove,
                })?;
                let state: api::LaterState = typed(&value)?;
                let text = match (state.saved, state.remind_ms) {
                    (false, _) => format!("Removed {} from later", state.message),
                    (true, None) => format!("Saved {} for later", state.message),
                    (true, Some(at)) => {
                        format!("Saved {} for later, reminder at {}", state.message, utc(at))
                    }
                };
                Ok(Output {
                    plain: records([vec![
                        state.message.clone(),
                        yes(state.saved).to_owned(),
                        optional(state.remind_ms.map(|at| at.to_string()).as_deref()),
                    ]]),
                    text,
                    value,
                })
            }
            MessageCommand::Later { limit } => {
                let value = call(Request::MessageLater { limit: Some(limit) })?;
                let later: api::LaterList = typed(&value)?;
                Ok(Output {
                    plain: records(later.items.iter().map(|item| {
                        vec![
                            item.channel.clone(),
                            item.message.clone(),
                            item.saved_ms.to_string(),
                            optional(item.remind_ms.map(|at| at.to_string()).as_deref()),
                            yes(item.due).to_owned(),
                            item.entry
                                .as_ref()
                                .map_or_else(|| "-".to_owned(), |entry| field(&entry.text)),
                        ]
                    })),
                    text: later
                        .items
                        .iter()
                        .map(later_line)
                        .collect::<Vec<_>>()
                        .join("\n"),
                    value,
                })
            }
            MessageCommand::Unread { channel, message } => {
                let value = call(Request::MessageUnread { channel, message })?;
                let sub = value["sub"].as_str();
                Ok(Output {
                    plain: Some(format!("{}\t{}", value["cursor"], sub.unwrap_or("-"))),
                    text: match sub {
                        Some(sub) => format!("Read cursor of {sub} at {}", value["cursor"]),
                        None => format!("Read cursor at {}", value["cursor"]),
                    },
                    value,
                })
            }
        },
        Command::Task(command) => match command {
            TaskCommand::Request {
                channel,
                batch: Batch { batch: true },
                ..
            } => batch(
                &mut connect()?,
                &json!({ "op": "task_request", "channel": channel }),
                mode,
                quiet,
            ),
            TaskCommand::Progress {
                channel,
                batch: Batch { batch: true },
                ..
            } => batch(
                &mut connect()?,
                &json!({ "op": "task_progress", "channel": channel }),
                mode,
                quiet,
            ),
            TaskCommand::Result {
                channel,
                batch: Batch { batch: true },
                ..
            } => batch(
                &mut connect()?,
                &json!({ "op": "task_result", "channel": channel }),
                mode,
                quiet,
            ),
            TaskCommand::Request {
                channel,
                text,
                mention,
                deadline_in,
                idem,
                ..
            } => written(
                "Requested task",
                call(Request::TaskRequest {
                    channel,
                    text: text_argument(text.unwrap_or_default())?,
                    mentions: mention,
                    deadline_ms: deadline_in
                        .map(|seconds| now_ms().saturating_add(seconds.saturating_mul(1000))),
                    idem: idem.idem,
                })?,
            ),
            TaskCommand::Progress {
                channel,
                task,
                text,
                mention,
                idem,
                ..
            } => written(
                "Reported progress with",
                call(Request::TaskProgress {
                    channel,
                    task: task.unwrap_or_default(),
                    text: text_argument(text.unwrap_or_default())?,
                    mentions: mention,
                    idem: idem.idem,
                })?,
            ),
            TaskCommand::Result {
                channel,
                task,
                text,
                failed,
                mention,
                idem,
                ..
            } => written(
                "Reported the result with",
                call(Request::TaskResult {
                    channel,
                    task: task.unwrap_or_default(),
                    success: !failed,
                    text: text_argument(text.unwrap_or_default())?,
                    mentions: mention,
                    idem: idem.idem,
                })?,
            ),
            TaskCommand::Cancel {
                channel,
                task,
                idem,
            } => written(
                "Cancelled with",
                call(Request::TaskCancel {
                    channel,
                    task,
                    idem: idem.idem,
                })?,
            ),
            TaskCommand::List { channel, state } => {
                let value = call(Request::TaskList {
                    channel,
                    state: state.map(|state| match state {
                        TaskStateArg::Open => api::TaskState::Open,
                        TaskStateArg::Succeeded => api::TaskState::Succeeded,
                        TaskStateArg::Failed => api::TaskState::Failed,
                        TaskStateArg::Cancelled => api::TaskState::Cancelled,
                    }),
                })?;
                let tasks: Vec<api::Task> = list(&value, "tasks")?;
                let state = |task: &api::Task| format!("{:?}", task.state).to_lowercase();
                let lines: Vec<String> = tasks
                    .iter()
                    .map(|task| {
                        format!(
                            "{:<9}  {}  {}  {}\n           {}",
                            state(task),
                            utc(task.request.timestamp_ms),
                            short(&task.request.author),
                            printable(&task.request.text),
                            task.task
                        )
                    })
                    .collect();
                Ok(Output {
                    plain: records(tasks.iter().map(|task| {
                        vec![
                            task.task.clone(),
                            state(task),
                            task.request.author.clone(),
                            task.request.owner.clone(),
                            optional(task.request.author_kind.as_deref()),
                            task.deadline_ms
                                .map_or_else(|| "-".to_owned(), |ms| ms.to_string()),
                            task.progress.to_string(),
                            optional(task.ended_by.as_ref().map(|m| m.id.as_str())),
                            field(&task.request.text),
                            optional(task.ended_by.as_ref().map(|m| m.author.as_str())),
                        ]
                    })),
                    text: lines.join("\n"),
                    value,
                })
            }
        },
        Command::Vote(command) => quorum::vote(command, call),
        Command::Quorum(command) => quorum::quorum(command, call),
        Command::Contract(command) => match command {
            ContractCommand::Declare {
                channel,
                name,
                arbiter,
                slots,
                lease_ms,
                margin_ms,
                idem,
            } => written(
                "Declared",
                call(Request::ContractDeclare {
                    channel,
                    name,
                    arbiter,
                    slots,
                    lease_ms,
                    margin_ms,
                    idem: idem.idem,
                })?,
            ),
            ContractCommand::List { channel } => {
                let value = call(Request::ContractList { channel })?;
                let contracts: Vec<api::Contract> = list(&value, "contracts")?;
                Ok(Output {
                    plain: records(contracts.iter().map(|contract| {
                        vec![
                            contract.id.clone(),
                            contract.declared_by.clone(),
                            contract.declared_owner.clone(),
                            optional(contract.declared_kind.as_deref()),
                            contract.arbiter.clone(),
                            contract.slots.to_string(),
                            contract.lease_ms.to_string(),
                            contract.margin_ms.to_string(),
                            yes(contract.complete).to_owned(),
                            yes(contract.arbiter_present).to_owned(),
                            field(&contract.name),
                        ]
                    })),
                    text: contracts
                        .iter()
                        .map(contract_text)
                        .collect::<Vec<_>>()
                        .join("\n"),
                    value,
                })
            }
        },
        Command::Lease(command) => match command {
            LeaseCommand::Request {
                channel,
                contract,
                token,
                auto_renew,
                idem,
            } => written(
                "Requested lease",
                call(Request::LeaseRequest {
                    channel,
                    contract,
                    token,
                    auto_renew,
                    idem: idem.idem,
                })?,
            ),
            LeaseCommand::Renew(LeaseAction {
                channel,
                contract,
                request,
                idem,
            }) => written(
                "Requested renewal",
                call(Request::LeaseRenew {
                    channel,
                    contract,
                    request,
                    idem: idem.idem,
                })?,
            ),
            LeaseCommand::Release(LeaseAction {
                channel,
                contract,
                request,
                idem,
            }) => written(
                "Released lease request",
                call(Request::LeaseRelease {
                    channel,
                    contract,
                    request,
                    idem: idem.idem,
                })?,
            ),
        },
        Command::Card(command) => {
            let kind = |card: &api::Card| format!("{:?}", card.kind).to_lowercase();
            let card_text = |card: &api::Card| {
                let mut lines = vec![format!(
                    "{}  {}{}  {}",
                    label(&card.display_name),
                    kind(card),
                    if card.kind_verified {
                        format!(" of {}", short(&card.owner))
                    } else {
                        " (own claim)".to_owned()
                    },
                    card.identity
                )];
                if let Some(model) = &card.model {
                    lines.push(format!("  model: {}", label(model)));
                }
                if !card.skills.is_empty() {
                    lines.push(format!("  skills: {}", label(&card.skills.join(", "))));
                }
                if !card.about.is_empty() {
                    lines.push(format!("  {}", printable(&card.about)));
                }
                if let Some(avatar) = &card.avatar {
                    lines.push(format!(
                        "  avatar: {}, {} bytes",
                        profile::format_name(avatar.format),
                        avatar.bytes
                    ));
                }
                lines.join("\n")
            };
            let card_fields = |card: &api::Card| {
                vec![
                    card.identity.clone(),
                    card.owner.clone(),
                    kind(card),
                    yes(card.kind_verified).to_owned(),
                    field(&card.display_name),
                    optional(card.model.as_deref()),
                    list_field(&card.skills),
                    field(&card.about),
                ]
            };
            match command {
                CardCommand::Set {
                    channel,
                    name,
                    kind,
                    model,
                    skill,
                    about,
                    avatar,
                    idem,
                } => written(
                    "Published the card with",
                    call(Request::CardSet {
                        channel,
                        display_name: name,
                        kind: profile::kind_in(kind),
                        model,
                        skills: skill,
                        about,
                        avatar: avatar.as_deref().map(profile::read_avatar).transpose()?,
                        idem: idem.idem,
                    })?,
                ),
                CardCommand::Avatar {
                    channel,
                    identity,
                    file,
                } => profile::save_avatar(channel, identity, file, call),
                CardCommand::List { channel } => {
                    let value = call(Request::CardList { channel })?;
                    let cards: Vec<api::Card> = list(&value, "cards")?;
                    Ok(Output {
                        plain: records(cards.iter().map(card_fields)),
                        text: cards.iter().map(card_text).collect::<Vec<_>>().join("\n"),
                        value,
                    })
                }
                CardCommand::Show { channel, identity } => {
                    let value = call(Request::CardList { channel })?;
                    let cards: Vec<api::Card> = list(&value, "cards")?;
                    let position = cards
                        .iter()
                        .position(|card| card.identity == identity)
                        .ok_or_else(|| {
                            failure("not_found", "that identity has no card in the channel")
                        })?;
                    Ok(Output {
                        plain: records([card_fields(&cards[position])]),
                        text: card_text(&cards[position]),
                        value: value["cards"][position].clone(),
                    })
                }
            }
        }
        Command::Sub(command) => {
            let created = |what: &str, value: Value| -> Result<Output, Failure> {
                let sub: api::Sub = typed(&value)?;
                Ok(Output {
                    plain: Some(sub.identity.clone()),
                    text: format!(
                        "{what} sub-identity {}\nChannel:  {}\nExpires:  {} (in {} s)\nAct as it with --as {}",
                        sub.identity,
                        sub.channel,
                        utc(sub.expires_ms),
                        sub.remaining_ms / 1000,
                        sub.identity
                    ),
                    value,
                })
            };
            match command {
                SubCommand::Create {
                    channel,
                    role,
                    kind,
                    ttl,
                    subscribe,
                    idem,
                } => created(
                    "Created",
                    call(Request::SubCreate {
                        channel,
                        role: Some(match role {
                            InviteRoleArg::Reader => api::Role::Reader,
                            InviteRoleArg::Writer => api::Role::Writer,
                        }),
                        kind: Some(match kind {
                            KindArg::Agent => api::Kind::Agent,
                            KindArg::Human => api::Kind::Human,
                        }),
                        ttl_ms: ttl.map(|seconds| seconds.saturating_mul(1000)),
                        subscribe,
                        idem: idem.idem,
                    })?,
                ),
                SubCommand::Renew {
                    channel,
                    identity,
                    ttl,
                    idem,
                } => created(
                    "Renewed",
                    call(Request::SubRenew {
                        channel,
                        identity,
                        ttl_ms: ttl.map(|seconds| seconds.saturating_mul(1000)),
                        idem: idem.idem,
                    })?,
                ),
                SubCommand::Remove {
                    channel,
                    identity,
                    idem,
                } => written(
                    "Removed the sub-identity with",
                    call(Request::ChannelRevoke {
                        channel,
                        identity,
                        idem: idem.idem,
                    })?,
                ),
                SubCommand::List => {
                    let value = call(Request::SubList)?;
                    let subs: Vec<api::Sub> = list(&value, "subs")?;
                    Ok(Output {
                        plain: records(subs.iter().map(|sub| {
                            vec![
                                sub.identity.clone(),
                                sub.channel.clone(),
                                sub.issuer.clone(),
                                sub.expires_ms.to_string(),
                                sub.remaining_ms.to_string(),
                                yes(sub.member).to_owned(),
                            ]
                        })),
                        text: if subs.is_empty() {
                            "No sub-identities. Create one with 'airc sub create CHANNEL'."
                                .to_owned()
                        } else {
                            subs.iter()
                                .map(|sub| {
                                    format!(
                                        "{}  {}  until {}{}",
                                        sub.identity,
                                        sub.channel,
                                        utc(sub.expires_ms),
                                        if sub.member { "" } else { "  (removed)" }
                                    )
                                })
                                .collect::<Vec<_>>()
                                .join("\n")
                        },
                        value,
                    })
                }
            }
        }
        Command::Status(command) => profile::status(command, call),
        Command::Profile(command) => profile::profile(command, call),
        Command::Mcp | Command::Completions { .. } | Command::Man => {
            unreachable!("handled before a result is formed")
        }
        Command::Schema => {
            let value = api::schema();
            Ok(Output {
                plain: None,
                text: serde_json::to_string_pretty(&value).expect("schema serializes"),
                value,
            })
        }
    }
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            use clap::error::ErrorKind;
            let json = std::env::args()
                .skip(1)
                .take_while(|arg| arg != "--")
                .any(|arg| arg == "--json");
            let shown = matches!(
                error.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
            );
            if !json || shown || error.kind() == ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
            {
                error.exit();
            }
            // The contract of --json holds for a usage error too.
            let message = error.render().to_string();
            let message = message
                .lines()
                .next()
                .unwrap_or_default()
                .trim_start_matches("error: ");
            let error = api::Error::new("usage", message);
            println!("{}", json!({ "ok": false, "error": error }));
            return ExitCode::from(2);
        }
    };
    match &cli.command {
        Command::Completions { shell } => {
            let mut command = <Cli as clap::CommandFactory>::command();
            let mut script = Vec::new();
            clap_complete::generate(*shell, &mut command, "airc", &mut script);
            // A reader that has gone away is no failure.
            let _ = std::io::stdout().write_all(&script);
            return ExitCode::SUCCESS;
        }
        Command::Man => {
            let command = <Cli as clap::CommandFactory>::command();
            let mut page = Vec::new();
            let rendered = clap_mangen::Man::new(command).render(&mut page);
            let _ = std::io::stdout().write_all(&page);
            return ExitCode::from(u8::from(rendered.is_err()));
        }
        _ => {}
    }
    if matches!(cli.command, Command::Mcp) {
        let paths = match Paths::resolve(cli.state_dir) {
            Ok(paths) => paths,
            Err(error) => {
                eprintln!("airc: {error}");
                return ExitCode::from(1);
            }
        };
        let served = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .and_then(|runtime| {
                let served = runtime.block_on(airc_mcp::serve(&paths, cli.acting.clone()));
                // Calls still waiting on the daemon are abandoned.
                runtime.shutdown_background();
                served
            });
        return match served {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("airc: {error}");
                ExitCode::from(1)
            }
        };
    }
    let (json, quiet, plain) = (cli.json, cli.quiet, cli.plain);
    match execute(cli) {
        Ok(output) => {
            let text = match output.plain {
                Some(records) if plain => records,
                _ => output.text,
            };
            // A reader that has gone away is no failure of the command.
            let mut out = std::io::stdout().lock();
            if json {
                let _ = writeln!(out, "{}", json!({ "ok": true, "result": output.value }));
            } else if !quiet && !text.is_empty() {
                let _ = writeln!(out, "{text}");
            }
            ExitCode::SUCCESS
        }
        Err(failure) => {
            if json {
                println!("{}", json!({ "ok": false, "error": failure.error }));
            } else {
                let retry = if failure.error.retryable {
                    " (may succeed if retried)"
                } else {
                    ""
                };
                eprintln!("airc: {}{retry}", failure.error.message);
            }
            ExitCode::from(failure.exit)
        }
    }
}

/// One message saved for later, as text: a due reminder is marked
/// `reminder`, one to come shows its time.
fn later_line(item: &api::LaterItem) -> String {
    let when = match item.remind_ms {
        Some(_) if item.due => "reminder".to_owned(),
        Some(at) => format!("remind {}", utc(at)),
        None => "saved".to_owned(),
    };
    let entry = item
        .entry
        .as_ref()
        .map_or_else(|| format!("{}  (not held)", item.message), message_line);
    format!("{}  {when}  {entry}", item.channel)
}
