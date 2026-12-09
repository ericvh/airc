//! `signing.json`: the signing marker of ADR 0037.
//!
//! The marker records which file the journal was when the daemon last ran
//! (device and inode, on Unix) and the highest own position of each local
//! identity in each tracked channel at that time. At startup, a journal
//! that is another file, or that holds an earlier own position than the
//! marker, may be an older copy: the node then places the signing hold, and
//! writes nothing in a channel until a peer shows its latest position there
//! or the owner releases it.
//!
//! The marker is written at startup, every minute while positions change,
//! and at shutdown. It never records more than the journal held when it was
//! written, so an unrestored journal never holds less.

use std::collections::BTreeMap;
use std::fs;
use std::io;

use airc_crypto::PublicKey;
use airc_node::{HoldReason, Node};
use airc_proto::ChannelId;
use serde::{Deserialize, Serialize};

use super::{Error, Paths, io_at, replace, upgrade::version_of_json};
use crate::text;

/// Version of `signing.json`.
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    /// Device and inode of `journal.db`; `None` where the system reports
    /// none.
    journal: Option<Location>,
    heads: Vec<Head>,
}

/// Which file a journal is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
struct Location {
    device: u64,
    inode: u64,
}

#[derive(Serialize, Deserialize)]
struct Head {
    identity: String,
    channel: String,
    seq: u64,
}

/// What [`check`] compares.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Scope {
    /// The journal's location and the node's own positions: the daemon,
    /// whose node holds every replica.
    Full,
    /// The journal's location only: an offline migration authority, whose
    /// node holds no replica. The recorded positions are kept.
    Location,
}

type Heads = BTreeMap<(PublicKey, ChannelId), u64>;

/// The journal's device and inode.
#[cfg(unix)]
fn location(paths: &Paths) -> Result<Option<Location>, Error> {
    use std::os::unix::fs::MetadataExt;
    let path = paths.journal();
    match fs::metadata(&path) {
        Ok(metadata) => Ok(Some(Location {
            device: metadata.dev(),
            inode: metadata.ino(),
        })),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_at(&path)(error)),
    }
}

/// Windows reports no stable file identity through the standard library:
/// the location is not compared there.
#[cfg(not(unix))]
fn location(_paths: &Paths) -> Result<Option<Location>, Error> {
    Ok(None)
}

fn read(paths: &Paths) -> Result<Option<(Option<Location>, Heads)>, Error> {
    let path = paths.signing();
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_at(&path)(error)),
    };
    version_of_json(&path, &bytes, VERSION)?;
    let file: File = serde_json::from_slice(&bytes).map_err(|_| Error::Malformed(path.clone()))?;
    let heads = file
        .heads
        .into_iter()
        .map(|head| {
            let identity = text::parse_identity(&head.identity);
            let channel = text::parse_channel(&head.channel);
            identity
                .zip(channel)
                .map(|key| (key, head.seq))
                .ok_or_else(|| Error::Malformed(path.clone()))
        })
        .collect::<Result<Heads, Error>>()?;
    Ok(Some((file.journal, heads)))
}

fn write(paths: &Paths, journal: Option<Location>, heads: &Heads) -> Result<(), Error> {
    let file = File {
        version: VERSION,
        journal,
        heads: heads
            .iter()
            .map(|((identity, channel), seq)| Head {
                identity: text::identity(identity),
                channel: text::channel(channel),
                seq: *seq,
            })
            .collect(),
    };
    let json = serde_json::to_vec_pretty(&file).expect("signing marker serializes");
    replace(&paths.signing(), &json)
}

fn node_heads(node: &Node) -> Heads {
    node.own_heads()
        .into_iter()
        .map(|(identity, channel, seq)| ((identity, channel), seq))
        .collect()
}

/// Compares the journal `node` was restored from with the marker, places
/// the signing hold when the journal may be an older copy, and writes the
/// marker. Without a marker, as on the first start of a build that writes
/// one, places no hold. A hold already in effect is kept as it is.
pub(crate) fn check(
    paths: &Paths,
    node: &mut Node,
    scope: Scope,
    now_ms: u64,
) -> Result<(), Error> {
    let here = location(paths)?;
    let marker = read(paths)?;
    let current = node_heads(node);
    let mut heads = match (&marker, scope) {
        (Some((_, recorded)), Scope::Location) => recorded.clone(),
        _ => current.clone(),
    };
    if let Some((recorded_location, recorded)) = marker {
        let moved = recorded_location.is_some() && here.is_some() && recorded_location != here;
        let older = scope == Scope::Full
            && recorded.iter().any(|((identity, channel), seq)| {
                node.tracks(channel)
                    && node.holds_identity(identity)
                    && current
                        .get(&(identity.clone(), channel.clone()))
                        .is_none_or(|held| held < seq)
            });
        if node.signing_hold().is_none() && (moved || older) {
            let reason = if moved {
                HoldReason::Moved
            } else {
                HoldReason::OlderJournal
            };
            let floors = recorded
                .iter()
                .map(|((identity, channel), seq)| (identity.clone(), channel.clone(), *seq));
            node.hold_signing(reason, floors, now_ms);
            tracing::warn!(
                reason = reason.as_str(),
                "the journal may be an older copy: signing is held until peers show this node's latest entries, or `airc daemon release-signing`"
            );
        }
        if scope == Scope::Full {
            // Positions of channels no longer tracked are dropped; the
            // others keep the higher of the two.
            for ((identity, channel), seq) in recorded {
                if node.tracks(&channel) {
                    let held = heads.entry((identity, channel)).or_insert(seq);
                    *held = (*held).max(seq);
                }
            }
        }
    }
    write(paths, here, &heads)
}

/// Records the node's own positions, merged with those recorded, when they
/// changed since `last`, the digest of those last written.
pub(crate) fn record(paths: &Paths, node: &Node, last: &mut Option<Vec<u8>>) -> Result<(), Error> {
    let mut heads = read(paths)?.map_or_else(Heads::new, |(_, heads)| heads);
    for (key, seq) in node_heads(node) {
        let held = heads.entry(key).or_insert(seq);
        *held = (*held).max(seq);
    }
    heads.retain(|(_, channel), _| node.tracks(channel));
    let digest = serde_json::to_vec(
        &heads
            .iter()
            .map(|((identity, channel), seq)| {
                (text::identity(identity), text::channel(channel), seq)
            })
            .collect::<Vec<_>>(),
    )
    .expect("positions serialize");
    if last.as_ref() == Some(&digest) {
        return Ok(());
    }
    write(paths, location(paths)?, &heads)?;
    *last = Some(digest);
    Ok(())
}

#[cfg(test)]
mod tests;
