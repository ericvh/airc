//! Bounded previews of verified image attachments.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    io::Cursor,
    sync::mpsc::Sender,
    time::{Duration, Instant},
};

use airc_daemon::{
    api::{AttachmentData, AttachmentRef, Message, Request},
    client::{Client, Error},
};
use egui::{
    Align2, Color32, ColorImage, Context, CursorIcon, FontId, Galley, Id, Pos2, Rect, Role, Sense,
    Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, WidgetInfo, pos2, vec2,
};
use image::{DynamicImage, ImageDecoder, ImageReader, Limits};

use crate::{icons::Icon, identifiers, theme};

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
const DISCLOSURE_WIDTH: f32 = 16.0;
const PATCH_BUTTON_WIDTH: f32 = 62.0;
const COMPACT_PATCH_BUTTON_WIDTH: f32 = 25.0;
const CACHE_ENTRIES: usize = 48;
const CACHE_BYTES: usize = 96 * 1024 * 1024;
const MEASURED_ENTRIES: usize = 2048;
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

pub(crate) struct Preview {
    texture: TextureHandle,
    original: egui::Vec2,
}

enum Cached {
    Ready(Preview),
    RetryAt(Instant),
    Unsupported,
}

#[derive(Clone, Copy, PartialEq)]
enum Extent {
    Image(egui::Vec2),
    Unsupported,
}

impl Cached {
    fn bytes(&self) -> usize {
        match self {
            Self::Ready(preview) => {
                let [width, height] = preview.texture.resolution();
                width * height * size_of::<Color32>()
            }
            _ => 0,
        }
    }
}

#[derive(Default)]
pub(crate) struct Cache {
    items: HashMap<Key, Cached>,
    order: VecDeque<Key>,
    bytes: usize,
    /// Layout survives texture eviction and retries.
    measured: HashMap<Key, Extent>,
    measured_order: VecDeque<Key>,
    outstanding: HashSet<Key>,
    queued: Vec<Key>,
    revision: u64,
    /// Inline visibility belongs to the attachment and survives layout and texture eviction.
    collapsed: HashSet<Id>,
    /// The preview whose image the viewer shows.
    viewed: Option<Key>,
}

pub(crate) struct View<'a> {
    pub cache: &'a mut Cache,
    pub channel: &'a str,
}

impl Cache {
    fn toggle(&mut self, id: Id) {
        if !self.collapsed.remove(&id) {
            self.collapsed.insert(id);
        }
        self.revision = self.revision.wrapping_add(1);
    }

    pub(crate) fn dispatch(&mut self, sender: &Sender<Key>) {
        for key in self.queued.drain(..) {
            if let Err(std::sync::mpsc::SendError(key)) = sender.send(key) {
                self.outstanding.remove(&key);
            }
        }
    }

    pub(crate) fn complete(&mut self, key: Key, result: Result<Preview, ErrorKind>) {
        if !self.outstanding.remove(&key) {
            return;
        }
        let entry = match result {
            Ok(preview) => Cached::Ready(preview),
            Err(ErrorKind::Temporary) => Cached::RetryAt(Instant::now() + RETRY),
            Err(ErrorKind::Unsupported) => Cached::Unsupported,
        };
        self.remember_extent(&key, &entry);
        self.insert(key, entry);
    }

    fn remember_extent(&mut self, key: &Key, entry: &Cached) {
        if key.large {
            return;
        }
        let extent = match entry {
            Cached::Ready(image) => Extent::Image(image.texture.resolution_vec2()),
            Cached::Unsupported if !self.measured.contains_key(key) => Extent::Unsupported,
            _ => return,
        };
        if let Some(old) = self.measured.get_mut(key) {
            if *old == extent {
                return;
            }
            *old = extent;
        } else {
            if self.measured.len() == MEASURED_ENTRIES
                && let Some(old) = self.measured_order.pop_front()
            {
                self.measured.remove(&old);
            }
            self.measured_order.push_back(key.clone());
            self.measured.insert(key.clone(), extent);
        }
        self.revision = self.revision.wrapping_add(1);
    }

    fn insert(&mut self, key: Key, entry: Cached) {
        self.remove(&key);
        let bytes = entry.bytes();
        if bytes > CACHE_BYTES {
            return;
        }
        while self.items.len() >= CACHE_ENTRIES || self.bytes + bytes > CACHE_BYTES {
            let Some(index) = self.order.iter().position(|old| !self.view_uses(old)) else {
                return;
            };
            let old = self.order.remove(index).expect("index in cache order");
            self.remove_item(&old);
        }
        self.bytes += bytes;
        self.order.push_back(key.clone());
        self.items.insert(key, entry);
    }

    fn view_uses(&self, key: &Key) -> bool {
        self.viewed.as_ref().is_some_and(|viewed| {
            viewed.channel == key.channel
                && viewed.message == key.message
                && viewed.blob == key.blob
                && viewed.size == key.size
        })
    }

    fn remove(&mut self, key: &Key) {
        self.order.retain(|old| old != key);
        self.remove_item(key);
    }

    fn remove_item(&mut self, key: &Key) {
        if let Some(old) = self.items.remove(key) {
            self.bytes -= old.bytes();
        }
    }

    fn touch(&mut self, key: &Key) {
        if let Some(index) = self.order.iter().position(|old| old == key) {
            let key = self.order.remove(index).expect("index in cache order");
            self.order.push_back(key);
        }
    }

    fn request(&mut self, ctx: &Context, key: Key) {
        match self.items.get(&key) {
            Some(Cached::RetryAt(due)) if *due > Instant::now() => {
                ctx.request_repaint_after(due.saturating_duration_since(Instant::now()));
            }
            Some(Cached::Ready(_) | Cached::Unsupported) => {}
            _ if self.outstanding.len() < IN_FLIGHT && self.outstanding.insert(key.clone()) => {
                self.remove(&key);
                self.queued.push(key);
            }
            _ => {}
        }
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
        let (small, original) = (small.texture.clone(), small.original);
        self.touch(&preview);
        let large = Key {
            large: true,
            ..preview
        };
        let space = (ctx.content_rect().size() - egui::Vec2::splat(2.0 * VIEWER_MARGIN))
            .max(egui::Vec2::splat(1.0));
        let scale = ctx.pixels_per_point();
        let size = fit_image(original / scale, space);
        let shown = size * scale;
        let small_pixels = small.resolution_vec2();
        let texture = match self.items.get(&large) {
            Some(Cached::Ready(preview)) => {
                let ready = preview.texture.clone();
                self.touch(&large);
                ready
            }
            _ if shown.x > small_pixels.x + 1.0 || shown.y > small_pixels.y + 1.0 => {
                self.request(ctx, large);
                small
            }
            _ => small,
        };
        // The original sets the viewer's size while the texture sharpens.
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

    #[cfg(test)]
    pub(crate) fn seed(&mut self, ctx: &Context, view: &str, message: &airc_daemon::api::Message) {
        let key = key(view, message, &message.attachments[0]);
        self.outstanding.insert(key.clone());
        self.complete(
            key,
            Ok(Preview {
                texture: ctx.load_texture(
                    "test preview",
                    ColorImage::filled([320, 60], Color32::WHITE),
                    TextureOptions::LINEAR,
                ),
                original: vec2(320.0, 60.0),
            }),
        );
    }

    #[cfg(test)]
    pub(crate) fn evict_preview(&mut self, view: &str, message: &airc_daemon::api::Message) {
        self.remove(&key(view, message, &message.attachments[0]));
    }

    fn image(&mut self, ui: &Ui, frame: Rect, key: Key, widget: Id) {
        let label = match self.items.get(&key) {
            Some(Cached::Ready(preview)) => {
                let texture = &preview.texture;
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
                    .interact(image, widget, Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                response.widget_info(|| WidgetInfo::labeled(Role::Button, true, "View the image"));
                if response.clicked() {
                    self.viewed = Some(key.clone());
                }
                self.touch(&key);
                return;
            }
            Some(Cached::RetryAt(due)) if *due > Instant::now() => "Image preview unavailable",
            Some(Cached::Unsupported) => "Image preview unavailable",
            _ => "Loading image preview…",
        };
        self.request(ui.ctx(), key);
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

pub(crate) fn attachment_bytes(
    client: Result<&mut Client, Error>,
    channel: &str,
    message: &str,
    blob: &str,
    size: u64,
) -> Result<Vec<u8>, ErrorKind> {
    let client = client.map_err(|_| ErrorKind::Temporary)?;
    let attachment: AttachmentData = client
        .call_as(&Request::AttachmentGet {
            channel: channel.to_owned(),
            message: message.to_owned(),
            blob: blob.to_owned(),
            wait_ms: Some(1500),
        })
        .map_err(|error| match error {
            Error::Api(error) if !error.retryable => ErrorKind::Unsupported,
            _ => ErrorKind::Temporary,
        })?;
    let expected = usize::try_from(size).map_err(|_| ErrorKind::Unsupported)?;
    if attachment.attachment.blob != blob
        || attachment.attachment.size != size
        || expected > airc_proto::limits::MAX_BLOB_BYTES
        || attachment.data.len() != expected * 2
    {
        return Err(ErrorKind::Unsupported);
    }
    hex::decode(&attachment.data).map_err(|_| ErrorKind::Unsupported)
}

pub(crate) fn load(
    ctx: &Context,
    client: Result<&mut Client, Error>,
    key: &Key,
) -> Result<Preview, ErrorKind> {
    let bytes = attachment_bytes(client, &key.channel, &key.message, &key.blob, key.size)?;
    let side = u32::try_from(ctx.input(|input| input.max_texture_side))
        .unwrap_or(VIEWER)
        .clamp(1, VIEWER);
    let bounds = if key.large {
        (side, side)
    } else {
        (TEXTURE.0.min(side), TEXTURE.1.min(side))
    };
    let image = decode_full(&bytes).ok_or(ErrorKind::Unsupported)?;
    let original = vec2(image.width() as f32, image.height() as f32);
    let pixels = preview_pixels(image, bounds);
    Ok(Preview {
        texture: ctx.load_texture("verified image attachment", pixels, TextureOptions::LINEAR),
        original,
    })
}

pub(crate) fn preview_pixels(mut image: DynamicImage, bounds: (u32, u32)) -> ColorImage {
    let (width, height) = (image.width(), image.height());
    if width > bounds.0 || height > bounds.1 {
        match &image {
            DynamicImage::ImageRgb8(rgb) => {
                return downsample(rgb, bounds, |[r, g, b]| Color32::from_rgb(r, g, b));
            }
            DynamicImage::ImageRgba8(rgba) => {
                return downsample(rgba, bounds, |[r, g, b, a]| {
                    Color32::from_rgba_unmultiplied(r, g, b, a)
                });
            }
            _ => image = image.thumbnail(bounds.0, bounds.1),
        }
    }
    let size = [image.width() as usize, image.height() as usize];
    if let DynamicImage::ImageRgb8(rgb) = &image {
        return ColorImage::from_rgb(size, rgb.as_raw());
    }
    let image = image.into_rgba8();
    ColorImage::from_rgba_unmultiplied(size, image.as_raw())
}

/// Average disjoint blocks of source pixels, as in an image thumbnail.
/// Work on packed RGB(A) pixels and write directly to the texture's format.
fn downsample<const CHANNELS: usize, P: image::Pixel<Subpixel = u8>>(
    image: &image::ImageBuffer<P, Vec<u8>>,
    bounds: (u32, u32),
    color: impl Fn([u8; CHANNELS]) -> Color32,
) -> ColorImage {
    let (width, height) = (image.width() as usize, image.height() as usize);
    let scale = (f64::from(bounds.0) / width as f64).min(f64::from(bounds.1) / height as f64);
    let out_width = (width as f64 * scale).round().max(1.0) as usize;
    let out_height = (height as f64 * scale).round().max(1.0) as usize;
    let (source, remainder) = image.as_raw().as_chunks::<CHANNELS>();
    debug_assert!(remainder.is_empty() && source.len() == width * height);
    let columns: Vec<_> = (0..out_width)
        .map(|x| (x * width).div_ceil(out_width)..((x + 1) * width).div_ceil(out_width))
        .collect();
    let mut pixels = Vec::with_capacity(out_width * out_height);
    let mut top = 0;
    for y in 1..=out_height {
        let bottom = (y * height).div_ceil(out_height);
        let rows = source[top * width..bottom * width].chunks_exact(width);
        for cols in &columns {
            let mut channels = [0_u64; CHANNELS];
            for row in rows.clone() {
                for pixel in &row[cols.clone()] {
                    for (sum, &sample) in channels.iter_mut().zip(pixel) {
                        *sum += u64::from(sample);
                    }
                }
            }
            let count = ((bottom - top) * cols.len()) as u64;
            pixels.push(color(channels.map(|sum| ((sum + count / 2) / count) as u8)));
        }
        top = bottom;
    }
    ColorImage::new([out_width, out_height], pixels)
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

/// Why [`decode_full`] refuses `bytes`, for the person who chose the file.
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
    if width == 0 || height == 0 {
        return "This image must have a nonzero width and height.".into();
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
    let (width, height) = decoder.dimensions();
    if width == 0 || height == 0 || decoder.total_bytes() > MAX_DECODED {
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
    image: Option<ImageLayout>,
    patch_width: f32,
}

struct ImageLayout {
    max_height: f32,
    expanded_height: f32,
    collapsed: bool,
}

impl ImageLayout {
    fn height(&self) -> f32 {
        if self.collapsed {
            0.0
        } else {
            self.expanded_height
        }
    }
}

fn preview_width(width: f32) -> f32 {
    (width * IMAGE_SHARE).max(70.0)
}

fn placeholder_height(attachment: &AttachmentRef, width: f32) -> f32 {
    if is_image(attachment) {
        (width * IMAGE_ASPECT).max(76.0)
    } else {
        0.0
    }
}

/// Space for attachment rows before their labels and images have been laid out.
pub(crate) fn estimated_height(attachments: &[AttachmentRef], width: f32) -> f32 {
    let width = preview_width(width);
    attachments
        .iter()
        .map(|attachment| HEADER + placeholder_height(attachment, width) + GAP)
        .sum()
}

impl Layout {
    pub(crate) fn new(ui: &Ui, attachments: &[AttachmentRef], width: f32) -> Self {
        let width = preview_width(width);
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
                let image_height = placeholder_height(attachment, width);
                let patch_width =
                    if image_height > 0.0 || attachment.size > crate::patch::MAX_BYTES as u64 {
                        0.0
                    } else if width < 112.0 {
                        COMPACT_PATCH_BUTTON_WIDTH
                    } else {
                        PATCH_BUTTON_WIDTH
                    };
                let disclosure = if image_height > 0.0 {
                    DISCLOSURE_WIDTH
                } else {
                    0.0
                };
                label.wrap.max_width = (width - 14.0 - patch_width - disclosure).max(1.0);
                label.wrap.max_rows = 1;
                label.wrap.break_anywhere = true;
                height += HEADER + image_height + GAP;
                Item {
                    title: ui.painter().layout_job(label),
                    image: (image_height > 0.0).then_some(ImageLayout {
                        max_height: image_height,
                        expanded_height: image_height,
                        collapsed: false,
                    }),
                    patch_width,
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

    pub(crate) fn fit(&mut self, message: &Message, view: &View<'_>) -> f32 {
        if self.entries.is_empty() || self.revision == Some(view.cache.revision) {
            return 0.0;
        }
        self.revision = Some(view.cache.revision);
        let mut change = 0.0;
        for (index, (slot, attachment)) in self
            .entries
            .iter_mut()
            .zip(&message.attachments)
            .enumerate()
        {
            let Some(image) = &mut slot.image else {
                continue;
            };
            let before = image.height();
            image.collapsed =
                view.cache
                    .collapsed
                    .contains(&disclosure_id(view.channel, message, index));
            if !image.collapsed {
                let key = key(view.channel, message, attachment);
                image.expanded_height = match view.cache.measured.get(&key) {
                    Some(Extent::Image(pixels)) => {
                        fit_image(*pixels, vec2(self.width, image.max_height))
                            .y
                            .max(14.0)
                    }
                    Some(Extent::Unsupported) => 32.0,
                    None => image.expanded_height,
                };
            }
            change += image.height() - before;
        }
        self.height += change;
        change
    }

    pub(crate) fn show(
        &self,
        ui: &Ui,
        mut origin: Pos2,
        message: &Message,
        mut view: Option<&mut View<'_>>,
    ) -> Option<AttachmentRef> {
        let mut selected = None;
        for (index, (slot, attachment)) in self.entries.iter().zip(&message.attachments).enumerate()
        {
            let widget = ui.make_persistent_id((&message.id, index, "attachment"));
            let header = Rect::from_min_size(origin, vec2(self.width, HEADER));
            if header.intersects(ui.clip_rect()) {
                let split = header.right() - slot.patch_width;
                let title = Rect::from_min_max(header.min, pos2(split, header.bottom()));
                if slot.show_title(ui, title, attachment, widget, view.is_some())
                    && let Some(view) = view.as_deref_mut()
                {
                    view.cache
                        .toggle(disclosure_id(view.channel, message, index));
                    ui.request_repaint();
                }
                #[cfg(test)]
                if slot.image.is_some() && view.is_some() {
                    ui.ctx().data_mut(|data| {
                        data.insert_temp(disclosure_probe(&message.id, index), widget);
                    });
                }
                if slot.patch_width > 0.0 {
                    let button = Rect::from_min_max(pos2(split, header.top()), header.max);
                    let response = ui.interact(button, widget.with("patch"), Sense::click());
                    #[cfg(test)]
                    ui.ctx().data_mut(|data| {
                        data.insert_temp(
                            egui::Id::unique(("patch-attachment-probe", &message.id)),
                            response.id,
                        )
                    });
                    response
                        .widget_info(|| WidgetInfo::labeled(Role::Button, true, "Preview patch"));
                    if slot.patch_width == COMPACT_PATCH_BUTTON_WIDTH {
                        Icon::Expand.paint(ui.painter(), button.center(), 15.0, theme::ACCENT);
                    } else {
                        ui.painter().text(
                            button.center(),
                            Align2::CENTER_CENTER,
                            "Patch…",
                            FontId::proportional(12.0),
                            theme::ACCENT,
                        );
                    }
                    if response
                        .on_hover_text("Preview as a unified diff")
                        .clicked()
                    {
                        selected = Some(attachment.clone());
                    }
                }
            }
            let image_height = slot.image.as_ref().map_or(0.0, ImageLayout::height);
            if image_height > 0.0 {
                let frame =
                    Rect::from_min_size(origin + vec2(0.0, HEADER), vec2(self.width, image_height));
                if frame.intersects(ui.clip_rect()) {
                    if let Some(view) = view.as_deref_mut() {
                        view.cache.image(
                            ui,
                            frame,
                            key(view.channel, message, attachment),
                            widget.with("view"),
                        );
                    } else {
                        placeholder(ui, frame, "Image attachment");
                    }
                }
            }
            origin.y += HEADER + image_height + GAP;
        }
        selected
    }
}

impl Item {
    fn show_title(
        &self,
        ui: &Ui,
        rect: Rect,
        attachment: &AttachmentRef,
        id: Id,
        interactive: bool,
    ) -> bool {
        let image = self.image.as_ref().filter(|_| interactive);
        let title = pos2(
            rect.left() + 2.0,
            rect.center().y - self.title.size().y * 0.5,
        );
        let text_right = title.x + self.title.size().x;
        let mut color = theme::MUTED;
        let response = if let Some(image) = image {
            let right = (text_right + DISCLOSURE_WIDTH + 2.0).min(rect.right());
            let target = Rect::from_min_max(rect.min, pos2(right, rect.bottom()));
            let response = ui
                .interact(target, id, Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            let action = if image.collapsed { "Show" } else { "Hide" };
            response.widget_info(|| {
                WidgetInfo::labeled(
                    Role::Button,
                    true,
                    format!("{action} image preview for {}", self.title.text()),
                )
            });
            if response.hovered() || response.has_focus() {
                color = theme::TEXT;
                ui.painter().rect_filled(target, 5.0, theme::HOVER);
            }
            if response.has_focus() {
                ui.painter().rect_stroke(
                    target,
                    5.0,
                    Stroke::new(1.0, theme::ACCENT),
                    StrokeKind::Inside,
                );
            }
            Icon::Disclosure(!image.collapsed).paint(
                ui.painter(),
                pos2(right - 9.0, rect.center().y),
                13.0,
                color,
            );
            response
        } else {
            ui.interact(rect, id, Sense::hover())
        };
        ui.painter()
            .galley_with_override_text_color(title, self.title.clone(), color);
        response
            .on_hover_ui(|ui| {
                if let Some(name) = &attachment.name {
                    ui.label(theme::literal(name, false));
                }
                ui.monospace(&attachment.blob);
                ui.label(theme::caption(format!("{} bytes", attachment.size)));
            })
            .clicked()
    }
}

fn disclosure_id(channel: &str, message: &Message, index: usize) -> Id {
    Id::unique(("collapsed-image", channel, &message.id, index))
}

#[cfg(test)]
pub(crate) fn disclosure_probe(message: &str, index: usize) -> Id {
    Id::unique(("image-disclosure-probe", message, index))
}

fn key(channel: &str, message: &Message, attachment: &AttachmentRef) -> Key {
    Key {
        channel: channel.to_owned(),
        message: message.id.clone(),
        blob: attachment.blob.clone(),
        size: attachment.size,
        large: false,
    }
}

fn is_image(attachment: &AttachmentRef) -> bool {
    let media = attachment.media_type.split(';').next().unwrap_or("").trim();
    media
        .get(..6)
        .is_some_and(|kind| kind.eq_ignore_ascii_case("image/"))
        || (media.eq_ignore_ascii_case("application/octet-stream")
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
mod profile;

#[cfg(test)]
mod tests {
    use super::*;

    fn key_for(index: usize) -> Key {
        Key {
            channel: "ch".into(),
            message: index.to_string(),
            blob: "b".into(),
            size: 1,
            large: false,
        }
    }

    fn texture(ctx: &Context, size: [usize; 2], original: egui::Vec2) -> Preview {
        Preview {
            texture: ctx.load_texture(
                "test",
                ColorImage::filled(size, Color32::WHITE),
                TextureOptions::LINEAR,
            ),
            original,
        }
    }

    #[test]
    fn the_viewer_reuses_its_texture_and_only_loads_detail_when_needed() {
        let ctx = Context::default();
        let frame = |cache: &mut Cache, width: f32, events: Vec<egui::Event>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 800.0))),
                    events,
                    ..Default::default()
                },
                |ui| cache.viewer(ui.ctx()),
            );
            output.textures_delta.clear();
        };
        let preview = key_for(0);
        let large = Key {
            large: true,
            ..preview.clone()
        };
        let mut cache = Cache::default();
        let original = vec2(7979.0, 2298.0);
        cache.outstanding.insert(preview.clone());
        cache.complete(preview.clone(), Ok(texture(&ctx, [1280, 369], original)));

        cache.viewed = Some(preview.clone());
        frame(&mut cache, 800.0, Vec::new());
        assert!(cache.queued.is_empty());
        frame(&mut cache, 1600.0, Vec::new());
        frame(&mut cache, 1600.0, Vec::new());
        assert_eq!(cache.queued, std::slice::from_ref(&large));
        cache.queued.clear();
        cache.complete(large.clone(), Ok(texture(&ctx, [2048, 590], original)));
        frame(&mut cache, 1600.0, Vec::new());
        assert!(cache.viewing() && cache.items.contains_key(&large));
        let Some(Cached::Ready(picture)) = cache.items.get(&large) else {
            panic!("viewer texture missing");
        };
        let id = picture.texture.id();

        let escape = |pressed| egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut cache, 1600.0, vec![escape(true)]);
        frame(&mut cache, 1600.0, vec![escape(false)]);
        assert!(!cache.viewing());
        assert!(cache.items.contains_key(&preview));
        cache.viewed = Some(preview.clone());
        frame(&mut cache, 1600.0, Vec::new());
        assert!(cache.queued.is_empty());
        assert!(
            matches!(cache.items.get(&large), Some(Cached::Ready(image)) if image.texture.id() == id)
        );

        // A native-size preview that lands exactly on the texture bound is enough.
        let small = key_for(1);
        cache.outstanding.insert(small.clone());
        cache.complete(
            small.clone(),
            Ok(texture(&ctx, [1280, 720], vec2(1280.0, 720.0))),
        );
        cache.viewed = Some(small);
        frame(&mut cache, 1600.0, Vec::new());
        assert!(cache.viewing() && cache.queued.is_empty());
    }

    #[test]
    fn texture_eviction_respects_the_byte_budget_and_preserves_recent_and_viewed_images() {
        let ctx = Context::default();
        let source = texture(&ctx, [2048, 2048], vec2(4000.0, 4000.0));
        let mut cache = Cache::default();
        let entries = CACHE_BYTES / (2048 * 2048 * size_of::<Color32>());
        let ready = || {
            Cached::Ready(Preview {
                texture: source.texture.clone(),
                original: source.original,
            })
        };
        for index in 0..entries {
            cache.insert(key_for(index), ready());
        }
        cache.viewed = Some(key_for(0));
        cache.touch(&key_for(1));
        cache.insert(key_for(entries), ready());
        assert_eq!(cache.bytes, CACHE_BYTES);
        assert_eq!(cache.items.len(), entries);
        assert!(cache.items.contains_key(&key_for(0)));
        assert!(cache.items.contains_key(&key_for(1)));
        assert!(!cache.items.contains_key(&key_for(2)));
    }

    #[test]
    fn packed_pixels_match_box_thumbnails_including_alpha() {
        let source = image::RgbaImage::from_fn(7, 5, |x, y| {
            image::Rgba([(x * 27) as u8, (y * 41) as u8, 125, ((x + y) * 24) as u8])
        });
        let image = DynamicImage::ImageRgba8(source);
        let reference = image.thumbnail(3, 3).into_rgba8();
        let expected = ColorImage::from_rgba_unmultiplied([3, 2], reference.as_raw());
        assert_eq!(preview_pixels(image, (3, 3)), expected);
    }

    #[test]
    fn decoding_is_bounded_and_preserves_image_pixels() {
        let decode = |bytes: &[u8]| Some(preview_pixels(decode_full(bytes)?, TEXTURE));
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
