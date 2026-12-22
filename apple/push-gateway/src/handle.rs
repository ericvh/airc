//! Push handles: device tokens sealed under the gateway's own key.

use std::path::Path;

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD as BASE64;

use crate::{Device, Environment, Error};

/// Apple gives no fixed length. Current tokens have 32 bytes.
const TOKEN_BYTES: std::ops::RangeInclusive<usize> = 16..=128;
/// How long a handle works. The application asks for a new one well before.
const LIFETIME_SECS: u64 = 90 * 24 * 60 * 60;
const VERSION: u8 = 1;
const DOMAIN: &[u8] = b"airc/push-handle/v1";

/// The bytes of a device token given in hexadecimal.
pub(crate) fn token_bytes(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let token: Vec<u8> = (0..text.len())
        .step_by(2)
        .filter_map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok())
        .collect();
    TOKEN_BYTES.contains(&token.len()).then_some(token)
}

/// The hexadecimal form of a device token.
pub(crate) fn token_text(token: &[u8]) -> String {
    use std::fmt::Write;
    token.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// The key that seals push handles. Losing it ends every handle, and the
/// applications then register again.
pub struct HandleKey(LessSafeKey);

impl HandleKey {
    /// Uses `bytes` as the key.
    #[must_use]
    pub fn new(bytes: &[u8; 32]) -> Self {
        let key = UnboundKey::new(&AES_256_GCM, bytes).expect("32 bytes are an AES-256 key");
        Self(LessSafeKey::new(key))
    }

    /// Reads the key at `path`, or creates it there for its owner alone.
    pub fn open_or_create(path: &Path) -> Result<Self, Error> {
        match std::fs::read(path) {
            Ok(bytes) => {
                let bytes = bytes.try_into().map_err(|_| Error::HandleKey)?;
                return Ok(Self::new(&bytes));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let mut bytes = [0; 32];
        SystemRandom::new()
            .fill(&mut bytes)
            .map_err(|_| Error::Random)?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(path)?;
        std::io::Write::write_all(&mut file, &bytes)?;
        file.sync_all()?;
        Ok(Self::new(&bytes))
    }

    /// Seals `device` into a handle issued at `now`.
    pub(crate) fn seal(&self, device: &Device, now: u64) -> Result<String, Error> {
        let mut nonce = [0; NONCE_LEN];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| Error::Random)?;
        let mut sealed = vec![
            VERSION,
            match device.environment {
                Environment::Development => 0,
                Environment::Production => 1,
            },
        ];
        sealed.extend(now.to_be_bytes());
        sealed.extend(&device.token);
        self.0
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(DOMAIN),
                &mut sealed,
            )
            .map_err(|_| Error::Random)?;
        Ok(BASE64.encode([&nonce[..], &sealed].concat()))
    }

    /// The device of a handle this key sealed, unless it expired by `now`.
    pub(crate) fn open(&self, handle: &str, now: u64) -> Option<Device> {
        let mut bytes = BASE64.decode(handle).ok()?;
        let (nonce, sealed) = bytes.split_at_mut_checked(NONCE_LEN)?;
        let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
        let plain = self
            .0
            .open_in_place(nonce, Aad::from(DOMAIN), sealed)
            .ok()?;
        let (&[version, environment], rest) = plain.split_first_chunk()?;
        let (issued, token) = rest.split_first_chunk()?;
        let environment = match (version, environment) {
            (VERSION, 0) => Environment::Development,
            (VERSION, 1) => Environment::Production,
            _ => return None,
        };
        (now.saturating_sub(u64::from_be_bytes(*issued)) < LIFETIME_SECS).then(|| Device {
            environment,
            token: token.to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device() -> Device {
        Device {
            environment: Environment::Production,
            token: vec![7; 32],
        }
    }

    #[test]
    fn a_handle_opens_with_its_key_until_it_expires() {
        let key = HandleKey::new(&[1; 32]);
        let handle = key.seal(&device(), 1_000).unwrap();
        assert_ne!(handle, key.seal(&device(), 1_000).unwrap());
        assert!(handle.len() <= 512, "the limit of a push registration");
        assert_eq!(key.open(&handle, 1_000), Some(device()));
        assert_eq!(key.open(&handle, 1_000 + LIFETIME_SECS), None);
        assert_eq!(HandleKey::new(&[2; 32]).open(&handle, 1_000), None);
        let mut changed = handle.into_bytes();
        changed[20] = if changed[20] == b'A' { b'B' } else { b'A' };
        assert_eq!(key.open(&String::from_utf8(changed).unwrap(), 1_000), None);
        assert_eq!(key.open("", 0), None);
        assert_eq!(key.open("not a handle", 0), None);
    }

    #[test]
    fn a_token_is_hexadecimal_of_a_plausible_length() {
        assert_eq!(token_bytes(&"0aFF".repeat(16)), Some([10, 255].repeat(16)));
        for text in ["", "0a", &"0".repeat(65), &"zz".repeat(32), &"é".repeat(32)] {
            assert_eq!(token_bytes(text), None, "{text}");
        }
    }

    #[test]
    fn the_key_file_is_created_once_for_its_owner() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("handle.key");
        let handle = HandleKey::open_or_create(&path)
            .unwrap()
            .seal(&device(), 5)
            .unwrap();
        let again = HandleKey::open_or_create(&path).unwrap();
        assert_eq!(again.open(&handle, 5), Some(device()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::write(&path, b"short").unwrap();
        assert!(matches!(
            HandleKey::open_or_create(&path),
            Err(Error::HandleKey)
        ));
    }
}
