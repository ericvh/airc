//! Inspect ciphertext in synthetic daemon and mailbox journals.

use std::fs;

use airc_state::Paths;

/// Read a message from the stopped daemon's journal tail.
pub(super) fn chat_ciphertext(paths: &Paths, message: &str) -> Vec<u8> {
    let id = airc_api::text::parse_message(message).unwrap();
    let (_journal, contents) = airc_daemon::state::Journal::open(paths).unwrap();
    let registry = airc_crypto::Registry::default();
    let rows = contents.rows.as_deref().unwrap();
    let chat = contents
        .records
        .iter()
        .filter_map(|record| record.envelope_in(rows))
        .map(|signed| airc_proto::Envelope::open(&signed, &registry).unwrap())
        .find(|opened| opened.id == id)
        .unwrap();
    chat.envelope.body.sealed().unwrap().ciphertext.clone()
}

/// Inspect the database and any WAL directly, before SQLite can reclaim pages.
pub(super) fn any_file(paths: &Paths, contains: impl Fn(&[u8]) -> bool) -> bool {
    if contains(&fs::read(paths.journal()).unwrap()) {
        return true;
    }
    match fs::read(paths.journal().with_extension("db-wal")) {
        Ok(wal) => contains(&wal),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => panic!("cannot inspect journal WAL: {error}"),
    }
}
