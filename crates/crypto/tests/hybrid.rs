//! Interoperability and encoding tests for the hybrid suite `0x0003`.

use airc_crypto::suites::Hybrid;
use airc_crypto::{Entropy, Result, Signature, Suite};
use p384::ecdsa::Signature as P384Signature;
use p384::elliptic_curve::scalar::IsHigh;

/// Deterministic bytes from a counter and a label, through the suite hash.
struct CountingEntropy(&'static [u8], u64);

impl Entropy for CountingEntropy {
    fn fill(&mut self, destination: &mut [u8]) -> Result<()> {
        for chunk in destination.chunks_mut(32) {
            self.1 += 1;
            let block = Hybrid.hash(&[self.0, &self.1.to_le_bytes()]);
            chunk.copy_from_slice(&block.bytes[..chunk.len()]);
        }
        Ok(())
    }
}

/// Length of the ML-DSA-65 component at the start of a composite signature.
const ML_DSA_SIGNATURE_BYTES: usize = 3309;

fn ecdsa_component(signature: &Signature) -> P384Signature {
    P384Signature::from_der(&signature.bytes[ML_DSA_SIGNATURE_BYTES..]).unwrap()
}

#[test]
fn ecdsa_signs_with_low_s_and_verification_accepts_high_s() {
    let mut entropy = CountingEntropy(b"hybrid low s", 0);
    let (secret, key) = Hybrid.sig_keygen(&mut entropy).unwrap();
    let mut high_s_verified = false;
    for n in 0..32u8 {
        let payload = [n; 16];
        let signed = Hybrid.sign(&secret, &payload).unwrap();
        let ecdsa = ecdsa_component(&signed);
        assert!(!bool::from(ecdsa.s().is_high()), "high S emitted");
        assert_eq!(ecdsa.normalize_s(), ecdsa);

        // The same signature with S replaced by n - S.
        let (r, s) = ecdsa.split_scalars();
        let high = P384Signature::from_scalars(r, -s).unwrap();
        assert!(bool::from(high.s().is_high()));
        let mut reencoded = signed.bytes[..ML_DSA_SIGNATURE_BYTES].to_vec();
        reencoded.extend_from_slice(high.to_der().as_bytes());
        let reencoded = Signature::new(Hybrid::ID, reencoded);
        Hybrid.verify(&key, &payload, &reencoded).unwrap();
        high_s_verified = true;
    }
    assert!(high_s_verified);
}

/// Writes composite signatures for verification by other implementations
/// (`scripts/composite-interop.py`). Each record is the public key, the
/// payload length as 4 little-endian bytes, the payload, the signature
/// length as 4 little-endian bytes, and the signature.
#[test]
#[ignore = "requires AIRC_TEST_COMPOSITE_VECTORS naming a file to write"]
fn export_composite_signatures_for_other_implementations() {
    let path = std::env::var_os("AIRC_TEST_COMPOSITE_VECTORS").expect("supply an output path");
    let mut out = Vec::new();
    for key_index in 0..4u8 {
        let mut entropy = CountingEntropy(b"hybrid interop", u64::from(key_index) << 32);
        let (secret, key) = Hybrid.sig_keygen(&mut entropy).unwrap();
        for n in 0..64u16 {
            let payload: Vec<u8> = (0..usize::from(n) * 7)
                .map(|i| (i as u8) ^ key_index)
                .collect();
            let signed = Hybrid.sign(&secret, &payload).unwrap();
            out.extend_from_slice(&key.bytes);
            out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            out.extend_from_slice(&payload);
            out.extend_from_slice(&(signed.bytes.len() as u32).to_le_bytes());
            out.extend_from_slice(&signed.bytes);
        }
    }
    std::fs::write(path, out).unwrap();
}
