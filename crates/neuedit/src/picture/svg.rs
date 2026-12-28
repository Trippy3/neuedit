//! SVGs: nothing outside the file is read for one, and one that asks for too much is not
//! drawn.
//!
//! An SVG that names no other file reaches GPUI as it is, so it looks as it always did.

use std::borrow::Cow;
use std::io::Read as _;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};

use anyhow::{Context as _, anyhow, ensure};
use data_url::DataUrl;
use usvg::roxmltree::{Document, Node, ParsingOptions};
use usvg::{FontResolver, ImageHrefResolver, Options, Tree, fontdb};

use ne_core::picture::{MOST_BYTES, Refusal};

use super::{cost, expand, raster};

/// SVGs inside each other. Pictures of pictures are not found in practice.
const MOST_NESTED: usize = 3;
/// GPUI draws an SVG at twice its size, to have it smooth on every display.
const SMOOTH: f32 = 2.0;
/// The longest side of the drawn picture. GPUI's limit.
const MOST_SIDE: f32 = 8192.0;
/// The pixels it is drawn with at most, and those tried if that takes too much. Even the
/// fewer ones are more than the width of the text shows.
const MOST_DRAWN: [f32; 2] = [16e6, 4e6];

/// An SVG that may be drawn.
#[derive(Debug)]
pub struct Checked<'a> {
    pub text: Cow<'a, str>,
    /// What to draw it with ([`gpui_kit::SvgRenderer::render_single_frame`]).
    pub scale: f32,
}

/// Checks the SVG in `bytes`, and leaves out the pictures in it that are other files.
pub fn check(bytes: &[u8]) -> anyhow::Result<Checked<'_>> {
    let text = match unpack(bytes)? {
        Cow::Borrowed(bytes) => Cow::Borrowed(std::str::from_utf8(bytes)?),
        Cow::Owned(bytes) => Cow::Owned(String::from_utf8(bytes)?),
    };
    let text = without_other_files(text)?;
    let tree = parse(&text)?;
    let scale = scale(&tree)?;
    Ok(Checked { text, scale })
}

/// An SVG may be packed with gzip (`.svgz`).
fn unpack(bytes: &[u8]) -> anyhow::Result<Cow<'_, [u8]>> {
    if !is_packed(bytes) {
        return Ok(Cow::Borrowed(bytes));
    }
    let mut unpacked = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .take(MOST_BYTES + 1)
        .read_to_end(&mut unpacked)
        .context("unpacking it")?;
    ensure!(
        unpacked.len() as u64 <= MOST_BYTES,
        Refusal::TooLarge("it is too large once unpacked".into())
    );
    // GPUI would unpack it once more.
    ensure!(!is_packed(&unpacked), "it is packed twice");
    Ok(Cow::Owned(unpacked))
}

fn is_packed(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x1f, 0x8b])
}

/// `text` without the attributes that name a picture to refuse ([`refused`]).
fn without_other_files(text: Cow<'_, str>) -> anyhow::Result<Cow<'_, str>> {
    let named = refused(&text)?;
    if named.is_empty() {
        return Ok(text);
    }
    let mut kept = String::with_capacity(text.len());
    let mut from = 0;
    for range in named {
        // One written in an entity is found wherever the entity is used.
        if range.start < from {
            continue;
        }
        kept.push_str(text.get(from..range.start).context("cutting it")?);
        from = range.end;
    }
    kept.push_str(text.get(from..).context("cutting it")?);
    // What counts is what is found in the result, not how it was made.
    ensure!(refused(&kept)?.is_empty(), "it names other files");
    Ok(Cow::Owned(kept))
}

/// Where in `text` pictures are named that are not to be read: other files, and those
/// written in it that are too large.
fn refused(text: &str) -> anyhow::Result<Vec<Range<usize>>> {
    let document = parse_xml(text)?;
    expand::ensure_bounded(&document)?;
    let mut ranges: Vec<_> = pictures(&document)
        .filter(|(node, value, _)| !is_allowed(*node, value, 0))
        .map(|(_, _, range)| range)
        .collect();
    ranges.sort_by_key(|range| range.start);
    Ok(ranges)
}

/// As usvg does it, so that both see the same.
pub fn parse_xml(text: &str) -> anyhow::Result<Document<'_>> {
    let options = ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    Document::parse_with_options(text, options).context("reading it")
}

/// The elements that show a picture, with what they name and where.
fn pictures<'a>(
    document: &'a Document<'_>,
) -> impl Iterator<Item = (Node<'a, 'a>, &'a str, Range<usize>)> {
    document
        .descendants()
        .filter(|node| matches!(node.tag_name().name(), "image" | "feImage"))
        .flat_map(|node| {
            node.attributes()
                .filter(|attribute| attribute.name() == "href")
                .map(move |attribute| (node, attribute.value(), attribute.range()))
        })
}

/// Whether a picture may name `value`: one written there itself, or, for a filter, a part
/// of the same SVG.
fn is_allowed(node: Node, value: &str, nested: usize) -> bool {
    let is_part = node.tag_name().name() == "feImage" && value.starts_with('#');
    is_part || is_written_there(value, nested).unwrap_or(false)
}

fn is_written_there(value: &str, nested: usize) -> anyhow::Result<bool> {
    let url = DataUrl::process(value).map_err(|error| anyhow!("{error:?}"))?;
    let (bytes, _) = url.decode_to_vec().map_err(|error| anyhow!("{error:?}"))?;
    if raster::look(&bytes)?.is_some() {
        return Ok(true);
    }
    // An SVG. In it usvg reads no other files, but the pictures written there.
    if nested == MOST_NESTED || is_packed(&bytes) {
        return Ok(false);
    }
    let text = std::str::from_utf8(&bytes)?;
    // Its size was counted with that of the SVG around it.
    let document = parse_xml(text)?;
    let all = pictures(&document).all(|(node, value, _)| {
        DataUrl::process(value).is_err() || is_allowed(node, value, nested + 1)
    });
    Ok(all)
}

/// What usvg makes of `text`. An error if it asks for another file even so.
fn parse(text: &str) -> anyhow::Result<Tree> {
    let asked = Arc::new(AtomicBool::new(false));
    let options = Options {
        image_href_resolver: ImageHrefResolver {
            resolve_data: ImageHrefResolver::default_data_resolver(),
            resolve_string: Box::new({
                let asked = asked.clone();
                move |_, _| {
                    asked.store(true, Ordering::Relaxed);
                    None
                }
            }),
        },
        fontdb: fonts(),
        font_resolver: FontResolver {
            select_font: Box::new(select_font),
            select_fallback: FontResolver::default_fallback_selector(),
        },
        ..Options::default()
    };
    let tree = Tree::from_str(text, &options).context("reading it")?;
    ensure!(!asked.load(Ordering::Relaxed), "it names other files");
    Ok(tree)
}

fn fonts() -> Arc<fontdb::Database> {
    static FONTS: LazyLock<Arc<fontdb::Database>> = LazyLock::new(|| {
        let mut fonts = fontdb::Database::new();
        fonts.load_system_fonts();
        Arc::new(fonts)
    });
    FONTS.clone()
}

/// Some font for each text, as GPUI does: without one it would not be counted.
fn select_font(font: &usvg::Font, fonts: &mut Arc<fontdb::Database>) -> Option<fontdb::ID> {
    static BY_NAME: LazyLock<usvg::FontSelectionFn<'static>> =
        LazyLock::new(FontResolver::default_font_selector);
    BY_NAME(font, fonts)
        .or_else(|| {
            fonts.query(&fontdb::Query {
                families: &[fontdb::Family::SansSerif],
                ..Default::default()
            })
        })
        .or_else(|| fonts.faces().next().map(|face| face.id))
}

/// The largest scale to draw `tree` with that does not take too much.
fn scale(tree: &Tree) -> anyhow::Result<f32> {
    let (width, height) = (tree.size().width(), tree.size().height());
    let mut result = Err(anyhow!("it has no size"));
    for most in MOST_DRAWN {
        let scale = SMOOTH
            .min(MOST_SIDE / width)
            .min(MOST_SIDE / height)
            .min((most / width / height).sqrt());
        let pixels = f64::from(width * scale) * f64::from(height * scale);
        result = cost::ensure_bounded(tree, scale, pixels).map(|()| scale / SMOOTH);
        if result.is_ok() {
            break;
        }
    }
    result
}

#[cfg(test)]
mod tests;
