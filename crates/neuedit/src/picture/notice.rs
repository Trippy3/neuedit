//! What stands in the text in place of a picture that cannot be shown: what the text says
//! about it, and why it is not shown.
//!
//! The Markdown view shows a fixed sign for such a picture, without a reason. So the words
//! are drawn as a picture of their own.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::text::{MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast};
use gpui_kit::{App, Hsla, IntoElement, Rgba, SharedString, TextRun, Window, div, font, px};

use super::Drawing;

/// The longest text of a picture that is shown whole.
const MOST_LETTERS: usize = 60;
const FONT_SIZE: f32 = 16.;
/// A picture in a line stands on the line that the letters stand on: little room below them.
const HEIGHT: f32 = 20.;
/// The sign before the words, and the room beside it.
const SIGN: f32 = 22.;

/// What the text says about its pictures, by how it names them. Of one that is there more
/// than once, what it says last, if anything.
#[derive(Clone, Default)]
pub struct Texts(Arc<Mutex<HashMap<String, String>>>);

impl Texts {
    pub fn of(&self, name: &str) -> Option<String> {
        let texts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        texts.get(name).cloned()
    }

    fn collect(&self, node: &markdown_ast::Node) {
        if let markdown_ast::Node::Image(image) = node
            && !image.alt.is_empty()
        {
            let mut texts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            texts.insert(image.url.clone(), image.alt.clone());
        }
        for child in node.children().into_iter().flatten() {
            self.collect(child);
        }
    }
}

/// Only looks at what is read, and leaves all of it to the view.
impl MarkdownPlugin for Texts {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        "texts of pictures"
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        _: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        self.collect(node);
        None
    }

    fn render(&self, _: &MarkdownNode, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
    }
}

/// `text` and the reason `told`, drawn in the colors of the text around it.
pub fn draw(text: &str, told: &str, window: &Window, cx: &App) -> Drawing {
    let words = words(text, told);
    let family = cx.theme().font_family.clone();
    let color = cx.theme().muted_foreground;
    let run = TextRun {
        len: words.len(),
        font: font(family.clone()),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window.text_system().shape_line(
        SharedString::from(words.clone()),
        px(FONT_SIZE),
        &[run],
        None,
    );
    // The drawing's own letters may be a little wider.
    let width = SIGN + f32::from(line.width()) * 1.02 + 2.;
    Drawing::new(svg(&words, &family, color, width.ceil()))
}

fn words(text: &str, told: &str) -> String {
    let mut line: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !c.is_control())
        .take(MOST_LETTERS + 1)
        .collect();
    if line.chars().count() > MOST_LETTERS {
        line.pop();
        line.push('…');
    }
    format!("{line}（{told}）")
}

fn svg(words: &str, family: &str, color: Hsla, width: f32) -> String {
    let Rgba { r, g, b, .. } = color.into();
    let [r, g, b] = [r, g, b].map(|part| (part * 255.).round() as u8);
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{HEIGHT}">
<g fill="none" stroke="#{r:02x}{g:02x}{b:02x}" stroke-width="1.3" stroke-linejoin="round">
<rect x="1" y="3.5" width="14" height="14" rx="1"/><path d="M1 3.5l14 14M3 14.5l3-4 3 4"/></g>
<text x="{SIGN}" y="16" font-size="{FONT_SIZE}" fill="#{r:02x}{g:02x}{b:02x}" font-family="'"##
    );
    escape(family, &mut svg);
    svg.push_str(r#"', sans-serif">"#);
    escape(words, &mut svg);
    svg.push_str("</text></svg>");
    svg
}

fn escape(text: &str, into: &mut String) {
    for c in text.chars() {
        match c {
            '<' | '>' | '&' | '"' | '\'' => {
                let _ = write!(into, "&#{};", u32::from(c));
            }
            _ => into.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use usvg::roxmltree::Document;

    use super::*;

    #[test]
    fn what_the_text_says_cannot_add_to_the_drawing() {
        let words = words("<image href='/etc/passwd'/> \"&amp;\n", "だめ");
        let svg = svg(&words, "A'B", Hsla::default(), 100.);
        let document = Document::parse(&svg).unwrap();
        assert!(
            !document
                .descendants()
                .any(|node| node.has_tag_name("image"))
        );
        let text = document
            .descendants()
            .find(|node| node.has_tag_name("text"));
        assert_eq!(text.unwrap().text().unwrap(), words);
    }

    #[test]
    fn a_picture_without_a_text_does_not_take_that_of_the_same_elsewhere() {
        let image = |alt: &str| {
            markdown_ast::Node::Image(markdown_ast::Image {
                position: None,
                alt: alt.into(),
                url: "a.png".into(),
                title: None,
            })
        };
        let texts = Texts::default();
        let children = vec![image("図 1"), image("")];
        let paragraph = markdown_ast::Paragraph {
            children,
            position: None,
        };
        texts.collect(&markdown_ast::Node::Paragraph(paragraph));
        assert_eq!(texts.of("a.png").as_deref(), Some("図 1"));
        assert_eq!(texts.of("b.png"), None);
    }

    #[test]
    fn a_long_text_is_cut() {
        let words = words(&"あ".repeat(61), "x");
        assert_eq!(words, format!("{}…（x）", "あ".repeat(60)));
        assert_eq!(super::words(&"あ".repeat(60), "x").chars().count(), 63);
    }
}
