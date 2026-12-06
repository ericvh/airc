//! A sync message from a peer: decoding must not panic, and what decodes
//! must encode to the same bytes (the encoding is canonical).
#![no_main]

use airc_proto::{Wire, decode_strict, encode};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(message) = decode_strict::<Wire>(data) {
        assert_eq!(encode(&message).expect("a decoded message encodes"), data);
    }
});
