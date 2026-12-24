//! Finding the same place in an HTML file's source and in its page, for switching
//! between the source and the rendered view. A browser keeps no source positions, so a
//! place is named by the text a reader sees there: a short snippet, and which
//! occurrence of it that is. The page's script builds the same text the same way
//! (`html::PAGE_TEXT_SCRIPT` in the app): text nodes in document order, outside
//! `script`, `style`, `template`, `noscript` and `title`, with each run of whitespace
//! made one space.

use std::ops::Range;

/// How many characters name a place.
pub const SNIPPET_CHARS: usize = 24;

/// Elements whose content is not text a reader sees.
const HIDDEN: [&str; 5] = ["script", "style", "template", "noscript", "title"];

/// A place in the text a reader sees: `snippet` starts there, and it is the `nth`
/// occurrence of `snippet` (counted from 0, overlapping ones too).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextAnchor {
    pub snippet: String,
    pub nth: usize,
}

/// The text a reader sees of an HTML source, with where each character came from.
#[derive(Debug, Default)]
pub struct VisibleText {
    text: String,
    /// For each character of `text`: its byte offset in `text`, and the byte offset in
    /// the source it came from.
    chars: Vec<(usize, usize)>,
}

impl VisibleText {
    pub fn new(html: &str) -> Self {
        let mut visible = VisibleText::default();
        let bytes = html.as_bytes();
        let mut at = 0;
        while at < html.len() {
            if bytes[at] == b'<'
                && let Some(after) = skip_markup(html, at)
            {
                at = after;
                continue;
            }
            let (c, len) = if bytes[at] == b'&' {
                decode_entity(&html[at..])
            } else {
                let c = html[at..].chars().next().unwrap_or(' ');
                (c, c.len_utf8())
            };
            visible.push(c, at);
            at += len;
        }
        visible
    }

    fn push(&mut self, c: char, source: usize) {
        if c.is_whitespace() {
            if self.text.ends_with(' ') {
                return;
            }
            self.chars.push((self.text.len(), source));
            self.text.push(' ');
        } else {
            self.chars.push((self.text.len(), source));
            self.text.push(c);
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The place of the text a reader sees at `source`, an offset on the source line
    /// `line`: the first at or after it on that line, else the last before it on that
    /// line (a cursor at a line's end is on that line, not on the next text), else the
    /// first after it, else the last of all. `None` when the page shows no text.
    pub fn anchor_at(&self, source: usize, line: Range<usize>) -> Option<TextAnchor> {
        let index_of = |offset: usize| self.chars.partition_point(|&(_, from)| from < offset);
        let (first, line_start, line_end) =
            (index_of(source), index_of(line.start), index_of(line.end));
        // Start at a character a reader sees, not at a space.
        let seen = |&index: &usize| self.char_at(index) != ' ';
        let start = (first..line_end)
            .find(seen)
            .or_else(|| (line_start..first).rev().find(seen))
            .or_else(|| (first..self.chars.len()).find(seen))
            .or_else(|| (0..first).rev().find(seen))?;
        let start_byte = self.chars[start].0;
        let snippet: String = self.text[start_byte..]
            .chars()
            .take(SNIPPET_CHARS)
            .collect::<String>()
            .trim_end()
            .to_string();
        let nth = self
            .text
            .match_indices_overlapping(&snippet)
            .take_while(|&(byte, _)| byte < start_byte)
            .count();
        Some(TextAnchor { snippet, nth })
    }

    /// The source offset of `anchor`'s place, if the text holds it. When it holds the
    /// snippet but fewer times, the last occurrence is taken.
    pub fn source_of(&self, anchor: &TextAnchor) -> Option<usize> {
        if anchor.snippet.is_empty() {
            return None;
        }
        let mut found = None;
        for (count, (byte, _)) in self
            .text
            .match_indices_overlapping(&anchor.snippet)
            .enumerate()
        {
            found = Some(byte);
            if count == anchor.nth {
                break;
            }
        }
        let byte = found?;
        let index = self.chars.partition_point(|&(at, _)| at < byte);
        self.chars.get(index).map(|&(_, source)| source)
    }

    fn char_at(&self, index: usize) -> char {
        self.text[self.chars[index].0..]
            .chars()
            .next()
            .unwrap_or(' ')
    }
}

trait MatchOverlapping {
    fn match_indices_overlapping<'a>(&'a self, needle: &'a str) -> Overlapping<'a>;
}

impl MatchOverlapping for str {
    fn match_indices_overlapping<'a>(&'a self, needle: &'a str) -> Overlapping<'a> {
        Overlapping {
            haystack: self,
            needle,
            from: 0,
        }
    }
}

struct Overlapping<'a> {
    haystack: &'a str,
    needle: &'a str,
    from: usize,
}

impl<'a> Iterator for Overlapping<'a> {
    type Item = (usize, &'a str);

    fn next(&mut self) -> Option<Self::Item> {
        if self.needle.is_empty() || self.from > self.haystack.len() {
            return None;
        }
        let found = self.from + self.haystack[self.from..].find(self.needle)?;
        let step = self.haystack[found..]
            .chars()
            .next()
            .map_or(1, char::len_utf8);
        self.from = found + step;
        Some((found, self.needle))
    }
}

/// Past a tag, a comment or a doctype starting at `at` (and past the content of an
/// element whose content is not text a reader sees). `None` when `<` starts no markup:
/// it is text.
fn skip_markup(html: &str, at: usize) -> Option<usize> {
    let rest = &html[at..];
    if let Some(comment) = rest.strip_prefix("<!--") {
        return Some(
            comment
                .find("-->")
                .map_or(html.len(), |end| at + 4 + end + 3),
        );
    }
    let next = rest[1..].chars().next()?;
    if !(next.is_ascii_alphabetic() || next == '/' || next == '!' || next == '?') {
        return None;
    }
    let end = tag_end(rest).map_or(html.len(), |end| at + end);
    let closing = next == '/';
    let name: String = rest[if closing { 2 } else { 1 }..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect::<String>()
        .to_ascii_lowercase();
    if !closing && HIDDEN.contains(&name.as_str()) && !rest[..end - at].ends_with("/>") {
        let close = format!("</{name}");
        return Some(match find_ignoring_case(&html[end..], &close) {
            Some(found) => tag_end(&html[end + found..]).map_or(html.len(), |e| end + found + e),
            None => html.len(),
        });
    }
    Some(end)
}

/// Where `needle` (ASCII) first starts in `haystack`, ASCII case ignored, without
/// copying the haystack.
fn find_ignoring_case(haystack: &str, needle: &str) -> Option<usize> {
    haystack
        .as_bytes()
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
}

/// The byte just past the `>` that ends the tag `tag` starts with, quotes respected.
fn tag_end(tag: &str) -> Option<usize> {
    let mut quote = None;
    for (index, c) in tag.char_indices().skip(1) {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return Some(index + 1),
            (None, _) => {}
        }
    }
    None
}

/// The character an entity at the start of `text` stands for, and its length. An
/// unknown or unfinished entity is the `&` itself. The `;` is looked for only as far
/// as a known entity can reach, so each `&` costs the same however much text follows.
fn decode_entity(text: &str) -> (char, usize) {
    let literal = ('&', 1);
    let Some(end) = text.as_bytes()[1..]
        .iter()
        .take(ENTITY_REACH)
        .position(|&byte| byte == b';')
        .map(|end| end + 1)
    else {
        return literal;
    };
    let body = &text[1..end];
    let c = if let Some(number) = body.strip_prefix('#') {
        let value = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => number.parse().ok(),
        };
        value.and_then(char::from_u32)
    } else {
        match body {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            _ => None,
        }
    };
    c.map_or(literal, |c| (c, end + 1))
}

/// The most bytes between `&` and `;` in an entity this reads (`#x10FFFF` is 8).
const ENTITY_REACH: usize = 11;

#[cfg(test)]
mod tests {
    use super::*;

    /// The line of `text` that `offset` is on.
    fn line_at(text: &str, offset: usize) -> Range<usize> {
        let start = text[..offset].rfind('\n').map_or(0, |at| at + 1);
        let end = text[offset..]
            .find('\n')
            .map_or(text.len(), |at| offset + at);
        start..end
    }

    #[test]
    fn keeps_the_text_and_drops_the_markup() {
        let html = "<!doctype html><html><head><title>T</title><style>p{}</style></head>\
                    <body><h1 class=\"a>b\">見出し</h1><!-- note --><p>本文 &amp; 続き</p>\
                    <script>let x = '<p>';</script></body></html>";
        assert_eq!(VisibleText::new(html).text(), "見出し本文 & 続き");
    }

    #[test]
    fn makes_each_run_of_whitespace_one_space() {
        let html = "<p>a  \n\t b</p>\n\n<p>\u{3000}c</p>";
        assert_eq!(VisibleText::new(html).text(), "a b c");
    }

    #[test]
    fn a_lone_angle_bracket_and_unknown_entity_are_text() {
        let html = "<p>1 < 2 &unknown; &#x41;&#66;</p>";
        assert_eq!(VisibleText::new(html).text(), "1 < 2 &unknown; AB");
    }

    #[test]
    fn names_the_text_at_or_after_the_source_offset() {
        let html = "<h1>Title</h1>\n<p>Second paragraph</p>";
        let visible = VisibleText::new(html);
        let at_tag = html.find("<p>").unwrap();
        let anchor = visible.anchor_at(at_tag, line_at(html, at_tag)).unwrap();
        assert_eq!(anchor.snippet, "Second paragraph");
        assert_eq!(anchor.nth, 0);
    }

    #[test]
    fn the_end_of_a_line_names_that_lines_text() {
        let html = "<h1>Title</h1>\n\n<p>Second</p>";
        let visible = VisibleText::new(html);
        let snippet_at = |offset| {
            let anchor = visible.anchor_at(offset, line_at(html, offset)).unwrap();
            anchor.snippet
        };
        let end = html.find('\n').unwrap();
        // On the title's last character, before and after its closing tag.
        assert_eq!(snippet_at(end), "e Second");
        assert_eq!(snippet_at(html.find("</h1>").unwrap()), "e Second");
        // An empty line has no text of its own: the next.
        assert_eq!(snippet_at(end + 1), "Second");
    }

    #[test]
    fn counts_earlier_occurrences_of_the_snippet() {
        let html = "<p>same</p><p>same</p><p>same</p>";
        let visible = VisibleText::new(html);
        let third = html.rfind("same").unwrap();
        let anchor = visible.anchor_at(third, line_at(html, third)).unwrap();
        assert_eq!(
            anchor,
            TextAnchor {
                snippet: "same".into(),
                nth: 2
            }
        );
        assert_eq!(visible.source_of(&anchor), Some(third));
    }

    #[test]
    fn counts_occurrences_of_a_snippet_in_japanese() {
        let html = "<p>見出し</p><p>見出し</p>";
        let visible = VisibleText::new(html);
        let second = html.rfind("見出し").unwrap();
        let anchor = visible.anchor_at(second, line_at(html, second)).unwrap();
        assert_eq!(
            anchor,
            TextAnchor {
                snippet: "見出し".into(),
                nth: 1
            }
        );
        assert_eq!(visible.source_of(&anchor), Some(second));
    }

    #[test]
    fn past_the_last_text_names_the_last_text() {
        let html = "<p>end</p>\n</body>";
        let anchor = VisibleText::new(html)
            .anchor_at(html.len(), line_at(html, html.len()))
            .unwrap();
        assert_eq!(anchor.snippet, "d");
    }

    #[test]
    fn finds_the_source_of_a_place_named_by_the_page() {
        let html = "<h2>見出し 1</h2><p>段落</p><h2>見出し 2</h2><p>段落</p>";
        let visible = VisibleText::new(html);
        let anchor = TextAnchor {
            snippet: "段落".into(),
            nth: 1,
        };
        assert_eq!(visible.source_of(&anchor), html.rfind("段落"));
        let missing = TextAnchor {
            snippet: "ない".into(),
            nth: 0,
        };
        assert_eq!(visible.source_of(&missing), None);
        // Fewer occurrences than asked: the last one.
        let too_far = TextAnchor {
            snippet: "段落".into(),
            nth: 5,
        };
        assert_eq!(visible.source_of(&too_far), html.rfind("段落"));
    }

    #[test]
    fn a_page_without_text_has_no_anchor() {
        assert_eq!(
            VisibleText::new("<html><body> </body></html>").anchor_at(0, 0..0),
            None
        );
    }

    /// Reading a page takes time in step with its size, whatever it holds: each `&` and
    /// each element hidden from readers costs a bounded look ahead, not the rest of the
    /// page (a page of `&` once took seconds).
    #[test]
    fn reads_in_time_in_step_with_the_page() {
        let ampersands = "&".repeat(256 * 1024);
        let scripts = "<SCRIPT>x</SCRIPT>".repeat(16 * 1024);
        for html in [ampersands.as_str(), scripts.as_str()] {
            let started = std::time::Instant::now();
            VisibleText::new(html);
            assert!(
                started.elapsed() < std::time::Duration::from_secs(1),
                "{:?}",
                started.elapsed()
            );
        }
    }

    #[test]
    fn hidden_elements_close_in_any_case() {
        let html = "<p>a</p><Script>b</sCrIpT><p>c</p>";
        assert_eq!(VisibleText::new(html).text(), "ac");
    }
}
