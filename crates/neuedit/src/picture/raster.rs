//! Pictures made of pixels: PNG, JPEG, WebP, GIF and the like.

use std::io::Cursor;
use std::sync::Arc;

use anyhow::{Context as _, anyhow, ensure};
use gpui_kit::{Image, ImageFormat, RenderImage, SvgRenderer};
use image::codecs::gif::GifDecoder;
use image::codecs::webp::WebPDecoder;
use image::{AnimationDecoder, Frame, ImageDecoder as _, ImageReader, Limits};

use ne_core::picture::{Looks, Refusal, Size};

/// The most that the frames of a moving picture take. One with more stands still.
const MOST_FRAMES_BYTES: u64 = 256 * 1024 * 1024;
/// The most that one frame of it takes, as in GPUI.
const MOST_FRAME_BYTES: u64 = 128 * 1024 * 1024;

/// What a picture says about itself at its start.
#[derive(Clone, Copy, Debug)]
pub struct Raster {
    format: image::ImageFormat,
    width: u32,
    height: u32,
}

impl Raster {
    pub fn pixels(self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    /// What it takes once decoded.
    fn bytes(self) -> u64 {
        self.pixels() * 4
    }
}

/// Looks at the start of `bytes`. `None` if they are not such a picture (an SVG has no
/// mark of its own), an error if it is too large.
pub fn look(bytes: &[u8]) -> anyhow::Result<Option<Raster>> {
    let Ok(format) = image::guess_format(bytes) else {
        return Ok(None);
    };
    let (width, height) = ImageReader::with_format(Cursor::new(bytes), format)
        .into_dimensions()
        .context("reading its size")?;
    Size { width, height }.check()?;
    Ok(Some(Raster {
        format,
        width,
        height,
    }))
}

/// The frames of a moving picture, in GPUI's order of colors.
pub struct Moving {
    pub frames: Vec<Frame>,
    /// It has more, which would take too much: it stands still.
    pub cut: bool,
}

/// The frames of the picture in `bytes`, if it is of a kind that can move.
pub fn frames_of(bytes: &[u8], looks: Looks) -> anyhow::Result<Option<Moving>> {
    let raster = Raster {
        format: looks.format.library(),
        width: looks.size.width,
        height: looks.size.height,
    };
    moving(bytes, raster)
}

pub fn decode(
    bytes: Vec<u8>,
    raster: Raster,
    renderer: SvgRenderer,
) -> anyhow::Result<Arc<RenderImage>> {
    if let Some(moving) = moving(&bytes, raster)? {
        return Ok(Arc::new(RenderImage::new(moving.frames)));
    }
    let mime = raster.format.to_mime_type();
    let format = ImageFormat::from_mime_type(mime)
        .filter(|format| *format != ImageFormat::Svg)
        .ok_or_else(|| anyhow!("{mime} is not shown"))?;
    Image::from_bytes(format, bytes).to_image_data(renderer)
}

/// The frames of a GIF or a moving WebP; `None` for other pictures.
fn moving(bytes: &[u8], raster: Raster) -> anyhow::Result<Option<Moving>> {
    let frames = match raster.format {
        image::ImageFormat::Gif => {
            let mut decoder = GifDecoder::new(Cursor::new(bytes))?;
            // It holds a frame, which can be larger than the picture, and two canvases.
            let mut limits = Limits::no_limits();
            limits.max_alloc = Some(raster.bytes() * 2 + MOST_FRAME_BYTES);
            decoder.set_limits(limits)?;
            frames(decoder, raster)
        }
        image::ImageFormat::WebP => {
            let mut decoder = WebPDecoder::new(Cursor::new(bytes))?;
            if !decoder.has_animation() {
                return Ok(None);
            }
            // The default is what the file says, which browsers do not follow either.
            decoder.set_background_color(image::Rgba([0; 4]))?;
            frames(decoder, raster)
        }
        _ => return Ok(None),
    };
    frames.map(Some)
}

/// All frames, in GPUI's order of colors, or only the first if they take too much.
fn frames<'a>(decoder: impl AnimationDecoder<'a>, raster: Raster) -> anyhow::Result<Moving> {
    ensure!(
        raster.bytes() <= MOST_FRAME_BYTES,
        Refusal::TooLarge("its frames are too large".into())
    );
    let most = MOST_FRAMES_BYTES / raster.bytes().max(1);
    let mut frames = Vec::new();
    let mut cut = false;
    for frame in decoder.into_frames() {
        // What follows a broken frame is drawn over it, so it ends there.
        let Ok(mut frame) = frame else { break };
        if frames.len() as u64 == most {
            frames.truncate(1);
            cut = true;
            break;
        }
        for pixel in frame.buffer_mut().as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        frames.push(frame);
    }
    if frames.is_empty() {
        return Err(anyhow!("it has no frame that can be read"));
    }
    Ok(Moving { frames, cut })
}

#[cfg(test)]
pub mod tests {
    use image::codecs::gif::GifEncoder;
    use image::{Rgba, RgbaImage};

    use super::*;

    fn gif(width: u32, height: u32, count: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = GifEncoder::new_with_speed(&mut bytes, 30);
        for _ in 0..count {
            let picture = RgbaImage::from_pixel(width, height, Rgba([255, 0, 0, 255]));
            encoder.encode_frame(Frame::new(picture)).unwrap();
        }
        drop(encoder);
        bytes
    }

    /// The start of a PNG that says it has this size.
    pub fn png_of(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        bytes.extend(width.to_be_bytes());
        bytes.extend(height.to_be_bytes());
        bytes.extend([8, 6, 0, 0, 0]);
        let mut crc = flate2::Crc::new();
        crc.update(&bytes[12..]);
        bytes.extend(crc.sum().to_be_bytes());
        bytes.extend(b"\0\0\0\0IDAT");
        bytes
    }

    #[test]
    fn the_size_is_looked_at_before_decoding() {
        assert_eq!(
            look(&png_of(8000, 8000)).unwrap().unwrap().pixels(),
            64_000_000
        );
        let error = look(&png_of(8001, 8000)).unwrap_err();
        assert!(error.to_string().contains("大きすぎます"), "{error}");
        assert!(look(b"<svg/>").unwrap().is_none());
    }

    #[test]
    fn a_gif_moves_and_its_colors_are_in_gpuis_order() {
        let bytes = gif(4, 4, 3);
        let raster = look(&bytes).unwrap().unwrap();
        let Moving { frames, cut } = moving(&bytes, raster).unwrap().unwrap();
        assert_eq!((frames.len(), cut), (3, false));
        assert_eq!(frames[0].buffer().get_pixel(0, 0).0, [0, 0, 255, 255]);
    }

    #[test]
    fn a_gif_with_too_many_frames_stands_still() {
        let bytes = gif(4, 4, 3);
        // As if each frame took more than a third of what is allowed.
        let raster = Raster {
            width: 6000,
            height: 5000,
            ..look(&bytes).unwrap().unwrap()
        };
        let Moving { frames, cut } = moving(&bytes, raster).unwrap().unwrap();
        assert_eq!((frames.len(), cut), (1, true));
    }

    #[test]
    fn a_gif_with_frames_over_gpuis_limit_is_refused() {
        let bytes = gif(4, 4, 1);
        let of = |width| Raster {
            width,
            height: 4096,
            ..look(&bytes).unwrap().unwrap()
        };
        assert!(moving(&bytes, of(8192)).is_ok());
        assert!(moving(&bytes, of(8193)).is_err());
    }
}
