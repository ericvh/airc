//! The daemon's tracked channels, invitations, and per-identity state.

use std::fs;
use std::io;

use serde::{Deserialize, Serialize};

use super::{Error, Paths, io_at, replace};

/// What the daemon remembers besides keys and envelopes.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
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

/// Cursors, sub-channel cursors, and seen mentions of one identity.
type ReadsMut<'a> = (
    &'a mut std::collections::BTreeMap<String, u64>,
    &'a mut std::collections::BTreeMap<String, std::collections::BTreeMap<String, u64>>,
    &'a mut std::collections::BTreeMap<String, std::collections::BTreeMap<String, u64>>,
);

impl Saved {
    /// The read positions of the daemon's own identity, or of the
    /// sub-identity whose token is given.
    pub fn reads_mut(&mut self, sub: Option<&str>) -> ReadsMut<'_> {
        match sub {
            None => (
                &mut self.cursors,
                &mut self.sub_cursors,
                &mut self.mention_reads,
            ),
            Some(token) => {
                let reads = self.subs.entry(token.to_owned()).or_default();
                (
                    &mut reads.cursors,
                    &mut reads.sub_cursors,
                    &mut reads.mention_reads,
                )
            }
        }
    }

    /// Reads `state.json`. Empty if the file does not exist.
    pub fn load(paths: &Paths) -> Result<Self, Error> {
        let path = paths.saved();
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| Error::Malformed(path)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(io_at(&path)(e)),
        }
    }

    /// Replaces `state.json` atomically.
    pub fn store(&self, paths: &Paths) -> Result<(), Error> {
        let path = paths.saved();
        let json = serde_json::to_vec_pretty(self).expect("state serializes");
        // The file holds invitation secrets.
        replace(&path, &json)
    }
}

#[cfg(test)]
mod tests {
    use super::super::scratch;
    use super::*;

    #[test]
    fn legacy_cursors_survive_the_first_write_of_new_per_identity_state() {
        let (_temp, paths) = scratch("legacy-saved");
        let fixture = include_bytes!("../../tests/fixtures/legacy-state.json");
        fs::create_dir_all(&paths.dir).unwrap();
        fs::write(paths.saved(), fixture).unwrap();

        let mut saved = Saved::load(&paths).unwrap();
        assert_eq!(fs::read(paths.saved()).unwrap(), fixture);
        assert_eq!(saved.channels, ["ch:legacy"]);
        assert_eq!(saved.cursors["ch:legacy"], 17);
        assert_eq!(saved.sub_cursors["ch:legacy"]["msg:build"], 4);
        assert!(saved.mention_reads.is_empty());
        assert!(saved.subs.is_empty());
        assert!(saved.thread_watches.is_empty());
        assert!(saved.later.is_empty());

        let (cursors, sub_cursors, mentions) = saved.reads_mut(Some("helper"));
        cursors.insert("ch:legacy".into(), 3);
        sub_cursors
            .entry("ch:legacy".into())
            .or_default()
            .insert("msg:build".into(), 2);
        mentions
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
}
