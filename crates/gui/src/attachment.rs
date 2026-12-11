//! Staging and sending one file from a composer draft.

use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;

use airc_api::api::Request;
use airc_api::attachment::{self, ReadError};
use airc_api::limits::{MAX_BLOB_BYTES, MAX_LABEL_BYTES};
use egui::{ColorImage, Context, TextureHandle, TextureOptions};

use crate::daemon::Stream;
use crate::dialog::Retry;
use crate::imaging;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct Destination {
    pub stream: Stream,
    pub reply_to: Option<String>,
}

#[derive(Clone, Copy)]
pub(crate) enum Mode {
    Image,
    File,
}

pub(crate) struct File {
    pub name: String,
    bytes: Vec<u8>,
    media_type: Option<&'static str>,
}

pub(crate) struct Staged {
    pub file: Arc<File>,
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
                Some(ctx.load_texture("staged attachment", pixels, TextureOptions::LINEAR));
        }
        self.texture.as_ref()
    }
}

pub(crate) struct Upload {
    pub destination: Destination,
    pub file: Arc<File>,
    pub text: String,
    pub idem: String,
}

impl Upload {
    pub fn request(self) -> Request {
        attachment::Attachment {
            channel: self.destination.stream.channel,
            sub: self.destination.stream.sub,
            reply_to: self.destination.reply_to,
            text: self.text,
            media_type: self.file.media_type.map(str::to_owned),
            name: Some(self.file.name.clone()),
            idem: Some(self.idem),
        }
        .request(&self.file.bytes)
    }
}

pub(crate) fn read(path: &Path, mode: Mode) -> Result<Staged, String> {
    let kind = match mode {
        Mode::Image => "image",
        Mode::File => "file",
    };
    let metadata = path
        .metadata()
        .map_err(|error| format!("Could not read the {kind}: {error}"))?;
    if !metadata.is_file() {
        return Err("Choose a regular file.".into());
    }
    let bytes = attachment::read(path).map_err(|error| match error {
        ReadError::TooLarge { .. } => {
            format!(
                "Attachments can be up to {} MiB.",
                MAX_BLOB_BYTES / 1_048_576
            )
        }
        ReadError::Io(error) => format!("Could not read the {kind}: {error}"),
    })?;
    let format = imaging::readable_format(&bytes);
    if matches!(mode, Mode::Image) && format.is_none() {
        return Err("Choose a PNG, JPEG, GIF, WebP, BMP, ICO, or TIFF image.".into());
    }
    let preview =
        format.and_then(|format| imaging::decode_full(&bytes).map(|image| (format, image)));
    if matches!(mode, Mode::Image) && preview.is_none() {
        return Err(imaging::refusal(&bytes));
    }
    let media_type = preview.as_ref().map(|(format, _)| format.to_mime_type());
    let name = path.file_name().map_or_else(
        || "Attachment".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    if name.len() > MAX_LABEL_BYTES {
        return Err("The attachment filename is too long. Rename the file and try again.".into());
    }
    Ok(Staged {
        file: Arc::new(File {
            name,
            bytes,
            media_type,
        }),
        retry: Retry::default(),
        pixels: preview
            .map(|(_, image)| imaging::preview_pixels(image, (PREVIEW_SIDE, PREVIEW_SIDE))),
        texture: None,
    })
}

/// Saves complete verified bytes, preserving anything at the selected path.
pub(crate) fn save(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(bytes)?;
    file.persist_noclobber(path)
        .map(drop)
        .map_err(|error| error.error)
}
