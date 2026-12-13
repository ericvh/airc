//! Peer discovery and connection commands.

use std::fmt::Write as _;

use airc_api::api::{self, Request};

use super::Session;
use crate::args::{PeerAuthCommand, PeerCommand};
use crate::output::{
    Failure, Output, field, label, list, optional, printable, short, typed, utc, yes,
};

pub(super) fn execute(command: PeerCommand, session: &Session) -> Result<Output, Failure> {
    match command {
        PeerCommand::Add { addr } => {
            let value = session.call(Request::PeerAdd(api::op::PeerAdd { addr }))?;
            let peer: api::Peer = typed(&value)?;
            let mut text = format!("Added peer {}", peer.peer);
            if let Some(name) = &peer.name {
                let _ = write!(text, "  {}", name_text(name));
            }
            Ok(Output {
                plain: None,
                text,
                value,
            })
        }
        PeerCommand::List => {
            let value = session.call(Request::PeerList)?;
            let peers: Vec<api::Peer> = list(&value, "peers")?;
            Ok(Output::listing(
                value,
                &peers,
                |p| {
                    let name = p.name.as_ref();
                    vec![
                        p.peer.clone(),
                        yes(p.connected).to_owned(),
                        optional(p.addr.as_deref()),
                        p.state.as_ref().map_or_default(api::name),
                        optional(name.map(|name| name.identity.as_str())),
                        name.map_or_else(|| "-".to_owned(), |name| field(&name.name)),
                        name.map_or_else(|| "-".to_owned(), |name| api::name(&name.name_source)),
                    ]
                },
                |p| {
                    let mut line = format!("{}  {}", p.peer, state_text(p));
                    if let Some(group) = &p.key_exchange {
                        let _ = write!(line, " ({})", label(group));
                    }
                    if let Some(result) = &p.peer_auth {
                        let _ = write!(line, "  peer authentication {}", api::name(result));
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
                    if let Some(name) = &p.name {
                        let _ = write!(line, "  {}", name_text(name));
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
                },
                Some("No peers. Add one with 'airc peer add ADDR'."),
            ))
        }
        PeerCommand::Discover { addr } => {
            let value = session.call(Request::PeerDiscover(api::op::PeerDiscover { addr }))?;
            let peers: Vec<api::PeerHint> = list(&value, "peers")?;
            Ok(Output::listing(
                value,
                &peers,
                |peer| vec![peer.peer.clone(), peer.addr.clone()],
                |peer| format!("{}  {}", peer.peer, peer.addr),
                Some("No direct peer addresses shared."),
            ))
        }
        PeerCommand::Pin { endpoint, key } => {
            let value = session.call(Request::PeerPin(api::op::PeerPin {
                peer: endpoint,
                key,
            }))?;
            let pin: api::PeerPin = typed(&value)?;
            Ok(Output {
                plain: None,
                text: format!("Pinned a peer authentication key for {}", pin.peer),
                value,
            })
        }
        PeerCommand::Unpin { endpoint } => {
            let value = session.call(Request::PeerUnpin(api::op::PeerUnpin { peer: endpoint }))?;
            let peer = value["peer"].as_str().unwrap_or_default();
            let text = if value["removed"] == true {
                format!("Removed the pin of {peer}")
            } else {
                format!("No pin of {peer} to remove")
            };
            Ok(Output {
                plain: None,
                text,
                value,
            })
        }
        PeerCommand::Auth(command) => {
            let request = match command {
                PeerAuthCommand::Show | PeerAuthCommand::Fingerprint => Request::PeerAuthShow,
                PeerAuthCommand::Rotate => Request::PeerAuthRotate,
            };
            let value = session.call(request)?;
            let key: api::PeerAuthKey = typed(&value)?;
            if matches!(command, PeerAuthCommand::Fingerprint) {
                let public = airc_api::text::parse_peer_auth_key(&key.key).ok_or_else(|| {
                    crate::output::usage("daemon returned an invalid peer authentication key")
                })?;
                let fingerprint = airc_api::text::compact::fingerprint(
                    airc_crypto::KeyFingerprint::peer_auth(&public),
                );
                let line = format!("{}\t{fingerprint}", key.endpoint);
                return Ok(Output::single(
                    serde_json::json!({"endpoint":key.endpoint, "fingerprint":fingerprint}),
                    line.clone(),
                    line,
                ));
            }
            Ok(Output::single(value, key.key.clone(), key.key))
        }
        PeerCommand::Lookup { endpoint } => {
            let value =
                session.call(Request::PeerLookup(api::op::PeerLookup { peer: endpoint }))?;
            let peer: api::PeerHint = typed(&value)?;
            Ok(Output::single(value, peer.addr.clone(), peer.addr))
        }
    }
}

/// A name shown for a peer, beside the identity it belongs to and where it
/// comes from: `Ada (card of 0001:0123abcd)`.
fn name_text(name: &api::PeerName) -> String {
    let source = match name.name_source {
        api::NameSource::Card => "card of",
        api::NameSource::Advertised => "advertised by",
        api::NameSource::Token => "in a token of",
    };
    format!(
        "{} ({source} {})",
        printable(&name.name),
        short(&name.identity)
    )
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
                .map_or_default(|since| format!(" since {}", utc(since)));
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
