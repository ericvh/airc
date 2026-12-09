//! Decoding untrusted images within bounds, scaling them to texture
//! pixels, and encoding pictures within a byte limit.

use std::io::Cursor;

use egui::{Color32, ColorImage};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, imageops::FilterType};

/// The format of `bytes` when it is one this build reads.
pub(crate) fn readable_format(bytes: &[u8]) -> Option<ImageFormat> {
    image::guess_format(bytes)
        .ok()
        .filter(ImageFormat::reading_enabled)
}

/// Decodes a PNG bundled with the application into texture pixels.
pub(crate) fn bundled_png(bytes: &[u8]) -> Option<ColorImage> {
    let image = image::load_from_memory_with_format(bytes, ImageFormat::Png)
        .ok()?
        .into_rgba8();
    Some(ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    ))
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

/// The centred square of `image`, scaled down to at most `most` pixels a
/// side.
pub(crate) fn square(image: DynamicImage, most: u32) -> DynamicImage {
    let side = image.width().min(image.height());
    let cropped = image.crop_imm(
        (image.width() - side) / 2,
        (image.height() - side) / 2,
        side,
        side,
    );
    if side > most {
        cropped.resize_exact(most, most, FilterType::Lanczos3)
    } else {
        cropped
    }
}

/// Encodes `image` in at most `limit` bytes: PNG when it fits, else JPEG
/// at the best quality that fits.
pub(crate) fn encode(image: &DynamicImage, limit: usize) -> Result<Vec<u8>, String> {
    let mut png = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .map_err(|error| format!("Could not encode the picture: {error}"))?;
    if png.len() <= limit {
        return Ok(png);
    }
    let rgb = DynamicImage::ImageRgb8(image.to_rgb8());
    for quality in [88, 80, 70, 60, 50, 40] {
        let mut jpeg = Vec::new();
        let mut cursor = Cursor::new(&mut jpeg);
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut cursor, quality);
        rgb.write_with_encoder(encoder)
            .map_err(|error| format!("Could not encode the picture: {error}"))?;
        if jpeg.len() <= limit {
            return Ok(jpeg);
        }
    }
    Err("This picture cannot be made small enough. Choose a simpler image.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let decode = |bytes: &[u8]| Some(preview_pixels(decode_full(bytes)?, (1280, 960)));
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
