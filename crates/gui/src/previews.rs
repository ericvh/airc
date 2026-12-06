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

/// Share of the message pane's width an image preview may take.
const IMAGE_SHARE: f32 = 0.6;
/// Most height of an image preview, as a share of its most width.
const IMAGE_ASPECT: f32 = 0.75;
/// Sides of the texture a preview keeps, in pixels. An image is sent and
/// stored as its file; only the preview is scaled.
const TEXTURE: (u32, u32) = (1280, 960);
/// Longest side of the texture the viewer shows, in pixels.
const VIEWER: u32 = 4096;
/// Space kept around the image in the viewer, in points.
const VIEWER_MARGIN: f32 = 40.0;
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
    /// The texture of the viewer, where the preview's is not enough.
    large: bool,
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
    /// The preview whose image the viewer shows.
    viewed: Option<Key>,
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

    /// Shows the image of a clicked preview over the window, as large as
    /// the window and the image allow. A click or Escape closes it.
    pub(crate) fn viewer(&mut self, ctx: &Context) {
        let Some(preview) = self.viewed.clone() else {
            return;
        };
        let Some(Cached::Ready(small)) = self.items.get(&preview) else {
            self.viewed = None;
            return;
        };
        let small = small.clone();
        let large = Key {
            large: true,
            ..preview
        };
        // A preview that was not scaled down already holds every pixel.
        let [width, height] = small.resolution();
        let scaled = width as u32 >= TEXTURE.0 || height as u32 >= TEXTURE.1;
        let texture = match self.items.get(&large) {
            Some(Cached::Ready(texture)) => texture.clone(),
            Some(_) => small,
            None => {
                if scaled && self.outstanding.insert(large.clone()) {
                    self.queued.push(large.clone());
                }
                small
            }
        };
        let space = ctx.content_rect().size() - egui::Vec2::splat(2.0 * VIEWER_MARGIN);
        let pixels = texture.resolution_vec2();
        // While the large texture loads, the preview stands in at the same
        // place, so the image sharpens without moving.
        let most = if scaled {
            f32::INFINITY
        } else {
            1.0 / ctx.pixels_per_point()
        };
        let size = pixels
            * (space.x / pixels.x)
                .min(space.y / pixels.y)
                .min(most)
                .max(0.01);
        let modal = egui::Modal::new(egui::Id::unique("image-viewer"))
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let (area, response) = ui.allocate_exact_size(size, egui::Sense::click());
                egui::Image::new((texture.id(), size))
                    .corner_radius(7)
                    .paint_at(ui, area);
                response.clicked()
            });
        if modal.inner || modal.should_close() {
            self.viewed = None;
            // The large texture is held only while it is shown.
            self.items.remove(&large);
            self.order.retain(|key| key != &large);
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// Whether the viewer is open.
    #[cfg(test)]
    pub(crate) fn viewing(&self) -> bool {
        self.viewed.is_some()
    }

    #[cfg(test)]
    pub(crate) fn ready_for_message(&self, message: &str) -> bool {
        self.items.iter().any(|(key, state)| {
            key.message == message && !key.large && matches!(state, Cached::Ready(_))
        })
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
                let response = ui
                    .interact(
                        image,
                        ui.make_persistent_id((&key.message, &key.blob, "view")),
                        egui::Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, "View the image")
                });
                if response.clicked() {
                    self.viewed = Some(key);
                }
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
    let bounds = if key.large {
        // No texture may exceed what the graphics device takes.
        let side = ctx
            .input(|input| input.max_texture_side)
            .try_into()
            .map_or(VIEWER, |most: u32| most.min(VIEWER));
        (side, side)
    } else {
        TEXTURE
    };
    let image = decode_within(&bytes, bounds).ok_or(ErrorKind::Unsupported)?;
    Ok(ctx.load_texture("verified image attachment", image, TextureOptions::LINEAR))
}

pub(crate) fn decode(bytes: &[u8]) -> Option<ColorImage> {
    decode_within(bytes, TEXTURE)
}

/// Decodes an untrusted image and scales it down to fit `bounds` pixels.
fn decode_within(bytes: &[u8], bounds: (u32, u32)) -> Option<ColorImage> {
    let image = decode_full(bytes)?;
    let image = image
        .thumbnail(image.width().min(bounds.0), image.height().min(bounds.1))
        .into_rgba8();
    Some(ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    ))
}

/// Longest side of an image that is decoded, in pixels.
const MAX_SIDE: u32 = 16_384;
/// Most bytes an image may take while it is decoded. A file of 4 MiB can
/// state any size, so this bounds what a received image costs.
const MAX_DECODED: u64 = 256 * 1024 * 1024;

/// Decodes an untrusted image of at most [`MAX_SIDE`] pixels a side,
/// oriented as its metadata says.
pub(crate) fn decode_full(bytes: &[u8]) -> Option<DynamicImage> {
    decode_bounded(bytes, MAX_SIDE)
}

/// Why [`decode`] refuses `bytes`, for the person who chose the file.
pub(crate) fn refusal(bytes: &[u8]) -> String {
    let decoder = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| error.to_string())
        .and_then(|reader| reader.into_decoder().map_err(|error| error.to_string()));
    let decoder = match decoder {
        Ok(decoder) => decoder,
        Err(error) => return format!("This image could not be read: {error}."),
    };
    let (width, height) = decoder.dimensions();
    if width > MAX_SIDE || height > MAX_SIDE {
        return format!(
            "This image is {width} × {height} pixels. An image of up to {MAX_SIDE} pixels a \
             side can be shown."
        );
    }
    if decoder.total_bytes() > MAX_DECODED {
        return format!(
            "This image takes {} MiB once decoded ({width} × {height} pixels, {:?}). The \
             limit is {} MiB.",
            decoder.total_bytes() / 1_048_576,
            decoder.color_type(),
            MAX_DECODED / 1_048_576
        );
    }
    match DynamicImage::from_decoder(decoder) {
        Ok(_) => "This image could not be prepared for a preview.".into(),
        Err(error) => format!("This image could not be decoded: {error}."),
    }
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
    limits.max_alloc = Some(MAX_DECODED + 64 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    if decoder.total_bytes() > MAX_DECODED {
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
        let width = (width * IMAGE_SHARE).max(70.0);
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
                    (width * IMAGE_ASPECT).max(76.0)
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
        large: false,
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
    fn the_viewer_loads_a_large_texture_and_drops_it_when_closed() {
        let ctx = Context::default();
        let texture = |side: [usize; 2]| {
            ctx.load_texture(
                "test",
                ColorImage::filled(side, egui::Color32::WHITE),
                TextureOptions::LINEAR,
            )
        };
        let frame = |cache: &mut Cache, events: Vec<egui::Event>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                    events,
                    ..Default::default()
                },
                |ui| cache.viewer(ui.ctx()),
            );
            output.textures_delta.clear();
        };
        let preview = Key {
            channel: "ch".into(),
            message: "m".into(),
            blob: "b".into(),
            size: 1,
            large: false,
        };
        let large = Key {
            large: true,
            ..preview.clone()
        };
        let mut cache = Cache::default();
        cache.outstanding.insert(preview.clone());
        cache.complete(preview.clone(), Ok(texture([1280, 369])));

        // A preview that was scaled down asks for the large texture once.
        cache.viewed = Some(preview.clone());
        frame(&mut cache, Vec::new());
        frame(&mut cache, Vec::new());
        assert_eq!(cache.queued, std::slice::from_ref(&large));
        cache.queued.clear();
        cache.complete(large.clone(), Ok(texture([2048, 590])));
        frame(&mut cache, Vec::new());
        assert!(cache.viewing() && cache.items.contains_key(&large));

        let escape = |pressed| egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut cache, vec![escape(true)]);
        frame(&mut cache, vec![escape(false)]);
        assert!(!cache.viewing());
        assert!(!cache.items.contains_key(&large) && cache.items.contains_key(&preview));

        // A preview that holds every pixel of its image asks for nothing.
        let small = Key {
            message: "n".into(),
            ..preview
        };
        cache.outstanding.insert(small.clone());
        cache.complete(small.clone(), Ok(texture([300, 200])));
        cache.viewed = Some(small);
        frame(&mut cache, Vec::new());
        assert!(cache.viewing() && cache.queued.is_empty());
    }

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
        assert_eq!(thumbnail.resolution(), [900, 450]);
        assert_eq!(thumbnail.pixels()[0], egui::Color32::from_rgb(40, 120, 215));
        // A wide capture is kept whole and scaled for the preview.
        let wide = decode(&png(DynamicImage::new_rgba8(7979, 2298))).unwrap();
        assert_eq!(wide.resolution(), [1280, 369]);
        assert!(decode(&png(DynamicImage::new_rgba8(16_385, 1))).is_none());
        assert_eq!(
            refusal(&png(DynamicImage::new_rgba8(16_385, 1))),
            "This image is 16385 × 1 pixels. An image of up to 16384 pixels a side can be shown."
        );
        assert!(refusal(b"\x89PNG\r\n\x1a\nbroken").starts_with("This image could not be"));
        assert!(decode(b"<svg xmlns='http://www.w3.org/2000/svg'/>").is_none());
    }
}
