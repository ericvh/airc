//! Suite implementations.

mod classic;
#[cfg(any(test, feature = "insecure-test-suite"))]
pub mod insecure;

pub use classic::Classic;
