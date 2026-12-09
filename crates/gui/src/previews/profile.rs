use super::*;
use image::DynamicImage;
use std::hint::black_box;
use std::io::Cursor;

const RUNS: usize = 30;

fn screenshot(width: u32, height: u32, format: image::ImageFormat) -> Vec<u8> {
    // Repeated blocks and fine edges give PNG and JPEG work at both scales.
    let pixels = image::RgbImage::from_fn(width, height, |x, y| {
        let panel = ((x / 240 + y / 160) % 12) as u8;
        let line = if y % 24 < 3 && x % 240 < 200 { 78 } else { 0 };
        image::Rgb([22 + panel * 8 + line, 28 + panel * 8 + line, 90 + line])
    });
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(pixels)
        .write_to(&mut bytes, format)
        .unwrap();
    bytes.into_inner()
}

fn report(label: &str, samples: &mut [Duration]) {
    samples.sort_unstable();
    let ms = |index: usize| samples[index].as_secs_f64() * 1000.0;
    print!(
        " {label} p50={:.2} ms p95={:.2} ms",
        ms(samples.len() / 2),
        ms((samples.len() * 95).div_ceil(100) - 1)
    );
}

#[test]
#[ignore = "release profile of image decoding and texture preparation"]
fn profile_image_previews() {
    for (width, height, format, bounds) in [
        (1024, 576, image::ImageFormat::Png, TEXTURE),
        (3840, 2160, image::ImageFormat::Png, TEXTURE),
        (3840, 2160, image::ImageFormat::Jpeg, TEXTURE),
        (3840, 2160, image::ImageFormat::Png, (VIEWER, VIEWER)),
        (7979, 2298, image::ImageFormat::Png, (VIEWER, VIEWER)),
    ] {
        let bytes = screenshot(width, height, format);
        let mut decode = Vec::with_capacity(RUNS);
        let mut prepare = Vec::with_capacity(RUNS);
        let mut total = Vec::with_capacity(RUNS);
        for run in 0..=RUNS {
            let start = Instant::now();
            let image = decode_full(black_box(&bytes)).unwrap();
            let decoded = Instant::now();
            let pixels = black_box(preview_pixels(image, bounds));
            let end = Instant::now();
            if run > 0 {
                decode.push(decoded - start);
                prepare.push(end - decoded);
                total.push(end - start);
            }
            drop(pixels);
        }
        print!(
            "{format:?} {width}x{height} -> {bounds:?} ({} B):",
            bytes.len()
        );
        report("decode", &mut decode);
        report("prepare", &mut prepare);
        report("total", &mut total);
        println!();
    }
}
