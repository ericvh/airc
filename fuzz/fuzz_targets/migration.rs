//! Detached channel migration evidence and exchange frames from a peer or a
//! person: decoding
//! must not panic, and what decodes must encode to the same bytes.
#![no_main]

use airc_crypto::Registry;
use airc_proto::migration::{
    MigrationBootstrap, MigrationCertificate, MigrationExchange, MigrationHistory,
    MigrationRoster,
};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let registry = Registry::default();
    if let Ok(certificate) = MigrationCertificate::from_bytes(data) {
        assert_eq!(certificate.to_bytes().expect("a certificate encodes"), data);
    }
    if let Ok(bootstrap) = MigrationBootstrap::from_bytes(data) {
        assert_eq!(bootstrap.to_bytes().expect("a bootstrap encodes"), data);
    }
    if let Ok(history) = MigrationHistory::from_bytes(data, &registry) {
        assert_eq!(history.to_bytes().expect("a history encodes"), data);
    }
    if let Ok(roster) = MigrationRoster::from_bytes(data, &registry) {
        assert_eq!(roster.to_bytes().expect("a roster encodes"), data);
    }
    if let Ok(frame) = MigrationExchange::from_bytes(data) {
        assert_eq!(frame.to_bytes().expect("a frame encodes"), data);
    }
});
