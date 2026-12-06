//! An envelope and a key bundle from a peer: decoding must not panic, and
//! what decodes must encode to the same bytes.
#![no_main]

use airc_proto::{Envelope, KeyBundle, decode_strict, encode};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(envelope) = decode_strict::<Envelope>(data) {
        assert_eq!(encode(&envelope).expect("a decoded envelope encodes"), data);
    }
    if let Ok(bundle) = decode_strict::<KeyBundle>(data) {
        assert_eq!(encode(&bundle).expect("a decoded bundle encodes"), data);
    }
});
