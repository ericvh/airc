//! The daemon's tracked channels, invitations, and per-identity state.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::upgrade::replace_upgraded;
use super::{Error, Paths, io_at, replace};

/// Version 7 adds notification mutes for each acting identity.
const VERSION: u32 = 7;

fn legacy_version() -> u32 {
    1
}

#[derive(Serialize, Deserialize)]
struct SavedFile<T> {
    #[serde(default = "legacy_version")]
    version: u32,
    #[serde(flatten)]
    saved: T,
}

pub(crate) struct PreparedSaved {
    saved: Saved,
    legacy: Option<LegacySaved>,
}

struct LegacySaved {
    path: PathBuf,
    version: u32,
    original: Zeroizing<Vec<u8>>,
}

impl PreparedSaved {
    pub(crate) fn current(&self) -> &Saved {
        &self.saved
    }

    pub(crate) fn finish(self) -> Result<Saved, Error> {
        if let Some(legacy) = self.legacy {
            replace_upgraded(
                &legacy.path,
                legacy.version,
                &legacy.original,
                &self.saved.encode(),
            )?;
        }
        Ok(self.saved)
    }
}

/// What the daemon remembers besides keys and envelopes.
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    /// Address tokens of peers added by address.
    #[serde(default)]
    pub peers: Vec<String>,
    /// Channel tokens of tracked group channels.
    #[serde(default)]
    pub channels: Vec<String>,
    /// Read cursor per channel token.
    #[serde(default)]
    pub cursors: std::collections::BTreeMap<String, u64>,
    /// Cursors for each group's sub-channel streams, by announcement token.
    #[serde(default)]
    pub sub_cursors: std::collections::BTreeMap<String, std::collections::BTreeMap<String, u64>>,
    /// Individually seen mentions by channel and notice token, with their main-stream positions.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub mention_reads: std::collections::BTreeMap<String, std::collections::BTreeMap<String, u64>>,
    /// Invitations this daemon issued and still honours.
    #[serde(default)]
    pub invites: Vec<IssuedInvite>,
    /// Invitations this daemon used and has not been admitted under yet.
    #[serde(default)]
    pub joins: Vec<String>,
    /// Read positions of the sub-identities held, by identity token.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub subs: std::collections::BTreeMap<String, Reads>,
    /// Threads an identity chose to watch (`true`) or not to (`false`), by
    /// identity token, channel token, and token of the first message.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub thread_watches: std::collections::BTreeMap<String, ThreadWatches>,
    /// Messages an identity saved for later, by identity token, channel
    /// token, and message token.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub later: std::collections::BTreeMap<String, Later>,
    /// Seen activity source tokens by acting identity token.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub activity_reads: BTreeMap<String, BTreeSet<String>>,
    /// Private chat filters, by acting identity token.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ignores: BTreeMap<String, BTreeSet<airc_api::api::IgnoreScope>>,
    /// Private notification mutes, by acting identity token.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mutes: BTreeMap<String, BTreeSet<airc_api::api::Mute>>,
    /// What the daemon saw of each peer added by address, by endpoint ID.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub peer_history: BTreeMap<String, PeerHistory>,
    /// The peer authentication key pinned for each endpoint, as
    /// `0003:<hex>`, by endpoint ID: from `peer pin` and from invitations
    /// used.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub peer_pins: BTreeMap<String, String>,
}

/// What the daemon saw of a peer added by address. Times are Unix
/// milliseconds by the local clock.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct PeerHistory {
    /// When it was first added; none for a peer added before version 4.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_ms: Option<u64>,
    /// When a connection with it was last seen open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connected_ms: Option<u64>,
}

/// The messages one identity saved for later, by channel token and message
/// token.
pub type Later =
    std::collections::BTreeMap<String, std::collections::BTreeMap<String, SavedMessage>>;

/// A message saved for later.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SavedMessage {
    /// When it was saved, Unix milliseconds by the local clock.
    pub saved_ms: u64,
    /// When it reminds the identity, Unix milliseconds by the local clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remind_ms: Option<u64>,
}

/// Choices of one identity, by channel token and token of the thread's
/// first message.
pub type ThreadWatches =
    std::collections::BTreeMap<String, std::collections::BTreeMap<String, bool>>;

/// Read positions of one sub-identity.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Reads {
    /// Read cursor per channel token.
    #[serde(default)]
    pub cursors: std::collections::BTreeMap<String, u64>,
    /// Cursors of sub-channel streams, by channel and announcement token.
    #[serde(default)]
    pub sub_cursors: std::collections::BTreeMap<String, std::collections::BTreeMap<String, u64>>,
    /// Individually seen mentions by channel and notice token.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub mention_reads: std::collections::BTreeMap<String, std::collections::BTreeMap<String, u64>>,
}

/// An invitation this daemon issued. The file holding it has mode 0600.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct IssuedInvite {
    /// The secret, hexadecimal.
    pub secret: String,
    /// Channel token.
    pub channel: String,
    /// Whether an admitted identity may post.
    pub writer: bool,
    /// Whether an admitted identity reads earlier content.
    pub full_history: bool,
    /// When the invitation stops being honoured, Unix milliseconds.
    pub expires_ms: u64,
    /// Admissions left.
    pub uses: u32,
}

/// Read positions by channel token.
type Positions = BTreeMap<String, u64>;
/// Read positions by channel token and then message token.
type NestedPositions = BTreeMap<String, BTreeMap<String, u64>>;

/// Cursors, sub-channel cursors, and seen mentions of one identity, to
/// change.
pub struct ReadsMut<'a> {
    /// Read cursor per channel token.
    pub cursors: &'a mut Positions,
    /// Cursors of sub-channel streams, by channel and announcement token.
    pub sub_cursors: &'a mut NestedPositions,
    /// Individually seen mentions by channel and notice token.
    pub mention_reads: &'a mut NestedPositions,
}

/// Cursors, sub-channel cursors, and seen mentions of one identity.
#[derive(Clone, Copy)]
pub struct ReadsRef<'a> {
    /// Read cursor per channel token.
    pub cursors: &'a Positions,
    /// Cursors of sub-channel streams, by channel and announcement token.
    pub sub_cursors: &'a NestedPositions,
    /// Individually seen mentions by channel and notice token.
    pub mention_reads: &'a NestedPositions,
}

impl Reads {
    /// These positions, to read.
    pub fn positions(&self) -> ReadsRef<'_> {
        ReadsRef {
            cursors: &self.cursors,
            sub_cursors: &self.sub_cursors,
            mention_reads: &self.mention_reads,
        }
    }
}

impl Saved {
    /// Saves the address token of a peer added by address, in place of an
    /// earlier token for the same endpoint. Adding the same peer again
    /// keeps when it was first added.
    pub fn remember_peer(&mut self, peer: &airc_net::PeerId, token: String, now_ms: u64) {
        self.peers.retain(|held| {
            crate::text::parse_peer_addr(held).is_none_or(|addr| addr.peer != *peer)
        });
        self.peers.push(token);
        self.peer_history
            .entry(crate::text::peer(peer))
            .or_default()
            .added_ms
            .get_or_insert(now_ms);
    }

    /// The read positions of the daemon's own identity, or of the
    /// sub-identity whose token is given. A sub-identity without positions
    /// gets an empty entry.
    pub fn reads_mut(&mut self, sub: Option<&str>) -> ReadsMut<'_> {
        match sub {
            None => ReadsMut {
                cursors: &mut self.cursors,
                sub_cursors: &mut self.sub_cursors,
                mention_reads: &mut self.mention_reads,
            },
            Some(token) => {
                let reads = self.subs.entry(token.to_owned()).or_default();
                ReadsMut {
                    cursors: &mut reads.cursors,
                    sub_cursors: &mut reads.sub_cursors,
                    mention_reads: &mut reads.mention_reads,
                }
            }
        }
    }

    /// The read positions of the daemon's own identity, or of the
    /// sub-identity whose token is given; none for a sub-identity without
    /// positions.
    pub fn reads(&self, sub: Option<&str>) -> Option<ReadsRef<'_>> {
        match sub {
            None => Some(ReadsRef {
                cursors: &self.cursors,
                sub_cursors: &self.sub_cursors,
                mention_reads: &self.mention_reads,
            }),
            Some(token) => self.subs.get(token).map(Reads::positions),
        }
    }

    /// Removes local channel indexes for the given channel tokens.
    pub(crate) fn forget_channels(&mut self, deleted: &BTreeSet<airc_proto::ChannelId>) {
        let removed = |token: &str| {
            crate::text::parse_channel(token).is_some_and(|channel| deleted.contains(&channel))
        };
        self.channels.retain(|channel| !removed(channel));
        self.cursors.retain(|channel, _| !removed(channel));
        self.sub_cursors.retain(|channel, _| !removed(channel));
        self.mention_reads.retain(|channel, _| !removed(channel));
        for reads in self.subs.values_mut() {
            reads.cursors.retain(|channel, _| !removed(channel));
            reads.sub_cursors.retain(|channel, _| !removed(channel));
            reads.mention_reads.retain(|channel, _| !removed(channel));
        }
        self.thread_watches.retain(|_, channels| {
            channels.retain(|channel, _| !removed(channel));
            !channels.is_empty()
        });
        self.later.retain(|_, channels| {
            channels.retain(|channel, _| !removed(channel));
            !channels.is_empty()
        });
        self.mutes.retain(|_, rules| {
            rules.retain(|rule| !removed(&rule.channel));
            !rules.is_empty()
        });
        self.ignores.retain(|_, rules| {
            use airc_api::api::IgnoreScope;
            rules.retain(|rule| match rule {
                IgnoreScope::Message { channel, .. } => !removed(channel),
                IgnoreScope::Identity { channel, .. } => {
                    channel.as_ref().is_none_or(|channel| !removed(channel))
                }
                IgnoreScope::Owner { .. } => true,
            });
            !rules.is_empty()
        });
    }

    /// Reads `state.json` without replacing it. Empty if the file does not exist.
    pub fn load(paths: &Paths) -> Result<Self, Error> {
        Ok(Self::prepare(paths)?.saved)
    }

    /// Validates the file before startup writes anything. The daemon holds
    /// the state directory lock between preparing and finishing an upgrade.
    pub(crate) fn prepare(paths: &Paths) -> Result<PreparedSaved, Error> {
        let path = paths.saved();
        let bytes = match fs::read(&path) {
            Ok(bytes) => Zeroizing::new(bytes),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(PreparedSaved {
                    saved: Self::default(),
                    legacy: None,
                });
            }
            Err(e) => return Err(io_at(&path)(e)),
        };
        // Read the version before interpreting the saved fields. A newer
        // version can change the representation of a known field.
        let header: SavedFile<serde::de::IgnoredAny> =
            serde_json::from_slice(&bytes).map_err(|_| Error::Malformed(path.clone()))?;
        airc_state::check_version(&path, header.version, 1..=VERSION)?;
        let saved = serde_json::from_slice(&bytes).map_err(|_| Error::Malformed(path.clone()))?;
        Ok(PreparedSaved {
            saved,
            legacy: (header.version < VERSION).then_some(LegacySaved {
                path,
                version: header.version,
                original: bytes,
            }),
        })
    }

    /// Replaces `state.json` atomically.
    pub fn store(&self, paths: &Paths) -> Result<(), Error> {
        replace(&paths.saved(), &self.encode())
    }

    fn encode(&self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(
            serde_json::to_vec_pretty(&SavedFile {
                version: VERSION,
                saved: self,
            })
            .expect("state serializes"),
        )
    }
}

#[cfg(test)]
mod behaviour;
