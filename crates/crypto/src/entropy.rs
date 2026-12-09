use crate::{Error, Result};

/// Source of random bytes for key generation and encapsulation.
///
/// Passed explicitly so that simulations and tests are reproducible.
pub trait Entropy {
    /// Fills `buf` with random bytes.
    fn fill(&mut self, buf: &mut [u8]) -> Result<()>;
}

/// Operating-system entropy.
#[derive(Debug, Default, Clone, Copy)]
pub struct OsEntropy;

impl Entropy for OsEntropy {
    fn fill(&mut self, buf: &mut [u8]) -> Result<()> {
        getrandom::fill(buf).map_err(|_| Error::Entropy)
    }
}

/// Deterministic byte stream derived from a seed.
///
/// For tests and simulation only. The output is predictable from the seed.
#[cfg(any(test, feature = "test-utils"))]
pub struct SeededEntropy(blake3::OutputReader);

#[cfg(any(test, feature = "test-utils"))]
impl SeededEntropy {
    /// Creates a stream determined by `seed`.
    pub fn new(seed: &[u8]) -> Self {
        let mut hasher = blake3::Hasher::new_derive_key("airc-crypto seeded entropy v1");
        hasher.update(seed);
        Self(hasher.finalize_xof())
    }
}

#[cfg(any(test, feature = "test-utils"))]
impl Entropy for SeededEntropy {
    fn fill(&mut self, buf: &mut [u8]) -> Result<()> {
        self.0.fill(buf);
        Ok(())
    }
}
