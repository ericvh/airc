//! Keys and IDs numbered for unit tests.

use airc_crypto::{Digest, PublicKey, SuiteId};
use airc_proto::MsgId;

/// The public key numbered `n`, of no real suite.
pub(crate) fn key(n: u8) -> PublicKey {
    PublicKey::new(SuiteId(1), vec![n])
}

/// The ID numbered `n`, of no real suite.
pub(crate) fn id(n: u8) -> MsgId {
    MsgId(Digest::new(SuiteId(1), vec![n]))
}
