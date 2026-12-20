//! Signing marker behaviour over a real journal and its restored replica.

use std::fmt;
use std::path::PathBuf;

use airc_node::Stored;
use airc_proto::Content;
use airc_runtime::fixtures::{retry_key, seeded_node};
use cucumber::{World, given, then, when};

use super::{
    ChannelId, Error, Heads, HoldReason, Node, Paths, PublicKey, Scope, check, fs, location, lower,
    read, record,
};
use crate::state::{Journal, JournalContents, create_state_dir};

const SEED: &[u8] = b"signing marker";
type Stream = (PublicKey, ChannelId);

#[derive(World)]
#[world(init = Self::new)]
struct Signing {
    paths: Paths,
    node: Box<Node>,
    stream: Stream,
    second_channel: Option<ChannelId>,
    next_retry: u64,
    checked: Option<Result<Vec<Stored>, Error>>,
    sent: Option<Result<(), airc_node::Error>>,
    last_positions: Option<Vec<u8>>,
    saved_heads: Option<Heads>,
    refused_marker: Option<Vec<u8>>,
    _directory: tempfile::TempDir,
}

impl fmt::Debug for Signing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Signing")
            .field("directory", &self.paths.dir)
            .field("channel", &self.stream.1)
            .finish_non_exhaustive()
    }
}

impl Signing {
    fn new() -> Self {
        let (directory, paths) = crate::state::scratch("signing");
        create_state_dir(&paths.dir).unwrap();
        let (mut node, me) = seeded_node(SEED);
        let channel = node
            .create_channel(&me, "marked", &[], retry_key(1), 1)
            .unwrap();
        let mut s = Self {
            paths,
            node: Box::new(node),
            stream: (me, channel),
            second_channel: None,
            next_retry: 2,
            checked: None,
            sent: None,
            last_positions: None,
            saved_heads: None,
            refused_marker: None,
            _directory: directory,
        };
        s.append();
        s
    }

    fn append(&mut self) {
        let (mut journal, _) = Journal::open(&self.paths).unwrap();
        journal.append(&self.node.take_stored()).unwrap();
    }

    fn channel(&self, name: &str) -> &ChannelId {
        match name {
            "first" => &self.stream.1,
            "second" => self.second_channel.as_ref().unwrap(),
            _ => unreachable!("the channel name matched the step"),
        }
    }

    fn send(&mut self, name: &str) -> Result<(), airc_node::Error> {
        let retry = retry_key(self.next_retry);
        self.next_retry += 1;
        let channel = self.channel(name).clone();
        self.node.send(
            &self.stream.0,
            &channel,
            Content::text("entry"),
            None,
            retry,
            2,
        )?;
        self.append();
        Ok(())
    }

    fn saved_journal(&self) -> PathBuf {
        self.paths.dir.join("saved-journal.db")
    }

    fn run_check(&mut self, scope: Scope) -> Result<Vec<Stored>, Error> {
        let (mut journal, contents) = Journal::open(&self.paths)?;
        let before = contents.records.len();
        *self.node = replay(contents, scope);
        let marker = check(&self.paths, &mut self.node, scope, self.next_retry)?;
        journal.append(&self.node.take_stored())?;
        drop(journal);
        marker.write(&self.paths)?;
        let (_, persisted) = Journal::open(&self.paths)?;
        Ok(persisted
            .records
            .into_iter()
            .skip(before)
            .filter(|record| matches!(record, Stored::SigningHold(_)))
            .collect())
    }

    fn checked(&self) -> &[Stored] {
        self.checked.as_ref().unwrap().as_ref().unwrap()
    }

    fn journal_heads(&self) -> Heads {
        let (_, contents) = Journal::open(&self.paths).unwrap();
        replay(contents, Scope::Full)
            .own_heads()
            .into_iter()
            .map(|(identity, channel, seq)| ((identity, channel), seq))
            .collect()
    }

    fn heads(&self) -> Heads {
        read(&self.paths).unwrap().unwrap().1
    }
}

fn replay(contents: JournalContents, scope: Scope) -> Node {
    let (mut node, _) = seeded_node(SEED);
    assert!(contents.checkpoint.is_none());
    for entry in contents.records {
        if scope == Scope::Full || matches!(entry, Stored::SigningHold(_)) {
            node.restore(entry).unwrap();
        }
    }
    node
}

#[given(regex = r"^the journal holds position (\d+) in the (first|second) channel$")]
fn journal_at(s: &mut Signing, position: u64, name: String) {
    if name == "second" {
        let key = retry_key(s.next_retry);
        s.next_retry += 1;
        let channel = s
            .node
            .create_channel(&s.stream.0, &name, &[], key, 1)
            .unwrap();
        assert_ne!(channel, s.stream.1);
        assert!(s.second_channel.replace(channel).is_none());
        s.append();
    }
    for _ in 0..position {
        s.send(&name).unwrap();
    }
}

#[given("the operator saves a copy of the journal")]
fn save_journal(s: &mut Signing) {
    s.saved_heads = Some(s.journal_heads());
    fs::copy(s.paths.journal(), s.saved_journal()).unwrap();
}

#[given(regex = r"^the daemon sends a message in the (first|second) channel$")]
fn journal_message(s: &mut Signing, channel: String) {
    s.send(&channel).unwrap();
}

#[given("the daemon records its current signing marker")]
fn initial_marker(s: &mut Signing) {
    assert!(!s.paths.signing().exists());
    assert!(s.run_check(Scope::Full).unwrap().is_empty());
    assert!(s.node.signing_hold().is_none());
}

#[given(
    regex = r"^the journal on disk is (the unchanged journal|the saved journal in the same file|a new copy of the (?:marked|saved) journal|the marked inode on a changed device)$"
)]
fn journal_form(s: &mut Signing, form: String) {
    let journal = s.paths.journal();
    let before = location(&s.paths).unwrap();
    match form.as_str() {
        "the unchanged journal" => {}
        "the saved journal in the same file" => {
            fs::copy(s.saved_journal(), &journal).unwrap();
            assert_eq!(location(&s.paths).unwrap(), before);
        }
        "a new copy of the marked journal" | "a new copy of the saved journal" => {
            let source = if form == "a new copy of the marked journal" {
                journal.clone()
            } else {
                s.saved_journal()
            };
            let copy = s.paths.dir.join("journal.copy");
            fs::copy(source, &copy).unwrap();
            fs::rename(copy, &journal).unwrap();
            assert_ne!(
                location(&s.paths).unwrap().unwrap().inode,
                before.unwrap().inode
            );
        }
        "the marked inode on a changed device" => {
            let before = before.unwrap();
            let mut marker: serde_json::Value =
                serde_json::from_slice(&fs::read(s.paths.signing()).unwrap()).unwrap();
            assert_eq!(marker["journal"]["inode"], before.inode);
            marker["journal"]["device"] = serde_json::json!(before.device ^ 1);
            fs::write(s.paths.signing(), serde_json::to_vec(&marker).unwrap()).unwrap();
        }
        _ => unreachable!("the journal form matched the step"),
    }
    let marked_heads = s.heads();
    let expected = if matches!(
        form.as_str(),
        "the saved journal in the same file" | "a new copy of the saved journal"
    ) {
        let saved = s.saved_heads.as_ref().unwrap();
        assert!(saved[&s.stream] < marked_heads[&s.stream]);
        saved
    } else {
        &marked_heads
    };
    assert_eq!(&s.journal_heads(), expected);
}

#[when(regex = r"^the (daemon|offline migration authority) checks the journal(?: again)?$")]
fn check_journal(s: &mut Signing, reader: String) {
    let scope = match reader.as_str() {
        "daemon" => Scope::Full,
        "offline migration authority" => Scope::Location,
        _ => unreachable!("the reader matched the step"),
    };
    s.checked = Some(s.run_check(scope));
}

#[then(regex = r"^signing has (no hold|a hold for an older journal|a hold for a moved file)$")]
fn hold(s: &mut Signing, expected: String) {
    let reason = match expected.as_str() {
        "no hold" => None,
        "a hold for an older journal" => Some(HoldReason::OlderJournal),
        "a hold for a moved file" => Some(HoldReason::Moved),
        _ => unreachable!("the hold reason matched the step"),
    };
    s.checked();
    assert_eq!(s.node.signing_hold().map(|hold| hold.reason), reason);
}

#[then(
    regex = r"^the signing (hold|marker) records position (\d+) for the (first|second) channel$"
)]
fn recorded_position(s: &mut Signing, source: String, position: u64, channel: String) {
    let stream = (s.stream.0.clone(), s.channel(&channel).clone());
    let positions = if source == "hold" {
        &s.node.signing_hold().unwrap().floors
    } else {
        &s.heads()
    };
    assert_eq!(positions.get(&stream), Some(&position));
    assert_eq!(positions.len(), 1 + usize::from(s.second_channel.is_some()));
}

#[then(regex = r"^the check adds (a|no) hold record to the journal$")]
fn hold_record(s: &mut Signing, addition: String) {
    let records = s.checked();
    assert!(
        matches!(
            (addition.as_str(), records),
            ("a", [Stored::SigningHold(Some(_))]) | ("no", [])
        ),
        "unexpected signing records {records:?}",
    );
}

#[then("the marker identifies the current journal file")]
fn marker_file(s: &mut Signing) {
    assert_eq!(
        read(&s.paths).unwrap().unwrap().0.unwrap(),
        location(&s.paths).unwrap().unwrap(),
    );
}

#[when(regex = r"^the daemon sends a message in the (first|second) channel$")]
fn try_message(s: &mut Signing, channel: String) {
    s.sent = Some(s.send(&channel));
}

#[then("the message is refused because signing is held")]
fn refused_message(s: &mut Signing) {
    assert_eq!(s.sent.take().unwrap(), Err(airc_node::Error::SigningHeld));
}

#[then(regex = r"^the message advances the journal to position (\d+) in the first channel$")]
fn message_committed(s: &mut Signing, position: u64) {
    s.sent.take().unwrap().unwrap();
    assert_eq!(s.journal_heads().get(&s.stream), Some(&position));
}

#[when(regex = r"^the owner releases signing for the (first channel|whole journal)$")]
fn release(s: &mut Signing, scope: String) {
    let channel = (scope == "first channel").then_some(&s.stream.1);
    let released = s.node.release_signing(channel);
    assert_eq!(released.as_slice(), std::slice::from_ref(&s.stream));
    s.append();
    lower(&s.paths, &s.node, &released).unwrap();
}

#[given(regex = r"^the daemon records positions for (its tracked channels|no tracked channels)$")]
#[when(regex = r"^the daemon records positions for (its tracked channels|no tracked channels)$")]
fn record_positions(s: &mut Signing, channels: String) {
    let empty;
    let node = if channels == "no tracked channels" {
        empty = seeded_node(SEED).0;
        &empty
    } else {
        &s.node
    };
    record(&s.paths, node, &mut s.last_positions).unwrap();
}

#[then("the signing marker records no positions")]
fn no_positions(s: &mut Signing) {
    assert!(s.heads().is_empty());
}

#[given("the signing marker was written by a newer build")]
fn newer_marker(s: &mut Signing) {
    refuse_marker(s, br#"{"version":2,"journal":null,"heads":[]}"#.to_vec());
}

#[given("the signing marker has version 0")]
fn version_zero_marker(s: &mut Signing) {
    refuse_marker(s, br#"{"version":0,"journal":null,"heads":[]}"#.to_vec());
}

fn refuse_marker(s: &mut Signing, marker: Vec<u8>) {
    assert!(!s.paths.signing().exists());
    fs::write(s.paths.signing(), &marker).unwrap();
    s.refused_marker = Some(marker);
}

#[then("the daemon reports the newer file version and the highest supported version")]
fn refused_newer_marker(s: &mut Signing) {
    let error = s.checked.take().unwrap().unwrap_err();
    crate::state::assert_newer(error, s.paths.signing(), 2, 1);
}

#[then("the daemon reports the signing marker as malformed")]
fn malformed_marker(s: &mut Signing) {
    let error = s.checked.take().unwrap().unwrap_err();
    assert!(
        matches!(&error, Error::Malformed(path) if path == &s.paths.signing()),
        "{error}"
    );
}

#[then("the original file stays byte for byte unchanged")]
fn unchanged_marker(s: &mut Signing) {
    assert_eq!(
        fs::read(s.paths.signing()).unwrap(),
        s.refused_marker.as_ref().unwrap().as_slice()
    );
}

#[test]
fn scenarios() {
    cucumber::Features::<Signing>::new("AIRC_DAEMON_SCENARIO", FEATURES).run_blocking();
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/signing");
cucumber::step_usage_test!(Signing, FEATURES);
