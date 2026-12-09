//! Wire commitments hashed with a raw domain string. Their output is
//! fixed: entries and attachments already written carry it.

use std::collections::BTreeMap;

use airc_crypto::{Digest, PublicKey, Registry, SuiteId};
use airc_proto::{ChannelId, attachment_digest, roster_id};

const CLASSIC: SuiteId = SuiteId(1);

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

#[test]
fn roster_id_is_pinned() {
    let registry = Registry::default();
    let channel = ChannelId::Group(Digest::new(CLASSIC, vec![7; 32]));
    let owner = PublicKey::new(CLASSIC, vec![2; 32]);
    let voters = BTreeMap::from([
        (PublicKey::new(CLASSIC, vec![1; 32]), owner.clone()),
        (PublicKey::new(CLASSIC, vec![3; 32]), owner),
    ]);
    let id = roster_id(&channel, &voters, &registry).unwrap();
    assert_eq!(id.0.suite, CLASSIC);
    assert_eq!(
        hex(id.0.bytes.as_slice()),
        "ed59928b3db96f7f13444e67ee115024a001888105d1ae2c7f3b299979e4f7da"
    );
    let empty = roster_id(&channel, &BTreeMap::new(), &registry).unwrap();
    assert_eq!(
        hex(empty.0.bytes.as_slice()),
        "b9bce066d294a0604aebe153cfd36cfd69fb8fdc1339684c2b9c7a6fd56aba66"
    );
}

#[test]
fn attachment_digest_is_pinned() {
    let registry = Registry::default();
    let digest = attachment_digest(registry.get(CLASSIC).unwrap(), b"hello attachment");
    assert_eq!(digest.suite, CLASSIC);
    assert_eq!(
        hex(digest.bytes.as_slice()),
        "76c1af085c518f2d1e66312c15da88461f21707105825c36c822c82db0bbe049"
    );
}
