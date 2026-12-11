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
mod tests {
    use super::super::scratch;
    use super::*;

    fn upgrade(paths: &Paths) -> Result<Saved, Error> {
        Saved::prepare(paths)?.finish()
    }

    #[test]
    fn legacy_cursors_survive_the_first_write_of_new_per_identity_state() {
        let (_temp, paths) = scratch("legacy-saved");
        let fixture = include_bytes!("../../tests/fixtures/legacy-state.json");
        fs::create_dir_all(&paths.dir).unwrap();
        fs::write(paths.saved(), fixture).unwrap();

        let mut saved = Saved::load(&paths).unwrap();
        assert_eq!(fs::read(paths.saved()).unwrap(), fixture);
        let backup = paths.dir.join("state.json.v1");
        assert!(!backup.exists());
        assert_eq!(saved.channels, ["ch:legacy"]);
        assert_eq!(saved.cursors["ch:legacy"], 17);
        assert_eq!(saved.sub_cursors["ch:legacy"]["msg:build"], 4);
        assert!(saved.mention_reads.is_empty());
        assert!(saved.subs.is_empty());
        assert!(saved.thread_watches.is_empty());
        assert!(saved.later.is_empty());

        assert_eq!(upgrade(&paths).unwrap(), saved);
        assert_eq!(fs::read(&backup).unwrap(), fixture);
        assert_eq!(Saved::load(&paths).unwrap(), saved);
        let upgraded = fs::read(paths.saved()).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&upgraded).unwrap()["version"],
            VERSION
        );
        upgrade(&paths).unwrap();
        assert_eq!(fs::read(paths.saved()).unwrap(), upgraded);
        assert_eq!(fs::read(&backup).unwrap(), fixture);

        let reads = saved.reads_mut(Some("helper"));
        reads.cursors.insert("ch:legacy".into(), 3);
        reads
            .sub_cursors
            .entry("ch:legacy".into())
            .or_default()
            .insert("msg:build".into(), 2);
        reads
            .mention_reads
            .entry("ch:legacy".into())
            .or_default()
            .insert("msg:notice".into(), 3);
        saved.store(&paths).unwrap();

        let reread = Saved::load(&paths).unwrap();
        assert_eq!(reread.channels, ["ch:legacy"]);
        assert_eq!(reread.cursors["ch:legacy"], 17);
        assert_eq!(reread.sub_cursors["ch:legacy"]["msg:build"], 4);
        assert!(reread.mention_reads.is_empty());
        assert_eq!(reread.subs["helper"].cursors["ch:legacy"], 3);
        assert_eq!(
            reread.subs["helper"].sub_cursors["ch:legacy"]["msg:build"],
            2
        );
        assert_eq!(
            reread.subs["helper"].mention_reads["ch:legacy"]["msg:notice"],
            3
        );
    }

    #[test]
    fn explicit_v1_upgrades_all_saved_state_in_place() {
        let (_temp, paths) = scratch("saved-v1");
        let fixture = br#"{
    "version": 1,
    "peers": ["peer:other"],
    "channels": ["ch:ops"],
    "cursors": {"ch:ops": 17},
    "sub_cursors": {"ch:ops": {"msg:build": 4}},
    "mention_reads": {"ch:ops": {"msg:notice": 8}},
    "invites": [{
        "secret": "ab",
        "channel": "ch:ops",
        "writer": true,
        "full_history": false,
        "expires_ms": 99,
        "uses": 1
    }],
    "joins": ["invite:pending"],
    "subs": {"helper": {"cursors": {"ch:ops": 3}}},
    "thread_watches": {"helper": {"ch:ops": {"msg:thread": false}}},
    "later": {"helper": {"ch:ops": {"msg:saved": {"saved_ms": 20, "remind_ms": 30}}}}
}
"#;
        fs::create_dir_all(&paths.dir).unwrap();
        fs::write(paths.saved(), fixture).unwrap();

        let before = Saved::load(&paths).unwrap();
        assert_eq!(before.peers, ["peer:other"]);
        assert_eq!(before.joins, ["invite:pending"]);
        assert_eq!(before.mention_reads["ch:ops"]["msg:notice"], 8);
        assert_eq!(before.invites[0].secret, "ab");
        assert_eq!(before.subs["helper"].cursors["ch:ops"], 3);
        assert!(!before.thread_watches["helper"]["ch:ops"]["msg:thread"]);
        assert_eq!(
            before.later["helper"]["ch:ops"]["msg:saved"].remind_ms,
            Some(30)
        );
        assert_eq!(upgrade(&paths).unwrap(), before);
        assert_eq!(Saved::load(&paths).unwrap(), before);
        let backup = paths.dir.join("state.json.v1");
        assert_eq!(fs::read(&backup).unwrap(), fixture);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for file in [paths.saved(), backup] {
                assert_eq!(
                    fs::metadata(file).unwrap().permissions().mode() & 0o777,
                    0o600
                );
            }
        }
    }

    #[test]
    fn missing_state_needs_no_upgrade_and_first_store_writes_current_version() {
        let (_temp, paths) = scratch("new-saved");
        assert_eq!(upgrade(&paths).unwrap(), Saved::default());
        assert!(!paths.dir.exists());
        let saved = Saved::load(&paths).unwrap();
        assert_eq!(saved, Saved::default());

        fs::create_dir_all(&paths.dir).unwrap();
        saved.store(&paths).unwrap();
        assert_eq!(Saved::load(&paths).unwrap(), saved);
        let json: serde_json::Value =
            serde_json::from_slice(&fs::read(paths.saved()).unwrap()).unwrap();
        assert_eq!(json["version"], VERSION);
        assert!(!paths.dir.join("state.json.v1").exists());
    }

    #[test]
    fn malformed_or_newer_state_is_not_replaced() {
        let (_temp, paths) = scratch("invalid-saved");
        fs::create_dir_all(&paths.dir).unwrap();
        for wrong in [
            r#"{"version": 0}"#,
            r#"{"version": "1"}"#,
            r#"{"version": null}"#,
            r#"{"version": 1, "version": 2}"#,
            r#"{"version": 1, "cursors": []}"#,
            r#"{"version": 1, "cursors": {}, "cursors": {}}"#,
            r#"[]"#,
            r#"{"version":"#,
        ] {
            fs::write(paths.saved(), wrong).unwrap();
            assert!(
                matches!(Saved::load(&paths), Err(Error::Malformed(_))),
                "{wrong}"
            );
            assert!(
                matches!(upgrade(&paths), Err(Error::Malformed(_))),
                "{wrong}"
            );
            assert_eq!(fs::read_to_string(paths.saved()).unwrap(), wrong);
            assert!(!paths.dir.join("state.json.v1").exists());
        }
        let newer = format!(
            r#"{{"version": {}, "cursors": ["changed representation"]}}"#,
            VERSION + 1
        );
        fs::write(paths.saved(), &newer).unwrap();
        for result in [Saved::load(&paths), upgrade(&paths)] {
            assert!(matches!(
                result,
                Err(Error::NewerVersion {
                    path,
                    found,
                    supported: VERSION,
                }) if path == paths.saved() && found == VERSION + 1
            ));
        }
        assert_eq!(fs::read_to_string(paths.saved()).unwrap(), newer);
        assert!(!paths.dir.join("state.json.v1").exists());
    }

    #[test]
    fn v5_pins_and_cursors_survive_adding_ignores() {
        let (_temp, paths) = scratch("saved-v5-ignores");
        fs::create_dir_all(&paths.dir).unwrap();
        let original =
            br#"{"version":5,"peer_pins":{"endpoint":"0003:key"},"cursors":{"ch:team":9}}"#;
        fs::write(paths.saved(), original).unwrap();
        let saved = upgrade(&paths).unwrap();
        assert_eq!(saved.peer_pins["endpoint"], "0003:key");
        assert_eq!(saved.cursors["ch:team"], 9);
        assert!(saved.ignores.is_empty());
        assert_eq!(fs::read(paths.dir.join("state.json.v5")).unwrap(), original);
        assert_eq!(Saved::load(&paths).unwrap(), saved);
    }

    #[test]
    fn v6_preserves_ignores_and_unread_positions_when_adding_mutes() {
        let (_temp, paths) = scratch("saved-v6-mutes");
        fs::create_dir_all(&paths.dir).unwrap();
        let original = br#"{
            "version": 6,
            "ignores": {"id:me":[{"kind":"owner","owner":"owner:one"}]},
            "cursors": {"ch:team":2},
            "activity_reads": {"id:me":["src:1"]}
        }"#;
        fs::write(paths.saved(), original).unwrap();
        let saved = upgrade(&paths).unwrap();
        assert!(saved.mutes.is_empty());
        assert_eq!(saved.cursors["ch:team"], 2);
        assert!(saved.activity_reads["id:me"].contains("src:1"));
        assert!(
            saved.ignores["id:me"].contains(&airc_api::api::IgnoreScope::Owner {
                owner: "owner:one".to_owned(),
            })
        );
        let backup = paths.dir.join("state.json.v6");
        assert_eq!(fs::read(&backup).unwrap(), original);
        assert_eq!(upgrade(&paths).unwrap(), saved);
        assert_eq!(fs::read(&backup).unwrap(), original);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&fs::read(paths.saved()).unwrap()).unwrap()
                ["version"],
            7
        );
    }

    #[test]
    fn v2_seen_mentions_survive_the_activity_upgrade() {
        let (_temp, paths) = scratch("saved-v2-activity");
        fs::create_dir_all(&paths.dir).unwrap();
        let original =
            br#"{"version":2,"mention_reads":{"ch:team":{"msg:old":8}},"cursors":{"ch:team":2}}"#;
        fs::write(paths.saved(), original).unwrap();
        let saved = upgrade(&paths).unwrap();
        assert_eq!(saved.mention_reads["ch:team"]["msg:old"], 8);
        assert_eq!(saved.cursors["ch:team"], 2);
        assert!(saved.activity_reads.is_empty());
        assert_eq!(fs::read(paths.dir.join("state.json.v2")).unwrap(), original);
        assert_eq!(Saved::load(&paths).unwrap(), saved);
    }

    #[test]
    fn v3_peers_survive_the_peer_history_upgrade_and_history_round_trips() {
        let (_temp, paths) = scratch("saved-v3-peers");
        fs::create_dir_all(&paths.dir).unwrap();
        let original = br#"{"version":3,"peers":["peer:ab"],"activity_reads":{"id:me":["src:1"]}}"#;
        fs::write(paths.saved(), original).unwrap();
        let mut saved = upgrade(&paths).unwrap();
        assert_eq!(saved.peers, ["peer:ab"]);
        assert_eq!(saved.activity_reads["id:me"].len(), 1);
        assert!(saved.peer_history.is_empty());
        assert_eq!(fs::read(paths.dir.join("state.json.v3")).unwrap(), original);
        assert_eq!(Saved::load(&paths).unwrap(), saved);

        saved.peer_history.insert(
            "ab".into(),
            PeerHistory {
                added_ms: Some(1_000),
                connected_ms: Some(2_000),
            },
        );
        saved.store(&paths).unwrap();
        assert_eq!(Saved::load(&paths).unwrap(), saved);
        let json: serde_json::Value =
            serde_json::from_slice(&fs::read(paths.saved()).unwrap()).unwrap();
        assert_eq!(json["version"], VERSION);
        assert_eq!(json["peer_history"]["ab"]["connected_ms"], 2_000);
    }

    #[test]
    fn v4_state_survives_the_peer_pin_upgrade_and_pins_round_trip() {
        let (_temp, paths) = scratch("saved-v4-pins");
        fs::create_dir_all(&paths.dir).unwrap();
        let original = br#"{"version":4,"peers":["peer:ab"],"peer_history":{"ab":{"added_ms":5}}}"#;
        fs::write(paths.saved(), original).unwrap();
        let mut saved = upgrade(&paths).unwrap();
        assert_eq!(saved.peers, ["peer:ab"]);
        assert_eq!(saved.peer_history["ab"].added_ms, Some(5));
        assert!(saved.peer_pins.is_empty());
        assert_eq!(fs::read(paths.dir.join("state.json.v4")).unwrap(), original);
        assert_eq!(Saved::load(&paths).unwrap(), saved);

        saved.peer_pins.insert("ab".into(), "0003:cd".into());
        saved.store(&paths).unwrap();
        assert_eq!(Saved::load(&paths).unwrap(), saved);
        let json: serde_json::Value =
            serde_json::from_slice(&fs::read(paths.saved()).unwrap()).unwrap();
        assert_eq!(json["version"], VERSION);
        assert_eq!(json["peer_pins"]["ab"], "0003:cd");
    }
}
