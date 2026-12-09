//! Release benchmark of the per-operation cost of each registered suite:
//! signing, verification, encapsulation, decapsulation, and the AEAD.

use std::hint::black_box;
use std::time::{Duration, Instant};

use airc_crypto::suites::{Classic, Hybrid, PostQuantum};
use airc_crypto::{OsEntropy, Registry};

/// Mean time of one call of `f` over `rounds` calls, the fastest of five
/// repetitions.
fn mean(rounds: u32, mut f: impl FnMut()) -> Duration {
    (0..5)
        .map(|_| {
            let start = Instant::now();
            for _ in 0..rounds {
                f();
            }
            start.elapsed() / rounds
        })
        .min()
        .expect("five repetitions")
}

#[test]
#[ignore = "release benchmark"]
fn benchmark_suite_costs() {
    let registry = Registry::default();
    let message = vec![7u8; 600];
    for (name, id) in [
        ("classic", Classic::ID),
        ("post-quantum", PostQuantum::ID),
        ("hybrid", Hybrid::ID),
    ] {
        let suite = registry.get(id).unwrap();
        let mut entropy = OsEntropy;
        let (secret, public) = suite.sig_keygen(&mut entropy).unwrap();
        let (kem_secret, kem_public) = suite.kem_keygen(&mut entropy).unwrap();
        let signature = suite.sign(&secret, &message).unwrap();
        let (ciphertext, key) = suite.encapsulate(&kem_public, &mut entropy).unwrap();
        let rounds = if id == Classic::ID { 2_000 } else { 200 };
        let sign = mean(rounds, || {
            black_box(suite.sign(&secret, black_box(&message)).unwrap());
        });
        let sign_as = mean(rounds, || {
            black_box(
                suite
                    .sign_as(&secret, &public, black_box(&message))
                    .unwrap(),
            );
        });
        let verify = mean(rounds, || {
            suite
                .verify(&public, black_box(&message), &signature)
                .unwrap();
        });
        let validate = mean(rounds, || {
            suite.validate_signing_key(black_box(&public)).unwrap();
        });
        let display = mean(rounds, || {
            black_box(black_box(&public).to_string());
        });
        // The form `Display` had before: one formatting call per byte.
        let per_byte = mean(rounds, || {
            use std::fmt::Write;
            let mut text = format!("{:04x}:", public.suite.0);
            for byte in black_box(&public.bytes[..]) {
                write!(text, "{byte:02x}").unwrap();
            }
            black_box(text);
        });
        let encapsulate = mean(rounds, || {
            black_box(suite.encapsulate(&kem_public, &mut entropy).unwrap());
        });
        let decapsulate = mean(rounds, || {
            black_box(suite.decapsulate(&kem_secret, &ciphertext).unwrap());
        });
        let nonce = [0u8; 12];
        let seal = mean(rounds, || {
            black_box(suite.seal(&key, &nonce, b"", black_box(&message)).unwrap());
        });
        let us = |d: Duration| d.as_secs_f64() * 1e6;
        println!(
            "suite={name} sign_us={:.1} sign_as_us={:.1} verify_us={:.1} validate_key_us={:.1} \
             display_key_us={:.2} display_per_byte_us={:.2} encapsulate_us={:.1} \
             decapsulate_us={:.1} seal_600_us={:.2} signature_bytes={} public_bytes={}",
            us(sign),
            us(sign_as),
            us(verify),
            us(validate),
            us(display),
            us(per_byte),
            us(encapsulate),
            us(decapsulate),
            us(seal),
            signature.bytes.len(),
            public.bytes.len(),
        );
    }
}
