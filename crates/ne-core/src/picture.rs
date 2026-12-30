//! Which pictures Neu Edit shows, judged by what a file holds and not by its name.
//!
//! A few bytes can unpack to gigabytes, and the image library's own limits do not stop
//! that for every format. So the size a picture says it has is looked at first, and nothing
//! over [`MOST_PIXELS`] is ever unpacked.

use std::fmt;
use std::io::Cursor;

use image::metadata::Orientation;
use image::{ImageDecoder as _, ImageError, ImageFormat, ImageReader};

/// The largest file read as a picture.
pub const MOST_BYTES: u64 = 64 * 1024 * 1024;
/// The most pixels of a picture: about 256 MB once unpacked.
pub const MOST_PIXELS: u64 = 64_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    WebP,
    Gif,
}

impl Format {
    /// The format of a file that starts with `head`. 12 bytes are enough to tell.
    pub fn of(head: &[u8]) -> Option<Self> {
        match image::guess_format(head).ok()? {
            ImageFormat::Png => Some(Self::Png),
            ImageFormat::Jpeg => Some(Self::Jpeg),
            ImageFormat::WebP => Some(Self::WebP),
            ImageFormat::Gif => Some(Self::Gif),
            _ => None,
        }
    }

    /// As the image library calls it.
    pub fn library(self) -> ImageFormat {
        match self {
            Self::Png => ImageFormat::Png,
            Self::Jpeg => ImageFormat::Jpeg,
            Self::WebP => ImageFormat::WebP,
            Self::Gif => ImageFormat::Gif,
        }
    }
}

/// Pixels across and down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl Size {
    pub fn pixels(self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    /// An error for more than [`MOST_PIXELS`], or none at all.
    pub fn check(self) -> Result<(), Refusal> {
        let Self { width, height } = self;
        if self.pixels() == 0 {
            return Err(Refusal::Broken(format!("{width}x{height} pixels")));
        }
        if self.pixels() > MOST_PIXELS {
            return Err(Refusal::TooLarge(format!("{width}x{height} pixels")));
        }
        Ok(())
    }
}

/// Why a picture is not shown. What is held is for the log: the user is told in the words
/// of [`Refusal::told`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The file could not be read: it is not there, or not the user's to read.
    Unreadable(String),
    TooLarge(String),
    /// It was read, but is damaged or of a kind that is not shown.
    Broken(String),
    /// The document it is in has no file yet, and so no folder to find it from.
    NoFolder,
}

impl Refusal {
    pub fn told(&self) -> &'static str {
        match self {
            Self::Unreadable(_) => "画像を読み込めません",
            Self::TooLarge(_) => "画像が大きすぎます",
            Self::Broken(_) => "この画像は表示できません",
            Self::NoFolder => "保存すると表示されます",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(why) | Self::TooLarge(why) | Self::Broken(why) => {
                write!(f, "{}: {why}", self.told())
            }
            Self::NoFolder => f.write_str(self.told()),
        }
    }
}

impl std::error::Error for Refusal {}

/// What a picture says about itself, without unpacking it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Looks {
    pub format: Format,
    /// As it is shown: a camera held upright stores its picture lying down.
    pub size: Size,
    /// What is to be done to the stored picture to show it so.
    pub turn: Orientation,
}

/// Looks at the picture in `bytes`. `None` if they are not one.
pub fn look(bytes: &[u8]) -> Result<Option<Looks>, Refusal> {
    let Some(format) = Format::of(bytes) else {
        return Ok(None);
    };
    let mut decoder = ImageReader::with_format(Cursor::new(bytes), format.library())
        .into_decoder()
        .map_err(refusal)?;
    let (width, height) = decoder.dimensions();
    let stored = Size { width, height };
    stored.check()?;
    // Damage in what only tells about the picture is no reason not to show it.
    let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let size = if lies_down(turn) {
        Size {
            width: height,
            height: width,
        }
    } else {
        stored
    };
    Ok(Some(Looks { format, size, turn }))
}

/// The library refuses the most absurd sizes itself, before they can be asked for.
fn refusal(error: ImageError) -> Refusal {
    match error {
        ImageError::Limits(_) => Refusal::TooLarge(error.to_string()),
        _ => Refusal::Broken(error.to_string()),
    }
}

fn lies_down(turn: Orientation) -> bool {
    use Orientation::{Rotate90, Rotate90FlipH, Rotate270, Rotate270FlipH};
    matches!(turn, Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH)
}

#[cfg(test)]
mod tests {
    use image::codecs::jpeg::JpegEncoder;
    use image::codecs::png::PngEncoder;
    use image::{ExtendedColorType, ImageEncoder, RgbImage};

    use super::*;

    const SIZE: Size = Size {
        width: 6,
        height: 4,
    };

    fn encoded(format: ImageFormat) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        RgbImage::new(SIZE.width, SIZE.height)
            .write_to(&mut bytes, format)
            .unwrap();
        bytes.into_inner()
    }

    /// An EXIF block that says nothing but how the camera was held.
    fn held(orientation: u8) -> Vec<u8> {
        let mut exif = b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0".to_vec();
        exif.extend([orientation, 0, 0, 0, 0, 0, 0]);
        exif
    }

    fn encode_held(mut encoder: impl ImageEncoder, orientation: u8) {
        encoder.set_exif_metadata(held(orientation)).unwrap();
        let picture = RgbImage::new(SIZE.width, SIZE.height);
        encoder
            .write_image(&picture, SIZE.width, SIZE.height, ExtendedColorType::Rgb8)
            .unwrap();
    }

    /// The start of a PNG that says it has this size.
    fn png_of(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = encoded(ImageFormat::Png);
        bytes[16..20].copy_from_slice(&width.to_be_bytes());
        bytes[20..24].copy_from_slice(&height.to_be_bytes());
        let sum = crc(&bytes[12..29]);
        bytes[29..33].copy_from_slice(&sum.to_be_bytes());
        bytes
    }

    fn crc(bytes: &[u8]) -> u32 {
        !bytes.iter().fold(!0, |sum, byte| {
            (0..8).fold(sum ^ u32::from(*byte), |sum, _| {
                (sum >> 1) ^ (0xEDB8_8320 & (sum & 1).wrapping_neg())
            })
        })
    }

    #[test]
    fn every_format_is_known_by_what_it_holds() {
        for (library, format) in [
            (ImageFormat::Png, Format::Png),
            (ImageFormat::Jpeg, Format::Jpeg),
            (ImageFormat::WebP, Format::WebP),
            (ImageFormat::Gif, Format::Gif),
        ] {
            let bytes = encoded(library);
            assert_eq!(Format::of(&bytes[..12]), Some(format));
            let looks = look(&bytes).unwrap().unwrap();
            assert_eq!((looks.format, looks.size), (format, SIZE));
            assert_eq!(looks.turn, Orientation::NoTransforms);
        }
    }

    #[test]
    fn what_is_no_picture_is_not_refused() {
        for bytes in [&b""[..], b"<svg/>", b"# PNG", "画像".as_bytes(), b"BM"] {
            assert_eq!(look(bytes), Ok(None));
        }
    }

    #[test]
    fn a_picture_with_too_many_pixels_is_refused_before_it_is_unpacked() {
        let size = look(&png_of(8000, 8000)).unwrap().unwrap().size;
        assert_eq!(size.pixels(), MOST_PIXELS);
        for (width, height) in [(8001, 8000), (u32::MAX >> 1, u32::MAX >> 1)] {
            let refused = look(&png_of(width, height)).unwrap_err();
            assert_eq!(refused.told(), "画像が大きすぎます", "{refused}");
        }
    }

    #[test]
    fn a_damaged_picture_is_refused_as_one() {
        for format in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP] {
            let refused = look(&encoded(format)[..14]).unwrap_err();
            assert_eq!(refused.told(), "この画像は表示できません", "{refused}");
        }
    }

    #[test]
    fn a_picture_taken_upright_is_as_high_as_it_is_shown() {
        for orientation in 1..=8 {
            let (mut jpeg, mut png) = (Vec::new(), Vec::new());
            encode_held(JpegEncoder::new(&mut jpeg), orientation);
            encode_held(PngEncoder::new(&mut png), orientation);
            for bytes in [jpeg, png] {
                let looks = look(&bytes).unwrap().unwrap();
                let upright = orientation > 4;
                assert_eq!(looks.size.height > looks.size.width, upright);
                assert_eq!(looks.turn.to_exif(), orientation);
            }
        }
    }
}
