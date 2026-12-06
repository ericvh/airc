//! Bounded previews of verified image attachments.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    io::Cursor,
    sync::mpsc::Sender,
    time::{Duration, Instant},
};

use airc_daemon::{
    api::{AttachmentData, AttachmentRef, Request},
    client::{Client, Error},
};
use egui::{
    Align2, ColorImage, Context, FontId, Galley, Pos2, Rect, Stroke, StrokeKind, TextureHandle,
    TextureOptions, Ui, vec2,
};
use image::{DynamicImage, ImageDecoder, ImageReader, Limits};

use crate::{identifiers, theme};

const IMAGE_WIDTH: f32 = 460.0;
const HEADER: f32 = 25.0;
const GAP: f32 = 7.0;
const CACHE_SIZE: usize = 24;
const IN_FLIGHT: usize = 2;
const RETRY: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct Key {
    channel: String,
    message: String,
    blob: String,
    size: u64,
}

#[derive(Clone, Copy)]
pub(crate) enum ErrorKind {
    Temporary,
    Unsupported,
}

enum Cached {
    Ready(TextureHandle),
    RetryAt(Instant),
    Unsupported,
}

#[derive(Default)]
pub(crate) struct Cache {
    items: HashMap<Key, Cached>,
    order: VecDeque<Key>,
    outstanding: HashSet<Key>,
    queued: Vec<Key>,
    revision: u64,
}

pub(crate) struct View<'a> {
    pub cache: &'a mut Cache,
    pub channel: &'a str,
}

impl Cache {
    pub(crate) fn dispatch(&mut self, sender: &Sender<Key>) {
        for key in self.queued.drain(..) {
            if let Err(std::sync::mpsc::SendError(key)) = sender.send(key) {
                self.outstanding.remove(&key);
            }
        }
    }

    pub(crate) fn complete(&mut self, key: Key, result: Result<TextureHandle, ErrorKind>) {
        if !self.outstanding.remove(&key) {
            return;
        }
        let entry = match result {
            Ok(texture) => Cached::Ready(texture),
            Err(ErrorKind::Temporary) => Cached::RetryAt(Instant::now() + RETRY),
            Err(ErrorKind::Unsupported) => Cached::Unsupported,
        };
        if self.items.len() >= CACHE_SIZE
            && let Some(old) = self.order.pop_front()
        {
            self.items.remove(&old);
        }
        self.order.push_back(key.clone());
        self.items.insert(key, entry);
        self.revision = self.revision.wrapping_add(1);
    }

    #[cfg(test)]
    pub(crate) fn ready_for_message(&self, message: &str) -> bool {
        self.items
            .iter()
            .any(|(key, state)| key.message == message && matches!(state, Cached::Ready(_)))
    }

    fn image(&mut self, ui: &Ui, frame: Rect, key: Key) {
        let (label, retry) = match self.items.get(&key) {
            Some(Cached::Ready(texture)) => {
                let original = texture.resolution_vec2();
                let image = Rect::from_min_size(frame.min, fit_image(original, frame.size()));
                egui::Image::new((texture.id(), original))
                    .corner_radius(7)
                    .paint_at(ui, image);
                ui.painter().rect_stroke(
                    image,
                    7.0,
                    Stroke::new(1.0_f32, theme::BORDER),
                    StrokeKind::Inside,
                );
                return;
            }
            Some(Cached::RetryAt(due)) if *due > Instant::now() => {
                ui.ctx()
                    .request_repaint_after(due.saturating_duration_since(Instant::now()));
                ("Image preview unavailable", false)
            }
            Some(Cached::Unsupported) => ("Image preview unavailable", false),
            _ => ("Loading image preview…", true),
        };
        if retry && self.outstanding.len() < IN_FLIGHT && self.outstanding.insert(key.clone()) {
            self.items.remove(&key);
            self.order.retain(|old| old != &key);
            self.queued.push(key);
        }
        placeholder(ui, frame, label);
    }
}

fn fit_image(original: egui::Vec2, bounds: egui::Vec2) -> egui::Vec2 {
    original * (bounds.x / original.x).min(bounds.y / original.y).min(1.0)
}

fn placeholder(ui: &Ui, frame: Rect, label: &str) {
    ui.painter().rect(
        frame,
        7.0,
        theme::BACKGROUND,
        Stroke::new(1.0_f32, theme::BORDER),
        StrokeKind::Inside,
    );
    ui.painter().text(
        frame.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.0),
        theme::MUTED,
    );
}

pub(crate) fn load(
    ctx: &Context,
    client: Result<&mut Client, Error>,
    key: &Key,
) -> Result<TextureHandle, ErrorKind> {
    let client = client.map_err(|_| ErrorKind::Temporary)?;
    let attachment: AttachmentData = client
        .call_as(&Request::AttachmentGet {
            channel: key.channel.clone(),
            message: key.message.clone(),
            blob: key.blob.clone(),
            wait_ms: Some(1500),
        })
        .map_err(|error| match error {
            Error::Api(error) if !error.retryable => ErrorKind::Unsupported,
            _ => ErrorKind::Temporary,
        })?;
    let expected = usize::try_from(key.size).map_err(|_| ErrorKind::Unsupported)?;
    if attachment.attachment.blob != key.blob
        || attachment.attachment.size != key.size
        || expected > airc_proto::limits::MAX_BLOB_BYTES
        || attachment.data.len() != expected * 2
    {
        return Err(ErrorKind::Unsupported);
    }
    let bytes = hex::decode(&attachment.data).map_err(|_| ErrorKind::Unsupported)?;
    let image = decode(&bytes).ok_or(ErrorKind::Unsupported)?;
    Ok(ctx.load_texture("verified image attachment", image, TextureOptions::LINEAR))
}

pub(crate) fn decode(bytes: &[u8]) -> Option<ColorImage> {
    let image = decode_full(bytes)?;
    let image = image
        .thumbnail(image.width().min(768), image.height().min(576))
        .into_rgba8();
    Some(ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    ))
}

/// Decodes an untrusted image of at most 4096 pixels a side, oriented as
/// its metadata says.
pub(crate) fn decode_full(bytes: &[u8]) -> Option<DynamicImage> {
    decode_bounded(bytes, 4096)
}

/// Decodes an untrusted image of at most `side` pixels a side, oriented as
/// its metadata says.
pub(crate) fn decode_bounded(bytes: &[u8], side: u32) -> Option<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(side);
    limits.max_image_height = Some(side);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    if decoder.total_bytes() > 48 * 1024 * 1024 {
        return None;
    }
    let orientation = decoder.orientation().ok();
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    Some(image)
}

pub(crate) struct Layout {
    entries: Vec<Item>,
    width: f32,
    pub height: f32,
    revision: Option<u64>,
}

struct Item {
    title: std::sync::Arc<Galley>,
    image_height: f32,
    max_image_height: f32,
}

impl Layout {
    pub(crate) fn new(ui: &Ui, attachments: &[AttachmentRef], width: f32) -> Self {
        let width = width.clamp(70.0, IMAGE_WIDTH);
        let mut height = 0.0;
        let entries = attachments
            .iter()
            .map(|attachment| {
                let name = attachment
                    .name
                    .as_deref()
                    .unwrap_or_else(|| theme::short(&attachment.blob));
                let mut label =
                    identifiers::label(&theme::literal(name, false), 12.5, theme::MUTED);
                label.wrap.max_width = width - 14.0;
                label.wrap.max_rows = 1;
                label.wrap.break_anywhere = true;
                let image_height = if is_image(attachment) {
                    (width * 0.57).clamp(76.0, 246.0)
                } else {
                    0.0
                };
                height += HEADER + image_height + GAP;
                Item {
                    title: ui.painter().layout_job(label),
                    image_height,
                    max_image_height: image_height,
                }
            })
            .collect();
        Self {
            entries,
            width,
            height,
            revision: None,
        }
    }

    pub(crate) fn fit(&mut self, message: &airc_daemon::api::Message, view: &View<'_>) -> f32 {
        if self.entries.is_empty() || self.revision == Some(view.cache.revision) {
            return 0.0;
        }
        self.revision = Some(view.cache.revision);
        let mut change = 0.0;
        for (slot, attachment) in self.entries.iter_mut().zip(&message.attachments) {
            if slot.max_image_height == 0.0 {
                continue;
            }
            let key = key(view.channel, message, attachment);
            let height = match view.cache.items.get(&key) {
                Some(Cached::Ready(texture)) => fit_image(
                    texture.resolution_vec2(),
                    vec2(self.width, slot.max_image_height),
                )
                .y
                .max(14.0),
                Some(Cached::Unsupported) => 32.0,
                _ => slot.max_image_height,
            };
            change += height - slot.image_height;
            slot.image_height = height;
        }
        self.height += change;
        change
    }

    pub(crate) fn show(
        &self,
        ui: &Ui,
        mut origin: Pos2,
        message: &airc_daemon::api::Message,
        mut view: Option<&mut View<'_>>,
    ) {
        for (slot, attachment) in self.entries.iter().zip(&message.attachments) {
            let header = Rect::from_min_size(origin, vec2(self.width, HEADER));
            if header.intersects(ui.clip_rect()) {
                ui.painter()
                    .galley(origin + vec2(2.0, 4.0), slot.title.clone(), theme::MUTED);
                ui.interact(
                    header,
                    ui.make_persistent_id((&message.id, &attachment.blob, "attachment")),
                    egui::Sense::hover(),
                )
                .on_hover_ui(|ui| {
                    if let Some(name) = &attachment.name {
                        ui.label(theme::literal(name, false));
                    }
                    ui.monospace(&attachment.blob);
                    ui.label(theme::caption(format!("{} bytes", attachment.size)));
                });
            }
            if slot.image_height > 0.0 {
                let frame = Rect::from_min_size(
                    origin + vec2(0.0, HEADER),
                    vec2(self.width, slot.image_height),
                );
                if frame.intersects(ui.clip_rect()) {
                    if let Some(view) = view.as_deref_mut() {
                        view.cache
                            .image(ui, frame, key(view.channel, message, attachment));
                    } else {
                        placeholder(ui, frame, "Image attachment");
                    }
                }
            }
            origin.y += HEADER + slot.image_height + GAP;
        }
    }
}

fn key(channel: &str, message: &airc_daemon::api::Message, attachment: &AttachmentRef) -> Key {
    Key {
        channel: channel.to_owned(),
        message: message.id.clone(),
        blob: attachment.blob.clone(),
        size: attachment.size,
    }
}

fn is_image(attachment: &AttachmentRef) -> bool {
    let media = attachment
        .media_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    media.starts_with("image/")
        || (media == "application/octet-stream"
            && attachment
                .name
                .as_deref()
                .and_then(|name| name.rsplit_once('.'))
                .is_some_and(|(_, ext)| {
                    matches!(
                        ext.to_ascii_lowercase().as_str(),
                        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tif" | "tiff"
                    )
                }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoding_is_bounded_and_preserves_image_pixels() {
        let png = |image: DynamicImage| {
            let mut png = Cursor::new(Vec::new());
            image.write_to(&mut png, image::ImageFormat::Png).unwrap();
            png.into_inner()
        };
        let image = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            900,
            450,
            image::Rgba([40, 120, 215, 255]),
        ));
        let thumbnail = decode(&png(image)).unwrap();
        assert_eq!(thumbnail.resolution(), [768, 384]);
        assert_eq!(thumbnail.pixels()[0], egui::Color32::from_rgb(40, 120, 215));
        assert!(decode(&png(DynamicImage::new_rgba8(4097, 1))).is_none());
        assert!(decode(b"<svg xmlns='http://www.w3.org/2000/svg'/>").is_none());
    }
}
