//! Observations of live, closed and copied journals.
use super::*;
use airc_node::{PendingNotice, RetractMessage};
use airc_proto::{Reason, ReasonCode, Visibility};
use std::path::Path;

const REASON: &str = "synthetic withheld reason 7f3a9c";
pub(super) struct Message {
    node: Node,
    channel: ChannelId,
    id: MsgId,
    ciphertext: Vec<u8>,
}

fn bytes(path: &Path) -> Vec<u8> {
    match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error)
            if error.kind() == std::io::ErrorKind::NotFound && path.ends_with("journal.db-wal") =>
        {
            vec![]
        }
        Err(error) => panic!("{error}"),
    }
}
pub(super) fn contains(bytes: &[u8], needle: &[u8]) -> bool {
    bytes.windows(needle.len()).any(|window| window == needle)
}
pub(super) fn live(w: &Disk) -> [Vec<u8>; 2] {
    [
        bytes(&w.paths.journal()),
        bytes(&w.paths.dir.join("journal.db-wal")),
    ]
}

#[given("a checkpoint containing a sealed chat")]
fn chat(w: &mut Disk) {
    let (mut node, me) = seeded_node(b"retraction");
    let (mut journal, _) = Journal::open(&w.paths).unwrap();
    let channel = node
        .create_channel(&me, "records", &[], retry_key(0), 1)
        .unwrap();
    let id = node
        .send(
            &me,
            &channel,
            Content::text("synthetic chat for journal removal"),
            None,
            retry_key(1),
            2,
        )
        .unwrap();
    let records = node.take_stored();
    driver::record(&mut journal, &mut node, &records).unwrap();
    journal.checkpoint(&mut node).unwrap();
    journal.compact().unwrap();
    let signed = node.export(&channel, &id).unwrap();
    let opened = airc_proto::Envelope::open(&signed, node.registry()).unwrap();
    let ciphertext = opened.envelope.body.sealed().unwrap().ciphertext.clone();
    w.removal = Some(Box::new(Message {
        node,
        channel,
        id,
        ciphertext,
    }));
    w.journal = Some(journal);
}
#[then("the journal contains the chat ciphertext")]
fn on_disk(w: &mut Disk) {
    let m = w.removal.as_ref().unwrap();
    assert!(live(w).iter().any(|file| contains(file, &m.ciphertext)));
}
#[when("the author retracts the chat through the driver")]
fn retract(w: &mut Disk) {
    let (_, me) = seeded_node(b"retraction");
    let m = w.removal.as_mut().unwrap();
    m.node
        .retract(
            &me,
            &m.channel,
            RetractMessage {
                target: m.id.clone(),
                visibility: Visibility::Shown,
                reason: None,
                public: false,
            },
            retry_key(2),
            3,
        )
        .unwrap();
    let records = m.node.take_stored();
    driver::record(w.journal.as_mut().unwrap(), &mut m.node, &records).unwrap();
}
#[when("I finish compaction")]
fn compact(w: &mut Disk) {
    w.journal.as_mut().unwrap().compact().unwrap();
}
#[when("I close the journal")]
fn close(w: &mut Disk) {
    drop(w.journal.take().unwrap());
}
#[then("no 16-byte sequence of the ciphertext remains in the database or WAL")]
fn gone(w: &mut Disk) {
    let m = w.removal.as_ref().unwrap();
    let files = live(w);
    assert!(m.ciphertext.len() >= 16);
    for part in m.ciphertext.windows(16) {
        assert!(files.iter().all(|file| !contains(file, part)));
    }
}
#[then("only the message header survives restart")]
fn header(w: &mut Disk) {
    let m = w.removal.as_ref().unwrap();
    let restored = w.restored(b"retraction");
    let signed = restored.export(&m.channel, &m.id).unwrap();
    assert!(
        !airc_proto::Envelope::open(&signed, restored.registry())
            .unwrap()
            .envelope
            .has_body()
    );
}

#[given("journal 28 with a clear moderation notice")]
fn notice(w: &mut Disk) {
    let registry = Registry::default();
    let suite = registry.get(Classic::ID).unwrap();
    let notice = PendingNotice {
        moderator: seeded_node(b"moderator").1,
        recipient: seeded_node(b"author").1,
        channel: ChannelId::Group(suite.hash(&[b"moderated"])),
        target: MsgId(suite.hash(&[b"target"])),
        retraction: MsgId(suite.hash(&[b"retraction"])),
        reason: Reason {
            code: ReasonCode::PersonalData,
            text: Some(REASON.into()),
        },
    };
    let (mut journal, _) = Journal::open(&w.paths).unwrap();
    journal
        .append(&[Stored::ModerationNotice(notice.clone())])
        .unwrap();
    journal.compact().unwrap();
    drop(journal);
    w.set_version(28);
    w.notice = Some(notice);
}

#[then(regex = r"^the clear reason is (present|absent) in the live journal$")]
fn reason(w: &mut Disk, expected: String) {
    assert_eq!(
        live(w).iter().any(|file| contains(file, REASON.as_bytes())),
        expected == "present"
    );
}
#[when("I replace the clear notices twice")]
fn seal(w: &mut Disk) {
    let mut node = w.restored(b"moderator");
    let journal = w.journal.as_mut().unwrap();
    assert!(node.holds_clear_notices());
    assert!(journal.replace_clear_notices(&mut node).unwrap());
    assert!(!node.holds_clear_notices());
    assert!(!journal.replace_clear_notices(&mut node).unwrap());
}
#[then("the sealed checkpoint restores the original notice")]
fn restored(w: &mut Disk) {
    let held = w.contents.as_ref().unwrap().checkpoint.as_ref().unwrap();
    assert!(!contains(&held.state, REASON.as_bytes()));
    let node = w.restored(b"moderator");
    assert_eq!(
        node.pending_notices(),
        std::slice::from_ref(w.notice.as_ref().unwrap())
    );
    assert!(!node.holds_clear_notices());
}
#[then("the old backup alone contains the clear reason after copying")]
fn copied(w: &mut Disk) {
    let copy = w.paths.dir.join("copy.db");
    airc_store::copy(&w.paths.journal(), &copy).unwrap();
    assert!(!contains(&bytes(&copy), REASON.as_bytes()));
    assert!(contains(
        &bytes(&w.paths.dir.join("journal.db.v28")),
        REASON.as_bytes()
    ));
}
