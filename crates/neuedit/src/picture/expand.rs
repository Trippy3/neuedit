//! How much an SVG becomes once the parts it refers to are put in place.
//!
//! A few lines can stand for billions of shapes: `<use>` of a `<use>`, a marker on every
//! point of a line, a pattern made of patterns. This counts them without making them.

use std::collections::HashMap;

use anyhow::ensure;
use data_url::DataUrl;
use ne_core::picture::Refusal;
use usvg::roxmltree::{Document, Node, NodeId};

use super::svg::parse_xml;

/// The most elements, letters of text, and bytes of attributes (the points of a line, a
/// picture written there), all with everything in place. A detailed map has some 100 000
/// elements.
const MOST_ELEMENTS: u64 = 250_000;
const MOST_LETTERS: u64 = 100_000;
const MOST_BYTES: u64 = 96 * 1024 * 1024;
/// Rules of style sheets times elements: each rule is tried on each.
const MOST_RULES_TRIED: u64 = 50_000_000;
/// Elements inside each other. What draws them goes as deep on the stack.
const MOST_DEPTH: usize = 128;

#[derive(Clone, Copy, Default)]
struct Size {
    elements: u64,
    letters: u64,
    bytes: u64,
    depth: usize,
}

struct Counter<'a, 'input> {
    ids: HashMap<&'a str, Node<'a, 'input>>,
    /// `None` while it is being counted: it refers to itself, which is not followed.
    counted: HashMap<NodeId, Option<Size>>,
    /// Whether any line has markers on the points between its ends.
    markers_between: bool,
    /// What a style sheet may add to every element.
    styled: Size,
}

/// An error if `document` becomes too much.
pub fn ensure_bounded(document: &Document) -> anyhow::Result<()> {
    measure(document, 0).map(drop)
}

fn measure(document: &Document, depth: usize) -> anyhow::Result<Size> {
    let text = document.input_text();
    let mut counter = Counter {
        ids: document
            .descendants()
            .filter_map(|node| Some((node.attribute("id")?, node)))
            .collect(),
        counted: HashMap::new(),
        markers_between: text.contains("marker-mid") || text.contains("marker:"),
        styled: Size::default(),
    };
    let sheets: Vec<&str> = document
        .descendants()
        .filter(|node| node.tag_name().name() == "style")
        .filter_map(|node| node.text())
        .collect();
    for id in sheets.iter().flat_map(|sheet| urls(sheet)) {
        let size = counter.target(id, depth)?;
        counter.styled = counter.styled.max(size);
    }
    // Counted again below, now with what the style sheet adds.
    counter.counted.clear();
    let size = counter.size(document.root_element(), depth)?;
    size.ensure_bounded()?;
    let rules: usize = sheets.iter().map(|sheet| sheet.matches('{').count()).sum();
    ensure!(
        size.elements.saturating_mul(rules as u64) <= MOST_RULES_TRIED,
        Refusal::TooLarge("it has too many style rules".into())
    );
    Ok(size)
}

impl<'a, 'input> Counter<'a, 'input> {
    fn size(&mut self, node: Node<'a, 'input>, depth: usize) -> anyhow::Result<Size> {
        if let Some(counted) = self.counted.get(&node.id()) {
            let size = counted.unwrap_or_default();
            ensure_depth(depth + size.depth)?;
            return Ok(size);
        }
        ensure_depth(depth)?;
        if node.is_text() {
            let letters = node.text().unwrap_or_default().chars().count() as u64;
            // Text that is not in a <text>, such as spaces between elements, is not drawn.
            let drawn = node
                .ancestors()
                .any(|node| node.tag_name().name() == "text");
            return Ok(Size {
                letters: if drawn { letters } else { 0 },
                ..Size::default()
            });
        }
        if !node.is_element() {
            return Ok(Size::default());
        }
        self.counted.insert(node.id(), None);
        let mut size = Size {
            elements: 1,
            ..Size::default()
        };
        for child in node.children() {
            size.add(self.size(child, depth + 1)?, 1);
        }
        self.add_references(node, depth, &mut size)?;
        size.add(self.styled, 1);
        self.counted.insert(node.id(), Some(size));
        Ok(size)
    }

    fn add_references(
        &mut self,
        node: Node<'a, 'input>,
        depth: usize,
        size: &mut Size,
    ) -> anyhow::Result<()> {
        for attribute in node.attributes() {
            let value = attribute.value();
            size.bytes = size.bytes.saturating_add(value.len() as u64);
            if attribute.name() == "href" {
                if let Some(id) = value.trim().strip_prefix('#') {
                    size.add(self.target(id, depth + 1)?, 1);
                } else if let Some(svg) = written_svg(value) {
                    size.add(svg_size(&svg, depth + 1)?, 1);
                }
                continue;
            }
            for id in urls(value) {
                let target = self.target(id, depth + 1)?;
                size.add(target, self.times(node, id));
            }
        }
        Ok(())
    }

    /// The size of what `id` names. A gradient adds no elements.
    fn target(&mut self, id: &str, depth: usize) -> anyhow::Result<Size> {
        match self.ids.get(id).copied() {
            Some(node) if !node.tag_name().name().ends_with("Gradient") => self.size(node, depth),
            _ => Ok(Size::default()),
        }
    }

    /// How often `node`, which refers to `id`, draws it.
    fn times(&self, node: Node, id: &str) -> u64 {
        let is_marker = self
            .ids
            .get(id)
            .is_some_and(|node| node.tag_name().name() == "marker");
        if !is_marker {
            return 1;
        }
        if !self.markers_between {
            return 2;
        }
        // The markers of a group are those of the lines in it.
        node.descendants()
            .filter_map(|node| node.attribute("d").or_else(|| node.attribute("points")))
            .map(points)
            .sum()
    }
}

impl Size {
    fn add(&mut self, other: Size, times: u64) {
        let more = |own: u64, other: u64| own.saturating_add(other.saturating_mul(times));
        self.elements = more(self.elements, other.elements);
        self.letters = more(self.letters, other.letters);
        self.bytes = more(self.bytes, other.bytes);
        self.depth = self.depth.max(other.depth + 1);
    }

    fn max(self, other: Size) -> Size {
        Size {
            elements: self.elements.max(other.elements),
            letters: self.letters.max(other.letters),
            bytes: self.bytes.max(other.bytes),
            depth: self.depth.max(other.depth),
        }
    }

    fn ensure_bounded(self) -> anyhow::Result<()> {
        ensure!(
            self.elements <= MOST_ELEMENTS,
            Refusal::TooLarge("it has too many elements".into())
        );
        ensure!(
            self.letters <= MOST_LETTERS,
            Refusal::TooLarge("it has too much text".into())
        );
        ensure!(
            self.bytes <= MOST_BYTES,
            Refusal::TooLarge("it repeats too much data".into())
        );
        Ok(())
    }
}

/// The SVG written in the data URL `value`, if it is one.
fn written_svg(value: &str) -> Option<String> {
    let (bytes, _) = DataUrl::process(value).ok()?.decode_to_vec().ok()?;
    String::from_utf8(bytes).ok()
}

/// The size of an SVG in another. What is no SVG is not drawn either.
fn svg_size(svg: &str, depth: usize) -> anyhow::Result<Size> {
    ensure_depth(depth)?;
    match parse_xml(svg) {
        Ok(document) => measure(&document, depth),
        Err(_) => Ok(Size::default()),
    }
}

fn ensure_depth(depth: usize) -> anyhow::Result<()> {
    ensure!(depth <= MOST_DEPTH, "its elements are too deep");
    Ok(())
}

/// At least as many points as the line `data` has: each takes one number or more.
fn points(data: &str) -> u64 {
    let mut in_number = false;
    let mut numbers = 0;
    for byte in data.bytes() {
        let was_in_number = in_number;
        in_number = byte.is_ascii_digit();
        if in_number && !was_in_number {
            numbers += 1;
        }
    }
    numbers + 1
}

/// The ids in the `url(#id)`s of `value`, which may be quoted.
fn urls(value: &str) -> impl Iterator<Item = &str> {
    value.split("url(").skip(1).filter_map(|rest| {
        let inside = rest.split(')').next()?;
        let inside = inside.trim().trim_matches(['"', '\'']).trim();
        inside.strip_prefix('#')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ensure(body: &str) -> Result<(), String> {
        let svg = format!("<svg xmlns='http://www.w3.org/2000/svg'>{body}</svg>");
        ensure_bounded(&Document::parse(&svg).unwrap()).map_err(|error| error.to_string())
    }

    /// Ten levels, each of which has the one before ten times, by `refer`.
    fn tower(first: &str, refer: impl Fn(usize) -> String) -> String {
        let mut body = first.to_owned();
        for level in 1..=10 {
            body += &refer(level);
        }
        body
    }

    #[test]
    fn copies_of_copies_are_counted() {
        let body = tower("<g id='g0'><rect/></g>", |level| {
            let copies = format!("<use href='#g{}'/>", level - 1).repeat(10);
            format!("<g id='g{level}'>{copies}</g>")
        });
        let error = ensure(&body).unwrap_err();
        assert!(error.ends_with("it has too many elements"), "{error}");
        assert!(ensure("<g id='a'><rect/></g><use href='#a'/><use href='#a'/>").is_ok());
    }

    #[test]
    fn patterns_of_patterns_are_counted_wherever_they_are_named() {
        let by_attribute = |level: usize| {
            let shapes = format!("<rect fill=\"url( '#p{}' )\"/>", level - 1).repeat(10);
            format!("<pattern id='p{level}'>{shapes}</pattern>")
        };
        let body = tower("<pattern id='p0'><rect/></pattern>", by_attribute);
        assert!(ensure(&(body + "<rect style='fill:url(#p10)'/>")).is_err());

        let shapes = "<rect/>".repeat(1000);
        let by_sheet = format!(
            "<style>rect{{mask:url(#m)}}</style><mask id='m'><g>{shapes}</g></mask>{shapes}"
        );
        assert!(ensure(&by_sheet).is_err());
    }

    #[test]
    fn data_that_is_copied_counts_each_time() {
        let line = format!("<path id='p' d='M0 0{}'/>", "h1".repeat(100_000));
        assert!(ensure(&(line.clone() + &"<use href='#p'/>".repeat(100))).is_ok());
        let error = ensure(&(line + &"<use href='#p'/>".repeat(1000))).unwrap_err();
        assert!(error.ends_with("it repeats too much data"), "{error}");
    }

    #[test]
    fn an_svg_inside_counts_each_time() {
        let inside = "%3Crect/%3E".repeat(1000);
        let picture =
            format!("<image id='i' href='data:image/svg+xml,%3Csvg%3E{inside}%3C/svg%3E'/>");
        assert!(ensure(&(picture.clone() + &"<use href='#i'/>".repeat(100))).is_ok());
        assert!(ensure(&(picture + &"<use href='#i'/>".repeat(300))).is_err());
    }

    #[test]
    fn rules_are_tried_on_every_element() {
        let of = |rules: usize| {
            let sheet: String = (0..rules).map(|n| format!(".c{n}{{fill:red}}")).collect();
            ensure(&format!(
                "<style>{sheet}</style>{}",
                "<rect/>".repeat(10_000)
            ))
        };
        assert!(of(1000).is_ok());
        let error = of(10_000).unwrap_err();
        assert!(error.ends_with("it has too many style rules"), "{error}");
    }

    #[test]
    fn a_marker_counts_for_every_point_only_if_it_is_drawn_there() {
        let marker = format!("<marker id='m'>{}</marker>", "<path/>".repeat(100));
        let line = "1,1 ".repeat(5000);
        let with = |name: &str| format!("{marker}<polyline {name}='url(#m)' points='{line}'/>");
        assert!(ensure(&with("marker-end")).is_ok());
        assert!(ensure(&with("marker-mid")).is_err());
    }

    #[test]
    fn text_and_depth_are_bounded_and_circles_end() {
        assert!(ensure(&format!("<text>{}</text>", "字".repeat(100_000))).is_ok());
        assert!(ensure(&format!("<text>{}</text>", "字".repeat(100_001))).is_err());
        assert!(ensure(&("<g>".repeat(120) + &"</g>".repeat(120))).is_ok());
        assert!(ensure(&("<g>".repeat(130) + &"</g>".repeat(130))).is_err());
        assert!(ensure("<g id='a'><use href='#b'/></g><g id='b'><use href='#a'/></g>").is_ok());
        let chain: String = (0..5000)
            .map(|n| format!("<g id='c{n}'><use href='#c{}'/></g>", n + 1))
            .collect();
        assert!(ensure(&chain).is_err());
    }
}
