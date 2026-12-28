//! The languages that code blocks in Markdown name after their fence.
//!
//! People write them in many ways: `shell` and `python3` are no extensions, and `Python` is
//! as good as `python`. GPUI Kit looks a name up exactly as it is written, so the app tells it
//! the [`spellings`] beforehand.

use super::Syntax;

/// The names of each language, in lowercase. `.env`, INI and Dockerfile are missing: code
/// blocks are colored by grammars only. So is what would get wrong colors, such as `console`,
/// where commands and what they print are mixed.
const NAMES: &[(Syntax, &[&str])] = &[
    (Syntax::Bash, &["bash", "sh", "shell", "shellscript", "zsh"]),
    (Syntax::C, &["c", "h"]),
    (Syntax::Css, &["css", "scss"]),
    (Syntax::Diff, &["diff", "patch"]),
    (Syntax::Go, &["go", "golang"]),
    (Syntax::Html, &["htm", "html"]),
    (Syntax::JavaScript, &["cjs", "javascript", "js", "mjs"]),
    (Syntax::Json, &["json", "jsonc", "jsonl", "ndjson"]),
    (Syntax::Make, &["make", "makefile", "mk"]),
    (Syntax::Markdown, &["markdown", "md"]),
    (Syntax::Python, &["py", "pyi", "python", "python3"]),
    (Syntax::Rust, &["rs", "rust", "rust,ignore", "rust,no_run"]),
    (Syntax::Toml, &["toml"]),
    (Syntax::Tsx, &["jsx", "tsx"]),
    (Syntax::TypeScript, &["cts", "mts", "ts", "typescript"]),
    (Syntax::Yaml, &["yaml", "yml"]),
];

/// Names that people write with capitals inside.
const MIXED: &[&str] = &["JavaScript", "MakeFile", "ShellScript", "TypeScript"];

impl Syntax {
    /// The language that `name` stands for after a fence, in any case.
    pub fn from_fence(name: &str) -> Option<Self> {
        let name = name.to_ascii_lowercase();
        NAMES
            .iter()
            .find(|(_, names)| names.contains(&name.as_str()))
            .map(|(syntax, _)| *syntax)
    }
}

/// The names as people write them, each with the language it stands for: `python`, `Python`
/// and `PYTHON`.
pub fn spellings() -> impl Iterator<Item = (String, Syntax)> {
    let all = NAMES
        .iter()
        .flat_map(|(syntax, names)| names.iter().map(move |name| (*name, *syntax)));
    let mixed = MIXED
        .iter()
        .filter_map(|name| Some((name.to_string(), Syntax::from_fence(name)?)));
    all.flat_map(|(name, syntax)| {
        let (first, rest) = name.split_at(1);
        let capitalized = first.to_ascii_uppercase() + rest;
        let mut written = vec![name.to_string(), capitalized, name.to_ascii_uppercase()];
        // `C` is both.
        written.dedup();
        written.into_iter().map(move |name| (name, syntax))
    })
    .chain(mixed)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[test]
    fn a_language_is_known_in_any_case() {
        for (names, syntax) in [
            (
                &["python", "Python", "PYTHON", "pYthon", "py", "python3"][..],
                Syntax::Python,
            ),
            (&["bash", "sh", "shell", "Shell", "zsh"], Syntax::Bash),
            (&["js", "JavaScript", "mjs"], Syntax::JavaScript),
            (&["ts", "TypeScript"], Syntax::TypeScript),
            (&["jsx", "JSX", "tsx"], Syntax::Tsx),
            (&["json", "JSON", "jsonc", "jsonl"], Syntax::Json),
            (&["diff", "patch"], Syntax::Diff),
            (&["go", "golang"], Syntax::Go),
            (&["make", "Makefile", "MakeFile"], Syntax::Make),
            (&["rust", "rs", "rust,ignore", "rust,no_run"], Syntax::Rust),
            (&["yaml", "yml", "YAML"], Syntax::Yaml),
        ] {
            for name in names {
                assert_eq!(Syntax::from_fence(name), Some(syntax), "{name}");
            }
        }
    }

    #[test]
    fn what_would_get_wrong_colors_is_not_known() {
        for name in [
            "",
            "text",
            "txt",
            "plain",
            "console",
            "output",
            "mermaid",
            "Mermaid",
            "sql",
            "cpp",
            "java",
            "dockerfile",
            "ini",
            "env",
            "json5",
            "python,x",
            "pythonic",
        ] {
            assert_eq!(Syntax::from_fence(name), None, "{name}");
            assert!(spellings().all(|(spelling, _)| spelling != name), "{name}");
        }
    }

    #[test]
    fn the_usual_spellings_are_there_once_and_mean_the_same() {
        let mut found = HashMap::new();
        for (spelling, syntax) in spellings() {
            assert_eq!(Syntax::from_fence(&spelling), Some(syntax), "{spelling}");
            assert_eq!(found.insert(spelling.clone(), syntax), None, "{spelling}");
        }
        for name in [
            "python",
            "Python",
            "PYTHON",
            "shell",
            "Shell",
            "JavaScript",
            "Javascript",
            "TypeScript",
            "ShellScript",
            "MakeFile",
            "Makefile",
            "JSON",
            "Json",
            "rust,ignore",
            "rust,no_run",
        ] {
            assert!(found.contains_key(name), "{name}");
        }
    }

    /// Where a name is an extension too, both tell the same language.
    #[test]
    fn names_agree_with_the_extensions_of_files() {
        for (name, syntax) in spellings() {
            if let Some(of_file) = Syntax::from_extension(&name) {
                assert_eq!(of_file, syntax, "{name}");
            }
        }
    }
}
