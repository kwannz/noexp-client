//! Bounds desktop screenshots before they leave the driver: the long edge of the delivered PNG
//! is at most `MAX_SCREENSHOT_LONG_EDGE` pixels (M7 desktop-control rules).

use std::io::Cursor;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use png::{BitDepth, Decoder, Encoder, Transformations};

use kernel::{AppError, AppResult, ErrorClass};

use super::protocol;

/// Longest edge, in pixels, of any screenshot handed to the model or the UI.
const MAX_SCREENSHOT_LONG_EDGE: u32 = 1568;

/// A decoded-and-bounded PNG screenshot.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct BoundedScreenshot {
    pub(super) base64_png: String,
    pub(super) width: u32,
    pub(super) height: u32,
    /// `width / original width`; 1.0 when the capture already fit.
    pub(super) ratio: f64,
}

fn malformed(detail: impl std::fmt::Display) -> AppError {
    protocol::malformed(format_args!("screenshot {detail}"))
}

/// Decodes the driver's base64 PNG, rejects anything that is not a PNG, and downsamples it
/// (area average) so that its long edge is at most `MAX_SCREENSHOT_LONG_EDGE`.
pub(super) fn bound_screenshot(base64_png: &str) -> AppResult<BoundedScreenshot> {
    let bytes = STANDARD
        .decode(base64_png.trim())
        .map_err(|err| malformed(format!("payload is not base64 ({err})")))?;
    let mut decoder = Decoder::new(Cursor::new(bytes.as_slice()));
    decoder.set_transformations(Transformations::normalize_to_color8());
    let mut reader = decoder
        .read_info()
        .map_err(|err| malformed(format!("payload is not a PNG image ({err})")))?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| malformed("image is too large to decode"))?;
    let mut pixels = vec![0u8; size];
    let frame = reader
        .next_frame(&mut pixels)
        .map_err(|err| malformed(format!("PNG pixel data is corrupt ({err})")))?;
    let (width, height) = (frame.width, frame.height);
    if width == 0 || height == 0 {
        return Err(malformed("image has no pixels"));
    }
    let long_edge = width.max(height);
    if long_edge <= MAX_SCREENSHOT_LONG_EDGE {
        return Ok(BoundedScreenshot {
            base64_png: base64_png.trim().to_string(),
            width,
            height,
            ratio: 1.0,
        });
    }
    let channels = frame.color_type.samples();
    pixels.truncate(frame.line_size * height as usize);
    let ratio = f64::from(MAX_SCREENSHOT_LONG_EDGE) / f64::from(long_edge);
    let new_w = ((f64::from(width) * ratio).round() as u32).clamp(1, MAX_SCREENSHOT_LONG_EDGE);
    let new_h = ((f64::from(height) * ratio).round() as u32).clamp(1, MAX_SCREENSHOT_LONG_EDGE);
    let resized = area_resample(
        &pixels,
        frame.line_size,
        width,
        height,
        channels,
        new_w,
        new_h,
    );

    let mut out = Vec::new();
    {
        let mut encoder = Encoder::new(&mut out, new_w, new_h);
        encoder.set_color(frame.color_type);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|err| internal_encode_error(&err))?;
        writer
            .write_image_data(&resized)
            .map_err(|err| internal_encode_error(&err))?;
        writer.finish().map_err(|err| internal_encode_error(&err))?;
    }
    Ok(BoundedScreenshot {
        base64_png: STANDARD.encode(out),
        width: new_w,
        height: new_h,
        ratio: f64::from(new_w) / f64::from(width),
    })
}

fn internal_encode_error(err: &png::EncodingError) -> AppError {
    AppError::coded(
        "CMP-069",
        ErrorClass::Bug,
        format!("Failed to re-encode the bounded screenshot: {err}"),
    )
}

/// Box-filter downsampling: every destination pixel averages the source pixels it covers.
fn area_resample(
    src: &[u8],
    line_size: usize,
    width: u32,
    height: u32,
    channels: usize,
    new_w: u32,
    new_h: u32,
) -> Vec<u8> {
    debug_assert!(matches!(channels, 1..=4));
    let mut out = vec![0u8; new_w as usize * new_h as usize * channels];
    for dy in 0..new_h {
        let y0 = (u64::from(dy) * u64::from(height) / u64::from(new_h)) as usize;
        let y1 = ((u64::from(dy + 1) * u64::from(height)).div_ceil(u64::from(new_h)) as usize)
            .max(y0 + 1);
        for dx in 0..new_w {
            let x0 = (u64::from(dx) * u64::from(width) / u64::from(new_w)) as usize;
            let x1 = ((u64::from(dx + 1) * u64::from(width)).div_ceil(u64::from(new_w)) as usize)
                .max(x0 + 1);
            let mut sums = [0u64; 4];
            for y in y0..y1 {
                let row = &src[y * line_size..(y + 1) * line_size];
                for px in row[x0 * channels..x1 * channels].chunks(channels) {
                    for (sum, value) in sums.iter_mut().zip(px) {
                        *sum += u64::from(*value);
                    }
                }
            }
            let count = ((y1 - y0) * (x1 - x0)) as u64;
            let base = (dy as usize * new_w as usize + dx as usize) * channels;
            for c in 0..channels {
                out[base + c] = ((sums[c] + count / 2) / count) as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use png::ColorType;

    fn encode_png(width: u32, height: u32, color: ColorType, pixel: &[u8]) -> String {
        let mut out = Vec::new();
        {
            let mut encoder = Encoder::new(&mut out, width, height);
            encoder.set_color(color);
            encoder.set_depth(BitDepth::Eight);
            let mut writer = encoder.write_header().expect("header");
            let data: Vec<u8> = pixel
                .iter()
                .copied()
                .cycle()
                .take(pixel.len() * (width * height) as usize)
                .collect();
            writer.write_image_data(&data).expect("data");
            writer.finish().expect("finish");
        }
        STANDARD.encode(out)
    }

    fn decode_dims(b64: &str) -> (u32, u32, Vec<u8>) {
        let bytes = STANDARD.decode(b64).expect("b64");
        let mut reader = Decoder::new(Cursor::new(bytes.as_slice()))
            .read_info()
            .expect("info");
        let mut buf = vec![0; reader.output_buffer_size().expect("size")];
        let info = reader.next_frame(&mut buf).expect("frame");
        (info.width, info.height, buf)
    }

    #[test]
    fn retina_capture_is_downscaled_to_the_long_edge_limit_and_keeps_colour() {
        let input = encode_png(3136, 1960, ColorType::Rgba, &[10, 200, 30, 255]);
        let bounded = bound_screenshot(&input).expect("bounded");
        assert_eq!((bounded.width, bounded.height), (1568, 980));
        let (w, h, pixels) = decode_dims(&bounded.base64_png);
        assert_eq!((w, h), (1568, 980));
        assert_eq!(&pixels[..4], &[10, 200, 30, 255]);
        assert!((bounded.ratio - 0.5).abs() < 1e-9);

        let tall =
            bound_screenshot(&encode_png(1000, 4000, ColorType::Rgb, &[1, 2, 3])).expect("tall");
        assert_eq!((tall.width, tall.height), (392, 1568));
    }

    #[test]
    fn small_capture_passes_through_unchanged() {
        let input = encode_png(320, 480, ColorType::Rgb, &[5, 6, 7]);
        let bounded = bound_screenshot(&input).expect("bounded");
        assert_eq!(bounded.base64_png, input);
        assert_eq!(
            (bounded.width, bounded.height, bounded.ratio),
            (320, 480, 1.0)
        );
    }

    #[test]
    fn non_png_payloads_fail_explicitly() {
        assert_eq!(
            bound_screenshot("not base64 !!").expect_err("b64").code(),
            "CMP-068"
        );
        assert_eq!(
            bound_screenshot(&STANDARD.encode(b"GIF89a...."))
                .expect_err("gif")
                .code(),
            "CMP-068"
        );
    }
}
