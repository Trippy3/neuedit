//! An SVG that WebKit is to show: how large it is, and whether it may be shown.
//!
//! In an `<img>` WebKit runs no script of an SVG and reads nothing it names. What it does not
//! stop is a small file that unpacks to gigabytes, so the pictures written in the SVG are
//! looked at here first. WebKit draws the rest without the limits that resvg needs.

use anyhow::{Context as _, ensure};
use data_url::DataUrl;
use ne_core::picture::{MOST_PIXELS, Refusal, Size};
use usvg::roxmltree::{self, Document, Node};

use super::{expand, raster, svg};

/// What browsers show an SVG in that does not tell its size.
const UNTOLD: (f64, f64) = (300.0, 150.0);
/// SVGs in each other.
const MOST_NESTED: usize = 3;
/// The longest side that is told apart. Longer ones are shown smaller.
const MOST_SIDE: f64 = 100_000.0;

/// Why an SVG is not shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub refusal: Refusal,
    /// Where in the text, if that is known.
    pub line: Option<u32>,
}

/// The size of the SVG `text` in the pixels of a page, if it may be shown.
pub fn check(text: &str) -> Result<Size, Fault> {
    look(text).map_err(|error| Fault {
        line: error
            .downcast_ref::<roxmltree::Error>()
            .map(|error| error.pos().row),
        refusal: super::refusal(error),
    })
}

fn look(text: &str) -> anyhow::Result<Size> {
    // roxmltree takes the mark of UTF-8 for text outside the root.
    let document = svg::parse_xml(text.trim_start_matches('\u{feff}'))?;
    let root = document.root_element();
    ensure!(root.tag_name().name() == "svg", "it is no SVG");
    expand::ensure_bounded(&document)?;
    let mut pixels = 0;
    count_pictures(&document, 0, &mut pixels)?;
    Ok(size(root))
}

/// Adds up the pixels of all pictures written in `document`, wherever they are named: CSS and
/// HTML inside an SVG show pictures too.
fn count_pictures(document: &Document, nested: usize, pixels: &mut u64) -> anyhow::Result<()> {
    let values = document.descendants().flat_map(|node| {
        let text = node.is_text().then(|| node.text()).flatten();
        node.attributes().map(|named| named.value()).chain(text)
    });
    for url in values.flat_map(data_urls) {
        // What cannot be read as one is not drawn either.
        let Some(bytes) = DataUrl::process(url)
            .ok()
            .and_then(|url| url.decode_to_vec().ok())
            .map(|(bytes, _)| bytes)
        else {
            continue;
        };
        let told = raster::look(&bytes);
        if let Err(error) = &told
            && !matches!(error.downcast_ref(), Some(Refusal::TooLarge(_)))
        {
            continue;
        }
        if let Some(raster) = told? {
            *pixels += raster.pixels();
            ensure!(
                *pixels <= MOST_PIXELS,
                Refusal::TooLarge(format!("the pictures in it have {pixels} pixels"))
            );
        } else if let Some(document) = std::str::from_utf8(&bytes)
            .ok()
            .and_then(|text| svg::parse_xml(text).ok())
        {
            ensure!(nested < MOST_NESTED, "it has too many SVGs in each other");
            count_pictures(&document, nested + 1, pixels)?;
        }
    }
    Ok(())
}

/// The data URLs in `value`: all of it, or those in the `url(…)` of a style.
fn data_urls(value: &str) -> impl Iterator<Item = &str> {
    let whole = value.trim_start().get(..5).is_some_and(is_data);
    let written = value.match_indices("url(").filter_map(move |(at, open)| {
        let rest = value[at + open.len()..].trim_start();
        let (rest, end) = match rest.chars().next()? {
            quote @ ('"' | '\'') => (&rest[1..], quote),
            _ => (rest, ')'),
        };
        let url = &rest[..rest.find(end).unwrap_or(rest.len())];
        url.get(..5).is_some_and(is_data).then_some(url)
    });
    whole.then_some(value).into_iter().chain(written)
}

fn is_data(start: &str) -> bool {
    start.eq_ignore_ascii_case("data:")
}

/// The size it is shown in, as browsers work it out: what it says, else its view box.
fn size(root: Node) -> Size {
    let told = |name| root.attribute(name).and_then(length);
    let seen = root.attribute("viewBox").and_then(view_box);
    let (width, height) = match (told("width"), told("height"), seen) {
        (Some(width), Some(height), _) => (width, height),
        (Some(width), None, Some((across, down))) => (width, width * down / across),
        (None, Some(height), Some((across, down))) => (height * across / down, height),
        (None, None, Some(seen)) => seen,
        (width, height, None) => (width.unwrap_or(UNTOLD.0), height.unwrap_or(UNTOLD.1)),
    };
    let smaller = (MOST_SIDE / width.max(height)).min(1.0);
    let side = |length: f64| (length * smaller).round().max(1.0) as u32;
    Size {
        width: side(width),
        height: side(height),
    }
}

/// A length in pixels. `None` for a share of what is around it, and for what is none.
fn length(value: &str) -> Option<f64> {
    let value = value.trim();
    let end = value
        .find(|letter: char| !(letter.is_ascii_digit() || "+-.".contains(letter)))
        .unwrap_or(value.len());
    let number: f64 = value[..end].parse().ok()?;
    let unit = match value[end..].trim().to_ascii_lowercase().as_str() {
        "" | "px" => 1.0,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        "em" | "rem" => 16.0,
        "ex" => 8.0,
        _ => return None,
    };
    Some(number * unit).filter(|length| length.is_finite() && *length > 0.0)
}

fn view_box(value: &str) -> Option<(f64, f64)> {
    let numbers: Vec<f64> = value
        .split([' ', ',', '\t', '\n', '\r'])
        .filter(|part| !part.is_empty())
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()
        .context("no number")
        .ok()?;
    match numbers[..] {
        [_, _, width, height]
            if width > 0.0 && height > 0.0 && width.is_finite() && height.is_finite() =>
        {
            Some((width, height))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sized(attributes: &str) -> (u32, u32) {
        let svg = format!("<svg xmlns='http://www.w3.org/2000/svg' {attributes}/>");
        let size = check(&svg).unwrap();
        (size.width, size.height)
    }

    fn data_url(kind: &str, bytes: &[u8]) -> String {
        let written: String = bytes.iter().map(|byte| format!("%{byte:02X}")).collect();
        format!("data:image/{kind},{written}")
    }

    /// A GIF of one pixel that says it is this large.
    fn gif(width: u16, height: u16) -> String {
        let mut gif = b"GIF89a".to_vec();
        gif.extend(width.to_le_bytes());
        gif.extend(height.to_le_bytes());
        gif.extend(b"\x80\0\0\xff\0\0\0\0\0,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;");
        data_url("gif", &gif)
    }

    fn refusal(body: &str) -> Option<Refusal> {
        let svg = format!("<svg xmlns='http://www.w3.org/2000/svg'>{body}</svg>");
        check(&svg).err().map(|fault| fault.refusal)
    }

    #[test]
    fn its_size_is_what_browsers_make_of_it() {
        assert_eq!(sized("width='40' height='20px'"), (40, 20));
        assert_eq!(sized("width='1in' height='72pt'"), (96, 96));
        assert_eq!(sized("viewBox='0 0 120 60'"), (120, 60));
        assert_eq!(sized("viewBox='0,0,120,60' width='60'"), (60, 30));
        assert_eq!(
            sized("viewBox='0 0 120 60' width='100%' height='30'"),
            (60, 30)
        );
        assert_eq!(sized("width='100%' height='100%'"), (300, 150));
        assert_eq!(sized("width='0' height='-3'"), (300, 150));
        assert_eq!(sized("width='4000000' height='2000000'"), (100_000, 50_000));
    }

    #[test]
    fn a_mistake_is_told_with_its_line() {
        let fault = check("<svg xmlns='http://www.w3.org/2000/svg'>\n<g>\n</svg>").unwrap_err();
        assert!(matches!(fault.refusal, Refusal::Broken(_)));
        assert_eq!(fault.line, Some(3));
        let fault = check("<html/>").unwrap_err();
        assert!(matches!(fault.refusal, Refusal::Broken(_)));
        assert_eq!(fault.line, None);
        assert!(check("").is_err());
    }

    #[test]
    fn the_mark_of_utf8_and_a_declaration_are_no_mistake() {
        let svg = "\u{feff}<?xml version='1.0' encoding='UTF-8'?>\n<svg xmlns='http://www.w3.org/2000/svg'/>";
        assert!(check(svg).is_ok());
    }

    #[test]
    fn a_large_picture_in_it_is_refused_wherever_it_is_named() {
        let (small, large) = (gif(100, 100), gif(40_000, 40_000));
        for around in [
            "<image href='URL'/>",
            "<foreignObject><img xmlns='http://www.w3.org/1999/xhtml' src='URL'/></foreignObject>",
            "<style>g { background: url( \"URL\" ) }</style>",
            "<g style='background:url(URL)'/>",
        ] {
            assert_eq!(refusal(&around.replace("URL", &small)), None, "{around}");
            let refused = refusal(&around.replace("URL", &large));
            assert!(matches!(refused, Some(Refusal::TooLarge(_))), "{around}");
        }
    }

    #[test]
    fn pictures_count_together_and_in_an_svg_inside() {
        let most = gif(8000, 5000);
        assert_eq!(refusal(&format!("<image href='{most}'/>")), None);
        let two = format!("<image href='{most}'/>").repeat(2);
        assert!(matches!(refusal(&two), Some(Refusal::TooLarge(_))));
        let inside = format!("<svg xmlns='http://www.w3.org/2000/svg'>{two}</svg>");
        let around = format!("<image href='{}'/>", data_url("svg+xml", inside.as_bytes()));
        assert!(matches!(refusal(&around), Some(Refusal::TooLarge(_))));
    }

    #[test]
    fn what_it_names_elsewhere_is_no_reason_to_refuse_it() {
        assert_eq!(refusal("<image href='/etc/passwd'/>"), None);
        assert_eq!(refusal("<image href='data:image/png;base64,AAAA'/>"), None);
    }
}
