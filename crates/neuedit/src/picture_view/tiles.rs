//! A picture unpacked for drawing: at its own size, and at a half, a quarter and so on.
//!
//! The graphics card takes one of the smaller ones to show a large picture small: left to
//! shrink the large one itself, it drops thin lines. Each is cut into tiles, as a card has a
//! largest size, and as only those on the screen are to take its memory.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::RenderImage;
use image::{DynamicImage, Frame, ImageDecoder as _, ImageReader, Rgba, RgbaImage, imageops};
use ne_core::picture::{Looks, Refusal, Size};

use crate::picture::raster::{self, Moving};

/// The side of a tile. Every graphics card takes one of this size and its border.
const TILE: u32 = 2048;
/// Halving ends here.
const SMALLEST: u32 = 256;

/// Where a tile is in its level. Its pixels have a border of one from the tiles beside it,
/// so that they blend without a seam.
pub struct Part {
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
    /// Where its pixels begin: 1 less, but at the picture's edge.
    pub outer: (u32, u32),
    pub outer_size: (u32, u32),
}

pub struct Tile {
    pub part: Part,
    /// All frames of a moving picture.
    pub pixels: Arc<RenderImage>,
}

pub struct Level {
    pub width: u32,
    pub height: u32,
    pub tiles: Vec<Tile>,
}

pub struct Unpacked {
    /// The largest, of the picture's own size, first.
    pub levels: Vec<Level>,
    pub size: Size,
    pub see_through: bool,
    /// The memory it takes.
    pub bytes: u64,
    /// How long each frame stays; one for a picture that stands still.
    pub delays: Vec<Duration>,
    /// It moves, but is too large to play: this is its first frame.
    pub cut: bool,
}

/// Unpacks the picture in `file`, which [`ne_core::picture::look`] looked at.
pub fn unpack(file: &[u8], looks: Looks) -> Result<Unpacked, Refusal> {
    let Pictures { frames, cut } = decode(file, looks)?;
    let mut see_through = false;
    let mut delays = Vec::with_capacity(frames.len());
    let mut levels: Vec<Cut> = Vec::new();
    // One by one: each frame goes as its parts come.
    for (mut picture, delay) in frames {
        see_through |= picture.pixels().any(|pixel| pixel.0[3] < u8::MAX);
        delays.push(delay);
        add_frame(&mut levels, 0, &picture);
        let mut smaller = 1;
        while picture.width().max(picture.height()) > SMALLEST {
            picture = half(&picture);
            add_frame(&mut levels, smaller, &picture);
            smaller += 1;
        }
    }
    let parts = levels.iter().flat_map(|level| &level.parts);
    let pixels = parts.flat_map(|(_, frames)| frames).map(|frame| {
        let (width, height) = frame.buffer().dimensions();
        u64::from(width) * u64::from(height)
    });
    Ok(Unpacked {
        bytes: pixels.sum::<u64>() * 4,
        levels: levels.into_iter().map(Cut::finish).collect(),
        size: looks.size,
        see_through,
        delays,
        cut,
    })
}

/// Pictures in GPUI's order of colors, each with the time until the next.
struct Pictures {
    frames: Vec<(RgbaImage, Duration)>,
    /// Only the first of more.
    cut: bool,
}

fn decode(file: &[u8], looks: Looks) -> Result<Pictures, Refusal> {
    let moving = raster::frames_of(file, looks);
    // One whose frames are too large to play can still be looked at.
    let too_large = matches!(&moving, Err(error) if error.is::<Refusal>());
    if let Ok(Some(Moving { frames, cut })) = moving {
        let frames = frames.into_iter().map(|frame| {
            let delay = delay(Duration::from(frame.delay()));
            (frame.into_buffer(), delay)
        });
        return Ok(Pictures {
            frames: frames.collect(),
            cut,
        });
    }
    let mut picture = decode_still(file, looks)?;
    for pixel in picture.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Pictures {
        frames: vec![(picture, Duration::MAX)],
        cut: too_large,
    })
}

/// How long a frame stays. Browsers take a time next to nothing for one left out.
fn delay(told: Duration) -> Duration {
    if told <= Duration::from_millis(10) {
        Duration::from_millis(100)
    } else {
        told
    }
}

/// The first frame of a moving one.
fn decode_still(file: &[u8], looks: Looks) -> Result<RgbaImage, Refusal> {
    let broken = |error: image::ImageError| Refusal::Broken(error.to_string());
    let mut reader = ImageReader::with_format(std::io::Cursor::new(file), looks.format.library());
    // How large it is was checked. The library's own limit is on what it takes besides.
    reader.no_limits();
    let decoder = reader.into_decoder().map_err(broken)?;
    let (width, height) = decoder.dimensions();
    Size { width, height }.check()?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(broken)?;
    picture.apply_orientation(looks.turn);
    Ok(picture.into_rgba8())
}

/// A level while frames are added to it.
struct Cut {
    width: u32,
    height: u32,
    parts: Vec<(Part, Vec<Frame>)>,
}

impl Cut {
    fn new(width: u32, height: u32) -> Self {
        let starts = |length: u32| (0..length).step_by(TILE as usize);
        let corners = starts(height).flat_map(|top| starts(width).map(move |left| (left, top)));
        let parts = corners.map(|(left, top)| (Part::new((width, height), left, top), Vec::new()));
        Self {
            width,
            height,
            parts: parts.collect(),
        }
    }

    fn finish(self) -> Level {
        let tiles = self.parts.into_iter().map(|(part, frames)| Tile {
            part,
            pixels: Arc::new(RenderImage::new(frames)),
        });
        Level {
            width: self.width,
            height: self.height,
            tiles: tiles.collect(),
        }
    }
}

/// Cuts a frame, as large as all others at this level, into the level's parts.
fn add_frame(levels: &mut Vec<Cut>, level: usize, picture: &RgbaImage) {
    if levels.len() == level {
        levels.push(Cut::new(picture.width(), picture.height()));
    }
    for (part, frames) in &mut levels[level].parts {
        let (left, top) = part.outer;
        let (width, height) = part.outer_size;
        let pixels = imageops::crop_imm(picture, left, top, width, height);
        frames.push(Frame::new(pixels.to_image()));
    }
}

impl Part {
    fn new((all_width, all_height): (u32, u32), left: u32, top: u32) -> Self {
        let right = (left + TILE).min(all_width);
        let bottom = (top + TILE).min(all_height);
        let outer = (left.saturating_sub(1), top.saturating_sub(1));
        Self {
            left,
            top,
            width: right - left,
            height: bottom - top,
            outer,
            outer_size: (
                (right + 1).min(all_width) - outer.0,
                (bottom + 1).min(all_height) - outer.1,
            ),
        }
    }
}

/// Half as large: each pixel the mean of four, in which clear ones count for nothing.
fn half(picture: &RgbaImage) -> RgbaImage {
    let (width, height) = picture.dimensions();
    let at = |x: u32, y: u32| picture.get_pixel(x.min(width - 1), y.min(height - 1)).0;
    RgbaImage::from_fn((width / 2).max(1), (height / 2).max(1), |x, y| {
        let (x, y) = (x * 2, y * 2);
        mean([at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)])
    })
}

fn mean(four: [[u8; 4]; 4]) -> Rgba<u8> {
    let alpha: u32 = four.iter().map(|pixel| u32::from(pixel[3])).sum();
    if alpha == 0 {
        return Rgba([0; 4]);
    }
    let color = |i: usize| {
        let sum: u32 = four.iter().map(|p| u32::from(p[i]) * u32::from(p[3])).sum();
        ((sum + alpha / 2) / alpha) as u8
    };
    Rgba([color(0), color(1), color(2), ((alpha + 2) / 4) as u8])
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use image::ImageFormat;
    use ne_core::picture::look;

    use super::*;

    fn png(picture: &RgbaImage) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        picture.write_to(&mut bytes, ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    fn unpacked(picture: &RgbaImage) -> Unpacked {
        let file = png(picture);
        unpack(&file, look(&file).unwrap().unwrap()).unwrap()
    }

    #[test]
    fn a_large_picture_is_cut_into_tiles_that_cover_it_once() {
        let shown = unpacked(&RgbaImage::from_pixel(5000, 2049, Rgba([9, 8, 7, 255])));
        assert!(!shown.see_through);
        for level in &shown.levels {
            let covered: u32 = level
                .tiles
                .iter()
                .map(|t| t.part.width * t.part.height)
                .sum();
            assert_eq!(covered, level.width * level.height);
            for Tile { part: tile, .. } in &level.tiles {
                assert!(tile.outer_size.0 <= TILE + 2 && tile.outer_size.1 <= TILE + 2);
                assert!(tile.outer.0 + tile.outer_size.0 <= level.width);
                assert!(tile.outer.1 + tile.outer_size.1 <= level.height);
            }
        }
        assert_eq!(shown.levels[0].tiles.len(), 6);
        let smallest = shown.levels.last().unwrap();
        assert!(smallest.width <= SMALLEST && smallest.height <= SMALLEST);
    }

    #[test]
    fn a_moving_picture_has_all_its_frames_in_every_level() {
        let mut file = Vec::new();
        let mut encoder = image::codecs::gif::GifEncoder::new_with_speed(&mut file, 30);
        for (red, wait) in [(255, 0), (0, 70)] {
            let picture = RgbaImage::from_pixel(400, 300, Rgba([red, 0, 0, 255]));
            let wait = image::Delay::from_numer_denom_ms(wait, 1);
            encoder
                .encode_frame(Frame::from_parts(picture, 0, 0, wait))
                .unwrap();
        }
        drop(encoder);
        let shown = unpack(&file, look(&file).unwrap().unwrap()).unwrap();
        let wait = Duration::from_millis;
        assert_eq!(
            (shown.delays, shown.cut),
            (vec![wait(100), wait(70)], false)
        );
        assert_eq!(shown.levels.len(), 2);
        for level in &shown.levels {
            let pixels = &level.tiles[0].pixels;
            assert_eq!(pixels.frame_count(), 2);
            assert_eq!(pixels.as_bytes(0).unwrap()[..4], [0, 0, 255, 255]);
            assert_eq!(pixels.as_bytes(1).unwrap()[..4], [0, 0, 0, 255]);
        }
        assert_eq!(shown.bytes, 2 * 4 * (400 * 300 + 200 * 150));
    }

    #[test]
    fn colors_are_in_gpuis_order() {
        let shown = unpacked(&RgbaImage::from_pixel(2, 2, Rgba([1, 2, 3, 200])));
        assert!(shown.see_through);
        let pixels = shown.levels[0].tiles[0].pixels.as_bytes(0).unwrap();
        assert_eq!(pixels[..4], [3, 2, 1, 200]);
    }

    #[test]
    fn a_smaller_one_is_the_mean_and_clear_pixels_do_not_darken_it() {
        let picture = RgbaImage::from_fn(2, 2, |x, _| match x {
            0 => Rgba([200, 100, 50, 255]),
            _ => Rgba([0; 4]),
        });
        assert_eq!(half(&picture).get_pixel(0, 0).0, [200, 100, 50, 128]);
        let odd = RgbaImage::from_pixel(1, 3, Rgba([5, 5, 5, 255]));
        assert_eq!(half(&odd).dimensions(), (1, 1));
    }

    #[test]
    fn a_picture_that_breaks_off_is_refused() {
        let file = png(&RgbaImage::from_fn(300, 300, |x, y| {
            Rgba([(x * y) as u8, x as u8, y as u8, 255])
        }));
        let looks = look(&file).unwrap().unwrap();
        let refused = unpack(&file[..file.len() / 2], looks).err().unwrap();
        assert_eq!(refused.told(), "この画像は表示できません");
    }
}
