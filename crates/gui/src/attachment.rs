//! Staging and sending one image from a composer draft.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use airc_daemon::api::Request;
use airc_proto::limits::{MAX_BLOB_BYTES, MAX_LABEL_BYTES};

use crate::daemon::Stream;
use crate::dialog::Retry;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct Destination {
    pub stream: Stream,
    pub reply_to: Option<String>,
}

pub(crate) struct Image {
    pub name: String,
    bytes: Vec<u8>,
    media_type: &'static str,
}

pub(crate) struct Staged {
    pub image: Arc<Image>,
    pub retry: Retry<String>,
}

pub(crate) struct Upload {
    pub destination: Destination,
    pub image: Arc<Image>,
    pub text: String,
    pub idem: String,
}

impl Upload {
    pub fn request(self) -> Request {
        Request::MessageAttach {
            channel: self.destination.stream.channel,
            sub: self.destination.stream.sub,
            reply_to: self.destination.reply_to,
            text: self.text,
            data: hex::encode(&self.image.bytes),
            media_type: Some(self.image.media_type.into()),
            name: Some(self.image.name.clone()),
            idem: Some(self.idem),
        }
    }
}

#[cfg(feature = "native")]
pub(crate) fn pick() -> Option<std::path::PathBuf> {
    rfd::FileDialog::new()
        .set_title("Attach an image")
        .add_filter(
            "Images",
            &[
                "png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "tif", "tiff",
            ],
        )
        .pick_file()
}

#[cfg(not(feature = "native"))]
pub(crate) fn pick() -> Option<std::path::PathBuf> {
    None
}

pub(crate) fn read(path: &Path) -> Result<Staged, String> {
    let metadata = path
        .metadata()
        .map_err(|error| format!("Could not read the image: {error}"))?;
    if !metadata.is_file() {
        return Err("Choose an image file.".into());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX_BLOB_BYTES as u64 + 1).read_to_end(&mut bytes))
        .map_err(|error| format!("Could not read the image: {error}"))?;
    if bytes.len() > MAX_BLOB_BYTES {
        return Err(format!(
            "Choose an image up to {} MiB.",
            MAX_BLOB_BYTES / 1_048_576
        ));
    }
    let format = image::guess_format(&bytes)
        .ok()
        .filter(image::ImageFormat::reading_enabled)
        .ok_or("Choose a PNG, JPEG, GIF, WebP, BMP, ICO, or TIFF image.")?;
    if crate::previews::decode(&bytes).is_none() {
        return Err("This image is damaged or too large to preview.".into());
    }
    let name = path.file_name().map_or_else(
        || "Image".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    if name.len() > MAX_LABEL_BYTES {
        return Err("The image filename is too long. Rename the file and try again.".into());
    }
    Ok(Staged {
        image: Arc::new(Image {
            name,
            bytes,
            media_type: format.to_mime_type(),
        }),
        retry: Retry::default(),
    })
}
