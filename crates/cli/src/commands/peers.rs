//! Peer discovery and connection commands.

use std::fmt::Write as _;

use airc_daemon::api::{self, Request};

use super::Session;
use crate::args::PeerCommand;
use crate::output::{Failure, Output, label, list, optional, printable, records, typed, utc, yes};

pub(super) fn execute(command: PeerCommand, session: &Session) -> Result<Output, Failure> {
    match command {
        PeerCommand::Add { addr } => {
            let value = session.call(Request::PeerAdd { addr })?;
            let peer: api::Peer = typed(&value)?;
            Ok(Output {
                plain: None,
                text: format!("Added peer {}", peer.peer),
                value,
            })
        }
        PeerCommand::List => {
            let value = session.call(Request::PeerList)?;
            let peers: Vec<api::Peer> = list(&value, "peers")?;
            let lines: Vec<String> = peers
                .iter()
                .map(|p| {
                    let mut line = format!("{}  {}", p.peer, state_text(p));
                    if let Some(group) = &p.key_exchange {
                        let _ = write!(line, " ({})", label(group));
                    }
                    if let Some(release) = &p.release {
                        let _ = write!(
                            line,
                            "  AiRC {}  sync {}  max envelope {}",
                            label(&release.version),
                            release.sync,
                            release.envelope,
                        );
                    } else if let Some(sync) = p.observed_sync {
                        let _ = write!(line, "  sync {sync} observed  release unreported");
                    }
                    for notice in &p.version_notices {
                        let _ = write!(
                            line,
                            "\n  {} (peer {}, local {})",
                            notice.update_message(),
                            notice.version,
                            notice.supported
                        );
                    }
                    line
                })
                .collect();
            Ok(Output {
                plain: records(peers.iter().map(|p| {
                    vec![
                        p.peer.clone(),
                        yes(p.connected).to_owned(),
                        optional(p.addr.as_deref()),
                        state_name(p.state).to_owned(),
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
        PeerCommand::Discover { addr } => {
            let value = session.call(Request::PeerDiscover { addr })?;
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
        PeerCommand::Lookup { endpoint } => {
            let value = session.call(Request::PeerLookup { peer: endpoint })?;
            let peer: api::PeerHint = typed(&value)?;
            Ok(Output {
                plain: Some(peer.addr.clone()),
                text: peer.addr,
                value,
            })
        }
    }
}

/// The state of a peer as one word of `--plain` output; empty from a
/// daemon that does not report it.
fn state_name(state: Option<api::PeerState>) -> &'static str {
    match state {
        Some(api::PeerState::Connected) => "connected",
        Some(api::PeerState::Waiting) => "waiting",
        Some(api::PeerState::Unreachable) => "unreachable",
        Some(api::PeerState::Offline) => "offline",
        None => "",
    }
}

/// The state of a peer in words, with when it began.
fn state_text(peer: &api::Peer) -> String {
    match peer.state {
        Some(api::PeerState::Connected) => "connected".to_owned(),
        Some(api::PeerState::Waiting) => match peer.added_ms {
            Some(added) => format!("waiting for a first connection, added {}", utc(added)),
            None => "waiting for a first connection".to_owned(),
        },
        Some(api::PeerState::Unreachable) => {
            let since = peer
                .failing_since_ms
                .map(|since| format!(" since {}", utc(since)))
                .unwrap_or_default();
            match &peer.failure {
                Some(failure) => format!("unreachable{since}: {}", printable(failure)),
                None => format!("unreachable{since}"),
            }
        }
        Some(api::PeerState::Offline) => match peer.connected_ms {
            Some(seen) => format!("offline, last connected {}", utc(seen)),
            None => "offline".to_owned(),
        },
        None if peer.connected => "connected".to_owned(),
        None => "not connected".to_owned(),
    }
}
