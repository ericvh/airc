//! Staging and sending one image from a composer draft.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use airc_daemon::api::Request;
use airc_proto::limits::{MAX_BLOB_BYTES, MAX_LABEL_BYTES};
use egui::{ColorImage, Context, TextureHandle, TextureOptions};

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
    /// Pixels of the preview, until its texture is made.
    pixels: Option<ColorImage>,
    texture: Option<TextureHandle>,
}

/// Longest side of a staged image's preview, in pixels.
pub(crate) const PREVIEW_SIDE: u32 = 320;

impl Staged {
    /// The preview's texture, made on first use.
    pub fn preview(&mut self, ctx: &Context) -> Option<&TextureHandle> {
        if let Some(pixels) = self.pixels.take() {
            self.texture =
                Some(ctx.load_texture("staged image attachment", pixels, TextureOptions::LINEAR));
        }
        self.texture.as_ref()
    }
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
    let Some(decoded) = crate::previews::decode_full(&bytes) else {
        return Err(crate::previews::refusal(&bytes));
    };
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
        pixels: Some(crate::previews::preview_pixels(
            decoded,
            (PREVIEW_SIDE, PREVIEW_SIDE),
        )),
        texture: None,
    })
}
