//! Bindings for the contents and the compaction of the mailbox journal.

use airc_crypto::Registry;
use airc_daemon::state::Journal;
use airc_proto::Envelope;
use airc_state::Paths;
use cucumber::{given, then, when};

use super::super::super::super::journal::any_file;
use super::{Delivery, Scenario};
use crate::common::{Party, eventually, invite_writer};

/// The part of a body that the erasure step can find.
const PART: usize = 16;

/// A read transaction of another process, and the body that a retraction
/// removes.
#[derive(Default)]
pub(super) struct Probe {
    reader: Option<rusqlite::Connection>,
    body: Vec<u8>,
}

impl Delivery {
    /// Whether the mailbox entry of `message` has its body. `None` without
    /// an entry.
    fn has_body(&self, message: &str) -> Option<bool> {
        self.opened(message)
            .map(|envelope| envelope.body.sealed().is_some() && envelope.has_body())
    }

    fn opened(&self, message: &str) -> Option<Envelope> {
        let entry = self.message(message);
        let held = self
            .mailbox
            .held_entry(&self.address, &entry.channel, &entry.id)?;
        Some(
            Envelope::open(&held, &Registry::default())
                .unwrap()
                .envelope,
        )
    }

    /// Whether the database or its write-ahead log has a part of the saved
    /// body, read from the files as they are.
    fn stores_part_of_body(&self) -> bool {
        let body = &self.storage.body;
        assert!(body.len() >= PART, "save a body first");
        any_file(&Paths::at(self.mailbox.state_path()), |file| {
            body.windows(PART)
                .any(|part| file.windows(PART).any(|window| window == part))
        })
    }

    /// Saves the ciphertext of `message` and checks that the probe finds it.
    pub(super) fn save_body(&mut self, message: &str) {
        let envelope = self.opened(message).expect("the mailbox holds the entry");
        let sealed = envelope.body.sealed().expect("a message has a sealed body");
        self.storage.body.clone_from(&sealed.ciphertext);
        assert!(self.stores_part_of_body(), "the files have the body");
    }
}

#[given(regex = r"^(\w+) joins as a writer$")]
fn joins_as_writer(s: &mut Scenario, name: String) {
    let delivery = s.delivery();
    let mut guest = Party::new(&name);
    guest.start();
    let mut admins = delivery.parties.values();
    let admin = admins.next().expect("create the channel first");
    assert!(admins.next().is_none(), "only the admin is in the channel");
    invite_writer(admin, &guest, delivery.channel(""));
    delivery.parties.insert(name, guest);
}

#[given("another process reads entries after the last checkpoint of the mailbox journal")]
fn read_journal(s: &mut Scenario) {
    let delivery = s.delivery();
    let reader = rusqlite::Connection::open_with_flags(
        Paths::at(delivery.mailbox.state_path()).journal(),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    reader.execute_batch("BEGIN").unwrap();
    // The first read of the transaction takes the lock.
    let tail: bool = reader
        .query_row("SELECT EXISTS (SELECT 1 FROM records)", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(tail, "the journal has entries after its last checkpoint");
    delivery.storage.reader = Some(reader);
}

#[when("the other process stops reading")]
fn stop_reading(s: &mut Scenario) {
    let reader = s.delivery().storage.reader.take();
    drop(reader.expect("start to read the journal first"));
}

#[then("the mailbox journal has a checkpoint and no later entries")]
fn checkpoint_only(s: &mut Scenario) {
    let delivery = s.delivery();
    assert!(!delivery.mailbox.running(), "stop the mailbox first");
    let (_journal, contents) = Journal::open(&Paths::at(delivery.mailbox.state_path())).unwrap();
    assert_eq!(
        (contents.checkpoint.is_some(), contents.records.len()),
        (true, 0),
        "checkpoint and later entries"
    );
}

#[then(regex = r#"^the mailbox holds only the header of "([^"]+)"$"#)]
fn holds_header(s: &mut Scenario, message: String) {
    let delivery = s.delivery();
    eventually(
        &format!("the mailbox does not hold only the header of {message:?}"),
        || delivery.has_body(&message) == Some(false),
        || match delivery.has_body(&message) {
            None => "it has no entry".to_owned(),
            Some(true) => "it has the header and the body".to_owned(),
            Some(false) => "it has the header only".to_owned(),
        },
    );
}

/// The checkpoint after the retraction erases the bytes, so the step waits.
#[then("no part of the body is in the mailbox database or its write-ahead log")]
fn body_erased(s: &mut Scenario) {
    let delivery = s.delivery();
    eventually(
        "the mailbox files have a part of the body",
        || !delivery.stores_part_of_body(),
        String::new,
    );
}
