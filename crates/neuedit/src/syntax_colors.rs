//! Colors for the source editor: which highlighter reads a file, by its [`Syntax`].
//!
//! GPUI Kit's grammars read most of them. Those that `ne-core` reads itself come in
//! through [`PartsHighlighter`].

use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::highlighter::Language;
use gpui_kit::component::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter, Rope,
};
use gpui_kit::*;
use ne_core::syntax::{Part, Span, Syntax};

/// The most a text may have to be colored by a grammar. What the grammar found takes some 30
/// to 55 MB of memory for each MB of text, as long as the file is open.
const MOST_BYTES_PARSED: usize = 2 * 1024 * 1024;

/// The most a text may have to be colored by `ne-core`: it is read anew at each change, while
/// the user waits. Some 6,000 lines; the grammars take the same size at once.
const MOST_BYTES_READ: usize = 256 * 1024;

/// How an editor colors its text: as its syntax, or, if it is too large, not at all.
#[derive(Clone, Copy)]
pub struct SyntaxColors {
    syntax: Syntax,
    shown: bool,
}

impl SyntaxColors {
    /// For a new `editor`, which is to hold `bytes` of text.
    pub fn new(
        syntax: Syntax,
        bytes: usize,
        editor: &mut EditorState,
        cx: &mut Context<EditorState>,
    ) -> Self {
        let colors = Self {
            syntax,
            shown: fits(syntax, bytes),
        };
        if colors.shown {
            colors.apply(editor, cx);
        }
        colors
    }

    /// The same for a text that now has `bytes`.
    pub fn resized(
        self,
        bytes: usize,
        editor: &mut EditorState,
        cx: &mut Context<EditorState>,
    ) -> Self {
        let shown = fits(self.syntax, bytes);
        let colors = Self { shown, ..self };
        if shown != self.shown {
            colors.apply(editor, cx);
        }
        colors
    }

    /// Whether the text has no colors because of its size.
    pub fn left_out(self) -> bool {
        !self.shown
    }

    /// Show the text without colors.
    pub fn clear(editor: &mut EditorState, cx: &mut Context<EditorState>) {
        editor.set_highlighter(Language::Plain, cx);
        // The grammar found them, and nothing would keep them up to date.
        editor.apply_highlighter_fold_candidates(Vec::new(), cx);
    }

    fn apply(self, editor: &mut EditorState, cx: &mut Context<EditorState>) {
        let Self { syntax, shown } = self;
        match language(syntax) {
            Some(language) if shown => editor.set_highlighter(language, cx),
            Some(_) => Self::clear(editor, cx),
            None => editor.set_highlighter_factory(
                Rc::new(move |_| {
                    let highlighter = PartsHighlighter::new(syntax);
                    shown.then(|| Box::new(highlighter) as Box<dyn InputHighlighter>)
                }),
                cx,
            ),
        }
    }
}

/// Whether a text of `bytes` is colored. Markdown and HTML are at any size.
fn fits(syntax: Syntax, bytes: usize) -> bool {
    match syntax {
        Syntax::Markdown | Syntax::Html => true,
        _ if language(syntax).is_some() => bytes <= MOST_BYTES_PARSED,
        _ => bytes <= MOST_BYTES_READ,
    }
}

/// The grammar for `syntax`. `None`: `ne-core` reads it.
pub fn language(syntax: Syntax) -> Option<Language> {
    Some(match syntax {
        Syntax::Bash => Language::Bash,
        Syntax::C => Language::C,
        Syntax::Css => Language::Css,
        Syntax::Diff => Language::Diff,
        Syntax::Go => Language::Go,
        Syntax::Html => Language::Html,
        Syntax::JavaScript => Language::JavaScript,
        Syntax::Json => Language::Json,
        Syntax::Make => Language::Make,
        Syntax::Markdown => Language::Markdown,
        Syntax::Python => Language::Python,
        Syntax::Rust => Language::Rust,
        Syntax::Toml => Language::Toml,
        Syntax::Tsx => Language::Tsx,
        Syntax::TypeScript => Language::TypeScript,
        Syntax::Yaml => Language::Yaml,
        Syntax::Dockerfile | Syntax::Env | Syntax::Ini(_) => return None,
    })
}

struct PartsHighlighter {
    syntax: Syntax,
    spans: Vec<Span>,
}

impl PartsHighlighter {
    fn new(syntax: Syntax) -> Self {
        Self {
            syntax,
            spans: Vec::new(),
        }
    }
}

impl InputHighlighter for PartsHighlighter {
    /// None that GPUI Kit knows: these files keep the editing rules of a plain one.
    fn language(&self) -> SharedString {
        SharedString::default()
    }

    fn update(
        &mut self,
        _: Option<InputEdit>,
        text: &Rope,
        _: bool,
        _: &mut Window,
        _: &mut Context<EditorState>,
    ) {
        // The change that makes the text too large gets here before `SyntaxColors::resized`.
        self.spans = if fits(self.syntax, text.len()) {
            self.syntax.parts(&text.to_string()).unwrap_or_default()
        } else {
            Vec::new()
        };
    }

    fn update_batch(
        &mut self,
        edits: &[(InputEdit, Rope)],
        folding: bool,
        window: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        if let Some((edit, text)) = edits.last() {
            self.update(Some(*edit), text, folding, window, cx);
        }
    }

    fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        runs(&self.spans, range)
            .into_iter()
            .map(|(range, part)| {
                let style = part.and_then(|part| resolver.style(theme_name(part)));
                (range, style.unwrap_or_default())
            })
            .collect()
    }

    fn fold_ranges(&self, _: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}

/// `range` in pieces, each with the part it belongs to: `spans` cut to it, and what lies
/// between them.
fn runs(spans: &[Span], range: &Range<usize>) -> Vec<(Range<usize>, Option<Part>)> {
    let first = spans.partition_point(|span| span.range.end <= range.start);
    let mut runs = Vec::new();
    let mut at = range.start;
    for span in &spans[first..] {
        if span.range.start.max(range.start) >= range.end {
            break;
        }
        let piece = span.range.start.max(range.start)..span.range.end.min(range.end);
        if at < piece.start {
            runs.push((at..piece.start, None));
        }
        at = piece.end;
        runs.push((piece, Some(span.part)));
    }
    if at < range.end {
        runs.push((at..range.end, None));
    }
    runs
}

/// The theme's name for what a part is, with the colors files read by a grammar have.
fn theme_name(part: Part) -> &'static str {
    match part {
        Part::Comment => "comment",
        Part::Heading => "title",
        Part::Key => "property",
        Part::Keyword => "keyword",
        Part::Option => "constant",
        Part::Value => "string",
        Part::Variable => "embedded",
    }
}

#[cfg(test)]
mod tests {
    // Not all of `super`: GPUI has a `test` of its own.
    use super::{MOST_BYTES_PARSED, MOST_BYTES_READ, Part, Span, Syntax, fits, language, runs};

    #[test]
    fn runs_cover_the_range_and_nothing_else() {
        let span = |range, part| Span { range, part };
        let spans = [span(2..5, Part::Key), span(6..9, Part::Value)];
        assert_eq!(
            runs(&spans, &(0..12)),
            [
                (0..2, None),
                (2..5, Some(Part::Key)),
                (5..6, None),
                (6..9, Some(Part::Value)),
                (9..12, None),
            ]
        );
        assert_eq!(
            runs(&spans, &(3..7)),
            [
                (3..5, Some(Part::Key)),
                (5..6, None),
                (6..7, Some(Part::Value)),
            ]
        );
        assert_eq!(runs(&spans, &(9..12)), [(9..12, None)]);
        assert_eq!(runs(&spans, &(4..4)), []);
    }

    #[test]
    fn large_texts_have_no_colors_but_markdown_and_html_do() {
        for (syntax, most) in [
            (Syntax::Python, MOST_BYTES_PARSED),
            (Syntax::Json, MOST_BYTES_PARSED),
            (Syntax::Env, MOST_BYTES_READ),
            (Syntax::Dockerfile, MOST_BYTES_READ),
        ] {
            assert!(fits(syntax, most) && !fits(syntax, most + 1), "{syntax:?}");
        }
        assert!(fits(Syntax::Markdown, usize::MAX) && fits(Syntax::Html, usize::MAX));
    }

    #[test]
    fn a_syntax_has_a_grammar_or_is_read_by_the_core() {
        for name in [
            "a.sh",
            "a.c",
            "a.css",
            "a.diff",
            "Dockerfile",
            ".env",
            "a.go",
            "a.html",
            "a.ini",
            "a.service",
            "a.js",
            "a.json",
            "Makefile",
            "a.md",
            "a.py",
            "a.rs",
            "a.toml",
            "a.tsx",
            "a.ts",
            "a.yaml",
        ] {
            let syntax = Syntax::from_path(name.as_ref()).unwrap();
            assert_eq!(
                language(syntax).is_none(),
                syntax.parts("").is_some(),
                "{name}"
            );
        }
    }
}
