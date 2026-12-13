//! Reading a file to send as an attachment, and the request that sends it.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use crate::api::{Request, op};
use crate::{limits, text};

/// Why a file could not be read to send.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    /// The file could not be opened or read.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// The file holds more than the limit.
    #[error("the file exceeds {limit} bytes")]
    TooLarge {
        /// The limit, in bytes.
        limit: usize,
    },
}

/// Reads at most `limit` bytes of the file at `path`. A longer file is
/// refused after reading one byte past the limit.
pub fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>, ReadError> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(u64::try_from(limit).unwrap_or(u64::MAX).saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(ReadError::TooLarge { limit });
    }
    Ok(bytes)
}

/// Reads the file at `path` to attach: at most
/// [`limits::MAX_BLOB_BYTES`].
pub fn read(path: &Path) -> Result<Vec<u8>, ReadError> {
    read_bounded(path, limits::MAX_BLOB_BYTES)
}

/// A message with one attachment, without the attachment's bytes. The
/// fields are those of [`Request::MessageAttach`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Attachment {
    /// Channel token or tracked channel name.
    pub channel: String,
    /// Sub-channel token.
    pub sub: Option<String>,
    /// Message text.
    pub text: String,
    /// Message this one replies to.
    pub reply_to: Option<String>,
    /// Media type of the attachment.
    pub media_type: Option<String>,
    /// File name of the attachment.
    pub name: Option<String>,
    /// Retry key.
    pub idem: Option<String>,
}

impl Attachment {
    /// The `message_attach` request that sends `bytes` with this message.
    pub fn request(self, bytes: &[u8]) -> Request {
        Request::MessageAttach(op::MessageAttach {
            channel: self.channel,
            sub: self.sub,
            text: self.text,
            reply_to: self.reply_to,
            data: text::hex(bytes),
            media_type: self.media_type,
            name: self.name,
            idem: self.idem,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_up_to_the_limit_and_refuses_more() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        std::fs::write(&path, [7u8; 5]).unwrap();
        assert_eq!(read_bounded(&path, 5).unwrap(), [7u8; 5]);
        assert!(matches!(
            read_bounded(&path, 4),
            Err(ReadError::TooLarge { limit: 4 })
        ));
        assert!(matches!(
            read_bounded(&dir.path().join("absent"), 4),
            Err(ReadError::Io(_))
        ));
    }

    #[test]
    fn a_file_one_byte_over_the_attachment_limit_is_rejected() {
        let file = tempfile::NamedTempFile::new().unwrap();
        file.as_file()
            .set_len(limits::MAX_BLOB_BYTES as u64 + 1)
            .unwrap();
        assert!(matches!(
            read(file.path()),
            Err(ReadError::TooLarge {
                limit: limits::MAX_BLOB_BYTES
            })
        ));
    }

    #[test]
    fn the_request_carries_the_bytes_in_hexadecimal() {
        let attachment = Attachment {
            channel: "ch:00".into(),
            name: Some("a.txt".into()),
            ..Attachment::default()
        };
        let Request::MessageAttach(op::MessageAttach { data, name, .. }) =
            attachment.request(&[0x0f, 0xa0])
        else {
            panic!("not an attachment request");
        };
        assert_eq!((data.as_str(), name.as_deref()), ("0fa0", Some("a.txt")));
    }
}
