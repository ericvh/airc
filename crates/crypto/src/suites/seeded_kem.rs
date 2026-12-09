//! KEM methods shared by suites whose decapsulation key is a seed and whose
//! KEM implements the RustCrypto `kem` traits: ML-KEM-768 and X-Wing.

/// Implements the [`Suite`](crate::Suite) KEM methods. The suite defines
/// `decapsulation_key(&KemSecretKey)` and `encapsulation_key(&KemPublicKey)`;
/// `$seed` is the length of the decapsulation seed, `$randomness` a zeroed
/// buffer for the encapsulation randomness, and `$ciphertext` the KEM's
/// ciphertext type. With `decapsulate: fallible`, the decapsulation key
/// implements `TryDecapsulate` and a refused ciphertext is
/// [`Error::Decrypt`](crate::Error::Decrypt).
macro_rules! seeded_kem_methods {
    (seed: $seed:expr, randomness: $randomness:expr, ciphertext: $ciphertext:ty $(,)?) => {
        seeded_kem::seeded_kem_methods!(@common $seed, $randomness);

        fn decapsulate(
            &self,
            secret: &KemSecretKey,
            ciphertext: &KemCiphertext,
        ) -> Result<SymmetricKey> {
            crate::suite::check_suite(Self::ID, ciphertext.suite)?;
            let ciphertext = <$ciphertext>::try_from(ciphertext.bytes.as_slice())
                .map_err(|_| crate::Error::Decrypt)?;
            let shared = Zeroizing::new(Self::decapsulation_key(secret)?.decapsulate(&ciphertext));
            Ok(SymmetricKey::new(Self::ID, shared.to_vec()))
        }
    };
    (
        seed: $seed:expr,
        randomness: $randomness:expr,
        ciphertext: $ciphertext:ty,
        decapsulate: fallible $(,)?
    ) => {
        seeded_kem::seeded_kem_methods!(@common $seed, $randomness);

        fn decapsulate(
            &self,
            secret: &KemSecretKey,
            ciphertext: &KemCiphertext,
        ) -> Result<SymmetricKey> {
            crate::suite::check_suite(Self::ID, ciphertext.suite)?;
            let ciphertext = <$ciphertext>::try_from(ciphertext.bytes.as_slice())
                .map_err(|_| crate::Error::Decrypt)?;
            let shared = Zeroizing::new(
                Self::decapsulation_key(secret)?
                    .try_decapsulate(&ciphertext)
                    .map_err(|_| crate::Error::Decrypt)?,
            );
            Ok(SymmetricKey::new(Self::ID, shared.to_vec()))
        }
    };
    (@common $seed:expr, $randomness:expr) => {
        fn kem_keygen(&self, entropy: &mut dyn Entropy) -> Result<(KemSecretKey, KemPublicKey)> {
            let mut seed = Zeroizing::new([0u8; $seed]);
            entropy.fill(&mut *seed)?;
            let secret = KemSecretKey::new(Self::ID, seed.to_vec());
            let public = self.kem_public(&secret)?;
            Ok((secret, public))
        }

        fn kem_public(&self, secret: &KemSecretKey) -> Result<KemPublicKey> {
            let key = Self::decapsulation_key(secret)?;
            Ok(KemPublicKey::new(
                Self::ID,
                key.encapsulation_key().to_bytes().to_vec(),
            ))
        }

        fn validate_kem_key(&self, public: &KemPublicKey) -> Result<()> {
            Self::encapsulation_key(public).map(drop)
        }

        fn encapsulate(
            &self,
            recipient: &KemPublicKey,
            entropy: &mut dyn Entropy,
        ) -> Result<(KemCiphertext, SymmetricKey)> {
            let key = Self::encapsulation_key(recipient)?;
            // Encapsulation consumes fresh, uniformly random bytes. The
            // caller supplies OS entropy outside simulations.
            let mut randomness = Zeroizing::new($randomness);
            entropy.fill(&mut randomness[..])?;
            let (ciphertext, shared) = key.encapsulate_deterministic(&randomness);
            let shared = Zeroizing::new(shared);
            Ok((
                KemCiphertext::new(Self::ID, ciphertext.to_vec()),
                SymmetricKey::new(Self::ID, shared.to_vec()),
            ))
        }

    };
}

pub(super) use seeded_kem_methods;
