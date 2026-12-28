//! Colors for the code blocks in Markdown, in the view and in the source alike.
//!
//! Both ask GPUI Kit's registry for the language, by the name as it is written after the
//! fence. The registry knows few names, and only in lowercase, so it is told the others.

use gpui_kit::component::highlighter::LanguageRegistry;
use ne_core::syntax::fence;

use crate::syntax_colors::language;

/// Register the names people write for the languages that have a grammar. Once, before the
/// first document.
pub fn init() {
    let registry = LanguageRegistry::singleton();
    for (name, syntax) in fence::spellings() {
        let grammar = language(syntax).and_then(|language| registry.language(language.name()));
        if let Some(grammar) = grammar {
            registry.register(&name, &grammar);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use gpui_kit::Hsla;
    use gpui_kit::component::highlighter::{HighlightTheme, SyntaxHighlighter};
    use gpui_kit::component::input::Rope;

    type Colors = Vec<Option<Hsla>>;

    /// The color of each byte of `text` in `range`, read as `language`: by the light theme,
    /// then by the dark one.
    fn colors(language: &str, text: &str, range: Range<usize>) -> Colors {
        let mut highlighter = SyntaxHighlighter::new(language);
        highlighter.update(None, &Rope::from_str(text), None);
        let themes = [
            HighlightTheme::default_light(),
            HighlightTheme::default_dark(),
        ];
        let by_theme = themes.iter().flat_map(|theme| {
            let styles = highlighter.styles(&range, theme.as_ref());
            range.clone().map(move |byte| {
                let style = styles.iter().find(|(run, _)| run.contains(&byte));
                style.and_then(|(_, style)| style.color)
            })
        });
        by_theme.collect()
    }

    /// How the view shows a block.
    fn viewed(name: &str, code: &str) -> Colors {
        let name = if name.is_empty() { "text" } else { name };
        colors(name, code, 0..code.len())
    }

    /// How the source of the document shows the inside of the block.
    fn in_source(info: &str, code: &str) -> Colors {
        let head = format!("```{info}\n");
        let range = head.len()..head.len() + code.len();
        colors("markdown", &format!("{head}{code}```\n"), range)
    }

    type Shown = fn(&str, &str) -> Colors;

    const PLACES: [(&str, Shown); 2] = [("viewed", viewed), ("in the source", in_source)];

    #[test]
    fn a_language_has_the_same_colors_by_all_its_names() {
        // The first name of each is one that GPUI Kit knows by itself.
        let cases: &[(&[&str], &str)] = &[
            (
                &["bash", "sh", "shell", "Shell", "zsh", "ShellScript"],
                "echo \"a\" # b\n",
            ),
            (&["c", "C", "h"], "int a = 1; // b\n"),
            (&["css", "CSS"], "a { color: red; }\n"),
            (&["diff", "Diff", "patch"], "-a\n+b\n"),
            (&["go", "Go", "golang"], "// a\nvar b = 1\n"),
            (&["html", "HTML", "htm"], "<a href=\"b\">c</a>\n"),
            (
                &["javascript", "js", "JavaScript", "JS", "mjs"],
                "// a\nlet b = 1;\n",
            ),
            (&["json", "JSON", "jsonc", "jsonl"], "{\"a\": 1}\n"),
            (&["make", "Makefile", "mk"], "# a\nB := c\n"),
            (&["markdown", "md", "Markdown"], "# a\n\n`b`\n"),
            (
                &["python", "py", "Python", "PYTHON", "python3"],
                "# a\ndef b(x):\n    return 'c'\n",
            ),
            (
                &["rust", "rs", "Rust", "rust,ignore", "rust,no_run"],
                "// a\nfn b() {}\n",
            ),
            (&["toml", "TOML"], "a = 1 # b\n"),
            (&["tsx", "jsx", "JSX"], "const a = <b c=\"d\"/>;\n"),
            (
                &["typescript", "ts", "TypeScript", "mts"],
                "// a\nlet b: number = 1;\n",
            ),
            (&["yaml", "yml", "YAML"], "a: 1 # b\n"),
        ];
        super::init();
        for (place, show) in PLACES {
            for (names, code) in cases {
                let known = show(names[0], code);
                assert_ne!(known, show("", code), "{} has no colors, {place}", names[0]);
                for name in &names[1..] {
                    assert_eq!(show(name, code), known, "{name}, {place}");
                }
            }
        }
        let code = "x = 1 # a\n";
        assert_eq!(
            in_source("Python title=\"b\"", code),
            in_source("python", code)
        );
    }

    #[test]
    fn a_block_in_no_known_language_has_no_colors() {
        let code = "# a\nlet b = \"c\"; // 1\n$ echo 'd'\n";
        super::init();
        for (place, show) in PLACES {
            let plain = show("", code);
            // One color in each theme.
            for shown in plain.chunks(code.len()) {
                assert!(shown.iter().all(|color| *color == shown[0]), "{place}");
            }
            for name in [
                "console",
                "sql",
                "Java",
                "dockerfile",
                "ini",
                "env",
                "Mermaid",
            ] {
                assert_eq!(show(name, code), plain, "{name}, {place}");
            }
        }
    }
}
